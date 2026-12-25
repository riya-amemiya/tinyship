use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::modules::git_branch::truncate;
use crate::segment::Segment;

struct Settings<'a> {
    symbol: &'a str,
    style: &'a str,
    format: &'a str,
    truncation_length: i64,
    truncation_symbol: &'a str,
    disabled: bool,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        symbol: reader.str("symbol", "\u{e0a0} "),
        style: reader.str("style", "bold purple"),
        format: reader.str("format", "on [$symbol$channel]($style) "),
        truncation_length: reader.i64("truncation_length", i64::MAX),
        truncation_symbol: reader.str("truncation_symbol", "\u{2026}"),
        disabled: reader.bool("disabled", true),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if !ctx.config.module("pijul_channel", read).disabled
        && ctx.find_in_ancestors(&[], &[".pijul"]).is_some()
    {
        Verdict::NeedsCommand
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("pijul_channel", read);
    let output = ctx.exec("pijul", &["channel"])?;
    let channel = output
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("* "))?;
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "channel" => Some(Value::Text(truncate(
                channel,
                settings.truncation_length,
                settings.truncation_symbol,
            ))),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    const ENABLED: &str = "[pijul_channel]\ndisabled = false\n";

    fn repository() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join(".pijul"))?;
        fs::create_dir(dir.path().join("sub"))?;
        Ok(dir)
    }

    fn renderer(dir: &TempDir, channels: Option<&str>) -> ModuleRenderer {
        ModuleRenderer::new("pijul_channel")
            .path(dir.path().join("sub"))
            .cmd(
                "pijul channel",
                channels.map(|channels| Output {
                    stdout: channels.to_owned(),
                    stderr: String::new(),
                }),
            )
            .config(ENABLED)
    }

    #[test]
    fn module_is_off_by_default() -> io::Result<()> {
        assert_eq!(
            renderer(&repository()?, Some("* main\n"))
                .config("")
                .collect(),
            None
        );
        Ok(())
    }

    #[test]
    fn directory_outside_a_repository_is_hidden() -> io::Result<()> {
        let dir = repository()?;
        fs::remove_dir(dir.path().join(".pijul"))?;
        assert_eq!(renderer(&dir, Some("* main\n")).collect(), None);
        Ok(())
    }

    #[test]
    fn current_channel_is_shown_in_a_subdirectory() -> io::Result<()> {
        assert_eq!(
            renderer(&repository()?, Some("  main\n* tributary-48198\n"))
                .collect()
                .as_deref(),
            Some("on \x1b[1;35m\u{e0a0} tributary-48198\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn missing_channel_is_hidden() -> io::Result<()> {
        let dir = repository()?;
        for channels in [None, Some(""), Some("  main\n")] {
            assert_eq!(renderer(&dir, channels).collect(), None, "{channels:?}");
        }
        Ok(())
    }

    #[test]
    fn long_name_is_shortened() -> io::Result<()> {
        let dir = repository()?;
        for (length, expected) in [(0, "tributary"), (5, "tribu%"), (9, "tributary")] {
            assert_eq!(
                renderer(&dir, Some("* tributary\n"))
                    .config(&format!("{ENABLED}format = \"$channel\"\ntruncation_length = {length}\ntruncation_symbol = \"%x\""))
                    .collect()
                    .as_deref(),
                Some(expected),
                "{length}"
            );
        }
        Ok(())
    }
}
