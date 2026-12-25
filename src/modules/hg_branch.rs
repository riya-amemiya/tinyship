use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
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
        format: reader.str("format", "on [$symbol$branch(:$topic)]($style) "),
        truncation_length: reader.i64("truncation_length", i64::MAX),
        truncation_symbol: reader.str("truncation_symbol", "\u{2026}"),
        disabled: reader.bool("disabled", true),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.config.module("hg_branch", read).disabled {
        Verdict::Hidden
    } else {
        Verdict::Ready
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("hg_branch", read);
    let directory = ctx.find_in_ancestors(&[], &[".hg"])?.join(".hg");
    let load = |name: &str| read_file(&directory.join(name));
    let shorten = |text: &str| {
        Value::Text(truncate(
            text,
            settings.truncation_length,
            settings.truncation_symbol,
        ))
    };
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "branch" => Some(load("bookmarks.current").map_or_else(
                || shorten(load("branch").as_deref().unwrap_or("default").trim()),
                |bookmark| shorten(&bookmark),
            )),
            "topic" => Some(shorten(load("topic").as_deref().unwrap_or("").trim())),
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

    const ENABLED: &str = "[hg_branch]\ndisabled = false\n";

    fn render(files: &[(&str, &str)], config: &str) -> io::Result<Option<String>> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join(".hg"))?;
        fs::create_dir(dir.path().join("sub"))?;
        for (name, content) in files {
            fs::write(dir.path().join(".hg").join(name), content)?;
        }
        Ok(ModuleRenderer::new("hg_branch")
            .path(dir.path().join("sub"))
            .config(config)
            .collect())
    }

    #[test]
    fn module_is_off_by_default() -> io::Result<()> {
        assert_eq!(render(&[("branch", "x")], "")?, None);
        Ok(())
    }

    #[test]
    fn directory_outside_a_repository_is_hidden() -> io::Result<()> {
        assert_eq!(
            ModuleRenderer::new("hg_branch")
                .path(TempDir::new()?.path())
                .config(ENABLED)
                .collect(),
            None
        );
        Ok(())
    }

    #[test]
    fn repository_without_a_branch_file_is_on_the_default_branch() -> io::Result<()> {
        assert_eq!(
            render(&[], ENABLED)?.as_deref(),
            Some("on \x1b[1;35m\u{e0a0} default\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn branch_and_topic_are_trimmed() -> io::Result<()> {
        assert_eq!(
            render(
                &[("branch", "branch-name-101\n"), ("topic", "feature\n")],
                ENABLED
            )?
            .as_deref(),
            Some("on \x1b[1;35m\u{e0a0} branch-name-101:feature\x1b[0m ")
        );
        assert_eq!(
            render(&[("branch", "x\n"), ("topic", "\n")], ENABLED)?.as_deref(),
            Some("on \x1b[1;35m\u{e0a0} x\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn active_bookmark_replaces_the_branch() -> io::Result<()> {
        assert_eq!(
            render(
                &[("branch", "x"), ("bookmarks.current", "bookmark-101 ")],
                &format!("{ENABLED}format = \"$branch|\"")
            )?
            .as_deref(),
            Some("bookmark-101 |")
        );
        Ok(())
    }

    #[test]
    fn long_names_are_shortened() -> io::Result<()> {
        for (length, expected) in [
            (-1, "branch:topic"),
            (0, "branch:topic"),
            (3, "bra%:top%"),
            (5, "branc%:topic"),
        ] {
            assert_eq!(
                render(
                    &[("branch", "branch"), ("topic", "topic")],
                    &format!(
                        "{ENABLED}format = \"$branch(:$topic)\"\ntruncation_length = {length}\ntruncation_symbol = \"%x\""
                    )
                )?
                .as_deref(),
                Some(expected),
                "{length}"
            );
        }
        Ok(())
    }
}
