use std::cell::LazyCell;

use crate::config::Reader;
use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings};
use crate::regex::Regex;
use crate::segment::Segment;
use crate::semver::{Version, VersionReq};

const LANGUAGE: Language = Language {
    name: "golang",
    symbol: "\u{1f439} ",
    style: "bold cyan",
    extensions: &["go"],
    files: &[
        "go.mod",
        "go.sum",
        "go.work",
        "glide.yaml",
        "Gopkg.yml",
        "Gopkg.lock",
        ".go-version",
    ],
    folders: &["Godeps"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, &'a str) {
    (
        LANGUAGE.read(reader),
        reader.str("not_capable_style", "bold red"),
    )
}

fn installed_version(ctx: &Context) -> Option<String> {
    let output = ctx.exec("go", &["version"])?.stdout;
    let version = output
        .split_once("go version go")?
        .1
        .split_whitespace()
        .next()?;
    Some(version.split("-X:").next()?.to_owned())
}

fn required_version(ctx: &Context) -> Option<String> {
    Regex::new(r"(?:go\s)(\d+(\.\d+)+)")?
        .captures(&ctx.read_file_from_pwd("go.mod")?)?
        .get(1)
        .map(str::to_owned)
}

pub fn detect(ctx: &Context) -> Verdict {
    ctx.config.module(LANGUAGE.name, read).0.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, not_capable_style) = ctx.config.module(LANGUAGE.name, read);
    let installed = LazyCell::new(|| installed_version(ctx));
    let required = LazyCell::new(|| required_version(ctx));
    let is_capable = || {
        let version = installed.as_deref().and_then(Version::parse);
        let requirement = required.as_deref().and_then(VersionReq::parse);
        version
            .zip(requirement)
            .is_none_or(|(version, requirement)| requirement.matches(&version))
    };
    settings.render_styled(
        ctx,
        &|| {
            if is_capable() {
                settings.style
            } else {
                not_capable_style
            }
        },
        &|variable| match variable {
            "version" => settings.version(installed.as_deref()?),
            "mod_version" if !is_capable() => Some(Value::Text(required.clone()?)),
            _ => None,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn render(module: &str, version: &str, config: &str) -> io::Result<Option<String>> {
        let dir = TempDir::new()?;
        fs::write(dir.path().join("go.mod"), module)?;
        Ok(ModuleRenderer::new("golang")
            .path(dir.path())
            .cmd(
                "go version",
                Some(Output {
                    stdout: format!("go version go{version} linux/amd64\n"),
                    stderr: String::new(),
                }),
            )
            .config(config)
            .collect())
    }

    #[test]
    fn version_is_shown() -> io::Result<()> {
        assert_eq!(
            render("", "1.12.1", "")?.as_deref(),
            Some("via \x1b[1;36m\u{1f439} v1.12.1 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn experiments_are_removed() -> io::Result<()> {
        assert_eq!(
            render("", "1.26.0-X:nodwarf5", "[golang]\nformat = \"$version\"")?.as_deref(),
            Some("v1.26.0")
        );
        Ok(())
    }

    #[test]
    fn mismatched_module_changes_the_style() -> io::Result<()> {
        let config = "[golang]\nformat = \"[$version($mod_version)]($style)\"";
        assert_eq!(
            render("go 1.16", "1.12.1", config)?.as_deref(),
            Some("\x1b[1;31mv1.12.11.16\x1b[0m")
        );
        assert_eq!(
            render("go 1.12", "1.12.1", config)?.as_deref(),
            Some("\x1b[1;36mv1.12.1\x1b[0m")
        );
        assert_eq!(
            render("go 1.16", "1.12", config)?.as_deref(),
            Some("\x1b[1;36mv1.12\x1b[0m")
        );
        Ok(())
    }
}
