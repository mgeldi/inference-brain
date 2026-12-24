//! What the window may ask the product service for.
//!
//! The webview is a surface the core does not trust: the service's vocabulary (`ProductAction`)
//! was written for a process that owns its own supervisor, so four of its doors are shut here,
//! each for a reason:
//!
//! - `Control{StartSupervisor}` is the second owner AD-4 rules out. When the shell's daemon is gone
//!   it would start one of the product root's own beside the shell's. The way back is
//!   [`DesktopCore::start_daemon`](super::core::DesktopCore::start_daemon).
//! - `Control{AttachSupervisor}` is the core's own call. A window that sent it could turn the
//!   lifecycle permission off.
//! - `Control{Request}` is a raw proxy to any route of the control socket, which is a way round
//!   every typed door in this module. There is no exception: the context probe of the Expert view
//!   has typed actions of its own (`ControlAction::ContextProbe`: estimate, start and cancel),
//!   whose body the product service writes from a model, a preset and a depth, so a field the
//!   daemon's request gains later reaches the window only when someone has added it to the action.
//! - `StoreCredential` and `RemoveCredential` on the gateway token's name would set a token the
//!   webview knows, or delete the one the daemon uses, and so bypass the token door
//!   ([`super::token`]).
//!
//! `SetAutostart` is allowed here and never reaches the service: `DesktopCore::dispatch` carries
//! it out through `set_autostart`, the tray's own call, so there is one toggle (`app.toml`'s) and
//! one writer of the login entry.
//!
//! The match has no wildcard: a `ProductAction` or `ControlAction` the service gains later does not
//! compile until someone has decided here whether the window may send it, and whether it writes the
//! catalog ([`writes_catalog`]).

use super::error::DesktopError;
use crate::inference_gateway::TOKEN_CREDENTIAL;
use crate::product::{ControlAction, ProductAction};

/// Whether the window may ask for `action`. The refusal is typed and says why.
pub(crate) fn allow(action: &ProductAction) -> Result<(), DesktopError> {
    match action {
        ProductAction::Refresh
        | ProductAction::FindInstallPlan { .. }
        | ProductAction::SearchModels { .. }
        | ProductAction::DiscardDownload { .. }
        | ProductAction::DownloadModel { .. }
        | ProductAction::PrepareModel { .. }
        | ProductAction::FetchPrepareNeeds { .. }
        | ProductAction::DownloadAppUpdate
        | ProductAction::SampleInference { .. }
        | ProductAction::Preflight { .. }
        | ProductAction::SaveCatalog { .. }
        | ProductAction::SaveSettings { .. }
        | ProductAction::SavePreset { .. }
        | ProductAction::RegisterModel { .. }
        | ProductAction::RegisterBackendModel { .. }
        | ProductAction::EditModel { .. }
        | ProductAction::ApplyProfileEdits(_)
        | ProductAction::SetModelEngine { .. }
        | ProductAction::MoveModels { .. }
        | ProductAction::SetDefaultModel { .. }
        | ProductAction::SetVision { .. }
        | ProductAction::RemoveModel { .. }
        | ProductAction::ArchiveModel { .. }
        | ProductAction::ArchiveModels { .. }
        | ProductAction::UnarchiveModel { .. }
        | ProductAction::SetRole { .. }
        | ProductAction::ClearRole { .. }
        | ProductAction::AdoptRuntime { .. }
        | ProductAction::InstallRuntime { .. }
        | ProductAction::RollbackRuntime { .. }
        | ProductAction::RemoveRuntime { .. }
        | ProductAction::SetAutostart { .. }
        | ProductAction::ExportCatalog { .. }
        // The diagnostic package is a read of state the shell can already show, published private
        // (0600) and create-only into a folder of the person's choosing, redacted on a best-effort
        // basis, with the logs and the request history left out unless the person asked.
        | ProductAction::ExportDiagnostics { .. } => Ok(()),
        ProductAction::StoreCredential { name, .. } => credential("store_credential", name),
        ProductAction::RemoveCredential { name } => credential("remove_credential", name),
        ProductAction::Control { command } => control(command),
    }
}

/// Whether `action` ends in a write to the catalog file: the catalog, settings and preset saves,
/// the model changes and the runtime changes, which all rewrite it. The core sends these to the
/// catalog **the daemon on the socket names**, and refuses them while that file is missing, while it
/// is not this user's to rewrite, and while a daemon that was not started here names no usable
/// catalog of its own (see [`DesktopCore::dispatch`](super::core::DesktopCore::dispatch)). The match has no wildcard, for
/// the reason above: an action the service gains does not compile until someone has decided here
/// whether it writes the catalog.
///
/// `SetRole` and `ClearRole` are not in it: they write the **user catalog** the daemon layers over
/// the catalog it loads ([`writes_user_catalog`]), and validate against that catalog, never
/// rewriting it.
///
/// `SearchModels` is not in it either: a search reads the hub and writes nothing. A
/// `DownloadModel` writes one verified weights file into the product's models folder, and the
/// catalog row for that file is a `RegisterModel`, which **is** in the list — unless the download
/// itself carries the row (`add`, from a flow that told the person the file would be added): then
/// the download is a catalog write too, and takes the same door, so the job is pinned to the
/// catalog the daemon names now and a daemon that names none refuses it before a byte is asked
/// for. A download without `add` never touches the catalog.
pub(crate) fn writes_catalog(action: &ProductAction) -> bool {
    match action {
        ProductAction::DownloadModel { add: Some(_), .. }
        | ProductAction::SaveCatalog { .. }
        | ProductAction::SaveSettings { .. }
        | ProductAction::SavePreset { .. }
        | ProductAction::RegisterModel { .. }
        | ProductAction::RegisterBackendModel { .. }
        | ProductAction::EditModel { .. }
        | ProductAction::ApplyProfileEdits(_)
        | ProductAction::SetModelEngine { .. }
        | ProductAction::MoveModels { .. }
        | ProductAction::SetDefaultModel { .. }
        | ProductAction::SetVision { .. }
        | ProductAction::RemoveModel { .. }
        | ProductAction::ArchiveModel { .. }
        | ProductAction::ArchiveModels { .. }
        | ProductAction::UnarchiveModel { .. }
        | ProductAction::AdoptRuntime { .. }
        | ProductAction::InstallRuntime { .. }
        | ProductAction::RollbackRuntime { .. }
        | ProductAction::RemoveRuntime { .. } => true,
        ProductAction::Refresh
        | ProductAction::FindInstallPlan { .. }
        | ProductAction::SearchModels { .. }
        | ProductAction::DiscardDownload { .. }
        | ProductAction::DownloadModel { add: None, .. }
        | ProductAction::PrepareModel { .. }
        | ProductAction::FetchPrepareNeeds { .. }
        | ProductAction::DownloadAppUpdate
        | ProductAction::SampleInference { .. }
        | ProductAction::Preflight { .. }
        | ProductAction::SetRole { .. }
        | ProductAction::ClearRole { .. }
        | ProductAction::StoreCredential { .. }
        | ProductAction::RemoveCredential { .. }
        | ProductAction::SetAutostart { .. }
        | ProductAction::ExportCatalog { .. }
        | ProductAction::ExportDiagnostics { .. }
        | ProductAction::Control { .. } => false,
    }
}

/// Whether `action` is the setup's first write, which makes the catalog when this run has none: an
/// engine installed or adopted. A first run has no catalog and no daemon until one of these is made
/// (see [`Need::Setup`](super::catalog_link::Need::Setup)); a model row names an engine of the
/// catalog, so it can only come after one of them, and every other write of the catalog stays
/// refused for a file that is not there — a mistyped `config` is not answered by making a file at
/// it from the settings page, nor a download that would add a row. Both are also in
/// [`writes_catalog`].
pub(crate) fn makes_catalog(action: &ProductAction) -> bool {
    matches!(
        action,
        ProductAction::InstallRuntime { .. } | ProductAction::AdoptRuntime { .. }
    )
}

/// Whether `action` reaches a daemon that has to be running: the start of a model. A first run
/// opens no daemon until the setup has made a catalog, so the start the setup's last step asks for
/// is where the core starts the idle one when none is held (see `DesktopCore::dispatch`).
pub(crate) fn needs_daemon(action: &ProductAction) -> bool {
    matches!(
        action,
        ProductAction::Control {
            command: ControlAction::StartModel { .. }
        }
    )
}

/// Whether `action` writes the user catalog the daemon layers over its catalog: the two role
/// actions. They are written to the file the daemon names as `user_catalog_path`, and refused when
/// it names none, because a role in a file the daemon does not read changes nothing. The match has
/// no wildcard, for the reason in the module header.
pub(crate) fn writes_user_catalog(action: &ProductAction) -> bool {
    match action {
        ProductAction::SetRole { .. } | ProductAction::ClearRole { .. } => true,
        ProductAction::Refresh
        | ProductAction::FindInstallPlan { .. }
        | ProductAction::SearchModels { .. }
        | ProductAction::DiscardDownload { .. }
        | ProductAction::DownloadModel { .. }
        | ProductAction::PrepareModel { .. }
        | ProductAction::FetchPrepareNeeds { .. }
        | ProductAction::DownloadAppUpdate
        | ProductAction::SampleInference { .. }
        | ProductAction::Preflight { .. }
        | ProductAction::SaveCatalog { .. }
        | ProductAction::SaveSettings { .. }
        | ProductAction::SavePreset { .. }
        | ProductAction::RegisterModel { .. }
        | ProductAction::RegisterBackendModel { .. }
        | ProductAction::EditModel { .. }
        | ProductAction::ApplyProfileEdits(_)
        | ProductAction::SetModelEngine { .. }
        | ProductAction::MoveModels { .. }
        | ProductAction::SetDefaultModel { .. }
        | ProductAction::SetVision { .. }
        | ProductAction::RemoveModel { .. }
        | ProductAction::ArchiveModel { .. }
        | ProductAction::ArchiveModels { .. }
        | ProductAction::UnarchiveModel { .. }
        | ProductAction::AdoptRuntime { .. }
        | ProductAction::InstallRuntime { .. }
        | ProductAction::RollbackRuntime { .. }
        | ProductAction::RemoveRuntime { .. }
        | ProductAction::StoreCredential { .. }
        | ProductAction::RemoveCredential { .. }
        | ProductAction::SetAutostart { .. }
        | ProductAction::ExportCatalog { .. }
        | ProductAction::ExportDiagnostics { .. }
        | ProductAction::Control { .. } => false,
    }
}

/// A credential of the OS keyring by name: any but the gateway token's.
fn credential(action: &'static str, name: &str) -> Result<(), DesktopError> {
    if name.trim().eq_ignore_ascii_case(TOKEN_CREDENTIAL) {
        return Err(DesktopError::Refused {
            action,
            reason: "the gateway token has its own door (copy, reveal, generate a new one)",
        });
    }
    Ok(())
}

/// The lifecycle controls of the daemon the shell owns.
fn control(command: &ControlAction) -> Result<(), DesktopError> {
    match command {
        ControlAction::StartSupervisor => Err(DesktopError::Refused {
            action: "start_supervisor",
            reason: "the shell owns the daemon; to start it again, use the Start of the shell",
        }),
        ControlAction::AttachSupervisor { .. } => Err(DesktopError::Refused {
            action: "attach_supervisor",
            reason: "the shell attaches the product service itself",
        }),
        ControlAction::Request { .. } => Err(DesktopError::Refused {
            action: "request",
            reason: "a raw control request is not part of what a window may ask for",
        }),
        ControlAction::StartModel { .. }
        | ControlAction::Unload
        | ControlAction::SetModelLoading { .. }
        | ControlAction::Restart
        | ControlAction::RestartIfCurrent(_)
        | ControlAction::Fallback
        | ControlAction::Shutdown
        // The shell restarts the daemon it owns: `DesktopCore::dispatch` carries it out.
        | ControlAction::RestartDaemon
        // A typed edit of the hibernation policy, written by the daemon's own route; the raw
        // `POST /hibernation` stays shut with every other raw request.
        | ControlAction::SetHibernation(_)
        // The electricity price: the daemon's tariff, written by its own route; the raw
        // `POST /energy/tariff` stays shut with every other raw request.
        | ControlAction::SetTariff(_)
        | ControlAction::ClearTariff
        | ControlAction::Mode { .. }
        | ControlAction::ManualMode { .. }
        | ControlAction::ContextProbe(_) => Ok(()),
    }
}
