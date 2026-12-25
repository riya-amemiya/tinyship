use std::cell::RefCell;
use std::rc::Rc;

use crate::segment::Segment;
use crate::style::{Palette, Style};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Format(String),
    Segments(Vec<Segment>),
    Invalid,
}

pub struct Format<'a> {
    elements: Vec<Element<'a>>,
}

enum Element<'a> {
    Text(String),
    Variable(&'a str),
    Group {
        content: Vec<Element<'a>>,
        style: Vec<StylePart<'a>>,
    },
    Conditional(Vec<Element<'a>>),
}

enum StylePart<'a> {
    Text(&'a str),
    Variable(&'a str),
}

struct Parser<'a> {
    rest: &'a str,
}

fn is_special(character: char) -> bool {
    matches!(character, '[' | ']' | '(' | ')' | '\\' | '$')
}

impl<'a> Parser<'a> {
    fn accept(&mut self, expected: char) -> Option<()> {
        self.rest = self.rest.strip_prefix(expected)?;
        Some(())
    }

    fn take_until(&mut self, stop: impl Fn(char) -> bool) -> &'a str {
        let (taken, rest) = self
            .rest
            .split_at(self.rest.find(stop).unwrap_or(self.rest.len()));
        self.rest = rest;
        taken
    }

    fn elements(&mut self) -> Option<Vec<Element<'a>>> {
        let mut elements = Vec::new();
        while let Some(character) = self.rest.chars().next() {
            elements.push(match character {
                ']' | ')' => break,
                '$' => Element::Variable(self.variable()?),
                '[' => self.group()?,
                '(' => {
                    self.accept('(')?;
                    let content = self.elements()?;
                    self.accept(')')?;
                    Element::Conditional(content)
                }
                _ => Element::Text(self.text()?),
            });
        }
        Some(elements)
    }

    fn text(&mut self) -> Option<String> {
        let mut text = String::new();
        loop {
            text.push_str(self.take_until(is_special));
            if self.accept('\\').is_none() {
                return Some(text);
            }
            let escaped = self.rest.chars().next().filter(|next| is_special(*next))?;
            self.accept(escaped)?;
            text.push(escaped);
        }
    }

    fn variable(&mut self) -> Option<&'a str> {
        self.accept('$')?;
        let name = if self.accept('{').is_some() {
            let name = self.take_until(|next| is_special(next) || matches!(next, '{' | '}'));
            self.accept('}')?;
            name
        } else if self.rest.starts_with(|next: char| next.is_ascii_digit()) {
            ""
        } else {
            self.take_until(|next| !next.is_ascii_alphanumeric() && next != '_')
        };
        Some(name).filter(|name| !name.is_empty())
    }

    fn group(&mut self) -> Option<Element<'a>> {
        self.accept('[')?;
        let content = self.elements()?;
        self.accept(']')?;
        self.accept('(')?;
        let mut style = Vec::new();
        while self.accept(')').is_none() {
            style.push(if self.rest.starts_with('$') {
                StylePart::Variable(self.variable()?)
            } else {
                StylePart::Text(Some(self.take_until(is_special)).filter(|text| !text.is_empty())?)
            });
        }
        Some(Element::Group { content, style })
    }
}

pub fn parse(format: &str) -> Option<Format<'_>> {
    let mut parser = Parser { rest: format };
    let elements = parser.elements()?;
    parser.rest.is_empty().then_some(Format { elements })
}

fn variables<'a>(elements: &[Element<'a>]) -> Vec<&'a str> {
    elements
        .iter()
        .flat_map(|element| match element {
            Element::Text(_) => Vec::new(),
            Element::Variable(name) => vec![*name],
            Element::Group { content, .. } | Element::Conditional(content) => variables(content),
        })
        .collect()
}

struct Renderer<'v> {
    palette: &'v Palette,
    values: &'v dyn Fn(&str) -> Option<Value>,
    styles: &'v dyn Fn(&str) -> Option<String>,
    cache: RefCell<Vec<(String, Option<Rc<Value>>)>>,
}

impl Renderer<'_> {
    fn value(&self, name: &str, is_nested: bool) -> Option<Rc<Value>> {
        let cached = self
            .cache
            .borrow()
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone());
        cached
            .unwrap_or_else(|| {
                let value = (self.values)(name).map(Rc::new);
                self.cache
                    .borrow_mut()
                    .push((name.to_owned(), value.clone()));
                value
            })
            .filter(|value| !is_nested || !matches!(**value, Value::Format(_)))
    }

    fn style(&self, parts: &[StylePart]) -> Option<Style> {
        let text: String = parts
            .iter()
            .map(|part| match part {
                StylePart::Text(text) => (*text).to_owned(),
                StylePart::Variable(name) => (self.styles)(name).unwrap_or_default(),
            })
            .collect();
        Style::parse(&text, self.palette)
    }

    fn has_content(&self, elements: &[Element], is_nested: bool) -> bool {
        variables(elements).into_iter().any(|name| {
            self.value(name, is_nested)
                .is_some_and(|value| match &*value {
                    Value::Text(text) => !text.is_empty(),
                    Value::Format(format) => {
                        parse(format).is_some_and(|format| self.has_content(&format.elements, true))
                    }
                    Value::Segments(segments) => {
                        segments.iter().any(|segment| !segment.value().is_empty())
                    }
                    Value::Invalid => false,
                })
        })
    }

    fn render(
        &self,
        elements: &[Element],
        style: Option<Style>,
        is_nested: bool,
    ) -> Option<Vec<Segment>> {
        let segments: Option<Vec<Vec<Segment>>> = elements
            .iter()
            .map(|element| match element {
                Element::Text(text) => Some(Segment::text(style, text)),
                Element::Variable(name) => match self.value(name, is_nested) {
                    None => Some(Vec::new()),
                    Some(value) => self.render_value(&value, style),
                },
                Element::Group { content, style } if content.is_empty() => {
                    Some(Segment::text(self.style(style), ""))
                }
                Element::Group { content, style } => {
                    self.render(content, self.style(style), is_nested)
                }
                Element::Conditional(content) if self.has_content(content, is_nested) => {
                    self.render(content, style, is_nested)
                }
                Element::Conditional(_) => Some(Vec::new()),
            })
            .collect();
        Some(segments?.concat())
    }

    fn render_value(&self, value: &Value, style: Option<Style>) -> Option<Vec<Segment>> {
        match value {
            Value::Text(text) => Some(Segment::untrusted(style, text)),
            Value::Format(format) => self.render(&parse(format)?.elements, style, true),
            Value::Segments(segments) => Some(
                segments
                    .iter()
                    .cloned()
                    .map(|mut segment| {
                        segment.set_style_if_empty(style);
                        segment
                    })
                    .collect(),
            ),
            Value::Invalid => None,
        }
    }
}

impl<'a> Format<'a> {
    pub fn variables(&self) -> Vec<&'a str> {
        variables(&self.elements)
    }

    pub fn render(
        &self,
        palette: &Palette,
        values: &dyn Fn(&str) -> Option<Value>,
        styles: &dyn Fn(&str) -> Option<String>,
    ) -> Option<Vec<Segment>> {
        Renderer {
            palette,
            values,
            styles,
            cache: RefCell::default(),
        }
        .render(&self.elements, None, false)
    }
}

pub fn render(
    format: &str,
    palette: &Palette,
    values: &dyn Fn(&str) -> Option<Value>,
    styles: &dyn Fn(&str) -> Option<String>,
) -> Option<Vec<Segment>> {
    parse(format)?.render(palette, values, styles)
}

pub fn styled(
    format: &str,
    style: &str,
    palette: &Palette,
    values: &dyn Fn(&str) -> Option<String>,
) -> Value {
    render(
        format,
        palette,
        &|variable| values(variable).map(Value::Text),
        &|variable| (variable == "style").then(|| style.to_owned()),
    )
    .map_or(Value::Invalid, Value::Segments)
}

pub fn text(
    format: &str,
    palette: &Palette,
    values: &dyn Fn(&str) -> Option<String>,
) -> Option<Value> {
    render(
        format,
        palette,
        &|variable| values(variable).map(Value::Text),
        &|_| None,
    )
    .map(Value::Segments)
}

pub fn count(format: &str, palette: &Palette, count: usize) -> Option<Value> {
    if count == 0 {
        return None;
    }
    text(format, palette, &|variable| {
        (variable == "count").then(|| count.to_string())
    })
}

pub fn symbol(format: &str, palette: &Palette) -> Option<Value> {
    text(format, palette, &|_| None)
}

pub fn plain(format: &str, values: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    Some(
        render(
            format,
            &[],
            &|variable| values(variable).map(Value::Text),
            &|_| None,
        )?
        .iter()
        .map(Segment::value)
        .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{Value, count, parse, plain, render, styled, symbol, text};
    use crate::context::Shell;
    use crate::paint::paint;

    fn painted(format: &str, values: &[(&str, Value)]) -> Option<String> {
        render(
            format,
            &[],
            &|variable| {
                values
                    .iter()
                    .find(|(name, _)| *name == variable)
                    .map(|(_, value)| value.clone())
            },
            &|variable| (variable == "style").then(|| "red".to_owned()),
        )
        .map(|segments| paint(&segments, Shell::Unknown))
    }

    fn plain_text(value: &str) -> Value {
        Value::Text(value.to_owned())
    }

    #[test]
    fn escaped_characters_are_text() {
        assert_eq!(
            painted(r"\[\]\(\)\\\$ {}", &[]).as_deref(),
            Some(r"[]()\$ {}")
        );
    }

    #[test]
    fn unknown_escape_is_invalid() {
        assert!(parse(r"\a").is_none());
    }

    #[test]
    fn trailing_escape_is_invalid() {
        assert!(parse(r"a\").is_none());
    }

    #[test]
    fn unbalanced_brackets_are_invalid() {
        for format in ["[a", "[a]", "[a](red", "(a", "a)", "a]", "[a] (red)"] {
            assert!(parse(format).is_none(), "{format}");
        }
    }

    #[test]
    fn invalid_variables_are_rejected() {
        for format in ["$", "$1", "${}", "${a", "${a$b}", "$ a"] {
            assert!(parse(format).is_none(), "{format}");
        }
    }

    #[test]
    fn style_does_not_accept_brackets() {
        assert!(parse(r"[a](re\$d)").is_none());
    }

    #[test]
    fn scoped_variable_accepts_punctuation() {
        assert_eq!(
            parse("${env_var.A:b}$c_1-").map(|format| format.variables()),
            Some(vec!["env_var.A:b", "c_1"])
        );
    }

    #[test]
    fn variables_include_nested_ones() {
        assert_eq!(
            parse("$a[$b($c)](bold $d)").map(|format| format.variables()),
            Some(vec!["a", "b", "c"])
        );
    }

    #[test]
    fn missing_variable_renders_nothing() {
        assert_eq!(painted("a${b}c", &[]).as_deref(), Some("ac"));
    }

    #[test]
    fn group_uses_its_style_variable() {
        assert_eq!(
            painted("[$a](bold $style)", &[("a", plain_text("x"))]).as_deref(),
            Some("\x1b[1;31mx\x1b[0m")
        );
    }

    #[test]
    fn nested_group_replaces_the_style() {
        assert_eq!(
            painted("[a[b](blue)c](red)", &[]).as_deref(),
            Some("\x1b[31ma\x1b[34mb\x1b[31mc\x1b[0m")
        );
    }

    #[test]
    fn unparsable_group_style_removes_the_outer_style() {
        assert_eq!(
            painted("[a[b](nope)](red)", &[]).as_deref(),
            Some("\x1b[31ma\x1b[0mb")
        );
    }

    #[test]
    fn empty_group_keeps_its_colors_for_the_next_one() {
        assert_eq!(
            painted("[](red)[a](bg:prev_fg)", &[]).as_deref(),
            Some("\x1b[31m\x1b[0m\x1b[41ma\x1b[0m")
        );
    }

    #[test]
    fn conditional_shows_with_one_value() {
        assert_eq!(
            painted("($a-$b)", &[("b", plain_text("x"))]).as_deref(),
            Some("-x")
        );
    }

    #[test]
    fn conditional_hides_without_values() {
        assert_eq!(
            painted("a( $b)(text)", &[("b", plain_text(""))]).as_deref(),
            Some("a")
        );
    }

    #[test]
    fn conditional_ignores_text_of_a_nested_format() {
        assert_eq!(
            painted("($symbol)", &[("symbol", Value::Format("x ".to_owned()))]).as_deref(),
            Some("")
        );
    }

    #[test]
    fn conditional_counts_values_of_a_nested_format() {
        assert_eq!(
            painted(
                "($all)",
                &[
                    ("all", Value::Format("<$a>".to_owned())),
                    ("a", plain_text("x"))
                ]
            )
            .as_deref(),
            Some("<x>")
        );
    }

    #[test]
    fn conditional_counts_segments() {
        assert_eq!(
            painted("($a)", &[("a", styled("x", "", &[], &|_| None))]).as_deref(),
            Some("x")
        );
    }

    #[test]
    fn conditional_hides_empty_segments() {
        assert_eq!(
            painted("($a!)", &[("a", Value::Segments(Vec::new()))]).as_deref(),
            Some("")
        );
    }

    #[test]
    fn conditional_hides_an_invalid_value() {
        assert_eq!(
            painted("($a!)", &[("a", Value::Invalid)]).as_deref(),
            Some("")
        );
    }

    #[test]
    fn nested_format_does_not_expand_formats() {
        assert_eq!(
            painted("$a", &[("a", Value::Format("x$a".to_owned()))]).as_deref(),
            Some("x")
        );
    }

    #[test]
    fn invalid_nested_format_fails() {
        assert_eq!(painted("$a", &[("a", Value::Format("[".to_owned()))]), None);
    }

    #[test]
    fn invalid_value_fails() {
        assert_eq!(painted("$a", &[("a", Value::Invalid)]), None);
    }

    #[test]
    fn segments_take_the_outer_style_when_missing() {
        assert_eq!(
            painted(
                "[$a](red)",
                &[("a", styled("x[y](blue)", "", &[], &|_| None))]
            )
            .as_deref(),
            Some("\x1b[31mx\x1b[34my\x1b[0m")
        );
    }

    #[test]
    fn each_variable_is_evaluated_once() {
        let calls = Cell::new(0);
        assert!(
            render(
                "$a($a)$a",
                &[],
                &|_| {
                    calls.set(calls.get() + 1);
                    Some(plain_text("x"))
                },
                &|_| None
            )
            .is_some()
        );
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn styled_uses_its_style() {
        assert_eq!(
            painted(
                "$a",
                &[("a", styled("[x]($style)", "blue", &[], &|_| None))]
            )
            .as_deref(),
            Some("\x1b[34mx\x1b[0m")
        );
    }

    #[test]
    fn styled_reports_an_invalid_format() {
        assert_eq!(styled("[", "", &[], &|_| None), Value::Invalid);
    }

    #[test]
    fn text_drops_an_invalid_format() {
        assert_eq!(text("[", &[], &|_| None), None);
    }

    #[test]
    fn zero_count_is_missing() {
        assert_eq!(count("+$count", &[], 0), None);
    }

    #[test]
    fn count_shows_its_number() {
        assert_eq!(
            count("+$count", &[], 2)
                .and_then(|value| painted("$a", &[("a", value)]))
                .as_deref(),
            Some("+2")
        );
    }

    #[test]
    fn empty_symbol_has_no_segment() {
        assert_eq!(symbol("", &[]), Some(Value::Segments(Vec::new())));
    }

    #[test]
    fn plain_joins_the_values() {
        assert_eq!(
            plain("v${raw}!", &|variable| (variable == "raw")
                .then(|| "1.2".to_owned()))
            .as_deref(),
            Some("v1.2!")
        );
    }

    #[test]
    fn plain_rejects_an_invalid_format() {
        assert_eq!(plain("$", &|_| None), None);
    }
}
