//! The staged-capture qualification reads Strata's declared rules (`STAGED_CAPTURE`: the five
//! serializer sources by digest; `ENGINE_BUILD`: the version in `engine/BUILD.json`) through the
//! shared evaluator, and decides what it always did: only a checkout whose five sources are the
//! pinned ones is qualified, whatever its version, and a checkout the rules cannot read is not.
//! The constants and the digest the qualification had before the rules are kept here as the
//! oracle. A checkout with the real sources cannot be built in a fixture, so the success cases
//! use the qualification seam, as `prepare_writeback_tests` does.

use super::*;
use crate::backend_kind::BackendKind;
use crate::backend_kind::features::{Anchor, Detect, FeatureDecl, FeatureState};
use crate::backend_kind::strata_knobs::STAGED_CAPTURE;
use crate::backends::builds::evaluate;
use crate::config::{BackendRuntime, PromptCacheSettings};
use crate::prompt_cache::{prepare, trust_runtime};
use crate::testkit::TempDir;
use crate::units::Port;

/// The pins `qualified_sources` had before they were declared as rules.
const FORMER_PINS: [(&str, u64); 5] = [
    ("include/strata/kernels/qsa.hpp", 0x934ee7995b105d93),
    ("include/strata/core/geometry.hpp", 0x4303bd8c76e6d2f3),
    ("include/strata/kernels/ngram.hpp", 0x74f4cae1bdb41b61),
    ("src/core/conversation_file.cpp", 0x1c34a48ee2101498),
    (
        "include/strata/core/conversation_file.hpp",
        0xff9affce157bb166,
    ),
];

/// The digest of the file's bytes the pins were taken with, as `source_digest` had it.
fn former_digest(path: &Path) -> Option<u64> {
    let bytes = fs::read(path).ok()?;
    Some(bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    }))
}

/// What `qualified_sources` answered, for any pins.
fn former_decision(root: &Path, pins: &[(&str, u64)]) -> bool {
    pins.iter()
        .all(|(name, hash)| former_digest(&root.join(name)) == Some(*hash))
}

fn runtime_at(root: &Path) -> BackendRuntime {
    let mut runtime = BackendRuntime::declared(BackendKind::Strata, "/nonexistent/python".into());
    runtime.runtime_dir = Some(root.to_path_buf());
    runtime
}

/// The checkout layouts the cases range over, each in its own directory under `scratch`: the
/// pinned names with content of a fixture's, the same with one file changed, with one missing,
/// with a directory where a file should be, a file where the checkout should be, and nothing.
fn layouts(scratch: &TempDir) -> Vec<(&'static str, PathBuf)> {
    let write_all = |name: &str| {
        for (path, _) in FORMER_PINS {
            scratch.write(format!("{name}/{path}"), format!("{name}:{path}"));
        }
        scratch.join(name)
    };
    let changed = write_all("changed");
    scratch.write("changed/src/core/conversation_file.cpp", "edited");
    let missing = write_all("missing");
    fs::remove_file(missing.join("include/strata/core/geometry.hpp")).unwrap();
    let directory = write_all("directory");
    fs::remove_file(directory.join("include/strata/kernels/qsa.hpp")).unwrap();
    fs::create_dir_all(directory.join("include/strata/kernels/qsa.hpp")).unwrap();
    scratch.write("file-for-checkout", "not a directory");
    vec![
        ("same", write_all("same")),
        ("changed", changed),
        ("missing", missing),
        ("directory", directory),
        ("file", scratch.join("file-for-checkout")),
        ("nothing", scratch.join("nothing")),
    ]
}

#[test]
fn evaluator_and_staging_agree_on_the_five_header_hashes() {
    let rule = BackendKind::Strata.spec().rule(STAGED_CAPTURE);
    let Some(Detect::SourceHashes { anchor, files }) = rule.map(|decl| decl.detect) else {
        panic!("the serializer sources are declared as digests: {rule:?}");
    };
    assert_eq!(anchor, Anchor::RuntimeDir);
    assert_eq!(files, FORMER_PINS);

    // Pins taken from a fixture's own bytes: the rule and the oracle say the same of every layout.
    let scratch = TempDir::new("stage-agree");
    let fixture_pins: Vec<(&str, u64)> = FORMER_PINS
        .iter()
        .map(|(path, _)| {
            let hash =
                former_digest(&scratch.write(format!("pins/{path}"), format!("same:{path}")));
            (*path, hash.unwrap())
        })
        .collect();
    let pins: &'static [(&'static str, u64)] = Box::leak(fixture_pins.into_boxed_slice());
    let decl = FeatureDecl {
        feature: STAGED_CAPTURE,
        detect: Detect::SourceHashes {
            anchor: Anchor::RuntimeDir,
            files: pins,
        },
    };
    for (name, root) in layouts(&scratch) {
        let found = evaluate(&decl, &runtime_at(&root)).state;
        assert_eq!(
            found == FeatureState::Present,
            former_decision(&root, pins),
            "{name}"
        );
        // The pins themselves match no fixture.
        assert!(!former_decision(&root, &FORMER_PINS), "{name}");
        assert!(!qualified_sources(&root), "{name}");
    }
    assert!(
        evaluate(&decl, &runtime_at(&scratch.join("same"))).state == FeatureState::Present,
        "the layout the pins were taken from qualifies"
    );
}

fn strata_args(runtime: &Path, extra: &[&str]) -> Vec<String> {
    let mut args: Vec<String> = [
        "--kv",
        "int8",
        "--spec",
        "4",
        "--max-context",
        "262144",
        "--runtime-dir",
        &runtime.display().to_string(),
    ]
    .map(String::from)
    .to_vec();
    args.extend(extra.iter().map(|argument| (*argument).to_owned()));
    args
}

fn launch_for(scratch: &TempDir) -> CacheLaunch {
    let command = crate::launch::LaunchCommand {
        program: "/nonexistent/python".into(),
        args: Vec::new(),
        env: vec![],
        model_key: "parent".into(),
        port: Port::from(0),
        backend: BackendKind::Strata,
        backend_label: "strata".into(),
    };
    prepare(
        PromptCacheSettings {
            enabled: true,
            dir: scratch.join("durable"),
            timeout: Duration::from_secs(2),
            max_entries: 1,
            max_bytes: 16 * GIB,
        },
        &crate::testkit::plan_of(&command),
    )
}

#[test]
fn qualified_engine_enables_staged_capture_as_before() {
    let scratch = TempDir::new("stage-qualified");
    let runtime = scratch.join("runtime");
    trust_runtime(&runtime, "0.1.44");
    let launch = launch_for(&scratch);

    let qualified = qualify_staging(&launch, &strata_args(&runtime, &[])).unwrap();

    assert_eq!(qualified.engine, "0.1.44");
    assert_eq!(qualified.context, 262_144);
    assert_eq!(qualified.bound, 15_304 * 262_144 + 2 * 118_063_152 + 7_784);
    assert_eq!(qualified.reserve, 4096 * 1024 * 1024);
    let reserved = qualify_staging(
        &launch,
        &strata_args(&runtime, &["--session-min-free-mib=512"]),
    );
    assert_eq!(reserved.unwrap().reserve, 512 * 1024 * 1024);
}

#[test]
fn an_untested_version_does_not_change_the_staging_decision() {
    let scratch = TempDir::new("stage-untested");
    let launch = launch_for(&scratch);

    // A checkout the sources of which qualify stages at any version: the engine check compares
    // the running engine with the checkout's, and a version outside the tried ones is only
    // `Untested` in the build.
    for version in ["0.1.41", "0.1.44", "0.1.50"] {
        let runtime = scratch.join(format!("trusted-{version}"));
        trust_runtime(&runtime, version);
        let qualified = qualify_staging(&launch, &strata_args(&runtime, &[])).unwrap();
        assert_eq!(qualified.engine, version);
    }

    // And a checkout whose sources do not qualify is declined at every version, a tried one too.
    for version in ["0.1.44", "0.1.50"] {
        let runtime = scratch.join(format!("plain-{version}"));
        scratch.write(
            format!("plain-{version}/engine/BUILD.json"),
            format!(r#"{{"version": "{version}"}}"#),
        );
        let error = qualify_staging(&launch, &strata_args(&runtime, &[])).unwrap_err();
        assert!(
            matches!(error, CacheError::Staging(StagingError::SerializerRevision)),
            "{version}: {error}"
        );
    }
}

#[test]
fn a_checkout_the_rules_cannot_read_is_never_qualified() {
    let scratch = TempDir::new("stage-unread");
    let launch = launch_for(&scratch);
    for (name, root) in layouts(&scratch) {
        let error = qualify_staging(&launch, &strata_args(&root, &[])).unwrap_err();
        assert!(
            matches!(error, CacheError::Staging(StagingError::SerializerRevision)),
            "{name}: {error}"
        );
    }
}

#[test]
fn a_checkout_with_the_pinned_sources_qualifies_through_the_production_path() {
    use crate::prompt_cache::qualification_seam::pin_sources;
    let scratch = TempDir::new("stage-pinned-sources");
    let runtime = scratch.join("runtime");
    // The five sources are the fixture's own, and the seam gives the rule their digests: nothing
    // else is stood in for. The checkout is not trusted, so `qualified_sources` and `engine_version`
    // run their production code, the evaluator reads the files and the version comes from the file.
    for (path, _) in FORMER_PINS {
        scratch.write(format!("runtime/{path}"), format!("fixture:{path}"));
    }
    scratch.write("runtime/engine/BUILD.json", r#"{"version": "0.1.44"}"#);
    let pins: Vec<(&'static str, u64)> = FORMER_PINS
        .iter()
        .map(|(path, _)| (*path, former_digest(&runtime.join(path)).unwrap()))
        .collect();
    pin_sources(&runtime, Box::leak(pins.into_boxed_slice()));
    let launch = launch_for(&scratch);
    let args = strata_args(&runtime, &[]);

    let qualified = qualify_staging(&launch, &args).unwrap();
    assert_eq!(qualified.engine, "0.1.44");
    assert_eq!(qualified.bound, bound(262_144).unwrap());

    // One source edited, one missing, one the wrong kind of file: the same rule declines each.
    for (label, change) in [("edited", Some("edited")), ("missing", None)] {
        let source = runtime.join(FORMER_PINS[2].0);
        let original = fs::read(&source).unwrap();
        match change {
            Some(text) => fs::write(&source, text).unwrap(),
            None => fs::remove_file(&source).unwrap(),
        }
        let error = qualify_staging(&launch, &args).unwrap_err();
        assert!(
            matches!(error, CacheError::Staging(StagingError::SerializerRevision)),
            "{label}: {error}"
        );
        fs::write(&source, original).unwrap();
    }

    // Qualified sources and a build record without a version: the engine cannot be named.
    scratch.write("runtime/engine/BUILD.json", r#"{"version": ""}"#);
    let error = qualify_staging(&launch, &args).unwrap_err();
    assert!(
        matches!(error, CacheError::Staging(StagingError::EngineBuild)),
        "{error}"
    );
}
