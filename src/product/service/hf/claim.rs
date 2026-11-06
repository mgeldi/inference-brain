//! Who may write what: one download of one file at a time, in this process and in any other.
//!
//! Two downloads of one file would share the staged partial. Their bytes would interleave, one of
//! them would delete the file under the other, and the one that finished first could publish an
//! inode the other was still writing: a file in the models folder whose bytes nobody verified. Two
//! doors keep that from happening.
//!
//! - [`Downloads`] is the service's registry of the files being downloaded. A second request for a
//!   file that is in it is refused in words, before the hub is asked anything. The key is the
//!   case-folded name, because a case-insensitive filesystem makes two spellings one file. Each
//!   entry also carries the bytes that download still expects to write, which is what the
//!   free-space check of another running download adds to its own need: two files that each fit the
//!   disk do not both fit it.
//! - [`Part`] is the staged partial, opened and held under an **exclusive lock** for as long as
//!   the download needs it, the digest and the publish included. It lives in `product::fetch`,
//!   which the archive installer shares: a second service on the same folders, or another
//!   process, finds the lock taken, and a partial that was published while this opener waited is
//!   another file by then, and is not written.

pub(super) use crate::product::fetch::Part;
#[cfg(test)]
use crate::product::fetch::{open_private, still_named};

use crate::sync::LockExt;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The files this service is downloading, each with the bytes it still expects to write.
#[derive(Default)]
pub(in crate::product::service) struct Downloads {
    active: Mutex<BTreeMap<String, u64>>,
}

/// A file's place in [`Downloads`], released when it drops.
pub(super) struct Claim<'a> {
    downloads: &'a Downloads,
    key: String,
}

impl Downloads {
    /// Claims `name` (an `owner/repo/file` path) for one download. `None` when a download of the
    /// same file, in any spelling of its case, is running.
    pub(super) fn claim(&self, name: &str) -> Option<Claim<'_>> {
        let key = name.to_lowercase();
        let first = self.active.lock_recover().insert(key.clone(), 0).is_none();
        // Lazy on purpose: a `Claim` built for a key that was taken would remove it on drop.
        first.then(|| Claim {
            downloads: self,
            key,
        })
    }

    /// The bytes the running downloads **other than** `key` expect to write.
    fn reserved_excluding(&self, key: &str) -> u64 {
        self.active
            .lock_recover()
            .iter()
            .filter(|(other, _)| other.as_str() != key)
            .map(|(_, bytes)| *bytes)
            .sum()
    }
}

impl Claim<'_> {
    /// What this download still expects to write, stated round by round so that the free-space
    /// check of another running download counts it. A claim that states nothing has no size yet:
    /// the hub has not answered.
    pub(super) fn expect(&self, bytes: u64) {
        let mut active = self.downloads.active.lock_recover();
        if let Some(current) = active.get_mut(&self.key) {
            *current = bytes;
        }
    }

    /// The bytes the **other** running downloads of this service expect to write.
    pub(super) fn reserved(&self) -> u64 {
        self.downloads.reserved_excluding(&self.key)
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.downloads.active.lock_recover().remove(&self.key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{PATIENCE, TempDir, wait_for};

    #[test]
    fn a_file_is_claimed_once_in_any_case_until_the_claim_drops() {
        let downloads = Downloads::default();
        let first = downloads
            .claim("acme-lab/widget/W.gguf")
            .expect("nothing else holds it");
        assert!(downloads.claim("acme-lab/widget/W.gguf").is_none());
        assert!(downloads.claim("ACME-LAB/Widget/w.GGUF").is_none());
        assert!(downloads.claim("acme-lab/widget/other.gguf").is_some());
        drop(first);
        assert!(downloads.claim("acme-lab/widget/W.gguf").is_some());
    }

    #[test]
    fn a_partial_has_one_holder_at_a_time() {
        let tmp = TempDir::new("hf-part");
        let path = tmp.join("w.gguf.part");
        let mut held = Part::lock(&path).expect("opens").expect("nobody holds it");
        assert!(Part::lock(&path).expect("opens").is_none(), "locked twice");
        held.file().set_len(5).expect("writes");
        assert_eq!(held.len().expect("a length"), 5);
        drop(held);
        // The lock goes with the handle, a moment later when another test of the process is between
        // `fork` and `exec` and holds a copy of the descriptor: a wait for the event, not one look.
        let again = wait_for("the partial to be free again", PATIENCE, || {
            Part::lock(&path).ok().flatten()
        });
        assert_eq!(again.len().expect("a length"), 5, "the bytes stay");
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "Wine reports another file index for a renamed file; verify on a real Windows (M5 VM)"
    )]
    fn a_partial_that_was_published_is_no_longer_the_one_at_its_name() {
        let tmp = TempDir::new("hf-part-named");
        let (path, published) = (tmp.join("w.gguf.part"), tmp.join("w.gguf"));
        let held = Part::lock(&path).expect("opens").expect("free");
        assert!(still_named(&held.file, &path).expect("a verdict"));
        std::fs::rename(&path, &published).expect("published");
        assert!(!still_named(&held.file, &path).expect("a verdict"));
        assert!(still_named(&held.file, &published).expect("a verdict"));
        std::fs::write(&path, b"another file").expect("a new partial");
        assert!(!still_named(&held.file, &path).expect("a verdict"));
        // A new holder gets the new file, never the published one.
        let fresh = Part::lock(&path).expect("opens");
        assert!(fresh.is_some_and(|part| part.len().is_ok_and(|len| len == 12)));
    }

    #[test]
    fn a_partial_opened_before_its_name_moved_away_is_not_locked_on_the_published_inode() {
        let tmp = TempDir::new("hf-part-race");
        let (path, published) = (tmp.join("w.gguf.part"), tmp.join("w.gguf"));
        std::fs::write(&path, b"the bytes of the first inode").expect("a partial to open");
        // The cross-process window, stood in one process: the opener's handle is taken **before**
        // the name moves on, and the exclusive lock is only reached afterwards.
        let stale = open_private(&path).expect("opens the first partial");
        let mut opens = 0usize;
        let mut first = Some(stale);
        let part = Part::lock_with(&path, |name| {
            opens += 1;
            if let Some(handle) = first.take() {
                // Another holder published this partial, and a new one took its name.
                std::fs::rename(name, &published).expect("published");
                std::fs::write(name, b"a fresh partial").expect("a fresh partial at the name");
                return Ok(handle);
            }
            open_private(name)
        })
        .expect("opens and locks")
        .expect("the lock is taken");
        // Skipping the recheck is the defect this test is for: the lock below would answer at once,
        // on an inode the models folder owns, and the count of opens would stay one.
        assert_eq!(
            opens, 2,
            "the inode-vs-name recheck was skipped: the lock landed on the inode the name left"
        );
        assert_eq!(
            part.len().expect("a length"),
            15,
            "the lock is on the fresh partial at the name"
        );
        assert_eq!(
            std::fs::read(&published).expect("the published file"),
            b"the bytes of the first inode",
            "a published file is nobody else's to write"
        );
        assert_eq!(part.path(), path, "the part is the file at the name");
    }

    #[test]
    fn a_claim_states_the_bytes_it_expects_for_the_other_downloads_of_the_service() {
        const GIB: u64 = 1024 * 1024 * 1024;
        let downloads = Downloads::default();
        let one = downloads
            .claim("acme-lab/widget/W.gguf")
            .expect("nothing holds it");
        let other = downloads
            .claim("acme-lab/widget/x.gguf")
            .expect("nothing holds it");
        assert_eq!(
            one.reserved(),
            0,
            "a claim that has no size states no bytes"
        );
        one.expect(40 * GIB);
        assert_eq!(
            other.reserved(),
            40 * GIB,
            "the running download's bytes count"
        );
        assert_eq!(
            one.reserved(),
            0,
            "a download never counts its own bytes twice"
        );
        one.expect(10 * GIB);
        assert_eq!(
            other.reserved(),
            10 * GIB,
            "the count follows the rest of the file"
        );
        drop(one);
        assert_eq!(other.reserved(), 0, "the claim is gone with its download");
    }
}
