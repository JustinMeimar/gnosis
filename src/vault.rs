use crate::Fallible;
use crate::data_file::DataFile;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const GNOSIS_DIR: &str = ".gnosis";

/// The user's notes directory. Gnosis keeps its own bookkeeping
/// under `.gnosis/`: one state file per plugin and `runs.json`.
pub struct Vault {
    root: PathBuf,
}

impl Vault {
    pub fn new(root: PathBuf) -> Vault {
        Vault { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn state_file(&self, plugin: &str) -> DataFile {
        DataFile::new(
            self.root
                .join(GNOSIS_DIR)
                .join("state")
                .join(format!("{plugin}.json")),
        )
    }

    pub fn runs_file(&self) -> DataFile {
        DataFile::new(self.root.join(GNOSIS_DIR).join("runs.json"))
    }

    pub fn create_new_files(
        &self,
        files: BTreeMap<VaultPath, String>,
    ) -> Fallible<()> {
        for (path, text) in files {
            DataFile::new(path.under(&self.root)).create_new(&text)?;
        }
        Ok(())
    }
}

/// A path relative to the vault root that a plugin may name.
/// Parsing rejects absolute paths, `..`, and hidden components, so
/// holding one means the path stays inside the vault.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct VaultPath(PathBuf);

impl VaultPath {
    pub fn parse(text: &str) -> io::Result<VaultPath> {
        let mut clean = PathBuf::new();
        for component in Path::new(text).components() {
            match component {
                Component::Normal(part)
                    if !part.to_string_lossy().starts_with('.') =>
                {
                    clean.push(part)
                }
                Component::CurDir => {}
                _ => return Err(Self::denied(text)),
            }
        }
        match clean.as_os_str().is_empty() {
            true => Err(Self::denied(text)),
            false => Ok(VaultPath(clean)),
        }
    }

    pub fn under(&self, root: &Path) -> PathBuf {
        root.join(&self.0)
    }

    fn starts_with(&self, dir: &VaultPath) -> bool {
        self.0.starts_with(&dir.0)
    }

    fn denied(path: impl fmt::Display) -> io::Error {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("outside scope: {path}"),
        )
    }
}

impl fmt::Display for VaultPath {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0.to_string_lossy().replace('\\', "/"))
    }
}

/// What `g.files.stat` reports: modification time in Unix
/// seconds and size in bytes.
#[derive(Serialize)]
pub struct FileStat {
    modified: u64,
    size: u64,
}

pub struct FileAccess {
    root: PathBuf,
    creatable_dir: Option<VaultPath>,
}

impl FileAccess {
    pub fn new(root: PathBuf, creatable_dir: Option<VaultPath>) -> FileAccess {
        FileAccess {
            root,
            creatable_dir,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn read(&self, path: &VaultPath) -> io::Result<String> {
        std::fs::read_to_string(self.existing(path)?)
    }

    pub fn stat(&self, path: &VaultPath) -> io::Result<FileStat> {
        let metadata = std::fs::metadata(self.existing(path)?)?;
        let modified = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |age| age.as_secs());
        Ok(FileStat {
            modified,
            size: metadata.len(),
        })
    }

    pub fn existing(&self, path: &VaultPath) -> io::Result<PathBuf> {
        let target = path.under(&self.root).canonicalize()?;
        match target.starts_with(self.root.canonicalize()?) {
            true => Ok(target),
            false => Err(VaultPath::denied(path)),
        }
    }

    pub fn is_creatable(&self, path: &VaultPath) -> io::Result<bool> {
        if !self
            .creatable_dir
            .as_ref()
            .is_some_and(|dir| path.starts_with(dir))
        {
            return Err(VaultPath::denied(path));
        }
        let target = path.under(&self.root);
        if target.symlink_metadata().is_ok() {
            return Ok(false);
        }
        let ancestor = target
            .ancestors()
            .find(|a| a.exists())
            .ok_or_else(|| VaultPath::denied(path))?;
        match ancestor
            .canonicalize()?
            .starts_with(self.root.canonicalize()?)
        {
            true => Ok(true),
            false => Err(VaultPath::denied(path)),
        }
    }

    pub fn list(&self) -> io::Result<Vec<VaultPath>> {
        let mut found = Vec::new();
        let mut pending = vec![self.root.clone()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    pending.push(entry.path());
                } else if kind.is_file()
                    && let Ok(relative) = entry.path().strip_prefix(&self.root)
                {
                    found.push(VaultPath(relative.to_path_buf()));
                }
            }
        }
        Ok(found)
    }
}
