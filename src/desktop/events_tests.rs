//! What the events say about themselves: which notices are for the operating system, and the
//! first state of a connection.

use super::events::{ConnectionState, Notice};
use super::poller::Link;
use std::path::PathBuf;

#[test]
fn a_status_is_not_a_notification() {
    let status = [
        Notice::PollFailed {
            message: "the daemon did not answer".into(),
        },
        Notice::PrefsRestored {
            path: PathBuf::from("ui.toml"),
        },
    ];
    for notice in &status {
        assert!(
            !notice.is_alert(),
            "{notice} is for the window, not the desktop"
        );
    }
    let news = [
        Notice::ModelStoppedFromOutside { model: "m".into() },
        Notice::ModelReloaded { model: "m".into() },
        Notice::ResumeGaveUp { model: "m".into() },
        Notice::DaemonGone { reason: None },
        Notice::DaemonStoppedByUser,
        Notice::TokenRegenerated,
        Notice::DownloadNotAdded {
            job: "j".into(),
            file: "m.gguf".into(),
        },
    ];
    for notice in &news {
        assert!(
            notice.is_alert(),
            "{notice} happened while the owner may be elsewhere"
        );
    }
}

#[test]
fn a_notice_reads_back_from_its_wire_form() {
    let notice = Notice::PrefsRestored {
        path: PathBuf::from("~/.config/inference-brain/ui.toml"),
    };
    let wire = serde_json::to_string(&notice).expect("a notice is JSON");
    assert_eq!(
        wire,
        r#"{"kind":"prefs_restored","path":"~/.config/inference-brain/ui.toml"}"#
    );
    let read: Notice = serde_json::from_str(&wire).expect("and reads back");
    assert_eq!(read, notice);
}

#[test]
fn the_notice_that_the_daemon_is_gone_carries_its_reason_only_when_there_is_one() {
    let bare = Notice::DaemonGone { reason: None };
    assert_eq!(
        serde_json::to_string(&bare).unwrap(),
        r#"{"kind":"daemon_gone"}"#,
        "the wire the webview's schema reads is as it was"
    );
    assert_eq!(
        serde_json::from_str::<Notice>(r#"{"kind":"daemon_gone"}"#).unwrap(),
        bare
    );

    let told = Notice::DaemonGone {
        reason: Some("the model server closed its port".into()),
    };
    let wire = serde_json::to_string(&told).unwrap();
    assert_eq!(
        wire,
        r#"{"kind":"daemon_gone","reason":"the model server closed its port"}"#
    );
    assert_eq!(serde_json::from_str::<Notice>(&wire).unwrap(), told);
    assert_eq!(
        told.to_string(),
        "the daemon is gone: the model server closed its port"
    );
}

#[test]
fn the_first_state_is_told_even_when_it_is_the_state_a_core_starts_in() {
    let mut link = Link::default();
    assert_eq!(link.state(), ConnectionState::Gone, "a core starts as gone");
    assert!(
        link.settle(ConnectionState::Gone),
        "a daemon that exits before it ever answered is still news"
    );
    assert!(!link.settle(ConnectionState::Gone), "a repeat is not");
    assert!(link.settle(ConnectionState::Connected));
    assert!(!link.settle(ConnectionState::Connected));
    assert!(link.settle(ConnectionState::Lost));
}
