//! The wrappers themselves: three lines each, and nothing that decides.
//!
//! `#![allow(clippy::needless_pass_by_value)]`: the argument type of a `#[tauri::command]` is fixed
//! by the toolkit (`State<'_, T>` is a newtype over a reference, with no way to consume it), and the
//! wrapper borrows the shell out of it. The row is in `docs/development/style.md#exceptions`.
#![allow(clippy::needless_pass_by_value)] // why: `State<'_, T>` is the toolkit's argument type
//!
//! The names are the wire names (the `#[tauri::command]` macro takes the function name), and the
//! arguments are what `desktop/ui/src/api/tauriApi.ts` sends: `action`, `id`, `prefs`. A reply is
//! the type the webview's schema reads; a failure is [`ShellError`], whose `message` is the words
//! for a person.
//!
//! Every command is `async` and runs its call on the pool for blocking work ([`blocking`]), which
//! also writes the sentence of a rejected command to standard error and to the shell's log file
//! ([`noted`]). A plain
//! `#[tauri::command] fn` runs inline in the IPC handler, which is the toolkit's main thread, the
//! one that draws the window and the tray: a lease taken back is a request bound to 180 s, a start
//! of the daemon ten, and a keyring that waits for an unlock prompt waits as long as the person
//! does. `tests/test_desktop_config.py` fails on a command that is not `async`, and
//! `core_tests.rs` proves that a command in flight does not hold the handler.
//!
//! The whole set is registered by the `registry![..]` call at the end of this file. Nothing here branches:
//! a command that needs a decision belongs in `inference_brain::desktop` (style rule 13, and the
//! reason the trait of [`Bridge`] is one method per command).

use inference_brain::desktop::facts::ProfileFacts;
use inference_brain::desktop::prefs::SessionLanguage;
use inference_brain::desktop::preview::ProfilePreview;
use inference_brain::desktop::preview_costs::{CostCandidate, CostPreview};
use inference_brain::desktop::preview_edits::StagedEdits;
use inference_brain::desktop::preview_reader::StagedReader;
use inference_brain::desktop::timing::{self, Kind, Stopwatch};
use inference_brain::desktop::{
    ConnectionState, CrashSummary, CredentialsView, DashboardView, EnergyHistory, EnergyQuery,
    FoundInstall, GatewayInfo, RoleUsage, UiPrefs,
};
use inference_brain::product::recipes::tuning::{AutoFit, RecipeView};
use inference_brain::product::{
    AppUpdate, EngineFacts, FolderSetupRequest, LocatedRuntime, PairSetupRequest, ProductAction,
    ProductSnapshot,
};
use serde_json::Value;
use tauri::State;

use super::{AppInfo, Shared, ShellError, noted};

/// Runs `call` on the pool for blocking work, with the shell it is a call on, and answers with its
/// result. The future the toolkit awaits holds no thread while the call waits.
///
/// With `INFERENCE_BRAIN_TIMING=1` the call is timed and filed under the command's name
/// (`timing::function_of`): the closure of every wrapper is a type named after the `async fn` it is
/// written in, so no wrapper says its own name.
async fn blocking<T, F>(bridge: &Shared, call: F) -> Result<T, ShellError>
where
    T: Send + 'static,
    F: FnOnce(Shared) -> Result<T, ShellError> + Send + 'static,
{
    let shell = Shared::clone(bridge);
    let named = std::any::type_name::<F>();
    let answered = tauri::async_runtime::spawn_blocking(move || {
        let watch = Stopwatch::start();
        let answer = call(shell);
        watch.stop_by(Kind::Command, || timing::function_of(named));
        answer
    })
    .await
    .unwrap_or_else(|error| {
        Err(ShellError::window(format!(
            "the command's thread ended: {error}"
        )))
    });
    noted(answered, &|line| bridge.note(line))
}

/// The shell's facts: what it is called, which version, which socket, and how it was started.
#[tauri::command]
pub(crate) async fn app_info(bridge: State<'_, Shared>) -> Result<AppInfo, ShellError> {
    blocking(&bridge, |shell| shell.app_info()).await
}

/// The newest dashboard of the daemon.
#[tauri::command]
pub(crate) async fn dashboard(bridge: State<'_, Shared>) -> Result<DashboardView, ShellError> {
    blocking(&bridge, |shell| shell.dashboard()).await
}

/// The hour of chart samples, passed through as the daemon's JSON.
#[tauri::command]
pub(crate) async fn telemetry_history(bridge: State<'_, Shared>) -> Result<Value, ShellError> {
    blocking(&bridge, |shell| shell.telemetry_history()).await
}

/// The launch's finished requests past the last few, passed through as the daemon's JSON.
#[tauri::command]
pub(crate) async fn telemetry_requests(bridge: State<'_, Shared>) -> Result<Value, ShellError> {
    blocking(&bridge, |shell| shell.telemetry_requests()).await
}

/// The public inference port: where it stands and how it guards itself.
#[tauri::command]
pub(crate) async fn gateway(bridge: State<'_, Shared>) -> Result<GatewayInfo, ShellError> {
    blocking(&bridge, |shell| shell.gateway()).await
}

/// The day of the public inference port: requests per name and the routed switches.
#[tauri::command]
pub(crate) async fn role_usage(bridge: State<'_, Shared>) -> Result<RoleUsage, ShellError> {
    blocking(&bridge, |shell| shell.role_usage()).await
}

/// The energy of one range: the CPU package and the GPU board, priced by the daemon's tariff.
#[tauri::command]
pub(crate) async fn energy_history(
    bridge: State<'_, Shared>,
    query: EnergyQuery,
) -> Result<EnergyHistory, ShellError> {
    blocking(&bridge, move |shell| shell.energy_history(query)).await
}

/// The credentials the product uses and whether the operating-system store holds each, by name.
#[tauri::command]
pub(crate) async fn credentials(bridge: State<'_, Shared>) -> Result<CredentialsView, ShellError> {
    blocking(&bridge, |shell| shell.credentials()).await
}

/// One product action, as a job.
#[tauri::command]
pub(crate) async fn product_dispatch(
    bridge: State<'_, Shared>,
    action: ProductAction,
) -> Result<String, ShellError> {
    blocking(&bridge, move |shell| shell.product_dispatch(action)).await
}

/// Asks a running job to stop.
#[tauri::command]
pub(crate) async fn product_cancel(
    bridge: State<'_, Shared>,
    id: String,
) -> Result<(), ShellError> {
    blocking(&bridge, move |shell| shell.product_cancel(id)).await
}

/// The product service's state now.
#[tauri::command]
pub(crate) async fn product_snapshot(
    bridge: State<'_, Shared>,
) -> Result<ProductSnapshot, ShellError> {
    blocking(&bridge, |shell| shell.product_snapshot()).await
}

/// The preview of one model row with the knob edits the window stages (a list of fields to set, or
/// an object with `set` and `unset`: the fields that leave the row, applied first), over the raw
/// arguments the person is still typing when `args` is there, and with the picture reader it has staged when
/// `reader` is there. Nothing is written, and no daemon is asked: the catalog and the weights file
/// are read, so it answers with the daemon gone.
#[tauri::command]
pub(crate) async fn profile_preview(
    bridge: State<'_, Shared>,
    model_key: String,
    edits: StagedEdits,
    args: Option<Vec<String>>,
    reader: Option<StagedReader>,
) -> Result<ProfilePreview, ShellError> {
    blocking(&bridge, move |shell| {
        shell.profile_preview(model_key, edits, args, reader)
    })
    .await
}

/// The memory price of every option of one model row, in one read: `candidates` are the launches
/// the window draws an option of, each answered with its estimate, its verdict and its weight
/// split. Nothing is written and no daemon is asked; the catalog and the weights file are read, so
/// it answers with the daemon gone.
#[tauri::command]
pub(crate) async fn profile_costs(
    bridge: State<'_, Shared>,
    model_key: String,
    candidates: Vec<CostCandidate>,
) -> Result<CostPreview, ShellError> {
    blocking(&bridge, move |shell| {
        shell.profile_costs(model_key, candidates)
    })
    .await
}

/// The facts behind the options of one model row's Expert view: the choices its engine, build and
/// file allow or lock, the layers, the MTP head, the projector, the sampling sets and the draft
/// model. Nothing is written and no process starts; the model file and the engine's installation
/// are read.
#[tauri::command]
pub(crate) async fn profile_facts(
    bridge: State<'_, Shared>,
    model_key: String,
) -> Result<ProfileFacts, ShellError> {
    blocking(&bridge, move |shell| shell.profile_facts(model_key)).await
}

/// What the machine already holds that the setup wizard may adopt in place: a read-only scan, one
/// finding per thing found. Nothing is written, copied or opened.
#[tauri::command]
pub(crate) async fn scan_installs(
    bridge: State<'_, Shared>,
) -> Result<Vec<FoundInstall>, ShellError> {
    blocking(&bridge, |shell| shell.scan_installs()).await
}

/// Where the server program of an engine is in the folder a person picked, and the version each
/// program found reads as. The folder is read and nothing is written; only a file with the engine's
/// own program name is run (once, for its version, and not while a model runs).
#[tauri::command]
pub(crate) async fn locate_runtime(
    bridge: State<'_, Shared>,
    backend: String,
    path: String,
) -> Result<LocatedRuntime, ShellError> {
    blocking(&bridge, move |shell| shell.locate_runtime(backend, path)).await
}

/// The tuning recipes of this machine, validated by the loader, as the window renders them.
#[tauri::command]
pub(crate) async fn recipes_list(bridge: State<'_, Shared>) -> Result<Vec<RecipeView>, ShellError> {
    blocking(&bridge, |shell| shell.recipes_list()).await
}

/// What one recipe means on this machine's cards: the library's auto-fit.
#[tauri::command]
pub(crate) async fn recipes_fit(
    bridge: State<'_, Shared>,
    id: String,
) -> Result<AutoFit, ShellError> {
    blocking(&bridge, move |shell| shell.recipes_fit(id)).await
}

/// The recommended setup of a model and an engine pair: the engine is installed, the model is
/// downloaded and started, one part after the other through the window's own actions, as one job
/// whose progress the product snapshot carries. The chain runs in the shell, so closing the window
/// does not stop it; a second request while one runs is refused in words.
#[tauri::command]
pub(crate) async fn setup_pair(
    bridge: State<'_, Shared>,
    request: PairSetupRequest,
) -> Result<String, ShellError> {
    blocking(&bridge, move |shell| shell.setup_pair(request)).await
}

/// The setup of a model folder the Hugging Face tab listed (`{ repo, revision }`, the commit the tab
/// showed): the folder is checked file by file against what the hub states, downloaded whole, the
/// engine installed when it is missing, the row added and the model started, as one job whose
/// progress the product snapshot carries. The chain runs in the shell, so closing the window does
/// not stop it; a second request while a setup runs is refused in words.
#[tauri::command]
pub(crate) async fn setup_model_folder(
    bridge: State<'_, Shared>,
    request: FolderSetupRequest,
) -> Result<String, ShellError> {
    blocking(&bridge, move |shell| shell.setup_model_folder(request)).await
}

/// What the Engines screen reads beyond the product snapshot: how far each registered build is
/// known, whether its program is there, the version this release has tried for each engine, the
/// guided setup, and the opt-in for offers of newer versions. Regular files are read (4 GiB at most
/// each); on Windows `wsl.exe` is run once to list the distributions. No engine, model or daemon is
/// started, and the facts are made from what is on disk. This read asks GitHub nothing and starts no
/// check: it answers from the documents the last check wrote and says when that was, whether a check
/// runs and what the last one refused with. A check is asked for by `engine_release_check`.
#[tauri::command]
pub(crate) async fn engine_facts(bridge: State<'_, Shared>) -> Result<EngineFacts, ShellError> {
    blocking(&bridge, |shell| shell.engine_facts()).await
}

/// Turns the offers of newer, untested versions on or off.
#[tauri::command]
pub(crate) async fn engine_offers_set(
    bridge: State<'_, Shared>,
    enabled: bool,
) -> Result<(), ShellError> {
    blocking(&bridge, move |shell| shell.engine_offers_set(enabled)).await
}

/// Asks for a check of the release feeds now and answers with the facts as that check left them:
/// the newest upstream release of every engine the feeds cover. The check is one background thread
/// of the product service, which this call waits for; requests that arrive while one runs are not
/// stacked. Nothing is installed here, and nothing is asked of the network while the offers switch
/// is off or this hour's share of checks is used up — the facts then say when the next may start.
#[tauri::command]
pub(crate) async fn engine_release_check(
    bridge: State<'_, Shared>,
) -> Result<EngineFacts, ShellError> {
    blocking(&bridge, |shell| shell.engine_release_check()).await
}

/// What is known of a newer version of the app. It reads one file and asks nothing.
#[tauri::command]
pub(crate) async fn app_update(bridge: State<'_, Shared>) -> Result<AppUpdate, ShellError> {
    blocking(&bridge, |shell| shell.app_update()).await
}

/// Asks the release page for the newest version now.
#[tauri::command]
pub(crate) async fn app_update_check(bridge: State<'_, Shared>) -> Result<AppUpdate, ShellError> {
    blocking(&bridge, |shell| shell.app_update_check()).await
}

/// Switches the daily look for a newer version on or off.
#[tauri::command]
pub(crate) async fn app_update_set(
    bridge: State<'_, Shared>,
    automatic: bool,
) -> Result<AppUpdate, ShellError> {
    blocking(&bridge, move |shell| shell.app_update_set(automatic)).await
}

/// Installs the version `download_app_update` left: the app stops like a Quit, and its installer
/// takes over and starts the new version. The answer comes before the stop ends.
#[tauri::command]
pub(crate) async fn app_update_install(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.app_update_install()).await
}

/// The gateway token, onto the clipboard. The reply is nothing.
#[tauri::command]
pub(crate) async fn token_copy(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.token_copy()).await
}

/// The gateway token, for the one component that shows it for thirty seconds.
#[tauri::command]
pub(crate) async fn token_reveal(bridge: State<'_, Shared>) -> Result<String, ShellError> {
    blocking(&bridge, |shell| shell.token_reveal()).await
}

/// A fresh gateway token, drawn and stored: the value answers with nothing, only whether the
/// daemon took it up at once.
#[tauri::command]
pub(crate) async fn token_regenerate(bridge: State<'_, Shared>) -> Result<bool, ShellError> {
    blocking(&bridge, |shell| shell.token_regenerate()).await
}

/// The window preferences, as `ui.toml` of this run says.
#[tauri::command]
pub(crate) async fn prefs_get(bridge: State<'_, Shared>) -> Result<UiPrefs, ShellError> {
    blocking(&bridge, |shell| shell.prefs_get()).await
}

/// Writes the window preferences.
#[tauri::command]
pub(crate) async fn prefs_set(bridge: State<'_, Shared>, prefs: UiPrefs) -> Result<(), ShellError> {
    blocking(&bridge, move |shell| shell.prefs_set(prefs)).await
}

/// Whether another program holds `port` on the loopback, in the family of `address` (the address
/// the public port is bound on): the check of a port when it is entered.
#[tauri::command]
pub(crate) async fn port_taken(
    bridge: State<'_, Shared>,
    port: u16,
    address: String,
) -> Result<bool, ShellError> {
    blocking(&bridge, move |shell| shell.port_taken(port, &address)).await
}

/// The name the add dialog proposes for the model file or folder `path` a person chose: the name
/// the card gets when the proposal is kept. The file's header is read; nothing is written.
#[tauri::command]
pub(crate) async fn model_name(
    bridge: State<'_, Shared>,
    path: String,
) -> Result<String, ShellError> {
    blocking(&bridge, move |shell| shell.model_name(path)).await
}

/// The language `auto` follows in this session, read beside the preferences.
#[tauri::command]
pub(crate) async fn session_language(
    bridge: State<'_, Shared>,
) -> Result<SessionLanguage, ShellError> {
    blocking(&bridge, |shell| shell.session_language()).await
}

/// Hides the window to the tray.
#[tauri::command]
pub(crate) async fn window_hide(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.window_hide()).await
}

/// Stops the daemon and leaves, on a thread of its own.
#[tauri::command]
pub(crate) async fn quit_app(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.quit_app()).await
}

/// The way out of a stop that never finishes.
#[tauri::command]
pub(crate) async fn force_quit(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.force_quit()).await
}

/// The folder of the logs, in the file manager of the desktop.
#[tauri::command]
pub(crate) async fn open_logs(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.open_logs()).await
}

/// The models folder of this PC, in the file manager of the desktop. The core resolves the folder
/// from the catalog it edits; the window names no path, and nothing is created.
#[tauri::command]
pub(crate) async fn open_models_folder(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.open_models_folder()).await
}

/// The last lines of one crash folder of this install: the library reads the `raw-logs.json` of a
/// folder the product wrote below its own log directory, bounded, and answers the last twenty lines
/// of the backend's standard error that look like trouble. Nothing is written and no daemon is
/// asked. A path outside that rule is refused with the `crash_path` kind.
#[tauri::command]
pub(crate) async fn crash_summary(
    bridge: State<'_, Shared>,
    path: String,
) -> Result<CrashSummary, ShellError> {
    blocking(&bridge, move |shell| shell.crash_summary(path)).await
}

/// One crash folder of this install, in the file manager of the desktop: the same door as the read,
/// so the window is only ever shown a folder of the product's own log directory. The daemon is
/// never started from here.
#[tauri::command]
pub(crate) async fn open_crash_folder(
    bridge: State<'_, Shared>,
    path: String,
) -> Result<(), ShellError> {
    blocking(&bridge, move |shell| shell.open_crash_folder(path)).await
}

/// A terminal running the dashboard of the daemon.
#[tauri::command]
pub(crate) async fn open_terminal_dashboard(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.open_terminal_dashboard()).await
}

/// The page painted: the first-paint watchdog is stood down, and the answer is where the connection
/// stands.
#[tauri::command]
pub(crate) async fn app_ready(
    bridge: State<'_, Shared>,
) -> Result<Option<ConnectionState>, ShellError> {
    blocking(&bridge, |shell| shell.app_ready()).await
}

/// The daemon, started again after it has gone: the shell's own start, never a second owner.
#[tauri::command]
pub(crate) async fn daemon_start(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.daemon_start()).await
}

/// The GPU, taken back from the app it is lent to.
#[tauri::command]
pub(crate) async fn lease_revoke(bridge: State<'_, Shared>) -> Result<(), ShellError> {
    blocking(&bridge, |shell| shell.lease_revoke()).await
}

/// Builds the two halves of the command layer from one list: [`COMMANDS`], the documented names, and
/// the handler table the window's router answers with. The names are the same identifiers, so a
/// command that is registered is in the list and a name in the list is registered; the call sits
/// last in this file, where the macros of the commands above live.
macro_rules! registry {
    ($($name:ident),* $(,)?) => {
        /// Every command the shell registers, in the order of the table.
        pub(crate) const COMMANDS: &[&str] = &[$(stringify!($name)),*];

        /// The handler table of the window: the same list, in the same order.
        pub(crate) fn handlers<R: tauri::Runtime>(
        ) -> Box<dyn Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static> {
            Box::new(tauri::generate_handler![$($name),*])
        }
    };
}

registry![
    app_info,
    dashboard,
    telemetry_history,
    telemetry_requests,
    gateway,
    role_usage,
    energy_history,
    credentials,
    product_dispatch,
    product_cancel,
    product_snapshot,
    profile_preview,
    profile_costs,
    profile_facts,
    scan_installs,
    locate_runtime,
    recipes_list,
    recipes_fit,
    setup_pair,
    setup_model_folder,
    engine_facts,
    engine_offers_set,
    engine_release_check,
    app_update,
    app_update_check,
    app_update_set,
    app_update_install,
    token_copy,
    token_reveal,
    token_regenerate,
    prefs_get,
    prefs_set,
    port_taken,
    model_name,
    session_language,
    window_hide,
    quit_app,
    force_quit,
    open_logs,
    open_models_folder,
    crash_summary,
    open_crash_folder,
    open_terminal_dashboard,
    app_ready,
    daemon_start,
    lease_revoke
];
