use std::path::Path;

const BASH: &str = include_str!("init/tinyship.bash");
const ZSH: &str = include_str!("init/tinyship.zsh");
const FISH: &str = include_str!("init/tinyship.fish");

pub fn script(shell: &str, executable: &Path) -> Option<String> {
    Some(template(shell)?.replace("::TINYSHIP::", &quote(executable)?))
}

fn template(shell: &str) -> Option<&'static str> {
    match shell {
        "bash" => Some(BASH),
        "zsh" => Some(ZSH),
        "fish" => Some(FISH),
        _ => None,
    }
}

fn quote(executable: &Path) -> Option<String> {
    let path = executable.to_str().filter(|path| !path.contains('\\'))?;
    Some(format!("'{}'", path.replace('\'', r"'\''")))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::script;

    #[test]
    fn executable_is_quoted() {
        for shell in ["bash", "fish", "zsh"] {
            let script = script(shell, Path::new("/a b/it's")).unwrap_or_default();
            assert!(script.contains(r"'/a b/it'\''s'"), "{shell}");
            assert!(!script.contains("::TINYSHIP::"), "{shell}");
        }
    }

    #[test]
    fn unsupported_requests_have_no_script() {
        assert_eq!(script("tcsh", Path::new("/a")), None);
        assert_eq!(script("fish", Path::new("/a\\b")), None);
    }
}
