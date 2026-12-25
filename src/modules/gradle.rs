use std::path::Path;

use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "gradle",
    symbol: "\u{1f176} ",
    style: "bold bright-cyan",
    extensions: &["gradle", "gradle.kts"],
    folders: &["gradle"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, bool) {
    (LANGUAGE.read(reader), reader.bool("recursive", false))
}

pub fn wrapper_version<'a>(properties: &'a str, prefix: &str) -> Option<&'a str> {
    let (_, archive) = properties
        .lines()
        .find(|line| line.starts_with("distributionUrl="))?
        .rsplit_once('/')?;
    Some(archive.strip_prefix(prefix)?.rsplit_once('-')?.0)
}

fn wrapper_properties(ctx: &Context, is_recursive: bool) -> Option<String> {
    let read =
        |directory: &Path| read_file(&directory.join("gradle/wrapper/gradle-wrapper.properties"));
    ctx.dir()?
        .has_folder("gradle")
        .then(|| read(&ctx.current_dir))
        .flatten()
        .or_else(|| {
            is_recursive
                .then(|| ctx.current_dir.ancestors().skip(1).find_map(read))
                .flatten()
        })
}

pub fn detect(ctx: &Context) -> Verdict {
    match ctx.config.module(LANGUAGE.name, read).0.matches(ctx) {
        Some(true) => Verdict::Ready,
        _ => Verdict::Hidden,
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, is_recursive) = ctx.config.module(LANGUAGE.name, read);
    settings.render(ctx, &|variable| match variable {
        "version" => settings.version(wrapper_version(
            &wrapper_properties(ctx, is_recursive)?,
            "gradle-",
        )?),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use crate::testing::{ModuleRenderer, TempDir};

    fn project() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        fs::create_dir_all(dir.path().join("gradle/wrapper"))?;
        fs::write(
            dir.path().join("gradle/wrapper/gradle-wrapper.properties"),
            "distributionBase=x\ndistributionUrl=https\\://x/gradle-7.5.1-bin.zip\n",
        )?;
        fs::create_dir(dir.path().join("sub"))?;
        fs::write(dir.path().join("sub/build.gradle"), "")?;
        Ok(dir)
    }

    #[test]
    fn wrapper_version_is_shown() -> io::Result<()> {
        let dir = project()?;
        assert_eq!(
            ModuleRenderer::new("gradle")
                .path(dir.path())
                .collect()
                .as_deref(),
            Some("via \x1b[1;96m\u{1f176} v7.5.1 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn parent_wrapper_is_used_on_request() -> io::Result<()> {
        let dir = project()?;
        let render = |config: &str| {
            ModuleRenderer::new("gradle")
                .path(dir.path().join("sub"))
                .config(&format!("[gradle]\nformat = \"<$version>\"\n{config}"))
                .collect()
        };
        assert_eq!(render("").as_deref(), Some("<>"));
        assert_eq!(render("recursive = true").as_deref(), Some("<v7.5.1>"));
        Ok(())
    }

    #[test]
    fn other_folder_is_hidden() -> io::Result<()> {
        assert_eq!(
            ModuleRenderer::new("gradle")
                .path(TempDir::new()?.path())
                .collect(),
            None
        );
        Ok(())
    }
}
