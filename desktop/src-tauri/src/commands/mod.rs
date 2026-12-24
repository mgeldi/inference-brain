//! The commands of the window: every name once, and the thin wrapper that answers it.
//!
//! The list is the interface: [`COMMANDS`] is built by the same `registry![..]` call that builds the
//! handler table, so the names the webview may call and the names the shell answers with cannot
//! drift, and `tests/test_desktop_config.py` reads this list against the front end's table. A name
//! that is not in the call is not in the table: a webview that asks for it is answered with
//! `Command .. not found`, and the table of `core_tests.rs` proves it both ways.
//!
//! Every command is a wrapper over [`Bridge`] (style rule 13): one method of the trait is one call
//! on the desktop core, and the wrapper adds the argument plumbing and the typed reply. A command
//! that grows a branch is moved into `inference_brain::desktop`, the library, which is where the
//! shell's logic lives; this crate is only what a window touches.
//!
//! A failure is [`ShellError`], serialized as `{ "message", "kind" }`: `message` is the `Display` of
//! the typed error, the words for a person (rule 3), and `kind` is the word a page branches on
//! (`daemon`, one of five words for a change the core refuses to make to the daemon's catalog,
//! `crash_path` for a folder that is not a crash folder of this install, `window`, `tray`,
//! `argument`). The secret door is a rule of the type, not of the code: `token_reveal`
//! answers with the bare `String` the keyring held and no other method of [`Bridge`] can return
//! one; `core_tests.rs` runs the whole table against a planted canary.

use std::sync::Arc;

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::Value;

use inference_brain::desktop::facts::ProfileFacts;
use inference_brain::desktop::prefs::SessionLanguage;
use inference_brain::desktop::preview::ProfilePreview;
use inference_brain::desktop::preview_costs::{CostCandidate, CostPreview};
use inference_brain::desktop::preview_edits::StagedEdits;
use inference_brain::desktop::preview_reader::StagedReader;
use inference_brain::desktop::{
    ConnectionState, CrashSummary, CredentialsView, DashboardView, DesktopError, EnergyHistory,
    EnergyQuery, FoundInstall, GatewayInfo, RoleUsage, UiPrefs,
};
use inference_brain::product::recipes::tuning::{AutoFit, RecipeView};
use inference_brain::product::{
    AppUpdate, EngineFacts, FolderSetupRequest, LocatedRuntime, PairSetupRequest, ProductAction,
    ProductSnapshot,
};

pub(crate) mod core;

/// The shell's own facts, as `app_info` answers them.
#[derive(Debug, Serialize)]
pub(crate) struct AppInfo {
    /// What the app is called.
    pub name: &'static str,
    /// The version of this build.
    pub version: &'static str,
    /// The socket the daemon answers on.
    pub socket: String,
    /// Started with `--attach-only`.
    pub attach_only: bool,
    /// Whether the daemon is a child of this shell.
    pub owns_daemon: bool,
    /// The names of the commands the shell answers.
    pub commands: &'static [&'static str],
}

/// What the window may ask of the shell: the methods of the desktop core, and the four things only
/// a window can do (`window_hide`, `quit_app`, `force_quit`, `app_ready`). The production
/// implementation is [`crate::Shell`]; a test hands the command table a fake that answers with data
/// it built itself, which is what lets the layer be tested with no window and no daemon.
pub(crate) trait Bridge: Send + Sync {
    /// The shell's own facts: its name, its version, the socket it reads, and how it was started.
    fn app_info(&self) -> Result<AppInfo, ShellError>;
    /// The newest dashboard of the daemon.
    fn dashboard(&self) -> Result<DashboardView, ShellError>;
    /// The hour of chart samples, as the daemon keeps them (the registered rule-9 pass-through).
    fn telemetry_history(&self) -> Result<Value, ShellError>;
    /// The launch's finished requests past the last few, as the daemon keeps them (the same
    /// registered pass-through, for the speed figures of a longer range).
    fn telemetry_requests(&self) -> Result<Value, ShellError>;
    /// The public inference port, without its token.
    fn gateway(&self) -> Result<GatewayInfo, ShellError>;
    /// The day of the port: the requests of each name it routed, and its routed switches.
    fn role_usage(&self) -> Result<RoleUsage, ShellError>;
    /// The energy of one range from the daemon's ledger: the CPU package and the GPU board, per
    /// bucket and in total, priced by the daemon's tariff.
    fn energy_history(&self, query: EnergyQuery) -> Result<EnergyHistory, ShellError>;
    /// The credentials the product uses and whether the operating-system store holds each, by name
    /// and never by value. The store may wait for its owner to unlock it.
    fn credentials(&self) -> Result<CredentialsView, ShellError>;
    /// One product action as a job; the answer is the id the product events report it under.
    fn product_dispatch(&self, action: ProductAction) -> Result<String, ShellError>;
    /// Asks a running job to stop.
    fn product_cancel(&self, id: String) -> Result<(), ShellError>;
    /// The product service's state now: its jobs, the catalog, who owns the supervisor.
    fn product_snapshot(&self) -> Result<ProductSnapshot, ShellError>;
    /// The preview of one model row with the knob edits the window stages (fields to set, and the
    /// fields that leave the row, `StagedEdits`): the estimate, the state of every knob, the
    /// effective command. With `args` it is the preview of the row over the raw
    /// arguments being typed (tokens), in place of the saved ones. With `reader` the estimate and the
    /// fit count the picture reader the window has staged and not applied (on, with its bytes, or
    /// off). It reads the catalog and writes nothing.
    fn profile_preview(
        &self,
        model_key: String,
        edits: StagedEdits,
        args: Option<Vec<String>>,
        reader: Option<StagedReader>,
    ) -> Result<ProfilePreview, ShellError>;
    /// The memory price of every option of one row in one read: the candidate launches the window
    /// draws, each with its estimate, its verdict and where its weights stand. It reads the catalog
    /// once and the model file once, writes nothing and asks no daemon.
    fn profile_costs(
        &self,
        model_key: String,
        candidates: Vec<CostCandidate>,
    ) -> Result<CostPreview, ShellError>;
    /// The facts behind the options of one model row's Expert view: which choice of each setting
    /// the engine, its build and the model can take, and what the file and this PC say. It reads
    /// the catalog, the model file and the engine's files, and writes nothing.
    fn profile_facts(&self, model_key: String) -> Result<ProfileFacts, ShellError>;
    /// The read-only look for what the machine already holds: another program's models, runtimes
    /// and Hugging Face cache, and a `llama-server` on `PATH`. It writes nothing and needs no core.
    fn scan_installs(&self) -> Result<Vec<FoundInstall>, ShellError>;
    /// Where the server program of engine `backend` is in the folder (or the file) `path` that a
    /// person picked, and which version each program found reads as. It reads the folder, runs only
    /// a file with the engine's own program name (and not while a model runs), writes nothing, and
    /// asks the core only whether a model runs.
    fn locate_runtime(&self, backend: String, path: String) -> Result<LocatedRuntime, ShellError>;
    /// The tuning recipes of this machine, validated, in file-name order.
    fn recipes_list(&self) -> Result<Vec<RecipeView>, ShellError>;
    /// What the recipe `id` means on this machine's cards: its auto-fit, never a guarantee.
    fn recipes_fit(&self, id: String) -> Result<AutoFit, ShellError>;
    /// The recommended setup of a model and an engine pair: installs the engine, downloads the
    /// model and starts it, through the same doors as the window's own actions, as one job whose id
    /// is the answer. The chain runs in the shell, not in the window; one at a time.
    fn setup_pair(&self, request: PairSetupRequest) -> Result<String, ShellError>;
    /// The setup of a model folder the Hugging Face tab listed: checked, downloaded whole, the
    /// engine installed when missing, the row added and started, as one job whose id is the answer.
    /// One at a time, with `setup_pair`.
    fn setup_model_folder(&self, request: FolderSetupRequest) -> Result<String, ShellError>;
    /// The facts of the Engines screen: how far each registered build is known, whether its program
    /// is there, the tested version of each engine, the guided setup, the opt-in for offers and what
    /// the checks of the release feeds came to. It reads files, writes nothing and starts no check.
    fn engine_facts(&self) -> Result<EngineFacts, ShellError>;
    /// Turns the offers of newer, untested versions on or off; the setting is kept for the next run.
    fn engine_offers_set(&self, enabled: bool) -> Result<(), ShellError>;
    /// Asks for a check of the release feeds now, waits for it to end and answers with the facts as
    /// that check left them. Nothing is installed, and nothing is asked of the network while the
    /// offers are off or this hour's share of checks is used up.
    fn engine_release_check(&self) -> Result<EngineFacts, ShellError>;
    /// What is known of a newer version of the app; nothing is asked of the network.
    fn app_update(&self) -> Result<AppUpdate, ShellError>;
    /// Asks the release page for the newest version now.
    fn app_update_check(&self) -> Result<AppUpdate, ShellError>;
    /// Switches the daily look for a newer version on or off.
    fn app_update_set(&self, automatic: bool) -> Result<AppUpdate, ShellError>;
    /// Stops the app like a Quit and lets the downloaded version take over.
    fn app_update_install(&self) -> Result<(), ShellError>;
    /// Puts the gateway token on the clipboard. The value is in no reply.
    fn token_copy(&self) -> Result<(), ShellError>;
    /// The gateway token, for the one component that shows it for thirty seconds.
    fn token_reveal(&self) -> Result<String, ShellError>;
    /// Draws a new token and stores it; `true` when the daemon took it up at once, else the word
    /// that the daemon must restart is a notice.
    fn token_regenerate(&self) -> Result<bool, ShellError>;
    /// The preferences of the window, as the last `prefs_set` left them.
    fn prefs_get(&self) -> Result<UiPrefs, ShellError>;
    /// Writes them to `ui.toml` (atomically, privately).
    fn prefs_set(&self, prefs: UiPrefs) -> Result<(), ShellError>;
    /// Whether another program holds `port` on the loopback of the family of `address`.
    fn port_taken(&self, port: u16, address: &str) -> Result<bool, ShellError>;
    /// The name the add dialog proposes for the model file or folder `path`: the one the card gets
    /// when the proposal is kept (`product::proposed_name`). It reads the file's header and writes nothing.
    fn model_name(&self, path: String) -> Result<String, ShellError>;
    /// The language `auto` follows in this session, read once from the session's locale: the
    /// window reads it beside the preferences, so the window, the tray and the shell agree.
    fn session_language(&self) -> Result<SessionLanguage, ShellError>;
    /// Hides the window to the tray. The daemon keeps running.
    fn window_hide(&self) -> Result<(), ShellError>;
    /// Stops the daemon and leaves: on a thread of its own, counting the seconds to the window.
    fn quit_app(&self) -> Result<(), ShellError>;
    /// The way out of a stop that never finishes.
    fn force_quit(&self) -> Result<(), ShellError>;
    /// The folder of the logs, in the file manager of the desktop.
    fn open_logs(&self) -> Result<(), ShellError>;
    /// The models folder of this PC, in the file manager of the desktop: the core resolves it from
    /// the catalog it edits, so the window names no path.
    fn open_models_folder(&self) -> Result<(), ShellError>;
    /// The last lines of one crash folder of this install: the folder the status names in
    /// `last_crash_log_dir`, read by the library from its own log directory. It reads one bounded
    /// file and writes nothing, and refuses with `crash_path` a folder that is not the product's.
    fn crash_summary(&self, path: String) -> Result<CrashSummary, ShellError>;
    /// One crash folder of this install, in the file manager of the desktop: the same door as the
    /// read, so the window is only ever shown a folder of the product's own log directory.
    fn open_crash_folder(&self, path: String) -> Result<(), ShellError>;
    /// A terminal running the dashboard of the daemon.
    fn open_terminal_dashboard(&self) -> Result<(), ShellError>;
    /// The page painted: the first-paint watchdog is stood down. The answer is where the connection
    /// stands (`None` before the poller has settled a state): the poller tells a change only, and a
    /// window that was built after the old one went away has heard none of the changes it missed.
    fn app_ready(&self) -> Result<Option<ConnectionState>, ShellError>;
    /// Starts the daemon again after it has gone: the "Start again" of the page head. The shell
    /// owns the one daemon, so this is the only way a window brings one back.
    fn daemon_start(&self) -> Result<(), ShellError>;
    /// Takes the GPU back from whoever has it on loan: the owner's override that ends every lease
    /// and lets the model resume.
    fn lease_revoke(&self) -> Result<(), ShellError>;
    /// Hands a line of the shell's own to its log (standard error and `desktop.log`): where the
    /// sentence of a rejected command goes, once. A fake keeps the lines it is given, so that no test
    /// of the command layer reaches the file.
    fn note(&self, line: &str) {
        inference_brain::desktop::shell_log::note(line);
    }
}

/// The state every command is given: the shell, shared with the tray and the poller's thread.
pub(crate) type Shared = Arc<dyn Bridge>;

/// Why a command answered with a failure. The `Display` is the text the window shows.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ShellError {
    /// The desktop core refused: its words are already the words for a person.
    #[error(transparent)]
    Core(#[from] DesktopError),
    /// The window toolkit refused an operation: a window that is gone, a menu that will not build.
    #[error("the window refused: {what}")]
    Window {
        /// What failed, in one sentence.
        what: String,
    },
    /// The tray refused to build or to update: no tray host, a picture that is not there.
    #[error("the tray refused: {what}")]
    Tray {
        /// What failed, in one sentence.
        what: String,
    },
    /// A flag of another program, said by name: a start that cannot mean anything stops there.
    #[error("{argument} is not a flag of this program")]
    UnknownArgument {
        /// The word that was not a flag of the shell.
        argument: String,
    },
    /// A flag that takes a value came last, with none.
    #[error("{argument} needs a value")]
    MissingValue {
        /// The flag.
        argument: String,
    },
}

impl ShellError {
    /// The window's own failure, from the toolkit's text.
    pub(crate) fn window(source: impl std::fmt::Display) -> Self {
        Self::Window {
            what: source.to_string(),
        }
    }

    /// The tray's own failure, from the toolkit's text.
    pub(crate) fn tray(source: impl std::fmt::Display) -> Self {
        Self::Tray {
            what: source.to_string(),
        }
    }

    /// A word for the webview to branch on, never the text to show. A refusal of a change to the
    /// catalog is named by [`inference_brain::desktop::CatalogRefusal::word`] (`catalog_foreign`, `catalog_file`,
    /// `daemon_silent`, `catalog_moved`, `catalog_missing`, `catalog_unconfigured`), and a refused
    /// "Start at login" by `autostart_foreign_entry` or `autostart_build_folder`: a refused crash
    /// path by `crash_path`, the one word for the two crash commands, which refuse the same rule.
    /// A raw argument the product refuses itself is named by its `raw_*` word
    /// (`inference_brain::desktop::raw_refusal`), with the option and the value beside it.
    /// The window says each in its own words, in its own language, and keeps the `message` out of
    /// the toast.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Core(error) => match (error.catalog_refusal(), error.autostart_issue()) {
                (Some(refusal), _) => refusal.word(),
                (None, Some(issue)) => issue.refusal_word(),
                (None, None) => error
                    .raw_refusal()
                    .map_or_else(|| crash_word(error), |raw| raw.word.word()),
            },
            Self::Window { .. } => "window",
            Self::Tray { .. } => "tray",
            Self::UnknownArgument { .. } | Self::MissingValue { .. } => "argument",
        }
    }
}

/// The word a page branches on for a refusal of the core that is about a crash folder: the two
/// crash commands refuse one rule, that the path is a folder the product wrote below its own log
/// directory (`desktop::crash`). Any other refusal of the core stays `daemon`.
fn crash_word(error: &DesktopError) -> &'static str {
    match error {
        DesktopError::Refused {
            action: "crash_summary" | "open_crash_folder",
            ..
        } => "crash_path",
        _ => "daemon",
    }
}

/// The line a rejected command leaves in the log: the word the window branches on and the whole
/// sentence of the core, sockets and paths included, which the window's own words leave out.
pub(crate) fn rejection_line(error: &ShellError) -> String {
    format!(
        "inference-brain: a command was rejected ({}): {error}",
        error.kind()
    )
}

/// Writes the line of a rejected command to `log`, once, and hands the result on unchanged. Every
/// command goes through it ([`core::blocking`]), so the log holds what a toast no longer says.
pub(crate) fn noted<T>(result: Result<T, ShellError>, log: &dyn Fn(&str)) -> Result<T, ShellError> {
    if let Err(error) = &result {
        log(&rejection_line(error));
    }
    result
}

impl Serialize for ShellError {
    /// The shape the front end reads: `message` for a person, `kind` for a page that branches. The
    /// chain below the typed error is not sent: a lower layer's text may name a path.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let raw = match self {
            Self::Core(error) => error.raw_refusal(),
            _ => None,
        };
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("message", &self.to_string())?;
        map.serialize_entry("kind", self.kind())?;
        // The argument a raw refusal names, for the window's own sentence.
        if let Some(raw) = raw {
            map.serialize_entry("option", &raw.option)?;
            map.serialize_entry("value", &raw.value)?;
        }
        map.end()
    }
}

/// The two halves of the command layer, built by one `registry![..]` call in `core.rs`: the
/// documented [`COMMANDS`] and the handler table. They are named once, in the module where the
/// `#[tauri::command]` macros live, and re-exported here.
pub(crate) use self::core::{COMMANDS, handlers};

#[cfg(test)]
mod core_tests;
#[cfg(test)]
mod kind_tests;
#[cfg(test)]
mod timing_tests;
