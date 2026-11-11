//! Strata's own rules: what the staged capture of a prompt cache needs of a checkout (the five
//! serializer sources by digest, the version in `engine/BUILD.json`), read by the prober like any
//! other rule and by the shared evaluator at the launch decoration. A checkout cannot be built in
//! a fixture (the sources are pinned by digest), so the cases that need a match declare the digest
//! of the fixture's own bytes in a rule of the same shape; the real pins are checked against the
//! former constants in `prompt_cache::staging`.

use super::*;
use crate::backend_kind::strata_knobs::{ENGINE_BUILD, STAGED_CAPTURE};

fn spec() -> &'static EngineSpec {
    KIND.spec()
}

fn read_build(dir: &TempDir) -> Arc<EngineBuild> {
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec());
    let runtime = runtime(&dir.join("interpreter"), Some(dir.path()));
    pass(&builds, &runtime, &idle());
    build(&builds, &runtime)
}

fn record(dir: &TempDir, version: &str) {
    dir.write(
        "engine/BUILD.json",
        format!(r#"{{"version": "{version}"}}"#),
    );
}

/// FNV-1a 64, written out here so that the rule's digest is checked against a second one.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
fn strata_declares_the_staged_capture_rules_and_the_versions_it_was_tried_with() {
    let rule = |feature| spec().rule(feature).map(|decl| decl.detect);
    match rule(STAGED_CAPTURE) {
        Some(Detect::SourceHashes { anchor, files }) => {
            assert_eq!(anchor, Anchor::RuntimeDir);
            assert_eq!(files.len(), 5);
        }
        other => panic!("the serializer sources are pinned by digest: {other:?}"),
    }
    match rule(ENGINE_BUILD) {
        Some(Detect::JsonField {
            anchor,
            path,
            pointer,
            at_least,
        }) => assert_eq!(
            (anchor, path, pointer, at_least),
            (Anchor::RuntimeDir, "engine/BUILD.json", "/version", None)
        ),
        other => panic!("the version is read from the build record: {other:?}"),
    }
    // The two rules of the staged capture, and the one that tells the variant.
    assert_eq!(spec().features.len(), 3);
    assert_eq!(spec().qualified_versions, ["0.1.41", "0.1.44"]);
}

#[test]
fn an_untested_version_warns_and_follows_the_former_decision() {
    let dir = TempDir::new("strata-untested");
    // Every pinned source is there, with bytes that are not the qualified ones: read, and differs.
    if let Some(Detect::SourceHashes { files, .. }) = spec().rule(STAGED_CAPTURE).map(|d| d.detect)
    {
        for (path, _) in files {
            dir.write(path, "fixture source");
        }
    }
    // The former decision does not look at the version: it asked the sources and a version, and
    // the running engine had to report the same one. The rules say the same of the sources; the
    // version only moves the build between verified and untested, a warning.
    for (version, expected) in [
        ("0.1.41", BuildVerification::Verified),
        ("0.1.44", BuildVerification::Verified),
        ("0.1.50", BuildVerification::Untested),
    ] {
        record(&dir, version);
        let found = read_build(&dir);
        assert_eq!(found.version.as_deref(), Some(version), "{version}");
        assert_eq!(found.verification, expected, "{version}");
        assert_eq!(found.features.state(ENGINE_BUILD), FeatureState::Present);
        // The sources of a fixture are not the qualified ones, whatever the version says.
        assert_eq!(found.features.state(STAGED_CAPTURE), FeatureState::Absent);
    }
}

#[test]
fn a_checkout_nothing_can_be_read_from_is_unverified_not_missing() {
    let dir = TempDir::new("strata-unread");
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec());
    // No runtime directory in the catalog: the rules have nothing to read from.
    let runtime = runtime(&dir.join("interpreter"), None);
    pass(&builds, &runtime, &idle());
    let found = build(&builds, &runtime);
    assert_eq!(found.features.state(STAGED_CAPTURE), FeatureState::Unknown);
    assert_eq!(found.features.state(ENGINE_BUILD), FeatureState::Unknown);
    assert_eq!(found.verification, BuildVerification::Unverified);
    // A directory the catalog names and the disk does not have is the same.
    let gone = runtime_in(&dir.join("not-there"));
    pass(&builds, &gone, &idle());
    let found = build(&builds, &gone);
    assert_eq!(found.features.state(STAGED_CAPTURE), FeatureState::Unknown);
    assert_eq!(found.features.state(ENGINE_BUILD), FeatureState::Unknown);
}

fn runtime_in(directory: &Path) -> BackendRuntime {
    runtime(&directory.join("interpreter"), Some(directory))
}

#[test]
fn the_evaluator_reads_a_rule_from_files_alone() {
    let dir = TempDir::new("strata-evaluate");
    let sources = [
        ("include/a.hpp", &b"alpha"[..]),
        ("src/b.cpp", &b"beta"[..]),
    ];
    for (path, bytes) in sources {
        dir.write(path, bytes);
    }
    let pinned: &'static [(&'static str, u64)] = Box::leak(Box::new([
        ("include/a.hpp", fnv(b"alpha")),
        ("src/b.cpp", fnv(b"beta")),
    ]));
    let hashes = |files| {
        declare(
            STAGED_CAPTURE,
            Detect::SourceHashes {
                anchor: Anchor::RuntimeDir,
                files,
            },
        )
    };
    let runtime = runtime_in(dir.path());
    let state = |decl: &FeatureDecl| evaluate(decl, &runtime).state;
    assert_eq!(state(&hashes(pinned)), FeatureState::Present);
    // One digest that differs is not the qualified source.
    let changed: &'static [(&'static str, u64)] = Box::leak(Box::new([
        ("include/a.hpp", fnv(b"alpha")),
        ("src/b.cpp", fnv(b"other")),
    ]));
    assert_eq!(state(&hashes(changed)), FeatureState::Absent);
    let missing: &'static [(&'static str, u64)] =
        Box::leak(Box::new([("include/none.hpp", fnv(b"alpha"))]));
    // One file that is not there was never read: unverified, not missing.
    assert_eq!(state(&hashes(missing)), FeatureState::Unknown);
    // A directory where a file should be cannot be read as one, and says nothing.
    std::fs::create_dir_all(dir.join("include/dir.hpp")).unwrap();
    let unreadable: &'static [(&'static str, u64)] =
        Box::leak(Box::new([("include/dir.hpp", fnv(b"alpha"))]));
    assert_eq!(state(&hashes(unreadable)), FeatureState::Unknown);
    // The rules of the prober give the same answers.
    let spec = spec_with(vec![hashes(pinned)], Vec::new());
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    pass(&builds, &runtime, &idle());
    assert_eq!(
        build(&builds, &runtime).features.state(STAGED_CAPTURE),
        FeatureState::Present
    );
}

#[test]
fn the_evaluator_returns_the_version_a_json_rule_read_and_never_runs_a_process() {
    let dir = TempDir::new("strata-evaluate-version");
    let runtime = runtime_in(dir.path());
    let build_record = spec().rule(ENGINE_BUILD).unwrap();
    let found = |runtime: &BackendRuntime| evaluate(build_record, runtime);

    assert_eq!(found(&runtime).state, FeatureState::Absent);
    record(&dir, "0.1.44");
    assert_eq!(
        found(&runtime),
        Found {
            state: FeatureState::Present,
            version: Some("0.1.44".to_owned()),
        }
    );
    dir.write("engine/BUILD.json", r#"{"version": ""}"#);
    assert_eq!(found(&runtime).version, None);
    dir.write("engine/BUILD.json", r#"{"version": 44}"#);
    assert_eq!(found(&runtime).version, None);
    dir.write("engine/BUILD.json", "not json");
    assert_eq!(found(&runtime).state, FeatureState::Unknown);
    // No runtime directory: nothing to read from.
    assert_eq!(
        found(&BackendRuntime::declared(KIND, dir.join("interpreter"))).state,
        FeatureState::Unknown
    );
    // A rule that needs the program's strings or a process is not evaluated here.
    for detect in [
        Detect::VersionOutput {
            args: &["--version"],
            at_least: "0.1",
        },
        Detect::ProgramContains {
            libraries: &[],
            needle: "x",
            parser: "y",
        },
    ] {
        let decl = declare(SERVES, detect);
        assert_eq!(evaluate(&decl, &runtime).state, FeatureState::Unknown);
    }
}

#[test]
fn a_runtime_that_holds_the_poly_engine_reads_as_the_poly_variant() {
    use crate::backend_kind::strata_knobs::POLY_ENGINE;
    for kind in [BackendKind::Strata, BackendKind::PolyStrata] {
        let spec = kind.spec();
        let read = |directory: Option<&Path>| {
            let mut runtime = BackendRuntime::declared(kind, PathBuf::from("/nonexistent/python"));
            runtime.runtime_dir = directory.map(Path::to_path_buf);
            // A fresh prober each time: nothing is cached from the read before.
            let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
            pass(&builds, &runtime, &idle());
            builds.build_for(kind, &runtime)
        };
        let dir = TempDir::new("strata-variant");

        // A runtime directory without the poly engine reads as the main line, whatever the kind
        // declares: the build says what is installed, and the doctor compares it with the kind.
        let main_line = read(Some(dir.path()));
        assert_eq!(main_line.variant, None, "{}", kind.as_str());
        assert_eq!(main_line.features.state(POLY_ENGINE), FeatureState::Absent);

        dir.write(
            crate::backend_kind::strata_knobs::POLY_ENGINE_PATH,
            "engine",
        );
        let poly = read(Some(dir.path()));
        assert_eq!(poly.variant, Some("poly"), "{}", kind.as_str());
        assert_eq!(poly.features.state(POLY_ENGINE), FeatureState::Present);

        // Nothing to read: the build keeps the variant the spec declares and claims no other.
        let unread = read(None);
        assert_eq!(unread.variant, spec.variant, "{}", kind.as_str());
        assert_eq!(unread.features.state(POLY_ENGINE), FeatureState::Unknown);
    }
}

#[test]
fn the_static_build_of_each_kind_has_the_variant_its_spec_declares() {
    assert_eq!(
        EngineBuild::static_for(BackendKind::Strata.spec()).variant,
        None
    );
    assert_eq!(
        EngineBuild::static_for(BackendKind::PolyStrata.spec()).variant,
        Some("poly")
    );
}

#[test]
fn a_rule_says_which_directory_it_is_anchored_at() {
    // The staged-capture gate evaluates against a record that names the runtime directory and
    // nothing else, so it asks only rules anchored there: every rule of both Strata kinds is.
    for kind in [BackendKind::Strata, BackendKind::PolyStrata] {
        for decl in kind.spec().features {
            assert_eq!(
                decl.detect.anchor(),
                Some(Anchor::RuntimeDir),
                "{}",
                kind.as_str()
            );
        }
    }
    // A rule that reads no file of its own has no anchor.
    let program = Detect::ProgramContains {
        libraries: &[],
        needle: "x",
        parser: "y",
    };
    let process = Detect::VersionOutput {
        args: &["--version"],
        at_least: "0.1",
    };
    assert_eq!((program.anchor(), process.anchor()), (None, None));
    let at_program = Detect::FileExists {
        anchor: Anchor::Program,
        path: "x",
    };
    assert_eq!(at_program.anchor(), Some(Anchor::Program));
}
