//! The shell's own words: the tray menu and the system notifications, in English and German.

use inference_brain::desktop::events::Notice;
use inference_brain::desktop::tray::TrayLabel;

use inference_brain::desktop::Language;
use inference_brain::desktop::tray::{LeaseLine, MemoryUse, StatusLabel, StatusLine};

use crate::text::{Lang, lease_text, notice_text, status_text, tray_text};

#[test]
fn tray_text_has_every_label_in_both_languages() {
    for label in TrayLabel::ALL {
        let english = tray_text(label, Lang::En);
        let german = tray_text(label, Lang::De);
        assert!(!english.is_empty(), "{label:?} has no English words");
        assert!(!german.is_empty(), "{label:?} has no German words");
        assert_ne!(english, german, "{label:?} is not translated: {english}");
    }
}

#[test]
fn every_notice_kind_has_words_in_both_languages() {
    let all = [
        Notice::ModelStoppedFromOutside {
            model: "test-model".to_string(),
        },
        Notice::ModelReloaded {
            model: "test-model".to_string(),
        },
        Notice::LoadRefusedByPause { client: None },
        Notice::ResumeGaveUp {
            model: "test-model".to_string(),
        },
        Notice::AppUpdateAvailable {
            version: "0.11.0".to_string(),
        },
        Notice::DaemonGone { reason: None },
        Notice::DaemonStoppedByUser,
        Notice::PrefsRestored {
            path: std::path::PathBuf::from("~/models/desktop-fixture/ui.toml"),
        },
        Notice::TokenRegenerated,
        Notice::PollFailed {
            message: "no answer".to_string(),
        },
        Notice::DownloadNotAdded {
            job: "job-7".to_string(),
            file: "model.gguf".to_string(),
        },
    ];

    for notice in all {
        let (en_title, en_body) = notice_text(&notice, Lang::En);
        let (de_title, de_body) = notice_text(&notice, Lang::De);
        assert!(!en_title.is_empty(), "{notice:?} has no English title");
        assert!(!en_body.is_empty(), "{notice:?} has no English body");
        assert!(!de_title.is_empty(), "{notice:?} has no German title");
        assert!(
            de_title != en_title || de_body != en_body,
            "{notice:?} is not translated"
        );
    }
}

#[test]
fn a_notice_body_names_the_model_it_is_about() {
    let notice = Notice::ModelStoppedFromOutside {
        model: "test-model".to_string(),
    };

    for lang in [Lang::En, Lang::De] {
        let (_, body) = notice_text(&notice, lang);
        assert!(
            body.contains("test-model"),
            "{lang:?} loses the model: {body}"
        );
    }
}

#[test]
fn the_blank_window_words_name_the_escape_hatch() {
    let (title, body) = crate::text::blank_window_words(Lang::En);

    assert!(!title.is_empty());
    assert!(
        body.contains("WEBKIT_DISABLE_DMABUF_RENDERER=1"),
        "the words must name the variable: {body}"
    );
    assert!(
        crate::text::blank_window_words(Lang::De)
            .1
            .contains("WEBKIT_DISABLE_DMABUF_RENDERER=1"),
        "the German words name it too"
    );
}

#[test]
fn the_notice_body_is_in_the_language_of_its_title() {
    let notice = Notice::ModelReloaded {
        model: "test-model".to_string(),
    };

    let (_, english) = notice_text(&notice, Lang::En);
    let (_, german) = notice_text(&notice, Lang::De);

    assert_eq!(english, "test-model is loaded again");
    assert_eq!(german, "test-model ist wieder geladen");
}

#[test]
fn every_status_label_has_german_words_that_are_not_the_english_ones() {
    let labels = [
        StatusLabel::GpuLent,
        StatusLabel::Reloading {
            model: "m".to_string(),
        },
        StatusLabel::NativeEngineStopped,
        StatusLabel::StoppedFromOutside {
            model: "m".to_string(),
        },
        StatusLabel::StartFailed,
        StatusLabel::Sleeping { cold_reload: true },
        StatusLabel::Sleeping { cold_reload: false },
        StatusLabel::SavingBeforeSleep,
        StatusLabel::Waking,
        StatusLabel::Ready,
        StatusLabel::Loading,
        StatusLabel::Idle,
    ];

    for label in labels {
        let line = |lang| {
            status_text(
                &StatusLine::Daemon {
                    model: Some("m".to_string()),
                    label: label.clone(),
                    memory: None,
                },
                lang,
            )
        };
        assert_ne!(
            line(Lang::En),
            line(Lang::De),
            "{label:?} is not translated"
        );
        assert_eq!(
            line(Lang::En),
            StatusLine::Daemon {
                model: Some("m".to_string()),
                label: label.clone(),
                memory: None
            }
            .english(),
            "the shell's English is the tray app's English"
        );
    }
}

#[test]
fn the_status_line_writes_the_card_with_the_decimal_mark_of_the_language() {
    let line = StatusLine::Daemon {
        model: None,
        label: StatusLabel::Idle,
        memory: Some(MemoryUse {
            used_mib: 28814,
            total_mib: 32607,
        }),
    };

    assert_eq!(
        status_text(&line, Lang::En),
        "no model · idle · 28.1 / 31.8 GB"
    );
    assert_eq!(
        status_text(&line, Lang::De),
        "kein Modell · Leerlauf · 28,1 / 31,8 GB"
    );
    assert_eq!(
        status_text(&StatusLine::NoDaemon, Lang::De),
        "Inference-Brain-Daemon läuft nicht"
    );
}

#[test]
fn the_lease_line_is_german_in_a_german_tray() {
    let lease = LeaseLine {
        holder: "render-job".to_string(),
        since: "09:30".to_string(),
    };

    assert_eq!(lease_text(&lease, Lang::En), lease_text_english(&lease));
    assert_eq!(
        lease_text(&lease, Lang::De),
        "GPU verliehen an render-job seit 09:30"
    );
}

fn lease_text_english(lease: &LeaseLine) -> String {
    format!("GPU lent to {} since {}", lease.holder, lease.since)
}

#[test]
fn auto_is_the_language_of_the_locale_and_an_explicit_choice_wins() {
    for (locale, want) in [
        (Some("de_DE.UTF-8"), Lang::De),
        (Some("de"), Lang::De),
        (Some("de_AT@euro"), Lang::De),
        // Windows names its display language this way (`prefs::session_locale`).
        (Some("de-DE"), Lang::De),
        (Some("en-US"), Lang::En),
        (Some("en_US.UTF-8"), Lang::En),
        (Some("C"), Lang::En),
        (Some("deutsch"), Lang::En),
        (Some(""), Lang::En),
        (None, Lang::En),
    ] {
        assert_eq!(Lang::of(Language::Auto, locale), want, "{locale:?}");
    }
    assert_eq!(Lang::of(Language::En, Some("de_DE.UTF-8")), Lang::En);
    assert_eq!(Lang::of(Language::De, Some("en_US.UTF-8")), Lang::De);
}

#[test]
fn the_notice_that_the_daemon_is_gone_adds_the_reason_it_left_in_the_words_of_its_language() {
    let gone = |reason: Option<&str>| Notice::DaemonGone {
        reason: reason.map(str::to_owned),
    };

    assert_eq!(notice_text(&gone(None), Lang::En).1, "the daemon is gone");
    assert_eq!(
        notice_text(&gone(Some("the model server closed its port")), Lang::En).1,
        "the daemon is gone: the model server closed its port"
    );
    assert_eq!(
        notice_text(&gone(Some("the model server closed its port")), Lang::De).1,
        "Der Daemon ist beendet: the model server closed its port"
    );
}
