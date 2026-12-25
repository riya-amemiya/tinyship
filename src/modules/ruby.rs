use crate::config::Reader;
use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings, word};
use crate::regex::Regex;
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "ruby",
    symbol: "\u{1f48e} ",
    style: "bold red",
    extensions: &["rb"],
    files: &["Gemfile", ".ruby-version"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, Vec<&'a str>) {
    (
        LANGUAGE.read(reader),
        reader.strs("detect_variables", &["RUBY_VERSION", "RBENV_VERSION"]),
    )
}

pub fn detect(ctx: &Context) -> Verdict {
    let (settings, variables) = ctx.config.module(LANGUAGE.name, read);
    match settings.matches(ctx) {
        Some(is_match) if is_match || variables.iter().any(|name| ctx.env(name).is_some()) => {
            Verdict::NeedsCommand
        }
        _ => Verdict::Hidden,
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, _) = ctx.config.module(LANGUAGE.name, read);
    settings.render(ctx, &|variable| match variable {
        "version" => settings.version(
            word(&ctx.exec("ruby", &["-v"])?.stdout, 1)?
                .split('p')
                .next()?,
        ),
        "gemset" => Regex::new(r"@(\S+)")?
            .captures(&ctx.exec("rvm", &["current"])?.stdout)?
            .get(1)
            .map(|gemset| Value::Text(gemset.to_owned())),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn render(renderer: ModuleRenderer, dir: &TempDir) -> Option<String> {
        let output = |text: &str| {
            Some(Output {
                stdout: text.to_owned(),
                stderr: String::new(),
            })
        };
        renderer
            .path(dir.path())
            .cmd("ruby -v", output("ruby 2.5.1p57 (2018-03-29) [x]\n"))
            .cmd("rvm current", output("ruby-2.5.1@test\n"))
            .collect()
    }

    #[test]
    fn version_is_shown() -> io::Result<()> {
        let dir = TempDir::new()?;
        let expected = Some("via \x1b[1;31m\u{1f48e} v2.5.1 \x1b[0m");
        assert_eq!(render(ModuleRenderer::new("ruby"), &dir), None);
        assert_eq!(
            render(ModuleRenderer::new("ruby").env("RBENV_VERSION", "x"), &dir).as_deref(),
            expected
        );
        File::create(dir.path().join("Gemfile"))?;
        assert_eq!(
            render(ModuleRenderer::new("ruby"), &dir).as_deref(),
            expected
        );
        Ok(())
    }

    #[test]
    fn gemset_is_shown_on_request() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("a.rb"))?;
        assert_eq!(
            render(
                ModuleRenderer::new("ruby").config("[ruby]\nformat = \"$version@$gemset\""),
                &dir
            )
            .as_deref(),
            Some("v2.5.1@test")
        );
        Ok(())
    }
}
