use std::fs;
use std::path::{Path, PathBuf};

use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::segment::Segment;
use crate::sha1;
use crate::version;
use crate::yaml::{self, Field};

const PROJECT_FILES: [&str; 2] = ["Pulumi.yaml", "Pulumi.yml"];

struct Settings<'a> {
    format: &'a str,
    version_format: &'a str,
    symbol: &'a str,
    style: &'a str,
    search_upwards: bool,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        format: reader.str("format", "via [$symbol($username@)$stack]($style) "),
        version_format: reader.str("version_format", "v${raw}"),
        symbol: reader.str("symbol", "\u{f1b2} "),
        style: reader.str("style", "bold 5"),
        search_upwards: reader.bool("search_upwards", true),
    }
}

fn project_file(ctx: &Context) -> Option<PathBuf> {
    ctx.logical_dir.ancestors().find_map(|directory| {
        PROJECT_FILES
            .iter()
            .any(|name| directory.join(name).symlink_metadata().is_ok())
            .then(|| fs::read_dir(directory).ok())
            .flatten()?
            .flatten()
            .find(|entry| PROJECT_FILES.iter().any(|name| entry.file_name() == *name))
            .map(|entry| entry.path())
    })
}

fn short_version(output: &str) -> &str {
    let version = output.strip_prefix('v').unwrap_or(output).trim_end();
    version
        .match_indices('.')
        .nth(2)
        .map_or(version, |(end, _)| &version[..end])
}

fn home(ctx: &Context) -> Option<PathBuf> {
    ctx.env("PULUMI_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(ctx.home()?.join(".pulumi")))
}

fn credentials(ctx: &Context) -> Option<ninjson::Value> {
    ninjson::parse(&read_file(&home(ctx)?.join("credentials.json"))?).ok()
}

fn username(ctx: &Context) -> Option<String> {
    let credentials = credentials(ctx)?;
    credentials
        .get("accounts")?
        .get(credentials.get("current")?.as_str()?)?
        .get("username")?
        .as_str()
        .map(str::to_owned)
}

fn stack(ctx: &Context, project_file: &Path) -> Option<String> {
    let project = read_file(project_file)?;
    let text = |path: &[&str]| match yaml::field(&project, path)? {
        Field::Text(text) => Some(text),
        _ => None,
    };
    let workspace = ninjson::parse(&read_file(&home(ctx)?.join("workspaces").join(format!(
        "{}-{}-workspace.json",
        text(&["name"])?,
        sha1::hex_digest(project_file.to_str()?.as_bytes())
    )))?)
    .ok()?;
    let backend = ctx
        .env("PULUMI_BACKEND_URL")
        .or_else(|| text(&["backend", "url"]))
        .or_else(|| Some(credentials(ctx)?.get("current")?.as_str()?.to_owned()));
    let stacks = workspace.get("stacks");
    backend
        .as_deref()
        .and_then(|url| stacks?.get(url))
        .or_else(|| {
            workspace
                .get("stack")
                .filter(|stack| stack.as_str().is_some())
        })
        .or_else(|| match stacks {
            Some(ninjson::Value::Object(stacks)) if backend.is_none() && stacks.len() == 1 => {
                stacks.values().next()
            }
            _ => None,
        })?
        .as_str()
        .map(str::to_owned)
}

pub fn detect(ctx: &Context) -> Verdict {
    let settings = ctx.config.module("pulumi", read);
    match ctx.dir_matches(&PROJECT_FILES, &[], &[]) {
        Some(is_match) if (is_match || settings.search_upwards) && project_file(ctx).is_some() => {
            Verdict::Ready
        }
        _ => Verdict::Hidden,
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("pulumi", read);
    let project_file = project_file(ctx)?;
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "version" => version::format_module_version(
                short_version(&ctx.exec("pulumi", &["version"])?.stdout),
                settings.version_format,
            )
            .map(Value::Text),
            "username" => username(ctx).map(Value::Text),
            "stack" => stack(ctx, &project_file).map(Value::Text),
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use crate::exec::Output;
    use crate::sha1;
    use crate::testing::{ModuleRenderer, TempDir};

    fn project(definition: &str, workspace: &str) -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        let file = dir.path().join("Pulumi.yaml");
        fs::write(&file, definition)?;
        fs::create_dir_all(dir.path().join(".pulumi/workspaces"))?;
        fs::create_dir(dir.path().join("sub"))?;
        fs::write(
            dir.path().join(format!(
                ".pulumi/workspaces/app-{}-workspace.json",
                sha1::hex_digest(file.to_string_lossy().as_bytes())
            )),
            workspace,
        )?;
        Ok(dir)
    }

    fn renderer(dir: &TempDir) -> ModuleRenderer {
        ModuleRenderer::new("pulumi")
            .path(dir.path().join("sub"))
            .home(dir.path())
    }

    #[test]
    fn stack_and_user_are_shown() -> io::Result<()> {
        let dir = project("name: app\n", "{\"stack\": \"launch\"}")?;
        fs::write(
            dir.path().join(".pulumi/credentials.json"),
            "{\"current\": \"https://x\", \"accounts\": {\"https://x\": {\"username\": \"me\"}}}",
        )?;
        assert_eq!(
            renderer(&dir).collect().as_deref(),
            Some("via \x1b[1;38;5;5m\u{f1b2} me@launch\x1b[0m ")
        );
        assert_eq!(
            renderer(&dir)
                .config("[pulumi]\nsearch_upwards = false")
                .collect(),
            None
        );
        Ok(())
    }

    #[test]
    fn backend_selects_the_stack() -> io::Result<()> {
        let stack =
            |renderer: ModuleRenderer| renderer.config("[pulumi]\nformat = \"<$stack>\"").collect();
        let stacks = "{\"stack\": \"old\", \"stacks\": {\"file://a\": \"a\", \"file://b\": \"b\"}}";
        let dir = project("name: app\nbackend:\n  url: file://a\n", stacks)?;
        assert_eq!(stack(renderer(&dir)).as_deref(), Some("<a>"));
        assert_eq!(
            stack(renderer(&dir).env("PULUMI_BACKEND_URL", "file://b")).as_deref(),
            Some("<b>")
        );
        assert_eq!(
            stack(renderer(&dir).env("PULUMI_BACKEND_URL", "file://c")).as_deref(),
            Some("<old>")
        );
        let dir = project("name: app\n", "{\"stacks\": {\"file://a\": \"a\"}}")?;
        assert_eq!(stack(renderer(&dir)).as_deref(), Some("<a>"));
        assert_eq!(
            stack(renderer(&dir).env("PULUMI_BACKEND_URL", "file://c")).as_deref(),
            Some("<>")
        );
        for stacks in [
            "{\"stacks\": {\"file://a\": \"a\", \"file://b\": \"b\"}}",
            "{\"stacks\": \"a\"}",
        ] {
            let dir = project("name: app\n", stacks)?;
            assert_eq!(stack(renderer(&dir)).as_deref(), Some("<>"), "{stacks}");
        }
        Ok(())
    }

    #[test]
    fn development_version_is_shortened() -> io::Result<()> {
        let dir = project("name: app\n", "{}")?;
        for (output, expected) in [
            ("v3.12.0-alpha.1630554544+f89e9a29.dirty\n", "v3.12.0-alpha"),
            ("1.2.3\n", "v1.2.3"),
        ] {
            assert_eq!(
                renderer(&dir)
                    .cmd(
                        "pulumi version",
                        Some(Output {
                            stdout: output.to_owned(),
                            stderr: String::new()
                        })
                    )
                    .config("[pulumi]\nformat = \"$version\"")
                    .collect()
                    .as_deref(),
                Some(expected)
            );
        }
        Ok(())
    }

    #[test]
    fn other_folder_is_hidden() -> io::Result<()> {
        assert_eq!(
            ModuleRenderer::new("pulumi")
                .path(TempDir::new()?.path())
                .collect(),
            None
        );
        Ok(())
    }
}
