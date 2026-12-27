use std::path::{Path, PathBuf};

use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings};
use crate::segment::Segment;
use crate::xml::{self, Event};

const LANGUAGE: Language = Language {
    name: "dotnet",
    format: "via [$symbol($version )(\u{1f3af} $tfm )]($style)",
    symbol: ".NET ",
    style: "blue bold",
    extensions: &["csproj", "fsproj", "xproj"],
    files: &[
        "global.json",
        "project.json",
        "Directory.Build.props",
        "Directory.Build.targets",
        "Packages.props",
    ],
    ..Language::DEFAULT
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Global,
    Solution,
    Project,
    Other,
}

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, bool) {
    (LANGUAGE.read(reader), reader.bool("heuristic", true))
}

fn kind(path: &Path) -> Option<Kind> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    match name.as_str() {
        "global.json" => return Some(Kind::Global),
        "project.json" => return Some(Kind::Other),
        _ => {}
    }
    match Path::new(&name).extension()?.to_str()? {
        "sln" => Some(Kind::Solution),
        "csproj" | "fsproj" | "xproj" => Some(Kind::Project),
        "props" | "targets" => Some(Kind::Other),
        _ => None,
    }
}

fn dotnet_files(ctx: &Context) -> Vec<(Kind, PathBuf)> {
    ctx.dir()
        .into_iter()
        .flat_map(|dir| dir.files())
        .filter_map(|file| Some((kind(file)?, ctx.current_dir.join(file))))
        .collect()
}

fn target_framework(files: &[(Kind, PathBuf)]) -> Option<String> {
    let (_, path) = files.iter().find(|(kind, _)| *kind == Kind::Project)?;
    let content = read_file(path)?;
    let mut is_framework = false;
    for event in xml::Reader::new(&content, true) {
        match event.ok()? {
            Event::Start(name) => {
                is_framework = matches!(name, "TargetFrameworks" | "TargetFramework");
            }
            Event::Text(text) if is_framework => return Some(text.to_owned()),
            _ => {}
        }
    }
    None
}

fn pinned_version(path: &Path) -> Option<String> {
    ninjson::parse(&read_file(path)?)
        .ok()?
        .get("sdk")?
        .get("version")?
        .as_str()
        .map(str::to_owned)
}

fn nearby_pinned_version(ctx: &Context) -> Option<String> {
    let root = ctx.repo().and_then(|repo| repo.workdir.as_deref());
    let parent = ctx
        .current_dir
        .parent()
        .filter(|_| root != Some(&ctx.current_dir));
    [parent, root]
        .into_iter()
        .flatten()
        .filter(|directory| *directory != ctx.current_dir)
        .find_map(|directory| pinned_version(&directory.join("global.json")))
}

fn active_version(ctx: &Context) -> Option<String> {
    Some(ctx.exec("dotnet", &["--version"])?.stdout.trim().to_owned())
}

fn latest_version(ctx: &Context) -> Option<String> {
    let Some(output) = ctx.exec("dotnet", &["--list-sdks"]) else {
        return active_version(ctx);
    };
    let latest = output
        .stdout
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())?;
    let end = latest.find('[')?.checked_sub(1).filter(|end| *end > 1)?;
    latest.get(..end).map(str::to_owned)
}

fn estimated_version(ctx: &Context, files: &[(Kind, PathBuf)]) -> Option<String> {
    let find = |wanted: Kind| files.iter().find(|(kind, _)| *kind == wanted);
    let (kind, path) = find(Kind::Global)
        .or_else(|| find(Kind::Solution))
        .or_else(|| files.first())?;
    match kind {
        Kind::Global => pinned_version(path),
        Kind::Solution => None,
        Kind::Project | Kind::Other => nearby_pinned_version(ctx),
    }
    .or_else(|| latest_version(ctx))
}

pub fn detect(ctx: &Context) -> Verdict {
    ctx.config.module(LANGUAGE.name, read).0.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, is_estimated) = ctx.config.module(LANGUAGE.name, read);
    let files = dotnet_files(ctx);
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Text(settings.symbol.to_owned())),
            "version" => settings.version(&if is_estimated {
                estimated_version(ctx, &files)
            } else {
                active_version(ctx)
            }?),
            "tfm" => target_framework(&files).map(Value::Text),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::Path;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir, git};

    const PINNED: &str = "{\"sdk\": {\"version\": \"1.2.3\"}}";

    fn render(path: &Path, config: &str) -> Option<String> {
        let output = |text: &str| {
            Some(Output {
                stdout: text.to_owned(),
                stderr: String::new(),
            })
        };
        ModuleRenderer::new("dotnet")
            .path(path)
            .cmd("dotnet --version", output("3.1.103\n"))
            .cmd(
                "dotnet --list-sdks",
                output("2.1.301 [/sdk]\n3.1.201 [/sdk]\n\n"),
            )
            .config(config)
            .collect()
    }

    #[test]
    fn latest_sdk_is_shown() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::write(
            dir.path().join("a.csproj"),
            "<Project><PropertyGroup><TargetFramework>netstandard2.0</TargetFramework></PropertyGroup></Project>",
        )?;
        assert_eq!(
            render(dir.path(), "").as_deref(),
            Some("via \x1b[1;34m.NET v3.1.201 \u{1f3af} netstandard2.0 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn active_sdk_is_shown_without_the_heuristic() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::write(dir.path().join("global.json"), PINNED)?;
        assert_eq!(
            render(
                dir.path(),
                "[dotnet]\nheuristic = false\nformat = \"$version\""
            )
            .as_deref(),
            Some("v3.1.103")
        );
        Ok(())
    }

    #[test]
    fn pinned_version_is_preferred() -> io::Result<()> {
        let config = "[dotnet]\nformat = \"$version\"";
        let dir = TempDir::new()?;
        fs::write(dir.path().join("global.json"), PINNED)?;
        assert_eq!(render(dir.path(), config).as_deref(), Some("v1.2.3"));
        fs::create_dir(dir.path().join("sub"))?;
        fs::write(dir.path().join("sub/a.csproj"), "")?;
        assert_eq!(
            render(&dir.path().join("sub"), config).as_deref(),
            Some("v1.2.3")
        );
        fs::write(dir.path().join("sub/a.sln"), "")?;
        assert_eq!(
            render(&dir.path().join("sub"), config).as_deref(),
            Some("v3.1.201")
        );
        Ok(())
    }

    #[test]
    fn repository_root_limits_the_search() -> io::Result<()> {
        let config = "[dotnet]\nformat = \"$version\"";
        let dir = TempDir::new()?;
        fs::write(dir.path().join("global.json"), PINNED)?;
        let root = dir.path().join("repo");
        fs::create_dir_all(root.join("a/b"))?;
        git(&root, &["init"]);
        fs::write(root.join("a.csproj"), "")?;
        fs::write(root.join("a/b/a.csproj"), "")?;
        assert_eq!(render(&root, config).as_deref(), Some("v3.1.201"));
        fs::write(root.join("global.json"), PINNED.replace("1.2.3", "4.5.6"))?;
        assert_eq!(render(&root.join("a/b"), config).as_deref(), Some("v4.5.6"));
        Ok(())
    }
}
