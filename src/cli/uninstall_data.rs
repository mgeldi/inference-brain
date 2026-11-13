//! `ib uninstall-data [--yes]`: delete the person's models, engines, logs, settings and catalogs.
//!
//! Without `--yes` it prints the folders and deletes nothing. With it, each folder goes with
//! everything in it (`product::data_removal`), and a folder that could not be deleted is named on
//! stderr and makes the command fail, after the others were tried. The Windows uninstaller runs it
//! when its box "Also delete models, engines and settings" is ticked (`packaging/windows/hooks.nsh`).
//! It reads no catalog and talks to no daemon; the gateway key in the keyring stays.

use super::error::CliError;
use crate::platform::stdio::error_line;
use crate::product::data_removal::{Removal, data_places, remove_places};

/// Runs `ib uninstall-data` with the arguments after the command word.
pub(super) fn uninstall_data(args: &[String]) -> Result<(), CliError> {
    let confirmed = match args {
        [] => false,
        [yes] if yes == "--yes" => true,
        [option, ..] => {
            return Err(CliError::UninstallDataOption {
                option: option.clone(),
            });
        }
    };
    let places = data_places()?;
    if !confirmed {
        for place in &places {
            println!("{}", place.display());
        }
        println!("nothing deleted; run `ib uninstall-data --yes` to delete these folders");
        return Ok(());
    }
    let mut left = 0_usize;
    for (place, removal) in remove_places(&places) {
        match removal {
            Removal::Removed => println!("deleted {}", place.display()),
            Removal::Absent => {}
            Removal::Failed(error) => {
                left = left.saturating_add(1);
                error_line!("could not delete {}: {error}", place.display());
            }
        }
    }
    if left == 0 {
        Ok(())
    } else {
        Err(CliError::UninstallDataLeft { left })
    }
}
