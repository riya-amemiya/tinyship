use crate::config::Reader;
use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "odin",
    symbol: "\u{d8} ",
    style: "bold bright-blue",
    extensions: &["odin"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, bool) {
    (LANGUAGE.read(reader), reader.bool("show_commit", false))
}

pub fn detect(ctx: &Context) -> Verdict {
    ctx.config.module(LANGUAGE.name, read).0.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, shows_commit) = ctx.config.module(LANGUAGE.name, read);
    settings.render(ctx, &|variable| match variable {
        "version" => {
            let output = ctx.exec("odin", &["version"])?.stdout;
            let version = output.split(' ').next_back()?.trim();
            Some(Value::Text(
                if shows_commit {
                    version
                } else {
                    version.split(':').next()?.trim()
                }
                .to_owned(),
            ))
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
    fn commit_is_shown_on_request() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("main.odin"))?;
        let render = |config: &str| {
            ModuleRenderer::new("odin")
                .path(dir.path())
                .cmd(
                    "odin version",
                    Some(Output {
                        stdout: "odin version dev-2024-03:fc587c507\n".to_owned(),
                        stderr: String::new(),
                    }),
                )
                .config(config)
                .collect()
        };
        assert_eq!(
            render("").as_deref(),
            Some("via \x1b[1;94m\u{d8} dev-2024-03 \x1b[0m")
        );
        assert_eq!(
            render("[odin]\nshow_commit = true\nformat = \"$version\"").as_deref(),
            Some("dev-2024-03:fc587c507")
        );
        Ok(())
    }
}
