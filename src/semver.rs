use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionReq {
    comparators: Vec<Comparator>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Comparator {
    operator: Operator,
    major: u64,
    minor: Option<u64>,
    patch: Option<u64>,
    pre: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operator {
    Exact,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    Tilde,
    Caret,
    Wildcard,
}

fn number(text: &str) -> Option<(u64, &str)> {
    let (digits, rest) = text.split_at(
        text.find(|character: char| !character.is_ascii_digit())
            .unwrap_or(text.len()),
    );
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    Some((digits.parse().ok()?, rest))
}

fn suffix(text: &str, mark: char, allows_leading_zero: bool) -> Option<(&str, &str)> {
    let Some(text) = text.strip_prefix(mark) else {
        return Some(("", text));
    };
    let (suffix, rest) = text.split_at(
        text.find(|character: char| {
            !character.is_ascii_alphanumeric() && !matches!(character, '-' | '.')
        })
        .unwrap_or(text.len()),
    );
    suffix
        .split('.')
        .all(|part| {
            !part.is_empty()
                && (allows_leading_zero
                    || part.len() == 1
                    || !part.starts_with('0')
                    || !part.bytes().all(|digit| digit.is_ascii_digit()))
        })
        .then_some((suffix, rest))
}

fn compare_pre(left: &str, right: &str) -> Ordering {
    match (left.is_empty(), right.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        (false, false) => {}
    }
    let is_number = |part: &str| part.bytes().all(|digit| digit.is_ascii_digit());
    let mut left = left.split('.');
    let mut right = right.split('.');
    loop {
        let ordering = match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(left), Some(right)) => match (is_number(left), is_number(right)) {
                (true, true) => left.len().cmp(&right.len()).then_with(|| left.cmp(right)),
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                (false, false) => left.cmp(right),
            },
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let (major, rest) = number(text)?;
        let (minor, rest) = number(rest.strip_prefix('.')?)?;
        let (patch, rest) = number(rest.strip_prefix('.')?)?;
        let (pre, rest) = suffix(rest, '-', false)?;
        let (_, rest) = suffix(rest, '+', true)?;
        rest.is_empty().then(|| Self {
            major,
            minor,
            patch,
            pre: pre.to_owned(),
        })
    }
}

fn part(text: &str) -> Option<(Option<u64>, &str)> {
    text.strip_prefix(['*', 'x', 'X'])
        .map(|rest| (None, rest))
        .or_else(|| number(text).map(|(number, rest)| (Some(number), rest)))
}

fn comparator(text: &str) -> Option<(Comparator, &str)> {
    let (operator, text) = [
        (">=", Operator::GreaterEq),
        (">", Operator::Greater),
        ("<=", Operator::LessEq),
        ("<", Operator::Less),
        ("=", Operator::Exact),
        ("~", Operator::Tilde),
        ("^", Operator::Caret),
    ]
    .into_iter()
    .find_map(|(mark, operator)| Some((Some(operator), text.strip_prefix(mark)?)))
    .unwrap_or((None, text));
    let (major, mut rest) = number(text.trim_start_matches(' '))?;
    let mut parts = [None, None];
    let mut has_wildcard = false;
    for slot in &mut parts {
        let Some(text) = rest.strip_prefix('.') else {
            break;
        };
        (*slot, rest) = part(text)?;
        if slot.is_some() && has_wildcard {
            return None;
        }
        has_wildcard |= slot.is_none();
    }
    let [minor, patch] = parts;
    let mut pre = "";
    if patch.is_some() {
        (pre, rest) = suffix(rest, '-', false)?;
        (_, rest) = suffix(rest, '+', true)?;
    }
    Some((
        Comparator {
            operator: operator.unwrap_or(if has_wildcard {
                Operator::Wildcard
            } else {
                Operator::Caret
            }),
            major,
            minor,
            patch,
            pre: pre.to_owned(),
        },
        rest.trim_start_matches(' '),
    ))
}

impl VersionReq {
    pub fn parse(text: &str) -> Option<Self> {
        let mut text = text.trim_start_matches(' ');
        if let Some(rest) = text.strip_prefix(['*', 'x', 'X']) {
            return rest.trim_start_matches(' ').is_empty().then(|| Self {
                comparators: Vec::new(),
            });
        }
        let mut comparators = Vec::new();
        loop {
            let (comparator, rest) = comparator(text)?;
            comparators.push(comparator);
            if rest.is_empty() {
                return Some(Self { comparators });
            }
            text = rest.strip_prefix(',')?.trim_start_matches(' ');
        }
    }

    pub fn matches(&self, version: &Version) -> bool {
        self.comparators
            .iter()
            .all(|comparator| comparator.matches(version))
            && (version.pre.is_empty()
                || self.comparators.iter().any(|comparator| {
                    comparator.major == version.major
                        && comparator.minor == Some(version.minor)
                        && comparator.patch == Some(version.patch)
                        && !comparator.pre.is_empty()
                }))
    }
}

impl Comparator {
    fn matches(&self, version: &Version) -> bool {
        match self.operator {
            Operator::Exact | Operator::Wildcard => self.is_exact(version),
            Operator::Greater => self.order(version) == Ordering::Greater,
            Operator::GreaterEq => {
                self.is_exact(version) || self.order(version) == Ordering::Greater
            }
            Operator::Less => self.order(version) == Ordering::Less,
            Operator::LessEq => self.is_exact(version) || self.order(version) == Ordering::Less,
            Operator::Tilde => {
                self.major == version.major
                    && self.minor.is_none_or(|minor| minor == version.minor)
                    && self.order(version) != Ordering::Less
            }
            Operator::Caret => self.is_compatible(version),
        }
    }

    fn is_exact(&self, version: &Version) -> bool {
        self.major == version.major
            && self.minor.is_none_or(|minor| minor == version.minor)
            && self.patch.is_none_or(|patch| patch == version.patch)
            && self.pre == version.pre
    }

    fn order(&self, version: &Version) -> Ordering {
        let mut ordering = version.major.cmp(&self.major);
        for (actual, expected) in [(version.minor, self.minor), (version.patch, self.patch)] {
            let Some(expected) = expected else {
                return ordering;
            };
            ordering = ordering.then(actual.cmp(&expected));
        }
        ordering.then_with(|| compare_pre(&version.pre, &self.pre))
    }

    fn is_compatible(&self, version: &Version) -> bool {
        if self.major != version.major {
            return false;
        }
        let Some(minor) = self.minor else {
            return true;
        };
        let is_compatible = match self.patch {
            _ if self.major > 0 => true,
            None => minor == version.minor,
            Some(_) if minor > 0 => minor == version.minor,
            Some(patch) => minor == version.minor && patch == version.patch,
        };
        is_compatible && self.order(version) != Ordering::Less
    }
}

#[cfg(test)]
mod tests {
    use super::{Version, VersionReq};

    fn matches(requirement: &str, version: &str) -> Option<bool> {
        Some(VersionReq::parse(requirement)?.matches(&Version::parse(version)?))
    }

    #[test]
    fn versions_are_parsed() {
        assert_eq!(
            Version::parse("1.20.3-rc.1+b.05"),
            Some(Version {
                major: 1,
                minor: 20,
                patch: 3,
                pre: "rc.1".to_owned()
            })
        );
        for text in [
            "1.2", "1.2.3.4", "01.2.3", "1.2.3-", "1.2.3-01", "v1.2.3", "1.2.3 ",
        ] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
    }

    #[test]
    fn matching_versions_are_accepted() {
        for (requirement, version) in [
            ("*", "9.9.9"),
            ("1", "1.9.0"),
            ("^1.2.3", "1.3.0"),
            ("^0.2.3", "0.2.4"),
            ("^0.0.3", "0.0.3"),
            ("^0.0", "0.0.9"),
            ("~1.2", "1.2.9"),
            ("~1.2.3", "1.2.4"),
            ("1.x", "1.9.9"),
            ("1.2.*", "1.2.9"),
            ("=1.2", "1.2.7"),
            (">=1.2, <2", "1.9.0"),
            (">1.2.3", "1.2.4"),
            ("<=1.2", "1.2.9"),
            (">= 1.0.0-beta.2", "1.0.0-beta.10"),
            (">=1.0.0-1", "1.0.0-a"),
            (">=1.0.0-a", "1.0.0-a.1"),
        ] {
            assert_eq!(matches(requirement, version), Some(true), "{requirement}");
        }
    }

    #[test]
    fn other_versions_are_refused() {
        for (requirement, version) in [
            ("1", "2.0.0"),
            ("^1.2.3", "1.2.2"),
            ("^0.2.3", "0.3.0"),
            ("^0.0.3", "0.0.4"),
            ("~1.2", "1.3.0"),
            ("~1.2.3", "1.2.2"),
            ("1.2.*", "1.3.0"),
            (">1", "1.9.0"),
            ("<1.2", "1.2.0"),
            (">=1.0.0", "2.0.0-rc.1"),
            ("<1.0.0-a", "1.0.0-b"),
        ] {
            assert_eq!(matches(requirement, version), Some(false), "{requirement}");
        }
    }

    #[test]
    fn malformed_requirements_are_rejected() {
        for requirement in ["", ">=1 <2", "1 || 2", "1.*.2", "*, 1", "1,", "v1", "1.2-a"] {
            assert_eq!(VersionReq::parse(requirement), None, "{requirement}");
        }
    }
}
