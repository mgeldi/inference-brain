//! The git object id of a small file, which is how the bytes of a file the hub keeps in git are held
//! to what the listing says.
//!
//! The hub keeps the large files of a repository in LFS and publishes a SHA-256 for them. A small file
//! it keeps in git has no SHA-256 anywhere in its API: the listing carries only its **git object id**
//! (`blobId`), the SHA-1 of `blob <size>\0` followed by the bytes. A folder download that states those
//! digests itself checks the bytes against that id and derives the SHA-256 of exactly those bytes
//! (`folder_plan`). A SHA-1 is no proof of who made a file, and neither is the hub's SHA-256: what it
//! guards against is a damaged, truncated or changed transfer, and breaking it for a given id and a
//! given length needs a second preimage, which nobody has.
//!
//! Start at [`object_id`]. Only a file of at most [`GIT_KEPT_MAX_BYTES`] is taken this way, and a
//! `.gguf` never is (`folder_plan`): weights are SHA-256 or they are not downloaded.

use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY};

/// The largest file taken on its git object id. The hub keeps a file in git only up to 10 MB, so
/// this sits above every real one and keeps "a large file is SHA-256 or it is not downloaded"
/// literally true.
pub(super) const GIT_KEPT_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// The digits of a git object id (a SHA-1).
const OBJECT_ID_DIGITS: usize = 40;

/// The git object id of a blob of `bytes`, in lowercase hex: the SHA-1 of `blob <size>\0` and the
/// bytes, as `git hash-object` writes it.
pub(super) fn object_id(bytes: &[u8]) -> String {
    let mut context = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    context.update(format!("blob {}\0", bytes.len()).as_bytes());
    context.update(bytes);
    context
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `text` as a git object id: 40 hex digits, lowercased. `None` for anything else.
pub(super) fn plain_object_id(text: &str) -> Option<String> {
    (text.len() == OBJECT_ID_DIGITS && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| text.to_ascii_lowercase())
}
