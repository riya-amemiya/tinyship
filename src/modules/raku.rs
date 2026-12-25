use std::cell::LazyCell;

use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, word};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "raku",
    format: "via [$symbol($version-$vm_version )]($style)",
    version_format: "${raw}",
    symbol: "\u{1f98b} ",
    style: "149 bold",
    extensions: &["p6", "pm6", "pod6", "raku", "rakumod"],
    files: &["META6.json"],
    ..Language::DEFAULT
};

fn versions(ctx: &Context) -> Option<(String, String)> {
    let output = ctx.exec("raku", &["--version"])?.stdout;
    let lines: Vec<&str> = output.lines().collect();
    Some((
        word(lines.get(1)?, 5)?.strip_suffix('.')?.to_lowercase(),
        word(lines.get(2)?, 2)?
            .replace("MoarVM", "Moar")
            .to_lowercase(),
    ))
}

pub fn detect(ctx: &Context) -> Verdict {
    LANGUAGE.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = LANGUAGE.settings(ctx);
    let versions = LazyCell::new(|| versions(ctx));
    settings.render(ctx, &|variable| match variable {
        "version" => settings.version(&versions.as_ref()?.0),
        "vm_version" => Some(Value::Text(versions.as_ref()?.1.clone())),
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
    fn both_versions_are_shown() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("a.raku"))?;
        for (vm, expected) in [("MoarVM", "moar"), ("JVM", "jvm")] {
            assert_eq!(
                ModuleRenderer::new("raku")
                    .path(dir.path())
                    .cmd(
                        "raku --version",
                        Some(Output {
                            stdout: format!("Welcome to Rakudo\nImplementing the Raku\u{ae} programming language v6.d.\nBuilt on {vm} version 2021.12.\n"),
                            stderr: String::new(),
                        })
                    )
                    .collect(),
                Some(format!(
                    "via \x1b[1;38;5;149m\u{1f98b} v6.d-{expected} \x1b[0m"
                ))
            );
        }
        Ok(())
    }
}
