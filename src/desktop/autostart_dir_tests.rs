//! A test never starts a desktop core on the session's own autostart directory. The core takes
//! the directory of its "Start at login" entry from `Tuning::autostart_dir` and, with none, from
//! the person's `~/.config/autostart`; the harness always names one, and a test build refuses to
//! resolve the person's (`platform::paths::session_autostart_dir`). A test that built its tuning
//! by hand and left the directory out would otherwise leave an entry that starts the test binary
//! at the next login.

use super::daemon_fixture_tests::{Harness, RecordingSink, still_paces};
use crate::desktop::core::DesktopCore;
use crate::desktop::start::Tuning;

#[test]
fn the_harness_names_a_directory_of_its_own_and_it_is_below_the_run() {
    let harness = Harness::new("autostart-dir-named");

    let tuning = harness.tuning(still_paces());

    assert_eq!(
        tuning.autostart_dir.as_deref(),
        Some(harness.autostart_dir().as_path()),
        "every core a test starts writes its entry to the run's own directory"
    );
    assert!(
        harness.autostart_dir().starts_with(harness.dir.path()),
        "and that directory is inside the run's TempDir"
    );
}

#[test]
#[should_panic(expected = "real autostart directory")]
fn a_core_started_without_a_directory_of_its_own_reaches_for_the_sessions_and_is_refused() {
    let harness = Harness::new("autostart-dir-guard");
    let tuning = Tuning {
        autostart_dir: None,
        ..harness.tuning(still_paces())
    };

    let _core = DesktopCore::start_with(harness.options(), &tuning, RecordingSink::shared());
}
