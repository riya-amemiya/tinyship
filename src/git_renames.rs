use std::cmp::Reverse;
use std::collections::HashMap;

use haymdall::memmem::Finder;
use haymdall::memrchr;

use crate::git_objects::{Id, Store};

const MAX_SCORE: u64 = 60_000;
const MIN_SCORE: u64 = 30_000;
const MIN_SCORE_OF_SAME_NAME: u64 = 45_000;
const RENAME_LIMIT: usize = 100;
const MAX_LOADED_FILES: usize = 2 * RENAME_LIMIT;
const MAX_LOADED_SIZE: usize = 8 * 1024 * 1024;
const MAX_IDENTICAL_SOURCES: usize = 100;
const CANDIDATES: usize = 4;
const CHUNK_LENGTH: u32 = 64;
const HASH_BASE: u32 = 107_927;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: Vec<u8>,
    pub mode: u32,
    pub id: Id,
}

struct Content {
    size: u64,
    chunks: Vec<(u32, u64)>,
}

struct Candidate {
    score: u64,
    has_same_name: bool,
    source: usize,
    destination: usize,
}

impl File {
    fn name(&self) -> &[u8] {
        memrchr(b'/', &self.path).map_or(&self.path, |slash| &self.path[slash + 1..])
    }

    fn is_regular(&self) -> bool {
        self.mode & 0o170_000 == 0o100_000
    }

    fn load(&self, store: &Store) -> Option<Option<Content>> {
        if !self.is_regular() {
            return Some(None);
        }
        let data = store.blob(&self.id)?;
        (data.len() <= MAX_LOADED_SIZE && Finder::new(b"\r\n").find(&data).is_none()).then(|| {
            Some(Content {
                size: data.len() as u64,
                chunks: chunks(&data),
            })
        })
    }
}

fn chunks(data: &[u8]) -> Vec<(u32, u64)> {
    let mut chunks: Vec<(u32, u64)> = Vec::new();
    let mut state = (0_u32, 0_u32);
    let mut length = 0;
    for (position, &byte) in data.iter().enumerate() {
        state = (
            ((state.0 << 7) ^ (state.1 >> 25)).wrapping_add(u32::from(byte)),
            (state.1 << 7) ^ (state.0 >> 25),
        );
        length += 1;
        if length == CHUNK_LENGTH || byte == b'\n' || position + 1 == data.len() {
            let hash = state.0.wrapping_add(state.1.wrapping_mul(0x61)) % HASH_BASE;
            chunks.push((hash, u64::from(length)));
            state = (0, 0);
            length = 0;
        }
    }
    chunks.sort_unstable();
    chunks.dedup_by(|chunk, kept| {
        let is_same = chunk.0 == kept.0;
        if is_same {
            kept.1 += chunk.1;
        }
        is_same
    });
    chunks
}

fn similarity(source: &Option<Content>, destination: &Option<Content>, minimum: u64) -> u64 {
    let (Some(source), Some(destination)) = (source, destination) else {
        return 0;
    };
    let size = source.size.max(destination.size);
    let difference = source.size.abs_diff(destination.size);
    if destination.size == 0 || size * (MAX_SCORE - minimum) < difference * MAX_SCORE {
        return 0;
    }
    let mut others = destination.chunks.iter().peekable();
    let copied: u64 = source
        .chunks
        .iter()
        .map(|&(hash, length)| {
            while others.next_if(|(other, _)| *other < hash).is_some() {}
            others
                .next_if(|(other, _)| *other == hash)
                .map_or(0, |(_, other_length)| length.min(*other_length))
        })
        .sum();
    copied * MAX_SCORE / size
}

fn pair_identical(deleted: &[File], added: &[File], sources: &mut [Option<usize>]) -> Vec<bool> {
    let mut is_used = vec![false; deleted.len()];
    let mut positions: HashMap<Id, Vec<usize>> = HashMap::new();
    for (position, file) in deleted.iter().enumerate() {
        positions.entry(file.id).or_default().push(position);
    }
    for (file, source) in added.iter().zip(sources) {
        let mut candidates = positions
            .get(&file.id)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&position| {
                let other = &deleted[position];
                !is_used[position]
                    && (other.mode == file.mode || (other.is_regular() && file.is_regular()))
            })
            .take(MAX_IDENTICAL_SOURCES);
        let first = candidates.next();
        *source = first
            .into_iter()
            .chain(candidates)
            .find(|&position| deleted[position].name() == file.name())
            .or(first);
        if let Some(position) = *source {
            is_used[position] = true;
        }
    }
    is_used
}

fn positions_of_unique_names<'a>(
    files: &'a [File],
    positions: &[usize],
) -> HashMap<&'a [u8], Option<usize>> {
    let mut names = HashMap::new();
    for (order, &position) in positions.iter().enumerate() {
        names
            .entry(files[position].name())
            .and_modify(|order| *order = None)
            .or_insert(Some(order));
    }
    names
}

fn is_worse(candidate: Option<&Candidate>, other: Option<&Candidate>) -> bool {
    match (candidate, other) {
        (None, other) => other.is_some(),
        (Some(_), None) => false,
        (Some(candidate), Some(other)) => {
            (candidate.score, candidate.has_same_name) < (other.score, other.has_same_name)
        }
    }
}

pub fn sources(deleted: &[File], added: &[File], store: &Store) -> Option<Vec<Option<usize>>> {
    let mut sources = vec![None; added.len()];
    let is_used = pair_identical(deleted, added, &mut sources);
    let left: Vec<usize> = (0..deleted.len())
        .filter(|&position| !is_used[position])
        .collect();
    let new: Vec<usize> = (0..added.len())
        .filter(|&position| sources[position].is_none())
        .collect();
    if left.is_empty() || new.is_empty() {
        return Some(sources);
    }
    if left.len() + new.len() > MAX_LOADED_FILES {
        return None;
    }
    let load = |files: &[File], positions: &[usize]| {
        positions
            .iter()
            .map(|&position| files[position].load(store))
            .collect::<Option<Vec<_>>>()
    };
    let left_contents = load(deleted, &left)?;
    let new_contents = load(added, &new)?;

    let mut is_left_used = vec![false; left.len()];
    let new_names = positions_of_unique_names(added, &new);
    for (name, source) in positions_of_unique_names(deleted, &left) {
        if let Some(source) = source
            && let Some(&Some(destination)) = new_names.get(name)
            && similarity(
                &left_contents[source],
                &new_contents[destination],
                MIN_SCORE_OF_SAME_NAME,
            ) >= MIN_SCORE_OF_SAME_NAME
        {
            is_left_used[source] = true;
            sources[new[destination]] = Some(left[source]);
        }
    }

    let mut candidates = Vec::new();
    for (destination, &new_position) in new.iter().enumerate() {
        if sources[new_position].is_some() {
            continue;
        }
        if !store.has_time() {
            return None;
        }
        let mut best: [Option<Candidate>; CANDIDATES] = Default::default();
        for (source, &left_position) in left.iter().enumerate() {
            if is_left_used[source] {
                continue;
            }
            let candidate = Some(Candidate {
                score: similarity(
                    &left_contents[source],
                    &new_contents[destination],
                    MIN_SCORE,
                ),
                has_same_name: deleted[left_position].name() == added[new_position].name(),
                source,
                destination,
            });
            let worst = (1..CANDIDATES).fold(0, |worst, position| {
                if is_worse(best[position].as_ref(), best[worst].as_ref()) {
                    position
                } else {
                    worst
                }
            });
            if is_worse(best[worst].as_ref(), candidate.as_ref()) {
                best[worst] = candidate;
            }
        }
        candidates.extend(best.into_iter().flatten());
    }
    candidates.sort_by_key(|candidate| Reverse((candidate.score, candidate.has_same_name)));
    for candidate in candidates
        .iter()
        .take_while(|candidate| candidate.score >= MIN_SCORE)
    {
        let source = &mut sources[new[candidate.destination]];
        if source.is_none() && !is_left_used[candidate.source] {
            *source = Some(left[candidate.source]);
            is_left_used[candidate.source] = true;
        }
    }
    Some(sources)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    use super::{File, sources};
    use crate::git_objects::{Store, parse_id};
    use crate::testing::{TempDir, git};

    fn text(seed: usize, lines: usize) -> String {
        (0..lines)
            .map(|line| format!("{} {}\n", seed * 1_000_003 + line * 7919, line * seed % 101))
            .collect()
    }

    fn repo(files: &[(String, String)]) -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        write(dir.path(), files)?;
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "x"]);
        for (name, _) in files {
            fs::remove_file(dir.path().join(name))?;
        }
        Ok(dir)
    }

    fn write(path: &Path, files: &[(String, String)]) -> io::Result<()> {
        for (name, content) in files {
            let path = path.join(name);
            fs::create_dir_all(path.parent().unwrap_or(&path))?;
            fs::write(path, content)?;
        }
        Ok(())
    }

    fn named(files: &[(&str, String)]) -> Vec<(String, String)> {
        files
            .iter()
            .map(|(name, content)| ((*name).to_owned(), content.clone()))
            .collect()
    }

    fn changes(path: &Path) -> (Vec<File>, Vec<File>) {
        let output = git(path, &["diff-index", "--cached", "--no-renames", "HEAD"]).stdout;
        let files = |mode: usize, status: &str| {
            output
                .lines()
                .filter_map(|line| {
                    let (fields, path) = line.split_once('\t')?;
                    let fields: Vec<&str> = fields.trim_start_matches(':').split(' ').collect();
                    (fields[4] == status).then_some(())?;
                    Some(File {
                        path: path.into(),
                        mode: u32::from_str_radix(fields[mode], 8).ok()?,
                        id: parse_id(fields[2 + mode].as_bytes())?,
                    })
                })
                .collect()
        };
        (files(0, "D"), files(1, "A"))
    }

    fn found(path: &Path) -> Option<Vec<String>> {
        let store = Store::open(path.join(".git/objects"))?;
        let (deleted, added) = changes(path);
        let name = |file: &File| String::from_utf8_lossy(&file.path).into_owned();
        Some(
            sources(&deleted, &added, &store)?
                .iter()
                .zip(&added)
                .filter_map(|(source, file)| {
                    Some(format!("{}\t{}", name(file), name(&deleted[(*source)?])))
                })
                .collect(),
        )
    }

    fn assert_matches_git(path: &Path, renames: usize) {
        git(path, &["add", "."]);
        let output = git(
            path,
            &["-c", "status.renameLimit=100", "status", "--porcelain=2"],
        )
        .stdout;
        let expected: Vec<String> = output
            .lines()
            .filter(|line| line.starts_with("2 R"))
            .filter_map(|line| line.splitn(10, ' ').nth(9))
            .map(str::to_owned)
            .collect();
        assert_eq!(expected.len(), renames);
        assert_eq!(found(path), Some(expected));
    }

    #[test]
    fn identical_files_are_paired() -> io::Result<()> {
        let dir = repo(&named(&[
            ("a/one", text(1, 5)),
            ("a/same", text(2, 5)),
            ("b/same", text(2, 5)),
            ("c/other", text(2, 5)),
            ("empty", String::new()),
            ("left", text(3, 5)),
        ]))?;
        write(
            dir.path(),
            &named(&[
                ("a/moved", text(1, 5)),
                ("n/other", text(2, 5)),
                ("n/same", text(2, 5)),
                ("n/third", text(2, 5)),
                ("n/unmatched", text(2, 5)),
                ("nothing", String::new()),
            ]),
        )?;
        assert_matches_git(dir.path(), 5);
        Ok(())
    }

    #[test]
    fn file_kinds_are_compared() -> io::Result<()> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        symlink("target", dir.path().join("link"))?;
        symlink("changed", dir.path().join("other"))?;
        fs::write(dir.path().join("file"), "content")?;
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "x"]);
        for name in ["link", "other", "file"] {
            fs::remove_file(dir.path().join(name))?;
        }
        symlink("target", dir.path().join("moved"))?;
        symlink("changed.", dir.path().join("similar"))?;
        fs::write(dir.path().join("plain"), "target")?;
        symlink("content", dir.path().join("zlink"))?;
        assert_matches_git(dir.path(), 1);
        Ok(())
    }

    #[test]
    fn similar_files_are_paired() -> io::Result<()> {
        let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
        let dir = repo(
            &names
                .iter()
                .enumerate()
                .map(|(seed, name)| (format!("old/{name}"), text(seed + 1, 40)))
                .collect::<Vec<_>>(),
        )?;
        let mixed = |first: usize, second: usize, lines: usize| {
            text(first, 40)
                .lines()
                .take(lines)
                .collect::<Vec<_>>()
                .join("\n")
                + &text(second, 40 - lines)
        };
        write(
            dir.path(),
            &named(&[
                ("new/a", mixed(1, 20, 35)),
                ("new/b", mixed(2, 21, 25)),
                ("new/c", mixed(4, 22, 36)),
                ("new/d", mixed(3, 23, 36)),
                ("new/x", mixed(5, 6, 22)),
                ("new/y", mixed(6, 5, 24)),
                ("new/z", mixed(7, 24, 15)),
                ("new/w", text(8, 40) + &text(30, 20) + "no newline"),
                ("new/v", text(8, 40) + &text(31, 60)),
            ]),
        )?;
        assert_matches_git(dir.path(), 7);
        Ok(())
    }

    #[test]
    fn many_similar_files_are_paired() -> io::Result<()> {
        let dir = repo(
            &(0..60)
                .map(|number| {
                    (
                        format!("old/{}/{}", number % 7, number % 40),
                        text(number % 23 + 1, 30) + &text(number + 100, 3 + number % 11),
                    )
                })
                .collect::<Vec<_>>(),
        )?;
        write(
            dir.path(),
            &(0..60)
                .map(|number| {
                    (
                        format!("new/{}/{}", number % 5, number % 45),
                        text(number % 19 + 1, 20 + number % 13)
                            + &text(number + 90, 4 + number % 9),
                    )
                })
                .collect::<Vec<_>>(),
        )?;
        git(dir.path(), &["add", "."]);
        let (deleted, added) = changes(dir.path());
        assert!(deleted.len() * added.len() < 10_000);
        let output = git(dir.path(), &["status", "--porcelain=2"]).stdout;
        assert_matches_git(
            dir.path(),
            output.lines().filter(|line| line.starts_with('2')).count(),
        );
        Ok(())
    }

    #[test]
    fn too_many_files_are_refused() -> io::Result<()> {
        let file = |folder: &str, seed: usize| {
            (format!("{folder}/{seed}"), text(seed % 90 + 1, 9) + "end\n")
        };
        let dir = repo(&(0..150).map(|seed| file("old", seed)).collect::<Vec<_>>())?;
        fs::create_dir(dir.path().join("new"))?;
        for seed in 101..150 {
            let (name, content) = file("new", seed);
            fs::write(dir.path().join(name), content + "changed\n")?;
        }
        assert_matches_git(dir.path(), 49);
        write(
            dir.path(),
            &(0..60)
                .map(|seed| (format!("more/x{seed}"), text(seed + 1, 9) + "end\nother\n"))
                .collect::<Vec<_>>(),
        )?;
        git(dir.path(), &["add", "."]);
        assert_eq!(found(dir.path()), None);
        Ok(())
    }

    #[test]
    fn unsupported_content_is_refused() -> io::Result<()> {
        let dir = repo(&named(&[
            ("a", text(1, 10)),
            ("b", "a\r\nb\r\n".to_owned()),
        ]))?;
        write(dir.path(), &named(&[("c", text(2, 10))]))?;
        git(dir.path(), &["add", "."]);
        assert_eq!(found(dir.path()), None);
        let (deleted, added) = changes(dir.path());
        let store = Store::open(dir.path().join("missing")).expect("a store");
        assert_eq!(sources(&deleted[..1], &added, &store), None);
        assert_eq!(sources(&deleted, &[], &store), Some(Vec::new()));
        assert_eq!(sources(&[], &added, &store), Some(vec![None]));
        Ok(())
    }
}
