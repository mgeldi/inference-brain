//! What only Windows has: the Credential Manager, the registry's `Run` key, the owning kernel
//! handle, the current user's SID and the display language. Each module is a safe wrapper over the `windows-sys`
//! calls, with the same behaviour the calling code had when it made them itself. The code is
//! checked by the Windows clippy run on every change; its tests run on Windows only.

pub(crate) mod credentials;
pub(crate) mod display;
mod handle;
pub(crate) mod locale;
pub(crate) mod registry;
mod token;

pub(crate) use handle::OwnedHandle;
pub(crate) use token::CurrentUser;
