use serde::Serialize;
use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::{DirEntry, WalkDir};

/// A relative path a plugin may name. Parsing rejects absolute
/// paths, `..`, and hidden components.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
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
                _ => return Err(denied(text)),
            }
        }
        match clean.as_os_str().is_empty() {
            true => Err(denied(text)),
            false => Ok(VaultPath(clean)),
        }
    }
}

impl fmt::Display for VaultPath {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0.to_string_lossy().replace('\\', "/"))
    }
}

/// What `ctx.stat` reports: modification time in Unix seconds and
/// size in bytes.
#[derive(Serialize)]
pub struct FileStat {
    modified: u64,
    size: u64,
}

/// The path under `root`, refused when its nearest existing ancestor
/// resolves outside `root` through a symlink.
pub fn resolve(root: &Path, path: &VaultPath) -> io::Result<PathBuf> {
    let target = root.join(&path.0);
    let existing = target
        .ancestors()
        .find(|ancestor| ancestor.exists())
        .ok_or_else(|| denied(path))?;
    match existing
        .canonicalize()?
        .starts_with(root.canonicalize()?)
    {
        true => Ok(target),
        false => Err(denied(path)),
    }
}

pub fn read(root: &Path, path: &VaultPath) -> io::Result<String> {
    fs::read_to_string(resolve(root, path)?)
}

pub fn stat(root: &Path, path: &VaultPath) -> io::Result<Option<FileStat>> {
    let metadata = match fs::metadata(resolve(root, path)?) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let modified = metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |age| age.as_secs());
    Ok(Some(FileStat {
        modified,
        size: metadata.len(),
    }))
}

pub fn list(root: &Path) -> io::Result<Vec<String>> {
    let visible = |entry: &DirEntry| {
        !entry.file_name().to_string_lossy().starts_with('.')
    };
    let mut found = Vec::new();
    for entry in WalkDir::new(root)
        .min_depth(1)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(visible)
    {
        let entry = entry?;
        if entry.file_type().is_file()
            && let Ok(relative) = entry.path().strip_prefix(root)
        {
            found.push(VaultPath(relative.to_path_buf()).to_string());
        }
    }
    Ok(found)
}

pub fn read_text(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    create_parent(path)?;
    fs::write(path, text)
}

pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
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

fn denied(path: impl fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("outside scope: {path}"),
    )
}
