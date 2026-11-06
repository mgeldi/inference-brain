//! The cockpit's own settings file, `tui.toml`, next to the tray app's `app.toml`:
//!
//! ```toml
//! [cost]
//! kwh_price_eur = 0.32
//! [colors]
//! mode = "accent"
//! [view]
//! comparison_pinned = true
//! ```
//!
//! Reading never fails: a missing, unreadable or invalid file, or a price that is not a plain
//! non-negative number, means no price yet, and a `[colors]` value that is no colour is ignored,
//! with a notice. Writing is the pin and the colour saves, and the hand-over's removal of the
//! price it handed over: the file is replaced atomically, other settings are kept, comments and
//! key order are not (`edit_settings_file`). The price itself is the background service's to
//! write; the cockpit only reads the legacy key and takes it away.

use super::colors::{ColorChoice, ColorSettings, ModeChoice, Slot};
use crate::platform::fs::{Mode, resolve_symlink, was_published, write_atomic_guarded};
use crate::platform::paths::refuse_in_test_process;
use crate::tui::error::TuiError;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Where the settings live: `$XDG_CONFIG_HOME/inference-brain/tui.toml`, else
/// `$HOME/.config/inference-brain/tui.toml`. A relative or empty `XDG_CONFIG_HOME` is ignored, as
/// the XDG specification says. `None` when neither variable gives a usable directory. The file is
/// the person's own, beside the tray app's `app.toml`, so a test process is refused it, as every
/// other resolver of a person's own place is (rule 16); a test uses [`config_path_from`] with its
/// own variables.
pub(crate) fn config_path() -> Option<PathBuf> {
    refuse_in_test_process(
        "dashboard settings file (tui.toml, beside the tray app's app.toml)",
        "use `config_path_from` with the test's own variables (XDG_CONFIG_HOME pointing at a \
         directory of the test's own)",
    );
    config_path_from(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

/// [`config_path`] with the two variables supplied.
pub(super) fn config_path_from(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let base = xdg
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .map(|home| home.join(".config"))
        })?;
    Some(base.join("inference-brain").join("tui.toml"))
}

/// The legacy price a file holds, if any.
pub(super) fn load_kwh_price_from(path: &Path) -> Option<f64> {
    parse_kwh_price(&std::fs::read_to_string(path).ok()?)
}

/// `[cost] kwh_price_eur` as a float; an integer is fine too. A price that is negative, not
/// finite or of another type counts as none, and so does a file that is not valid TOML.
pub(super) fn parse_kwh_price(text: &str) -> Option<f64> {
    let table: toml::Table = text.parse().ok()?;
    let price = table.get("cost")?.get("kwh_price_eur")?;
    let price = match price {
        toml::Value::Float(price) => *price,
        toml::Value::Integer(price) => *price as f64,
        _ => return None,
    };
    (price.is_finite() && price >= 0.0).then_some(price)
}

/// Whether the Models comparison is pinned (`[view] comparison_pinned`: it shows beside the
/// dashboard when it fits), once at startup; missing/invalid is unpinned.
pub(crate) fn load_comparison_pin() -> bool {
    config_path().is_some_and(|path| load_comparison_pin_from(&path))
}

pub(super) fn load_comparison_pin_from(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .is_some_and(|text| parse_comparison_pin(&text))
}

pub(super) fn parse_comparison_pin(text: &str) -> bool {
    text.parse::<toml::Table>()
        .ok()
        .and_then(|table| table.get("view")?.get("comparison_pinned")?.as_bool())
        .unwrap_or(false)
}

pub(crate) fn save_comparison_pin(pinned: bool) -> Result<(), TuiError> {
    let path = config_path().ok_or(TuiError::NoSettingsDirectory)?;
    save_comparison_pin_to(&path, pinned)
}

/// Writes just `[view] comparison_pinned`, preserving the other parsed settings.
pub(super) fn save_comparison_pin_to(path: &Path, pinned: bool) -> Result<(), TuiError> {
    edit_settings_file(path, |settings| {
        let mut view = match settings.remove("view") {
            Some(toml::Value::Table(view)) => view,
            _ => toml::Table::new(),
        };
        view.insert(
            "comparison_pinned".to_string(),
            toml::Value::Boolean(pinned),
        );
        settings.insert("view".to_string(), toml::Value::Table(view));
    })
}

/// What the price field held when Enter was pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PriceInput {
    /// Nothing: the price is cleared.
    Clear,
    Price(f64),
    /// Not a price; the field stays open.
    Invalid,
}

/// The typed price: digits with at most one decimal separator, a comma or a point. An empty
/// field clears the price; anything else (a sign, an exponent, `inf`) is not a price.
pub(crate) fn parse_price_input(text: &str) -> PriceInput {
    let text = text.trim();
    if text.is_empty() {
        return PriceInput::Clear;
    }
    let separators = text.chars().filter(|ch| matches!(ch, '.' | ',')).count();
    let plain = text
        .chars()
        .all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | ','));
    if !plain || separators > 1 || !text.chars().any(|ch| ch.is_ascii_digit()) {
        return PriceInput::Invalid;
    }
    match text.replace(',', ".").parse::<f64>() {
        Ok(price) if price.is_finite() => PriceInput::Price(price),
        _ => PriceInput::Invalid,
    }
}

/// A price as the field and the pop-up write it: at least two decimals, and more only where
/// the price has them (`0.32`, `0.30`, `0.325`).
pub(crate) fn format_price(price: f64) -> String {
    let text = format!("{price:.4}");
    let trimmed = text.trim_end_matches('0');
    let decimals = trimmed.len() - trimmed.find('.').map_or(trimmed.len(), |point| point + 1);
    if decimals >= 2 {
        trimmed.to_string()
    } else {
        format!("{price:.2}")
    }
}

/// Takes the legacy `cost.kwh_price_eur` key out of the settings file after the price has been
/// handed to the background service, keeping whatever else the file holds. A file that is not
/// there, is not TOML, or holds no such key is left exactly as it is: best effort, no failure.
pub(crate) fn remove_kwh_price_key(path: &Path) -> Result<(), TuiError> {
    let path = resolve_symlink(path);
    // A file without the key is left as it is, comments and all: there is nothing to remove,
    // and a rewrite for nothing would lose them.
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let Some(settings) = text.parse::<toml::Table>().ok() else {
        return Ok(());
    };
    if settings
        .get("cost")
        .and_then(|cost| cost.get("kwh_price_eur"))
        .is_none()
    {
        return Ok(());
    }
    edit_settings_file(&path, |settings| {
        if let Some(toml::Value::Table(mut cost)) = settings.remove("cost") {
            cost.remove("kwh_price_eur");
            if !cost.is_empty() {
                settings.insert("cost".to_string(), toml::Value::Table(cost));
            }
        }
    })
}

/// The colours from the settings file, once, at startup, with a notice when something in it
/// was ignored.
pub(crate) fn load_colors() -> (ColorSettings, Option<String>) {
    match config_path() {
        Some(path) => load_colors_from(&path),
        None => (ColorSettings::default(), None),
    }
}

/// [`load_colors`] from a given file. A missing file is no colours and no notice.
pub(super) fn load_colors_from(path: &Path) -> (ColorSettings, Option<String>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (ColorSettings::default(), None);
    };
    parse_colors(&text)
}

/// Applies one entry of the `[colors]` table; `None` when it names no setting or holds no valid
/// value for it.
fn apply_color_entry(colors: &mut ColorSettings, key: &str, value: &toml::Value) -> Option<()> {
    if let ("mode", toml::Value::String(name)) = (key, value) {
        return ModeChoice::parse(name).map(|mode| colors.mode = mode);
    }
    let slot = Slot::ALL.into_iter().find(|slot| slot.key() == key)?;
    let choice = match value {
        toml::Value::String(text) => ColorChoice::parse(text),
        toml::Value::Integer(index) => u8::try_from(*index).ok().map(ColorChoice::Palette),
        _ => None,
    }?;
    colors.set(slot, choice);
    Some(())
}

/// `[colors]` from the text of the settings file, and a notice naming what was ignored: a
/// value that is no colour or mode, a key that is no setting, or a file that is not TOML.
pub(super) fn parse_colors(text: &str) -> (ColorSettings, Option<String>) {
    let Ok(table) = text.parse::<toml::Table>() else {
        return (
            ColorSettings::default(),
            Some("tui.toml is not valid TOML: its settings are ignored".to_string()),
        );
    };
    let mut colors = ColorSettings::default();
    let mut ignored: Vec<String> = Vec::new();
    match table.get("colors") {
        None => {}
        Some(toml::Value::Table(entries)) => {
            for (key, value) in entries {
                if apply_color_entry(&mut colors, key, value).is_none() {
                    ignored.push(key.clone());
                }
            }
        }
        Some(_) => ignored.push("colors".to_string()),
    }
    let notice = (!ignored.is_empty()).then(|| {
        format!(
            "tui.toml: ignored {} (not a colour setting or not a valid value)",
            ignored.join(", ")
        )
    });
    (colors, notice)
}

/// Writes the colours to the settings file: [`ColorSettings`] as `[colors]`, without what is
/// `auto`.
pub(crate) fn save_colors(colors: &ColorSettings) -> Result<(), TuiError> {
    let path = config_path().ok_or(TuiError::NoSettingsDirectory)?;
    save_colors_to(&path, colors)
}

/// [`save_colors`] to a given file, see [`edit_settings_file`]. Keys of `[colors]` that are no
/// setting are left as they are.
pub(super) fn save_colors_to(path: &Path, colors: &ColorSettings) -> Result<(), TuiError> {
    edit_settings_file(path, |settings| {
        let mut table = match settings.remove("colors") {
            Some(toml::Value::Table(table)) => table,
            _ => toml::Table::new(),
        };
        table.remove("mode");
        for slot in Slot::ALL {
            table.remove(slot.key());
        }
        if colors.mode != ModeChoice::Auto {
            table.insert(
                "mode".to_string(),
                toml::Value::String(colors.mode.name().to_string()),
            );
        }
        for slot in Slot::ALL {
            let choice = colors.choice(slot);
            if choice != ColorChoice::Auto {
                table.insert(slot.key().to_string(), toml::Value::String(choice.text()));
            }
        }
        if !table.is_empty() {
            settings.insert("colors".to_string(), toml::Value::Table(table));
        }
    })
}

/// Reads the settings file, lets `edit` change what it holds and writes the result to a
/// neighbour that is then renamed over it, so a reader never sees half a file. The file comes
/// back rewritten from its parsed form: without its comments and blank lines, and with its
/// keys sorted. A symlink is followed (the target is what is replaced, the link stays), the
/// file's permissions are kept, and the directory is created when it is missing. A file that
/// is not valid TOML is left alone and reported: it may hold the owner's own edits.
fn edit_settings_file(path: &Path, edit: impl FnOnce(&mut toml::Table)) -> Result<(), TuiError> {
    let path = &resolve_symlink(path);
    let (mut settings, existed) = match std::fs::read_to_string(path) {
        Ok(text) => (
            text.parse::<toml::Table>()
                .map_err(|source| TuiError::InvalidSettings {
                    path: path.clone(),
                    source,
                })?,
            true,
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (toml::Table::new(), false),
        Err(source) => {
            return Err(TuiError::ReadSettings {
                path: path.clone(),
                source,
            });
        }
    };
    edit(&mut settings);
    // Clearing what nobody wrote needs no file.
    if settings.is_empty() && !existed {
        return Ok(());
    }
    let text = toml::to_string(&settings).map_err(TuiError::SerializeSettings)?;
    write_atomically(path, &text)
}

/// `text` to `path` through a temporary neighbour, then a rename; the directory is created when
/// it is missing. The neighbour is born private and takes the old file's permissions just before
/// the rename, so a file kept at 0600 is never readable through it.
fn write_atomically(path: &Path, text: &str) -> Result<(), TuiError> {
    let directory = path
        .parent()
        .ok_or(TuiError::SettingsPathWithoutDirectory)?;
    std::fs::create_dir_all(directory).map_err(|source| TuiError::CreateSettingsDirectory {
        path: directory.to_path_buf(),
        source,
    })?;
    // best effort: without readable permissions the new file keeps the default mode
    let permissions = std::fs::metadata(path).map(|meta| meta.permissions()).ok();
    let keep_permissions = |temporary: &Path| match permissions {
        Some(permissions) => std::fs::set_permissions(temporary, permissions),
        None => Ok(()),
    };
    match write_atomic_guarded(path, text.as_bytes(), Mode::Private, keep_permissions) {
        // Only the sync of the directory after the rename failed: the file is replaced, and
        // surviving a crash right now is best effort here.
        Err(error) if was_published(&error) => Ok(()),
        result => result,
    }
    .map_err(|source| TuiError::WriteSettings {
        path: path.to_path_buf(),
        source,
    })
}
