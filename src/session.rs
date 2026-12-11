use crate::Fallible;
use crate::environment::{Config, Editor, Environment};
use crate::plugin::{
    Cancelled, Entrypoint, KeyBinding, Plugin, PluginName, PluginSource,
    Prompter, RESERVED_KEYS,
};
use crate::tui::Theme;
use crate::vault;
use crate::widget::Widget;
use serde::Serialize;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

/// Every discovered plugin as one load of the config found it. Every
/// client drives plugins only through here; its public methods are the
/// client → host half of PROTOCOL.md.
pub struct Session {
    theme: Theme,
    config_file: PathBuf,
    editor: Editor,
    entries: Vec<PluginEntry>,
}

struct PluginEntry {
    source: PluginSource,
    load: PluginLoad,
    failure: Option<String>,
}

enum PluginLoad {
    Disabled,
    Broken(String),
    Ready(Plugin),
}

#[derive(Serialize)]
pub struct State {
    pub theme: Theme,
    pub reserved_keys: &'static str,
    pub plugins: Vec<PluginState>,
}

#[derive(Serialize)]
pub struct PluginState {
    pub name: PluginName,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<char>,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub commands: Vec<String>,
    pub keys: BTreeMap<char, KeyBinding>,
    pub widget: Option<Widget>,
}

#[derive(Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ready,
    Disabled,
    Broken,
    Failed,
}

pub enum Outcome {
    Ok,
    Cancelled,
    Failed(String),
}

pub struct Launched {
    pub outcome: Outcome,
    pub output: Vec<String>,
}

/// Why a launch never ran, as opposed to a plugin failing.
#[derive(Debug)]
pub enum Refused {
    NoPlugin(String),
    Unavailable(String),
    NoCommand(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refused::NoPlugin(message)
            | Refused::Unavailable(message)
            | Refused::NoCommand(message) => f.write_str(message),
        }
    }
}

impl Error for Refused {}

impl State {
    pub fn plugin(&self, name: &str) -> Result<&PluginState, Refused> {
        let names = self.plugins.iter().map(|plugin| &*plugin.name);
        let index = position(names, name)?;
        Ok(&self.plugins[index])
    }
}

impl PluginEntry {
    fn plugin(&self) -> Result<&Plugin, Refused> {
        let name = &self.source.name;
        match &self.load {
            PluginLoad::Ready(plugin) => Ok(plugin),
            PluginLoad::Broken(error) => {
                Err(Refused::Unavailable(format!("{name}: {error}")))
            }
            PluginLoad::Disabled => {
                Err(Refused::Unavailable(format!("{name} is disabled")))
            }
        }
    }

    fn state(&self) -> PluginState {
        let (status, error) = match (&self.load, &self.failure) {
            (PluginLoad::Disabled, _) => (Status::Disabled, None),
            (PluginLoad::Broken(error), _) => (Status::Broken, Some(error)),
            (PluginLoad::Ready(_), Some(error)) => {
                (Status::Failed, Some(error))
            }
            (PluginLoad::Ready(_), None) => (Status::Ready, None),
        };
        let (commands, keys) = match &self.load {
            PluginLoad::Ready(plugin) => {
                (plugin.commands().unwrap_or_default(), plugin.keys.clone())
            }
            _ => (Vec::new(), BTreeMap::new()),
        };
        PluginState {
            name: self.source.name.clone(),
            hotkey: None,
            status,
            error: error.cloned(),
            commands,
            keys,
            widget: self.widget(),
        }
    }

    fn widget(&self) -> Option<Widget> {
        let error = match (&self.load, &self.failure) {
            (PluginLoad::Disabled, _) => return None,
            (PluginLoad::Broken(error), _) | (_, Some(error)) => error.clone(),
            (PluginLoad::Ready(plugin), None) => match plugin.widget() {
                Ok(widget) => return widget,
                Err(error) => error.to_string(),
            },
        };
        Some(Widget::error(&self.source.name, &error))
    }
}

impl Session {
    pub fn load(environment: &Environment) -> Fallible<Session> {
        let config_dir = environment.config_dir()?;
        let config_file = config_dir.join("config.toml");
        let config_text = vault::read_text(&config_file)?.unwrap_or_default();
        let config: Config = toml::from_str(&config_text)?;
        let vault_root = environment.vault_root(&config)?;
        if !vault_root.is_dir() {
            return Err(format!(
                "vault is not a directory: {}",
                vault_root.display()
            )
            .into());
        }
        let data_root = environment.data_dir()?;
        let editor = &environment.editor;
        let mut sources = PluginSource::discover(&config_dir.join("plugins"))?;
        let listed = match config.plugins {
            Some(listed) => listed,
            None => sources
                .iter()
                .map(|source| source.name.clone())
                .collect(),
        };
        for name in &listed {
            position(sources.iter().map(|source| &*source.name), name)
                .map_err(|refused| format!("config: {refused}"))?;
        }
        sources.sort_by_key(|source| {
            listed
                .iter()
                .position(|name| *name == source.name)
                .unwrap_or(usize::MAX)
        });
        let mut entries: Vec<PluginEntry> = sources
            .into_iter()
            .map(|source| {
                let load = match listed.contains(&source.name) {
                    false => PluginLoad::Disabled,
                    true => {
                        match source.load(&vault_root, &data_root, editor) {
                            Ok(plugin) => PluginLoad::Ready(plugin),
                            Err(error) => PluginLoad::Broken(error.to_string()),
                        }
                    }
                };
                PluginEntry {
                    source,
                    load,
                    failure: None,
                }
            })
            .collect();
        claim_global_keys(&mut entries);
        Ok(Session {
            theme: config.theme,
            config_file,
            editor: editor.clone(),
            entries,
        })
    }

    pub fn state(&self) -> State {
        State {
            theme: self.theme,
            reserved_keys: RESERVED_KEYS,
            plugins: self
                .entries
                .iter()
                .scan(0, |tiles, entry| {
                    let mut state = entry.state();
                    if state.widget.is_some() {
                        *tiles += 1;
                        state.hotkey = char::from_digit(*tiles, 10);
                    }
                    Some(state)
                })
                .collect(),
        }
    }

    /// Runs every loaded plugin's `start`, keeping failures for their
    /// widgets to show.
    pub fn start(&mut self, prompter: &mut dyn Prompter) {
        for index in 0..self.entries.len() {
            _ = self.call(index, Entrypoint::Start, prompter);
        }
    }

    pub fn launch(
        &mut self,
        plugin: &str,
        entrypoint: Entrypoint,
        prompter: &mut dyn Prompter,
    ) -> Result<Launched, Refused> {
        let index = self.find(plugin)?;
        let loaded = self.entries[index].plugin()?;
        if let Entrypoint::Command { name, .. } = &entrypoint
            && loaded
                .commands()
                .is_ok_and(|names| !names.contains(name))
        {
            return Err(Refused::NoCommand(format!(
                "{plugin} has no command named {name}"
            )));
        }
        self.call(index, entrypoint, prompter)
    }

    /// A cancelled prompt ends the call quietly; any other error is
    /// kept until the plugin's next call succeeds.
    fn call(
        &mut self,
        index: usize,
        entrypoint: Entrypoint,
        prompter: &mut dyn Prompter,
    ) -> Result<Launched, Refused> {
        let result = self.entries[index]
            .plugin()?
            .call(&entrypoint, prompter);
        let (outcome, output) = match result {
            Ok(output) => (Outcome::Ok, output),
            Err(error)
                if error.chain().any(|cause| cause.is::<Cancelled>()) =>
            {
                (Outcome::Cancelled, Vec::new())
            }
            Err(error) => (Outcome::Failed(error.to_string()), Vec::new()),
        };
        self.entries[index].failure = match &outcome {
            Outcome::Failed(error) => Some(error.clone()),
            _ => None,
        };
        Ok(Launched { outcome, output })
    }

    /// Records the choice in the config's `plugins` list, enabling at
    /// its end; it takes effect on the next load.
    pub fn set_enabled(&self, plugin: &str, enabled: bool) -> Fallible<()> {
        let name = &self.entries[self.find(plugin)?].source.name;
        let text = vault::read_text(&self.config_file)?.unwrap_or_default();
        let config: Config = toml::from_str(&text)?;
        let mut listed = config.plugins.unwrap_or_else(|| self.names());
        listed.retain(|listed| listed != name);
        if enabled {
            listed.push(name.clone());
        }
        Ok(vault::write_text(
            &self.config_file,
            &Config::with_plugins(&text, &listed)?,
        )?)
    }

    pub fn settings(
        &self,
        plugin: &str,
        prompter: &mut dyn Prompter,
    ) -> Fallible<()> {
        let path = self.entries[self.find(plugin)?].source.manifest_path();
        vault::create_new(&path, "")?;
        self.edit(plugin, &path, prompter)
    }

    pub fn config(&self, prompter: &mut dyn Prompter) -> Fallible<()> {
        let path = &self.config_file;
        let mut config = Config::default();
        config.plugins = Some(self.names());
        vault::create_new(path, &toml::to_string(&config)?)?;
        self.edit("gnosis", path, prompter)
    }

    fn edit(
        &self,
        title: &str,
        path: &Path,
        prompter: &mut dyn Prompter,
    ) -> Fallible<()> {
        let dir = path.parent().unwrap_or(Path::new("/"));
        prompter.attach(title, dir, &self.editor.command(path))?;
        Ok(())
    }

    fn find(&self, name: &str) -> Result<usize, Refused> {
        let names = self.entries.iter().map(|entry| &*entry.source.name);
        position(names, name)
    }

    fn names(&self) -> Vec<PluginName> {
        self.entries
            .iter()
            .map(|entry| entry.source.name.clone())
            .collect()
    }
}

/// The first plugin to make a key global owns it; any other plugin
/// binding that key is broken.
fn claim_global_keys(entries: &mut [PluginEntry]) {
    let mut owners: BTreeMap<char, PluginName> = BTreeMap::new();
    for entry in entries.iter() {
        if let PluginLoad::Ready(plugin) = &entry.load {
            for (key, binding) in &plugin.keys {
                if binding.global {
                    owners.entry(*key).or_insert(entry.source.name.clone());
                }
            }
        }
    }
    for entry in entries {
        let PluginLoad::Ready(plugin) = &entry.load else {
            continue;
        };
        let taken = plugin.keys.keys().find_map(|key| {
            let owner = owners.get(key)?;
            (*owner != entry.source.name).then_some((key, owner))
        });
        if let Some((key, owner)) = taken {
            entry.load =
                PluginLoad::Broken(format!("key {key} is global in {owner}"));
        }
    }
}

fn position<'a>(
    names: impl Iterator<Item = &'a str> + Clone,
    name: &str,
) -> Result<usize, Refused> {
    names
        .clone()
        .position(|candidate| candidate == name)
        .ok_or_else(|| {
            let have: Vec<&str> = names.collect();
            Refused::NoPlugin(format!(
                "no plugin named {name}; have: {}",
                have.join(", ")
            ))
        })
}
