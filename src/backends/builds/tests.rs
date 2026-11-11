//! The probe skeleton against synthetic engines: files and fake programs in a `TempDir`, and fake
//! `ProbeHost`s. No test probes a real engine. The spec the rules come from is built here, since
//! every real spec declares none yet.

pub(crate) mod gate;
#[cfg(unix)]
mod hostile_files;
mod program_contains;
mod scan_caps;
mod strata_managed_layout;
mod strata_rules;

use super::rules::{MAX_JSON_FILE, first_version, stream_contains, version_at_least};
use super::*;
use crate::backend_kind::features::{Anchor, Detect, FeatureDecl};
use crate::config::Config;
use crate::config::parse_config;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use gate::Gate;
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const KIND: BackendKind = BackendKind::Strata;
const SERVES: Feature = Feature("serves");
const OTHER: Feature = Feature("other");

fn spec_with(
    features: Vec<FeatureDecl>,
    qualified_versions: Vec<&'static str>,
) -> &'static EngineSpec {
    let mut spec = *KIND.spec();
    spec.features = Box::leak(features.into_boxed_slice());
    spec.qualified_versions = Box::leak(qualified_versions.into_boxed_slice());
    Box::leak(Box::new(spec))
}

fn builds_with(host: Option<Arc<dyn ProbeHost>>, spec: &'static EngineSpec) -> EngineBuilds {
    EngineBuilds::new(host, Box::new(move |_| spec))
}

fn declare(feature: Feature, detect: Detect) -> FeatureDecl {
    FeatureDecl { feature, detect }
}

fn version_rule(minimum: &'static str) -> FeatureDecl {
    declare(
        SERVES,
        Detect::VersionOutput {
            args: &["--version"],
            at_least: minimum,
        },
    )
}

fn runtime(program: &Path, runtime_dir: Option<&Path>) -> BackendRuntime {
    let mut runtime = BackendRuntime::declared(KIND, program.to_path_buf());
    runtime.runtime_dir = runtime_dir.map(Path::to_path_buf);
    runtime
}

/// A context in which no model serves.
fn idle() -> ProbeCtx {
    ProbeCtx::new(|| false)
}

/// One pass over `runtime`, on this thread: what the prober's thread does for each request.
fn pass(builds: &EngineBuilds, runtime: &BackendRuntime, ctx: &ProbeCtx) {
    pass_within(builds, runtime, ctx, Limits::DEFAULT);
}

fn pass_within(builds: &EngineBuilds, runtime: &BackendRuntime, ctx: &ProbeCtx, limits: Limits) {
    builds.refresh_runtimes(std::iter::once(runtime), ctx, limits);
}

/// A catalog whose only backend runtime is `runtime`.
fn config_with(runtime: &BackendRuntime) -> Config {
    let mut config = parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    config.backends = BTreeMap::from([("engine".to_owned(), runtime.clone())]);
    config
}

/// Waits until the prober has read every refresh asked for so far.
fn wait_until_read(builds: &EngineBuilds) {
    wait_until("the prober to be done", PATIENCE, || {
        !builds.is_refreshing()
    });
}

fn build(builds: &EngineBuilds, runtime: &BackendRuntime) -> Arc<EngineBuild> {
    builds.build_for(KIND, runtime)
}

/// Answers each `run` with the next prepared reply and counts the calls.
struct ScriptedHost {
    replies: Mutex<VecDeque<io::Result<ProbeOutput>>>,
    calls: AtomicUsize,
}

impl ScriptedHost {
    fn new(replies: Vec<io::Result<ProbeOutput>>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            calls: AtomicUsize::new(0),
        })
    }

    fn printing(text: &str) -> io::Result<ProbeOutput> {
        Ok(ProbeOutput {
            success: true,
            text: text.to_owned(),
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl ProbeHost for ScriptedHost {
    fn run(&self, _: &Path, _: &[&str], _: Duration) -> io::Result<ProbeOutput> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.replies
            .lock_recover()
            .pop_front()
            .unwrap_or_else(|| Err(io::Error::other("no reply prepared")))
    }
}

#[test]
fn a_runtime_without_rules_yields_the_static_build_and_spawns_nothing() {
    let config = parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    let host = ScriptedHost::new(Vec::new());
    let builds = Arc::new(EngineBuilds::probing(
        Arc::clone(&host) as Arc<dyn ProbeHost>
    ));
    builds.refresh(&config, &idle());
    wait_until_read(&builds);
    // The runtimes of the engines that declare rules are read (`backends::tests::llama_builds`);
    // the others stay the static build.
    let without_rules: Vec<_> = config
        .backends
        .iter()
        .filter(|(_, runtime)| runtime.kind.spec().features.is_empty())
        .collect();
    assert!(!without_rules.is_empty());
    for (name, runtime) in without_rules {
        let spec = runtime.kind.spec();
        assert_eq!(
            *builds.build_for(runtime.kind, runtime),
            EngineBuild::static_for(spec),
            "{name}"
        );
    }
    assert_eq!(host.calls(), 0);
}

#[test]
fn static_only_builds_never_read_anything() {
    let dir = TempDir::new("builds-static-only");
    dir.write("server.py", "engine_component");
    let spec = spec_with(
        vec![declare(
            SERVES,
            Detect::FileContains {
                anchor: Anchor::RuntimeDir,
                path: "server.py",
                needle: "engine_component",
            },
        )],
        Vec::new(),
    );
    let builds = builds_with(None, spec);
    let runtime = runtime(&dir.join("engine"), Some(dir.path()));
    pass(&builds, &runtime, &idle());
    let found = build(&builds, &runtime);
    assert_eq!(*found, EngineBuild::static_for(spec));
    assert_eq!(found.features.state(SERVES), FeatureState::Unknown);
    assert_eq!(found.verification, BuildVerification::Unverified);
}

#[test]
fn file_contains_marks_a_feature_present_and_absent() {
    let dir = TempDir::new("builds-file-contains");
    dir.write(
        "serve/server.py",
        "from strata_control import engine_component",
    );
    dir.write("engine/marker", "");
    let contains = |feature, needle| {
        declare(
            feature,
            Detect::FileContains {
                anchor: Anchor::RuntimeDir,
                path: "serve/server.py",
                needle,
            },
        )
    };
    let exists = |feature, path| {
        declare(
            feature,
            Detect::FileExists {
                anchor: Anchor::RuntimeDir,
                path,
            },
        )
    };
    let spec = spec_with(
        vec![
            contains(SERVES, "engine_component"),
            contains(OTHER, "never_written"),
            exists(Feature("marker"), "engine/marker"),
            exists(Feature("gone"), "engine/gone"),
        ],
        Vec::new(),
    );
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    let runtime = runtime(&dir.join("interpreter"), Some(dir.path()));
    pass(&builds, &runtime, &idle());
    let found = build(&builds, &runtime);
    let state = |feature| found.features.state(feature);
    assert_eq!(state(SERVES), FeatureState::Present);
    assert_eq!(state(OTHER), FeatureState::Absent);
    assert_eq!(state(Feature("marker")), FeatureState::Present);
    assert_eq!(state(Feature("gone")), FeatureState::Absent);
    assert_eq!(found.verification, BuildVerification::Verified);
}

#[test]
fn file_contains_reads_a_program_of_any_size_and_tells_unreadable_from_missing() {
    let dir = TempDir::new("builds-streamed");
    // Larger than any cap a rule could have, with the one flag it looks for at the very end.
    let mut program = vec![b'x'; 5 * 1024 * 1024];
    program.extend_from_slice(b"--moe-expert-cache-size");
    dir.write("bin/server", &program);
    dir.write("bin/directory/entry", "");
    let contains = |feature, path, needle| {
        declare(
            feature,
            Detect::FileContains {
                anchor: Anchor::RuntimeDir,
                path,
                needle,
            },
        )
    };
    let spec = spec_with(
        vec![
            contains(SERVES, "bin/server", "--moe-expert-cache-size"),
            contains(OTHER, "bin/server", "--no-such-flag"),
            contains(Feature("missing"), "bin/no-such-file", "x"),
            // opening a directory works on some systems and reading it never does
            contains(Feature("unreadable"), "bin/directory", "x"),
        ],
        Vec::new(),
    );
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    let runtime = runtime(&dir.join("interpreter"), Some(dir.path()));
    pass(&builds, &runtime, &idle());
    let found = build(&builds, &runtime);
    let state = |feature| found.features.state(feature);
    assert_eq!(state(SERVES), FeatureState::Present);
    assert_eq!(state(OTHER), FeatureState::Absent);
    assert_eq!(state(Feature("missing")), FeatureState::Absent);
    assert_eq!(state(Feature("unreadable")), FeatureState::Unknown);
}

/// Hands out at most `step` bytes per read, so that chunk edges fall everywhere.
struct Dribble<'a> {
    rest: &'a [u8],
    step: usize,
}

impl Read for Dribble<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.step.min(self.rest.len()).min(buffer.len());
        buffer[..count].copy_from_slice(&self.rest[..count]);
        self.rest = &self.rest[count..];
        Ok(count)
    }
}

#[test]
fn a_needle_is_found_wherever_it_falls_against_the_reads_of_a_stream() {
    let needle = b"needle";
    for step in [1, 2, 5, 6, 7, 4096] {
        for before in 0..24 {
            let mut text = vec![b'x'; before];
            text.extend_from_slice(needle);
            text.extend_from_slice(&[b'y'; 9]);
            let mut reader = Dribble { rest: &text, step };
            assert!(
                stream_contains(&mut reader, needle).unwrap(),
                "step {step}, {before} bytes before"
            );
        }
        let near_misses = b"needl needl neelde nneedl eedle";
        let mut reader = Dribble {
            rest: near_misses,
            step,
        };
        assert!(
            !stream_contains(&mut reader, needle).unwrap(),
            "step {step}"
        );
    }
}

#[test]
fn a_needle_across_the_chunk_edges_of_a_large_file_is_found() {
    let needle = b"--load-mode";
    // The edges of the reads are a chunk (64 KiB) apart, the first one a needle's overlap further.
    for edge in [1, 2, 3].map(|chunks| chunks * 64 * 1024) {
        for start in edge - 24..edge + 24 {
            let mut text = vec![b'x'; start];
            text.extend_from_slice(needle);
            text.extend_from_slice(&vec![b'y'; 4 * 1024]);
            let found = stream_contains(&mut io::Cursor::new(&text), needle).unwrap();
            assert!(found, "needle at {start}");
        }
    }
}

#[test]
fn an_empty_needle_is_found_and_a_failing_read_is_an_error_not_a_miss() {
    assert!(stream_contains(&mut io::empty(), b"").unwrap());
    assert!(!stream_contains(&mut io::empty(), b"needle").unwrap());

    /// Gives three bytes, is interrupted once, then breaks.
    struct Breaks(u8);
    impl Read for Breaks {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.0 += 1;
            match self.0 {
                1 => {
                    buffer[..3].copy_from_slice(b"nee");
                    Ok(3)
                }
                2 => Err(io::Error::from(io::ErrorKind::Interrupted)),
                _ => Err(io::Error::other("the disk went away")),
            }
        }
    }
    let error = stream_contains(&mut Breaks(0), b"needle").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Other);
}

#[test]
fn a_rule_in_a_directory_that_is_missing_is_unknown_not_absent() {
    let dir = TempDir::new("builds-no-directory");
    let spec = spec_with(
        vec![declare(
            SERVES,
            Detect::FileExists {
                anchor: Anchor::RuntimeDir,
                path: "engine/marker",
            },
        )],
        Vec::new(),
    );
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    for runtime_dir in [None, Some(dir.join("not-there"))] {
        let runtime = runtime(&dir.join("interpreter"), runtime_dir.as_deref());
        pass(&builds, &runtime, &idle());
        let found = build(&builds, &runtime);
        assert_eq!(found.features.state(SERVES), FeatureState::Unknown);
        assert_eq!(found.verification, BuildVerification::Unverified);
    }
}

#[test]
fn a_program_anchored_rule_looks_beside_the_program_and_a_bare_name_has_no_beside() {
    let dir = TempDir::new("builds-program-anchor");
    dir.write("bin/BUILD.json", "{}");
    let beside = |path| {
        declare(
            SERVES,
            Detect::FileExists {
                anchor: Anchor::Program,
                path,
            },
        )
    };
    let builds = builds_with(
        Some(ScriptedHost::new(Vec::new())),
        spec_with(vec![beside("BUILD.json")], Vec::new()),
    );
    let installed = runtime(&dir.join("bin/engine"), None);
    pass(&builds, &installed, &idle());
    assert_eq!(
        build(&builds, &installed).features.state(SERVES),
        FeatureState::Present
    );

    let from_path = runtime(Path::new("engine"), None);
    pass(&builds, &from_path, &idle());
    assert_eq!(
        build(&builds, &from_path).features.state(SERVES),
        FeatureState::Unknown
    );
}

#[test]
fn json_field_reads_a_build_json_version() {
    let dir = TempDir::new("builds-build-json");
    dir.write(
        "engine/BUILD.json",
        r#"{"version": "0.1.50", "commit": "abc"}"#,
    );
    let json = |feature, pointer, at_least| {
        declare(
            feature,
            Detect::JsonField {
                anchor: Anchor::RuntimeDir,
                path: "engine/BUILD.json",
                pointer,
                at_least,
            },
        )
    };
    let spec = spec_with(
        vec![
            json(SERVES, "/version", Some("0.1.44")),
            json(OTHER, "/version", Some("0.2.0")),
            json(Feature("commit"), "/commit", None),
            json(Feature("nothing"), "/nothing", None),
        ],
        Vec::new(),
    );
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    let runtime = runtime(&dir.join("interpreter"), Some(dir.path()));
    pass(&builds, &runtime, &idle());
    let found = build(&builds, &runtime);
    assert_eq!(found.version.as_deref(), Some("0.1.50"));
    assert_eq!(found.features.state(SERVES), FeatureState::Present);
    assert_eq!(found.features.state(OTHER), FeatureState::Absent);
    assert_eq!(
        found.features.state(Feature("commit")),
        FeatureState::Present
    );
    assert_eq!(
        found.features.state(Feature("nothing")),
        FeatureState::Absent
    );
    assert_eq!(found.verification, BuildVerification::Verified);
}

#[test]
fn a_json_file_past_the_cap_is_unknown_never_a_verdict() {
    let dir = TempDir::new("builds-json-cap");
    let document = r#"{"version": "0.1.50"}"#;
    let padded = |length: u64| {
        let padding = usize::try_from(length).unwrap() - document.len();
        format!("{document}{}", " ".repeat(padding))
    };
    dir.write("at-the-cap.json", padded(MAX_JSON_FILE));
    dir.write("past-the-cap.json", padded(MAX_JSON_FILE + 1));
    let json = |feature, path| {
        declare(
            feature,
            Detect::JsonField {
                anchor: Anchor::RuntimeDir,
                path,
                pointer: "/version",
                at_least: None,
            },
        )
    };
    let spec = spec_with(
        vec![
            json(SERVES, "at-the-cap.json"),
            json(OTHER, "past-the-cap.json"),
        ],
        Vec::new(),
    );
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    let runtime = runtime(&dir.join("interpreter"), Some(dir.path()));
    pass(&builds, &runtime, &idle());
    let found = build(&builds, &runtime);
    assert_eq!(found.features.state(SERVES), FeatureState::Present);
    assert_eq!(found.features.state(OTHER), FeatureState::Unknown);
}

#[test]
fn source_hashes_are_present_only_when_every_file_matches() {
    let dir = TempDir::new("builds-source-hashes");
    dir.write("include/a.hpp", "a");
    dir.write("include/b.hpp", "engine source");
    let hashes = |files: &'static [(&'static str, u64)]| Detect::SourceHashes {
        anchor: Anchor::RuntimeDir,
        files,
    };
    let spec = spec_with(
        vec![
            declare(
                SERVES,
                hashes(&[
                    ("include/a.hpp", 0xaf63_dc4c_8601_ec8c),
                    ("include/b.hpp", 0xeb3e_18e8_1c7c_6a3c),
                ]),
            ),
            declare(OTHER, hashes(&[("include/a.hpp", 1)])),
            declare(Feature("missing"), hashes(&[("include/none.hpp", 1)])),
        ],
        Vec::new(),
    );
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    let runtime = runtime(&dir.join("interpreter"), Some(dir.path()));
    pass(&builds, &runtime, &idle());
    let found = build(&builds, &runtime);
    assert_eq!(found.features.state(SERVES), FeatureState::Present);
    assert_eq!(found.features.state(OTHER), FeatureState::Absent);
    // A pinned file that is not there was never read: unverified, not missing.
    assert_eq!(
        found.features.state(Feature("missing")),
        FeatureState::Unknown
    );
}

#[test]
fn a_probed_version_outside_the_qualified_set_is_untested_never_refused() {
    let dir = TempDir::new("builds-untested");
    let json = declare(
        SERVES,
        Detect::JsonField {
            anchor: Anchor::RuntimeDir,
            path: "BUILD.json",
            pointer: "/version",
            at_least: None,
        },
    );
    let spec = spec_with(vec![json], vec!["0.1.41", "0.1.44"]);
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    let runtime = runtime(&dir.join("interpreter"), Some(dir.path()));
    for (version, expected, seconds) in [
        ("0.1.44", BuildVerification::Verified, 1),
        ("0.1.50", BuildVerification::Untested, 2),
    ] {
        // Both versions are the same length, so the key moves only with the file's modification
        // time. A file system with a coarse timestamp may give two writes in a row the same one:
        // the time is set, not left to the clock.
        let file = dir.write("BUILD.json", format!(r#"{{"version": "{version}"}}"#));
        set_modified(&file, seconds);
        pass(&builds, &runtime, &idle());
        let found = build(&builds, &runtime);
        assert_eq!(found.version.as_deref(), Some(version));
        assert_eq!(found.verification, expected, "{version}");
        // an untested build still reports what it can do
        assert_eq!(found.features.state(SERVES), FeatureState::Present);
    }
}

#[test]
fn a_failed_probe_leaves_the_feature_unknown_and_is_not_repeated_until_the_key_changes() {
    let dir = TempDir::new("builds-failed-probe");
    let program = dir.write("engine", "not a program");
    let host = ScriptedHost::new(vec![
        Err(io::Error::other("probe failed")),
        ScriptedHost::printing("strata 0.1.50"),
    ]);
    let builds = builds_with(
        Some(Arc::clone(&host) as Arc<dyn ProbeHost>),
        spec_with(vec![version_rule("0.1.44")], Vec::new()),
    );
    let runtime = runtime(&program, None);
    pass(&builds, &runtime, &idle());
    pass(&builds, &runtime, &idle());
    let failed = build(&builds, &runtime);
    assert_eq!(host.calls(), 1);
    assert_eq!(failed.features.state(SERVES), FeatureState::Unknown);
    assert_eq!(failed.verification, BuildVerification::Unverified);

    set_modified(&program, 1);
    pass(&builds, &runtime, &idle());
    let probed = build(&builds, &runtime);
    assert_eq!(host.calls(), 2);
    assert_eq!(probed.features.state(SERVES), FeatureState::Present);
    assert_eq!(probed.version.as_deref(), Some("0.1.50"));
}

#[test]
fn a_probe_that_prints_no_version_or_exits_with_failure_is_unknown() {
    let dir = TempDir::new("builds-no-version");
    let program = dir.write("engine", "x");
    let host = ScriptedHost::new(vec![
        ScriptedHost::printing("no number here"),
        Ok(ProbeOutput {
            success: false,
            text: "strata 0.1.50".to_owned(),
        }),
    ]);
    let builds = builds_with(
        Some(Arc::clone(&host) as Arc<dyn ProbeHost>),
        spec_with(vec![version_rule("0.1.44")], Vec::new()),
    );
    let runtime = runtime(&program, None);
    pass(&builds, &runtime, &idle());
    let state = |builds: &EngineBuilds| build(builds, &runtime).features.state(SERVES);
    assert_eq!(state(&builds), FeatureState::Unknown);
    set_modified(&program, 2);
    pass(&builds, &runtime, &idle());
    assert_eq!(state(&builds), FeatureState::Unknown);
    assert_eq!(host.calls(), 2);
}

#[test]
fn a_spent_budget_holds_the_process_probes_back_until_the_next_refresh() {
    let dir = TempDir::new("builds-budget");
    let program = dir.write("engine", "x");
    let host = ScriptedHost::new(vec![ScriptedHost::printing("strata 0.1.50")]);
    let builds = builds_with(
        Some(Arc::clone(&host) as Arc<dyn ProbeHost>),
        spec_with(vec![version_rule("0.1.44")], Vec::new()),
    );
    let runtime = runtime(&program, None);
    let spent = Limits {
        probe: PROBE_DEADLINE,
        refresh: Duration::ZERO,
    };
    pass_within(&builds, &runtime, &idle(), spent);
    assert_eq!(host.calls(), 0);
    let held = build(&builds, &runtime);
    assert_eq!(held.features.state(SERVES), FeatureState::Unknown);
    pass(&builds, &runtime, &idle());
    assert_eq!(host.calls(), 1);
    let probed = build(&builds, &runtime);
    assert_eq!(probed.features.state(SERVES), FeatureState::Present);
}

#[test]
fn a_probe_starts_only_with_its_whole_deadline() {
    struct Deadlines(Mutex<Vec<Duration>>);
    impl ProbeHost for Deadlines {
        fn run(&self, _: &Path, _: &[&str], deadline: Duration) -> io::Result<ProbeOutput> {
            self.0.lock_recover().push(deadline);
            ScriptedHost::printing("strata 0.1.50")
        }
    }
    let dir = TempDir::new("builds-deadline");
    let program = dir.write("engine", "x");
    let host = Arc::new(Deadlines(Mutex::new(Vec::new())));
    let builds = builds_with(
        Some(Arc::clone(&host) as Arc<dyn ProbeHost>),
        spec_with(vec![version_rule("0.1.44")], Vec::new()),
    );
    let runtime = runtime(&program, None);
    let probe = Duration::from_secs(3);

    // Two seconds are left for a three-second probe: the engine would be killed for want of time
    // and that would read as a hang. The probe waits for a pass that can cover it.
    let short = Limits {
        probe,
        refresh: Duration::from_secs(2),
    };
    pass_within(&builds, &runtime, &idle(), short);
    assert!(host.0.lock_recover().is_empty());
    let held = build(&builds, &runtime);
    assert_eq!(held.features.state(SERVES), FeatureState::Unknown);

    let ample = Limits {
        probe,
        refresh: Duration::from_secs(3_600),
    };
    pass_within(&builds, &runtime, &idle(), ample);
    assert_eq!(*host.0.lock_recover(), [probe]);
    let probed = build(&builds, &runtime);
    assert_eq!(probed.features.state(SERVES), FeatureState::Present);
}

#[test]
fn a_probe_that_times_out_is_tried_again_at_the_next_refresh() {
    let dir = TempDir::new("builds-timed-out");
    let program = dir.write("engine", "x");
    let host = ScriptedHost::new(vec![
        Err(io::Error::from(io::ErrorKind::TimedOut)),
        ScriptedHost::printing("strata 0.1.50"),
    ]);
    let builds = builds_with(
        Some(Arc::clone(&host) as Arc<dyn ProbeHost>),
        spec_with(vec![version_rule("0.1.44")], Vec::new()),
    );
    let runtime = runtime(&program, None);
    pass(&builds, &runtime, &idle());
    let timed_out = build(&builds, &runtime);
    assert_eq!(timed_out.features.state(SERVES), FeatureState::Unknown);
    assert_eq!(timed_out.verification, BuildVerification::Unverified);

    // The key has not changed, and the engine is read again all the same: a slow first start is
    // not a verdict.
    pass(&builds, &runtime, &idle());
    assert_eq!(host.calls(), 2);
    let probed = build(&builds, &runtime);
    assert_eq!(probed.features.state(SERVES), FeatureState::Present);
}

#[test]
fn a_model_that_starts_during_a_pass_stops_the_probes_after_it() {
    /// Answers the first probe, and a model starts while it runs.
    struct StartsAModel {
        serving: Arc<AtomicBool>,
        calls: AtomicUsize,
    }
    impl ProbeHost for StartsAModel {
        fn run(&self, _: &Path, _: &[&str], _: Duration) -> io::Result<ProbeOutput> {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                self.serving.store(true, Ordering::SeqCst);
            }
            ScriptedHost::printing("strata 0.1.50")
        }
    }
    let dir = TempDir::new("builds-model-starts");
    let program = dir.write("engine", "x");
    let serving = Arc::new(AtomicBool::new(false));
    let host = Arc::new(StartsAModel {
        serving: Arc::clone(&serving),
        calls: AtomicUsize::new(0),
    });
    let second = declare(
        OTHER,
        Detect::VersionOutput {
            args: &["--version"],
            at_least: "0.1.44",
        },
    );
    let builds = builds_with(
        Some(Arc::clone(&host) as Arc<dyn ProbeHost>),
        spec_with(vec![version_rule("0.1.44"), second], Vec::new()),
    );
    let runtime = runtime(&program, None);
    let ctx = {
        let serving = Arc::clone(&serving);
        ProbeCtx::new(move || serving.load(Ordering::SeqCst))
    };

    // No model when the pass began; one when the second probe was about to start.
    pass(&builds, &runtime, &ctx);
    assert_eq!(host.calls.load(Ordering::SeqCst), 1);
    let held = build(&builds, &runtime);
    assert_eq!(held.features.state(SERVES), FeatureState::Present);
    assert_eq!(held.features.state(OTHER), FeatureState::Unknown);
    assert_eq!(held.verification, BuildVerification::Unverified);

    serving.store(false, Ordering::SeqCst);
    pass(&builds, &runtime, &ctx);
    assert_eq!(host.calls.load(Ordering::SeqCst), 3);
    let probed = build(&builds, &runtime);
    assert_eq!(probed.features.state(OTHER), FeatureState::Present);
    assert_eq!(probed.verification, BuildVerification::Verified);
}

#[test]
fn build_for_is_answerable_while_a_probe_runs() {
    let dir = TempDir::new("builds-gated");
    let program = dir.write("engine", "x");
    let gate = Gate::new();
    let spec = spec_with(vec![version_rule("0.1.44")], Vec::new());
    let builds = Arc::new(builds_with(Some(gate.host()), spec));
    let runtime = runtime(&program, None);

    // `refresh` hands the catalog to the prober and returns, with the probe in flight.
    builds.refresh(&config_with(&runtime), &idle());
    gate.wait_for_probe();
    assert_eq!(gate.inside(), 1, "refresh waited for its own probe");
    assert!(builds.is_refreshing());
    // The probe is inside `run`: a lookup is answered with the static build.
    assert_eq!(*build(&builds, &runtime), EngineBuild::static_for(spec));

    gate.release(1);
    wait_until_read(&builds);
    let probed = build(&builds, &runtime);
    assert_eq!(probed.features.state(SERVES), FeatureState::Present);
}

#[test]
fn refreshes_asked_in_a_burst_are_read_one_at_a_time_and_the_newest_wins() {
    let dir = TempDir::new("builds-burst");
    let spec = spec_with(vec![version_rule("0.1.44")], Vec::new());
    let gate = Gate::new();
    let builds = Arc::new(builds_with(Some(gate.host()), spec));
    let [first, second, newest] = ["first", "second", "newest"].map(|name| {
        let program = dir.write(name, "x");
        runtime(&program, None)
    });

    builds.refresh(&config_with(&first), &idle());
    gate.wait_for_probe();
    // The first pass is in flight: these two find it running and return at once.
    builds.refresh(&config_with(&second), &idle());
    builds.refresh(&config_with(&newest), &idle());
    assert_eq!(gate.inside(), 1);

    gate.release(1);
    gate.wait_for_probe();
    gate.release(1);
    wait_until_read(&builds);

    assert_eq!(gate.programs(), [first.program, newest.program.clone()]);
    assert_eq!(gate.peak(), 1, "two passes probed at once");
    let state = |runtime| build(&builds, runtime).features.state(SERVES);
    assert_eq!(state(&newest), FeatureState::Present);
    assert_eq!(state(&second), FeatureState::Unknown);
}

#[test]
fn a_pass_that_panics_does_not_stop_the_refreshes_after_it() {
    struct PanicsOnce(AtomicUsize);
    impl ProbeHost for PanicsOnce {
        fn run(&self, _: &Path, _: &[&str], _: Duration) -> io::Result<ProbeOutput> {
            assert!(
                self.0.fetch_add(1, Ordering::SeqCst) > 0,
                "the first probe fails"
            );
            ScriptedHost::printing("strata 0.1.50")
        }
    }
    let dir = TempDir::new("builds-panic");
    let program = dir.write("engine", "x");
    let builds = Arc::new(builds_with(
        Some(Arc::new(PanicsOnce(AtomicUsize::new(0)))),
        spec_with(vec![version_rule("0.1.44")], Vec::new()),
    ));
    let runtime = runtime(&program, None);
    let config = config_with(&runtime);

    builds.refresh(&config, &idle());
    wait_until_read(&builds);
    assert_eq!(
        build(&builds, &runtime).features.state(SERVES),
        FeatureState::Unknown
    );

    builds.refresh(&config, &idle());
    wait_until_read(&builds);
    assert_eq!(
        build(&builds, &runtime).features.state(SERVES),
        FeatureState::Present
    );
}

#[test]
fn a_runtime_dropped_from_the_catalog_drops_its_build() {
    let dir = TempDir::new("builds-retain");
    let program = dir.write("engine", "x");
    let host = ScriptedHost::new(vec![ScriptedHost::printing("strata 0.1.50")]);
    let spec = spec_with(vec![version_rule("0.1.44")], Vec::new());
    let builds = builds_with(Some(Arc::clone(&host) as Arc<dyn ProbeHost>), spec);
    let runtime = runtime(&program, None);
    pass(&builds, &runtime, &idle());
    assert_eq!(builds.cache.lock_recover().len(), 1);
    builds.refresh_runtimes(std::iter::empty(), &idle(), Limits::DEFAULT);
    assert_eq!(*build(&builds, &runtime), EngineBuild::static_for(spec));
}

#[test]
fn versions_read_from_text_and_compare_by_component() {
    assert_eq!(first_version("strata 0.1.50\n").as_deref(), Some("0.1.50"));
    assert_eq!(
        first_version("version: 4567 (abc123)").as_deref(),
        Some("4567")
    );
    assert_eq!(first_version("v1.2.3-rc1").as_deref(), Some("1.2.3"));
    assert_eq!(first_version("no number"), None);
    assert_eq!(version_at_least("0.1.50", "0.1.44"), Some(true));
    assert_eq!(version_at_least("0.1", "0.1.0"), Some(true));
    assert_eq!(version_at_least("0.1.9", "0.1.10"), Some(false));
    assert_eq!(version_at_least("1.0", "0.9.9"), Some(true));
    assert_eq!(version_at_least("abc", "1"), None);
}

/// Sets the modification time of a file or directory to `seconds` after an arbitrary fixed
/// instant, through a read-only or attribute-only handle: a writable descriptor can enter a child
/// that another test forks, and a script held that way cannot be run ("Text file busy").
fn set_modified(path: &Path, seconds: u64) {
    let time = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000 + seconds);
    crate::platform::fs::timestamps::open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[cfg(unix)]
mod processes {
    //! The system host against fake engines that are shell scripts.

    use super::*;
    use crate::testkit::backend::write_fake_server;
    use crate::testkit::is_running;

    /// A context in which a model serves.
    fn serving() -> ProbeCtx {
        ProbeCtx::new(|| true)
    }

    fn system_builds(spec: &'static EngineSpec) -> EngineBuilds {
        builds_with(Some(Arc::new(SystemProbeHost)), spec)
    }

    /// A program that appends a line to `<program>.count` each time it runs and prints a version.
    fn counting_program(dir: &TempDir) -> PathBuf {
        let program = dir.join("engine");
        write_fake_server(
            &program,
            "#!/bin/sh\necho run >> \"$0.count\"\necho 'strata 0.1.50'\n",
        );
        program
    }

    fn runs(program: &Path) -> usize {
        let count = PathBuf::from(format!("{}.count", program.display()));
        std::fs::read_to_string(count).map_or(0, |text| text.lines().count())
    }

    #[test]
    fn a_version_probe_runs_the_program_and_reads_its_version() {
        let dir = TempDir::new("builds-version-probe");
        let program = counting_program(&dir);
        let builds = system_builds(spec_with(vec![version_rule("0.1.44")], vec!["0.1.50"]));
        let runtime = runtime(&program, None);
        pass(&builds, &runtime, &idle());
        let found = build(&builds, &runtime);
        assert_eq!(found.version.as_deref(), Some("0.1.50"));
        assert_eq!(found.features.state(SERVES), FeatureState::Present);
        assert_eq!(found.verification, BuildVerification::Verified);
    }

    #[test]
    fn a_probe_that_hangs_is_killed_with_its_group_and_the_feature_is_unknown_not_absent() {
        let dir = TempDir::new("builds-hang");
        let program = dir.join("engine");
        // The script names its processes before it does anything else, and the probe has its whole
        // deadline: a shell starved on a busy machine is not killed before it has written them.
        write_fake_server(
            &program,
            "#!/bin/sh\necho $$ > \"$0.leader\"\nsleep 300 &\necho $! > \"$0.child\"\nwait\n",
        );
        let builds = system_builds(spec_with(vec![version_rule("0.1.44")], Vec::new()));
        let runtime = runtime(&program, None);
        pass(&builds, &runtime, &idle());
        let pid = |name: &str| {
            let text = std::fs::read_to_string(format!("{}.{name}", program.display())).unwrap();
            text.trim().parse::<u32>().unwrap()
        };
        let (leader, child) = (pid("leader"), pid("child"));
        wait_until("the killed group to be gone", PATIENCE, || {
            !is_running(leader) && !is_running(child)
        });
        let found = build(&builds, &runtime);
        assert_eq!(found.features.state(SERVES), FeatureState::Unknown);
        assert_eq!(found.verification, BuildVerification::Unverified);
    }

    #[test]
    fn a_missing_or_non_executable_program_leaves_features_unknown_and_refuses_nothing() {
        let dir = TempDir::new("builds-bad-program");
        let plain_file = dir.write("not-executable", "#!/bin/sh\necho 'strata 0.1.50'\n");
        let builds = system_builds(spec_with(vec![version_rule("0.1.44")], Vec::new()));
        for program in [dir.join("missing"), plain_file] {
            let runtime = runtime(&program, None);
            pass(&builds, &runtime, &idle());
            let found = build(&builds, &runtime);
            assert_eq!(found.features.state(SERVES), FeatureState::Unknown);
            assert_eq!(found.verification, BuildVerification::Unverified);
            assert_eq!(found.version, None);
        }
    }

    #[test]
    fn process_probes_are_skipped_while_a_model_serves() {
        let dir = TempDir::new("builds-serving");
        dir.write("server.py", "engine_component");
        let program = counting_program(&dir);
        let file_rule = declare(
            OTHER,
            Detect::FileContains {
                anchor: Anchor::RuntimeDir,
                path: "server.py",
                needle: "engine_component",
            },
        );
        let spec = spec_with(vec![version_rule("0.1.44"), file_rule], Vec::new());
        let builds = system_builds(spec);
        let runtime = runtime(&program, Some(dir.path()));

        pass(&builds, &runtime, &serving());
        assert_eq!(runs(&program), 0, "no process starts next to a model");
        let held = build(&builds, &runtime);
        assert_eq!(held.features.state(SERVES), FeatureState::Unknown);
        assert_eq!(held.features.state(OTHER), FeatureState::Present);
        assert_eq!(held.verification, BuildVerification::Unverified);

        pass(&builds, &runtime, &serving());
        assert_eq!(runs(&program), 0);

        pass(&builds, &runtime, &idle());
        assert_eq!(
            runs(&program),
            1,
            "the held-back probe runs once the model is gone"
        );
        let probed = build(&builds, &runtime);
        assert_eq!(probed.features.state(SERVES), FeatureState::Present);
        assert_eq!(probed.verification, BuildVerification::Verified);
    }

    #[test]
    fn the_cache_key_changes_with_the_program_mtime_and_the_runtime_dir_mtime() {
        let dir = TempDir::new("builds-cache-key");
        let runtime_dir = dir.join("runtime");
        std::fs::create_dir(&runtime_dir).unwrap();
        let program = counting_program(&dir);
        let builds = system_builds(spec_with(vec![version_rule("0.1.44")], Vec::new()));
        let runtime = runtime(&program, Some(&runtime_dir));

        pass(&builds, &runtime, &idle());
        pass(&builds, &runtime, &idle());
        assert_eq!(
            runs(&program),
            1,
            "an unchanged key is answered from the cache"
        );

        set_modified(&program, 1);
        pass(&builds, &runtime, &idle());
        assert_eq!(runs(&program), 2, "a new program mtime is a new build");

        set_modified(&runtime_dir, 1);
        pass(&builds, &runtime, &idle());
        assert_eq!(
            runs(&program),
            3,
            "a new runtime directory mtime is a new build"
        );

        pass(&builds, &runtime, &idle());
        assert_eq!(runs(&program), 3);
    }
}
