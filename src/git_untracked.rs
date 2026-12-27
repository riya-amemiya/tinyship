use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{self, FileType};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use runicode::{GT_M, general_category, gentype, nfc};

use crate::files::{MAX_PATH_LENGTH, read_bytes};
use crate::git::find_git_dir;
use crate::git_ignore::Rules;
use crate::git_index::Entry;
use crate::git_tracked::in_parallel;

const FOLDERS_PER_THREAD: usize = 6;

pub struct Scan<'a> {
    pub workdir: &'a Path,
    pub git_dir: &'a Path,
    pub entries: &'a [Entry<'a>],
    pub ignore_case: bool,
    pub has_composed_names: bool,
    pub lists_files: bool,
    pub deadline: Instant,
    pub folded_names: OnceLock<HashSet<Vec<u8>>>,
}

struct Folder<'a> {
    path: Vec<u8>,
    entries: &'a [Entry<'a>],
    rules: Arc<Rules>,
}

fn compose(name: Vec<u8>) -> Option<Vec<u8>> {
    let Ok(text) = str::from_utf8(&name) else {
        return Some(name);
    };
    let mut composed = String::with_capacity(text.len());
    for character in text.chars() {
        let is_mark = gentype(general_category(character.into())) == GT_M;
        if is_mark
            && !matches!(character, '\u{300}'..='\u{337}' | '\u{339}'..='\u{36f}' | '\u{3099}' | '\u{309a}')
        {
            return None;
        }
        let joined = composed
            .chars()
            .next_back()
            .and_then(|last| char::from_u32(runicode::compose(last.into(), character.into())?));
        if joined.is_some() {
            composed.pop();
        }
        composed.push(joined.unwrap_or(character));
    }
    (composed == nfc(text)).then(|| composed.into_bytes())
}

fn fold_names(entries: &[Entry]) -> HashSet<Vec<u8>> {
    let mut names = HashSet::with_capacity(entries.len());
    let mut previous = Vec::new();
    for entry in entries {
        let name = entry.name.to_ascii_lowercase();
        for (position, _) in name.iter().enumerate().filter(|(_, byte)| **byte == b'/') {
            let folder = &name[..=position];
            if !previous.starts_with(folder) {
                names.insert(folder.to_vec());
            }
        }
        names.insert(name.clone());
        previous = name;
    }
    names
}

impl<'a> Scan<'a> {
    pub fn count(&self, rules: Rules, limit: usize) -> Option<usize> {
        let mut folders = vec![Folder {
            path: Vec::new(),
            entries: self.entries,
            rules: Arc::new(rules),
        }];
        let mut count = 0;
        while !folders.is_empty() && count < limit {
            let parts = in_parallel(&folders, FOLDERS_PER_THREAD, |folders| {
                let mut inner = Vec::new();
                let mut count = 0;
                for folder in folders {
                    if count >= limit {
                        break;
                    }
                    count += self.count_folder(folder, limit - count, &mut inner)?;
                }
                Some((count, inner))
            })?;
            folders = Vec::new();
            for (part, inner) in parts {
                count += part;
                folders.extend(inner);
            }
        }
        Some(count.min(limit))
    }

    fn count_folder(
        &self,
        folder: &Folder<'a>,
        limit: usize,
        folders: &mut Vec<Folder<'a>>,
    ) -> Option<usize> {
        let path = self.workdir.join(OsStr::from_bytes(&folder.path));
        if path.as_os_str().len() > MAX_PATH_LENGTH || Instant::now() > self.deadline {
            return None;
        }
        let Ok(items) = fs::read_dir(&path) else {
            return Some(0);
        };
        let items: Vec<(Vec<u8>, FileType)> = items
            .flatten()
            .filter_map(|item| Some((item.file_name().into_vec(), item.file_type().ok()?)))
            .collect();
        let rules = items
            .iter()
            .any(|(name, kind)| kind.is_file() && name.eq_ignore_ascii_case(b".gitignore"))
            .then(|| read_bytes(&path.join(".gitignore")))
            .flatten()
            .map_or_else(
                || Arc::clone(&folder.rules),
                |content| {
                    let parent = Some(Arc::clone(&folder.rules));
                    Arc::new(Rules::new(
                        content,
                        folder.path.len(),
                        self.ignore_case,
                        parent,
                    ))
                },
            );
        let mut path = folder.path.clone();
        let mut count = 0;
        for (name, kind) in items {
            if count >= limit {
                break;
            }
            if name == b".git" || (self.ignore_case && name.eq_ignore_ascii_case(b".git")) {
                continue;
            }
            path.truncate(folder.path.len());
            path.extend(if self.has_composed_names && !name.is_ascii() {
                compose(name)?
            } else {
                name
            });
            count += self.count_item(&mut path, kind, folder.entries, &rules, folders)?;
        }
        Some(count)
    }

    fn count_item(
        &self,
        path: &mut Vec<u8>,
        kind: FileType,
        entries: &'a [Entry<'a>],
        rules: &Arc<Rules>,
        folders: &mut Vec<Folder<'a>>,
    ) -> Option<usize> {
        let start = entries.partition_point(|entry| *entry.name < **path);
        let is_indexed = entries
            .get(start)
            .is_some_and(|entry| *entry.name == **path);
        if !kind.is_dir() {
            let is_new = !is_indexed
                && !rules.is_ignored(path)?
                && (kind.is_file() || kind.is_symlink())
                && !self.is_indexed_in_another_case(path);
            return Some(usize::from(is_new));
        }
        path.push(0);
        if rules.is_ignored(path)? {
            return Some(0);
        }
        path.pop();
        path.push(b'/');
        let start = entries.partition_point(|entry| *entry.name < **path);
        let inner = &entries[start..];
        let inner = &inner[..inner.partition_point(|entry| entry.name.starts_with(path))];
        let is_tracked = !inner.is_empty() || self.is_indexed_in_another_case(path);
        if !is_tracked && self.is_repository(path)? {
            return Some(usize::from(!is_indexed));
        }
        let folder = Folder {
            path: path.clone(),
            entries: inner,
            rules: Arc::clone(rules),
        };
        if is_tracked || self.lists_files {
            folders.push(folder);
            Some(0)
        } else if is_indexed {
            Some(0)
        } else {
            self.count_folder(&folder, 1, folders)
        }
    }

    fn is_indexed_in_another_case(&self, path: &[u8]) -> bool {
        self.ignore_case
            && self
                .folded_names
                .get_or_init(|| fold_names(self.entries))
                .contains(&path.to_ascii_lowercase())
    }

    fn is_repository(&self, folder: &[u8]) -> Option<bool> {
        let link = self.workdir.join(OsStr::from_bytes(folder)).join(".git");
        if link.symlink_metadata().is_err() {
            return Some(false);
        }
        (find_git_dir(&link)? != self.git_dir).then_some(true)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::io;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;
    use std::process::Command;
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use super::{Scan, compose};
    use crate::files::MAX_PATH_LENGTH;
    use crate::git_ignore::Rules;
    use crate::git_index;
    use crate::testing::{TempDir, git};

    fn repo(files: &[&str]) -> io::Result<TempDir> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        create(dir.path(), files)?;
        git(dir.path(), &["add", "."]);
        Ok(dir)
    }

    fn create(path: &Path, files: &[&str]) -> io::Result<()> {
        for name in files {
            let path = path.join(name);
            fs::create_dir_all(path.parent().unwrap_or(&path))?;
            fs::write(path, "x")?;
        }
        Ok(())
    }

    fn found_with(path: &Path, limit: usize, change: impl FnOnce(&mut Scan)) -> Option<usize> {
        found_beside(&path.join(".git"), path, limit, change)
    }

    fn found_beside(
        git_dir: &Path,
        path: &Path,
        limit: usize,
        change: impl FnOnce(&mut Scan),
    ) -> Option<usize> {
        let content = fs::read(path.join(".git/index")).unwrap_or_default();
        let index = git_index::parse(&content).unwrap_or_default();
        let excluded = fs::read(path.join(".git/info/exclude")).unwrap_or_default();
        let setting = |name| git(path, &["config", "--default", "false", name]).stdout == "true\n";
        let mut scan = Scan {
            workdir: path,
            git_dir,
            entries: &index.entries,
            ignore_case: setting("core.ignoreCase"),
            has_composed_names: setting("core.precomposeUnicode"),
            lists_files: true,
            deadline: Instant::now() + Duration::from_secs(60),
            folded_names: OnceLock::new(),
        };
        change(&mut scan);
        let rules = Rules::new(excluded, 0, scan.ignore_case, None);
        scan.count(rules, limit)
    }

    fn assert_untracked(path: &Path, folders: &[&str], files: &[&str]) {
        for (mode, expected) in [("normal", folders), ("all", files)] {
            let option = format!("--untracked-files={mode}");
            let output = git(path, &["status", "--porcelain=2", &option]).stdout;
            let names: Vec<&str> = output
                .lines()
                .filter_map(|line| line.strip_prefix("? "))
                .collect();
            assert_eq!(names, expected, "{mode}");
            let found = found_with(path, usize::MAX, |scan| scan.lists_files = mode == "all");
            assert_eq!(found, Some(expected.len()), "{mode}");
            let limited = found_with(path, 1, |scan| scan.lists_files = mode == "all");
            assert_eq!(limited, Some(expected.len().min(1)), "{mode}");
        }
    }

    #[test]
    fn new_files_and_folders_are_counted() -> io::Result<()> {
        let dir = repo(&["a", "folder/a", "folder/inner/a", "z"])?;
        assert_untracked(dir.path(), &[], &[]);
        create(
            dir.path(),
            &[
                "b",
                "folder/b",
                "folder/inner/b",
                "folder/new/a",
                "folder/new/deep/a",
                "folder0",
                "other/a",
                "other/b",
            ],
        )?;
        fs::create_dir_all(dir.path().join("empty/folder"))?;
        symlink("folder", dir.path().join("link"))?;
        assert_untracked(
            dir.path(),
            &[
                "b",
                "folder/b",
                "folder/inner/b",
                "folder/new/",
                "folder0",
                "link",
                "other/",
            ],
            &[
                "b",
                "folder/b",
                "folder/inner/b",
                "folder/new/a",
                "folder/new/deep/a",
                "folder0",
                "link",
                "other/a",
                "other/b",
            ],
        );
        Ok(())
    }

    #[test]
    fn many_folders_are_counted() -> io::Result<()> {
        fn borrow(names: &[String]) -> Vec<&str> {
            names.iter().map(String::as_str).collect()
        }
        let names = |suffix: &str, step| -> Vec<String> {
            (100..300)
                .step_by(step)
                .map(|number| format!("folder/{number}/{suffix}"))
                .collect()
        };
        let dir = repo(&borrow(&names("a", 1)))?;
        create(dir.path(), &borrow(&names("b", 7)))?;
        create(dir.path(), &borrow(&names("new/a", 11)))?;
        let mut folders = [names("b", 7), names("new/", 11)].concat();
        let mut files = [names("b", 7), names("new/a", 11)].concat();
        folders.sort();
        files.sort();
        assert_untracked(dir.path(), &borrow(&folders), &borrow(&files));
        Ok(())
    }

    #[test]
    fn ignored_files_are_skipped() -> io::Result<()> {
        let dir = repo(&["folder/a", "folder/kept/a", "ignored/a"])?;
        fs::write(dir.path().join(".git/info/exclude"), "excluded\n*.tmp\n")?;
        fs::write(
            dir.path().join(".gitignore"),
            ".gitignore\nignored\n/build/\n*.log\n!folder/**/*.tmp\n",
        )?;
        create(
            dir.path(),
            &[
                "build/a",
                "excluded",
                "folder/a.log",
                "folder/a.tmp",
                "folder/kept/a.log",
                "folder/kept/b.log",
                "folder/kept/build/a",
                "ignored/b",
                "logs/a.log",
                "logs/b.log",
                "mixed/a",
                "mixed/a.log",
                "x.tmp",
            ],
        )?;
        fs::write(dir.path().join("folder/kept/.gitignore"), "!a.log\n")?;
        assert_untracked(
            dir.path(),
            &[
                "folder/a.tmp",
                "folder/kept/a.log",
                "folder/kept/build/",
                "mixed/",
            ],
            &[
                "folder/a.tmp",
                "folder/kept/a.log",
                "folder/kept/build/a",
                "mixed/a",
            ],
        );
        fs::rename(
            dir.path().join(".gitignore"),
            dir.path().join("folder/rules"),
        )?;
        symlink("folder/rules", dir.path().join(".gitignore"))?;
        fs::remove_dir_all(dir.path().join("folder"))?;
        assert_untracked(
            dir.path(),
            &[".gitignore", "build/", "ignored/b", "logs/", "mixed/"],
            &[
                ".gitignore",
                "build/a",
                "ignored/b",
                "logs/a.log",
                "logs/b.log",
                "mixed/a",
                "mixed/a.log",
            ],
        );
        fs::remove_file(dir.path().join(".gitignore"))?;
        fs::write(dir.path().join(".gitignore"), "a\0b")?;
        assert_eq!(found_with(dir.path(), 1, |_| {}), None);
        Ok(())
    }

    #[test]
    fn repositories_are_not_entered() -> io::Result<()> {
        let dir = repo(&["a", "folder/a"])?;
        create(dir.path(), &["folder/other/deep/a", "linked/a", "x/.git"])?;
        for name in ["empty", "folder/other/deep"] {
            fs::create_dir_all(dir.path().join(name))?;
            git(&dir.path().join(name), &["init"]);
        }
        fs::write(
            dir.path().join("linked/.git"),
            "gitdir: ../folder/other/deep/.git\n",
        )?;
        assert_eq!(found_with(dir.path(), 9, |_| {}), None);
        fs::remove_file(dir.path().join("x/.git"))?;
        assert_untracked(
            dir.path(),
            &["empty/", "folder/other/", "linked/"],
            &["empty/", "folder/other/deep/", "linked/"],
        );
        let own = dir.path().join("empty/.git");
        assert_eq!(found_beside(&own, dir.path(), 9, |_| {}), None);
        fs::write(own.join("HEAD"), "damaged")?;
        assert_eq!(found_with(dir.path(), 9, |_| {}), None);
        Ok(())
    }

    #[test]
    fn replaced_files_and_folders_are_counted() -> io::Result<()> {
        let dir = repo(&["a", "b", "folder/a", "other/a"])?;
        for name in ["a", "b"] {
            fs::remove_file(dir.path().join(name))?;
        }
        for name in ["folder", "other"] {
            fs::remove_dir_all(dir.path().join(name))?;
        }
        create(dir.path(), &["a/x", "a/y", "folder"])?;
        fs::create_dir(dir.path().join("b"))?;
        git(&dir.path().join("b"), &["init"]);
        symlink("a", dir.path().join("other"))?;
        assert_untracked(
            dir.path(),
            &["folder", "other"],
            &["a/x", "a/y", "folder", "other"],
        );
        Ok(())
    }

    #[test]
    fn unusual_items_are_skipped() -> io::Result<()> {
        let dir = repo(&["a"])?;
        create(dir.path(), &["closed/a", "pipes/.git/a", "deep/.GIT/a"])?;
        fs::remove_dir_all(dir.path().join("pipes"))?;
        fs::create_dir(dir.path().join("pipes"))?;
        Command::new("mkfifo")
            .arg(dir.path().join("pipes/pipe"))
            .status()?;
        let closed = dir.path().join("closed");
        fs::set_permissions(&closed, Permissions::from_mode(0o000))?;
        git(dir.path(), &["config", "core.ignoreCase", "true"]);
        let found = found_with(dir.path(), 9, |_| {});
        let output = git(
            dir.path(),
            &["status", "--porcelain=2", "--untracked-files=all"],
        );
        fs::set_permissions(&closed, Permissions::from_mode(0o755))?;
        assert_eq!(output.stdout.matches("\n? ").count(), 0);
        let is_case_sensitive = !dir.path().join("deep/.git").exists();
        assert_eq!(found, is_case_sensitive.then_some(0));
        fs::remove_dir_all(dir.path().join("deep"))?;
        fs::set_permissions(&closed, Permissions::from_mode(0o000))?;
        let found = found_with(dir.path(), 9, |_| {});
        fs::set_permissions(&closed, Permissions::from_mode(0o755))?;
        assert_eq!(found, Some(0));
        Ok(())
    }

    #[test]
    fn case_is_ignored_on_request() -> io::Result<()> {
        let dir = repo(&["Folder/Inner/a", "Name", "Other/Name", "same"])?;
        for (from, to) in [
            ("Folder", "folder"),
            ("Name", "name"),
            ("Other/Name", "Other/nAME"),
        ] {
            fs::rename(dir.path().join(from), dir.path().join(to))?;
        }
        create(dir.path(), &["folder/Inner/b", "New"])?;
        git(dir.path(), &["config", "core.ignoreCase", "true"]);
        assert_untracked(
            dir.path(),
            &["New", "folder/Inner/b"],
            &["New", "folder/Inner/b"],
        );
        git(dir.path(), &["config", "core.ignoreCase", "false"]);
        assert_untracked(
            dir.path(),
            &["New", "Other/nAME", "folder/", "name"],
            &[
                "New",
                "Other/nAME",
                "folder/Inner/a",
                "folder/Inner/b",
                "name",
            ],
        );
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn names_are_composed_like_git() -> io::Result<()> {
        let decomposed: Vec<String> = (0xc0..0x2000_u32)
            .chain(0x3040..0x3100)
            .chain((0xac00..0xd7a4).step_by(97))
            .filter_map(|code| {
                let parts = runicode::decompose(code)?;
                let text: String = parts
                    .as_slice()
                    .iter()
                    .copied()
                    .filter_map(char::from_u32)
                    .collect();
                Some(format!("{code:05x}-{text}"))
            })
            .filter(|name| compose(name.clone().into_bytes()).is_some())
            .collect();
        assert!(decomposed.len() > 900, "{}", decomposed.len());
        let names: Vec<&str> = decomposed.iter().map(String::as_str).collect();
        let dir = repo(&[])?;
        create(dir.path(), &names)?;
        git(dir.path(), &["config", "core.precomposeUnicode", "true"]);
        let output = git(
            dir.path(),
            &["-c", "core.quotePath=false", "status", "--porcelain=2"],
        );
        let listed: Vec<Vec<u8>> = output
            .stdout
            .lines()
            .filter_map(|line| {
                Some(
                    line.strip_prefix("? ")?
                        .trim_matches('"')
                        .as_bytes()
                        .to_vec(),
                )
            })
            .collect();
        let mut composed: Vec<Vec<u8>> = names
            .iter()
            .filter_map(|name| compose(name.as_bytes().to_vec()))
            .collect();
        composed.sort();
        assert_eq!(listed, composed);
        assert_eq!(found_with(dir.path(), 9999, |_| {}), Some(names.len()));
        git(dir.path(), &["add", "."]);
        assert_eq!(found_with(dir.path(), 9999, |_| {}), Some(0));
        let changed = names
            .iter()
            .filter(|name| composed.binary_search(&name.as_bytes().to_vec()).is_err())
            .count();
        assert_eq!(
            found_with(dir.path(), 9999, |scan| scan.has_composed_names = false),
            Some(changed)
        );
        Ok(())
    }

    #[test]
    fn unclear_names_are_not_composed() {
        for (name, expected) in [
            ("a", Some("a")),
            ("e\u{301}", Some("\u{e9}")),
            ("\u{e9}", Some("\u{e9}")),
            ("e\u{323}\u{302}", Some("\u{1ec7}")),
            ("e\u{302}\u{323}", None),
            ("\u{304b}\u{3099}", Some("\u{304c}")),
            ("\u{1112}\u{1161}\u{11ab}", Some("\u{d55c}")),
            ("\u{2026}\u{65e5}", Some("\u{2026}\u{65e5}")),
            ("=\u{338}", None),
            ("\u{2126}", None),
            ("\u{f900}", None),
            ("\u{915}\u{93c}", None),
        ] {
            assert_eq!(
                compose(name.as_bytes().to_vec()),
                expected.map(|name| name.as_bytes().to_vec()),
                "{name}"
            );
        }
        assert_eq!(compose(vec![0xff]), Some(vec![0xff]));
    }

    #[test]
    fn expensive_folders_are_refused() -> io::Result<()> {
        let dir = repo(&["a"])?;
        assert_eq!(
            found_with(dir.path(), 9, |scan| {
                scan.deadline = Instant::now() - Duration::from_secs(1);
            }),
            None
        );
        let mut path = dir.path().to_path_buf();
        while path.as_os_str().len() < MAX_PATH_LENGTH {
            assert_eq!(found_with(dir.path(), 9, |_| {}), Some(0), "{path:?}");
            path.push("d".repeat(20));
            fs::create_dir(&path)?;
        }
        assert_eq!(found_with(dir.path(), 9, |_| {}), None);
        Ok(())
    }
}
