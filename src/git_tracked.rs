use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::thread;
use std::time::Instant;

use haymdall::{memchr, memrchr};

use crate::files::{MAX_FILE_SIZE, MAX_PATH_LENGTH, read_bytes};
use crate::git_attributes::{Attributes, Conversion};
use crate::git_index::{Entry, Index, Stat};
use crate::git_objects::{EMPTY_BLOB, Store};
use crate::sha1;

const MAX_THREADS: usize = 4;
const ENTRIES_PER_THREAD: usize = 100;
const FILES_PER_THREAD: usize = 16;
const CLOCK_STEP: u64 = 20_000_000;
const LINK: u32 = 0o120_000;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tracked {
    pub added: usize,
    pub deleted: usize,
    pub modified: usize,
    pub type_changed: usize,
}

#[derive(Clone, Copy)]
pub struct Checks {
    pub index_time: (u32, u32),
    pub has_change_time: bool,
    pub has_owner: bool,
    pub has_mode: bool,
    pub deadline: Instant,
}

enum Change {
    None,
    Content,
    Kind,
    Unclear,
}

pub fn in_parallel<'a, T: Sync, R: Send>(
    items: &'a [T],
    min_size: usize,
    work: impl Fn(&'a [T]) -> Option<R> + Sync,
) -> Option<Vec<R>> {
    let mut chunks = items.chunks(items.len().div_ceil(MAX_THREADS).max(min_size));
    let first = chunks.next().unwrap_or_default();
    let work = &work;
    thread::scope(|scope| {
        let handles: Vec<_> = chunks
            .map(|chunk| scope.spawn(move || work(chunk)))
            .collect();
        std::iter::once(work(first))
            .chain(handles.into_iter().map(|handle| handle.join().ok()?))
            .collect()
    })
}

fn is_safe(name: &[u8]) -> bool {
    memchr(0, name).is_none()
        && name
            .split(|&byte| byte == b'/')
            .all(|part| !matches!(part, b"" | b"." | b"..") && !part.eq_ignore_ascii_case(b".git"))
}

fn nanoseconds((seconds, nanoseconds): (u32, u32)) -> u64 {
    u64::from(seconds) * 1_000_000_000 + u64::from(nanoseconds)
}

fn is_unchanged(
    path: &Path,
    entry: &Entry,
    conversion: Option<Conversion>,
    store: &Store,
) -> Option<bool> {
    let content = match conversion {
        Some(conversion) => match read_bytes(path) {
            Some(content) => conversion.apply(content, || store.blob(entry.id))?,
            None => return Some(false),
        },
        None => fs::read_link(path)
            .map_or_else(|_| Vec::new(), |target| target.into_os_string().into_vec()),
    };
    let header = format!("blob {}\0", content.len());
    Some(sha1::digest(&[header.as_bytes(), &content]) == *entry.id)
}

impl Checks {
    fn has_same_stat(&self, stat: &Stat, metadata: &Metadata) -> bool {
        let changed = (metadata.ctime() as u32, metadata.ctime_nsec() as u32);
        let modified = (metadata.mtime() as u32, metadata.mtime_nsec() as u32);
        let is_older =
            if self.has_change_time && (stat.changed, stat.modified) == (changed, modified) {
                nanoseconds(stat.modified) + CLOCK_STEP < nanoseconds(self.index_time)
            } else {
                stat.modified.0 < self.index_time.0
            };
        (is_older || self.index_time.0 == 0)
            && stat.modified.0 == modified.0
            && (!self.has_change_time || stat.changed.0 == changed.0)
            && (!self.has_owner
                || (stat.user == metadata.uid()
                    && stat.group == metadata.gid()
                    && stat.inode == metadata.ino() as u32))
    }

    fn compare(&self, entry: &Entry, metadata: &Metadata) -> Change {
        let is_link = entry.mode == LINK;
        if is_link != metadata.is_symlink() {
            return Change::Kind;
        }
        let has_other_mode = self.has_mode && (entry.mode ^ metadata.mode()) & 0o100 != 0;
        if !is_link && (has_other_mode || !metadata.is_file()) {
            return Change::Content;
        }
        let size = match metadata.len() as u32 {
            0 if metadata.len() > 0 => 1 << 31,
            size => size,
        };
        if size != entry.stat.size && entry.stat.size != 0 {
            return Change::Content;
        }
        if size == entry.stat.size
            && (size > 0 || *entry.id == EMPTY_BLOB)
            && self.has_same_stat(&entry.stat, metadata)
        {
            Change::None
        } else {
            Change::Unclear
        }
    }

    fn compare_entries<'a>(
        &self,
        workdir: &Path,
        entries: &'a [Entry<'a>],
    ) -> Option<(Tracked, Vec<&'a Entry<'a>>)> {
        let mut path = [workdir.as_os_str().as_bytes(), b"/"].concat();
        let root = path.len();
        let mut verified = root;
        let mut tracked = Tracked::default();
        let mut unclear = Vec::new();
        for entry in entries {
            if entry.stage > 0 || entry.is_assumed_unchanged {
                continue;
            }
            if Instant::now() > self.deadline || !is_safe(&entry.name) {
                return None;
            }
            let shared = path[root..verified]
                .iter()
                .zip(&*entry.name)
                .take_while(|(left, right)| left == right)
                .count();
            verified =
                root + memrchr(b'/', &path[root..root + shared]).map_or(0, |slash| slash + 1);
            path.truncate(root);
            path.extend_from_slice(&entry.name);
            if path.len() > MAX_PATH_LENGTH {
                return None;
            }
            let metadata = match Path::new(OsStr::from_bytes(&path)).symlink_metadata() {
                Ok(metadata) => metadata,
                Err(error) => {
                    let is_missing =
                        matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory);
                    tracked.deleted += usize::from(is_missing);
                    continue;
                }
            };
            let mut is_below_link = false;
            while let Some(slash) = memchr(b'/', &path[verified..]) {
                is_below_link =
                    Path::new(OsStr::from_bytes(&path[..verified + slash])).is_symlink();
                if is_below_link {
                    break;
                }
                verified += slash + 1;
            }
            if is_below_link {
                tracked.deleted += 1;
            } else if metadata.is_dir() {
                path.extend_from_slice(b"/.git");
                if Path::new(OsStr::from_bytes(&path))
                    .symlink_metadata()
                    .is_ok()
                {
                    return None;
                }
                tracked.deleted += 1;
            } else if entry.is_intent_to_add {
                tracked.added += 1;
            } else {
                match self.compare(entry, &metadata) {
                    Change::None => {}
                    Change::Content => tracked.modified += 1,
                    Change::Kind => tracked.type_changed += 1,
                    Change::Unclear if metadata.len() > MAX_FILE_SIZE => return None,
                    Change::Unclear => unclear.push(entry),
                }
            }
        }
        Some((tracked, unclear))
    }
}

pub fn compare<'a>(
    workdir: &Path,
    index: &Index<'_>,
    checks: Checks,
    attributes: impl FnOnce() -> Option<Attributes<'a>>,
    store: &Store,
) -> Option<Tracked> {
    let mut tracked = Tracked::default();
    let mut unclear = Vec::new();
    for (part, entries) in in_parallel(&index.entries, ENTRIES_PER_THREAD, |entries| {
        checks.compare_entries(workdir, entries)
    })? {
        tracked.added += part.added;
        tracked.deleted += part.deleted;
        tracked.modified += part.modified;
        tracked.type_changed += part.type_changed;
        unclear.extend(entries);
    }
    if unclear.is_empty() {
        return Some(tracked);
    }
    let mut attributes = attributes()?;
    let files: Vec<(&Entry, Option<Conversion>)> = unclear
        .into_iter()
        .map(|entry| {
            if Instant::now() > checks.deadline {
                return None;
            }
            let conversion = if entry.mode == LINK {
                None
            } else {
                Some(attributes.conversion(&entry.name)?)
            };
            Some((entry, conversion))
        })
        .collect::<Option<_>>()?;
    let modified = in_parallel(&files, FILES_PER_THREAD, |files| {
        files.iter().try_fold(0, |modified, (entry, conversion)| {
            let path = workdir.join(OsStr::from_bytes(&entry.name));
            let is_unchanged = is_unchanged(&path, entry, *conversion, store)?;
            (Instant::now() <= checks.deadline).then_some(modified + usize::from(!is_unchanged))
        })
    })?;
    tracked.modified += modified.iter().sum::<usize>();
    Some(tracked)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File, Permissions};
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::path::Path;
    use std::process::Command;
    use std::time::{Duration, Instant, SystemTime};

    use super::{Checks, Tracked, compare, is_safe};
    use crate::files::MAX_FILE_SIZE;
    use crate::git_attributes::Attributes;
    use crate::git_config::GitConfig;
    use crate::git_index;
    use crate::git_objects::Store;
    use crate::testing::{TempDir, git};

    const NAMES: [&str; 8] = [
        "a",
        "folder/a",
        "folder/b",
        "folder/inner/a",
        "folder/other/a",
        "link",
        "other/a",
        "z",
    ];

    fn write(path: &Path, name: &str, content: &str) -> io::Result<()> {
        let path = path.join(name);
        fs::create_dir_all(path.parent().unwrap_or(&path))?;
        fs::write(path, content)
    }

    fn repo() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        for name in NAMES {
            if name == "link" {
                symlink("target", dir.path().join(name))?;
            } else {
                write(dir.path(), name, &format!("content of {name}\n"))?;
            }
        }
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "x"]);
        Ok(dir)
    }

    fn found_with(path: &Path, change: impl FnOnce(&mut Checks)) -> Option<Tracked> {
        let file = path.join(".git/index");
        let metadata = file.metadata().ok()?;
        let content = fs::read(file).ok()?;
        let index = git_index::parse(&content)?;
        let store = Store::open(path.join(".git/objects"))?;
        let config = GitConfig::default();
        let mut checks = Checks {
            index_time: (metadata.mtime() as u32, metadata.mtime_nsec() as u32),
            has_change_time: true,
            has_owner: true,
            has_mode: true,
            deadline: Instant::now() + Duration::from_secs(60),
        };
        change(&mut checks);
        let attributes = || {
            Attributes::new(
                path,
                (&config, &index, &store),
                &path.join(".git/info/attributes"),
                None,
                false,
            )
        };
        compare(path, &index, checks, attributes, &store)
    }

    fn found(path: &Path) -> Option<Tracked> {
        found_with(path, |_| {})
    }

    fn assert_changes(path: &Path, expected: &[&str]) {
        let tracked = found(path);
        let output = git(
            path,
            &[
                "-c",
                "core.checkStat=default",
                "status",
                "--porcelain=2",
                "--untracked-files=no",
            ],
        );
        let changes: Vec<String> = output
            .stdout
            .lines()
            .filter_map(|line| {
                let fields: Vec<&str> = line.splitn(9, ' ').collect();
                let change = fields[1].get(1..)?;
                (fields[0] == "1" && change != ".").then(|| format!("{change} {}", fields[8]))
            })
            .collect();
        assert_eq!(changes, expected);
        let count = |change: &str| {
            expected
                .iter()
                .filter(|line| line.starts_with(change))
                .count()
        };
        assert_eq!(
            tracked,
            Some(Tracked {
                added: count("A"),
                deleted: count("D"),
                modified: count("M"),
                type_changed: count("T"),
            })
        );
    }

    #[test]
    fn unchanged_files_have_no_changes() -> io::Result<()> {
        let dir = repo()?;
        assert_changes(dir.path(), &[]);
        for name in NAMES {
            if name == "link" {
                fs::remove_file(dir.path().join(name))?;
                symlink("target", dir.path().join(name))?;
            } else {
                write(dir.path(), name, &format!("content of {name}\n"))?;
                File::open(dir.path().join(name))?
                    .set_modified(SystemTime::now() + Duration::from_secs(100))?;
            }
        }
        assert_changes(dir.path(), &[]);
        Ok(())
    }

    #[test]
    fn every_kind_of_change_is_found() -> io::Result<()> {
        let dir = repo()?;
        write(dir.path(), "a", "Content of a\n")?;
        write(dir.path(), "folder/a", "longer content of folder/a\n")?;
        fs::remove_file(dir.path().join("folder/b"))?;
        fs::set_permissions(
            dir.path().join("folder/inner/a"),
            Permissions::from_mode(0o755),
        )?;
        fs::remove_file(dir.path().join("folder/other/a"))?;
        symlink("x", dir.path().join("folder/other/a"))?;
        fs::remove_file(dir.path().join("link"))?;
        symlink("tarGet", dir.path().join("link"))?;
        write(dir.path(), "new", "")?;
        git(dir.path(), &["add", "-N", "new"]);
        assert_changes(
            dir.path(),
            &[
                "M a",
                "M folder/a",
                "D folder/b",
                "M folder/inner/a",
                "T folder/other/a",
                "M link",
                "A new",
            ],
        );
        fs::remove_file(dir.path().join("new"))?;
        fs::remove_file(dir.path().join("link"))?;
        write(dir.path(), "link", "target")?;
        assert_changes(
            dir.path(),
            &[
                "M a",
                "M folder/a",
                "D folder/b",
                "M folder/inner/a",
                "T folder/other/a",
                "T link",
                "D new",
            ],
        );
        Ok(())
    }

    #[test]
    fn files_below_a_replaced_folder_are_deleted() -> io::Result<()> {
        let dir = repo()?;
        fs::rename(dir.path().join("folder"), dir.path().join("moved"))?;
        symlink("moved", dir.path().join("folder"))?;
        fs::remove_dir_all(dir.path().join("other"))?;
        write(dir.path(), "other", "")?;
        fs::remove_file(dir.path().join("a"))?;
        fs::create_dir(dir.path().join("a"))?;
        assert_changes(
            dir.path(),
            &[
                "D a",
                "D folder/a",
                "D folder/b",
                "D folder/inner/a",
                "D folder/other/a",
                "D other/a",
            ],
        );
        fs::create_dir(dir.path().join("a/.git"))?;
        assert_eq!(found(dir.path()), None);
        Ok(())
    }

    #[test]
    fn inaccessible_files_are_compared_like_git() -> io::Result<()> {
        let dir = repo()?;
        fs::set_permissions(dir.path().join("folder"), Permissions::from_mode(0o000))?;
        write(dir.path(), "z", "content of z\n")?;
        fs::set_permissions(dir.path().join("z"), Permissions::from_mode(0o000))?;
        File::open(dir.path().join("a"))?.set_modified(SystemTime::UNIX_EPOCH)?;
        fs::set_permissions(dir.path().join("a"), Permissions::from_mode(0o000))?;
        let result = std::panic::catch_unwind(|| assert_changes(dir.path(), &["M a", "M z"]));
        fs::set_permissions(dir.path().join("folder"), Permissions::from_mode(0o755))?;
        assert!(result.is_ok());
        Ok(())
    }

    #[test]
    fn special_file_is_not_read() -> io::Result<()> {
        let dir = repo()?;
        for name in ["a", "link"] {
            fs::remove_file(dir.path().join(name))?;
            Command::new("mkfifo").arg(dir.path().join(name)).status()?;
        }
        assert_changes(dir.path(), &["M a", "T link"]);
        Ok(())
    }

    #[test]
    fn replaced_content_is_found_in_the_same_second() -> io::Result<()> {
        for _ in 0..20 {
            let dir = repo()?;
            write(dir.path(), "a", "Content of a\n")?;
            assert_changes(dir.path(), &["M a"]);
        }
        Ok(())
    }

    #[test]
    fn content_is_read_only_when_the_stat_is_unclear() -> io::Result<()> {
        let dir = repo()?;
        let path = dir.path().join("a");
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::open(&path)?.set_modified(old)?;
        git(dir.path(), &["update-index", "--refresh"]);
        fs::write(&path, "Content of a\n")?;
        File::open(&path)?.set_modified(old)?;
        let changed = path.metadata()?.ctime() as u32;
        let modified = Tracked {
            modified: 1,
            ..Tracked::default()
        };
        let content = fs::read(dir.path().join(".git/index"))?;
        let index = git_index::parse(&content).expect("an index");
        let is_same_second = index.entries[0].stat.changed.0 == changed;
        assert_eq!(
            found_with(dir.path(), |checks| checks.has_change_time = false),
            Some(Tracked::default())
        );
        assert_eq!(
            found(dir.path()),
            Some(if is_same_second {
                Tracked::default()
            } else {
                modified
            })
        );
        fs::write(dir.path().join("new"), "Content of a\n")?;
        fs::rename(dir.path().join("new"), &path)?;
        File::open(&path)?.set_modified(old)?;
        assert_eq!(
            found_with(dir.path(), |checks| checks.has_change_time = false),
            Some(Tracked {
                modified: 1,
                ..Tracked::default()
            })
        );
        assert_eq!(
            found_with(dir.path(), |checks| {
                checks.has_change_time = false;
                checks.has_owner = false;
            }),
            Some(Tracked::default())
        );
        assert_eq!(
            found_with(dir.path(), |checks| {
                checks.has_change_time = false;
                checks.has_owner = false;
                checks.index_time = (1_000_000_000, 0);
            }),
            Some(Tracked {
                modified: 1,
                ..Tracked::default()
            })
        );
        Ok(())
    }

    #[test]
    fn executable_bit_is_ignored_on_request() -> io::Result<()> {
        let dir = repo()?;
        fs::set_permissions(dir.path().join("a"), Permissions::from_mode(0o755))?;
        assert_eq!(
            found_with(dir.path(), |checks| checks.has_mode = false),
            Some(Tracked::default())
        );
        assert_eq!(
            found(dir.path()),
            Some(Tracked {
                modified: 1,
                ..Tracked::default()
            })
        );
        Ok(())
    }

    #[test]
    fn some_entries_are_not_compared() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["update-index", "--assume-unchanged", "a"]);
        fs::remove_file(dir.path().join("a"))?;
        git(dir.path(), &["checkout", "-b", "other"]);
        write(dir.path(), "z", "other")?;
        git(dir.path(), &["commit", "-am", "y"]);
        git(dir.path(), &["checkout", "main"]);
        write(dir.path(), "z", "main")?;
        git(dir.path(), &["commit", "-am", "z"]);
        git(
            dir.path(),
            &["read-tree", "-m", "--aggressive", "main~1", "main", "other"],
        );
        git(dir.path(), &["update-index", "--assume-unchanged", "a"]);
        assert_changes(dir.path(), &[]);
        Ok(())
    }

    #[test]
    fn line_endings_are_converted() -> io::Result<()> {
        let dir = repo()?;
        write(dir.path(), ".gitattributes", "*.txt text\n")?;
        write(dir.path(), "a.txt", "a\r\nb\r\n")?;
        write(dir.path(), "a.bin", "a\r\nb\r\n")?;
        git(dir.path(), &["add", "."]);
        write(dir.path(), "a.txt", "a\r\nb\r\n")?;
        write(dir.path(), "a.bin", "a\nb\r\n\n")?;
        assert_changes(dir.path(), &["M a.bin"]);
        write(
            dir.path(),
            ".gitattributes",
            "*.txt working-tree-encoding=x\n",
        )?;
        write(dir.path(), "a.txt", "a\r\nB\r\n")?;
        assert_eq!(found(dir.path()), None);
        Ok(())
    }

    #[test]
    fn many_files_are_compared() -> io::Result<()> {
        let dir = repo()?;
        for number in 0..1200 {
            write(dir.path(), &format!("many/{}/{number}", number % 7), "x")?;
        }
        git(dir.path(), &["add", "."]);
        for number in (0..1200).step_by(3) {
            write(dir.path(), &format!("many/{}/{number}", number % 7), "y")?;
        }
        for number in (1..1200).step_by(5) {
            fs::remove_file(dir.path().join(format!("many/{}/{number}", number % 7)))?;
        }
        assert_eq!(
            found(dir.path()),
            Some(Tracked {
                deleted: 240,
                modified: 320,
                ..Tracked::default()
            })
        );
        Ok(())
    }

    #[test]
    fn expensive_work_is_refused() -> io::Result<()> {
        let dir = repo()?;
        assert_eq!(
            found_with(dir.path(), |checks| {
                checks.deadline = Instant::now() - Duration::from_secs(1);
            }),
            None
        );
        let id = git(dir.path(), &["rev-parse", "HEAD:a"]).stdout;
        let entry = format!("100644,{},large", id.trim());
        git(
            dir.path(),
            &["update-index", "--add", "--cacheinfo", &entry],
        );
        File::create(dir.path().join("large"))?.set_len(MAX_FILE_SIZE + 1)?;
        assert_eq!(found(dir.path()), None);
        fs::write(dir.path().join("large"), "content of a\n")?;
        assert_eq!(found(dir.path()), Some(Tracked::default()));
        let entry = format!("100644,{},{}", id.trim(), "d/".repeat(500) + "a");
        git(
            dir.path(),
            &["update-index", "--add", "--cacheinfo", &entry],
        );
        assert_eq!(found(dir.path()), None);
        Ok(())
    }

    #[test]
    fn unsafe_names_are_recognized() {
        for name in ["a", "a/b", ".gitignore", "a/.gitx", "...", "a b"] {
            assert!(is_safe(name.as_bytes()), "{name}");
        }
        for name in [
            "", "/a", "a/", "a//b", ".", "a/./b", "..", "a/../b", ".git", "a/.GIT/b", "a\0b",
        ] {
            assert!(!is_safe(name.as_bytes()), "{name}");
        }
    }
}
