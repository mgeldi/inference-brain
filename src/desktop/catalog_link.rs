//! Which catalog the window edits: the one the daemon on the socket names **now**.
//!
//! The daemon's catalog is the one truth, and a daemon can be reloaded, restarted or
//! replaced onto another file at any time. So the core keeps one [`CatalogLink`]: it settles what
//! a status says (`GET /status`'s `configuration`) into the binding of the product service
//! (`ProductService::bind`), and every reader of the catalog — the snapshot, the preview, the
//! export, the preflight, the validation of a role, the writes — reads that binding. The link is
//! fed by every status the poller sees, by the read of the start, and by the door of every write,
//! which asks the daemon again because a poll is up to five seconds old.
//!
//! A path is used only as the daemon wrote it when it is absolute and has no `.` or `..` part: a
//! relative path means one file to the daemon and another to this process, and a path with
//! dot parts is not the one the daemon opened. Such a path is refused, never resolved here.
//!
//! The door ([`CatalogLink::door`]) decides what a write may do. A daemon that names its catalog is
//! the file; a daemon this core started that names nothing was started on `app.toml`'s file, and so
//! is no daemon at all; any other daemon that names nothing, names a path that cannot be used, runs
//! without a catalog file, or has gone, is refused with the words of that case. A write the window
//! made for a file the daemon has moved off is refused too ([`DesktopError::CatalogMoved`]): the
//! window is pointed at the new file by the same look, so the next change is made on what it shows.
//!
//! One write may make the file: a first run has no catalog and no daemon, and the setup's first
//! write ([`Need::Setup`]: an engine installed or adopted) is the only way one comes to be. When no
//! daemon is in the way ([`Standing::Own`]) the door makes the starter catalog at the file of
//! `app.toml` (`ProductService::make_starter_catalog`) instead of refusing the write for a file
//! that is not there; every other write, and a daemon that names a file that is not there, is
//! still refused with [`DesktopError::CatalogMissing`].
//!
//! Lock order: `gate`, then `daemon` (a copy of one flag), `standing`, then the locks of the product
//! service. `gate` guards no data: it serialises the looks, because a look reads the daemon cell,
//! decides, and moves the service, which reads the catalog file, and two looks must not interleave
//! those steps (the poller's thread and a door's). The `standing` lock is held for the store of one
//! value.

use super::error::DesktopError;
use crate::app::config::AppConfig;
use crate::app::daemon_child::DaemonChild;
use crate::product::{CatalogBinding, ProductService, UserCatalog};
use crate::protocol::client::ControlClient;
use crate::protocol::status::StatusDto;
use crate::sync::LockExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What a status says of the catalogs the daemon runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Published {
    /// No `configuration` at all: a daemon too old to name its catalog.
    Older,
    /// A `configuration` whose `catalog_path` is `null` (or empty): the daemon loaded no catalog
    /// file.
    NoCatalogFile,
    /// A catalog path that cannot be used from this process, as the daemon wrote it.
    Unusable { path: String, why: &'static str },
    /// A usable catalog, and the user catalog beside it when the daemon names a usable one.
    Catalog {
        catalog: PathBuf,
        user_catalog: Option<PathBuf>,
        /// The machine overlay the daemon names, when it names a usable path.
        local_config: Option<PathBuf>,
    },
}

/// What the status `status` publishes.
pub(crate) fn published_by(status: &StatusDto) -> Published {
    let Some(configuration) = &status.configuration else {
        return Published::Older;
    };
    let Some(text) = configuration
        .catalog_path
        .as_deref()
        .filter(|text| !text.is_empty())
    else {
        return Published::NoCatalogFile;
    };
    match usable(text) {
        Ok(catalog) => Published::Catalog {
            catalog,
            user_catalog: configuration
                .user_catalog_path
                .as_deref()
                .and_then(|text| usable(text).ok()),
            local_config: configuration
                .local_config_path
                .as_deref()
                .and_then(|text| usable(text).ok()),
        },
        Err(why) => Published::Unusable {
            path: text.to_owned(),
            why,
        },
    }
}

/// The path of `text` if this process may open it as the daemon did: absolute, with no part that
/// stands for the current or the parent directory.
fn usable(text: &str) -> Result<PathBuf, &'static str> {
    let path = Path::new(text);
    if !path.is_absolute() {
        return Err("not an absolute path");
    }
    if text
        .split(std::path::is_separator)
        .any(|part| part == "." || part == "..")
    {
        return Err("a path with a `.` or `..` part");
    }
    Ok(path.to_path_buf())
}

/// Who started the daemon that answers, as far as this core knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// A daemon this core spawned: it runs on the file of `app.toml`, whatever it says.
    Ours,
    /// A daemon this core only attached to.
    Foreign,
    /// No handle at all: nothing started, or the one that was has exited.
    Nobody,
}

/// What a write may do, as the last look settled it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// The daemon names the catalog it runs: the service is bound to it.
    Named,
    /// No daemon names one and none is in the way: the file of `app.toml`, which is what a start
    /// would hand a daemon.
    Own,
    /// A write is refused, and why.
    Refused(Refusal),
}

/// Why a write is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The daemon answers, and is too old to name its catalog: it names nothing.
    Older,
    /// The daemon answers and runs without a catalog file.
    NoCatalogFile,
    /// The daemon names a path that cannot be used from here.
    Unusable { path: String, why: &'static str },
    /// The daemon this window attached to no longer answers.
    Silent,
}

/// Settles what a look found into a standing and the binding of the service. `published` is `None`
/// for a look that got no answer, and then the binding is `None` too: an answer that did not come
/// says nothing of the file, so a daemon that is only slow does not move the window off the file it
/// was showing. The file of `app.toml` is `own`.
pub(crate) fn settle(
    published: Option<Published>,
    held: Held,
    own: &Path,
) -> (Standing, Option<CatalogBinding>) {
    let on_own = Some(CatalogBinding {
        catalog: own.to_path_buf(),
        user_catalog: UserCatalog::Unknown,
        local_config: None,
    });
    let refused = |refusal| (Standing::Refused(refusal), on_own.clone());
    match published {
        Some(Published::Catalog {
            catalog,
            user_catalog,
            local_config,
        }) => (
            Standing::Named,
            Some(CatalogBinding {
                catalog,
                user_catalog: user_catalog.map_or(UserCatalog::Unknown, UserCatalog::Named),
                local_config,
            }),
        ),
        // nothing answers, and nobody that could is in the way: the last file is the file
        None if held != Held::Foreign => (Standing::Own, None),
        // a daemon this core started names nothing usable: it was started on this file
        Some(_) if held == Held::Ours => (Standing::Own, on_own.clone()),
        None => (Standing::Refused(Refusal::Silent), None),
        Some(Published::Older) => refused(Refusal::Older),
        Some(Published::NoCatalogFile) => refused(Refusal::NoCatalogFile),
        Some(Published::Unusable { path, why }) => refused(Refusal::Unusable { path, why }),
    }
}

/// The catalog the window was showing and the one it is pointed at now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Moved {
    pub(crate) from: PathBuf,
    pub(crate) to: PathBuf,
}

/// What a write is for, which decides what the daemon has to have said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    /// A rewrite of the catalog the daemon loads.
    Catalog,
    /// The setup's first write (an engine installed or adopted), which makes the catalog when this
    /// run has none and no daemon is in the way: otherwise it is a [`Need::Catalog`].
    Setup,
    /// A role, written to the user catalog the daemon layers over it.
    Roles,
}

/// The one place the core decides which catalog the window edits.
pub(crate) struct CatalogLink {
    service: ProductService,
    socket: PathBuf,
    /// `app.toml`'s catalog, resolved the way the daemon resolves it.
    own: PathBuf,
    daemon: Arc<Mutex<Option<DaemonChild>>>,
    gate: Mutex<()>,
    standing: Mutex<Standing>,
    /// The configuration generation the daemon last reported: when it moves, the daemon reloaded the
    /// catalog, the overlay or the user catalog, so the engines the service shows are read again.
    generation: GenerationWatch,
}

/// The configuration generation the daemon last reported (`configuration.generation`).
#[derive(Default)]
pub(crate) struct GenerationWatch(Mutex<Option<u64>>);

impl GenerationWatch {
    /// Whether `now` is another generation than the one last seen. The first one seen is a start, not
    /// a change: the service read the files when it was opened or bound. A status with none says
    /// nothing and changes nothing.
    pub(crate) fn moved(&self, now: Option<u64>) -> bool {
        let Some(now) = now else {
            return false;
        };
        self.0
            .lock_recover()
            .replace(now)
            .is_some_and(|before| before != now)
    }
}

impl CatalogLink {
    /// A link for `service`, which was opened on the catalog of `app`, with nothing settled yet.
    pub(crate) fn of(
        service: &ProductService,
        app: &AppConfig,
        daemon: &Arc<Mutex<Option<DaemonChild>>>,
    ) -> Self {
        Self {
            service: service.clone(),
            socket: app.socket.clone(),
            own: app.catalog_path(),
            daemon: Arc::clone(daemon),
            gate: Mutex::new(()),
            standing: Mutex::new(Standing::Own),
            generation: GenerationWatch::default(),
        }
    }

    /// A status the poller has just read. A change of catalog reaches the window as a product
    /// event; a poll has nobody to refuse, so it says nothing of it.
    pub(crate) fn status_seen(&self, status: &StatusDto) {
        self.settle_now(Some(published_by(status)));
        let generation = status.configuration.as_ref().map(|dto| dto.generation);
        if self.generation.moved(generation) {
            // The daemon reloaded what it runs on: the engines of the files are read again, as the
            // daemon reads them now. A read that fails leaves the snapshot as it was and is kept by
            // the service, whose Engines facts carry it to the shell's log.
            // best effort: the failure is the service's to keep, not the poller's to report
            let _ = self.service.reread_catalog();
        }
    }

    /// A fresh read of `GET /status`: what the start and the door settle on. `None` for a daemon
    /// that answers nothing.
    pub(crate) fn look(&self, client: &ControlClient) -> Option<Moved> {
        let published = client.status().ok().map(|status| published_by(&status));
        self.settle_now(published)
    }

    /// The doors of a write: a fresh look at the daemon, the refusals of its standing, the refusal
    /// of a window that was showing another file than the daemon names now, then the file's
    /// presence and owner. The binding it returns is the one the write is pinned to.
    pub(crate) fn door(
        &self,
        client: &ControlClient,
        need: Need,
    ) -> Result<CatalogBinding, DesktopError> {
        let moved = self.look(client);
        let standing = self.standing.lock_recover().clone();
        if let Standing::Refused(refusal) = &standing {
            return Err(self.refusal(refusal.clone()));
        }
        if let Some(Moved { from, to }) = moved {
            return Err(DesktopError::CatalogMoved { from, to });
        }
        let binding = self.service.binding();
        if !binding.catalog.exists() {
            self.make_or_refuse_missing(need, &standing, &binding)?;
        }
        match need {
            Need::Catalog | Need::Setup => ensure_rewritable(&binding.catalog)?,
            Need::Roles if binding.user_catalog == UserCatalog::Unknown => {
                return Err(DesktopError::UserCatalogUnknown {
                    socket: self.socket.clone(),
                });
            }
            Need::Roles => {}
        }
        Ok(binding)
    }

    /// The catalog of a write is not there. The setup's first write makes the starter catalog when
    /// the file is the one `app.toml` names for this core and no daemon is held, which is a first
    /// run: not a daemon this core owns that names nothing usable, and not a file an external
    /// daemon named earlier and has left behind. Any other write is refused for its path.
    fn make_or_refuse_missing(
        &self,
        need: Need,
        standing: &Standing,
        binding: &CatalogBinding,
    ) -> Result<(), DesktopError> {
        let first_run = *standing == Standing::Own
            && binding.catalog == self.own
            && self.held() == Held::Nobody;
        if need != Need::Setup || !first_run {
            return Err(DesktopError::CatalogMissing {
                path: binding.catalog.clone(),
            });
        }
        self.service
            .make_starter_catalog(binding)
            .map_err(|source| DesktopError::Product {
                source: DesktopError::cause(source),
            })
    }

    /// The door of a restart: the daemon on the socket is about to be stopped and replaced by one
    /// of this core, which loads the file of `app.toml`. A daemon this core started runs that file
    /// whatever it says. Any other daemon must say that it runs it: one on another file, or one
    /// that names none, would have its catalog changed under it, and it is left running. A daemon
    /// that does not answer is nothing to replace. Nothing is bound or moved: this only reads.
    pub(crate) fn restart_door(&self, client: &ControlClient) -> Result<(), DesktopError> {
        if self.held() == Held::Ours {
            return Ok(());
        }
        let Ok(status) = client.status() else {
            return Ok(());
        };
        let socket = self.socket.clone();
        match published_by(&status) {
            Published::Catalog { catalog, .. } if same_file(&catalog, &self.own) => Ok(()),
            Published::Catalog { catalog, .. } => Err(DesktopError::RestartOtherCatalog {
                socket,
                runs: catalog,
                catalog: self.own.clone(),
            }),
            Published::Older | Published::NoCatalogFile | Published::Unusable { .. } => {
                Err(DesktopError::RestartCatalogUnknown {
                    socket,
                    catalog: self.own.clone(),
                })
            }
        }
    }

    /// The binding of the service moves to what `published` settles on. `Some` when the catalog
    /// the window shows is another file now.
    fn settle_now(&self, published: Option<Published>) -> Option<Moved> {
        let _one_at_a_time = self.gate.lock_recover();
        let (standing, binding) = settle(published, self.held(), &self.own);
        *self.standing.lock_recover() = standing;
        let binding = binding?;
        let to = binding.catalog.clone();
        let previous = self.service.bind(binding)?;
        (previous.catalog != to).then_some(Moved {
            from: previous.catalog,
            to,
        })
    }

    /// Who started the daemon behind the socket, from the cell. No lock is held after the copy.
    fn held(&self) -> Held {
        let owned = self
            .daemon
            .lock_recover()
            .as_ref()
            .map(DaemonChild::is_owned);
        match owned {
            Some(true) => Held::Ours,
            Some(false) => Held::Foreign,
            None => Held::Nobody,
        }
    }

    /// The refusal in the words a window shows.
    fn refusal(&self, refusal: Refusal) -> DesktopError {
        let socket = self.socket.clone();
        match refusal {
            Refusal::Older => DesktopError::AttachedCatalogUnknown {
                socket,
                catalog: self.own.clone(),
            },
            Refusal::NoCatalogFile => DesktopError::DaemonWithoutCatalogFile { socket },
            Refusal::Unusable { path, why } => {
                DesktopError::CatalogPathUnusable { socket, path, why }
            }
            Refusal::Silent => DesktopError::AttachedDaemonSilent { socket },
        }
    }
}

/// Whether two paths name one file: the same path, or the same file once links are followed.
fn same_file(left: &Path, right: &Path) -> bool {
    left == right
        || matches!(
            (std::fs::canonicalize(left), std::fs::canonicalize(right)),
            (Ok(left), Ok(right)) if left == right
        )
}

/// Whether this user may rewrite `catalog` as the product service does: replace the file where it
/// is (through a symlink to its target) by one of this user's own. A file of another user would
/// change hands, and one this user cannot open for writing is read-only on purpose. The directory
/// is not asked: a rewrite that cannot make its temporary file there fails on its own, writes
/// nothing, and says which path.
pub(crate) fn ensure_rewritable(catalog: &Path) -> Result<(), DesktopError> {
    let target = crate::platform::fs::resolve_symlink(catalog);
    #[cfg(unix)]
    if std::fs::metadata(&target)
        .is_ok_and(|metadata| !crate::platform::fs::owned_by_current_user(&metadata))
    {
        return Err(DesktopError::CatalogNotOurs {
            path: catalog.to_path_buf(),
        });
    }
    std::fs::OpenOptions::new()
        .append(true)
        .open(&target)
        .map(drop)
        .map_err(|_| DesktopError::CatalogReadOnly {
            path: catalog.to_path_buf(),
        })
}
