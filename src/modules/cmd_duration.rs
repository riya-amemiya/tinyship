use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    min_time: i64,
    format: &'a str,
    style: &'a str,
    show_milliseconds: bool,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    reader.bool("show_notifications", false);
    reader.i64("min_time_to_notify", 45_000);
    reader.optional_u32("notification_timeout");
    Settings {
        min_time: reader.i64("min_time", 2_000),
        format: reader.str("format", "took [$duration]($style) "),
        style: reader.str("style", "yellow bold"),
        show_milliseconds: reader.bool("show_milliseconds", false),
    }
}

pub fn duration(milliseconds: u128, shows_milliseconds: bool) -> String {
    let seconds = milliseconds / 1000;
    if seconds == 0 && !shows_milliseconds {
        return "0s".to_owned();
    }
    let mut text = String::new();
    for (amount, unit) in [
        (seconds / 86400, "d"),
        (seconds / 3600 % 24, "h"),
        (seconds / 60 % 60, "m"),
        (seconds % 60, "s"),
    ] {
        if amount > 0 || !text.is_empty() {
            text.push_str(&format!("{amount}{unit}"));
        }
    }
    if shows_milliseconds {
        text.push_str(&format!("{}ms", milliseconds % 1000));
    }
    text
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.cmd_duration().is_some() {
        Verdict::Ready
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("cmd_duration", read);
    let elapsed = ctx.cmd_duration()?;
    if elapsed < u128::try_from(settings.min_time).ok()? {
        return None;
    }
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| {
            (variable == "duration")
                .then(|| Value::Text(duration(elapsed, settings.show_milliseconds)))
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::duration;
    use crate::testing::ModuleRenderer;

    fn render(milliseconds: u64, config: &str) -> Option<String> {
        ModuleRenderer::new("cmd_duration")
            .cmd_duration(milliseconds)
            .config(&format!("[cmd_duration]\n{config}"))
            .collect()
    }

    #[test]
    fn missing_duration_is_hidden() {
        assert_eq!(ModuleRenderer::new("cmd_duration").collect(), None);
    }

    #[test]
    fn short_commands_are_hidden() {
        assert_eq!(render(1_999, ""), None);
        assert_eq!(
            render(2_000, "").as_deref(),
            Some("took \x1b[1;33m2s\x1b[0m ")
        );
        assert_eq!(render(5_000, "min_time = 5001"), None);
        assert_eq!(render(5_000, "min_time = -1"), None);
    }

    #[test]
    fn durations_start_at_the_largest_unit() {
        for (milliseconds, shows_milliseconds, expected) in [
            (0, true, "0ms"),
            (999, false, "0s"),
            (500, true, "500ms"),
            (10_110, true, "10s110ms"),
            (60_000, false, "1m0s"),
            (3_600_000, false, "1h0m0s"),
            (86_461_001, true, "1d0h1m1s1ms"),
        ] {
            assert_eq!(duration(milliseconds, shows_milliseconds), expected);
        }
    }
}
