use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    threshold: i64,
    symbol_threshold: i64,
    number_threshold: i64,
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        threshold: reader.i64("threshold", 1),
        symbol_threshold: reader.i64("symbol_threshold", 1),
        number_threshold: reader.i64("number_threshold", 2),
        format: reader.str("format", "[$symbol$number]($style) "),
        symbol: reader.str("symbol", "\u{2726}"),
        style: reader.str("style", "bold blue"),
    }
}

pub fn detect(_ctx: &Context) -> Verdict {
    Verdict::Ready
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("jobs", read);
    let jobs = ctx.properties.jobs;
    let lowest = settings
        .threshold
        .min(settings.symbol_threshold)
        .min(settings.number_threshold);
    if lowest < 0 || (jobs == 0 && lowest > 0) {
        return None;
    }
    let (shows_symbol, shows_number) = if settings.threshold == 1 {
        (
            jobs >= settings.symbol_threshold,
            jobs >= settings.number_threshold,
        )
    } else {
        let shows_number = jobs > settings.threshold || settings.threshold == 0;
        (jobs > 0 || shows_number, shows_number)
    };
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(
                if shows_symbol { settings.symbol } else { "" }.to_owned(),
            )),
            "number" => Some(Value::Text(if shows_number {
                jobs.to_string()
            } else {
                String::new()
            })),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use crate::testing::ModuleRenderer;

    fn render(jobs: i64, config: &str) -> Option<String> {
        ModuleRenderer::new("jobs")
            .jobs(jobs)
            .config(&format!("[jobs]\nformat = \"$symbol$number\"\n{config}"))
            .collect()
    }

    #[test]
    fn default_style_is_used() {
        assert_eq!(
            ModuleRenderer::new("jobs").jobs(1).collect().as_deref(),
            Some("\x1b[1;34m\u{2726}\x1b[0m ")
        );
    }

    #[test]
    fn number_appears_from_two_jobs() {
        assert_eq!(render(0, ""), None);
        assert_eq!(render(1, "").as_deref(), Some("\u{2726}"));
        assert_eq!(render(2, "").as_deref(), Some("\u{2726}2"));
    }

    #[test]
    fn thresholds_are_configurable() {
        assert_eq!(render(0, "number_threshold = 0").as_deref(), Some("0"));
        assert_eq!(
            render(0, "symbol_threshold = 0").as_deref(),
            Some("\u{2726}")
        );
        assert_eq!(render(3, "symbol_threshold = 4").as_deref(), Some("3"));
        assert_eq!(render(1, "symbol_threshold = -1"), None);
    }

    #[test]
    fn old_threshold_is_respected() {
        assert_eq!(render(0, "threshold = 0").as_deref(), Some("\u{2726}0"));
        assert_eq!(render(3, "threshold = 3").as_deref(), Some("\u{2726}"));
        assert_eq!(render(4, "threshold = 3").as_deref(), Some("\u{2726}4"));
        assert_eq!(render(1, "threshold = -1"), None);
    }
}
