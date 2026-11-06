//! The helpers the prune, capture and staging code was split into.
use super::*;
use crate::testkit::TempDir;

#[test]
fn a_crashed_metadata_write_is_told_from_the_files_beside_it() {
    for temporary in [
        "m.state.json.tmp",
        "m.state.json.tmp-123-4",
        "m.state.json.tmp-1",
    ] {
        assert!(is_metadata_temporary(temporary), "{temporary}");
    }
    for kept in [
        "m.state.json",
        "m.state",
        "m.state.json.tmp-",
        "m.state.json.tmp-12x-4",
        "m.state.json.tmp--4",
        "m.state.json.tmp-1-",
    ] {
        assert!(!is_metadata_temporary(kept), "{kept}");
    }
}

#[test]
fn scanning_groups_the_files_of_a_key_and_sweeps_metadata_temporaries() {
    let temp = TempDir::new("scan-entries");
    let dir = temp.path();
    for name in [
        "a.state",
        "a.state.json",
        "a.state.ckpt",
        "b.state.json",
        "crashed.state.json.tmp-9-9",
        "unrelated.txt",
    ] {
        fs::write(dir.join(name), b"x").unwrap();
    }
    let entries = scan_entries(dir).unwrap();
    let keys: Vec<_> = entries.keys().map(String::as_str).collect();
    assert_eq!(keys, ["a", "b"]);
    assert_eq!(entries["a"].len(), 3);
    assert_eq!(entries["b"].len(), 1);
    assert!(!dir.join("crashed.state.json.tmp-9-9").exists());
    assert!(dir.join("unrelated.txt").exists());
}

#[test]
fn a_group_totals_regular_files_drops_anything_else_and_dates_itself_by_its_state() {
    let temp = TempDir::new("entry-group");
    let dir = temp.path();
    let state = dir.join("k.state");
    let meta = dir.join("k.state.json");
    let intruder = dir.join("k.state.ckpt");
    fs::write(&state, [0; 10]).unwrap();
    fs::write(&meta, [0; 5]).unwrap();
    std::os::unix::fs::symlink(&meta, &intruder).unwrap();
    let missing = dir.join("gone.state");
    let group =
        EntryGroup::measure(vec![state.clone(), meta.clone(), intruder.clone(), missing]).unwrap();
    assert_eq!(group.bytes, 15);
    assert!(group.has_state);
    assert_eq!(group.paths, [state.clone(), meta]);
    assert!(
        !intruder.exists(),
        "a directory in a cache entry is removed"
    );
    assert_eq!(
        group.modified,
        fs::metadata(&state).unwrap().modified().unwrap()
    );
}

#[test]
fn a_group_without_a_state_file_has_none_to_keep() {
    let temp = TempDir::new("entry-group-orphan");
    let meta = temp.path().join("k.state.json");
    fs::write(&meta, [0; 3]).unwrap();
    let group = EntryGroup::measure(vec![meta]).unwrap();
    assert!(!group.has_state);
    assert_eq!(group.modified, UNIX_EPOCH);
}

#[cfg(unix)]
#[test]
fn the_last_value_of_an_option_decides_and_a_bare_flag_resets_it() {
    let args = |parts: &[&str]| {
        parts
            .iter()
            .map(|part| part.to_string())
            .collect::<Vec<_>>()
    };
    use super::staging::last_option;
    assert_eq!(
        last_option(&args(&["--kv", "int8"]), "--kv").as_deref(),
        Some("int8")
    );
    assert_eq!(
        last_option(&args(&["--kv=int8", "--kv=fp"]), "--kv").as_deref(),
        Some("fp")
    );
    assert_eq!(last_option(&args(&["--kv", "int8", "--kv"]), "--kv"), None);
    assert_eq!(last_option(&args(&["--spec", "4"]), "--kv"), None);
    // A value that looks like the option is the value, not another occurrence.
    assert_eq!(
        last_option(&args(&["--kv", "--kv=fp"]), "--kv").as_deref(),
        Some("--kv=fp")
    );
}
