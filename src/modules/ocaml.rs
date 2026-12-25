use std::cell::LazyCell;
use std::path::Path;

use crate::config::Reader;
use crate::context::Context;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "ocaml",
    format: "via [$symbol($version )(\\($switch_indicator$switch_name\\) )]($style)",
    symbol: "\u{1f42b} ",
    style: "bold yellow",
    extensions: &["opam", "ml", "mli", "re", "rei"],
    files: &["dune", "dune-project", "jbuild", "jbuild-ignore", ".merlin"],
    folders: &["_opam", "esy.lock"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, &'a str, &'a str) {
    (
        LANGUAGE.read(reader),
        reader.str("global_switch_indicator", ""),
        reader.str("local_switch_indicator", "*"),
    )
}

pub fn detect(ctx: &Context) -> Verdict {
    ctx.config.module(LANGUAGE.name, read).0.detect(ctx)
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, global_indicator, local_indicator) = ctx.config.module(LANGUAGE.name, read);
    let switch = LazyCell::new(|| {
        let output = ctx.exec("opam", &["switch", "show", "--safe"])?.stdout;
        let switch = output.trim();
        if switch.is_empty() {
            return None;
        }
        if switch.starts_with('/') {
            let name = Path::new(switch).file_name()?.to_str()?;
            return Some((local_indicator, name.to_owned()));
        }
        Some((global_indicator, switch.to_owned()))
    });
    settings.render(ctx, &|variable| match variable {
        "switch_indicator" => Some(Value::Format(switch.as_ref()?.0.to_owned())),
        "switch_name" => Some(Value::Text(switch.as_ref()?.1.clone())),
        "version" => {
            let output = if ctx.dir()?.has_folder("esy.lock") {
                ctx.exec("esy", &["ocaml", "-vnum"])
            } else {
                ctx.exec("ocaml", &["-vnum"])
            };
            settings.version(output?.stdout.trim())
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn render(dir: &TempDir, switch: &str) -> Option<String> {
        let output = |text: &str| {
            Some(Output {
                stdout: text.to_owned(),
                stderr: String::new(),
            })
        };
        ModuleRenderer::new("ocaml")
            .path(dir.path())
            .cmd("ocaml -vnum", output("4.10.0\n"))
            .cmd("esy ocaml -vnum", output("4.08.1\n"))
            .cmd("opam switch show --safe", output(switch))
            .collect()
    }

    #[test]
    fn switches_are_shown() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("main.ml"))?;
        for (switch, expected) in [
            ("default\n", "v4.10.0 (default) "),
            ("/path/to/my-project\n", "v4.10.0 (*my-project) "),
            ("", "v4.10.0 "),
        ] {
            assert_eq!(
                render(&dir, switch),
                Some(format!("via \x1b[1;33m\u{1f42b} {expected}\x1b[0m"))
            );
        }
        Ok(())
    }

    #[test]
    fn esy_project_uses_esy() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join("esy.lock"))?;
        assert_eq!(
            render(&dir, "").as_deref(),
            Some("via \x1b[1;33m\u{1f42b} v4.08.1 \x1b[0m")
        );
        Ok(())
    }
}
