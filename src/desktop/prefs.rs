//! The window's own preferences: eleven keys in `ui.toml`, beside `app.toml`, owned by Rust.
//!
//! The tray and the webview read the same file, so the values are words, not indices. Every
//! choice has a `Display` and a `FromStr` beside its serde form (style rule 9): the `preference!`
//! macro writes the words, `Display` and `FromStr` from one list, serde's `rename_all` writes the
//! webview's words, and `the_words_of_the_preferences_are_one_set` is what keeps the two lists in
//! step.
//!
//! Reading never fails the window: a preference is not a reason to lose the app. A file that is
//! missing is the first run and says nothing; a file that cannot be read at all (a directory, no
//! permission, not UTF-8, not TOML) is the defaults with one [`Notice::PrefsRestored`] and a line
//! on stderr. A file that reads is taken key by key: a word in any case is read, and a word this
//! build does not know (or a value of the wrong type) is the default **of that key only**, so a
//! newer build's theme word does not reset the setup wizard. A key this build does not know is
//! left alone, and [`save`] writes it back: `ui.toml` may be written by a newer program than the
//! one reading it.
//!
//! `ui.toml` is a state file the next start reads back, so it goes through
//! `platform::fs::write_atomic` with `Mode::Private` (rule 7): 0600 in a 0700 directory, and no
//! reader ever sees a half-written file. The eleven keys are the rows of `docs/configuration.md`,
//! which `tests/test_docs_drift.py` compares with the struct below. Two of them are the price of
//! the cost estimate (`energy_price`, `energy_currency`, see [`super::energy_price`]), which the
//! background service keeps now: they are read once, to hand an older price over
//! ([`super::energy_handover`]), and then leave the file. A price outside what a tariff can be is
//! the default of its key when it is read from the file, and a refusal when the window sends it.

use super::energy_price::{Currency, PricePerKwh};
use super::error::DesktopError;
use super::events::Notice;
use crate::platform::fs::{Mode, write_atomic};
use crate::sync::LockExt;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;
use toml::{Table, Value};

/// A word that is not one of the words of the preference it was asked for.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{word} is not a word this build knows for {kind}")]
pub struct WordError {
    /// The word that was asked for.
    pub word: String,
    /// The preference the word belongs to.
    pub kind: &'static str,
}

/// The words of one preference type, and the word a value writes.
pub trait Words {
    /// Every word the type accepts, in the order it lists them.
    const WORDS: &'static [&'static str];
    /// The word this value is written as.
    fn word(self) -> &'static str;
}

/// The language of the interface: `auto` follows the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// The language of the session.
    #[default]
    Auto,
    /// English.
    En,
    /// German.
    De,
}

/// The locale `auto` follows, for the desktop shell's tray and notices: the tray app's own reading
/// (`app::language::session_locale`), the session's variables and, on Windows, the display language.
#[must_use]
pub fn session_locale() -> Option<String> {
    crate::app::language::session_locale()
}

/// Whether `locale` names German (`de_DE.UTF-8`, `de`, `de_AT@euro`, Windows' `de-DE`): the one
/// reading the tray app and the desktop shell both follow for `auto`.
#[must_use]
pub fn is_german_locale(locale: Option<&str>) -> bool {
    crate::app::language::Lang::of_locale(locale) == crate::app::language::Lang::De
}

/// The language `auto` follows in this session, read from [`session_locale`] the way the tray app
/// and the shell's own words read it. The shell hands it to the window beside the preferences
/// (`session_language`), so the window resolves `auto` with the same reading instead of the
/// webview's `navigator.languages`, which can differ (a German display language with an English
/// browser language list) and left the window English beside a German tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionLanguage {
    /// English: every locale that is not German.
    En,
    /// German.
    De,
}

impl SessionLanguage {
    /// The language of `locale` ([`is_german_locale`]).
    #[must_use]
    pub fn of_locale(locale: Option<&str>) -> Self {
        if is_german_locale(locale) {
            Self::De
        } else {
            Self::En
        }
    }
}

/// The palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// The desktop's own light/dark setting.
    #[default]
    System,
    /// The dark surfaces.
    Dark,
    /// The light surfaces.
    Light,
}

/// The contrast of the text on the surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Contrast {
    /// The designed contrast.
    #[default]
    Normal,
    /// The higher one, for a person who needs it.
    High,
}

/// Simple or Expert, for the whole app (D-049): one global preference, never per model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiMode {
    /// Everyday words first, the term in parentheses.
    #[default]
    Simple,
    /// The words of the engine.
    Expert,
}

/// How the model inventory is drawn (D-017).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelsView {
    /// Cards.
    #[default]
    Cards,
    /// A list.
    List,
}

/// How the model inventory is ordered (the Models screen's sort menu). The words are the ones the
/// window's `SORTS` lists; the date the two date orders read is the model file's modified time
/// (`product::ModelSummary::artifact_modified_ms`), and a row without one is listed last by the
/// window. The two speed orders read the averages measured on this PC (the row's
/// `performance_history`), and list a model without a measurement after every measured one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelsSort {
    /// The models that run well on this PC first, the largest (by total parameters) among them
    /// first.
    #[default]
    Recommended,
    /// The fit the daemon judged, best first; within a verdict the most parameters first.
    Fit,
    /// By the decode speed measured on this PC, fastest first.
    Decode,
    /// By the prompt speed measured on this PC, fastest first.
    Prompt,
    /// By name, in the window's language.
    Name,
    /// By the size of the weights, largest first.
    Size,
    /// By the date the file arrived, newest first.
    Newest,
    /// By the date the file arrived, oldest first.
    Oldest,
}

/// How large the window draws: the webview's own zoom, so that text, spacing and controls grow
/// together and the 4-px grid of the design stays a grid (design-system.md, Layout). Not a font
/// size, and no keyboard shortcut in this version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiSize {
    /// 90 %, for a small laptop.
    Compact,
    /// 100 %: the window as every window is today.
    #[default]
    Standard,
    /// 125 %, for a big screen.
    Large,
}

impl UiSize {
    /// The factor the window is zoomed by: the whole webview, so the layout width follows it.
    pub fn zoom(self) -> f64 {
        match self {
            Self::Compact => 0.9,
            Self::Standard => 1.0,
            Self::Large => 1.25,
        }
    }
}

/// The words, the `Display` and the `FromStr` of one preference type, from the one list of words
/// the type is built with.
macro_rules! preference {
    ($name:ident { $($variant:ident = $word:literal),+ $(,)? }) => {
        impl Words for $name {
            const WORDS: &'static [&'static str] = &[$($word),+];

            fn word(self) -> &'static str {
                match self { $(Self::$variant => $word),+ }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.word())
            }
        }

        impl std::str::FromStr for $name {
            type Err = WordError;

            fn from_str(word: &str) -> Result<Self, Self::Err> {
                match word {
                    $($word => Ok(Self::$variant),)+
                    other => Err(WordError { word: other.to_owned(), kind: stringify!($name) }),
                }
            }
        }
    };
}

preference! { Language { Auto = "auto", En = "en", De = "de" } }
preference! { Theme { System = "system", Dark = "dark", Light = "light" } }
preference! { Contrast { Normal = "normal", High = "high" } }
preference! { UiMode { Simple = "simple", Expert = "expert" } }
preference! { ModelsView { Cards = "cards", List = "list" } }
preference! { ModelsSort { Recommended = "recommended", Fit = "fit", Decode = "decode", Prompt = "prompt", Name = "name", Size = "size", Newest = "newest", Oldest = "oldest" } }
preference! { UiSize { Compact = "compact", Standard = "standard", Large = "large" } }

/// What the window looks like and how it behaves, as the owner left it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    /// The language of the interface.
    pub language: Language,
    /// The palette.
    pub theme: Theme,
    /// The contrast of the text.
    pub contrast: Contrast,
    /// Simple or Expert, for the whole app.
    pub mode: UiMode,
    /// Cards or list, for the model inventory.
    pub models_view: ModelsView,
    /// The order of the model inventory.
    pub models_sort: ModelsSort,
    /// How large the window draws: the webview's zoom.
    pub ui_size: UiSize,
    /// Motion is off: no transitions, no ticking charts.
    pub reduced_motion: bool,
    /// The setup wizard has been through once.
    pub wizard_done: bool,
    /// What one kilowatt hour cost in an older build's window. The price lives in the background
    /// service now (`ControlAction::SetTariff`); this is read once to hand it over and is `None`
    /// afterwards.
    pub energy_price: Option<PricePerKwh>,
    /// The currency of `energy_price`.
    pub energy_currency: Currency,
}

impl UiPrefs {
    /// `ui.toml` sits beside the `app.toml` of the run, in the directory the session keeps the
    /// app's files.
    pub(crate) fn path_for(app_config: &Path) -> PathBuf {
        app_config.parent().map_or_else(
            || PathBuf::from(UI_FILE_NAME),
            |parent| parent.join(UI_FILE_NAME),
        )
    }
}

/// The file name of the preferences.
const UI_FILE_NAME: &str = "ui.toml";

/// The preferences in `path`, and the notices a reader of them should hear.
///
/// Never an error: see the module header. The one notice is [`Notice::PrefsRestored`], for a file
/// that could not be used at all; a word this build does not know is not worth one.
pub(crate) fn load(path: &Path) -> (UiPrefs, Vec<Notice>) {
    match read_table(path) {
        Ok(Some(table)) => (UiPrefs::from_table(&table), Vec::new()),
        Ok(None) => (UiPrefs::default(), Vec::new()),
        Err(reason) => {
            eprintln!(
                "[inference-brain desktop] the window preferences at {} cannot be used ({reason}); \
                 the defaults are in use",
                path.display()
            );
            (
                UiPrefs::default(),
                vec![Notice::PrefsRestored {
                    path: path.to_path_buf(),
                }],
            )
        }
    }
}

/// Why a file that exists could not be used, in the words of a log line.
#[derive(Debug, thiserror::Error)]
enum Unusable {
    #[error("{0}")]
    Read(#[from] io::Error),
    #[error("it is not UTF-8 text")]
    NotText,
    #[error("it is not TOML: {0}")]
    NotToml(#[from] toml::de::Error),
}

/// The file as a TOML table. `None` when there is no file: the first run.
fn read_table(path: &Path) -> Result<Option<Table>, Unusable> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(source.into()),
    };
    let text = String::from_utf8(bytes).map_err(|_| Unusable::NotText)?;
    Ok(Some(text.parse::<Table>()?))
}

impl UiPrefs {
    /// The eleven keys of a table, each on its own: a miss is the default of that key.
    fn from_table(table: &Table) -> Self {
        Self {
            energy_price: price_of(table, "energy_price"),
            energy_currency: word_of(table, "energy_currency"),
            language: word_of(table, "language"),
            theme: word_of(table, "theme"),
            contrast: word_of(table, "contrast"),
            mode: word_of(table, "mode"),
            models_view: word_of(table, "models_view"),
            models_sort: word_of(table, "models_sort"),
            ui_size: word_of(table, "ui_size"),
            reduced_motion: flag_of(table, "reduced_motion"),
            wizard_done: flag_of(table, "wizard_done"),
        }
    }

    /// Puts the eleven keys into a table, leaving every other key where it is. No price takes both
    /// of its keys out of the file: a currency with no price is nothing to hand over.
    fn into_table(self, table: &mut Table) {
        match self.energy_price {
            Some(price) => {
                table.insert("energy_price".to_owned(), Value::Float(price.get()));
                table.insert(
                    "energy_currency".to_owned(),
                    Value::String(self.energy_currency.to_string()),
                );
            }
            None => {
                table.remove("energy_price");
                table.remove("energy_currency");
            }
        }
        let words: [(&str, &str); 7] = [
            ("language", self.language.word()),
            ("theme", self.theme.word()),
            ("contrast", self.contrast.word()),
            ("mode", self.mode.word()),
            ("models_view", self.models_view.word()),
            ("models_sort", self.models_sort.word()),
            ("ui_size", self.ui_size.word()),
        ];
        for (key, word) in words {
            table.insert(key.to_owned(), Value::String(word.to_owned()));
        }
        table.insert(
            "reduced_motion".to_owned(),
            Value::Boolean(self.reduced_motion),
        );
        table.insert("wizard_done".to_owned(), Value::Boolean(self.wizard_done));
    }
}

/// The word under `key`, read in any case; a word this build does not know, a value of another
/// type and a missing key are all the default of the type.
fn word_of<T: FromStr + Default>(table: &Table, key: &str) -> T {
    table
        .get(key)
        .and_then(Value::as_str)
        .and_then(|word| word.trim().to_ascii_lowercase().parse().ok())
        .unwrap_or_default()
}

/// The price under `key`, a float or an integer; anything that is not a price is none.
fn price_of(table: &Table, key: &str) -> Option<PricePerKwh> {
    let amount = match table.get(key)? {
        Value::Float(amount) => *amount,
        Value::Integer(amount) => i32::try_from(*amount).ok().map(f64::from)?,
        _ => return None,
    };
    PricePerKwh::new(amount).ok()
}

/// The boolean under `key`; anything else is `false`.
fn flag_of(table: &Table, key: &str) -> bool {
    table.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Writes the preferences, atomically and privately (rule 7), keeping every key of the file this
/// build does not know: the file is read again, the eleven keys are put in, and the rest is
/// written back as it was. A file that cannot be read as a table is replaced.
pub(crate) fn save(path: &Path, prefs: &UiPrefs) -> Result<(), DesktopError> {
    let mut table = read_table(path).ok().flatten().unwrap_or_default();
    prefs.into_table(&mut table);
    let text = toml::to_string(&table).map_err(|source| DesktopError::Prefs {
        path: path.to_path_buf(),
        source: DesktopError::cause(source),
    })?;
    write_atomic(path, text.as_bytes(), Mode::Private).map_err(|source| DesktopError::Prefs {
        path: path.to_path_buf(),
        source: DesktopError::cause(source),
    })
}

/// The preferences of a run: the values the core hands out and the one door every change of
/// `ui.toml` goes through, so that the window's own write and the hand-over of an older price never
/// work from a copy the other has just replaced.
///
/// A change is one turn: under `writing` it reads the values as they are now, works the new ones
/// out from them, writes the file and then stores them. Two changes therefore never interleave: a
/// theme the person picks cannot be undone by the hand-over's write of an older copy, and a price
/// the hand-over has just taken out cannot be put back by a write that started before it. `writing`
/// guards no data: it is a serialization gate that spans a file write, like the core's
/// `autostart_gate`, and it is taken before `values`, which is a leaf held only to copy or to store.
pub(crate) struct PrefsCell {
    values: Mutex<UiPrefs>,
    writing: Mutex<()>,
}

impl PrefsCell {
    /// A cell holding what the file said at the start of the run.
    pub(crate) fn new(prefs: UiPrefs) -> Self {
        Self {
            values: Mutex::new(prefs),
            writing: Mutex::new(()),
        }
    }

    /// The preferences as the last change left them.
    pub(crate) fn get(&self) -> UiPrefs {
        *self.values.lock_recover()
    }

    /// Replaces the preferences by what `change` makes of the current ones and writes `path`. The
    /// values are stored only once the file is written: a run that dies between the two reads what
    /// the file says. A failed write leaves the values as they were.
    pub(crate) fn change(
        &self,
        path: &Path,
        change: impl FnOnce(UiPrefs) -> UiPrefs,
    ) -> Result<UiPrefs, DesktopError> {
        let _turn = self.writing.lock_recover();
        let mut next = change(self.get());
        // a currency with no price is not kept in the file (`into_table`), so it is not kept here either
        if next.energy_price.is_none() {
            next.energy_currency = Currency::default();
        }
        save(path, &next)?;
        *self.values.lock_recover() = next;
        Ok(next)
    }
}
