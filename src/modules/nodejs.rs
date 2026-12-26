use std::cell::LazyCell;

use crate::config::Reader;
use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings};
use crate::regex::Regex;
use crate::segment::Segment;
use crate::semver::{Version, VersionReq};

const LANGUAGE: Language = Language {
    name: "nodejs",
    symbol: "\u{e718} ",
    style: "bold green",
    extensions: &["js", "mjs", "cjs", "ts", "mts", "cts"],
    files: &[
        "package.json",
        ".node-version",
        ".nvmrc",
        "!bunfig.toml",
        "!bun.lock",
        "!bun.lockb",
        "!deno.json",
        "!deno.jsonc",
        "!deno.lock",
    ],
    folders: &["node_modules"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, &'a str) {
    (
        LANGUAGE.read(reader),
        reader.str("not_capable_style", "bold red"),
    )
}

fn engines_version(ctx: &Context) -> Option<String> {
    ninjson::parse(&ctx.read_file_from_pwd("package.json")?)
        .ok()?
        .get("engines")?
        .get("node")?
        .as_str()
        .map(str::to_owned)
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.dir().is_some_and(|dir| dir.has_folder("esy.lock")) {
        return Verdict::Hidden;
    }
    ctx.config.module(LANGUAGE.name, read).0.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, not_capable_style) = ctx.config.module(LANGUAGE.name, read);
    let installed = LazyCell::new(|| Some(ctx.exec("node", &["--version"])?.stdout));
    let engines = LazyCell::new(|| engines_version(ctx));
    let is_capable = || {
        let version = installed
            .as_deref()
            .and_then(|output| Version::parse(Regex::new(r"\d+\.\d+\.\d+")?.find(output)?));
        let requirement = engines.as_deref().and_then(VersionReq::parse);
        version
            .zip(requirement)
            .is_none_or(|(version, requirement)| requirement.matches(&version))
    };
    settings.render_styled(
        ctx,
        &|| {
            if is_capable() {
                settings.style
            } else {
                not_capable_style
            }
        },
        &|variable| match variable {
            "version" => settings.version(installed.as_deref()?.trim_start_matches('v').trim()),
            "engines_version" if !is_capable() => Some(Value::Text(engines.clone()?)),
            _ => None,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn render(dir: &TempDir, config: &str) -> Option<String> {
        ModuleRenderer::new("nodejs")
            .path(dir.path())
            .cmd(
                "node --version",
                Some(Output {
                    stdout: "v12.0.0\n".to_owned(),
                    stderr: String::new(),
                }),
            )
            .config(config)
            .collect()
    }

    #[test]
    fn version_is_shown() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("a.ts"))?;
        assert_eq!(
            render(&dir, "").as_deref(),
            Some("via \x1b[1;32m\u{e718} v12.0.0 \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn other_runtimes_hide_the_module() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("package.json"))?;
        File::create(dir.path().join("bun.lock"))?;
        assert_eq!(render(&dir, ""), None);
        let dir = TempDir::new()?;
        File::create(dir.path().join("package.json"))?;
        fs::create_dir(dir.path().join("esy.lock"))?;
        assert_eq!(render(&dir, ""), None);
        Ok(())
    }

    #[test]
    fn mismatched_engines_change_the_style() -> io::Result<()> {
        let config = "[nodejs]\nformat = \"[$version( $engines_version)]($style)\"";
        for (engines, expected) in [
            (">=12.0.0", "\x1b[1;32mv12.0.0\x1b[0m"),
            ("<12.0.0", "\x1b[1;31mv12.0.0 <12.0.0\x1b[0m"),
            ("latest", "\x1b[1;32mv12.0.0\x1b[0m"),
        ] {
            let dir = TempDir::new()?;
            fs::write(
                dir.path().join("package.json"),
                format!("{{\"engines\": {{\"node\": \"{engines}\"}}}}"),
            )?;
            assert_eq!(render(&dir, config).as_deref(), Some(expected));
        }
        Ok(())
    }
}
