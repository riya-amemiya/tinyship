use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::context::Context;
use crate::files::read_file;
use crate::git::Repo;

const MAX_INCLUDE_DEPTH: usize = 10;
const STATUS_SECTIONS: [&str; 10] = [
    "attr",
    "branch",
    "core",
    "diff",
    "extensions",
    "filter",
    "include",
    "includeif",
    "remote",
    "status",
];
const SYSTEM_FILES: [&str; 5] = [
    "/etc/gitconfig",
    "/opt/homebrew/etc/gitconfig",
    "/usr/local/etc/gitconfig",
    "/Library/Developer/CommandLineTools/usr/share/git-core/gitconfig",
    "/Applications/Xcode.app/Contents/Developer/usr/share/git-core/gitconfig",
];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitConfig {
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    section: String,
    subsection: Option<String>,
    key: String,
    value: Option<String>,
}

fn header(line: &str) -> Option<(String, Option<String>, &str)> {
    let line = line.strip_prefix('[')?;
    let end = line.find(|character: char| {
        !character.is_ascii_alphanumeric() && !matches!(character, '-' | '.')
    })?;
    let (name, rest) = line.split_at(end);
    let name = name.to_ascii_lowercase();
    if let Some(rest) = rest.strip_prefix(']') {
        return Some(match name.split_once('.') {
            Some((section, subsection)) => (section.to_owned(), Some(subsection.to_owned()), rest),
            None => (name, None, rest),
        });
    }
    let mut characters = rest.trim_start().strip_prefix('"')?.chars();
    let mut subsection = String::new();
    loop {
        match characters.next()? {
            '"' => break,
            '\\' => subsection.push(characters.next()?),
            character => subsection.push(character),
        }
    }
    Some((
        name,
        Some(subsection),
        characters.as_str().strip_prefix(']')?,
    ))
}

fn value(first_line: &str, lines: &mut std::str::Lines<'_>) -> Option<String> {
    let mut value = String::new();
    let mut kept = 0;
    let mut is_quoted = false;
    let mut characters = first_line.trim_start().chars();
    loop {
        match characters.next() {
            None if is_quoted => return None,
            None => break,
            Some('#' | ';') if !is_quoted => break,
            Some('"') => {
                is_quoted = !is_quoted;
                kept = value.len();
            }
            Some('\\') => {
                match characters.next() {
                    None => {
                        characters = lines.next().unwrap_or_default().chars();
                        continue;
                    }
                    Some('n') => value.push('\n'),
                    Some('t') => value.push('\t'),
                    Some('b') => value.push('\u{8}'),
                    Some(character @ ('\\' | '"')) => value.push(character),
                    Some(_) => return None,
                }
                kept = value.len();
            }
            Some(character) => {
                value.push(character);
                if is_quoted || !character.is_whitespace() {
                    kept = value.len();
                }
            }
        }
    }
    value.truncate(kept);
    Some(value)
}

pub fn parse_boolean(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" => Some(true),
        "false" | "no" | "off" | "" => Some(false),
        number => number.parse::<i64>().ok().map(|number| number != 0),
    }
}

pub fn expand_path(value: &str, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(rest) = value.strip_prefix("~/") {
        return Some(home?.join(rest));
    }
    let is_plain = !["~", "%(prefix)/", ":("]
        .iter()
        .any(|prefix| value.starts_with(prefix));
    is_plain.then(|| value.into())
}

pub fn user_file(ctx: &Context, home: Option<&Path>, name: &str) -> Option<PathBuf> {
    let folder = ctx
        .env_os("XDG_CONFIG_HOME")
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(home?.join(".config")))?;
    Some(folder.join("git").join(name))
}

fn system(ctx: &Context, home: Option<&Path>) -> Option<GitConfig> {
    if let Some(value) = ctx.env("GIT_CONFIG_NOSYSTEM")
        && parse_boolean(&value)?
    {
        return Some(GitConfig::default());
    }
    if let Some(path) = ctx.env_os("GIT_CONFIG_SYSTEM") {
        return GitConfig::load(&ctx.current_dir.join(path), home, 0);
    }
    let (used, unclear) = system_files(&ctx.which("git")?);
    merge_system_files(&used, &unclear, home)
}

pub fn system_attribute_files(ctx: &Context) -> Option<Vec<PathBuf>> {
    let (used, unclear) = system_files(&ctx.which("git")?);
    Some(
        used.iter()
            .chain(&unclear)
            .map(|path| path.with_file_name("gitattributes"))
            .collect(),
    )
}

fn system_files(program: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut used = Vec::new();
    let mut unclear: Vec<PathBuf> = SYSTEM_FILES.iter().map(PathBuf::from).collect();
    let resolved = program.canonicalize().ok();
    for prefix in [resolved.as_deref(), Some(program)]
        .into_iter()
        .filter_map(|program| program?.parent()?.parent())
    {
        let path = if prefix == Path::new("/usr") {
            "/etc/gitconfig".into()
        } else {
            prefix.join("etc/gitconfig")
        };
        unclear.retain(|other| *other != path);
        unclear.push(prefix.join("share/git-core/gitconfig"));
        used.push(path);
    }
    used.dedup();
    unclear.dedup();
    (used, unclear)
}

fn merge_system_files(
    used: &[PathBuf],
    unclear: &[PathBuf],
    home: Option<&Path>,
) -> Option<GitConfig> {
    for path in unclear {
        if GitConfig::load(path, home, 0)?.changes_status() {
            return None;
        }
    }
    let mut config = GitConfig::default();
    for path in used {
        config.extend(GitConfig::load(path, home, 0)?);
    }
    Some(config)
}

fn global(ctx: &Context, home: Option<&Path>) -> Option<GitConfig> {
    if let Some(path) = ctx.env_os("GIT_CONFIG_GLOBAL") {
        return GitConfig::load(&ctx.current_dir.join(path), home, 0);
    }
    let mut config = GitConfig::default();
    for path in [
        user_file(ctx, home, "config"),
        home.map(|home| home.join(".gitconfig")),
    ]
    .into_iter()
    .flatten()
    {
        config.extend(GitConfig::load(&path, home, 0)?);
    }
    Some(config)
}

pub fn effective(ctx: &Context, repo: &Repo, home: Option<&Path>) -> Option<GitConfig> {
    let path = repo.common_dir.join("config");
    let local = GitConfig::read(&path)?;
    if !local.has_known_format() {
        return None;
    }
    let has_worktree_file = local.boolean("extensions", None, "worktreeconfig") == Some(true);
    let mut config = system(ctx, home)?;
    config.extend(global(ctx, home)?);
    config.extend(local.with_includes(&path, home, 0)?);
    if has_worktree_file {
        config.extend(GitConfig::load(
            &repo.git_dir.join("config.worktree"),
            home,
            0,
        )?);
    }
    Some(config)
}

impl GitConfig {
    fn read(path: &Path) -> Option<Self> {
        if let Some(content) = read_file(path) {
            return Self::parse(&content);
        }
        let is_missing = path.metadata().is_err_and(|error| {
            matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
        });
        (is_missing || path == Path::new("/dev/null")).then(Self::default)
    }

    fn load(path: &Path, home: Option<&Path>, depth: usize) -> Option<Self> {
        Self::read(path)?.with_includes(path, home, depth)
    }

    fn with_includes(self, path: &Path, home: Option<&Path>, depth: usize) -> Option<Self> {
        let mut config = Self::default();
        for entry in self.entries {
            let is_conditional = entry.section == "includeif";
            let included = if entry.key == "path"
                && (is_conditional || entry.section == "include")
                && entry.subsection.is_some() == is_conditional
            {
                if depth == MAX_INCLUDE_DEPTH {
                    return None;
                }
                let included = expand_path(entry.value.as_deref()?, home)?;
                Self::load(&path.parent()?.join(included), home, depth + 1)?
            } else {
                Self::default()
            };
            config.entries.push(entry);
            if !is_conditional {
                config.extend(included);
            } else if included.changes_status() {
                return None;
            }
        }
        Some(config)
    }

    fn changes_status(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| STATUS_SECTIONS.contains(&entry.section.as_str()))
    }

    fn has_known_format(&self) -> bool {
        let is_first = match self.string("core", None, "repositoryformatversion") {
            None | Some("0") => true,
            Some("1") => false,
            Some(_) => return false,
        };
        self.entries
            .iter()
            .filter(|entry| entry.section == "extensions")
            .all(|entry| match entry.key.as_str() {
                "noop" | "partialclone" | "preciousobjects" | "worktreeconfig" => true,
                "noop-v1" | "relativeworktrees" | "submodulepathconfig" => !is_first,
                "objectformat" => !is_first && entry.value.as_deref() == Some("sha1"),
                "refstorage" => !is_first && entry.value.as_deref() == Some("files"),
                "compatobjectformat" => false,
                _ => is_first,
            })
    }

    pub fn parse(input: &str) -> Option<Self> {
        let mut lines = input.strip_prefix('\u{feff}').unwrap_or(input).lines();
        let mut entries = Vec::new();
        let mut section = None;
        while let Some(line) = lines.next() {
            let mut line = line.trim_start();
            if line.starts_with('[') {
                let (name, subsection, rest) = header(line)?;
                section = Some((name, subsection));
                line = rest.trim_start();
            }
            if line.is_empty() || line.starts_with(['#', ';']) {
                continue;
            }
            let (name, subsection) = section.clone()?;
            let end = line
                .find(|character: char| !character.is_ascii_alphanumeric() && character != '-')
                .unwrap_or(line.len());
            let (key, rest) = line.split_at(end);
            let rest = rest.trim_start();
            if key.is_empty() {
                return None;
            }
            entries.push(Entry {
                section: name,
                subsection,
                key: key.to_ascii_lowercase(),
                value: match rest.strip_prefix('=') {
                    Some(rest) => Some(value(rest, &mut lines)?),
                    None if rest.is_empty() || rest.starts_with(['#', ';']) => None,
                    None => return None,
                },
            });
        }
        Some(Self { entries })
    }

    pub fn extend(&mut self, other: Self) {
        self.entries.extend(other.entries);
    }

    pub fn values<'a>(
        &'a self,
        section: &str,
        subsection: Option<&str>,
        key: &str,
    ) -> impl DoubleEndedIterator<Item = Option<&'a str>> {
        self.entries
            .iter()
            .filter(move |entry| {
                entry.section == section
                    && entry.subsection.as_deref() == subsection
                    && entry.key == key
            })
            .map(|entry| entry.value.as_deref())
    }

    pub fn string(&self, section: &str, subsection: Option<&str>, key: &str) -> Option<&str> {
        self.values(section, subsection, key).next_back()?
    }

    pub fn boolean(&self, section: &str, subsection: Option<&str>, key: &str) -> Option<bool> {
        self.values(section, subsection, key)
            .next_back()?
            .map_or(Some(true), parse_boolean)
    }

    pub fn boolean_or(&self, section: &str, key: &str, default: bool) -> Option<bool> {
        self.values(section, None, key)
            .next_back()
            .map_or(Some(default), |value| {
                value.map_or(Some(true), parse_boolean)
            })
    }

    pub fn subsections(&self, section: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| entry.section == section)
            .filter_map(|entry| entry.subsection.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};

    use super::{
        GitConfig, effective, expand_path, merge_system_files, system_attribute_files,
        system_files, user_file,
    };
    use crate::context::{Context, Env, Setup};
    use crate::testing::{TempDir, git, setup};

    fn context(path: &Path, variables: &[(&str, &str)]) -> Context {
        Context::with(Setup {
            current_dir: path.to_path_buf(),
            env: Env::Fixed(
                variables
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                    .collect(),
            ),
            ..setup()
        })
    }

    fn effective_values(
        path: &Path,
        home: Option<&Path>,
        variables: &[(&str, &str)],
    ) -> Option<Vec<String>> {
        let ctx = context(path, variables);
        let config = effective(&ctx, ctx.repo()?, home)?;
        let values = config.values("a", None, "b");
        Some(values.flatten().map(str::to_owned).collect())
    }

    fn repo(config: &str) -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        fs::write(dir.path().join(".git/config"), config)?;
        Ok(dir)
    }

    fn value(line: &str) -> Option<String> {
        GitConfig::parse(&format!("[a]\n{line}"))?
            .string("a", None, "b")
            .map(str::to_owned)
    }

    #[test]
    fn sections_and_keys_ignore_case() {
        let config =
            GitConfig::parse("[CORE]\n\tBare = true\n[branch \"Main\"] merge = x\n[A.B]c=d")
                .unwrap_or_default();
        assert_eq!(config.boolean("core", None, "bare"), Some(true));
        assert_eq!(config.string("branch", Some("Main"), "merge"), Some("x"));
        assert_eq!(config.string("branch", Some("main"), "merge"), None);
        assert_eq!(config.string("a", Some("b"), "c"), Some("d"));
    }

    #[test]
    fn last_value_wins() {
        assert_eq!(value("b = 1\nb = 2").as_deref(), Some("2"));
    }

    #[test]
    fn quotes_escapes_and_comments_are_understood() {
        assert_eq!(value("b = x  y  # z").as_deref(), Some("x  y"));
        assert_eq!(value("b = \" x;#\" y ; z").as_deref(), Some(" x;# y"));
        assert_eq!(value(r#"b = \"\\\t\n\b"#).as_deref(), Some("\"\\\t\n\u{8}"));
        assert_eq!(value("b = x\\\n  y").as_deref(), Some("x  y"));
    }

    #[test]
    fn subsection_escapes_are_removed() {
        assert_eq!(
            GitConfig::parse("[a \"x\\\"y\\\\\"]\nb = 1")
                .unwrap_or_default()
                .string("a", Some("x\"y\\"), "b"),
            Some("1")
        );
    }

    #[test]
    fn booleans_are_parsed() {
        for (line, expected) in [
            ("b", Some(true)),
            ("b = ON", Some(true)),
            ("b = 2", Some(true)),
            ("b =", Some(false)),
            ("b = no", Some(false)),
            ("b = maybe", None),
            ("c = true", None),
        ] {
            assert_eq!(
                GitConfig::parse(&format!("[a]\n{line}"))
                    .unwrap_or_default()
                    .boolean("a", None, "b"),
                expected,
                "{line}"
            );
        }
    }

    #[test]
    fn malformed_documents_are_rejected() {
        for document in [
            "a = 1",
            "[a",
            "[a \"b]",
            "[a]\n= 1",
            "[a]\nb c",
            "[a]\nb = \"x",
            "[a]\nb = \\q",
        ] {
            assert_eq!(GitConfig::parse(document), None, "{document}");
        }
    }

    #[test]
    fn later_configuration_overrides() {
        let mut config = GitConfig::parse("[a]\nb = 1").unwrap_or_default();
        config.extend(GitConfig::parse("[a]\nb = 2").unwrap_or_default());
        assert_eq!(config.string("a", None, "b"), Some("2"));
    }

    #[test]
    fn every_value_is_listed() {
        let config = GitConfig::parse("[a]\nb = 1\nb\n[a \"x\"]\nb = 2\n[a]\nb = 3\nc = 4")
            .unwrap_or_default();
        assert_eq!(
            config.values("a", None, "b").collect::<Vec<_>>(),
            [Some("1"), None, Some("3")]
        );
        assert_eq!(
            config.values("a", Some("x"), "b").collect::<Vec<_>>(),
            [Some("2")]
        );
        assert_eq!(config.values("a", None, "d").count(), 0);
    }

    #[test]
    fn missing_boolean_has_a_default() {
        let config = GitConfig::parse("[a]\nb\nc = no\nd = maybe").unwrap_or_default();
        assert_eq!(config.boolean_or("a", "b", false), Some(true));
        assert_eq!(config.boolean_or("a", "c", true), Some(false));
        assert_eq!(config.boolean_or("a", "d", true), None);
        assert_eq!(config.boolean_or("a", "e", true), Some(true));
    }

    #[test]
    fn paths_are_expanded() {
        let home = Path::new("/home");
        for (value, expected) in [
            ("~/a", Some("/home/a")),
            ("/a", Some("/a")),
            ("a/~", Some("a/~")),
            ("", Some("")),
            ("~", None),
            ("~other/a", None),
            ("%(prefix)/a", None),
            (":(optional)a", None),
        ] {
            assert_eq!(
                expand_path(value, Some(home)),
                expected.map(PathBuf::from),
                "{value}"
            );
        }
        assert_eq!(expand_path("~/a", None), None);
    }

    #[test]
    fn user_files_follow_the_environment() {
        let home = Path::new("/home");
        let file = |variables: &[(&str, &str)], home: Option<&Path>| {
            user_file(&context(Path::new("/"), variables), home, "a")
        };
        let default = Some(PathBuf::from("/home/.config/git/a"));
        assert_eq!(file(&[], Some(home)), default);
        assert_eq!(file(&[("XDG_CONFIG_HOME", "")], Some(home)), default);
        assert_eq!(
            file(&[("XDG_CONFIG_HOME", "/x")], None),
            Some("/x/git/a".into())
        );
        assert_eq!(file(&[], None), None);
    }

    #[test]
    fn files_are_layered_in_the_order_of_git() -> io::Result<()> {
        let dir = repo(
            "[a]\nb = local\n[core]\nrepositoryformatversion = 1\n[extensions]\nworktreeConfig",
        )?;
        let home = TempDir::new()?;
        fs::create_dir_all(home.path().join(".config/git"))?;
        fs::write(home.path().join(".config/git/config"), "[a]\nb = folder")?;
        fs::write(home.path().join(".gitconfig"), "[a]\nb = home")?;
        fs::write(home.path().join("system"), "[a]\nb = system")?;
        fs::write(dir.path().join(".git/config.worktree"), "[a]\nb = worktree")?;
        let system = home.path().join("system").display().to_string();
        let values =
            |variables: &[(&str, &str)]| effective_values(dir.path(), Some(home.path()), variables);
        assert_eq!(
            values(&[("GIT_CONFIG_SYSTEM", &system)]),
            Some(
                ["system", "folder", "home", "local", "worktree"]
                    .map(str::to_owned)
                    .into()
            )
        );
        assert_eq!(
            values(&[
                ("GIT_CONFIG_SYSTEM", &system),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_CONFIG_GLOBAL", &system)
            ]),
            Some(["system", "local", "worktree"].map(str::to_owned).into())
        );
        assert_eq!(
            values(&[
                ("GIT_CONFIG_SYSTEM", &system),
                ("GIT_CONFIG_NOSYSTEM", "0"),
                ("GIT_CONFIG_GLOBAL", "/dev/null")
            ]),
            Some(["system", "local", "worktree"].map(str::to_owned).into())
        );
        assert_eq!(values(&[("GIT_CONFIG_NOSYSTEM", "maybe")]), None);
        assert_eq!(
            effective_values(dir.path(), None, &[("GIT_CONFIG_NOSYSTEM", "1")]),
            Some(["local", "worktree"].map(str::to_owned).into())
        );
        Ok(())
    }

    #[test]
    fn unreadable_file_is_refused() -> io::Result<()> {
        let dir = repo("[a]\nb = local")?;
        let home = TempDir::new()?;
        let path = home.path().join(".gitconfig");
        let values = || {
            effective_values(
                dir.path(),
                Some(home.path()),
                &[("GIT_CONFIG_NOSYSTEM", "1")],
            )
        };
        fs::write(&path, "[a")?;
        assert_eq!(values(), None);
        fs::write(&path, [b'#', 0xff])?;
        assert_eq!(values(), None);
        fs::write(&path, "")?;
        assert_eq!(values(), Some(vec!["local".to_owned()]));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000))?;
        assert_eq!(values(), None);
        Ok(())
    }

    #[test]
    fn included_files_are_inserted() -> io::Result<()> {
        let dir = repo(
            "[a]\nb = first\n[include]\npath = one\npath = ~/two\npath = missing/file\n[a]\nb = last",
        )?;
        let home = TempDir::new()?;
        fs::write(
            dir.path().join(".git/one"),
            "[a]\nb = one\n[include \"x\"]\npath = \\\"\n[include]\nfile = \\\"",
        )?;
        fs::write(
            home.path().join("two"),
            "[a]\nb = two\n[include]\npath = three",
        )?;
        fs::write(home.path().join("three"), "[a]\nb = three")?;
        let values = || {
            effective_values(
                dir.path(),
                Some(home.path()),
                &[("GIT_CONFIG_NOSYSTEM", "1")],
            )
        };
        assert_eq!(
            values(),
            Some(
                ["first", "one", "two", "three", "last"]
                    .map(str::to_owned)
                    .into()
            )
        );
        fs::write(home.path().join("three"), "[include]\npath = three")?;
        assert_eq!(values(), None);
        fs::write(home.path().join("three"), "[include]\npath")?;
        assert_eq!(values(), None);
        fs::write(home.path().join("three"), "[include]\npath = ~other/x")?;
        assert_eq!(values(), None);
        Ok(())
    }

    #[test]
    fn conditional_file_must_not_change_the_status() -> io::Result<()> {
        let dir = repo("[a]\nb = 1\n[includeIf \"gitdir:/x\"]\npath = other")?;
        let values = || effective_values(dir.path(), None, &[("GIT_CONFIG_NOSYSTEM", "1")]);
        assert_eq!(values(), Some(vec!["1".to_owned()]));
        fs::write(dir.path().join(".git/other"), "[a]\nb = 2")?;
        assert_eq!(values(), Some(vec!["1".to_owned()]));
        fs::write(dir.path().join(".git/other"), "[core]\nfileMode = false")?;
        assert_eq!(values(), None);
        Ok(())
    }

    #[test]
    fn unknown_formats_are_refused() -> io::Result<()> {
        for (settings, is_known) in [
            ("[core]\nrepositoryformatversion = 0", true),
            ("[core]\nrepositoryformatversion = 1", true),
            ("[core]\nrepositoryformatversion = 2", false),
            (
                "[extensions]\nnoop\npartialClone = x\npreciousObjects = 1",
                true,
            ),
            ("[extensions]\nunknown = 1", true),
            ("[extensions]\nnoop-v1", false),
            ("[extensions]\nobjectFormat = sha1", false),
            ("[extensions]\nrefStorage = files", false),
            ("[extensions]\ncompatObjectFormat = sha1", false),
            (
                "[core]\nrepositoryformatversion = 1\n[extensions]\nunknown = 1",
                false,
            ),
            (
                "[core]\nrepositoryformatversion = 1\n[extensions]\nnoop-v1\nobjectFormat = sha1\nrefStorage = files\nrelativeWorktrees = 1",
                true,
            ),
            (
                "[core]\nrepositoryformatversion = 1\n[extensions]\nobjectFormat = sha256",
                false,
            ),
            (
                "[core]\nrepositoryformatversion = 1\n[extensions]\nrefStorage = reftable",
                false,
            ),
        ] {
            assert_eq!(
                effective_values(
                    repo(settings)?.path(),
                    None,
                    &[("GIT_CONFIG_NOSYSTEM", "1")]
                )
                .is_some(),
                is_known,
                "{settings}"
            );
        }
        Ok(())
    }

    #[test]
    fn system_files_belong_to_the_program() -> io::Result<()> {
        let dir = TempDir::new()?;
        for folder in ["store/bin", "profile/bin"] {
            fs::create_dir_all(dir.path().join(folder))?;
        }
        fs::write(dir.path().join("store/bin/git"), "")?;
        symlink(
            dir.path().join("store/bin/git"),
            dir.path().join("profile/bin/git"),
        )?;
        let (used, unclear) = system_files(&dir.path().join("profile/bin/git"));
        assert_eq!(
            used,
            ["store/etc/gitconfig", "profile/etc/gitconfig"].map(|path| dir.path().join(path))
        );
        assert_eq!(unclear.len(), super::SYSTEM_FILES.len() + 2);
        let (used, unclear) = system_files(&dir.path().join("store/bin/git"));
        assert_eq!(used, [dir.path().join("store/etc/gitconfig")]);
        assert_eq!(unclear.len(), super::SYSTEM_FILES.len() + 1);
        let (used, unclear) = system_files(Path::new("/usr/bin/tinyship-missing"));
        assert_eq!(used, [PathBuf::from("/etc/gitconfig")]);
        assert_eq!(unclear.len(), super::SYSTEM_FILES.len());
        Ok(())
    }

    #[test]
    fn system_attributes_are_beside_the_configuration() -> io::Result<()> {
        let dir = TempDir::new()?;
        let program = dir.path().join("bin/git");
        fs::create_dir(dir.path().join("bin"))?;
        let folder = dir.path().join("bin").display().to_string();
        let files =
            || system_attribute_files(&context(Path::new("/"), &[("PATH", folder.as_str())]));
        assert_eq!(files(), None);
        fs::write(&program, "")?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
        let files = files().unwrap_or_default();
        for path in ["etc/gitattributes", "share/git-core/gitattributes"] {
            assert!(files.contains(&dir.path().join(path)), "{path}");
        }
        assert!(files.contains(&"/etc/gitattributes".into()));
        Ok(())
    }

    #[test]
    fn unclear_system_file_must_not_change_the_status() -> io::Result<()> {
        let dir = TempDir::new()?;
        let file = |name: &str, content: &str| {
            let path = dir.path().join(name);
            fs::write(&path, content).map(|()| path)
        };
        let used = [
            file("one", "[a]\nb = 1")?,
            file("two", "[a]\nb = 2")?,
            dir.path().join("missing"),
        ];
        let harmless = file("three", "[credential]\nhelper = x")?;
        let harmful = file("four", "[core]\nfileMode = false")?;
        let values = |unclear: &[PathBuf]| {
            merge_system_files(&used, unclear, None).map(|config| {
                config
                    .values("a", None, "b")
                    .flatten()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            values(std::slice::from_ref(&harmless)),
            Some(vec!["1".to_owned(), "2".to_owned()])
        );
        assert_eq!(values(&[harmless, harmful]), None);
        Ok(())
    }

    #[test]
    fn subsections_are_sorted_and_unique() {
        assert_eq!(
            GitConfig::parse("[r \"b\"]\nx = 1\ny = 1\n[r \"a\"]\nx = 1")
                .unwrap_or_default()
                .subsections("r"),
            ["a", "b"]
        );
    }
}
