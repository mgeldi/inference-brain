//! The Windows Credential Manager: a generic credential per name, kept for the machine and
//! shown to nobody else. The name is stored as the target `InferenceBrain/<name>`.
use std::io;
use std::ptr::NonNull;
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};

/// The most bytes the Credential Manager keeps for one credential (`CRED_MAX_CREDENTIAL_BLOB_SIZE`).
const MAX_BLOB_BYTES: usize = 2560;
/// `ERROR_NOT_FOUND`: there is no credential of that name.
const ERROR_NOT_FOUND: i32 = 1168;

/// Why a credential was not stored.
#[derive(Debug, thiserror::Error)]
pub(crate) enum WriteError {
    #[error("a credential is limited to 2560 bytes")]
    TooLong,
    #[error("the Credential Manager rejected the credential: {0}")]
    Rejected(#[source] io::Error),
}

/// The target name of credential `name`, as a NUL-terminated UTF-16 string.
fn target(name: &str) -> Vec<u16> {
    format!("InferenceBrain/{name}")
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

/// Stores `value` as credential `name`, replacing one that is there. The copy this function
/// makes of the value is wiped before it returns.
pub(crate) fn write(name: &str, value: &[u8]) -> Result<(), WriteError> {
    let target = target(name);
    let mut blob = value.to_vec();
    if blob.len() > MAX_BLOB_BYTES {
        return Err(WriteError::TooLong);
    }
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_ptr().cast_mut(),
        CredentialBlobSize: crate::units::saturating_u32_from_usize(blob.len()),
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: `credential` is a live struct that points at `target`, a NUL-terminated string, and
    // at `blob`, which holds `CredentialBlobSize` bytes (at most `MAX_BLOB_BYTES`, checked above);
    // its other pointers are null. Both buffers outlive the call, which copies what it needs.
    let result = unsafe { CredWriteW(&credential, 0) };
    blob.fill(0);
    if result != 0 {
        Ok(())
    } else {
        Err(WriteError::Rejected(io::Error::last_os_error()))
    }
}

/// The credential stored under `name`, as text: **three** answers, and only one of them says
/// anything about the item. `Ok(Some(text))` is a value. `Ok(None)` is the store's own "there is
/// no credential of that name" (`CredReadW` failing with `ERROR_NOT_FOUND`), and it is the only
/// answer that is. `Err` is a store that **refused to answer** — access denied, no logon session
/// for a service account, a credential with no blob, bytes that are no text — and nothing is
/// known about the item then (R-M3-48, N-1: reading a refusal as "there is none" is what rotated
/// the gateway's token, and an empty value is a port that answers 401 to everyone with nothing
/// said). The text is the caller's secret: it reaches memory and the store, and no error names it.
pub(crate) fn read(name: &str) -> Result<Option<String>, io::Error> {
    let Some(record) = Record::read(&target(name))? else {
        return Ok(None);
    };
    record.text().map(Some)
}

/// A record `CredReadW` allocated for the caller, released with `CredFree` when dropped. Holding
/// one is what keeps the pointer valid, so reading its blob needs no `unsafe` at the call.
struct Record(NonNull<CREDENTIALW>);

impl Record {
    /// The record stored under `target` (NUL-terminated): `Ok(None)` for the store's
    /// `ERROR_NOT_FOUND`, `Err` for every other refusal.
    fn read(target: &[u16]) -> io::Result<Option<Self>> {
        let mut credential = std::ptr::null_mut();
        // SAFETY: `target` is NUL-terminated; on success the call stores a record it allocated in
        // `credential`, which the returned `Record` releases in `drop`.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_NOT_FOUND) {
                Ok(None)
            } else {
                Err(error)
            };
        }
        NonNull::new(credential)
            .map(|pointer| Ok(Some(Self(pointer))))
            .unwrap_or_else(|| {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the Credential Manager answered success with no record",
                ))
            })
    }

    /// The record's value as text. A credential that carries no bytes, and one whose bytes are
    /// not UTF-8, is a **read error** (`Err`), never a value and never "there is none": a token of
    /// `""` is a guarded port nobody can open, and the bytes behind it are the secret, so the
    /// message says only that they are no text.
    fn text(&self) -> Result<String, io::Error> {
        let bytes = self.blob()?;
        if bytes.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the credential carries no value",
            ));
        }
        String::from_utf8(bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "the credential is not a UTF-8 value",
            )
        })
    }

    /// A copy of the bytes behind the record's blob. `Vec::new()` for a record that carries none,
    /// and a size this platform cannot address (never on a 32 or 64-bit target) is a read error.
    fn blob(&self) -> Result<Vec<u8>, io::Error> {
        // SAFETY: `self.0` points at the live record `CredReadW` returned, which stays valid
        // until `drop` frees it.
        let record = unsafe { self.0.as_ref() };
        if record.CredentialBlob.is_null() || record.CredentialBlobSize == 0 {
            return Ok(Vec::new());
        }
        let size = usize::try_from(record.CredentialBlobSize).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "the credential's size is beyond this platform",
            )
        })?;
        // SAFETY: the blob pointer is non-null and the record holds `size` bytes behind it, valid
        // for as long as `self` lives.
        Ok(unsafe { std::slice::from_raw_parts(record.CredentialBlob, size) }.to_vec())
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `CredReadW`, which asks for `CredFree`, and this is its only
        // release.
        unsafe { CredFree(self.0.as_ptr().cast()) };
    }
}

/// Removes credential `name`. One that is already gone counts as removed.
pub(crate) fn delete(name: &str) -> io::Result<()> {
    let target = target(name);
    // SAFETY: `target` is NUL-terminated and outlives the call.
    if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_NOT_FOUND) {
        Ok(())
    } else {
        Err(error)
    }
}

#[cfg(test)]
mod tests;
