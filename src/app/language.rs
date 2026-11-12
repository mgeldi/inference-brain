//! The language of the tray app's words: the one the window is set to, else the session's.
//!
//! The window keeps its language in `ui.toml`, beside `app.toml` (`language = "auto" | "en" |
//! "de"`, written by `desktop::prefs`). `auto`, a file that is not there and a file that cannot be
//! read all mean the language of the session's locale (`LC_ALL`, `LC_MESSAGES`, `LANG`, in that
//! order, and on Windows the display language): German for a `de` locale, English for every other. The tray app reads the file on
//! every poll, so a language chosen in the window shows in the tray within a second and no
//! restart is needed.
//!
//! This module cannot use `desktop::prefs` (the desktop shell sits beside the tray app in the
//! module layers and uses it), so it reads the one key itself; `UI_FILE_NAME` is the file name
//! both agree on. Start at [`current`].

use std::path::{Path, PathBuf};

/// The file name of the window's preferences, beside the `app.toml` of the run.
pub(crate) const UI_FILE_NAME: &str = "ui.toml";

/// A language the tray app has words in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Lang {
    /// English: the words the tray app has always used.
    #[default]
    En,
    /// German.
    De,
}

impl Lang {
    /// German for a `de` locale (`de_DE.UTF-8`, `de`, `de_AT@euro`, Windows' `de-DE`), English for
    /// every other.
    pub(crate) fn of_locale(locale: Option<&str>) -> Self {
        let german = locale.is_some_and(|value| {
            let lower = value.to_ascii_lowercase();
            lower == "de"
                || lower.starts_with("de_")
                || lower.starts_with("de-")
                || lower.starts_with("de.")
                || lower.starts_with("de@")
        });
        if german { Self::De } else { Self::En }
    }

    /// The language a `language` word of `ui.toml` names; `auto` and any word this build does not
    /// know name none.
    fn of_word(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "en" => Some(Self::En),
            "de" => Some(Self::De),
            _ => None,
        }
    }
}

/// The locale of the session, as the C library picks it: the first of the three variables that is
/// set and not empty. Windows sets none of them, so there it is the display language (`de-DE`),
/// the one the webview resolves `auto` with (WIN-102). Read once, when the tray app starts.
pub(crate) fn session_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .or_else(display_locale)
}

#[cfg(windows)]
fn display_locale() -> Option<String> {
    crate::platform::windows::locale::ui_locale()
}

#[cfg(not(windows))]
fn display_locale() -> Option<String> {
    None
}

/// The `ui.toml` that belongs to `app_config`: the same directory.
fn ui_file(app_config: &Path) -> PathBuf {
    app_config.parent().map_or_else(
        || PathBuf::from(UI_FILE_NAME),
        |parent| parent.join(UI_FILE_NAME),
    )
}

/// The language the window is set to, when it is set to one: `None` for `auto`, for no file and
/// for a file that is not a table with a `language` word (the window falls back to the session's
/// language in all of those, and so does the tray).
fn chosen(app_config: &Path) -> Option<Lang> {
    let text = std::fs::read_to_string(ui_file(app_config)).ok()?;
    let table = text.parse::<toml::Table>().ok()?;
    Lang::of_word(table.get("language")?.as_str()?)
}

/// The language of the tray app's words now, for the run on `app_config`: the window's setting,
/// else `locale` (see [`session_locale`]).
pub(crate) fn current(app_config: &Path, locale: Option<&str>) -> Lang {
    chosen(app_config).unwrap_or_else(|| Lang::of_locale(locale))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    fn app_config_with(temp: &TempDir, ui: Option<&str>) -> PathBuf {
        if let Some(text) = ui {
            temp.write("ui.toml", text);
        }
        temp.join("app.toml")
    }

    #[test]
    fn a_language_the_window_is_set_to_wins_over_the_locale() {
        let temp = TempDir::new("tray-language-set");
        let config = app_config_with(&temp, Some("theme = \"dark\"\nlanguage = \"de\"\n"));
        assert_eq!(current(&config, Some("en_US.UTF-8")), Lang::De);

        temp.write("ui.toml", "language = \"EN\"\n");
        assert_eq!(
            current(&config, Some("de_DE.UTF-8")),
            Lang::En,
            "a word is read in any case, as the window reads it"
        );
    }

    #[test]
    fn auto_and_a_missing_or_broken_file_follow_the_locale() {
        let temp = TempDir::new("tray-language-auto");
        let config = app_config_with(&temp, None);
        assert_eq!(current(&config, Some("de_AT@euro")), Lang::De, "no file");
        assert_eq!(current(&config, Some("fr_FR.UTF-8")), Lang::En);
        assert_eq!(current(&config, None), Lang::En, "no locale at all");

        temp.write("ui.toml", "language = \"auto\"\n");
        assert_eq!(current(&config, Some("de")), Lang::De, "auto");

        temp.write("ui.toml", "language = \"klingon\"\n");
        assert_eq!(
            current(&config, Some("de.UTF-8")),
            Lang::De,
            "an unknown word"
        );

        temp.write("ui.toml", "language = [\n");
        assert_eq!(current(&config, Some("de_DE")), Lang::De, "not TOML");
        assert_eq!(current(&config, Some("C")), Lang::En);
    }

    #[test]
    fn only_a_de_locale_is_german() {
        for german in [
            "de",
            "de_DE.UTF-8",
            "DE_de",
            "de@euro",
            "de.UTF-8",
            "de-DE",
            "de-AT",
        ] {
            assert_eq!(Lang::of_locale(Some(german)), Lang::De, "{german}");
        }
        for other in ["", "C", "en_US", "dev_X", "deu", "nl_NL.UTF-8"] {
            assert_eq!(Lang::of_locale(Some(other)), Lang::En, "{other}");
        }
    }

    /// WIN-102: Windows sets no locale variable; `auto` reads the display language there, which
    /// names a language `of_locale` reads (`de-DE` on a German Windows).
    #[cfg(windows)]
    #[test]
    fn windows_names_the_display_language_where_no_variable_is_set() {
        let shown = display_locale().expect("Windows names its display language");
        assert!(shown.contains('-'), "{shown:?}");
        let german = shown.to_ascii_lowercase().starts_with("de-");
        assert_eq!(
            Lang::of_locale(Some(&shown)) == Lang::De,
            german,
            "{shown:?}"
        );
    }

    #[test]
    fn the_window_and_the_tray_read_the_same_file() {
        // desktop::prefs names ui.toml beside app.toml; the tray reads that one
        assert_eq!(
            crate::desktop::prefs::UiPrefs::path_for(Path::new("/x/inference-brain/app.toml")),
            ui_file(Path::new("/x/inference-brain/app.toml"))
        );
    }
}
