const JOINER: char = '\u{200d}';

const EXTENDING: &[(u32, u32)] = &[
    (0x0300, 0x036f),
    (0x0483, 0x0489),
    (0x0591, 0x05bd),
    (0x05bf, 0x05bf),
    (0x05c1, 0x05c2),
    (0x05c4, 0x05c5),
    (0x05c7, 0x05c7),
    (0x0610, 0x061a),
    (0x064b, 0x065f),
    (0x0670, 0x0670),
    (0x06d6, 0x06dc),
    (0x06df, 0x06e4),
    (0x06e7, 0x06e8),
    (0x06ea, 0x06ed),
    (0x0900, 0x0903),
    (0x093a, 0x093c),
    (0x093e, 0x094f),
    (0x0951, 0x0957),
    (0x0962, 0x0963),
    (0x0981, 0x0983),
    (0x09bc, 0x09bc),
    (0x09be, 0x09cd),
    (0x0a01, 0x0a03),
    (0x0a3c, 0x0a51),
    (0x0a81, 0x0a83),
    (0x0abc, 0x0abc),
    (0x0abe, 0x0acd),
    (0x0b01, 0x0b03),
    (0x0b3c, 0x0b3c),
    (0x0b3e, 0x0b57),
    (0x0b82, 0x0b82),
    (0x0bbe, 0x0bcd),
    (0x0c00, 0x0c04),
    (0x0c3e, 0x0c56),
    (0x0c81, 0x0c83),
    (0x0cbe, 0x0cd6),
    (0x0d00, 0x0d03),
    (0x0d3e, 0x0d4d),
    (0x0e31, 0x0e31),
    (0x0e33, 0x0e3a),
    (0x0e47, 0x0e4e),
    (0x0eb1, 0x0eb1),
    (0x0eb3, 0x0ebc),
    (0x0ec8, 0x0ece),
    (0x0f71, 0x0f84),
    (0x102d, 0x1037),
    (0x1039, 0x103e),
    (0x135d, 0x135f),
    (0x17b4, 0x17d3),
    (0x1ab0, 0x1aff),
    (0x1dc0, 0x1dff),
    (0x200c, 0x200d),
    (0x20d0, 0x20f0),
    (0x302a, 0x302f),
    (0x3099, 0x309a),
    (0xfe00, 0xfe0f),
    (0xfe20, 0xfe2f),
    (0xff9e, 0xff9f),
    (0x1f3fb, 0x1f3ff),
    (0xe0020, 0xe007f),
    (0xe0100, 0xe01ef),
];

const PICTOGRAPHS: &[(u32, u32)] = &[
    (0x00a9, 0x00a9),
    (0x00ae, 0x00ae),
    (0x203c, 0x2049),
    (0x2122, 0x2139),
    (0x2194, 0x21aa),
    (0x231a, 0x23ff),
    (0x24c2, 0x24c2),
    (0x25aa, 0x27bf),
    (0x2934, 0x2935),
    (0x2b05, 0x2b55),
    (0x3030, 0x303d),
    (0x3297, 0x3299),
    (0x1f000, 0x1f1e5),
    (0x1f201, 0x1f3fa),
    (0x1f400, 0x1faff),
];

#[derive(PartialEq, Eq)]
enum Hangul {
    Leading,
    Vowel,
    Trailing,
    Open,
    Closed,
}

fn is_in(ranges: &[(u32, u32)], character: char) -> bool {
    ranges
        .iter()
        .any(|(first, last)| (*first..=*last).contains(&u32::from(character)))
}

fn hangul(character: char) -> Option<Hangul> {
    match u32::from(character) {
        0x1100..=0x115f | 0xa960..=0xa97c => Some(Hangul::Leading),
        0x1160..=0x11a7 | 0xd7b0..=0xd7c6 => Some(Hangul::Vowel),
        0x11a8..=0x11ff | 0xd7cb..=0xd7fb => Some(Hangul::Trailing),
        code @ 0xac00..=0xd7a3 if (code - 0xac00) % 28 == 0 => Some(Hangul::Open),
        0xac00..=0xd7a3 => Some(Hangul::Closed),
        _ => None,
    }
}

fn is_flag(character: char) -> bool {
    ('\u{1f1e6}'..='\u{1f1ff}').contains(&character)
}

fn joins(cluster: &str, next: char) -> bool {
    let Some(last) = cluster.chars().next_back() else {
        return true;
    };
    if last == '\r' && next == '\n' {
        return true;
    }
    if last.is_control() || next.is_control() {
        return false;
    }
    if is_in(EXTENDING, next) {
        return true;
    }
    if last == JOINER {
        return is_in(PICTOGRAPHS, next)
            && cluster
                .chars()
                .rev()
                .find(|character| !is_in(EXTENDING, *character))
                .is_some_and(|character| is_in(PICTOGRAPHS, character));
    }
    if is_flag(last) && is_flag(next) {
        return cluster.chars().count() % 2 == 1;
    }
    matches!(
        (hangul(last), hangul(next)),
        (
            Some(Hangul::Leading),
            Some(Hangul::Leading | Hangul::Vowel | Hangul::Open | Hangul::Closed)
        ) | (
            Some(Hangul::Vowel | Hangul::Open),
            Some(Hangul::Vowel | Hangul::Trailing)
        ) | (
            Some(Hangul::Trailing | Hangul::Closed),
            Some(Hangul::Trailing)
        )
    )
}

pub fn graphemes(text: &str) -> Vec<&str> {
    let mut graphemes = Vec::new();
    let mut start = 0;
    for (index, character) in text.char_indices() {
        if !joins(&text[start..index], character) {
            graphemes.push(&text[start..index]);
            start = index;
        }
    }
    if start < text.len() {
        graphemes.push(&text[start..]);
    }
    graphemes
}

#[cfg(test)]
mod tests {
    use super::graphemes;

    #[test]
    fn empty_text_has_no_graphemes() {
        assert!(graphemes("").is_empty());
    }

    #[test]
    fn plain_characters_are_separate() {
        assert_eq!(graphemes("a\u{3042}\n"), ["a", "\u{3042}", "\n"]);
    }

    #[test]
    fn combined_characters_stay_together() {
        for text in [
            "e\u{301}",
            "\u{304b}\u{3099}",
            "\r\n",
            "\u{1f469}\u{1f3fd}\u{200d}\u{1f4bb}",
            "\u{2764}\u{fe0f}",
            "\u{1112}\u{1161}\u{11ab}",
            "\u{ac00}\u{11a8}",
        ] {
            assert_eq!(graphemes(text), [text], "{text}");
        }
    }

    #[test]
    fn flags_are_paired() {
        assert_eq!(
            graphemes("\u{1f1ef}\u{1f1f5}\u{1f1fa}\u{1f1f8}"),
            ["\u{1f1ef}\u{1f1f5}", "\u{1f1fa}\u{1f1f8}"]
        );
    }

    #[test]
    fn joiner_only_joins_pictographs() {
        assert_eq!(graphemes("a\u{200d}b"), ["a\u{200d}", "b"]);
    }
}
