//! The prompt-cache identity of a launch plan against the 22 pinned commands: it is the digest the
//! identity goldens pin, taken from the plan's current command, so from the decorated plan. The
//! facts the cache is prepared with (`single_slot`, `slot_save_path`) are the plan's too. Compiled
//! on the host the goldens were taken on.

use super::identity_goldens::{IDENTITY_GOLDENS, neutral_commands};
use crate::backend_kind::BackendKind;
use crate::config::PromptCacheSettings;
use crate::launch::LaunchCommand;
use crate::launch::plan::{DecorateCtx, LaunchPlan};
use crate::testkit::{TempDir, plan_of};
use crate::units::Port;
use std::path::PathBuf;
use std::time::Duration;

/// The directory a conversation launch is given for its slot saves.
const CONVERSATIONS: &str = "/synthetic/conversations";

fn conversation_ctx() -> DecorateCtx {
    DecorateCtx {
        conversation_dir: Some(PathBuf::from(CONVERSATIONS)),
        ..DecorateCtx::default()
    }
}

fn pinned(name: &str) -> LaunchCommand {
    neutral_commands()
        .into_iter()
        .find(|(candidate, _)| *candidate == name)
        .unwrap_or_else(|| panic!("no pinned command {name}"))
        .1
}

fn golden(name: &str) -> &'static str {
    IDENTITY_GOLDENS
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, golden)| golden.cache_identity)
        .unwrap_or_else(|| panic!("no golden {name}"))
}

#[test]
fn cache_identity_of_the_decorated_plan_equals_the_golden() {
    let commands = neutral_commands();
    assert_eq!(commands.len(), IDENTITY_GOLDENS.len());
    for ((name, command), (golden_name, golden)) in commands.iter().zip(IDENTITY_GOLDENS) {
        assert_eq!(name, golden_name);
        let plan = plan_of(command);
        // What a start with no cache decoration adds (the metrics flag, the staging transport
        // out) is not part of what a saved state fits.
        let decorated = plan.decorate(&DecorateCtx::default());
        assert_eq!(
            plan.cache_identity(),
            golden.cache_identity,
            "{name}: built"
        );
        assert_eq!(
            decorated.cache_identity(),
            golden.cache_identity,
            "{name}: decorated"
        );
    }
}

/// Values captured with the free `launch_identity` of the commit before it was removed, on the
/// command the same decoration gave.
#[test]
fn cache_identity_is_taken_after_s1_and_s2() {
    // A catalog row that keeps the slot path for its own directory: nothing is added.
    let own = "llama defaults";
    let plan = plan_of(&pinned(own)).decorate(&conversation_ctx());
    assert_eq!(
        plan.cache_identity(),
        golden(own),
        "{own}: its slot path stays"
    );

    // Rows without one get the conversation directory (S1) and, on llama.cpp, the metrics flag
    // (S2); the identity follows the directory and ignores the flag.
    for (name, expected) in [
        ("llama prompt cache off", "f48d3b76c3383ae1"),
        // Re-taken with the Strata goldens by decision (T-029): argv[1] is the adapter script.
        (
            "strata coder profile, options at every level, cache off",
            "e5ca69f800f51d43",
        ),
    ] {
        let built = plan_of(&pinned(name));
        let decorated = built.decorate(&conversation_ctx());
        assert!(
            decorated
                .command()
                .args
                .iter()
                .any(|arg| arg == CONVERSATIONS)
        );
        assert_ne!(decorated.cache_identity(), built.cache_identity(), "{name}");
        assert_eq!(decorated.cache_identity(), expected, "{name}");
        // It is the digest of the decorated command, not of `built`: a plan of the decorated
        // command as its own built command says the same.
        assert_eq!(
            plan_of(decorated.command()).cache_identity(),
            decorated.cache_identity(),
            "{name}"
        );
    }
}

fn command(backend: BackendKind, args: &[&str]) -> LaunchCommand {
    LaunchCommand {
        program: "/synthetic/runtime".into(),
        args: args.iter().map(ToString::to_string).collect(),
        env: vec![],
        model_key: "not-in-the-catalog".into(),
        port: Port::from(8081),
        backend,
        backend_label: "fixture".into(),
    }
}

/// What `prepare_conversations` says of the launch, in a directory of its own.
fn conversation_supported(plan: &LaunchPlan) -> bool {
    let dir = TempDir::new("plan-cache-identity");
    let settings = PromptCacheSettings {
        enabled: true,
        dir: dir.path().to_path_buf(),
        timeout: Duration::from_secs(2),
        max_entries: 1,
        max_bytes: 64 * 1024,
    };
    crate::prompt_cache::prepare_conversations(settings, plan).conversation_supported()
}

#[test]
fn single_slot_comes_from_plan_facts() {
    let cases: &[(BackendKind, &[&str], bool)] = &[
        // No `-np` is llama.cpp's auto count, four slots (WIN-218).
        (BackendKind::LlamaCpp, &[], false),
        (BackendKind::LlamaCpp, &["--parallel", "1"], true),
        (BackendKind::LlamaCpp, &["-np=1"], true),
        (BackendKind::LlamaCpp, &["--parallel", "2"], false),
        (
            BackendKind::LlamaCpp,
            &["--parallel", "2", "-np", "1"],
            true,
        ),
        (BackendKind::LlamaCpp, &["-np", "1", "--parallel=4"], false),
        // An unusable value is not one slot (the count the launch states would be unknown).
        (BackendKind::LlamaCpp, &["--parallel", "many"], false),
        (BackendKind::LlamaCpp, &["--parallel"], false),
        // The inline spelling of an unusable value, and a value slot that holds another option.
        (BackendKind::LlamaCpp, &["--parallel=many"], false),
        (BackendKind::LlamaCpp, &["--parallel", "-np", "1"], false),
        // Strata spells one slot 0, and a count of one is one slot as well (T-029: the engine
        // turns a batch of one off, so `--slots=1` serves one request at a time).
        (BackendKind::Strata, &[], true),
        (BackendKind::Strata, &["--batch", "0"], true),
        (BackendKind::Strata, &["--batch", "1"], true),
        (BackendKind::Strata, &["--batch", "4"], false),
        (BackendKind::Strata, &["--slots=1"], true),
        // An engine with no parallel option states no slot count at all.
        (BackendKind::Vllm, &[], false),
        // PolyStrata spells it the same way; it has no conversation cache to read the fact.
        (BackendKind::PolyStrata, &["--batch", "0"], true),
        (BackendKind::PolyStrata, &["--batch", "4"], false),
    ];
    for (backend, args, single) in cases {
        let plan = plan_of(&command(*backend, args));
        assert_eq!(
            plan.facts().single_slot,
            *single,
            "{} {args:?}",
            backend.as_str()
        );
        let conversations = plan.spec().caps.conversation_cache;
        assert_eq!(
            conversation_supported(&plan),
            conversations && *single,
            "{} {args:?}: the cache reads the fact",
            backend.as_str()
        );
    }
    // The explicit count the launch states is the other fact, and says what the first cannot.
    let pool = plan_of(&command(BackendKind::LlamaCpp, &["--parallel", "2"]));
    assert_eq!(pool.facts().slots.parallel_slots, Some(2));
    assert!(!pool.facts().single_slot);
}

#[test]
fn the_slot_save_path_fact_follows_the_command_through_the_stages() {
    let built = plan_of(&command(BackendKind::LlamaCpp, &["-c", "4096"]));
    assert_eq!(built.facts().slot_save_path, None);

    let decorated = built.decorate(&conversation_ctx());
    assert_eq!(
        decorated.facts().slot_save_path.as_deref(),
        Some(CONVERSATIONS)
    );
    assert_eq!(
        built.facts().slot_save_path,
        None,
        "the built plan is as it was"
    );
    // The listen options change and the slot path does not.
    let physical = decorated.physical(Port::from(18081));
    assert_eq!(
        physical.facts().slot_save_path.as_deref(),
        Some(CONVERSATIONS)
    );

    // The last one states the directory, in either spelling; an option with no value states an
    // empty one.
    for (args, expected) in [
        (
            &["--slot-save-path", "/a", "--slot-save-path=/b"][..],
            Some("/b"),
        ),
        (
            &["--slot-save-path=/a", "--slot-save-path", "/b"],
            Some("/b"),
        ),
        (&["--slot-save-path"], Some("")),
        (&["--slot-save-pathology", "/a"], None),
    ] {
        let plan = plan_of(&command(BackendKind::Strata, args));
        assert_eq!(plan.facts().slot_save_path.as_deref(), expected, "{args:?}");
    }

    // An engine with no slot cache has no slot-save directory to state.
    let vllm = plan_of(&command(BackendKind::Vllm, &["--slot-save-path", "/a"]));
    assert_eq!(vllm.facts().slot_save_path, None);

    // The two edits a stage after the transforms makes are followed too.
    let mut edited = plan_of(&command(BackendKind::LlamaCpp, &["--slot-save-path", "/a"]));
    edited.append_option("--slot-save-path", "/b");
    assert_eq!(edited.facts().slot_save_path.as_deref(), Some("/b"));
    edited.remove_option("--slot-save-path");
    assert_eq!(edited.facts().slot_save_path, None);
}
