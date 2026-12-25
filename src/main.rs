use std::process::ExitCode;

fn main() -> ExitCode {
    tinyship::run(std::env::args_os().skip(1).collect())
}
