use std::path::PathBuf;

use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    symbol: &'a str,
    style: &'a str,
    format: &'a str,
    only_with_files: bool,
    detect_extensions: Vec<&'a str>,
    detect_files: Vec<&'a str>,
    detect_folders: Vec<&'a str>,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        symbol: reader.str("symbol", "\u{1f433} "),
        style: reader.str("style", "blue bold"),
        format: reader.str("format", "via [$symbol$context]($style) "),
        only_with_files: reader.bool("only_with_files", true),
        detect_extensions: reader.strs("detect_extensions", &[]),
        detect_files: reader.strs(
            "detect_files",
            &[
                "compose.yml",
                "compose.yaml",
                "docker-compose.yml",
                "docker-compose.yaml",
                "Dockerfile",
            ],
        ),
        detect_folders: reader.strs("detect_folders", &[]),
    }
}

fn name(ctx: &Context) -> Option<String> {
    let home = ctx.home()?;
    ["DOCKER_MACHINE_NAME", "DOCKER_HOST", "DOCKER_CONTEXT"]
        .into_iter()
        .find_map(|variable| ctx.env(variable))
        .or_else(|| {
            let directory = ctx
                .env_os("DOCKER_CONFIG")
                .map_or_else(|| home.join(".docker"), PathBuf::from);
            Some(
                ninjson::parse(&read_file(&directory.join("config.json"))?)
                    .ok()?
                    .get("currentContext")?
                    .as_str()?
                    .to_owned(),
            )
        })
        .filter(|name| {
            !matches!(name.as_str(), "default" | "desktop-linux") && !name.starts_with("unix://")
        })
}

pub fn detect(ctx: &Context) -> Verdict {
    let settings = ctx.config.module("docker_context", read);
    if settings.only_with_files
        && ctx.dir_matches(
            &settings.detect_files,
            &settings.detect_extensions,
            &settings.detect_folders,
        ) != Some(true)
    {
        Verdict::Hidden
    } else {
        Verdict::Ready
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("docker_context", read);
    let name = name(ctx)?;
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "context" => Some(Value::Text(name.clone())),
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

    const ANYWHERE: &str = "[docker_context]\nonly_with_files = false\nformat = \"$context\"";
    const CONTEXT: &str = "{\"currentContext\": \"starship\"}";

    fn renderer(document: &str) -> io::Result<(TempDir, ModuleRenderer)> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join(".docker"))?;
        fs::create_dir(dir.path().join("project"))?;
        fs::write(dir.path().join(".docker/config.json"), document)?;
        let renderer = ModuleRenderer::new("docker_context")
            .home(dir.path())
            .path(dir.path().join("project"));
        Ok((dir, renderer))
    }

    #[test]
    fn directory_without_files_is_hidden() -> io::Result<()> {
        let (dir, renderer) = renderer(CONTEXT)?;
        assert_eq!(renderer.collect(), None);
        assert_eq!(
            ModuleRenderer::new("docker_context")
                .home(dir.path())
                .path(dir.path().join("missing"))
                .collect(),
            None
        );
        Ok(())
    }

    #[test]
    fn directory_with_a_file_is_shown() -> io::Result<()> {
        for file in [
            "compose.yml",
            "compose.yaml",
            "docker-compose.yml",
            "docker-compose.yaml",
            "Dockerfile",
        ] {
            let (dir, renderer) = renderer(CONTEXT)?;
            fs::write(dir.path().join("project").join(file), "")?;
            assert_eq!(
                renderer.collect().as_deref(),
                Some("via \x1b[1;34m\u{1f433} starship\x1b[0m "),
                "{file}"
            );
        }
        Ok(())
    }

    #[test]
    fn detection_is_configurable() -> io::Result<()> {
        for detection in [
            "detect_files = [\"a.x\"]",
            "detect_extensions = [\"x\"]",
            "detect_folders = [\"b\"]",
            "only_with_files = false",
        ] {
            let (dir, renderer) = renderer(CONTEXT)?;
            fs::write(dir.path().join("project/a.x"), "")?;
            fs::create_dir(dir.path().join("project/b"))?;
            assert_eq!(
                renderer
                    .config(&format!(
                        "[docker_context]\nformat = \"$context\"\n{detection}"
                    ))
                    .collect()
                    .as_deref(),
                Some("starship"),
                "{detection}"
            );
        }
        Ok(())
    }

    #[test]
    fn missing_home_directory_is_hidden() {
        assert_eq!(
            ModuleRenderer::new("docker_context")
                .env("DOCKER_HOST", "x")
                .config(ANYWHERE)
                .collect(),
            None
        );
    }

    #[test]
    fn configuration_directory_comes_from_the_environment() -> io::Result<()> {
        let (dir, renderer) = renderer(CONTEXT)?;
        fs::write(
            dir.path().join("project/config.json"),
            "{\"currentContext\": \"other\"}",
        )?;
        assert_eq!(
            renderer
                .env(
                    "DOCKER_CONFIG",
                    &dir.path().join("project").to_string_lossy()
                )
                .config(ANYWHERE)
                .collect()
                .as_deref(),
            Some("other")
        );
        Ok(())
    }

    #[test]
    fn first_variable_wins() -> io::Result<()> {
        let names = ["DOCKER_MACHINE_NAME", "DOCKER_HOST", "DOCKER_CONTEXT"];
        for (index, name) in names.iter().enumerate() {
            let (_dir, renderer) = renderer(CONTEXT)?;
            assert_eq!(
                names[index..]
                    .iter()
                    .fold(renderer, |renderer, name| renderer.env(name, name))
                    .config(ANYWHERE)
                    .collect()
                    .as_deref(),
                Some(*name)
            );
        }
        Ok(())
    }

    #[test]
    fn default_contexts_are_hidden() -> io::Result<()> {
        for name in ["default", "desktop-linux", "unix:///run/docker.sock"] {
            let (_dir, from_file) = renderer(&format!("{{\"currentContext\": \"{name}\"}}"))?;
            assert_eq!(from_file.config(ANYWHERE).collect(), None, "{name}");
            let (_dir, from_env) = renderer(CONTEXT)?;
            assert_eq!(
                from_env
                    .env("DOCKER_CONTEXT", name)
                    .config(ANYWHERE)
                    .collect(),
                None,
                "{name}"
            );
        }
        Ok(())
    }

    #[test]
    fn unusable_configuration_file_is_hidden() -> io::Result<()> {
        for document in ["", "{", "{}", "{\"currentContext\": 1}"] {
            let (_dir, renderer) = renderer(document)?;
            assert_eq!(renderer.config(ANYWHERE).collect(), None, "{document}");
        }
        let (dir, renderer) = renderer(CONTEXT)?;
        fs::remove_file(dir.path().join(".docker/config.json"))?;
        assert_eq!(renderer.config(ANYWHERE).collect(), None);
        Ok(())
    }
}
