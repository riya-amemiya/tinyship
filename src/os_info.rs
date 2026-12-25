use std::path::Path;

use crate::context::Context;
use crate::files::read_file;

pub const LSB_KINDS: &[(&str, &str)] = &[
    ("Alpaquita", "Alpaquita"),
    ("Amazon", "Amazon"),
    ("AmazonAMI", "Amazon"),
    ("AOSC", "AOSC"),
    ("Arch", "Arch"),
    ("Artix", "Artix"),
    ("Bluefin", "Bluefin"),
    ("cachyos", "CachyOS"),
    ("CentOS", "CentOS"),
    ("Debian", "Debian"),
    ("Elementary", "Elementary"),
    ("EndeavourOS", "EndeavourOS"),
    ("Fedora", "Fedora"),
    ("Garuda", "Garuda"),
    ("Gentoo", "Gentoo"),
    ("Kali", "Kali"),
    ("Linuxmint", "Mint"),
    ("MaboxLinux", "Mabox"),
    ("ManjaroLinux", "Manjaro"),
    ("Manjaro-ARM", "Manjaro"),
    ("Mariner", "Mariner"),
    ("NixOS", "NixOS"),
    ("NobaraLinux", "Nobara"),
    ("Uos", "Uos"),
    ("OpenCloudOS", "OpenCloudOS"),
    ("openEuler", "openEuler"),
    ("openSUSE", "openSUSE"),
    ("OracleServer", "OracleLinux"),
    ("Pika", "PikaOS"),
    ("Pop", "Pop"),
    ("Raspbian", "Raspbian"),
    ("RedHatEnterprise", "RedHatEnterprise"),
    ("RedHatEnterpriseServer", "RedHatEnterprise"),
    ("Solus", "Solus"),
    ("SUSE", "SUSE"),
    ("Ubuntu", "Ubuntu"),
    ("UltramarineLinux", "Ultramarine"),
    ("VoidLinux", "Void"),
    ("Zorin", "Zorin"),
];

pub const OS_RELEASE_KINDS: &[(&str, &str)] = &[
    ("almalinux", "AlmaLinux"),
    ("alpaquita", "Alpaquita"),
    ("alpine", "Alpine"),
    ("altlinux", "ALTLinux"),
    ("amzn", "Amazon"),
    ("aosc", "AOSC"),
    ("arch", "Arch"),
    ("archarm", "Arch"),
    ("artix", "Artix"),
    ("bazzite", "Bazzite"),
    ("bluefin", "Bluefin"),
    ("cachyos", "CachyOS"),
    ("centos", "CentOS"),
    ("debian", "Debian"),
    ("elementary", "Elementary"),
    ("fedora", "Fedora"),
    ("instantos", "InstantOS"),
    ("kali", "Kali"),
    ("neon", "KDENeon"),
    ("manjaro-arm", "Manjaro"),
    ("linuxmint", "Mint"),
    ("mariner", "Mariner"),
    ("nixos", "NixOS"),
    ("nobara", "Nobara"),
    ("Uos", "Uos"),
    ("opencloudos", "OpenCloudOS"),
    ("openEuler", "openEuler"),
    ("ol", "OracleLinux"),
    ("opensuse", "openSUSE"),
    ("opensuse-leap", "openSUSE"),
    ("opensuse-microos", "openSUSE"),
    ("opensuse-tumbleweed", "openSUSE"),
    ("pika", "PikaOS"),
    ("rhel", "RedHatEnterprise"),
    ("rocky", "RockyLinux"),
    ("sled", "SUSE"),
    ("sles", "SUSE"),
    ("sles_sap", "SUSE"),
    ("ubuntu", "Ubuntu"),
    ("ultramarine", "Ultramarine"),
    ("void", "Void"),
    ("zorin", "Zorin"),
];

pub const RELEASE_FILES: &[(&str, &str, Option<&str>)] = &[
    ("etc/mariner-release", "Mariner", Some("CBL-Mariner")),
    ("etc/centos-release", "CentOS", Some("release")),
    ("etc/fedora-release", "Fedora", Some("release")),
    ("etc/alpine-release", "Alpine", None),
    ("etc/redhat-release", "RedHatEnterprise", Some("release")),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsInfo {
    pub kind: &'static str,
    pub version: Option<String>,
    pub codename: Option<String>,
}

fn word_after<'a>(content: &'a str, prefix: &str) -> Option<&'a str> {
    let (_, rest) = content.split_once(prefix)?;
    Some(rest.split_whitespace().next().unwrap_or(""))
}

fn version_after<'a>(content: &'a str, prefix: &str) -> Option<&'a str> {
    word_after(content, prefix).filter(|word| !word.starts_with('.') && !word.ends_with('.'))
}

fn release_value<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    content
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        .map(|value| value.trim_matches(|next: char| next == '"' || next.is_whitespace()))
}

fn semantic_version(text: &str) -> Option<String> {
    let mut parts = text.trim().split_terminator('.').map(str::parse::<u64>);
    let major = parts.next()?.ok()?;
    let minor = parts.next().unwrap_or(Ok(0)).ok()?;
    let patch = parts.next().unwrap_or(Ok(0)).ok()?;
    parts
        .next()
        .is_none()
        .then(|| format!("{major}.{minor}.{patch}"))
}

fn version(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| semantic_version(text).unwrap_or_else(|| text.to_owned()))
}

fn distribution(kinds: &[(&str, &'static str)], id: &str, root: &Path) -> Option<&'static str> {
    let (_, kind) = kinds.iter().find(|(name, _)| *name == id)?;
    Some(
        if *kind == "Debian" && root.join("etc/rpi-issue").exists() {
            "Raspbian"
        } else {
            kind
        },
    )
}

fn from_lsb_release(ctx: &Context, root: &Path) -> Option<OsInfo> {
    let content = ctx.exec("lsb_release", &["-a"])?.stdout;
    Some(OsInfo {
        kind: distribution(LSB_KINDS, word_after(&content, "Distributor ID:")?, root)?,
        version: match version_after(&content, "Release:") {
            Some("rolling") => Some("Rolling Release".to_owned()),
            text => text.and_then(version),
        },
        codename: word_after(&content, "Codename:")
            .filter(|name| *name != "n/a")
            .map(str::to_owned),
    })
}

fn from_os_release(root: &Path) -> Option<OsInfo> {
    let content = read_file(&root.join("etc/os-release"))?;
    Some(OsInfo {
        kind: distribution(OS_RELEASE_KINDS, release_value(&content, "ID")?, root)?,
        version: release_value(&content, "VERSION_ID").and_then(version),
        codename: release_value(&content, "VERSION_CODENAME")
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
    })
}

fn from_release_files(root: &Path) -> Option<OsInfo> {
    RELEASE_FILES.iter().find_map(|(path, kind, prefix)| {
        let content = read_file(&root.join(path))?;
        Some(OsInfo {
            kind,
            version: match prefix {
                Some(prefix) => version_after(&content, prefix),
                None => Some(content.trim()),
            }
            .and_then(version),
            codename: None,
        })
    })
}

fn macos_version(ctx: &Context, root: &Path) -> Option<String> {
    read_file(&root.join("System/Library/CoreServices/SystemVersion.plist"))
        .and_then(|content| {
            let (_, rest) = content.split_once("<key>ProductVersion</key>")?;
            let (text, _) = rest
                .trim_start()
                .strip_prefix("<string>")?
                .split_once("</string>")?;
            Some(text.to_owned())
        })
        .or_else(|| {
            let content = ctx.exec("sw_vers", &[])?.stdout;
            version_after(&content, "ProductVersion:").map(str::to_owned)
        })
}

fn freebsd_kind(ctx: &Context, system: Option<&str>) -> &'static str {
    match system {
        Some("MidnightBSD") => "MidnightBSD",
        Some("FreeBSD") => {
            let hardening = ctx.exec("/sbin/sysctl", &["hardening.version"]);
            if hardening.is_some_and(|output| output.stderr == "0\n") {
                "HardenedBSD"
            } else {
                "FreeBSD"
            }
        }
        _ => "Unknown",
    }
}

fn detect(os: &str, ctx: &Context, root: &Path) -> OsInfo {
    let run = |program: &str, argument: &str| {
        Some(ctx.exec(program, &[argument])?.stdout.trim_end().to_owned())
    };
    let (kind, text) = match os {
        "macos" => ("Macos", macos_version(ctx, root)),
        "linux" => {
            return from_lsb_release(ctx, root)
                .or_else(|| from_os_release(root))
                .or_else(|| from_release_files(root))
                .unwrap_or(OsInfo {
                    kind: "Linux",
                    version: None,
                    codename: None,
                });
        }
        "android" => ("Android", run("getprop", "ro.build.version.release")),
        "freebsd" => (
            freebsd_kind(ctx, run("uname", "-s").as_deref()),
            run("uname", "-r"),
        ),
        "dragonfly" => ("DragonFly", run("uname", "-r")),
        "openbsd" => ("OpenBSD", run("uname", "-r")),
        "netbsd" => ("NetBSD", run("uname", "-s")),
        "illumos" => ("Illumos", run("uname", "-v")),
        "redox" => ("Redox", read_file(Path::new("sys:uname"))),
        "emscripten" => ("Emscripten", None),
        _ => ("Unknown", None),
    };
    OsInfo {
        kind,
        version: text.as_deref().and_then(version),
        codename: None,
    }
}

pub fn current(ctx: &Context) -> OsInfo {
    detect(std::env::consts::OS, ctx, Path::new("/"))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::Path;

    use super::{OsInfo, current, detect, version};
    use crate::context::{Context, Setup};
    use crate::exec::Output;
    use crate::testing::{TempDir, setup};

    fn context(commands: &[(&str, &str, &str)]) -> Context {
        Context::with(Setup {
            commands: Some(
                commands
                    .iter()
                    .map(|(command, stdout, stderr)| {
                        (
                            (*command).to_owned(),
                            Some(Output {
                                stdout: (*stdout).to_owned(),
                                stderr: (*stderr).to_owned(),
                            }),
                        )
                    })
                    .collect(),
            ),
            ..setup()
        })
    }

    fn info(kind: &'static str, version: Option<&str>, codename: Option<&str>) -> OsInfo {
        OsInfo {
            kind,
            version: version.map(str::to_owned),
            codename: codename.map(str::to_owned),
        }
    }

    fn system(files: &[(&str, &str)]) -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        for (path, content) in files {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().ok_or(io::ErrorKind::NotFound)?)?;
            fs::write(path, content)?;
        }
        Ok(dir)
    }

    fn linux(lsb_release: &str, files: &[(&str, &str)]) -> io::Result<OsInfo> {
        Ok(detect(
            "linux",
            &context(&[("lsb_release -a", lsb_release, "")]),
            system(files)?.path(),
        ))
    }

    #[test]
    fn versions_have_three_numbers() {
        for (text, expected) in [
            ("", None),
            ("1", Some("1.0.0")),
            ("20.04", Some("20.4.0")),
            (" 1.2.3. ", Some("1.2.3")),
            ("1.2.3.4", Some("1.2.3.4")),
            ("1.x", Some("1.x")),
            ("1.2.x", Some("1.2.x")),
            ("21.05pre", Some("21.05pre")),
            (" ", Some(" ")),
        ] {
            assert_eq!(version(text).as_deref(), expected, "{text}");
        }
    }

    #[test]
    fn lsb_release_names_the_distribution() -> io::Result<()> {
        assert_eq!(
            linux(
                "No LSB modules are available.\nDistributor ID:\tUbuntu\nDescription:\tUbuntu 16.04.5 LTS\nRelease:\t16.04\nCodename:\txenial\n",
                &[("etc/os-release", "ID=fedora\n")]
            )?,
            info("Ubuntu", Some("16.4.0"), Some("xenial"))
        );
        Ok(())
    }

    #[test]
    fn rolling_distribution_has_no_number() -> io::Result<()> {
        assert_eq!(
            linux(
                "Distributor ID: EndeavourOS\nRelease: rolling\nCodename: n/a\n",
                &[]
            )?,
            info("EndeavourOS", Some("Rolling Release"), None)
        );
        Ok(())
    }

    #[test]
    fn malformed_lsb_version_is_missing() -> io::Result<()> {
        assert_eq!(
            linux("Distributor ID: Gentoo\nRelease: 2.\n", &[])?,
            info("Gentoo", None, None)
        );
        assert_eq!(
            linux("Distributor ID: Gentoo\nRelease: .2\n", &[])?,
            info("Gentoo", None, None)
        );
        assert_eq!(
            linux("Distributor ID: Gentoo\nRelease:", &[])?,
            info("Gentoo", None, None)
        );
        assert_eq!(
            linux("Distributor ID: Gentoo\n", &[])?,
            info("Gentoo", None, None)
        );
        Ok(())
    }

    #[test]
    fn unknown_lsb_name_falls_back_to_os_release() -> io::Result<()> {
        for lsb_release in ["", "Distributor ID: Void\nRelease: rolling\n"] {
            assert_eq!(
                linux(
                    lsb_release,
                    &[("etc/os-release", "NAME=\"void\"\nID=\"void\"\n")]
                )?,
                info("Void", None, None)
            );
        }
        Ok(())
    }

    #[test]
    fn os_release_values_are_unquoted() -> io::Result<()> {
        assert_eq!(
            linux(
                "",
                &[(
                    "etc/os-release",
                    "VERSION_ID=\"11\"\nVERSION_CODENAME=bullseye \nID=debian\nID=arch\n"
                )]
            )?,
            info("Debian", Some("11.0.0"), Some("bullseye"))
        );
        assert_eq!(
            linux(
                "",
                &[(
                    "etc/os-release",
                    "ID=rocky\nVERSION_ID=\"\"\nVERSION_CODENAME=\"\"\n"
                )]
            )?,
            info("RockyLinux", None, None)
        );
        Ok(())
    }

    #[test]
    fn raspberry_pi_is_told_from_debian() -> io::Result<()> {
        assert_eq!(
            linux(
                "",
                &[("etc/os-release", "ID=debian\n"), ("etc/rpi-issue", "")]
            )?,
            info("Raspbian", None, None)
        );
        assert_eq!(
            linux("Distributor ID: Debian\n", &[("etc/rpi-issue", "")])?,
            info("Raspbian", None, None)
        );
        assert_eq!(
            linux(
                "",
                &[("etc/os-release", "ID=fedora\n"), ("etc/rpi-issue", "")]
            )?,
            info("Fedora", None, None)
        );
        Ok(())
    }

    #[test]
    fn older_distributions_have_their_own_file() -> io::Result<()> {
        for (path, content, expected) in [
            (
                "etc/mariner-release",
                "CBL-Mariner 2.0.20220210\n",
                info("Mariner", Some("2.0.20220210"), None),
            ),
            (
                "etc/centos-release",
                "CentOS Linux release XX\n",
                info("CentOS", Some("XX"), None),
            ),
            (
                "etc/fedora-release",
                "Fedora release 26 (Twenty Six)\n",
                info("Fedora", Some("26.0.0"), None),
            ),
            (
                "etc/alpine-release",
                "3.12.0 beta\n",
                info("Alpine", Some("3.12.0 beta"), None),
            ),
            (
                "etc/redhat-release",
                "Red Hat\n",
                info("RedHatEnterprise", None, None),
            ),
        ] {
            assert_eq!(
                linux("", &[("etc/os-release", "ID=other\n"), (path, content)])?,
                expected
            );
        }
        Ok(())
    }

    #[test]
    fn unknown_distribution_is_linux() -> io::Result<()> {
        assert_eq!(linux("", &[])?, info("Linux", None, None));
        assert_eq!(
            linux("", &[("etc/os-release", "NAME=x\n")])?,
            info("Linux", None, None)
        );
        assert_eq!(
            detect("linux", &context(&[]), system(&[])?.path()),
            info("Linux", None, None)
        );
        Ok(())
    }

    #[test]
    fn macos_version_is_in_a_property_list() -> io::Result<()> {
        let path = "System/Library/CoreServices/SystemVersion.plist";
        let commands = context(&[(
            "sw_vers",
            "ProductName:\tmacOS\nProductVersion:\t10.15\n",
            "",
        )]);
        let list = "<dict>\n\t<key>ProductUserVisibleVersion</key>\n\t<string>1</string>\n\t<key>ProductVersion</key>\n\t<string>27.3</string>\n</dict>";
        assert_eq!(
            detect("macos", &commands, system(&[(path, list)])?.path()),
            info("Macos", Some("27.3.0"), None)
        );
        for list in [
            "",
            "<key>ProductVersion</key>",
            "<key>ProductVersion</key><string>1",
        ] {
            assert_eq!(
                detect("macos", &commands, system(&[(path, list)])?.path()),
                info("Macos", Some("10.15.0"), None)
            );
        }
        assert_eq!(
            detect("macos", &context(&[]), system(&[])?.path()),
            info("Macos", None, None)
        );
        Ok(())
    }

    #[test]
    fn freebsd_relatives_are_told_apart() {
        for (system, hardening, expected) in [
            ("FreeBSD\n", None, "FreeBSD"),
            ("FreeBSD\n", Some("unknown oid\n"), "FreeBSD"),
            ("FreeBSD\n", Some("0\n"), "HardenedBSD"),
            ("MidnightBSD\n", None, "MidnightBSD"),
            ("other\n", None, "Unknown"),
        ] {
            let mut commands = vec![("uname -s", system, ""), ("uname -r", "14.1\n", "")];
            commands.extend(hardening.map(|stderr| ("/sbin/sysctl hardening.version", "", stderr)));
            assert_eq!(
                detect("freebsd", &context(&commands), Path::new("/")),
                info(expected, Some("14.1.0"), None)
            );
        }
        assert_eq!(
            detect("freebsd", &context(&[]), Path::new("/")),
            info("Unknown", None, None)
        );
    }

    #[test]
    fn other_systems_ask_a_command() {
        let commands = context(&[
            ("getprop ro.build.version.release", "14\n", ""),
            ("uname -r", "7.5\n", ""),
            ("uname -s", "NetBSD\n", ""),
            ("uname -v", "omnios-r151050\n", ""),
        ]);
        for (os, expected) in [
            ("android", info("Android", Some("14.0.0"), None)),
            ("dragonfly", info("DragonFly", Some("7.5.0"), None)),
            ("openbsd", info("OpenBSD", Some("7.5.0"), None)),
            ("netbsd", info("NetBSD", Some("NetBSD"), None)),
            ("illumos", info("Illumos", Some("omnios-r151050"), None)),
            ("redox", info("Redox", None, None)),
            ("emscripten", info("Emscripten", None, None)),
            ("other", info("Unknown", None, None)),
        ] {
            assert_eq!(detect(os, &commands, Path::new("/")), expected);
        }
    }

    #[test]
    fn this_system_is_known() {
        assert_ne!(current(&context(&[])).kind, "Unknown");
    }
}
