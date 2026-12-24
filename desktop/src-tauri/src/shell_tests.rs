//! The production shell, over doors that record: what a core event becomes on the way to the
//! window (the check that every channel carries its own event), when the first-paint watchdog
//! starts, which exit requests are held, and which thread carries out a click on the tray.
//! The core itself is not started here (it would own a daemon and a lock); a shell with no core is
//! the state of a window before its start, and the commands answer it with the words for it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use inference_brain::desktop::events::{ConnectionState, Notice, WindowState};
use inference_brain::desktop::{DashboardView, DesktopEvent, UiPrefs, UiSize};
#[cfg(unix)]
use inference_brain::product::VersionHeldReason;
use inference_brain::product::{
    CatalogDocument, CatalogState, EngineRanking, HardwareInventory, PairRecommendation,
    ProductPaths, ProductSnapshot,
};
use serde_json::{Value, json};

use crate::Flags;
use crate::commands::Bridge;
use crate::door_fixture_tests::{
    Asked, BoardLog, DoorLog, PATIENCE, TICK, TrayLog, not_waits_for, waits_for,
};
use crate::shell::Shell;
use crate::window::{Door, ExitCause};
use crate::worker::Worker;

fn shell_over(door: &Arc<DoorLog>, locale: Option<&str>) -> Arc<Shell> {
    Shell::new(
        Arc::clone(door) as Arc<dyn Door>,
        Arc::new(BoardLog::default()),
        Arc::clone(&door.lifecycle),
        locale.map(str::to_string),
    )
}

fn dashboard() -> DashboardView {
    DashboardView::from_json(&json!({
        "revision": 1,
        "models_revision": 3,
        "status": { "model": "test-model" },
        "models": [{ "key": "test-model", "display_name": "Test Model" }],
        "gpu": { "used_mib": 0 },
        "requests": []
    }))
    .expect("a dashboard document the test builds itself")
}

fn snapshot() -> ProductSnapshot {
    ProductSnapshot {
        paths: ProductPaths::from_root(PathBuf::from("~/models/desktop-fixture")),
        catalog: CatalogDocument {
            toml: String::new(),
            settings: Value::Null,
            models: Vec::new(),
            configured: false,
        },
        runtimes: Vec::new(),
        hardware: HardwareInventory::default(),
        support: Vec::new(),
        jobs: Vec::new(),
        status: None,
        doctor: None,
        last_error: None,
        owns_supervisor: false,
        attached_lifecycle_allowed: false,
        autostart_enabled: false,
        autostart_issue: None,
        autostart_manual: None,
        catalog_state: CatalogState::Present,
        engine_ranking: EngineRanking::default(),
        pairs: PairRecommendation::default(),
    }
}

/// What the shell emitted, in order.
fn emitted(seen: &std::sync::mpsc::Receiver<Asked>, count: usize) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    let end = Instant::now() + PATIENCE;
    while out.len() < count {
        let left = end.saturating_duration_since(Instant::now());
        match seen.recv_timeout(left) {
            Ok(Asked::Emitted { channel, payload }) => out.push((channel, payload)),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    out
}

#[test]
fn every_event_of_the_core_goes_out_on_its_own_channel_with_its_own_payload() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    let events = vec![
        DesktopEvent::Dashboard(Arc::new(dashboard())),
        DesktopEvent::Product(Box::new(snapshot())),
        DesktopEvent::Connection(ConnectionState::Lost),
        DesktopEvent::Window(WindowState {
            visible: true,
            focused: false,
        }),
        DesktopEvent::Notice(Notice::TokenRegenerated),
    ];
    let wanted: Vec<(String, Value)> = events
        .iter()
        .map(|event| {
            (
                event.channel().to_string(),
                event.payload().expect("a payload"),
            )
        })
        .collect();

    for event in events {
        shell.publish(event);
    }

    assert_eq!(
        emitted(&seen, wanted.len()),
        wanted,
        "each kind of event is on the channel it names and carries the bare payload of its kind"
    );
}

#[test]
fn an_alert_is_a_notification_in_the_owners_language_and_a_failed_poll_is_not() {
    let (door, seen) = DoorLog::new("main");
    let german = shell_over(&door, Some("de_DE.UTF-8"));

    german.publish(DesktopEvent::Notice(Notice::ModelReloaded {
        model: "test-model".to_string(),
    }));
    german.publish(DesktopEvent::Notice(Notice::PollFailed {
        message: "no answer".to_string(),
    }));

    let mut notified = Vec::new();
    assert!(waits_for(&seen, |asked| {
        if let Asked::Notified { title, body } = asked {
            notified.push((title.clone(), body.clone()));
        }
        matches!(asked, Asked::Emitted { channel, .. } if channel == "ib://notice")
            && !notified.is_empty()
    }));
    assert_eq!(
        notified,
        [(
            "Modell geladen".to_string(),
            "test-model ist wieder geladen".to_string()
        )],
        "title and body are in the same language"
    );
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "a failed poll is the page head's words, not a noise the desktop makes"
    );
}

#[test]
fn an_auto_language_follows_the_locale_of_the_session() {
    let (door, _seen) = DoorLog::new("main");

    assert_eq!(
        shell_over(&door, Some("de_AT.UTF-8")).language(),
        crate::text::Lang::De
    );
    assert_eq!(
        shell_over(&door, Some("en_US.UTF-8")).language(),
        crate::text::Lang::En
    );
    assert_eq!(shell_over(&door, None).language(), crate::text::Lang::En);
}

#[test]
fn a_tray_only_run_never_starts_the_first_paint_watchdog() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    shell.set_tray(TrayLog::new().0);

    shell.present(&Flags {
        no_window: true,
        ..Flags::default()
    });
    shell.tick(Instant::now() + Duration::from_secs(3600));

    assert!(!shell.watchdog_running(), "no window was shown");
    assert!(
        not_waits_for(&seen, |asked| matches!(
            asked,
            Asked::Notified { .. } | Asked::Show { .. }
        )),
        "a window that never maps is neither shown nor reported blank"
    );
}

#[test]
fn a_start_at_login_waits_in_the_tray_without_a_window() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    shell.set_tray(TrayLog::new().0);

    shell.present(&Flags {
        autostart: true,
        ..Flags::default()
    });

    assert!(!shell.watchdog_running(), "no window was shown");
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Show { .. })),
        "the session's start opens no window"
    );
}

#[test]
fn a_run_with_a_window_shows_it_and_starts_the_watchdog() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);

    shell.present(&Flags::default());

    assert!(waits_for(&seen, |asked| matches!(
        asked,
        Asked::Show { .. }
    )));
    assert!(shell.watchdog_running());
}

#[test]
fn the_first_show_starts_the_watchdog_and_a_page_that_never_reports_is_named() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    assert!(!shell.watchdog_running());

    shell.show_main();
    assert!(shell.watchdog_running(), "the first show starts the clock");
    shell.tick(Instant::now() + Duration::from_secs(3600));

    assert!(
        waits_for(&seen, |asked| matches!(
            asked,
            Asked::Notified { body, .. } if body.contains("WEBKIT_DISABLE_DMABUF_RENDERER=1")
        )),
        "a shown window that never painted is reported with the escape hatch"
    );
}

#[test]
fn a_page_that_reported_ready_is_never_named_blank() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    shell.show_main();
    shell.app_ready().expect("the report");

    shell.tick(Instant::now() + Duration::from_secs(3600));

    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "the report stood the watchdog down"
    );
}

#[test]
fn a_page_that_paints_is_answered_with_a_connection_only_once_the_core_has_one() {
    let (door, _seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);

    assert_eq!(
        shell.app_ready().expect("the report"),
        None,
        "a shell with no core has no state to hand over, and does not make one up"
    );
}

#[test]
fn every_window_that_is_built_has_to_report_on_its_own() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    shell.show_main();
    shell.app_ready().expect("the first page paints");
    shell.tick(Instant::now() + Duration::from_secs(3600));
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "the first page painted"
    );

    // the window is closed (destroyed) and shown again: a new page, which has not reported
    shell.window_hide().expect("the window is hidden");
    shell.show_main();
    shell.tick(Instant::now() + Duration::from_secs(3600));

    assert!(
        waits_for(&seen, |asked| matches!(
            asked,
            Asked::Notified { body, .. } if body.contains("WEBKIT_DISABLE_DMABUF_RENDERER=1")
        )),
        "the report of the page that is gone does not stand the new one down"
    );
}

#[test]
fn the_page_of_a_window_nobody_looks_at_is_told_to_rest() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    for told in [true, false] {
        shell.rest(told);
        assert!(waits_for(
            &seen,
            |asked| matches!(asked, Asked::Rest { resting } if *resting == told)
        ));
    }
}

#[test]
fn a_window_closed_before_its_first_paint_is_never_named_blank() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    shell.show_main(); // the first build is the slowest: it loads WebKit
    shell
        .window_hide()
        .expect("the person closes the window before the page painted");

    shell.tick(Instant::now() + Duration::from_secs(3600));

    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "a window that is gone is not a blank one"
    );
}

#[test]
fn a_window_shown_again_after_such_a_close_is_watched_from_its_own_build() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    shell.show_main();
    shell.window_hide().expect("closed before the first paint");
    shell.tick(Instant::now() + Duration::from_secs(3600));

    shell.show_main(); // a new page, which has to report on its own
    shell.tick(Instant::now() + Duration::from_secs(7200));

    assert!(
        waits_for(&seen, |asked| matches!(
            asked,
            Asked::Notified { body, .. } if body.contains("WEBKIT_DISABLE_DMABUF_RENDERER=1")
        )),
        "the stand-down of the window that is gone does not outlive the next build"
    );
}

#[test]
fn a_window_rebuilt_for_a_show_that_waited_is_noted_as_on_screen() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);

    shell.window_rebuilt();

    assert!(
        waits_for(&seen, |asked| matches!(
            asked,
            Asked::Noted { visible: true, .. }
        )),
        "the destroy noted a window nobody sees; the build that followed is looked at"
    );
}

#[test]
fn a_show_of_a_window_that_is_there_does_not_start_the_clock_again() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    shell.show_main();
    shell.app_ready().expect("the page paints");

    shell.show_main(); // a second launch, or the tray, while the window is open
    shell.tick(Instant::now() + Duration::from_secs(3600));

    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "a window that is already painted is not a new page"
    );
}

#[test]
fn the_last_window_going_does_not_end_the_app_but_a_stop_that_ends_does() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    let held = AtomicBool::new(false);

    shell.exit_requested(ExitCause::LastWindowGone, &|| {
        held.store(true, Ordering::SeqCst)
    });
    assert!(
        held.load(Ordering::SeqCst),
        "the toolkit asks to end the app because its last window was destroyed: the tray stays"
    );

    held.store(false, Ordering::SeqCst);
    shell.exit_requested(ExitCause::Asked, &|| held.store(true, Ordering::SeqCst));
    assert!(
        !held.load(Ordering::SeqCst),
        "a request the shell made on purpose (a start that cannot go on) ends the app"
    );

    shell.quit_app().expect("the stop is started");
    assert!(waits_for(&seen, |asked| matches!(asked, Asked::Exit)));
    shell.exit_requested(ExitCause::LastWindowGone, &|| {
        held.store(true, Ordering::SeqCst)
    });
    assert!(
        !held.load(Ordering::SeqCst),
        "once the stop has ended nothing holds the exit"
    );
}

#[test]
fn a_quit_holds_the_exit_until_its_own_end_and_the_window_may_hide_meanwhile() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    let held = std::sync::atomic::AtomicBool::new(false);

    shell.quit_app().expect("the stop is started");
    assert!(door.lifecycle.is_quitting());
    // the shell has no core: the stop ends at once with a word, and asks for the exit itself
    assert!(waits_for(&seen, |asked| matches!(asked, Asked::Exit)));
    shell.exit_requested(ExitCause::Asked, &|| {
        held.store(true, std::sync::atomic::Ordering::SeqCst)
    });
    assert!(
        !held.load(std::sync::atomic::Ordering::SeqCst),
        "the exit that the stop's own end asks for passes"
    );

    let (door, _seen) = DoorLog::new("main");
    let other = shell_over(&door, None);
    door.lifecycle.begin(); // a stop under way that has not ended
    other.exit_requested(ExitCause::Asked, &|| {
        held.store(true, std::sync::atomic::Ordering::SeqCst)
    });
    assert!(
        held.load(std::sync::atomic::Ordering::SeqCst),
        "any other exit request waits for the stop"
    );
}

#[test]
fn a_second_quit_starts_no_second_stop() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    door.lifecycle.begin(); // a stop is under way

    shell.quit_app().expect("a second Quit is nothing new");

    assert!(
        not_waits_for(&seen, |asked| matches!(
            asked,
            Asked::Exit | Asked::QuitProgress { .. } | Asked::Notified { .. }
        )),
        "no second runner counted or stopped anything"
    );
}

/// The click worker of a run, held by one job that ends when the test says so: a click the shell
/// hands to this worker cannot be carried out while the job runs. `ran` says when the job started
/// and, after the release, when it ended — so a test can see that the worker is still busy.
fn worker_held_by_a_job(ran: &Sender<bool>, release: &Arc<AtomicBool>) -> Worker {
    let worker = Worker::start("desktop-test-clicks").expect("the test's worker thread");
    let held = Arc::clone(release);
    let started = ran.clone();
    let ended = ran.clone();
    assert!(
        worker.submit(move || {
            let _ = started.send(true);
            let since = Instant::now();
            while !held.load(Ordering::SeqCst) && since.elapsed() < 2 * PATIENCE {
                thread::sleep(TICK);
            }
            let _ = ended.send(false);
        }),
        "the job is handed to the worker"
    );
    worker
}

/// The gate of [`worker_held_by_a_job`], let go when the test is over: a worker dropped with its
/// job still running waits for the job's own bound, and a test that fails on an assertion should
/// not pay that price.
struct Release(Arc<AtomicBool>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A shell armed with a worker the test holds, the channel that says when its job started (the
/// first fact, read here) and when it ends (the second, read by the test), and the guard that lets
/// the job go at the end of the test.
fn shell_over_a_held_worker(
    door: &Arc<DoorLog>,
    release: &Arc<AtomicBool>,
) -> (Arc<Shell>, Receiver<bool>, Release) {
    let shell = shell_over(door, None);
    let (ran, facts) = channel::<bool>();
    shell.arm_clicks(worker_held_by_a_job(&ran, release));
    assert!(
        facts
            .recv_timeout(PATIENCE)
            .expect("the held job is running"),
        "the worker's job said it started"
    );
    (shell, facts, Release(Arc::clone(release)))
}

#[test]
fn a_click_on_the_tray_icon_opens_the_window_on_the_thread_that_heard_it() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    let (tray, drawn) = TrayLog::new();
    shell.set_tray(tray);

    shell.on_click(""); // the icon itself: no worker is armed, and none is needed

    let mut shown_on = None;
    assert!(
        waits_for(&seen, |asked| {
            if let Asked::Show { on } = asked {
                shown_on = Some(*on);
            }
            matches!(asked, Asked::Show { .. })
        }),
        "the icon click opened the window"
    );
    assert_eq!(
        shown_on,
        Some(thread::current().id()),
        "the thread that heard the click carries it out: a job in the worker must never stand \
         between a person and their window"
    );
    assert!(
        shell.watchdog_running(),
        "and that first show starts the watchdog"
    );
    assert!(
        drawn.try_recv().is_err(),
        "the handler draws no tray: with no core there is no state to draw, and a tray drawn here \
         is a menu rebuilt inside its own click"
    );
}

#[test]
fn a_held_click_worker_does_not_delay_the_window() {
    let (door, seen) = DoorLog::new("main");
    let release = Arc::new(AtomicBool::new(false));
    let (shell, gated, _release) = shell_over_a_held_worker(&door, &release);

    shell.on_click("tray:take-back-gpu"); // a lease taken back: the worker, behind the held job
    shell.on_click(""); // the icon: opens the window

    let mut facts = Vec::new();
    assert!(
        waits_for(&seen, |asked| {
            facts.push(asked.clone());
            matches!(asked, Asked::Show { .. })
        }),
        "the icon click opens the window while the worker is held"
    );
    assert!(
        facts
            .iter()
            .all(|asked| !matches!(asked, Asked::Notified { .. })),
        "the revoke click that came first is still queued: the worker has not reached it, and the \
         handler did not carry it out: {facts:?}"
    );
    assert!(
        gated.try_recv().is_err(),
        "the worker is still held: the window was not opened by a click queued behind the job"
    );
    release.store(true, Ordering::SeqCst);
}

#[test]
fn a_held_click_worker_does_not_delay_a_quit() {
    let (door, seen) = DoorLog::new("main");
    let release = Arc::new(AtomicBool::new(false));
    let (shell, facts, _release) = shell_over_a_held_worker(&door, &release);

    shell.on_click("tray:take-back-gpu"); // queued behind the held job
    shell.on_click("tray:quit"); // a Quit starts its own stop: it waits for nothing

    // With no core there is no daemon owner to stop, and the handler answers with those words at
    // once: that is the fact that says the click did not queue behind the worker.
    let asked = seen
        .recv_timeout(PATIENCE)
        .expect("the Quit click answered at once");
    assert!(
        matches!(&asked, Asked::Notified { body, .. } if body.contains("no daemon owner")),
        "the Quit ran in the handler: {asked:?}"
    );
    assert!(
        facts.try_recv().is_err(),
        "the worker still holds its job: the revoke queued before the Quit has not been carried out"
    );

    release.store(true, Ordering::SeqCst);
    // The queued click is carried out once the worker is free: its own words arrive, and they are
    // the second notify of this run. A click answered in the handler would leave the channel empty.
    let late = seen
        .recv_timeout(PATIENCE)
        .expect("the revoke click is carried out when the worker is free");
    assert!(
        matches!(&late, Asked::Notified { body, .. } if body.contains("no daemon owner")),
        "the worker carried the revoke out, late: {late:?}"
    );
}

#[test]
fn a_click_that_fails_is_told_to_the_owner_and_the_worker_goes_on() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    shell.start_background();

    shell.on_click("tray:start-daemon"); // with no core there is no daemon owner to ask
    shell.on_click("tray:start-daemon");

    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "the words of the failure reach the owner"
    );
    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "and the worker goes on with the click after it"
    );
}

#[test]
fn a_command_before_the_core_exists_answers_with_the_words_for_it() {
    let (door, _seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);

    let error = shell.gateway().expect_err("no core, no gateway");

    assert!(
        error.to_string().contains("no daemon owner"),
        "the window is told why: {error}"
    );
}

#[test]
fn a_window_of_a_run_that_has_no_core_yet_draws_at_the_size_of_today() {
    let (door, _seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);

    assert_eq!(
        shell.size_zoom(),
        1.0,
        "no preferences read yet: 100 %, the size every window had"
    );
}

#[test]
fn a_size_write_of_a_run_that_is_stopping_refuses_and_asks_the_window_for_nothing() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);

    let refused = shell
        .prefs_set(UiPrefs {
            ui_size: UiSize::Large,
            ..UiPrefs::default()
        })
        .expect_err("no core: nothing to write, and no window to zoom");

    assert!(
        refused.to_string().contains("no daemon owner"),
        "the window is told why: {refused}"
    );
    assert!(
        not_waits_for(
            &seen,
            |asked| matches!(asked, Asked::Zoom { factor } if (factor - 1.25).abs() < f64::EPSILON)
        ),
        "a size that was not written moves no window"
    );
}

#[cfg(unix)]
#[test]
fn a_look_before_the_core_exists_holds_its_version_probe() {
    use std::os::unix::fs::PermissionsExt;

    let (door, _seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);
    let folder = tempfile::tempdir().expect("a folder to look in");
    let program = folder.path().join("llama-server");
    std::fs::write(&program, "#!/bin/sh\necho 'version: 6871 (synthetic)'\n")
        .expect("a program to look for");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
        .expect("the program is runnable");

    let found = shell
        .locate_runtime("llama-cpp".to_string(), folder.path().display().to_string())
        .expect("the folder is there");

    assert!(
        matches!(found.version_held, Some(VersionHeldReason::Waiting)),
        "no core yet: the answer waits for the background service"
    );
    assert!(
        found
            .candidates
            .iter()
            .all(|candidate| candidate.version.is_none()),
        "the program was not run next to a model that might serve"
    );
}

#[test]
fn a_start_at_login_with_no_icon_yet_shows_its_window_so_the_app_can_be_reached() {
    // Windows did not take the icon (os error 1460): a run with no window would be invisible.
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door, None);

    shell.present(&Flags {
        autostart: true,
        ..Flags::default()
    });

    assert!(
        !not_waits_for(&seen, |asked| matches!(asked, Asked::Show { .. })),
        "the window is shown"
    );
}
