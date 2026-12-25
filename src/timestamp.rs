use std::ops::RangeInclusive;

const LATEST_SECOND: i64 = 253_402_207_200;

struct Parser<'a> {
    rest: &'a [u8],
}

fn days_since_epoch(year: i64, month: i64, day: i64) -> i64 {
    let year = if month > 2 { year } else { year - 1 };
    let year_of_era = year.rem_euclid(400);
    year.div_euclid(400) * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100
        + (153 * ((month + 9) % 12) + 2) / 5
        + day
        - 719_469
}

impl Parser<'_> {
    fn accept(&mut self, expected: &[u8]) -> Option<u8> {
        let (first, rest) = self.rest.split_first()?;
        expected.contains(first).then(|| {
            self.rest = rest;
            *first
        })
    }

    fn number(&mut self, length: usize, range: RangeInclusive<i64>) -> Option<i64> {
        let (digits, rest) = self.rest.split_at_checked(length)?;
        self.rest = rest;
        digits
            .iter()
            .try_fold(0, |number, digit| {
                digit
                    .is_ascii_digit()
                    .then(|| number * 10 + i64::from(digit - b'0'))
            })
            .filter(|number| range.contains(number))
    }

    fn has_next(&mut self, is_extended: bool) -> bool {
        if is_extended {
            self.accept(b":").is_some()
        } else {
            self.rest
                .get(..2)
                .is_some_and(|digits| digits.iter().all(u8::is_ascii_digit))
        }
    }

    fn skip_fraction(&mut self) -> Option<()> {
        if self.accept(b".,").is_some() {
            let digits = self
                .rest
                .iter()
                .take(9)
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if digits == 0 {
                return None;
            }
            self.rest = &self.rest[digits..];
        }
        Some(())
    }

    fn clock(&mut self, last_hour: i64, last_second: i64) -> Option<i64> {
        let mut seconds = self.number(2, 0..=last_hour)? * 3600;
        let is_extended = self.rest.starts_with(b":");
        if self.has_next(is_extended) {
            seconds += self.number(2, 0..=59)? * 60;
            if self.has_next(is_extended) {
                seconds += self.number(2, 0..=last_second)?.min(59);
                self.skip_fraction()?;
            }
        }
        Some(seconds)
    }
}

pub fn parse(text: &str) -> Option<i64> {
    let mut parser = Parser {
        rest: text.as_bytes(),
    };
    let year = parser.number(4, 0..=9999)?;
    let is_extended = parser.accept(b"-").is_some();
    let month = parser.number(2, 1..=12)?;
    if is_extended {
        parser.accept(b"-")?;
    }
    let day = parser.number(2, 1..=31)?;
    let date = days_since_epoch(year, month, day);
    if date >= days_since_epoch(year + month / 12, month % 12 + 1, 1) {
        return None;
    }
    parser.accept(b" Tt")?;
    let time = parser.clock(23, 60)?;
    let offset = match parser.accept(b"Zz+-")? {
        b'+' => parser.clock(25, 59)?,
        b'-' => -parser.clock(25, 59)?,
        _ => 0,
    };
    let seconds = date * 86_400 + time - offset;
    (parser.rest.is_empty() && seconds <= LATEST_SECOND).then_some(seconds)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn dates_and_times_are_counted_from_the_epoch() {
        for (text, expected) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2000-02-29T12:34:56Z", 951_827_696),
            ("2023-12-31T23:59:59Z", 1_704_067_199),
            ("1969-12-31T23:59:59Z", -1),
        ] {
            assert_eq!(parse(text), Some(expected), "{text}");
        }
    }

    #[test]
    fn separators_are_optional() {
        for (text, expected) in [
            ("20200617T221605Z", 1_592_432_165),
            ("2020-06-17 22:16:05z", 1_592_432_165),
            ("20200617t2216Z", 1_592_432_160),
            ("2020-06-17T22Z", 1_592_431_200),
        ] {
            assert_eq!(parse(text), Some(expected), "{text}");
        }
    }

    #[test]
    fn offsets_are_applied() {
        for text in [
            "1970-01-01T09:00:00+09:00",
            "1970-01-01T09:00:00+0900",
            "1969-12-31T19:00-05",
            "1970-01-01T00:00:01+00:00:01",
        ] {
            assert_eq!(parse(text), Some(0), "{text}");
        }
    }

    #[test]
    fn fractions_are_dropped() {
        assert_eq!(parse("1970-01-01T00:00:01.999999999Z"), Some(1));
        assert_eq!(parse("1970-01-01T00:00:01,5+00:00"), Some(1));
        assert_eq!(parse("1970-01-01T00:00:01.Z"), None);
        assert_eq!(parse("1970-01-01T00:00:01.0000000001Z"), None);
    }

    #[test]
    fn leap_second_is_the_second_before() {
        assert_eq!(parse("1970-01-01T00:00:60Z"), Some(59));
        assert_eq!(parse("1970-01-01T00:00:61Z"), None);
        assert_eq!(parse("1970-01-01T00:00:00+00:00:60"), None);
    }

    #[test]
    fn parts_out_of_range_are_rejected() {
        for text in [
            "1970-00-01T00:00:00Z",
            "1970-13-01T00:00:00Z",
            "1970-01-00T00:00:00Z",
            "1970-02-29T00:00:00Z",
            "1970-12-32T00:00:00Z",
            "1970-01-01T24:00:00Z",
            "1970-01-01T00:60:00Z",
            "1970-01-01T00:00:00+26:00",
            "1970-01-01T00:00:00+00:60",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn incomplete_text_is_rejected() {
        for text in [
            "",
            "197",
            "1970-01-01",
            "1970-01-01T",
            "1970-01-01T00:00:00",
            "1970-01-01T00:00:00+",
            "1970-0101T00:00:00Z",
            "197001-01T00:00:00Z",
            "1970-01-01T00:0000Z",
            "1970-01-01x00:00:00Z",
            "1970-01-01T00:00:00UTC",
            "1970-01-01T00:00:00Z ",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn far_future_is_rejected() {
        assert_eq!(parse("9999-12-30T22:00:00Z"), Some(253_402_207_200));
        assert_eq!(parse("9999-12-30T22:00:01Z"), None);
    }
}
