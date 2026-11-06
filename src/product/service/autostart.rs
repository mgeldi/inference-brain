//! The product service's own "Start at login" writer, for a front end that has no setting of its
//! own. The desktop shell does not use it: `DesktopCore::dispatch` carries the
//! window's `SetAutostart` out through `app::autostart`, so its toggle and `app.toml` stay one
//! setting.
//!
//! The entry goes to the directory the service was given (`ProductService::with_autostart_dir`,
//! a test's door) or, with none, to the session's own (`platform::paths::session_autostart_dir`,
//! which a test build refuses to answer). It is written and removed by `app::autostart`, the one
//! writer of the product's entry, so it carries the same mark and the same rules. On Windows the
//! entry is a registry value and no directory is written.

use crate::product::ProductError;
use std::path::Path;

/// Turns the entry on or off for the program this process runs, through the one writer of the
/// product's entry (`app::autostart`): the same marked, atomic write that never goes through a link,
/// never replaces a file the product did not make and writes nothing from a build folder. A
/// directory the caller names is not the session's, so it is not judged by where the program is from.
#[cfg(unix)]
pub(super) fn set_autostart(dir: Option<&Path>, enabled: bool) -> Result<(), ProductError> {
    use crate::app::autostart::{LoginStart, Origin, remove_entry, write_entry};
    let program = std::env::current_exe().map_err(ProductError::LocateExecutable)?;
    let (directory, origin) = match dir {
        Some(dir) => (dir.to_path_buf(), Origin::Installed),
        None => (
            crate::platform::paths::session_autostart_dir()
                .ok_or(ProductError::NoAutostartDirectory)?,
            Origin::of_process(&program),
        ),
    };
    let start = LoginStart {
        exe: &program,
        args: &["--autostart"],
        origin,
    };
    if enabled {
        write_entry(&directory, &start)
    } else {
        remove_entry(&directory, &start)
    }
    .map_err(|error| ProductError::Autostart(crate::product::Cause::new(error)))
}

/// Turns the registry value on or off for the program this process runs.
#[cfg(windows)]
pub(super) fn set_autostart(_dir: Option<&Path>, enabled: bool) -> Result<(), ProductError> {
    use crate::platform::windows::registry::{self, RegistryError};
    let program = std::env::current_exe().map_err(ProductError::LocateExecutable)?;
    if enabled {
        registry::set_login_command(&program, "--autostart")
    } else {
        registry::clear_login_command()
    }
    .map_err(|error| match error {
        RegistryError::Open { code } => ProductError::RegistryOpen { code },
        RegistryError::Update { code } => ProductError::RegistryUpdate { code },
    })
}
