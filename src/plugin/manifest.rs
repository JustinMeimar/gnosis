use super::JsonTable;
use super::schedule::Cadence;
use crate::vault::VaultPath;
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Manifest {
    #[serde(rename = "every")]
    pub run_cadence: Option<Cadence>,
    pub capabilities: Capabilities,
    pub settings: JsonTable,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Capabilities {
    pub files: BTreeSet<String>,
    pub creates: Option<VaultPath>,
    pub state: bool,
    pub plugins: BTreeSet<String>,
    pub interactions: BTreeSet<String>,
}
