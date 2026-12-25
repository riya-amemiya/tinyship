use crate::context::Context;
use crate::exec::Output;
use crate::json;
use crate::modules::language::word;
use crate::regex::Regex;
use crate::yaml::{self, Field};

macro_rules! languages {
    ($($name:ident { $($field:ident: $value:expr),* $(,)? } => $version:expr;)*) => {
        $(pub mod $name {
            #[allow(unused_imports)]
            use super::*;
            use crate::modules::Verdict;
            use crate::modules::language::Language;
            use crate::segment::Segment;

            const LANGUAGE: Language = Language {
                name: stringify!($name),
                $($field: $value,)*
                ..Language::DEFAULT
            };

            pub fn detect(ctx: &Context) -> Verdict {
                LANGUAGE.detect(ctx)
            }

            pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
                let version: fn(&Context) -> Option<String> = $version;
                let settings = LANGUAGE.settings(ctx);
                settings.render(ctx, &|variable| match variable {
                    "version" => settings.version(&version(ctx)?),
                    _ => None,
                })
            }
        })*
    };
}

const ERLANG_VERSION: &str = "Fn=filename:join([code:root_dir(),\"releases\",erlang:system_info(otp_release),\"OTP_VERSION\"]),{ok,Content}=file:read_file(Fn),io:format(\"~s\",[Content]),halt(0).";
const PHP_VERSION: &str = "echo PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION.'.'.PHP_RELEASE_VERSION;";

fn stdout(ctx: &Context, program: &str, arguments: &[&str]) -> Option<String> {
    Some(ctx.exec(program, arguments)?.stdout)
}

fn trimmed(ctx: &Context, program: &str, arguments: &[&str]) -> Option<String> {
    Some(stdout(ctx, program, arguments)?.trim().to_owned())
}

fn text(ctx: &Context, program: &str, arguments: &[&str]) -> Option<String> {
    ctx.exec(program, arguments).map(Output::into_text)
}

fn haxe_version(ctx: &Context) -> Option<String> {
    let pinned = || {
        let version = json::parse(&ctx.read_file_from_pwd(".haxerc")?)?;
        let version = version.get("version")?.as_str()?;
        (!version.contains(['/', '\\'])).then(|| version.to_owned())
    };
    pinned().or_else(|| {
        let output = stdout(ctx, "haxe", &["--version"])?;
        Regex::new("(?:[0-9a-zA-Z][-+0-9.a-zA-Z]+)")?.find(&output)?;
        Some(output.trim().to_owned())
    })
}

fn java_version(ctx: &Context) -> Option<String> {
    let program = ctx.env("JAVA_HOME").map_or_else(
        || "java".to_owned(),
        |home| {
            std::path::Path::new(&home)
                .join("bin/java")
                .to_string_lossy()
                .into_owned()
        },
    );
    text(ctx, &program, &["-version"])?
        .lines()
        .find(|line| line.starts_with("java version \"") || line.starts_with("openjdk version \""))?
        .split('"')
        .nth(1)
        .filter(|version| !version.is_empty())
        .map(str::to_owned)
}

fn scala_version(ctx: &Context) -> Option<String> {
    stdout(ctx, "scala-cli", &["version", "--scala"])
        .filter(|output| !output.is_empty())
        .map(|output| output.trim().to_owned())
        .or_else(|| word(&text(ctx, "scalac", &["-version"])?, 3))
}

fn swift_version(ctx: &Context) -> Option<String> {
    let version = |program: &str| {
        let output = stdout(ctx, program, &["--version"])?;
        output
            .split_whitespace()
            .skip_while(|word| *word != "version")
            .nth(1)
            .map(str::to_owned)
    };
    version("swift-frontend")
        .or_else(|| {
            cfg!(target_os = "macos")
                .then(|| trimmed(ctx, "xcrun", &["--find", "swift-frontend"]))
                .flatten()
                .and_then(|program| version(&program))
        })
        .or_else(|| version("swift"))
}

languages! {
    bun {
        symbol: "\u{1f95f} ",
        style: "bold red",
        files: &["bun.lock", "bun.lockb", "bunfig.toml"],
    } => |ctx| Some(text(ctx, "bun", &["--version"])?.trim_end().to_owned());

    cmake {
        symbol: "\u{25b3} ",
        style: "bold blue",
        files: &["CMakeLists.txt", "CMakeCache.txt"],
    } => |ctx| word(&stdout(ctx, "cmake", &["--version"])?, 2);

    cobol {
        symbol: "\u{2699}\u{fe0f} ",
        style: "bold blue",
        extensions: &["cbl", "cob", "CBL", "COB"],
    } => |ctx| word(&stdout(ctx, "cobc", &["-version"])?, 2);

    daml {
        symbol: "\u{39b} ",
        style: "bold cyan",
        files: &["daml.yaml"],
    } => |ctx| ctx.env("DAML_SDK_VERSION").or_else(|| {
        match yaml::field(&ctx.read_file_from_pwd("daml.yaml")?, &["sdk-version"])? {
            Field::Text(version) => Some(version),
            _ => None,
        }
    });

    dart {
        symbol: "\u{1f3af} ",
        style: "bold blue",
        extensions: &["dart"],
        files: &["pubspec.yaml", "pubspec.yml", "pubspec.lock"],
        folders: &[".dart_tool"],
    } => |ctx| word(&text(ctx, "dart", &["--version"])?, 3);

    deno {
        symbol: "\u{1f995} ",
        style: "green bold",
        files: &[
            "deno.json", "deno.jsonc", "deno.lock", "mod.ts", "deps.ts", "mod.js", "deps.js",
        ],
    } => |ctx| word(&stdout(ctx, "deno", &["-V"])?, 1);

    elm {
        symbol: "\u{1f333} ",
        style: "cyan bold",
        extensions: &["elm"],
        files: &["elm.json", "elm-package.json", ".elm-version"],
        folders: &["elm-stuff"],
    } => |ctx| trimmed(ctx, "elm", &["--version"]);

    erlang {
        symbol: "\u{e7b1} ",
        style: "bold red",
        files: &["rebar.config", "erlang.mk"],
    } => |ctx| Some(
        ctx.exec_in_empty_dir("erl", &["-noshell", "-eval", ERLANG_VERSION])?
            .stdout
            .trim()
            .to_owned(),
    );

    fennel {
        symbol: "\u{1f9c5} ",
        style: "bold green",
        extensions: &["fnl"],
    } => |ctx| word(&text(ctx, "fennel", &["--version"])?, 1);

    gleam {
        symbol: "\u{2b50} ",
        style: "bold #FFAFF3",
        extensions: &["gleam"],
        files: &["gleam.toml"],
    } => |ctx| stdout(ctx, "gleam", &["--version"])?
        .split_whitespace()
        .last()
        .map(str::to_owned);

    haxe {
        symbol: "\u{2318} ",
        style: "bold fg:202",
        extensions: &["hx", "hxml"],
        files: &["haxelib.json", "hxformat.json", ".haxerc"],
        folders: &[".haxelib", "haxe_libraries"],
    } => haxe_version;

    helm {
        symbol: "\u{2388} ",
        style: "bold white",
        files: &["helmfile.yaml", "Chart.yaml"],
    } => |ctx| stdout(ctx, "helm", &["version", "--short"])?
        .split('+')
        .next()
        .map(|version| version.trim_start_matches('v').trim().to_owned());

    java {
        symbol: "\u{2615} ",
        style: "red dimmed",
        extensions: &["java", "class", "jar", "gradle", "clj", "cljc"],
        files: &[
            "pom.xml", "build.gradle.kts", "build.sbt", ".java-version", "deps.edn",
            "project.clj", "build.boot", ".sdkmanrc",
        ],
    } => java_version;

    julia {
        symbol: "\u{b83} ",
        style: "bold purple",
        extensions: &["jl"],
        files: &["Project.toml", "Manifest.toml"],
    } => |ctx| word(
        stdout(ctx, "julia", &["--version"])?.split_once("julia version")?.1,
        0,
    );

    nim {
        symbol: "\u{1f451} ",
        style: "yellow bold",
        extensions: &["nim", "nims", "nimble"],
        files: &["nim.cfg"],
    } => |ctx| stdout(ctx, "nim", &["--version"])?
        .lines()
        .next()?
        .split(' ')
        .find(|word| word.chars().all(|character| character.is_ascii_digit() || character == '.'))
        .map(str::to_owned);

    opa {
        symbol: "\u{1fa96} ",
        style: "bold blue",
        extensions: &["rego"],
    } => |ctx| word(&text(ctx, "opa", &["version"])?, 1);

    perl {
        symbol: "\u{1f42a} ",
        style: "149 bold",
        extensions: &["pl", "pm", "pod"],
        files: &[
            "Makefile.PL", "Build.PL", "cpanfile", "cpanfile.snapshot", "META.json", "META.yml",
            ".perl-version",
        ],
    } => |ctx| stdout(ctx, "perl", &["-e", "printf q#%vd#,$^V;"]);

    php {
        symbol: "\u{1f418} ",
        style: "147 bold",
        extensions: &["php"],
        files: &["composer.json", ".php-version"],
    } => |ctx| stdout(ctx, "php", &["-nr", PHP_VERSION]);

    purescript {
        symbol: "<=> ",
        style: "bold white",
        extensions: &["purs"],
        files: &["spago.dhall", "spago.yaml", "spago.lock"],
    } => |ctx| trimmed(ctx, "purs", &["--version"]);

    quarto {
        symbol: "\u{2a01} ",
        style: "bold #75AADB",
        extensions: &["qmd"],
        files: &["_quarto.yml"],
    } => |ctx| Some(stdout(ctx, "quarto", &["--version"])?.trim_end().to_owned());

    red {
        symbol: "\u{1f53a} ",
        style: "red bold",
        extensions: &["red", "reds"],
    } => |ctx| trimmed(ctx, "red", &["--version"]);

    rlang {
        symbol: "\u{1f4d0} ",
        style: "blue bold",
        extensions: &["R", "Rd", "Rmd", "Rproj", "Rsx"],
        files: &["DESCRIPTION"],
        folders: &[".Rproj.user"],
    } => |ctx| word(text(ctx, "R", &["--version"])?.lines().next()?, 2);

    scala {
        symbol: "\u{1f182} ",
        style: "red bold",
        extensions: &["sbt", "scala"],
        files: &[".scalaenv", ".sbtenv", "build.sbt"],
        folders: &[".metals"],
    } => scala_version;

    swift {
        symbol: "\u{1f426} ",
        style: "bold 202",
        extensions: &["swift"],
        files: &["Package.swift"],
    } => swift_version;

    typst {
        symbol: "t ",
        style: "bold #0093A7",
        extensions: &["typ"],
        files: &["template.typ"],
    } => |ctx| word(
        stdout(ctx, "typst", &["--version"])?.trim().strip_prefix("typst ")?,
        0,
    );

    vlang {
        symbol: "V ",
        style: "blue bold",
        extensions: &["v"],
        files: &["v.mod", "vpkg.json", ".vpkg-lock.json"],
    } => |ctx| word(&stdout(ctx, "v", &["version"])?, 1);

    vagrant {
        symbol: "\u{2371} ",
        style: "cyan bold",
        files: &["Vagrantfile"],
    } => |ctx| word(&stdout(ctx, "vagrant", &["--version"])?, 1);

    xmake {
        symbol: "\u{25b3} ",
        style: "bold green",
        files: &["xmake.lua"],
    } => |ctx| word(&stdout(ctx, "xmake", &["--version"])?, 1)?
        .trim_start_matches('v')
        .split('+')
        .next()
        .map(str::to_owned);

    zig {
        symbol: "\u{21af} ",
        style: "bold yellow",
        extensions: &["zig"],
    } => |ctx| trimmed(ctx, "zig", &["version"]);

    buf {
        format: "with [$symbol($version )]($style)",
        symbol: "\u{1f403} ",
        style: "bold blue",
        files: &["buf.yaml", "buf.gen.yaml", "buf.work.yaml"],
    } => |ctx| word(&stdout(ctx, "buf", &["--version"])?, 0);

    crystal {
        symbol: "\u{1f52e} ",
        style: "bold red",
        extensions: &["cr"],
        files: &["shard.yml"],
    } => |ctx| word(&stdout(ctx, "crystal", &["--version"])?, 1);
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn stdout(text: &str) -> Option<Output> {
        Some(Output {
            stdout: text.to_owned(),
            stderr: String::new(),
        })
    }

    fn version(
        name: &'static str,
        file: &str,
        commands: &[(&str, Option<Output>)],
    ) -> io::Result<Option<String>> {
        let dir = TempDir::new()?;
        File::create(dir.path().join(file))?;
        Ok(commands
            .iter()
            .fold(
                ModuleRenderer::new(name)
                    .path(dir.path())
                    .config(&format!("[{name}]\nformat = \"<$version>\"")),
                |renderer, (command, output)| renderer.cmd(command, output.clone()),
            )
            .collect())
    }

    #[test]
    fn versions_are_extracted() -> io::Result<()> {
        let erlang = format!("erl -noshell -eval {}", super::ERLANG_VERSION);
        let php = format!("php -nr {}", super::PHP_VERSION);
        for (name, file, command, output, expected) in [
            ("bun", "bun.lock", "bun --version", "0.1.4\n", "v0.1.4"),
            (
                "cmake",
                "CMakeLists.txt",
                "cmake --version",
                "cmake version 3.17.3\n",
                "v3.17.3",
            ),
            (
                "cobol",
                "a.cbl",
                "cobc -version",
                "cobc (GnuCOBOL) 3.1.2.0\n",
                "v3.1.2.0",
            ),
            (
                "dart",
                "a.dart",
                "dart --version",
                "Dart VM version: 2.8.4 (stable)",
                "v2.8.4",
            ),
            ("deno", "mod.ts", "deno -V", "deno 1.8.3\n", "v1.8.3"),
            ("elm", "elm.json", "elm --version", "0.19.1\n", "v0.19.1"),
            ("erlang", "rebar.config", &erlang, "22.1.3\n", "v22.1.3"),
            (
                "fennel",
                "a.fnl",
                "fennel --version",
                "Fennel 1.2.1 on PUC Lua 5.4\n",
                "v1.2.1",
            ),
            (
                "gleam",
                "gleam.toml",
                "gleam --version",
                "gleam 1.0.0\n",
                "v1.0.0",
            ),
            (
                "haxe",
                "a.hx",
                "haxe --version",
                "4.3.0-rc.1+\n",
                "v4.3.0-rc.1+",
            ),
            (
                "helm",
                "Chart.yaml",
                "helm version --short",
                "v3.1.1+gafe7058\n",
                "v3.1.1",
            ),
            (
                "julia",
                "a.jl",
                "julia --version",
                "julia version 1.4.0\n",
                "v1.4.0",
            ),
            (
                "nim",
                "a.nim",
                "nim --version",
                "Nim Compiler Version 1.2.0 [L]\nx",
                "v1.2.0",
            ),
            (
                "opa",
                "a.rego",
                "opa version",
                "Version: 0.44.0\nBuild: x",
                "v0.44.0",
            ),
            (
                "perl",
                "a.pl",
                "perl -e printf q#%vd#,$^V;",
                "5.26.1",
                "v5.26.1",
            ),
            ("php", "a.php", &php, "7.3.8", "v7.3.8"),
            (
                "purescript",
                "a.purs",
                "purs --version",
                "0.13.5\n",
                "v0.13.5",
            ),
            (
                "quarto",
                "a.qmd",
                "quarto --version",
                "1.4.549\n",
                "v1.4.549",
            ),
            ("red", "a.red", "red --version", "0.6.4\n", "v0.6.4"),
            (
                "rlang",
                "a.R",
                "R --version",
                "R version 4.1.0 (2021-05-18)\nx",
                "v4.1.0",
            ),
            (
                "typst",
                "a.typ",
                "typst --version",
                "typst 0.10 (360cc9b9)",
                "v0.10",
            ),
            ("vlang", "a.v", "v version", "V 0.2 30c0659", "v0.2"),
            (
                "vagrant",
                "Vagrantfile",
                "vagrant --version",
                "Vagrant 2.2.10\n",
                "v2.2.10",
            ),
            (
                "xmake",
                "xmake.lua",
                "xmake --version",
                "xmake v3.0.0+HEAD.0, x",
                "v3.0.0",
            ),
            ("zig", "a.zig", "zig version", "0.6.0\n", "v0.6.0"),
            ("buf", "buf.yaml", "buf --version", "1.0.0\n", "v1.0.0"),
            (
                "crystal",
                "a.cr",
                "crystal --version",
                "Crystal 0.35.1 (2020)\n",
                "v0.35.1",
            ),
        ] {
            assert_eq!(
                version(name, file, &[(command, stdout(output))])?,
                Some(format!("<{expected}>")),
                "{name}"
            );
        }
        Ok(())
    }

    #[test]
    fn default_format_is_used() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("main.zig"))?;
        let render = |output| {
            ModuleRenderer::new("zig")
                .path(dir.path())
                .cmd("zig version", output)
                .collect()
        };
        assert_eq!(
            render(stdout("0.6.0\n")).as_deref(),
            Some("via \x1b[1;33m\u{21af} v0.6.0 \x1b[0m")
        );
        assert_eq!(
            render(None).as_deref(),
            Some("via \x1b[1;33m\u{21af} \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn other_folders_are_hidden() -> io::Result<()> {
        assert_eq!(version("zig", "zig.txt", &[])?, None);
        assert_eq!(
            ModuleRenderer::new("zig")
                .path("/nonexistent/tinyship")
                .collect(),
            None
        );
        Ok(())
    }

    #[test]
    fn standard_error_is_a_fallback() -> io::Result<()> {
        assert_eq!(
            version(
                "dart",
                "a.dart",
                &[(
                    "dart --version",
                    Some(Output {
                        stdout: String::new(),
                        stderr: "Dart VM version: 2.8.4".to_owned()
                    })
                )]
            )?
            .as_deref(),
            Some("<v2.8.4>")
        );
        Ok(())
    }

    #[test]
    fn daml_version_comes_from_the_environment_or_the_project() -> io::Result<()> {
        let dir = TempDir::new()?;
        let render = |renderer: ModuleRenderer| {
            renderer
                .path(dir.path())
                .config("[daml]\nformat = \"<$version>\"")
                .collect()
        };
        fs::write(dir.path().join("daml.yaml"), "sdk-version: 2.2.0\n")?;
        assert_eq!(
            render(ModuleRenderer::new("daml")).as_deref(),
            Some("<v2.2.0>")
        );
        assert_eq!(
            render(ModuleRenderer::new("daml").env("DAML_SDK_VERSION", "2.0.0")).as_deref(),
            Some("<v2.0.0>")
        );
        fs::write(dir.path().join("daml.yaml"), "name: x\n")?;
        assert_eq!(render(ModuleRenderer::new("daml")).as_deref(), Some("<>"));
        Ok(())
    }

    #[test]
    fn haxe_version_can_be_pinned() -> io::Result<()> {
        let dir = TempDir::new()?;
        let render = || {
            ModuleRenderer::new("haxe")
                .path(dir.path())
                .cmd("haxe --version", stdout("4.0.0\n"))
                .config("[haxe]\nformat = \"<$version>\"")
                .collect()
        };
        fs::write(dir.path().join(".haxerc"), "{\"version\": \"4.2.0\"}")?;
        assert_eq!(render().as_deref(), Some("<v4.2.0>"));
        fs::write(dir.path().join(".haxerc"), "{\"version\": \"/opt/haxe\"}")?;
        assert_eq!(render().as_deref(), Some("<v4.0.0>"));
        Ok(())
    }

    #[test]
    fn java_home_is_preferred() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("Main.java"))?;
        let render = |renderer: ModuleRenderer| {
            renderer
                .path(dir.path())
                .cmd(
                    "java -version",
                    stdout("openjdk version \"11.0.4\" 2019\nx"),
                )
                .cmd("/jdk/bin/java -version", stdout("x\njava version \"1.8\""))
                .config("[java]\nformat = \"<$version>\"")
                .collect()
        };
        assert_eq!(
            render(ModuleRenderer::new("java")).as_deref(),
            Some("<v11.0.4>")
        );
        assert_eq!(
            render(ModuleRenderer::new("java").env("JAVA_HOME", "/jdk")).as_deref(),
            Some("<v1.8>")
        );
        Ok(())
    }

    #[test]
    fn scala_falls_back_to_the_compiler() -> io::Result<()> {
        let compiler = (
            "scalac -version",
            stdout("Scala compiler version 2.13.5 -- x"),
        );
        assert_eq!(
            version("scala", "a.scala", std::slice::from_ref(&compiler))?.as_deref(),
            Some("<v2.13.5>")
        );
        assert_eq!(
            version(
                "scala",
                "a.scala",
                &[("scala-cli version --scala", stdout("3.4.1\n")), compiler]
            )?
            .as_deref(),
            Some("<v3.4.1>")
        );
        Ok(())
    }

    #[test]
    fn swift_falls_back_to_the_driver() -> io::Result<()> {
        assert_eq!(
            version(
                "swift",
                "Package.swift",
                &[
                    ("swift-frontend --version", stdout("unknown")),
                    ("swift --version", stdout("Apple Swift version 5.2.2 (x)"))
                ]
            )?
            .as_deref(),
            Some("<v5.2.2>")
        );
        assert_eq!(
            version(
                "swift",
                "Package.swift",
                &[(
                    "swift-frontend --version",
                    stdout("Swift version 5.3-dev (x)")
                )]
            )?
            .as_deref(),
            Some("<v5.3-dev>")
        );
        Ok(())
    }
}
