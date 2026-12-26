use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::str::FromStr;

use crate::context::{Properties, Target};

pub const USAGE: &str = "usage: tinyship init <bash|fish|zsh>\n       tinyship prompt [--continuation] [--status=N] [--pipestatus=\"N N\"] [--terminal-width=N] [--path=DIR] [--logical-path=DIR] [--cmd-duration=MS] [--keymap=NAME] [--jobs=N]\n       tinyship time";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Init {
        shell: String,
    },
    Prompt {
        properties: Properties,
        target: Target,
    },
    Time,
}

const OPTIONS: [(&str, &str); 9] = [
    ("--status", "-s"),
    ("--pipestatus", "--pipestatus"),
    ("--terminal-width", "-w"),
    ("--path", "-p"),
    ("--logical-path", "-P"),
    ("--cmd-duration", "-d"),
    ("--keymap", "-k"),
    ("--jobs", "-j"),
    ("--shlvl", "--shlvl"),
];

fn number<T: FromStr>(name: &str, value: &OsStr, default: T) -> Result<T, String> {
    let text = value.to_string_lossy();
    match text.trim() {
        "" => Ok(default),
        text => text
            .parse()
            .map_err(|_| format!("invalid value '{text}' for {name}")),
    }
}

fn split_option(argument: &OsStr) -> (&OsStr, Option<&OsStr>) {
    let bytes = argument.as_bytes();
    match bytes.iter().position(|byte| *byte == b'=') {
        Some(index) if bytes.starts_with(b"--") => (
            OsStr::from_bytes(&bytes[..index]),
            Some(OsStr::from_bytes(&bytes[index + 1..])),
        ),
        _ => (argument, None),
    }
}

fn prompt(arguments: &[OsString]) -> Result<Command, String> {
    let mut properties = Properties::default();
    let mut target = Target::Main;
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        if argument == "--continuation" {
            target = Target::Continuation;
            continue;
        }
        let (name, value) = split_option(argument);
        let (name, _) = OPTIONS
            .into_iter()
            .find(|(long, short)| name == *long || name == *short)
            .ok_or_else(|| format!("unexpected argument '{}'", argument.to_string_lossy()))?;
        let value = value
            .or_else(|| arguments.next().map(OsString::as_os_str))
            .ok_or_else(|| format!("{name} needs a value"))?;
        let text = || value.to_string_lossy().into_owned();
        match name {
            "--status" => properties.status_code = Some(text()),
            "--pipestatus" => {
                properties.pipestatus = Some(text().split(' ').map(str::to_owned).collect());
            }
            "--terminal-width" => properties.terminal_width = number(name, value, 80)?,
            "--path" => properties.path = Some(value.into()),
            "--logical-path" => properties.logical_path = Some(value.into()),
            "--cmd-duration" => properties.cmd_duration = Some(text()),
            "--keymap" => properties.keymap = text(),
            "--jobs" => properties.jobs = number(name, value, 0)?,
            _ => {}
        }
    }
    Ok(Command::Prompt { properties, target })
}

pub fn parse(arguments: &[OsString]) -> Result<Command, String> {
    match arguments {
        [command, shell] if command == "init" => Ok(Command::Init {
            shell: shell.to_string_lossy().into_owned(),
        }),
        [command, arguments @ ..] if command == "prompt" => prompt(arguments),
        [command] if command == "time" => Ok(Command::Time),
        _ => Err(USAGE.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::{Command, USAGE, parse};
    use crate::context::{Properties, Target};

    fn parsed(arguments: &[&str]) -> Result<Command, String> {
        parse(&arguments.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn init_takes_a_shell() {
        assert_eq!(
            parsed(&["init", "fish"]),
            Ok(Command::Init {
                shell: "fish".to_owned()
            })
        );
    }

    #[test]
    fn time_takes_nothing() {
        assert_eq!(parsed(&["time"]), Ok(Command::Time));
        assert_eq!(parsed(&["time", "x"]), Err(USAGE.to_owned()));
    }

    #[test]
    fn prompt_has_defaults() {
        assert_eq!(
            parsed(&["prompt"]),
            Ok(Command::Prompt {
                properties: Properties::default(),
                target: Target::Main
            })
        );
    }

    #[test]
    fn prompt_reads_every_option() {
        assert_eq!(
            parsed(&[
                "prompt",
                "--continuation",
                "--status=-1",
                "--pipestatus=0 1",
                "-w",
                "100",
                "--path=/a=b",
                "-P",
                "/c",
                "--cmd-duration=5",
                "--keymap=vicmd",
                "--jobs= 3 ",
                "--shlvl=2",
            ]),
            Ok(Command::Prompt {
                properties: Properties {
                    status_code: Some("-1".to_owned()),
                    pipestatus: Some(vec!["0".to_owned(), "1".to_owned()]),
                    terminal_width: 100,
                    path: Some("/a=b".into()),
                    logical_path: Some("/c".into()),
                    cmd_duration: Some("5".to_owned()),
                    keymap: "vicmd".to_owned(),
                    jobs: 3,
                },
                target: Target::Continuation
            })
        );
    }

    #[test]
    fn empty_numbers_use_the_defaults() {
        assert_eq!(
            parsed(&["prompt", "--jobs=", "--terminal-width="]),
            parsed(&["prompt"])
        );
    }

    #[test]
    fn invalid_arguments_are_rejected() {
        assert_eq!(parsed(&[]), Err(USAGE.to_owned()));
        assert_eq!(parsed(&["init"]), Err(USAGE.to_owned()));
        assert!(parsed(&["prompt", "--right"]).is_err());
        assert!(parsed(&["prompt", "--jobs"]).is_err());
        assert!(parsed(&["prompt", "--jobs=x"]).is_err());
    }
}
