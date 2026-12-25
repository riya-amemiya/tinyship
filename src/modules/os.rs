use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::segment::Segment;

const KINDS: &[(&str, &str, &str)] = &[
    ("AIX", "AIX", "\u{27bf} "),
    ("AlmaLinux", "AlmaLinux", "\u{1f4a0} "),
    ("Alpaquita", "Alpaquita Linux", "\u{1f514} "),
    ("Alpine", "Alpine Linux", "\u{1f3d4}\u{fe0f} "),
    ("ALTLinux", "ALT Linux", "\u{24b6} "),
    ("Amazon", "Amazon Linux AMI", "\u{1f642} "),
    ("Android", "Android", "\u{1f916} "),
    ("AOSC", "AOSC OS", "\u{1f431} "),
    ("Arch", "Arch Linux", "\u{1f397}\u{fe0f} "),
    ("Artix", "Artix Linux", "\u{1f397}\u{fe0f} "),
    ("Bazzite", "Bazzite", "\u{1f3ae} "),
    ("Bluefin", "Bluefin", "\u{1f41f} "),
    ("CachyOS", "CachyOS Linux", "\u{1f397}\u{fe0f} "),
    ("CentOS", "CentOS", "\u{1f4a0} "),
    ("Cygwin", "Cygwin", ""),
    ("Debian", "Debian", "\u{1f300} "),
    ("DragonFly", "DragonFly BSD", "\u{1f409} "),
    ("Elementary", "Elementary OS", "\u{1f34f} "),
    ("Emscripten", "Emscripten", "\u{1f517} "),
    ("EndeavourOS", "EndeavourOS", "\u{1f680} "),
    ("Fedora", "Fedora", "\u{1f3a9} "),
    ("FreeBSD", "FreeBSD", "\u{1f608} "),
    ("Garuda", "Garuda Linux", "\u{1f985} "),
    ("Gentoo", "Gentoo Linux", "\u{1f5dc}\u{fe0f} "),
    ("HardenedBSD", "HardenedBSD", "\u{1f6e1}\u{fe0f} "),
    ("Hurd", "Hurd", "\u{1f402} "),
    ("Illumos", "illumos", "\u{1f426} "),
    ("InstantOS", "instantOS", "\u{23f2}\u{fe0f} "),
    ("Ios", "iOS", "\u{1f4f1} "),
    ("Kali", "Kali Linux", "\u{1f409} "),
    ("KDENeon", "KDE neon", "\u{269b}\u{fe0f} "),
    ("Linux", "Linux", "\u{1f427} "),
    ("Mabox", "Mabox", "\u{1f4e6} "),
    ("Macos", "Mac OS", "\u{1f34e} "),
    ("Manjaro", "Manjaro", "\u{1f96d} "),
    ("Mariner", "Mariner", "\u{1f30a} "),
    ("MidnightBSD", "Midnight BSD", "\u{1f318} "),
    ("Mint", "Linux Mint", "\u{1f33f} "),
    ("NetBSD", "NetBSD", "\u{1f6a9} "),
    ("NixOS", "NixOS", "\u{2744}\u{fe0f} "),
    ("Nobara", "Nobara Linux", "\u{1f3a9} "),
    ("OpenBSD", "OpenBSD", "\u{1f421} "),
    ("OpenCloudOS", "OpenCloudOS", "\u{2601}\u{fe0f} "),
    ("openEuler", "EulerOS", "\u{1f989} "),
    ("openSUSE", "openSUSE", "\u{1f98e} "),
    ("OracleLinux", "Oracle Linux", "\u{1f9b4} "),
    ("PikaOS", "PikaOS", "\u{1f424} "),
    ("Pop", "Pop!_OS", "\u{1f36d} "),
    ("Raspbian", "Raspberry Pi OS", "\u{1f353} "),
    ("Redhat", "Red Hat Linux", "\u{1f3a9} "),
    ("RedHatEnterprise", "Red Hat Enterprise Linux", "\u{1f3a9} "),
    ("Redox", "Redox", "\u{1f9ea} "),
    ("RockyLinux", "Rocky Linux", "\u{1f4a0} "),
    ("Solus", "Solus", "\u{26f5} "),
    ("SUSE", "SUSE Linux Enterprise Server", "\u{1f98e} "),
    ("Ubuntu", "Ubuntu", "\u{1f3af} "),
    ("Ultramarine", "Ultramarine Linux", "\u{1f537} "),
    ("Uos", "UOS", "\u{1f432} "),
    ("Void", "Void Linux", "\u{e299} "),
    ("Zorin", "Zorin OS", "\u{1f539} "),
    ("Unknown", "Unknown", "\u{2753} "),
    ("Windows", "Windows", "\u{1fa9f} "),
];

struct Settings<'a> {
    format: &'a str,
    style: &'a str,
    symbols: Vec<(&'a str, &'a str)>,
    disabled: bool,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    let mut symbols = reader.str_map("symbols");
    for (kind, _) in &mut symbols {
        if *kind == "RaspberryPiOS" {
            *kind = "Raspbian";
        }
        if KINDS.iter().all(|(known, ..)| known != kind) {
            reader.fail();
        }
    }
    Settings {
        format: reader.str("format", "[$symbol]($style)"),
        style: reader.str("style", "bold white"),
        symbols,
        disabled: reader.bool("disabled", true),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.config.module("os", read).disabled {
        Verdict::Hidden
    } else if cfg!(target_os = "macos") {
        Verdict::Ready
    } else {
        Verdict::NeedsCommand
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("os", read);
    let os = ctx.os();
    let (_, name, default_symbol) = KINDS.iter().find(|(kind, ..)| *kind == os.kind)?;
    let symbol = settings
        .symbols
        .iter()
        .rfind(|(kind, _)| *kind == os.kind)
        .map_or(*default_symbol, |(_, symbol)| symbol);
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(symbol.to_owned())),
            "codename" => os.codename.clone().map(Value::Text),
            "name" => Some(Value::Text((*name).to_owned())),
            "type" => Some(Value::Text(os.kind.to_owned())),
            "version" => os.version.clone().map(Value::Text),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::KINDS;
    use crate::os_info::{LSB_KINDS, OS_RELEASE_KINDS, OsInfo, RELEASE_FILES};
    use crate::testing::ModuleRenderer;

    fn info(kind: &'static str) -> OsInfo {
        OsInfo {
            kind,
            version: None,
            codename: None,
        }
    }

    fn render(kind: &'static str, config: &str) -> Option<String> {
        ModuleRenderer::new("os")
            .os(info(kind))
            .config(&format!("[os]\n{config}"))
            .collect()
    }

    #[test]
    fn module_is_off_by_default() {
        assert_eq!(render("Macos", ""), None);
        assert_eq!(render("Macos", "[os.symbols]\nMacos = \"m\""), None);
    }

    #[test]
    fn default_symbol_is_shown() {
        assert_eq!(
            render("Macos", "disabled = false").as_deref(),
            Some("\x1b[1;37m\u{1f34e} \x1b[0m")
        );
        assert_eq!(
            render("Unknown", "disabled = false").as_deref(),
            Some("\x1b[1;37m\u{2753} \x1b[0m")
        );
    }

    #[test]
    fn configured_symbol_replaces_the_default() {
        let config = "disabled = false\nsymbols = { Macos = \"m\", RaspberryPiOS = \"r\" }";
        for (kind, expected) in [
            ("Macos", "\x1b[1;37mm\x1b[0m"),
            ("Raspbian", "\x1b[1;37mr\x1b[0m"),
            ("Ubuntu", "\x1b[1;37m\u{1f3af} \x1b[0m"),
        ] {
            assert_eq!(render(kind, config).as_deref(), Some(expected), "{kind}");
        }
    }

    #[test]
    fn unknown_name_restores_the_defaults() {
        assert_eq!(
            render("Macos", "disabled = false\nsymbols = { MacOS = \"m\" }"),
            None
        );
    }

    #[test]
    fn every_variable_is_available() {
        let config =
            "[os]\ndisabled = false\nformat = \"$type|$name|($version)|($codename)|($edition)\"";
        assert_eq!(
            ModuleRenderer::new("os")
                .os(OsInfo {
                    kind: "Ubuntu",
                    version: Some("16.4.0".to_owned()),
                    codename: Some("xenial".to_owned()),
                })
                .config(config)
                .collect()
                .as_deref(),
            Some("Ubuntu|Ubuntu|16.4.0|xenial|")
        );
        assert_eq!(
            ModuleRenderer::new("os")
                .os(info("Macos"))
                .config(config)
                .collect()
                .as_deref(),
            Some("Macos|Mac OS|||")
        );
    }

    #[test]
    fn every_detected_system_has_a_name() {
        for kind in LSB_KINDS
            .iter()
            .chain(OS_RELEASE_KINDS)
            .map(|(_, kind)| *kind)
            .chain(RELEASE_FILES.iter().map(|(_, kind, _)| *kind))
            .chain([
                "Android",
                "DragonFly",
                "Emscripten",
                "FreeBSD",
                "HardenedBSD",
                "Illumos",
                "Linux",
                "Macos",
                "MidnightBSD",
                "NetBSD",
                "OpenBSD",
                "Raspbian",
                "Redox",
                "Unknown",
            ])
        {
            assert!(KINDS.iter().any(|(known, ..)| *known == kind), "{kind}");
        }
    }
}
