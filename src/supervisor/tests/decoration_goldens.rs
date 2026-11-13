//! Decoration goldens: what the launch pipeline appends to, strips from and rewrites in a built
//! command (S0 to S6), and what it does when a restart (lease resume, probe restore, wake) runs
//! it again.
//!
//! The first-run values are what the code produced before the decorations became plan transforms
//! (Task 2 captured them, and they have not changed since); a row that looks odd is recorded as
//! it is. `decorate_through_the_plan` drives the pipeline of `supervisor/start.rs`. A restart
//! starts from the command the first start was built as (Q3), so a second run is a run on the
//! same input: the rows whose second run differed before (S3, which appended the stats interval
//! to a command that already had one) now repeat their first run, and the S5 row of a Strata
//! checkout that qualifies repeats its first run too (its stage directory is new, and masked).
//!
//! Paths are masked: `@root` is the test's temporary directory, `@disk` its directory on disk
//! (the conversation archive refuses tmpfs), `@launch` the per-launch name of a stage directory,
//! and the embedded launch adapters appear as `@strata-adapter` and `@polystrata-adapter`.

use super::*;
use crate::backends::strata::install_test_runtime;
use crate::hibernation_policy::HibernationPolicy;
use crate::inference_gateway::GatewayPorts;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::prompt_cache::{CacheError, DirectoryError, trust_runtime, trust_stage_filesystems};
use crate::supervisor::start::PreparedLaunch;
use crate::testkit::backend::isolate_cache_dirs;

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");
const POLYSTRATA_CATALOG: &str = include_str!("../../../tests/fixtures/polystrata-catalog.toml");
const STRATA_ADAPTER: &str = include_str!("../../backends/strata_adapter.py");
const POLYSTRATA_ADAPTER: &str = include_str!("../../backends/polystrata_adapter.py");

/// The port every command is built for: the catalog's own, which nothing here binds.
const DEFAULT_PORT: u16 = 8081;

/// The private port the gateway would give the backend; `LaunchPlan::physical` writes it.
const PRIVATE_PORT: u16 = 18090;

/// What one decoration did to one scenario's command: the first run on the built command, and the
/// run of a restart, which starts from the same built command.
struct DecorationGolden {
    first: &'static [&'static str],
    second: &'static [&'static str],
}

// The argument lists, named after the first row that has them. A second run names the first
// run's list again: a restart decorates the same built command.

#[rustfmt::skip]
const S1_LLAMA: &[&str] = &[
    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600", "-n", "32768", "-b",
    "2048", "-ub", "1024", "-ctk", "q8_0", "-ctv", "q8_0", "-np", "1", "-t", "15", "-tb", "15",
    "--port", "8081", "--slot-save-path", "@disk/cache", "--metrics",
];

#[rustfmt::skip]
const S1_LLAMA_OWN: &[&str] = &[
    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600", "-n", "32768", "-b",
    "2048", "-ub", "1024", "-ctk", "q8_0", "-ctv", "q8_0", "-np", "1", "--slot-save-path",
    "@disk/own-slots", "-t", "15", "-tb", "15", "--port", "8081", "--metrics",
];

#[rustfmt::skip]
const S1_STRATA: &[&str] = &[
    "-c", "@strata-adapter", "--runtime-dir", "@root/runtime", "--server-script",
    "@root/runtime/serve/server.py", "--engine-exe", "@root/runtime/engine/strata",
    "--expert-profile", "@root/runtime/data/expert-profile.bin", "--model",
    "@root/models/strata-fixture/model-00001-of-00002.gguf", "--tokenizer",
    "@root/runtime/pack/tokenizer", "--served-model-name", "inference-brain", "--host",
    "127.0.0.1", "--port", "8081", "--max-context", "262144", "--vision-exe",
    "@root/runtime/engine/strata-vision", "--mmproj", "@root/models/strata-fixture/mmproj.gguf",
    "--pack", "@root/runtime/pack", "--mtp", "@root/runtime/mtp", "--expert-cache", "auto",
    "--prefill", "auto", "--spec", "4", "--spec-min-p", "0.5", "--kv", "int8", "--kv-resident",
    "32768", "--vision", "--vram-reserve-mib", "700", "--image-max-tokens", "1024",
    "--temperature", "1.0", "--top-p", "0.95", "--top-k", "20", "--reasoning-effort", "xhigh",
    "--default-max-tokens", "100000", "--slot-save-path", "@disk/cache",
];

#[rustfmt::skip]
const S2_LLAMA: &[&str] = &[
    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600", "-n", "32768", "-b",
    "2048", "-ub", "1024", "-ctk", "q8_0", "-ctv", "q8_0", "-t", "15", "-tb", "15", "--port",
    "8081", "--slot-save-path", "@root/prompt-cache", "--metrics",
];

#[rustfmt::skip]
const S2_LLAMA_HAS_IT: &[&str] = &[
    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600", "-ctk", "q8_0",
    "-ctv", "q8_0", "-ngl", "99", "-t", "15", "-tb", "15", "--port", "8081", "--slot-save-path",
    "@root/prompt-cache", "--metrics",
];

#[rustfmt::skip]
const S3_NINFER: &[&str] = &[
    "@root/models/test.ninfer", "--host", "127.0.0.1", "--port", "8081", "--model-id",
    "ninfer-test", "--max-context", "4096", "--kv-capacity", "4096", "--request-log-jsonl",
    "@root/state/telemetry/ninfer-current.jsonl", "--log-stats-interval-ms", "500",
];

#[rustfmt::skip]
const S3_NINFER_OWN_INTERVAL: &[&str] = &[
    "@root/models/test.ninfer", "--host", "127.0.0.1", "--port", "8081", "--model-id",
    "ninfer-test", "--max-context", "4096", "--kv-capacity", "4096", "--log-stats-interval-ms",
    "250", "--request-log-jsonl", "@root/state/telemetry/ninfer-current.jsonl",
];

#[rustfmt::skip]
const S3_NINFER_NO_LOG_DIR: &[&str] = &[
    "@root/models/test.ninfer", "--host", "127.0.0.1", "--port", "8081", "--model-id",
    "ninfer-test", "--max-context", "4096", "--kv-capacity", "4096",
];

#[rustfmt::skip]
const S4_LLAMA: &[&str] = &[
    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600", "-n", "32768", "-b",
    "2048", "-ub", "1024", "-ctk", "q8_0", "-ctv", "q8_0", "-t", "15", "-tb", "15", "--port",
    "8081", "--metrics",
];

#[rustfmt::skip]
const S4_STRATA: &[&str] = &[
    "-c", "@strata-adapter", "--runtime-dir", "@root/runtime", "--server-script",
    "@root/runtime/serve/server.py", "--engine-exe", "@root/runtime/engine/strata",
    "--expert-profile", "@root/runtime/data/expert-profile.bin", "--model",
    "@root/models/strata-fixture/model-00001-of-00002.gguf", "--tokenizer",
    "@root/runtime/pack/tokenizer", "--served-model-name", "inference-brain", "--host",
    "127.0.0.1", "--port", "8081", "--max-context", "262144", "--vision-exe",
    "@root/runtime/engine/strata-vision", "--mmproj", "@root/models/strata-fixture/mmproj.gguf",
    "--pack", "@root/runtime/pack", "--mtp", "@root/runtime/mtp", "--expert-cache", "auto",
    "--prefill", "auto", "--spec", "4", "--spec-min-p", "0.5", "--kv", "int8", "--kv-resident",
    "32768", "--vision", "--vram-reserve-mib", "700", "--image-max-tokens", "1024",
    "--temperature", "1.0", "--top-p", "0.95", "--top-k", "20", "--reasoning-effort", "xhigh",
    "--default-max-tokens", "100000",
];

#[rustfmt::skip]
const S4_LLAMA_OWN: &[&str] = &[
    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600", "-n", "32768", "-b",
    "2048", "-ub", "1024", "-ctk", "q8_0", "-ctv", "q8_0", "--slot-save-path",
    "@root/blocker/slots", "-t", "15", "-tb", "15", "--port", "8081", "--metrics",
];

#[rustfmt::skip]
const S5_STRATA: &[&str] = &[
    "-c", "@strata-adapter", "--runtime-dir", "@root/runtime", "--server-script",
    "@root/runtime/serve/server.py", "--engine-exe", "@root/runtime/engine/strata",
    "--expert-profile", "@root/runtime/data/expert-profile.bin", "--model",
    "@root/models/strata-fixture/model-00001-of-00002.gguf", "--tokenizer",
    "@root/runtime/pack/tokenizer", "--served-model-name", "inference-brain", "--host",
    "127.0.0.1", "--port", "8081", "--max-context", "262144", "--slot-save-path",
    "@root/prompt-cache", "--expert-profile-save",
    "@root/prompt-cache/expert-profiles/llama-test-0fb40ef2bbf691bb.experts", "--vision-exe",
    "@root/runtime/engine/strata-vision", "--mmproj", "@root/models/strata-fixture/mmproj.gguf",
    "--pack", "@root/runtime/pack", "--mtp", "@root/runtime/mtp", "--expert-cache", "auto",
    "--prefill", "auto", "--spec", "4", "--spec-min-p", "0.5", "--kv", "int8", "--kv-resident",
    "32768", "--vision", "--vram-reserve-mib", "700", "--image-max-tokens", "1024",
    "--temperature", "1.0", "--top-p", "0.95", "--top-k", "20", "--reasoning-effort", "xhigh",
    "--default-max-tokens", "100000",
];

#[rustfmt::skip]
const S5_STRATA_STAGED: &[&str] = &[
    "-c", "@strata-adapter", "--runtime-dir", "@root/runtime", "--server-script",
    "@root/runtime/serve/server.py", "--engine-exe", "@root/runtime/engine/strata",
    "--expert-profile", "@root/runtime/data/expert-profile.bin", "--model",
    "@root/models/strata-fixture/model-00001-of-00002.gguf", "--tokenizer",
    "@root/runtime/pack/tokenizer", "--served-model-name", "inference-brain", "--host",
    "127.0.0.1", "--port", "8081", "--max-context", "262144", "--slot-save-path",
    "@root/prompt-cache", "--expert-profile-save",
    "@root/prompt-cache/expert-profiles/llama-test-0fb40ef2bbf691bb.experts", "--vision-exe",
    "@root/runtime/engine/strata-vision", "--mmproj", "@root/models/strata-fixture/mmproj.gguf",
    "--pack", "@root/runtime/pack", "--mtp", "@root/runtime/mtp", "--expert-cache", "auto",
    "--prefill", "auto", "--spec", "4", "--spec-min-p", "0.5", "--kv", "int8", "--kv-resident",
    "32768", "--vision", "--vram-reserve-mib", "700", "--image-max-tokens", "1024",
    "--temperature", "1.0", "--top-p", "0.95", "--top-k", "20", "--reasoning-effort", "xhigh",
    "--default-max-tokens", "100000", "--slot-save-stage-path", "@root/stage/@launch",
];

#[rustfmt::skip]
const S6_LLAMA: &[&str] = &[
    "-m", "@root/models/test.gguf", "--alias", "llama-test", "-c", "153600", "-n", "32768", "-b",
    "2048", "-ub", "1024", "-ctk", "q8_0", "-ctv", "q8_0", "-t", "15", "-tb", "15",
    "--slot-save-path", "@root/prompt-cache", "--metrics", "--host", "127.0.0.1", "--port",
    "18090",
];

#[rustfmt::skip]
const S6_VLLM: &[&str] = &[
    "serve", "example/model", "--served-model-name", "vllm-test", "--max-model-len=2048", "--host",
    "127.0.0.1", "--port", "18090",
];

#[rustfmt::skip]
const DECORATION_GOLDENS: &[(&str, DecorationGolden)] = &[
    (
        "s1 llama",
        DecorationGolden { first: S1_LLAMA, second: S1_LLAMA },
    ),
    (
        "s1 llama, the builder put the slot path in",
        DecorationGolden { first: S1_LLAMA, second: S1_LLAMA },
    ),
    (
        "s1 llama, the row owns the slot path",
        DecorationGolden { first: S1_LLAMA_OWN, second: S1_LLAMA_OWN },
    ),
    (
        "s1 strata",
        DecorationGolden { first: S1_STRATA, second: S1_STRATA },
    ),
    (
        "s2 llama",
        DecorationGolden { first: S2_LLAMA, second: S2_LLAMA },
    ),
    (
        "s2 llama, the row has --metrics",
        DecorationGolden { first: S2_LLAMA_HAS_IT, second: S2_LLAMA_HAS_IT },
    ),
    (
        "s3 ninfer",
        DecorationGolden { first: S3_NINFER, second: S3_NINFER },
    ),
    (
        "s3 ninfer, the row sets its own interval",
        DecorationGolden { first: S3_NINFER_OWN_INTERVAL, second: S3_NINFER_OWN_INTERVAL },
    ),
    (
        "s3 ninfer, the command names a request log",
        DecorationGolden { first: S3_NINFER, second: S3_NINFER },
    ),
    (
        "s3 ninfer without a log directory",
        DecorationGolden { first: S3_NINFER_NO_LOG_DIR, second: S3_NINFER_NO_LOG_DIR },
    ),
    (
        "s4 llama",
        DecorationGolden { first: S4_LLAMA, second: S4_LLAMA },
    ),
    (
        "s4 strata",
        DecorationGolden { first: S4_STRATA, second: S4_STRATA },
    ),
    (
        "s4 llama, the row owns the unusable slot path",
        DecorationGolden { first: S4_LLAMA_OWN, second: S4_LLAMA_OWN },
    ),
    (
        "s5 strata",
        DecorationGolden { first: S5_STRATA, second: S5_STRATA },
    ),
    (
        "s5 strata, a checkout that qualifies",
        DecorationGolden { first: S5_STRATA_STAGED, second: S5_STRATA_STAGED },
    ),
    (
        "s6 llama, inline port and a host",
        DecorationGolden { first: S6_LLAMA, second: S6_LLAMA },
    ),
    (
        "s6 vllm, inline host and a port",
        DecorationGolden { first: S6_VLLM, second: S6_VLLM },
    ),
];

fn golden(name: &str) -> &'static DecorationGolden {
    DECORATION_GOLDENS
        .iter()
        .find(|(row, _)| *row == name)
        .map(|(_, golden)| golden)
        .unwrap_or_else(|| panic!("no golden row {name:?}"))
}

/// The two directories every scenario owns: the temporary directory, which may be tmpfs, and one
/// on disk.
struct World {
    root: TempDir,
    disk: TempDir,
}

impl World {
    fn new() -> Self {
        Self {
            root: TempDir::new("decoration"),
            disk: TempDir::new_in(&target_dir(), "decoration"),
        }
    }

    /// `text` with this world's directories and the embedded adapters replaced by their masks.
    fn mask(&self, text: &str) -> String {
        match text {
            STRATA_ADAPTER => "@strata-adapter".into(),
            POLYSTRATA_ADAPTER => "@polystrata-adapter".into(),
            other => mask_stage_directory(
                other
                    .replace(&self.disk.path().display().to_string(), "@disk")
                    .replace(&self.root.path().display().to_string(), "@root"),
            ),
        }
    }

    fn mask_all(&self, args: &[String]) -> Vec<String> {
        args.iter().map(|arg| self.mask(arg)).collect()
    }
}

/// A stage directory is named for its process, time and sequence number; the golden names its
/// parent only.
fn mask_stage_directory(text: String) -> String {
    match text.strip_prefix("@root/stage/launch-") {
        Some(_) => "@root/stage/@launch".into(),
        None => text,
    }
}

fn request(model: &str, preset: &str, extra: &[&str]) -> LaunchRequest {
    LaunchRequest {
        model: model.into(),
        preset: preset.into(),
        port: Some(Port::from(DEFAULT_PORT)),
        extra_args: strings(extra),
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

fn model_mut<'a>(config: &'a mut Config, key: &str) -> &'a mut crate::config::ModelConfig {
    config.models.iter_mut().find(|m| m.key == key).unwrap()
}

/// The synthetic catalog with its model directory and both cache directories under the world, and
/// the thread counts the goldens were taken with (they are host settings now).
fn catalog(world: &World) -> Config {
    let mut config = parse_config(CATALOG).unwrap();
    config.settings.model_dir = world.root.join("models");
    isolate_cache_dirs(&mut config, &world.root);
    config.host.threads = Some(15);
    config.host.threads_batch = Some(15);
    config
}

/// The catalog's llama.cpp model launched through the Strata adapter, on a throwaway runtime.
fn strata_catalog(world: &World) -> Config {
    let mut config = catalog(world);
    config.backends.get_mut("llama-cpp").unwrap().program = "/usr/bin/python3".into();
    install_test_runtime(&mut config, "llama-test", &world.root.join("runtime"));
    config
}

/// The catalog with the NInfer artifact on disk, which the request log's preparation checks.
fn ninfer_catalog(world: &World) -> Config {
    world.root.write("models/test.ninfer", b"");
    catalog(world)
}

fn polystrata_catalog(world: &World) -> Config {
    let mut config = parse_config(POLYSTRATA_CATALOG).unwrap();
    config.settings.model_dir = world.root.join("models");
    isolate_cache_dirs(&mut config, &world.root);
    config.backends.get_mut("polystrata").unwrap().runtime_dir = Some(world.root.join("runtime"));
    let model_dir = config.settings.model_dir.display().to_string();
    for arg in &mut model_mut(&mut config, "polystrata-test").args {
        *arg = arg.replace("${model_dir}", &model_dir);
    }
    config
}

/// A catalog whose launches can keep their conversations: the cache directory is on disk, where
/// the archive accepts it, and a public port is reserved for the gateway.
fn conversation_catalog(mut config: Config, world: &World) -> Config {
    config.settings.default_port =
        Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.prompt_cache_dir = world.disk.join("cache");
    config.settings.prompt_cache_writeback = false;
    config
}

/// A catalog whose cache directory cannot be created: it lies below a regular file.
fn unusable_cache_catalog(mut config: Config, world: &World) -> Config {
    let blocker = world.root.write("blocker", b"a file, not a directory");
    config.settings.prompt_cache_dir = blocker.join("cache");
    config
}

/// Whether the supervisor has a gateway, which a launch needs to keep its conversations.
#[derive(Clone, Copy)]
enum Tenancy {
    Plain,
    Conversations,
}

/// A supervisor with what the decoration needs around it, behind the lock the gateway uses.
struct Rig {
    owner: Arc<Mutex<Supervisor>>,
}

impl Rig {
    fn new(config: Config, world: &World, tenancy: Tenancy) -> Self {
        let supervisor = Supervisor::with_terminal_output(config, None, false);
        let rig = Self {
            owner: Arc::new(Mutex::new(supervisor)),
        };
        if matches!(tenancy, Tenancy::Conversations) {
            rig.configure_gateway(world);
        }
        rig
    }

    /// The gateway configured with hibernation on, as a daemon that keeps conversations runs.
    fn configure_gateway(&self, world: &World) {
        let policy = HibernationPolicy {
            enabled: true,
            idle_minutes: 1,
            max_cache_bytes: 1024 * 1024,
            ..Default::default()
        };
        let admission = self.owner.lock_recover().sleep.admission();
        let events = self.owner.lock_recover().event_log();
        let gateway = GatewayPorts::new(&self.owner, events, admission).unwrap();
        self.owner
            .lock_recover()
            .configure_gateway(gateway, &policy, world.root.join("preferences.json"))
            .unwrap();
    }

    /// The daemon's log directory, where NInfer's request log goes.
    fn set_log_dir(&self, dir: PathBuf) {
        self.owner.lock_recover().log_dir = Some(dir);
    }

    fn events(&self) -> String {
        self.owner.lock_recover().events_json()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.owner.lock_recover().shutdown();
    }
}

/// A command after the pipeline: the command the launched plan holds as built (what the primary
/// keeps and a restart starts from), the stored launch, and the one the child is spawned with
/// behind the gateway.
struct Decorated {
    built: LaunchCommand,
    logical: LaunchCommand,
    physical: LaunchCommand,
    /// The spawned command after the physical stage ran a second time on the spawned plan.
    physical_again: LaunchCommand,
}

/// The decorations S0 to S5 as a start runs them (`Supervisor::prepare_launch` on the built
/// command's `Primary` plan) and S6 (`LaunchPlan::physical` on that launched plan, as
/// `spawn_primary` calls it) on one built command.
fn decorate_through_the_plan(rig: &Rig, built: LaunchCommand) -> Decorated {
    let prepared = prepare_through_the_plan(rig, built);
    let private = Port::from(PRIVATE_PORT);
    let spawned = prepared.plan.physical(private);
    Decorated {
        built: prepared.plan.built().clone(),
        logical: prepared.plan.command().clone(),
        physical: spawned.command().clone(),
        physical_again: spawned.physical(private).command().clone(),
    }
}

/// The launch a start prepares for `built`; the stage directory of its writeback lives as long as
/// the value does.
fn prepare_through_the_plan(rig: &Rig, built: LaunchCommand) -> PreparedLaunch {
    let mut supervisor = rig.owner.lock_recover();
    let plan = LaunchPlan::from_built(
        &supervisor.config,
        &supervisor.builds,
        built,
        LaunchRole::Primary,
    );
    supervisor
        .prepare_launch(&plan, Port::from(PRIVATE_PORT))
        .unwrap()
}

/// S0, which the decoration makes on every command, a captured one included.
fn s0(args: &[String]) -> Vec<String> {
    crate::identity::without_staging_transport(args)
}

/// Which of the two commands of `Decorated` a row pins.
#[derive(Clone, Copy)]
enum View {
    Stored,
    Spawned,
}

/// One golden row: a command built in a world, the rig it is decorated in and the view pinned.
struct Row {
    name: &'static str,
    view: View,
    // The rig goes before the world: it shuts down while its directories still exist.
    rig: Rig,
    world: World,
    built: LaunchCommand,
}

/// A row's two runs, masked.
struct Runs {
    first: Vec<String>,
    second: Vec<String>,
}

impl Row {
    fn view_of(&self, decorated: &Decorated) -> Vec<String> {
        let command = match self.view {
            View::Stored => &decorated.logical,
            View::Spawned => &decorated.physical,
        };
        self.world.mask_all(&command.args)
    }

    /// The decoration on the built command, and again as a restart runs it: from the command the
    /// first start's plan keeps as built, which is not the decorated one (the check that makes
    /// the equality of the two runs mean something).
    fn runs(&self) -> Runs {
        let first = self.decorate();
        assert_eq!(
            first.built, self.built,
            "{}: built is kept as it was",
            self.name
        );
        let restart = decorate_through_the_plan(&self.rig, first.built.clone());
        Runs {
            first: self.view_of(&first),
            second: self.view_of(&restart),
        }
    }

    /// The first run against the golden row of the same name.
    fn assert_first_run(&self) -> Vec<String> {
        let first = self.view_of(&self.decorate());
        assert_eq!(first, golden(self.name).first, "{}: first run", self.name);
        first
    }

    fn decorate(&self) -> Decorated {
        decorate_through_the_plan(&self.rig, self.built.clone())
    }
}

/// A row before its command is built: the catalog it is built from and the rig it runs in.
struct RowBuilder {
    name: &'static str,
    world: World,
    config: Config,
    tenancy: Tenancy,
    view: View,
    log_dir: bool,
}

/// A function that makes the catalog of a world.
type Catalog = fn(&World) -> Config;

/// Starts a row in a new world, with the catalog `make` returns for it.
fn row(name: &'static str, make: impl FnOnce(&World) -> Config) -> RowBuilder {
    let world = World::new();
    let config = make(&world);
    RowBuilder {
        name,
        world,
        config,
        tenancy: Tenancy::Plain,
        view: View::Stored,
        log_dir: false,
    }
}

impl RowBuilder {
    fn conversations(mut self) -> Self {
        self.config = conversation_catalog(self.config, &self.world);
        self.tenancy = Tenancy::Conversations;
        self
    }

    fn spawned(mut self) -> Self {
        self.view = View::Spawned;
        self
    }

    fn with_log_dir(mut self) -> Self {
        self.log_dir = true;
        self
    }

    /// The row's command, built from the catalog as configured so far.
    fn build(self, req: &LaunchRequest) -> Row {
        self.build_with(req, |_| {})
    }

    /// Like `build`, after `edit` changed the built command: a captured command carries edits
    /// the builder does not make.
    fn build_with(self, req: &LaunchRequest, edit: impl FnOnce(&mut LaunchCommand)) -> Row {
        let mut built = build_command(&self.config, req).unwrap();
        edit(&mut built);
        let rig = Rig::new(self.config, &self.world, self.tenancy);
        if self.log_dir {
            rig.set_log_dir(self.world.root.join("state"));
        }
        Row {
            name: self.name,
            view: self.view,
            world: self.world,
            rig,
            built,
        }
    }
}

fn count(args: &[String], option: &str) -> usize {
    args.iter().filter(|arg| arg.as_str() == option).count()
}

/// The arguments from the first `option` on.
fn from_option<'a>(args: &'a [String], option: &str) -> &'a [String] {
    let at = args.iter().position(|arg| arg == option).unwrap();
    &args[at..]
}

fn balanced(model: &str) -> LaunchRequest {
    request(model, "balanced", &[])
}

// S1: the conversation slot path.

/// The synthetic catalog with `llama-test` stating one slot: a llama.cpp launch without `-np`
/// runs four, and only a launch of one slot exports its conversations (WIN-218).
fn one_slot_catalog(world: &World) -> Config {
    let mut config = catalog(world);
    let args = &mut model_mut(&mut config, "llama-test").args;
    args.extend(strings(&["-np", "1"]));
    config
}

fn s1_rows() -> Vec<Row> {
    let cache_off = row("s1 llama", |world| {
        let mut config = one_slot_catalog(world);
        config.settings.prompt_cache = false;
        config
    });
    let builder_put_it = row(
        "s1 llama, the builder put the slot path in",
        one_slot_catalog,
    );
    let row_owns_it = row("s1 llama, the row owns the slot path", |world| {
        let mut config = one_slot_catalog(world);
        let own = world.disk.join("own-slots").display().to_string();
        let args = &mut model_mut(&mut config, "llama-test").args;
        args.extend(strings(&["--slot-save-path", &own]));
        config
    });
    let strata = row("s1 strata", |world| {
        let mut config = strata_catalog(world);
        config.settings.prompt_cache = false;
        config
    });
    [cache_off, builder_put_it, row_owns_it, strata]
        .map(|builder| builder.conversations().build(&balanced("llama-test")))
        .into()
}

#[test]
fn s1_adds_the_conversation_slot_path_once_for_llama_and_strata_only() {
    for row in s1_rows() {
        let first = row.assert_first_run();
        assert_eq!(count(&first, "--slot-save-path"), 1, "{}", row.name);
    }
    // No other backend exports its conversations, so even behind the gateway they get no slot path.
    for key in ["vllm-test", "ninfer-test", "freetoken-test"] {
        let other = self::row("s1 other", catalog)
            .conversations()
            .build(&balanced(key));
        let decorated = other.decorate();
        assert_eq!(
            count(&decorated.logical.args, "--slot-save-path"),
            0,
            "{key}"
        );
        if key != "ninfer-test" {
            assert_eq!(decorated.logical.args, other.built.args, "{key}");
        }
    }
    let poly = row("s1 polystrata", polystrata_catalog)
        .conversations()
        .build(&balanced("polystrata-test"));
    assert_eq!(poly.decorate().logical.args, poly.built.args);
}

/// The cache of a conversation start is prepared against the plan decorated with the
/// conversation directory (Task 17), not against the built one: the directory is part of what a
/// saved state fits.
#[test]
fn the_cache_of_a_conversation_start_is_identified_by_the_decorated_plan() {
    for row in s1_rows() {
        let prepared = prepare_through_the_plan(&row.rig, row.built.clone());
        let cache = prepared.prompt_cache.as_ref().expect(row.name);
        // S4 and S5, which come after, and S3 leave the identity alone.
        assert_eq!(
            cache.identity(),
            prepared.plan.cache_identity(),
            "{}",
            row.name
        );
        let adds_the_directory = count(&row.built.args, "--slot-save-path") == 0;
        assert_eq!(
            cache.identity() != crate::testkit::plan_of(&row.built).cache_identity(),
            adds_the_directory,
            "{}: the identity of the built command is the identity of the launch only when the \
             decoration added no directory",
            row.name
        );
    }
}

/// A conversation directory the cache cannot use is found in the command that runs, the
/// decorated one: the empty directory the decoration adds is refused, and the flag it injected is
/// the launch's own to take out again.
#[test]
fn an_empty_conversation_directory_is_refused_from_the_decorated_command() {
    let row = s1_rows().into_iter().next().unwrap();
    row.rig
        .owner
        .lock_recover()
        .config
        .settings
        .prompt_cache_dir = PathBuf::new();

    let prepared = prepare_through_the_plan(&row.rig, row.built.clone());

    let cache = prepared.prompt_cache.as_ref().unwrap();
    assert!(
        matches!(
            cache.preparation_error(),
            Some(CacheError::Directory(
                DirectoryError::SlotSavePathNeedsDirectory
            ))
        ),
        "{:?}",
        cache.preparation_error()
    );
    assert!(
        cache.strips_slot_save_path(),
        "the flag is the launch's own"
    );
}

/// The history profile of a start is the plan's: its built command's, however the decorations
/// changed the command that runs (Task 16 made the views read it; Task 17 the start).
#[test]
fn the_profile_of_a_start_is_the_one_of_the_built_command() {
    for row in s1_rows() {
        let prepared = prepare_through_the_plan(&row.rig, row.built.clone());
        let supervisor = row.rig.owner.lock_recover();
        let model = supervisor.config.model(&row.built.model_key).unwrap();
        let dir = &supervisor.config.settings.model_dir;
        let (artifact, projector) = (dir.join(&model.file), model.mmproj_path(dir));
        let of = |command: &LaunchCommand| {
            crate::model_profile::from_launch(command, &artifact, projector.as_deref())
        };
        assert_eq!(prepared.profile, Some(of(&row.built)), "{}", row.name);
        // The metrics flag and the directory of the saved states are outside a profile, so the
        // decorated command (which adds the conversation directory) has the profile of the
        // built one; the cache identity keeps the directory.
        assert_eq!(
            prepared.profile,
            Some(of(prepared.plan.command())),
            "{}",
            row.name
        );
    }
}

// S2: --metrics for llama.cpp.

fn s2_rows() -> Vec<Row> {
    let plain = row("s2 llama", catalog).build(&balanced("llama-test"));
    let has_it = row("s2 llama, the row has --metrics", |world| {
        let mut config = catalog(world);
        let preset = strings(&["--metrics", "-ngl", "99"]);
        config.presets.insert("metrics".into(), preset);
        config
    })
    .build(&request("llama-test", "metrics", &[]));
    vec![plain, has_it]
}

#[test]
fn s2_appends_metrics_last_and_once_for_llama_even_when_the_row_has_it() {
    for row in s2_rows() {
        let first = row.assert_first_run();
        assert_eq!(count(&first, "--metrics"), 1, "{}", row.name);
        assert_eq!(
            first.last().map(String::as_str),
            Some("--metrics"),
            "{}",
            row.name
        );
    }
    // Only llama.cpp serves /metrics when asked to; the rest serve it unasked or not at all.
    let others: [(Catalog, &str); 4] = [
        (catalog, "vllm-test"),
        (catalog, "freetoken-test"),
        (strata_catalog, "llama-test"),
        (polystrata_catalog, "polystrata-test"),
    ];
    for (make, key) in others {
        let other = row("s2 other", make).build(&balanced(key));
        assert_eq!(other.decorate().logical.args, other.built.args, "{key}");
    }
}

// S3: NInfer's request log and stats interval.

/// A command a start already decorated once names the request log it was given.
fn names_a_request_log(command: &mut LaunchCommand) {
    let named = strings(&["--request-log-jsonl", "/synthetic/old.jsonl"]);
    command.args.extend(named);
}

fn s3_rows() -> Vec<Row> {
    let plain = row("s3 ninfer", ninfer_catalog)
        .with_log_dir()
        .build(&balanced("ninfer-test"));
    let own_interval = row("s3 ninfer, the row sets its own interval", |world| {
        let mut config = ninfer_catalog(world);
        let args = &mut model_mut(&mut config, "ninfer-test").args;
        args.extend(strings(&["--log-stats-interval-ms", "250"]));
        config
    })
    .with_log_dir()
    .build(&balanced("ninfer-test"));
    let named = row("s3 ninfer, the command names a request log", ninfer_catalog)
        .with_log_dir()
        .build_with(&balanced("ninfer-test"), names_a_request_log);
    let no_log_dir = row("s3 ninfer without a log directory", ninfer_catalog)
        .build_with(&balanced("ninfer-test"), names_a_request_log);
    vec![plain, own_interval, named, no_log_dir]
}

#[test]
fn s3_appends_request_log_then_stats_interval_500_for_ninfer() {
    let rows = s3_rows();
    let plain = rows[0].assert_first_run();
    let tail = from_option(&plain, "--request-log-jsonl");
    assert_eq!(tail.len(), 4, "{plain:?}");
    assert_eq!(tail[2..], ["--log-stats-interval-ms", "500"]);
    // A restart starts from the built command, which has no interval yet: the same two options in
    // the same order (before Q3 the stored command had the interval, and the log came after it).
    assert_eq!(rows[0].runs().second, plain);
    // A launch that sets its own interval keeps it, and only the log is appended.
    let own = rows[1].assert_first_run();
    assert_eq!(count(&own, "--log-stats-interval-ms"), 1, "{own:?}");
    assert_eq!(own[own.len() - 2], "--request-log-jsonl", "{own:?}");
    // The log the command names is replaced by this launch's own.
    let named = rows[2].assert_first_run();
    assert_eq!(count(&named, "--request-log-jsonl"), 1, "{named:?}");
    assert!(
        !named.contains(&"/synthetic/old.jsonl".to_string()),
        "{named:?}"
    );
    // Without a log directory the command's entry goes and nothing replaces it.
    let none = rows[3].assert_first_run();
    assert_eq!(count(&none, "--request-log-jsonl"), 0, "{none:?}");
    assert_eq!(count(&none, "--log-stats-interval-ms"), 0, "{none:?}");
}

// S4: --slot-save-path and --expert-profile-save when the cache directory is unusable.

fn s4_rows() -> Vec<Row> {
    let llama = row("s4 llama", |world| {
        unusable_cache_catalog(catalog(world), world)
    })
    .build(&balanced("llama-test"));
    let strata = row("s4 strata", |world| {
        unusable_cache_catalog(strata_catalog(world), world)
    })
    .build(&balanced("llama-test"));
    let operator = row("s4 llama, the row owns the unusable slot path", |world| {
        let mut config = catalog(world);
        let blocker = world.root.write("blocker", b"a file, not a directory");
        let own = blocker.join("slots").display().to_string();
        let args = &mut model_mut(&mut config, "llama-test").args;
        args.extend(strings(&["--slot-save-path", &own]));
        config
    })
    .build(&balanced("llama-test"));
    vec![llama, strata, operator]
}

#[test]
fn s4_strips_slot_save_path_and_expert_profile_save_when_the_cache_dir_is_unusable() {
    for row in s4_rows() {
        let first = row.assert_first_run();
        assert!(
            row.rig
                .events()
                .contains("\"kind\":\"prompt_cache_unavailable\""),
            "{}: the failure is recorded",
            row.name
        );
        // Only the flag Inference Brain put in for its own directory is its to remove.
        let kept = usize::from(row.name.contains("owns"));
        assert_eq!(count(&first, "--slot-save-path"), kept, "{}", row.name);
        assert_eq!(count(&first, "--expert-profile-save"), 0, "{}", row.name);
    }
}

// S5: the staging transport of a Strata writeback.

/// A Strata launch with writeback asked for, on a checkout nothing vouches for. The synthetic
/// runtime holds none of the Strata serializer sources the staging qualification hashes, so the
/// stage path is declined at that digest gate (`qualified_sources`). The row keeps one parent
/// entry (`prompt_cache_max_entries = 1`), or `qualify_staging` would decline earlier, at
/// `NeedsOneParent`.
fn s5_row() -> Row {
    row("s5 strata", s5_catalog).build(&balanced("llama-test"))
}

fn s5_catalog(world: &World) -> Config {
    let mut config = strata_catalog(world);
    config.settings.prompt_cache_writeback = true;
    config.settings.prompt_cache_max_entries = 1;
    config.settings.prompt_cache_stage_dir = world.root.join("stage");
    config
}

/// The same launch on a checkout the qualification seam vouches for: the serializer sources, the
/// engine version (`engine/BUILD.json`) and the filesystems of the stage root and the durable
/// directory (`verify_stage_locations`) are the seam's, every other check is production's.
fn s5_qualified_row() -> Row {
    row("s5 strata, a checkout that qualifies", |world| {
        trust_runtime(&world.root.join("runtime"), "0.1.44");
        trust_stage_filesystems(&world.root.join("stage"));
        s5_catalog(world)
    })
    .build(&balanced("llama-test"))
}

#[test]
fn s5_declines_the_stage_path_for_a_strata_checkout_it_cannot_qualify() {
    let row = s5_row();
    let first = row.assert_first_run();
    assert_eq!(first, row.world.mask_all(&row.built.args));
    assert_eq!(count(&first, "--slot-save-stage-path"), 0);
    // Declined at the digest gate, not earlier (`NeedsOneParent`) or later (`EngineBuild`).
    let events = row.rig.events();
    assert!(
        events.contains("\"kind\":\"prompt_cache_writeback_unavailable\""),
        "{events}"
    );
    // The declined serializer revision of a Strata build is a fact **about that build**: the
    // conversation memory is still saved, only synchronously. It is therefore an information event
    // in the words that say what the build does — not a warning, and not the staging's own
    // sentence, which is for the logs. `supervisor/writeback.rs` holds the once-per-build rule,
    // and `writeback_tests` runs it.
    assert!(
        events.contains("\"kind\":\"prompt_cache_writeback_unavailable\",\"severity\":\"info\""),
        "{events}"
    );
    assert!(events.contains(SYNCHRONOUS_SAVE_WORDS), "{events}");
    assert!(
        !events.contains("unqualified Strata serializer revision"),
        "the staging's sentence stays in the logs, {events}"
    );
}

#[test]
fn s5_adds_the_stage_path_once_for_a_strata_checkout_that_qualifies() {
    let row = s5_qualified_row();
    let first = row.assert_first_run();
    assert_eq!(count(&first, "--slot-save-stage-path"), 1);
    assert_eq!(
        first[first.len() - 2..],
        ["--slot-save-stage-path", "@root/stage/@launch"]
    );
    // The stage path is the one thing added to the built command.
    assert_eq!(
        first[..first.len() - 2],
        row.world.mask_all(&row.built.args)
    );
    let events = row.rig.events();
    assert!(
        !events.contains("prompt_cache_writeback_unavailable"),
        "{events}"
    );
    // The directory is the launch's own, and exists for as long as the launch does.
    let prepared = prepare_through_the_plan(&row.rig, row.built.clone());
    let directory = from_option(&prepared.plan.command().args, "--slot-save-stage-path");
    assert!(Path::new(&directory[1]).is_dir(), "{directory:?}");
}

// S6: the gateway's host and port.

fn s6_rows() -> Vec<Row> {
    let llama = row("s6 llama, inline port and a host", catalog)
        .spawned()
        .build(&request(
            "llama-test",
            "balanced",
            &["--port=9000", "--host", "0.0.0.0"],
        ));
    let vllm = row("s6 vllm, inline host and a port", |world| {
        let mut config = catalog(world);
        let args = strings(&["--host=0.0.0.0", "--max-model-len=2048"]);
        model_mut(&mut config, "vllm-test").args = args;
        config
    })
    .spawned()
    .build(&request("vllm-test", "balanced", &["--port", "9001"]));
    vec![llama, vllm]
}

#[test]
fn s6_rewrites_host_and_port_including_inline_forms_and_is_idempotent() {
    let port = Port::from(PRIVATE_PORT);
    for row in s6_rows() {
        let first = row.assert_first_run();
        let tail = from_option(&first, "--host");
        assert_eq!(
            tail,
            ["--host", "127.0.0.1", "--port", "18090"],
            "{}",
            row.name
        );
        for option in ["--host", "--port"] {
            assert_eq!(count(&first, option), 1, "{}: {option}", row.name);
        }
        assert!(first.iter().all(|arg| !arg.starts_with("--host=")));
        assert!(first.iter().all(|arg| !arg.starts_with("--port=")));
        let decorated = row.decorate();
        assert_eq!(decorated.physical.port, port, "{}", row.name);
        assert_eq!(
            decorated.physical_again, decorated.physical,
            "{}: a second rewrite changes nothing",
            row.name
        );
    }
}

// The second run.

fn all_rows() -> Vec<Row> {
    let mut rows = s1_rows();
    rows.extend(s2_rows());
    rows.extend(s3_rows());
    rows.extend(s4_rows());
    rows.push(s5_row());
    rows.push(s5_qualified_row());
    rows.extend(s6_rows());
    rows
}

/// A restart (lease resume, probe restore, wake) starts from the command the first start was
/// built as, so it decorates exactly as the first start did (Q3). Before the decorations were
/// plan transforms it started from the first start's stored output: S3 then appended the stats
/// interval to a command that had it, and a qualified S5 stacked a second stage path.
#[test]
fn a_restart_decorates_like_the_first_start() {
    for row in all_rows() {
        let runs = row.runs();
        let golden = golden(row.name);
        assert_eq!(runs.first, golden.first, "{}: first run", row.name);
        assert_eq!(runs.second, golden.second, "{}: second run", row.name);
        assert_eq!(runs.first, runs.second, "{}: a repeat", row.name);
    }
}

#[test]
fn a_command_that_carries_the_stage_path_of_an_earlier_launch_loses_it() {
    // What a captured command carries after a start that staged its writeback. Here S5 declines,
    // so the path is added by hand.
    let row = s5_row();
    let mut stored = row.built.clone();
    stored.args.extend(strings(&[
        "--slot-save-stage-path",
        "/synthetic/stage/launch-1",
    ]));
    let decorated = decorate_through_the_plan(&row.rig, stored);
    assert_eq!(count(&decorated.logical.args, "--slot-save-stage-path"), 0);
    assert_eq!(decorated.logical.args, row.built.args);
}

#[test]
fn s0_strips_the_staging_transport_in_both_spellings() {
    let args = strings(&[
        "-m",
        "model.gguf",
        "--slot-save-stage-path",
        "/synthetic/stage/a",
        "--port",
        "8081",
        "--slot-save-stage-path=/synthetic/stage/b",
        "--metrics",
    ]);
    let stripped = strings(&["-m", "model.gguf", "--port", "8081", "--metrics"]);
    assert_eq!(s0(&args), stripped);
    assert_eq!(s0(&stripped), stripped, "nothing left to strip");
    // A flag that ends the line has no value to take with it.
    assert_eq!(
        s0(&strings(&["--metrics", "--slot-save-stage-path"])),
        ["--metrics"]
    );
    // The other launches carry no stage path: S0 leaves them as built.
    let world = World::new();
    for config in [catalog(&world), strata_catalog(&world)] {
        let built = build_command(&config, &request("llama-test", "balanced", &[])).unwrap();
        assert_eq!(s0(&built.args), built.args);
    }
}
