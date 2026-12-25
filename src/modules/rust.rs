use std::cell::LazyCell;
use std::env::consts::ARCH;
use std::ffi::OsStr;
use std::hash::{BuildHasher, RandomState};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use crate::context::Context;
use crate::exec::RawOutput;
use crate::files::read_file;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, word};
use crate::segment::Segment;
use crate::toml;

const LANGUAGE: Language = Language {
    name: "rust",
    symbol: "\u{1f980} ",
    style: "bold red",
    extensions: &["rs"],
    files: &["Cargo.toml"],
    ..Language::DEFAULT
};

#[derive(Default)]
struct Rustup {
    host_triple: Option<String>,
    default_toolchain: Option<String>,
    overrides: Vec<(PathBuf, String)>,
}

enum Release {
    Standard(String),
    Verbose { release: String, host: String },
    NotInstalled(String),
    Unavailable,
}

struct Compiler {
    release: Release,
    toolchain: Option<String>,
}

enum Source {
    Missing,
    Proxy(Option<PathBuf>),
    Toolchain {
        program: PathBuf,
        directory: PathBuf,
        name: String,
    },
    Other(PathBuf),
}

fn default_triple() -> String {
    if cfg!(target_os = "macos") {
        format!("{ARCH}-apple-darwin")
    } else {
        format!("{ARCH}-unknown-linux-gnu")
    }
}

fn rustup_home(ctx: &Context) -> Option<PathBuf> {
    ctx.env_os("RUSTUP_HOME")
        .filter(|home| !home.is_empty())
        .map(|home| ctx.current_dir.join(home))
        .or_else(|| Some(ctx.home()?.join(".rustup")))
}

impl Rustup {
    fn load(ctx: &Context) -> Option<Self> {
        let settings = toml::parse(&read_file(&rustup_home(ctx)?.join("settings.toml"))?)?;
        let text = |key: &str| toml::get(&settings, key)?.as_str().map(str::to_owned);
        if text("version")? != "12" {
            return None;
        }
        Some(Self {
            host_triple: text("default_host_triple"),
            default_toolchain: text("default_toolchain"),
            overrides: toml::get(&settings, "overrides")?
                .as_table()?
                .iter()
                .map(|(path, toolchain)| Some((path.into(), toolchain.as_str()?.to_owned())))
                .collect::<Option<_>>()?,
        })
    }

    fn triple(&self) -> String {
        self.host_triple.clone().unwrap_or_else(default_triple)
    }

    fn override_for(&self, directory: &Path) -> Option<String> {
        self.overrides
            .iter()
            .filter(|(path, _)| directory.starts_with(path))
            .max_by_key(|(path, _)| path.components().count())
            .map(|(_, toolchain)| toolchain.clone())
    }

    fn toolchain(&self, ctx: &Context, manager: Option<&Path>) -> Option<String> {
        ctx.env("RUSTUP_TOOLCHAIN")
            .map(|toolchain| toolchain.trim().to_owned())
            .or_else(|| self.override_for(&ctx.current_dir))
            .or_else(|| toolchain_file(ctx))
            .or_else(|| self.default_toolchain.clone())
            .or_else(|| word(&ctx.exec(manager?, &["default"])?.stdout, 0))
    }

    fn compiler(&self, ctx: &Context, manager: Option<&Path>) -> Compiler {
        let Some(toolchain) = self.toolchain(ctx, manager) else {
            return Compiler::new(Release::Unavailable, None);
        };
        let directory = self.toolchain_directory(ctx, &toolchain);
        let release = directory
            .as_deref()
            .and_then(documented_version)
            .map(Release::Standard)
            .unwrap_or_else(|| {
                match (&directory, manager) {
                    (Some(directory), _) => run(
                        ctx,
                        &directory.join("bin/rustc"),
                        &["--version"],
                        &toolchain,
                    ),
                    (None, Some(manager)) => run(
                        ctx,
                        manager,
                        &["run", "--", &toolchain, "rustc", "--version"],
                        &toolchain,
                    ),
                    (None, None) => None,
                }
                .map_or(Release::Unavailable, Release::from_toolchain)
            });
        Compiler::new(release, Some(self.short_name(&toolchain)))
    }

    fn toolchain_directory(&self, ctx: &Context, toolchain: &str) -> Option<PathBuf> {
        let toolchains = rustup_home(ctx)?.join("toolchains");
        is_toolchain_name(toolchain)
            .then(|| {
                [
                    toolchain.to_owned(),
                    format!("{toolchain}-{}", self.triple()),
                ]
            })?
            .into_iter()
            .map(|name| toolchains.join(name))
            .find(|directory| directory.is_dir())
    }

    fn short_name(&self, toolchain: &str) -> String {
        toolchain
            .trim_end_matches(&format!("-{}", self.triple()))
            .to_owned()
    }
}

impl Compiler {
    fn new(release: Release, toolchain: Option<String>) -> Self {
        let toolchain = toolchain.or_else(|| match &release {
            Release::Verbose { host, .. } => Some(host.clone()),
            _ => None,
        });
        Self { release, toolchain }
    }

    fn find(ctx: &Context) -> Self {
        let rustup = LazyCell::new(|| Rustup::load(ctx).unwrap_or_default());
        match Source::find(ctx) {
            Source::Missing => Self::new(Release::Unavailable, None),
            Source::Proxy(manager) => rustup.compiler(ctx, manager.as_deref()),
            Source::Toolchain {
                program,
                directory,
                name,
            } => Self::new(
                documented_version(&directory)
                    .map(Release::Standard)
                    .or_else(|| query(ctx, &program))
                    .unwrap_or(Release::Unavailable),
                Some(rustup.short_name(&name)),
            ),
            Source::Other(program) => match query(ctx, &program) {
                Some(release) => Self::new(release, None),
                None => rustup.compiler(ctx, find_manager(ctx, &program).as_deref()),
            },
        }
    }
}

impl Release {
    fn from_toolchain(output: RawOutput) -> Self {
        if output.success {
            return String::from_utf8(output.stdout).map_or(Self::Unavailable, Self::Standard);
        }
        String::from_utf8(output.stderr)
            .ok()
            .and_then(|error| {
                error
                    .strip_prefix("error: toolchain '")?
                    .strip_suffix("' is not installed\n")
                    .map(str::to_owned)
            })
            .map_or(Self::Unavailable, Self::NotInstalled)
    }

    fn from_verbose(output: &str) -> Option<Self> {
        let field = |name: &str| {
            output
                .lines()
                .rev()
                .find_map(|line| line.strip_prefix(name))
                .map(str::to_owned)
        };
        Some(Self::Verbose {
            release: field("release: ")?,
            host: field("host: ")?,
        })
    }
}

impl Source {
    fn find(ctx: &Context) -> Self {
        let Some(program) = ctx.which("rustc") else {
            return Self::Missing;
        };
        let resolved = program.canonicalize().unwrap_or_else(|_| program.clone());
        if let Some(compiler) = identity(&program) {
            let is_same = |path: &PathBuf| identity(path) == Some(compiler);
            if let Some(manager) = managers(ctx, &program).find(is_same) {
                return Self::Proxy(Some(manager));
            }
            let is_rust_binary = ["rustc", "rustup", "rustup-init"]
                .iter()
                .any(|name| resolved.file_name() == Some(OsStr::new(name)));
            let has_sibling = ["cargo", "rustdoc"].iter().any(|name| {
                is_same(&resolved.with_file_name(name)) || is_same(&program.with_file_name(name))
            });
            if is_rust_binary && has_sibling {
                return Self::Proxy(find_manager(ctx, &program));
            }
        }
        Self::in_toolchain(ctx, &program, &resolved).unwrap_or(Self::Other(program))
    }

    fn in_toolchain(ctx: &Context, program: &Path, resolved: &Path) -> Option<Self> {
        let root = rustup_home(ctx)?.join("toolchains");
        let resolved_root = root.canonicalize().unwrap_or_else(|_| root.clone());
        [&root, &resolved_root].into_iter().find_map(|root| {
            [program, resolved].into_iter().find_map(|path| {
                let parts: Vec<&OsStr> = path
                    .strip_prefix(root)
                    .ok()?
                    .components()
                    .map(Component::as_os_str)
                    .collect();
                match parts.as_slice() {
                    [name, folder, file] if *folder == "bin" && *file == "rustc" => {
                        Some(Self::Toolchain {
                            program: program.to_path_buf(),
                            directory: root.join(name),
                            name: name.to_str()?.to_owned(),
                        })
                    }
                    _ => None,
                }
            })
        })
    }
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    path.metadata()
        .ok()
        .map(|metadata| (metadata.dev(), metadata.ino()))
}

fn managers(ctx: &Context, program: &Path) -> impl Iterator<Item = PathBuf> {
    let resolved = program
        .canonicalize()
        .unwrap_or_else(|_| program.to_path_buf());
    [
        resolved.with_file_name("rustup"),
        program.with_file_name("rustup"),
    ]
    .into_iter()
    .chain(ctx.which("rustup"))
}

fn find_manager(ctx: &Context, program: &Path) -> Option<PathBuf> {
    managers(ctx, program).find(|path| path.is_file())
}

fn is_toolchain_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(component)), None) if component == name
    )
}

fn toolchain_file(ctx: &Context) -> Option<String> {
    let channel = |content: &str| {
        toml::get(&toml::parse(content)?, "toolchain")?
            .get("channel")?
            .as_str()
            .map(str::to_owned)
    };
    let valid = |name: Option<String>| {
        name.map(|name| name.trim().to_owned())
            .filter(|name| is_toolchain_name(name))
    };
    let directory = ctx.find_in_ancestors(&["rust-toolchain", "rust-toolchain.toml"], &[])?;
    let plain = read_file(&directory.join("rust-toolchain")).and_then(|content| {
        valid(if content.lines().count() == 1 {
            Some(content)
        } else {
            channel(&content)
        })
    });
    plain.or_else(|| valid(channel(&read_file(&directory.join("rust-toolchain.toml"))?)))
}

fn documented_version(toolchain: &Path) -> Option<String> {
    if !toolchain.join("bin/rustc").is_file() {
        return None;
    }
    let manual = read_file(&toolchain.join("share/man/man1/rustc.1"))?;
    let (version, _) = manual
        .lines()
        .find(|line| line.starts_with(".TH RUSTC"))?
        .split_once("\"rustc ")?
        .1
        .split_once('"')?;
    (version.starts_with(|first: char| first.is_ascii_digit())
        && version.contains(" (")
        && version.ends_with(')'))
    .then(|| format!("rustc {version}"))
}

fn run(ctx: &Context, program: &Path, arguments: &[&str], toolchain: &str) -> Option<RawOutput> {
    ctx.exec_raw(
        program,
        &arguments.iter().map(OsStr::new).collect::<Vec<_>>(),
        &[
            ("RUSTUP_TOOLCHAIN", toolchain),
            ("RUSTUP_AUTO_INSTALL", "0"),
        ],
    )
}

fn query(ctx: &Context, program: &Path) -> Option<Release> {
    let probe = format!("tinyship-probe-{:016x}", RandomState::new().hash_one(0));
    let Some(output) = run(ctx, program, &["-Vv"], &probe) else {
        return Some(Release::Unavailable);
    };
    if output.success {
        return Some(
            String::from_utf8(output.stdout)
                .ok()
                .and_then(|output| Release::from_verbose(&output))
                .unwrap_or(Release::Unavailable),
        );
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let is_proxy = error.contains(&probe)
        && error.contains("toolchain")
        && (error.contains("not installed") || error.contains("invalid"));
    (!is_proxy).then_some(Release::Unavailable)
}

pub fn detect(ctx: &Context) -> Verdict {
    LANGUAGE.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = LANGUAGE.settings(ctx);
    let compiler = LazyCell::new(|| Compiler::find(ctx));
    let number =
        |release: &str| Value::Text(format!("v{}", release.split('-').next().unwrap_or(release)));
    settings.render(ctx, &|variable| match variable {
        "version" => match &compiler.release {
            Release::Standard(output) => settings.version(&word(output, 1)?),
            Release::Verbose { release, .. } => settings.version(release),
            Release::NotInstalled(name) => Some(Value::Text(name.clone())),
            Release::Unavailable => None,
        },
        "numver" => match &compiler.release {
            Release::Standard(output) => {
                Some(number(output.split_whitespace().nth(1).unwrap_or(output)))
            }
            Release::Verbose { release, .. } => Some(number(release)),
            Release::NotInstalled(_) | Release::Unavailable => None,
        },
        "toolchain" => compiler.toolchain.clone().map(Value::Text),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::default_triple;
    use crate::testing::{ModuleRenderer, TempDir};

    const VERBOSE: &str = "#!/bin/sh\necho 'rustc 1.80.0-nightly'\necho 'release: 1.80.0-nightly'\necho 'host: my-host'\n";
    const PROXY: &str = "#!/bin/sh\ncase \"$1$RUSTUP_TOOLCHAIN\" in\n-Vv*) echo \"error: toolchain '$RUSTUP_TOOLCHAIN' is not installed\" >&2; exit 1;;\ndefault*) echo 'stable-x (default)';;\nrun*) echo \"error: toolchain '$3' is not installed\" >&2; exit 1;;\nesac\n";

    fn script(path: &Path, content: &str) -> io::Result<()> {
        fs::create_dir_all(path.parent().unwrap_or(path))?;
        fs::write(path, content)?;
        fs::set_permissions(path, Permissions::from_mode(0o755))
    }

    fn project() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        fs::create_dir_all(dir.path().join("work"))?;
        fs::write(dir.path().join("work/main.rs"), "")?;
        Ok(dir)
    }

    fn toolchain(dir: &TempDir, name: &str, version: &str) -> io::Result<()> {
        let root = dir.path().join(".rustup/toolchains").join(name);
        script(
            &root.join("bin/rustc"),
            "#!/bin/sh\necho 'rustc 9.9.9 (x)'\n",
        )?;
        fs::create_dir_all(root.join("share/man/man1"))?;
        fs::write(
            root.join("share/man/man1/rustc.1"),
            format!(".TH RUSTC \"1\" \"x\" \"rustc {version}\" \"User Commands\"\n"),
        )
    }

    fn renderer(dir: &TempDir) -> ModuleRenderer {
        ModuleRenderer::new("rust")
            .path(dir.path().join("work"))
            .home(dir.path())
            .env(
                "PATH",
                &format!("{}:/bin", dir.path().join("bin").display()),
            )
    }

    fn all(renderer: ModuleRenderer) -> Option<String> {
        renderer
            .config("command_timeout = 10000\n[rust]\nformat = \"$version|$numver|$toolchain\"")
            .collect()
    }

    #[test]
    fn missing_compiler_has_no_version() -> io::Result<()> {
        let dir = project()?;
        assert_eq!(
            renderer(&dir).collect().as_deref(),
            Some("via \x1b[1;31m\u{1f980} \x1b[0m")
        );
        Ok(())
    }

    #[test]
    fn standalone_compiler_is_queried() -> io::Result<()> {
        let dir = project()?;
        script(&dir.path().join("bin/rustc"), VERBOSE)?;
        assert_eq!(
            all(renderer(&dir)).as_deref(),
            Some("v1.80.0-nightly|v1.80.0|my-host")
        );
        Ok(())
    }

    #[test]
    fn selected_toolchain_is_read_from_its_manual() -> io::Result<()> {
        let dir = project()?;
        script(&dir.path().join("bin/rustc"), PROXY)?;
        script(&dir.path().join("bin/rustup"), PROXY)?;
        toolchain(
            &dir,
            &format!("stable-{}", default_triple()),
            "1.77.0 (a 2024-03-13)",
        )?;
        toolchain(&dir, "custom", "1.70.0 (a 2023-06-01)")?;
        fs::write(
            dir.path().join(".rustup/settings.toml"),
            "version = \"12\"\ndefault_toolchain = \"stable\"\n[overrides]\n",
        )?;
        assert_eq!(
            all(renderer(&dir)).as_deref(),
            Some("v1.77.0|v1.77.0|stable")
        );
        fs::write(dir.path().join("rust-toolchain"), "custom\n")?;
        assert_eq!(
            all(renderer(&dir)).as_deref(),
            Some("v1.70.0|v1.70.0|custom")
        );
        assert_eq!(
            all(renderer(&dir).env("RUSTUP_TOOLCHAIN", "stable")).as_deref(),
            Some("v1.77.0|v1.77.0|stable")
        );
        Ok(())
    }

    #[test]
    fn toolchain_table_names_the_channel() -> io::Result<()> {
        let dir = project()?;
        script(&dir.path().join("bin/rustc"), PROXY)?;
        toolchain(&dir, "custom", "<INSERT VERSION HERE>")?;
        fs::write(
            dir.path().join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"custom\"\n",
        )?;
        assert_eq!(all(renderer(&dir)).as_deref(), Some("v9.9.9|v9.9.9|custom"));
        Ok(())
    }

    #[test]
    fn deepest_override_wins() -> io::Result<()> {
        let dir = project()?;
        script(&dir.path().join("bin/rustc"), PROXY)?;
        toolchain(&dir, "a", "1.1.0 (a b)")?;
        toolchain(&dir, "b", "1.2.0 (a b)")?;
        fs::write(
            dir.path().join(".rustup/settings.toml"),
            format!(
                "version = \"12\"\n[overrides]\n\"{0}/work\" = \"b\"\n\"{0}\" = \"a\"\n",
                dir.path().display()
            ),
        )?;
        assert_eq!(all(renderer(&dir)).as_deref(), Some("v1.2.0|v1.2.0|b"));
        Ok(())
    }

    #[test]
    fn missing_toolchain_is_named() -> io::Result<()> {
        let dir = project()?;
        script(&dir.path().join("bin/rustc"), PROXY)?;
        script(&dir.path().join("bin/rustup"), PROXY)?;
        fs::write(dir.path().join("rust-toolchain"), "1.50.0")?;
        assert_eq!(all(renderer(&dir)).as_deref(), Some("1.50.0||1.50.0"));
        Ok(())
    }

    #[test]
    fn compiler_inside_a_toolchain_is_named() -> io::Result<()> {
        let dir = project()?;
        toolchain(&dir, "custom", "1.70.0 (a b)")?;
        assert_eq!(
            all(ModuleRenderer::new("rust")
                .path(dir.path().join("work"))
                .home(dir.path())
                .env(
                    "PATH",
                    &dir.path()
                        .join(".rustup/toolchains/custom/bin")
                        .to_string_lossy()
                ))
            .as_deref(),
            Some("v1.70.0|v1.70.0|custom")
        );
        Ok(())
    }
}
