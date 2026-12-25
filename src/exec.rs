use std::ffi::OsStr;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::sys::{is_executable, wait_readable};

const EXIT_POLL_INTERVAL: Duration = Duration::from_micros(100);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub struct Invocation<'a> {
    pub program: &'a Path,
    pub arguments: &'a [&'a OsStr],
    pub envs: &'a [(&'a str, &'a str)],
    pub current_dir: &'a Path,
    pub timeout: Duration,
}

impl Output {
    pub fn into_text(self) -> String {
        if self.stdout.is_empty() {
            self.stderr
        } else {
            self.stdout
        }
    }
}

impl RawOutput {
    pub fn into_output(self) -> Option<Output> {
        if !self.success {
            return None;
        }
        Some(Output {
            stdout: String::from_utf8(self.stdout).ok()?,
            stderr: String::from_utf8(self.stderr).ok()?,
        })
    }
}

pub fn which(program: &OsStr, path: Option<&OsStr>, current_dir: &Path) -> Option<PathBuf> {
    let is_program = |path: &PathBuf| path.is_file() && is_executable(path);
    if Path::new(program).components().count() > 1 {
        return Some(current_dir.join(program)).filter(is_program);
    }
    std::env::split_paths(path?)
        .filter(|directory| !directory.as_os_str().is_empty())
        .map(|directory| current_dir.join(directory).join(program))
        .find(is_program)
}

pub fn run(invocation: &Invocation<'_>) -> Option<RawOutput> {
    let deadline = Instant::now() + invocation.timeout;
    let mut child = Command::new(invocation.program)
        .args(invocation.arguments)
        .envs(invocation.envs.iter().copied())
        .current_dir(invocation.current_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let output = collect(&mut child, deadline);
    if output.is_none() {
        child.kill().ok();
        child.wait().ok();
    }
    output
}

fn collect(child: &mut Child, deadline: Instant) -> Option<RawOutput> {
    let mut streams = [
        Some(File::from(OwnedFd::from(child.stdout.take()?))),
        Some(File::from(OwnedFd::from(child.stderr.take()?))),
    ];
    let mut contents = [Vec::new(), Vec::new()];
    let mut chunk = [0; 8192];
    while streams.iter().any(Option::is_some) {
        let ready = wait_readable(
            [0, 1].map(|index: usize| streams[index].as_ref().map(AsRawFd::as_raw_fd)),
            deadline.checked_duration_since(Instant::now())?,
        );
        for index in [0, 1] {
            let Some(stream) = streams[index].as_mut().filter(|_| ready[index]) else {
                continue;
            };
            match stream.read(&mut chunk) {
                Ok(0) => streams[index] = None,
                Ok(length) => contents[index].extend_from_slice(&chunk[..length]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
    }
    let [stdout, stderr] = contents;
    loop {
        if let Some(status) = child.try_wait().ok()? {
            return Some(RawOutput {
                success: status.success(),
                stdout,
                stderr,
            });
        }
        deadline.checked_duration_since(Instant::now())?;
        std::thread::sleep(EXIT_POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::{Invocation, Output, RawOutput, run, which};

    fn shell(script: &str, timeout: Duration) -> Option<RawOutput> {
        run(&Invocation {
            program: Path::new("/bin/sh"),
            arguments: &["-c", script].map(OsStr::new),
            envs: &[("TINYSHIP_TEST", "value")],
            current_dir: Path::new("/"),
            timeout,
        })
    }

    #[test]
    fn both_streams_are_collected() {
        assert_eq!(
            shell(
                "echo out $TINYSHIP_TEST; pwd; echo err >&2",
                Duration::from_secs(10)
            ),
            Some(RawOutput {
                success: true,
                stdout: b"out value\n/\n".to_vec(),
                stderr: b"err\n".to_vec()
            })
        );
    }

    #[test]
    fn large_output_is_collected() {
        assert_eq!(
            shell(
                "head -c 300000 /dev/zero; head -c 300000 /dev/zero >&2",
                Duration::from_secs(10)
            )
            .map(|output| (output.stdout.len(), output.stderr.len())),
            Some((300_000, 300_000))
        );
    }

    #[test]
    fn slow_command_is_stopped() {
        let start = Instant::now();
        assert_eq!(shell("exec sleep 10", Duration::from_millis(50)), None);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn slow_command_with_closed_streams_is_stopped() {
        let start = Instant::now();
        assert_eq!(
            shell("exec sleep 10 >&- 2>&-", Duration::from_millis(50)),
            None
        );
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn missing_program_has_no_output() {
        assert_eq!(
            run(&Invocation {
                program: Path::new("/nonexistent/tinyship"),
                arguments: &[],
                envs: &[],
                current_dir: Path::new("/"),
                timeout: Duration::from_secs(1),
            }),
            None
        );
    }

    #[test]
    fn failed_command_has_no_text_output() {
        assert_eq!(
            shell("echo out; exit 3", Duration::from_secs(10)).and_then(RawOutput::into_output),
            None
        );
    }

    #[test]
    fn non_unicode_output_is_dropped() {
        assert_eq!(
            RawOutput {
                success: true,
                stdout: vec![0xff],
                stderr: Vec::new()
            }
            .into_output(),
            None
        );
    }

    #[test]
    fn text_prefers_stdout() {
        assert_eq!(
            Output {
                stdout: "out".to_owned(),
                stderr: "err".to_owned()
            }
            .into_text(),
            "out"
        );
    }

    #[test]
    fn text_falls_back_to_stderr() {
        assert_eq!(
            Output {
                stdout: String::new(),
                stderr: "err".to_owned()
            }
            .into_text(),
            "err"
        );
    }

    #[test]
    fn program_is_found_in_the_path() {
        assert_eq!(
            which(
                OsStr::new("sh"),
                Some(OsStr::new(":/nonexistent:/bin")),
                Path::new("/")
            )
            .as_deref(),
            Some(Path::new("/bin/sh"))
        );
    }

    #[test]
    fn program_with_a_directory_ignores_the_path() {
        assert_eq!(
            which(OsStr::new("bin/sh"), None, Path::new("/")).as_deref(),
            Some(Path::new("/bin/sh"))
        );
    }

    #[test]
    fn directories_are_not_programs() {
        assert_eq!(
            which(OsStr::new("bin"), Some(OsStr::new("/")), Path::new("/")),
            None
        );
    }

    #[test]
    fn missing_path_finds_nothing() {
        assert_eq!(which(OsStr::new("sh"), None, Path::new("/")), None);
    }
}
