//! The current user's "start at login" entry: one value under
//! `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`, which Windows runs when the
//! user signs in. Nothing outside the current user's hive is touched.
//!
//! The value of the product (`VALUE_NAME`) is the person's own: a test process never writes or
//! removes it (`platform::paths::refuse_in_test_process`, checked in `set_value` and
//! `remove_value`, which every writer goes through). The wrappers' own tests use a value name of
//! their own.
use crate::platform::paths::refuse_in_test_process;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

/// The key Windows reads at sign-in.
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The value Inference Brain keeps there.
const VALUE_NAME: &str = "InferenceBrain";
/// `ERROR_FILE_NOT_FOUND`: there is no such value.
const FILE_NOT_FOUND: u32 = 2;

/// Why the entry could not be changed; `code` is the registry's own error number.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RegistryError {
    #[error("open the current user's Run key: {code}")]
    Open { code: u32 },
    #[error("update the current user's Run entry: {code}")]
    Update { code: u32 },
}

/// Starts `program` with `arguments` at sign-in: the value is the program in quotes, a space and
/// the arguments. An entry that is there is replaced.
pub(crate) fn set_login_command(program: &Path, arguments: &str) -> Result<(), RegistryError> {
    set_value(VALUE_NAME, &login_command(program, arguments))
}

/// Stops the entry from starting anything. One that is already gone counts as removed.
pub(crate) fn clear_login_command() -> Result<(), RegistryError> {
    remove_value(VALUE_NAME)
}

/// Whether the entry is there: a value of the product's name under the current user's `Run` key.
/// Nothing is created or changed, and a key that cannot be opened counts as no entry.
pub(crate) fn login_command_present() -> bool {
    value_present(VALUE_NAME)
}

/// The text of a `Run` value: `"<program>" <arguments>`.
fn login_command(program: &Path, arguments: &str) -> OsString {
    let mut command = OsString::from("\"");
    command.push(program);
    command.push("\" ");
    command.push(arguments);
    command
}

/// Fails a test that reaches for the person's own login entry, before the registry is opened.
fn refuse_the_products_value(name: &str) {
    if name == VALUE_NAME {
        refuse_in_test_process(
            "login entry (the InferenceBrain value under HKCU\\...\\CurrentVersion\\Run)",
            "name a value of the test's own (`set_value` and `remove_value` take the name), or leave the registry out of the test",
        );
    }
}

fn set_value(name: &str, command: &OsStr) -> Result<(), RegistryError> {
    refuse_the_products_value(name);
    let key = RunKey::open()?;
    let name = wide(OsStr::new(name));
    let data = wide(command);
    // SAFETY: `key` is open; `name` is NUL-terminated; `data` is the NUL-terminated UTF-16 text
    // and the size passed is its length in bytes, terminator included, as `REG_SZ` wants.
    let code = unsafe {
        RegSetValueExW(
            key.0,
            name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr().cast(),
            crate::units::saturating_u32_from_usize(data.len().saturating_mul(2)),
        )
    };
    drop(key);
    if code == 0 {
        Ok(())
    } else {
        Err(RegistryError::Update { code })
    }
}

fn value_present(name: &str) -> bool {
    let subkey = wide(OsStr::new(RUN_KEY));
    let mut key = std::ptr::null_mut();
    // SAFETY: `HKEY_CURRENT_USER` is a predefined key, always valid; `subkey` is NUL-terminated;
    // `key` is a live local that receives the handle, and the key is only opened for reading.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if opened != 0 {
        return false;
    }
    let name = wide(OsStr::new(name));
    // SAFETY: `key` is open and `name` is NUL-terminated; the null reserved word, type, data and
    // size are the documented way to ask only whether the value exists.
    let found = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    // SAFETY: `key` was opened above by `RegOpenKeyExW` and nothing else closes it, so this is its
    // only close; a failing close leaves nothing to do.
    unsafe {
        RegCloseKey(key);
    }
    found == 0
}

fn remove_value(name: &str) -> Result<(), RegistryError> {
    refuse_the_products_value(name);
    let key = RunKey::open()?;
    let name = wide(OsStr::new(name));
    // SAFETY: `key` is open and `name` is NUL-terminated.
    let code = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
    drop(key);
    if code == 0 || code == FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(RegistryError::Update { code })
    }
}

/// `text` as NUL-terminated UTF-16.
pub(super) fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

/// The `Run` key, open for setting values and closed on drop.
struct RunKey(HKEY);

impl RunKey {
    fn open() -> Result<Self, RegistryError> {
        let subkey = wide(OsStr::new(RUN_KEY));
        let mut key = std::ptr::null_mut();
        // SAFETY: `HKEY_CURRENT_USER` is a predefined key, always valid; `subkey` is
        // NUL-terminated; the null class, security attributes and disposition are the documented
        // way to ask for none; `key` is a live local that receives the handle.
        let code = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        };
        if code == 0 {
            Ok(Self(key))
        } else {
            Err(RegistryError::Open { code })
        }
    }
}

impl Drop for RunKey {
    fn drop(&mut self) {
        // SAFETY: `RunKey` is only built by `open`, from a handle `RegCreateKeyExW` returned
        // successfully, and nothing else closes it, so it is open and this is its only close. A
        // failing close leaves nothing to do, so its status is not looked at.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

#[cfg(test)]
mod tests;
