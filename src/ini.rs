type Section = (Option<String>, Vec<(String, String)>);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ini {
    sections: Vec<Section>,
}

struct Parser<'a> {
    rest: &'a str,
    has_escapes: bool,
}

pub fn parse(input: &str) -> Option<Ini> {
    Parser {
        rest: input.strip_prefix('\u{feff}').unwrap_or(input),
        has_escapes: true,
    }
    .document()
}

pub fn parse_without_escapes(input: &str) -> Option<Ini> {
    Parser {
        rest: input.strip_prefix('\u{feff}').unwrap_or(input),
        has_escapes: false,
    }
    .document()
}

impl Parser<'_> {
    fn next(&mut self) -> Option<char> {
        let character = self.rest.chars().next()?;
        self.rest = &self.rest[character.len_utf8()..];
        Some(character)
    }

    fn escape(&mut self, text: &mut String) -> Option<()> {
        text.push(match self.next()? {
            '0' => '\0',
            'a' => '\u{7}',
            'b' => '\u{8}',
            't' => '\t',
            'r' => '\r',
            'n' => '\n',
            '\n' => return Some(()),
            'x' => {
                let digits = self.rest.get(..4)?;
                self.rest = &self.rest[4..];
                char::from_u32(u32::from_str_radix(digits, 16).ok()?)?
            }
            character => character,
        });
        Some(())
    }

    fn until(&mut self, ends: &[char], accepts_end: bool) -> Option<String> {
        let mut text = String::new();
        loop {
            let Some(character) = self.rest.chars().next() else {
                return accepts_end.then_some(text);
            };
            if ends.contains(&character) {
                return Some(text);
            }
            self.next();
            if character == '\\' && self.has_escapes {
                self.escape(&mut text)?;
            } else {
                text.push(character);
            }
        }
    }

    fn value(&mut self) -> Option<String> {
        self.rest = self
            .rest
            .trim_start_matches(|character: char| character.is_whitespace() && character != '\n');
        let quote = self
            .rest
            .chars()
            .next()
            .filter(|first| matches!(first, '"' | '\''));
        let mut text = String::new();
        if let Some(quote) = quote {
            self.next();
            text = self.until(&[quote], false)?;
            self.next();
        }
        text.push_str(self.until(&['\n'], true)?.trim_end());
        Some(text)
    }

    fn document(mut self) -> Option<Ini> {
        let mut sections: Vec<Section> = vec![(None, Vec::new())];
        loop {
            self.rest = self.rest.trim_start();
            match self.rest.chars().next() {
                None => return Some(Ini { sections }),
                Some(';' | '#') => {
                    self.rest = self.rest.split_once('\n').map_or("", |(_, rest)| rest);
                }
                Some('[') => {
                    self.next();
                    sections.push((
                        Some(self.until(&[']'], false)?.trim().to_owned()),
                        Vec::new(),
                    ));
                    self.next();
                }
                Some('=' | ':') => return None,
                Some(_) => {
                    let key = self.until(&['=', ':'], false)?.trim().to_owned();
                    self.next();
                    let value = self.value()?;
                    sections.last_mut()?.1.push((key, value));
                }
            }
        }
    }
}

impl Ini {
    pub fn has_section(&self, section: &str) -> bool {
        self.sections
            .iter()
            .any(|(name, _)| name.as_deref() == Some(section))
    }

    pub fn get(&self, section: Option<&str>, key: &str) -> Option<&str> {
        self.sections
            .iter()
            .find(|(name, _)| name.as_deref() == section)?
            .1
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::{Ini, parse, parse_without_escapes};

    fn get(ini: Option<Ini>, section: Option<&str>, key: &str) -> Option<String> {
        ini?.get(section, key).map(str::to_owned)
    }

    #[test]
    fn values_belong_to_their_section() {
        let document = "a = 0\n; x\n[ core ]\na = 1 \nb: 2\n# y\n[other]\na=3";
        assert_eq!(get(parse(document), None, "a").as_deref(), Some("0"));
        assert_eq!(
            get(parse(document), Some("core"), "a").as_deref(),
            Some("1")
        );
        assert_eq!(
            get(parse(document), Some("core"), "b").as_deref(),
            Some("2")
        );
        assert_eq!(
            get(parse(document), Some("other"), "a").as_deref(),
            Some("3")
        );
        assert_eq!(get(parse(document), Some("missing"), "a"), None);
    }

    #[test]
    fn section_without_values_exists() {
        let ini = parse("a = 0\n[core]\n[other]\na = 1").expect("valid INI");
        assert!(ini.has_section("core"));
        assert!(ini.has_section("other"));
        assert!(!ini.has_section("missing"));
        assert!(!ini.has_section(""));
    }

    #[test]
    fn first_value_wins() {
        assert_eq!(get(parse("a=1\na=2"), None, "a").as_deref(), Some("1"));
    }

    #[test]
    fn empty_value_stays_on_its_line() {
        assert_eq!(get(parse("a =\nb = 1"), None, "a").as_deref(), Some(""));
        assert_eq!(get(parse("a ="), None, "a").as_deref(), Some(""));
    }

    #[test]
    fn quotes_are_removed() {
        assert_eq!(
            get(parse("a = \" x \" y "), None, "a").as_deref(),
            Some(" x  y")
        );
        assert_eq!(get(parse("a = 'x'"), None, "a").as_deref(), Some("x"));
    }

    #[test]
    fn escapes_are_expanded_on_request() {
        assert_eq!(
            get(parse("a = \\0\\a\\b\\t\\r\\n\\x0041\\q\\\nz"), None, "a").as_deref(),
            Some("\0\u{7}\u{8}\t\r\nAqz")
        );
        assert_eq!(
            get(parse_without_escapes("a = C:\\new"), None, "a").as_deref(),
            Some("C:\\new")
        );
    }

    #[test]
    fn malformed_documents_are_rejected() {
        for document in ["a", "[a", "= 1", "a = \"x", "a = \\xzzzz"] {
            assert_eq!(parse(document), None, "{document}");
        }
    }
}
