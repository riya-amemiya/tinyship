use crate::config::Reader;
use crate::context::Context;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings};
use crate::regex::Regex;
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "kotlin",
    symbol: "\u{1f17a} ",
    style: "bold blue",
    extensions: &["kt", "kts"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, &'a str) {
    (LANGUAGE.read(reader), reader.str("kotlin_binary", "kotlin"))
}

pub fn detect(ctx: &Context) -> Verdict {
    ctx.config.module(LANGUAGE.name, read).0.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, binary) = ctx.config.module(LANGUAGE.name, read);
    settings.render(ctx, &|variable| match variable {
        "version" => settings.version(
            Regex::new(r"[\d\.]+[\d\.]+[\d\.]+")?
                .find(&ctx.exec(binary, &["-version"])?.into_text())?,
        ),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    #[test]
    fn either_binary_is_used() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("main.kt"))?;
        let render = |config: &str| {
            ModuleRenderer::new("kotlin")
                .path(dir.path())
                .cmd(
                    "kotlin -version",
                    Some(Output {
                        stdout: "Kotlin version 1.4.21-release-411 (JRE 14.0.1+7)\n".to_owned(),
                        stderr: String::new(),
                    }),
                )
                .cmd(
                    "kotlinc -version",
                    Some(Output {
                        stdout: String::new(),
                        stderr: "info: kotlinc-jvm 1.4.22 (JRE 14.0.1+7)\n".to_owned(),
                    }),
                )
                .config(config)
                .collect()
        };
        assert_eq!(
            render("").as_deref(),
            Some("via \x1b[1;34m\u{1f17a} v1.4.21 \x1b[0m")
        );
        assert_eq!(
            render("[kotlin]\nkotlin_binary = \"kotlinc\"\nformat = \"$version\"").as_deref(),
            Some("v1.4.22")
        );
        Ok(())
    }
}
