use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Instant;

use haymdall::memmem::Finder;

use crate::context::Context;
use crate::files::read_bytes;
use crate::git::{Repo, find_git_dir};
use crate::git_attributes::{Attributes, keeps_content};
use crate::git_config::{self, GitConfig, expand_path, parse_boolean, user_file};
use crate::git_history::{self, Head};
use crate::git_ignore::Rules;
use crate::git_index::{self, Index};
use crate::git_objects::Store;
use crate::git_staged;
use crate::git_tracked::{self, Checks};
use crate::git_untracked::Scan;

const MAX_MONITORED_ENTRIES: usize = 25_000;
const VARIABLES: [&str; 17] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_ATTR_NOSYSTEM",
    "GIT_ATTR_SOURCE",
    "GIT_BASENAME_FACTOR",
    "GIT_COMMON_DIR",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_REFERENCE_BACKEND",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub ahead_behind: Option<(usize, usize)>,
    pub conflicted: usize,
    pub renamed: usize,
    pub untracked: usize,
    pub worktree_added: usize,
    pub worktree_deleted: usize,
    pub worktree_modified: usize,
    pub worktree_typechanged: usize,
    pub index_added: usize,
    pub index_deleted: usize,
    pub index_modified: usize,
    pub index_typechanged: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Untracked {
    Hidden,
    Detected,
    Counted,
}

pub struct Request {
    pub has_branch: bool,
    pub has_renames: bool,
    pub untracked: Untracked,
    pub deadline: Instant,
}

fn has_replaced_objects(common_dir: &Path) -> bool {
    common_dir.join("info/grafts").exists()
        || fs::read_dir(common_dir.join("refs/replace"))
            .is_ok_and(|mut items| items.next().is_some())
        || read_bytes(&common_dir.join("packed-refs"))
            .is_some_and(|content| Finder::new(b" refs/replace/").find(&content).is_some())
}

fn detects_renames(config: &GitConfig) -> Option<bool> {
    let setting = config
        .values("status", None, "renames")
        .next_back()
        .or_else(|| config.values("diff", None, "renames").next())
        .flatten();
    match setting {
        None => Some(true),
        Some(value) => parse_boolean(value),
    }
}

fn untracked_scope(config: &GitConfig, untracked: Untracked) -> Option<(bool, usize)> {
    let setting = config
        .values("status", None, "showuntrackedfiles")
        .next_back()
        .map_or("normal", |value| value.unwrap_or("true"));
    let mode = match setting {
        "all" | "normal" | "no" => setting,
        value if parse_boolean(value)? => "normal",
        _ => "no",
    };
    Some(match untracked {
        Untracked::Hidden => (false, 0),
        Untracked::Counted if !["no", "false", "off", "0"].contains(&setting) => (true, usize::MAX),
        _ if mode == "no" => (false, 0),
        _ => (mode == "all", 1),
    })
}

fn user_setting_file(
    ctx: &Context,
    config: &GitConfig,
    (workdir, home): (&Path, Option<&Path>),
    (key, default_name): (&str, &str),
) -> Option<Option<PathBuf>> {
    match config.values("core", None, key).next_back() {
        Some(value) => Some(Some(workdir.join(expand_path(value?, home)?))),
        None => Some(user_file(ctx, home, default_name)),
    }
}

fn is_faster_with_git(repo: &Repo, index: &Index<'_>) -> bool {
    repo.fsmonitor && index.has_untracked_cache && index.entries.len() > MAX_MONITORED_ENTRIES
}

fn conflicts(index: &Index<'_>) -> usize {
    let mut names: Vec<&[u8]> = index
        .entries
        .iter()
        .filter(|entry| entry.stage > 0)
        .map(|entry| &*entry.name)
        .collect();
    names.dedup();
    names.len()
}

pub fn read(ctx: &Context, repo: &Repo, request: &Request) -> Option<Status> {
    let workdir = repo.workdir.as_deref()?;
    let link = workdir.join(".git");
    if !repo.trusted
        || VARIABLES.iter().any(|name| ctx.env_os(name).is_some())
        || (repo.git_dir != link && find_git_dir(&link)? != repo.git_dir)
        || has_replaced_objects(&repo.common_dir)
    {
        return None;
    }
    let home = ctx
        .env_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from);
    let folders = (workdir, home.as_deref());
    let config = git_config::effective(ctx, repo, home.as_deref())?;
    if config.boolean_or("core", "sparsecheckout", false)?
        || !config.boolean_or("core", "symlinks", true)?
        || config.values("attr", None, "tree").next().is_some()
    {
        return None;
    }
    let ignore_case = config.boolean_or("core", "ignorecase", false)?;
    let has_composed_names =
        cfg!(target_os = "macos") && config.boolean_or("core", "precomposeunicode", false)?;
    let has_renames = request.has_renames && detects_renames(&config)?;
    let (lists_files, limit) = untracked_scope(&config, request.untracked)?;

    let index_file = repo.git_dir.join("index");
    let (content, index_time) = match index_file.metadata() {
        Ok(metadata) => (
            Some(read_bytes(&index_file)?),
            (metadata.mtime() as u32, metadata.mtime_nsec() as u32),
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => (None, (0, 0)),
        Err(_) => return None,
    };
    let index = match &content {
        Some(content) => git_index::parse(content)?,
        None => Index::default(),
    };
    if is_faster_with_git(repo, &index) {
        return None;
    }
    let checks = Checks {
        index_time,
        has_change_time: config.boolean_or("core", "trustctime", true)?,
        has_owner: match config
            .values("core", None, "checkstat")
            .next_back()
            .map_or("default", Option::unwrap_or_default)
        {
            value if value.eq_ignore_ascii_case("default") => true,
            value if value.eq_ignore_ascii_case("minimal") => false,
            _ => return None,
        },
        has_mode: config.boolean_or("core", "filemode", true)?,
        deadline: request.deadline,
    };
    let store = Store::open(repo.common_dir.join("objects"))?.with_deadline(request.deadline);
    let head = Head::read(repo)?;

    let compare_commits = || {
        let staged = git_staged::compare(&store, head.id.as_ref(), &index, has_renames)?;
        let ahead_behind = if request.has_branch {
            git_history::ahead_behind(repo, &config, &store, &head)?
        } else {
            None
        };
        Some((staged, ahead_behind))
    };
    let count_untracked = || {
        if limit == 0 {
            return Some(0);
        }
        let global = user_setting_file(ctx, &config, folders, ("excludesfile", "ignore"))?;
        let rules = |path: Option<PathBuf>, parent| {
            let content = path.and_then(|path| read_bytes(&path)).unwrap_or_default();
            Rules::new(content, 0, ignore_case, parent)
        };
        let global = Arc::new(rules(global, None));
        let local = rules(Some(repo.common_dir.join("info/exclude")), Some(global));
        Scan {
            workdir,
            git_dir: &repo.git_dir,
            entries: &index.entries,
            ignore_case,
            has_composed_names,
            lists_files,
            deadline: request.deadline,
            folded_names: OnceLock::new(),
        }
        .count(local, limit)
    };
    let attributes = || {
        if !git_config::system_attribute_files(ctx)?
            .iter()
            .all(|path| keeps_content(path))
        {
            return None;
        }
        Attributes::new(
            workdir,
            (&config, &index, &store),
            &repo.common_dir.join("info/attributes"),
            user_setting_file(ctx, &config, folders, ("attributesfile", "attributes"))?.as_deref(),
            ignore_case,
        )
    };
    let (commits, untracked, tracked) = thread::scope(|scope| {
        let commits = scope.spawn(compare_commits);
        let untracked = scope.spawn(count_untracked);
        let tracked = git_tracked::compare(workdir, &index, checks, attributes, &store);
        (commits.join(), untracked.join(), tracked)
    });
    let (staged, ahead_behind) = commits.ok()??;
    let tracked = tracked?;
    Some(Status {
        ahead_behind,
        conflicted: conflicts(&index),
        renamed: staged.renamed,
        untracked: untracked.ok()??,
        worktree_added: tracked.added,
        worktree_deleted: tracked.deleted,
        worktree_modified: tracked.modified,
        worktree_typechanged: tracked.type_changed,
        index_added: staged.added,
        index_deleted: staged.deleted,
        index_modified: staged.modified,
        index_typechanged: staged.type_changed,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::{MAX_MONITORED_ENTRIES, Request, Status, Untracked, VARIABLES, read};
    use crate::context::{Context, Env, Setup};
    use crate::files::MAX_FILE_SIZE;
    use crate::testing::{TempDir, git, setup};

    fn repo() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        for name in ["a", "b", "c"] {
            fs::write(dir.path().join(name), name)?;
        }
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "x"]);
        Ok(dir)
    }

    fn found_with(path: &Path, change: impl FnOnce(&mut Setup, &mut Request)) -> Option<Status> {
        let mut setup = Setup {
            current_dir: path.to_path_buf(),
            env: Env::Fixed(vec![("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned())]),
            ..setup()
        };
        let mut request = Request {
            has_branch: true,
            has_renames: true,
            untracked: Untracked::Counted,
            deadline: Instant::now() + Duration::from_secs(60),
        };
        change(&mut setup, &mut request);
        let ctx = Context::with(setup);
        read(&ctx, ctx.repo()?, &request)
    }

    fn found(path: &Path) -> Option<Status> {
        found_with(path, |_, _| {})
    }

    fn found_in(path: &Path, variable: &str, value: &str) -> Option<Status> {
        found_with(path, |setup, _| {
            if let Env::Fixed(variables) = &mut setup.env {
                variables.push((variable.to_owned(), value.to_owned()));
            }
        })
    }

    #[test]
    fn every_change_is_counted() -> io::Result<()> {
        let dir = repo()?;
        assert_eq!(found(dir.path()), Some(Status::default()));
        fs::write(dir.path().join("a"), "changed")?;
        git(dir.path(), &["mv", "b", "d"]);
        fs::remove_file(dir.path().join("c"))?;
        fs::write(dir.path().join("e"), "")?;
        fs::write(dir.path().join("f"), "")?;
        let status = Status {
            renamed: 1,
            untracked: 2,
            worktree_deleted: 1,
            worktree_modified: 1,
            ..Status::default()
        };
        assert_eq!(found(dir.path()), Some(status));
        for (untracked, count) in [(Untracked::Hidden, 0), (Untracked::Detected, 1)] {
            assert_eq!(
                found_with(dir.path(), |_, request| {
                    request.has_renames = false;
                    request.untracked = untracked;
                }),
                Some(Status {
                    untracked: count,
                    worktree_deleted: 1,
                    worktree_modified: 1,
                    index_added: 1,
                    index_deleted: 1,
                    ..Status::default()
                })
            );
        }
        Ok(())
    }

    #[test]
    fn upstream_is_compared_on_request() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["branch", "base"]);
        git(dir.path(), &["branch", "-u", "base"]);
        let status = found(dir.path()).unwrap_or_default();
        assert_eq!(status.ahead_behind, Some((0, 0)));
        let status = found_with(dir.path(), |_, request| request.has_branch = false);
        assert_eq!(status.unwrap_or_default().ahead_behind, None);
        Ok(())
    }

    #[test]
    fn environment_can_require_git() -> io::Result<()> {
        let dir = repo()?;
        assert!(found_in(dir.path(), "GIT_PAGER", "x").is_some());
        for variable in VARIABLES {
            let value = dir.path().join(".git").display().to_string();
            assert_eq!(found_in(dir.path(), variable, &value), None, "{variable}");
        }
        Ok(())
    }

    #[test]
    fn configuration_can_require_git() -> io::Result<()> {
        for (key, value, is_read) in [
            ("core.sparseCheckout", "false", true),
            ("core.sparseCheckout", "true", false),
            ("core.symlinks", "true", true),
            ("core.symlinks", "false", false),
            ("attr.tree", "HEAD", false),
            ("status.renames", "copies", false),
            ("diff.renames", "copy", false),
            ("status.showUntrackedFiles", "x", false),
            ("core.checkStat", "Default", true),
            ("core.checkStat", "Minimal", true),
            ("core.checkStat", "x", false),
            ("core.ignoreCase", "x", false),
            ("core.fileMode", "x", false),
            ("core.trustctime", "x", false),
            ("core.excludesFile", "~other/x", false),
            ("core.excludesFile", "x", true),
        ] {
            let dir = repo()?;
            git(dir.path(), &["config", key, value]);
            assert_eq!(found(dir.path()).is_some(), is_read, "{key} {value}");
        }
        Ok(())
    }

    #[test]
    fn replaced_objects_require_git() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["commit", "--allow-empty", "-m", "y"]);
        git(dir.path(), &["replace", "HEAD", "HEAD~1"]);
        assert_eq!(found(dir.path()), None);
        git(dir.path(), &["pack-refs", "--all"]);
        assert_eq!(found(dir.path()), None);
        git(dir.path(), &["replace", "-d", "HEAD"]);
        assert!(found(dir.path()).is_some());
        fs::write(dir.path().join(".git/info/grafts"), "")?;
        assert_eq!(found(dir.path()), None);
        Ok(())
    }

    #[test]
    fn index_can_require_git() -> io::Result<()> {
        let dir = repo()?;
        let index = dir.path().join(".git/index");
        fs::write(&index, "")?;
        assert_eq!(found(dir.path()), None);
        File::create(&index)?.set_len(MAX_FILE_SIZE + 1)?;
        assert_eq!(found(dir.path()), None);
        fs::remove_file(&index)?;
        assert_eq!(
            found(dir.path()),
            Some(Status {
                untracked: 3,
                index_deleted: 3,
                ..Status::default()
            })
        );
        fs::rename(dir.path().join(".git"), dir.path().join("moved"))?;
        assert_eq!(found(dir.path()), None);
        Ok(())
    }

    #[test]
    fn large_monitored_repository_requires_git() -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        for (fsmonitor, count, extension, is_read) in [
            ("true", MAX_MONITORED_ENTRIES + 1, b"UNTR", false),
            ("true", MAX_MONITORED_ENTRIES + 1, b"ABCD", true),
            ("true", MAX_MONITORED_ENTRIES, b"UNTR", true),
            ("false", MAX_MONITORED_ENTRIES + 1, b"UNTR", true),
        ] {
            git(dir.path(), &["config", "core.fsmonitor", fsmonitor]);
            let entries: Vec<u8> = (0..count)
                .flat_map(|number| {
                    [
                        &[0; 24],
                        &0o100_644_u32.to_be_bytes()[..],
                        &[0; 32],
                        &8_u16.to_be_bytes(),
                        format!("{number:08}").as_bytes(),
                        &[0; 2],
                    ]
                    .concat()
                })
                .collect();
            fs::write(
                dir.path().join(".git/index"),
                [
                    b"DIRC",
                    &2_u32.to_be_bytes()[..],
                    &(count as u32).to_be_bytes(),
                    &entries,
                    extension,
                    &[0; 4],
                    &[0; 20],
                ]
                .concat(),
            )?;
            assert_eq!(
                found(dir.path()).is_some(),
                is_read,
                "{fsmonitor} {count} {extension:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn repository_must_be_the_one_of_the_folder() -> io::Result<()> {
        let dir = repo()?;
        let other = TempDir::new()?;
        assert_eq!(
            found_with(dir.path(), |setup, _| setup.git_trusted = Some(false)),
            None
        );
        fs::rename(dir.path().join(".git"), other.path().join("git"))?;
        fs::write(
            dir.path().join(".git"),
            format!("gitdir: {}\n", other.path().join("git").display()),
        )?;
        assert_eq!(found(dir.path()), Some(Status::default()));
        let worktree = other.path().display().to_string();
        git(dir.path(), &["config", "core.worktree", &worktree]);
        assert_eq!(found(dir.path()), None);
        Ok(())
    }

    #[test]
    fn time_is_limited() -> io::Result<()> {
        let dir = repo()?;
        assert_eq!(
            found_with(dir.path(), |_, request| {
                request.deadline = Instant::now() - Duration::from_secs(1);
            }),
            None
        );
        Ok(())
    }
}
