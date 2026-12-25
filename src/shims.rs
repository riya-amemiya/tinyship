use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::context::Context;
use crate::files::read_file;
use crate::sys::is_executable;

struct Manager {
    name: &'static str,
    prefix: &'static str,
    file: &'static str,
    programs: &'static [&'static str],
    unsupported: &'static [&'static str],
}

pub struct Resolved {
    pub program: PathBuf,
    pub envs: Vec<(&'static str, String)>,
}

const MANAGERS: [Manager; 3] = [
    Manager {
        name: "goenv",
        prefix: "GOENV",
        file: ".go-version",
        programs: &["go"],
        unsupported: &[
            "GOMOD_VERSION_ENABLE",
            "DISABLE_GOROOT",
            "DISABLE_GOPATH",
            "GOPATH_PREFIX",
            "APPEND_GOPATH",
            "PREPEND_GOPATH",
        ],
    },
    Manager {
        name: "nodenv",
        prefix: "NODENV",
        file: ".node-version",
        programs: &["node"],
        unsupported: &[],
    },
    Manager {
        name: "pyenv",
        prefix: "PYENV",
        file: ".python-version",
        programs: &["python", "python3", "python2"],
        unsupported: &[],
    },
];

fn single_word(content: &str) -> Option<String> {
    let mut words = content.split_ascii_whitespace();
    let word = words.next()?;
    words.next().is_none().then(|| word.to_owned())
}

fn is_exact(version: &str) -> bool {
    version.starts_with(|first: char| first.is_ascii_digit())
        && version.matches('.').count() == 2
        && !version.contains(['/', ':'])
        && !version.contains("..")
}

impl Manager {
    fn has_hooks(&self, root: &Path) -> bool {
        let hooks = format!("{}.d", self.name);
        let plugins = std::fs::read_dir(root.join("plugins"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|plugin| plugin.path().join("etc").join(&hooks));
        [
            root.join(&hooks),
            Path::new("/usr/local/etc").join(&hooks),
            Path::new("/etc").join(&hooks),
            Path::new("/usr/lib").join(self.name).join("hooks"),
        ]
        .into_iter()
        .chain(plugins)
        .any(|directory| {
            ["version-name", "which"]
                .iter()
                .any(|command| directory.join(command).exists())
        })
    }

    fn version(&self, ctx: &Context, root: &Path, directory: &Path) -> Option<String> {
        ctx.env(&format!("{}_VERSION", self.prefix))
            .filter(|version| !version.is_empty())
            .or_else(|| {
                let start = ctx
                    .env_os("PWD")
                    .map(PathBuf::from)
                    .filter(|path| path.canonicalize().is_ok_and(|path| path == directory))
                    .unwrap_or_else(|| directory.to_path_buf());
                let path = start
                    .ancestors()
                    .map(|directory| directory.join(self.file))
                    .find(|path| path.exists())
                    .unwrap_or_else(|| root.join("version"));
                single_word(&read_file(&path)?)
            })
            .filter(|version| is_exact(version))
    }
}

pub fn resolve(ctx: &Context, shim: &Path, directory: &Path) -> Option<Resolved> {
    let program = shim.file_name()?.to_str()?;
    let folder = shim.parent()?;
    let root = folder.parent()?;
    let manager = MANAGERS
        .iter()
        .find(|manager| manager.programs.contains(&program))?;
    if folder.file_name() != Some(OsStr::new("shims"))
        || !root.join("libexec").join(manager.name).exists()
        || ["DIR", "HOOK_PATH"]
            .iter()
            .chain(manager.unsupported)
            .any(|name| ctx.env_os(&format!("{}_{name}", manager.prefix)).is_some())
        || manager.has_hooks(root)
    {
        return None;
    }
    let version = manager.version(ctx, root, directory)?;
    let prefix = root.join("versions").join(&version);
    let program = prefix.join("bin").join(program);
    if !program.is_file() || !is_executable(&program) {
        return None;
    }
    let envs = if manager.name == "goenv" {
        vec![
            ("GOROOT", prefix.to_str()?.to_owned()),
            (
                "GOPATH",
                ctx.home()?.join("go").join(&version).to_str()?.to_owned(),
            ),
        ]
    } else {
        Vec::new()
    };
    Some(Resolved { program, envs })
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use super::resolve;
    use crate::context::{Context, Env, Setup};
    use crate::files::TempDir;
    use crate::testing::setup;

    fn installation() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        for folder in ["env/shims", "env/libexec", "work/a"] {
            fs::create_dir_all(dir.path().join(folder))?;
        }
        for name in ["goenv", "nodenv"] {
            fs::write(dir.path().join("env/libexec").join(name), "")?;
        }
        for (version, program) in [("1.20.1", "go"), ("1.21.0", "go"), ("20.1.0", "node")] {
            let bin = dir.path().join("env/versions").join(version).join("bin");
            fs::create_dir_all(&bin)?;
            fs::write(bin.join(program), "")?;
            fs::set_permissions(bin.join(program), Permissions::from_mode(0o755))?;
        }
        fs::write(dir.path().join("env/version"), "1.20.1\n")?;
        Ok(dir)
    }

    fn resolved(dir: &TempDir, program: &str, envs: &[(&str, &str)]) -> Option<PathBuf> {
        let ctx = Context::with(Setup {
            env: Env::Fixed(
                envs.iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                    .collect(),
            ),
            home: Some(dir.path().to_path_buf()),
            current_dir: dir.path().join("work/a"),
            ..setup()
        });
        resolve(
            &ctx,
            &dir.path().join("env/shims").join(program),
            &ctx.current_dir,
        )
        .and_then(|resolved| {
            resolved
                .program
                .strip_prefix(dir.path().join("env/versions"))
                .ok()
                .map(PathBuf::from)
        })
    }

    #[test]
    fn global_version_is_a_fallback() -> io::Result<()> {
        let dir = installation()?;
        assert_eq!(resolved(&dir, "go", &[]), Some("1.20.1/bin/go".into()));
        Ok(())
    }

    #[test]
    fn nearest_file_is_used() -> io::Result<()> {
        let dir = installation()?;
        fs::write(dir.path().join("work/.go-version"), "1.21.0\n")?;
        assert_eq!(resolved(&dir, "go", &[]), Some("1.21.0/bin/go".into()));
        fs::write(dir.path().join("work/a/.go-version"), "1.20.1")?;
        assert_eq!(resolved(&dir, "go", &[]), Some("1.20.1/bin/go".into()));
        Ok(())
    }

    #[test]
    fn environment_is_preferred() -> io::Result<()> {
        let dir = installation()?;
        assert_eq!(
            resolved(&dir, "node", &[("NODENV_VERSION", "20.1.0")]),
            Some("20.1.0/bin/node".into())
        );
        Ok(())
    }

    #[test]
    fn go_paths_follow_the_version() -> io::Result<()> {
        let dir = installation()?;
        let ctx = Context::with(Setup {
            home: Some(dir.path().to_path_buf()),
            current_dir: dir.path().join("work"),
            env: Env::Fixed(Vec::new()),
            ..setup()
        });
        let envs = resolve(&ctx, &dir.path().join("env/shims/go"), &ctx.current_dir)
            .map(|resolved| resolved.envs)
            .unwrap_or_default();
        assert_eq!(
            envs.iter()
                .map(|(name, value)| format!(
                    "{name}={}",
                    value.replace(&*dir.path().to_string_lossy(), "")
                ))
                .collect::<Vec<_>>(),
            ["GOROOT=/env/versions/1.20.1", "GOPATH=/go/1.20.1"]
        );
        Ok(())
    }

    #[test]
    fn inexact_versions_are_left_to_the_shim() -> io::Result<()> {
        let dir = installation()?;
        for content in [
            "",
            "1.20",
            "system",
            "go-1.20.1",
            "1.20.1 1.21.0",
            "9.9.9",
            "../1.20.1",
        ] {
            fs::write(dir.path().join("work/.go-version"), content)?;
            assert_eq!(resolved(&dir, "go", &[]), None, "{content}");
        }
        Ok(())
    }

    #[test]
    fn customised_managers_are_left_to_the_shim() -> io::Result<()> {
        let dir = installation()?;
        for name in ["GOENV_DIR", "GOENV_HOOK_PATH", "GOENV_GOPATH_PREFIX"] {
            assert_eq!(resolved(&dir, "go", &[(name, "x")]), None, "{name}");
        }
        fs::create_dir_all(dir.path().join("env/plugins/x/etc/goenv.d/version-name"))?;
        assert_eq!(resolved(&dir, "go", &[]), None);
        Ok(())
    }

    #[test]
    fn other_programs_are_not_resolved() -> io::Result<()> {
        let dir = installation()?;
        assert_eq!(resolved(&dir, "gofmt", &[]), None);
        fs::remove_file(dir.path().join("env/libexec/goenv"))?;
        assert_eq!(resolved(&dir, "go", &[]), None);
        Ok(())
    }
}
