use crate::format;

fn number(text: &str) -> Option<u32> {
    let is_canonical =
        text.bytes().all(|byte| byte.is_ascii_digit()) && (text == "0" || !text.starts_with('0'));
    is_canonical.then(|| text.parse().ok())?
}

fn is_chunk(chunk: &str) -> bool {
    number(chunk).is_some()
        || (chunk.contains(|character: char| !character.is_ascii_digit())
            && chunk
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-'))
}

fn last_number(chunk: &str) -> Option<u32> {
    let is_letter = |character: char| character.is_ascii_alphabetic();
    let (first, rest) = chunk.split_at(chunk.find(is_letter).unwrap_or(chunk.len()));
    let second = rest.trim_start_matches(is_letter);
    (second.is_empty() || number(second).is_some()).then(|| number(first))?
}

fn general_chunks(version: &str) -> Option<Vec<&str>> {
    let (version, meta) = version
        .split_once('+')
        .map_or((version, None), |(version, meta)| (version, Some(meta)));
    let (version, release) = version
        .split_once('-')
        .map_or((version, None), |(version, release)| {
            (version, Some(release))
        });
    let version = match version.split_once(':') {
        Some((epoch, version)) => {
            number(epoch)?;
            version
        }
        None => version,
    };
    let chunks: Vec<&str> = version.split('.').collect();
    let is_valid = chunks.iter().all(|chunk| is_chunk(chunk))
        && release.is_none_or(|release| release.split('.').all(is_chunk))
        && meta.is_none_or(|meta| {
            !meta.is_empty()
                && meta
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || "-.".contains(character))
        });
    is_valid.then_some(chunks)
}

pub fn format_module_version(version: &str, version_format: &str) -> Option<String> {
    let number = |index: usize| {
        let chunks = general_chunks(version)?;
        let chunk = chunks.get(index)?;
        if index + 1 == chunks.len() {
            last_number(chunk)
        } else {
            number(chunk)
        }
        .map(|number| number.to_string())
    };
    format::plain(version_format, &|variable| match variable {
        "raw" => Some(version.to_owned()),
        "major" => number(0),
        "minor" => number(1),
        "patch" => number(2),
        _ => None,
    })
    .or_else(|| Some(format!("v{version}")))
}

pub fn parses_as_general(version: &str) -> bool {
    general_chunks(version).is_some()
}

#[cfg(test)]
mod tests {
    use super::{format_module_version, parses_as_general};

    fn parts(version: &str) -> Option<String> {
        format_module_version(version, "${major}/${minor}/${patch}/${raw}")
    }

    #[test]
    fn complete_version_has_every_part() {
        assert_eq!(
            parts("1.2.3-rc-1.x+b.5").as_deref(),
            Some("1/2/3/1.2.3-rc-1.x+b.5")
        );
    }

    #[test]
    fn partial_version_has_no_patch() {
        assert_eq!(parts("1.2-a.3").as_deref(), Some("1/2//1.2-a.3"));
    }

    #[test]
    fn epoch_is_skipped() {
        assert_eq!(parts("1:2.3").as_deref(), Some("2/3//1:2.3"));
    }

    #[test]
    fn letters_may_follow_the_last_number() {
        assert_eq!(parts("1.2rc3").as_deref(), Some("1/2//1.2rc3"));
        assert_eq!(parts("1.2.3a").as_deref(), Some("1/2/3/1.2.3a"));
        assert_eq!(parts("1a.2b3c").as_deref(), Some("///1a.2b3c"));
    }

    #[test]
    fn leading_zeros_are_invalid() {
        assert_eq!(parts("1.02").as_deref(), Some("///1.02"));
        assert_eq!(parts("1.0-01").as_deref(), Some("///1.0-01"));
        assert_eq!(parts("01:1.0").as_deref(), Some("///01:1.0"));
    }

    #[test]
    fn metadata_is_loose() {
        assert_eq!(parts("1.0+01..-").as_deref(), Some("1/0//1.0+01..-"));
        assert_eq!(parts("1.0+").as_deref(), Some("///1.0+"));
    }

    #[test]
    fn other_text_is_only_raw() {
        assert_eq!(parts("dummy version").as_deref(), Some("///dummy version"));
    }

    #[test]
    fn invalid_format_falls_back_to_the_raw_version() {
        assert_eq!(
            format_module_version("1.2", "${raw").as_deref(),
            Some("v1.2")
        );
    }

    #[test]
    fn general_versions_are_recognised() {
        assert!(parses_as_general("1.2a"));
        assert!(!parses_as_general("1..2"));
        assert!(!parses_as_general("1.2-"));
        assert!(!parses_as_general("x:1"));
    }
}
