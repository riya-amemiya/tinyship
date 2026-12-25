use crate::config::Reader;
use crate::context::Context;
use crate::format;
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        format: reader.str("format", "via [$symbol]($style) "),
        symbol: reader.str("symbol", "\u{1f403} "),
        style: reader.str("style", "yellow bold"),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.env("GUIX_ENVIRONMENT").is_some() {
        Verdict::Ready
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("guix_shell", read);
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| {
            (variable == "symbol")
                .then(|| format::styled(settings.symbol, settings.style, ctx.palette(), &|_| None))
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use crate::testing::ModuleRenderer;

    fn render(config: &str) -> Option<String> {
        ModuleRenderer::new("guix_shell")
            .env("GUIX_ENVIRONMENT", "/gnu/store/x-profile")
            .config(&format!("[guix_shell]\n{config}"))
            .collect()
    }

    #[test]
    fn missing_environment_is_hidden() {
        assert_eq!(ModuleRenderer::new("guix_shell").collect(), None);
    }

    #[test]
    fn environment_is_shown() {
        assert_eq!(
            render("").as_deref(),
            Some("via \x1b[1;33m\u{1f403} \x1b[0m ")
        );
    }

    #[test]
    fn symbol_has_its_own_style() {
        assert_eq!(
            render("format = \"($symbol|)\"\nsymbol = \"[a](red)[b]($style)\"\nstyle = \"blue\"")
                .as_deref(),
            Some("\x1b[31ma\x1b[34mb\x1b[0m|")
        );
        assert_eq!(render("format = \"($symbol|)\"\nsymbol = \"\""), None);
    }
}
