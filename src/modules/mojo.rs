use std::cell::LazyCell;

use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, word};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "mojo",
    format: "with [$symbol($version )]($style)",
    symbol: "\u{1f525} ",
    style: "bold 208",
    extensions: &["mojo", "\u{1f525}"],
    ..Language::DEFAULT
};

pub fn detect(ctx: &Context) -> Verdict {
    LANGUAGE.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let output = LazyCell::new(|| Some(ctx.exec("mojo", &["--version"])?.stdout));
    LANGUAGE.settings(ctx).render(ctx, &|variable| {
        match variable {
            "version" => word(output.as_deref()?, 1),
            "hash" => word(output.as_deref()?, 2),
            _ => None,
        }
        .map(Value::Text)
    })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn render(output: &str, config: &str) -> io::Result<Option<String>> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("main.mojo"))?;
        Ok(ModuleRenderer::new("mojo")
            .path(dir.path())
            .cmd(
                "mojo --version",
                Some(Output {
                    stdout: output.to_owned(),
                    stderr: String::new(),
                }),
            )
            .config(config)
            .collect())
    }

    #[test]
    fn version_is_shown() -> io::Result<()> {
        assert_eq!(
            render("mojo 24.4.0 (2cb57382)\n", "")?.as_deref(),
            Some("with \x1b[1;38;5;208m\u{1f525} 24.4.0 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn hash_is_optional() -> io::Result<()> {
        let config = "[mojo]\nformat = \"$version( $hash)\"";
        assert_eq!(
            render("mojo 24.4.0 (2cb57382)\n", config)?.as_deref(),
            Some("24.4.0 (2cb57382)")
        );
        assert_eq!(render("mojo 24.4.0\n", config)?.as_deref(), Some("24.4.0"));
        Ok(())
    }
}
