//! `prepare_writeback`: the stage directory it returns for a launch it can qualify, why it
//! declines the rest, and that it only reads the command it is given. A Strata checkout cannot
//! be built in a fixture (its serializer sources are pinned by digest), so the success cases use
//! the qualification seam (`qualification_seam`); the cases that must fail do not, and so run the
//! production checks.

use super::*;
use crate::backend_kind::BackendKind;
use crate::config::PromptCacheSettings;
use crate::launch::LaunchCommand;
use crate::prompt_cache::{prepare, trust_runtime, trust_stage_filesystems};
use crate::testkit::TempDir;
use crate::units::Port;

const ENGINE: &str = "0.1.44";
const CONTEXT: u64 = 262_144;

/// A Strata launch the staging qualifies on its arguments: INT8 KV, four speculative tokens, a
/// context within the bound, and a runtime directory.
fn strata_command(runtime: &Path) -> LaunchCommand {
    let args = [
        "--kv",
        "int8",
        "--spec",
        "4",
        "--max-context",
        "262144",
        "--runtime-dir",
        &runtime.display().to_string(),
    ];
    LaunchCommand {
        program: "/nonexistent/python".into(),
        args: args.map(String::from).to_vec(),
        env: vec![],
        model_key: "parent".into(),
        port: Port::from(0),
        backend: BackendKind::Strata,
        backend_label: "strata".into(),
    }
}

fn launch_in(command: &LaunchCommand, durable: PathBuf) -> CacheLaunch {
    prepare(
        PromptCacheSettings {
            enabled: true,
            dir: durable,
            timeout: Duration::from_secs(2),
            max_entries: 1,
            max_bytes: 16 * GIB,
        },
        &crate::testkit::plan_of(command),
    )
}

/// A trusted checkout and stage root under `scratch`.
fn trusted(scratch: &TempDir) -> (LaunchCommand, PathBuf) {
    let runtime = scratch.join("runtime");
    let stage_root = scratch.join("stage");
    trust_runtime(&runtime, ENGINE);
    trust_stage_filesystems(&stage_root);
    (strata_command(&runtime), stage_root)
}

#[test]
fn a_trusted_checkout_stages_in_a_private_directory_below_the_root() {
    let scratch = TempDir::new("stage-writeback");
    let (command, stage_root) = trusted(&scratch);
    let mut launch = launch_in(&command, scratch.join("durable"));
    let before = command.clone();

    let staged = prepare_writeback(&mut launch, &command, &stage_root).unwrap();

    let path = staged.expect("a qualified launch stages");
    assert_eq!(path.parent(), Some(stage_root.as_path()));
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "the launch's own directory is private");
    assert!(launch.stages_writeback());
    let stage = launch.staging.as_ref().unwrap();
    assert_eq!(
        (stage.path.as_path(), stage.engine.as_str()),
        (path.as_path(), ENGINE)
    );
    assert_eq!(stage.bound, bound(CONTEXT).unwrap());
    assert_eq!(command, before, "the command is read, not edited");
}

#[test]
fn a_checkout_nothing_vouches_for_is_declined_at_the_digest_gate() {
    let scratch = TempDir::new("stage-writeback");
    let (_, stage_root) = trusted(&scratch);
    let command = strata_command(&scratch.join("another-runtime"));
    let mut launch = launch_in(&command, scratch.join("durable"));

    let error = prepare_writeback(&mut launch, &command, &stage_root).unwrap_err();

    assert!(error.to_string().contains("serializer"), "{error}");
    assert!(!launch.stages_writeback());
    assert!(
        !stage_root.exists(),
        "nothing is created for a launch that is declined"
    );
}

#[test]
fn trusting_the_filesystems_does_not_excuse_a_stage_root_others_can_enter() {
    let scratch = TempDir::new("stage-writeback");
    let (command, stage_root) = trusted(&scratch);
    fs::create_dir(&stage_root).unwrap();
    fs::set_permissions(&stage_root, fs::Permissions::from_mode(0o755)).unwrap();
    let mut launch = launch_in(&command, scratch.join("durable"));

    let error = prepare_writeback(&mut launch, &command, &stage_root).unwrap_err();

    assert!(
        matches!(error, CacheError::Staging(StagingError::RootNotPrivate)),
        "{error}"
    );
    assert!(!launch.stages_writeback());
}

#[test]
fn an_engine_without_staging_or_a_failed_preparation_stages_nothing() {
    let scratch = TempDir::new("stage-writeback");
    let (strata, stage_root) = trusted(&scratch);
    let llama = LaunchCommand {
        backend: BackendKind::LlamaCpp,
        ..strata.clone()
    };
    let mut launch = launch_in(&llama, scratch.join("durable"));
    assert_eq!(
        prepare_writeback(&mut launch, &llama, &stage_root).unwrap(),
        None
    );

    let blocker = scratch.write("blocker", b"a file, not a directory");
    let mut unusable = launch_in(&strata, blocker.join("cache"));
    assert!(
        unusable.preparation_error().is_some(),
        "the directory cannot be made"
    );
    assert_eq!(
        prepare_writeback(&mut unusable, &strata, &stage_root).unwrap(),
        None
    );
    assert!(!stage_root.exists());
}
