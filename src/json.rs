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
    is_relaxed: bool,
}

pub fn parse(input: &str) -> Option<Value> {
    Parser {
        rest: input,
        is_relaxed: false,
    }
    .document()
}

pub fn parse_jsonc(input: &str) -> Option<Value> {
    Parser {
        rest: input.strip_prefix('\u{feff}').unwrap_or(input),
        is_relaxed: true,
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
            if self.is_relaxed && self.accept("//") {
                self.take_while(|character| character != '\n');
            } else if self.is_relaxed && self.accept("/*") {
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

    fn separator(&mut self, end: &str) -> Option<bool> {
        self.skip_blank()?;
        if self.accept(end) {
            return Some(true);
        }
        let has_comma = self.accept(",");
        self.skip_blank()?;
        if self.is_relaxed && self.accept(end) {
            return Some(true);
        }
        (has_comma || self.is_relaxed).then_some(false)
    }

    fn array(&mut self, depth: usize) -> Option<Value> {
        let mut values = Vec::new();
        self.skip_blank()?;
        if self.accept("]") {
            return Some(Value::Array(values));
        }
        loop {
            values.push(self.value(depth)?);
            if self.separator("]")? {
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
                .filter(|key| self.is_relaxed && !key.is_empty())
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
            if self.separator("}")? {
                return Some(Value::Object(entries));
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        let quote = if self.accept("\"") {
            '"'
        } else if self.is_relaxed && self.accept("'") {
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
            character @ ('"' | '\\' | '/') => character,
            '\'' if self.is_relaxed => '\'',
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
        self.as_object()?
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Self::Object(entries) => Some(entries),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Value, parse, parse_jsonc};

    #[test]
    fn nested_values_are_parsed() {
        let value = parse(r#" { "a" : [ 1, -2.5e+3, null ], "b": { "c": true }, "d": "x" } "#);
        assert_eq!(
            value.as_ref().and_then(|value| value.get("a")),
            Some(&Value::Array(vec![
                Value::Number("1".to_owned()),
                Value::Number("-2.5e+3".to_owned()),
                Value::Null
            ]))
        );
        assert_eq!(
            value
                .as_ref()
                .and_then(|value| value.get("b")?.get("c")?.as_bool()),
            Some(true)
        );
        assert_eq!(
            value.as_ref().and_then(|value| value.get("d")?.as_str()),
            Some("x")
        );
    }

    #[test]
    fn accessors_reject_other_types() {
        assert_eq!(Value::Null.as_str(), None);
        assert_eq!(Value::Null.as_bool(), None);
        assert_eq!(Value::Null.get("a"), None);
    }

    #[test]
    fn last_duplicate_wins() {
        assert_eq!(
            parse(r#"{"a":1,"a":false}"#).and_then(|value| value.get("a")?.as_bool()),
            Some(false)
        );
    }

    #[test]
    fn escapes_are_expanded() {
        assert_eq!(
            parse(r#""\b\f\n\r\t\"\\\/\u00e9\ud83d\ude80""#),
            Some(Value::String(
                "\u{8}\u{c}\n\r\t\"\\/\u{e9}\u{1f680}".to_owned()
            ))
        );
    }

    #[test]
    fn malformed_documents_are_rejected() {
        for document in [
            "",
            "{",
            "[1,]",
            "{\"a\":1,}",
            "{a:1}",
            "[1 2]",
            "01",
            "1.",
            "1e",
            "\"\n\"",
            "\"\\q\"",
            "\"\\ud800x\"",
            "'a'",
            "1 2",
            "// x\n1",
        ] {
            assert_eq!(parse(document), None, "{document}");
        }
    }

    #[test]
    fn deep_nesting_is_rejected() {
        assert_eq!(parse(&"[".repeat(100_000)), None);
    }

    #[test]
    fn relaxed_documents_accept_comments_and_commas() {
        assert_eq!(
            parse_jsonc("// x\n{ /* y */ a: 'z', \"b\": [1 2,], }")
                .and_then(|value| value.get("a")?.as_str().map(str::to_owned))
                .as_deref(),
            Some("z")
        );
        assert_eq!(parse_jsonc("{} /* x"), None);
    }
}
