use crate::config::Reader;
use crate::context::{Context, Shell};
use crate::format;
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    format: &'a str,
    success_symbol: &'a str,
    error_symbol: &'a str,
    vimcmd_symbol: &'a str,
    vimcmd_visual_symbol: &'a str,
    vimcmd_replace_symbol: &'a str,
    vimcmd_replace_one_symbol: &'a str,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        format: reader.str("format", "$symbol "),
        success_symbol: reader.str("success_symbol", "[\u{276f}](bold green)"),
        error_symbol: reader.str("error_symbol", "[\u{276f}](bold red)"),
        vimcmd_symbol: reader.str_with_alias(
            "vimcmd_symbol",
            "vicmd_symbol",
            "[\u{276e}](bold green)",
        ),
        vimcmd_visual_symbol: reader.str("vimcmd_visual_symbol", "[\u{276e}](bold yellow)"),
        vimcmd_replace_symbol: reader.str("vimcmd_replace_symbol", "[\u{276e}](bold purple)"),
        vimcmd_replace_one_symbol: reader
            .str("vimcmd_replace_one_symbol", "[\u{276e}](bold purple)"),
    }
}

fn succeeded(ctx: &Context) -> bool {
    ctx.properties.status_code.as_deref().unwrap_or("0") == "0"
}

fn symbol<'a>(ctx: &Context, settings: &Settings<'a>) -> &'a str {
    match (ctx.shell, ctx.properties.keymap.as_str()) {
        (Shell::Fish, "default") | (Shell::Zsh, "vicmd") => settings.vimcmd_symbol,
        (Shell::Fish, "visual") => settings.vimcmd_visual_symbol,
        (Shell::Fish, "replace") => settings.vimcmd_replace_symbol,
        (Shell::Fish, "replace_one") => settings.vimcmd_replace_one_symbol,
        _ if succeeded(ctx) => settings.success_symbol,
        _ => settings.error_symbol,
    }
}

pub fn detect(_ctx: &Context) -> Verdict {
    Verdict::Ready
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("character", read);
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(format::styled(
                symbol(ctx, &settings),
                "",
                ctx.palette(),
                &|_| None,
            )),
            _ => None,
        },
        &|_| None,
    )
}

#[cfg(test)]
mod tests {
    use crate::context::Shell;
    use crate::testing::ModuleRenderer;

    #[test]
    fn zero_status_shows_success_symbol() {
        assert_eq!(
            ModuleRenderer::new("character").status(0).collect(),
            Some("\x1b[1;32m\u{276f}\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn missing_status_shows_success_symbol() {
        assert_eq!(
            ModuleRenderer::new("character").collect(),
            Some("\x1b[1;32m\u{276f}\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn nonzero_status_shows_error_symbol() {
        assert_eq!(
            ModuleRenderer::new("character").status(1).collect(),
            Some("\x1b[1;31m\u{276f}\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn zsh_vicmd_keymap_shows_vimcmd_symbol() {
        assert_eq!(
            ModuleRenderer::new("character")
                .shell(Shell::Zsh)
                .keymap("vicmd")
                .collect(),
            Some("\x1b[1;32m\u{276e}\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn fish_default_keymap_shows_vimcmd_symbol() {
        assert_eq!(
            ModuleRenderer::new("character")
                .shell(Shell::Fish)
                .keymap("default")
                .collect(),
            Some("\x1b[1;32m\u{276e}\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn fish_visual_keymap_shows_visual_symbol() {
        assert_eq!(
            ModuleRenderer::new("character")
                .shell(Shell::Fish)
                .keymap("visual")
                .collect(),
            Some("\x1b[1;33m\u{276e}\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn fish_replace_keymap_shows_replace_symbol() {
        assert_eq!(
            ModuleRenderer::new("character")
                .config("[character]\nvimcmd_replace_symbol = \"[R](bold purple)\"")
                .shell(Shell::Fish)
                .keymap("replace")
                .collect(),
            Some("\x1b[1;35mR\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn fish_replace_one_keymap_shows_replace_one_symbol() {
        assert_eq!(
            ModuleRenderer::new("character")
                .config("[character]\nvimcmd_replace_one_symbol = \"[r](bold purple)\"")
                .shell(Shell::Fish)
                .keymap("replace_one")
                .collect(),
            Some("\x1b[1;35mr\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn unknown_shell_ignores_vi_keymap() {
        assert_eq!(
            ModuleRenderer::new("character").keymap("vicmd").collect(),
            Some("\x1b[1;32m\u{276f}\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn vicmd_symbol_alias_sets_vimcmd_symbol() {
        assert_eq!(
            ModuleRenderer::new("character")
                .config("[character]\nvicmd_symbol = \"[V](bold green)\"")
                .shell(Shell::Zsh)
                .keymap("vicmd")
                .collect(),
            Some("\x1b[1;32mV\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn empty_symbol_hides_conditional_format() {
        assert_eq!(
            ModuleRenderer::new("character")
                .config("[character]\nerror_symbol = \"\"\nformat = \"($symbol )\"")
                .status(1)
                .collect(),
            None
        );
    }

    #[test]
    fn mistyped_key_restores_every_default() {
        assert_eq!(
            ModuleRenderer::new("character")
                .config("[character]\nsuccess_symbol = \"ok\"\nformat = 1")
                .collect(),
            Some("\x1b[1;32m\u{276f}\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn mistyped_disabled_restores_every_default() {
        assert_eq!(
            ModuleRenderer::new("character")
                .config("[character]\nsuccess_symbol = \"ok\"\ndisabled = \"yes\"")
                .collect(),
            Some("\x1b[1;32m\u{276f}\x1b[0m ".to_owned())
        );
    }

    #[test]
    fn unknown_key_keeps_other_keys() {
        assert_eq!(
            ModuleRenderer::new("character")
                .config("[character]\nsuccess_symbol = \"ok\"\nunknown = 1")
                .collect(),
            Some("ok ".to_owned())
        );
    }

    #[test]
    fn alias_beside_its_key_restores_every_default() {
        assert_eq!(
            ModuleRenderer::new("character")
                .config("[character]\nvimcmd_symbol = \"A\"\nvicmd_symbol = \"B\"")
                .shell(Shell::Zsh)
                .keymap("vicmd")
                .collect(),
            Some("\x1b[1;32m\u{276e}\x1b[0m ".to_owned())
        );
    }
}
