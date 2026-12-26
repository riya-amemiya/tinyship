use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use haymdall::memchr;
use haymdall::memmem::Finder;

use crate::files::read_bytes;
use crate::git_config::GitConfig;
use crate::git_ignore::BYTE_ORDER_MARK;
use crate::git_index::Index;
use crate::git_objects::Store;
use crate::git_patterns::{PatternSet, is_supported, translate};

const FILE_NAME: &str = ".gitattributes";
const BUILT_IN: &[u8] = b"[attr]binary -diff -merge -text";
const CONTENT_ATTRIBUTES: [&[u8]; 6] = [
    b"crlf",
    b"eol",
    b"filter",
    b"ident",
    b"text",
    b"working-tree-encoding",
];
const MACRO_PREFIX: &[u8] = b"[attr]";
const MAX_LINE_LENGTH: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    True,
    False,
    Unspecified,
    Text(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Assignment {
    name: Vec<u8>,
    value: Value,
}

struct AttributeFile {
    folder: Vec<u8>,
    patterns: PatternSet,
    assignments: Vec<Vec<Assignment>>,
    macros: Vec<(Vec<u8>, Vec<Assignment>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineEndings {
    Kept,
    Guessed,
    Normalized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conversion {
    line_endings: LineEndings,
    has_ident: bool,
}

pub struct Attributes<'a> {
    workdir: &'a Path,
    config: &'a GitConfig,
    index: &'a Index<'a>,
    store: &'a Store,
    ignore_case: bool,
    local: AttributeFile,
    global: AttributeFile,
    built_in: AttributeFile,
    folders: Vec<AttributeFile>,
}

struct TextStatistics {
    has_windows_ending: bool,
    is_binary: bool,
}

fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r')
}

fn is_valid_name(name: &[u8]) -> bool {
    !name.is_empty()
        && !name.starts_with(b"-")
        && name
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
}

fn parse_assignment(word: &[u8]) -> Option<Assignment> {
    let end = memchr(b'=', word).unwrap_or(word.len());
    let (name, value) = match word[0] {
        b'-' => (&word[1..end], Value::False),
        b'!' => (&word[1..end], Value::Unspecified),
        _ if end == word.len() => (word, Value::True),
        _ => (&word[..end], Value::Text(word[end + 1..].to_vec())),
    };
    (is_valid_name(name) && !name.starts_with(b"builtin_")).then(|| Assignment {
        name: name.to_vec(),
        value,
    })
}

impl AttributeFile {
    fn parse(content: &[u8], folder: &[u8], ignore_case: bool) -> Option<Self> {
        if !is_supported(content) {
            return None;
        }
        let mut patterns = Vec::new();
        let mut assignments = Vec::new();
        let mut macros = Vec::new();
        for line in content
            .strip_prefix(BYTE_ORDER_MARK)
            .unwrap_or(content)
            .split(|&byte| byte == b'\n')
        {
            let mut words = line
                .split(|&byte| is_blank(byte))
                .filter(|word| !word.is_empty());
            let Some(first) = words.next().filter(|word| !word.starts_with(b"#")) else {
                continue;
            };
            if line.len() >= MAX_LINE_LENGTH || first.starts_with(b"\"") {
                return None;
            }
            let Some(line_assignments) = words.map(parse_assignment).collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            if let Some(name) = first
                .strip_prefix(MACRO_PREFIX)
                .filter(|name| !name.is_empty())
            {
                if folder.is_empty() && is_valid_name(name) {
                    macros.push((name.to_vec(), line_assignments));
                }
            } else if !first.starts_with(b"!")
                && let Some(pattern) = translate(first, ignore_case)
            {
                patterns.push(pattern);
                assignments.push(line_assignments);
            }
        }
        Some(Self {
            folder: folder.to_vec(),
            patterns: PatternSet::new(&patterns)?,
            assignments,
            macros,
        })
    }

    fn read(path: Option<&Path>, ignore_case: bool) -> Option<Self> {
        let content = path.and_then(read_bytes).unwrap_or_default();
        Self::parse(&content, b"", ignore_case)
    }

    fn macro_body(&self, name: &[u8]) -> Option<&[Assignment]> {
        self.macros
            .iter()
            .rev()
            .find(|(other, _)| other == name)
            .map(|(_, body)| body.as_slice())
    }
}

pub fn keeps_content(path: &Path) -> bool {
    AttributeFile::read(Some(path), false).is_some_and(|file| {
        file.macros.is_empty()
            && file.assignments.iter().flatten().all(|assignment| {
                assignment.value != Value::True
                    && !CONTENT_ATTRIBUTES.contains(&assignment.name.as_slice())
            })
    })
}

fn statistics(content: &[u8]) -> TextStatistics {
    let mut has_windows_ending = false;
    let mut is_binary = false;
    let mut printable = 0_usize;
    let mut nonprintable = 0_usize;
    let mut bytes = content.iter().peekable();
    while let Some(&byte) = bytes.next() {
        match byte {
            b'\r' if bytes.next_if_eq(&&b'\n').is_some() => has_windows_ending = true,
            0 | b'\r' => is_binary = true,
            b'\n' => {}
            0x08 | b'\t' | 0x0c | 0x1b => printable += 1,
            1..32 | 127 => nonprintable += 1,
            _ => printable += 1,
        }
    }
    if content.ends_with(b"\x1a") {
        nonprintable -= 1;
    }
    TextStatistics {
        has_windows_ending,
        is_binary: is_binary || printable >> 7 < nonprintable,
    }
}

fn without_carriage_returns(content: &[u8], is_guessed: bool) -> Vec<u8> {
    let mut result = Vec::with_capacity(content.len());
    let mut rest = content;
    while let Some(end) = memchr(b'\r', rest) {
        let is_kept = !is_guessed && rest.get(end + 1) != Some(&b'\n');
        result.extend_from_slice(&rest[..end + usize::from(is_kept)]);
        rest = &rest[end + 1..];
    }
    result.extend_from_slice(rest);
    result
}

impl Conversion {
    pub fn apply(
        self,
        content: Vec<u8>,
        indexed: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        if self.has_ident && Finder::new(b"$Id").find(&content).is_some() {
            return None;
        }
        if self.line_endings == LineEndings::Kept || Finder::new(b"\r\n").find(&content).is_none() {
            return Some(content);
        }
        let is_guessed = self.line_endings == LineEndings::Guessed;
        if is_guessed {
            if statistics(&content).is_binary {
                return Some(content);
            }
            let indexed = statistics(&indexed()?);
            if indexed.has_windows_ending && !indexed.is_binary {
                return Some(content);
            }
        }
        Some(without_carriage_returns(&content, is_guessed))
    }
}

impl<'a> Attributes<'a> {
    pub fn new(
        workdir: &'a Path,
        (config, index, store): (&'a GitConfig, &'a Index<'a>, &'a Store),
        local_file: &Path,
        global_file: Option<&Path>,
        ignore_case: bool,
    ) -> Option<Self> {
        Some(Self {
            workdir,
            config,
            index,
            store,
            ignore_case,
            local: AttributeFile::read(Some(local_file), ignore_case)?,
            global: AttributeFile::read(global_file, ignore_case)?,
            built_in: AttributeFile::parse(BUILT_IN, b"", ignore_case)?,
            folders: Vec::new(),
        })
    }

    fn read_folder(&self, folder: &[u8]) -> Option<AttributeFile> {
        let name = [folder, FILE_NAME.as_bytes()].concat();
        let path = self.workdir.join(OsStr::from_bytes(&name));
        let is_ordinary = path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file());
        let content = match is_ordinary.then(|| read_bytes(&path)).flatten() {
            Some(content) => content,
            None => match self.index.find(&name) {
                Some(entry) => self.store.blob(entry.id)?,
                None => Vec::new(),
            },
        };
        AttributeFile::parse(&content, folder, self.ignore_case)
    }

    fn enter(&mut self, path: &[u8]) -> Option<()> {
        while self
            .folders
            .last()
            .is_some_and(|file| !path.starts_with(&file.folder))
        {
            self.folders.pop();
        }
        if self.folders.is_empty() {
            self.folders.push(self.read_folder(b"")?);
        }
        while let Some(file) = self.folders.last()
            && let start = file.folder.len()
            && let Some(end) = memchr(b'/', &path[start..])
        {
            self.folders.push(self.read_folder(&path[..=start + end])?);
        }
        Some(())
    }

    fn values(&self, path: &[u8]) -> Vec<&Assignment> {
        let files = || {
            std::iter::once(&self.local)
                .chain(self.folders.iter().rev())
                .chain([&self.global, &self.built_in])
        };
        let mut values: Vec<&Assignment> = Vec::new();
        for file in files() {
            for pattern in file.patterns.matches_from_last(&path[file.folder.len()..]) {
                let mut pending: Vec<&Assignment> = file.assignments[pattern].iter().collect();
                while let Some(assignment) = pending.pop() {
                    if values.iter().any(|value| value.name == assignment.name) {
                        continue;
                    }
                    values.push(assignment);
                    if assignment.value == Value::True
                        && let Some(body) =
                            files().find_map(|file| file.macro_body(&assignment.name))
                    {
                        pending.extend(body);
                    }
                }
            }
        }
        values
    }

    pub fn conversion(&mut self, path: &[u8]) -> Option<Conversion> {
        self.enter(path)?;
        let values = self.values(path);
        let value = |name: &str| {
            values
                .iter()
                .find(|value| value.name == name.as_bytes())
                .map_or(&Value::Unspecified, |assignment| &assignment.value)
        };
        if let Value::Text(name) = value("filter") {
            let name = str::from_utf8(name).ok()?;
            if ["clean", "process", "required"]
                .iter()
                .any(|key| self.config.values("filter", Some(name), key).count() > 0)
            {
                return None;
            }
        }
        match value("working-tree-encoding") {
            Value::Unspecified => {}
            Value::Text(name)
                if name.is_empty()
                    || name.eq_ignore_ascii_case(b"utf-8")
                    || name.eq_ignore_ascii_case(b"utf8") => {}
            _ => return None,
        }
        let line_endings = |name| match value(name) {
            Value::True => Some(LineEndings::Normalized),
            Value::False => Some(LineEndings::Kept),
            Value::Text(text) if text == b"input" => Some(LineEndings::Normalized),
            Value::Text(text) if text == b"auto" => Some(LineEndings::Guessed),
            _ => None,
        };
        let has_ending =
            matches!(value("eol"), Value::Text(text) if text == b"lf" || text == b"crlf");
        let line_endings = match line_endings("text").or_else(|| line_endings("crlf")) {
            Some(line_endings) => line_endings,
            None if has_ending => LineEndings::Normalized,
            None if self
                .config
                .string("core", None, "autocrlf")
                .is_some_and(|value| value.eq_ignore_ascii_case("input")) =>
            {
                LineEndings::Guessed
            }
            None if self.config.boolean_or("core", "autocrlf", false)? => LineEndings::Guessed,
            None => LineEndings::Kept,
        };
        Some(Conversion {
            line_endings,
            has_ident: *value("ident") == Value::True,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    use super::{
        Attributes, Conversion, LineEndings, keeps_content, statistics, without_carriage_returns,
    };
    use crate::git_config::GitConfig;
    use crate::git_index;
    use crate::git_objects::Store;
    use crate::testing::{TempDir, git};

    const NAMES: [&str; 10] = [
        "a.txt",
        "a.bin",
        "a.sh",
        "A.TXT",
        "folder/a.txt",
        "folder/a.bin",
        "folder/inner/a.txt",
        "folder/inner/a.sh",
        "other/a.txt",
        "other/inner/a.bin",
    ];

    fn repo(files: &[(&str, &str)]) -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        for (name, content) in files {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap_or(dir.path()))?;
            fs::write(path, content)?;
        }
        Ok(dir)
    }

    fn conversions(path: &Path, config: &str, ignore_case: bool) -> Vec<Option<Conversion>> {
        let content = fs::read(path.join(".git/index")).unwrap_or_default();
        let index = git_index::parse(&content).unwrap_or_default();
        let store = Store::open(path.join(".git/objects")).expect("a store");
        let config = GitConfig::parse(config).expect("a configuration");
        let mut attributes = Attributes::new(
            path,
            (&config, &index, &store),
            &path.join(".git/info/attributes"),
            Some(&path.join("global")),
            ignore_case,
        )
        .expect("attributes");
        NAMES
            .iter()
            .map(|name| attributes.conversion(name.as_bytes()))
            .collect()
    }

    fn assert_matches_git(path: &Path, ignore_case: bool) {
        let setting = format!("core.ignoreCase={ignore_case}");
        let mut arguments = vec![
            "-c",
            &setting,
            "-c",
            "core.attributesFile=global",
            "check-attr",
            "text",
            "ident",
            "--",
        ];
        arguments.extend(NAMES);
        let output = git(path, &arguments).stdout;
        let expected: Vec<Option<Conversion>> = output
            .lines()
            .collect::<Vec<_>>()
            .chunks(2)
            .map(|lines| {
                Some(Conversion {
                    line_endings: match lines[0].rsplit(' ').next() {
                        Some("set" | "input") => LineEndings::Normalized,
                        Some("auto") => LineEndings::Guessed,
                        _ => LineEndings::Kept,
                    },
                    has_ident: lines[1].ends_with(" set"),
                })
            })
            .collect();
        assert_eq!(conversions(path, "", ignore_case), expected, "{output}");
    }

    #[test]
    fn attributes_match_like_git() -> io::Result<()> {
        let dir = repo(&[
            (".git/info/attributes", "/other/inner/** text\n"),
            ("global", "*.sh text=input ident\n*.txt text ident\n"),
            (
                ".gitattributes",
                "\u{feff}# comment\n\n[attr]mine text ident\n[attr] text\n*.bin binary\n*.txt text=auto\n*.txt\tbad+name -text\n!*.txt -text\n*.txt builtin_x -text\n*.sh !ident\r\nfolder/ text\n[attr]other mine\n[attr]loop loop text\n",
            ),
            (
                "folder/.gitattributes",
                "*.bin -binary\n*.txt mine -ident\n[attr]mine -text\n",
            ),
            (
                "folder/inner/.gitattributes",
                "*.txt other\n*.sh loop=1 -text=x\n",
            ),
        ])?;
        assert_matches_git(dir.path(), false);
        assert_matches_git(dir.path(), true);
        Ok(())
    }

    #[test]
    fn deleted_file_is_read_from_the_index() -> io::Result<()> {
        let dir = repo(&[
            (".gitattributes", "*.txt text"),
            ("folder/.gitattributes", "*.txt -text"),
        ])?;
        git(dir.path(), &["add", "."]);
        fs::remove_file(dir.path().join(".gitattributes"))?;
        fs::remove_file(dir.path().join("folder/.gitattributes"))?;
        assert_matches_git(dir.path(), false);
        symlink("missing", dir.path().join(".gitattributes"))?;
        assert_matches_git(dir.path(), false);
        fs::remove_dir_all(dir.path().join(".git/objects"))?;
        fs::create_dir(dir.path().join(".git/objects"))?;
        assert_eq!(conversions(dir.path(), "", false), [None; 10]);
        Ok(())
    }

    #[test]
    fn line_endings_follow_attributes_and_configuration() -> io::Result<()> {
        for (attributes, config, expected) in [
            ("", "", LineEndings::Kept),
            ("", "[core]\nautocrlf = false", LineEndings::Kept),
            ("", "[core]\nautocrlf = true", LineEndings::Guessed),
            ("", "[core]\nautocrlf = Input", LineEndings::Guessed),
            ("a.txt eol=lf", "", LineEndings::Normalized),
            ("a.txt eol=crlf", "", LineEndings::Normalized),
            ("a.txt eol=x", "", LineEndings::Kept),
            ("a.txt text=auto eol=lf", "", LineEndings::Guessed),
            ("a.txt text eol=lf", "", LineEndings::Normalized),
            ("a.txt -text eol=lf", "", LineEndings::Kept),
            ("a.txt text=x crlf", "", LineEndings::Normalized),
            ("a.txt -crlf", "[core]\nautocrlf = true", LineEndings::Kept),
            ("a.txt crlf=input", "", LineEndings::Normalized),
            ("a.txt text=x", "", LineEndings::Kept),
            ("a.txt !text", "", LineEndings::Kept),
        ] {
            let dir = repo(&[(".gitattributes", attributes)])?;
            assert_eq!(
                conversions(dir.path(), config, false)[0],
                Some(Conversion {
                    line_endings: expected,
                    has_ident: false
                }),
                "{attributes} {config}"
            );
        }
        Ok(())
    }

    #[test]
    fn unsupported_attributes_have_no_conversion() -> io::Result<()> {
        for (attributes, config, is_supported) in [
            ("a.txt filter=x", "", true),
            ("a.txt filter=x", "[filter \"x\"]\nsmudge = y", true),
            ("a.txt filter=x", "[filter \"y\"]\nclean = y", true),
            ("a.txt filter", "[filter \"x\"]\nclean = y", true),
            ("a.txt filter=x", "[filter \"x\"]\nclean = y", false),
            ("a.txt filter=x", "[filter \"x\"]\nprocess = y", false),
            ("a.txt filter=x", "[filter \"x\"]\nrequired", false),
            ("a.txt working-tree-encoding=UTF-8", "", true),
            ("a.txt working-tree-encoding=utf8", "", true),
            ("a.txt working-tree-encoding=", "", true),
            ("a.txt working-tree-encoding=UTF-16", "", false),
            ("a.txt working-tree-encoding", "", false),
            ("", "[core]\nautocrlf = maybe", false),
            ("\"a.txt\" text", "", false),
            ("a.txt a\0b", "", false),
            (&"a.txt text ".repeat(300), "", false),
        ] {
            let dir = repo(&[(".gitattributes", attributes)])?;
            assert_eq!(
                conversions(dir.path(), config, false)[0].is_some(),
                is_supported,
                "{attributes} {config}"
            );
        }
        Ok(())
    }

    #[test]
    fn harmless_files_keep_the_content() -> io::Result<()> {
        let dir = TempDir::new()?;
        let path = dir.path().join("attributes");
        assert!(keeps_content(&path));
        for (attributes, is_harmless) in [
            ("*.m diff=objc\n*.png -diff !merge\n", true),
            ("*.m text=auto", false),
            ("*.m -crlf", false),
            ("*.m eol=lf", false),
            ("*.m filter=x", false),
            ("*.m !ident", false),
            ("*.m working-tree-encoding=x", false),
            ("*.m binary", false),
            ("[attr]x -diff", false),
            ("\"*.m\" diff=objc", false),
        ] {
            fs::write(&path, attributes)?;
            assert_eq!(keeps_content(&path), is_harmless, "{attributes}");
        }
        Ok(())
    }

    #[test]
    fn content_is_converted() {
        let convert = |line_endings, has_ident, content: &str, indexed: Option<&str>| {
            Conversion {
                line_endings,
                has_ident,
            }
            .apply(content.as_bytes().to_vec(), || {
                Some(indexed?.as_bytes().to_vec())
            })
            .map(|content| String::from_utf8_lossy(&content).into_owned())
        };
        let windows = "a\r\nb\r\n";
        let unix = "a\nb\n";
        for (line_endings, content, indexed, expected) in [
            (LineEndings::Kept, windows, None, Some(windows)),
            (LineEndings::Normalized, windows, None, Some(unix)),
            (
                LineEndings::Normalized,
                "\ra\r\r\n\r",
                None,
                Some("\ra\r\n\r"),
            ),
            (LineEndings::Guessed, unix, None, Some(unix)),
            (LineEndings::Guessed, windows, None, None),
            (LineEndings::Guessed, windows, Some(unix), Some(unix)),
            (LineEndings::Guessed, windows, Some(windows), Some(windows)),
            (LineEndings::Guessed, windows, Some("\r\n\0"), Some(unix)),
            (LineEndings::Guessed, windows, Some("a\rb"), Some(unix)),
            (LineEndings::Guessed, "a\r\n\r", None, Some("a\r\n\r")),
        ] {
            assert_eq!(
                convert(line_endings, false, content, indexed).as_deref(),
                expected,
                "{line_endings:?} {content:?} {indexed:?}"
            );
        }
        assert_eq!(
            convert(LineEndings::Kept, true, "$Ie$", None).as_deref(),
            Some("$Ie$")
        );
        assert_eq!(convert(LineEndings::Kept, true, "a $Id$", None), None);
    }

    #[test]
    fn binary_content_is_recognized() {
        let printable = "a".repeat(128);
        for (content, is_binary) in [
            (String::new(), false),
            ("a\nb\r\n\t\u{8}\u{c}\u{1b}\u{e9}".to_owned(), false),
            ("a\rb".to_owned(), true),
            (format!("{printable}\0"), true),
            ("\u{1}".to_owned(), true),
            ("\u{7f}".to_owned(), true),
            (format!("{printable}\u{1}"), false),
            (format!("{printable}\u{1}\u{2}"), true),
            ("\u{1a}".to_owned(), false),
        ] {
            assert_eq!(
                statistics(content.as_bytes()).is_binary,
                is_binary,
                "{content:?}"
            );
        }
    }

    #[test]
    fn carriage_returns_are_removed() {
        assert_eq!(without_carriage_returns(b"\ra\r\nb\r", true), b"a\nb");
        assert_eq!(without_carriage_returns(b"\ra\r\nb\r", false), b"\ra\nb\r");
    }
}
