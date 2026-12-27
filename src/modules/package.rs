use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::regex::Regex;
use crate::segment::Segment;
use crate::toml::{self, Table};
use crate::version;
use crate::xml::{self, Event};
use crate::yaml::{self, Field};
use crate::{ini, json};

struct Settings<'a> {
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
    display_private: bool,
    version_format: &'a str,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        format: reader.str("format", "is [$symbol$version]($style) "),
        symbol: reader.str("symbol", "\u{1f4e6} "),
        style: reader.str("style", "208 bold"),
        display_private: reader.bool("display_private", false),
        version_format: reader.str("version_format", "v${raw}"),
    }
}

fn formatted(version: &str, version_format: &str) -> Option<String> {
    version::format_module_version(
        version.replace('"', "").trim().trim_start_matches('v'),
        version_format,
    )
}

fn lookup<'a>(table: &'a Table, path: &[&str]) -> Option<&'a toml::Value> {
    let (first, rest) = path.split_first()?;
    rest.iter()
        .try_fold(toml::get(table, first)?, |value, key| value.get(key))
}

fn text_at(table: &Table, path: &[&str]) -> Option<String> {
    lookup(table, path)?.as_str().map(str::to_owned)
}

fn captured(content: &str, pattern: &str) -> Option<String> {
    Regex::new(pattern)?
        .captures(content)?
        .name("version")
        .map(str::to_owned)
}

fn cargo(ctx: &Context) -> Option<String> {
    let manifest = toml::parse(&ctx.read_file_from_pwd("Cargo.toml")?)?;
    if let Some(version) = text_at(&manifest, &["package", "version"]) {
        return Some(version);
    }
    let path = ["workspace", "package", "version"];
    let is_inherited = lookup(&manifest, &["package", "version", "workspace"])
        .and_then(toml::Value::as_bool)
        == Some(true);
    if !is_inherited || toml::get(&manifest, "workspace").is_some() {
        return text_at(&manifest, &path);
    }
    let workspace = ctx
        .current_dir
        .ancestors()
        .skip(1)
        .find_map(|directory| read_file(&directory.join("Cargo.toml")))?;
    text_at(&toml::parse(&workspace)?, &path)
}

fn nimble(ctx: &Context) -> Option<String> {
    let mut files: Vec<_> = ctx
        .dir()?
        .files()
        .filter(|file| {
            file.extension()
                .is_some_and(|extension| extension == "nimble")
        })
        .collect();
    files.sort();
    files.into_iter().find_map(|file| {
        captured(
            &read_file(&ctx.current_dir.join(file))?,
            r#"(?m)^\s*version\s*=\s*"(?P<version>[^"]+)""#,
        )
    })
}

fn json_version(ctx: &Context, file: &str) -> Option<String> {
    let content = ctx.read_file_from_pwd(file)?;
    if file.ends_with(".jsonc") {
        json::parse_jsonc(&content)?
            .get("version")?
            .as_str()
            .map(str::to_owned)
    } else {
        ninjson::parse(&content)
            .ok()?
            .get("version")?
            .as_str()
            .map(str::to_owned)
    }
}

fn node(ctx: &Context, settings: &Settings) -> Option<String> {
    let package = ninjson::parse(&ctx.read_file_from_pwd("package.json")?).ok()?;
    let is_private = package.get("private") == Some(&ninjson::Value::Bool(true));
    if is_private && !settings.display_private {
        return None;
    }
    let version = package
        .get("version")?
        .as_str()
        .filter(|version| *version != "null")?;
    formatted(version, settings.version_format).map(|version| {
        if version == "v0.0.0-development" || version.starts_with("v0.0.0-semantic") {
            "semantic".to_owned()
        } else {
            version
        }
    })
}

fn jsr(ctx: &Context) -> Option<String> {
    let file = ["deno.json", "deno.jsonc", "jsr.json", "jsr.jsonc"]
        .into_iter()
        .find(|file| ctx.read_file_from_pwd(file).is_some())?;
    json_version(ctx, file)
}

fn pyproject(ctx: &Context) -> Option<String> {
    let project = toml::parse(&ctx.read_file_from_pwd("pyproject.toml")?)?;
    let dynamic = || {
        lookup(&project, &["project", "dynamic"])?
            .as_array()?
            .iter()
            .any(|field| field.as_str() == Some("version"))
            .then_some(())?;
        let path = text_at(&project, &["tool", "hatch", "version", "path"])?;
        captured(
            &read_file(&ctx.current_dir.join(path))?,
            r#"(__version__|VERSION)\s*=\s*["'](?P<version>[^"']+)["']"#,
        )
        .filter(|version| version::parses_as_general(version))
    };
    text_at(&project, &["project", "version"])
        .or_else(dynamic)
        .or_else(|| text_at(&project, &["tool", "poetry", "version"]))
}

fn setup_cfg(ctx: &Context) -> Option<String> {
    ini::parse(&ctx.read_file_from_pwd("setup.cfg")?)?
        .get(Some("metadata"), "version")
        .filter(|version| !version.starts_with("attr:") && !version.starts_with("file:"))
        .map(str::to_owned)
}

fn gradle(ctx: &Context) -> Option<String> {
    ctx.read_file_from_pwd("gradle.properties")
        .and_then(|content| captured(&content, r"(?m)^\s*version\s*=\s*(?P<version>.*)"))
        .or_else(|| {
            captured(
                &ctx.read_file_from_pwd("build.gradle")
                    .or_else(|| ctx.read_file_from_pwd("build.gradle.kts"))?,
                r#"(?m)^version( |\s*=\s*)['"](?P<version>[^'"]+)['"]$"#,
            )
        })
}

fn julia(ctx: &Context) -> Option<String> {
    text_at(
        &toml::parse(&ctx.read_file_from_pwd("Project.toml")?)?,
        &["version"],
    )
}

fn yaml_version(ctx: &Context, file: &str) -> Option<String> {
    match yaml::field(&ctx.read_file_from_pwd(file)?, &["version"])? {
        Field::Text(version) => Some(version),
        _ => None,
    }
}

fn maven(ctx: &Context) -> Option<String> {
    let content = ctx.read_file_from_pwd("pom.xml")?;
    let mut is_version = false;
    let mut depth = 0;
    for event in xml::Reader::new(&content, true) {
        match event.ok()? {
            Event::Start(name) => {
                is_version = depth == 1 && name == "version";
                depth += 1;
            }
            Event::End(_) => {
                is_version = false;
                depth -= 1;
            }
            Event::Text(text) if is_version => {
                return (!text.starts_with('$')).then(|| text.to_owned());
            }
            _ => {}
        }
    }
    None
}

fn meson(ctx: &Context) -> Option<String> {
    captured(
        &ctx.read_file_from_pwd("meson.build")?
            .split_ascii_whitespace()
            .collect::<String>(),
        r"project\([^())]*,version:'(?P<version>[^']+)'[^())]*\)",
    )
}

fn matched(ctx: &Context, file: &str, pattern: &str) -> Option<String> {
    captured(&ctx.read_file_from_pwd(file)?, pattern)
}

fn package_version(ctx: &Context, settings: &Settings) -> Option<String> {
    let format = |version: Option<String>| formatted(&version?, settings.version_format);
    format(cargo(ctx))
        .or_else(|| format(nimble(ctx)))
        .or_else(|| node(ctx, settings))
        .or_else(|| format(jsr(ctx)))
        .or_else(|| format(pyproject(ctx)))
        .or_else(|| format(setup_cfg(ctx)))
        .or_else(|| format(json_version(ctx, "composer.json")))
        .or_else(|| format(gradle(ctx)))
        .or_else(|| format(julia(ctx)))
        .or_else(|| {
            format(matched(
                ctx,
                "mix.exs",
                r#"(?m)version: "(?P<version>[^"]+)""#,
            ))
        })
        .or_else(|| format(yaml_version(ctx, "Chart.yaml")))
        .or_else(|| format(maven(ctx)))
        .or_else(|| format(meson(ctx)))
        .or_else(|| format(yaml_version(ctx, "shard.yml")))
        .or_else(|| {
            format(matched(
                ctx,
                "v.mod",
                r"(?m)^\s*version\s*:\s*'(?P<version>[^']+)'",
            ))
        })
        .or_else(|| format(json_version(ctx, "vpkg.json")))
        .or_else(|| {
            format(matched(
                ctx,
                "build.sbt",
                r"(?m)^(.*/)*\s*version\s*:=\s*.(?P<version>[\d\.]+)",
            ))
        })
        .or_else(|| format(yaml_version(ctx, "daml.yaml")))
        .or_else(|| format(yaml_version(ctx, "pubspec.yaml")))
        .or_else(|| {
            format(matched(
                ctx,
                "DESCRIPTION",
                r"(?m)^Version:\s*(?P<version>.*$)",
            ))
        })
        .or_else(|| format(yaml_version(ctx, "galaxy.yml")))
        .or_else(|| {
            format(matched(
                ctx,
                "build.zig.zon",
                r#"(?m)^\s*\.version\s*=\s*"(?P<version>[^"]+)""#,
            ))
        })
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.dir().is_some() {
        Verdict::Ready
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("package", read);
    let version = package_version(ctx, &settings)?;
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "version" => Some(Value::Text(version.clone())),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use crate::testing::{ModuleRenderer, TempDir};

    fn version(files: &[(&str, &str)], config: &str) -> io::Result<Option<String>> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join("sub"))?;
        for (name, content) in files {
            fs::write(dir.path().join(name), content)?;
        }
        Ok(ModuleRenderer::new("package")
            .path(dir.path().join("sub"))
            .config(&format!("[package]\nformat = \"$version\"\n{config}"))
            .collect())
    }

    #[test]
    fn default_format_is_used() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::write(dir.path().join("package.json"), "{\"version\": \"1.0\"}")?;
        assert_eq!(
            ModuleRenderer::new("package")
                .path(dir.path())
                .collect()
                .as_deref(),
            Some("is \x1b[1;38;5;208m\u{1f4e6} v1.0\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn versions_are_extracted() -> io::Result<()> {
        for (file, content, expected) in [
            (
                "Cargo.toml",
                "[package]\nversion = \"0.1.0\"",
                Some("v0.1.0"),
            ),
            ("Cargo.toml", "[package]\nname = \"x\"", None),
            (
                "Cargo.toml",
                "[package]\nversion.workspace = true\n[workspace.package]\nversion = \"0.2.0\"",
                Some("v0.2.0"),
            ),
            (
                "Cargo.toml",
                "[workspace.package]\nversion = \"0.3.0\"",
                Some("v0.3.0"),
            ),
            ("a.nimble", "version = \"0.1.4\"\n", Some("v0.1.4")),
            ("package.json", "{\"version\": \"v1.2\"}", Some("v1.2")),
            ("package.json", "{\"version\": \"null\"}", None),
            (
                "package.json",
                "{\"version\": \"0.0.0-development\"}",
                Some("semantic"),
            ),
            (
                "package.json",
                "{\"version\": \"1\", \"private\": true}",
                None,
            ),
            (
                "deno.jsonc",
                "{\"version\": \"0.1\", /* x */}",
                Some("v0.1"),
            ),
            (
                "pyproject.toml",
                "[project]\nversion = \"0.1.0\"",
                Some("v0.1.0"),
            ),
            (
                "pyproject.toml",
                "[tool.poetry]\nversion = \"0.2.0\"",
                Some("v0.2.0"),
            ),
            ("setup.cfg", "[metadata]\nversion = 0.1.0", Some("v0.1.0")),
            ("setup.cfg", "[metadata]\nversion = attr: x.y", None),
            ("composer.json", "{\"version\": \"1.0.0\"}", Some("v1.0.0")),
            ("gradle.properties", "x=1\nversion=1.2.3\n", Some("v1.2.3")),
            ("build.gradle", "version = '0.1.0'\n", Some("v0.1.0")),
            ("build.gradle.kts", "version \"0.2.0\"\n", Some("v0.2.0")),
            ("Project.toml", "version = \"0.1.0\"", Some("v0.1.0")),
            ("mix.exs", "x,\n  version: \"1.2.3\",", Some("v1.2.3")),
            ("Chart.yaml", "version: 0.2.0\n", Some("v0.2.0")),
            (
                "pom.xml",
                "<project><parent><version>9</version></parent><version>0.3</version></project>",
                Some("v0.3"),
            ),
            (
                "pom.xml",
                "<project><version>${x}</version></project>",
                None,
            ),
            (
                "meson.build",
                "project( 'x', 'c',\n  version : '0.1.0' )",
                Some("v0.1.0"),
            ),
            ("shard.yml", "version: 1.2.3\n", Some("v1.2.3")),
            ("v.mod", "Module {\n\tversion: '1.2.3'\n}", Some("v1.2.3")),
            ("vpkg.json", "{\"version\": \"0.1.0\"}", Some("v0.1.0")),
            ("build.sbt", "version := \"1.2.3\"\n", Some("v1.2.3")),
            ("daml.yaml", "version: 6.5.4\n", Some("v6.5.4")),
            ("pubspec.yaml", "version: 1.0.0+1\n", Some("v1.0.0+1")),
            ("DESCRIPTION", "Package: x\nVersion: 1.0\n", Some("v1.0")),
            ("galaxy.yml", "version: 1.0.0\n", Some("v1.0.0")),
            (
                "build.zig.zon",
                ".{\n .version = \"0.1.0\",",
                Some("v0.1.0"),
            ),
            ("other", "version = 1", None),
        ] {
            assert_eq!(
                version(&[(&format!("sub/{file}"), content)], "")?.as_deref(),
                expected,
                "{file} {content}"
            );
        }
        Ok(())
    }

    #[test]
    fn workspace_version_comes_from_an_ancestor() -> io::Result<()> {
        let member = ("sub/Cargo.toml", "[package]\nversion.workspace = true");
        assert_eq!(
            version(
                &[
                    member,
                    ("Cargo.toml", "[workspace.package]\nversion = \"0.4.0\"")
                ],
                ""
            )?
            .as_deref(),
            Some("v0.4.0")
        );
        assert_eq!(version(&[member, ("Cargo.toml", "[")], "")?, None);
        Ok(())
    }

    #[test]
    fn private_package_is_shown_on_request() -> io::Result<()> {
        assert_eq!(
            version(
                &[(
                    "sub/package.json",
                    "{\"version\": \"0.1\", \"private\": true}"
                )],
                "display_private = true"
            )?
            .as_deref(),
            Some("v0.1")
        );
        Ok(())
    }

    #[test]
    fn dynamic_python_version_is_read_from_the_source() -> io::Result<()> {
        let project = (
            "sub/pyproject.toml",
            "[project]\ndynamic = [\"version\"]\n[tool.hatch.version]\npath = \"about.py\"",
        );
        assert_eq!(
            version(&[project, ("sub/about.py", "__version__ = '1.2.3'\n")], "")?.as_deref(),
            Some("v1.2.3")
        );
        assert_eq!(
            version(&[project, ("sub/about.py", "VERSION = 'a b'\n")], "")?,
            None
        );
        Ok(())
    }
}
