//! The facts the Engines screen reads beyond the product snapshot: how far each registered build is
//! known, whether its program is there, the version this release has tried for each engine, the
//! steps of a guided setup that can be seen from here, and the opt-in for offers of newer versions.
//! `desktop/ui/src/api/engines.ts` is the reader of this document; its keys are the keys
//! below, and `desktop/ui/src/api/wire/engines.json`, written by `engine_facts::wire_tests`, is the proof
//! that the two halves agree.
//!
//! Start at [`Sources::facts`]. Every fact is read from something the product holds:
//!
//! - **Verification** (`tested`, `untested`, `unverified`) is the daemon's own `BuildVerification`
//!   (`backends::builds`), read now from the files of each registered runtime with no program
//!   started, then tied to the versions this release has tried (`verification`). An engine whose
//!   spec declares no rules to read (vLLM, FreeToken) has nothing read: its verdict comes from the
//!   registration alone.
//! - **The tried version** is the pin of the install recipe (`product::recipes::tested_version`),
//!   or, for Strata, the versions its spec qualifies.
//! - **Health** is whether the registered program is still an executable file. Nothing else is
//!   checked, so a requirement that is missing (a CUDA toolkit) is not a fact this document states.
//!   A runtime of the catalog (`RuntimeOwnership::Configured`, `product::configured_runtimes`) is
//!   read like an adopted one; its version, when a file states one, counts as a fact, and a program
//!   that is gone is `program_missing` with its path as the subject.
//! - **Offers** are listed only while the setting is on and a [`feed::ReleaseFeed`] names a newer
//!   version. The product's feed is [`feed::CachedLlamaFeed`]: the document one background check of
//!   llama.cpp's releases wrote under the data root. It is opened **once per read**
//!   ([`feed::FeedReads`]) and no network is read here: `offers_available` is the recipes' rule —
//!   this product installs llama.cpp on this platform — and an offer exists only when a document
//!   names a build above the installed one and above the pin, and pins a file for that build's
//!   variant. Each engine carries whether the feed covers it (`newer_source`), so the window can
//!   tell "nothing newer" from "nothing was looked up for this engine".
//! - **The guided route** is what `product::recipes::guided_route` names for the system, with the
//!   steps detected from the hardware inventory and `wsl.exe` (`guided`). It is absent on Linux.
//!
//! What this document does not state, because the product reads neither: where a build runs
//! (`runs_on` of a build), when it was installed, and which variant of its engine it is. The screen
//! draws them as absent.
//!
//! The reads touch files and, on Windows, run one `wsl.exe --list --verbose` (5 seconds at most, its
//! output capped). A file a rule reads is opened only when it is a regular file of at most 4 GiB and
//! is never waited for (`platform::fs::open_regular_within`): a FIFO, a device or a file past the cap
//! reads as unknown, so a hostile path in a registration cannot hold the read. The service takes its
//! snapshot lock for the moment it copies the runtimes and the inventory out and holds no lock while
//! it reads; nothing here starts a model, a daemon, an installer or an engine. The builds are cached
//! by the program's and the runtime directory's size and time (`EngineBuilds`), so a second read of
//! an unchanged runtime reads nothing again.

mod compute;
mod feed;
mod guided;
mod verification;

#[cfg(test)]
mod guided_tests;
#[cfg(all(test, unix))]
mod reads_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wire_tests;

pub use compute::{BuildCompute, BuildSwitch, ComputeOn, ProcessorWhy};
pub(crate) use feed::{
    CachedFeeds, FeedDocument, FeedError, FeedReads, GitHubApi, ReleaseFeed, ReleasesDocument,
    Target, archives_document_path, check_release_archives, check_releases, document_path,
    read_archives_document, read_document,
};
#[cfg(test)]
pub(crate) use feed::{FeedAsset, NoFeed};
#[cfg(test)]
pub(crate) use guided::{Distribution, WslError};
pub use guided::{GuidedSetup, GuidedStep, StepId};
pub(crate) use guided::{SystemWsl, WslReader};

use super::ProductPaths;
use super::recipes::{GpuStack, guided_route, llama_pin, tested_version};
use super::types::{
    HardwareInventory, InstallPlan, ProductPlatform, RuntimeOwnership, RuntimeRegistration,
};
use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backends::builds::{EngineBuilds, ProbeCtx, ProbeHost, ProbeOutput};
use crate::config::BackendRuntime;
use crate::platform::exec::{find_executable_on_path, is_executable_file};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How far a build is known: tried with Inference Brain, not tried, not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    /// The version is one this release has tried, and it is a fact: the product installed the
    /// build, or the files of the build said so. For an engine that declares no rules to read
    /// (vLLM, FreeToken) a build the product installed is `Tested` on the installation alone;
    /// nothing of it is read.
    Tested,
    /// The version is not one this release has tried.
    Untested,
    /// The build could not be read, or its version is only somebody's word.
    Unverified,
}

/// Why a build does not work, by a stable word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairCode {
    /// The registered program is not an executable file any more.
    ProgramMissing,
}

/// Whether a build works, and when it does not, why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BuildHealth {
    /// Nothing is known to be wrong.
    Ok,
    /// The build does not work.
    Broken {
        /// The stable word of the cause.
        code: RepairCode,
        /// What it is about: the program that is missing, as registered.
        subject: String,
    },
}

/// A version newer than anything tried: an offer, never installed by itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewerVersion {
    /// The version the feed names.
    pub version: String,
    /// The plan to install it, which the window hands to `install_runtime` and invents none of.
    pub plan: InstallPlan,
}

/// One registered runtime, as the product reads it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineBuildFact {
    /// The registration this is about.
    pub runtime_id: String,
    /// How far the build is known.
    pub verification: Verification,
    /// The version this release pins for the engine, `None` where it has no recipe and no route.
    pub pinned_version: Option<String>,
    /// A newer version of the engine; `None` unless offers are on, the build is managed and the
    /// feed names one.
    pub newer: Option<NewerVersion>,
    /// Whether the build works.
    pub health: BuildHealth,
    /// Where a llama.cpp build the product installed runs on this PC: on the card, or on the
    /// processor with the reason and the way to the card. Absent for any other build and for a GPU
    /// build nothing was asked of (`compute`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute: Option<BuildCompute>,
    /// A model of the catalog that runs on this build has answered on this PC: the speed history
    /// (`model_history`) holds output tokens of it. What "a model runs here" rests on, beside the
    /// installation check of `verification` (`answered_runtimes`).
    #[serde(default)]
    pub answered_here: bool,
}

/// The catalog keys that have answered on this PC: a profile of the speed history with
/// output tokens — the engine's decode figures, or the output its requests reported
/// (`reported_output_tokens`), which is all an engine without decode timings gives (FreeToken) and,
/// counted by the public port, all an engine without figures gives (vLLM,
/// `active_energy::gateway_output`) — and the loaded model whose answers the public port counted
/// output tokens of since the daemon started (`request_telemetry.gateway`), before the history
/// holds them.
pub(crate) fn answered_models(
    profiles: &[crate::model_history::ModelProfileHistory],
    status: Option<&crate::protocol::status::StatusDto>,
) -> std::collections::BTreeSet<String> {
    let mut answered: std::collections::BTreeSet<String> = profiles
        .iter()
        .filter(|profile| {
            profile.history.decode_tokens > 0
                || profile.history.electricity.reported_output_tokens > 0
        })
        .map(|profile| profile.model.clone())
        .collect();
    if let Some(telemetry) = status.map(|status| &status.request_telemetry)
        && telemetry.gateway.completion_tokens > 0
        && let Some(model) = &telemetry.model
    {
        answered.insert(model.clone());
    }
    answered
}

/// The runtimes on which a model of `models` has answered on this PC: `answered` names the catalog
/// keys the speed history holds output tokens of, and a row of one of them runs on its runtime.
pub(crate) fn answered_runtimes<'a>(
    models: &[crate::product::ModelSummary],
    answered: impl Iterator<Item = &'a str>,
) -> std::collections::BTreeSet<String> {
    answered
        .filter_map(|key| models.iter().find(|row| row.key == key))
        .map(|row| row.runtime_id.clone())
        .collect()
}

/// One engine (a backend kind), as the product reads it for this system.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineBackendFact {
    /// `BackendKind::as_str`.
    pub backend: String,
    /// The version a new install gets, the one this release has tried; `None` where it has no
    /// recipe and no route on this system.
    pub pinned_version: Option<String>,
    /// Whether this product has a source of newer versions for this engine (a release feed that
    /// covers it). `false` where it has none: the window must then not claim of this engine that
    /// a check found nothing newer, because nothing was looked up for it.
    pub newer_source: bool,
    /// Where it runs once set up by hand (`WSL2`); empty for an engine that installs by itself.
    pub runs_on: Vec<String>,
    /// The guided setup, for an engine that has one here.
    pub guided: Option<GuidedSetup>,
}

/// What the checks of the release feeds came to, for the card that says so: whether one is running
/// or waiting, when the last one that wrote both documents ended, when the next one may start
/// (GitHub's hourly limit for this address), and the words of the last refusal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedFacts {
    /// A check is running right now, or one waits behind it.
    pub checking: bool,
    /// When the last check that wrote both documents ended, in Unix milliseconds; `None` while one
    /// of them is missing, because then nothing was looked up for every engine the feeds cover.
    #[serde(default)]
    pub checked_ms: Option<u64>,
    /// When the next check may start, while this hour's share is used up; `None` while one may
    /// start now.
    #[serde(default)]
    pub retry_at_ms: Option<u64>,
    /// The words of the last check that refused; `None` when the last one answered.
    #[serde(default)]
    pub refused: Option<String>,
}

/// Everything the Engines screen reads beyond the snapshot.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineFacts {
    /// The opt-in: newer, untested versions appear as offers. Off by default.
    pub offers_enabled: bool,
    /// Whether the product can name a newer version at all. `false`: the switch has nothing behind
    /// it, however it stands.
    pub offers_available: bool,
    /// One per registered runtime whose backend this build knows.
    pub builds: Vec<EngineBuildFact>,
    /// One per backend kind.
    pub backends: Vec<EngineBackendFact>,
    /// What the checks of the release feeds came to; the state of a check is the service's, so a
    /// reader that makes the facts from its own feed states none of it.
    #[serde(default)]
    pub feed: FeedFacts,
    /// Why the catalog (with the machine overlay and the user catalog beside it) does not load as the
    /// daemon loads it, or could not be read again after the daemon reloaded it, for the logs: the
    /// engines of `builds` are then the ones the catalog file names itself (or the last ones read),
    /// and the overlay's say-so may be missing. The window words its own sentence and shows none of
    /// this text; the shell logs it once for as long as it stays the same. Absent when the catalog loads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration_error: Option<String>,
}

/// The longest one read of `wsl.exe` may take.
pub(crate) const WSL_DEADLINE: Duration = Duration::from_secs(5);

/// The readers the facts are made from: the system, a feed of releases, and the reader of WSL. A
/// test hands in its own of each.
pub(crate) struct Sources {
    platform: ProductPlatform,
    builds: EngineBuilds,
    feed: Box<dyn ReleaseFeed>,
    wsl: Box<dyn WslReader>,
    /// What the libraries of the PC offer a GPU build, read when a build of the product's own is
    /// asked where it runs.
    stack: Box<dyn Fn() -> GpuStack + Send + Sync>,
}

/// What one facts read carries into each of its builds: the person's switch, and the feed opened
/// once for the whole read.
struct FeedOfRead<'a> {
    /// The opt-in for offers of newer, untested versions.
    offers_enabled: bool,
    /// What this read opened of the feed, shared by every build of the read.
    feed: &'a FeedReads<'a>,
}

/// A host that runs no program: a rule that needs a process reads as unknown. The shell reads files,
/// never starts an engine to ask it what it is.
struct NoPrograms;

impl ProbeHost for NoPrograms {
    fn run(&self, _program: &Path, _args: &[&str], _deadline: Duration) -> io::Result<ProbeOutput> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

impl Sources {
    /// The readers of this system: its platform, the files of the registered runtimes, the feeds
    /// over the product's `paths` (the documents a check wrote, read from the data root), and
    /// `wsl.exe`.
    pub(crate) fn system(paths: &ProductPaths) -> Self {
        let platform = ProductPlatform::current();
        Self::with(
            platform.clone(),
            Box::new(CachedFeeds::new(paths.clone(), &platform)),
            Box::new(SystemWsl),
        )
    }

    /// The readers of `platform` over the given feed and WSL reader; the builds are always read from
    /// the files, with no program started.
    pub(crate) fn with(
        platform: ProductPlatform,
        feed: Box<dyn ReleaseFeed>,
        wsl: Box<dyn WslReader>,
    ) -> Self {
        Self::over(platform, feed, wsl, BackendKind::spec)
    }

    /// [`with`](Self::with), reading the rules of `specs` instead of the backends' own: how a test
    /// declares a rule that needs a process and sees that none is started. The host is the one
    /// every build here is read with, [`NoPrograms`].
    pub(crate) fn over(
        platform: ProductPlatform,
        feed: Box<dyn ReleaseFeed>,
        wsl: Box<dyn WslReader>,
        specs: impl Fn(BackendKind) -> &'static EngineSpec + Send + Sync + 'static,
    ) -> Self {
        Self {
            platform,
            builds: EngineBuilds::probing_specs(Arc::new(NoPrograms), specs),
            feed,
            wsl,
            stack: Box::new(GpuStack::read),
        }
    }

    /// These sources over the libraries `stack` describes instead of this PC's: what a test hands in.
    #[cfg(test)]
    pub(crate) fn with_gpu_stack(mut self, stack: GpuStack) -> Self {
        self.stack = Box::new(move || stack.clone());
        self
    }

    /// The facts of `runtimes` on this system, with the offers on or off. Reads files and, on
    /// Windows, `wsl.exe`; see the module header for what that touches.
    pub(crate) fn facts(
        &self,
        runtimes: &[RuntimeRegistration],
        hardware: &HardwareInventory,
        offers_enabled: bool,
    ) -> EngineFacts {
        let known: Vec<(BackendKind, &RuntimeRegistration, BackendRuntime)> = runtimes
            .iter()
            .filter_map(|registration| {
                let kind = registration.backend.parse::<BackendKind>().ok()?;
                Some((kind, registration, backend_runtime(kind, registration)))
            })
            .collect();
        let reading: Vec<BackendRuntime> = known
            .iter()
            .map(|(_, _, runtime)| runtime.clone())
            .collect();
        self.builds.read_now(&reading, &ProbeCtx::new(|| false));
        // The feed is opened once for this read: every build's offer comes from that one answer.
        let feed = self.feed.reads();
        let read = FeedOfRead {
            offers_enabled,
            feed: &feed,
        };
        // The libraries are looked at once, and only when a build of the product's own asks.
        let stack = known
            .iter()
            .any(|(kind, registration, _)| computes(*kind, registration))
            .then(|| (self.stack)());
        EngineFacts {
            offers_enabled,
            offers_available: feed.available,
            builds: known
                .iter()
                .map(|(kind, registration, runtime)| {
                    let mut fact = self.build_fact(*kind, registration, runtime, &read);
                    fact.compute = stack
                        .as_ref()
                        .filter(|_| computes(*kind, registration))
                        .and_then(|stack| self.compute_of(registration, hardware, stack));
                    fact
                })
                .collect(),
            backends: BackendKind::ALL
                .into_iter()
                .map(|kind| self.backend_fact(kind, &feed))
                .collect(),
            feed: FeedFacts::default(),
            configuration_error: None,
        }
    }

    fn build_fact(
        &self,
        kind: BackendKind,
        registration: &RuntimeRegistration,
        runtime: &BackendRuntime,
        read: &FeedOfRead<'_>,
    ) -> EngineBuildFact {
        let build = self.builds.build_for(kind, runtime);
        let variant = (kind == BackendKind::LlamaCpp)
            .then(|| feed::installed_variant(registration))
            .flatten();
        let pinned = match variant {
            // One build of llama.cpp may stand at another release than the others.
            Some(variant) => Some(llama_pin(&self.platform, variant)),
            None => tested_version(kind, &self.platform),
        };
        // A managed archive can be verified at installation before model launches are qualified.
        let tried = if self.platform == ProductPlatform::Windows && kind != BackendKind::LlamaCpp {
            Vec::new()
        } else {
            verification::tried(kind, pinned)
        };
        let managed = registration.ownership == RuntimeOwnership::Managed;
        let newer = if read.offers_enabled && managed {
            read.feed.newer(kind, registration)
        } else {
            None
        };
        EngineBuildFact {
            runtime_id: registration.id.clone(),
            verification: verification::of(&verification::Reading {
                build: &build,
                rules: !kind.spec().features.is_empty(),
                managed: managed || read_from_files(registration),
                version: &registration.version,
                tried: &tried,
                pinned_install: managed && pinned == Some(registration.version.as_str()),
            }),
            pinned_version: pinned.map(str::to_owned),
            newer,
            health: health_of(&registration.program),
            compute: None,
            answered_here: false,
        }
    }

    /// Where the build of `registration` runs on this PC (`compute`).
    fn compute_of(
        &self,
        registration: &RuntimeRegistration,
        hardware: &HardwareInventory,
        stack: &GpuStack,
    ) -> Option<BuildCompute> {
        compute::of(
            registration.runtime_dir.as_deref()?,
            &self.platform,
            hardware,
            stack,
            &registration.previous,
        )
    }

    fn backend_fact(&self, kind: BackendKind, feed: &FeedReads<'_>) -> EngineBackendFact {
        let route = guided_route(kind, &self.platform);
        EngineBackendFact {
            backend: kind.as_str().to_owned(),
            pinned_version: tested_version(kind, &self.platform).map(str::to_owned),
            // Whether the feed covers this engine: the window offers newer versions of an engine
            // the feed knows, and says that it looks up none for an engine it does not know.
            newer_source: feed.covers(kind),
            runs_on: if self.platform == ProductPlatform::Windows && kind == BackendKind::Vllm {
                vec!["CUDA 13.2".into()]
            } else {
                Vec::new()
            },
            guided: route.map(|route| guided::steps(&route.command, route.version, &*self.wsl)),
        }
    }
}

/// Whether the version of `registration` was read from the build's own files: a build of the
/// catalog states what its files said, or nothing (`product::configured_runtimes`).
fn read_from_files(registration: &RuntimeRegistration) -> bool {
    registration.ownership == RuntimeOwnership::Configured && !registration.version.is_empty()
}

/// Whether the product says where a build runs: a llama.cpp build it installed itself. An adopted
/// build is the owner's, and the other engines come in one build.
fn computes(kind: BackendKind, registration: &RuntimeRegistration) -> bool {
    kind == BackendKind::LlamaCpp && registration.ownership == RuntimeOwnership::Managed
}

/// The runtime a registration is, as the daemon's catalog would declare it.
fn backend_runtime(kind: BackendKind, registration: &RuntimeRegistration) -> BackendRuntime {
    let mut runtime = BackendRuntime::declared(kind, registration.program.clone());
    runtime.runtime_dir = registration.runtime_dir.clone();
    runtime
}

/// Whether the registered program is still there to be run: a bare name is looked up on `PATH`, a
/// path must be an executable file.
fn health_of(program: &Path) -> BuildHealth {
    let present = if program.components().count() == 1 {
        find_executable_on_path(program.as_os_str(), std::env::var_os("PATH").as_deref()).is_some()
    } else {
        is_executable_file(program)
    };
    if present {
        BuildHealth::Ok
    } else {
        BuildHealth::Broken {
            code: RepairCode::ProgramMissing,
            subject: program.display().to_string(),
        }
    }
}
