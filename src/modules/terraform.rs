use std::path::PathBuf;

use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::Value;
use crate::modules::Verdict;
use crate::modules::language::{Language, Settings};
use crate::segment::Segment;

const LANGUAGE: Language = Language {
    name: "terraform",
    format: "via [$symbol$workspace]($style) ",
    symbol: "\u{1f4a0} ",
    style: "bold 105",
    extensions: &["tf", "tofu", "tfplan", "tfstate"],
    folders: &[".terraform"],
    ..Language::DEFAULT
};

fn read<'a>(reader: &Reader<'a, '_>) -> (Settings<'a>, Vec<Vec<&'a str>>) {
    (
        LANGUAGE.read(reader),
        reader.str_lists(
            "commands",
            &[&["terraform", "version"], &["tofu", "version"]],
        ),
    )
}

fn workspace(ctx: &Context) -> Option<String> {
    ctx.env("TF_WORKSPACE").or_else(|| {
        let path = ctx
            .env("TF_DATA_DIR")
            .map_or_else(|| ctx.current_dir.join(".terraform"), PathBuf::from)
            .join("environment");
        if path.try_exists().ok()? {
            read_file(&path)
        } else {
            Some("default".to_owned())
        }
    })
}

pub fn detect(ctx: &Context) -> Verdict {
    match ctx.config.module(LANGUAGE.name, read).0.matches(ctx) {
        Some(true) => Verdict::Ready,
        _ => Verdict::Hidden,
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let (settings, commands) = ctx.config.module(LANGUAGE.name, read);
    settings.render(ctx, &|variable| match variable {
        "version" => settings.version(
            ctx.exec_first(&commands)?
                .stdout
                .lines()
                .next()?
                .trim_start_matches("Terraform ")
                .trim_start_matches("OpenTofu ")
                .trim()
                .trim_start_matches('v'),
        ),
        "workspace" => workspace(ctx).map(Value::Text),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use crate::exec::Output;
    use crate::testing::{ModuleRenderer, TempDir};

    fn project() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join(".terraform"))?;
        Ok(dir)
    }

    #[test]
    fn default_workspace_is_shown() -> io::Result<()> {
        assert_eq!(
            ModuleRenderer::new("terraform")
                .path(project()?.path().join("missing"))
                .collect(),
            None
        );
        let dir = project()?;
        assert_eq!(
            ModuleRenderer::new("terraform")
                .path(dir.path())
                .collect()
                .as_deref(),
            Some("via \x1b[1;38;5;105m\u{1f4a0} default\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn selected_workspace_is_shown() -> io::Result<()> {
        let dir = project()?;
        fs::write(dir.path().join(".terraform/environment"), "development")?;
        fs::create_dir(dir.path().join("data"))?;
        fs::write(dir.path().join("data/environment"), "other")?;
        let render = |renderer: ModuleRenderer| {
            renderer
                .path(dir.path())
                .config("[terraform]\nformat = \"$workspace\"")
                .collect()
        };
        assert_eq!(
            render(ModuleRenderer::new("terraform")).as_deref(),
            Some("development")
        );
        assert_eq!(
            render(
                ModuleRenderer::new("terraform")
                    .env("TF_DATA_DIR", &dir.path().join("data").to_string_lossy())
            )
            .as_deref(),
            Some("other")
        );
        assert_eq!(
            render(ModuleRenderer::new("terraform").env("TF_WORKSPACE", "x")).as_deref(),
            Some("x")
        );
        Ok(())
    }

    #[test]
    fn version_is_shown_on_request() -> io::Result<()> {
        let dir = project()?;
        for (command, output) in [
            ("terraform version", "Terraform v0.12.14\n\nYour version"),
            ("tofu version", "OpenTofu v0.12.14\n"),
        ] {
            assert_eq!(
                ModuleRenderer::new("terraform")
                    .path(dir.path())
                    .cmd(
                        command,
                        Some(Output {
                            stdout: output.to_owned(),
                            stderr: String::new()
                        })
                    )
                    .config("[terraform]\nformat = \"$version\"")
                    .collect()
                    .as_deref(),
                Some("v0.12.14")
            );
        }
        Ok(())
    }
}
