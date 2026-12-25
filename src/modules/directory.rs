use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::regex::Regex;
use crate::segment::Segment;
use crate::sys;
use crate::unicode::graphemes;

struct Substitution<'a> {
    from: &'a str,
    to: &'a str,
    is_regex: bool,
}

struct Settings<'a> {
    truncation_length: i64,
    truncate_to_repo: bool,
    substitutions: Vec<Substitution<'a>>,
    fish_style_pwd_dir_length: i64,
    use_logical_path: bool,
    format: &'a str,
    repo_root_format: &'a str,
    style: &'a str,
    repo_root_style: Option<&'a str>,
    before_repo_root_style: Option<&'a str>,
    read_only: &'a str,
    read_only_style: &'a str,
    truncation_symbol: &'a str,
    home_symbol: &'a str,
}

fn read_substitutions<'a>(reader: &Reader<'a, '_>) -> Vec<Substitution<'a>> {
    if reader
        .value("substitutions")
        .is_some_and(|value| value.as_table().is_some())
    {
        return reader
            .str_map("substitutions")
            .into_iter()
            .map(|(from, to)| Substitution {
                from,
                to,
                is_regex: false,
            })
            .collect();
    }
    reader
        .tables("substitutions")
        .unwrap_or_default()
        .iter()
        .map(|entry| {
            if entry.value("from").is_none() || entry.value("to").is_none() {
                reader.fail();
            }
            Substitution {
                from: entry.str("from", ""),
                to: entry.str("to", ""),
                is_regex: entry.bool("regex", false),
            }
        })
        .collect()
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    reader.bool("use_os_path_sep", true);
    Settings {
        truncation_length: reader.i64("truncation_length", 3),
        truncate_to_repo: reader.bool("truncate_to_repo", true),
        substitutions: read_substitutions(reader),
        fish_style_pwd_dir_length: reader.i64("fish_style_pwd_dir_length", 0),
        use_logical_path: reader.bool("use_logical_path", true),
        format: reader.str("format", "[$path]($style)[$read_only]($read_only_style) "),
        repo_root_format: reader.str(
            "repo_root_format",
            "[$before_root_path]($before_repo_root_style)[$repo_root]($repo_root_style)[$path]($style)[$read_only]($read_only_style) ",
        ),
        style: reader.str("style", "cyan bold"),
        repo_root_style: reader.optional_str("repo_root_style"),
        before_repo_root_style: reader.optional_str("before_repo_root_style"),
        read_only: reader.str("read_only", "\u{1f512}"),
        read_only_style: reader.str("read_only_style", "red"),
        truncation_symbol: reader.str("truncation_symbol", ""),
        home_symbol: reader.str("home_symbol", "~"),
    }
}

fn is_read_only(path: &Path) -> bool {
    path.metadata().is_ok_and(|metadata| {
        let user = sys::effective_user_id();
        let writable = if metadata.uid() == user {
            0o200
        } else if metadata.gid() == sys::effective_group_id() {
            0o020
        } else {
            0o002
        };
        user != 0 && metadata.mode() & writable == 0
    })
}

fn contract_home(path: &Path, home: Option<&Path>, symbol: &str) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        None => path.to_string_lossy().into_owned(),
        Some(rest) if rest.as_os_str().is_empty() => symbol.to_owned(),
        Some(rest) => format!("{symbol}/{}", rest.to_string_lossy()),
    }
}

fn real_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn contract_repo(path: &Path, root: &Path) -> Option<String> {
    let root = real_path(root);
    let ancestor = path
        .ancestors()
        .find(|ancestor| real_path(ancestor) == root)?;
    let name = ancestor
        .components()
        .next_back()?
        .as_os_str()
        .to_string_lossy();
    let rest = path.strip_prefix(ancestor).ok()?;
    Some(if rest.as_os_str().is_empty() {
        name.into_owned()
    } else {
        format!("{name}/{}", rest.to_string_lossy())
    })
}

fn substitute(path: &str, substitutions: &[Substitution]) -> Option<String> {
    substitutions
        .iter()
        .try_fold(path.to_owned(), |path, substitution| {
            Some(if substitution.is_regex {
                Regex::new(substitution.from)?.replace(&path, substitution.to)
            } else {
                path.replace(substitution.from, substitution.to)
            })
        })
}

pub fn truncate(path: &str, length: usize) -> Option<String> {
    let components: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    (length > 0 && components.len() > length)
        .then(|| components[components.len() - length..].join("/"))
}

fn fish_style(length: usize, path: &str, truncated: &str) -> String {
    path.trim_end_matches(truncated)
        .split('/')
        .map(|word| {
            graphemes(word)
                .into_iter()
                .take(length + usize::from(word.starts_with('.')))
                .collect()
        })
        .collect::<Vec<String>>()
        .join("/")
}

pub fn detect(_ctx: &Context) -> Verdict {
    Verdict::Ready
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("directory", read);
    let display_dir = if settings.use_logical_path {
        &ctx.logical_dir
    } else {
        &ctx.current_dir
    };
    let highlights_root =
        settings.repo_root_style.is_some() || settings.before_repo_root_style.is_some();
    let root = (settings.truncate_to_repo || highlights_root)
        .then(|| ctx.repo()?.workdir.as_deref())
        .flatten();
    let contracted = root.and_then(|root| contract_repo(display_dir, root));
    let in_repo = contracted
        .clone()
        .filter(|_| settings.truncate_to_repo && root != ctx.home());
    let from_home = contract_home(display_dir, ctx.home(), settings.home_symbol);
    let full = in_repo.clone().unwrap_or_else(|| from_home.clone());
    let full = substitute(&full, &settings.substitutions).unwrap_or(full);
    let truncated = truncate(
        &full,
        usize::try_from(settings.truncation_length).unwrap_or(usize::MAX),
    );
    let is_truncated = in_repo.is_some() || truncated.is_some();
    let path = truncated.unwrap_or(full);
    let prefix = match usize::try_from(settings.fish_style_pwd_dir_length) {
        _ if !is_truncated => String::new(),
        Ok(length) if length > 0 && settings.substitutions.is_empty() => {
            fish_style(length, &from_home, &path)
        }
        _ => settings.truncation_symbol.to_owned(),
    };
    let split = contracted
        .filter(|_| highlights_root)
        .and_then(|contracted| {
            let (name, _) = contracted.split_once('/').unwrap_or((&contracted, ""));
            let after = &contracted[name.len()..];
            let depth = i64::try_from(after.matches('/').count()).ok()?;
            (settings.truncation_length == 0 || depth < settings.truncation_length).then(|| {
                (
                    format!(
                        "{prefix}{}",
                        path.rsplit_once(contracted.as_str())
                            .map_or(path.as_str(), |(before, _)| before)
                    ),
                    name.to_owned(),
                    after.to_owned(),
                )
            })
        });
    let has_root = split.is_some();
    let (before_root, repo_root, path) =
        split.unwrap_or_else(|| (String::new(), String::new(), format!("{prefix}{path}")));
    format::render(
        if has_root {
            settings.repo_root_format
        } else {
            settings.format
        },
        ctx.palette(),
        &|variable| match variable {
            "path" => Some(Value::Text(path.clone())),
            "before_root_path" => Some(Value::Text(before_root.clone())),
            "repo_root" => Some(Value::Text(repo_root.clone())),
            "read_only" => {
                is_read_only(&ctx.current_dir).then(|| Value::Text(settings.read_only.to_owned()))
            }
            _ => None,
        },
        &|variable| {
            Some(
                match variable {
                    "style" => settings.style,
                    "read_only_style" => settings.read_only_style,
                    "repo_root_style" => settings.repo_root_style.unwrap_or(settings.style),
                    "before_repo_root_style" => {
                        settings.before_repo_root_style.unwrap_or(settings.style)
                    }
                    _ => return None,
                }
                .to_owned(),
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::io;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;

    use crate::testing::{ModuleRenderer, TempDir, git};

    fn plain(path: &str, config: &str) -> Option<String> {
        ModuleRenderer::new("directory")
            .path(path)
            .home("/nonexistent/home")
            .config(&format!("[directory]\nformat = \"$path\"\n{config}"))
            .collect()
    }

    fn in_repo(path: &str, config: &str) -> io::Result<Option<String>> {
        let dir = TempDir::new()?;
        fs::create_dir_all(dir.path().join("x/repo").join(path))?;
        git(&dir.path().join("x/repo"), &["init"]);
        Ok(ModuleRenderer::new("directory")
            .path(dir.path().join("x/repo").join(path))
            .home(dir.path())
            .config(&format!("[directory]\n{config}"))
            .collect())
    }

    #[test]
    fn default_style_is_used() {
        assert_eq!(
            ModuleRenderer::new("directory")
                .path("/")
                .collect()
                .as_deref(),
            Some("\x1b[1;36m/\x1b[0m\x1b[31m\u{1f512}\x1b[0m ")
        );
    }

    #[test]
    fn home_is_contracted() {
        assert_eq!(plain("/nonexistent/home", "").as_deref(), Some("~"));
        assert_eq!(
            plain("/nonexistent/home/a", "home_symbol = \"H\"").as_deref(),
            Some("H/a")
        );
        assert_eq!(
            plain("/nonexistent/homes", "").as_deref(),
            Some("/nonexistent/homes")
        );
    }

    #[test]
    fn long_path_is_truncated() {
        assert_eq!(plain("/n/a/b/c", "").as_deref(), Some("a/b/c"));
        assert_eq!(plain("/n/a/b", "").as_deref(), Some("/n/a/b"));
        for length in [0, -1] {
            assert_eq!(
                plain("/n/a/b/c", &format!("truncation_length = {length}")).as_deref(),
                Some("/n/a/b/c")
            );
        }
        assert_eq!(
            plain("/n/a/b/c", "truncation_symbol = \"_/\"").as_deref(),
            Some("_/a/b/c")
        );
    }

    #[test]
    fn hidden_parts_are_shortened_like_fish() {
        assert_eq!(
            plain(
                "/nonexistent/home/.abc/def/a/b/c",
                "fish_style_pwd_dir_length = 1"
            )
            .as_deref(),
            Some("~/.a/d/a/b/c")
        );
    }

    #[test]
    fn substitutions_are_applied_in_order() {
        assert_eq!(
            plain(
                "/n/a",
                "substitutions = { \"/n\" = \"x\", \"x/a\" = \"y\" }"
            )
            .as_deref(),
            Some("y")
        );
        assert_eq!(
            plain(
                "/n/a",
                "substitutions = [{ from = \"^/(.)\", to = \"<$1>\", regex = true }]"
            )
            .as_deref(),
            Some("<n>/a")
        );
    }

    #[test]
    fn invalid_substitution_keeps_the_path() {
        assert_eq!(
            plain(
                "/n/a",
                "substitutions = [{ from = \"n\", to = \"m\" }, { from = \"(\", to = \"\", regex = true }]"
            )
            .as_deref(),
            Some("/n/a")
        );
    }

    #[test]
    fn incomplete_substitution_restores_the_defaults() {
        assert_eq!(
            ModuleRenderer::new("directory")
                .path("/nonexistent/a")
                .config("[directory]\nstyle = \"red\"\nsubstitutions = [{ from = \"n\" }]")
                .collect()
                .as_deref(),
            Some("\x1b[1;36m/nonexistent/a\x1b[0m ")
        );
    }

    #[test]
    fn repository_root_starts_the_path() -> io::Result<()> {
        assert_eq!(in_repo("", "format = \"$path\"")?.as_deref(), Some("repo"));
        assert_eq!(
            in_repo("a", "format = \"$path\"\ntruncation_symbol = \"_\"")?.as_deref(),
            Some("_repo/a")
        );
        assert_eq!(
            in_repo("a", "format = \"$path\"\ntruncate_to_repo = false")?.as_deref(),
            Some("x/repo/a")
        );
        Ok(())
    }

    #[test]
    fn repository_root_is_highlighted() -> io::Result<()> {
        assert_eq!(
            in_repo(
                "a",
                "repo_root_style = \"red\"\ntruncate_to_repo = false\ntruncation_length = 9"
            )?
            .as_deref(),
            Some("\x1b[1;36m~/x/\x1b[0m\x1b[31mrepo\x1b[1;36m/a\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn deep_path_is_not_split_at_the_root() -> io::Result<()> {
        assert_eq!(
            in_repo("a/b/c", "repo_root_style = \"red\"")?.as_deref(),
            Some("\x1b[1;36ma/b/c\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn logical_path_is_shown() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join("real"))?;
        symlink(dir.path().join("real"), dir.path().join("link"))?;
        let render = |config: &str| {
            ModuleRenderer::new("directory")
                .path(dir.path().join("real"))
                .logical_path(dir.path().join("link"))
                .home(dir.path())
                .config(&format!("[directory]\nformat = \"$path\"\n{config}"))
                .collect()
        };
        assert_eq!(render("").as_deref(), Some("~/link"));
        assert_eq!(
            render("use_logical_path = false").as_deref(),
            Some("~/real")
        );
        Ok(())
    }

    #[test]
    fn read_only_folder_is_marked() -> io::Result<()> {
        let dir = TempDir::new()?;
        let render = |path: &Path| {
            ModuleRenderer::new("directory")
                .path(path)
                .config("[directory]\nformat = \"x$read_only\"\nread_only = \"!\"")
                .collect()
        };
        assert_eq!(render(dir.path()).as_deref(), Some("x"));
        fs::set_permissions(dir.path(), Permissions::from_mode(0o500))?;
        assert_eq!(render(dir.path()).as_deref(), Some("x!"));
        Ok(())
    }
}
