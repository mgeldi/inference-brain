//! The calls of this shell into the system itself, the only place of the crate with `unsafe`
//! (`docs/development/style.md`, rule 4). What the library already wraps stays in its own `platform`.

pub(crate) mod webview2;
