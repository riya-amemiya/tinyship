use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::memory::Usage;
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    threshold: i64,
    format: &'a str,
    style: &'a str,
    symbol: &'a str,
    disabled: bool,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        threshold: reader.i64("threshold", 75),
        format: reader.str("format", "via $symbol[$ram( | $swap)]($style) "),
        style: reader.str("style", "white bold dimmed"),
        symbol: reader.str("symbol", "\u{1f40f} "),
        disabled: reader.bool("disabled", true),
    }
}

fn size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes}B");
    }
    let exponent = ((bytes as f64).ln() / 6.907_755_279) as u32;
    let amount = format!("{:.1}", bytes as f64 / 1024_u64.pow(exponent) as f64);
    format!(
        "{}{}iB",
        &amount[..amount.len() - 2],
        char::from(b"kMGTPE"[exponent as usize - 1])
    )
}

fn amounts(usage: Usage) -> String {
    format!("{}/{}", size(usage.used()), size(usage.total))
}

fn percentage(usage: Usage) -> f64 {
    100.0 * usage.used() as f64 / usage.total as f64
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.config.module("memory_usage", read).disabled {
        Verdict::Hidden
    } else {
        Verdict::Ready
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("memory_usage", read);
    let info = ctx.memory()?;
    let swap = info.swap.filter(|swap| swap.total > 0);
    if (percentage(info.ram).round() as i64) < settings.threshold {
        return None;
    }
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "ram" => Some(Value::Text(amounts(info.ram))),
            "ram_pct" => Some(Value::Text(format!("{:.0}%", percentage(info.ram)))),
            "swap" => Some(Value::Text(amounts(swap?))),
            "swap_pct" => Some(Value::Text(format!("{:.0}%", percentage(swap?)))),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::size;
    use crate::memory::{MemoryInfo, Usage};
    use crate::testing::ModuleRenderer;

    const GIB: u64 = 1 << 30;

    fn render(free: u64, swap: Option<Usage>, config: &str) -> Option<String> {
        ModuleRenderer::new("memory_usage")
            .memory(Some(MemoryInfo {
                ram: Usage { total: GIB, free },
                swap,
            }))
            .config(&format!("[memory_usage]\n{config}"))
            .collect()
    }

    #[test]
    fn module_is_off_by_default() {
        assert_eq!(render(0, None, ""), None);
    }

    #[test]
    fn missing_information_is_hidden() {
        assert_eq!(
            ModuleRenderer::new("memory_usage")
                .config("[memory_usage]\ndisabled = false\nthreshold = 0")
                .collect(),
            None
        );
    }

    #[test]
    fn usage_is_shown() {
        assert_eq!(
            render(
                0,
                Some(Usage {
                    total: 2 * GIB,
                    free: GIB
                }),
                "disabled = false"
            )
            .as_deref(),
            Some("via \u{1f40f} \x1b[1;2;37m1GiB/1GiB | 1GiB/2GiB\x1b[0m ")
        );
    }

    #[test]
    fn missing_swap_is_left_out() {
        for swap in [None, Some(Usage { total: 0, free: 0 })] {
            assert_eq!(
                render(0, swap, "disabled = false").as_deref(),
                Some("via \u{1f40f} \x1b[1;2;37m1GiB/1GiB\x1b[0m ")
            );
        }
    }

    #[test]
    fn usage_below_the_threshold_is_hidden() {
        for (free, threshold, is_shown) in [
            (GIB / 4, 75, true),
            (GIB / 4 + GIB / 250, 75, true),
            (GIB / 4 + GIB / 100, 75, false),
            (GIB, 0, true),
            (0, 101, false),
        ] {
            assert_eq!(
                render(
                    free,
                    None,
                    &format!("disabled = false\nthreshold = {threshold}")
                )
                .is_some(),
                is_shown,
                "{free} {threshold}"
            );
        }
    }

    #[test]
    fn percentages_have_no_decimals() {
        assert_eq!(
            render(
                GIB / 8,
                Some(Usage {
                    total: 3 * GIB,
                    free: GIB
                }),
                "disabled = false\nformat = \"$ram_pct $swap_pct\""
            )
            .as_deref(),
            Some("88% 67%")
        );
        assert_eq!(
            render(
                0,
                None,
                "disabled = false\nformat = \"$ram_pct( $swap_pct)\""
            )
            .as_deref(),
            Some("100%")
        );
    }

    #[test]
    fn sizes_are_cut_after_rounding_to_one_decimal() {
        for (bytes, expected) in [
            (0, "0B"),
            (1023, "1023B"),
            (1024, "1kiB"),
            (GIB / 2, "512MiB"),
            (GIB, "1GiB"),
            (2 * GIB - GIB / 16, "1GiB"),
            (2 * GIB - GIB / 32, "2GiB"),
            (GIB << 10, "1TiB"),
            (u64::MAX, "16EiB"),
        ] {
            assert_eq!(size(bytes), expected, "{bytes}");
        }
    }
}
