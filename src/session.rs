use crate::Fallible;
use crate::environment::{Config, Environment};
use crate::plugin::{
    Cancelled, Entrypoint, KeyBinding, Plugin, PluginSource, Prompter,
};
use crate::tui::Theme;
use crate::vault;
use crate::widget::Widget;
use std::path::PathBuf;

/// Every discovered plugin as one load of the config found it. Both
/// the CLI and the TUI drive plugins only through here.
pub struct Session {
    pub theme: Theme,
    config_file: PathBuf,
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

impl PluginEntry {
    fn plugin(&self) -> Fallible<&Plugin> {
        let name = &self.source.name;
        match &self.load {
            PluginLoad::Ready(plugin) => Ok(plugin),
            PluginLoad::Broken(error) => Err(format!("{name}: {error}").into()),
            PluginLoad::Disabled => Err(format!("{name} is disabled").into()),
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

    fn status(&self) -> String {
        match (&self.load, &self.failure) {
            (PluginLoad::Disabled, _) => "disabled".into(),
            (PluginLoad::Broken(error), _) => format!("broken: {error}"),
            (PluginLoad::Ready(_), Some(error)) => format!("failed: {error}"),
            (PluginLoad::Ready(_), None) => String::new(),
        }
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
        let entries = PluginSource::discover(&config_dir.join("plugins"))?
            .into_iter()
            .map(|source| {
                let load = match config.disabled.contains(&source.name) {
                    true => PluginLoad::Disabled,
                    false => match source.load(&vault_root, &data_root) {
                        Ok(plugin) => PluginLoad::Ready(plugin),
                        Err(error) => PluginLoad::Broken(error.to_string()),
                    },
                };
                PluginEntry {
                    source,
                    load,
                    failure: None,
                }
            })
            .collect();
        Ok(Session {
            theme: config.theme,
            config_file,
            entries,
        })
    }

    pub fn find(&self, name: &str) -> Fallible<usize> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.source.name == name)
        {
            return Ok(index);
        }
        let names: Vec<&str> = self
            .entries
            .iter()
            .map(|entry| entry.source.name.as_str())
            .collect();
        Err(
            format!("no plugin named {name}; have: {}", names.join(", "))
                .into(),
        )
    }

    /// Runs every loaded plugin's `start`, keeping failures for their
    /// widgets to show.
    pub fn start(&mut self, prompter: &mut dyn Prompter) {
        for index in 0..self.entries.len() {
            if self.entries[index].plugin().is_ok() {
                _ = self.launch(index, Entrypoint::Start, prompter);
            }
        }
    }

    /// A cancelled prompt ends the call quietly; any other error is
    /// kept until the plugin's next call succeeds.
    pub fn launch(
        &mut self,
        index: usize,
        entrypoint: Entrypoint,
        prompter: &mut dyn Prompter,
    ) -> Fallible<Vec<String>> {
        let entry = &mut self.entries[index];
        let outcome = entry.plugin()?.call(&entrypoint, prompter);
        let cancelled = outcome.as_ref().is_err_and(|error| {
            error.chain().any(|cause| cause.is::<Cancelled>())
        });
        entry.failure = match &outcome {
            Err(error) if !cancelled => Some(error.to_string()),
            _ => None,
        };
        match outcome {
            Err(_) if cancelled => Ok(Vec::new()),
            outcome => Ok(outcome?),
        }
    }

    pub fn widgets(&self) -> Vec<(usize, Widget)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| Some((index, entry.widget()?)))
            .collect()
    }

    pub fn widget(&self, index: usize) -> Option<Widget> {
        self.entries[index].widget()
    }

    pub fn commands(&self, index: usize) -> Fallible<Vec<String>> {
        Ok(self.entries[index].plugin()?.commands()?)
    }

    pub fn key_bindings(&self, index: usize) -> Vec<(char, KeyBinding)> {
        match self.entries[index].plugin() {
            Ok(plugin) => plugin
                .keys
                .iter()
                .map(|(key, binding)| (*key, binding.clone()))
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    pub fn status_lines(&self) -> Vec<String> {
        let width = self
            .entries
            .iter()
            .map(|entry| entry.source.name.len())
            .max()
            .unwrap_or(0);
        self.entries
            .iter()
            .map(|entry| {
                format!("{:width$}  {}", entry.source.name, entry.status())
                    .trim_end()
                    .into()
            })
            .collect()
    }

    /// Records the choice in the config's `disabled` list; it takes
    /// effect on the next load.
    pub fn set_enabled(&self, plugin: &str, enabled: bool) -> Fallible<()> {
        self.find(plugin)?;
        let text = vault::read_text(&self.config_file)?.unwrap_or_default();
        Ok(vault::write_text(
            &self.config_file,
            &Config::with_plugin_enabled(&text, plugin, enabled)?,
        )?)
    }

    pub fn edit_settings(
        &self,
        index: usize,
        prompter: &mut dyn Prompter,
    ) -> Fallible<()> {
        let path = self.entries[index].source.manifest_path();
        vault::create_new(&path, "")?;
        Ok(prompter.edit(&path)?)
    }

    pub fn edit_config(&self, prompter: &mut dyn Prompter) -> Fallible<()> {
        let path = &self.config_file;
        vault::create_new(path, &toml::to_string(&Config::default())?)?;
        Ok(prompter.edit(path)?)
    }
}
