use crate::escape::sanitize;
use crate::style::Style;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Styled {
        kind: Kind,
        style: Option<Style>,
        value: String,
    },
    LineBreak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Untrusted,
}

impl Segment {
    pub fn text(style: Option<Style>, value: &str) -> Vec<Self> {
        Self::lines(Kind::Text, style, value)
    }

    pub fn untrusted(style: Option<Style>, value: &str) -> Vec<Self> {
        Self::lines(Kind::Untrusted, style, &sanitize(value))
    }

    fn lines(kind: Kind, style: Option<Style>, value: &str) -> Vec<Self> {
        value
            .split('\n')
            .enumerate()
            .flat_map(|(index, line)| {
                (index > 0)
                    .then_some(Self::LineBreak)
                    .into_iter()
                    .chain([Self::Styled {
                        kind,
                        style,
                        value: line.to_owned(),
                    }])
            })
            .collect()
    }

    pub fn value(&self) -> &str {
        match self {
            Self::Styled { value, .. } => value,
            Self::LineBreak => "\n",
        }
    }

    pub fn set_style_if_empty(&mut self, style: Option<Style>) {
        if let Self::Styled { style: own, .. } = self {
            *own = own.or(style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, Segment};
    use crate::style::Style;

    fn styled(kind: Kind, style: Option<Style>, value: &str) -> Segment {
        Segment::Styled {
            kind,
            style,
            value: value.to_owned(),
        }
    }

    #[test]
    fn empty_text_is_one_segment() {
        assert_eq!(Segment::text(None, ""), [styled(Kind::Text, None, "")]);
    }

    #[test]
    fn text_breaks_into_lines() {
        assert_eq!(
            Segment::text(None, "a\n"),
            [
                styled(Kind::Text, None, "a"),
                Segment::LineBreak,
                styled(Kind::Text, None, "")
            ]
        );
    }

    #[test]
    fn untrusted_text_shows_its_controls() {
        assert_eq!(
            Segment::untrusted(None, "1.0.0\x1b]52;c;SGk=\x07\nnext"),
            [
                styled(Kind::Untrusted, None, "1.0.0^[]52;c;SGk=^G"),
                Segment::LineBreak,
                styled(Kind::Untrusted, None, "next")
            ]
        );
    }

    #[test]
    fn line_break_value_is_a_line_feed() {
        assert_eq!(Segment::LineBreak.value(), "\n");
    }

    #[test]
    fn missing_style_is_filled() {
        let bold = Style::parse("bold", &[]);
        let mut segment = styled(Kind::Text, None, "a");
        segment.set_style_if_empty(bold);
        assert_eq!(segment, styled(Kind::Text, bold, "a"));
    }

    #[test]
    fn existing_style_is_kept() {
        let bold = Style::parse("bold", &[]);
        let mut segment = styled(Kind::Text, bold, "a");
        segment.set_style_if_empty(Style::parse("red", &[]));
        assert_eq!(segment, styled(Kind::Text, bold, "a"));
    }

    #[test]
    fn line_break_takes_no_style() {
        let mut segment = Segment::LineBreak;
        segment.set_style_if_empty(Style::parse("red", &[]));
        assert_eq!(segment, Segment::LineBreak);
    }
}
