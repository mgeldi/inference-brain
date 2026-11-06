//! The call that names this program in a notification.

use zbus::zvariant::Value;

use crate::notify::{APP_ICON, APP_NAME, CALL_TIMEOUT, Call};

/// The application identifier `tauri.conf.json` gives the shell.
const IDENTIFIER: &str = "io.github.mgeldi.inference-brain";

#[test]
fn the_shell_names_itself_and_not_its_executable() {
    assert_eq!(APP_NAME, "Inference Brain");
    assert_eq!(APP_ICON, "inference-brain");
}

#[test]
fn the_desktop_entry_is_the_identifier_of_the_app_and_the_only_hint() {
    let call = Call::new("Inference Brain: a blank window", "text", IDENTIFIER);
    let hints = call.hints();

    assert_eq!(hints.len(), 1, "{hints:?}");
    assert_eq!(
        hints.get("desktop-entry"),
        Some(&Value::from(IDENTIFIER)),
        "the entry that names the sender is the app id the window already has"
    );
}

#[test]
fn the_identifier_in_the_config_is_the_one_the_notification_names() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json is JSON");
    assert_eq!(config["identifier"], IDENTIFIER);
    assert_eq!(config["productName"], APP_NAME);
}

#[test]
fn the_words_travel_whole() {
    let call = Call::new("a title", "a body\nwith two lines", IDENTIFIER);

    assert_eq!(call.summary, "a title");
    assert_eq!(call.body, "a body\nwith two lines");
}

#[test]
fn a_call_waits_for_the_service_as_long_as_libdbus_does_and_no_longer() {
    // Neither the bus daemon nor the library puts a limit on a call; the connection does, or a
    // server that never answers holds the thread of its call for ever.
    assert_eq!(CALL_TIMEOUT.as_secs(), 25);
}

/// A notification service of the test: it keeps what the `Notify` call carried.
mod service {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::time::Duration;

    use zbus::zvariant::OwnedValue;

    /// What one call of `Notify` carried.
    #[derive(Debug)]
    pub(super) struct Seen {
        pub(super) app_name: String,
        pub(super) icon: String,
        pub(super) summary: String,
        pub(super) body: String,
        pub(super) actions: usize,
        pub(super) desktop_entry: Option<String>,
        pub(super) expire: i32,
    }

    /// The service. While `hung` is set it takes the call and does not answer for a while.
    pub(super) struct Service {
        pub(super) seen: Sender<Seen>,
        pub(super) hung: Arc<AtomicBool>,
    }

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Service {
        // why: the signature of the Notify method is the specification's, and the bus hands each
        // argument over by value
        #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)]
        fn notify(
            &self,
            app_name: String,
            _replaces_id: u32,
            icon: String,
            summary: String,
            body: String,
            actions: Vec<String>,
            hints: HashMap<String, OwnedValue>,
            expire: i32,
        ) -> u32 {
            if self.hung.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_secs(4));
            }
            let desktop_entry = hints
                .get("desktop-entry")
                .and_then(|value| String::try_from(value.clone()).ok());
            // best effort: the test that listens may be gone
            let _ = self.seen.send(Seen {
                app_name,
                icon,
                summary,
                body,
                actions: actions.len(),
                desktop_entry,
                expire,
            });
            7
        }
    }
}

/// Why the session bus of this run is not a private one, or `None` when it is: this test takes the
/// name of the notification service, so on the person's own bus it would put its words on their
/// screen. A private bus is a socket in `/tmp` (what `dbus-run-session` makes on the gate's
/// configuration) and not a place in the person's runtime directory (`/run/user/<uid>/bus`, which
/// a run with a runtime directory of its own that forgot `dbus-run-session` would still name).
fn why_not_a_private_bus() -> Option<String> {
    let Ok(address) = std::env::var("DBUS_SESSION_BUS_ADDRESS") else {
        return Some("no session bus is named: run under `dbus-run-session`".to_owned());
    };
    let own_place = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .is_some_and(|dir| address.contains(&format!("{dir}/")));
    let private = (address.contains("unix:abstract=") || address.contains("unix:path=/tmp/"))
        && !address.contains("/run/user/")
        && !own_place;
    (!private).then(|| format!("this is not a private session bus: {address}"))
}

/// Needs a session bus whose notification service this process may take the name of, so it runs
/// under a private one and not in the gate (`scripts/check-desktop.sh` does that when
/// `dbus-run-session` is installed), on a bus that starts nothing and without the display
/// variables, as `docs/development.md` ("Private D-Bus") describes:
/// `dbus-run-session --config-file=scripts/dbus-no-activation.conf -- cargo test -p
/// inference-brain-desktop notify_tests -- --ignored`.
#[test]
#[ignore = "needs a private session bus that starts nothing: scripts/check-desktop.sh runs it, docs/development.md (Private D-Bus) says how by hand"]
fn a_notification_reaches_the_service_with_the_name_the_hint_and_the_words() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    use zbus::blocking::connection::Builder;

    use crate::door_fixture_tests::PATIENCE;
    use crate::notify::{connect, send};

    assert_eq!(
        why_not_a_private_bus(),
        None,
        "see docs/development.md, \"Private D-Bus\""
    );
    let (sender, seen) = channel();
    let hung = Arc::new(AtomicBool::new(false));
    let _server = Builder::session()
        .expect("a session bus: run this under dbus-run-session")
        .name("org.freedesktop.Notifications")
        .expect("the well-known name is valid")
        .serve_at(
            "/org/freedesktop/Notifications",
            service::Service {
                seen: sender,
                hung: Arc::clone(&hung),
            },
        )
        .expect("the object is served")
        .build()
        .expect("the private bus lets the test own the notification service");
    let client = connect(CALL_TIMEOUT).expect("a second connection");

    send(
        &client,
        &Call::new(
            "Inference Brain: a blank window",
            "start it with a variable",
            IDENTIFIER,
        ),
    )
    .expect("the service takes the call");

    let call = seen
        .recv_timeout(PATIENCE)
        .expect("the service saw the call");
    assert_eq!(call.app_name, "Inference Brain");
    assert_eq!(call.icon, "inference-brain");
    assert_eq!(call.summary, "Inference Brain: a blank window");
    assert_eq!(call.body, "start it with a variable");
    assert_eq!(call.actions, 0);
    assert_eq!(call.desktop_entry.as_deref(), Some(IDENTIFIER));
    assert_eq!(call.expire, -1, "the service's own default time");

    // the door the shell uses: its own thread, the kept connection
    crate::notify::show("Second", "through show", IDENTIFIER);
    let second = seen
        .recv_timeout(PATIENCE)
        .expect("the service saw the second call");
    assert_eq!(second.app_name, "Inference Brain");
    assert_eq!(second.summary, "Second");
    assert_eq!(second.desktop_entry.as_deref(), Some(IDENTIFIER));

    // a service that is connected and never answers: the call fails at the timeout of the
    // connection and does not wait for ever
    hung.store(true, Ordering::SeqCst);
    let impatient = connect(Duration::from_millis(300)).expect("a connection with a short timeout");
    let started = Instant::now();
    let outcome = send(&impatient, &Call::new("Third", "no answer", IDENTIFIER));
    assert!(outcome.is_err(), "the call ends in an error: {outcome:?}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the call gave up at its timeout, after {:?}",
        started.elapsed()
    );
}
