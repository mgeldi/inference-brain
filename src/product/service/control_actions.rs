//! The supervisor actions: starting, attaching to and stopping the supervisor, asking it to
//! load, unload or restart a model, the proxied control request, and the local sample request.
use super::actions::ActionResult;
use super::sample::{self, SampleTarget};
use super::{
    OwnedSupervisor, ProductService, SupervisorLink, idle_supervisor_command, status_active_model,
};
use crate::daemon_launch::spawn_idle;
use crate::daemon_launch::start_log::StartCapture;
use crate::platform::process::OwnedProcess;
use crate::product::jobs::JobHandle;
use crate::product::types::{ControlAction, JobStage, ProbeCommand, ProbeDepth};
use crate::product::{Cancelled, CatalogError, ProductError};
use crate::protocol::requests::{
    ModeRequest, ModelLoadingRequest, ProbeProfile, ProbeRequest, SwitchRequest,
};
use crate::protocol::to_value;
use crate::sync::LockExt;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long a new supervisor has to answer on its control socket.
const SUPERVISOR_START_DEADLINE: Duration = Duration::from_secs(10);

impl ProductService {
    pub(super) fn control_action(&self, action: ControlAction, job: &JobHandle) -> ActionResult {
        match action {
            ControlAction::StartSupervisor => self.start_supervisor(job),
            ControlAction::AttachSupervisor { allow_lifecycle } => {
                self.attach_supervisor(allow_lifecycle)
            }
            ControlAction::StartModel {
                model,
                preset,
                port,
                override_preflight,
            } => self.start_model(&SwitchRequest {
                model,
                preset,
                port,
                override_preflight,
            }),
            ControlAction::Unload => {
                self.lifecycle_request("POST", "/unload", &Value::Null, "Model unloaded")
            }
            ControlAction::SetModelLoading { paused } => self.set_model_loading(paused),
            ControlAction::Restart => {
                self.lifecycle_request("POST", "/restart", &Value::Null, "Model restart requested")
            }
            ControlAction::RestartIfCurrent(request) => self.lifecycle_request(
                "POST",
                "/restart-if-current",
                &to_value(&request),
                "Saved model restart checked",
            ),
            ControlAction::Fallback => {
                self.lifecycle_request("POST", "/fallback", &Value::Null, "Fallback model selected")
            }
            ControlAction::Shutdown => self.shutdown_supervisor(),
            ControlAction::RestartDaemon => Err(ProductError::RestartNeedsShell),
            ControlAction::SetHibernation(edit) => self.set_hibernation(&edit),
            ControlAction::SetTariff(edit) => self.set_tariff(&edit),
            ControlAction::ClearTariff => self.clear_tariff(),
            ControlAction::Mode {
                mode,
                preserve_thinking,
            } => self.lifecycle_request(
                "POST",
                "/mode",
                &to_value(&ModeRequest::Preset {
                    mode,
                    preserve_thinking: Some(preserve_thinking),
                }),
                "Runtime mode updated",
            ),
            ControlAction::ManualMode { params } => self.lifecycle_request(
                "POST",
                "/mode",
                &params,
                "Manual runtime parameters updated",
            ),
            ControlAction::Request { method, path, body } => {
                self.proxied_request(&method, &path, &body)
            }
            ControlAction::ContextProbe(command) => self.context_probe(command),
        }
    }

    /// The pause of model loading; setting it unloads the model as well.
    fn set_model_loading(&self, paused: bool) -> ActionResult {
        self.lifecycle_request(
            "POST",
            "/model-loading",
            &to_value(&ModelLoadingRequest::pause_and_unload(paused)),
            "Model loading pause set",
        )
    }

    /// One of the three context-probe routes, with the body the daemon's own request type writes
    /// (`model`, `preset` and, for a start, `profile`; a cancel has none). It takes the operations
    /// lock and the lifecycle permission like every other lifecycle request, so a probe start
    /// cannot interleave with a model start of this service.
    fn context_probe(&self, command: ProbeCommand) -> ActionResult {
        let (path, body, message) = match command {
            ProbeCommand::Estimate { model, preset } => (
                "/context-probe/estimate",
                to_value(&ProbeRequest {
                    model,
                    preset,
                    profile: None,
                }),
                "Context estimate requested",
            ),
            ProbeCommand::Start {
                model,
                preset,
                depth,
            } => (
                "/context-probe/start",
                to_value(&ProbeRequest {
                    model,
                    preset,
                    profile: Some(match depth {
                        ProbeDepth::Quick => ProbeProfile::Quick,
                        ProbeDepth::Deep => ProbeProfile::Deep,
                    }),
                }),
                "Context probe requested",
            ),
            ProbeCommand::Cancel => (
                "/context-probe/cancel",
                Value::Null,
                "Context probe cancel requested",
            ),
        };
        self.lifecycle_request("POST", path, &body, message)
    }

    fn attach_supervisor(&self, allow_lifecycle: bool) -> ActionResult {
        if self
            .control_request("GET", "/status", &Value::Null, Duration::from_secs(3))
            .is_err()
        {
            return Err(ProductError::NoSupervisor);
        }
        self.update_ownership(SupervisorLink::Attached {
            lifecycle_allowed: allow_lifecycle,
        });
        self.refresh_snapshot()?;
        let message = if allow_lifecycle {
            "Connected; lifecycle controls were explicitly enabled"
        } else {
            "Connected read-only; enable lifecycle controls explicitly when ready"
        };
        Ok((
            json!({"attached": true, "lifecycle_allowed": allow_lifecycle}),
            message.into(),
        ))
    }

    /// `POST /switch`, with the body the daemon's own request type writes: the `override` key
    /// only when the window asked to start anyway (the memory preflight is the one check it
    /// lifts, on the daemon's side), and no `port` key when there is none.
    fn start_model(&self, request: &SwitchRequest) -> ActionResult {
        let _guard = self.lock_operations();
        self.require_lifecycle_permission()?;
        // A file the engine cannot load is refused before the daemon stops the model that runs.
        if let Ok(text) = self.catalog_text() {
            super::start_check::refuse_unstartable(&text, &request.model)?;
        }
        let body = to_value(request);
        let result = self.control_request("POST", "/switch", &body, Duration::from_secs(120))?;
        Ok((
            result,
            "Model start requested; readiness will be polled separately".into(),
        ))
    }

    fn shutdown_supervisor(&self) -> ActionResult {
        self.require_lifecycle_permission()?;
        let response =
            self.control_request("POST", "/shutdown", &Value::Null, Duration::from_secs(15))?;
        let stopped = if self.owns_supervisor() {
            self.shutdown_owned().err()
        } else {
            None
        };
        // A supervisor that could not be stopped stays ours, so a later attempt can retry.
        if stopped.is_none() {
            self.update_ownership(SupervisorLink::Attached {
                lifecycle_allowed: false,
            });
        }
        let message = match stopped {
            Some(error) => format!(
                "Supervisor shutdown requested. Warning: stopping the owned supervisor failed: {error}"
            ),
            None => "Supervisor shutdown requested".into(),
        };
        Ok((response, message))
    }

    /// A request the caller wrote out in full: a `GET`, or a `POST` that needs lifecycle
    /// permission, to an absolute path.
    fn proxied_request(&self, method: &str, path: &str, body: &Value) -> ActionResult {
        if method.eq_ignore_ascii_case("POST") {
            self.require_lifecycle_permission()?;
        }
        if !matches!(method, "GET" | "POST")
            || !path.starts_with('/')
            || path.contains(['\r', '\n', ' '])
        {
            return Err(ProductError::RouteNotAllowed);
        }
        let value = self.control_request(method, path, body, Duration::from_secs(120))?;
        Ok((value, format!("{method} {path} completed")))
    }

    pub(super) fn lifecycle_request(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        message: &str,
    ) -> ActionResult {
        let _guard = self.lock_operations();
        self.require_lifecycle_permission()?;
        let result = self.control_request(method, path, body, Duration::from_secs(120))?;
        Ok((result, message.into()))
    }

    pub(super) fn start_supervisor(&self, job: &JobHandle) -> ActionResult {
        let _guard = self.lock_operations();
        self.wait_for_stop_in_progress()?;
        if self
            .control_request("GET", "/status", &Value::Null, Duration::from_secs(2))
            .is_ok()
        {
            self.update_ownership(SupervisorLink::Attached {
                lifecycle_allowed: false,
            });
            self.refresh_snapshot()?;
            return Ok((
                json!({"attached": true}),
                "An existing supervisor was found; attached read-only".into(),
            ));
        }
        if !self.inner.control_binary.is_file() {
            return Err(ProductError::ControlBinaryMissing {
                path: self.inner.control_binary.clone(),
            });
        }
        let (mut child, capture) = self.spawn_idle_supervisor(job)?;
        let deadline = Instant::now() + SUPERVISOR_START_DEADLINE;
        loop {
            if job.is_cancelled() {
                child.kill_and_reap();
                return Err(Cancelled.into());
            }
            if let Some(status) = child.try_wait()? {
                return Err(ProductError::SupervisorExited {
                    status,
                    reason: capture.and_then(StartCapture::reason),
                });
            }
            if self
                .control_request("GET", "/status", &Value::Null, Duration::from_secs(1))
                .is_ok()
            {
                *self.inner.supervisor.lock_recover() = OwnedSupervisor::Running(child);
                self.update_ownership(SupervisorLink::Owned);
                self.refresh_snapshot()?;
                return Ok((
                    json!({"owned": true}),
                    "Idle supervisor is ready; no model was started".into(),
                ));
            }
            if Instant::now() >= deadline {
                child.kill_and_reap();
                return Err(ProductError::SupervisorSilent);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Spawns the idle supervisor on the catalog the service edits, owned, and starts keeping its
    /// standard error in the log folder: it is piped, and read until it ends, because it holds why
    /// a supervisor that dies in its first moments did. A supervisor whose copy cannot be started
    /// is stopped.
    fn spawn_idle_supervisor(
        &self,
        job: &JobHandle,
    ) -> Result<(OwnedProcess, Option<StartCapture>), ProductError> {
        job.running(JobStage::Installing, "Starting the supervisor in idle mode");
        // The daemon this service starts runs on the catalog the service edits, so the two never
        // speak of different files.
        let mut command = idle_supervisor_command(
            &self.inner.paths,
            &self.catalog_path(),
            &self.inner.control_binary,
        )?;
        spawn_idle(&mut command, &self.inner.paths.logs).map_err(ProductError::StartSupervisor)
    }

    pub(super) fn sample(&self, model: &str, prompt: &str, job: &JobHandle) -> ActionResult {
        let target = self.sample_target(model)?;
        let key = self.gateway_key()?;
        job.running(
            JobStage::Validating,
            "Sending the selected local sample request",
        );
        let content = sample::request(&target, prompt, key.as_ref())?;
        Ok((
            json!({"model": model, "response": content}),
            "Local sample inference completed".into(),
        ))
    }

    /// Where the sample request goes: the public port and the catalog key the gateway routes.
    /// Refused unless the model asked for is the one serving.
    fn sample_target(&self, model: &str) -> Result<SampleTarget, ProductError> {
        let snapshot = self.snapshot();
        let status =
            self.control_request("GET", "/status", &Value::Null, Duration::from_secs(3))?;
        if status.pointer("/startup/state").and_then(Value::as_str) != Some("ready") {
            return Err(ProductError::ModelNotReady);
        }
        if status_active_model(Some(&status)).is_some_and(|active| active != model) {
            return Err(ProductError::OtherModelServing);
        }
        let item = snapshot
            .catalog
            .models
            .iter()
            .find(|item| item.key == model)
            .ok_or_else(|| CatalogError::ModelNotRegistered {
                key: model.to_owned(),
            })?;
        let settings_port = snapshot
            .catalog
            .settings
            .get("default_port")
            .and_then(port_of);
        Ok(SampleTarget {
            port: status
                .get("port")
                .and_then(port_of)
                .or(settings_port)
                .unwrap_or(8081),
            model: model.to_owned(),
            backend: item.backend.parse().ok(),
        })
    }
}

/// `value` as a TCP port, when it is a number that fits one.
fn port_of(value: &Value) -> Option<u16> {
    value.as_u64().and_then(|port| u16::try_from(port).ok())
}

#[cfg(test)]
mod tests {
    use super::port_of;
    use serde_json::json;

    #[test]
    fn a_port_is_a_whole_number_a_u16_holds() {
        assert_eq!(port_of(&json!(1)), Some(1));
        assert_eq!(port_of(&json!(8081)), Some(8081));
        assert_eq!(port_of(&json!(65535)), Some(65535));
        for not_a_port in [
            json!(65536),
            json!(70000),
            json!(-1),
            json!(8081.5),
            json!("8081"),
            json!(null),
        ] {
            assert_eq!(port_of(&not_a_port), None, "{not_a_port}");
        }
    }
}

#[cfg(all(test, unix))]
mod probe_tests;
