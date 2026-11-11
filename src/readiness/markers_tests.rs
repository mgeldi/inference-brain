//! The log markers of an engine are its spec's: llama.cpp's are the lines its server has always
//! printed, and an engine that is polled over HTTP takes no readiness from its log.

use super::*;
use crate::backend_kind::engine::ReadinessSpec;
use std::time::Duration;

#[test]
fn llama_log_markers_cover_the_legacy_and_pinned_builds() {
    let expected = LogMarkers {
        main_loop: "main: starting the main loop...",
        slots_idle: "srv  update_slots: all slots are idle",
        listening: &[
            "srv  llama_server: listening on",
            "srv  server_on_li: listening on",
        ],
        timeout: Duration::from_secs(1_800),
    };
    assert_eq!(
        BackendKind::LlamaCpp.spec().readiness,
        ReadinessSpec::Log(expected)
    );
    assert_eq!(llama_markers(), expected);
    // It is the only engine that is read from its log.
    for kind in BackendKind::ALL {
        let reads_its_log = matches!(kind.spec().readiness, ReadinessSpec::Log(_));
        assert_eq!(
            reads_its_log,
            kind == BackendKind::LlamaCpp,
            "{}",
            kind.as_str()
        );
        assert_eq!(kind.spec().readiness.http().is_some(), !reads_its_log);
    }
}

#[test]
fn a_progress_reads_the_markers_of_its_engines_spec() {
    let markers = llama_markers();
    let mut progress = StartupProgress::new_for_backend(BackendKind::LlamaCpp);
    let at = Duration::from_millis;
    assert!(
        progress
            .observe_line_at(markers.main_loop, at(10))
            .is_some()
    );
    assert_eq!(progress.main_loop_ms, Some(10));
    assert!(
        progress
            .observe_line_at(markers.listening[0], at(20))
            .is_some()
    );
    assert_eq!(progress.ready_ms, Some(20));
    // Slots idle after listening is still recorded; the first ready time stays.
    assert!(
        progress
            .observe_line_at(markers.slots_idle, at(30))
            .is_some()
    );
    assert_eq!(progress.slots_idle_ms, Some(30));
}

#[test]
fn an_engine_that_is_polled_takes_nothing_from_the_lines_of_its_log() {
    let markers = llama_markers();
    for kind in BackendKind::ALL {
        if kind == BackendKind::LlamaCpp {
            continue;
        }
        let mut progress = StartupProgress::new_for_backend(kind);
        for line in [markers.main_loop, markers.slots_idle]
            .into_iter()
            .chain(markers.listening.iter().copied())
        {
            assert_eq!(progress.observe_line(line), None, "{}", kind.as_str());
        }
        let snapshot = progress.snapshot();
        assert_eq!(
            (
                snapshot.main_loop_ms,
                snapshot.slots_idle_ms,
                snapshot.ready_ms
            ),
            (None, None, None),
            "{}",
            kind.as_str()
        );
    }
}
