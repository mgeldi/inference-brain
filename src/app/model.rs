//! What the tray shows, derived from the daemon's snapshots. Pure: no D-Bus, no I/O.
use crate::app::language::Lang;
use crate::app::words;
use crate::hibernation_policy::HibernationPolicy;
use crate::protocol::hibernation::HibernationPolicyDto;
use crate::protocol::models::ModelsDto;
use crate::protocol::status::{
    HibernationState, ProcessState, RecoveryAction, StartupState, StatusDto,
};
use crate::telemetry::EventKind;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IconState {
    Idle,
    Loading,
    Ready,
    Sleeping,
    Lent,
    Error,
    Gone,
}

impl IconState {
    #[cfg_attr(
        not(all(feature = "tray", unix)),
        expect(
            dead_code,
            reason = "only the tray app uses it; goes away when the `tray` feature stops being optional"
        )
    )]
    pub(crate) fn file_stem(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Loading => "loading",
            Self::Ready => "ready",
            Self::Sleeping => "sleeping",
            Self::Lent => "lent",
            Self::Error => "error",
            Self::Gone => "gone",
        }
    }
}

/// The words after the model's name in the status line, as data: the tray app writes them in
/// English ([`StatusLabel::english`]), the desktop shell in the owner's language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusLabel {
    /// The GPU is lent to a lease holder.
    GpuLent,
    /// A model waits to be reloaded once the card settles.
    Reloading { model: String },
    /// The process is up and its native engine is not.
    NativeEngineStopped,
    /// The model exited without a stop request and the daemon let it stay stopped.
    StoppedFromOutside { model: String },
    /// The process is up and its launch failed.
    StartFailed,
    /// A model sleeps; `cold_reload` says the wake loads it from scratch.
    Sleeping { cold_reload: bool },
    /// The caches are being saved before sleep.
    SavingBeforeSleep,
    /// A sleeping model is being woken.
    Waking,
    /// The model answers.
    Ready,
    /// The model is on its way up or down.
    Loading,
    /// Nothing is loaded.
    Idle,
}

impl StatusLabel {
    /// The tray app's English words for it.
    pub fn english(&self) -> String {
        match self {
            Self::GpuLent => "GPU lent".to_string(),
            Self::Reloading { model } => format!("reloading {model} once the GPU settles"),
            Self::NativeEngineStopped => "native engine stopped".to_string(),
            Self::StoppedFromOutside { model } => format!("{model} stopped unexpectedly"),
            Self::StartFailed => "start failed".to_string(),
            Self::Sleeping { cold_reload: true } => "sleeping · cold reload on wake".to_string(),
            Self::Sleeping { cold_reload: false } => "sleeping".to_string(),
            Self::SavingBeforeSleep => "saving before sleep".to_string(),
            Self::Waking => "waking".to_string(),
            Self::Ready => "ready".to_string(),
            Self::Loading => "loading".to_string(),
            Self::Idle => "idle".to_string(),
        }
    }
}

/// Used and total memory of the card, in MiB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryUse {
    pub used_mib: u64,
    pub total_mib: u64,
}

/// The status line: what the daemon runs and how it stands, as data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusLine {
    /// No daemon answers.
    NoDaemon,
    /// A daemon answers: the model it names (none is "no model"), its state, and the card.
    Daemon {
        model: Option<String>,
        label: StatusLabel,
        memory: Option<MemoryUse>,
    },
}

impl StatusLine {
    /// The tray app's English line.
    pub fn english(&self) -> String {
        match self {
            Self::NoDaemon => "Inference Brain daemon not running".to_string(),
            Self::Daemon {
                model,
                label,
                memory,
            } => {
                let shown = model.as_deref().unwrap_or("no model");
                let card = memory
                    .map(|card| format!(" · {} / {} GB", gb(card.used_mib), gb(card.total_mib)))
                    .unwrap_or_default();
                format!("{shown} · {}{card}", label.english())
            }
        }
    }
}

/// The GPU lease line: who holds the card and since when (a local `hh:mm`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseLine {
    pub holder: String,
    pub since: String,
}

impl LeaseLine {
    /// The tray app's English line.
    pub fn english(&self) -> String {
        format!("GPU lent to {} since {}", self.holder, self.since)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrayModel {
    pub icon: IconState,
    pub tooltip: String,
    pub status_line: String,
    pub status: StatusLine,
    pub model_entries: Vec<(String, bool)>,
    /// The name each model is shown by, by key, where the catalog gives it one: the menu shows the
    /// names, and a click still answers with the key.
    pub model_names: BTreeMap<String, String>,
    pub can_start: bool,
    pub can_stop: bool,
    pub can_switch: bool,
    pub model_loading_paused: bool,
    pub lease_line: Option<String>,
    pub lease: Option<LeaseLine>,
    pub daemon_up: bool,
    /// Model a "Start again" after an external kill would load.
    pub failed_model: Option<String>,
    /// The catalog's default model (`GET /models`' `default_model`): what a start loads when no
    /// model runs, sleeps or failed. `None` when the list names none.
    pub default_model: Option<String>,
    /// A reload waits for the card to settle; "Stop" cancels it.
    pub reload_pending: bool,
    pub sleeping: bool,
    pub hibernation_policy: Option<HibernationPolicy>,
    /// The app is stopping the model on its way out; the status line says so.
    pub quitting: bool,
}

fn gb(mib: u64) -> String {
    format!("{:.1}", mib as f64 / 1024.0)
}

fn local_hh_mm(unix_ms: u64) -> String {
    let Some(tm) = crate::platform::local_time(crate::units::to_i64_saturating(unix_ms / 1000))
    else {
        return "--:--".to_string();
    };
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

impl TrayModel {
    pub(crate) fn from_snapshot(
        status: Option<&StatusDto>,
        gpu: Option<&Value>,
        models: Option<&ModelsDto>,
    ) -> Self {
        let Some(status) = status else {
            return Self::daemon_not_running();
        };
        let facts = Facts::of(status);
        let (icon, label) = facts.icon_and_label();
        let hibernation = &status.hibernation;
        let selected_model = status.model.clone().or_else(|| {
            (facts.sleeping || facts.hibernation_busy)
                .then(|| hibernation.remembered_model.clone())
                .flatten()
        });
        let model_names = model_names(models);
        let line = StatusLine::Daemon {
            model: selected_model
                .as_deref()
                .map(|key| model_names.get(key).map_or(key, String::as_str).to_owned()),
            label,
            memory: memory_use(gpu),
        };
        let status_line = line.english();
        let hibernation_policy = hibernation
            .policy
            .as_ref()
            .and_then(HibernationPolicyDto::to_policy)
            .filter(|policy| policy.validate().is_ok());
        let holders = &status.lease.holders;
        let lease = holders.first().map(|holder| LeaseLine {
            holder: holder.holder.clone(),
            since: local_hh_mm(holder.since_ms),
        });
        let (lent, resume) = (facts.lent, facts.resume_model.is_some());
        let can_load = !lent && !status.model_loading_paused;
        Self {
            icon,
            tooltip: format!("Inference Brain · {status_line}"),
            status_line,
            status: line,
            model_entries: model_entries(models, selected_model.as_deref()),
            model_names,
            can_start: can_load && !facts.process_running && !facts.hibernation_busy && !resume,
            can_stop: !lent
                && (facts.process_running || resume || facts.sleeping || facts.hibernation_busy),
            can_switch: can_load,
            model_loading_paused: status.model_loading_paused,
            lease_line: lease.as_ref().map(LeaseLine::english),
            lease,
            daemon_up: true,
            failed_model: facts.failed_model,
            default_model: models
                .map(|models| models.default_model.clone())
                .filter(|key| !key.is_empty()),
            reload_pending: !lent && resume,
            sleeping: facts.sleeping,
            hibernation_policy,
            quitting: false,
        }
    }

    /// The status line in `lang`: the state of the daemon, or that the app is on its way out.
    pub(crate) fn status_words(&self, lang: Lang) -> String {
        if self.quitting {
            return words::quitting(lang).to_owned();
        }
        words::status_text(&self.status, lang)
    }

    /// The model while no daemon answers.
    fn daemon_not_running() -> Self {
        Self {
            icon: IconState::Gone,
            tooltip: "Inference Brain · daemon not running".to_string(),
            status_line: StatusLine::NoDaemon.english(),
            status: StatusLine::NoDaemon,
            model_entries: Vec::new(),
            model_names: BTreeMap::new(),
            can_start: false,
            can_stop: false,
            can_switch: false,
            model_loading_paused: false,
            lease_line: None,
            lease: None,
            daemon_up: false,
            failed_model: None,
            default_model: None,
            reload_pending: false,
            sleeping: false,
            hibernation_policy: None,
            quitting: false,
        }
    }
}

/// What the status says, reduced to the facts the tray draws from.
struct Facts {
    /// The process is up, or its native engine is gone while its HTTP wrapper still belongs
    /// to Inference Brain: Stop and Restart must still control that process.
    process_running: bool,
    /// The process is up and its launch failed.
    start_failed: bool,
    native_unavailable: bool,
    /// The process is up and its launch is ready.
    ready: bool,
    /// A model is on its way up or down ([`StatusDto::is_loading`]).
    loading: bool,
    lent: bool,
    /// The model a reload waits to bring back once the card settles.
    resume_model: Option<String>,
    stayed_stopped: bool,
    /// The model a "Start again" after an external kill would load.
    failed_model: Option<String>,
    sleeping: bool,
    cold_reload: bool,
    hibernation_busy: bool,
    saving: bool,
}

impl Facts {
    fn of(status: &StatusDto) -> Self {
        let running = status.state == ProcessState::Running;
        let native_unavailable = status.startup_state() == Some(StartupState::Unavailable)
            && status.pid.is_some_and(|pid| pid > 0);
        let process_running = running || native_unavailable;
        let hibernation = &status.hibernation;
        let stayed_stopped = !process_running
            && status
                .recovery
                .as_ref()
                .is_some_and(|recovery| recovery.action == RecoveryAction::StayedStopped);
        let failed_model = stayed_stopped
            .then(|| {
                status
                    .recovery
                    .as_ref()
                    .map(|recovery| recovery.failed_model.clone())
            })
            .flatten();
        Self {
            process_running,
            start_failed: running && status.startup_state() == Some(StartupState::Failed),
            native_unavailable,
            ready: running && status.is_ready(),
            loading: status.is_loading(),
            lent: !status.lease.holders.is_empty(),
            resume_model: status
                .lease
                .resume
                .as_ref()
                .map(|resume| resume.model.clone()),
            stayed_stopped,
            failed_model,
            sleeping: hibernation.state == HibernationState::Sleeping,
            cold_reload: hibernation.is_cold_reload(),
            hibernation_busy: matches!(
                hibernation.state,
                HibernationState::Saving | HibernationState::Waking
            ),
            saving: hibernation.state == HibernationState::Saving,
        }
    }

    /// The icon and the words after the model name; the first that applies wins.
    fn icon_and_label(&self) -> (IconState, StatusLabel) {
        if self.lent {
            return (IconState::Lent, StatusLabel::GpuLent);
        }
        if let Some(resume) = &self.resume_model {
            return (
                IconState::Loading,
                StatusLabel::Reloading {
                    model: resume.clone(),
                },
            );
        }
        if self.native_unavailable {
            return (IconState::Error, StatusLabel::NativeEngineStopped);
        }
        if self.stayed_stopped {
            let failed = self.failed_model.as_deref().unwrap_or("model");
            return (
                IconState::Error,
                StatusLabel::StoppedFromOutside {
                    model: failed.to_string(),
                },
            );
        }
        if self.start_failed {
            return (IconState::Error, StatusLabel::StartFailed);
        }
        if self.sleeping {
            let cold_reload = self.cold_reload;
            return (IconState::Sleeping, StatusLabel::Sleeping { cold_reload });
        }
        if self.hibernation_busy {
            let label = if self.saving {
                StatusLabel::SavingBeforeSleep
            } else {
                StatusLabel::Waking
            };
            return (IconState::Loading, label);
        }
        if self.ready {
            return (IconState::Ready, StatusLabel::Ready);
        }
        if self.loading {
            return (IconState::Loading, StatusLabel::Loading);
        }
        (IconState::Idle, StatusLabel::Idle)
    }
}

/// Used and total memory of the card, or nothing when the GPU is not read.
fn memory_use(gpu: Option<&Value>) -> Option<MemoryUse> {
    let gpu = gpu.filter(|gpu| gpu["available"] != false)?;
    Some(MemoryUse {
        used_mib: gpu["memory_used_mib"].as_u64()?,
        total_mib: gpu["memory_total_mib"].as_u64()?,
    })
}

/// The names of the catalog's models, by key: the ones whose display name is set.
fn model_names(models: Option<&ModelsDto>) -> BTreeMap<String, String> {
    models
        .map(|models| {
            models
                .models
                .iter()
                .filter(|entry| !entry.display_name.trim().is_empty())
                .map(|entry| (entry.key.clone(), entry.display_name.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// Only models that can start (file on disk, backend present); the loaded one stays listed
/// even if its file went away, so the radio shows what runs.
fn model_entries(models: Option<&ModelsDto>, selected: Option<&str>) -> Vec<(String, bool)> {
    models
        .map(|models| {
            models
                .models
                .iter()
                .filter_map(|entry| {
                    let loaded = selected == Some(entry.key.as_str());
                    (loaded || entry.available).then(|| (entry.key.clone(), loaded))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    ModelStoppedFromOutside {
        model: String,
    },
    ModelReloaded {
        model: String,
    },
    ResumeGaveUp {
        model: String,
    },
    /// A program asked for a model while loads are paused. `client` is what it calls itself.
    LoadRefusedByPause {
        client: Option<String>,
    },
    /// The daemon is gone. `reason` is why, when the exit of a daemon this app started was seen
    /// and the daemon left its last words; a status that stopped answering says nothing of why.
    DaemonGone {
        reason: Option<String>,
    },
}

/// What changed between two status snapshots that the owner should hear about.
pub(crate) fn detect_notices(prev: &Option<StatusDto>, next: &Option<StatusDto>) -> Vec<Notice> {
    let (Some(prev), Some(next)) = (prev, next) else {
        return if prev.is_some() && next.is_none() {
            vec![Notice::DaemonGone { reason: None }]
        } else {
            Vec::new()
        };
    };
    let mut notices = Vec::new();
    if let Some(refused) = &next.refused_load
        && (prev.refused_load.as_ref()).is_none_or(|told| told.number != refused.number)
    {
        notices.push(Notice::LoadRefusedByPause {
            client: refused.client.clone(),
        });
    }
    let stayed = |status: &StatusDto| {
        status
            .recovery
            .as_ref()
            .is_some_and(|recovery| recovery.action == RecoveryAction::StayedStopped)
    };
    if stayed(next) && !(stayed(prev) && prev.recovery == next.recovery) {
        notices.push(Notice::ModelStoppedFromOutside {
            model: next.recovery.as_ref().map_or_else(
                || "model".to_string(),
                |recovery| recovery.failed_model.clone(),
            ),
        });
    }
    if let Some(resume) = &prev.lease.resume
        && next.lease.resume.is_none()
    {
        let waiting = &resume.model;
        if next.state == ProcessState::Running && next.model.as_deref() == Some(waiting.as_str()) {
            notices.push(Notice::ModelReloaded {
                model: waiting.clone(),
            });
        } else if next.last_event == EventKind::LeaseResumeGaveUp.as_str() {
            notices.push(Notice::ResumeGaveUp {
                model: waiting.clone(),
            });
        }
    }
    notices
}

/// The tray model for documents written as JSON, for the tests: a document may be partial, a
/// key that is missing reads as its default, as it does from a daemon.
#[cfg(test)]
pub(crate) fn from_documents(
    status: Option<&Value>,
    gpu: Option<&Value>,
    models: Option<&Value>,
) -> TrayModel {
    let status = status.map(|document| {
        serde_json::from_value::<StatusDto>(document.clone()).expect("a status document")
    });
    let models = models.map(|document| {
        serde_json::from_value::<ModelsDto>(document.clone()).expect("a models document")
    });
    TrayModel::from_snapshot(status.as_ref(), gpu, models.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status(document: &Value) -> StatusDto {
        serde_json::from_value(document.clone()).expect("a status document")
    }

    fn notices(prev: &Option<Value>, next: &Option<Value>) -> Vec<Notice> {
        detect_notices(&prev.as_ref().map(status), &next.as_ref().map(status))
    }

    #[test]
    fn a_sleeping_model_is_named_and_can_be_woken_or_explicitly_stopped() {
        let status = json!({"state":"stopped","model":null,"lease":{"holders":[],"resume":null},
            "recovery":null,"hibernation":{"state":"sleeping","remembered_model":"qwen",
            "restore_mode":"cold_reload","policy":{"enabled":true,"idle_minutes":37,"max_contexts":7,"max_cache_bytes":9663676416_u64}}});
        let models = json!({"models":[{"key":"qwen","available":true}]});
        let model = from_documents(Some(&status), None, Some(&models));
        assert!(
            model.status_line.contains("qwen · sleeping"),
            "{}",
            model.status_line
        );
        assert!(model.tooltip.contains("cold reload"), "{}", model.tooltip);
        assert_ne!(model.icon, IconState::Ready);
        assert_ne!(model.icon, IconState::Idle);
        assert!(model.can_start && model.can_stop && model.can_switch);
        assert_eq!(model.model_entries, vec![("qwen".into(), true)]);
    }

    #[test]
    fn hibernation_wake_waits_for_restore_and_lease_still_wins() {
        let mut status = json!({"state":"stopped","model":null,"lease":{"holders":[],"resume":null},
            "recovery":null,"hibernation":{"state":"waking","remembered_model":"qwen"}});
        let waking = from_documents(Some(&status), None, None);
        assert_eq!(waking.icon, IconState::Loading);
        assert!(waking.status_line.contains("waking"));
        assert!(waking.can_stop && !waking.can_start);
        status["lease"]["holders"] = json!([{"holder":"render","since_ms":0}]);
        let leased = from_documents(Some(&status), None, None);
        assert_eq!(leased.icon, IconState::Lent);
        assert!(!leased.can_stop && !leased.can_start && !leased.can_switch);
    }

    #[test]
    fn ready_model_maps_to_ready_icon_and_stop_entry() {
        let status = json!({"state":"running","model":"qwen","startup":{"state":"ready"},
            "transition":{"phase":"ready"},"lease":{"holders":[],"resume":null},"recovery":null});
        let gpu = json!({"available":true,"memory_used_mib": 28814, "memory_total_mib": 32607});
        let m = from_documents(Some(&status), Some(&gpu), None);
        assert_eq!(m.icon, IconState::Ready);
        assert!(m.can_stop && !m.can_start && m.can_switch && m.daemon_up);
        assert_eq!(m.tooltip, "Inference Brain · qwen · ready · 28.1 / 31.8 GB");
    }

    #[test]
    fn loading_while_the_model_starts() {
        let status = json!({"state":"running","model":"qwen","startup":{"state":"main_loop"},
            "lease":{"holders":[],"resume":null},"recovery":null});
        assert_eq!(
            from_documents(Some(&status), None, None).icon,
            IconState::Loading
        );
    }

    #[test]
    fn stopped_after_an_external_kill_is_an_error_with_start_enabled() {
        let status = json!({"state":"stopped","model":null,"startup":null,
            "lease":{"holders":[],"resume":null},
            "recovery":{"failed_model":"qwen","cause":"unexpected_exit","action":"stayed_stopped"}});
        let m = from_documents(Some(&status), None, None);
        assert_eq!(m.icon, IconState::Error);
        assert!(m.can_start && !m.can_stop);
        assert!(m.status_line.contains("qwen"), "{}", m.status_line);
    }

    #[test]
    fn idle_daemon_is_grey_with_start_enabled() {
        let status = json!({"state":"stopped","model":null,"lease":{"holders":[],"resume":null},"recovery":null});
        let m = from_documents(Some(&status), None, None);
        assert_eq!(m.icon, IconState::Idle);
        assert!(m.can_start);
        assert_eq!(m.tooltip, "Inference Brain · no model · idle");
    }

    #[test]
    fn a_lease_turns_the_icon_blue_and_locks_start_and_switch() {
        let status = json!({"state":"stopped","model":null,
            "lease":{"holders":[{"id":"l1","holder":"render","pid":7,"since_ms":0}],"resume":null},"recovery":null});
        let m = from_documents(Some(&status), None, None);
        assert_eq!(m.icon, IconState::Lent);
        assert!(!m.can_start && !m.can_stop && !m.can_switch);
        assert!(
            m.lease_line
                .as_deref()
                .unwrap()
                .starts_with("GPU lent to render")
        );
    }

    #[test]
    fn a_pending_reload_shows_as_loading() {
        let status = json!({"state":"stopped","model":null,
            "lease":{"holders":[],"resume":{"model":"qwen","need_mib":29000,"free_mib":20000}},"recovery":null});
        let m = from_documents(Some(&status), None, None);
        assert_eq!(m.icon, IconState::Loading);
        assert!(m.status_line.contains("qwen"), "{}", m.status_line);
    }

    #[test]
    fn no_snapshot_means_daemon_gone() {
        let m = from_documents(None, None, None);
        assert_eq!(m.icon, IconState::Gone);
        assert!(!m.daemon_up && !m.can_start && !m.can_stop && !m.can_switch);
    }

    #[test]
    fn model_entries_come_from_the_catalog_with_the_current_one_checked() {
        let status = json!({"state":"running","model":"b","startup":{"state":"ready"},
            "lease":{"holders":[],"resume":null},"recovery":null});
        let models = json!({"models":[{"key":"a","available":true},{"key":"b","available":true},
            {"key":"c","alias":"fast","available":true}]});
        let m = from_documents(Some(&status), None, Some(&models));
        assert_eq!(
            m.model_entries,
            vec![("a".into(), false), ("b".into(), true), ("c".into(), false)]
        );
    }

    #[test]
    fn model_entries_list_only_models_on_disk_plus_the_loaded_one() {
        let status = json!({"state":"running","model":"gone","startup":{"state":"ready"},
            "lease":{"holders":[],"resume":null},"recovery":null});
        let models = json!({"models":[
            {"key":"on-disk","available":true},
            {"key":"missing","available":false,"availability":"missing"},
            {"key":"no-backend","available":false,"availability":"backend_missing"},
            {"key":"unknown"},
            {"key":"gone","available":false,"availability":"missing"}]});
        let m = from_documents(Some(&status), None, Some(&models));
        assert_eq!(
            m.model_entries,
            vec![("on-disk".into(), false), ("gone".into(), true)],
            "a loaded model stays visible even after its file was removed"
        );
    }

    #[test]
    fn notices_fire_on_transitions_only() {
        let running = Some(
            json!({"state":"running","model":"qwen","recovery":null,"lease":{"holders":[],"resume":null}}),
        );
        let crashed = Some(
            json!({"state":"stopped","model":null,"lease":{"holders":[],"resume":null},
            "recovery":{"failed_model":"qwen","action":"stayed_stopped"}}),
        );
        assert_eq!(
            notices(&running, &crashed),
            vec![Notice::ModelStoppedFromOutside {
                model: "qwen".into()
            }]
        );
        assert!(notices(&crashed, &crashed).is_empty());
        assert_eq!(
            notices(&running, &None),
            vec![Notice::DaemonGone { reason: None }]
        );
        assert!(notices(&None, &None).is_empty());
    }

    #[test]
    fn a_request_during_the_pause_is_announced_once_per_number() {
        let paused = |refused: Value| {
            Some(
                json!({"state":"stopped","model":null,"model_loading_paused":true,
            "refused_load":refused,"lease":{"holders":[],"resume":null}}),
            )
        };
        let quiet = paused(Value::Null);
        let first = paused(json!({"number":1,"client":"agent/1.2"}));
        let second = paused(json!({"number":2}));
        let told = |client: Option<&str>| {
            vec![Notice::LoadRefusedByPause {
                client: client.map(str::to_owned),
            }]
        };

        assert_eq!(notices(&quiet, &first), told(Some("agent/1.2")));
        assert!(notices(&first, &first).is_empty());
        assert_eq!(notices(&first, &second), told(None));
        assert!(notices(&second, &quiet).is_empty());
    }

    #[test]
    fn a_finished_reload_and_a_given_up_one_are_announced() {
        let waiting = Some(
            json!({"state":"stopped","model":null,"recovery":null,"last_event":"gpu_lease_released",
            "lease":{"holders":[],"resume":{"model":"qwen"}}}),
        );
        let back = Some(
            json!({"state":"running","model":"qwen","recovery":null,"last_event":"lease_resumed",
            "lease":{"holders":[],"resume":null}}),
        );
        let gave_up = Some(
            json!({"state":"stopped","model":null,"recovery":null,"last_event":"lease_resume_gave_up",
            "lease":{"holders":[],"resume":null}}),
        );
        assert_eq!(
            notices(&waiting, &back),
            vec![Notice::ModelReloaded {
                model: "qwen".into()
            }]
        );
        assert_eq!(
            notices(&waiting, &gave_up),
            vec![Notice::ResumeGaveUp {
                model: "qwen".into()
            }]
        );
    }
}

#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod policy_tests;
