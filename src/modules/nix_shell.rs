use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
    impure_msg: &'a str,
    pure_msg: &'a str,
    unknown_msg: &'a str,
    heuristic: bool,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        format: reader.str("format", "via [$symbol$state( \\($name\\))]($style) "),
        symbol: reader.str("symbol", "\u{2744}\u{fe0f}  "),
        style: reader.str("style", "bold blue"),
        impure_msg: reader.str("impure_msg", "impure"),
        pure_msg: reader.str("pure_msg", "pure"),
        unknown_msg: reader.str("unknown_msg", ""),
        heuristic: reader.bool("heuristic", false),
    }
}

fn message<'a>(ctx: &Context, settings: &Settings<'a>) -> Option<&'a str> {
    match ctx.env("IN_NIX_SHELL").as_deref() {
        Some("pure") => Some(settings.pure_msg),
        Some("impure") => Some(settings.impure_msg),
        _ => (settings.heuristic
            && std::env::split_paths(&ctx.env("PATH")?).any(|path| path.starts_with("/nix/store")))
        .then_some(settings.unknown_msg),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if message(ctx, &ctx.config.module("nix_shell", read)).is_some() {
        Verdict::Ready
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("nix_shell", read);
    let message = message(ctx, &settings)?;
    let text = |variable: &str| match variable {
        "name" => ctx.env("name"),
        "level" => ctx.env("NIX_SHELL_LEVEL"),
        _ => None,
    };
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "state" => Some(format::styled(
                message,
                settings.style,
                ctx.palette(),
                &text,
            )),
            _ => text(variable).map(Value::Text),
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use crate::testing::ModuleRenderer;

    fn render(variables: &[(&str, &str)], config: &str) -> Option<String> {
        variables
            .iter()
            .fold(
                ModuleRenderer::new("nix_shell"),
                |renderer, (name, value)| renderer.env(name, value),
            )
            .config(&format!("[nix_shell]\n{config}"))
            .collect()
    }

    #[test]
    fn other_shells_are_hidden() {
        assert_eq!(render(&[], ""), None);
        assert_eq!(render(&[("IN_NIX_SHELL", "")], ""), None);
        assert_eq!(render(&[("IN_NIX_SHELL", "1"), ("name", "x")], ""), None);
    }

    #[test]
    fn state_is_shown() {
        for state in ["pure", "impure"] {
            assert_eq!(
                render(&[("IN_NIX_SHELL", state)], ""),
                Some(format!("via \x1b[1;34m\u{2744}\u{fe0f}  {state}\x1b[0m "))
            );
        }
    }

    #[test]
    fn name_is_shown() {
        assert_eq!(
            render(&[("IN_NIX_SHELL", "pure"), ("name", "starship")], "").as_deref(),
            Some("via \x1b[1;34m\u{2744}\u{fe0f}  pure (starship)\x1b[0m ")
        );
        assert_eq!(
            render(&[("IN_NIX_SHELL", "pure"), ("name", "")], "").as_deref(),
            Some("via \x1b[1;34m\u{2744}\u{fe0f}  pure\x1b[0m ")
        );
    }

    #[test]
    fn messages_are_formats() {
        assert_eq!(
            render(
                &[
                    ("IN_NIX_SHELL", "impure"),
                    ("NIX_SHELL_LEVEL", "2"),
                    ("name", "x")
                ],
                "format = \"$level $state\"\nimpure_msg = \"[$name](red)[$level]($style)\"\nstyle = \"blue\""
            )
            .as_deref(),
            Some("2 \x1b[31mx\x1b[34m2\x1b[0m")
        );
        assert_eq!(
            render(
                &[("IN_NIX_SHELL", "pure")],
                "format = \"($state|)\"\npure_msg = \"\""
            ),
            None
        );
    }

    #[test]
    fn store_paths_reveal_the_shell_on_request() {
        for (path, config, expected) in [
            ("/bin:/nix/store/x/bin", "", None),
            ("/bin:/nix/store/x/bin", "heuristic = true", Some("u")),
            ("/bin:/nix/storex/bin", "heuristic = true", None),
        ] {
            assert_eq!(
                render(
                    &[("PATH", path)],
                    &format!("format = \"$state\"\nunknown_msg = \"u\"\n{config}")
                )
                .as_deref(),
                expected,
                "{path} {config}"
            );
        }
        assert_eq!(render(&[], "heuristic = true"), None);
        assert_eq!(
            render(&[("PATH", "/nix/store/x/bin")], "heuristic = true").as_deref(),
            Some("via \x1b[1;34m\u{2744}\u{fe0f}  \x1b[0m ")
        );
    }
}
