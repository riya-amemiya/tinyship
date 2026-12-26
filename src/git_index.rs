use std::borrow::Cow;

use haymdall::memchr;

use crate::git_objects::{Id, read_varint};

const CHECKSUM_SIZE: usize = 20;
const MIN_ENTRY_SIZE: usize = 62;
const MAX_DEPTH: usize = 512;

const ASSUME_UNCHANGED: u16 = 0x8000;
const IS_EXTENDED: u16 = 0x4000;
const NAME_LENGTH: u16 = 0x0fff;
const INTENT_TO_ADD: u16 = 0x2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub changed: (u32, u32),
    pub modified: (u32, u32),
    pub inode: u32,
    pub user: u32,
    pub group: u32,
    pub size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry<'a> {
    pub name: Cow<'a, [u8]>,
    pub id: &'a Id,
    pub mode: u32,
    pub stat: Stat,
    pub stage: u8,
    pub is_assumed_unchanged: bool,
    pub is_intent_to_add: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CachedTree<'a> {
    pub name: &'a [u8],
    pub id: Option<&'a Id>,
    pub children: Vec<CachedTree<'a>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Index<'a> {
    pub entries: Vec<Entry<'a>>,
    pub tree: Option<CachedTree<'a>>,
    pub has_untracked_cache: bool,
}

fn read_entry<'a>(
    data: &mut &'a [u8],
    version: u32,
    previous: Option<&Entry>,
) -> Option<Entry<'a>> {
    let start = *data;
    let (words, rest) = start.split_first_chunk::<40>()?;
    let word = |position| u32::from_be_bytes(words.as_chunks().0[position]);
    let mode = word(6);
    let (id, rest) = rest.split_first_chunk()?;
    let (flags, rest) = rest.split_first_chunk()?;
    let flags = u16::from_be_bytes(*flags);
    let (extended, mut rest) = if flags & IS_EXTENDED == 0 {
        (0, rest)
    } else {
        let (extended, rest) = rest.split_first_chunk()?;
        (u16::from_be_bytes(*extended), rest)
    };
    if extended & !INTENT_TO_ADD != 0 || !matches!(mode, 0o100_644 | 0o100_755 | 0o120_000) {
        return None;
    }
    let kept = if version == 4 {
        let removed = usize::try_from(read_varint(&mut rest)?).ok()?;
        let previous = previous.map_or(&[][..], |entry| &entry.name);
        &previous[..previous.len().checked_sub(removed)?]
    } else {
        &[]
    };
    let length = match flags & NAME_LENGTH {
        NAME_LENGTH => memchr(0, rest)?,
        _ if version == 4 => memchr(0, rest)?,
        length => usize::from(length),
    };
    let (name, after) = rest.split_at_checked(length)?;
    *data = if version == 4 {
        &after[1..]
    } else {
        let size = start.len() - after.len();
        start.get((size + 8) & !7..)?
    };
    Some(Entry {
        name: if version == 4 {
            Cow::Owned([kept, name].concat())
        } else {
            Cow::Borrowed(name)
        },
        id,
        mode,
        stat: Stat {
            changed: (word(0), word(1)),
            modified: (word(2), word(3)),
            inode: word(5),
            user: word(7),
            group: word(8),
            size: word(9),
        },
        stage: (flags >> 12 & 3) as u8,
        is_assumed_unchanged: flags & ASSUME_UNCHANGED != 0,
        is_intent_to_add: extended & INTENT_TO_ADD != 0,
    })
}

fn is_after(entry: &Entry, previous: &Entry) -> bool {
    entry.name > previous.name
        || (entry.name == previous.name && previous.stage > 0 && entry.stage > previous.stage)
}

fn read_tree<'a>(data: &mut &'a [u8], depth: usize) -> Option<CachedTree<'a>> {
    if depth == MAX_DEPTH {
        return None;
    }
    let (name, rest) = data.split_at(memchr(0, data)?);
    let rest = &rest[1..];
    let (counts, rest) = rest.split_at(memchr(b'\n', rest)?);
    let (entries, children) = str::from_utf8(counts).ok()?.split_once(' ')?;
    *data = &rest[1..];
    let id = if entries.starts_with('-') {
        None
    } else {
        let (id, rest) = data.split_first_chunk()?;
        *data = rest;
        Some(id)
    };
    Some(CachedTree {
        name,
        id,
        children: (0..children.parse::<usize>().ok()?)
            .map(|_| read_tree(data, depth + 1))
            .collect::<Option<_>>()?,
    })
}

pub fn parse(content: &[u8]) -> Option<Index<'_>> {
    let body = &content[..content.len().checked_sub(CHECKSUM_SIZE)?];
    let (version, rest) = body.strip_prefix(b"DIRC")?.split_first_chunk()?;
    let (count, mut rest) = rest.split_first_chunk()?;
    let version = u32::from_be_bytes(*version);
    let count = u32::from_be_bytes(*count) as usize;
    if !(2..=4).contains(&version) {
        return None;
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(count.min(rest.len() / MIN_ENTRY_SIZE));
    for _ in 0..count {
        let previous = entries.last();
        let entry = read_entry(&mut rest, version, previous)?;
        if previous.is_some_and(|previous| !is_after(&entry, previous)) {
            return None;
        }
        entries.push(entry);
    }
    let mut index = Index {
        entries,
        ..Index::default()
    };
    while !rest.is_empty() {
        let (signature, after) = rest.split_first_chunk::<4>()?;
        let (size, after) = after.split_first_chunk()?;
        let (mut data, next) = after.split_at_checked(u32::from_be_bytes(*size) as usize)?;
        match signature {
            b"TREE" => index.tree = read_tree(&mut data, 0),
            b"UNTR" => index.has_untracked_cache = true,
            [b'A'..=b'Z', ..] => {}
            _ => return None,
        }
        rest = next;
    }
    Some(index)
}

impl Index<'_> {
    pub fn find(&self, name: &[u8]) -> Option<&Entry<'_>> {
        let start = self.entries.partition_point(|entry| *entry.name < *name);
        self.entries[start..]
            .iter()
            .take_while(|entry| *entry.name == *name)
            .find(|entry| matches!(entry.stage, 0 | 2))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::path::Path;

    use super::{CachedTree, Index, Stat, parse};
    use crate::git_objects::parse_id;
    use crate::testing::{TempDir, git};

    fn repo() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        let long_name = format!("{}/{}", "d".repeat(200), "f".repeat(200));
        for name in ["a", "folder/one", "folder/two", "z"]
            .into_iter()
            .chain([long_name.as_str()])
        {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap_or(dir.path()))?;
            fs::write(path, name)?;
        }
        fs::set_permissions(dir.path().join("z"), fs::Permissions::from_mode(0o755))?;
        symlink("a", dir.path().join("link"))?;
        git(dir.path(), &["add", "."]);
        Ok(dir)
    }

    fn content(path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path.join(".git/index"))
    }

    fn listing(index: &Index) -> String {
        index
            .entries
            .iter()
            .map(|entry| {
                let id: String = entry.id.iter().map(|byte| format!("{byte:02x}")).collect();
                format!(
                    "{:06o} {id} {}\t{}\n",
                    entry.mode,
                    entry.stage,
                    String::from_utf8_lossy(&entry.name)
                )
            })
            .collect()
    }

    fn assert_index_is_read(path: &Path) -> io::Result<()> {
        assert_eq!(
            parse(&content(path)?).map(|index| listing(&index)),
            Some(git(path, &["ls-files", "--stage"]).stdout)
        );
        Ok(())
    }

    fn synthetic(version: u32, entries: &[&[u8]], extensions: &[u8]) -> Vec<u8> {
        [
            b"DIRC",
            &version.to_be_bytes()[..],
            &(entries.len() as u32).to_be_bytes(),
            &entries.concat(),
            extensions,
            &[0; 20],
        ]
        .concat()
    }

    fn entry(mode: u32, flags: u16, extended: &[u8], name: &[u8]) -> Vec<u8> {
        let mut entry = [
            &[0; 24],
            &mode.to_be_bytes()[..],
            &[0; 32],
            &(flags | name.len() as u16).to_be_bytes(),
            extended,
            name,
        ]
        .concat();
        entry.resize((entry.len() + 8) & !7, 0);
        entry
    }

    #[test]
    fn every_version_is_read() -> io::Result<()> {
        let dir = repo()?;
        for version in ["2", "3", "4"] {
            git(dir.path(), &["update-index", "--index-version", version]);
            assert_index_is_read(dir.path())?;
        }
        Ok(())
    }

    #[test]
    fn file_status_is_read() -> io::Result<()> {
        let dir = repo()?;
        let metadata = dir.path().join("z").metadata()?;
        let content = content(dir.path())?;
        let index = parse(&content).unwrap_or_default();
        let entry = index.entries.last();
        assert_eq!(entry.map(|entry| entry.mode), Some(0o100_755));
        assert_eq!(
            entry.map(|entry| entry.stat),
            Some(Stat {
                changed: (metadata.ctime() as u32, metadata.ctime_nsec() as u32),
                modified: (metadata.mtime() as u32, metadata.mtime_nsec() as u32),
                inode: metadata.ino() as u32,
                user: metadata.uid(),
                group: metadata.gid(),
                size: 1,
            })
        );
        Ok(())
    }

    #[test]
    fn flags_are_read() -> io::Result<()> {
        let dir = repo()?;
        fs::write(dir.path().join("new"), "")?;
        git(dir.path(), &["add", "-N", "new"]);
        git(dir.path(), &["update-index", "--assume-unchanged", "a"]);
        for version in ["3", "4"] {
            git(dir.path(), &["update-index", "--index-version", version]);
            let content = content(dir.path())?;
            let index = parse(&content).unwrap_or_default();
            let names = |is_set: &dyn Fn(&super::Entry) -> bool| {
                index
                    .entries
                    .iter()
                    .filter(|entry| is_set(entry))
                    .map(|entry| entry.name.to_vec())
                    .collect::<Vec<_>>()
            };
            assert_eq!(names(&|entry| entry.is_intent_to_add), [b"new"]);
            assert_eq!(names(&|entry| entry.is_assumed_unchanged), [b"a"]);
        }
        git(dir.path(), &["update-index", "--skip-worktree", "a"]);
        assert_eq!(parse(&content(dir.path())?), None);
        Ok(())
    }

    #[test]
    fn conflicts_are_read() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["commit", "-m", "x"]);
        git(dir.path(), &["checkout", "-b", "other"]);
        fs::write(dir.path().join("a"), "other")?;
        git(dir.path(), &["commit", "-am", "y"]);
        git(dir.path(), &["checkout", "main"]);
        fs::write(dir.path().join("a"), "main")?;
        git(dir.path(), &["commit", "-am", "z"]);
        git(
            dir.path(),
            &["read-tree", "-m", "main~1", "main", "other", "--aggressive"],
        );
        assert_index_is_read(dir.path())
    }

    #[test]
    fn entry_is_found_by_its_name() {
        let staged = |stage: u16, name: &[u8]| entry(0o100_644, stage << 12, &[], name);
        let content = synthetic(
            2,
            &[
                &staged(0, b"a"),
                &staged(1, b"b"),
                &staged(2, b"b"),
                &staged(3, b"b"),
                &staged(3, b"c"),
            ],
            b"",
        );
        let index = parse(&content).unwrap_or_default();
        let stage = |name: &[u8]| index.find(name).map(|entry| entry.stage);
        assert_eq!(stage(b"a"), Some(0));
        assert_eq!(stage(b"b"), Some(2));
        assert_eq!(stage(b"c"), None);
        assert_eq!(stage(b"d"), None);
        assert_eq!(stage(b""), None);
    }

    #[test]
    fn cached_tree_is_read() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["commit", "-m", "x"]);
        let id = |name: &str| {
            parse_id(
                git(dir.path(), &["rev-parse", name])
                    .stdout
                    .trim()
                    .as_bytes(),
            )
        };
        let content_after_commit = content(dir.path())?;
        let tree = parse(&content_after_commit).and_then(|index| index.tree);
        assert_eq!(
            tree.as_ref().and_then(|tree| tree.id),
            id("HEAD^{tree}").as_ref()
        );
        let folder = |tree: Option<&CachedTree>| {
            tree?
                .children
                .iter()
                .find(|child| child.name == b"folder")?
                .id
                .copied()
        };
        assert_eq!(folder(tree.as_ref()), id("HEAD:folder"));
        fs::write(dir.path().join("folder/one"), "changed")?;
        git(dir.path(), &["add", "."]);
        let content_after_change = content(dir.path())?;
        let tree = parse(&content_after_change).and_then(|index| index.tree);
        assert_eq!(tree.as_ref().map(|tree| tree.id), Some(None));
        assert_eq!(folder(tree.as_ref()), None);
        assert_eq!(tree.map(|tree| tree.children.len()), Some(2));
        Ok(())
    }

    #[test]
    fn damaged_cached_tree_is_ignored() {
        let assert_tree = |data: &[u8], expected: Option<CachedTree>| {
            let extension = [b"TREE", &(data.len() as u32).to_be_bytes()[..], data].concat();
            let content = synthetic(2, &[], &extension);
            assert_eq!(parse(&content).map(|index| index.tree), Some(expected));
        };
        assert_tree(
            b"\0-1 0\n",
            Some(CachedTree {
                name: b"",
                id: None,
                children: Vec::new(),
            }),
        );
        for data in [
            &b""[..],
            b"\0",
            b"\0-1 0",
            b"\0-1\n",
            b"\0-1 x\n",
            b"\0-1 2\na\0-1 0\n",
            b"\x001 0\nshort",
            &b"\0-1 1\n".repeat(600),
        ] {
            assert_tree(data, None);
        }
    }

    #[test]
    fn untracked_cache_is_noticed() -> io::Result<()> {
        let dir = repo()?;
        for (option, expected) in [("--untracked-cache", true), ("--no-untracked-cache", false)] {
            git(dir.path(), &["update-index", option]);
            assert_eq!(
                parse(&content(dir.path())?).map(|index| index.has_untracked_cache),
                Some(expected)
            );
        }
        Ok(())
    }

    #[test]
    fn unsupported_content_is_refused() {
        let file = |name: &[u8]| entry(0o100_644, 0, &[], name);
        let staged = |stage: u16| entry(0o100_644, stage << 12, &[], b"a");
        assert!(parse(&synthetic(2, &[&file(b"a"), &file(b"b")], b"")).is_some());
        assert!(parse(&synthetic(2, &[&staged(1), &staged(3)], b"")).is_some());
        assert!(parse(&synthetic(2, &[], b"ABCD\0\0\0\x01x")).is_some());
        for (name, content) in [
            ("empty", Vec::new()),
            ("signature", b"DIRX".repeat(10)),
            ("version 1", synthetic(1, &[], b"")),
            ("version 5", synthetic(5, &[], b"")),
            ("order", synthetic(2, &[&file(b"b"), &file(b"a")], b"")),
            ("repeated", synthetic(2, &[&file(b"a"), &file(b"a")], b"")),
            (
                "repeated stage",
                synthetic(2, &[&staged(1), &staged(1)], b""),
            ),
            (
                "merged and staged",
                synthetic(2, &[&staged(0), &staged(1)], b""),
            ),
            (
                "submodule",
                synthetic(2, &[&entry(0o160_000, 0, &[], b"a")], b""),
            ),
            (
                "folder",
                synthetic(2, &[&entry(0o040_000, 0, &[], b"a")], b""),
            ),
            (
                "unknown flag",
                synthetic(3, &[&entry(0o100_644, 0x4000, &[0x80, 0], b"a")], b""),
            ),
            ("required extension", synthetic(2, &[], b"link\0\0\0\0")),
            ("short extension", synthetic(2, &[], b"ABCD\0\0\0\x02x")),
            ("missing entry", synthetic(2, &[&file(b"a")[..60]], b"")),
            ("missing name", synthetic(2, &[&file(b"a")[..62]], b"")),
            (
                "too much removed",
                synthetic(
                    4,
                    &[&[&entry(0o100_644, 0, &[], b"")[..62], b"\x01a\0"].concat()],
                    b"",
                ),
            ),
        ] {
            assert_eq!(parse(&content), None, "{name}");
        }
    }

    #[test]
    fn truncated_content_does_not_panic() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["commit", "-m", "x"]);
        for version in ["2", "4"] {
            git(dir.path(), &["update-index", "--index-version", version]);
            let content = content(dir.path())?;
            for length in 0..content.len() {
                parse(&content[..length]);
            }
        }
        Ok(())
    }
}
