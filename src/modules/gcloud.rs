use std::cell::OnceCell;
use std::path::PathBuf;

use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::{self, Value};
use crate::ini;
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
    region_aliases: Vec<(&'a str, &'a str)>,
    project_aliases: Vec<(&'a str, &'a str)>,
    detect_env_vars: Vec<&'a str>,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        format: reader.str(
            "format",
            "on [$symbol$account(@$domain)(\\($region\\))]($style) ",
        ),
        symbol: reader.str("symbol", "\u{2601}\u{fe0f}  "),
        style: reader.str("style", "bold blue"),
        region_aliases: reader.str_map("region_aliases"),
        project_aliases: reader.str_map("project_aliases"),
        detect_env_vars: reader.strs("detect_env_vars", &[]),
    }
}

pub fn alias(name: String, aliases: &[(&str, &str)]) -> Value {
    Value::Text(
        aliases
            .iter()
            .find(|(key, _)| *key == name)
            .map_or(name, |(_, alias)| (*alias).to_owned()),
    )
}

pub fn detect(_ctx: &Context) -> Verdict {
    Verdict::Ready
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("gcloud", read);
    if !ctx.detect_env_vars(&settings.detect_env_vars) {
        return None;
    }
    let directory = ctx
        .env("CLOUDSDK_CONFIG")
        .map(PathBuf::from)
        .or_else(|| Some(ctx.home()?.join(".config/gcloud")))?;
    let name = ctx.env("CLOUDSDK_ACTIVE_CONFIG_NAME").or_else(|| {
        read_file(&directory.join("active_config"))?
            .lines()
            .next()
            .map(str::to_owned)
    })?;
    if name == "NONE" {
        return None;
    }
    let loaded = OnceCell::new();
    let property = |section: &str, key: &str| {
        loaded
            .get_or_init(|| {
                ini::parse(&read_file(
                    &directory.join(format!("configurations/config_{name}")),
                )?)
            })
            .as_ref()?
            .get(Some(section), key)
            .map(str::to_owned)
    };
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "account" => {
                let account = property("core", "account")?;
                Some(Value::Text(
                    account
                        .split_once('@')
                        .map_or(account.as_str(), |(user, _)| user)
                        .to_owned(),
                ))
            }
            "domain" => Some(Value::Text(
                property("core", "account")?.split_once('@')?.1.to_owned(),
            )),
            "region" => ctx
                .env("CLOUDSDK_COMPUTE_REGION")
                .or_else(|| property("compute", "region"))
                .map(|region| alias(region, &settings.region_aliases)),
            "project" => ctx
                .env("CLOUDSDK_CORE_PROJECT")
                .or_else(|| property("core", "project"))
                .map(|project| alias(project, &settings.project_aliases)),
            "active" => Some(Value::Text(name.clone())),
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

    const PROPERTIES: &str =
        "[core]\naccount = foo@example.com\nproject = abc\n\n[compute]\nregion = europe-west1\n";

    fn renderer(active: &str, properties: &str) -> io::Result<(TempDir, ModuleRenderer)> {
        let dir = TempDir::new()?;
        let root = dir.path().join(".config/gcloud");
        fs::create_dir_all(root.join("configurations"))?;
        fs::write(root.join("active_config"), active)?;
        fs::write(root.join("configurations/config_default"), properties)?;
        let renderer = ModuleRenderer::new("gcloud").home(dir.path());
        Ok((dir, renderer))
    }

    #[test]
    fn missing_configuration_is_hidden() -> io::Result<()> {
        let dir = TempDir::new()?;
        assert_eq!(ModuleRenderer::new("gcloud").collect(), None);
        assert_eq!(
            ModuleRenderer::new("gcloud").home(dir.path()).collect(),
            None
        );
        Ok(())
    }

    #[test]
    fn account_and_region_are_shown() -> io::Result<()> {
        let (_dir, renderer) = renderer("default\n", PROPERTIES)?;
        assert_eq!(
            renderer.collect().as_deref(),
            Some("on \x1b[1;34m\u{2601}\u{fe0f}  foo@example.com(europe-west1)\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn account_without_a_domain_is_shown() -> io::Result<()> {
        let (_dir, renderer) = renderer("default", "[core]\naccount = foo\n")?;
        assert_eq!(
            renderer
                .config("[gcloud]\nformat = \"$account(@$domain)$project$region\"")
                .collect()
                .as_deref(),
            Some("foo")
        );
        Ok(())
    }

    #[test]
    fn aliases_replace_names() -> io::Result<()> {
        let (_dir, renderer) = renderer("default", PROPERTIES)?;
        assert_eq!(
            renderer
                .config("[gcloud]\nformat = \"$region $project\"\nregion_aliases = { europe-west1 = \"ew1\" }\nproject_aliases = { abc = \"x\" }")
                .collect()
                .as_deref(),
            Some("ew1 x")
        );
        Ok(())
    }

    #[test]
    fn environment_overrides_the_configuration() -> io::Result<()> {
        let (dir, _) = renderer("other", PROPERTIES)?;
        assert_eq!(
            ModuleRenderer::new("gcloud")
                .env(
                    "CLOUDSDK_CONFIG",
                    &dir.path().join(".config/gcloud").to_string_lossy()
                )
                .env("CLOUDSDK_ACTIVE_CONFIG_NAME", "default")
                .env("CLOUDSDK_COMPUTE_REGION", "r")
                .env("CLOUDSDK_CORE_PROJECT", "p")
                .config("[gcloud]\nformat = \"$active $account $region $project\"")
                .collect()
                .as_deref(),
            Some("default foo r p")
        );
        Ok(())
    }

    #[test]
    fn inactive_configuration_is_hidden() -> io::Result<()> {
        let (_dir, renderer) = renderer("NONE", PROPERTIES)?;
        assert_eq!(renderer.collect(), None);
        Ok(())
    }

    #[test]
    fn missing_environment_variable_hides_the_module() -> io::Result<()> {
        let (_dir, renderer) = renderer("default", PROPERTIES)?;
        assert_eq!(
            renderer
                .config("[gcloud]\ndetect_env_vars = [\"X\"]")
                .collect(),
            None
        );
        Ok(())
    }
}
