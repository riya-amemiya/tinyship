use std::collections::HashSet;
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const MAX_FILE_SIZE: u64 = 100 * 1024 * 1024;
pub const MAX_PATH_LENGTH: usize = 1000;

#[cfg(target_os = "macos")]
const O_NONBLOCK: i32 = 0x4;
#[cfg(not(target_os = "macos"))]
const O_NONBLOCK: i32 = 0o4000;

pub struct DirContents {
    files: HashSet<PathBuf>,
    file_names: HashSet<String>,
    folders: HashSet<PathBuf>,
    extensions: HashSet<String>,
}

pub struct TempDir {
    path: PathBuf,
}

impl DirContents {
    pub fn scan(base: &Path, timeout: Duration, follow_symlinks: bool) -> Option<Self> {
        let start = Instant::now();
        let mut contents = Self {
            files: HashSet::new(),
            file_names: HashSet::new(),
            folders: HashSet::new(),
            extensions: HashSet::new(),
        };
        for entry in fs::read_dir(base).ok()?.flatten() {
            let is_folder = entry.file_type().is_ok_and(|kind| {
                kind.is_dir() || (follow_symlinks && kind.is_symlink() && entry.path().is_dir())
            });
            contents.add(entry.file_name().into(), is_folder);
            if start.elapsed() > timeout {
                break;
            }
        }
        Some(contents)
    }

    fn add(&mut self, path: PathBuf, is_folder: bool) {
        if is_folder {
            self.folders.insert(path);
            return;
        }
        let name = path.to_string_lossy().into_owned();
        if !name.starts_with('.') {
            if let Some((_, extension)) = name.split_once('.') {
                self.extensions.insert(extension.to_owned());
            }
            if let Some((_, extension)) = name.rsplit_once('.') {
                self.extensions.insert(extension.to_owned());
            }
        }
        self.file_names.insert(name);
        self.files.insert(path);
    }

    pub fn files(&self) -> impl Iterator<Item = &PathBuf> {
        self.files.iter()
    }

    pub fn has_file(&self, path: &str) -> bool {
        self.files.contains(Path::new(path))
    }

    pub fn has_file_name(&self, name: &str) -> bool {
        self.file_names.contains(name)
    }

    pub fn has_folder(&self, path: &str) -> bool {
        self.folders.contains(Path::new(path))
    }

    pub fn has_extension(&self, extension: &str) -> bool {
        self.extensions.contains(extension)
    }

    pub fn matches(&self, files: &[&str], extensions: &[&str], folders: &[&str]) -> bool {
        let any = |is_negated: bool| {
            let select = |name: &&str| match name.strip_prefix('!') {
                Some(_) if !is_negated => None,
                None if is_negated => None,
                stripped => Some(stripped.unwrap_or(name).to_owned()),
            };
            extensions
                .iter()
                .filter_map(select)
                .any(|name| self.has_extension(&name))
                || files
                    .iter()
                    .filter_map(select)
                    .any(|name| self.has_file_name(&name))
                || folders
                    .iter()
                    .filter_map(select)
                    .any(|name| self.has_folder(&name))
        };
        !any(true) && any(false)
    }
}

pub fn find_in_ancestors(start: &Path, files: &[&str], folders: &[&str]) -> Option<PathBuf> {
    let device = |path: &Path| path.metadata().ok().map(|metadata| metadata.dev());
    let start_device = device(start);
    start
        .ancestors()
        .take_while(|directory| device(directory) == start_device)
        .find(|directory| {
            files.iter().any(|file| directory.join(file).is_file())
                || folders.iter().any(|folder| directory.join(folder).is_dir())
        })
        .map(Path::to_path_buf)
}

pub fn open_file(path: &Path) -> Option<(File, Metadata)> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    metadata.is_file().then_some((file, metadata))
}

pub fn read_bytes(path: &Path) -> Option<Vec<u8>> {
    let (file, metadata) = open_file(path)?;
    if metadata.len() > MAX_FILE_SIZE {
        return None;
    }
    let mut content = Vec::with_capacity(metadata.len() as usize + 1);
    let length = file
        .take(MAX_FILE_SIZE + 1)
        .read_to_end(&mut content)
        .ok()?;
    (length as u64 <= MAX_FILE_SIZE).then_some(content)
}

pub fn read_file(path: &Path) -> Option<String> {
    String::from_utf8(read_bytes(path)?).ok()
}

impl TempDir {
    pub fn new() -> std::io::Result<Self> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let nanoseconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().canonicalize()?.join(format!(
            "tinyship-{}-{nanoseconds}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.path).ok();
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io;
    use std::os::unix::fs::symlink;
    use std::path::Path;
    use std::time::Duration;

    use super::{
        DirContents, MAX_FILE_SIZE, TempDir, find_in_ancestors, open_file, read_bytes, read_file,
    };

    fn scan(path: &Path, follow_symlinks: bool) -> io::Result<DirContents> {
        DirContents::scan(path, Duration::from_secs(30), follow_symlinks)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    #[test]
    fn missing_folder_has_no_contents() {
        assert!(
            DirContents::scan(
                Path::new("/nonexistent/tinyship"),
                Duration::from_secs(1),
                true
            )
            .is_none()
        );
    }

    #[test]
    fn files_and_folders_are_separate() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("a.txt"))?;
        fs::create_dir(dir.path().join("b.d"))?;
        let contents = scan(dir.path(), true)?;
        assert!(contents.has_file("a.txt") && contents.has_file_name("a.txt"));
        assert!(!contents.has_file("b.d") && contents.has_folder("b.d"));
        assert!(!contents.has_extension("d"));
        assert_eq!(contents.files().count(), 1);
        Ok(())
    }

    #[test]
    fn both_extensions_are_found() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("a.tar.gz"))?;
        File::create(dir.path().join(".hidden.js"))?;
        let contents = scan(dir.path(), true)?;
        assert!(contents.has_extension("tar.gz") && contents.has_extension("gz"));
        assert!(!contents.has_extension("js") && !contents.has_extension("tar"));
        Ok(())
    }

    #[test]
    fn symlinks_are_followed_on_request() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join("folder"))?;
        symlink(dir.path().join("folder"), dir.path().join("link"))?;
        assert!(scan(dir.path(), true)?.has_folder("link"));
        assert!(scan(dir.path(), false)?.has_file("link"));
        Ok(())
    }

    #[test]
    fn any_criterion_matches() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("a.js"))?;
        fs::create_dir(dir.path().join("b"))?;
        let contents = scan(dir.path(), true)?;
        assert!(contents.matches(&["a.js"], &[], &[]));
        assert!(contents.matches(&["x"], &["js"], &[]));
        assert!(contents.matches(&[], &["x"], &["b"]));
        assert!(!contents.matches(&["b"], &["x"], &["a.js"]));
        assert!(!contents.matches(&[], &[], &[]));
        Ok(())
    }

    #[test]
    fn negated_criterion_prevents_a_match() -> io::Result<()> {
        let dir = TempDir::new()?;
        File::create(dir.path().join("a.js"))?;
        fs::create_dir(dir.path().join("b"))?;
        let contents = scan(dir.path(), true)?;
        assert!(!contents.matches(&["a.js", "!a.js"], &[], &[]));
        assert!(!contents.matches(&["a.js"], &["!js"], &[]));
        assert!(!contents.matches(&["a.js"], &[], &["!b"]));
        assert!(contents.matches(&["a.js", "!x"], &["!x"], &["!x"]));
        assert!(!contents.matches(&["!x"], &[], &[]));
        Ok(())
    }

    #[test]
    fn nearest_ancestor_is_found() -> io::Result<()> {
        let dir = TempDir::new()?;
        let nested = dir.path().join("a/b/c");
        fs::create_dir_all(&nested)?;
        File::create(dir.path().join("a/marker"))?;
        fs::create_dir(dir.path().join("folder"))?;
        assert_eq!(
            find_in_ancestors(&nested, &["marker"], &["folder"]),
            Some(dir.path().join("a"))
        );
        assert_eq!(
            find_in_ancestors(&nested, &["folder"], &["folder"]),
            Some(dir.path().to_path_buf())
        );
        assert_eq!(find_in_ancestors(&nested, &["tinyship-missing"], &[]), None);
        Ok(())
    }

    #[test]
    fn only_unicode_files_are_read() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::write(dir.path().join("a"), "text")?;
        fs::write(dir.path().join("b"), [0xff])?;
        assert_eq!(read_file(&dir.path().join("a")).as_deref(), Some("text"));
        assert_eq!(read_file(&dir.path().join("b")), None);
        assert_eq!(read_file(&dir.path().join("c")), None);
        assert_eq!(read_file(dir.path()), None);
        Ok(())
    }

    #[test]
    fn bytes_are_read_from_ordinary_files() -> io::Result<()> {
        let dir = TempDir::new()?;
        fs::write(dir.path().join("a"), [0xff, 0])?;
        assert_eq!(read_bytes(&dir.path().join("a")), Some(vec![0xff, 0]));
        assert_eq!(read_bytes(&dir.path().join("b")), None);
        assert_eq!(read_bytes(dir.path()), None);
        Ok(())
    }

    #[test]
    fn large_files_are_opened_but_not_read() -> io::Result<()> {
        let dir = TempDir::new()?;
        let path = dir.path().join("a");
        File::create(&path)?.set_len(MAX_FILE_SIZE + 1)?;
        assert_eq!(
            open_file(&path).map(|(_, metadata)| metadata.len()),
            Some(MAX_FILE_SIZE + 1)
        );
        assert_eq!(read_bytes(&path), None);
        Ok(())
    }

    #[test]
    fn temporary_folder_is_removed() -> io::Result<()> {
        let dir = TempDir::new()?;
        let path = dir.path().to_path_buf();
        assert!(path.is_dir());
        drop(dir);
        assert!(!path.exists());
        Ok(())
    }
}
