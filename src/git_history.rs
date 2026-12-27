use std::collections::hash_map::Entry;
use std::collections::{BinaryHeap, HashMap, HashSet};

use haymdall::memchr;
use haymdall::memmem::Finder;

use crate::files::read_bytes;
use crate::git::{Repo, first_line};
use crate::git_config::GitConfig;
use crate::git_objects::{Id, Store, parse_id};

const MAX_COMMITS: usize = 2000;
const EXTRA_COMMITS: usize = 5;
const OURS: u8 = 1;
const THEIRS: u8 = 2;
const BOTH: u8 = OURS | THEIRS;

#[derive(Debug, PartialEq, Eq)]
pub struct Head {
    pub branch: Option<String>,
    pub id: Option<Id>,
}

struct Visit {
    parents: Vec<Id>,
    date: i64,
    side: u8,
    is_queued: bool,
}

struct Walk<'a> {
    store: &'a Store,
    roots: &'a HashSet<Id>,
    visits: HashMap<Id, Visit>,
    queue: BinaryHeap<(i64, Id)>,
    undecided: usize,
}

impl Head {
    pub fn read(repo: &Repo) -> Option<Self> {
        let path = repo.git_dir.join("HEAD");
        if path.is_symlink() {
            return None;
        }
        let head = first_line(&path)?;
        let Some(reference) = head.strip_prefix("ref:").map(str::trim_start) else {
            return Some(Self {
                branch: None,
                id: Some(parse_id(head.as_bytes())?),
            });
        };
        Some(Self {
            branch: Some(reference.strip_prefix("refs/heads/")?.to_owned()),
            id: match repo.reference(reference) {
                Some(value) => Some(parse_id(value.as_bytes())?),
                None => None,
            },
        })
    }
}

impl Walk<'_> {
    fn mark(&mut self, id: Id, side: u8) -> Option<()> {
        let visit = match self.visits.entry(id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let commit = self.store.commit(&id)?;
                entry.insert(Visit {
                    parents: if self.roots.contains(&id) {
                        Vec::new()
                    } else {
                        commit.parents
                    },
                    date: commit.date,
                    side: 0,
                    is_queued: false,
                })
            }
        };
        if visit.side | side == visit.side {
            return Some(());
        }
        let was_undecided = visit.is_queued && visit.side != BOTH;
        visit.side |= side;
        self.undecided += usize::from(visit.side != BOTH);
        self.undecided -= usize::from(was_undecided);
        if !visit.is_queued {
            visit.is_queued = true;
            self.queue.push((visit.date, id));
        }
        Some(())
    }
}

fn count(
    store: &Store,
    roots: &HashSet<Id>,
    ours: Id,
    theirs: Id,
    limit: usize,
) -> Option<(usize, usize)> {
    let mut walk = Walk {
        store,
        roots,
        visits: HashMap::new(),
        queue: BinaryHeap::new(),
        undecided: 0,
    };
    walk.mark(ours, OURS)?;
    walk.mark(theirs, THEIRS)?;
    let mut oldest = i64::MAX;
    let mut extra = EXTRA_COMMITS;
    while let Some((date, id)) = walk.queue.pop() {
        let visit = walk.visits.get_mut(&id)?;
        visit.is_queued = false;
        let side = visit.side;
        if side != BOTH {
            walk.undecided -= 1;
            oldest = oldest.min(date);
        }
        for parent in visit.parents.clone() {
            walk.mark(parent, side)?;
        }
        if walk.visits.len() > limit {
            return None;
        }
        if walk.undecided > 0 || walk.queue.peek().is_some_and(|(date, _)| *date >= oldest) {
            extra = EXTRA_COMMITS;
        } else if extra == 0 {
            break;
        } else {
            extra -= 1;
        }
    }
    let total = |side| {
        walk.visits
            .values()
            .filter(|visit| visit.side == side)
            .count()
    };
    Some((total(OURS), total(THEIRS)))
}

fn map_reference(refspecs: &[&str], source: &str) -> Option<Option<String>> {
    if refspecs
        .iter()
        .any(|refspec| refspec.starts_with(['^', '@']))
    {
        return None;
    }
    for refspec in refspecs {
        let Some((from, to)) = refspec
            .strip_prefix('+')
            .unwrap_or(refspec)
            .rsplit_once(':')
        else {
            continue;
        };
        match (from.split_once('*'), to.split_once('*')) {
            (None, None) => {
                if from == source {
                    return Some(Some(to.to_owned()));
                }
            }
            (Some((from_start, from_end)), Some((to_start, to_end))) => {
                if let Some(middle) = source
                    .strip_prefix(from_start)
                    .and_then(|rest| rest.strip_suffix(from_end))
                {
                    return Some(Some(format!("{to_start}{middle}{to_end}")));
                }
            }
            _ => return None,
        }
    }
    Some(None)
}

fn upstream(repo: &Repo, config: &GitConfig, branch: &str) -> Option<Option<String>> {
    let merges: Vec<&str> = config
        .values("branch", Some(branch), "merge")
        .collect::<Option<_>>()?;
    let (Some(remote), Some(source)) = (
        config.values("branch", Some(branch), "remote").next_back(),
        merges.first(),
    ) else {
        return Some(None);
    };
    let remote = remote?;
    let is_local = remote == ".";
    let has_legacy_file = ["remotes", "branches"]
        .iter()
        .any(|folder| repo.common_dir.join(folder).join(remote).exists());
    if merges.contains(&"") || (has_legacy_file && !is_local) {
        return None;
    }
    let refspecs: Vec<&str> = config
        .values("remote", Some(remote), "fetch")
        .collect::<Option<_>>()?;
    let mapped = map_reference(&refspecs, source)?;
    if mapped.is_none() && is_local {
        return (source.starts_with("refs/") && repo.reference(source).is_some())
            .then(|| Some((*source).to_owned()));
    }
    Some(mapped)
}

fn last_checkout(log: &[u8]) -> Option<&[u8]> {
    log.rsplit(|&byte| byte == b'\n').find_map(|line| {
        let names = line[memchr(b'\t', line)? + 1..].strip_prefix(b"checkout: moving from ")?;
        Some(&names[Finder::new(b" to ").find(names)? + 4..])
    })
}

fn may_have_upstream_of_detached_head(repo: &Repo, config: &GitConfig) -> bool {
    let log = read_bytes(&repo.git_dir.join("logs/HEAD")).unwrap_or_default();
    let target = last_checkout(&log).unwrap_or_default();
    let names = ["", "tags/", "remotes/", "refs/tags/", "refs/remotes/"]
        .map(|prefix| target.strip_prefix(prefix.as_bytes()));
    config.subsections("branch").iter().any(|name| {
        config
            .values("branch", Some(name), "merge")
            .next()
            .is_some()
            && (name.starts_with("refs/")
                || name.bytes().all(|byte| byte.is_ascii_hexdigit())
                || names.contains(&Some(name.as_bytes())))
    })
}

pub fn ahead_behind(
    repo: &Repo,
    config: &GitConfig,
    store: &Store,
    head: &Head,
) -> Option<Option<(usize, usize)>> {
    let Some(branch) = &head.branch else {
        return (!may_have_upstream_of_detached_head(repo, config)).then_some(None);
    };
    let (Some(ours), Some(name)) = (head.id, upstream(repo, config, branch)?) else {
        return Some(None);
    };
    if name.contains("..") {
        return None;
    }
    let Some(theirs) = repo.reference(&name) else {
        return Some(None);
    };
    let theirs = parse_id(theirs.as_bytes())?;
    if ours == theirs {
        return Some(Some((0, 0)));
    }
    let roots = read_bytes(&repo.common_dir.join("shallow"))
        .unwrap_or_default()
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(parse_id)
        .collect::<Option<_>>()?;
    count(store, &roots, ours, theirs, MAX_COMMITS).map(Some)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;
    use std::io;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    use super::{Head, MAX_COMMITS, ahead_behind, count, last_checkout, map_reference};
    use crate::context::{Context, Setup};
    use crate::files::read_file;
    use crate::git_config::GitConfig;
    use crate::git_objects::{Store, parse_id};
    use crate::testing::{TempDir, git, setup};

    fn repo() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        commit(dir.path(), "first");
        Ok(dir)
    }

    fn commit(path: &Path, message: &str) {
        git(path, &["commit", "--allow-empty", "-m", message]);
    }

    fn id(path: &Path, name: &str) -> String {
        git(path, &["rev-parse", name]).stdout.trim().to_owned()
    }

    fn found(path: &Path) -> Option<Option<(usize, usize)>> {
        let ctx = Context::with(Setup {
            current_dir: path.to_path_buf(),
            ..setup()
        });
        let repo = ctx.repo()?;
        let config = GitConfig::parse(&read_file(&repo.common_dir.join("config"))?)?;
        let store = Store::open(repo.common_dir.join("objects"))?;
        ahead_behind(repo, &config, &store, &Head::read(repo)?)
    }

    fn expected(path: &Path) -> Option<(usize, usize)> {
        let output = git(path, &["status", "--porcelain=2", "--branch"]).stdout;
        let (ahead, behind) = output
            .lines()
            .find_map(|line| line.strip_prefix("# branch.ab +"))?
            .split_once(" -")?;
        ahead.parse().ok().zip(behind.parse().ok())
    }

    fn assert_matches_git(path: &Path, counts: Option<(usize, usize)>) {
        assert_eq!(expected(path), counts);
        assert_eq!(found(path), Some(counts));
    }

    #[test]
    fn local_upstream_is_compared() -> io::Result<()> {
        let dir = repo()?;
        assert_matches_git(dir.path(), None);
        git(dir.path(), &["checkout", "-b", "other", "--track", "main"]);
        assert_matches_git(dir.path(), Some((0, 0)));
        commit(dir.path(), "second");
        commit(dir.path(), "third");
        assert_matches_git(dir.path(), Some((2, 0)));
        git(dir.path(), &["checkout", "main"]);
        git(dir.path(), &["branch", "-u", "other"]);
        assert_matches_git(dir.path(), Some((0, 2)));
        commit(dir.path(), "fourth");
        assert_matches_git(dir.path(), Some((1, 2)));
        git(dir.path(), &["pack-refs", "--all"]);
        assert_matches_git(dir.path(), Some((1, 2)));
        git(dir.path(), &["config", "branch.main.merge", "other"]);
        assert_eq!(expected(dir.path()), Some((1, 2)));
        assert_eq!(found(dir.path()), None);
        git(
            dir.path(),
            &["config", "branch.main.merge", "refs/heads/missing"],
        );
        assert_eq!(expected(dir.path()), None);
        assert_eq!(found(dir.path()), None);
        Ok(())
    }

    #[test]
    fn remote_upstream_is_mapped() -> io::Result<()> {
        let dir = repo()?;
        let other = TempDir::new()?;
        let clone = other.path().join("clone");
        git(dir.path(), &["clone", ".", &clone.to_string_lossy()]);
        commit(dir.path(), "second");
        commit(&clone, "third");
        assert_matches_git(&clone, Some((1, 0)));
        git(&clone, &["fetch"]);
        assert_matches_git(&clone, Some((1, 1)));
        let set = |name: &str, value: &str| {
            git(&clone, &["config", "--replace-all", name, value]);
        };
        set(
            "remote.origin.fetch",
            "+refs/heads/x*:refs/remotes/origin/x*",
        );
        assert_matches_git(&clone, None);
        set(
            "remote.origin.fetch",
            "refs/heads/main:refs/remotes/origin/main",
        );
        assert_matches_git(&clone, Some((1, 1)));
        set(
            "remote.origin.fetch",
            "refs/heads/main:refs/remotes/missing",
        );
        assert_matches_git(&clone, None);
        set(
            "remote.origin.fetch",
            "refs/heads/main:refs/remotes/../../x",
        );
        assert_eq!(found(&clone), None);
        set(
            "remote.origin.fetch",
            "refs/heads/main:refs/remotes/origin/main",
        );
        git(&clone, &["config", "--unset", "branch.main.remote"]);
        assert_eq!(expected(&clone), None);
        assert_eq!(found(&clone), Some(None));
        set("branch.main.remote", "origin");
        git(
            &clone,
            &["config", "--add", "branch.main.merge", "refs/heads/x"],
        );
        assert_matches_git(&clone, Some((1, 1)));
        git(&clone, &["config", "--add", "branch.main.merge", ""]);
        assert_eq!(found(&clone), None);
        set("branch.main.merge", "refs/heads/main");
        fs::create_dir_all(clone.join(".git/remotes"))?;
        fs::write(clone.join(".git/remotes/origin"), "")?;
        assert_eq!(found(&clone), None);
        Ok(())
    }

    #[test]
    fn references_are_mapped() {
        let map = |refspecs: &[&str], source| map_reference(refspecs, source);
        let mapped = |name: &str| Some(Some(name.to_owned()));
        assert_eq!(map(&[], "a"), Some(None));
        assert_eq!(map(&["a", "a:b", "a:c"], "a"), mapped("b"));
        assert_eq!(map(&["+x:b", "+a*c:<*>"], "abc"), mapped("<b>"));
        assert_eq!(map(&["a*c:<*>"], "ac"), mapped("<>"));
        assert_eq!(map(&["ab*bc:<*>"], "abc"), Some(None));
        assert_eq!(map(&["a:"], "a"), mapped(""));
        assert_eq!(map(&["a*:b"], "a"), None);
        assert_eq!(map(&["a:b", "^c"], "a"), None);
        assert_eq!(map(&["@:b"], "HEAD"), None);
    }

    #[test]
    fn head_without_a_commit_has_no_counts() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["checkout", "--orphan", "other"]);
        git(dir.path(), &["config", "branch.other.remote", "."]);
        git(
            dir.path(),
            &["config", "branch.other.merge", "refs/heads/main"],
        );
        assert_matches_git(dir.path(), None);
        Ok(())
    }

    #[test]
    fn detached_head_rarely_has_an_upstream() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["tag", "v1"]);
        git(dir.path(), &["checkout", "-b", "other", "--track", "main"]);
        git(dir.path(), &["checkout", "v1"]);
        assert_matches_git(dir.path(), None);
        for name in ["v1", "abc", "refs/heads/x"] {
            let merge = format!("branch.{name}.merge");
            git(dir.path(), &["config", &merge, "refs/heads/main"]);
            assert_eq!(found(dir.path()), None, "{name}");
            git(dir.path(), &["config", "--unset", &merge]);
            assert_eq!(found(dir.path()), Some(None), "{name}");
        }
        git(
            dir.path(),
            &["config", "branch.v1.merge", "refs/heads/main"],
        );
        for (target, is_same) in [("tags/v1", true), ("refs/tags/v1", true), ("main~0", false)] {
            git(dir.path(), &["checkout", "other"]);
            git(dir.path(), &["checkout", target]);
            assert_eq!(found(dir.path()).is_none(), is_same, "{target}");
        }
        Ok(())
    }

    #[test]
    fn last_checkout_is_found() {
        let line = |message: &str| format!("a b <c> 1 +0000\t{message}\n");
        let log = [
            line("checkout: moving from a to b"),
            line("checkout: moving from b to c to d"),
            line("commit: checkout: moving from d to e"),
            "damaged\n".to_owned(),
        ]
        .concat();
        assert_eq!(last_checkout(log.as_bytes()), Some(&b"c to d"[..]));
        assert_eq!(last_checkout(line("commit: x").as_bytes()), None);
        assert_eq!(last_checkout(b""), None);
    }

    #[test]
    fn unusual_heads_are_refused() -> io::Result<()> {
        let dir = repo()?;
        let head = dir.path().join(".git/HEAD");
        let read = || {
            let ctx = Context::with(Setup {
                current_dir: dir.path().to_path_buf(),
                ..setup()
            });
            Head::read(ctx.repo()?)
        };
        let main = parse_id(id(dir.path(), "main").as_bytes());
        assert_eq!(
            read(),
            Some(Head {
                branch: Some("main".to_owned()),
                id: main
            })
        );
        fs::write(&head, id(dir.path(), "main"))?;
        assert_eq!(
            read(),
            Some(Head {
                branch: None,
                id: main
            })
        );
        fs::write(&head, "ref: refs/heads/missing\n")?;
        assert_eq!(
            read(),
            Some(Head {
                branch: Some("missing".to_owned()),
                id: None
            })
        );
        for content in ["ref: refs/tags/x\n", "damaged\n"] {
            fs::write(&head, content)?;
            assert_eq!(read(), None, "{content}");
        }
        fs::write(&head, "ref: refs/heads/main\n")?;
        fs::write(dir.path().join(".git/refs/heads/main"), "ref: refs/heads/x")?;
        assert_eq!(read(), None);
        fs::remove_file(&head)?;
        symlink("refs/heads/main", &head)?;
        assert_eq!(read(), None);
        Ok(())
    }

    #[test]
    fn shallow_history_ends_at_its_roots() -> io::Result<()> {
        let dir = repo()?;
        for message in ["second", "third", "fourth"] {
            commit(dir.path(), message);
        }
        let other = TempDir::new()?;
        let clone = other.path().join("clone");
        git(
            dir.path(),
            &[
                "clone",
                "--depth",
                "2",
                &format!("file://{}", dir.path().display()),
                &clone.to_string_lossy(),
            ],
        );
        git(&clone, &["checkout", "--orphan", "other"]);
        commit(&clone, "fifth");
        git(&clone, &["branch", "-u", "origin/main"]);
        assert_matches_git(&clone, Some((1, 2)));
        fs::write(clone.join(".git/shallow"), "damaged\n")?;
        assert_eq!(found(&clone), None);
        fs::remove_file(clone.join(".git/shallow"))?;
        assert_eq!(found(&clone), None);
        Ok(())
    }

    #[test]
    fn graphs_are_counted_like_git() -> io::Result<()> {
        let dir = repo()?;
        let tree = id(dir.path(), "HEAD^{tree}");
        let file = dir.path().join("commit");
        let store = Store::open(dir.path().join(".git/objects")).expect("a store");
        for skew in [0, 1, 400] {
            let mut ids: Vec<String> = Vec::new();
            for number in 0..36_usize {
                let parents: String = [1 + number * 7 % 3, 2 + number * 5 % 9]
                    .iter()
                    .take(1 + usize::from(number % 3 == 0))
                    .filter_map(|distance| ids.get(number.checked_sub(*distance)?))
                    .map(|parent| format!("parent {parent}\n"))
                    .collect();
                let date = 1_700_000_000 + number * 60 + number * 11 % 7 * skew;
                fs::write(
                    &file,
                    format!(
                        "tree {tree}\n{parents}author a <a> 1 +0000\ncommitter a <a> {date} +0000\n\nx\n"
                    ),
                )?;
                let id = git(dir.path(), &["hash-object", "-t", "commit", "-w", "commit"]).stdout;
                ids.push(id.trim().to_owned());
            }
            for (ours, theirs) in [(35, 34), (35, 20), (12, 35), (33, 31), (30, 29), (5, 5)] {
                let range = format!("{}...{}", ids[ours], ids[theirs]);
                let output =
                    git(dir.path(), &["rev-list", "--left-right", "--count", &range]).stdout;
                let ids =
                    [ours, theirs].map(|number| parse_id(ids[number].as_bytes()).expect("an id"));
                assert_eq!(
                    count(&store, &HashSet::new(), ids[0], ids[1], MAX_COMMITS)
                        .map(|(ahead, behind)| format!("{ahead}\t{behind}\n")),
                    Some(output),
                    "{skew} {ours} {theirs}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn long_histories_are_refused() -> io::Result<()> {
        let dir = repo()?;
        for message in ["second", "third", "fourth", "fifth"] {
            commit(dir.path(), message);
        }
        let store = Store::open(dir.path().join(".git/objects")).expect("a store");
        let ids = ["HEAD", "HEAD~4"]
            .map(|name| parse_id(id(dir.path(), name).as_bytes()).expect("an id"));
        let count = |limit| count(&store, &HashSet::new(), ids[0], ids[1], limit);
        assert_eq!(count(5), Some((4, 0)));
        assert_eq!(count(4), None);
        Ok(())
    }
}
