//! The command layer, tested against the mock runtime: the registered names, the token door of the
//! table (a fake core that holds a canary), and that a command that waits does not hold the IPC
//! handler. No window is opened: the mock runtime has no webview, and this lane has no display.
//!
//! What this file does not show is the production [`crate::shell::Shell`] behind the table: its
//! token methods go through the library's keyring door, whose canary test (`token_tests`, with a
//! fake `secret-tool`) lives in the library, and its events are tested where they are made
//! (`shell_tests.rs`).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::{App, Manager};

use inference_brain::backend_kind::BackendKind;
use inference_brain::desktop::dashboard::{GatewayAuth, GatewayInfo};
use inference_brain::desktop::events::{ConnectionState, DesktopEvent, Notice};
use inference_brain::desktop::facts::ProfileFacts;
use inference_brain::desktop::prefs::{
    Contrast, Language, ModelsSort, ModelsView, SessionLanguage, Theme, UiMode, UiPrefs,
};
use inference_brain::desktop::preview::{PlanWarning, ProfilePreview};
use inference_brain::desktop::preview_costs::{CostCandidate, CostPreview};
use inference_brain::desktop::preview_edits::StagedEdits;
use inference_brain::desktop::preview_reader::StagedReader;
use inference_brain::desktop::usage::{LastSwitch, RoleUsage, SwitchUsage};
use inference_brain::desktop::{
    CrashSummary, CredentialEntry, CredentialsView, DashboardView, DesktopError, EnergyHistory,
    EnergyQuery, EnergyStep, FoundInstall, InstallKind, KeyringState,
};
use inference_brain::product::recipes::tuning::{self, AutoFit, RecipeView};
use inference_brain::product::{
    AppUpdate, BuildHealth, CatalogDocument, CatalogState, EngineBuildFact, EngineFacts,
    EngineRanking, Expects, FeedFacts, FolderSetupRequest, HardwareInventory, LocateError,
    LocatedRuntime, PairRecommendation, PairSetupRequest, Picked, ProductAction, ProductPaths,
    ProductSnapshot, RuntimeCandidate, UpdateWay, Verification,
};

use super::{AppInfo, Bridge, COMMANDS, ShellError, handlers};

/// The origin of the page the shell serves: a command is granted to this one, and to no remote.
#[cfg(not(any(windows, target_os = "android")))]
const LOCAL_ORIGIN: &str = "tauri://localhost";
/// The same origin, as it looks on Windows.
#[cfg(any(windows, target_os = "android"))]
const LOCAL_ORIGIN: &str = "http://tauri.localhost";

/// A ceiling for one wait, not a delay (style rule 15).
const PATIENCE: Duration = Duration::from_secs(30);

/// A token value no command may carry anywhere but through `token_reveal`.
const CANARY: &str = "ib_test_canary_0f1e2d3c4b5a";
/// The commands of the shell task, in the order the shell registers them.
pub(super) const DOCUMENTED: [&str; 46] = [
    "app_info",
    "dashboard",
    "telemetry_history",
    "telemetry_requests",
    "gateway",
    "role_usage",
    "energy_history",
    "credentials",
    "product_dispatch",
    "product_cancel",
    "product_snapshot",
    "profile_preview",
    "profile_costs",
    "profile_facts",
    "scan_installs",
    "locate_runtime",
    "recipes_list",
    "recipes_fit",
    "setup_pair",
    "setup_model_folder",
    "engine_facts",
    "engine_offers_set",
    "engine_release_check",
    "app_update",
    "app_update_check",
    "app_update_set",
    "app_update_install",
    "token_copy",
    "token_reveal",
    "token_regenerate",
    "prefs_get",
    "prefs_set",
    "port_taken",
    "model_name",
    "session_language",
    "window_hide",
    "quit_app",
    "force_quit",
    "open_logs",
    "open_models_folder",
    "crash_summary",
    "open_crash_folder",
    "open_terminal_dashboard",
    "app_ready",
    "daemon_start",
    "lease_revoke",
];

/// The crash folder the fake reads: the one below the log directory of its own install, in the
/// shape the Supervisor writes (`<unix_ms>-<model>-pid<N>`).
const CRASH_BUNDLE: &str =
    "/var/log/inference-brain/logs/crashes/1762000000000-fixture-model-pid4242";
/// The lines of trouble the fake's crash folder holds, oldest first.
const CRASH_LINES: [&str; 3] = [
    "2026-11-01T02:00:02Z E gguf_fill_tensor: layer 12 does not contain MTP layers",
    "W load_backend: the build has no such symbol",
    "main: exiting because of error",
];

/// The core's refusal of a path that is not a crash folder of this install: the words of
/// `desktop::crash`, which the shell sends with the `crash_path` kind.
fn crash_refusal(action: &'static str) -> ShellError {
    ShellError::Core(DesktopError::Refused {
        action,
        reason: "only a folder the product wrote below its own log folder's crashes folder is a crash folder",
    })
}

fn prefs() -> UiPrefs {
    UiPrefs {
        language: Language::En,
        theme: Theme::Dark,
        contrast: Contrast::Normal,
        mode: UiMode::Simple,
        models_view: ModelsView::Cards,
        models_sort: ModelsSort::Newest,
        reduced_motion: false,
        wizard_done: false,
        ..UiPrefs::default()
    }
}

fn snapshot() -> ProductSnapshot {
    ProductSnapshot {
        paths: ProductPaths::from_root(PathBuf::from("~/models/desktop-fixture")),
        catalog: CatalogDocument {
            toml: String::new(),
            settings: Value::Null,
            models: Vec::new(),
            configured: false,
        },
        runtimes: Vec::new(),
        hardware: HardwareInventory::default(),
        support: Vec::new(),
        jobs: Vec::new(),
        status: None,
        doctor: None,
        last_error: None,
        owns_supervisor: false,
        attached_lifecycle_allowed: false,
        autostart_enabled: false,
        autostart_issue: None,
        autostart_manual: None,
        catalog_state: CatalogState::Present,
        engine_ranking: EngineRanking::default(),
        pairs: PairRecommendation::default(),
    }
}

/// The preview the fake answers with: the row it was asked for, and one warning for each edit it was
/// handed (the field as `rule`, the value as `detail`), so a test reads the argument plumbing of the
/// command from the reply.
fn preview_of(model_key: &str, edits: &StagedEdits) -> ProfilePreview {
    let mut preview: ProfilePreview = serde_json::from_value(json!({
        "model": model_key,
        "engine": "llama.cpp",
        "estimate": {
            "weights_mib": 4096, "kv_mib": 512, "projector_mib": 0, "engine_mib": 600,
            "other_mib": 0, "total_mib": 5208
        },
        "max_context": null,
        "gpu": { "total_mib": 24576, "free_mib": 20000, "held_by_model_mib": null },
        "ram": { "total_mib": 65536, "free_mib": 40000 },
        "verdict": { "state": "fits", "free_mib": 20000 },
        "knobs": [],
        "effective_args": [],
        "precedence": [],
        "warnings": [],
        "lift_required": null,
        "identity_change": null
    }))
    .expect("a preview document the fake builds itself");
    preview.warnings = edits
        .set
        .iter()
        .map(|edit| PlanWarning {
            rule: edit.field.clone(),
            detail: edit.value.clone(),
            why: String::new(),
        })
        .chain(edits.unset.iter().map(|field| PlanWarning {
            rule: "unset".to_owned(),
            detail: field.clone(),
            why: String::new(),
        }))
        .collect();
    preview
}

/// The one recipe the fake has: invented public names, and the numbers the window words.
const RECIPE: &str = r#"id = "wired"
summary = "An example of the format."
summary_de = "Ein Beispiel für das Format."

[model]
repo = "example-org/Example-8B-GGUF"
file = "Example-8B-Q4_K_M.gguf"
size_bytes = 1048576

[engine]
backend = "llama-cpp"
build = "b11574"

[knobs]
context = 4096

[provenance]
measured_on = "2026-10-12"
hardware = "one 32 GB GPU and 64 GiB of system memory"
vram_mib = 32768
gpu_count = 1
ram_mib = 65536
backend_revision = "llama.cpp b11574"
method = "example: the numbers are invented"
"#;

/// The facts the fake has: one build that is tested and broken, so a test reads the keys the window
/// reads from the reply of the command.
fn the_facts() -> EngineFacts {
    EngineFacts {
        configuration_error: None,
        offers_enabled: false,
        offers_available: false,
        builds: vec![EngineBuildFact {
            runtime_id: "llama-cpp".to_string(),
            verification: Verification::Tested,
            pinned_version: Some("b11574".to_string()),
            newer: None,
            health: BuildHealth::Broken {
                code: inference_brain::product::RepairCode::ProgramMissing,
                subject: "~/runtimes/llama-cpp/llama-server".to_string(),
            },
            compute: None,
            answered_here: false,
        }],
        backends: Vec::new(),
        feed: FeedFacts::default(),
    }
}

fn the_recipe() -> tuning::Recipe {
    tuning::parse(RECIPE).expect("the fake's recipe is a valid file")
}

/// The core the commands are wired to. Every answer is built from data no test has to hide: the
/// canary lives in this fake's keyring and goes out through `token_reveal` and the clipboard only.
pub(super) struct Fake {
    clipboard: Sender<String>,
    events: Sender<Value>,
    calls: Sender<String>,
    /// The gate `gateway` waits at, when a test holds it.
    gate: Option<Arc<Gate>>,
    /// The core refuses to start a daemon: a window that only attaches.
    refuses_start: AtomicBool,
    /// The lines the command layer hands to the shell's log. The real one writes a file; this one
    /// only keeps them, so that no test of this crate starts the log or leaves a file behind.
    notes: Sender<String>,
}

/// A call that waits until the test lets it go.
#[derive(Default)]
struct Gate {
    entered: AtomicBool,
    release: AtomicBool,
    /// The wait ended by its own ceiling: nobody let the call go, because the caller was stuck.
    gave_up: AtomicBool,
}

impl Gate {
    fn wait(&self) {
        self.entered.store(true, Ordering::SeqCst);
        let waited = Instant::now();
        while !self.release.load(Ordering::SeqCst) {
            if waited.elapsed() > PATIENCE {
                self.gave_up.store(true, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn waits_to_be_entered(&self) {
        let waited = Instant::now();
        while !self.entered.load(Ordering::SeqCst) && waited.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Fake {
    pub(super) fn new() -> (
        Arc<Self>,
        Receiver<String>,
        Receiver<Value>,
        Receiver<String>,
    ) {
        Self::holding(None)
    }

    /// A fake whose log lines are kept: the receiver gives them back.
    fn listening() -> (Arc<Self>, Receiver<String>) {
        let (notes, kept) = channel();
        (Self::build(None, notes).0, kept)
    }

    fn holding(
        gate: Option<Arc<Gate>>,
    ) -> (
        Arc<Self>,
        Receiver<String>,
        Receiver<Value>,
        Receiver<String>,
    ) {
        // the lines of the log are dropped unless a test asks for them with `listening`
        Self::build(gate, channel().0)
    }

    fn build(
        gate: Option<Arc<Gate>>,
        notes: Sender<String>,
    ) -> (
        Arc<Self>,
        Receiver<String>,
        Receiver<Value>,
        Receiver<String>,
    ) {
        let (clipboard, pasted) = channel();
        let (events, heard) = channel();
        let (calls, calls_seen) = channel();
        (
            Arc::new(Self {
                clipboard,
                events,
                calls,
                gate,
                refuses_start: AtomicBool::new(false),
                notes,
            }),
            calls_seen,
            heard,
            pasted,
        )
    }

    fn asked(&self, name: &str) {
        let _ = self.calls.send(name.to_string());
    }

    fn publish(&self, event: &DesktopEvent) {
        let payload = event.payload().unwrap_or(Value::Null);
        let _ = self
            .events
            .send(json!({ "channel": event.channel(), "payload": payload }));
    }
}

impl Bridge for Fake {
    fn note(&self, line: &str) {
        let _ = self.notes.send(line.to_owned()); // best effort: the test that listens may be gone
    }

    fn app_info(&self) -> Result<AppInfo, ShellError> {
        self.asked("app_info");
        Ok(AppInfo {
            name: "Inference Brain",
            version: "0.1.0",
            socket: "~/run/inference-brain/control.sock".to_string(),
            attach_only: false,
            owns_daemon: false,
            commands: COMMANDS,
        })
    }

    fn dashboard(&self) -> Result<DashboardView, ShellError> {
        self.asked("dashboard");
        let fresh = dashboard_view();
        self.publish(&DesktopEvent::Dashboard(Arc::new(fresh)));
        Ok(dashboard_view())
    }

    fn telemetry_history(&self) -> Result<Value, ShellError> {
        self.asked("telemetry_history");
        Ok(json!({ "samples": [], "window_s": 3600 }))
    }

    fn telemetry_requests(&self) -> Result<Value, ShellError> {
        self.asked("telemetry_requests");
        Ok(json!({ "generation": null, "kept": 0, "requests": [] }))
    }

    fn gateway(&self) -> Result<GatewayInfo, ShellError> {
        self.asked("gateway");
        if let Some(gate) = &self.gate {
            gate.wait();
        }
        Ok(GatewayInfo {
            listening: true,
            address: "127.0.0.1".to_string(),
            port: 8080,
            auth: GatewayAuth::Token,
            lan_exposed: false,
        })
    }

    fn role_usage(&self) -> Result<RoleUsage, ShellError> {
        self.asked("role_usage");
        Ok(RoleUsage {
            requests: [
                ("worker".to_string(), 1284),
                ("orchestrator".to_string(), 412),
            ]
            .into_iter()
            .collect(),
            requests_total: [("worker".to_string(), 5000)].into_iter().collect(),
            switches: SwitchUsage {
                today: 7,
                since_start: 41,
                last: Some(LastSwitch {
                    at_ms: 1_700_000_000_000,
                    from: Some("aster-7b".to_string()),
                    from_mode: None,
                    to: "borealis-35b".to_string(),
                    to_mode: Some("thinking".to_string()),
                    role: Some("orchestrator".to_string()),
                }),
                refused: 2,
                refused_since_start: 9,
            },
        })
    }

    fn energy_history(&self, query: EnergyQuery) -> Result<EnergyHistory, ShellError> {
        self.asked("energy_history");
        assert_eq!(
            query.step,
            EnergyStep::Hour,
            "the front end's word reached the shell"
        );
        Ok(EnergyHistory {
            from_ms: query.from_ms,
            to_ms: query.to_ms,
            step: query.step.as_str().to_string(),
            ..EnergyHistory::default()
        })
    }

    fn credentials(&self) -> Result<CredentialsView, ShellError> {
        self.asked("credentials");
        Ok(CredentialsView {
            keyring: KeyringState::Available,
            entries: vec![
                CredentialEntry {
                    name: "huggingface-token".to_string(),
                    stored: Some(true),
                },
                CredentialEntry {
                    name: "voice-key".to_string(),
                    stored: None,
                },
            ],
        })
    }

    fn product_dispatch(&self, action: ProductAction) -> Result<String, ShellError> {
        self.asked("product_dispatch");
        let _ = action;
        Ok("job-1".to_string())
    }

    fn product_cancel(&self, id: String) -> Result<(), ShellError> {
        self.asked("product_cancel");
        let _ = id;
        Ok(())
    }

    fn product_snapshot(&self) -> Result<ProductSnapshot, ShellError> {
        self.asked("product_snapshot");
        Ok(snapshot())
    }

    fn profile_preview(
        &self,
        model_key: String,
        edits: StagedEdits,
        args: Option<Vec<String>>,
        reader: Option<StagedReader>,
    ) -> Result<ProfilePreview, ShellError> {
        self.asked("profile_preview");
        let mut preview = preview_of(&model_key, &edits);
        // The raw arguments being typed come back as the arguments no typed field holds, so a test
        // reads the plumbing of the command from the reply.
        preview.untyped_args = args.unwrap_or_default();
        // The staged picture reader comes back as the projector the card holds: its MiB, or nothing
        // when it is on without a size.
        if let Some(reader) = reader {
            preview.estimate.projector_mib = match (reader.on, reader.bytes) {
                (false, _) => Some(0),
                (true, bytes) => bytes.map(|bytes| bytes / (1024 * 1024)),
            };
        }
        Ok(preview)
    }

    fn profile_costs(
        &self,
        model_key: String,
        candidates: Vec<CostCandidate>,
    ) -> Result<CostPreview, ShellError> {
        self.asked("profile_costs");
        // Every candidate comes back as an option of the row, in the order it was sent: the test
        // reads the plumbing of the command from the reply.
        Ok(serde_json::from_value(json!({
            "model": model_key,
            "engine": "llama-cpp",
            "gpu": { "total_mib": 32_768, "free_mib": 24_000, "held_by_model_mib": null },
            "ram": { "total_mib": 65_536, "free_mib": 48_000 },
            "max_context": { "tokens": 262_144, "widened_by_rope_scaling": false },
            "options": candidates.iter().map(|candidate| json!({
                "id": candidate.id,
                "estimate": {
                    "weights_mib": 21_000, "kv_mib": 4_096, "projector_mib": 0,
                    "engine_mib": 2_048, "other_mib": 0, "total_mib": 27_144
                },
                "verdict": { "state": "fits", "free_mib": 24_000 },
                "gpu_mib": 27_144,
                "weights_gpu_mib": 21_000,
                "weights_ram_mib": 0,
                "draft_mib": 512,
                "spills": false,
                "gap": null
            })).collect::<Vec<_>>()
        }))
        .expect("a costs document the fake builds itself"))
    }

    fn profile_facts(&self, model_key: String) -> Result<ProfileFacts, ShellError> {
        self.asked("profile_facts");
        Ok(serde_json::from_value(json!({
            "model": model_key,
            "layers": 48,
            "options": [
                { "field": "kv.k", "value": "q8_0", "lock": null },
                { "field": "kv.k", "value": "turbo3", "lock": { "code": "needs_build", "build": "turbo" } }
            ],
            "draft_model": { "code": "unknown" },
            "mtp_head": true,
            "thinks": true,
            "sampling_sets": [],
            "projector": null
        }))
        .expect("a facts document the fake builds itself"))
    }

    fn scan_installs(&self) -> Result<Vec<FoundInstall>, ShellError> {
        self.asked("scan_installs");
        Ok(vec![FoundInstall {
            kind: InstallKind::LlamaServerPath,
            path: PathBuf::from("~/bin/llama-server"),
            engine_hint: Some(BackendKind::LlamaCpp),
            model_count: 0,
            bytes: 0,
        }])
    }

    fn locate_runtime(&self, backend: String, path: String) -> Result<LocatedRuntime, ShellError> {
        self.asked("locate_runtime");
        if backend == "nothing" {
            return Err(DesktopError::Locate(LocateError::UnknownBackend { name: backend }).into());
        }
        Ok(LocatedRuntime {
            path: PathBuf::from(path),
            picked: Picked::Folder,
            expects: Expects::Program,
            expected: vec!["llama-server".to_owned()],
            candidates: vec![RuntimeCandidate {
                program: PathBuf::from("/opt/engines/llama/build/bin/llama-server"),
                runtime_dir: PathBuf::from("/opt/engines/llama/build/bin"),
                version: Some("b6871".to_owned()),
            }],
            more: false,
            cut: false,
            blocked: false,
            outside_environment: false,
            version_held: None,
        })
    }

    fn recipes_list(&self) -> Result<Vec<RecipeView>, ShellError> {
        self.asked("recipes_list");
        Ok(vec![the_recipe().view()])
    }

    fn recipes_fit(&self, id: String) -> Result<AutoFit, ShellError> {
        self.asked("recipes_fit");
        if id != "wired" {
            return Err(ShellError::Core(DesktopError::UnknownRecipe { id }));
        }
        Ok(the_recipe().auto_fit(&HardwareInventory::default()))
    }

    fn setup_pair(&self, request: PairSetupRequest) -> Result<String, ShellError> {
        self.asked("setup_pair");
        Ok(format!("setup-{}-{}", request.id, request.context))
    }

    fn setup_model_folder(&self, request: FolderSetupRequest) -> Result<String, ShellError> {
        self.asked("setup_model_folder");
        Ok(format!("folder-{}-{}", request.repo, request.revision))
    }

    fn engine_facts(&self) -> Result<EngineFacts, ShellError> {
        self.asked("engine_facts");
        Ok(the_facts())
    }

    fn engine_offers_set(&self, enabled: bool) -> Result<(), ShellError> {
        self.asked(if enabled {
            "engine_offers_set:on"
        } else {
            "engine_offers_set:off"
        });
        Ok(())
    }

    fn engine_release_check(&self) -> Result<EngineFacts, ShellError> {
        self.asked("engine_release_check");
        Ok(the_facts())
    }

    fn app_update(&self) -> Result<AppUpdate, ShellError> {
        self.asked("app_update");
        Ok(the_update(true))
    }

    fn app_update_check(&self) -> Result<AppUpdate, ShellError> {
        self.asked("app_update_check");
        Ok(the_update(true))
    }

    fn app_update_set(&self, automatic: bool) -> Result<AppUpdate, ShellError> {
        self.asked("app_update_set");
        Ok(the_update(automatic))
    }

    fn app_update_install(&self) -> Result<(), ShellError> {
        self.asked("app_update_install");
        Ok(())
    }

    fn token_copy(&self) -> Result<(), ShellError> {
        self.asked("token_copy");
        // the value goes to the clipboard of the window, never into a reply
        let _ = self.clipboard.send(CANARY.to_string());
        Ok(())
    }

    fn token_reveal(&self) -> Result<String, ShellError> {
        self.asked("token_reveal");
        Ok(CANARY.to_string())
    }

    fn token_regenerate(&self) -> Result<bool, ShellError> {
        self.asked("token_regenerate");
        self.publish(&DesktopEvent::Notice(Notice::TokenRegenerated));
        Ok(false)
    }

    fn prefs_get(&self) -> Result<UiPrefs, ShellError> {
        self.asked("prefs_get");
        Ok(prefs())
    }

    fn prefs_set(&self, prefs: UiPrefs) -> Result<(), ShellError> {
        self.asked("prefs_set");
        let _ = prefs;
        Ok(())
    }

    fn port_taken(&self, port: u16, address: &str) -> Result<bool, ShellError> {
        self.asked("port_taken");
        Ok(port == 8083 && address == "127.0.0.1")
    }

    fn model_name(&self, path: String) -> Result<String, ShellError> {
        self.asked("model_name");
        Ok(path)
    }

    fn session_language(&self) -> Result<SessionLanguage, ShellError> {
        self.asked("session_language");
        Ok(SessionLanguage::De)
    }

    fn window_hide(&self) -> Result<(), ShellError> {
        self.asked("window_hide");
        Ok(())
    }

    fn quit_app(&self) -> Result<(), ShellError> {
        self.asked("quit_app");
        Ok(())
    }

    fn force_quit(&self) -> Result<(), ShellError> {
        self.asked("force_quit");
        Ok(())
    }

    fn open_logs(&self) -> Result<(), ShellError> {
        self.asked("open_logs");
        Ok(())
    }

    fn open_models_folder(&self) -> Result<(), ShellError> {
        self.asked("open_models_folder");
        Ok(())
    }

    /// The library's rule, held by the fake: one folder of its own log directory is read, and
    /// every other path is the core's refusal, which the shell sends as the `crash_path` kind.
    fn crash_summary(&self, path: String) -> Result<CrashSummary, ShellError> {
        self.asked("crash_summary");
        if path != CRASH_BUNDLE {
            return Err(crash_refusal("crash_summary"));
        }
        Ok(CrashSummary {
            path,
            lines: CRASH_LINES.iter().map(|line| (*line).to_owned()).collect(),
        })
    }

    fn open_crash_folder(&self, path: String) -> Result<(), ShellError> {
        self.asked("open_crash_folder");
        if path != CRASH_BUNDLE {
            return Err(crash_refusal("open_crash_folder"));
        }
        Ok(())
    }

    fn open_terminal_dashboard(&self) -> Result<(), ShellError> {
        self.asked("open_terminal_dashboard");
        Ok(())
    }

    fn app_ready(&self) -> Result<Option<ConnectionState>, ShellError> {
        self.asked("app_ready");
        Ok(Some(ConnectionState::Lost))
    }

    fn daemon_start(&self) -> Result<(), ShellError> {
        self.asked("daemon_start");
        if self.refuses_start.load(Ordering::SeqCst) {
            return Err(ShellError::Core(DesktopError::NoDaemonStart {
                reason: "this window was opened to attach only: it never starts a daemon",
            }));
        }
        Ok(())
    }

    fn lease_revoke(&self) -> Result<(), ShellError> {
        self.asked("lease_revoke");
        Ok(())
    }
}

fn dashboard_view() -> DashboardView {
    DashboardView::from_json(&json!({
        "revision": 1,
        "models_revision": 3,
        "status": { "model": "test-model" },
        "models": [{ "key": "test-model", "display_name": "Test Model" }],
        "gpu": { "used_mib": 0 },
        "requests": []
    }))
    .expect("a dashboard document the fake builds itself")
}

/// The app of the mock runtime: the window's command table, the shell's real context (its
/// capabilities and its access list), and a fake core behind it. The ACL is not a formality here:
/// a command the capability does not allow is refused, which is what the test reads.
pub(super) fn mock_app(bridge: Arc<dyn Bridge>) -> App<MockRuntime> {
    let app = mock_builder()
        .invoke_handler(handlers())
        .manage(bridge)
        .build(tauri::generate_context!())
        .expect("the mock app builds on the shell's own context");
    tauri::WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
        .build()
        .expect("the mock window is made");
    app
}

/// One command of the table, as the webview sends it.
fn request(cmd: &str, body: Value) -> tauri::webview::InvokeRequest {
    tauri::webview::InvokeRequest {
        cmd: cmd.to_string(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: LOCAL_ORIGIN
            .parse()
            .expect("a literal url of a mock webview"),
        body: InvokeBody::Json(body),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    }
}

/// One command of the table, answered: the reply, or the rejection.
fn call(app: &App<MockRuntime>, cmd: &str, body: Value) -> Value {
    let webview = app
        .get_webview_window("main")
        .expect("the mock app has the main window");
    let response = get_ipc_response(&webview, request(cmd, body));
    match response {
        Ok(InvokeResponseBody::Json(text)) => {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        }
        Ok(InvokeResponseBody::Raw(bytes)) => {
            Value::String(String::from_utf8_lossy(&bytes).into_owned())
        }
        Err(rejection) => rejection,
    }
}

/// Every command of the table, called as the front end calls it.
pub(super) fn every_call(app: &App<MockRuntime>) -> Vec<(String, Value)> {
    DOCUMENTED
        .into_iter()
        .map(|name| {
            let args = match name {
                "product_dispatch" => json!({ "action": { "action": "refresh" } }),
                "product_cancel" => json!({ "id": "job-1" }),
                "profile_preview" => json!({ "modelKey": "test-model", "edits": [] }),
                "profile_costs" => json!({ "modelKey": "test-model", "candidates": [] }),
                "profile_facts" => json!({ "modelKey": "test-model" }),
                "crash_summary" | "open_crash_folder" => json!({ "path": CRASH_BUNDLE }),
                "locate_runtime" => json!({ "backend": "llama-cpp", "path": "/opt/engines/llama" }),
                "recipes_fit" => json!({ "id": "wired" }),
                "setup_pair" => {
                    json!({ "request": { "id": "wired", "context": 8192, "placement": "card" } })
                }
                "setup_model_folder" => json!({
                    "request": { "repo": "Edge0/Edge0-145B-NVFP4", "revision": REVISION }
                }),
                "engine_offers_set" => json!({ "enabled": true }),
                "app_update_set" => json!({ "automatic": true }),
                "prefs_set" => json!({ "prefs": prefs() }),
                "port_taken" => json!({ "port": 8083, "address": "127.0.0.1" }),
                "model_name" => json!({ "path": "/models/Qwen3-0.6B-Q8_0.gguf" }),
                "energy_history" => {
                    json!({ "query": { "from_ms": 0, "to_ms": 3_600_000, "step": "1h" } })
                }
                _ => json!({}),
            };
            (name.to_string(), call(app, name, args))
        })
        .collect()
}

#[test]
fn unknown_command_names_are_not_registered() {
    let (fake, _calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    assert_eq!(
        COMMANDS, DOCUMENTED,
        "the registered list is the documented one"
    );
    for name in DOCUMENTED {
        let reply = call(
            &app,
            name,
            json!({ "action": { "action": "refresh" }, "id": "job-1", "prefs": prefs() }),
        );
        let text = reply.to_string();
        assert!(
            !text.contains("not found"),
            "`{name}` is documented and the table refused it: {text}"
        );
    }

    for name in ["token_set", "window_show", "daemon_stop", "ib_invoke"] {
        assert!(!COMMANDS.contains(&name), "{name} is not a command");
        let text = call(&app, name, json!({})).to_string();
        assert!(
            text.contains("not found"),
            "`{name}` must not reach the shell: {text}"
        );
    }
}

#[test]
fn only_the_token_commands_can_return_secret_material() {
    let (fake, _calls, events, pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    let replies = every_call(&app);
    assert_eq!(replies.len(), DOCUMENTED.len());
    let carriers: Vec<&str> = replies
        .iter()
        .filter(|(_, reply)| reply.to_string().contains(CANARY))
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        carriers,
        ["token_reveal"],
        "the token value leaves the shell through `token_reveal` alone: {replies:?}"
    );
    let revealed = replies
        .iter()
        .find(|(name, _)| name == "token_reveal")
        .map(|(_, reply)| reply.clone())
        .unwrap_or(Value::Null);
    assert_eq!(
        revealed,
        Value::String(CANARY.to_string()),
        "the reply is the bare string the webview's schema reads"
    );
    let copied = replies
        .iter()
        .find(|(name, _)| name == "token_copy")
        .map(|(_, reply)| reply.clone())
        .unwrap_or(Value::Null);
    assert_eq!(copied, Value::Null, "`token_copy` answers with nothing");
    assert_eq!(
        pasted.try_iter().collect::<Vec<_>>(),
        vec![CANARY.to_string()],
        "`token_copy` writes the value to the clipboard of the window"
    );

    let heard: Vec<Value> = events.try_iter().collect();
    assert!(
        heard
            .iter()
            .all(|event| !event.to_string().contains(CANARY)),
        "no event carries the token: {heard:?}"
    );
    assert!(
        heard.iter().any(|event| event["channel"] == "ib://notice"),
        "the regeneration is told to the window as a notice"
    );
}

#[test]
fn a_command_that_waits_does_not_hold_the_ipc_handler() {
    let gate = Arc::new(Gate::default());
    let (fake, _calls, _events, _pasted) = Fake::holding(Some(Arc::clone(&gate)));
    let app = mock_app(fake as Arc<dyn Bridge>);
    let webview = app
        .get_webview_window("main")
        .expect("the mock app has the main window");
    let (answered, reply) = channel();

    // The handler of a plain command runs it right here, on the thread that is handing it over —
    // the toolkit's main thread, in the app. This call comes back while the command still waits.
    webview.as_ref().clone().on_message(
        request("gateway", json!({})),
        Box::new(move |_window, _command, response, _callback, _error| {
            let _ = answered.send(response);
        }),
    );
    assert!(
        !gate.gave_up.load(Ordering::SeqCst),
        "the handler ran the command on the calling thread and waited for it"
    );
    gate.waits_to_be_entered();

    let meanwhile = call(&app, "prefs_get", json!({}));
    assert_eq!(
        meanwhile["language"], "en",
        "another command is answered while the first still waits: {meanwhile}"
    );
    assert!(
        reply.try_recv().is_err(),
        "the waiting command has not answered yet"
    );

    gate.release.store(true, Ordering::SeqCst);
    let answer = reply
        .recv_timeout(PATIENCE)
        .expect("the waiting command answers once it is let go");
    assert!(
        matches!(answer, tauri::ipc::InvokeResponse::Ok(_)),
        "and it answers with its reply"
    );
}

#[test]
fn every_command_of_the_table_is_asynchronous() {
    let source = include_str!("core.rs");
    let lines: Vec<&str> = source.lines().collect();
    let commands: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim() == "#[tauri::command]")
        .map(|(at, _)| lines.get(at + 1).copied().unwrap_or(""))
        .collect();

    assert_eq!(commands.len(), COMMANDS.len(), "one attribute per command");
    for line in commands {
        assert!(
            line.trim_start().starts_with("pub(crate) async fn "),
            "a plain `fn` command runs on the toolkit's main thread: {line}"
        );
    }
}

#[test]
fn the_preview_command_takes_the_arguments_the_front_end_sends_and_answers_with_the_document() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    // `desktop/ui/src/api/tauriApi.ts` sends `{ modelKey, edits }`: the toolkit reads the Rust
    // parameter `model_key` under its camelCase name.
    let reply = call(
        &app,
        "profile_preview",
        json!({
            "modelKey": "alpha",
            "edits": [
                { "field": "context_per_slot", "value": "4096" },
                { "field": "sampling.temperature", "value": "0.2" }
            ]
        }),
    );
    assert_eq!(
        reply["model"], "alpha",
        "the key reaches the shell: {reply}"
    );
    assert_eq!(
        reply["warnings"],
        json!([
            { "rule": "context_per_slot", "detail": "4096", "why": "" },
            { "rule": "sampling.temperature", "detail": "0.2", "why": "" }
        ]),
        "both edits reach the shell, in order"
    );
    assert_eq!(
        reply["estimate"]["total_mib"], 5208,
        "the document, as the library wrote it"
    );
    assert_eq!(reply["verdict"]["state"], "fits");
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        ["profile_preview"],
        "one command, one call"
    );

    let refused = call(&app, "profile_preview", json!({ "edits": [] }));
    assert!(
        refused.to_string().contains("modelKey"),
        "a call without a key is refused at the edge, never answered: {refused}"
    );
}

#[test]
fn the_preview_command_takes_edits_as_a_list_or_as_an_object_with_fields_that_leave() {
    let (fake, _calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    // The object form: what the Memory slider sends when it goes back below a model's trained
    // length, the fields to set and the three rope fields that leave the row.
    let reply = call(
        &app,
        "profile_preview",
        json!({
            "modelKey": "alpha",
            "edits": {
                "set": [{ "field": "context_per_slot", "value": "262144" }],
                "unset": ["rope.scale", "rope.original_context", "rope.scaling"]
            }
        }),
    );
    assert_eq!(
        reply["warnings"],
        json!([
            { "rule": "context_per_slot", "detail": "262144", "why": "" },
            { "rule": "unset", "detail": "rope.scale", "why": "" },
            { "rule": "unset", "detail": "rope.original_context", "why": "" },
            { "rule": "unset", "detail": "rope.scaling", "why": "" }
        ]),
        "both lists reach the shell, in order: {reply}"
    );
    // An object with only `unset`, and one that is neither a list nor an object, which is refused
    // at the edge.
    let only = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": { "unset": ["rope.scale"] } }),
    );
    assert_eq!(
        only["warnings"],
        json!([{ "rule": "unset", "detail": "rope.scale", "why": "" }]),
        "{only}"
    );
    let refused = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": "rope.scale" }),
    );
    assert!(
        refused.to_string().contains("edits"),
        "a word that is no list and no object is refused, never answered: {refused}"
    );
}

#[test]
fn the_preview_command_takes_the_picture_reader_the_window_staged_and_works_without_it() {
    let (fake, _calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    // `{ modelKey, edits, reader }`: images staged on with the reader's bytes, off, or on with no
    // size (which says nothing, never zero).
    let on = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": [], "reader": { "on": true, "bytes": 907_543_520_u64 } }),
    );
    assert_eq!(on["estimate"]["projector_mib"], 865, "{on}");
    let off = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": [], "reader": { "on": false } }),
    );
    assert_eq!(off["estimate"]["projector_mib"], 0, "{off}");
    let unsized_ = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": [], "reader": { "on": true } }),
    );
    assert!(
        unsized_["estimate"]["projector_mib"].is_null(),
        "{unsized_}"
    );
    // No `reader` is the row as it is saved, and anything but its shape is refused at the edge.
    let saved = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": [] }),
    );
    assert_eq!(saved["estimate"]["projector_mib"], 0, "{saved}");
    let refused = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": [], "reader": "on" }),
    );
    assert!(refused.to_string().contains("reader"), "{refused}");
}

#[test]
fn the_costs_command_takes_the_candidates_and_answers_one_option_each() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    // `desktop/ui/src/api/tauriApi.ts` sends `{ modelKey, candidates }`.
    let reply = call(
        &app,
        "profile_costs",
        json!({
            "modelKey": "alpha",
            "candidates": [
                { "id": "kv:f16", "edits": [{ "field": "kv.k", "value": "f16" }] },
                { "id": "place:experts", "edits": [{ "field": "placement.mode", "value": "manual" }] }
            ]
        }),
    );
    assert_eq!(
        reply["model"], "alpha",
        "the key reaches the shell: {reply}"
    );
    assert_eq!(
        reply["options"].as_array().map(|options| options
            .iter()
            .map(|option| option["id"].as_str().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()),
        Some(vec!["kv:f16".to_string(), "place:experts".to_string()]),
        "every candidate is answered, in the order it was sent: {reply}"
    );
    assert_eq!(reply["options"][0]["gpu_mib"], 27_144);
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        ["profile_costs"],
        "one command, one call, whatever the number of options"
    );

    let refused = call(&app, "profile_costs", json!({ "candidates": [] }));
    assert!(
        refused.to_string().contains("modelKey"),
        "a call without a key is refused at the edge, never answered: {refused}"
    );
}

#[test]
fn the_preview_command_takes_the_raw_arguments_being_typed_and_works_without_them() {
    let (fake, _calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    // `{ modelKey, edits, args }`: the tokens of the text being typed, in order.
    let typed = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": [], "args": ["-ngl", "99", "--jinja"] }),
    );
    assert_eq!(
        typed["untyped_args"],
        json!(["-ngl", "99", "--jinja"]),
        "{typed}"
    );
    // An empty list is arguments (none), and a missing key is the row as it is saved.
    let empty = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": [], "args": [] }),
    );
    assert!(
        empty.get("untyped_args").is_none(),
        "none to list, none written: {empty}"
    );
    let saved = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": [] }),
    );
    assert_eq!(saved["model"], "alpha", "{saved}");
    // Anything but a list of strings is refused at the edge.
    let refused = call(
        &app,
        "profile_preview",
        json!({ "modelKey": "alpha", "edits": [], "args": "-ngl 99" }),
    );
    assert!(refused.to_string().contains("args"), "{refused}");
}

#[test]
fn the_facts_command_takes_a_key_and_answers_with_the_document() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    let reply = call(&app, "profile_facts", json!({ "modelKey": "alpha" }));

    assert_eq!(reply["model"], "alpha", "{reply}");
    assert_eq!(reply["layers"], 48);
    assert_eq!(reply["options"][1]["lock"]["code"], "needs_build");
    assert_eq!(reply["draft_model"]["code"], "unknown");
    assert_eq!(calls.try_iter().collect::<Vec<_>>(), ["profile_facts"]);
    let refused = call(&app, "profile_facts", json!({}));
    assert!(
        refused.to_string().contains("modelKey"),
        "a call without a key is refused at the edge, never answered: {refused}"
    );
}

#[test]
fn the_crash_commands_answer_the_folder_they_may_read_and_refuse_every_other_path() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    // `{ path }`, the one argument, as `desktop/ui/src/api/tauriApi.ts` sends it.
    let reply = call(&app, "crash_summary", json!({ "path": CRASH_BUNDLE }));
    assert_eq!(
        reply["path"], CRASH_BUNDLE,
        "the folder comes back as the window gave it: {reply}"
    );
    assert_eq!(
        reply["lines"],
        json!(CRASH_LINES),
        "the library's document, in the order the file has it: {reply}"
    );
    assert_eq!(
        call(&app, "open_crash_folder", json!({ "path": CRASH_BUNDLE })),
        Value::Null,
        "the open answers with nothing"
    );
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        ["crash_summary", "open_crash_folder"],
        "one command, one call"
    );

    // A path that is not a crash folder of this install — the log directory, its `crashes` folder,
    // a walk out of it, a folder of somebody else's — is refused with the one word the page
    // branches on, and the core's sentence beside it.
    for name in ["crash_summary", "open_crash_folder"] {
        for path in [
            "/var/log/inference-brain/logs",
            "/var/log/inference-brain/logs/crashes",
            "/var/log/inference-brain/logs/crashes/../private/1762000000000-fixture-model-pid4242",
            "/opt/other/logs/crashes/1762000000000-fixture-model-pid4242",
        ] {
            let refused = call(&app, name, json!({ "path": path }));
            assert_eq!(
                refused["kind"], "crash_path",
                "{name} of `{path}`: {refused}"
            );
            assert!(
                refused["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("crashes folder")),
                "the sentence of the core travels, for a page with no words of its own: {refused}"
            );
        }
        let missing = call(&app, name, json!({}));
        assert!(
            missing.to_string().contains("path"),
            "a call with no path is refused at the edge, never answered: {missing}"
        );
    }
}

#[test]
fn the_page_that_has_painted_is_answered_with_where_the_connection_stands() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(Arc::clone(&fake) as Arc<dyn Bridge>);

    assert_eq!(
        call(&app, "app_ready", json!({})),
        json!("lost"),
        "the word of the connection event, bare: a window built after the poller told its changes \
         is not left on a state it has no way to learn"
    );
    assert_eq!(calls.try_iter().collect::<Vec<_>>(), ["app_ready"]);
}

#[test]
fn the_start_again_and_take_back_commands_answer_with_nothing_and_a_refusal_with_its_words() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(Arc::clone(&fake) as Arc<dyn Bridge>);

    assert_eq!(call(&app, "daemon_start", json!({})), Value::Null);
    assert_eq!(call(&app, "lease_revoke", json!({})), Value::Null);
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        ["daemon_start", "lease_revoke"],
        "one command, one call"
    );

    // A core that will not start a daemon says why, in the words the page shows beside the button.
    fake.refuses_start.store(true, Ordering::SeqCst);
    let refused = call(&app, "daemon_start", json!({}));
    assert_eq!(refused["kind"], "daemon");
    assert_eq!(
        refused["message"], "this window was opened to attach only: it never starts a daemon",
        "the rejection carries the typed error's own sentence: {refused}"
    );
}

#[test]
fn a_rejected_command_is_handed_to_the_log_with_the_whole_sentence_and_an_answer_is_not() {
    let (fake, kept) = Fake::listening();
    let app = mock_app(Arc::clone(&fake) as Arc<dyn Bridge>);

    // an answer says nothing to the log
    call(&app, "daemon_start", json!({}));
    assert!(kept.try_iter().next().is_none());

    // a rejection says its whole sentence, once, with the word the window branches on
    fake.refuses_start.store(true, Ordering::SeqCst);
    let sent = call(&app, "daemon_start", json!({}));
    let lines: Vec<String> = kept.try_iter().collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("a command was rejected (daemon)"),
        "{}",
        lines[0]
    );
    assert!(
        lines[0].contains("this window was opened to attach only: it never starts a daemon"),
        "{}",
        lines[0]
    );
    assert_eq!(sent["kind"], "daemon");
}

#[test]
fn the_setup_reads_answer_with_the_documents_the_window_reads() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    // The scan: one finding per thing found, in the keys `api/setup.ts` reads.
    let found = call(&app, "scan_installs", json!({}));
    assert_eq!(
        found,
        json!([{
            "kind": "llama-server-path",
            "path": "~/bin/llama-server",
            "engine_hint": "llama-cpp",
            "model_count": 0,
            "bytes": 0
        }])
    );

    // The recipes: the view, with the size, the German summary and the machine as numbers.
    let listed = call(&app, "recipes_list", json!({}));
    let recipe = &listed[0];
    assert_eq!(recipe["id"], "wired", "{listed}");
    assert_eq!(recipe["size_bytes"], 1_048_576, "{listed}");
    assert_eq!(
        recipe["summary_de"], "Ein Beispiel für das Format.",
        "{listed}"
    );
    assert_eq!(recipe["provenance"]["gpu_count"], 1, "{listed}");
    assert_eq!(recipe["provenance"]["vram_mib"], 32_768, "{listed}");
    assert_eq!(recipe["provenance"]["ram_mib"], 65_536, "{listed}");

    // The fit takes the id under the name the front end sends and answers with the fit.
    let fitted = call(&app, "recipes_fit", json!({ "id": "wired" }));
    assert_eq!(
        fitted["fitted"], false,
        "an inventory with no card is not fitted: {fitted}"
    );
    assert!(
        fitted["notes"].is_array() && fitted["lowered"].is_array(),
        "{fitted}"
    );
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        ["scan_installs", "recipes_list", "recipes_fit"],
        "one command, one call"
    );

    let refused = call(&app, "recipes_fit", json!({}));
    assert!(
        refused.to_string().contains("id"),
        "a call without an id is refused at the edge: {refused}"
    );
}

#[test]
fn the_recommended_setup_takes_the_request_as_the_window_sends_it_and_answers_the_job() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    for placement in ["card", "experts_in_memory", "processor"] {
        let job = call(
            &app,
            "setup_pair",
            json!({ "request": { "id": "wired", "context": 8192, "placement": placement } }),
        );
        assert_eq!(job, json!("setup-wired-8192"), "{placement}");
    }
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        ["setup_pair", "setup_pair", "setup_pair"],
        "one command, one call"
    );

    // a request that is no request, and a place the library has no word for, are refused at the
    // edge, before the core is asked anything
    for body in [
        json!({}),
        json!({ "request": { "id": "wired", "context": 8192 } }),
        json!({ "request": { "id": "wired", "context": 8192, "placement": "somewhere" } }),
        json!({ "request": { "id": "wired", "context": -1, "placement": "card" } }),
    ] {
        let refused = call(&app, "setup_pair", body.clone());
        assert!(
            refused.to_string().contains("request") || refused.to_string().contains("invalid"),
            "{body}: {refused}"
        );
    }
    assert!(
        calls.try_iter().next().is_none(),
        "none of them reached the core"
    );
}

/// A commit id of a listing, as the tab sends it back.
const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn the_setup_of_a_model_folder_takes_the_repository_and_the_commit_and_answers_the_job() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    let job = call(
        &app,
        "setup_model_folder",
        json!({ "request": { "repo": "Edge0/Edge0-145B-NVFP4", "revision": REVISION } }),
    );
    assert_eq!(
        job,
        json!(format!("folder-Edge0/Edge0-145B-NVFP4-{REVISION}"))
    );
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        ["setup_model_folder"],
        "one command, one call"
    );

    // a request that is no request, and one without its commit, are refused at the edge
    for body in [
        json!({}),
        json!({ "request": { "repo": "Edge0/Edge0-145B-NVFP4" } }),
        json!({ "request": { "revision": REVISION } }),
        json!({ "request": { "repo": 7, "revision": REVISION } }),
    ] {
        let refused = call(&app, "setup_model_folder", body.clone());
        assert!(
            refused.to_string().contains("request") || refused.to_string().contains("invalid"),
            "{body}: {refused}"
        );
    }
    assert!(
        calls.try_iter().next().is_none(),
        "none of them reached the core"
    );
}

#[test]
fn the_look_for_an_engines_program_takes_the_engine_and_the_path_and_answers_what_the_window_reads()
{
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    let located = call(
        &app,
        "locate_runtime",
        json!({ "backend": "llama-cpp", "path": "/opt/engines/llama" }),
    );
    assert_eq!(
        located,
        json!({
            "path": "/opt/engines/llama",
            "picked": "folder",
            "expects": "program",
            "expected": ["llama-server"],
            "candidates": [{
                "program": "/opt/engines/llama/build/bin/llama-server",
                "runtime_dir": "/opt/engines/llama/build/bin",
                "version": "b6871"
            }],
            "more": false,
            "cut": false,
            "blocked": false,
            "outside_environment": false,
            "version_held": null
        })
    );
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        ["locate_runtime"],
        "one command, one call"
    );

    // An engine the library does not know is a rejection with the library's own sentence.
    let refused = call(
        &app,
        "locate_runtime",
        json!({ "backend": "nothing", "path": "/opt/engines/llama" }),
    );
    assert_eq!(refused["kind"], "daemon", "{refused}");
    assert_eq!(
        refused["message"],
        "`nothing` is not an engine this version of Inference Brain knows"
    );

    // The arguments are the engine and the path; a call without them is refused at the edge.
    let bare = call(&app, "locate_runtime", json!({}));
    assert!(
        bare.to_string().contains("backend"),
        "a call without an engine is refused: {bare}"
    );
}

#[test]
fn a_fit_for_a_recipe_the_machine_does_not_have_is_a_rejection_with_its_words() {
    let (fake, _calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    let refused = call(&app, "recipes_fit", json!({ "id": "nobody" }));
    assert_eq!(refused["kind"], "daemon", "{refused}");
    assert_eq!(
        refused["message"], "this machine has no tuning recipe `nobody`",
        "the rejection carries the typed error's own sentence: {refused}"
    );
}

#[test]
fn the_engine_facts_answer_with_the_document_the_window_reads_and_the_switch_takes_a_flag() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    let facts = call(&app, "engine_facts", json!({}));
    assert_eq!(facts["offers_enabled"], false, "{facts}");
    assert_eq!(facts["offers_available"], false, "{facts}");
    let build = &facts["builds"][0];
    assert_eq!(build["runtime_id"], "llama-cpp", "{facts}");
    assert_eq!(build["verification"], "tested", "{facts}");
    assert_eq!(build["pinned_version"], "b11574", "{facts}");
    assert_eq!(build["newer"], Value::Null, "{facts}");
    assert_eq!(build["health"]["state"], "broken", "{facts}");
    assert_eq!(build["health"]["code"], "program_missing", "{facts}");

    assert_eq!(
        call(&app, "engine_offers_set", json!({ "enabled": true })),
        Value::Null
    );
    assert_eq!(
        call(&app, "engine_offers_set", json!({ "enabled": false })),
        Value::Null
    );
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        [
            "engine_facts",
            "engine_offers_set:on",
            "engine_offers_set:off"
        ],
        "one command, one call, and the flag reaches the core as sent"
    );

    let refused = call(&app, "engine_offers_set", json!({}));
    assert!(
        refused.to_string().contains("enabled"),
        "a call without the flag is refused at the edge: {refused}"
    );
}

#[test]
fn the_release_check_command_asks_the_shell_once_and_answers_with_the_facts() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    let facts = call(&app, "engine_release_check", json!({}));
    assert_eq!(facts["offers_enabled"], false, "{facts}");
    assert_eq!(facts["feed"]["checking"], false, "{facts}");
    assert_eq!(facts["feed"]["checked_ms"], Value::Null, "{facts}");
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        ["engine_release_check"],
        "one command, one call, and the answer is the facts the window reads"
    );
}

/// A newer version the setup can install.
fn the_update(automatic: bool) -> AppUpdate {
    AppUpdate {
        current: "0.10.0".to_string(),
        newer: Some("0.11.0".to_string()),
        way: UpdateWay::Setup,
        ready: false,
        automatic,
        checked_ms: Some(1),
    }
}

#[test]
fn the_update_commands_each_ask_the_shell_once() {
    let (fake, calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    let known = call(&app, "app_update", json!({}));
    assert_eq!(known["newer"], "0.11.0", "{known}");
    assert_eq!(known["way"], "setup", "{known}");
    call(&app, "app_update_check", json!({}));
    let off = call(&app, "app_update_set", json!({ "automatic": false }));
    assert_eq!(off["automatic"], false, "{off}");
    call(&app, "app_update_install", json!({}));
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        [
            "app_update",
            "app_update_check",
            "app_update_set",
            "app_update_install"
        ]
    );
}
