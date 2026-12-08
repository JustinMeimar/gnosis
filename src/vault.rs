use crate::Fallible;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::{DirEntry, WalkDir};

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

    pub fn state_file(&self, plugin: &str) -> PathBuf {
        self.root
            .join(GNOSIS_DIR)
            .join("state")
            .join(format!("{plugin}.json"))
    }

    pub fn runs_file(&self) -> PathBuf {
        self.root.join(GNOSIS_DIR).join("runs.json")
    }

    pub fn create_new_files(
        &self,
        files: BTreeMap<VaultPath, String>,
    ) -> Fallible<()> {
        for (path, text) in files {
            create_new(&path.under(&self.root), &text)?;
        }
        Ok(())
    }
}

/// A path relative to the vault root that a plugin may name.
/// Parsing rejects absolute paths, `..`, and hidden components, so
/// holding one means the path stays inside the vault.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct VaultPath(PathBuf);

impl TryFrom<String> for VaultPath {
    type Error = io::Error;

    fn try_from(text: String) -> io::Result<Self> {
        let mut clean = PathBuf::new();
        for component in Path::new(&text).components() {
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
}

impl VaultPath {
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

    pub fn list(&self) -> io::Result<BTreeSet<VaultPath>> {
        let visible = |entry: &DirEntry| {
            !entry.file_name().to_string_lossy().starts_with('.')
        };
        let mut found = BTreeSet::new();
        for entry in WalkDir::new(&self.root)
            .min_depth(1)
            .into_iter()
            .filter_entry(visible)
        {
            let entry = entry?;
            if entry.file_type().is_file()
                && let Ok(relative) = entry.path().strip_prefix(&self.root)
            {
                found.insert(VaultPath(relative.to_path_buf()));
            }
        }
        Ok(found)
    }
}

pub fn read_text(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn load_json_or_default<T: DeserializeOwned + Default>(
    path: &Path,
) -> Fallible<T> {
    match read_text(path)? {
        Some(text) => Ok(serde_json::from_str(&text)?),
        None => Ok(T::default()),
    }
}

pub fn save_json(path: &Path, value: &impl Serialize) -> Fallible<()> {
    Ok(write_text(path, &serde_json::to_string_pretty(value)?)?)
}

pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    create_parent(path)?;
    fs::write(path, text)
}

pub fn create_new(path: &Path, text: &str) -> io::Result<()> {
    create_parent(path)?;
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => file.write_all(text.as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn create_parent(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(parent) => fs::create_dir_all(parent),
        None => Ok(()),
    }
}
