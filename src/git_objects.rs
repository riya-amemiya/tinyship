use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use haymdall::{memchr, memrchr};

use crate::files::{MAX_FILE_SIZE, open_file, read_bytes};
use crate::inflate::inflate;

const MAX_SIZE: usize = MAX_FILE_SIZE as usize;
const MAX_DIRECTORIES: usize = 32;
const MAX_DELTAS: usize = 4096;
const FIRST_READ: usize = 4096;
const IDS_START: u64 = 8 + 4 * 256;
const LOADED_IDS: u32 = 256;

pub type Id = [u8; 20];

pub const EMPTY_BLOB: Id = [
    0xe6, 0x9d, 0xe2, 0x9b, 0xb2, 0xd1, 0xd6, 0x43, 0x4b, 0x8b, 0x29, 0xae, 0x77, 0x5a, 0xd8, 0xc2,
    0xe4, 0x8c, 0x53, 0x91,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Blob,
    Commit,
    Tag,
    Tree,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Object {
    pub kind: Kind,
    pub data: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Commit {
    pub tree: Id,
    pub parents: Vec<Id>,
    pub date: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TreeEntry<'a> {
    pub name: &'a [u8],
    pub mode: u32,
    pub id: &'a Id,
}

pub struct Store {
    directories: Vec<PathBuf>,
    packs: OnceLock<Option<Vec<Pack>>>,
    deadline: Option<Instant>,
}

struct Pack {
    index: File,
    fanout: Vec<u32>,
    path: PathBuf,
    file: OnceLock<Option<File>>,
}

enum Base {
    None(Kind),
    Offset(u64),
    Id(Id),
}

pub fn parse_id(text: &[u8]) -> Option<Id> {
    let digits: &[u8; 40] = text.try_into().ok()?;
    let mut id = [0; 20];
    for (byte, pair) in id.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = pair.iter().try_fold(0, |value, &digit| {
            Some(value << 4 | char::from(digit).to_digit(16)? as u8)
        })?;
    }
    Some(id)
}

pub fn canonical_mode(mode: u32) -> u32 {
    match mode & 0o170_000 {
        0o100_000 if mode & 0o100 == 0 => 0o100_644,
        0o100_000 => 0o100_755,
        kind @ (0o040_000 | 0o120_000) => kind,
        _ => 0o160_000,
    }
}

pub fn tree_entries(data: &[u8]) -> Option<Vec<TreeEntry<'_>>> {
    let mut entries = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let (header, after) = rest.split_at(memchr(0, rest)?);
        let (mode, name) = header.split_at(memchr(b' ', header)?);
        let (id, next) = after[1..].split_first_chunk()?;
        entries.push(TreeEntry {
            name: &name[1..],
            mode: canonical_mode(u32::from_str_radix(str::from_utf8(mode).ok()?, 8).ok()?),
            id,
        });
        rest = next;
    }
    Some(entries)
}

fn parse_date(committer: &[u8]) -> Option<i64> {
    let text = str::from_utf8(&committer[memrchr(b'>', committer)? + 1..]).ok()?;
    text.split_whitespace().next()?.parse().ok()
}

fn parse_commit(data: &[u8]) -> Option<Commit> {
    let mut lines = data.split(|&byte| byte == b'\n');
    let tree = parse_id(lines.next()?.strip_prefix(b"tree ")?)?;
    let mut parents = Vec::new();
    for line in lines {
        if let Some(parent) = line.strip_prefix(b"parent ") {
            parents.push(parse_id(parent)?);
        } else if let Some(committer) = line.strip_prefix(b"committer ") {
            return Some(Commit {
                tree,
                parents,
                date: parse_date(committer).unwrap_or(0),
            });
        } else if line.is_empty() {
            break;
        }
    }
    Some(Commit {
        tree,
        parents,
        date: 0,
    })
}

fn read_loose(path: &Path) -> Option<Object> {
    let mut data = inflate(&read_bytes(path)?, MAX_SIZE + 32)?;
    let end = memchr(0, &data)?;
    let (kind, size) = str::from_utf8(&data[..end]).ok()?.split_once(' ')?;
    let kind = match kind {
        "blob" => Kind::Blob,
        "commit" => Kind::Commit,
        "tag" => Kind::Tag,
        "tree" => Kind::Tree,
        _ => return None,
    };
    let is_complete = size.parse() == Ok(data.len() - end - 1);
    data.drain(..=end);
    is_complete.then_some(Object { kind, data })
}

fn read_at(file: &File, offset: u64, length: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; length];
    let mut filled = 0;
    while filled < length {
        match file
            .read_at(&mut bytes[filled..], offset + filled as u64)
            .ok()?
        {
            0 => break,
            count => filled += count,
        }
    }
    bytes.truncate(filled);
    Some(bytes)
}

fn next_byte(bytes: &mut &[u8]) -> Option<u8> {
    let (byte, rest) = bytes.split_first()?;
    *bytes = rest;
    Some(*byte)
}

fn read_size(bytes: &mut &[u8]) -> Option<usize> {
    let mut size = 0;
    for shift in (0..usize::BITS - 7).step_by(7) {
        let byte = next_byte(bytes)?;
        size |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(size);
        }
    }
    None
}

pub fn read_varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut byte = next_byte(bytes)?;
    let mut value = u64::from(byte & 0x7f);
    while byte & 0x80 != 0 {
        byte = next_byte(bytes)?;
        value = (value + 1).checked_mul(0x80)? | u64::from(byte & 0x7f);
    }
    Some(value)
}

fn read_argument(delta: &mut &[u8], command: u8, count: u32) -> Option<usize> {
    (0..count)
        .filter(|bit| command >> bit & 1 != 0)
        .try_fold(0, |value, bit| {
            Some(value | usize::from(next_byte(delta)?) << (8 * bit))
        })
}

fn apply_delta(base: &[u8], mut delta: &[u8]) -> Option<Vec<u8>> {
    if read_size(&mut delta)? != base.len() {
        return None;
    }
    let size = read_size(&mut delta).filter(|size| *size <= MAX_SIZE)?;
    let mut result = Vec::with_capacity(size);
    while let Some(command) = next_byte(&mut delta) {
        let part = if command & 0x80 != 0 {
            let start = read_argument(&mut delta, command, 4)?;
            let length = match read_argument(&mut delta, command >> 4, 3)? {
                0 => 0x10000,
                length => length,
            };
            base.get(start..start.checked_add(length)?)?
        } else {
            let (part, rest) = delta.split_at_checked(usize::from(command))?;
            delta = rest;
            part
        };
        if part.is_empty() || part.len() > size - result.len() {
            return None;
        }
        result.extend_from_slice(part);
    }
    (result.len() == size).then_some(result)
}

impl Pack {
    fn open(path: &Path) -> Option<Self> {
        let (index, _) = open_file(path)?;
        let header = read_at(&index, 0, IDS_START as usize)?;
        let fanout: Vec<u32> = header
            .strip_prefix(b"\xfftOc\0\0\0\x02")?
            .as_chunks()
            .0
            .iter()
            .map(|count| u32::from_be_bytes(*count))
            .collect();
        (fanout.len() == 256 && fanout.is_sorted()).then(|| Self {
            index,
            fanout,
            path: path.with_extension("pack"),
            file: OnceLock::new(),
        })
    }

    fn offset(&self, id: &Id) -> Option<u64> {
        let position = |entry: u32| IDS_START + 20 * u64::from(entry);
        let first = usize::from(id[0]);
        let mut low = first.checked_sub(1).map_or(0, |first| self.fanout[first]);
        let mut high = self.fanout[first];
        while high - low > LOADED_IDS {
            let middle = low + (high - low) / 2;
            let mut candidate = [0; 20];
            self.index
                .read_exact_at(&mut candidate, position(middle))
                .ok()?;
            if candidate <= *id {
                low = middle;
            } else {
                high = middle;
            }
        }
        let ids = read_at(&self.index, position(low), 20 * (high - low) as usize)?;
        let found = ids.as_chunks().0.binary_search(id).ok()?;
        let count = u64::from(self.fanout[255]);
        let mut offset = [0; 4];
        self.index
            .read_exact_at(
                &mut offset,
                IDS_START + 24 * count + 4 * (u64::from(low) + found as u64),
            )
            .ok()?;
        let offset = u32::from_be_bytes(offset);
        if offset & 0x8000_0000 == 0 {
            return Some(u64::from(offset));
        }
        let mut large_offset = [0; 8];
        self.index
            .read_exact_at(
                &mut large_offset,
                IDS_START + 28 * count + 8 * u64::from(offset & 0x7fff_ffff),
            )
            .ok()?;
        Some(u64::from_be_bytes(large_offset))
    }

    fn entry(&self, offset: u64) -> Option<(Base, Vec<u8>)> {
        let file = self
            .file
            .get_or_init(|| open_file(&self.path).map(|(file, _)| file))
            .as_ref()?;
        let start = read_at(file, offset, FIRST_READ)?;
        let mut rest = start.as_slice();
        let first = next_byte(&mut rest)?;
        let size = if first & 0x80 == 0 {
            0
        } else {
            read_size(&mut rest)?.checked_mul(16)?
        } | usize::from(first & 15);
        if size > MAX_SIZE {
            return None;
        }
        let base = match first >> 4 & 7 {
            1 => Base::None(Kind::Commit),
            2 => Base::None(Kind::Tree),
            3 => Base::None(Kind::Blob),
            4 => Base::None(Kind::Tag),
            6 => Base::Offset(offset.checked_sub(read_varint(&mut rest)?)?),
            7 => {
                let (id, after) = rest.split_first_chunk()?;
                rest = after;
                Base::Id(*id)
            }
            _ => return None,
        };
        let data = inflate(rest, size).or_else(|| {
            let data_offset = offset + (start.len() - rest.len()) as u64;
            inflate(&read_at(file, data_offset, size + size / 4 + 64)?, size)
        })?;
        (data.len() == size).then_some((base, data))
    }

    fn read(&self, mut offset: u64, limit: usize) -> Option<Object> {
        let mut deltas: Vec<Vec<u8>> = Vec::new();
        let mut size = 0;
        let (kind, base) = loop {
            let (base, data) = self.entry(offset)?;
            offset = match base {
                Base::None(kind) => break (kind, data),
                Base::Offset(offset) => offset,
                Base::Id(id) => self.offset(&id)?,
            };
            size += data.len();
            deltas.push(data);
            if deltas.len() > MAX_DELTAS || size > limit {
                return None;
            }
        };
        let data = deltas.iter().rev().try_fold(base, |base, delta| {
            let data = apply_delta(&base, delta)?;
            size += data.len();
            (size <= limit).then_some(data)
        })?;
        Some(Object { kind, data })
    }
}

impl Store {
    pub fn open(directory: PathBuf) -> Option<Self> {
        let mut directories = vec![directory];
        let mut position = 0;
        while let Some(directory) = directories.get(position) {
            let alternates = read_bytes(&directory.join("info/alternates")).unwrap_or_default();
            for line in alternates.split(|&byte| byte == b'\n') {
                if line.starts_with(b"\"") || directories.len() > MAX_DIRECTORIES {
                    return None;
                }
                let alternate = directories[position].join(OsStr::from_bytes(line));
                if !line.is_empty() && !line.starts_with(b"#") && !directories.contains(&alternate)
                {
                    directories.push(alternate);
                }
            }
            position += 1;
        }
        Some(Self {
            directories,
            packs: OnceLock::new(),
            deadline: None,
        })
    }

    pub fn with_deadline(self, deadline: Instant) -> Self {
        Self {
            deadline: Some(deadline),
            ..self
        }
    }

    pub fn has_time(&self) -> bool {
        self.deadline
            .is_none_or(|deadline| Instant::now() <= deadline)
    }

    fn packs(&self) -> Option<&[Pack]> {
        self.packs
            .get_or_init(|| {
                let mut packs = Vec::new();
                for directory in &self.directories {
                    for entry in fs::read_dir(directory.join("pack")).into_iter().flatten() {
                        let path = entry.ok()?.path();
                        if path.extension() == Some(OsStr::new("idx")) {
                            packs.push(Pack::open(&path)?);
                        }
                    }
                }
                Some(packs)
            })
            .as_deref()
    }

    pub fn read(&self, id: &Id) -> Option<Object> {
        if !self.has_time() {
            return None;
        }
        let name: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
        self.directories
            .iter()
            .find_map(|directory| read_loose(&directory.join(&name[..2]).join(&name[2..])))
            .or_else(|| {
                self.packs()?
                    .iter()
                    .find_map(|pack| pack.read(pack.offset(id)?, MAX_SIZE))
            })
    }

    pub fn commit(&self, id: &Id) -> Option<Commit> {
        let object = self.read(id)?;
        (object.kind == Kind::Commit).then(|| parse_commit(&object.data))?
    }

    pub fn tree(&self, id: &Id) -> Option<Vec<u8>> {
        let object = self.read(id)?;
        (object.kind == Kind::Tree).then_some(object.data)
    }

    pub fn blob(&self, id: &Id) -> Option<Vec<u8>> {
        let object = self.read(id)?;
        (object.kind == Kind::Blob).then_some(object.data)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs::{self, OpenOptions};
    use std::io;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use super::{
        Commit, Id, Kind, Pack, Store, TreeEntry, apply_delta, parse_commit, parse_id, read_varint,
        tree_entries,
    };
    use crate::testing::{TempDir, git};

    fn store(path: &Path) -> Option<Store> {
        Store::open(path.join(".git/objects"))
    }

    fn repo() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        fs::create_dir(dir.path().join("folder"))?;
        for version in 0..3 {
            let content: String = (0..3000)
                .map(|line| {
                    if line % 500 == 0 {
                        version
                    } else {
                        line * line
                    }
                })
                .map(|number| format!("line {number}\n"))
                .collect();
            fs::write(dir.path().join("folder/large"), content)?;
            fs::write(dir.path().join("small"), format!("{version}"))?;
            git(dir.path(), &["add", "."]);
            git(dir.path(), &["commit", "-m", &format!("commit {version}")]);
        }
        git(dir.path(), &["tag", "-a", "-m", "tag", "tag"]);
        Ok(dir)
    }

    fn assert_objects_are_read(path: &Path) {
        let store = store(path).expect("a store");
        let objects = git(
            path,
            &[
                "cat-file",
                "--batch-all-objects",
                "--batch-check=%(objectname) %(objecttype)",
            ],
        )
        .stdout;
        assert_eq!(objects.lines().count(), 16);
        for line in objects.lines() {
            let (id, kind) = line.split_once(' ').expect("two fields");
            let object = parse_id(id.as_bytes()).and_then(|id| store.read(&id));
            assert_eq!(
                object.as_ref().map(|object| object.kind),
                Some(match kind {
                    "blob" => Kind::Blob,
                    "commit" => Kind::Commit,
                    "tag" => Kind::Tag,
                    _ => Kind::Tree,
                }),
                "{line}"
            );
            assert_eq!(
                object.map(|object| String::from_utf8_lossy(&object.data).into_owned()),
                Some(git(path, &["cat-file", kind, id]).stdout),
                "{line}"
            );
        }
    }

    fn pack_file(path: &Path, extension: &str) -> io::Result<PathBuf> {
        fs::read_dir(path.join(".git/objects/pack"))?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.extension() == Some(OsStr::new(extension)))
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn write_pack_file(path: &Path, content: &[u8]) -> io::Result<()> {
        fs::remove_file(path)?;
        fs::write(path, content)
    }

    #[test]
    fn loose_and_packed_objects_are_read() -> io::Result<()> {
        let dir = repo()?;
        assert_objects_are_read(dir.path());
        for has_offsets in ["true", "false"] {
            let setting = format!("repack.useDeltaBaseOffset={has_offsets}");
            git(dir.path(), &["-c", &setting, "repack", "-adf"]);
            assert!(
                git(
                    dir.path(),
                    &[
                        "cat-file",
                        "--batch-all-objects",
                        "--batch-check=%(deltabase)"
                    ]
                )
                .stdout
                .lines()
                .any(|base| base.contains(|digit| digit != '0'))
            );
            assert!(!dir.path().join(".git/objects/00").exists());
            assert_objects_are_read(dir.path());
        }
        Ok(())
    }

    #[test]
    fn objects_of_an_alternate_are_read() -> io::Result<()> {
        let dir = repo()?;
        let other = TempDir::new()?;
        let clone = other.path().join("clone");
        git(
            dir.path(),
            &["clone", "--shared", ".", &clone.to_string_lossy()],
        );
        assert_objects_are_read(&clone);
        let alternates = clone.join(".git/objects/info/alternates");
        let relative = format!(
            "# comment\n\n../../../../{}/.git/objects\n",
            dir.path().file_name().unwrap_or_default().to_string_lossy()
        );
        fs::write(&alternates, relative)?;
        assert_objects_are_read(&clone);
        fs::write(&alternates, "\"quoted\"\n")?;
        assert!(store(&clone).is_none());
        let many: String = (0..40).map(|number| format!("{number}\n")).collect();
        fs::write(&alternates, many)?;
        assert!(store(&clone).is_none());
        Ok(())
    }

    #[test]
    fn objects_of_another_kind_are_refused() -> io::Result<()> {
        let dir = repo()?;
        let store = store(dir.path()).expect("a store");
        let id = |name: &str| {
            parse_id(
                git(dir.path(), &["rev-parse", name])
                    .stdout
                    .trim()
                    .as_bytes(),
            )
            .expect("an id")
        };
        assert_eq!(
            store.commit(&id("HEAD")).map(|commit| commit.tree),
            Some(id("HEAD^{tree}"))
        );
        assert_eq!(store.commit(&id("HEAD^{tree}")), None);
        assert!(store.tree(&id("HEAD^{tree}")).is_some());
        assert_eq!(store.tree(&id("HEAD:small")), None);
        assert_eq!(store.blob(&id("HEAD:small")).as_deref(), Some(&b"2"[..]));
        assert_eq!(store.blob(&id("HEAD")), None);
        assert_eq!(store.blob(&[0; 20]), None);
        Ok(())
    }

    #[test]
    fn damaged_files_are_refused() -> io::Result<()> {
        let dir = repo()?;
        let blob = git(dir.path(), &["rev-parse", "HEAD:folder/large"]).stdout;
        let id = parse_id(blob.trim().as_bytes()).expect("an id");
        let read = || store(dir.path())?.blob(&id);
        let loose = dir
            .path()
            .join(".git/objects")
            .join(&blob[..2])
            .join(blob[2..].trim());
        let content = fs::read(&loose)?;
        fs::remove_file(&loose)?;
        assert_eq!(read(), None);
        fs::write(&loose, &content[..content.len() / 2])?;
        assert_eq!(read(), None);
        fs::write(&loose, content)?;
        assert!(read().is_some());
        git(dir.path(), &["repack", "-adf"]);
        assert!(read().is_some());
        let pack = pack_file(dir.path(), "pack")?;
        let content = fs::read(&pack)?;
        write_pack_file(&pack, &vec![0xff; content.len()])?;
        assert_eq!(read(), None);
        write_pack_file(&pack, &vec![0; content.len()])?;
        assert_eq!(read(), None);
        fs::remove_file(&pack)?;
        assert_eq!(read(), None);
        fs::write(&pack, content)?;
        let index = pack_file(dir.path(), "idx")?;
        let content = fs::read(&index)?;
        write_pack_file(&index, &content[..100])?;
        assert_eq!(read(), None);
        write_pack_file(&index, &content[8..])?;
        assert_eq!(read(), None);
        write_pack_file(&index, &content[..1100])?;
        assert_eq!(read(), None);
        Ok(())
    }

    #[test]
    fn expensive_objects_are_refused() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["repack", "-adf"]);
        let objects = git(
            dir.path(),
            &[
                "cat-file",
                "--batch-all-objects",
                "--batch-check=%(objectname) %(objectsize) %(deltabase)",
            ],
        )
        .stdout;
        let fields = objects
            .lines()
            .map(|line| line.split(' ').collect::<Vec<_>>())
            .find(|fields| fields[1].len() > 4 && fields[2].contains(|digit| digit != '0'))
            .expect("a large object that is a delta");
        let id = parse_id(fields[0].as_bytes()).expect("an id");
        let size: usize = fields[1].parse().expect("a size");
        let pack = Pack::open(&pack_file(dir.path(), "idx")?).expect("an index");
        let read = |limit| pack.read(pack.offset(&id)?, limit);
        assert_eq!(read(size), None);
        assert_eq!(read(10 * size).map(|object| object.data.len()), Some(size));
        Ok(())
    }

    #[test]
    fn nothing_is_read_after_the_deadline() -> io::Result<()> {
        let dir = repo()?;
        let head = git(dir.path(), &["rev-parse", "HEAD"]).stdout;
        let id = parse_id(head.trim().as_bytes()).expect("an id");
        for (deadline, is_read) in [
            (Instant::now() + Duration::from_secs(60), true),
            (Instant::now() - Duration::from_secs(1), false),
        ] {
            let store = store(dir.path()).expect("a store").with_deadline(deadline);
            assert_eq!(store.has_time(), is_read);
            assert_eq!(store.read(&id).is_some(), is_read);
        }
        Ok(())
    }

    #[test]
    fn offsets_are_found_in_a_large_index() -> io::Result<()> {
        let dir = TempDir::new()?;
        let path = dir.path().join("a.idx");
        let id = |number: u16| {
            let mut id: Id = [0; 20];
            id[0] = 7;
            id[1..3].copy_from_slice(&number.to_be_bytes());
            id
        };
        let mut content = b"\xfftOc\0\0\0\x02".to_vec();
        for first in 0..256 {
            content.extend_from_slice(&(if first < 7 { 0 } else { 1000_u32 }).to_be_bytes());
        }
        for number in 0..1000 {
            content.extend_from_slice(&id(2 * number));
        }
        content.extend_from_slice(&[0; 4000]);
        for number in 0..999_u32 {
            content.extend_from_slice(&number.to_be_bytes());
        }
        content.extend_from_slice(&0x8000_0001_u32.to_be_bytes());
        content.extend_from_slice(&[0; 8]);
        content.extend_from_slice(&0x1_0000_0000_u64.to_be_bytes());
        fs::write(&path, &content)?;
        let pack = Pack::open(&path).expect("an index");
        for number in [0, 1, 499, 500, 501, 998] {
            assert_eq!(pack.offset(&id(2 * number)), Some(u64::from(number)));
            assert_eq!(pack.offset(&id(2 * number + 1)), None);
        }
        assert_eq!(pack.offset(&id(1998)), Some(0x1_0000_0000));
        assert_eq!(pack.offset(&[0; 20]), None);
        OpenOptions::new()
            .write(true)
            .open(&path)?
            .set_len(content.len() as u64 - 8)?;
        assert_eq!(pack.offset(&id(1998)), None);
        OpenOptions::new().write(true).open(&path)?.set_len(2000)?;
        assert_eq!(pack.offset(&id(0)), None);
        Ok(())
    }

    #[test]
    fn deltas_are_applied() {
        let base: Vec<u8> = (0..0x10010_u32).map(|number| number as u8).collect();
        let delta =
            |commands: &[u8]| [&[0x90, 0x80, 0x04, 0x84, 0x80, 0x04][..], commands].concat();
        assert_eq!(
            apply_delta(&base, &delta(&[0x81, 0x01, 0x04, 9, 8, 7, 6])),
            Some([&base[1..=0x10000], &[9, 8, 7, 6]].concat())
        );
        for (name, commands) in [
            ("short", &[0x81, 0x01][..]),
            ("long", &[0x81, 0x01, 0x05, 9, 8, 7, 6, 5]),
            ("reserved", &[0x81, 0x01, 0x00]),
            ("outside", &[0x81, 0x11, 0x04, 9, 8, 7, 6]),
            ("missing literal", &[0x81, 0x01, 0x04, 9]),
            ("missing argument", &[0x81]),
        ] {
            assert_eq!(apply_delta(&base, &delta(commands)), None, "{name}");
        }
        assert_eq!(apply_delta(&base[1..], &delta(&[])), None);
        assert_eq!(apply_delta(b"", &[0, 0xff, 0xff, 0xff, 0xff, 0x7f]), None);
        assert_eq!(apply_delta(b"", &[0xff; 20]), None);
        assert_eq!(apply_delta(b"", &[]), None);
    }

    #[test]
    fn commits_are_parsed() {
        let id = "0123456789abcdef0123456789ABCDEF01234567";
        let bytes = parse_id(id.as_bytes()).expect("an id");
        for (rest, parents, date) in [
            (
                format!(
                    "parent {id}\nparent {id}\nauthor a <a> 1 +0000\ncommitter b <b>  2 +0000\n\nparent x"
                ),
                2,
                2,
            ),
            (
                "author a <a> 1 +0000\ncommitter b -5 +0000\n\nx".to_owned(),
                0,
                0,
            ),
            ("committer b <b> -5 +0000\n".to_owned(), 0, -5),
            ("\ncommitter b <b> 5 +0000".to_owned(), 0, 0),
            (String::new(), 0, 0),
        ] {
            assert_eq!(
                parse_commit(format!("tree {id}\n{rest}").as_bytes()),
                Some(Commit {
                    tree: bytes,
                    parents: vec![bytes; parents],
                    date
                }),
                "{rest}"
            );
        }
        for data in ["", "tree 12\n", &format!("tree {id}\nparent 12\n")] {
            assert_eq!(parse_commit(data.as_bytes()), None, "{data}");
        }
    }

    #[test]
    fn trees_are_parsed() {
        let entry = |mode: &str| format!("{mode} name\0{}", "a".repeat(20));
        for (mode, expected) in [
            ("100644", 0o100_644),
            ("100664", 0o100_644),
            ("100755", 0o100_755),
            ("120000", 0o120_000),
            ("40000", 0o040_000),
            ("160000", 0o160_000),
        ] {
            assert_eq!(
                tree_entries(entry(mode).as_bytes()),
                Some(vec![TreeEntry {
                    name: b"name",
                    mode: expected,
                    id: &[b'a'; 20]
                }]),
                "{mode}"
            );
        }
        assert_eq!(tree_entries(b"").map(|entries| entries.len()), Some(0));
        let whole = entry("100644");
        for length in 1..whole.len() {
            assert_eq!(tree_entries(&whole.as_bytes()[..length]), None, "{length}");
        }
        assert_eq!(tree_entries(entry("8").as_bytes()), None);
    }

    #[test]
    fn varints_are_read() {
        let read = |mut bytes: &[u8]| Some((read_varint(&mut bytes)?, bytes.len()));
        assert_eq!(read(&[0x05, 0x01]), Some((5, 1)));
        assert_eq!(read(&[0x80, 0x00]), Some((128, 0)));
        assert_eq!(read(&[0x81, 0x80, 0x01]), Some((32_897, 0)));
        assert_eq!(read(&[]), None);
        assert_eq!(read(&[0x80]), None);
        assert_eq!(read(&[0xff; 20]), None);
    }

    #[test]
    fn ids_are_parsed() {
        assert_eq!(parse_id("0f".repeat(20).as_bytes()), Some([0x0f; 20]));
        assert_eq!(parse_id("0f".repeat(19).as_bytes()), None);
        assert_eq!(parse_id("0g".repeat(20).as_bytes()), None);
    }
}
