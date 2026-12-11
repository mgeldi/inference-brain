//! The text `ib help` prints, one line per command with its options. Changing a command means
//! changing this text in the same commit: `tests/test_docs_drift.py` fails when `ib help` lists a
//! command that no document mentions.

pub(super) const HELP_TEXT: &str = "Usage:
  ib [--config PATH] [--verbose] [command]   # --config PATH: catalog to load; without it the first of: $INFERENCE_BRAIN_CONFIG, ./inference-brain.models.toml when it is there, the catalog `config` of app.toml ($XDG_CONFIG_HOME/inference-brain/app.toml, default ~/.config; on Windows %LOCALAPPDATA%\\inference-brain\\app.toml; ib app --check-config prints it), for models, doctor, health, print-env and dry-run the catalog the running daemon names (/status); --verbose (before the command): say on stderr which one was read; a command that writes or starts something says so itself, before it acts, unless the path came from --config; ib doctor says so when the catalog came from a lookup
  ib                             # without a command: daemon-backed TUI session
  ib launch [--preset NAME] [--port PORT] <model> [server args]
  ib performance-run [--application-id ID] [--reason TEXT] -- COMMAND [ARGS...]   # no --config: reads no catalog
  ib dry-run [--effective] [--preset NAME] [--port PORT] <model> [server args]   # --effective: as the daemon spawns it behind the gateway (private port, metrics flag); options that need daemon state (cache paths, request log) are not shown
  ib daemon [--idle] [--socket PATH] [--last-model-file PATH] [--log-dir PATH] [--release-stderr]   # --release-stderr: once serving, point standard error at the null device (the app that pipes it to read a start failure passes it)
  ib version                     # prints the version (also --version, -V); reads no catalog
  ib status
  ib hibernation [settings]   # status or custom machine policy editor
  ib telemetry
  ib stats
  ib events
  ib gateway token   # print the public inference port's bearer token (from the OS keyring) to this terminal
  ib requests
  ib logs
  ib doctor [--strict | --inventory] [model]
  ib print-env   # print the resolved configuration, one KEY=value per line
  ib uninstall-data [--yes]   # print the folders of models, engines, logs, settings and catalogs (and on Windows the control socket's); --yes deletes them; reads no catalog, keeps the gateway key
  ib health
  ib tui
  ib app [--no-tray] [--autostart] [--check-config] [--app-config PATH]   # tray app owning the daemon
  ib switch [--preset NAME] [--port PORT] [--override] <model>
  ib mode <fast|coding|thinking|deep|instruct> [--preserve-thinking true|false]
  ib mode manual [--temp N] [--top-p N] [--reasoning on|off] [--reasoning-effort low|medium|xhigh] [--preserve-thinking true|false]
  ib stop       # stops current model and boots fallback
  ib unload     # frees the GPU and allows the next inference request to load a model
  ib start      # loads the last (or default) model
  ib fallback   # switches to configured fallback model
  ib restart
  ib shutdown   # shuts down the daemon and its backends
  ib models
  ib migrate (--out PATH | --in-place) [--rename runtime_mode_profile:OLD=NEW]... [--overlay PATH]   # rewrite the catalog (--config) as schema 2; no row changes; --in-place keeps a .v1.bak
  ib profile set KEY FIELD=VALUE [--write]   # set one knob of a schema 2 row's profile (FIELD such as sampling.temperature): prints the command and the speed-history and prompt-cache ids before and after; changes the catalog (--config) only with --write
  ib import-history [--dry-run] <FILE>   # fold the schema 1 speed history FILE into the profiles of the catalog (--config) and create <log dir>/telemetry/model-speeds.json from it; never replaces a history, refuses while a daemon runs (it answers on the control socket or holds the history's writer lock); --dry-run writes nothing and prints the same report
";

pub(super) fn print_help() {
    print!("{HELP_TEXT}");
}
