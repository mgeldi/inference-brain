//! Desktop notifications (org.freedesktop.Notifications) with action buttons.
use crate::app::menu::AppAction;
use crate::app::tray::Event;
use crate::sync::LockExt;
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use zbus::blocking::{Connection, Proxy};

/// Why the notification service cannot be reached.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NotifyError {
    #[error("session bus: {0}")]
    SessionBus(#[source] zbus::Error),
}

const DEST: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

type Pending = Arc<Mutex<HashMap<u32, Vec<(String, AppAction)>>>>;

pub(crate) struct Notifier {
    conn: Connection,
    pending: Pending,
}

/// Turns each `ActionInvoked` signal into the event its button was shown for, until the
/// receiver is gone or the bus stops answering.
fn forward_clicks(conn: &Connection, pending: &Pending, events: &Sender<Event>) {
    let Ok(proxy) = Proxy::new(conn, DEST, PATH, DEST) else {
        return;
    };
    let Ok(signals) = proxy.receive_signal("ActionInvoked") else {
        return;
    };
    for message in signals {
        let Ok((id, key)) = message.body().deserialize::<(u32, String)>() else {
            continue;
        };
        if let Some(action) = take_action(pending, id, &key)
            && events.send(Event::Action(action)).is_err()
        {
            return;
        }
    }
}

/// The action behind button `key` of notification `id`; the notification is forgotten.
fn take_action(pending: &Pending, id: u32, key: &str) -> Option<AppAction> {
    let actions = pending.lock_recover().remove(&id)?;
    actions
        .into_iter()
        .find(|(candidate, _)| candidate == key)
        .map(|(_, action)| action)
}

impl Notifier {
    /// Connect to the session bus and forward clicked notification buttons as events.
    pub(crate) fn connect(events: Sender<Event>) -> Result<Self, NotifyError> {
        let conn = Connection::session().map_err(NotifyError::SessionBus)?;
        let pending: Pending = Arc::default();
        let listener_conn = conn.clone();
        let listener_pending = Arc::clone(&pending);
        std::thread::spawn(move || forward_clicks(&listener_conn, &listener_pending, &events));
        Ok(Self { conn, pending })
    }

    /// Show a notification; `actions` are (key, button label, what a click does).
    pub(crate) fn show(&self, summary: &str, body: &str, actions: Vec<(&str, &str, AppAction)>) {
        let flat: Vec<&str> = actions
            .iter()
            .flat_map(|(key, label, _)| [*key, *label])
            .collect();
        let hints: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        let reply = self.conn.call_method(
            Some(DEST),
            PATH,
            Some(DEST),
            "Notify",
            &(
                "Inference Brain",
                0u32,
                "inference-brain",
                summary,
                body,
                flat,
                hints,
                -1i32,
            ),
        );
        let Ok(reply) = reply else {
            return;
        };
        if let Ok(id) = reply.body().deserialize::<u32>()
            && !actions.is_empty()
        {
            self.pending.lock_recover().insert(
                id,
                actions
                    .into_iter()
                    .map(|(key, _, action)| (key.to_string(), action))
                    .collect(),
            );
        }
    }
}

#[cfg(all(test, unix))]
mod limits_tests;
