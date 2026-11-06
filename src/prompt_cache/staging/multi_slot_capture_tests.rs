//! The staged capture of a launch with several slots is skipped before the engine is asked: the
//! server answers a slot save with 501 while batch slots run, so even a qualified checkout with a
//! prior checkpoint to continue must not reach its `/v1/status` check, let alone its save. A
//! single slot, however it is spelled, goes on as it did. The launch is not even prepared for
//! staging: no stage directory is made and no warning says staging is unavailable.

use super::*;
use crate::backend_kind::BackendKind;
use crate::config::PromptCacheSettings;
use crate::prompt_cache::prepare;
use crate::testkit::{TempDir, http_ok, serve_once};
use crate::units::Port;

/// The recorded `/v1/status` answer of Strata 0.1.44.
const STATUS: &str = include_str!("../../backends/fixtures/strata-v1-status-0.1.44.json");

/// A checkpoint of the layout the staging reads (the one the positive capture test continues).
fn prior_checkpoint() -> Vec<u8> {
    let mut bytes = vec![0u8; 240];
    bytes[..8].copy_from_slice(b"STRSESS\x01");
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&64u32.to_le_bytes());
    bytes[16..24].copy_from_slice(&7u64.to_le_bytes());
    bytes[24..32].copy_from_slice(&8u64.to_le_bytes());
    bytes[32..40].copy_from_slice(&160u64.to_le_bytes());
    for (index, field) in GEOMETRY.iter().enumerate() {
        bytes[64 + index * 8..72 + index * 8].copy_from_slice(&field.to_le_bytes());
    }
    bytes[216..224].copy_from_slice(&48u64.to_le_bytes());
    bytes[232..240].copy_from_slice(&2u64.to_le_bytes());
    let hash = native_header_hash(&bytes[..56]).unwrap();
    bytes[56..64].copy_from_slice(&hash.to_le_bytes());
    bytes
}

/// Whether capturing a launch of Strata with `slots` asked the engine, and what came of it.
fn capture(slots: &[&str]) -> (bool, CacheState) {
    let scratch = TempDir::new("stage-several-slots");
    let stage_dir = scratch.join("stage");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&stage_dir)
        .unwrap();
    let server = serve_once(vec![http_ok(STATUS)]);
    let mut args = vec!["--kv", "int8", "--spec", "4", "--max-context", "1024"];
    args.extend(slots);
    let command = crate::launch::LaunchCommand {
        program: "/nonexistent/python".into(),
        args: args.iter().map(ToString::to_string).collect(),
        env: vec![],
        model_key: "parent".into(),
        port: Port::from(server.port),
        backend: BackendKind::Strata,
        backend_label: "strata".into(),
    };
    let mut launch = prepare(
        PromptCacheSettings {
            enabled: true,
            dir: scratch.join("durable"),
            timeout: Duration::from_secs(2),
            max_entries: 1,
            max_bytes: 512,
        },
        &crate::testkit::plan_of(&command),
    );
    launch.staging = Some(Arc::new(StageDirectory {
        path: stage_dir,
        bound: bound(1024).unwrap(),
        disk_reserve: 4 * GIB,
        context: 1024,
        engine: "0.1.44".into(),
    }));
    let bytes = prior_checkpoint();
    fs::write(state_path(&launch.settings.dir, &launch.model_key), &bytes).unwrap();
    write_metadata(
        &meta_path(&launch.settings.dir, &launch.model_key),
        &serde_json::json!({
            "owner": OWNER, "fingerprint": launch.identity,
            "model_key": launch.model_key, "bytes": bytes.len(),
        }),
    )
    .unwrap();

    let state = match capture_launch(&launch, Some((Mib::from(0), Mib::from(0)))) {
        Capture::Complete(outcome) => outcome.state,
        Capture::Staged(_) => CacheState::Staged,
    };
    (!server.requests().is_empty(), state)
}

#[test]
fn a_launch_with_several_slots_is_not_captured_and_the_engine_is_not_asked() {
    for slots in [&["--batch", "2"][..], &["--batch", "8"], &["--slots=4"]] {
        assert_eq!(capture(slots), (false, CacheState::Skipped), "{slots:?}");
    }
}

#[test]
fn a_launch_with_one_slot_is_asked_about_its_engine_as_before() {
    for slots in [
        &[][..],
        &["--batch", "0"],
        &["--batch", "1"],
        &["--slots=1"],
    ] {
        let (asked, state) = capture(slots);
        assert!(asked, "{slots:?}: the status check was not reached");
        assert_ne!(state, CacheState::Skipped, "{slots:?}");
    }
}

/// What `prepare_writeback` decides for a trusted Strata checkout launched with `slots` and `spec`
/// speculative tokens: the result, whether the launch holds a stage directory, and whether the
/// stage root was made.
fn prepared(slots: &[&str], spec: &str) -> (Result<Option<PathBuf>, String>, bool, bool) {
    use crate::prompt_cache::{trust_runtime, trust_stage_filesystems};
    let scratch = TempDir::new("stage-prepare-several");
    let (runtime, stage_root) = (scratch.join("runtime"), scratch.join("stage"));
    trust_runtime(&runtime, "0.1.44");
    trust_stage_filesystems(&stage_root);
    let runtime_arg = runtime.display().to_string();
    let mut args = vec![
        "--kv",
        "int8",
        "--spec",
        spec,
        "--max-context",
        "262144",
        "--runtime-dir",
        &runtime_arg,
    ];
    args.extend(slots);
    let command = crate::launch::LaunchCommand {
        program: "/nonexistent/python".into(),
        args: args.iter().map(ToString::to_string).collect(),
        env: vec![],
        model_key: "parent".into(),
        port: Port::from(0),
        backend: BackendKind::Strata,
        backend_label: "strata".into(),
    };
    let mut launch = prepare(
        PromptCacheSettings {
            enabled: true,
            dir: scratch.join("durable"),
            timeout: Duration::from_secs(2),
            max_entries: 1,
            max_bytes: 16 * GIB,
        },
        &crate::testkit::plan_of(&command),
    );
    let result = prepare_writeback(&mut launch, &command, &stage_root).map_err(|e| e.to_string());
    (result, launch.stages_writeback(), stage_root.exists())
}

#[test]
fn a_launch_with_several_slots_is_not_prepared_for_staging() {
    for slots in [&["--batch", "2"][..], &["--batch", "8"], &["--slots=4"]] {
        // Qualified, or not: the cache is off by design, so there is no stage directory, no
        // `--slot-save-stage-path` for the engine and no warning that staging is unavailable.
        for spec in ["4", "3"] {
            assert_eq!(
                prepared(slots, spec),
                (Ok(None), false, false),
                "{slots:?} spec {spec}"
            );
        }
    }
}

#[test]
fn a_launch_with_one_slot_is_prepared_for_staging_as_before() {
    for slots in [
        &[][..],
        &["--batch", "0"],
        &["--batch", "1"],
        &["--slots=1"],
    ] {
        let (result, staged, root_made) = prepared(slots, "4");
        assert!(matches!(result, Ok(Some(_))), "{slots:?}: {result:?}");
        assert!(staged && root_made, "{slots:?}");
        let (declined, ..) = prepared(slots, "3");
        let reason = declined.unwrap_err();
        assert!(reason.contains("MTP4"), "{slots:?}: {reason}");
    }
}
