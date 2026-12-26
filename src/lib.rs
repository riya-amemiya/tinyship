pub mod args;
pub mod config;
pub mod context;
pub mod escape;
pub mod exec;
pub mod files;
pub mod format;
pub mod git;
pub mod git_attributes;
pub mod git_changes;
pub mod git_config;
pub mod git_history;
pub mod git_ignore;
pub mod git_index;
pub mod git_objects;
pub mod git_patterns;
pub mod git_renames;
pub mod git_staged;
pub mod git_tracked;
pub mod git_untracked;
pub mod inflate;
pub mod ini;
pub mod init;
pub mod json;
pub mod memory;
pub mod modules;
pub mod os_info;
pub mod paint;
pub mod power;
pub mod prompt;
pub mod regex;
pub mod segment;
pub mod semver;
pub mod sha1;
pub mod shims;
pub mod style;
pub mod sys;
#[cfg(test)]
pub mod testing;
pub mod timestamp;
pub mod toml;
pub mod unicode;
pub mod version;
pub mod xml;
pub mod yaml;

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use args::Command;
use context::Context;

fn output(arguments: &[OsString]) -> Result<String, String> {
    match args::parse(arguments)? {
        Command::Prompt { properties, target } => {
            Ok(prompt::render(&Context::new(properties, target)))
        }
        Command::Init { shell } => {
            let executable = std::env::current_exe().map_err(|error| error.to_string())?;
            init::script(&shell, &executable)
                .ok_or_else(|| format!("cannot write an init script for '{shell}'"))
        }
        Command::Time => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|time| time.as_micros().to_string())
            .map_err(|error| error.to_string()),
    }
}

pub fn run(arguments: Vec<OsString>) -> ExitCode {
    let result = output(&arguments).and_then(|output| {
        std::io::stdout()
            .write_all(output.as_bytes())
            .map_err(|error| error.to_string())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("tinyship: {message}");
            ExitCode::FAILURE
        }
    }
}
