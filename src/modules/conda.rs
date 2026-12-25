use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::modules::directory::truncate;
use crate::segment::Segment;

struct Settings<'a> {
    truncation_length: usize,
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
    ignore_base: bool,
    detect_env_vars: Vec<&'a str>,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        truncation_length: reader.usize("truncation_length", 1),
        format: reader.str("format", "via [$symbol$environment]($style) "),
        symbol: reader.str("symbol", "\u{1f152} "),
        style: reader.str("style", "green bold"),
        ignore_base: reader.bool("ignore_base", true),
        detect_env_vars: reader.strs("detect_env_vars", &["!PIXI_ENVIRONMENT_NAME"]),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx
        .env("CONDA_DEFAULT_ENV")
        .is_some_and(|name| !name.trim().is_empty())
    {
        Verdict::Ready
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("conda", read);
    let name = ctx.env("CONDA_DEFAULT_ENV")?;
    if (settings.ignore_base && name == "base") || !ctx.detect_env_vars(&settings.detect_env_vars) {
        return None;
    }
    let environment = truncate(&name, settings.truncation_length).unwrap_or(name);
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "environment" => Some(Value::Text(environment.clone())),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use crate::testing::ModuleRenderer;

    fn render(name: &str, config: &str) -> Option<String> {
        ModuleRenderer::new("conda")
            .env("CONDA_DEFAULT_ENV", name)
            .config(&format!("[conda]\n{config}"))
            .collect()
    }

    #[test]
    fn missing_environment_is_hidden() {
        assert_eq!(ModuleRenderer::new("conda").collect(), None);
        assert_eq!(render("", ""), None);
        assert_eq!(render(" ", ""), None);
    }

    #[test]
    fn environment_is_shown() {
        assert_eq!(
            render("astronauts", "").as_deref(),
            Some("via \x1b[1;32m\u{1f152} astronauts\x1b[0m ")
        );
    }

    #[test]
    fn base_environment_is_shown_on_request() {
        assert_eq!(render("base", ""), None);
        assert_eq!(
            render("base", "ignore_base = false").as_deref(),
            Some("via \x1b[1;32m\u{1f152} base\x1b[0m ")
        );
    }

    #[test]
    fn pixi_environment_hides_the_module() {
        let renderer = || {
            ModuleRenderer::new("conda")
                .env("CONDA_DEFAULT_ENV", "astronauts")
                .env("PIXI_ENVIRONMENT_NAME", "x")
        };
        assert_eq!(renderer().collect(), None);
        assert_eq!(
            renderer()
                .config("[conda]\ndetect_env_vars = []")
                .collect()
                .as_deref(),
            Some("via \x1b[1;32m\u{1f152} astronauts\x1b[0m ")
        );
    }

    #[test]
    fn path_is_shortened() {
        for (length, expected) in [
            (0, "/some/really/long/path"),
            (1, "path"),
            (2, "long/path"),
            (4, "/some/really/long/path"),
        ] {
            assert_eq!(
                render(
                    "/some/really/long/path",
                    &format!("truncation_length = {length}\nformat = \"$environment\"")
                )
                .as_deref(),
                Some(expected),
                "{length}"
            );
        }
    }
}
