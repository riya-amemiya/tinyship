use crate::context::Shell;
use crate::escape::escape_for_shell;
use crate::segment::{Kind, Segment};
use crate::style::{Ansi, RESET};

const LINK_END: &str = "\x1b]8;;\x07";

struct Painter {
    output: String,
    current: Ansi,
}

impl Painter {
    fn push(&mut self, style: Ansi, text: &str) {
        self.current.write_transition(&style, &mut self.output);
        self.current = style;
        self.output.push_str(text);
    }
}

pub fn paint(segments: &[Segment], shell: Shell) -> String {
    let mut painter = Painter {
        output: String::new(),
        current: Ansi::default(),
    };
    let mut previous = None;
    for segment in segments {
        let Segment::Styled { kind, style, value } = segment else {
            painter.push(Ansi::default(), "\n");
            previous = None;
            continue;
        };
        let style = style.map_or_else(Ansi::default, |style| style.resolve(previous.as_ref()));
        previous = Some(style);
        painter.push(style, &escape_for_shell(value, shell));
        if *kind == Kind::Untrusted && value.contains('\x1b') {
            painter.push(Ansi::default(), RESET);
            if value.contains("\x1b]8;") {
                painter.push(Ansi::default(), LINK_END);
            }
        }
    }
    painter.push(Ansi::default(), "");
    painter.output
}

#[cfg(test)]
mod tests {
    use super::paint;
    use crate::context::Shell;
    use crate::segment::Segment;
    use crate::style::Style;

    fn text(style: &str, value: &str) -> Vec<Segment> {
        Segment::text(Style::parse(style, &[]), value)
    }

    fn untrusted(style: &str, value: &str) -> Vec<Segment> {
        Segment::untrusted(Style::parse(style, &[]), value)
    }

    #[test]
    fn nothing_paints_nothing() {
        assert_eq!(paint(&[], Shell::Unknown), "");
    }

    #[test]
    fn styles_end_at_a_line_break() {
        assert_eq!(
            paint(
                &[
                    text("red", "a"),
                    text("red bold", "b"),
                    vec![Segment::LineBreak],
                    text("red", "c"),
                    vec![Segment::LineBreak]
                ]
                .concat(),
                Shell::Unknown
            ),
            "\x1b[31ma\x1b[1mb\x1b[0m\n\x1b[31mc\x1b[0m\n"
        );
    }

    #[test]
    fn untrusted_styling_ends_with_its_value() {
        assert_eq!(
            paint(
                &[
                    untrusted("red", "v1\x1b[8m"),
                    text("red", " on "),
                    text("none", "main")
                ]
                .concat(),
                Shell::Unknown
            ),
            "\x1b[31mv1\x1b[8m\x1b[0m\x1b[0m\x1b[31m on \x1b[0mmain"
        );
    }

    #[test]
    fn untrusted_link_is_closed() {
        assert_eq!(
            paint(&untrusted("", "\x1b]8;;https://x\x07a"), Shell::Unknown),
            "\x1b]8;;https://x\x07a\x1b[0m\x1b]8;;\x07"
        );
    }

    #[test]
    fn previous_color_comes_from_the_same_line() {
        assert_eq!(
            paint(
                &[
                    text("red", "a"),
                    text("bg:prev_fg", "b"),
                    vec![Segment::LineBreak],
                    text("bg:prev_fg", "c")
                ]
                .concat(),
                Shell::Unknown
            ),
            "\x1b[31ma\x1b[0m\x1b[41mb\x1b[0m\nc"
        );
    }

    #[test]
    fn zsh_text_is_escaped() {
        assert_eq!(paint(&text("", "50%"), Shell::Zsh), "50%%");
    }
}
