const DEPTH_LIMIT: usize = 127;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

struct Parser<'a> {
    rest: &'a str,
}

pub fn parse_jsonc(input: &str) -> Option<Value> {
    Parser {
        rest: input.strip_prefix('\u{feff}').unwrap_or(input),
    }
    .document()
}

impl<'a> Parser<'a> {
    fn accept(&mut self, expected: &str) -> bool {
        self.rest
            .strip_prefix(expected)
            .map(|rest| self.rest = rest)
            .is_some()
    }

    fn next(&mut self) -> Option<char> {
        let character = self.rest.chars().next()?;
        self.rest = &self.rest[character.len_utf8()..];
        Some(character)
    }

    fn take_while(&mut self, accepts: impl Fn(char) -> bool) -> &'a str {
        let end = self
            .rest
            .find(|character| !accepts(character))
            .unwrap_or(self.rest.len());
        let (taken, rest) = self.rest.split_at(end);
        self.rest = rest;
        taken
    }

    fn skip_blank(&mut self) -> Option<()> {
        loop {
            self.take_while(|character| matches!(character, ' ' | '\t' | '\n' | '\r'));
            if self.accept("//") {
                self.take_while(|character| character != '\n');
            } else if self.accept("/*") {
                self.rest = self.rest.split_once("*/")?.1;
            } else {
                return Some(());
            }
        }
    }

    fn document(mut self) -> Option<Value> {
        self.skip_blank()?;
        let value = self.value(0)?;
        self.skip_blank()?;
        self.rest.is_empty().then_some(value)
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > DEPTH_LIMIT {
            return None;
        }
        for (word, value) in [
            ("null", Value::Null),
            ("true", Value::Bool(true)),
            ("false", Value::Bool(false)),
        ] {
            if self.accept(word) {
                return Some(value);
            }
        }
        if self.accept("[") {
            return self.array(depth + 1);
        }
        if self.accept("{") {
            return self.object(depth + 1);
        }
        self.string()
            .map(Value::String)
            .or_else(|| self.number().map(Value::Number))
    }

    fn ends(&mut self, end: &str) -> Option<bool> {
        self.skip_blank()?;
        if self.accept(end) {
            return Some(true);
        }
        self.accept(",");
        self.skip_blank()?;
        Some(self.accept(end))
    }

    fn array(&mut self, depth: usize) -> Option<Value> {
        let mut values = Vec::new();
        self.skip_blank()?;
        if self.accept("]") {
            return Some(Value::Array(values));
        }
        loop {
            values.push(self.value(depth)?);
            if self.ends("]")? {
                return Some(Value::Array(values));
            }
        }
    }

    fn object(&mut self, depth: usize) -> Option<Value> {
        let mut entries: Vec<(String, Value)> = Vec::new();
        self.skip_blank()?;
        if self.accept("}") {
            return Some(Value::Object(entries));
        }
        loop {
            let key = self.string().or_else(|| {
                Some(self.take_while(|character| {
                    character.is_alphanumeric() || matches!(character, '_' | '-' | '$')
                }))
                .filter(|key| !key.is_empty())
                .map(str::to_owned)
            })?;
            self.skip_blank()?;
            self.accept(":").then_some(())?;
            self.skip_blank()?;
            let value = self.value(depth)?;
            match entries.iter_mut().find(|(name, _)| *name == key) {
                Some(entry) => entry.1 = value,
                None => entries.push((key, value)),
            }
            if self.ends("}")? {
                return Some(Value::Object(entries));
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        let quote = if self.accept("\"") {
            '"'
        } else if self.accept("'") {
            '\''
        } else {
            return None;
        };
        let mut text = String::new();
        loop {
            match self.next()? {
                character if character == quote => return Some(text),
                '\\' => text.push(self.escape()?),
                character if character < ' ' => return None,
                character => text.push(character),
            }
        }
    }

    fn escape(&mut self) -> Option<char> {
        Some(match self.next()? {
            'b' => '\u{8}',
            'f' => '\u{c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            character @ ('"' | '\\' | '/' | '\'') => character,
            'u' => {
                let first = self.code_unit()?;
                if !(0xd800..0xdc00).contains(&first) {
                    return char::from_u32(first);
                }
                self.accept("\\u").then_some(())?;
                let second = self
                    .code_unit()
                    .filter(|unit| (0xdc00..0xe000).contains(unit))?;
                char::from_u32(0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00))?
            }
            _ => return None,
        })
    }

    fn code_unit(&mut self) -> Option<u32> {
        let digits = self
            .rest
            .get(..4)
            .filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()))?;
        self.rest = &self.rest[4..];
        u32::from_str_radix(digits, 16).ok()
    }

    fn number(&mut self) -> Option<String> {
        let start = self.rest;
        self.accept("-");
        let whole = self.take_while(|digit| digit.is_ascii_digit());
        if whole.is_empty() || (whole.len() > 1 && whole.starts_with('0')) {
            return None;
        }
        if self.accept(".") && self.take_while(|digit| digit.is_ascii_digit()).is_empty() {
            return None;
        }
        if self.accept("e") || self.accept("E") {
            let _ = self.accept("+") || self.accept("-");
            if self.take_while(|digit| digit.is_ascii_digit()).is_empty() {
                return None;
            }
        }
        Some(start[..start.len() - self.rest.len()].to_owned())
    }
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Value, parse_jsonc};

    #[test]
    fn nested_values_are_parsed() {
        let value =
            parse_jsonc(r#" { "a" : [ 1, -2.5e+3, null, 0E1 ], "b": { "c": true }, "d": "x" } "#);
        assert_eq!(
            value.as_ref().and_then(|value| value.get("a")),
            Some(&Value::Array(vec![
                Value::Number("1".to_owned()),
                Value::Number("-2.5e+3".to_owned()),
                Value::Null,
                Value::Number("0E1".to_owned())
            ]))
        );
        assert_eq!(
            value.as_ref().and_then(|value| value.get("b")?.get("c")),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            value.as_ref().and_then(|value| value.get("d")?.as_str()),
            Some("x")
        );
        assert_eq!(value.as_ref().and_then(|value| value.get("e")), None);
    }

    #[test]
    fn empty_collections_are_parsed() {
        assert_eq!(parse_jsonc("[ ]"), Some(Value::Array(Vec::new())));
        assert_eq!(parse_jsonc("{ }"), Some(Value::Object(Vec::new())));
    }

    #[test]
    fn accessors_reject_other_types() {
        assert_eq!(Value::Null.as_str(), None);
        assert_eq!(Value::Null.get("a"), None);
    }

    #[test]
    fn last_duplicate_wins() {
        assert_eq!(
            parse_jsonc(r#"{"a":1,"a":false}"#),
            Some(Value::Object(vec![("a".to_owned(), Value::Bool(false))]))
        );
    }

    #[test]
    fn escapes_are_expanded() {
        assert_eq!(
            parse_jsonc(r#""\b\f\n\r\t\"\\\/\'\u00e9\ud83d\ude80""#),
            Some(Value::String(
                "\u{8}\u{c}\n\r\t\"\\/'\u{e9}\u{1f680}".to_owned()
            ))
        );
    }

    #[test]
    fn malformed_documents_are_rejected() {
        for document in [
            "",
            "{",
            "[1",
            "[1,,2]",
            "{:1}",
            "{a 1}",
            "{a:}",
            "-",
            "01",
            "1.",
            "1e",
            "\"x",
            "\"\n\"",
            "\"\\q\"",
            "\"\\u00g0\"",
            "\"\\udc00\"",
            "\"\\ud800x\"",
            "\"\\ud800\\u0041\"",
            "1 2",
            "{} /* x",
        ] {
            assert_eq!(parse_jsonc(document), None, "{document}");
        }
    }

    #[test]
    fn deep_nesting_is_rejected() {
        assert_eq!(parse_jsonc(&"[".repeat(100_000)), None);
    }

    #[test]
    fn comments_and_missing_commas_are_accepted() {
        assert_eq!(
            parse_jsonc("\u{feff}// x\n{ /* y */ a: 'z', \"b\": [1 2,], }"),
            Some(Value::Object(vec![
                ("a".to_owned(), Value::String("z".to_owned())),
                (
                    "b".to_owned(),
                    Value::Array(vec![
                        Value::Number("1".to_owned()),
                        Value::Number("2".to_owned())
                    ])
                )
            ]))
        );
    }
}
