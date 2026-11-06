//! Whether a credential is in the operating-system store, asked by name.
//!
//! Neither store lists its items without handing out their values (`secret-tool search` prints
//! them, Credential Manager enumerates blobs), so presence is the one question a name can be asked:
//! a read whose value is zeroed and dropped on the spot. The answer is three words, and a value
//! never reaches a caller, an event, a log or a `Debug`.

use super::{CredentialError, read};

/// What the store said about one name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presence {
    /// The store holds a value under the name.
    Stored,
    /// The store answered that it holds none: the one answer that says so.
    NotStored,
    /// The store could not be asked (locked, unreachable, out of time) or the name is not a
    /// credential name: nothing is known about the item.
    Unknown,
}

/// Asks the store about `name`, with the budget of a start. The value that comes back is
/// overwritten with zeros before it is dropped.
pub(crate) fn presence(name: &str) -> Presence {
    match read(name) {
        Ok(value) => {
            let mut bytes = value.into_bytes();
            bytes.fill(0);
            std::hint::black_box(&bytes);
            Presence::Stored
        }
        Err(CredentialError::Missing { .. }) => Presence::NotStored,
        Err(_) => Presence::Unknown,
    }
}
