use std::sync::{Arc, OnceLock};

use crate::git_patterns::{PatternSet, is_supported, translate};

pub const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";

pub struct Rules {
    content: Vec<u8>,
    folder_length: usize,
    ignore_case: bool,
    parent: Option<Arc<Rules>>,
    compiled: OnceLock<Option<Compiled>>,
}

struct Compiled {
    patterns: PatternSet,
    is_negated: Vec<bool>,
}

fn trim_end(line: &[u8]) -> &[u8] {
    if !line.ends_with(b" ") {
        return line;
    }
    let mut end = None;
    let mut position = 0;
    while let Some(byte) = line.get(position) {
        match byte {
            b' ' => end = end.or(Some(position)),
            b'\\' => {
                end = None;
                position += 1;
            }
            _ => end = None,
        }
        position += 1;
    }
    &line[..end.unwrap_or(line.len())]
}

fn compile(content: &[u8], ignore_case: bool) -> Option<Compiled> {
    if !is_supported(content) {
        return None;
    }
    let (patterns, is_negated): (Vec<String>, Vec<bool>) = content
        .strip_prefix(BYTE_ORDER_MARK)
        .unwrap_or(content)
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.starts_with(b"#"))
        .filter_map(|line| {
            let line = trim_end(line.strip_suffix(b"\r").unwrap_or(line));
            let pattern = line.strip_prefix(b"!");
            Some((
                translate(pattern.unwrap_or(line), ignore_case)?,
                pattern.is_some(),
            ))
        })
        .unzip();
    Some(Compiled {
        patterns: PatternSet::new(&patterns)?,
        is_negated,
    })
}

impl Rules {
    pub fn new(
        content: Vec<u8>,
        folder_length: usize,
        ignore_case: bool,
        parent: Option<Arc<Self>>,
    ) -> Self {
        Self {
            content,
            folder_length,
            ignore_case,
            parent,
            compiled: OnceLock::new(),
        }
    }

    pub fn is_ignored(&self, path: &[u8]) -> Option<bool> {
        let compiled = self
            .compiled
            .get_or_init(|| compile(&self.content, self.ignore_case))
            .as_ref()?;
        match compiled
            .patterns
            .matches_from_last(&path[self.folder_length..])
            .next()
        {
            Some(pattern) => Some(!compiled.is_negated[pattern]),
            None => self
                .parent
                .as_ref()
                .map_or(Some(false), |parent| parent.is_ignored(path)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::sync::Arc;

    use super::{Rules, trim_end};
    use crate::testing::{TempDir, git};

    #[test]
    fn rules_match_like_git() -> io::Result<()> {
        let global = "global\nboth\n";
        let excluded = "excluded\n!both\n";
        let root = "\u{feff}first\n#comment\n\\#sharp\n!\n\n\r\ncarriage\r\nspaces   \nkept\\ \n*.log\n!keep.log\n\\!bang\nfolder/deep.txt\nagain\n!again\nlast";
        let nested = "!*.log\nexcluded.txt\n/anchored\n!excluded\n";
        let names = [
            "again",
            "anchored",
            "!bang",
            "both",
            "carriage",
            "#comment",
            "deep.txt",
            "excluded",
            "excluded.txt",
            "first",
            "global",
            "keep.log",
            "kept ",
            "last",
            "other",
            "#sharp",
            "spaces",
            "x.log",
        ];
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        let paths: Vec<String> = ["", "folder/", "folder/inner/"]
            .iter()
            .flat_map(|folder| names.iter().map(move |name| format!("{folder}{name}")))
            .collect();
        fs::create_dir_all(dir.path().join("folder/inner"))?;
        for path in &paths {
            fs::write(dir.path().join(path), "")?;
        }
        fs::write(dir.path().join(".git/global"), global)?;
        fs::write(dir.path().join(".git/info/exclude"), excluded)?;
        fs::write(dir.path().join(".gitignore"), root)?;
        fs::write(dir.path().join("folder/.gitignore"), nested)?;
        let mut arguments = vec![
            "-c",
            "core.excludesFile=.git/global",
            "check-ignore",
            "--no-index",
            "--",
        ];
        arguments.extend(paths.iter().map(String::as_str));
        let output = git(dir.path(), &arguments).stdout;
        let rules = |content: &str, length, parent| {
            Arc::new(Rules::new(
                content.as_bytes().to_vec(),
                length,
                false,
                parent,
            ))
        };
        let global = rules(global, 0, None);
        let excluded = rules(excluded, 0, Some(global));
        let root = rules(root, 0, Some(excluded));
        let nested = rules(nested, "folder/".len(), Some(Arc::clone(&root)));
        let ignored: Vec<&str> = paths
            .iter()
            .filter(|path| {
                let rules = if path.starts_with("folder/") {
                    &nested
                } else {
                    &root
                };
                rules.is_ignored(path.as_bytes()) == Some(true)
            })
            .map(String::as_str)
            .collect();
        assert_eq!(ignored, output.lines().collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn case_is_ignored_on_request() {
        for (ignore_case, expected) in [(false, false), (true, true)] {
            let rules = Rules::new(b"Name\n".to_vec(), 0, ignore_case, None);
            assert_eq!(rules.is_ignored(b"nAME"), Some(expected));
        }
    }

    #[test]
    fn unsupported_content_has_no_answer() {
        let rules = Arc::new(Rules::new(b"a\0b\n".to_vec(), 0, false, None));
        assert_eq!(rules.is_ignored(b"a"), None);
        let nested = Rules::new(b"b".to_vec(), 0, false, Some(rules));
        assert_eq!(nested.is_ignored(b"b"), Some(true));
        assert_eq!(nested.is_ignored(b"a"), None);
    }

    #[test]
    fn unescaped_spaces_are_trimmed() {
        for (line, expected) in [
            ("a", "a"),
            ("a b", "a b"),
            ("a b  ", "a b"),
            ("  ", ""),
            ("a\\ ", "a\\ "),
            ("a\\  ", "a\\ "),
            ("a \\\\ ", "a \\\\"),
            ("a \\b ", "a \\b"),
        ] {
            assert_eq!(trim_end(line.as_bytes()), expected.as_bytes(), "{line}");
        }
    }
}
