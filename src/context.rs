use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use crate::config::{Config, RootConfig};
use crate::exec::{self, Invocation, Output, RawOutput};
use crate::files::{self, DirContents, TempDir};
use crate::git::Repo;
use crate::memory::{self, MemoryInfo};
use crate::os_info::{self, OsInfo};
use crate::power::{self, BatteryInfo};
use crate::shims::{self, Resolved};
use crate::style::Palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Bash,
    Fish,
    Zsh,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Main,
    Continuation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Properties {
    pub status_code: Option<String>,
    pub pipestatus: Option<Vec<String>>,
    pub terminal_width: usize,
    pub path: Option<PathBuf>,
    pub logical_path: Option<PathBuf>,
    pub cmd_duration: Option<String>,
    pub keymap: String,
    pub jobs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Env {
    Process,
    Fixed(Vec<(String, String)>),
}

pub struct Setup {
    pub properties: Properties,
    pub target: Target,
    pub shell: Shell,
    pub config: Config,
    pub env: Env,
    pub home: Option<PathBuf>,
    pub current_dir: PathBuf,
    pub logical_dir: PathBuf,
    pub commands: Option<Vec<(String, Option<Output>)>>,
    pub battery: Option<Option<BatteryInfo>>,
    pub memory: Option<Option<MemoryInfo>>,
    pub os: Option<OsInfo>,
    pub git_trusted: Option<bool>,
}

pub struct Context {
    pub config: Config,
    pub root: RootConfig,
    pub properties: Properties,
    pub target: Target,
    pub shell: Shell,
    pub current_dir: PathBuf,
    pub logical_dir: PathBuf,
    env: Env,
    home: Option<PathBuf>,
    commands: Option<Vec<(String, Option<Output>)>>,
    battery: Option<Option<BatteryInfo>>,
    memory: Option<Option<MemoryInfo>>,
    os: Option<OsInfo>,
    git_trusted: Option<bool>,
    dir: OnceLock<Option<DirContents>>,
    repo: OnceLock<Option<Repo>>,
}

impl Default for Properties {
    fn default() -> Self {
        Self {
            status_code: None,
            pipestatus: None,
            terminal_width: 80,
            path: None,
            logical_path: None,
            cmd_duration: None,
            keymap: "viins".to_owned(),
            jobs: 0,
        }
    }
}

impl Env {
    fn get(&self, key: &str) -> Option<OsString> {
        match self {
            Self::Process => std::env::var_os(key),
            Self::Fixed(variables) => variables
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.into()),
        }
    }
}

impl Context {
    pub fn new(properties: Properties, target: Target) -> Self {
        let home = std::env::home_dir();
        let working_dir = std::env::var_os("PWD").map(PathBuf::from);
        let current_dir = properties
            .path
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .or_else(|| working_dir.clone())
            .or_else(|| properties.logical_path.clone())
            .unwrap_or_default();
        let logical_dir = properties
            .logical_path
            .clone()
            .or(working_dir)
            .unwrap_or_else(|| current_dir.clone());
        let config_path = std::env::var_os("STARSHIP_CONFIG")
            .map(PathBuf::from)
            .or_else(|| Some(home.as_ref()?.join(".config/starship.toml")));
        Self::with(Setup {
            properties,
            target,
            shell: match std::env::var("STARSHIP_SHELL").as_deref() {
                Ok("bash") => Shell::Bash,
                Ok("fish") => Shell::Fish,
                Ok("zsh") => Shell::Zsh,
                _ => Shell::Unknown,
            },
            config: Config::from_file(config_path.as_deref()),
            env: Env::Process,
            home,
            current_dir,
            logical_dir,
            commands: None,
            battery: None,
            memory: None,
            os: None,
            git_trusted: None,
        })
    }

    pub fn with(setup: Setup) -> Self {
        let expanded = match (setup.current_dir.strip_prefix("~"), &setup.home) {
            (Ok(rest), Some(home)) => home.join(rest),
            _ => setup.current_dir,
        };
        let properties = Properties {
            status_code: setup
                .properties
                .status_code
                .filter(|status| !status.is_empty()),
            pipestatus: setup
                .properties
                .pipestatus
                .filter(|statuses| statuses.as_slice() != [""]),
            ..setup.properties
        };
        Self {
            root: setup.config.root(),
            config: setup.config,
            properties,
            target: setup.target,
            shell: setup.shell,
            current_dir: expanded.canonicalize().unwrap_or(expanded),
            logical_dir: setup.logical_dir,
            env: setup.env,
            home: setup.home,
            commands: setup.commands,
            battery: setup.battery,
            memory: setup.memory,
            os: setup.os,
            git_trusted: setup.git_trusted,
            dir: OnceLock::new(),
            repo: OnceLock::new(),
        }
    }

    pub fn palette(&self) -> &Palette {
        &self.root.palette
    }

    pub fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    pub fn env(&self, key: &str) -> Option<String> {
        self.env.get(key)?.into_string().ok()
    }

    pub fn env_os(&self, key: &str) -> Option<OsString> {
        self.env.get(key)
    }

    pub fn detect_env_vars(&self, names: &[&str]) -> bool {
        let is_set = |name: &str| self.env(name).is_some();
        let (negated, required): (Vec<&str>, Vec<&str>) =
            names.iter().partition(|name| name.starts_with('!'));
        !negated.iter().any(|name| is_set(&name[1..]))
            && (required.is_empty() || required.into_iter().any(is_set))
    }

    pub fn dir(&self) -> Option<&DirContents> {
        self.dir
            .get_or_init(|| {
                DirContents::scan(
                    &self.current_dir,
                    Duration::from_millis(self.root.scan_timeout),
                    self.root.follow_symlinks,
                )
            })
            .as_ref()
    }

    pub fn dir_matches(
        &self,
        files: &[&str],
        extensions: &[&str],
        folders: &[&str],
    ) -> Option<bool> {
        Some(self.dir()?.matches(files, extensions, folders))
    }

    pub fn find_in_ancestors(&self, files: &[&str], folders: &[&str]) -> Option<PathBuf> {
        files::find_in_ancestors(&self.current_dir, files, folders)
    }

    pub fn read_file_from_pwd(&self, name: &str) -> Option<String> {
        self.dir()?.has_file_name(name).then_some(())?;
        files::read_file(&self.current_dir.join(name))
    }

    pub fn which(&self, program: impl AsRef<OsStr>) -> Option<PathBuf> {
        let path = self.env_os("PATH").or_else(|| std::env::var_os("PATH"));
        exec::which(program.as_ref(), path.as_deref(), &self.current_dir)
    }

    pub fn exec(&self, program: impl AsRef<OsStr>, arguments: &[&str]) -> Option<Output> {
        self.exec_in(program.as_ref(), arguments, || {
            Some(self.current_dir.clone())
        })
    }

    pub fn exec_first(&self, commands: &[Vec<&str>]) -> Option<Output> {
        commands
            .iter()
            .find_map(|command| self.exec(command.first()?, &command[1..]))
    }

    pub fn exec_in_empty_dir(
        &self,
        program: impl AsRef<OsStr>,
        arguments: &[&str],
    ) -> Option<Output> {
        let directory = OnceLock::new();
        self.exec_in(program.as_ref(), arguments, || {
            Some(
                directory
                    .get_or_init(|| TempDir::new().ok())
                    .as_ref()?
                    .path()
                    .to_path_buf(),
            )
        })
    }

    fn exec_in(
        &self,
        program: &OsStr,
        arguments: &[&str],
        directory: impl Fn() -> Option<PathBuf>,
    ) -> Option<Output> {
        if let Some(commands) = &self.commands {
            let command = [&[&*program.to_string_lossy()], arguments]
                .concat()
                .join(" ");
            return commands
                .iter()
                .find(|(name, _)| *name == command)
                .and_then(|(_, output)| output.clone());
        }
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        let program = self.which(program)?;
        let directory = directory()?;
        let resolved = shims::resolve(self, &program, &directory).unwrap_or(Resolved {
            program,
            envs: Vec::new(),
        });
        let envs: Vec<(&str, &str)> = resolved
            .envs
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        self.run(&resolved.program, &arguments, &envs, &directory)?
            .into_output()
    }

    pub fn exec_raw(
        &self,
        program: &Path,
        arguments: &[&OsStr],
        envs: &[(&str, &str)],
    ) -> Option<RawOutput> {
        self.run(program, arguments, envs, &self.current_dir)
    }

    fn run(
        &self,
        program: &Path,
        arguments: &[&OsStr],
        envs: &[(&str, &str)],
        current_dir: &Path,
    ) -> Option<RawOutput> {
        let fixed = match &self.env {
            Env::Process => &[],
            Env::Fixed(variables) => variables.as_slice(),
        };
        let envs: Vec<(&str, &str)> = fixed
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .chain(envs.iter().copied())
            .collect();
        exec::run(&Invocation {
            program,
            arguments,
            envs: &envs,
            current_dir,
            timeout: Duration::from_millis(self.root.command_timeout),
        })
    }

    pub fn cmd_duration(&self) -> Option<u128> {
        self.properties.cmd_duration.as_deref()?.parse().ok()
    }

    pub fn repo(&self) -> Option<&Repo> {
        self.repo
            .get_or_init(|| {
                let repo = Repo::discover(self)?;
                Some(Repo {
                    trusted: self.git_trusted.unwrap_or(repo.trusted),
                    ..repo
                })
            })
            .as_ref()
    }

    pub fn battery(&self, threshold: i64) -> Option<BatteryInfo> {
        self.battery
            .unwrap_or_else(|| power::battery_info(threshold))
    }

    pub fn memory(&self) -> Option<MemoryInfo> {
        self.memory.unwrap_or_else(memory::memory_info)
    }

    pub fn os(&self) -> OsInfo {
        self.os.clone().unwrap_or_else(|| os_info::current(self))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    use super::{Context, Env, Properties, Setup};
    use crate::exec::Output;
    use crate::files::TempDir;
    use crate::testing::setup;

    fn assert_sync<T: Sync>() {}

    fn with_env(variables: &[(&str, &str)]) -> Context {
        Context::with(Setup {
            env: Env::Fixed(
                variables
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                    .collect(),
            ),
            ..setup()
        })
    }

    #[test]
    fn context_is_shared_between_threads() {
        assert_sync::<Context>();
    }

    #[test]
    fn empty_statuses_are_missing() {
        let ctx = Context::with(Setup {
            properties: Properties {
                status_code: Some(String::new()),
                pipestatus: Some(vec![String::new()]),
                ..Properties::default()
            },
            ..setup()
        });
        assert_eq!(ctx.properties.status_code, None);
        assert_eq!(ctx.properties.pipestatus, None);
    }

    #[test]
    fn current_directory_is_canonical() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join("real"))?;
        symlink(dir.path().join("real"), dir.path().join("link"))?;
        let ctx = Context::with(Setup {
            home: Some(dir.path().to_path_buf()),
            current_dir: "~/link".into(),
            logical_dir: "~/link".into(),
            ..setup()
        });
        assert_eq!(ctx.current_dir, dir.path().join("real"));
        assert_eq!(ctx.logical_dir, Path::new("~/link"));
        Ok(())
    }

    #[test]
    fn missing_current_directory_is_kept() {
        let ctx = Context::with(Setup {
            current_dir: "/nonexistent/tinyship".into(),
            ..setup()
        });
        assert_eq!(ctx.current_dir, Path::new("/nonexistent/tinyship"));
        assert_eq!(ctx.dir_matches(&["a"], &[], &[]), None);
        assert_eq!(ctx.read_file_from_pwd("a"), None);
    }

    #[test]
    fn environment_variables_are_detected() {
        let ctx = with_env(&[("A", "1")]);
        assert!(ctx.detect_env_vars(&[]));
        assert!(ctx.detect_env_vars(&["A", "B"]));
        assert!(!ctx.detect_env_vars(&["B"]));
        assert!(ctx.detect_env_vars(&["!B"]));
        assert!(!ctx.detect_env_vars(&["A", "!A"]));
        assert!(!ctx.detect_env_vars(&["B", "!C"]));
    }

    #[test]
    fn file_is_read_from_the_current_directory() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::write(dir.path().join("a"), "text")?;
        let ctx = Context::with(Setup {
            current_dir: dir.path().to_path_buf(),
            ..setup()
        });
        assert_eq!(ctx.read_file_from_pwd("a").as_deref(), Some("text"));
        assert_eq!(ctx.read_file_from_pwd("b"), None);
        assert_eq!(
            ctx.find_in_ancestors(&["a"], &[]),
            Some(dir.path().to_path_buf())
        );
        Ok(())
    }

    #[test]
    fn mocked_commands_are_looked_up() {
        let output = Output {
            stdout: "x".to_owned(),
            stderr: String::new(),
        };
        let ctx = Context::with(Setup {
            commands: Some(vec![
                ("a b".to_owned(), Some(output.clone())),
                ("c".to_owned(), None),
            ]),
            ..setup()
        });
        assert_eq!(ctx.exec("a", &["b"]), Some(output.clone()));
        assert_eq!(ctx.exec_in_empty_dir("a", &["b"]), Some(output.clone()));
        assert_eq!(ctx.exec("sh", &["-c", "true"]), None);
        assert_eq!(
            ctx.exec_first(&[vec![], vec!["c"], vec!["a", "b"]]),
            Some(output)
        );
    }

    #[test]
    fn commands_run_in_the_current_directory() -> io::Result<()> {
        let dir = TempDir::new()?;
        let ctx = Context::with(Setup {
            commands: None,
            current_dir: dir.path().to_path_buf(),
            env: Env::Fixed(vec![("TINYSHIP_TEST".to_owned(), "value".to_owned())]),
            ..setup()
        });
        assert_eq!(
            ctx.exec("sh", &["-c", "pwd; echo $TINYSHIP_TEST"])
                .map(|output| output.stdout),
            Some(format!("{}\nvalue\n", dir.path().display()))
        );
        Ok(())
    }

    #[test]
    fn empty_directory_is_removed_after_the_command() {
        let ctx = Context::with(Setup {
            commands: None,
            ..setup()
        });
        let directory = ctx
            .exec_in_empty_dir("pwd", &[])
            .map(|output| output.stdout.trim().to_owned());
        assert!(
            directory.is_some_and(
                |path| Path::new(&path) != ctx.current_dir && !Path::new(&path).exists()
            )
        );
    }

    #[test]
    fn duration_must_be_a_number() {
        let duration = |text: Option<&str>| {
            Context::with(Setup {
                properties: Properties {
                    cmd_duration: text.map(str::to_owned),
                    ..Properties::default()
                },
                ..setup()
            })
            .cmd_duration()
        };
        assert_eq!(duration(Some("12")), Some(12));
        assert_eq!(duration(Some("")), None);
        assert_eq!(duration(None), None);
    }
}
