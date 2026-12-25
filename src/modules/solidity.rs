use crate::config::Reader;
use crate::context::Context;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "solidity",
    format: "via [$symbol($version)]($style)",
    version_format: "v${major}.${minor}.${patch}",
    symbol: "S ",
    style: "bold blue",
    extensions: &["sol"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, Vec<&'a str>) {
    (
        LANGUAGE.read(reader),
        reader.strs_or_str("compiler", &["solc"]),
    )
}

pub fn detect(ctx: &Context) -> Verdict {
    ctx.config.module(LANGUAGE.name, read).0.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, compilers) = ctx.config.module(LANGUAGE.name, read);
    settings.render(ctx, &|variable| match variable {
        "version" => {
            let output = compilers
                .iter()
                .find_map(|compiler| ctx.exec(compiler, &["--version"]))?
                .into_text();
            settings.version(
                output
                    .split_whitespace()
                    .nth(7)
                    .unwrap_or(&output)
                    .split_terminator('+')
                    .next()?,
            )
        }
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
    fn either_compiler_is_used() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("a.sol"))?;
        let render = |config: &str| {
            let output = |text: &str| {
                Some(Output {
                    stdout: text.to_owned(),
                    stderr: String::new(),
                })
            };
            ModuleRenderer::new("solidity")
                .path(dir.path())
                .cmd(
                    "solc --version",
                    output("solc, the solidity compiler commandline interface\nVersion: 0.8.16+commit.07a7930e.Linux.g++"),
                )
                .cmd("solcjs --version", output("0.8.15+commit.e14f2714.Emscripten.clang"))
                .config(config)
                .collect()
        };
        assert_eq!(
            render("").as_deref(),
            Some("via \x1b[1;34mS v0.8.16\x1b[0m")
        );
        assert_eq!(
            render("[solidity]\ncompiler = [\"missing\", \"solcjs\"]\nformat = \"$version\"")
                .as_deref(),
            Some("v0.8.15")
        );
        Ok(())
    }
}
