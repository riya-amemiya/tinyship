use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use haymdall::memmem::Finder;
use haymdall::memrchr;

use crate::context::Context;
use crate::exec::{Output, RawOutput};
use crate::files::{read_bytes, read_file};
use crate::git_config::GitConfig;
use crate::git_objects::parse_id;
use crate::sys;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub workdir: Option<PathBuf>,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    pub branch: Option<String>,
    pub detached_head: Option<String>,
    pub remote: Option<Remote>,
    pub remote_names: Vec<String>,
    pub state: Option<State>,
    pub reftable: bool,
    pub fsmonitor: bool,
    pub trusted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub branch: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    ApplyMailbox,
    ApplyMailboxRebase,
    Bisect,
    CherryPick,
    CherryPickSequence,
    Merge,
    Rebase,
    RebaseInteractive,
    Revert,
    RevertSequence,
}

struct Location {
    git_dir: PathBuf,
    common_dir: PathBuf,
    workdir: Option<PathBuf>,
}

pub fn shorten(name: &str) -> &str {
    ["refs/heads/", "refs/tags/", "refs/remotes/", "refs/"]
        .into_iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name)
}

pub fn first_line(path: &Path) -> Option<String> {
    Some(read_file(path)?.lines().next()?.trim_end().to_owned())
}

fn packed_reference(content: &[u8], name: &str) -> Option<String> {
    let end = Finder::new(format!(" {name}\n").as_bytes()).find(content)?;
    let start = memrchr(b'\n', &content[..end]).map_or(0, |newline| newline + 1);
    str::from_utf8(&content[start..end]).ok().map(str::to_owned)
}

fn normalize(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn locate(candidate: &Path) -> Option<Location> {
    let metadata = candidate.metadata().ok()?;
    let is_link = metadata.is_file();
    let git_dir = if is_link {
        normalize(
            &candidate
                .parent()?
                .join(first_line(candidate)?.strip_prefix("gitdir: ")?),
        )
    } else {
        candidate.to_path_buf()
    };
    let linked_common_dir = first_line(&git_dir.join("commondir"));
    let common_dir = linked_common_dir.as_ref().map_or_else(
        || git_dir.clone(),
        |common_dir| normalize(&git_dir.join(common_dir)),
    );
    if !git_dir.join("HEAD").exists()
        || !common_dir.join("objects").is_dir()
        || !common_dir.join("refs").is_dir()
    {
        return None;
    }
    let workdir = if is_link || candidate.file_name() == Some(OsStr::new(".git")) {
        candidate.parent().map(Path::to_path_buf)
    } else if linked_common_dir.is_some() {
        first_line(&git_dir.join("gitdir"))
            .and_then(|link| Some(normalize(git_dir.join(link).parent()?)))
    } else {
        None
    };
    Some(Location {
        git_dir,
        common_dir,
        workdir,
    })
}

pub fn find_git_dir(candidate: &Path) -> Option<PathBuf> {
    let git_dir = locate(candidate)?.git_dir;
    let head = first_line(&git_dir.join("HEAD"))?;
    let is_valid = match head.strip_prefix("ref:") {
        Some(name) => name.trim_start().starts_with("refs/"),
        None => parse_id(head.as_bytes()).is_some(),
    };
    is_valid.then_some(git_dir)
}

fn discover_location(ctx: &Context) -> Option<Location> {
    if let Some(git_dir) = ctx.env_os("GIT_DIR") {
        return locate(&normalize(&ctx.current_dir.join(git_dir)));
    }
    let device = |path: &Path| path.metadata().ok().map(|metadata| metadata.dev());
    let start_device = device(&ctx.current_dir);
    ctx.current_dir
        .ancestors()
        .take_while(|directory| device(directory) == start_device)
        .find_map(|directory| {
            if directory.file_name() == Some(OsStr::new(".git")) {
                return locate(directory);
            }
            locate(&directory.join(".git")).or_else(|| {
                directory
                    .join("HEAD")
                    .exists()
                    .then(|| locate(directory))
                    .flatten()
            })
        })
}

fn is_owned(path: &Path) -> bool {
    path.metadata().is_ok_and(|metadata| {
        let user = sys::effective_user_id();
        metadata.uid() == user
            || (user == 0
                && std::env::var("SUDO_UID").is_ok_and(|id| id == metadata.uid().to_string()))
    })
}

fn read_state(git_dir: &Path) -> Option<State> {
    let has = |path: &str| git_dir.join(path).exists();
    let or_sequence = |single, sequence| {
        if has("sequencer/todo") {
            sequence
        } else {
            single
        }
    };
    if has("rebase-apply/applying") {
        Some(State::ApplyMailbox)
    } else if has("rebase-apply/rebasing") {
        Some(State::Rebase)
    } else if has("rebase-apply") {
        Some(State::ApplyMailboxRebase)
    } else if has("rebase-merge/interactive") {
        Some(State::RebaseInteractive)
    } else if has("rebase-merge") {
        Some(State::Rebase)
    } else if has("CHERRY_PICK_HEAD") {
        Some(or_sequence(State::CherryPick, State::CherryPickSequence))
    } else if has("MERGE_HEAD") {
        Some(State::Merge)
    } else if has("BISECT_LOG") {
        Some(State::Bisect)
    } else if has("REVERT_HEAD") {
        Some(or_sequence(State::Revert, State::RevertSequence))
    } else {
        None
    }
}

impl Repo {
    pub fn discover(ctx: &Context) -> Option<Self> {
        let Location {
            git_dir,
            common_dir,
            workdir,
        } = discover_location(ctx)?;
        let mut config =
            GitConfig::parse(&read_file(&common_dir.join("config")).unwrap_or_default())?;
        if config.boolean("extensions", None, "worktreeconfig") == Some(true)
            && let Some(content) = read_file(&git_dir.join("config.worktree"))
        {
            config.extend(GitConfig::parse(&content)?);
        }
        let is_main = git_dir == common_dir;
        let workdir = if let Some(workdir) = ctx.env_os("GIT_WORK_TREE") {
            Some(normalize(&ctx.current_dir.join(workdir)))
        } else if let Some(workdir) = config.string("core", None, "worktree").filter(|_| is_main) {
            Some(normalize(&git_dir.join(workdir)))
        } else {
            workdir.filter(|_| !is_main || config.boolean("core", None, "bare") != Some(true))
        };
        let head = first_line(&git_dir.join("HEAD"))?;
        let reference = head.strip_prefix("ref:").map(str::trim_start);
        let branch = reference.map(|reference| shorten(reference).to_owned());
        Some(Self {
            detached_head: reference.is_none().then(|| head.clone()),
            remote: branch.as_deref().map(|branch| Remote {
                branch: config
                    .string("branch", Some(branch), "merge")
                    .map(|name| shorten(name).to_owned()),
                name: config
                    .string("branch", Some(branch), "remote")
                    .map(str::to_owned),
            }),
            remote_names: config.subsections("remote"),
            state: read_state(&git_dir),
            reftable: config.string("extensions", None, "refstorage") == Some("reftable"),
            fsmonitor: config.boolean("core", None, "fsmonitor") == Some(true),
            trusted: is_owned(&git_dir)
                && is_owned(&common_dir)
                && workdir.as_deref().is_none_or(is_owned),
            branch,
            workdir,
            git_dir,
            common_dir,
        })
    }

    pub fn reference(&self, name: &str) -> Option<String> {
        first_line(&self.git_dir.join(name))
            .or_else(|| first_line(&self.common_dir.join(name)))
            .or_else(|| packed_reference(&read_bytes(&self.common_dir.join("packed-refs"))?, name))
    }

    pub fn head_id(&self) -> Option<String> {
        let mut value = first_line(&self.git_dir.join("HEAD"))?;
        for _ in 0..5 {
            let Some(name) = value.strip_prefix("ref:").map(str::trim_start) else {
                return Some(value);
            };
            value = self.reference(name)?;
        }
        None
    }

    pub fn exec(&self, ctx: &Context, arguments: &[&str]) -> Option<Output> {
        self.trusted
            .then(|| self.exec_with_reduced_trust(ctx, arguments))?
    }

    pub fn exec_with_reduced_trust(&self, ctx: &Context, arguments: &[&str]) -> Option<Output> {
        let mut command = vec![OsStr::new("--git-dir"), self.git_dir.as_os_str()];
        if let Some(workdir) = &self.workdir {
            command.extend([OsStr::new("--work-tree"), workdir.as_os_str()]);
        }
        command.extend(arguments.iter().map(OsStr::new));
        self.run(ctx, &command)?.into_output()
    }

    pub fn run(&self, ctx: &Context, arguments: &[&OsStr]) -> Option<RawOutput> {
        let mut command = vec![
            OsStr::new("-c"),
            OsStr::new(if self.fsmonitor {
                "core.fsmonitor=true"
            } else {
                "core.fsmonitor="
            }),
            OsStr::new("-c"),
            OsStr::new("safe.bareRepository=explicit"),
        ];
        command.extend(arguments);
        ctx.exec_raw(
            &ctx.which("git")?,
            &command,
            &[
                ("GIT_OPTIONAL_LOCKS", "0"),
                ("GIT_NO_LAZY_FETCH", "1"),
                ("GIT_ALLOW_PROTOCOL", ""),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::Path;

    use super::{Remote, Repo, State, find_git_dir, packed_reference, shorten};
    use crate::context::{Context, Setup};
    use crate::testing::{TempDir, git, setup};

    fn context(path: &Path) -> Context {
        Context::with(Setup {
            current_dir: path.to_path_buf(),
            ..setup()
        })
    }

    fn discover(path: &Path) -> Option<Repo> {
        Repo::discover(&context(path))
    }

    fn repo_with_commit() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        git(dir.path(), &["commit", "--allow-empty", "-m", "x"]);
        Ok(dir)
    }

    #[test]
    fn plain_folder_has_no_repository() -> io::Result<()> {
        assert_eq!(discover(TempDir::new()?.path()), None);
        Ok(())
    }

    #[test]
    fn repository_is_found_from_a_nested_folder() -> io::Result<()> {
        let dir = repo_with_commit()?;
        fs::create_dir_all(dir.path().join("a/b"))?;
        let repo = discover(&dir.path().join("a/b"));
        assert_eq!(
            repo.as_ref().and_then(|repo| repo.workdir.as_deref()),
            Some(dir.path())
        );
        assert_eq!(repo.and_then(|repo| repo.branch).as_deref(), Some("main"));
        Ok(())
    }

    #[test]
    fn bare_repository_has_no_workdir() -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init", "--bare"]);
        assert_eq!(discover(dir.path()).map(|repo| repo.workdir), Some(None));
        Ok(())
    }

    #[test]
    fn linked_worktree_shares_the_common_directory() -> io::Result<()> {
        let dir = repo_with_commit()?;
        let other = TempDir::new()?;
        let worktree = other.path().join("tree");
        git(
            dir.path(),
            &[
                "worktree",
                "add",
                "-b",
                "other",
                &worktree.to_string_lossy(),
            ],
        );
        let repo = discover(&worktree);
        assert_eq!(
            repo.as_ref()
                .map(|repo| (repo.workdir.as_deref(), repo.common_dir.as_path())),
            Some((Some(worktree.as_path()), dir.path().join(".git").as_path()))
        );
        assert_eq!(repo.and_then(|repo| repo.branch).as_deref(), Some("other"));
        Ok(())
    }

    #[test]
    fn folder_of_a_valid_repository_is_found() -> io::Result<()> {
        let dir = repo_with_commit()?;
        let git_dir = dir.path().join(".git");
        let link = dir.path().join("link");
        fs::write(&link, "gitdir: .git\n")?;
        assert_eq!(find_git_dir(&git_dir), Some(git_dir.clone()));
        assert_eq!(find_git_dir(&link), Some(git_dir.clone()));
        assert_eq!(find_git_dir(dir.path()), None);
        let id = git(dir.path(), &["rev-parse", "HEAD"]).stdout;
        for (head, is_valid) in [
            (id.as_str(), true),
            ("ref: refs/heads/.invalid", true),
            ("ref: heads/main", false),
            ("damaged", false),
            ("", false),
        ] {
            fs::write(git_dir.join("HEAD"), head)?;
            assert_eq!(find_git_dir(&git_dir).is_some(), is_valid, "{head}");
        }
        Ok(())
    }

    #[test]
    fn detached_head_has_no_branch() -> io::Result<()> {
        let dir = repo_with_commit()?;
        git(dir.path(), &["checkout", "--detach"]);
        let id = git(dir.path(), &["rev-parse", "HEAD"])
            .stdout
            .trim()
            .to_owned();
        let repo = discover(dir.path());
        assert_eq!(
            repo.map(|repo| (repo.branch, repo.detached_head)),
            Some((None, Some(id)))
        );
        Ok(())
    }

    #[test]
    fn head_id_is_read_from_loose_and_packed_references() -> io::Result<()> {
        let dir = repo_with_commit()?;
        let id = git(dir.path(), &["rev-parse", "HEAD"])
            .stdout
            .trim()
            .to_owned();
        let head_id = || discover(dir.path())?.head_id();
        assert_eq!(head_id().as_ref(), Some(&id));
        git(dir.path(), &["pack-refs", "--all"]);
        assert_eq!(head_id().as_ref(), Some(&id));
        Ok(())
    }

    #[test]
    fn packed_references_are_found_by_their_whole_name() {
        let content = b"# pack-refs with: peeled fully-peeled sorted \n1 refs/heads/a\n2 refs/heads/a/b\n3 refs/tags/a\n^4\n5 refs/tags/b\n";
        let id = |name| packed_reference(content, name);
        assert_eq!(id("refs/heads/a").as_deref(), Some("1"));
        assert_eq!(id("refs/heads/a/b").as_deref(), Some("2"));
        assert_eq!(id("refs/tags/b").as_deref(), Some("5"));
        assert_eq!(id("refs/tags/a/b"), None);
        assert_eq!(id("heads/a"), None);
        assert_eq!(packed_reference(b"1 a\n", "a").as_deref(), Some("1"));
        assert_eq!(packed_reference(b"\xff a\n", "a"), None);
    }

    #[test]
    fn unborn_head_has_no_id() -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        assert_eq!(discover(dir.path()).and_then(|repo| repo.head_id()), None);
        Ok(())
    }

    #[test]
    fn upstream_is_read_from_the_configuration() -> io::Result<()> {
        let dir = repo_with_commit()?;
        git(dir.path(), &["config", "branch.main.remote", "origin"]);
        git(
            dir.path(),
            &["config", "branch.main.merge", "refs/heads/trunk"],
        );
        assert_eq!(
            discover(dir.path()).and_then(|repo| repo.remote),
            Some(Remote {
                branch: Some("trunk".to_owned()),
                name: Some("origin".to_owned())
            })
        );
        Ok(())
    }

    #[test]
    fn states_are_detected() -> io::Result<()> {
        for (file, state) in [
            ("rebase-apply/applying", State::ApplyMailbox),
            ("rebase-apply/rebasing", State::Rebase),
            ("rebase-apply/x", State::ApplyMailboxRebase),
            ("rebase-merge/interactive", State::RebaseInteractive),
            ("rebase-merge/x", State::Rebase),
            ("CHERRY_PICK_HEAD", State::CherryPick),
            ("MERGE_HEAD", State::Merge),
            ("BISECT_LOG", State::Bisect),
            ("REVERT_HEAD", State::Revert),
        ] {
            let dir = TempDir::new()?;
            git(dir.path(), &["init"]);
            let path = dir.path().join(".git").join(file);
            fs::create_dir_all(path.parent().unwrap_or(dir.path()))?;
            fs::write(path, "")?;
            assert_eq!(
                discover(dir.path()).and_then(|repo| repo.state),
                Some(state),
                "{file}"
            );
        }
        Ok(())
    }

    #[test]
    fn untrusted_repository_runs_only_safe_commands() -> io::Result<()> {
        let dir = repo_with_commit()?;
        let ctx = context(dir.path());
        let repo = discover(dir.path()).map(|repo| Repo {
            trusted: false,
            ..repo
        });
        let arguments = ["symbolic-ref", "HEAD"];
        assert_eq!(
            repo.as_ref().and_then(|repo| repo.exec(&ctx, &arguments)),
            None
        );
        assert_eq!(
            repo.and_then(|repo| repo.exec_with_reduced_trust(&ctx, &arguments))
                .map(|output| output.stdout)
                .as_deref(),
            Some("refs/heads/main\n")
        );
        Ok(())
    }

    #[test]
    fn only_the_monitor_of_git_is_kept() -> io::Result<()> {
        let dir = repo_with_commit()?;
        let monitor = || {
            discover(dir.path())?
                .exec_with_reduced_trust(&context(dir.path()), &["config", "core.fsmonitor"])
                .map(|output| output.stdout)
        };
        for (value, expected) in [("touch ran", "\n"), ("false", "\n"), ("yes", "true\n")] {
            git(dir.path(), &["config", "core.fsmonitor", value]);
            assert_eq!(monitor().as_deref(), Some(expected), "{value}");
        }
        Ok(())
    }

    #[test]
    fn reference_names_are_shortened() {
        assert_eq!(shorten("refs/heads/a/b"), "a/b");
        assert_eq!(shorten("refs/remotes/origin/a"), "origin/a");
        assert_eq!(shorten("refs/x"), "x");
        assert_eq!(shorten("HEAD"), "HEAD");
    }
}
