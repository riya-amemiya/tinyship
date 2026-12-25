use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::Config;
use crate::context::{Context, Env, Properties, Setup, Shell, Target};
use crate::exec::Output;
pub use crate::files::TempDir;
use crate::memory::MemoryInfo;
use crate::modules::{self, Verdict};
use crate::os_info::OsInfo;
use crate::paint::paint;
use crate::power::BatteryInfo;
use crate::toml;

pub struct ModuleRenderer {
    name: &'static str,
    setup: Setup,
}

pub fn setup() -> Setup {
    Setup {
        properties: Properties::default(),
        target: Target::Main,
        shell: Shell::Unknown,
        config: Config::from_table(Vec::new()),
        env: Env::Fixed(Vec::new()),
        home: None,
        current_dir: "/".into(),
        logical_dir: "/".into(),
        commands: Some(Vec::new()),
        battery: Some(None),
        memory: Some(None),
        os: Some(OsInfo {
            kind: "Unknown",
            version: None,
            codename: None,
        }),
        git_trusted: None,
    }
}

impl ModuleRenderer {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            setup: setup(),
        }
    }

    pub fn path(mut self, path: impl Into<PathBuf>) -> Self {
        self.setup.current_dir = path.into();
        self.setup.logical_dir = self.setup.current_dir.clone();
        self
    }

    pub fn logical_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.setup.logical_dir = path.into();
        self
    }

    pub fn home(mut self, path: impl Into<PathBuf>) -> Self {
        self.setup.home = Some(path.into());
        self
    }

    pub fn config(mut self, document: &str) -> Self {
        self.setup.config = Config::from_table(toml::parse(document).expect("valid TOML"));
        self
    }

    pub fn env(mut self, key: &str, value: &str) -> Self {
        if let Env::Fixed(variables) = &mut self.setup.env {
            variables.push((key.to_owned(), value.to_owned()));
        }
        self
    }

    pub fn cmd(mut self, command: &str, output: Option<Output>) -> Self {
        self.setup
            .commands
            .get_or_insert_default()
            .push((command.to_owned(), output));
        self
    }

    pub fn shell(mut self, shell: Shell) -> Self {
        self.setup.shell = shell;
        self
    }

    pub fn jobs(mut self, jobs: i64) -> Self {
        self.setup.properties.jobs = jobs;
        self
    }

    pub fn cmd_duration(mut self, milliseconds: u64) -> Self {
        self.setup.properties.cmd_duration = Some(milliseconds.to_string());
        self
    }

    pub fn keymap(mut self, keymap: &str) -> Self {
        self.setup.properties.keymap = keymap.to_owned();
        self
    }

    pub fn status(mut self, status: i64) -> Self {
        self.setup.properties.status_code = Some(status.to_string());
        self
    }

    pub fn battery(mut self, info: Option<BatteryInfo>) -> Self {
        self.setup.battery = Some(info);
        self
    }

    pub fn memory(mut self, info: Option<MemoryInfo>) -> Self {
        self.setup.memory = Some(info);
        self
    }

    pub fn os(mut self, info: OsInfo) -> Self {
        self.setup.os = Some(info);
        self
    }

    pub fn git_trusted(mut self, trusted: bool) -> Self {
        self.setup.git_trusted = Some(trusted);
        self
    }

    pub fn collect(self) -> Option<String> {
        let ctx = Context::with(self.setup);
        let module = modules::find(self.name).expect("known module");
        if ctx.config.is_disabled(self.name) || (module.detect)(&ctx) == Verdict::Hidden {
            return None;
        }
        Some(paint(&(module.render)(&ctx)?, ctx.shell)).filter(|output| !output.is_empty())
    }
}

pub fn git(directory: &Path, arguments: &[&str]) -> Output {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=tinyship",
            "-c",
            "user.email=tinyship@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git runs");
    let output_text = Output {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    };
    assert!(output.status.success(), "{arguments:?} {output_text:?}");
    output_text
}
