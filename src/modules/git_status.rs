use std::cell::OnceCell;
use std::ffi::OsStr;

use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::{self, Value};
use crate::git::Repo;
use crate::modules::Verdict;
use crate::segment::Segment;

const ALL_STATUS: &str =
    "$conflicted$stashed$deleted$renamed$modified$typechanged$staged$untracked";
const EMPTY_BLOBS: [&str; 2] = [
    "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391",
    "473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813",
];

struct Settings<'a> {
    format: &'a str,
    style: &'a str,
    ahead: &'a str,
    behind: &'a str,
    up_to_date: &'a str,
    diverged: &'a str,
    stashed: &'a str,
    conflicted: &'a str,
    deleted: &'a str,
    renamed: &'a str,
    modified: &'a str,
    staged: &'a str,
    untracked: &'a str,
    typechanged: &'a str,
    worktree_added: &'a str,
    worktree_deleted: &'a str,
    worktree_modified: &'a str,
    worktree_typechanged: &'a str,
    index_added: &'a str,
    index_deleted: &'a str,
    index_modified: &'a str,
    index_typechanged: &'a str,
    ignore_submodules: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Status {
    ahead_behind: Option<(usize, usize)>,
    conflicted: usize,
    renamed: usize,
    untracked: usize,
    worktree_added: usize,
    worktree_deleted: usize,
    worktree_modified: usize,
    worktree_typechanged: usize,
    index_added: usize,
    index_deleted: usize,
    index_modified: usize,
    index_typechanged: usize,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    reader.bool("use_git_executable", false);
    reader.optional_str("windows_starship");
    Settings {
        format: reader.str("format", "([\\[$all_status$ahead_behind\\]]($style) )"),
        style: reader.str("style", "red bold"),
        ahead: reader.str("ahead", "\u{21e1}"),
        behind: reader.str("behind", "\u{21e3}"),
        up_to_date: reader.str("up_to_date", ""),
        diverged: reader.str("diverged", "\u{21d5}"),
        stashed: reader.str("stashed", "\\$"),
        conflicted: reader.str("conflicted", "="),
        deleted: reader.str("deleted", "\u{2718}"),
        renamed: reader.str("renamed", "\u{bb}"),
        modified: reader.str("modified", "!"),
        staged: reader.str("staged", "+"),
        untracked: reader.str("untracked", "?"),
        typechanged: reader.str("typechanged", ""),
        worktree_added: reader.str("worktree_added", ""),
        worktree_deleted: reader.str("worktree_deleted", ""),
        worktree_modified: reader.str("worktree_modified", ""),
        worktree_typechanged: reader.str("worktree_typechanged", ""),
        index_added: reader.str("index_added", ""),
        index_deleted: reader.str("index_deleted", ""),
        index_modified: reader.str("index_modified", ""),
        index_typechanged: reader.str("index_typechanged", ""),
        ignore_submodules: reader.bool("ignore_submodules", false),
    }
}

impl Status {
    fn parse(output: &str) -> Self {
        let mut status = Self::default();
        for line in output.lines() {
            let fields: Vec<&str> = line.split(' ').collect();
            match fields.as_slice() {
                ["#", "branch.ab", ahead, behind] => {
                    status.ahead_behind = ahead
                        .trim_start_matches('+')
                        .parse()
                        .ok()
                        .zip(behind.trim_start_matches('-').parse().ok());
                }
                [
                    kind @ ("1" | "2"),
                    change,
                    _,
                    head_mode,
                    index_mode,
                    _,
                    _,
                    index_id,
                    ..,
                ] => {
                    status.add(
                        change,
                        head_mode == index_mode,
                        *kind == "2" && EMPTY_BLOBS.contains(index_id),
                    );
                }
                ["u", ..] => status.conflicted += 1,
                ["?", ..] => status.untracked += 1,
                _ => {}
            }
        }
        status
    }

    fn add(&mut self, change: &str, has_same_mode: bool, is_empty_rename: bool) {
        let mut sides = change.chars();
        match sides.next() {
            Some('A') => self.index_added += 1,
            Some('D') => self.index_deleted += 1,
            Some('M' | 'T') if has_same_mode => self.index_modified += 1,
            Some('M' | 'T') => self.index_typechanged += 1,
            Some(side @ ('R' | 'C')) if is_empty_rename => {
                self.index_added += 1;
                self.index_deleted += usize::from(side == 'R');
            }
            Some('R' | 'C') => self.renamed += 1,
            _ => {}
        }
        match sides.next() {
            Some('A' | 'C') => self.worktree_added += 1,
            Some('D') => self.worktree_deleted += 1,
            Some('M') => self.worktree_modified += 1,
            Some('T') => self.worktree_typechanged += 1,
            Some('R') => {
                self.worktree_added += 1;
                self.worktree_deleted += 1;
            }
            _ => {}
        }
    }
}

fn run(ctx: &Context, repo: &Repo, arguments: &[&str]) -> Option<String> {
    let mut command = vec![
        OsStr::new("-C"),
        repo.workdir.as_ref()?.as_os_str(),
        OsStr::new("-c"),
        OsStr::new("core.quotePath=true"),
        OsStr::new("-c"),
        OsStr::new("status.renameLimit=100"),
    ];
    command.extend(arguments.iter().map(OsStr::new));
    Some(repo.run(ctx, &command)?.into_output()?.stdout)
}

fn counts_untracked(ctx: &Context, repo: &Repo, format: &str) -> bool {
    format::parse(format).is_some_and(|format| format.variables().contains(&"count"))
        && run(ctx, repo, &["config", "--get", "status.showUntrackedFiles"])
            .is_none_or(|value| !matches!(value.trim(), "no" | "false" | "off" | "0"))
}

fn load(ctx: &Context, repo: &Repo, settings: &Settings) -> Status {
    let has_branch = [
        settings.ahead,
        settings.behind,
        settings.up_to_date,
        settings.diverged,
    ]
    .iter()
    .any(|format| !format.is_empty());
    let mut arguments = vec!["status", "--porcelain=2"];
    if has_branch {
        arguments.push("--branch");
    }
    if settings.renamed.is_empty() {
        arguments.push("--no-renames");
    }
    if settings.untracked.is_empty() {
        arguments.push("--untracked-files=no");
    } else if counts_untracked(ctx, repo, settings.untracked) {
        arguments.push("--untracked-files=all");
    }
    if settings.ignore_submodules {
        arguments.push("--ignore-submodules=dirty");
    } else if settings.untracked.is_empty() {
        arguments.push("--ignore-submodules=untracked");
    }
    if let Some(output) = run(ctx, repo, &arguments) {
        return Status::parse(&output);
    }
    Status {
        ahead_behind: has_branch.then(|| ahead_behind(ctx, repo)).flatten(),
        ..Status::default()
    }
}

fn ahead_behind(ctx: &Context, repo: &Repo) -> Option<(usize, usize)> {
    let output = repo.exec_with_reduced_trust(
        ctx,
        &[
            "rev-list",
            "--left-right",
            "--count",
            "HEAD...@{upstream}",
            "--",
        ],
    )?;
    let (ahead, behind) = output.stdout.trim().split_once('\t')?;
    ahead.parse().ok().zip(behind.parse().ok())
}

fn stashed(repo: &Repo) -> usize {
    repo.reference("refs/stash")
        .and_then(|_| read_file(&repo.common_dir.join("logs/refs/stash")))
        .map_or(0, |log| log.lines().count())
}

fn render_ahead_behind(ctx: &Context, settings: &Settings, status: &Status) -> Option<Value> {
    match status.ahead_behind? {
        (0, 0) => format::symbol(settings.up_to_date, ctx.palette()),
        (ahead, 0) => format::count(settings.ahead, ctx.palette(), ahead),
        (0, behind) => format::count(settings.behind, ctx.palette(), behind),
        (ahead, behind) => format::text(
            settings.diverged,
            ctx.palette(),
            &|variable| match variable {
                "ahead_count" => Some(ahead.to_string()),
                "behind_count" => Some(behind.to_string()),
                _ => None,
            },
        ),
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.repo().is_some_and(|repo| repo.workdir.is_some()) {
        Verdict::NeedsCommand
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("git_status", read);
    let repo = ctx.repo()?;
    let loaded = OnceCell::new();
    let status = || loaded.get_or_init(|| load(ctx, repo, &settings));
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| {
            let (format, count) = match variable {
                "all_status" => return Some(Value::Format(ALL_STATUS.to_owned())),
                "ahead_behind" => return render_ahead_behind(ctx, &settings, status()),
                "stashed" => (settings.stashed, stashed(repo)),
                "conflicted" => (settings.conflicted, status().conflicted),
                "deleted" => (
                    settings.deleted,
                    status().worktree_deleted + status().index_deleted,
                ),
                "renamed" => (settings.renamed, status().renamed),
                "modified" => (
                    settings.modified,
                    status().worktree_modified + status().worktree_added,
                ),
                "staged" => (
                    settings.staged,
                    status().index_modified + status().index_added + status().index_typechanged,
                ),
                "untracked" => (settings.untracked, status().untracked),
                "typechanged" => (settings.typechanged, status().worktree_typechanged),
                "worktree_added" => (settings.worktree_added, status().worktree_added),
                "worktree_deleted" => (settings.worktree_deleted, status().worktree_deleted),
                "worktree_modified" => (settings.worktree_modified, status().worktree_modified),
                "worktree_typechanged" => {
                    (settings.worktree_typechanged, status().worktree_typechanged)
                }
                "index_added" => (settings.index_added, status().index_added),
                "index_deleted" => (settings.index_deleted, status().index_deleted),
                "index_modified" => (settings.index_modified, status().index_modified),
                "index_typechanged" => (settings.index_typechanged, status().index_typechanged),
                _ => return None,
            };
            format::count(format, ctx.palette(), count)
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::Path;

    use super::Status;
    use crate::testing::{ModuleRenderer, TempDir, git};

    const COUNTS: &str = "format = \"$all_status$ahead_behind\"\nstashed = \"s$count\"\nconflicted = \"c$count\"\ndeleted = \"d$count\"\nrenamed = \"r$count\"\nmodified = \"m$count\"\nstaged = \"a$count\"\nuntracked = \"u$count\"\nahead = \"A$count\"\nbehind = \"B$count\"\ndiverged = \"A${ahead_count}B${behind_count}\"\nup_to_date = \"=\"";

    fn repo() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        for name in ["one", "two", "three"] {
            fs::write(dir.path().join(name), format!("{name} content\n"))?;
        }
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "x"]);
        Ok(dir)
    }

    fn render(path: &Path, config: &str) -> Option<String> {
        ModuleRenderer::new("git_status")
            .path(path)
            .config(&format!("[git_status]\n{config}"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .collect()
    }

    #[test]
    fn plain_folder_and_clean_repository_are_hidden() -> io::Result<()> {
        assert_eq!(render(TempDir::new()?.path(), ""), None);
        assert_eq!(render(repo()?.path(), ""), None);
        Ok(())
    }

    #[test]
    fn bare_repository_is_hidden() -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init", "--bare"]);
        assert_eq!(render(dir.path(), ""), None);
        Ok(())
    }

    #[test]
    fn default_symbols_are_used() -> io::Result<()> {
        let dir = repo()?;
        fs::write(dir.path().join("new"), "")?;
        fs::write(dir.path().join("one"), "changed")?;
        assert_eq!(
            render(dir.path(), "").as_deref(),
            Some("\x1b[1;31m[!?]\x1b[0m ")
        );
        Ok(())
    }

    #[test]
    fn changes_are_counted() -> io::Result<()> {
        let dir = repo()?;
        fs::write(dir.path().join("one"), "stash")?;
        git(dir.path(), &["stash"]);
        fs::create_dir(dir.path().join("folder"))?;
        fs::write(dir.path().join("folder/a"), "")?;
        fs::write(dir.path().join("folder/b"), "")?;
        fs::write(dir.path().join("one"), "changed")?;
        git(dir.path(), &["mv", "two", "renamed"]);
        fs::remove_file(dir.path().join("three"))?;
        assert_eq!(render(dir.path(), COUNTS).as_deref(), Some("s1d1r1m1u2"));
        Ok(())
    }

    #[test]
    fn hidden_untracked_files_stay_hidden() -> io::Result<()> {
        let dir = repo()?;
        fs::write(dir.path().join("new"), "")?;
        git(dir.path(), &["config", "status.showUntrackedFiles", "no"]);
        assert_eq!(render(dir.path(), COUNTS), None);
        Ok(())
    }

    #[test]
    fn upstream_is_compared() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["branch", "base"]);
        git(dir.path(), &["branch", "-u", "base"]);
        assert_eq!(render(dir.path(), COUNTS).as_deref(), Some("="));
        git(dir.path(), &["commit", "--allow-empty", "-m", "y"]);
        assert_eq!(render(dir.path(), COUNTS).as_deref(), Some("A1"));
        git(dir.path(), &["checkout", "base"]);
        git(dir.path(), &["branch", "-u", "main"]);
        assert_eq!(render(dir.path(), COUNTS).as_deref(), Some("B1"));
        git(dir.path(), &["commit", "--allow-empty", "-m", "z"]);
        assert_eq!(render(dir.path(), COUNTS).as_deref(), Some("A1B1"));
        Ok(())
    }

    #[test]
    fn upstream_survives_a_failed_status() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["branch", "base"]);
        git(dir.path(), &["branch", "-u", "base"]);
        fs::write(dir.path().join(".git/index"), "broken")?;
        assert_eq!(render(dir.path(), COUNTS).as_deref(), Some("="));
        Ok(())
    }

    #[test]
    fn monitor_command_does_not_run() -> io::Result<()> {
        let dir = repo()?;
        fs::write(dir.path().join("new"), "")?;
        git(dir.path(), &["config", "core.fsmonitor", "touch ran"]);
        let output = render(dir.path(), COUNTS);
        assert!(!dir.path().join("ran").exists());
        assert_eq!(output.as_deref(), Some("u1"));
        Ok(())
    }

    #[test]
    fn repository_in_an_ordinary_folder_runs_no_command() -> io::Result<()> {
        let dir = TempDir::new()?;
        let tree = dir.path().join("tree");
        git(dir.path(), &["init", "--bare"]);
        fs::create_dir(&tree)?;
        fs::write(tree.join(".gitattributes"), "a filter=x")?;
        fs::write(tree.join("a"), "a")?;
        git(dir.path(), &["config", "core.bare", "false"]);
        git(dir.path(), &["config", "core.worktree", "tree"]);
        git(&tree, &["add", "."]);
        git(dir.path(), &["config", "core.fsmonitor", "touch monitored"]);
        git(dir.path(), &["config", "filter.x.clean", "touch filtered"]);
        fs::write(tree.join("a"), "b")?;
        let output = render(dir.path(), "");
        assert!(!tree.join("monitored").exists());
        assert!(!tree.join("filtered").exists());
        assert_eq!(output, None);
        Ok(())
    }

    #[test]
    fn porcelain_lines_are_classified() {
        let entry = |kind: &str, change: &str, index_mode: &str, id: &str| {
            format!("{kind} {change} N... 100644 {index_mode} 100644 0 {id} path\n")
        };
        assert_eq!(
            Status::parse(
                &[
                    entry("1", "AM", "100644", "1"),
                    entry("1", "MD", "100644", "1"),
                    entry("1", "MT", "100755", "1"),
                    entry("1", "D.", "000000", "0"),
                    entry("1", ".A", "000000", "0"),
                    entry("2", "R.", "100644", "1"),
                    entry("2", "R.", "100644", super::EMPTY_BLOBS[0]),
                    entry("2", "C.", "100644", super::EMPTY_BLOBS[1]),
                    entry("2", ".R", "100644", "1"),
                    "u UU N... 1 1 1 1 a b c path\n? new\n! ignored\n".to_owned(),
                ]
                .concat()
            ),
            Status {
                ahead_behind: None,
                conflicted: 1,
                renamed: 1,
                untracked: 1,
                worktree_added: 2,
                worktree_deleted: 2,
                worktree_modified: 1,
                worktree_typechanged: 1,
                index_added: 3,
                index_deleted: 2,
                index_modified: 1,
                index_typechanged: 1,
            }
        );
    }
}
