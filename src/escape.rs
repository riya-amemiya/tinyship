use std::borrow::Cow;

use crate::context::Shell;

const STYLING_PREFIX: &str = "\x1b[";
const HYPERLINK_PREFIX: &str = "\x1b]8;";
const ESCAPED_TERMINATOR_REST: &str = r"\\\";

#[derive(Clone, Copy)]
enum State {
    Ground,
    Escape,
    Intermediate,
    Csi,
    Osc,
    ControlString,
}

pub fn sanitize(text: &str) -> Cow<'_, str> {
    let is_shown = |character: char| character.is_control() && !matches!(character, '\n' | '\t');
    if !text.contains(is_shown) {
        return Cow::Borrowed(text);
    }
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(offset) = rest.find(is_shown) {
        output.push_str(&rest[..offset]);
        rest = &rest[offset..];
        if let Some(length) = styling_length(rest).or_else(|| hyperlink_length(rest)) {
            output.push_str(&rest[..length]);
            rest = &rest[length..];
            continue;
        }
        let Some(control) = rest.chars().next() else {
            break;
        };
        rest = &rest[control.len_utf8()..];
        if control == '\r' && rest.starts_with('\n') {
            continue;
        }
        if control.is_ascii() {
            output.push('^');
            output.push(char::from(control as u8 ^ b'@'));
        } else {
            output.extend(control.escape_unicode());
        }
    }
    output.push_str(rest);
    Cow::Owned(output)
}

fn styling_length(text: &str) -> Option<usize> {
    let parameters = text.strip_prefix(STYLING_PREFIX)?;
    let end = parameters
        .find(|character: char| !character.is_ascii_digit() && !matches!(character, ';' | ':'))?;
    parameters[end..]
        .starts_with('m')
        .then_some(STYLING_PREFIX.len() + end + 1)
}

fn hyperlink_length(text: &str) -> Option<usize> {
    let body = text.strip_prefix(HYPERLINK_PREFIX)?;
    let end = body.find(|character: char| !matches!(character, ' '..='~'))?;
    let (_, destination) = body[..end].split_once(';')?;
    if !destination.is_empty()
        && !destination.starts_with("http://")
        && !destination.starts_with("https://")
    {
        return None;
    }
    let terminator = ["\x07", "\x1b\\"]
        .into_iter()
        .find(|terminator| body[end..].starts_with(terminator))?;
    Some(HYPERLINK_PREFIX.len() + end + terminator.len())
}

pub fn escape_for_shell(text: &str, shell: Shell) -> Cow<'_, str> {
    match shell {
        Shell::Bash if text.contains(['\\', '$', '`']) => Cow::Owned(
            text.replace('\\', r"\\\\")
                .replace('$', r"\\$")
                .replace('`', r"\\`"),
        ),
        Shell::Zsh if text.contains('%') => Cow::Owned(text.replace('%', "%%")),
        _ => Cow::Borrowed(text),
    }
}

pub fn wrap_control_sequences(text: String, shell: Shell) -> String {
    let (begin, end) = match shell {
        Shell::Bash => (r"\[", r"\]"),
        Shell::Zsh => ("%{", "%}"),
        Shell::Fish | Shell::Unknown => return text,
    };
    let mut output = String::with_capacity(text.len() * 2);
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let (controls, printable_onwards) = rest.split_at(wrapped_length(rest, shell));
        if !controls.is_empty() {
            output.push_str(begin);
            output.push_str(controls);
            output.push_str(end);
        }
        let (printable, next) = printable_onwards.split_at(printable_length(printable_onwards));
        output.push_str(printable);
        rest = next;
    }
    output
}

fn wrapped_length(text: &str, shell: Shell) -> usize {
    let length = controls_length(text);
    if shell == Shell::Bash
        && text[..length].ends_with("\x1b\\")
        && text[length..].starts_with(ESCAPED_TERMINATOR_REST)
    {
        length + ESCAPED_TERMINATOR_REST.len()
    } else {
        length
    }
}

fn controls_length(text: &str) -> usize {
    text.bytes()
        .scan(State::Ground, |state, byte| {
            let (next, is_printable) = step(*state, byte);
            *state = next;
            Some(is_printable)
        })
        .position(|is_printable| is_printable)
        .unwrap_or(text.len())
}

fn printable_length(text: &str) -> usize {
    text.bytes()
        .position(|byte| !is_printable(byte) && !matches!(byte, 0x80..=0xbf))
        .unwrap_or(text.len())
}

fn is_printable(byte: u8) -> bool {
    matches!(byte, b' '..=b'~' | 0xc2..=0xf4) || byte.is_ascii_whitespace()
}

fn step(state: State, byte: u8) -> (State, bool) {
    match (state, byte) {
        (_, 0x18 | 0x1a) => (State::Ground, false),
        (_, 0x1b) => (State::Escape, false),
        (State::Ground, _) => (State::Ground, is_printable(byte)),
        (State::Escape, b' '..=b'/') => (State::Intermediate, false),
        (State::Escape, b'[') => (State::Csi, false),
        (State::Escape, b']') => (State::Osc, false),
        (State::Escape, b'P' | b'X' | b'^' | b'_') => (State::ControlString, false),
        (State::Escape | State::Intermediate, b'0'..=b'~') => (State::Ground, false),
        (State::Csi, b'@'..=b'~') => (State::Ground, false),
        (State::Osc, 0x07) | (State::ControlString, 0x9c) => (State::Ground, false),
        (State::Osc | State::ControlString, _) | (State::Intermediate | State::Csi, b' ') => {
            (state, false)
        }
        _ => (state, byte.is_ascii_whitespace()),
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::{escape_for_shell, sanitize, wrap_control_sequences};
    use crate::context::Shell;

    #[test]
    fn plain_text_is_borrowed() {
        assert!(matches!(sanitize("a\tb\n\u{a0}"), Cow::Borrowed(_)));
    }

    #[test]
    fn ascii_controls_use_caret_notation() {
        assert_eq!(sanitize("\0\x07\x08\x1b\x1f\x7f"), "^@^G^H^[^_^?");
    }

    #[test]
    fn upper_controls_use_their_escape() {
        assert_eq!(sanitize("\u{9b}2J"), "\\u{9b}2J");
    }

    #[test]
    fn carriage_return_is_dropped_only_before_a_line_feed() {
        assert_eq!(sanitize("a\r\nb\r\r\nc\r"), "a\nb^M\nc^M");
    }

    #[test]
    fn whole_styling_is_kept() {
        assert_eq!(
            sanitize("\x1b[1;38:2::1:2:3mx\x1b[m\x07"),
            "\x1b[1;38:2::1:2:3mx\x1b[m^G"
        );
    }

    #[test]
    fn other_control_sequences_are_shown() {
        assert_eq!(sanitize("\x1b[?25l\x1b[2J\x1b[31"), "^[[?25l^[[2J^[[31");
    }

    #[test]
    fn whole_web_links_are_kept() {
        let text = "\x1b]8;id=1;https://x;y\x1b\\a\x1b]8;;\x07\x1b]8;;http://x\x07";
        assert_eq!(sanitize(text), text);
    }

    #[test]
    fn other_links_are_shown() {
        assert_eq!(
            sanitize("\x1b]8;;file:///etc/passwd\x07"),
            "^[]8;;file:///etc/passwd^G"
        );
    }

    #[test]
    fn link_without_a_second_field_is_shown() {
        assert_eq!(sanitize("\x1b]8;https://x\x07"), "^[]8;https://x^G");
    }

    #[test]
    fn link_with_another_terminator_is_shown() {
        assert_eq!(
            sanitize("\x1b]8;;https://x\x1b[2J\x07"),
            "^[]8;;https://x^[[2J^G"
        );
    }

    #[test]
    fn unterminated_link_is_shown() {
        assert_eq!(sanitize("\x1b]8;;https://x"), "^[]8;;https://x");
    }

    #[test]
    fn zsh_doubles_percent_signs() {
        assert_eq!(escape_for_shell("50%", Shell::Zsh), "50%%");
    }

    #[test]
    fn fish_keeps_percent_signs() {
        assert_eq!(escape_for_shell("50%", Shell::Fish), "50%");
    }

    #[test]
    fn bash_escapes_expansions() {
        assert_eq!(escape_for_shell(r"\a$b`c%", Shell::Bash), r"\\\\a\\$b\\`c%");
    }

    #[test]
    fn bash_borrows_other_text() {
        assert!(matches!(
            escape_for_shell("50%", Shell::Bash),
            Cow::Borrowed("50%")
        ));
    }

    #[test]
    fn zsh_wraps_each_run_of_controls() {
        assert_eq!(
            wrap_control_sequences("\x1b[1m\x1b[31ma\n\u{276f}\x1b[0m ".to_owned(), Shell::Zsh),
            "%{\x1b[1m\x1b[31m%}a\n\u{276f}%{\x1b[0m%} "
        );
    }

    #[test]
    fn zsh_wraps_hyperlinks() {
        assert_eq!(
            wrap_control_sequences(
                "\x1b]8;;https://x\x1b\\link\x1b]8;;\x07".to_owned(),
                Shell::Zsh
            ),
            "%{\x1b]8;;https://x\x1b\\%}link%{\x1b]8;;\x07%}"
        );
    }

    #[test]
    fn zsh_wraps_control_strings_and_cancelled_sequences() {
        assert_eq!(
            wrap_control_sequences("\x1bPq\x1b\\a\x1b(Bb\x1b[3\x18c".to_owned(), Shell::Zsh),
            "%{\x1bPq\x1b\\%}a%{\x1b(B%}b%{\x1b[3\x18%}c"
        );
    }

    #[test]
    fn bash_wraps_each_run_of_controls() {
        assert_eq!(
            wrap_control_sequences("\x1b[1m\x1b[31ma\n\u{276f}\x1b[0m ".to_owned(), Shell::Bash),
            "\\[\x1b[1m\x1b[31m\\]a\n\u{276f}\\[\x1b[0m\\] "
        );
    }

    #[test]
    fn bash_wraps_an_escaped_terminator_whole() {
        assert_eq!(
            wrap_control_sequences(
                "\x1b]8;;https://x\x1b\\\\\\\\\\\\\\\\a".to_owned(),
                Shell::Bash
            ),
            "\\[\x1b]8;;https://x\x1b\\\\\\\\\\]\\\\\\\\a"
        );
    }

    #[test]
    fn bash_wraps_a_plain_terminator() {
        assert_eq!(
            wrap_control_sequences("\x1b]8;;https://x\x1b\\a".to_owned(), Shell::Bash),
            "\\[\x1b]8;;https://x\x1b\\\\]a"
        );
    }

    #[test]
    fn zsh_leaves_backslashes_after_a_terminator() {
        assert_eq!(
            wrap_control_sequences("\x1b]8;;https://x\x1b\\\\\\\\a".to_owned(), Shell::Zsh),
            "%{\x1b]8;;https://x\x1b\\%}\\\\\\a"
        );
    }

    #[test]
    fn line_feed_inside_a_sequence_is_printable() {
        assert_eq!(
            wrap_control_sequences("\x1b[3\nx".to_owned(), Shell::Zsh),
            "%{\x1b[3%}\nx"
        );
    }

    #[test]
    fn fish_is_not_wrapped() {
        assert_eq!(
            wrap_control_sequences("\x1b[1ma".to_owned(), Shell::Fish),
            "\x1b[1ma"
        );
    }
}
