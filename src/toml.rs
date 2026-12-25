pub type Table = Vec<(String, Value)>;

const DEPTH_LIMIT: usize = 80;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    String(String),
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Datetime(String),
    Array(Vec<Value>),
    Table(Table),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Implicit,
    Header,
    Dotted,
}

type Entries = Vec<(String, Node)>;

enum Node {
    Value(Value),
    Table(Kind, Entries),
    Tables(Vec<Entries>),
}

struct Parser<'a> {
    rest: &'a str,
}

pub fn parse(input: &str) -> Option<Table> {
    let mut parser = Parser {
        rest: input.strip_prefix('\u{feff}').unwrap_or(input),
    };
    let mut root = Entries::new();
    let mut current = Vec::new();
    loop {
        parser.skip_blank_lines()?;
        if parser.rest.is_empty() {
            return Some(close(root));
        }
        if parser.accept("[[") {
            current = parser.path()?;
            parser.expect("]]")?;
            define_array(&mut root, &current)?;
        } else if parser.accept("[") {
            current = parser.path()?;
            parser.expect("]")?;
            define_table(&mut root, &current)?;
        } else {
            let (path, value) = parser.pair(0)?;
            let table = current
                .iter()
                .try_fold(&mut root, |table, key| child(table, key, Kind::Implicit))?;
            insert(table, &path, value)?;
        }
        parser.end_line()?;
    }
}

pub fn get<'a>(table: &'a Table, key: &str) -> Option<&'a Value> {
    table
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn close(entries: Entries) -> Table {
    entries
        .into_iter()
        .map(|(key, node)| {
            (
                key,
                match node {
                    Node::Value(value) => value,
                    Node::Table(_, entries) => Value::Table(close(entries)),
                    Node::Tables(tables) => Value::Array(
                        tables
                            .into_iter()
                            .map(|entries| Value::Table(close(entries)))
                            .collect(),
                    ),
                },
            )
        })
        .collect()
}

fn position(entries: &Entries, key: &str) -> Option<usize> {
    entries.iter().position(|(name, _)| name == key)
}

fn child<'n>(entries: &'n mut Entries, key: &str, kind: Kind) -> Option<&'n mut Entries> {
    let index = position(entries, key).unwrap_or_else(|| {
        entries.push((key.to_owned(), Node::Table(kind, Entries::new())));
        entries.len() - 1
    });
    match &mut entries[index].1 {
        Node::Table(found, inner) if kind == Kind::Implicit || *found != Kind::Header => {
            Some(inner)
        }
        Node::Tables(tables) if kind == Kind::Implicit => tables.last_mut(),
        _ => None,
    }
}

fn define_table(root: &mut Entries, path: &[String]) -> Option<()> {
    let (key, parents) = path.split_last()?;
    let table = parents
        .iter()
        .try_fold(root, |table, key| child(table, key, Kind::Implicit))?;
    match position(table, key) {
        None => table.push((key.clone(), Node::Table(Kind::Header, Entries::new()))),
        Some(index) => match &mut table[index].1 {
            Node::Table(kind @ Kind::Implicit, _) => *kind = Kind::Header,
            _ => return None,
        },
    }
    Some(())
}

fn define_array(root: &mut Entries, path: &[String]) -> Option<()> {
    let (key, parents) = path.split_last()?;
    let table = parents
        .iter()
        .try_fold(root, |table, key| child(table, key, Kind::Implicit))?;
    match position(table, key) {
        None => table.push((key.clone(), Node::Tables(vec![Entries::new()]))),
        Some(index) => match &mut table[index].1 {
            Node::Tables(tables) => tables.push(Entries::new()),
            _ => return None,
        },
    }
    Some(())
}

fn insert(entries: &mut Entries, path: &[String], value: Value) -> Option<()> {
    let (key, parents) = path.split_last()?;
    let table = parents
        .iter()
        .try_fold(entries, |table, key| child(table, key, Kind::Dotted))?;
    if position(table, key).is_some() {
        return None;
    }
    table.push((key.clone(), Node::Value(value)));
    Some(())
}

fn is_forbidden(character: char) -> bool {
    character.is_ascii_control() && character != '\t'
}

impl<'a> Parser<'a> {
    fn accept(&mut self, expected: &str) -> bool {
        self.rest
            .strip_prefix(expected)
            .map(|rest| self.rest = rest)
            .is_some()
    }

    fn expect(&mut self, expected: &str) -> Option<()> {
        self.accept(expected).then_some(())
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

    fn next(&mut self) -> Option<char> {
        let character = self.rest.chars().next()?;
        self.rest = &self.rest[character.len_utf8()..];
        Some(character)
    }

    fn skip_spaces(&mut self) {
        self.take_while(|character| matches!(character, ' ' | '\t'));
    }

    fn accept_newline(&mut self) -> bool {
        self.accept("\n") || self.accept("\r\n")
    }

    fn skip_comment(&mut self) -> Option<()> {
        self.skip_spaces();
        if self.accept("#") {
            self.take_while(|character| !is_forbidden(character));
            if !self.rest.is_empty()
                && !self.rest.starts_with('\n')
                && !self.rest.starts_with("\r\n")
            {
                return None;
            }
        }
        Some(())
    }

    fn skip_blank_lines(&mut self) -> Option<()> {
        self.skip_comment()?;
        while self.accept_newline() {
            self.skip_comment()?;
        }
        Some(())
    }

    fn end_line(&mut self) -> Option<()> {
        self.skip_comment()?;
        (self.accept_newline() || self.rest.is_empty()).then_some(())
    }

    fn key(&mut self) -> Option<String> {
        if self.accept("\"") {
            return self.basic_string();
        }
        if self.accept("'") {
            return self.literal_string();
        }
        Some(self.take_while(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
        }))
        .filter(|key| !key.is_empty())
        .map(str::to_owned)
    }

    fn path(&mut self) -> Option<Vec<String>> {
        let mut path = Vec::new();
        loop {
            self.skip_spaces();
            path.push(self.key()?);
            self.skip_spaces();
            if !self.accept(".") {
                return Some(path);
            }
        }
    }

    fn pair(&mut self, depth: usize) -> Option<(Vec<String>, Value)> {
        let path = self.path()?;
        self.expect("=")?;
        self.skip_spaces();
        Some((path, self.value(depth)?))
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > DEPTH_LIMIT {
            return None;
        }
        if self.accept("\"\"\"") {
            return self.multiline_basic_string().map(Value::String);
        }
        if self.accept("'''") {
            return self.multiline_literal_string().map(Value::String);
        }
        if self.accept("\"") {
            return self.basic_string().map(Value::String);
        }
        if self.accept("'") {
            return self.literal_string().map(Value::String);
        }
        if self.accept("[") {
            return self.array(depth + 1);
        }
        if self.accept("{") {
            return self.inline_table(depth + 1);
        }
        self.scalar()
    }

    fn array(&mut self, depth: usize) -> Option<Value> {
        let mut values = Vec::new();
        loop {
            self.skip_blank_lines()?;
            if self.accept("]") {
                return Some(Value::Array(values));
            }
            values.push(self.value(depth)?);
            self.skip_blank_lines()?;
            if !self.accept(",") {
                self.expect("]")?;
                return Some(Value::Array(values));
            }
        }
    }

    fn inline_table(&mut self, depth: usize) -> Option<Value> {
        let mut entries = Entries::new();
        loop {
            self.skip_blank_lines()?;
            if self.accept("}") {
                return Some(Value::Table(close(entries)));
            }
            let (path, value) = self.pair(depth)?;
            insert(&mut entries, &path, value)?;
            self.skip_blank_lines()?;
            if !self.accept(",") {
                self.expect("}")?;
                return Some(Value::Table(close(entries)));
            }
        }
    }

    fn literal_string(&mut self) -> Option<String> {
        let text = self.take_while(|character| character != '\'' && !is_forbidden(character));
        self.expect("'")?;
        Some(text.to_owned())
    }

    fn basic_string(&mut self) -> Option<String> {
        let mut text = String::new();
        loop {
            match self.next()? {
                '"' => return Some(text),
                '\\' => text.push(self.escape()?),
                character if is_forbidden(character) => return None,
                character => text.push(character),
            }
        }
    }

    fn escape(&mut self) -> Option<char> {
        let length = match self.next()? {
            'b' => return Some('\u{8}'),
            't' => return Some('\t'),
            'n' => return Some('\n'),
            'f' => return Some('\u{c}'),
            'r' => return Some('\r'),
            'e' => return Some('\u{1b}'),
            '"' => return Some('"'),
            '\\' => return Some('\\'),
            'x' => 2,
            'u' => 4,
            'U' => 8,
            _ => return None,
        };
        let digits = self.rest.get(..length)?;
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        self.rest = &self.rest[length..];
        char::from_u32(u32::from_str_radix(digits, 16).ok()?)
    }

    fn close_multiline(&mut self, quote: char, text: &mut String) {
        for _ in 0..2 {
            if self.rest.starts_with(quote) {
                self.rest = &self.rest[1..];
                text.push(quote);
            }
        }
    }

    fn multiline_literal_string(&mut self) -> Option<String> {
        self.accept_newline();
        let mut text = String::new();
        while !self.accept("'''") {
            if self.accept("\r\n") {
                text.push_str("\r\n");
                continue;
            }
            let character = self.next()?;
            if is_forbidden(character) && character != '\n' {
                return None;
            }
            text.push(character);
        }
        self.close_multiline('\'', &mut text);
        Some(text)
    }

    fn multiline_basic_string(&mut self) -> Option<String> {
        self.accept_newline();
        let mut text = String::new();
        while !self.accept("\"\"\"") {
            if self.accept("\r\n") {
                text.push_str("\r\n");
                continue;
            }
            match self.next()? {
                '\\' if self
                    .rest
                    .trim_start_matches([' ', '\t'])
                    .starts_with(['\n', '\r']) =>
                {
                    self.skip_spaces();
                    if !self.accept_newline() {
                        return None;
                    }
                    self.skip_spaces();
                    while self.accept_newline() {
                        self.skip_spaces();
                    }
                }
                '\\' => text.push(self.escape()?),
                character if is_forbidden(character) && character != '\n' => return None,
                character => text.push(character),
            }
        }
        self.close_multiline('"', &mut text);
        Some(text)
    }

    fn scalar(&mut self) -> Option<Value> {
        let is_scalar = |character: char| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '+' | '-' | '.' | ':')
        };
        let text = self.take_while(is_scalar);
        if is_date(text) {
            let time = self
                .rest
                .strip_prefix(' ')
                .filter(|rest| rest.starts_with(|next: char| next.is_ascii_digit()));
            let Some(time) = time else {
                return Some(Value::Datetime(text.to_owned()));
            };
            self.rest = time;
            let time = self.take_while(is_scalar);
            return is_time_with_offset(time).then(|| Value::Datetime(format!("{text}T{time}")));
        }
        match text {
            "true" => return Some(Value::Boolean(true)),
            "false" => return Some(Value::Boolean(false)),
            _ => {}
        }
        if is_time(text)
            || (text.get(..10).is_some_and(is_date)
                && text
                    .get(10..)
                    .and_then(|time| time.strip_prefix(['T', 't']))
                    .is_some_and(is_time_with_offset))
        {
            return Some(Value::Datetime(text.to_owned()));
        }
        integer(text)
            .map(Value::Integer)
            .or_else(|| float(text).map(Value::Float))
    }
}

fn in_range(text: &str, length: usize, range: std::ops::RangeInclusive<u32>) -> bool {
    text.len() == length
        && text.bytes().all(|digit| digit.is_ascii_digit())
        && text.parse().is_ok_and(|number| range.contains(&number))
}

fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    matches!(parts[..], [year, month, day]
        if in_range(year, 4, 0..=9999) && in_range(month, 2, 1..=12) && in_range(day, 2, 1..=31))
}

fn is_time(text: &str) -> bool {
    let parts: Vec<&str> = text.split(':').collect();
    let (hour, minute, second) = match parts[..] {
        [hour, minute] => (hour, minute, "00"),
        [hour, minute, second] => (hour, minute, second),
        _ => return false,
    };
    let (second, fraction) = second.split_once('.').unwrap_or((second, "0"));
    in_range(hour, 2, 0..=23)
        && in_range(minute, 2, 0..=59)
        && in_range(second, 2, 0..=60)
        && !fraction.is_empty()
        && fraction.bytes().all(|digit| digit.is_ascii_digit())
}

fn is_time_with_offset(text: &str) -> bool {
    if let Some(time) = text.strip_suffix(['Z', 'z']) {
        return is_time(time);
    }
    text.split_once(['+', '-']).map_or_else(
        || is_time(text),
        |(time, offset)| {
            is_time(time)
                && offset.split_once(':').is_some_and(|(hour, minute)| {
                    in_range(hour, 2, 0..=23) && in_range(minute, 2, 0..=59)
                })
        },
    )
}

fn digits(text: &str, radix: u32) -> Option<String> {
    text.split('_')
        .all(|part| !part.is_empty() && part.chars().all(|digit| digit.is_digit(radix)))
        .then(|| text.replace('_', ""))
}

fn decimal_digits(text: &str) -> Option<String> {
    digits(text, 10).filter(|digits| digits.len() == 1 || !digits.starts_with('0'))
}

fn integer(text: &str) -> Option<i64> {
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(number) = text.strip_prefix(prefix) {
            return i64::from_str_radix(&digits(number, radix)?, radix).ok();
        }
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let sign = if text.starts_with('-') { "-" } else { "" };
    format!("{sign}{}", decimal_digits(unsigned)?).parse().ok()
}

fn float(text: &str) -> Option<f64> {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let sign = if text.starts_with('-') { -1.0 } else { 1.0 };
    match unsigned {
        "inf" => return Some(sign * f64::INFINITY),
        "nan" => return Some(f64::NAN),
        _ if !unsigned.contains(['.', 'e', 'E']) => return None,
        _ => {}
    }
    let (mantissa, exponent) = unsigned
        .split_once(['e', 'E'])
        .map_or((unsigned, None), |(mantissa, exponent)| {
            (mantissa, Some(exponent))
        });
    let (whole, fraction) = mantissa
        .split_once('.')
        .map_or((mantissa, None), |(whole, fraction)| {
            (whole, Some(fraction))
        });
    let whole = decimal_digits(whole)?;
    let fraction = fraction.map_or(Some("0".to_owned()), |fraction| digits(fraction, 10))?;
    let exponent = exponent.map_or(Some("0".to_owned()), |exponent| {
        let magnitude = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        let sign = if exponent.starts_with('-') { "-" } else { "" };
        digits(magnitude, 10).map(|digits| format!("{sign}{digits}"))
    })?;
    format!("{whole}.{fraction}e{exponent}")
        .parse()
        .ok()
        .map(|number: f64| sign * number)
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Boolean(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_integer(&self) -> Option<i64> {
        match self {
            Self::Integer(number) => Some(*number),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }

    pub fn as_table(&self) -> Option<&Table> {
        match self {
            Self::Table(table) => Some(table),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        get(self.as_table()?, key)
    }
}

#[cfg(test)]
mod tests {
    use super::{Value, parse};

    fn value(text: &str) -> Option<Value> {
        parse(&format!("a = {text}")).map(|table| table[0].1.clone())
    }

    fn string(text: &str) -> Value {
        Value::String(text.to_owned())
    }

    fn table(entries: &[(&str, Value)]) -> Value {
        Value::Table(
            entries
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    }

    #[test]
    fn empty_document_is_an_empty_table() {
        assert_eq!(parse("\u{feff}# comment\r\n\n"), Some(Vec::new()));
    }

    #[test]
    fn keys_keep_their_order() {
        assert_eq!(
            parse("b = 1\na = 2 # x\n\"c d\" = 3\n'e' = 4").map(Value::Table),
            Some(table(&[
                ("b", Value::Integer(1)),
                ("a", Value::Integer(2)),
                ("c d", Value::Integer(3)),
                ("e", Value::Integer(4))
            ]))
        );
    }

    #[test]
    fn dotted_keys_build_tables() {
        assert_eq!(
            parse("a . b = 1\na.\"c\" = 2").map(Value::Table),
            Some(table(&[(
                "a",
                table(&[("b", Value::Integer(1)), ("c", Value::Integer(2))])
            )]))
        );
    }

    #[test]
    fn headers_open_tables() {
        assert_eq!(
            parse("[a.b]\nx = 1\n[a]\ny = 2").map(Value::Table),
            Some(table(&[(
                "a",
                table(&[
                    ("b", table(&[("x", Value::Integer(1))])),
                    ("y", Value::Integer(2))
                ])
            )]))
        );
    }

    #[test]
    fn double_headers_append_tables() {
        assert_eq!(
            parse("[[a]]\nx = 1\n[a.b]\ny = 2\n[[a]]\nx = 3").map(Value::Table),
            Some(table(&[(
                "a",
                Value::Array(vec![
                    table(&[
                        ("x", Value::Integer(1)),
                        ("b", table(&[("y", Value::Integer(2))]))
                    ]),
                    table(&[("x", Value::Integer(3))])
                ])
            )]))
        );
    }

    #[test]
    fn redefinitions_are_invalid() {
        for document in [
            "a = 1\na = 2",
            "[a]\n[a]",
            "a.b = 1\n[a]",
            "a = 1\n[a.b]",
            "a = [1]\n[[a]]",
            "[a]\n[[a]]",
            "[[a]]\n[a]",
            "[a.b]\nx = 1\n[a]\nb.y = 2",
            "a = { b = 1 }\na.c = 2",
            "a = { b = 1, b = 2 }",
        ] {
            assert_eq!(parse(document), None, "{document}");
        }
    }

    #[test]
    fn malformed_lines_are_invalid() {
        for document in [
            "a",
            "a =",
            "= 1",
            "a = 1 b = 2",
            "[a",
            "[a] b",
            "[[a]",
            "a. = 1",
            "# \u{1}",
            "a = [1 2]",
            "a = {b = 1",
            "a = \"x",
            "a = 'x\n'",
            "a = \"x\n\"",
        ] {
            assert_eq!(parse(document), None, "{document}");
        }
    }

    #[test]
    fn basic_string_expands_escapes() {
        assert_eq!(
            value(r#""\b\t\n\f\r\e\"\\\x41\u00e9\U0001F680""#),
            Some(string("\u{8}\t\n\u{c}\r\u{1b}\"\\A\u{e9}\u{1f680}"))
        );
    }

    #[test]
    fn invalid_escapes_are_rejected() {
        for text in [r#""\q""#, r#""\u12""#, r#""\ud800""#, r#""\x+1""#] {
            assert_eq!(value(text), None, "{text}");
        }
    }

    #[test]
    fn literal_string_keeps_backslashes() {
        assert_eq!(value(r"'\n'"), Some(string(r"\n")));
    }

    #[test]
    fn multiline_basic_string_joins_continued_lines() {
        assert_eq!(
            value("\"\"\"\na\\\n\n   b\n\"c\"\"\"\"\""),
            Some(string("ab\n\"c\"\""))
        );
    }

    #[test]
    fn multiline_basic_string_keeps_carriage_returns() {
        assert_eq!(value("\"\"\"\r\na\r\nb\"\"\""), Some(string("a\r\nb")));
    }

    #[test]
    fn multiline_literal_string_keeps_everything() {
        assert_eq!(value("'''\na\\\r\n'b''''"), Some(string("a\\\r\n'b'")));
    }

    #[test]
    fn multiline_strings_reject_controls() {
        for text in [
            "\"\"\"\u{1}\"\"\"",
            "'''\u{1}'''",
            "\"\"\"a\\ \r\"\"\"",
            "'''a",
        ] {
            assert_eq!(value(text), None, "{text:?}");
        }
    }

    #[test]
    fn integers_accept_every_radix() {
        for (text, number) in [
            ("+1_000", 1000),
            ("-7", -7),
            ("0", 0),
            ("0xFF", 255),
            ("0o17", 15),
            ("0b101", 5),
            ("-9223372036854775808", i64::MIN),
        ] {
            assert_eq!(value(text), Some(Value::Integer(number)), "{text}");
        }
    }

    #[test]
    fn floats_accept_fractions_and_exponents() {
        for (text, number) in [
            ("1.5", 1.5),
            ("-0.25", -0.25),
            ("1e3", 1000.0),
            ("2.5E-1", 0.25),
            ("inf", f64::INFINITY),
            ("-inf", f64::NEG_INFINITY),
        ] {
            assert_eq!(value(text), Some(Value::Float(number)), "{text}");
        }
    }

    #[test]
    fn not_a_number_is_a_float() {
        assert!(matches!(value("nan"), Some(Value::Float(number)) if number.is_nan()));
    }

    #[test]
    fn malformed_numbers_are_invalid() {
        for text in [
            "01",
            "1__0",
            "_1",
            "1.",
            ".5",
            "1e",
            "0x",
            "9223372036854775808",
            "yes",
        ] {
            assert_eq!(value(text), None, "{text}");
        }
    }

    #[test]
    fn booleans_are_parsed() {
        assert_eq!(
            value("[true, false]"),
            Some(Value::Array(vec![
                Value::Boolean(true),
                Value::Boolean(false)
            ]))
        );
    }

    #[test]
    fn datetimes_are_kept_as_text() {
        for (text, expected) in [
            ("1979-05-27T07:32:00Z", "1979-05-27T07:32:00Z"),
            ("1979-05-27 07:32:00.5-07:00", "1979-05-27T07:32:00.5-07:00"),
            ("1979-05-27", "1979-05-27"),
            ("07:32", "07:32"),
        ] {
            assert_eq!(
                value(text),
                Some(Value::Datetime(expected.to_owned())),
                "{text}"
            );
        }
    }

    #[test]
    fn malformed_datetimes_are_invalid() {
        for text in [
            "1979-13-27",
            "1979-05-27 25:00:00",
            "07:32:00.",
            "1979-05-27T07:32+1",
        ] {
            assert_eq!(value(text), None, "{text}");
        }
    }

    #[test]
    fn arrays_span_lines() {
        assert_eq!(
            value("[ # x\n 1,\n 'b' , # y\n]"),
            Some(Value::Array(vec![Value::Integer(1), string("b")]))
        );
    }

    #[test]
    fn inline_tables_span_lines() {
        assert_eq!(
            value("{ b.c = 1,\n d = {} , }"),
            Some(table(&[
                ("b", table(&[("c", Value::Integer(1))])),
                ("d", table(&[]))
            ]))
        );
    }

    #[test]
    fn deep_nesting_is_invalid() {
        assert_eq!(value(&"[".repeat(100_000)), None);
    }

    #[test]
    fn accessors_reject_other_types() {
        let number = Value::Integer(1);
        assert_eq!(number.as_integer(), Some(1));
        assert_eq!(number.as_str(), None);
        assert_eq!(number.as_bool(), None);
        assert_eq!(number.as_array(), None);
        assert_eq!(number.as_table(), None);
        assert_eq!(number.get("a"), None);
        assert_eq!(string("a").as_integer(), None);
    }
}
