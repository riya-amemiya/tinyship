use crate::config::Reader;
use crate::context::Context;
use crate::format::{self, Value};
use crate::git::{Repo, shorten};
use crate::modules::Verdict;
use crate::segment::Segment;
use crate::unicode::graphemes;

struct Settings<'a> {
    format: &'a str,
    symbol: &'a str,
    style: &'a str,
    truncation_length: i64,
    truncation_symbol: &'a str,
    only_attached: bool,
    always_show_remote: bool,
    ignore_branches: Vec<&'a str>,
    ignore_remotes: Vec<&'a str>,
    ignore_bare_repo: bool,
}

#[derive(Default)]
struct Names {
    branch: String,
    remote_branch: String,
    remote: String,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        format: reader.str("format", "on [$symbol$branch(:$remote_branch)]($style) "),
        symbol: reader.str("symbol", "\u{e0a0} "),
        style: reader.str("style", "bold purple"),
        truncation_length: reader.i64("truncation_length", i64::MAX),
        truncation_symbol: reader.str("truncation_symbol", "\u{2026}"),
        only_attached: reader.bool("only_attached", false),
        always_show_remote: reader.bool("always_show_remote", false),
        ignore_branches: reader.strs("ignore_branches", &[]),
        ignore_remotes: reader.strs("ignore_remotes", &[]),
        ignore_bare_repo: reader.bool("ignore_bare_repo", false),
    }
}

fn names_from_git(ctx: &Context, repo: &Repo) -> Option<Names> {
    let run = |arguments: &[&str]| {
        repo.exec_with_reduced_trust(ctx, arguments)
            .map(|output| output.stdout.trim().to_owned())
    };
    let reference = run(&["symbolic-ref", "HEAD"]).filter(|name| !name.is_empty())?;
    let upstream = run(&["for-each-ref", "--format=%(upstream)", &reference])?;
    let (remote, remote_branch) = upstream
        .strip_prefix("refs/remotes/")
        .and_then(|name| {
            repo.remote_names
                .iter()
                .rev()
                .find_map(|remote| Some((remote.clone(), name.strip_prefix(remote.as_str())?)))
        })
        .unwrap_or_default();
    Some(Names {
        branch: shorten(&reference).to_owned(),
        remote_branch: remote_branch.trim_start_matches('/').to_owned(),
        remote,
    })
}

fn names(ctx: &Context, repo: &Repo) -> Option<Names> {
    if repo.reftable {
        return names_from_git(ctx, repo);
    }
    let remote = repo.remote.as_ref();
    Some(Names {
        branch: repo.branch.clone()?,
        remote_branch: remote
            .and_then(|remote| remote.branch.clone())
            .unwrap_or_default(),
        remote: remote
            .and_then(|remote| remote.name.clone())
            .unwrap_or_default(),
    })
}

pub fn truncate(text: &str, length: i64, symbol: &str) -> String {
    let parts = graphemes(text);
    match usize::try_from(length) {
        Ok(length) if length > 0 && length < parts.len() => {
            parts[..length].concat() + graphemes(symbol).first().unwrap_or(&"")
        }
        _ => text.to_owned(),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.repo().is_some() {
        Verdict::Ready
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("git_branch", read);
    let repo = ctx.repo()?;
    if settings.ignore_bare_repo && repo.workdir.is_none() {
        return None;
    }
    let names = match names(ctx, repo) {
        None if settings.only_attached => return None,
        names => names.unwrap_or_else(|| Names {
            branch: "HEAD".to_owned(),
            ..Names::default()
        }),
    };
    if settings.ignore_branches.contains(&names.branch.as_str()) {
        return None;
    }
    let shorten =
        |text: &str| truncate(text, settings.truncation_length, settings.truncation_symbol);
    let branch = shorten(&names.branch);
    let remote_branch = shorten(&names.remote_branch);
    let shows_remote =
        settings.always_show_remote || (branch != remote_branch && !remote_branch.is_empty());
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "symbol" => Some(Value::Format(settings.symbol.to_owned())),
            "branch" => Some(Value::Text(branch.clone())),
            "remote_branch" if shows_remote && !remote_branch.is_empty() => {
                Some(Value::Text(remote_branch.clone()))
            }
            "remote_name"
                if shows_remote
                    && !names.remote.is_empty()
                    && !settings.ignore_remotes.contains(&names.remote.as_str()) =>
            {
                Some(Value::Text(shorten(&names.remote)))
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

    const FORMAT: &str = "format = \"$branch(:$remote_name/$remote_branch)\"";

    fn repo(branch: &str) -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init", "-b", branch]);
        git(dir.path(), &["commit", "--allow-empty", "-m", "x"]);
        Ok(dir)
    }

    fn render(path: &Path, config: &str) -> Option<String> {
        ModuleRenderer::new("git_branch")
            .path(path)
            .config(&format!("[git_branch]\n{config}"))
            .collect()
    }

    #[test]
    fn plain_folder_is_hidden() -> io::Result<()> {
        assert_eq!(render(TempDir::new()?.path(), ""), None);
        Ok(())
    }

    #[test]
    fn branch_is_shown() -> io::Result<()> {
        assert_eq!(
            render(repo("a/b")?.path(), "").as_deref(),
            Some("on \x1b[1;35m\u{e0a0} a/b\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn detached_head_is_hidden_on_request() -> io::Result<()> {
        let dir = repo("main")?;
        git(dir.path(), &["checkout", "--detach"]);
        assert_eq!(render(dir.path(), FORMAT).as_deref(), Some("HEAD"));
        assert_eq!(render(dir.path(), "only_attached = true"), None);
        Ok(())
    }

    #[test]
    fn bare_repository_is_hidden_on_request() -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init", "--bare"]);
        assert_eq!(render(dir.path(), FORMAT).as_deref(), Some("main"));
        assert_eq!(render(dir.path(), "ignore_bare_repo = true"), None);
        Ok(())
    }

    #[test]
    fn ignored_branch_is_hidden() -> io::Result<()> {
        assert_eq!(
            render(repo("main")?.path(), "ignore_branches = [\"main\"]"),
            None
        );
        Ok(())
    }

    #[test]
    fn long_branch_is_truncated() -> io::Result<()> {
        let dir = repo("abcdef")?;
        for (length, expected) in [(3, "abc>"), (6, "abcdef"), (0, "abcdef"), (-1, "abcdef")] {
            assert_eq!(
                render(
                    dir.path(),
                    &format!("{FORMAT}\ntruncation_length = {length}\ntruncation_symbol = \">>\"")
                )
                .as_deref(),
                Some(expected)
            );
        }
        Ok(())
    }

    #[test]
    fn different_upstream_is_shown() -> io::Result<()> {
        let dir = repo("main")?;
        git(dir.path(), &["config", "branch.main.remote", "origin"]);
        git(
            dir.path(),
            &["config", "branch.main.merge", "refs/heads/main"],
        );
        assert_eq!(render(dir.path(), FORMAT).as_deref(), Some("main"));
        assert_eq!(
            render(dir.path(), &format!("{FORMAT}\nalways_show_remote = true")).as_deref(),
            Some("main:origin/main")
        );
        git(
            dir.path(),
            &["config", "branch.main.merge", "refs/heads/dev"],
        );
        assert_eq!(
            render(dir.path(), FORMAT).as_deref(),
            Some("main:origin/dev")
        );
        assert_eq!(
            render(
                dir.path(),
                &format!("{FORMAT}\nignore_remotes = [\"origin\"]")
            )
            .as_deref(),
            Some("main:/dev")
        );
        Ok(())
    }

    #[test]
    fn reftable_repository_is_read_with_git() -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init", "-b", "main", "--ref-format=reftable"]);
        git(dir.path(), &["commit", "--allow-empty", "-m", "x"]);
        git(dir.path(), &["remote", "add", "origin", "/nonexistent"]);
        git(
            dir.path(),
            &["update-ref", "refs/remotes/origin/dev", "HEAD"],
        );
        git(dir.path(), &["branch", "-u", "origin/dev"]);
        assert_eq!(
            render(dir.path(), FORMAT).as_deref(),
            Some("main:origin/dev")
        );
        git(dir.path(), &["checkout", "--detach"]);
        assert_eq!(render(dir.path(), FORMAT).as_deref(), Some("HEAD"));
        Ok(())
    }
}
