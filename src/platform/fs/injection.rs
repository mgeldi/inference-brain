//! Test-only seams in the atomic write, for the failures a real directory cannot be made to
//! produce on demand. Each one is per thread, so tests that run side by side never see another
//! test's injection, and it ends when the returned guard is dropped.
use std::cell::{Cell, RefCell};
use std::io;
use std::path::Path;

type Observer = Box<dyn Fn(&Path)>;

thread_local! {
    static STAGED: RefCell<Option<Observer>> = const { RefCell::new(None) };
    static DIRECTORY_SYNC_FAILS: Cell<bool> = const { Cell::new(false) };
}

/// Calls `observer` with every temporary file a [`write_atomic`](super::write_atomic) on this
/// thread has finished writing, just before the caller's guard sees it.
pub(crate) fn observe_staged(observer: impl Fn(&Path) + 'static) -> Injection {
    STAGED.with(|slot| *slot.borrow_mut() = Some(Box::new(observer)));
    Injection(Seam::Staged)
}

/// Makes the directory sync that ends every atomic write on this thread fail: the replacement
/// has happened by then, as it would on a filesystem that refuses to fsync a directory.
pub(crate) fn fail_directory_sync() -> Injection {
    DIRECTORY_SYNC_FAILS.with(|fails| fails.set(true));
    Injection(Seam::DirectorySync)
}

pub(super) fn staged(path: &Path) {
    STAGED.with(|slot| {
        if let Some(observer) = slot.borrow().as_ref() {
            observer(path);
        }
    });
}

pub(super) fn directory_sync() -> io::Result<()> {
    if DIRECTORY_SYNC_FAILS.with(Cell::get) {
        return Err(io::Error::other("injected directory sync failure"));
    }
    Ok(())
}

enum Seam {
    Staged,
    DirectorySync,
}

/// Keeps an injection in force; dropping it restores the real behaviour.
pub(crate) struct Injection(Seam);

impl Drop for Injection {
    fn drop(&mut self) {
        match self.0 {
            Seam::Staged => STAGED.with(|slot| *slot.borrow_mut() = None),
            Seam::DirectorySync => DIRECTORY_SYNC_FAILS.with(|fails| fails.set(false)),
        }
    }
}
