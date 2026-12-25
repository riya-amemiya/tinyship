pub type Palette = [(String, String)];

pub const RESET: &str = "\x1b[0m";

const ATTRIBUTE_CODES: [u8; 8] = [1, 2, 3, 4, 5, 7, 8, 9];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Purple,
    Cyan,
    White,
    DarkGray,
    LightRed,
    LightGreen,
    LightYellow,
    LightBlue,
    LightPurple,
    LightCyan,
    LightGray,
    Fixed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ansi {
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub bold: bool,
    pub dimmed: bool,
    pub italic: bool,
    pub underline: bool,
    pub blink: bool,
    pub reverse: bool,
    pub hidden: bool,
    pub strikethrough: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Previous {
    Foreground,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub ansi: Ansi,
    pub inherited_foreground: Option<Previous>,
    pub inherited_background: Option<Previous>,
}

impl Color {
    pub fn parse(text: &str, palette: &Palette) -> Option<Self> {
        if text.starts_with('#') {
            if text.len() != 7 {
                return None;
            }
            let channel = |start: usize| u8::from_str_radix(text.get(start..start + 2)?, 16).ok();
            return Some(Self::Rgb(channel(1)?, channel(3)?, channel(5)?));
        }
        if let Ok(number) = text.parse() {
            return Some(Self::Fixed(number));
        }
        if let Some((_, color)) = palette.iter().find(|(name, _)| name == text) {
            return Self::parse(color, &[]);
        }
        Some(match text.to_lowercase().as_str() {
            "black" => Self::Black,
            "red" => Self::Red,
            "green" => Self::Green,
            "yellow" => Self::Yellow,
            "blue" => Self::Blue,
            "purple" => Self::Purple,
            "cyan" => Self::Cyan,
            "white" => Self::White,
            "bright-black" => Self::DarkGray,
            "bright-red" => Self::LightRed,
            "bright-green" => Self::LightGreen,
            "bright-yellow" => Self::LightYellow,
            "bright-blue" => Self::LightBlue,
            "bright-purple" => Self::LightPurple,
            "bright-cyan" => Self::LightCyan,
            "bright-white" => Self::LightGray,
            _ => return None,
        })
    }

    fn foreground_code(self) -> String {
        match self {
            Self::Black => "30".to_owned(),
            Self::Red => "31".to_owned(),
            Self::Green => "32".to_owned(),
            Self::Yellow => "33".to_owned(),
            Self::Blue => "34".to_owned(),
            Self::Purple => "35".to_owned(),
            Self::Cyan => "36".to_owned(),
            Self::White => "37".to_owned(),
            Self::DarkGray => "90".to_owned(),
            Self::LightRed => "91".to_owned(),
            Self::LightGreen => "92".to_owned(),
            Self::LightYellow => "93".to_owned(),
            Self::LightBlue => "94".to_owned(),
            Self::LightPurple => "95".to_owned(),
            Self::LightCyan => "96".to_owned(),
            Self::LightGray => "97".to_owned(),
            Self::Fixed(number) => format!("38;5;{number}"),
            Self::Rgb(red, green, blue) => format!("38;2;{red};{green};{blue}"),
        }
    }

    fn background_code(self) -> String {
        match self {
            Self::Black => "40".to_owned(),
            Self::Red => "41".to_owned(),
            Self::Green => "42".to_owned(),
            Self::Yellow => "43".to_owned(),
            Self::Blue => "44".to_owned(),
            Self::Purple => "45".to_owned(),
            Self::Cyan => "46".to_owned(),
            Self::White => "47".to_owned(),
            Self::DarkGray => "100".to_owned(),
            Self::LightRed => "101".to_owned(),
            Self::LightGreen => "102".to_owned(),
            Self::LightYellow => "103".to_owned(),
            Self::LightBlue => "104".to_owned(),
            Self::LightPurple => "105".to_owned(),
            Self::LightCyan => "106".to_owned(),
            Self::LightGray => "107".to_owned(),
            Self::Fixed(number) => format!("48;5;{number}"),
            Self::Rgb(red, green, blue) => format!("48;2;{red};{green};{blue}"),
        }
    }
}

impl Style {
    pub fn parse(text: &str, palette: &Palette) -> Option<Self> {
        text.split_whitespace()
            .try_fold(Self::default(), |style, token| {
                style.with_token(&token.to_lowercase(), palette)
            })
    }

    fn with_token(mut self, token: &str, palette: &Palette) -> Option<Self> {
        let (token, is_foreground) = if token.starts_with("bg:") {
            (token.trim_start_matches("bg:"), false)
        } else {
            (token.trim_start_matches("fg:"), true)
        };
        match token {
            "underline" => self.ansi.underline = true,
            "bold" => self.ansi.bold = true,
            "italic" => self.ansi.italic = true,
            "dimmed" => self.ansi.dimmed = true,
            "inverted" => self.ansi.reverse = true,
            "blink" => self.ansi.blink = true,
            "hidden" => self.ansi.hidden = true,
            "strikethrough" => self.ansi.strikethrough = true,
            "prev_fg" if is_foreground => self.inherited_foreground = Some(Previous::Foreground),
            "prev_fg" => self.inherited_background = Some(Previous::Foreground),
            "prev_bg" if is_foreground => self.inherited_foreground = Some(Previous::Background),
            "prev_bg" => self.inherited_background = Some(Previous::Background),
            "none" if is_foreground => return None,
            color if is_foreground => self.ansi.foreground = Some(Color::parse(color, palette)?),
            color => self.ansi.background = Color::parse(color, palette),
        }
        Some(self)
    }

    pub fn resolve(&self, previous: Option<&Ansi>) -> Ansi {
        let Some(previous) = previous else {
            return self.ansi;
        };
        let color = |inherited: Option<Previous>, own: Option<Color>| match inherited {
            Some(Previous::Foreground) => previous.foreground,
            Some(Previous::Background) => previous.background,
            None => own,
        };
        Ansi {
            foreground: color(self.inherited_foreground, self.ansi.foreground),
            background: color(self.inherited_background, self.ansi.background),
            ..self.ansi
        }
    }
}

impl Ansi {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    fn attributes(&self) -> [bool; 8] {
        [
            self.bold,
            self.dimmed,
            self.italic,
            self.underline,
            self.blink,
            self.reverse,
            self.hidden,
            self.strikethrough,
        ]
    }

    pub fn write_prefix(&self, output: &mut String) {
        write_codes(self.attributes(), self.background, self.foreground, output);
    }

    pub fn write_transition(&self, next: &Ansi, output: &mut String) {
        let loses_attribute = self
            .attributes()
            .into_iter()
            .zip(next.attributes())
            .any(|(before, after)| before && !after);
        if loses_attribute
            || (self.foreground.is_some() && next.foreground.is_none())
            || (self.background.is_some() && next.background.is_none())
        {
            output.push_str(RESET);
            next.write_prefix(output);
            return;
        }
        let before = self.attributes();
        let after = next.attributes();
        write_codes(
            std::array::from_fn(|index| after[index] && !before[index]),
            next.background
                .filter(|_| next.background != self.background),
            next.foreground
                .filter(|_| next.foreground != self.foreground),
            output,
        );
    }
}

fn write_codes(
    attributes: [bool; 8],
    background: Option<Color>,
    foreground: Option<Color>,
    output: &mut String,
) {
    let codes: Vec<String> = ATTRIBUTE_CODES
        .into_iter()
        .zip(attributes)
        .filter(|(_, enabled)| *enabled)
        .map(|(code, _)| code.to_string())
        .chain(background.map(Color::background_code))
        .chain(foreground.map(Color::foreground_code))
        .collect();
    if codes.is_empty() {
        return;
    }
    output.push_str("\x1b[");
    output.push_str(&codes.join(";"));
    output.push('m');
}

#[cfg(test)]
mod tests {
    use super::{Ansi, Color, Style};

    fn prefix(style: &str) -> Option<String> {
        let mut output = String::new();
        Style::parse(style, &[])?
            .resolve(None)
            .write_prefix(&mut output);
        Some(output)
    }

    fn transition(before: &str, after: &str) -> Option<String> {
        let mut output = String::new();
        Style::parse(before, &[])?
            .resolve(None)
            .write_transition(&Style::parse(after, &[])?.resolve(None), &mut output);
        Some(output)
    }

    #[test]
    fn empty_style_is_plain() {
        assert_eq!(prefix("").as_deref(), Some(""));
    }

    #[test]
    fn every_attribute_is_written_in_order() {
        assert_eq!(
            prefix("strikethrough hidden inverted blink underline italic dimmed bold").as_deref(),
            Some("\x1b[1;2;3;4;5;7;8;9m")
        );
    }

    #[test]
    fn background_is_written_before_foreground() {
        assert_eq!(
            prefix("BOLD fg:#4CD1E0 bg:blue").as_deref(),
            Some("\x1b[1;44;38;2;76;209;224m")
        );
    }

    #[test]
    fn numbers_are_fixed_colors() {
        assert_eq!(
            prefix("12 bg:200").as_deref(),
            Some("\x1b[48;5;200;38;5;12m")
        );
    }

    #[test]
    fn bright_colors_use_the_bright_codes() {
        assert_eq!(
            prefix("bright-black bg:bright-white").as_deref(),
            Some("\x1b[107;90m")
        );
    }

    #[test]
    fn invalid_foreground_removes_the_style() {
        assert_eq!(Style::parse("bold nope", &[]), None);
    }

    #[test]
    fn none_foreground_removes_the_style() {
        assert_eq!(Style::parse("bold none", &[]), None);
    }

    #[test]
    fn none_background_resets_the_background() {
        assert_eq!(prefix("bg:red bg:none").as_deref(), Some(""));
    }

    #[test]
    fn short_hexadecimal_color_is_invalid() {
        assert_eq!(Color::parse("#fff", &[]), None);
    }

    #[test]
    fn multibyte_hexadecimal_color_is_invalid() {
        assert_eq!(Color::parse("#a\u{e9}\u{e9}b", &[]), None);
    }

    #[test]
    fn palette_overrides_a_predefined_color() {
        assert_eq!(
            Color::parse("red", &[("red".to_owned(), "blue".to_owned())]),
            Some(Color::Blue)
        );
    }

    #[test]
    fn palette_color_does_not_refer_to_the_palette() {
        assert_eq!(
            Color::parse(
                "a",
                &[
                    ("a".to_owned(), "b".to_owned()),
                    ("b".to_owned(), "red".to_owned())
                ]
            ),
            None
        );
    }

    #[test]
    fn previous_colors_are_swapped() {
        let previous = Ansi {
            foreground: Some(Color::Red),
            background: Some(Color::Blue),
            ..Ansi::default()
        };
        assert_eq!(
            Style::parse("fg:prev_bg bg:prev_fg", &[]).map(|style| style.resolve(Some(&previous))),
            Some(Ansi {
                foreground: Some(Color::Blue),
                background: Some(Color::Red),
                ..Ansi::default()
            })
        );
    }

    #[test]
    fn previous_colors_are_kept() {
        let previous = Ansi {
            foreground: Some(Color::Red),
            background: Some(Color::Blue),
            ..Ansi::default()
        };
        assert_eq!(
            Style::parse("prev_fg bg:prev_bg", &[]).map(|style| style.resolve(Some(&previous))),
            Some(previous)
        );
    }

    #[test]
    fn missing_previous_style_ignores_the_reference() {
        assert_eq!(prefix("fg:prev_bg bold").as_deref(), Some("\x1b[1m"));
    }

    #[test]
    fn equal_styles_need_no_transition() {
        assert_eq!(transition("bold red", "bold red").as_deref(), Some(""));
    }

    #[test]
    fn added_attribute_is_the_only_code() {
        assert_eq!(transition("red", "bold red").as_deref(), Some("\x1b[1m"));
    }

    #[test]
    fn changed_colors_are_written() {
        assert_eq!(
            transition("red bg:blue", "green bg:cyan").as_deref(),
            Some("\x1b[46;32m")
        );
    }

    #[test]
    fn removed_attribute_resets() {
        assert_eq!(
            transition("bold red", "red").as_deref(),
            Some("\x1b[0m\x1b[31m")
        );
    }

    #[test]
    fn removed_foreground_resets() {
        assert_eq!(transition("red", "").as_deref(), Some("\x1b[0m"));
    }

    #[test]
    fn removed_background_resets() {
        assert_eq!(
            transition("red bg:blue", "red").as_deref(),
            Some("\x1b[0m\x1b[31m")
        );
    }
}
