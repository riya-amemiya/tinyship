use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::modules::git_branch::truncate;
use crate::segment::Segment;

struct Settings<'a> {
    truncation_length: u32,
    truncation_symbol: &'a str,
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        truncation_length: reader.optional_u32("truncation_length").unwrap_or(u32::MAX),
        truncation_symbol: reader.str("truncation_symbol", "\u{2026}"),
        format: reader.str("format", "via [$symbol$project]($style) "),
        symbol: reader.str("symbol", "\u{2b22} "),
        style: reader.str("style", "blue bold"),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.env("MESON_DEVENV").as_deref() == Some("1")
        && ctx
            .env("MESON_PROJECT_NAME")
            .is_some_and(|name| !name.trim().is_empty())
    {
        Verdict::Ready
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("meson", read);
    let name = ctx.env("MESON_PROJECT_NAME")?;
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "project" => Some(Value::Text(truncate(
                &name,
                i64::from(settings.truncation_length),
                settings.truncation_symbol,
            ))),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use crate::testing::ModuleRenderer;

    fn render(name: &str, config: &str) -> Option<String> {
        ModuleRenderer::new("meson")
            .env("MESON_DEVENV", "1")
            .env("MESON_PROJECT_NAME", name)
            .config(&format!("[meson]\n{config}"))
            .collect()
    }

    #[test]
    fn missing_variable_is_hidden() {
        assert_eq!(ModuleRenderer::new("meson").collect(), None);
        assert_eq!(
            ModuleRenderer::new("meson")
                .env("MESON_DEVENV", "1")
                .collect(),
            None
        );
        assert_eq!(
            ModuleRenderer::new("meson")
                .env("MESON_PROJECT_NAME", "starship")
                .collect(),
            None
        );
    }

    #[test]
    fn other_values_are_hidden() {
        assert_eq!(render("", ""), None);
        assert_eq!(render(" ", ""), None);
        assert_eq!(
            ModuleRenderer::new("meson")
                .env("MESON_DEVENV", "0")
                .env("MESON_PROJECT_NAME", "starship")
                .collect(),
            None
        );
    }

    #[test]
    fn project_is_shown() {
        assert_eq!(
            render("starship", "").as_deref(),
            Some("via \x1b[1;34m\u{2b22} starship\x1b[0m ")
        );
    }

    #[test]
    fn long_name_is_shortened() {
        for (length, expected) in [(0, "starship"), (4, "star%"), (8, "starship")] {
            assert_eq!(
                render(
                    "starship",
                    &format!("format = \"$project\"\ntruncation_length = {length}\ntruncation_symbol = \"%x\"")
                )
                .as_deref(),
                Some(expected),
                "{length}"
            );
        }
    }
}
