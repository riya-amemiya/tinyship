use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, id};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

const MINIMAL_PATH: &str = "/usr/bin:/bin";
const STARSHIP_VERSION: &str = "1.28.1";

fn starship() -> Option<&'static Path> {
    static STARSHIP: OnceLock<Option<PathBuf>> = OnceLock::new();
    STARSHIP
        .get_or_init(|| {
            let path = env::var_os("TINYSHIP_PARITY_STARSHIP")
                .map(PathBuf::from)
                .or_else(|| {
                    env::split_paths(&env::var_os("PATH")?)
                        .map(|directory| directory.join("starship"))
                        .find(|path| path.is_file())
                })?;
            let version = Command::new(&path).arg("--version").output().ok()?;
            String::from_utf8_lossy(&version.stdout)
                .contains(STARSHIP_VERSION)
                .then_some(path)
        })
        .as_deref()
}

fn are_close(left: &str, right: &str) -> bool {
    let words = |text: &str| text.replace(|character: char| character.is_ascii_digit(), "");
    let numbers = |text: &str| -> Vec<u64> {
        text.split(|character: char| !character.is_ascii_digit())
            .filter_map(|number| number.parse().ok())
            .collect()
    };
    let (left_numbers, right_numbers) = (numbers(left), numbers(right));
    words(left) == words(right)
        && left_numbers.len() == right_numbers.len()
        && left_numbers
            .iter()
            .zip(&right_numbers)
            .all(|(left, right)| left.abs_diff(*right) <= 1)
}

pub struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    pub fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let sandbox = Self {
            root: env::temp_dir()
                .canonicalize()
                .expect("the temporary folder resolves")
                .join(format!(
                    "tinyship-parity-{}-{}",
                    id(),
                    COUNTER.fetch_add(1, Ordering::Relaxed)
                )),
        };
        sandbox.mkdir("");
        sandbox.write(
            "../home/.gitconfig",
            "[user]\n\tname = Parity\n\temail = parity@example.invalid\n[init]\n\tdefaultBranch = main\n",
        );
        fs::create_dir_all(sandbox.root.join("bin")).expect("the program folder is created");
        sandbox
    }

    pub fn path(&self, path: &str) -> PathBuf {
        match path.strip_prefix("../") {
            Some(path) => self.root.join(path),
            None => self.root.join("work").join(path),
        }
    }

    pub fn mkdir(&self, path: &str) {
        fs::create_dir_all(self.path(path)).expect("the folder is created");
    }

    pub fn write(&self, path: &str, content: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().expect("the file has a parent"))
            .expect("the parent is created");
        fs::write(path, content).expect("the file is written");
    }

    pub fn git(&self, arguments: &[&str]) -> bool {
        Command::new("git")
            .args(arguments)
            .current_dir(self.path(""))
            .env_clear()
            .env("HOME", self.path("../home"))
            .env("PATH", MINIMAL_PATH)
            .output()
            .expect("git runs")
            .status
            .success()
    }

    pub fn commit(&self, file: &str, content: &str) {
        self.write(file, content);
        assert!(self.git(&["add", "-A"]) && self.git(&["commit", "-m", file]));
    }

    pub fn program(&self, name: &str, stdout: &str, stderr: &str) {
        let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
        let file = format!("../bin/{name}");
        self.write(
            &file,
            &format!(
                "#!/bin/sh\nprintf '%s' {}\nprintf '%s' {} >&2\n",
                quote(stdout),
                quote(stderr)
            ),
        );
        fs::set_permissions(self.path(&file), Permissions::from_mode(0o755))
            .expect("the program is executable");
    }

    pub fn run(&self) -> Run<'_> {
        Run {
            sandbox: self,
            directory: self.path(""),
            logical: None,
            arguments: Vec::new(),
            envs: vec![
                ("HOME".into(), self.path("../home").into()),
                (
                    "PATH".into(),
                    format!("{}:{MINIMAL_PATH}", self.path("../bin").display()).into(),
                ),
                ("TERM".into(), "xterm-256color".into()),
            ],
            allows_drift: false,
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).ok();
    }
}

pub struct Run<'a> {
    sandbox: &'a Sandbox,
    directory: PathBuf,
    logical: Option<PathBuf>,
    arguments: Vec<OsString>,
    envs: Vec<(OsString, OsString)>,
    allows_drift: bool,
}

impl Run<'_> {
    pub fn allows_drift(mut self) -> Self {
        self.allows_drift = true;
        self
    }

    pub fn directory(mut self, directory: impl AsRef<Path>) -> Self {
        self.directory = self.sandbox.path("").join(directory);
        self
    }

    pub fn logical(mut self, directory: &str) -> Self {
        self.logical = Some(self.sandbox.path(directory));
        self
    }

    pub fn arguments(mut self, arguments: &[&str]) -> Self {
        self.arguments.extend(arguments.iter().map(Into::into));
        self
    }

    pub fn env(mut self, name: &str, value: impl AsRef<OsStr>) -> Self {
        self.envs.push((name.into(), value.as_ref().into()));
        self
    }

    pub fn config(self, document: &str) -> Self {
        self.sandbox.write("../starship.toml", document);
        let path = self.sandbox.path("../starship.toml");
        self.env("STARSHIP_CONFIG", path)
    }

    pub fn real(self) -> Self {
        ["HOME", "PATH"].into_iter().fold(self, |run, name| {
            run.env(name, env::var_os(name).unwrap_or_default())
        })
    }

    pub fn shell_shows(&self, shell: &[&str], script: &str, expected: &[&str]) {
        let Some(starship) = starship() else {
            eprintln!("skipped, starship {STARSHIP_VERSION} is not installed");
            return;
        };
        let execute = |program: &Path| {
            let output = Command::new(shell[0])
                .args(&shell[1..])
                .arg(script.replace("PROGRAM", &program.to_string_lossy()))
                .current_dir(&self.directory)
                .env_clear()
                .envs(self.envs.iter().map(|(name, value)| (name, value)))
                .env("PATH", env::var_os("PATH").unwrap_or_default())
                .output()
                .ok()?;
            Some((
                String::from_utf8_lossy(&output.stdout).into_owned(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ))
        };
        let (Some((reference, _)), Some((actual, errors))) = (
            execute(starship),
            execute(Path::new(env!("CARGO_BIN_EXE_tinyship"))),
        ) else {
            eprintln!("skipped, {} is not installed", shell[0]);
            return;
        };
        for expected in expected {
            assert!(
                actual.contains(expected),
                "tinyship lacks {expected:?} in {actual:?}\n{errors}"
            );
        }
        assert_eq!(actual, reference, "tinyship on the left\n{errors}");
        assert_eq!(errors, "");
    }

    pub fn shows(&self, expected: &str) {
        self.shows_all(&[expected]);
    }

    pub fn agrees(&self) {
        self.shows_all(&[]);
    }

    pub fn shows_all(&self, expected: &[&str]) {
        let Some(starship) = starship() else {
            eprintln!("skipped, starship {STARSHIP_VERSION} is not installed");
            return;
        };
        for shell in [Some("bash"), Some("fish"), Some("zsh"), None] {
            let execute = || {
                (
                    self.execute(starship, shell),
                    self.execute(Path::new(env!("CARGO_BIN_EXE_tinyship")), shell),
                )
            };
            let agrees = |reference: &Output, actual: &Output| {
                reference.stdout == actual.stdout
                    || (self.allows_drift
                        && are_close(
                            &String::from_utf8_lossy(&reference.stdout),
                            &String::from_utf8_lossy(&actual.stdout),
                        ))
            };
            let (reference, actual) = (0..2)
                .map(|_| execute())
                .find(|(reference, actual)| agrees(reference, actual))
                .unwrap_or_else(execute);
            let text = String::from_utf8_lossy(&reference.stdout);
            for expected in expected {
                assert!(
                    text.contains(expected),
                    "starship lacks {expected:?} in {text:?}\n{}",
                    String::from_utf8_lossy(&reference.stderr)
                );
            }
            assert!(actual.status.success() && reference.status.success());
            assert!(
                agrees(&reference, &actual),
                "tinyship shows {:?}\nstarship shows {text:?}\nshell {shell:?}, {:?}",
                String::from_utf8_lossy(&actual.stdout),
                self.directory
            );
        }
    }

    fn execute(&self, program: &Path, shell: Option<&str>) -> Output {
        let flag = |name: &str, path: &Path| {
            let mut flag = OsString::from(name);
            flag.push(path);
            flag
        };
        Command::new(program)
            .arg("prompt")
            .arg(flag("--path=", &self.directory))
            .arg(flag(
                "--logical-path=",
                self.logical.as_ref().unwrap_or(&self.directory),
            ))
            .args(&self.arguments)
            .current_dir(&self.directory)
            .env_clear()
            .envs(self.envs.iter().map(|(name, value)| (name, value)))
            .envs(shell.map(|shell| ("STARSHIP_SHELL", shell)))
            .output()
            .expect("the program runs")
    }
}
