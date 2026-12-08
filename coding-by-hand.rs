
pub enum PluginPermission {
    /// File based perms
    ReadLocalFile,
    ReadGlobalFile, // Files outside of plugin directory
    WriteLocalFile,
    WriteGlobalFile, 
    
    /// Compute Perms
    RunLanguageModel
}

/// A plugin have a TOML manifest which declares the name,
/// permissions, keybinds and source path.
#[derive(Serialize, Deserialize)]
struct PluginConfig {
    pub name: String,
    pub keybinds: Map<Key, PluginCmd>,
    pub src: PathBuf,
    pub perms: Set<PluginPermission> 
}


pub enum PluginState {
    Running(PluginMessage),
    Enabled,
    Disabled
}

struct Plugin {
    config: PluginConfig,
    state: PluginState,  
}

/// The host runtime. 
struct Runtime {
    plugins: Vec<Plugin>,
}

impl Runtime {
    
    pub fn plugin_event_loop() -> Result<_, Error> { 
        // loop over all plugins, filter for running
        // ones,  
    }
}

