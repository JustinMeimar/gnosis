use super::{JsonTable, RESERVED_KEYS};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A plugin's `<name>.toml`: what it may touch, which keys run which
/// commands, and the settings handed to its module.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Manifest {
    pub permissions: BTreeSet<Permission>,
    pub keys: BTreeMap<char, String>,
    pub settings: JsonTable,
}

/// The vault holds notes the user reads; data is the plugin's own
/// private directory.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    ReadVault,
    WriteVault,
    ReadData,
    WriteData,
    Run,
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Permission::ReadVault => "read_vault",
            Permission::WriteVault => "write_vault",
            Permission::ReadData => "read_data",
            Permission::WriteData => "write_data",
            Permission::Run => "run",
        })
    }
}

impl Manifest {
    pub fn check_keys(&self, commands: &[String]) -> Result<(), String> {
        for (key, command) in &self.keys {
            if RESERVED_KEYS.contains(*key) {
                return Err(format!("key {key} is reserved: {RESERVED_KEYS}"));
            }
            if !commands.contains(command) {
                return Err(format!("key {key}: no command named {command}"));
            }
        }
        Ok(())
    }
}
