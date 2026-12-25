#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event<'a> {
    Start(&'a str),
    End(&'a str),
    Empty(&'a str),
    Text(&'a str),
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

pub struct Reader<'a> {
    rest: &'a str,
    trim_text: bool,
    open: Vec<&'a str>,
}

impl<'a> Reader<'a> {
    pub fn new(input: &'a str, trim_text: bool) -> Self {
        Self {
            rest: input.strip_prefix('\u{feff}').unwrap_or(input),
            trim_text,
            open: Vec::new(),
        }
    }

    fn tag(&mut self) -> Option<Event<'a>> {
        for (start, end) in [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")] {
            if let Some(rest) = self.rest.strip_prefix(start) {
                self.rest = rest.split_once(end)?.1;
                return Some(Event::Other);
            }
        }
        let mut quote = None;
        let mut depth = 0;
        let end = self.rest.find(|character| match (quote, character) {
            (Some(open), _) => {
                if open == character {
                    quote = None;
                }
                false
            }
            (None, '"' | '\'') => {
                quote = Some(character);
                false
            }
            (None, '<') => {
                depth += 1;
                false
            }
            (None, '>') => {
                depth -= 1;
                depth == 0 || !self.rest.starts_with("<!")
            }
            _ => false,
        })?;
        let content = &self.rest[1..end];
        self.rest = &self.rest[end + 1..];
        if content.starts_with('!') {
            return Some(Event::Other);
        }
        if let Some(name) = content.strip_prefix('/') {
            let name = name.trim_end();
            return (self.open.pop()? == name).then_some(Event::End(name));
        }
        let (content, is_empty) = content
            .strip_suffix('/')
            .map_or((content, false), |content| (content, true));
        let name = content
            .split(|character: char| character.is_ascii_whitespace())
            .next()?;
        if is_empty {
            return Some(Event::Empty(name));
        }
        self.open.push(name);
        Some(Event::Start(name))
    }
}

impl<'a> Iterator for Reader<'a> {
    type Item = Result<Event<'a>, Malformed>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.trim_text {
            self.rest = self.rest.trim_start();
        }
        if self.rest.is_empty() {
            return None;
        }
        if self.rest.starts_with('<') {
            let event = self.tag();
            if event.is_none() {
                self.rest = "";
            }
            return Some(event.ok_or(Malformed));
        }
        if self.rest.starts_with('&') {
            self.rest = self.rest.split_once(';').map_or("", |(_, rest)| rest);
            return Some(Ok(Event::Other));
        }
        let end = self.rest.find(['<', '&']).unwrap_or(self.rest.len());
        let (text, rest) = self.rest.split_at(end);
        self.rest = rest;
        Some(Ok(Event::Text(if self.trim_text {
            text.trim_end()
        } else {
            text
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::{Event, Malformed, Reader};

    fn events(input: &str) -> Vec<Result<Event<'_>, Malformed>> {
        Reader::new(input, true).collect()
    }

    #[test]
    fn elements_and_text_are_read() {
        assert_eq!(
            events("<?xml version='1'?>\n<a x=\"1>2\">\n <b/> t <!-- c --></a >"),
            [
                Ok(Event::Other),
                Ok(Event::Start("a")),
                Ok(Event::Empty("b")),
                Ok(Event::Text("t")),
                Ok(Event::Other),
                Ok(Event::End("a"))
            ]
        );
    }

    #[test]
    fn untrimmed_text_keeps_whitespace() {
        assert_eq!(
            Reader::new("<a> t </a>", false).nth(1),
            Some(Ok(Event::Text(" t ")))
        );
    }

    #[test]
    fn declarations_are_skipped() {
        assert_eq!(
            events("<!DOCTYPE a [<!ENTITY b 'c'>]><![CDATA[<x>]]>"),
            [Ok(Event::Other), Ok(Event::Other)]
        );
    }

    #[test]
    fn references_split_text() {
        assert_eq!(
            events("x&amp;y"),
            [Ok(Event::Text("x")), Ok(Event::Other), Ok(Event::Text("y"))]
        );
    }

    #[test]
    fn malformed_markup_ends_the_events() {
        for document in ["<a", "</a>", "<!-- x"] {
            assert_eq!(events(document), [Err(Malformed)], "{document}");
        }
        assert_eq!(events("<a></b>x"), [Ok(Event::Start("a")), Err(Malformed)]);
    }
}
