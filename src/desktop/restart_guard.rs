//! What stands in the way of "Restart now", read before the daemon is stopped.
//!
//! A restart stops the daemon whatever it is doing. A Quit may do that (AD-4: a Quit works while a
//! switch is in flight); "Restart now" is a convenience beside a key note, so it may not. It would
//! revoke a GPU lease (leases live in the daemon's memory) and, with `load_last_model` on, load a
//! model onto the card the borrower is using; it would cut off a switch, a context probe or a job
//! of the window (a download, an install) that is still talking to the daemon, and the job that
//! waits on it would fail without a word of why.
//!
//! The facts are read from the newest dashboard the poller published and from the product service's
//! open jobs, which is what the window shows. A shell that has no dashboard yet knows of nothing to
//! protect. A refusal leaves the daemon running, and its words are what the row shows: the person
//! can wait and ask again.

use super::dashboard::DashboardView;
use crate::product::{JobSnapshot, JobStatus};
use crate::protocol::status::{StatusDto, TransitionState};

/// What a restart would cut off.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RestartBusy {
    /// An app holds the card on loan.
    #[error(
        "the graphics card is on loan to {holder} (a GPU lease), and a restart would take it \
         away. Restart once it has given the card back."
    )]
    LeaseHeld {
        /// The name the borrower gave.
        holder: String,
    },
    /// A model waits for the card to come back from a loan.
    #[error(
        "the model {model} is waiting for the card to come back from a GPU lease, and a restart \
         would forget it. Restart once it has been loaded again."
    )]
    LeaseResume {
        /// The model that will be loaded again.
        model: String,
    },
    /// A model is being started, switched or stopped.
    #[error(
        "a model is being loaded or stopped, and a restart would cut it off. Restart once it is \
         done."
    )]
    Switch,
    /// A context probe holds the daemon's lifecycle.
    #[error(
        "a context probe is running, and a restart would end it. Restart once it is done, or \
         cancel it."
    )]
    Probe,
    /// A job of the window is still open.
    #[error(
        "the job \"{label}\" is still running, and a restart would cut off the daemon it may be \
         talking to. Restart once it is done."
    )]
    Job {
        /// The job's label, as the window lists it.
        label: String,
    },
}

/// The first thing that stands in the way of a restart, in the order a person would want to hear
/// it: the daemon's own work first, then the window's jobs. `None` when nothing is known to.
pub(crate) fn busy(view: Option<&DashboardView>, jobs: &[JobSnapshot]) -> Option<RestartBusy> {
    view.and_then(daemon_busy).or_else(|| job_busy(jobs))
}

/// The daemon's own work, as its newest dashboard shows it.
fn daemon_busy(view: &DashboardView) -> Option<RestartBusy> {
    if let Some(status) = view.status()
        && let Some(busy) = status_busy(&status)
    {
        return Some(busy);
    }
    let probe_runs = view
        .component("context_probe")
        .is_some_and(|probe| probe.get("active").is_some_and(|active| !active.is_null()));
    probe_runs.then_some(RestartBusy::Probe)
}

/// A lease, a reload waiting for the card, or a transition in flight.
fn status_busy(status: &StatusDto) -> Option<RestartBusy> {
    if let Some(holder) = status.lease.holders.first() {
        let name = holder.holder.trim();
        return Some(RestartBusy::LeaseHeld {
            holder: if name.is_empty() {
                "another app".to_owned()
            } else {
                name.to_owned()
            },
        });
    }
    if let Some(resume) = &status.lease.resume {
        return Some(RestartBusy::LeaseResume {
            model: resume.model.clone(),
        });
    }
    let moving = status.transition.as_ref().is_some_and(|transition| {
        transition.state == TransitionState::Running || transition.phase.is_moving()
    });
    moving.then_some(RestartBusy::Switch)
}

/// A job of the window that has not ended.
fn job_busy(jobs: &[JobSnapshot]) -> Option<RestartBusy> {
    jobs.iter()
        .find(|job| matches!(job.status, JobStatus::Queued | JobStatus::Running))
        .map(|job| RestartBusy::Job {
            label: job.label.clone(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::JobStage;
    use serde_json::json;

    fn view(status: &serde_json::Value, probe: &serde_json::Value) -> DashboardView {
        DashboardView::from_json(&json!({"status": status, "context_probe": probe}))
            .expect("a dashboard document")
    }

    fn job(label: &str, status: JobStatus) -> JobSnapshot {
        JobSnapshot {
            id: format!("job-{label}"),
            label: label.to_owned(),
            stage: JobStage::Preflight,
            status,
            progress: None,
            downloaded_bytes: 0,
            total_bytes: None,
            message: String::new(),
            log_path: std::path::PathBuf::new(),
            error: None,
            result: None,
            setup: None,
        }
    }

    #[test]
    fn a_quiet_daemon_and_no_open_job_stand_in_nobody_s_way() {
        let quiet = view(
            &json!({"state": "running", "model": "m", "transition": {"state": "idle", "phase": "ready"}}),
            &json!({"active": null}),
        );
        let ended = [
            job("done", JobStatus::Succeeded),
            job("broken", JobStatus::Failed),
            job("dropped", JobStatus::Cancelled),
        ];

        assert_eq!(busy(Some(&quiet), &ended), None);
        assert_eq!(busy(None, &[]), None, "no dashboard yet: nothing is known");
    }

    #[test]
    fn each_thing_a_restart_would_cut_off_is_named() {
        let lease = view(
            &json!({"lease": {"holders": [{"id": "1", "holder": "game", "pid": 7}]}}),
            &json!({"active": null}),
        );
        let nameless = view(
            &json!({"lease": {"holders": [{"id": "1", "holder": " "}]}}),
            &json!({"active": null}),
        );
        let resume = view(
            &json!({"lease": {"holders": [], "resume": {"model": "dense"}}}),
            &json!({"active": null}),
        );
        let switching = view(
            &json!({"transition": {"state": "running", "phase": "idle"}}),
            &json!({"active": null}),
        );
        let loading = view(
            &json!({"transition": {"state": "idle", "phase": "loading"}}),
            &json!({"active": null}),
        );
        let probing = view(&json!({"state": "running"}), &json!({"active": {"id": 4}}));

        let says = |view| busy(Some(&view), &[]);
        assert_eq!(
            says(lease),
            Some(RestartBusy::LeaseHeld {
                holder: "game".to_owned()
            })
        );
        assert_eq!(
            says(nameless),
            Some(RestartBusy::LeaseHeld {
                holder: "another app".to_owned()
            })
        );
        assert_eq!(
            says(resume),
            Some(RestartBusy::LeaseResume {
                model: "dense".to_owned()
            })
        );
        assert_eq!(says(switching), Some(RestartBusy::Switch));
        assert_eq!(says(loading), Some(RestartBusy::Switch));
        assert_eq!(says(probing), Some(RestartBusy::Probe));
        for status in [JobStatus::Queued, JobStatus::Running] {
            assert_eq!(
                busy(None, &[job("download", status)]),
                Some(RestartBusy::Job {
                    label: "download".to_owned()
                })
            );
        }
    }

    #[test]
    fn the_words_say_what_to_wait_for() {
        for (busy, needle) in [
            (
                RestartBusy::LeaseHeld {
                    holder: "game".to_owned(),
                },
                "on loan to game",
            ),
            (RestartBusy::Switch, "being loaded or stopped"),
            (RestartBusy::Probe, "context probe"),
            (
                RestartBusy::Job {
                    label: "download".to_owned(),
                },
                "\"download\"",
            ),
        ] {
            let words = busy.to_string();
            assert!(words.contains(needle), "{words}");
            assert!(words.contains("Restart once"), "{words}");
        }
    }
}
