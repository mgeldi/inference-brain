//! The settings file is replaced through a temporary neighbour. That neighbour is born
//! readable by the owner only and takes the file's permissions just before it replaces it, so a
//! settings file kept private is never readable through it.
use super::config::{remove_kwh_price_key, save_comparison_pin_to};
use crate::platform::fs::injection::observe_staged;
use crate::testkit::TempDir;
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::rc::Rc;

fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn the_temporary_file_is_never_wider_than_owner_only_and_the_result_keeps_the_files_mode() {
    for original in [0o600, 0o640, 0o644] {
        let temp = TempDir::new("tui-cfg-staging-mode");
        let file = temp.write(
            "tui.toml",
            "[cost]\nkwh_price_eur = 0.2\n\n[colors]\nmode = \"mono\"\n",
        );
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(original)).unwrap();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let observer = {
            let seen = Rc::clone(&seen);
            observe_staged(move |staged| seen.borrow_mut().push(mode_of(staged)))
        };

        remove_kwh_price_key(&file).unwrap();
        drop(observer);

        assert_eq!(
            *seen.borrow(),
            [0o600],
            "the temporary file of a {original:o} settings file"
        );
        assert_eq!(mode_of(&file), original);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("kwh_price_eur"), "{text}");
        assert!(text.contains("mode"), "the other settings stay: {text}");
    }
}

#[test]
fn a_settings_file_that_holds_only_the_price_is_left_empty_and_kept() {
    let temp = TempDir::new("tui-cfg-staging-new");
    let file = temp.join("inference-brain/tui.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "[cost]\nkwh_price_eur = 0.2\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();

    remove_kwh_price_key(&file).unwrap();

    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("kwh_price_eur"), "{text}");
    assert_eq!(mode_of(&file), 0o600);
}

#[test]
fn a_new_settings_file_is_owner_only() {
    let temp = TempDir::new("tui-cfg-staging-new");
    let file = temp.join("inference-brain/tui.toml");

    save_comparison_pin_to(&file, true).unwrap();

    assert_eq!(mode_of(&file), 0o600);
}

#[test]
fn a_missing_settings_file_is_no_failure() {
    let temp = TempDir::new("tui-cfg-staging-missing");
    let file = temp.join("inference-brain/tui.toml");

    remove_kwh_price_key(&file).unwrap();

    assert!(!file.exists(), "no key, no file");
}
