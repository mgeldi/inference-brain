//! The display adapters Windows lists, read from the registry without changing it.
//!
//! `HKLM\HARDWARE\DEVICEMAP\VIDEO` is rebuilt at every boot and names only the adapters that are
//! present: `MaxObjectNumber` and one value `\Device\Video<N>` per output, whose text is the path
//! of the adapter's key below `Control\Video\{GUID}\<output>`. The adapter is that key's `0000`
//! output, where the driver keeps `DriverDesc`, `MatchingDeviceId` (its PCI hardware id) and the
//! dedicated memory (`HardwareInformation.qwMemorySize`; the 32-bit `MemorySize` saturates below
//! 4 GiB and is not read).
//!
//! Start at [`adapters`]. [`adapters_with`] is the same walk over two readers it is handed, so a
//! test names the registry of its own. Every value is read with `RegGetValueW` from a path below
//! `HKEY_LOCAL_MACHINE`, which opens the key for reading and closes it again: no handle is held
//! here and nothing is created or written. A key or value that is missing, of another type or
//! too large is `None` and leaves the other adapters alone.
use super::registry::wide;
use crate::platform::machine::DisplayAdapter;
use std::ffi::OsStr;
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
    RRF_RT_REG_MULTI_SZ, RRF_RT_REG_QWORD, RRF_RT_REG_SZ, RegGetValueW,
};

/// The key that lists the adapters, below `HKEY_LOCAL_MACHINE`.
const VIDEO_MAP: &str = r"HARDWARE\DEVICEMAP\VIDEO";
/// The most `\Device\Video<N>` entries read, however large `MaxObjectNumber` says it is.
const MAX_OBJECTS: u64 = 64;
/// The most bytes of a text value read: a driver's name or hardware id is a line.
const TEXT_LIMIT: usize = 4096;
/// How often a text value that grew between the size query and the read is asked for again.
const TEXT_RETRIES: usize = 3;
/// `ERROR_MORE_DATA`: the buffer was too small.
const MORE_DATA: u32 = 234;
/// The segments of an adapter key's path before its `{GUID}`, as `DEVICEMAP` states them: the
/// leading empty one stands for the first backslash.
const PATH_HEAD: [&str; 7] = [
    "",
    "registry",
    "machine",
    "system",
    "currentcontrolset",
    "control",
    "video",
];
/// The segments of [`PATH_HEAD`] that name the hive; the rest is the key below it.
const HIVE_PARTS: usize = 3;
/// The output that stands for the adapter: the others are its connectors.
const ADAPTER_OUTPUT: &str = "0000";

/// The adapters this system lists, each once, in the order of their `\Device\Video<N>` entries.
pub(crate) fn adapters() -> Vec<DisplayAdapter> {
    adapters_with(read_text, read_number)
}

/// [`adapters`] over `text` and `number`, which answer the value `value` of the key `key` below
/// the machine hive, or `None` where there is none of that kind.
pub(crate) fn adapters_with(
    text: impl Fn(&str, &str) -> Option<String>,
    number: impl Fn(&str, &str) -> Option<u64>,
) -> Vec<DisplayAdapter> {
    let last = number(VIDEO_MAP, "MaxObjectNumber")
        .unwrap_or(0)
        .min(MAX_OBJECTS - 1);
    let mut keys: Vec<String> = Vec::new();
    for object in 0..=last {
        let path = text(VIDEO_MAP, &format!(r"\Device\Video{object}"));
        let Some(key) = path.as_deref().and_then(adapter_key) else {
            continue;
        };
        if !keys.iter().any(|seen| seen.eq_ignore_ascii_case(&key)) {
            keys.push(key);
        }
    }
    keys.iter()
        .filter_map(|key| adapter_at(key, &text, &number))
        .collect()
}

/// The key below the machine hive that `path` names, when it is the `0000` output of an adapter:
/// `\Registry\Machine\System\CurrentControlSet\Control\Video\{GUID}\0000`, in any letter case.
fn adapter_key(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('\\').collect();
    let [head @ .., guid, output] = parts.as_slice() else {
        return None;
    };
    let head_matches = head.len() == PATH_HEAD.len()
        && head
            .iter()
            .zip(PATH_HEAD)
            .all(|(part, want)| part.eq_ignore_ascii_case(want));
    let is_guid = guid.starts_with('{') && guid.ends_with('}');
    if !(head_matches && is_guid && *output == ADAPTER_OUTPUT) {
        return None;
    }
    Some(parts.get(HIVE_PARTS..)?.join("\\"))
}

/// The adapter whose key is `key`, or `None` where the driver states no name.
fn adapter_at(
    key: &str,
    text: &impl Fn(&str, &str) -> Option<String>,
    number: &impl Fn(&str, &str) -> Option<u64>,
) -> Option<DisplayAdapter> {
    Some(DisplayAdapter {
        name: text(key, "DriverDesc").filter(|name| !name.trim().is_empty())?,
        hardware_id: text(key, "MatchingDeviceId").unwrap_or_default(),
        memory_bytes: number(key, "HardwareInformation.qwMemorySize"),
    })
}

/// The `REG_SZ` value `value` of `key`, without its terminator; `None` where it is not there, is
/// not text, or is more than [`TEXT_LIMIT`] bytes.
fn read_text(key: &str, value: &str) -> Option<String> {
    read_typed(key, value, RRF_RT_REG_SZ)
}

/// The lines of the `REG_MULTI_SZ` value `value` of `key` below the machine hive, empty ones left
/// out; `None` as for [`read_text`]. The page file's settings are read with it
/// (`platform::pagefile`).
pub(crate) fn read_lines(key: &str, value: &str) -> Option<Vec<String>> {
    let text = read_typed(key, value, RRF_RT_REG_MULTI_SZ)?;
    Some(
        text.split('\0')
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

/// The text value `value` of `key` of the kind `flags` names, without its terminators.
fn read_typed(key: &str, value: &str, flags: REG_ROUTINE_FLAGS) -> Option<String> {
    let (key, value) = (wide(OsStr::new(key)), wide(OsStr::new(value)));
    // The first round asks for the size, the next reads; a value that grew in between is asked for
    // again, a few times.
    let mut size = 0u32;
    for _ in 0..TEXT_RETRIES {
        let mut buffer = vec![0u16; usize::try_from(size).ok()?.div_ceil(2)];
        let mut asked = size;
        let data = if buffer.is_empty() {
            std::ptr::null_mut()
        } else {
            buffer.as_mut_ptr().cast()
        };
        // SAFETY: `key` and `value` are NUL-terminated and outlive the call; `data` is null with
        // `asked` 0, which only asks for the size, or points at `buffer`, whose byte length is at
        // least `asked`; `asked` is a live local the call reads and writes.
        let code = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                flags,
                std::ptr::null_mut(),
                data,
                &mut asked,
            )
        };
        let bytes = usize::try_from(asked).ok()?;
        if bytes > TEXT_LIMIT || (code != 0 && code != MORE_DATA) {
            return None;
        }
        if code == 0 && !buffer.is_empty() {
            let text = buffer.get(..bytes / 2)?;
            return Some(
                String::from_utf16_lossy(text)
                    .trim_end_matches('\0')
                    .to_owned(),
            );
        }
        size = asked;
    }
    None
}

/// The number `value` of `key`: a `REG_QWORD`, a `REG_DWORD`, or a `REG_BINARY` of 4 or 8 bytes,
/// little-endian; `None` where it is not there or is anything else.
fn read_number(key: &str, value: &str) -> Option<u64> {
    let (key, value) = (wide(OsStr::new(key)), wide(OsStr::new(value)));
    let mut bytes = [0u8; 8];
    let mut size = 8u32;
    // SAFETY: `key` and `value` are NUL-terminated and outlive the call; `bytes` is a live local
    // of the 8 bytes `size` states, and the call writes at most that many and sets `size` to the
    // count written.
    let code = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_QWORD | RRF_RT_REG_DWORD | RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            bytes.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match (code, size) {
        (0, 4) => {
            let [a, b, c, d, ..] = bytes;
            Some(u64::from(u32::from_le_bytes([a, b, c, d])))
        }
        (0, 8) => Some(u64::from_le_bytes(bytes)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
