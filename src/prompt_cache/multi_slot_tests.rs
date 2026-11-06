//! A launch that states more than one slot has no slot-save prompt cache (R-11): the engines that
//! declare it (`ParallelSlotsCapability::disables`) neither save nor restore one, and the launch is
//! neither staged nor captured, so a backend that answers a slot action with 501 is not asked at
//! every switch-away. The decision is read off the plan's facts, from the count the arguments
//! state; a launch that states none, or one, or an auto spelling, keeps the cache it had.
//! One predicate serves the cache, the plan's facts and the conversation gate: the matrix below
//! runs every spelling through all of them.

use super::*;
use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::DISABLES_PROMPT_CACHE;
use crate::config::PromptCacheSettings;
use crate::launch::LaunchCommand;
use crate::prompt_cache::prepare;
use crate::testkit::{TempDir, http_ok, serve_once};
use crate::units::Port;

fn settings(dir: &Path) -> PromptCacheSettings {
    PromptCacheSettings {
        enabled: true,
        dir: dir.to_path_buf(),
        timeout: Duration::from_millis(500),
        max_entries: 1,
        max_bytes: 16 * 1024 * 1024 * 1024,
    }
}

fn command(backend: BackendKind, args: &[&str]) -> LaunchCommand {
    LaunchCommand {
        program: PathBuf::from("/nonexistent/server"),
        args: args.iter().map(ToString::to_string).collect(),
        env: vec![],
        model_key: "model".into(),
        port: Port::from(8081),
        backend,
        backend_label: "test".into(),
    }
}

/// Whether a save and a restore of the launch reach a backend that answers every request, and
/// the outcomes they gave.
fn reaches_backend(backend: BackendKind, args: &[&str]) -> (bool, CacheState, CacheState) {
    let scratch = TempDir::new("multi-slot");
    let server = serve_once(vec![
        http_ok("{\"n_written\":0}"),
        http_ok("{\"n_restored\":0}"),
    ]);
    let mut launch = prepare(
        settings(&scratch.join("cache")),
        &crate::testkit::plan_of(&command(backend, args)),
    );
    launch.rebind_port(Port::from(server.port));
    let saved = save_launch(&launch).state;
    let restored = restore_launch(&launch).state;
    (!server.requests().is_empty(), saved, restored)
}

/// Launches whose count the arguments state above one: the engine is not asked to save or restore.
const SEVERAL: &[(BackendKind, &[&str])] = &[
    (BackendKind::Strata, &["--batch", "4"]),
    (BackendKind::Strata, &["--slots=2"]),
    (BackendKind::Strata, &["--batch", "8"]),
    (BackendKind::Strata, &["--batch", "1", "--slots", "3"]),
    (BackendKind::LlamaCpp, &["-np", "2"]),
    (BackendKind::LlamaCpp, &["--parallel", "8"]),
    (BackendKind::LlamaCpp, &["--parallel=4"]),
    (BackendKind::LlamaCpp, &["-np", "1", "--parallel=4"]),
    (BackendKind::LlamaCpp, &["-np", "-1", "-np", "3"]),
];

/// Launches that state no count above one, however they spell it: no option, one slot, zero, and
/// the auto spellings (llama.cpp reads `-1`, `0` and a word that is no number as auto: four slots on
/// a unified cache). They keep the cache they had before the slot counts were read: a row without
/// `-np` saves slot 0 of its four auto slots, and so does one that writes `-np -1`.
const KEPT: &[(BackendKind, &[&str])] = &[
    (BackendKind::Strata, &[]),
    (BackendKind::Strata, &["--batch", "0"]),
    (BackendKind::Strata, &["--batch", "1"]),
    (BackendKind::Strata, &["--slots=1"]),
    (BackendKind::Strata, &["--batch", "4", "--batch", "0"]),
    (BackendKind::Strata, &["--batch", "many"]),
    (BackendKind::LlamaCpp, &[]),
    (BackendKind::LlamaCpp, &["-np", "1"]),
    (BackendKind::LlamaCpp, &["-np", "0"]),
    (BackendKind::LlamaCpp, &["-np", "-1"]),
    (BackendKind::LlamaCpp, &["--parallel=-1"]),
    (BackendKind::LlamaCpp, &["--parallel", "auto"]),
    (BackendKind::LlamaCpp, &["-np", "many"]),
    (BackendKind::LlamaCpp, &["-np", "2", "-np", "-1"]),
];

#[test]
fn a_launch_with_several_slots_neither_saves_nor_restores_the_slot_cache() {
    for (backend, args) in SEVERAL {
        let (asked, saved, restored) = reaches_backend(*backend, args);
        assert!(!asked, "{} {args:?} asked the backend", backend.as_str());
        assert_eq!(
            (saved, restored),
            (CacheState::Skipped, CacheState::Skipped),
            "{} {args:?}",
            backend.as_str()
        );
    }
}

#[test]
fn a_launch_that_states_no_count_above_one_still_reaches_the_backend() {
    for (backend, args) in KEPT {
        let (asked, saved, _) = reaches_backend(*backend, args);
        assert!(
            asked,
            "{} {args:?} did not ask the backend",
            backend.as_str()
        );
        assert_ne!(saved, CacheState::Skipped, "{} {args:?}", backend.as_str());
    }
}

/// The plan of a launch of `backend` with `args`.
fn plan_with(backend: BackendKind, args: &[&str]) -> crate::launch::plan::LaunchPlan {
    crate::testkit::plan_of(&command(backend, args))
}

#[test]
fn the_cache_the_facts_and_the_conversation_gate_read_one_predicate() {
    for (matrix, off) in [(SEVERAL, true), (KEPT, false)] {
        for (backend, args) in matrix {
            let plan = plan_with(*backend, args);
            let launch = prepare(settings(Path::new("/nonexistent/cache")), &plan);
            let label = format!("{} {args:?}", backend.as_str());
            // The cache gate, the admission facts and the supervisor's conversation gate (the
            // command's own reading) all say what the plan's stated count says.
            assert_eq!(launch.slot_cache_disabled, off, "{label}: cache");
            assert_eq!(plan.facts().slots.is_several(), off, "{label}: facts");
            assert_eq!(
                crate::model_slots::launch_is_multi_slot(plan.built()),
                off,
                "{label}: conversations"
            );
            assert_eq!(
                plan.admission().disables.contains(&DISABLES_PROMPT_CACHE),
                off,
                "{label}: admission"
            );
        }
    }
}
