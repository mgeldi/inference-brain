//! Where the window was on the desktop: `window.toml` beside `ui.toml`, so a window built again —
//! after a close to the tray, or in the next run of the app — opens on the monitor and at the place
//! and size it was left at, instead of the toolkit's default place on the primary monitor.
//!
//! The figures are the toolkit's physical pixels: the position of the outer frame's top-left
//! corner in the virtual desktop (negative on a monitor left of or above the primary one) and its
//! content's size (the inner size, which is what the toolkit sets). They are only a wish:
//! [`Placement::shows_on`] keeps a place whose title bar no monitor of this moment shows (a monitor
//! unplugged, a smaller desktop) from being used, and the window then opens where the toolkit puts
//! it.
//!
//! Reading never fails the window: a missing file, one that is not TOML or a value out of range is
//! no placement. The file is a state file the next start reads back, so it is written through
//! `platform::fs::write_atomic` with `Mode::Private` (rule 7), like `ui.toml`.

use super::error::DesktopError;
use crate::platform::fs::{Mode, write_atomic};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file name, beside `ui.toml`.
const FILE_NAME: &str = "window.toml";
/// How far below the top edge the point lies whose being on a monitor makes a place usable: inside
/// the title bar, which is what a person needs to see to move the window.
const TITLE_BAR_PX: i64 = 16;

/// Where the window is: its outer top-left corner and its inner size, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// One monitor's rectangle in the same pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl Area {
    fn holds(&self, px: i64, py: i64) -> bool {
        let (left, top) = (i64::from(self.x), i64::from(self.y));
        px >= left
            && py >= top
            && px < left + i64::from(self.width)
            && py < top + i64::from(self.height)
    }
}

impl Placement {
    /// Whether one of `monitors` shows the middle of the window's title bar: a place a person can
    /// see and take hold of. A window with no size is no place.
    pub fn shows_on(&self, monitors: &[Area]) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        let px = i64::from(self.x) + i64::from(self.width) / 2;
        let py = i64::from(self.y) + TITLE_BAR_PX.min(i64::from(self.height) / 2);
        monitors.iter().any(|monitor| monitor.holds(px, py))
    }
}

/// `window.toml` beside the preferences file `prefs_path` (`ui.toml`).
pub fn path_beside(prefs_path: &Path) -> PathBuf {
    prefs_path
        .parent()
        .map_or_else(|| PathBuf::from(FILE_NAME), |parent| parent.join(FILE_NAME))
}

/// The placement in `path`; `None` for no file or one that does not read as a placement.
pub fn load(path: &Path) -> Option<Placement> {
    let text = std::fs::read_to_string(path).ok()?;
    toml::from_str(&text).ok()
}

/// Writes `placement` to `path`, atomically and privately.
pub fn save(path: &Path, placement: &Placement) -> Result<(), DesktopError> {
    let failed = |source| DesktopError::Prefs {
        path: path.to_path_buf(),
        source,
    };
    let text = toml::to_string(placement).map_err(|error| failed(DesktopError::cause(error)))?;
    write_atomic(path, text.as_bytes(), Mode::Private)
        .map_err(|error| failed(DesktopError::cause(error)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMARY: Area = Area {
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
    };
    const LEFT: Area = Area {
        x: -2560,
        y: 0,
        width: 2560,
        height: 1440,
    };

    fn at(x: i32, y: i32) -> Placement {
        Placement {
            x,
            y,
            width: 1296,
            height: 839,
        }
    }

    #[test]
    fn a_place_on_a_monitor_left_of_the_primary_one_is_kept() {
        assert!(at(-2400, 60).shows_on(&[PRIMARY, LEFT]));
        assert!(at(200, 120).shows_on(&[PRIMARY, LEFT]));
    }

    #[test]
    fn a_place_on_a_monitor_that_is_gone_is_not_used() {
        // the left monitor unplugged: its place would put the window off screen
        assert!(!at(-2400, 60).shows_on(&[PRIMARY]));
        // a title bar above every monitor cannot be taken hold of
        assert!(!at(200, -400).shows_on(&[PRIMARY]));
        assert!(!at(200, 120).shows_on(&[]));
        assert!(
            !Placement {
                width: 0,
                ..at(200, 120)
            }
            .shows_on(&[PRIMARY])
        );
    }

    #[test]
    fn the_file_beside_ui_toml_is_read_back_and_a_bad_one_is_no_place() {
        let dir = crate::testkit::TempDir::new("window-placement");
        let path = path_beside(&dir.path().join("ui.toml"));
        assert_eq!(path, dir.path().join("window.toml"));
        assert_eq!(load(&path), None, "no file is the first run");
        save(&path, &at(-2400, 60)).expect("written");
        assert_eq!(load(&path), Some(at(-2400, 60)));
        std::fs::write(&path, "x = \"left\"").expect("written");
        assert_eq!(load(&path), None);
    }
}
