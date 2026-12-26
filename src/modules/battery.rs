use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::power::State;
use crate::segment::Segment;

struct Display<'a> {
    threshold: i64,
    style: &'a str,
    charging_symbol: Option<&'a str>,
    discharging_symbol: Option<&'a str>,
}

struct Settings<'a> {
    full_symbol: &'a str,
    charging_symbol: &'a str,
    discharging_symbol: &'a str,
    unknown_symbol: &'a str,
    empty_symbol: &'a str,
    paused_symbol: &'a str,
    display: Vec<Display<'a>>,
    format: &'a str,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        full_symbol: reader.str("full_symbol", "\u{f0079} "),
        charging_symbol: reader.str("charging_symbol", "\u{f0084} "),
        discharging_symbol: reader.str("discharging_symbol", "\u{f0083} "),
        unknown_symbol: reader.str("unknown_symbol", "\u{f0091} "),
        empty_symbol: reader.str("empty_symbol", "\u{f008e} "),
        paused_symbol: reader.str("paused_symbol", "\u{f179c} "),
        display: reader.tables("display").map_or_else(
            || {
                vec![Display {
                    threshold: 10,
                    style: "red bold",
                    charging_symbol: None,
                    discharging_symbol: None,
                }]
            },
            |displays| {
                displays
                    .iter()
                    .map(|display| Display {
                        threshold: display.i64("threshold", 10),
                        style: display.str("style", "red bold"),
                        charging_symbol: display.optional_str("charging_symbol"),
                        discharging_symbol: display.optional_str("discharging_symbol"),
                    })
                    .collect()
            },
        ),
        format: reader.str("format", "[$symbol$percentage]($style) "),
    }
}

pub fn detect(_ctx: &Context) -> Verdict {
    Verdict::Ready
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("battery", read);
    let info = ctx
        .battery(
            settings
                .display
                .iter()
                .map(|display| display.threshold)
                .max()?,
        )
        .filter(|info| info.energy_full != 0.0)?;
    let percentage = info.energy / info.energy_full * 100.0;
    let display = settings
        .display
        .iter()
        .filter(|display| percentage <= display.threshold as f32)
        .min_by_key(|display| display.threshold)?;
    let symbol = match info.state {
        State::Full => settings.full_symbol,
        State::Charging => display.charging_symbol.unwrap_or(settings.charging_symbol),
        State::Discharging => display
            .discharging_symbol
            .unwrap_or(settings.discharging_symbol),
        State::Unknown => settings.unknown_symbol,
        State::Empty => settings.empty_symbol,
        State::Paused => settings.paused_symbol,
    };
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(symbol.to_owned())),
            "percentage" => Some(Value::Text(format!("{}%", percentage.round()))),
            _ => None,
        },
        &|variable| (variable == "style").then(|| display.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use crate::power::{BatteryInfo, State};
    use crate::testing::ModuleRenderer;

    fn render(energy: f32, state: State, config: &str) -> Option<String> {
        ModuleRenderer::new("battery")
            .battery(Some(BatteryInfo {
                energy,
                energy_full: 1000.0,
                state,
            }))
            .config(config)
            .collect()
    }

    #[test]
    fn missing_battery_is_hidden() {
        assert_eq!(ModuleRenderer::new("battery").collect(), None);
        assert_eq!(
            ModuleRenderer::new("battery")
                .battery(Some(BatteryInfo {
                    energy: 0.0,
                    energy_full: 0.0,
                    state: State::Full
                }))
                .collect(),
            None
        );
    }

    #[test]
    fn low_battery_is_shown() {
        assert_eq!(render(110.0, State::Discharging, ""), None);
        assert_eq!(
            render(96.0, State::Discharging, "").as_deref(),
            Some("\x1b[1;31m\u{f0083} 10%\x1b[0m ")
        );
    }

    #[test]
    fn every_state_has_a_symbol() {
        for (state, symbol) in [
            (State::Full, "\u{f0079} "),
            (State::Charging, "\u{f0084} "),
            (State::Discharging, "\u{f0083} "),
            (State::Unknown, "\u{f0091} "),
            (State::Empty, "\u{f008e} "),
            (State::Paused, "\u{f179c} "),
        ] {
            assert_eq!(
                render(0.0, state, "[battery]\nformat = \"$symbol\"").as_deref(),
                Some(symbol)
            );
        }
    }

    #[test]
    fn battery_without_a_display_is_hidden() {
        assert_eq!(
            render(0.0, State::Discharging, "[battery]\ndisplay = []"),
            None
        );
    }

    #[test]
    fn nearest_threshold_is_used() {
        let config = "[battery]\nformat = \"$symbol[x]($style)\"\n[[battery.display]]\nthreshold = 100\nstyle = \"red\"\n[[battery.display]]\nthreshold = 30\nstyle = \"blue\"\ncharging_symbol = \"c\"\ndischarging_symbol = \"d\"";
        assert_eq!(
            render(290.0, State::Charging, config).as_deref(),
            Some("c\x1b[34mx\x1b[0m")
        );
        assert_eq!(
            render(290.0, State::Discharging, config).as_deref(),
            Some("d\x1b[34mx\x1b[0m")
        );
        assert_eq!(
            render(310.0, State::Charging, config).as_deref(),
            Some("\u{f0084} \x1b[31mx\x1b[0m")
        );
    }
}
