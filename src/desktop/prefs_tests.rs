//! `ui.toml`: the round trip, the tolerance of a file from another build, key by key, and the
//! private atomic write the next start reads back.

use super::energy_price::PricePerKwh;
use super::events::Notice;
use super::prefs::Words;
use super::prefs::{
    Contrast, Language, ModelsSort, ModelsView, PrefsCell, Theme, UiMode, UiPrefs, UiSize, load,
    save,
};
use crate::testkit::{PATIENCE, TempDir, entry_names};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

/// Every preference away from its default, so a round trip that dropped a key shows up.
fn full_prefs() -> UiPrefs {
    UiPrefs {
        language: Language::De,
        theme: Theme::Light,
        contrast: Contrast::High,
        mode: UiMode::Expert,
        models_view: ModelsView::List,
        models_sort: ModelsSort::Oldest,
        ui_size: UiSize::Compact,
        reduced_motion: true,
        wizard_done: true,
        energy_price: PricePerKwh::new(0.32).ok(),
        energy_currency: "CHF".parse().unwrap_or_default(),
    }
}

/// What a file that cannot be used at all answers: the defaults, and one notice naming it.
fn assert_restored(path: &Path) {
    let (prefs, notices) = load(path);
    assert_eq!(prefs, UiPrefs::default(), "the defaults stand in");
    assert_eq!(
        notices,
        vec![Notice::PrefsRestored {
            path: path.to_path_buf()
        }],
        "a person should hear that the file was not used"
    );
}

#[test]
fn round_trip_is_atomic_and_private() {
    let dir = TempDir::new("prefs-round-trip");
    // the parent does not exist: the write makes it, privately, as rule 7 asks
    let path = dir.join("state/ui.toml");
    save(&path, &full_prefs()).expect("the first save");
    let (read, notices) = load(&path);
    assert_eq!(read, full_prefs(), "every key of the file came back");
    assert!(notices.is_empty(), "a file of words is not a notice");
    let parent = path.parent().expect("a parent");
    assert_eq!(
        entry_names(parent),
        ["ui.toml"],
        "an atomic write leaves no sibling behind"
    );
}

#[cfg(unix)]
#[test]
fn the_file_and_its_directory_are_the_owners() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("prefs-private");
    let path = dir.join("state/ui.toml");
    save(&path, &full_prefs()).expect("the first save");
    let mode = std::fs::metadata(&path)
        .expect("the file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "the preferences are the owner's");
    let dir_mode = std::fs::metadata(path.parent().expect("a parent"))
        .expect("the directory")
        .permissions()
        .mode();
    assert_eq!(
        dir_mode & 0o777,
        0o700,
        "the directory the atomic write created is private"
    );
}

#[test]
fn unknown_keys_are_tolerated_and_missing_keys_default() {
    let dir = TempDir::new("prefs-keys");
    let path = dir.write(
        "ui.toml",
        b"theme = \"dark\"\nmystery = \"a key of a newer build\"\n[planets]\nearth = 1\n",
    );
    let (prefs, notices) = load(&path);
    assert_eq!(
        prefs,
        UiPrefs {
            theme: Theme::Dark,
            ..UiPrefs::default()
        },
        "the key the file names is used, the rest are the defaults"
    );
    assert!(
        notices.is_empty(),
        "an unknown key is not a problem to report"
    );
}

#[test]
fn a_key_of_a_newer_build_survives_a_save() {
    let dir = TempDir::new("prefs-survive");
    let path = dir.write(
        "ui.toml",
        b"wizard_done = true\nfuture_key = \"kept\"\n[planets]\nearth = 1\n",
    );
    let (prefs, _) = load(&path);
    save(
        &path,
        &UiPrefs {
            theme: Theme::Dark,
            ..prefs
        },
    )
    .expect("the file is writable");
    let written = std::fs::read_to_string(&path).expect("the file");
    let table: toml::Table = written.parse().expect("a TOML file");
    assert_eq!(table["future_key"].as_str(), Some("kept"), "{written}");
    assert_eq!(table["planets"]["earth"].as_integer(), Some(1), "{written}");
    assert_eq!(table["theme"].as_str(), Some("dark"), "the edit is in it");
    assert_eq!(table["wizard_done"].as_bool(), Some(true));
}

#[test]
fn a_missing_file_is_the_defaults_and_says_nothing() {
    let dir = TempDir::new("prefs-missing");
    let path = dir.join("nowhere/ui.toml");
    let (prefs, notices) = load(&path);
    assert_eq!(prefs, UiPrefs::default());
    assert!(notices.is_empty(), "the first run has nothing to report");
}

#[test]
fn a_corrupt_file_is_replaced_by_defaults_with_a_notice() {
    let dir = TempDir::new("prefs-corrupt");
    let path = dir.write("ui.toml", b"theme = dark\nthis is not = toml");
    assert_restored(&path);
    save(&path, &UiPrefs::default()).expect("the replacement writes");
    let (read, notices) = load(&path);
    assert_eq!(read, UiPrefs::default());
    assert!(
        notices.is_empty(),
        "the notice is not repeated once the file is good"
    );
}

#[test]
fn a_file_that_is_not_text_is_the_defaults_with_a_notice() {
    let dir = TempDir::new("prefs-binary");
    let path = dir.write("ui.toml", b"\xff\xfe\x00 not text at all");
    assert_restored(&path);
}

#[test]
fn a_directory_in_the_place_of_the_file_is_the_defaults_with_a_notice() {
    let dir = TempDir::new("prefs-directory");
    let path = dir.join("ui.toml");
    std::fs::create_dir_all(&path).expect("a directory of that name");
    assert_restored(&path);
}

#[test]
fn a_directory_in_the_place_of_the_file_is_not_replaced_by_a_save() {
    // the documented answer: the window runs on the defaults and says so, and the directory stays
    let dir = TempDir::new("prefs-directory-save");
    let path = dir.join("ui.toml");
    std::fs::create_dir_all(&path).expect("a directory of that name");
    let error = save(&path, &full_prefs()).expect_err("a directory is not a file to replace");
    assert!(
        matches!(error, super::error::DesktopError::Prefs { .. }),
        "{error}"
    );
    assert!(path.is_dir(), "the directory is left as it was");
    assert_restored(&path);
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_is_the_defaults_with_a_notice() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("prefs-denied");
    let path = dir.write("ui.toml", b"wizard_done = true\n");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    if std::fs::read(&path).is_ok() {
        return; // a reader that ignores permissions (root) cannot be refused
    }
    assert_restored(&path);
}

#[test]
fn one_unknown_word_resets_only_its_own_key() {
    let dir = TempDir::new("prefs-one-word");
    let path = dir.write(
        "ui.toml",
        b"wizard_done = true\nlanguage = \"de\"\ntheme = \"sepia\"\nmode = \"expert\"\n",
    );
    let (prefs, notices) = load(&path);
    assert_eq!(
        prefs,
        UiPrefs {
            wizard_done: true,
            language: Language::De,
            mode: UiMode::Expert,
            theme: Theme::System,
            ..UiPrefs::default()
        },
        "a theme word of a newer build must not run the setup wizard again"
    );
    assert!(notices.is_empty(), "a word of a newer build is no alarm");
}

#[test]
fn a_value_of_the_wrong_type_resets_only_its_own_key() {
    let dir = TempDir::new("prefs-wrong-type");
    let path = dir.write(
        "ui.toml",
        b"wizard_done = true\nreduced_motion = \"yes\"\nlanguage = 3\ncontrast = \"high\"\n",
    );
    let (prefs, notices) = load(&path);
    assert_eq!(
        prefs,
        UiPrefs {
            wizard_done: true,
            contrast: Contrast::High,
            ..UiPrefs::default()
        }
    );
    assert!(notices.is_empty());
}

#[test]
fn words_are_read_in_any_case() {
    let dir = TempDir::new("prefs-case");
    let path = dir.write(
        "ui.toml",
        b"language = \"EN\"\ntheme = \"Dark\"\nmode = \" Expert \"\nmodels_view = \"LIST\"\nmodels_sort = \"NEWEST\"\n",
    );
    let (prefs, notices) = load(&path);
    assert_eq!(prefs.language, Language::En);
    assert_eq!(prefs.theme, Theme::Dark);
    assert_eq!(prefs.mode, UiMode::Expert);
    assert_eq!(prefs.models_view, ModelsView::List);
    assert_eq!(prefs.models_sort, ModelsSort::Newest);
    assert!(notices.is_empty());
}

#[test]
fn the_speed_orders_are_kept_and_read_back_and_an_unknown_order_is_the_default() {
    // The two orders by the speed measured on this PC (decode and prompt) are words of the file as
    // `fit` and `newest` are: written by a save, read in any case, and a word a build does not
    // know is the default of the key, with no notice.
    let dir = TempDir::new("prefs-speed-orders");
    for sort in [ModelsSort::Decode, ModelsSort::Prompt] {
        let path = dir.join(format!("{}.toml", sort.word()));
        let prefs = UiPrefs {
            models_sort: sort,
            ..UiPrefs::default()
        };
        save(&path, &prefs).expect("the save");
        let text = std::fs::read_to_string(&path).expect("the file");
        assert!(
            text.contains(&format!("models_sort = \"{}\"", sort.word())),
            "the file says the word: {text}"
        );
        assert_eq!(load(&path).0, prefs, "{sort} came back");
    }
    let shouted = dir.write("shouted.toml", b"models_sort = \" PROMPT \"\n");
    assert_eq!(load(&shouted).0.models_sort, ModelsSort::Prompt);
    let unknown = dir.write("unknown.toml", b"models_sort = \"speed\"\n");
    let (prefs, notices) = load(&unknown);
    assert_eq!(prefs.models_sort, ModelsSort::Recommended);
    assert!(notices.is_empty(), "an unknown word is no notice");
}

#[test]
fn the_words_of_the_preferences_are_one_set() {
    // The file's words, the webview's words, `Display` and `FromStr`: one list, four uses.
    fn parity<T>(values: &[T], kind: &str)
    where
        T: Words + Copy + PartialEq + std::fmt::Debug + std::fmt::Display + serde::Serialize,
        T: std::str::FromStr<Err = super::prefs::WordError>,
    {
        for value in values {
            let word = value.word();
            assert_eq!(value.to_string(), word, "{kind}: Display writes the word");
            assert_eq!(
                word.parse::<T>().expect("the word reads back").word(),
                word,
                "{kind}: FromStr reads the word it wrote"
            );
            assert!(T::WORDS.contains(&word), "{kind}: the word is in the list");
            let json = serde_json::to_string(value).expect("the schema's word");
            let quoted = "\"".to_owned() + word + "\"";
            assert_eq!(json, quoted, "{kind}: serde answers with the word");
        }
    }
    parity(&[Language::Auto, Language::En, Language::De], "language");
    parity(&[Theme::System, Theme::Dark, Theme::Light], "theme");
    parity(&[Contrast::Normal, Contrast::High], "contrast");
    parity(&[UiMode::Simple, UiMode::Expert], "mode");
    parity(&[ModelsView::Cards, ModelsView::List], "models_view");
    parity(
        &[
            ModelsSort::Recommended,
            ModelsSort::Fit,
            ModelsSort::Decode,
            ModelsSort::Prompt,
            ModelsSort::Name,
            ModelsSort::Size,
            ModelsSort::Newest,
            ModelsSort::Oldest,
        ],
        "models_sort",
    );
    assert_eq!(
        ModelsSort::default(),
        ModelsSort::Recommended,
        "a new install orders the models by what runs well here"
    );
    parity(
        &[UiSize::Compact, UiSize::Standard, UiSize::Large],
        "ui_size",
    );
    assert_eq!(
        "nonsense".parse::<Language>().expect_err("a word").kind,
        "Language",
        "a refusal names the preference it is about"
    );
    assert_eq!(
        "enormous".parse::<UiSize>().expect_err("a word").kind,
        "UiSize",
        "a refusal names the preference it is about"
    );
    let json = serde_json::to_string(&full_prefs()).expect("the webview's shape");
    assert!(
        json.contains(r#""language":"de""#)
            && json.contains(r#""models_view":"list""#)
            && json.contains(r#""models_sort":"oldest""#)
            && json.contains(r#""ui_size":"compact""#),
        "the keys of the file are the keys of the schema: {json}"
    );
    assert!(
        !json.contains("reducedMotion"),
        "the file's keys stay snake_case: {json}"
    );
    assert_eq!(
        UiPrefs::path_for(Path::new("/tmp/run/app.toml")),
        PathBuf::from("/tmp/run/ui.toml"),
        "ui.toml is beside app.toml"
    );
}

#[test]
fn the_price_is_read_as_a_float_or_a_whole_number_and_written_back_as_a_float() {
    let dir = TempDir::new("prefs-price");
    let path = dir.write("ui.toml", b"energy_price = 1\nenergy_currency = \"usd\"\n");

    let (prefs, notices) = load(&path);

    assert_eq!(prefs.energy_price.map(PricePerKwh::get), Some(1.0));
    assert_eq!(
        prefs.energy_currency.as_str(),
        "USD",
        "a code in any case, kept in capitals"
    );
    assert!(notices.is_empty());
    save(&path, &prefs).expect("the file is writable");
    let table: toml::Table = std::fs::read_to_string(&path)
        .expect("the file")
        .parse()
        .expect("a TOML file");
    assert_eq!(table["energy_price"].as_float(), Some(1.0));
    assert_eq!(table["energy_currency"].as_str(), Some("USD"));
}

#[test]
fn a_price_that_is_not_a_price_is_the_default_of_its_own_key_only() {
    for bad in [
        "-0.1",
        "10.5",
        "\"cheap\"",
        "true",
        "nan",
        "inf",
        "99999999999",
    ] {
        let dir = TempDir::new("prefs-bad-price");
        let text =
            format!("wizard_done = true\nenergy_price = {bad}\nenergy_currency = \"EURO\"\n");
        let path = dir.write("ui.toml", text.as_bytes());

        let (prefs, notices) = load(&path);

        assert_eq!(
            prefs,
            UiPrefs {
                wizard_done: true,
                ..UiPrefs::default()
            },
            "{bad}: no price, the euro, and the rest of the file read"
        );
        assert!(
            notices.is_empty(),
            "{bad}: a value of the wrong kind is no alarm"
        );
    }
}

#[test]
fn no_price_takes_the_key_out_of_the_file() {
    let dir = TempDir::new("prefs-price-removed");
    let path = dir.write(
        "ui.toml",
        b"energy_price = 0.32\nenergy_currency = \"CHF\"\nfuture = 1\n",
    );
    let (prefs, _) = load(&path);

    save(
        &path,
        &UiPrefs {
            energy_price: None,
            ..prefs
        },
    )
    .expect("the file is writable");

    let table: toml::Table = std::fs::read_to_string(&path)
        .expect("the file")
        .parse()
        .expect("a TOML file");
    assert!(!table.contains_key("energy_price"), "{table:?}");
    assert!(
        !table.contains_key("energy_currency"),
        "a currency with no price is nothing to hand over: {table:?}"
    );
    assert_eq!(
        table["future"].as_integer(),
        Some(1),
        "a key of a newer build stays"
    );
}

#[test]
fn the_webview_cannot_send_a_price_that_is_not_one() {
    for bad in [
        r#"{"energy_price":-1}"#,
        r#"{"energy_price":10.01}"#,
        r#"{"energy_price":"0.3"}"#,
        r#"{"energy_currency":"EU"}"#,
        r#"{"energy_currency":"E5R"}"#,
        r#"{"energy_currency":3}"#,
    ] {
        assert!(serde_json::from_str::<UiPrefs>(bad).is_err(), "{bad}");
    }
    let prefs: UiPrefs =
        serde_json::from_str(r#"{"energy_price":0.32,"energy_currency":"chf"}"#).expect("a price");
    assert_eq!(prefs.energy_price.map(PricePerKwh::get), Some(0.32));
    assert_eq!(
        serde_json::to_value(prefs).expect("wire")["energy_currency"],
        "CHF"
    );
    let free: UiPrefs = serde_json::from_str(r#"{"energy_price":0}"#).expect("free power");
    assert_eq!(free.energy_price.map(PricePerKwh::get), Some(0.0));
    let none: UiPrefs = serde_json::from_str(r#"{"energy_price":null}"#).expect("no price");
    assert_eq!(none.energy_price, None);
}

#[test]
fn the_size_is_a_word_of_three_and_comes_back_as_it_went() {
    let dir = TempDir::new("prefs-size");
    for (word, size) in [
        ("compact", UiSize::Compact),
        ("standard", UiSize::Standard),
        ("large", UiSize::Large),
    ] {
        let path = dir.write("ui.toml", format!("ui_size = \"{word}\"\n").as_bytes());

        let (prefs, notices) = load(&path);
        assert_eq!(prefs.ui_size, size, "{word} reads as its size");
        assert!(notices.is_empty(), "a word of this build is no notice");

        save(&path, &prefs).expect("the file is writable");
        let table: toml::Table = std::fs::read_to_string(&path)
            .expect("the file")
            .parse()
            .expect("a TOML file");
        assert_eq!(
            table["ui_size"].as_str(),
            Some(word),
            "{word} is written back"
        );
    }
}

#[test]
fn a_size_that_is_not_a_word_is_the_default_of_its_own_key_only() {
    let dir = TempDir::new("prefs-size-default");
    let path = dir.write("ui.toml", b"theme = \"dark\"\nui_size = \"enormous\"\n");

    let (prefs, notices) = load(&path);

    assert_eq!(
        prefs.ui_size,
        UiSize::Standard,
        "the size of a window that never chose is the one of today"
    );
    assert_eq!(prefs.theme, Theme::Dark, "the theme of the file stands");
    assert!(notices.is_empty(), "an unknown word is no notice");
    assert_eq!(
        UiPrefs::default().ui_size,
        UiSize::Standard,
        "a file that names no size is the same"
    );
}

#[test]
fn the_size_is_the_zoom_of_the_whole_window() {
    assert_eq!(UiSize::Compact.zoom(), 0.9, "a small laptop's window");
    assert_eq!(
        UiSize::Standard.zoom(),
        1.0,
        "what every window shows today"
    );
    assert_eq!(UiSize::Large.zoom(), 1.25, "a big screen's window");
}

#[test]
fn a_change_of_the_size_is_written_before_the_run_keeps_it() {
    let dir = TempDir::new("prefs-size-change");
    let path = dir.write("ui.toml", b"ui_size = \"standard\"\n");
    let cell = PrefsCell::new(load(&path).0);

    let next = cell
        .change(&path, |current| UiPrefs {
            ui_size: UiSize::Large,
            ..current
        })
        .expect("written");

    assert_eq!(next.ui_size, UiSize::Large);
    assert_eq!(cell.get().ui_size, UiSize::Large, "the run says it too");
    let (read, _) = load(&path);
    assert_eq!(
        read.ui_size,
        UiSize::Large,
        "and the next start reads it back"
    );
}

#[test]
fn the_edges_of_the_price_are_the_dialogs() {
    assert!(PricePerKwh::new(0.0).is_ok());
    assert!(PricePerKwh::new(PricePerKwh::MAX).is_ok());
    assert!(PricePerKwh::new(f64::NAN).is_err());
    assert!(PricePerKwh::new(f64::INFINITY).is_err());
    assert!(PricePerKwh::new(-0.0001).is_err());
    assert!(PricePerKwh::new(PricePerKwh::MAX + 0.0001).is_err());
}

#[test]
fn a_change_waits_for_the_one_before_it_and_works_from_what_that_one_left() {
    let dir = TempDir::new("prefs-turns");
    let path = dir.write(
        "ui.toml",
        b"theme = \"dark\"\nenergy_price = 0.32\nenergy_currency = \"CHF\"\n",
    );
    let cell = Arc::new(PrefsCell::new(load(&path).0));
    let (started, running) = channel();
    let (release, waiting) = channel::<()>();
    let theme = {
        let (cell, path) = (Arc::clone(&cell), path.clone());
        std::thread::spawn(move || {
            cell.change(&path, |current| {
                started.send(()).expect("the test is listening");
                waiting.recv_timeout(PATIENCE).expect("the test lets it go");
                UiPrefs {
                    theme: Theme::Light,
                    ..current
                }
            })
        })
    };
    running
        .recv_timeout(PATIENCE)
        .expect("the first change is under way");

    // The hand-over's removal of the price arrives while the window's write is half done.
    let (finished, forgotten) = channel();
    let forget = {
        let (cell, path) = (Arc::clone(&cell), path.clone());
        std::thread::spawn(move || {
            let result = cell.change(&path, |current| UiPrefs {
                energy_price: None,
                ..current
            });
            finished.send(()).expect("the test is listening");
            result
        })
    };
    // negative assertion: bounded observation window (the second change has to wait its turn)
    assert!(forgotten.recv_timeout(Duration::from_millis(300)).is_err());
    release.send(()).expect("the first change is waiting");

    theme.join().expect("no panic").expect("written");
    forget.join().expect("no panic").expect("written");
    let (read, _) = load(&path);
    assert_eq!(
        read.theme,
        Theme::Light,
        "the theme of the first change is not undone"
    );
    assert_eq!(read.energy_price, None, "the price is out of the file");
    assert_eq!(cell.get(), read, "the file and the run agree");
    let text = std::fs::read_to_string(&path).expect("the file");
    assert!(!text.contains("energy_price"), "{text}");
}

#[test]
fn a_change_that_cannot_be_written_leaves_the_values_as_they_were() {
    let dir = TempDir::new("prefs-turns-failed");
    let path = dir.join("a-directory");
    std::fs::create_dir_all(&path).expect("a directory in the place of the file");
    let cell = PrefsCell::new(UiPrefs::default());

    let result = cell.change(&path, |current| UiPrefs {
        theme: Theme::Light,
        ..current
    });

    assert!(result.is_err());
    assert_eq!(cell.get().theme, Theme::System);
}

#[test]
fn the_session_language_reads_a_locale_as_the_tray_does() {
    use super::prefs::{SessionLanguage, is_german_locale};
    for locale in ["de-DE", "de_DE.UTF-8", "de", "de_AT@euro"] {
        assert_eq!(
            SessionLanguage::of_locale(Some(locale)),
            SessionLanguage::De,
            "{locale}"
        );
        assert!(is_german_locale(Some(locale)));
    }
    for locale in [
        None,
        Some("en-US"),
        Some("C"),
        Some("fr_FR.UTF-8"),
        Some(""),
    ] {
        assert_eq!(
            SessionLanguage::of_locale(locale),
            SessionLanguage::En,
            "{locale:?}"
        );
    }
    // The window reads the words a fixed language preference uses.
    assert_eq!(
        serde_json::to_value(SessionLanguage::De).ok(),
        Some(serde_json::json!("de"))
    );
    assert_eq!(
        serde_json::to_value(SessionLanguage::En).ok(),
        Some(serde_json::json!("en"))
    );
}
