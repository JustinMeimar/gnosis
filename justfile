plugin_dir := env("XDG_CONFIG_HOME", env("HOME") / ".config") / "gnosis/plugins"

# Link every repo plugin into the config dir, dropping links to removed ones
link:
    mkdir -p {{plugin_dir}}
    find {{plugin_dir}} -xtype l -delete
    for file in {{justfile_directory()}}/plugins/*; do ln -sfn "$file" {{plugin_dir}}/; done
    ls -l {{plugin_dir}}
