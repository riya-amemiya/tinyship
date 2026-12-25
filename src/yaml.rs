use crate::json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Field {
    Missing,
    Null,
    Text(String),
    Other,
}

fn indentation(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn without_comment(text: &str) -> &str {
    let end = text
        .char_indices()
        .find(|(index, character)| {
            *character == '#' && (*index == 0 || text[..*index].ends_with([' ', '\t']))
        })
        .map_or(text.len(), |(index, _)| index);
    text[..end].trim()
}

fn quoted(text: &str) -> Option<(String, &str)> {
    let quote = text
        .chars()
        .next()
        .filter(|first| matches!(first, '"' | '\''))?;
    let mut characters = text[1..].chars();
    let mut value = String::new();
    loop {
        match characters.next()? {
            '\'' if quote == '\'' && characters.as_str().starts_with('\'') => {
                characters.next();
                value.push('\'');
            }
            character if character == quote => return Some((value, characters.as_str())),
            '\\' if quote == '"' => value.push(match characters.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '0' => '\0',
                'e' => '\u{1b}',
                escape @ ('x' | 'u' | 'U') => {
                    let length = match escape {
                        'x' => 2,
                        'u' => 4,
                        _ => 8,
                    };
                    let digits = characters.as_str().get(..length)?;
                    characters = characters.as_str()[length..].chars();
                    char::from_u32(u32::from_str_radix(digits, 16).ok()?)?
                }
                character @ ('"' | '\\' | '/' | ' ') => character,
                _ => return None,
            }),
            character => value.push(character),
        }
    }
}

fn split_key(line: &str) -> Option<(String, &str)> {
    if let Some((key, rest)) = quoted(line) {
        return Some((key, rest.trim_start().strip_prefix(':')?));
    }
    let end = line
        .match_indices(':')
        .find(|(index, _)| {
            line[index + 1..].is_empty() || line[index + 1..].starts_with([' ', '\t'])
        })?
        .0;
    Some((line[..end].trim_end().to_owned(), &line[end + 1..]))
}

fn scalar(text: &str) -> Option<Field> {
    if let Some((value, rest)) = quoted(text) {
        return without_comment(rest)
            .is_empty()
            .then_some(Field::Text(value));
    }
    let text = without_comment(text);
    Some(match text.chars().next() {
        None => Field::Null,
        Some('"' | '\'' | '@' | '`' | '%') => return None,
        Some('[' | '{' | '&' | '*' | '!' | '|' | '>') => Field::Other,
        Some(_) if matches!(text, "~" | "null" | "Null" | "NULL") => Field::Null,
        Some(_) => Field::Text(text.to_owned()),
    })
}

fn json_field(value: &json::Value, path: &[&str]) -> Field {
    match (path, value) {
        ([], json::Value::Null) => Field::Null,
        ([], json::Value::String(text) | json::Value::Number(text)) => Field::Text(text.clone()),
        ([], _) => Field::Other,
        ([key, rest @ ..], _) => value
            .get(key)
            .map_or(Field::Missing, |value| json_field(value, rest)),
    }
}

fn block_field(lines: &[&str], path: &[&str]) -> Option<Field> {
    let Some((key, rest)) = path.split_first() else {
        return Some(Field::Other);
    };
    let Some(indent) = lines.first().map(|line| indentation(line)) else {
        return Some(Field::Missing);
    };
    let mut found = Field::Missing;
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if indentation(line) != indent {
            return None;
        }
        let start = index + 1;
        index = start
            + lines[start..]
                .iter()
                .take_while(|line| {
                    indentation(line) > indent
                        || (indentation(line) == indent && line.trim_start().starts_with("- "))
                })
                .count();
        let (name, value) = split_key(line.trim_start())?;
        if name != *key {
            continue;
        }
        if found != Field::Missing {
            return None;
        }
        let nested = &lines[start..index];
        found = match scalar(value.trim_start())? {
            Field::Null if !nested.is_empty() => block_field(nested, rest)?,
            Field::Text(first) if rest.is_empty() => Field::Text(
                std::iter::once(first.as_str())
                    .chain(nested.iter().map(|line| without_comment(line)))
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            _ if !rest.is_empty() => Field::Missing,
            value => value,
        };
    }
    Some(found)
}

pub fn field(input: &str, path: &[&str]) -> Option<Field> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let lines: Vec<&str> = input
        .lines()
        .filter(|line| !without_comment(line).is_empty() && !line.starts_with('%'))
        .skip_while(|line| line.trim_end() == "---")
        .take_while(|line| !matches!(line.trim_end(), "---" | "..."))
        .collect();
    if lines
        .first()
        .is_some_and(|line| line.trim_start().starts_with('{'))
    {
        return Some(json_field(&json::parse_jsonc(&lines.join("\n"))?, path));
    }
    block_field(&lines, path)
}

#[cfg(test)]
mod tests {
    use super::{Field, field};

    fn text(value: &str) -> Option<Field> {
        Some(Field::Text(value.to_owned()))
    }

    #[test]
    fn plain_value_is_read() {
        assert_eq!(field("a: 1\nb: x y # z\n", &["b"]), text("x y"));
        assert_eq!(field("---\nb: http://x/#y", &["b"]), text("http://x/#y"));
    }

    #[test]
    fn quoted_values_are_read() {
        assert_eq!(field("'a': 'it''s' # x", &["a"]), text("it's"));
        assert_eq!(
            field(r#""a": "\x41\n\"\\\u00e9""#, &["a"]),
            text("A\n\"\\\u{e9}")
        );
    }

    #[test]
    fn nested_value_is_read() {
        assert_eq!(field("a:\n  b: 1\n  c: 2\nd: 3", &["a", "c"]), text("2"));
        assert_eq!(field("a:\n  b: 1", &["a"]), Some(Field::Other));
        assert_eq!(field("a: 1", &["a", "b"]), Some(Field::Missing));
    }

    #[test]
    fn lists_are_skipped() {
        assert_eq!(field("a:\n- x: 1\n- y\nb: 2", &["b"]), text("2"));
        assert_eq!(field("a: [1, 2]\nb: 2", &["a"]), Some(Field::Other));
    }

    #[test]
    fn block_text_is_skipped() {
        assert_eq!(field("a: |\n  b: 1\nb: 2", &["b"]), text("2"));
    }

    #[test]
    fn continued_plain_value_is_folded() {
        assert_eq!(field("a: x\n  y\nb: 1", &["a"]), text("x y"));
    }

    #[test]
    fn empty_value_is_null() {
        assert_eq!(field("a:\nb: 1", &["a"]), Some(Field::Null));
        assert_eq!(field("a: ~", &["a"]), Some(Field::Null));
    }

    #[test]
    fn missing_value_is_missing() {
        assert_eq!(field("", &["a"]), Some(Field::Missing));
        assert_eq!(field("b: 1", &["a"]), Some(Field::Missing));
    }

    #[test]
    fn flow_document_is_read() {
        assert_eq!(field("{\"a\": {\"b\": 1.0}}", &["a", "b"]), text("1.0"));
        assert_eq!(field("{\"a\": null}", &["a"]), Some(Field::Null));
        assert_eq!(field("{\"a\": []}", &["a"]), Some(Field::Other));
        assert_eq!(field("{}", &["a"]), Some(Field::Missing));
    }

    #[test]
    fn malformed_documents_are_rejected() {
        for document in [
            "x",
            "a: 1\n b: 2\nc",
            "a: \"x",
            "a: 'x' y",
            "a: 1\na: 2",
            "a: @x",
            "{",
        ] {
            assert_eq!(field(document, &["a"]), None, "{document}");
        }
    }
}
