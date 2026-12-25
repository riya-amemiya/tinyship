use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::modules::git_branch::truncate;
use crate::segment::Segment;

struct Settings<'a> {
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
    truncation_length: i64,
    truncation_symbol: &'a str,
    disabled: bool,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        format: reader.str("format", "on [$symbol$branch]($style) "),
        symbol: reader.str("symbol", "\u{e0a0} "),
        style: reader.str("style", "bold purple"),
        truncation_length: reader.i64("truncation_length", i64::MAX),
        truncation_symbol: reader.str("truncation_symbol", "\u{2026}"),
        disabled: reader.bool("disabled", true),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if !ctx.config.module("fossil_branch", read).disabled
        && ctx.find_in_ancestors(&[".fslckout"], &[]).is_some()
    {
        Verdict::NeedsCommand
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("fossil_branch", read);
    let output = ctx.exec("fossil", &["branch", "current"])?;
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "branch" => Some(Value::Text(truncate(
                output.stdout.trim(),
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

    fn renderer() -> io::Result<(TempDir, ModuleRenderer)> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join("sub"))?;
        fs::write(dir.path().join(".fslckout"), "")?;
        let renderer = ModuleRenderer::new("fossil_branch")
            .path(dir.path().join("sub"))
            .cmd(
                "fossil branch current",
                Some(Output {
                    stdout: "topic-932\n".to_owned(),
                    stderr: String::new(),
                }),
            )
            .config("[fossil_branch]\ndisabled = false");
        Ok((dir, renderer))
    }

    #[test]
    fn module_is_off_by_default() -> io::Result<()> {
        let (_dir, renderer) = renderer()?;
        assert_eq!(renderer.config("").collect(), None);
        Ok(())
    }

    #[test]
    fn directory_outside_a_checkout_is_hidden() -> io::Result<()> {
        let (dir, renderer) = renderer()?;
        fs::remove_file(dir.path().join(".fslckout"))?;
        assert_eq!(renderer.collect(), None);
        Ok(())
    }

    #[test]
    fn branch_is_shown_in_a_subdirectory() -> io::Result<()> {
        let (_dir, renderer) = renderer()?;
        assert_eq!(
            renderer.collect().as_deref(),
            Some("on \x1b[1;35m\u{e0a0} topic-932\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn failed_command_is_hidden() -> io::Result<()> {
        let (dir, _) = renderer()?;
        assert_eq!(
            ModuleRenderer::new("fossil_branch")
                .path(dir.path())
                .cmd("fossil branch current", None)
                .config("[fossil_branch]\ndisabled = false")
                .collect(),
            None
        );
        Ok(())
    }

    #[test]
    fn long_name_is_shortened() -> io::Result<()> {
        for (length, expected) in [(-1, "topic-932"), (0, "topic-932"), (5, "topic%")] {
            let (_dir, renderer) = renderer()?;
            assert_eq!(
                renderer
                    .config(&format!("[fossil_branch]\ndisabled = false\nformat = \"$branch\"\ntruncation_length = {length}\ntruncation_symbol = \"%x\""))
                    .collect()
                    .as_deref(),
                Some(expected),
                "{length}"
            );
        }
        Ok(())
    }
}
