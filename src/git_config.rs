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

impl GitConfig {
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

    fn find(&self, section: &str, subsection: Option<&str>, key: &str) -> Option<&Entry> {
        self.entries.iter().rev().find(|entry| {
            entry.section == section
                && entry.subsection.as_deref() == subsection
                && entry.key == key
        })
    }

    pub fn string(&self, section: &str, subsection: Option<&str>, key: &str) -> Option<&str> {
        self.find(section, subsection, key)?.value.as_deref()
    }

    pub fn boolean(&self, section: &str, subsection: Option<&str>, key: &str) -> Option<bool> {
        let Some(value) = &self.find(section, subsection, key)?.value else {
            return Some(true);
        };
        match value.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" => Some(true),
            "false" | "no" | "off" | "" => Some(false),
            number => number.parse::<i64>().ok().map(|number| number != 0),
        }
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
    use super::GitConfig;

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
    fn subsections_are_sorted_and_unique() {
        assert_eq!(
            GitConfig::parse("[r \"b\"]\nx = 1\ny = 1\n[r \"a\"]\nx = 1")
                .unwrap_or_default()
                .subsections("r"),
            ["a", "b"]
        );
    }
}
