use crate::Fallible;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::io::{self, Write as _};
use std::path::PathBuf;

pub struct DataFile {
    path: PathBuf,
}

impl DataFile {
    pub fn new(path: PathBuf) -> DataFile {
        DataFile { path }
    }

    pub fn read_text(&self) -> io::Result<Option<String>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn load_json<T: DeserializeOwned>(&self) -> Fallible<Option<T>> {
        Ok(self
            .read_text()?
            .map(|text| serde_json::from_str(&text))
            .transpose()?)
    }

    pub fn save_json(&self, value: &impl Serialize) -> Fallible<()> {
        self.create_parent()?;
        Ok(fs::write(&self.path, serde_json::to_string_pretty(value)?)?)
    }

    pub fn write_text(&self, text: &str) -> io::Result<()> {
        self.create_parent()?;
        fs::write(&self.path, text)
    }

    pub fn create_new(&self, text: &str) -> io::Result<()> {
        self.create_parent()?;
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.path)
        {
            Ok(mut file) => file.write_all(text.as_bytes()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn create_parent(&self) -> io::Result<()> {
        match self.path.parent() {
            Some(parent) => fs::create_dir_all(parent),
            None => Ok(()),
        }
    }
}
