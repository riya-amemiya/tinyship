use haymdall::memchr;
use matchador::{RegexSet, RegexSetBuilder};

const MAX_CONTENT_SIZE: usize = 256 * 1024;
const SET_SIZE: usize = 100;
const NAME_BYTE: &str = r"[^/\x00]";

pub struct PatternSet {
    sets: Vec<RegexSet>,
}

pub fn is_supported(content: &[u8]) -> bool {
    content.len() <= MAX_CONTENT_SIZE && memchr(0, content).is_none()
}

fn push_byte(regex: &mut String, byte: u8, ignore_case: bool) {
    if ignore_case && byte.is_ascii_alphabetic() {
        regex.push('[');
        regex.push(char::from(byte.to_ascii_lowercase()));
        regex.push(char::from(byte.to_ascii_uppercase()));
        regex.push(']');
    } else if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_') {
        regex.push(char::from(byte));
    } else {
        regex.push_str(&format!("\\x{byte:02x}"));
    }
}

fn is_in_named_class(name: &[u8], byte: u8, ignore_case: bool) -> Option<bool> {
    Some(match name {
        b"alnum" => byte.is_ascii_alphanumeric(),
        b"alpha" => byte.is_ascii_alphabetic(),
        b"blank" => matches!(byte, b' ' | b'\t'),
        b"cntrl" => byte.is_ascii_control(),
        b"digit" => byte.is_ascii_digit(),
        b"graph" => byte.is_ascii_graphic(),
        b"lower" => byte.is_ascii_lowercase(),
        b"print" => byte.is_ascii_graphic() || byte == b' ',
        b"punct" => byte.is_ascii_punctuation(),
        b"space" => matches!(byte, b' ' | b'\t' | b'\n' | b'\r'),
        b"upper" => byte.is_ascii_uppercase() || (ignore_case && byte.is_ascii_lowercase()),
        b"xdigit" => byte.is_ascii_hexdigit(),
        _ => return None,
    })
}

fn read_class(pattern: &[u8], ignore_case: bool) -> Option<(String, &[u8])> {
    let (is_negated, mut rest) = match pattern {
        [b'!' | b'^', rest @ ..] => (true, rest),
        _ => (false, pattern),
    };
    let mut members = [false; 256];
    let mut previous = 0;
    let mut is_first = true;
    loop {
        let (&byte, after) = rest.split_first()?;
        rest = after;
        if byte == b']' && !is_first {
            break;
        }
        is_first = false;
        previous = match (byte, rest) {
            (b'\\', _) => {
                let (&escaped, after) = rest.split_first()?;
                rest = after;
                members[usize::from(escaped)] = true;
                escaped
            }
            (b'-', [end, after @ ..]) if previous != 0 && *end != b']' => {
                let (end, after) = match end {
                    b'\\' => after.split_first()?,
                    _ => (end, after),
                };
                rest = after;
                for member in previous..=*end {
                    members[usize::from(member)] = true;
                    if ignore_case {
                        members[usize::from(member.to_ascii_lowercase())] = true;
                    }
                }
                0
            }
            (b'[', [b':', after @ ..]) => {
                let end = memchr(b']', after)?;
                if let Some((b':', name)) = after[..end].split_last() {
                    rest = &after[end + 1..];
                    for (member, is_member) in (0..=255).zip(&mut members) {
                        *is_member |= is_in_named_class(name, member, ignore_case)?;
                    }
                    0
                } else {
                    members[usize::from(byte)] = true;
                    byte
                }
            }
            _ => {
                members[usize::from(byte)] = true;
                byte
            }
        };
    }
    let mut regex = String::from("[");
    let mut start = None;
    for byte in 0..=256 {
        let is_member = u8::try_from(byte).is_ok_and(|byte| {
            let folded = if ignore_case {
                byte.to_ascii_lowercase()
            } else {
                byte
            };
            !matches!(byte, 0 | b'/') && members[usize::from(folded)] != is_negated
        });
        match start {
            None if is_member => start = Some(byte),
            Some(first) if !is_member => {
                regex.push_str(&format!("\\x{first:02x}-\\x{:02x}", byte - 1));
                start = None;
            }
            _ => {}
        }
    }
    if regex.len() == 1 {
        return None;
    }
    regex.push(']');
    Some((regex, rest))
}

pub fn translate(pattern: &[u8], ignore_case: bool) -> Option<String> {
    let (pattern, end) = match pattern.strip_suffix(b"/") {
        Some(pattern) => (pattern, r"\x00\z"),
        None => (pattern, r"\x00?\z"),
    };
    let has_folder = memchr(b'/', pattern).is_some();
    let mut rest = pattern.strip_prefix(b"/").unwrap_or(pattern);
    if rest.is_empty() {
        return None;
    }
    let mut regex = String::from(if has_folder { r"\A" } else { r"(?:\A|/)" });
    let mut is_after_slash = true;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        let was_after_slash = std::mem::replace(&mut is_after_slash, byte == b'/');
        match byte {
            b'*' => {
                let count = rest.iter().take_while(|byte| **byte == b'*').count();
                rest = &rest[count..];
                let is_whole =
                    rest.is_empty() || rest.starts_with(b"/") || rest.starts_with(b"\\/");
                if count == 0 || !has_folder || !was_after_slash || !is_whole {
                    regex.push_str(NAME_BYTE);
                    regex.push('*');
                } else if let Some(after) = rest.strip_prefix(b"/") {
                    regex.push_str("(?:.*/)?");
                    rest = after;
                    is_after_slash = true;
                } else {
                    regex.push_str(".*");
                }
            }
            b'?' => regex.push_str(NAME_BYTE),
            b'[' => {
                let (class, after) = read_class(rest, ignore_case)?;
                regex.push_str(&class);
                rest = after;
            }
            b'\\' => {
                let (&escaped, after) = rest.split_first()?;
                if ignore_case && escaped.is_ascii_uppercase() {
                    return None;
                }
                push_byte(&mut regex, escaped, ignore_case);
                rest = after;
                is_after_slash = escaped == b'/';
            }
            _ => push_byte(&mut regex, byte, ignore_case),
        }
    }
    regex.push_str(end);
    Some(regex)
}

impl PatternSet {
    pub fn new(patterns: &[String]) -> Option<Self> {
        Some(Self {
            sets: patterns
                .chunks(SET_SIZE)
                .map(|patterns| {
                    RegexSetBuilder::new(patterns)
                        .unicode(false)
                        .dot_matches_new_line(true)
                        .build()
                        .ok()
                })
                .collect::<Option<_>>()?,
        })
    }

    pub fn matches_from_last(&self, path: &[u8]) -> impl Iterator<Item = usize> {
        self.sets
            .iter()
            .enumerate()
            .rev()
            .flat_map(|(position, set)| {
                let matches: Vec<usize> = set.matches(path).iter().rev().collect();
                matches
                    .into_iter()
                    .map(move |pattern| position * SET_SIZE + pattern)
            })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;
    use std::io;

    use super::{MAX_CONTENT_SIZE, PatternSet, is_supported, translate};
    use crate::testing::{TempDir, git};

    const FILES: [&str; 26] = [
        "foo",
        "foobar",
        "Bar",
        "a/foo",
        "a/b/foo",
        "a/b/c/foo",
        "a/bc",
        "a/Z",
        "folder/foo/inner",
        "folder/x.log",
        "x.log",
        "x-y",
        "x]y",
        "x[y",
        "x\\y",
        "x:y",
        "x!y",
        "x^y",
        "x y",
        "x\ty",
        "x5y",
        "xGy",
        "xgy",
        "x\u{e9}y",
        "ab*c",
        "end/deep/er/file",
    ];
    const FOLDERS: [&str; 11] = [
        "a",
        "a/b",
        "a/b/c",
        "folder",
        "folder/foo",
        "end",
        "end/deep",
        "end/deep/er",
        "Empty",
        "empty.log",
        "x_y",
    ];
    const PATTERNS: [&str; 101] = [
        "foo",
        "foo/",
        "/foo",
        "/foo/",
        "a/foo",
        "a/",
        "/a/b/",
        "a/b",
        "bar",
        "Bar",
        "*",
        "*/",
        "/*",
        "/*/",
        "*.log",
        "*.log/",
        "f*",
        "*o",
        "*oo*",
        "f*r",
        "?oo",
        "???",
        "a/*",
        "a/*/foo",
        "a/*/*",
        "a/**",
        "a/**/foo",
        "a/**/b",
        "**/foo",
        "**/a/foo",
        "**/b/",
        "/**",
        "**",
        "**/",
        "/**/",
        "***/foo",
        "a/***",
        "a**/foo",
        "a/b**",
        "**foo",
        "a/**\\/foo",
        "a/\\**",
        "end/**/file",
        "end/**/er/**",
        "end/*/file",
        "folder/**/inner",
        "x[!a]y",
        "x[^a]y",
        "x[-]y",
        "x[a-]y",
        "x[]]y",
        "x[]-]y",
        "x[!]]y",
        "x[a-z]y",
        "x[A-Z]y",
        "x[a\\-z]y",
        "x[+--]y",
        "x[z-a]y",
        "x[a-c-g]y",
        "x[0-9a-f]y",
        "x[\\]]y",
        "x[[]y",
        "x[[:]y",
        "x[[:x]y",
        "x[a-\\g]y",
        "x[\\\\]y",
        "x[[:alnum:]]y",
        "x[[:alpha:]]y",
        "x[[:blank:]]y",
        "x[[:cntrl:]]y",
        "x[[:digit:]]y",
        "x[[:graph:]]y",
        "x[[:lower:]]y",
        "x[[:print:]]y",
        "x[[:punct:]]y",
        "x[[:space:]]y",
        "x[[:upper:]]y",
        "x[[:xdigit:]]y",
        "x[![:digit:][:upper:]]y",
        "x[[:digit:]-g]y",
        "x[[:nothing:]]y",
        "x[[::]]y",
        "x[a",
        "x[a-",
        "x[\\",
        "x[a-\\",
        "x[[:alpha:",
        "x[/]y",
        "a[/]foo",
        "a[!x]foo",
        "a?foo",
        "foo\\",
        "\\foo",
        "\\Bar",
        "\\bar",
        "x\\\\y",
        "ab\\*c",
        "x\\ y",
        "x\u{e9}y",
        "x??y",
        "/",
    ];

    fn assert_matches_git(ignore_case: bool) -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        let mut paths = Vec::new();
        for (number, pattern) in PATTERNS.iter().enumerate() {
            let root = dir.path().join(number.to_string());
            for folder in FOLDERS {
                fs::create_dir_all(root.join(folder))?;
            }
            for file in FILES {
                fs::create_dir_all(root.join(file).parent().unwrap_or(&root))?;
                fs::write(root.join(file), "")?;
            }
            fs::write(root.join(".gitignore"), format!("{pattern}\n"))?;
            paths.extend(
                FILES
                    .iter()
                    .chain(&FOLDERS)
                    .map(|path| format!("{number}/{path}")),
            );
        }
        let setting = format!("core.ignoreCase={ignore_case}");
        let mut arguments = vec!["-c", &setting, "-c", "core.quotePath=false", "check-ignore"];
        arguments.extend(paths.iter().map(String::as_str));
        let output = git(dir.path(), &arguments).stdout.replace("\\t", "\t");
        let ignored: HashSet<String> = output
            .lines()
            .map(|line| line.trim_matches('"').replace("\\\\", "\\"))
            .collect();
        for (number, pattern) in PATTERNS.iter().enumerate() {
            let set = PatternSet::new(
                &translate(pattern.as_bytes(), ignore_case)
                    .into_iter()
                    .collect::<Vec<_>>(),
            )
            .expect("a set");
            let is_match = |path: &str, is_folder: bool| {
                let path = format!("{path}{}", if is_folder { "\0" } else { "" });
                set.matches_from_last(path.as_bytes()).next().is_some()
            };
            for path in FILES.iter().chain(&FOLDERS) {
                let is_ignored = is_match(path, FOLDERS.contains(path))
                    || path
                        .match_indices('/')
                        .any(|(end, _)| is_match(&path[..end], true));
                assert_eq!(
                    is_ignored,
                    ignored.contains(&format!("{number}/{path}")),
                    "{pattern} {path}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn patterns_match_like_git() -> io::Result<()> {
        assert_matches_git(false)
    }

    #[test]
    fn patterns_without_case_match_like_git() -> io::Result<()> {
        assert_matches_git(true)
    }

    #[test]
    fn bytes_outside_unicode_are_matched() {
        let set = PatternSet::new(
            &translate(b"x[\x80-\xff]\xfe?", false)
                .into_iter()
                .collect::<Vec<_>>(),
        )
        .expect("a set");
        let is_match = |path: &[u8]| set.matches_from_last(path).next().is_some();
        assert!(is_match(b"x\xff\xfe\xfd"));
        assert!(!is_match(b"x\x7f\xfe\xfd"));
        assert!(!is_match(b"x\xff\xff\xfd"));
        assert!(!is_match(b"x\xff\xfe"));
    }

    #[test]
    fn last_pattern_comes_first() {
        let patterns: Vec<String> = (0..250)
            .filter_map(|number| {
                translate(
                    if number % 100 == 7 {
                        "a".to_owned()
                    } else {
                        format!("{number}")
                    }
                    .as_bytes(),
                    false,
                )
            })
            .collect();
        let set = PatternSet::new(&patterns).expect("a set");
        assert_eq!(
            set.matches_from_last(b"a").collect::<Vec<_>>(),
            [207, 107, 7]
        );
        assert_eq!(set.matches_from_last(b"3").collect::<Vec<_>>(), [3]);
        assert_eq!(set.matches_from_last(b"b").count(), 0);
    }

    #[test]
    fn large_and_binary_files_are_unsupported() {
        assert!(is_supported(&[b'a'; MAX_CONTENT_SIZE]));
        assert!(!is_supported(&[b'a'; MAX_CONTENT_SIZE + 1]));
        assert!(!is_supported(b"a\0b"));
    }

    #[test]
    fn oversized_pattern_is_refused() {
        let pattern = translate(&b"*a?".repeat(400_000), false);
        assert!(PatternSet::new(&pattern.into_iter().collect::<Vec<_>>()).is_none());
    }
}
