//! The doors of the update of the app itself: what the window shows of it, the daily look, the
//! download of the newer version as a job, and what replaces the app once it has ended.
//! The rules are `product::app_update`.

use super::ProductService;
use super::actions::ActionResult;
use crate::product::app_update::{
    AppRestart, AppUpdate, AppUpdateError, Kept, Ready, UpdateWay, Version, file_of, newest, way_of,
};
use crate::product::archive;
use crate::product::engine_facts::{FeedError, GitHubApi};
use crate::product::jobs::JobHandle;
use crate::product::types::ProductPlatform;
use crate::product::{ProductError, storage};
use crate::sync::LockExt;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;

/// The file the state of the updates is kept in, in the folder of the feeds.
const STATE_FILE: &str = "app-update.json";
/// The folder below the data root the newer version is put into.
const FOLDER: &str = "app-update";
const HOUR_MS: u64 = 3_600_000;
/// How long an answer holds before the app looks again by itself.
const LOOK_AGAIN_MS: u64 = 24 * HOUR_MS;

/// What the updates of one service hold: when the last look by itself was tried, in Unix
/// milliseconds, and the newer version that takes over once the app has stopped. A look that got no
/// answer is tried again after an hour. The lock of `tried_ms` is held across one read or write of
/// the state file, never across a request; the other one is a leaf.
#[derive(Debug, Default)]
pub(super) struct AppUpdates {
    tried_ms: Mutex<u64>,
    successor: Mutex<Option<AppRestart>>,
}

/// GitHub in a real build; a test process asks no network.
fn site() -> Result<GitHubApi, FeedError> {
    if cfg!(test) {
        return Err(FeedError::TestProcess);
    }
    GitHubApi::github()
}

impl ProductService {
    fn app_update_file(&self) -> PathBuf {
        self.inner.paths.feeds.join(STATE_FILE)
    }

    fn app_update_kept(&self) -> Kept {
        // best effort: a state that cannot be read is the state of a first start
        storage::read_json_or(&self.app_update_file()).unwrap_or_default()
    }

    /// Changes the kept state, one change at a time.
    fn keep_app_update(&self, change: impl FnOnce(&mut Kept)) -> Result<Kept, ProductError> {
        let _one = self.inner.app_updates.tried_ms.lock_recover();
        let mut kept = self.app_update_kept();
        change(&mut kept);
        storage::write_json_atomic(&self.app_update_file(), &kept)?;
        Ok(kept)
    }

    fn app_dir(&self) -> PathBuf {
        let program = &self.inner.control_binary;
        program.parent().map(PathBuf::from).unwrap_or_default()
    }

    fn app_update_way(&self) -> UpdateWay {
        way_of(&self.app_dir(), &ProductPlatform::current())
    }

    fn shown_app_update(&self, kept: &Kept) -> AppUpdate {
        let newer = kept.newer(Version::running());
        AppUpdate {
            current: env!("CARGO_PKG_VERSION").to_owned(),
            newer: newer.map(|version| version.to_string()),
            way: self.app_update_way(),
            ready: newer.is_some_and(|version| kept.ready_for(version).is_some()),
            automatic: !kept.off,
            checked_ms: kept.checked_ms,
        }
    }

    /// What is known of a newer version of the app. It reads one file and asks nothing.
    #[must_use]
    pub fn app_update(&self) -> AppUpdate {
        self.shown_app_update(&self.app_update_kept())
    }

    /// Switches the daily look on or off.
    ///
    /// # Errors
    ///
    /// When the state file cannot be written.
    pub fn set_app_update_automatic(&self, automatic: bool) -> Result<AppUpdate, ProductError> {
        let kept = self.keep_app_update(|kept| kept.off = !automatic)?;
        Ok(self.shown_app_update(&kept))
    }

    /// Asks for the newest version now. The download of an update that is installed by now is
    /// removed.
    ///
    /// # Errors
    ///
    /// When the release page does not answer, or the state file cannot be written.
    pub fn check_app_update(&self) -> Result<AppUpdate, ProductError> {
        let latest = newest(&site()?)?;
        let kept = self.keep_app_update(|kept| {
            kept.latest = Some(latest.to_string());
            kept.checked_ms = Some(crate::clock::unix_ms());
            if kept.newer(Version::running()).is_none() && kept.ready.take().is_some() {
                self.clear_app_update_folder();
            }
        })?;
        Ok(self.shown_app_update(&kept))
    }

    /// The look the app takes by itself: at most once a day, and not at all when it is switched
    /// off. Answers the version the person is to be told of, once per version.
    #[must_use]
    pub fn look_for_app_update(&self) -> Option<String> {
        let kept = self.app_update_kept();
        if kept.off || !self.app_update_is_due(&kept, crate::clock::unix_ms()) {
            return None;
        }
        // best effort: a look without an answer says nothing and is taken again in an hour
        let newer = self.check_app_update().ok()?.newer?;
        if kept.told.as_deref() == Some(newer.as_str()) {
            return None;
        }
        // best effort: a state that cannot be written tells the same version again
        let _ = self.keep_app_update(|kept| kept.told = Some(newer.clone()));
        Some(newer)
    }

    fn app_update_is_due(&self, kept: &Kept, now: u64) -> bool {
        // A clock set back makes an answer of "tomorrow": it holds nothing back.
        let past = |then: u64, wait: u64| now < then || now - then >= wait;
        let mut tried = self.inner.app_updates.tried_ms.lock_recover();
        let due = kept.checked_ms.is_none_or(|at| past(at, LOOK_AGAIN_MS)) && past(*tried, HOUR_MS);
        if due {
            *tried = now;
        }
        due
    }

    /// Removes a download of an earlier update.
    fn clear_app_update_folder(&self) {
        let folder = self.inner.paths.root.join(FOLDER);
        // best effort: a file that stays takes room and nothing else, and is replaced by the next
        let _ = storage::remove_managed_tree(&self.inner.paths.root, &folder);
    }

    /// `ProductAction::DownloadAppUpdate`: the file of the newer version, checked against the digest
    /// its release lists; the package of Linux is unpacked as well.
    pub(super) fn download_app_update(&self, job: &JobHandle) -> ActionResult {
        let kept = self.app_update_kept();
        let version = kept
            .newer(Version::running())
            .ok_or(AppUpdateError::NothingNewer)?;
        let way = self.app_update_way();
        let file = file_of(&site()?, version, way)?;
        self.clear_app_update_folder();
        let folder = self.inner.paths.root.join(FOLDER);
        let cache = archive::Cache::new(self.inner.paths.downloads.clone());
        let place = archive::Site::new(&folder, &cache);
        let path = match way {
            UpdateWay::Package => archive::fetch_app_package(&file.url, &file.sha256, &place, job)?,
            _ => archive::fetch_app_setup(&file.url, &file.sha256, &place, job)?,
        };
        let version = version.to_string();
        self.keep_app_update(|kept| {
            kept.ready = Some(Ready {
                version: version.clone(),
                path,
                sha256: file.sha256,
            });
        })?;
        Ok((json!({ "version": version }), "Update is ready".into()))
    }

    /// Makes the downloaded version ready to take over: `start_app_update` starts it when the app
    /// has ended its daemon.
    ///
    /// # Errors
    ///
    /// When nothing was downloaded, when the file is not the one that was checked, and when the
    /// installer of the Linux package fails.
    pub(crate) fn begin_app_update(&self) -> Result<(), ProductError> {
        let kept = self.app_update_kept();
        let version = kept
            .newer(Version::running())
            .ok_or(AppUpdateError::NothingNewer)?;
        let ready = kept.ready_for(version).ok_or(AppUpdateError::NotReady)?;
        let successor = match self.app_update_way() {
            UpdateWay::Manual => return Err(AppUpdateError::NotOurs.into()),
            UpdateWay::Package => AppRestart::package(&ready.path, &self.app_dir())?,
            UpdateWay::Setup => {
                archive::verify_sha256(&ready.path, &ready.sha256)
                    .map_err(|_| AppUpdateError::Changed)?;
                AppRestart::setup(&ready.path)
            }
        };
        *self.inner.app_updates.successor.lock_recover() = Some(successor);
        Ok(())
    }

    /// Starts the version `begin_app_update` made ready; nothing when there is none.
    ///
    /// # Errors
    ///
    /// When the operating system does not start it.
    pub(crate) fn start_app_update(&self) -> std::io::Result<()> {
        let successor = self.inner.app_updates.successor.lock_recover().take();
        successor.map_or(Ok(()), AppRestart::start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::ProductPaths;

    fn service(dir: &tempfile::TempDir) -> ProductService {
        let paths = ProductPaths::from_root(dir.path().join("data"));
        ProductService::open(paths, dir.path().join("app").join("ib.exe")).expect("a service")
    }

    #[test]
    fn the_daily_look_waits_a_day_after_an_answer_and_an_hour_after_none() {
        let dir = tempfile::tempdir().expect("a folder");
        let service = service(&dir);
        let day = LOOK_AGAIN_MS;
        let never = Kept::default();
        assert!(service.app_update_is_due(&never, 10 * day));
        assert!(!service.app_update_is_due(&never, 10 * day + HOUR_MS - 1));
        assert!(service.app_update_is_due(&never, 10 * day + HOUR_MS));

        let answered = Kept {
            checked_ms: Some(20 * day),
            ..Kept::default()
        };
        assert!(!service.app_update_is_due(&answered, 21 * day - 1));
        assert!(service.app_update_is_due(&answered, 21 * day));
    }

    #[test]
    fn the_switch_is_kept_and_a_test_process_asks_nobody() {
        let dir = tempfile::tempdir().expect("a folder");
        let service = service(&dir);
        assert!(service.app_update().automatic);
        assert!(
            !service
                .set_app_update_automatic(false)
                .expect("kept")
                .automatic
        );
        assert!(!service.app_update().automatic);
        assert!(service.check_app_update().is_err());
        assert_eq!(service.look_for_app_update(), None);
    }

    #[test]
    fn nothing_is_installed_that_was_not_downloaded_or_was_changed_since() {
        let dir = tempfile::tempdir().expect("a folder");
        let service = service(&dir);
        let refused =
            |service: &ProductService| service.begin_app_update().expect_err("refused").to_string();
        assert_eq!(refused(&service), AppUpdateError::NothingNewer.to_string());

        let newer = "999.0.0".to_owned();
        let kept = |change: &dyn Fn(&mut Kept)| {
            service.keep_app_update(|kept| change(kept)).expect("kept");
        };
        kept(&|kept| kept.latest = Some(newer.clone()));
        assert_eq!(refused(&service), AppUpdateError::NotReady.to_string());

        let path = dir.path().join("setup.exe");
        std::fs::write(&path, "not what was checked").expect("a file");
        kept(&|kept| {
            kept.ready = Some(Ready {
                version: newer.clone(),
                path: path.clone(),
                sha256: "0".repeat(64),
            });
        });
        assert!(service.app_update().ready);
        assert_eq!(refused(&service), AppUpdateError::NotOurs.to_string());
        #[cfg(windows)]
        {
            let app = dir.path().join("app");
            std::fs::create_dir_all(&app).expect("a folder");
            std::fs::write(app.join("uninstall.exe"), "x").expect("a file");
            assert_eq!(refused(&service), AppUpdateError::Changed.to_string());
        }
    }
}
