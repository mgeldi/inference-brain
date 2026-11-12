//! The wrappers against the real Credential Manager of the Windows user running the tests. Every
//! test uses a name of its own and removes it again. The three answers of `read` (N-1) are what
//! these pin: a value, the store's own `ERROR_NOT_FOUND` as `Ok(None)`, and every other refusal
//! as `Err`.
use super::*;

/// The names of this module's test credentials, prefix and all: `platform-test-<label>-<pid>`.
const SCRATCH_PREFIX: &str = "platform-test-";

/// One test at a time in the store: an enumeration, a write and a read of other names at the same
/// moment answered a read right after its write with "there is none", so the tests of this
/// module take turns.
static STORE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A credential name no other test or user shares, removed when the guard goes; it holds the store
/// for its test while it lives.
struct Scratch(
    String,
    #[expect(dead_code, reason = "held for the turn")] std::sync::MutexGuard<'static, ()>,
);

impl Scratch {
    fn new(label: &str) -> Self {
        use crate::sync::LockExt;
        let turn = STORE.lock_recover();
        static SWEPT: std::sync::Once = std::sync::Once::new();
        SWEPT.call_once(sweep_leftovers);
        let name = format!("{SCRATCH_PREFIX}{label}-{}", std::process::id());
        delete(&name).unwrap();
        Self(name, turn)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A removal that fails is said, not swallowed: the name stays in the person's store.
        if let Err(error) = delete(&self.0) {
            eprintln!("the test credential {} was not removed: {error}", self.0);
        }
    }
}

/// The scratch credentials earlier runs left in the store of the person running the tests: a run
/// that was killed (a timeout, Ctrl-C, a closed terminal) never reaches `Drop`, and the process id
/// in a name is not used again, so each such run left its names for good. Once per test process,
/// every scratch name of a process that is gone is removed. A process whose start time the system
/// reads runs, and its names stay: two test binaries at once (the default and the headless build,
/// or two checkouts sharing a target directory) must not delete each other's credential between
/// its write and its read. Where the system refuses to say (a sandboxed shell answers "access
/// denied" for a process that is gone), the name counts as a leftover, or every leftover would
/// look alive and stay.
fn sweep_leftovers() {
    let running =
        |pid: u32| crate::platform::process::try_birth(crate::units::Pid::from(pid)).is_ok();
    for name in scratch_names() {
        if is_leftover(&name, std::process::id(), running)
            && let Err(error) = delete(&name)
        {
            eprintln!("the leftover test credential {name} was not removed: {error}");
        }
    }
}

/// Whether the scratch credential `name` (`platform-test-<label>-<pid>`) is a leftover: a name of
/// a process other than `own` that `running` does not find. A name with no process id is one.
fn is_leftover(name: &str, own: u32, running: impl Fn(u32) -> bool) -> bool {
    name.rsplit_once('-')
        .and_then(|(_, pid)| pid.parse::<u32>().ok())
        .is_none_or(|pid| pid != own && !running(pid))
}

#[test]
fn the_sweep_removes_only_the_names_of_processes_that_are_gone() {
    let running = |pid: u32| pid == 200;
    assert!(
        !is_leftover("platform-test-read-100", 100, running),
        "our own"
    );
    assert!(
        !is_leftover("platform-test-read-200", 100, running),
        "a test process that still runs"
    );
    assert!(is_leftover("platform-test-read-300", 100, running), "gone");
    assert!(
        is_leftover("platform-test-read-", 100, running),
        "no process id"
    );
}

/// The names (without the product's `InferenceBrain/` prefix) of the scratch credentials in the
/// store, read with `CredEnumerateW` and its filter; none when the store has none or refuses.
fn scratch_names() -> Vec<String> {
    use windows_sys::Win32::Security::Credentials::CredEnumerateW;
    let filter: Vec<u16> = format!("InferenceBrain/{SCRATCH_PREFIX}*")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut count = 0_u32;
    let mut records: *mut *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `filter` is NUL-terminated and outlives the call; on success the call stores in
    // `records` an array of `count` records it allocated, which `CredFree` releases below.
    if unsafe { CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut records) } == 0
        || records.is_null()
    {
        return Vec::new();
    }
    let length = usize::try_from(count).unwrap_or(0);
    // SAFETY: `records` points at `count` record pointers, valid until the `CredFree` below.
    let pointers = unsafe { std::slice::from_raw_parts(records, length) };
    let names = pointers
        .iter()
        .filter_map(|record| {
            // SAFETY: each pointer of the array is a live record of the same allocation.
            let target = unsafe { (**record).TargetName };
            // SAFETY: a record's target is a NUL-terminated UTF-16 string of the same allocation.
            let text = unsafe { wide_text(target) };
            text.strip_prefix("InferenceBrain/").map(str::to_owned)
        })
        .collect();
    // SAFETY: `records` came from `CredEnumerateW`, which asks for `CredFree`; this is its only release.
    unsafe { CredFree(records.cast()) };
    names
}

/// The text of a NUL-terminated UTF-16 string.
///
/// # Safety
///
/// `text` is null or points at a NUL-terminated UTF-16 string that stays valid for the call.
unsafe fn wide_text(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    let mut length = 0;
    // SAFETY: the string is NUL-terminated (the caller's promise), so every unit up to the NUL is readable.
    while unsafe { *text.add(length) } != 0 {
        length += 1;
    }
    // SAFETY: the `length` units before the NUL were just read.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) })
}

#[test]
fn a_scratch_credential_a_killed_run_left_is_removed_by_the_next_run() {
    // The name a run whose process has ended left: the id of a child that has exited.
    let mut child = std::process::Command::new("cmd.exe")
        .args(["/c", "exit"])
        .spawn()
        .unwrap();
    let gone = child.id();
    child.wait().unwrap();
    // The handle keeps the ended process's object, and with it its start time, readable.
    drop(child);
    let mine = Scratch::new("kept-while-running");
    let left = format!("{SCRATCH_PREFIX}left-by-a-killed-run-{gone}");
    write(&left, b"x").unwrap();
    assert!(scratch_names().contains(&left), "the enumeration sees it");
    write(&mine.0, b"y").unwrap();
    sweep_leftovers();
    assert_eq!(read(&left).unwrap(), None, "the sweep removed it");
    assert!(
        read(&mine.0).unwrap().is_some(),
        "a running process keeps its own"
    );
}

/// What `read` answered, for a failure message: `None`, `Some` with the value's length, or the
/// error. Never the value's bytes, which stand for a secret.
fn shown(answer: &io::Result<Option<String>>) -> String {
    match answer {
        Ok(None) => "Ok(None)".to_owned(),
        Ok(Some(value)) => format!("Ok(Some(<{} bytes>))", value.len()),
        Err(error) => format!("Err({error})"),
    }
}

#[test]
fn the_target_is_the_product_prefix_and_the_name_ending_in_nul() {
    let expected: Vec<u16> = "InferenceBrain/HF_TOKEN\0".encode_utf16().collect();
    assert_eq!(target("HF_TOKEN"), expected);
}

#[test]
fn a_credential_round_trips_and_the_second_write_replaces_the_first() {
    let scratch = Scratch::new("round-trip");

    write(&scratch.0, b"first").unwrap();
    assert_eq!(read(&scratch.0).unwrap().as_deref(), Some("first"));
    write(&scratch.0, b"second, longer").unwrap();

    assert_eq!(read(&scratch.0).unwrap().as_deref(), Some("second, longer"));
}

#[test]
fn a_credential_that_is_not_there_reads_as_the_stores_own_none() {
    let scratch = Scratch::new("missing");

    // N-1: this is the answer that is the first start. `CredReadW` failing with `ERROR_NOT_FOUND`
    // is the store saying "there is no credential of that name", and nothing else says it.
    let answer = read(&scratch.0);
    assert!(
        matches!(answer, Ok(None)),
        "the store's own \"there is none\": {}",
        shown(&answer)
    );
}

#[test]
fn a_credential_with_no_value_is_no_value_and_no_miss() {
    let scratch = Scratch::new("empty-blob");

    write(&scratch.0, b"").unwrap();
    // A credential that carries no bytes is a read the caller must not answer with `""`: an empty
    // token is a guarded port that 401s everyone and says nothing. It is never `Ok(None)` either,
    // which would start a fresh token over a store that did answer.
    let answer = read(&scratch.0);
    assert!(answer.is_err(), "no value is a refusal: {}", shown(&answer));
}

#[test]
fn bytes_that_are_no_text_are_a_refusal_that_names_no_bytes() {
    let scratch = Scratch::new("not-utf8");

    write(&scratch.0, &[0xff, 0xfe]).unwrap();
    let answer = read(&scratch.0);
    let words = match &answer {
        Err(refused) => refused.to_string(),
        Ok(_) => panic!(
            "bytes that are no text are a read error, never a value: {}",
            shown(&answer)
        ),
    };
    assert!(
        !words.contains("\u{fffd}"),
        "the bytes of the secret are not in the words: {words}"
    );
}

#[test]
fn the_longest_value_is_stored_and_one_byte_more_is_refused_before_any_write() {
    let scratch = Scratch::new("limit");

    write(&scratch.0, &vec![b'x'; MAX_BLOB_BYTES]).unwrap();
    assert_eq!(
        read(&scratch.0).unwrap().map(|value| value.len()),
        Some(MAX_BLOB_BYTES)
    );
    delete(&scratch.0).unwrap();
    let error = write(&scratch.0, &vec![b'x'; MAX_BLOB_BYTES + 1]).unwrap_err();

    assert!(matches!(error, WriteError::TooLong), "{error}");
    let answer = read(&scratch.0);
    assert!(
        matches!(answer, Ok(None)),
        "one byte more was refused before any write: {}",
        shown(&answer)
    );
}

#[test]
fn delete_removes_a_credential_and_a_second_delete_still_succeeds() {
    let scratch = Scratch::new("delete");
    write(&scratch.0, b"value").unwrap();

    delete(&scratch.0).unwrap();
    let answer = read(&scratch.0);
    assert!(
        matches!(answer, Ok(None)),
        "a deleted credential is the store's own none: {}",
        shown(&answer)
    );

    delete(&scratch.0).unwrap();
}

#[test]
fn non_ascii_names_and_values_survive() {
    let scratch = Scratch::new("unicode-\u{e9}\u{4e16}");
    let value = "\u{e9}\u{4e16}\u{754c}";

    write(&scratch.0, value.as_bytes()).unwrap();

    assert_eq!(read(&scratch.0).unwrap().as_deref(), Some(value));
}
