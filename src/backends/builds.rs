//! The engine builds the daemon has read: for each backend runtime in the catalog, what the
//! installed engine can do (an [`EngineBuild`]), found by the rules its `EngineSpec` declares
//! (`backend_kind::features`).
//!
//! [`EngineBuilds::refresh`] is called where a catalog is loaded or reloaded
//! (`control_plane::reload_config`). It reads nothing itself: it hands the catalog's runtimes to
//! the one background prober (`schedule`) and returns, so a reload, and the first `/switch` after a
//! catalog edit, never waits for a rule to be read. Until a pass has finished, a runtime's build is
//! the static one. A refresh asked for while a pass runs replaces any other waiting: the newest
//! catalog is the one worth reading. The prober is never called under the Supervisor lock, from
//! `models_dto` or from a launch's `resolve`: those ask [`EngineBuilds::build_for`], which answers
//! from memory and returns the static build (every declared feature `Unknown`) for a runtime
//! nothing has been read from. [`evaluate`] is the one exception: it reads the files of one rule
//! now, takes no lock and caches nothing, and is what the staged-capture qualification calls at
//! the launch decoration (under the Supervisor lock, as its digests always were) and the doctor's
//! variant note calls at its report. [`EngineBuilds::read_now`] is the other way in: a pass on the
//! caller's own thread, for a caller that has no catalog to refresh and no lock to keep short (the
//! desktop shell's Engines facts, `product::engine_facts`), which then asks [`EngineBuilds::build_for`]
//! for what the pass found.
//!
//! How rules are read (M-21):
//! - a process starts only through [`ProbeHost`], whose system implementation is
//!   `platform::process::spawn_owned` and `wait_with_output_within`: owned, with a deadline, and
//!   killed with its whole group when it misses it. Each probe has [`PROBE_DEADLINE`] and starts
//!   only when that much of the pass's [`REFRESH_BUDGET`] is left;
//! - a rule that cannot be evaluated (no program, a probe that fails, a file that cannot be read)
//!   leaves its feature `Unknown`, which is shown as "unverified". Nothing here refuses a launch,
//!   and a version outside the spec's qualified set is `Untested`, a warning. A rule that was only
//!   put off (a model serves, the budget is short, a probe timed out) is `Unknown` too, and is read
//!   again at the next pass instead of being kept as a verdict;
//! - a file a rule reads is opened only when it is a regular file of at most 4 GiB
//!   (`platform::fs::open_regular_within`) and the read stops at that many bytes: a FIFO, a device
//!   or a longer file is a file that cannot be read, so the rule is `Unknown` and the pass never
//!   waits for a path somebody else chose;
//! - no process probe starts while a model serves: [`ProbeCtx`] answers that live, right before
//!   each probe, so a probe never starts next to a model already there; one that starts during a
//!   probe overlaps it for at most [`PROBE_DEADLINE`]. The file rules still read;
//! - a build is kept until its key changes: the program's size and modification time, the runtime
//!   directory's modification time (a console-script shim stays the same when the package behind
//!   it is upgraded) and the same two of every file a rule reads.
//!
//! Locks: `EngineBuilds::cache` and the prober's state (`schedule`) are leaves. Each is held for a
//! few statements, never across a stat, a read or a probe, and never while another lock is taken
//! or waited for.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::{EngineBuild, EngineSpec, VariantReading};
use crate::backend_kind::features::{
    BuildVerification, Feature, FeatureDecl, FeatureSet, FeatureState,
};
use crate::config::{BackendRuntime, Config};
use crate::sync::LockExt;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

pub(crate) mod options;
mod rules;
mod schedule;
#[cfg(test)]
pub(crate) mod tests;

use rules::Probing;
use schedule::{Request, Schedule};

/// The longest one probe runs before it is killed.
pub(crate) const PROBE_DEADLINE: Duration = Duration::from_secs(5);
/// The longest one refresh spends on probes in all.
pub(crate) const REFRESH_BUDGET: Duration = Duration::from_secs(20);

/// Whether the caller allows a version probe to run, and, when it does not, why — the reason the
/// window shows for a held probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeHold {
    /// No model serves and the daemon's state is known: the probe runs.
    Run,
    /// A model serves.
    Model,
    /// The daemon's state is not known yet: the probe waits for the background service.
    Waiting,
}

impl ProbeHold {
    /// Whether the probe is held back.
    pub fn holds(self) -> bool {
        !matches!(self, Self::Run)
    }
}

/// What the caller of a refresh knows about the machine, asked when the prober needs it: a pass
/// can run for seconds, and a model may start meanwhile.
#[derive(Clone)]
pub(crate) struct ProbeCtx {
    hold: Arc<dyn Fn() -> ProbeHold + Send + Sync>,
}

impl ProbeCtx {
    /// `serving` answers, each time it is asked, whether a model process exists (loading or
    /// ready) or a lifecycle operation is in flight. It runs on the prober's thread and must not
    /// wait for a lock.
    pub(crate) fn new(serving: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            hold: Arc::new(move || {
                if serving() {
                    ProbeHold::Model
                } else {
                    ProbeHold::Run
                }
            }),
        }
    }

    /// `hold` answers, each time it is asked, whether the probe runs and, when it does not, why
    /// (the window's words). It runs on the prober's thread and must not wait for a lock.
    pub(crate) fn holding(hold: impl Fn() -> ProbeHold + Send + Sync + 'static) -> Self {
        Self {
            hold: Arc::new(hold),
        }
    }

    /// Asks the question now: whether the probe is held back.
    pub(crate) fn model_serving(&self) -> bool {
        (self.hold)().holds()
    }

    /// Asks the question now, with the reason when the probe is held.
    pub(crate) fn probe_hold(&self) -> ProbeHold {
        (self.hold)()
    }
}

impl fmt::Debug for ProbeCtx {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("ProbeCtx").finish_non_exhaustive()
    }
}

/// What a probe printed, both streams, and whether the program exited successfully.
#[derive(Debug)]
pub(crate) struct ProbeOutput {
    pub(crate) success: bool,
    pub(crate) text: String,
}

/// How a probe runs a program: to its end, within `deadline`, killed with its group past it.
pub(crate) trait ProbeHost: Send + Sync {
    fn run(&self, program: &Path, args: &[&str], deadline: Duration) -> io::Result<ProbeOutput>;
}

/// Runs the probe as an owned child of this process.
pub(crate) struct SystemProbeHost;

impl ProbeHost for SystemProbeHost {
    fn run(&self, program: &Path, args: &[&str], deadline: Duration) -> io::Result<ProbeOutput> {
        run_owned(program, args, deadline)
    }
}

#[cfg(unix)]
fn run_owned(program: &Path, args: &[&str], deadline: Duration) -> io::Result<ProbeOutput> {
    use crate::platform::process::spawn_owned;
    use std::process::{Command, Stdio};
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = spawn_owned(&mut command)?.output_within(&[], deadline)?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok(ProbeOutput {
        success: output.status.success(),
        text,
    })
}

/// The probe is not enabled off Unix yet (the bounded runner itself is there): every process
/// rule stays `Unknown` there.
#[cfg(not(unix))]
fn run_owned(_program: &Path, _args: &[&str], _deadline: Duration) -> io::Result<ProbeOutput> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

/// The time left for probes in one refresh.
pub(crate) struct Budget {
    started: Instant,
    total: Duration,
}

impl Budget {
    fn start(total: Duration) -> Self {
        Self {
            started: Instant::now(),
            total,
        }
    }

    pub(crate) fn remaining(&self) -> Duration {
        self.total.saturating_sub(self.started.elapsed())
    }
}

#[derive(Clone, Copy)]
struct Limits {
    probe: Duration,
    refresh: Duration,
}

impl Limits {
    const DEFAULT: Self = Self {
        probe: PROBE_DEADLINE,
        refresh: REFRESH_BUDGET,
    };
}

/// The kind and the paths that name a runtime: what `build_for` looks a build up by, without
/// touching the disk.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    kind: &'static str,
    program: PathBuf,
    runtime_dir: Option<PathBuf>,
}

impl CacheKey {
    fn of(kind: BackendKind, runtime: &BackendRuntime) -> Self {
        Self {
            kind: kind.as_str(),
            program: runtime.program.clone(),
            runtime_dir: runtime.runtime_dir.clone(),
        }
    }
}

/// Size and modification time of a file or directory.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// What a build was read from: when it differs, the build is read again.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Fingerprint(Vec<Option<Stamp>>);

impl Fingerprint {
    fn read(spec: &EngineSpec, runtime: &BackendRuntime) -> Self {
        let mut stamps = vec![
            Stamp::of(&program_file(&runtime.program)),
            runtime.runtime_dir.as_deref().and_then(Stamp::of),
        ];
        stamps.extend(
            rules::rule_files(runtime, spec.features)
                .iter()
                .map(|path| Stamp::of(path)),
        );
        Self(stamps)
    }
}

/// The file a program name stands for: itself, or the first match on `PATH` for a bare name.
fn program_file(program: &Path) -> PathBuf {
    if program.components().count() == 1 {
        crate::platform::exec::find_executable_on_path(
            program.as_os_str(),
            std::env::var_os("PATH").as_deref(),
        )
        .unwrap_or_else(|| program.to_path_buf())
    } else {
        program.to_path_buf()
    }
}

struct Entry {
    fingerprint: Fingerprint,
    build: Arc<EngineBuild>,
    /// A process rule was put off (a model serves, the budget was short, the probe timed out); the
    /// next pass tries it again.
    deferred: bool,
}

type SpecSource = Box<dyn Fn(BackendKind) -> &'static EngineSpec + Send + Sync>;

/// The builds read from the catalog's runtimes.
pub(crate) struct EngineBuilds {
    /// How process rules run; none makes every build static.
    host: Option<Arc<dyn ProbeHost>>,
    specs: SpecSource,
    cache: Mutex<HashMap<CacheKey, Entry>>,
    /// The background prober: whether a pass runs and the refresh waiting behind it.
    schedule: Mutex<Schedule>,
}

impl fmt::Debug for EngineBuilds {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EngineBuilds")
            .field("probing", &self.host.is_some())
            .field("cached", &self.cache.lock_recover().len())
            .finish_non_exhaustive()
    }
}

impl EngineBuilds {
    /// Reads nothing and starts nothing: every build is the static one. For the commands that
    /// only describe a launch (`dry-run`, `doctor`) and for tests.
    pub(crate) fn static_only() -> Self {
        Self::new(None, Box::new(BackendKind::spec))
    }

    /// Reads the rules at [`refresh`](Self::refresh), running process rules on `host`.
    pub(crate) fn probing(host: Arc<dyn ProbeHost>) -> Self {
        Self::probing_specs(host, BackendKind::spec)
    }

    /// Like [`probing`](Self::probing), with the rules of `specs` instead of the backends' own, so
    /// that a test can declare a rule that needs a process and a caller can prove which host reads
    /// it (`product::engine_facts`).
    pub(crate) fn probing_specs(
        host: Arc<dyn ProbeHost>,
        specs: impl Fn(BackendKind) -> &'static EngineSpec + Send + Sync + 'static,
    ) -> Self {
        Self::new(Some(host), Box::new(specs))
    }

    fn new(host: Option<Arc<dyn ProbeHost>>, specs: SpecSource) -> Self {
        Self {
            host,
            specs,
            cache: Mutex::default(),
            schedule: Mutex::default(),
        }
    }

    /// Whether this reads rules at all, as the daemon's builds do and a command's do not.
    #[cfg(all(test, unix))]
    pub(crate) fn is_probing(&self) -> bool {
        self.host.is_some()
    }

    /// Whether the prober has a pass running or waiting. Once it does not, every refresh asked for
    /// so far has been read.
    #[cfg(test)]
    pub(crate) fn is_refreshing(&self) -> bool {
        self.schedule.lock_recover().running()
    }

    /// Asks for the rules of every runtime of `config` whose build is not current to be read, and
    /// returns at once: the reading is the background prober's, one pass at a time, and a request
    /// that finds a pass running replaces the one waiting. Takes no lock for longer than a few
    /// statements, so it may be called anywhere; until the pass is done the builds are the ones
    /// already read, or the static ones.
    pub(crate) fn refresh(self: &Arc<Self>, config: &Config, ctx: &ProbeCtx) {
        if self.host.is_none() {
            return;
        }
        schedule::submit(
            self,
            Request {
                runtimes: config.backends.values().cloned().collect(),
                ctx: ctx.clone(),
            },
        );
    }

    /// One pass over `runtimes`, now, on the calling thread: reads the rules of each whose build is
    /// not current and forgets the builds of any runtime not listed. It does the file work (and the
    /// process work, when this was built with a host that runs programs) that [`refresh`](Self::refresh)
    /// leaves to the background prober, so a caller takes it only where it may wait and holds no
    /// lock. Until it has run, [`build_for`](Self::build_for) answers the static build.
    pub(crate) fn read_now(&self, runtimes: &[BackendRuntime], ctx: &ProbeCtx) {
        self.refresh_runtimes(runtimes.iter(), ctx, Limits::DEFAULT);
    }

    /// One pass: reads the rules of each runtime whose build is not current. Does file and
    /// process work, on the prober's thread.
    fn refresh_runtimes<'a>(
        &self,
        runtimes: impl Iterator<Item = &'a BackendRuntime>,
        ctx: &ProbeCtx,
        limits: Limits,
    ) {
        let Some(host) = &self.host else {
            return;
        };
        let budget = Budget::start(limits.refresh);
        let probing = Probing {
            host: host.as_ref(),
            ctx,
            per_probe: limits.probe,
            budget: &budget,
        };
        let mut live = Vec::new();
        for runtime in runtimes {
            let spec = (self.specs)(runtime.kind);
            if spec.features.is_empty() {
                continue;
            }
            let key = CacheKey::of(runtime.kind, runtime);
            let fingerprint = Fingerprint::read(spec, runtime);
            if !self.is_current(&key, &fingerprint) {
                let (build, deferred) = probe_runtime(spec, runtime, &probing);
                let entry = Entry {
                    fingerprint,
                    build: Arc::new(build),
                    deferred,
                };
                self.cache.lock_recover().insert(key.clone(), entry);
            }
            live.push(key);
        }
        self.cache
            .lock_recover()
            .retain(|key, _| live.contains(key));
    }

    fn is_current(&self, key: &CacheKey, fingerprint: &Fingerprint) -> bool {
        let cache = self.cache.lock_recover();
        // A rule that was put off is read again at every pass, until nothing holds it back.
        cache
            .get(key)
            .is_some_and(|entry| entry.fingerprint == *fingerprint && !entry.deferred)
    }

    /// The build of `runtime`: what the last refresh read, or the static build. Reads memory
    /// only, so it is safe wherever a lock is held.
    pub(crate) fn build_for(
        &self,
        kind: BackendKind,
        runtime: &BackendRuntime,
    ) -> Arc<EngineBuild> {
        let key = CacheKey::of(kind, runtime);
        let cached = self
            .cache
            .lock_recover()
            .get(&key)
            .map(|entry| Arc::clone(&entry.build));
        cached.unwrap_or_else(|| Arc::new(EngineBuild::static_for((self.specs)(kind))))
    }
}

/// What one rule found, as a caller outside the prober reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) state: FeatureState,
    /// The version the rule read, when it reads one.
    pub(crate) version: Option<String>,
}

/// Evaluates `decl` against `runtime` now, from its files alone: no process, no scan of the
/// program, no cache. For a caller that decides at its own time instead of reading the build the
/// prober last found (the staged-capture qualification and the doctor's variant note, at the
/// launch decoration and the report). A rule that
/// needs a process or the program's strings is `Unknown` here.
pub(crate) fn evaluate(decl: &FeatureDecl, runtime: &BackendRuntime) -> Found {
    let found = rules::evaluate_files(&decl.detect, runtime);
    Found {
        state: found.state,
        version: found.version,
    }
}

/// What the files of `runtime` say of the variant of the engine installed there: the spec's
/// variant rule, evaluated now. `Unread` for an engine with no such rule and for a runtime the
/// rule cannot read (no runtime directory, one the disk does not have).
pub(crate) fn installed_variant(spec: &EngineSpec, runtime: &BackendRuntime) -> VariantReading {
    spec.variant_rule
        .and_then(|rule| Some((rule, spec.rule(rule.feature)?)))
        .map_or(VariantReading::Unread, |(rule, decl)| {
            rule.read(evaluate(decl, runtime).state)
        })
}

/// The host that starts nothing: the answer of every process the rules ask for.
struct NoProcess;

impl ProbeHost for NoProcess {
    fn run(&self, _program: &Path, _args: &[&str], _deadline: Duration) -> io::Result<ProbeOutput> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// The build of `runtime` read from its files now, in the calling thread, for a caller that holds
/// no [`EngineBuilds`] (the desktop shell's facts of a model): every rule that reads a file or
/// scans the program and the libraries beside it is evaluated, and a rule that would start the
/// program is held back and stays `Unknown`. It starts no process, takes no lock and caches
/// nothing, so a caller that asks twice reads twice.
pub(crate) fn read_files(spec: &EngineSpec, runtime: &BackendRuntime) -> EngineBuild {
    let ctx = ProbeCtx::new(|| true);
    let budget = Budget::start(Duration::ZERO);
    let probing = Probing {
        host: &NoProcess,
        ctx: &ctx,
        per_probe: Duration::ZERO,
        budget: &budget,
    };
    probe_runtime(spec, runtime, &probing).0
}

/// Reads every rule of `spec` against `runtime`. The build, and whether a rule was held back.
fn probe_runtime(
    spec: &EngineSpec,
    runtime: &BackendRuntime,
    probing: &Probing<'_>,
) -> (EngineBuild, bool) {
    let mut findings = Vec::new();
    let mut version = None;
    let mut deferred = false;
    let scans = rules::Scans::of(spec.features);
    for decl in spec.features {
        let found = rules::evaluate(&decl.detect, runtime, probing, &scans);
        findings.push((decl.feature, found.state));
        deferred |= found.deferred;
        version = version.or(found.version);
    }
    let verification = verification(spec, &findings, version.as_deref());
    let reading = spec.variant_rule.map_or(VariantReading::Unread, |rule| {
        let state = findings
            .iter()
            .find(|(feature, _)| *feature == rule.feature)
            .map_or(FeatureState::Unknown, |(_, state)| *state);
        rule.read(state)
    });
    let build = EngineBuild {
        family: spec.family,
        variant: spec.variant_for(reading),
        version,
        features: FeatureSet::new(findings),
        verification,
    };
    (build, deferred)
}

fn verification(
    spec: &EngineSpec,
    findings: &[(Feature, FeatureState)],
    version: Option<&str>,
) -> BuildVerification {
    if findings
        .iter()
        .any(|(_, state)| *state == FeatureState::Unknown)
    {
        return BuildVerification::Unverified;
    }
    if spec.qualified_versions.is_empty() {
        return BuildVerification::Verified;
    }
    match version {
        Some(version) if spec.qualified_versions.contains(&version) => BuildVerification::Verified,
        Some(_) => BuildVerification::Untested,
        None => BuildVerification::Unverified,
    }
}
