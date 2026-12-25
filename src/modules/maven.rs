use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::modules::Verdict;
use crate::modules::gradle::wrapper_version;
use crate::modules::language::{Language, Settings};
use crate::segment::Segment;

const PROPERTIES: &str = ".mvn/wrapper/maven-wrapper.properties";
const LANGUAGE: Language = Language {
    name: "maven",
    symbol: "\u{1f17c} ",
    style: "bold bright-cyan",
    files: &["pom.xml"],
    folders: &[".mvn"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, bool) {
    (LANGUAGE.read(reader), reader.bool("recursive", false))
}

fn wrapper_properties(ctx: &Context, is_recursive: bool) -> Option<String> {
    ctx.dir()?
        .has_folder(".mvn")
        .then(|| read_file(&ctx.current_dir.join(PROPERTIES)))
        .flatten()
        .or_else(|| {
            is_recursive
                .then(|| ctx.find_in_ancestors(&[], &[".mvn"]))
                .flatten()
                .and_then(|directory| read_file(&directory.join(PROPERTIES)))
        })
}

pub fn detect(ctx: &Context) -> Verdict {
    let (settings, is_recursive) = ctx.config.module(LANGUAGE.name, read);
    match settings.matches(ctx) {
        Some(is_match) if is_match || wrapper_properties(ctx, is_recursive).is_some() => {
            Verdict::Ready
        }
        _ => Verdict::Hidden,
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, is_recursive) = ctx.config.module(LANGUAGE.name, read);
    settings.render(ctx, &|variable| match variable {
        "version" => settings.version(wrapper_version(
            &wrapper_properties(ctx, is_recursive)?,
            "apache-maven-",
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
        fs::create_dir_all(dir.path().join(".mvn/wrapper"))?;
        fs::write(
            dir.path().join(super::PROPERTIES),
            "distributionUrl=https://x/3.9.12/apache-maven-3.9.12-bin.zip",
        )?;
        fs::create_dir(dir.path().join("sub"))?;
        Ok(dir)
    }

    #[test]
    fn wrapper_version_is_shown() -> io::Result<()> {
        let dir = project()?;
        assert_eq!(
            ModuleRenderer::new("maven")
                .path(dir.path())
                .collect()
                .as_deref(),
            Some("via \x1b[1;96m\u{1f17c} v3.9.12 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn parent_wrapper_is_used_on_request() -> io::Result<()> {
        let dir = project()?;
        let render = |config: &str| {
            ModuleRenderer::new("maven")
                .path(dir.path().join("sub"))
                .config(&format!("[maven]\nformat = \"<$version>\"\n{config}"))
                .collect()
        };
        assert_eq!(render(""), None);
        assert_eq!(render("recursive = true").as_deref(), Some("<v3.9.12>"));
        Ok(())
    }

    #[test]
    fn project_without_a_wrapper_has_no_version() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::write(dir.path().join("pom.xml"), "")?;
        assert_eq!(
            ModuleRenderer::new("maven")
                .path(dir.path())
                .collect()
                .as_deref(),
            Some("via \x1b[1;96m\u{1f17c} \x1b[0m")
        );
        Ok(())
    }
}
