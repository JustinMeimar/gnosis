plugin_dir := env("XDG_CONFIG_HOME", env("HOME") / ".config") / "gnosis/plugins"

# Link every repo plugin into the config dir, dropping links to removed ones
link:
    mkdir -p {{plugin_dir}}
    find {{plugin_dir}} -xtype l -delete
    for file in {{justfile_directory()}}/plugins/*; do ln -sfn "$file" {{plugin_dir}}/; done
    ls -l {{plugin_dir}}

# Serve the web client on :8000, bridged to `gnosis rpc` on :7777
web:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build
    nix shell nixpkgs#websocat -c websocat --text ws-l:127.0.0.1:7777 cmd:'{{justfile_directory()}}/target/debug/gnosis rpc' &
    trap "trap - EXIT; kill 0" EXIT INT TERM
    echo "open http://127.0.0.1:8000"
    cd {{justfile_directory()}}/web && python3 -c 'import http.server as h
    class NoCache(h.SimpleHTTPRequestHandler):
        def end_headers(self):
            self.send_header("Cache-Control", "no-store")
            super().end_headers()
    h.test(NoCache, h.ThreadingHTTPServer, port=8000, bind="127.0.0.1")'
