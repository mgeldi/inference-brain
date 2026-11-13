//! The settings file: where it is looked for, what a price line may say, what the price field
//! accepts, how a price is written back, and the `[colors]` table (read, written, and round
//! tripped).

use super::colors::{ColorChoice, ColorSettings, ModeChoice, Slot};
use super::config::{
    PriceInput, config_path, config_path_from, format_price, load_colors_from,
    load_comparison_pin_from, load_kwh_price_from, parse_colors, parse_comparison_pin,
    parse_kwh_price, parse_price_input, remove_kwh_price_key, save_colors_to,
    save_comparison_pin_to,
};
use super::theme::Family;
use crate::testkit::TempDir;
use std::ffi::OsString;
use std::path::PathBuf;

fn os(text: &str) -> Option<OsString> {
    Some(OsString::from(text))
}

// ---- where -----------------------------------------------------------------------------------

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: a Unix-rooted path such as /xdg is not absolute on Windows, so XDG_CONFIG_HOME is ignored"
)]
fn the_file_is_under_xdg_config_home_when_that_is_set() {
    assert_eq!(
        config_path_from(os("/xdg"), os("/home/me")),
        Some(PathBuf::from("/xdg/inference-brain/tui.toml"))
    );
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: a Unix-rooted path such as /xdg is not absolute on Windows, so XDG_CONFIG_HOME is ignored"
)]
fn the_file_falls_back_to_dot_config_in_the_home() {
    let expected = Some(PathBuf::from("/home/me/.config/inference-brain/tui.toml"));
    assert_eq!(config_path_from(None, os("/home/me")), expected);
    // An empty or relative XDG_CONFIG_HOME does not count.
    assert_eq!(config_path_from(os(""), os("/home/me")), expected);
    assert_eq!(
        config_path_from(os("relative/dir"), os("/home/me")),
        expected
    );
}

#[test]
fn no_usable_directory_means_no_path() {
    assert_eq!(config_path_from(None, None), None);
    assert_eq!(config_path_from(os(""), os("")), None);
    assert_eq!(config_path_from(None, os("relative")), None);
}

/// The unseamed resolver looks in the person's own configuration directory, so a test process is
/// refused it, as every other resolver of a person's own place is (rule 16).
#[test]
#[should_panic = "a test reached the person's real dashboard settings file"]
fn a_test_process_is_refused_the_dashboard_settings_file() {
    let _ = config_path();
}

#[test]
fn comparison_pin_defaults_false_and_only_accepts_a_boolean() {
    for text in [
        "",
        "not TOML [[[",
        "[view]\n",
        "view = 1",
        "[view]\ncomparison_pinned = \"true\"",
        "[view]\ncomparison_pinned = 1",
    ] {
        assert!(!parse_comparison_pin(text), "{text}");
    }
    assert!(parse_comparison_pin("[view]\ncomparison_pinned = true"));
    assert!(!parse_comparison_pin("[view]\ncomparison_pinned = false"));
    let temp = TempDir::new("tui-cfg-pin-default");
    let dir = temp.path();
    assert!(!load_comparison_pin_from(&dir.join("absent.toml")));
    assert!(!load_comparison_pin_from(dir));
}

#[test]
fn comparison_pin_roundtrips_preserving_price_colors_and_unknown_settings() {
    let temp = TempDir::new("tui-cfg-pin-roundtrip");
    let dir = temp.path();
    let path = dir.join("nested").join("tui.toml");
    save_comparison_pin_to(&path, true).unwrap();
    assert!(load_comparison_pin_from(&path));
    std::fs::write(&path, "title = \"mine\"\n[cost]\nkwh_price_eur = 0.32\ncurrency = \"eur\"\n[colors]\nmode = \"accent\"\naccent = \"teal\"\n[view]\ncomparison_pinned = true\nother_view_setting = 5\n[unknown]\nkeep = true\n").unwrap();
    for pinned in [false, true] {
        save_comparison_pin_to(&path, pinned).unwrap();
        assert_eq!(load_comparison_pin_from(&path), pinned);
        assert_eq!(load_kwh_price_from(&path), Some(0.32));
        let colors = load_colors_from(&path).0;
        assert_eq!(colors.mode, ModeChoice::Accent);
        assert_eq!(
            colors.choice(Slot::Accent),
            ColorChoice::parse("teal").unwrap()
        );
        let table = std::fs::read_to_string(&path)
            .unwrap()
            .parse::<toml::Table>()
            .unwrap();
        assert_eq!(table["view"]["other_view_setting"].as_integer(), Some(5));
        assert_eq!(table["unknown"]["keep"].as_bool(), Some(true));
        assert_eq!(table["cost"]["currency"].as_str(), Some("eur"));
        assert_eq!(table["title"].as_str(), Some("mine"));
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }
    // The price is legacy now: taking it away keeps the pin and the colours.
    remove_kwh_price_key(&path).unwrap();
    assert_eq!(load_kwh_price_from(&path), None);
    save_colors_to(&path, &ColorSettings::default()).unwrap();
    assert!(load_comparison_pin_from(&path));
}

#[test]
fn comparison_pin_save_errors_preserve_the_existing_file() {
    let temp = TempDir::new("tui-cfg-pin-errors");
    let dir = temp.path();
    let path = dir.join("tui.toml");
    let contents = "[view\nmy unfinished settings";
    std::fs::write(&path, contents).unwrap();
    assert!(
        save_comparison_pin_to(&path, true)
            .unwrap_err()
            .to_string()
            .contains("not valid TOML")
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
    let blocked = path.join("child.toml");
    assert!(save_comparison_pin_to(&blocked, true).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn comparison_pin_atomic_write_failure_keeps_the_previous_settings() {
    use std::os::unix::fs::PermissionsExt;
    /// Gives the directory its permissions back, so that it can be removed after a panic too.
    struct Writable(PathBuf);
    impl Drop for Writable {
        fn drop(&mut self) {
            // best effort: the directory is removed next; a failure here only leaks a test file.
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        }
    }
    let temp = TempDir::new("tui-cfg-pin-atomic-error");
    let dir = temp.path();
    let path = dir.join("tui.toml");
    let contents = "[cost]\nkwh_price_eur = 0.32\n[view]\ncomparison_pinned = false\n";
    std::fs::write(&path, contents).unwrap();
    // No new file can be made in a directory that is not writable, so the write fails before
    // anything is replaced. The original settings must remain intact.
    let _restore = Writable(dir.to_path_buf());
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    if std::fs::write(dir.join("probe"), b"").is_ok() {
        return; // permission bits do not bind this user (root), so the failure cannot be made
    }
    assert!(save_comparison_pin_to(&path, true).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
    assert!(!load_comparison_pin_from(&path));
    assert_eq!(load_kwh_price_from(&path), Some(0.32));
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
}

// ---- what ------------------------------------------------------------------------------------

#[test]
fn a_float_price_is_read() {
    assert_eq!(
        parse_kwh_price("[cost]\nkwh_price_eur = 0.32\n"),
        Some(0.32)
    );
    assert_eq!(parse_kwh_price("[cost]\nkwh_price_eur = 0.0\n"), Some(0.0));
}

#[test]
fn an_integer_price_is_read_as_a_float() {
    assert_eq!(parse_kwh_price("[cost]\nkwh_price_eur = 1\n"), Some(1.0));
    assert_eq!(parse_kwh_price("[cost]\nkwh_price_eur = 0\n"), Some(0.0));
}

#[test]
fn the_price_may_sit_among_other_settings() {
    let text = "title = \"x\"\n[other]\nkwh_price_eur = 9.0\n[cost]\ncurrency = \"eur\"\nkwh_price_eur = 0.25\n";
    assert_eq!(parse_kwh_price(text), Some(0.25));
}

#[test]
fn anything_else_is_no_price() {
    for text in [
        "",
        "not toml at all [[[",
        "[cost]\n",
        "[cost]\nkwh_price_eur = \"0.32\"\n",
        "[cost]\nkwh_price_eur = true\n",
        "[cost]\nkwh_price_eur = -0.1\n",
        "[cost]\nkwh_price_eur = nan\n",
        "[cost]\nkwh_price_eur = inf\n",
        "[cost]\nkwh_price_eur = [0.3]\n",
        "kwh_price_eur = 0.32\n",
        "cost = 3\n",
        "[cost]\nkwh_price_eur = 0.32\n[cost]\n",
    ] {
        assert_eq!(parse_kwh_price(text), None, "{text:?}");
    }
}

#[test]
fn loading_reads_the_file_and_never_errors() {
    let temp = TempDir::new("tui-cfg-load");
    let dir = temp.path();
    let file = dir.join("tui.toml");
    assert_eq!(load_kwh_price_from(&file), None, "a missing file");

    std::fs::write(&file, "[cost]\nkwh_price_eur = 0.3\n").unwrap();
    assert_eq!(load_kwh_price_from(&file), Some(0.3));

    std::fs::write(&file, "[cost\nbroken").unwrap();
    assert_eq!(load_kwh_price_from(&file), None, "an invalid file");

    std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(load_kwh_price_from(&file), None, "not even text");

    // A directory where the file should be is unreadable, not a crash.
    let unreadable = dir.join("dir.toml");
    std::fs::create_dir(&unreadable).unwrap();
    assert_eq!(load_kwh_price_from(&unreadable), None);
}

// ---- the price field ---------------------------------------------------------------------------

#[test]
fn the_price_field_reads_a_comma_or_a_point() {
    assert_eq!(parse_price_input("0,32"), PriceInput::Price(0.32));
    assert_eq!(parse_price_input("0.32"), PriceInput::Price(0.32));
    assert_eq!(parse_price_input("  0,32 "), PriceInput::Price(0.32));
    assert_eq!(parse_price_input("1"), PriceInput::Price(1.0));
    assert_eq!(parse_price_input("0"), PriceInput::Price(0.0));
    assert_eq!(parse_price_input(".5"), PriceInput::Price(0.5));
    assert_eq!(parse_price_input("5."), PriceInput::Price(5.0));
    assert_eq!(parse_price_input("12,5"), PriceInput::Price(12.5));
}

#[test]
fn an_empty_field_clears_the_price() {
    assert_eq!(parse_price_input(""), PriceInput::Clear);
    assert_eq!(parse_price_input("   "), PriceInput::Clear);
}

#[test]
fn anything_that_is_not_digits_and_one_separator_is_not_a_price() {
    for text in [
        "abc", ",", ".", "0,3,2", "0.3.2", "0.3,2", "-1", "+1", "1e3", "inf", "NaN", "0,32 €",
        "1 000", "١٢", "0x10", "--", "1_0",
    ] {
        assert_eq!(parse_price_input(text), PriceInput::Invalid, "{text:?}");
    }
}

#[test]
fn a_price_is_written_with_at_least_two_decimals() {
    for (price, text) in [
        (0.32, "0.32"),
        (0.3, "0.30"),
        (0.325, "0.325"),
        (0.0, "0.00"),
        (1.0, "1.00"),
        (12.5, "12.50"),
        (100.0, "100.00"),
        (0.12345, "0.1235"),
    ] {
        assert_eq!(format_price(price), text, "{price}");
        // What the field shows reads back as the same price.
        let PriceInput::Price(back) = parse_price_input(&format_price(price)) else {
            panic!("{price}");
        };
        assert!((back - price).abs() < 1e-3);
    }
}

// ---- removing the legacy price key -----------------------------------------------------------------

#[test]
fn removing_the_price_key_keeps_the_rest_and_leaves_no_temporary_file() {
    let temp = TempDir::new("tui-cfg-remove");
    let dir = temp.path();
    let file = dir.join("nested").join("inference-brain").join("tui.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        "title = \"mine\"\n[cost]\nkwh_price_eur = 0.32\ncurrency = \"eur\"\n[view]\ncomparison_pinned = true\n",
    )
    .unwrap();
    remove_kwh_price_key(&file).unwrap();
    assert_eq!(load_kwh_price_from(&file), None);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("[cost]") && text.contains("currency = \"eur\""),
        "a cost table with other keys stays: {text}"
    );
    assert!(text.contains("comparison_pinned"), "{text}");
    // No temporary file is left beside it.
    let leftovers: Vec<_> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(leftovers, [OsString::from("tui.toml")]);
}

#[test]
fn removing_the_only_setting_leaves_an_empty_file() {
    let temp = TempDir::new("tui-cfg-remove-only");
    let dir = temp.path();
    let file = dir.join("tui.toml");
    std::fs::write(&file, "[cost]\nkwh_price_eur = 0.25\n").unwrap();
    remove_kwh_price_key(&file).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
    assert_eq!(load_kwh_price_from(&file), None);
}

#[test]
fn a_file_without_the_key_is_left_alone_with_its_comments() {
    let temp = TempDir::new("tui-cfg-remove-nothing");
    let dir = temp.path();
    let nested = dir.join("inference-brain").join("tui.toml");
    remove_kwh_price_key(&nested).unwrap();
    assert!(
        !nested.exists() && !nested.parent().unwrap().exists(),
        "no key, no file"
    );
    // A file that holds no price keeps its look, comments included.
    let file = dir.join("tui.toml");
    let notes = "# my notes\ncost = 3\n[colors]\n# a comment\nmode = \"mono\"\n";
    std::fs::write(&file, notes).unwrap();
    remove_kwh_price_key(&file).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        notes,
        "no rewrite for nothing"
    );
}

#[test]
fn a_file_that_is_not_toml_is_left_alone() {
    let temp = TempDir::new("tui-cfg-remove-broken");
    let dir = temp.path();
    let file = dir.join("tui.toml");
    std::fs::write(&file, "[cost\nmy notes, not toml").unwrap();
    remove_kwh_price_key(&file).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[cost\nmy notes, not toml"
    );
}

#[test]
fn removal_rewrites_the_file_from_its_parsed_form() {
    // Comments and the order of keys are not kept (the doc comments on `edit_settings_file`
    // say so); every other setting is.
    let temp = TempDir::new("tui-cfg-remove-rewrite");
    let dir = temp.path();
    let file = dir.join("tui.toml");
    std::fs::write(
        &file,
        "# my notes\nzeta = 1\nalpha = 2\n\n[cost]\n# the price\nkwh_price_eur = 0.2\n",
    )
    .unwrap();
    remove_kwh_price_key(&file).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains('#'), "{text}");
    assert!(
        text.find("alpha").unwrap() < text.find("zeta").unwrap(),
        "{text}"
    );
    assert!(
        text.contains("zeta = 1") && text.contains("alpha = 2"),
        "{text}"
    );
    assert!(!text.contains("[cost]"), "an emptied [cost] goes: {text}");
    assert_eq!(load_kwh_price_from(&file), None);
}

#[cfg(unix)]
#[test]
fn removing_through_a_symlink_replaces_its_target_and_keeps_the_link() {
    use std::os::unix::fs::symlink;
    let temp = TempDir::new("tui-cfg-remove-link");
    let dir = temp.path();
    let target_dir = dir.join("dotfiles");
    std::fs::create_dir_all(&target_dir).unwrap();
    let target = target_dir.join("tui.toml");
    std::fs::write(&target, "other = 1\n[cost]\nkwh_price_eur = 0.32\n").unwrap();
    let link = dir.join("tui.toml");
    symlink(&target, &link).unwrap();
    remove_kwh_price_key(&link).unwrap();
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link is still a link"
    );
    let text = std::fs::read_to_string(&target).unwrap();
    assert!(
        text.contains("other = 1") && !text.contains("kwh_price_eur"),
        "{text}"
    );
    assert_eq!(load_kwh_price_from(&link), None);
}

#[cfg(unix)]
#[test]
fn saving_colours_through_a_symlink_replaces_its_target_and_keeps_the_link() {
    use std::os::unix::fs::symlink;
    let temp = TempDir::new("tui-cfg-save-link");
    let dir = temp.path();
    let target_dir = dir.join("dotfiles");
    std::fs::create_dir_all(&target_dir).unwrap();
    let target = target_dir.join("tui.toml");
    std::fs::write(&target, "other = 1\n").unwrap();
    let link = dir.join("tui.toml");
    symlink(&target, &link).unwrap();
    save_colors_to(&link, &chosen(Slot::Accent, "#ff5fd7")).expect("saved");
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link is still a link"
    );
    let text = std::fs::read_to_string(&target).unwrap();
    assert!(
        text.contains("other = 1") && text.contains("accent = \"#ff5fd7\""),
        "{text}"
    );
    let (colors, _) = load_colors_from(&link);
    assert_eq!(
        colors.choice(Slot::Accent),
        ColorChoice::Rgb((0xff, 0x5f, 0xd7))
    );

    // A link through a chain, and one to a file that is not there yet.
    let second = dir.join("second.toml");
    symlink(&link, &second).unwrap();
    save_colors_to(
        &second,
        &chosen(Slot::Family(Family::Speed), "bright-magenta"),
    )
    .expect("saved");
    let (colors, _) = load_colors_from(&target);
    assert_eq!(
        colors.choice(Slot::Family(Family::Speed)),
        ColorChoice::Palette(13)
    );
    let dangling = dir.join("dangling.toml");
    let missing = target_dir.join("new.toml");
    symlink("dotfiles/new.toml", &dangling).unwrap();
    save_colors_to(&dangling, &chosen(Slot::Family(Family::Time), "red")).expect("saved");
    assert!(
        std::fs::symlink_metadata(&dangling)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let (colors, _) = load_colors_from(&missing);
    assert_eq!(
        colors.choice(Slot::Family(Family::Time)),
        ColorChoice::Palette(1)
    );
}

#[cfg(unix)]
#[test]
fn removing_keeps_the_files_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("tui-cfg-remove-mode");
    let dir = temp.path();
    let file = dir.join("tui.toml");
    std::fs::write(&file, "[cost]\nkwh_price_eur = 0.2\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    remove_kwh_price_key(&file).unwrap();
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert_eq!(load_kwh_price_from(&file), None);
}

// ---- colours ---------------------------------------------------------------------------------

fn chosen(slot: Slot, text: &str) -> ColorSettings {
    let mut colors = ColorSettings::default();
    colors.set(slot, ColorChoice::parse(text).expect("a colour"));
    colors
}

#[test]
fn every_kind_of_colour_value_is_read() {
    let text = r##"
[colors]
mode = "Accent"
accent = "#FF5FD7"
speed = "magenta"
time = "bright-cyan"
cache = "13"
tokens = 9
energy = "hot pink"
gpu = "auto"
"##;
    let (colors, notice) = parse_colors(text);
    assert_eq!(notice, None);
    assert_eq!(colors.mode, ModeChoice::Accent);
    assert_eq!(
        colors.choice(Slot::Accent),
        ColorChoice::Rgb((0xff, 0x5f, 0xd7))
    );
    let family = |family| colors.choice(Slot::Family(family));
    assert_eq!(family(Family::Speed), ColorChoice::Palette(5));
    assert_eq!(family(Family::Time), ColorChoice::Palette(14));
    assert_eq!(family(Family::Cache), ColorChoice::Palette(13));
    assert_eq!(
        family(Family::Tokens),
        ColorChoice::Palette(9),
        "an integer"
    );
    assert_eq!(
        family(Family::Energy),
        ColorChoice::Rgb((0xff, 0x5f, 0xd7)),
        "a vivid name of the pop-up"
    );
    assert_eq!(family(Family::Gpu), ColorChoice::Auto);
}

#[test]
fn no_colors_table_means_everything_is_automatic() {
    for text in ["", "[cost]\nkwh_price_eur = 0.3\n", "[colors]\n"] {
        assert_eq!(
            parse_colors(text),
            (ColorSettings::default(), None),
            "{text:?}"
        );
    }
}

#[test]
fn a_value_that_is_no_colour_is_ignored_with_a_notice_and_the_rest_is_kept() {
    let text = r##"
[colors]
mode = "rainbow"
accent = "#12345"
speed = "teal"
time = "nonsense"
cache = 300
tokens = true
shine = "#ffffff"
gpu = "#00ff00"
"##;
    let (colors, notice) = parse_colors(text);
    let notice = notice.expect("a notice");
    for ignored in ["mode", "accent", "time", "cache", "tokens", "shine"] {
        assert!(notice.contains(ignored), "{ignored} not in {notice}");
    }
    assert!(!notice.contains("gpu"), "{notice}");
    assert!(!notice.contains('\n'), "one line");
    assert_eq!(colors.mode, ModeChoice::Auto);
    assert_eq!(colors.choice(Slot::Accent), ColorChoice::Auto);
    assert_eq!(
        colors.choice(Slot::Family(Family::Speed)),
        ColorChoice::Rgb((0, 0xd7, 0xaf)),
        "teal is one of the pop-up's names"
    );
    assert_eq!(
        colors.choice(Slot::Family(Family::Gpu)),
        ColorChoice::Rgb((0, 0xff, 0))
    );
}

#[test]
fn a_file_that_is_not_toml_and_a_colors_that_is_not_a_table_never_crash() {
    let (colors, notice) = parse_colors("[colors\naccent = ");
    assert_eq!(colors, ColorSettings::default());
    assert!(notice.expect("a notice").contains("not valid TOML"));
    let (colors, notice) = parse_colors("colors = 3\n");
    assert_eq!(colors, ColorSettings::default());
    assert!(notice.expect("a notice").contains("colors"));
}

#[test]
fn a_missing_file_has_no_colours_and_no_notice() {
    let temp = TempDir::new("tui-cfg-colors-missing");
    let dir = temp.path();
    assert_eq!(
        load_colors_from(&dir.join("tui.toml")),
        (ColorSettings::default(), None)
    );
}

#[test]
fn colours_round_trip_through_the_file_and_automatic_ones_are_not_written() {
    let temp = TempDir::new("tui-cfg-colors-roundtrip");
    let dir = temp.path();
    let path = dir.join("inference-brain").join("tui.toml");
    let mut colors = ColorSettings::default();
    colors.mode = ModeChoice::Semantic;
    colors.set(Slot::Accent, ColorChoice::Rgb((0xff, 0x5f, 0xd7)));
    colors.set(Slot::Family(Family::Speed), ColorChoice::Palette(13));
    colors.set(Slot::Family(Family::Time), ColorChoice::Palette(5));
    colors.set(Slot::Family(Family::Gpu), ColorChoice::Palette(200));
    save_colors_to(&path, &colors).expect("saved");
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("accent = \"#ff5fd7\""), "{written}");
    assert!(written.contains("speed = \"bright-magenta\""), "{written}");
    assert!(written.contains("time = \"magenta\""), "{written}");
    assert!(written.contains("gpu = \"200\""), "{written}");
    assert!(written.contains("mode = \"semantic\""), "{written}");
    assert!(
        !written.contains("cache") && !written.contains("tokens"),
        "{written}"
    );
    assert_eq!(load_colors_from(&path), (colors.clone(), None));

    // All automatic again: the table goes, and the file stays valid.
    save_colors_to(&path, &ColorSettings::default()).expect("saved");
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(!written.contains("colors"), "{written}");
    assert_eq!(load_colors_from(&path), (ColorSettings::default(), None));
}

#[test]
fn saving_colours_keeps_the_price_and_unknown_keys_and_the_price_keeps_the_colours() {
    let temp = TempDir::new("tui-cfg-colors-neighbours");
    let dir = temp.path();
    let path = dir.join("tui.toml");
    std::fs::write(
        &path,
        "[cost]\nkwh_price_eur = 0.32\n\n[colors]\nshine = \"x\"\naccent = \"red\"\n\n[other]\nkept = 1\n",
    )
    .unwrap();
    save_colors_to(&path, &chosen(Slot::Family(Family::Cache), "#00ff00")).expect("saved");
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("kwh_price_eur = 0.32"), "{written}");
    assert!(
        written.contains("shine = \"x\""),
        "an unknown key stays: {written}"
    );
    assert!(written.contains("kept = 1"), "{written}");
    assert!(
        !written.contains("accent"),
        "the old accent was replaced: {written}"
    );
    assert!(written.contains("cache = \"#00ff00\""), "{written}");
    assert_eq!(load_kwh_price_from(&path), Some(0.32));

    // And the price taken away afterwards leaves the colours alone.
    remove_kwh_price_key(&path).unwrap();
    let (colors, _) = load_colors_from(&path);
    assert_eq!(
        colors.choice(Slot::Family(Family::Cache)),
        ColorChoice::Rgb((0, 0xff, 0))
    );
    assert_eq!(load_kwh_price_from(&path), None);
}

#[test]
fn automatic_colours_need_no_file_and_a_broken_file_is_left_alone() {
    let temp = TempDir::new("tui-cfg-colors-nofile");
    let dir = temp.path();
    let path = dir.join("inference-brain").join("tui.toml");
    save_colors_to(&path, &ColorSettings::default()).expect("nothing to write is fine");
    assert!(!path.exists(), "no file for nothing");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "this is = = not toml").unwrap();
    let error = save_colors_to(&path, &chosen(Slot::Accent, "teal"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("not valid TOML"), "{error}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "this is = = not toml",
        "the owner's own edits are not overwritten"
    );
}

#[test]
fn colour_values_read_and_write_in_the_same_form() {
    for text in ["auto", "black", "bright-white", "#ff5fd7", "17"] {
        let choice = ColorChoice::parse(text).expect(text);
        assert_eq!(choice.text(), text);
    }
    // Case, blanks and the words of the pop-up are read too.
    assert_eq!(
        ColorChoice::parse("  Bright Magenta "),
        Some(ColorChoice::Palette(13))
    );
    assert_eq!(
        ColorChoice::parse("bright_cyan"),
        Some(ColorChoice::Palette(14))
    );
    for bad in ["", "#", "#fff", "#gggggg", "256", "-1", "ff5fd7", "blurple"] {
        assert_eq!(ColorChoice::parse(bad), None, "{bad:?}");
    }
}
