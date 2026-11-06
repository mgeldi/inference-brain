//! The two reads the setup wizard and the Models screen make of the tuning recipes of this
//! machine: the list of them, and what one of them means on this machine's cards.
//!
//! The recipes are the `recipes` directory below the product data root (`tuning::load_dir`
//! validates every file: a file the loader refuses is an error that names it, never a silent
//! omission), and the machine is the hardware inventory the product service took at its open. Both
//! are data here — a root and an inventory — so a test hands in a temporary directory and a card of
//! its own. Nothing is written, the hub is never asked, and no daemon is read: a recipe's size is
//! the recipe's own `size_bytes`, or unknown.
//!
//! [`DesktopCore::recipes_list`](super::core::DesktopCore::recipes_list) and
//! [`DesktopCore::recipes_fit`](super::core::DesktopCore::recipes_fit) are the doors the window's
//! commands call; the wire shapes are `RecipeView` and `AutoFit` of `product::recipes::tuning`.

use super::error::DesktopError;
use crate::product::HardwareInventory;
use crate::product::recipes::tuning::{self, AutoFit, RecipeView};
use std::path::{Path, PathBuf};

/// The directory of the tuning recipes below the product data root `root`.
pub(crate) fn directory_of(root: &Path) -> PathBuf {
    root.join("recipes")
}

/// Every recipe of the directory below `root`, as the window renders it, in file-name order. A
/// machine with no such directory has no recipes: an empty list, not a failure.
pub(crate) fn list(root: &Path) -> Result<Vec<RecipeView>, DesktopError> {
    let recipes = tuning::load_dir(&directory_of(root)).map_err(recipes_failed)?;
    Ok(recipes.iter().map(tuning::Recipe::view).collect())
}

/// What the recipe `id` means on `hardware`: `Recipe::auto_fit` of the file with that id. An id
/// that no recipe of the directory has is [`DesktopError::UnknownRecipe`].
pub(crate) fn fit(
    root: &Path,
    id: &str,
    hardware: &HardwareInventory,
) -> Result<AutoFit, DesktopError> {
    let recipes = tuning::load_dir(&directory_of(root)).map_err(recipes_failed)?;
    recipes
        .iter()
        .find(|recipe| recipe.id == id)
        .map(|recipe| recipe.auto_fit(hardware))
        .ok_or_else(|| DesktopError::UnknownRecipe { id: id.to_owned() })
}

fn recipes_failed(source: tuning::TuningError) -> DesktopError {
    DesktopError::Recipes {
        source: DesktopError::cause(source),
    }
}
