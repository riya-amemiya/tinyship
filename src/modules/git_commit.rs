use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    commit_hash_length: usize,
    format: &'a str,
    style: &'a str,
    only_detached: bool,
    tag_symbol: &'a str,
    tag_disabled: bool,
    tag_max_candidates: usize,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        commit_hash_length: reader.usize("commit_hash_length", 7),
        format: reader.str("format", "[\\($hash$tag\\)]($style) "),
        style: reader.str("style", "green bold"),
        only_detached: reader.bool("only_detached", true),
        tag_symbol: reader.str("tag_symbol", " \u{1f3f7}  "),
        tag_disabled: reader.bool("tag_disabled", true),
        tag_max_candidates: reader.usize("tag_max_candidates", 0),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    match ctx.repo() {
        Some(repo) if !repo.reftable => Verdict::Ready,
        _ => Verdict::Hidden,
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("git_commit", read);
    let repo = ctx.repo()?;
    if settings.only_detached && repo.detached_head.is_none() {
        return None;
    }
    let id = repo.head_id()?;
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "hash" => Some(Value::Text(
                id.chars().take(settings.commit_hash_length).collect(),
            )),
            "tag" if !settings.tag_disabled => {
                let output = repo.exec_with_reduced_trust(
                    ctx,
                    &[
                        "describe",
                        "--tags",
                        "--first-parent",
                        "--abbrev=0",
                        &format!("--candidates={}", settings.tag_max_candidates),
                    ],
                )?;
                Some(Value::Text(format!(
                    "{}{}",
                    settings.tag_symbol,
                    output.stdout.trim()
                )))
            }
            _ => None,
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;

    use crate::testing::{ModuleRenderer, TempDir, git};

    fn repo() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        git(dir.path(), &["commit", "--allow-empty", "-m", "x"]);
        Ok(dir)
    }

    fn render(path: &Path, config: &str) -> Option<String> {
        ModuleRenderer::new("git_commit")
            .path(path)
            .config(&format!("[git_commit]\n{config}"))
            .collect()
    }

    fn head(path: &Path, length: usize) -> String {
        git(path, &["rev-parse", "HEAD"]).stdout[..length].to_owned()
    }

    #[test]
    fn plain_folder_is_hidden() -> io::Result<()> {
        assert_eq!(
            render(TempDir::new()?.path(), "only_detached = false"),
            None
        );
        Ok(())
    }

    #[test]
    fn unborn_head_is_hidden() -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        assert_eq!(render(dir.path(), "only_detached = false"), None);
        Ok(())
    }

    #[test]
    fn attached_head_is_shown_on_request() -> io::Result<()> {
        let dir = repo()?;
        assert_eq!(render(dir.path(), ""), None);
        assert_eq!(
            render(dir.path(), "only_detached = false\ncommit_hash_length = 10"),
            Some(format!("\x1b[1;32m({})\x1b[0m ", head(dir.path(), 10)))
        );
        Ok(())
    }

    #[test]
    fn detached_head_is_shown() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["checkout", "--detach"]);
        assert_eq!(
            render(dir.path(), ""),
            Some(format!("\x1b[1;32m({})\x1b[0m ", head(dir.path(), 7)))
        );
        Ok(())
    }

    #[test]
    fn tag_is_shown_on_request() -> io::Result<()> {
        let dir = repo()?;
        let config =
            "only_detached = false\ntag_disabled = false\nformat = \"x$tag\"\ntag_symbol = \"@\"";
        assert_eq!(render(dir.path(), config).as_deref(), Some("x"));
        git(dir.path(), &["tag", "v1"]);
        assert_eq!(render(dir.path(), config).as_deref(), Some("x@v1"));
        git(dir.path(), &["commit", "--allow-empty", "-m", "y"]);
        assert_eq!(render(dir.path(), config).as_deref(), Some("x"));
        assert_eq!(
            render(dir.path(), &format!("{config}\ntag_max_candidates = 1")).as_deref(),
            Some("x@v1")
        );
        Ok(())
    }
}
