use std::cell::LazyCell;

use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, word};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "elixir",
    symbol: "\u{1f4a7} ",
    style: "bold purple",
    files: &["mix.exs"],
    ..Language::DEFAULT
};

fn short_version(ctx: &Context) -> Option<String> {
    let output = ctx.exec_in_empty_dir("elixir", &["--short-version"])?;
    let version = output.stdout.trim();
    (!version.is_empty() && !version.contains(char::is_whitespace)).then(|| version.to_owned())
}

fn full_versions(ctx: &Context) -> Option<(String, String)> {
    let output = ctx.exec_in_empty_dir("elixir", &["--version"])?.stdout;
    let lines: Vec<&str> = output.lines().collect();
    Some((word(lines.first()?, 1)?, word(lines.get(2)?, 1)?))
}

pub fn detect(ctx: &Context) -> Verdict {
    LANGUAGE.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = LANGUAGE.settings(ctx);
    let full = LazyCell::new(|| full_versions(ctx));
    settings.render(ctx, &|variable| match variable {
        "version" => {
            settings.version(&short_version(ctx).or_else(|| Some(full.as_ref()?.1.clone()))?)
        }
        "otp_version" => Some(Value::Text(full.as_ref()?.0.clone())),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn render(short: Option<&str>, config: &str) -> io::Result<Option<String>> {
        let output = |text: &str| Output {
            stdout: text.to_owned(),
            stderr: String::new(),
        };
        let dir = TempDir::new()?;
        File::create(dir.path().join("mix.exs"))?;
        Ok(ModuleRenderer::new("elixir")
            .path(dir.path())
            .cmd("elixir --short-version", short.map(output))
            .cmd(
                "elixir --version",
                Some(output(
                    "Erlang/OTP 22 [erts-10.5]\n\nElixir 1.10 (compiled with Erlang/OTP 22)\n",
                )),
            )
            .config(config)
            .collect())
    }

    #[test]
    fn short_version_is_preferred() -> io::Result<()> {
        assert_eq!(
            render(Some("1.11\n"), "")?.as_deref(),
            Some("via \x1b[1;35m\u{1f4a7} v1.11 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn full_version_is_a_fallback() -> io::Result<()> {
        for short in [None, Some(""), Some("unknown option")] {
            assert_eq!(
                render(short, "[elixir]\nformat = \"$version $otp_version\"")?.as_deref(),
                Some("v1.10 22")
            );
        }
        Ok(())
    }
}
