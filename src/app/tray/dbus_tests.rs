//! The tray menu as a desktop reads it: over D-Bus, from the `com.canonical.dbusmenu` object of the
//! StatusNotifierItem the tray spawns, in the language the tray is set to.
//!
//! These tests need a session bus of their own and are ignored in the plain run:
//! `dbus-run-session --config-file=scripts/dbus-no-activation.conf -- cargo test --locked --lib
//! tray_menu_dbus -- --ignored`, in a runtime directory of its own and without the display
//! variables (`scripts/check-desktop.sh` does that where `dbus-run-session` is installed; see
//! `docs/development.md`, "Private D-Bus"). They refuse to run on any other bus, so a person's own
//! session never meets a test tray.

use super::*;
use crate::testkit::{PATIENCE, wait_for};
use std::collections::HashMap;
use zbus::blocking::{Connection, Proxy, fdo::DBusProxy};
use zbus::zvariant::{OwnedValue, Value};

/// One item of a `GetLayout` reply: its id, its properties and its children.
type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

/// Why `address` is not a bus a test may put a tray on, or `None` when it is one: it must be a
/// socket in `/tmp` (`unix:path=/tmp/dbus-...`, or an abstract one), which is what
/// `dbus-run-session` makes on the gate's configuration (it listens on `unix:tmpdir=/tmp`) and the
/// person's own session bus, a socket in their runtime directory (`/run/user/<uid>/bus`, or
/// `$XDG_RUNTIME_DIR/bus`, with or without a `guid` after it), is not; and it must name neither of
/// those places. A run that gives itself a runtime directory of its own but forgets
/// `dbus-run-session` still carries the person's address, and is refused here.
fn why_not_private(address: &str, runtime_dir: Option<&str>, uid: u32) -> Option<String> {
    if !(address.contains("unix:abstract=") || address.contains("unix:path=/tmp/")) {
        return Some(format!("it is not a socket in /tmp: {address}"));
    }
    let own = [
        Some(format!("/run/user/{uid}/")),
        runtime_dir.map(|dir| format!("{dir}/")),
    ];
    own.into_iter()
        .flatten()
        .find(|place| address.contains(place.as_str()))
        .map(|place| format!("it names the person's own runtime directory {place}: {address}"))
}

/// The session bus of this run, refused unless a private one was handed in: the variable must be
/// set (it is, under `dbus-run-session`) and `why_not_private` must find nothing against it.
fn private_session() -> Connection {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").expect(
        "run under `dbus-run-session`: no session bus is named, and the person's is not used",
    );
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR").ok();
    if let Some(reason) = why_not_private(
        &address,
        runtime_dir.as_deref(),
        crate::platform::fs::effective_uid(),
    ) {
        panic!(
            "this is not a private session bus ({reason}); see docs/development.md, \"Private D-Bus\""
        );
    }
    Connection::session().expect("the private session bus")
}

#[test]
fn the_persons_own_bus_is_refused_in_every_form_it_has() {
    for address in [
        "unix:path=/run/user/1000/bus",
        "unix:path=/run/user/1000/bus,guid=0123abcd",
        "unix:path=/tmp/sandbox/bus",
        "",
        "unix:abstract=/run/user/1000/dbus-0123",
    ] {
        assert!(
            why_not_private(address, Some("/tmp/sandbox"), 1000).is_some(),
            "{address}"
        );
    }
    // a runtime directory of the run's own does not hide the person's address
    assert!(why_not_private("unix:path=/run/user/1000/bus", Some("/tmp/sandbox"), 1000).is_some());
}

#[test]
fn the_socket_in_tmp_of_a_private_bus_is_accepted() {
    for address in [
        "unix:path=/tmp/dbus-AbCdEf1234,guid=0123abcd",
        "unix:abstract=/tmp/dbus-AbCdEf1234,guid=0123abcd",
        "unix:abstract=/tmp/dbus-AbCdEf1234",
    ] {
        assert_eq!(why_not_private(address, Some("/tmp/sandbox"), 1000), None);
    }
}

fn tray(lang: Lang, model: TrayModel) -> InferenceBrainTray {
    let (events, _inbox) = mpsc::channel();
    InferenceBrainTray {
        model,
        autostart: true,
        lang,
        window: WindowEntry::Installed,
        icons: Arc::new(Icons::load().expect("the committed icons")),
        events,
    }
}

/// The labels of a `GetLayout` reply, depth first: the `label` property of every item.
fn labels_of(layout: &Value<'_>, found: &mut Vec<String>) {
    match layout {
        Value::Value(inner) => labels_of(inner, found),
        Value::Structure(item) => {
            let [_id, Value::Dict(properties), Value::Array(children)] = item.fields() else {
                return;
            };
            if let Ok(Some(label)) = properties.get::<&str, String>(&"label") {
                found.push(label);
            }
            for child in children.iter() {
                labels_of(child, found);
            }
        }
        _ => {}
    }
}

/// Asks the item named `service` for its whole menu, as `busctl --user call <service> /MenuBar
/// com.canonical.dbusmenu GetLayout iias 0 10 0` does, and returns the labels.
fn menu_labels(connection: &Connection, service: &str) -> Vec<String> {
    let menu = Proxy::new(
        connection,
        service.to_owned(),
        "/MenuBar",
        "com.canonical.dbusmenu",
    )
    .expect("a proxy for the menu");
    let reply = menu
        .call_method("GetLayout", &(0_i32, -1_i32, Vec::<String>::new()))
        .expect("GetLayout");
    let (_revision, layout): (u32, Layout) = reply.body().deserialize().expect("a layout");
    let (_id, properties, children) = layout;
    let mut found = Vec::new();
    if let Some(Ok(label)) = properties
        .get("label")
        .map(|value| String::try_from(value.try_clone().expect("a value")))
    {
        found.push(label);
    }
    for child in &children {
        labels_of(child, &mut found);
    }
    found
}

/// The bus name of the item the tray registered.
fn item_name(connection: &Connection) -> String {
    let bus = DBusProxy::new(connection).expect("the bus");
    wait_for("the tray's item on the bus", PATIENCE, || {
        bus.list_names().ok()?.into_iter().find_map(|name| {
            let name = name.to_string();
            name.starts_with("org.kde.StatusNotifierItem-")
                .then_some(name)
        })
    })
}

#[test]
#[ignore = "needs a private session bus that starts nothing: scripts/check-desktop.sh runs it, docs/development.md (Private D-Bus) says how by hand"]
fn tray_menu_dbus_the_menu_a_desktop_reads_follows_the_language() {
    let connection = private_session();
    let handle = tray(Lang::De, TrayModel::from_snapshot(None, None, None))
        .assume_sni_available(true)
        .spawn()
        .expect("the tray item");
    let service = item_name(&connection);

    let german = menu_labels(&connection, &service);
    assert!(
        german.contains(&"Beenden".to_owned())
            && german.contains(&"Beim Anmelden starten".to_owned()),
        "{german:?}"
    );
    assert!(
        german.contains(&"Inference-Brain-Daemon läuft nicht".to_owned()),
        "the status line is German too: {german:?}"
    );
    assert!(!german.iter().any(|label| label == "Quit"), "{german:?}");

    handle.update(|tray| tray.lang = Lang::En);
    let english = menu_labels(&connection, &service);
    assert!(
        english.contains(&"Quit".to_owned()) && english.contains(&"Start at login".to_owned()),
        "a language chosen in the window shows without a restart: {english:?}"
    );
    assert!(
        !english.iter().any(|label| label == "Beenden"),
        "{english:?}"
    );

    handle.shutdown().wait();
}
