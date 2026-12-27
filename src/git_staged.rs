use std::cmp::Ordering;

use haymdall::memchr;

use crate::files::MAX_PATH_LENGTH;
use crate::git_index::{CachedTree, Entry, Index};
use crate::git_objects::{EMPTY_BLOB, Id, Store, TreeEntry, tree_entries};
use crate::git_renames::{File, sources};

const MAX_CHANGES: usize = 50_000;
const FOLDER: u32 = 0o040_000;
const SUBMODULE: u32 = 0o160_000;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Staged {
    pub added: usize,
    pub deleted: usize,
    pub modified: usize,
    pub renamed: usize,
    pub type_changed: usize,
}

struct Comparison<'a> {
    store: &'a Store,
    added: Vec<File>,
    deleted: Vec<File>,
    modified: usize,
    type_changed: usize,
    has_new_conflict: bool,
}

struct Group<'a> {
    name: &'a [u8],
    is_folder: bool,
    entries: &'a [Entry<'a>],
}

fn first_group<'a>(entries: &'a [Entry<'a>], folder_length: usize) -> Option<Group<'a>> {
    let path = &*entries.first()?.name;
    let slash = memchr(b'/', &path[folder_length..]);
    let end = slash.map_or(path.len(), |slash| folder_length + slash);
    let count = entries.partition_point(|entry| {
        if slash.is_some() {
            entry.name.starts_with(&path[..=end])
        } else {
            *entry.name == *path
        }
    });
    Some(Group {
        name: &path[folder_length..end],
        is_folder: slash.is_some(),
        entries: &entries[..count],
    })
}

fn compare_names(item: &TreeEntry, group: &Group) -> Ordering {
    let suffix = |is_folder: bool| is_folder.then_some(&b'/');
    item.name
        .iter()
        .chain(suffix(item.mode == FOLDER))
        .cmp(group.name.iter().chain(suffix(group.is_folder)))
}

impl Comparison<'_> {
    fn compare_folder(
        &mut self,
        folder: &mut Vec<u8>,
        tree: &Id,
        entries: &[Entry<'_>],
        cached: Option<&CachedTree<'_>>,
    ) -> Option<()> {
        if cached.is_some_and(|cached| cached.id == Some(tree)) {
            return Some(());
        }
        if folder.len() > MAX_PATH_LENGTH || self.deleted.len() + self.added.len() > MAX_CHANGES {
            return None;
        }
        let data = self.store.tree(tree)?;
        let mut items = tree_entries(&data)?.into_iter().peekable();
        let mut rest = entries;
        loop {
            let group = first_group(rest, folder.len());
            let order = match (items.peek(), &group) {
                (None, None) => return Some(()),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(item), Some(group)) => compare_names(item, group),
            };
            let item = items.next_if(|_| order.is_le());
            let group = group.filter(|_| order.is_ge());
            rest = &rest[group.as_ref().map_or(0, |group| group.entries.len())..];
            match (item, group) {
                (Some(item), _) if item.mode == SUBMODULE => return None,
                (Some(item), group) if item.mode == FOLDER => {
                    let length = folder.len();
                    folder.extend_from_slice(item.name);
                    folder.push(b'/');
                    self.compare_folder(
                        folder,
                        item.id,
                        group.map_or(&[], |group| group.entries),
                        cached.and_then(|cached| {
                            cached.children.iter().find(|child| child.name == item.name)
                        }),
                    )?;
                    folder.truncate(length);
                }
                (Some(item), group) => {
                    self.compare_file(folder, &item, group.and_then(|group| group.entries.first()));
                }
                (None, group) => {
                    for entry in group.map_or(&[][..], |group| group.entries) {
                        self.add(entry);
                    }
                }
            }
        }
    }

    fn compare_file(&mut self, folder: &[u8], item: &TreeEntry, entry: Option<&Entry<'_>>) {
        match entry.filter(|entry| !entry.is_intent_to_add) {
            None => self.deleted.push(File {
                path: [folder, item.name].concat(),
                mode: item.mode,
                id: *item.id,
            }),
            Some(entry) if entry.stage > 0 => {}
            Some(entry) if entry.mode != item.mode => self.type_changed += 1,
            Some(entry) => self.modified += usize::from(entry.id != item.id),
        }
    }

    fn add(&mut self, entry: &Entry<'_>) {
        if entry.stage > 0 {
            self.has_new_conflict = true;
        } else if !entry.is_intent_to_add {
            self.added.push(File {
                path: entry.name.to_vec(),
                mode: entry.mode,
                id: *entry.id,
            });
        }
    }
}

pub fn compare(
    store: &Store,
    head: Option<&Id>,
    index: &Index<'_>,
    has_renames: bool,
) -> Option<Staged> {
    let mut comparison = Comparison {
        store,
        added: Vec::new(),
        deleted: Vec::new(),
        modified: 0,
        type_changed: 0,
        has_new_conflict: false,
    };
    if let Some(head) = head {
        comparison.compare_folder(
            &mut Vec::new(),
            &store.commit(head)?.tree,
            &index.entries,
            index.tree.as_ref(),
        )?;
    } else {
        for entry in &index.entries {
            comparison.add(entry);
        }
    }
    let Comparison { added, deleted, .. } = &comparison;
    let renamed = if !has_renames || deleted.is_empty() {
        0
    } else if comparison.has_new_conflict {
        return None;
    } else {
        sources(deleted, added, store)?
            .iter()
            .zip(added)
            .filter(|(source, file)| source.is_some() && file.id != EMPTY_BLOB)
            .count()
    };
    Some(Staged {
        added: added.len() - renamed,
        deleted: deleted.len() - renamed,
        modified: comparison.modified,
        renamed,
        type_changed: comparison.type_changed,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;

    use super::{Staged, compare};
    use crate::git_index::{Index, parse};
    use crate::git_objects::{Store, parse_id};
    use crate::testing::{TempDir, git};

    fn write(path: &Path, name: &str, content: &str) -> io::Result<()> {
        let path = path.join(name);
        fs::create_dir_all(path.parent().unwrap_or(&path))?;
        fs::write(path, content)
    }

    fn repo() -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        for name in [
            "a", "a.b", "a0", "b/a", "b/c/a", "b/c/b", "b/d/a", "c/a", "empty",
        ] {
            let content = if name == "empty" { "" } else { name };
            write(dir.path(), name, content)?;
        }
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "x"]);
        Ok(dir)
    }

    fn found(path: &Path, has_renames: bool) -> Option<Staged> {
        let content = fs::read(path.join(".git/index")).ok()?;
        let index = parse(&content)?;
        let head = git(path, &["rev-parse", "HEAD"]).stdout;
        let store = Store::open(path.join(".git/objects"))?;
        let head = parse_id(head.trim().as_bytes())?;
        let staged = compare(&store, Some(&head), &index, has_renames);
        let without_cache = Index {
            tree: None,
            ..parse(&content)?
        };
        assert_eq!(
            compare(&store, Some(&head), &without_cache, has_renames),
            staged
        );
        staged
    }

    fn assert_changes(path: &Path, arguments: &[&str], expected: &[&str]) {
        let output = git(
            path,
            &[&["diff-index", "--cached"], arguments, &["HEAD"]].concat(),
        );
        let changes: Vec<String> = output
            .stdout
            .lines()
            .map(|line| {
                let (fields, names) = line.split_once('\t').expect("a tab");
                let status = fields.rsplit(' ').next().unwrap_or_default();
                format!("{} {names}", &status[..1])
            })
            .collect();
        assert_eq!(changes, expected);
        let count = |status: &str| {
            changes
                .iter()
                .filter(|change| change.starts_with(status))
                .count()
        };
        let staged = found(path, arguments.contains(&"-M")).expect("staged changes");
        assert_eq!(
            (staged.added, staged.deleted, staged.renamed),
            (count("A"), count("D"), count("R"))
        );
        assert_eq!(
            staged.modified + staged.type_changed,
            count("M") + count("T")
        );
    }

    #[test]
    fn unchanged_index_has_no_changes() -> io::Result<()> {
        let dir = repo()?;
        assert_eq!(found(dir.path(), true), Some(Staged::default()));
        write(dir.path(), "a", "changed")?;
        git(dir.path(), &["add", "."]);
        write(dir.path(), "a", "a")?;
        git(dir.path(), &["add", "."]);
        assert_eq!(found(dir.path(), true), Some(Staged::default()));
        Ok(())
    }

    #[test]
    fn every_kind_of_change_is_found() -> io::Result<()> {
        let dir = repo()?;
        for name in ["0", "a.a", "b/b", "b/c/c", "b/e/a", "d/a", "z"] {
            write(dir.path(), name, &format!("new {name}"))?;
        }
        write(dir.path(), "b/c/a", "changed")?;
        fs::remove_file(dir.path().join("a.b"))?;
        fs::remove_dir_all(dir.path().join("b/d"))?;
        fs::remove_dir_all(dir.path().join("c"))?;
        git(dir.path(), &["add", "."]);
        assert_changes(
            dir.path(),
            &["-r"],
            &[
                "A 0", "A a.a", "D a.b", "A b/b", "M b/c/a", "A b/c/c", "D b/d/a", "A b/e/a",
                "D c/a", "A d/a", "A z",
            ],
        );
        Ok(())
    }

    #[test]
    fn files_and_folders_replace_each_other() -> io::Result<()> {
        let dir = repo()?;
        fs::remove_file(dir.path().join("a"))?;
        write(dir.path(), "a/x", "new")?;
        fs::remove_dir_all(dir.path().join("b"))?;
        write(dir.path(), "b", "other")?;
        git(dir.path(), &["add", "."]);
        assert_changes(
            dir.path(),
            &["-r"],
            &[
                "D a", "A a/x", "A b", "D b/a", "D b/c/a", "D b/c/b", "D b/d/a",
            ],
        );
        Ok(())
    }

    #[test]
    fn changed_modes_are_separate() -> io::Result<()> {
        let dir = repo()?;
        fs::set_permissions(dir.path().join("a"), fs::Permissions::from_mode(0o755))?;
        fs::remove_file(dir.path().join("b/a"))?;
        symlink("x", dir.path().join("b/a"))?;
        write(dir.path(), "c/a", "changed")?;
        git(dir.path(), &["add", "."]);
        assert_eq!(
            found(dir.path(), true),
            Some(Staged {
                modified: 1,
                type_changed: 2,
                ..Staged::default()
            })
        );
        Ok(())
    }

    #[test]
    fn renames_are_detected_on_request() -> io::Result<()> {
        let dir = repo()?;
        git(dir.path(), &["mv", "a", "b/moved"]);
        git(dir.path(), &["mv", "empty", "nothing"]);
        git(dir.path(), &["mv", "b/c", "folder"]);
        assert_changes(
            dir.path(),
            &["-r"],
            &[
                "D a",
                "D b/c/a",
                "D b/c/b",
                "A b/moved",
                "D empty",
                "A folder/a",
                "A folder/b",
                "A nothing",
            ],
        );
        assert_eq!(
            found(dir.path(), true),
            Some(Staged {
                added: 1,
                deleted: 1,
                renamed: 3,
                ..Staged::default()
            })
        );
        Ok(())
    }

    #[test]
    fn entries_that_will_be_added_are_absent() -> io::Result<()> {
        let dir = repo()?;
        write(dir.path(), "b/new", "new")?;
        git(dir.path(), &["rm", "--cached", "a"]);
        git(dir.path(), &["add", "-N", "a", "b/new"]);
        assert_eq!(
            found(dir.path(), true),
            Some(Staged {
                deleted: 1,
                ..Staged::default()
            })
        );
        Ok(())
    }

    #[test]
    fn conflicts_are_not_staged_changes() -> io::Result<()> {
        let dir = repo()?;
        let id = git(dir.path(), &["rev-parse", "HEAD:a"]).stdout;
        let conflict = |name: &str| {
            git(dir.path(), &["rm", "--cached", "--ignore-unmatch", name]);
            let lines: String = (1..=3)
                .map(|stage| format!("100644 {} {stage}\t{name}\n", id.trim()))
                .collect();
            write(dir.path(), "info", &lines)?;
            git(
                dir.path(),
                &[
                    "config",
                    "alias.info",
                    "!git update-index --index-info < info",
                ],
            );
            git(dir.path(), &["info"]);
            Ok::<_, io::Error>(())
        };
        conflict("a")?;
        assert_eq!(found(dir.path(), true), Some(Staged::default()));
        conflict("new")?;
        assert_eq!(found(dir.path(), true), Some(Staged::default()));
        git(dir.path(), &["rm", "--cached", "b/a"]);
        assert_eq!(found(dir.path(), true), None);
        assert_eq!(
            found(dir.path(), false),
            Some(Staged {
                deleted: 1,
                ..Staged::default()
            })
        );
        Ok(())
    }

    #[test]
    fn every_entry_is_new_without_a_commit() -> io::Result<()> {
        let dir = repo()?;
        write(dir.path(), "new", "new")?;
        git(dir.path(), &["add", "-N", "new"]);
        let content = fs::read(dir.path().join(".git/index"))?;
        let index = parse(&content).expect("an index");
        let store = Store::open(dir.path().join(".git/objects")).expect("a store");
        assert_eq!(
            compare(&store, None, &index, true),
            Some(Staged {
                added: 9,
                ..Staged::default()
            })
        );
        assert_eq!(compare(&store, Some(&[0; 20]), &index, true), None);
        Ok(())
    }

    #[test]
    fn submodules_are_refused() -> io::Result<()> {
        let dir = repo()?;
        let id = git(dir.path(), &["rev-parse", "HEAD"]).stdout;
        let entry = format!("160000,{},b/module", id.trim());
        git(
            dir.path(),
            &["update-index", "--add", "--cacheinfo", &entry],
        );
        git(dir.path(), &["commit", "-m", "y"]);
        git(dir.path(), &["rm", "--cached", "b/module"]);
        assert_eq!(found(dir.path(), true), None);
        Ok(())
    }

    #[test]
    fn deep_folders_are_refused() -> io::Result<()> {
        let dir = repo()?;
        let store = Store::open(dir.path().join(".git/objects")).expect("a store");
        let mut tree = git(dir.path(), &["rev-parse", "HEAD:b/d"]).stdout;
        for _ in 0..40 {
            let bytes = parse_id(tree.trim().as_bytes()).expect("an id");
            let name = "d".repeat(30);
            fs::write(
                dir.path().join("tree"),
                [format!("40000 {name}\0").as_bytes(), &bytes].concat(),
            )?;
            tree = git(dir.path(), &["hash-object", "-t", "tree", "-w", "tree"]).stdout;
        }
        let head = |tree: &str| {
            let commit = git(dir.path(), &["commit-tree", "-m", "x", tree.trim()]).stdout;
            parse_id(commit.trim().as_bytes())
        };
        let deleted = |tree: &str| {
            compare(&store, head(tree).as_ref(), &Index::default(), true)
                .map(|staged| staged.deleted)
        };
        assert_eq!(deleted(&tree), None);
        let nested = format!(
            "{}:{}",
            tree.trim(),
            ["d".repeat(30).as_str(); 10].join("/")
        );
        assert_eq!(deleted(&nested), Some(1));
        Ok(())
    }
}
