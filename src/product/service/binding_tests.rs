//! A change holds to one catalog from the moment it is queued to the moment it writes: the file a
//! service is pointed at can move (the daemon of a desktop shell is reloaded onto another
//! catalog), and a change made for the old file is refused, never written into the new one. The
//! pin is the path the change was queued on and the bytes it read; what refuses it is typed.
//!
//! The mid-job cases stand a job still inside its validator (a gate the test opens), which is the
//! window a re-point could land in: the text has been read from the old file and the write is yet
//! to come.

use super::*;
use crate::product::{CatalogState, JobStatus};
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::sync::mpsc::{Receiver, Sender, channel};

/// A validator that stands the job still until the test lets it go.
pub(super) struct Gated {
    entered: Mutex<Sender<()>>,
    release: Mutex<Receiver<()>>,
}

impl Gated {
    /// The validator, the receiver that hears it is entered and the sender that lets it go.
    pub(super) fn new() -> (Self, Receiver<()>, Sender<()>) {
        let (entered, enter) = channel();
        let (release, held) = channel();
        let gated = Self {
            entered: Mutex::new(entered),
            release: Mutex::new(held),
        };
        (gated, enter, release)
    }
}

impl CatalogValidator for Gated {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        // best effort: a test that stopped listening has nothing left to tell
        let _ = self.entered.lock_recover().send(());
        // the answer does not matter: a dropped sender or the patience lets the job go
        let _ = self.release.lock_recover().recv_timeout(PATIENCE);
        Ok(())
    }
}

/// A catalog with one model (so a write is validated), `default_port` telling which file it is.
fn catalog(port: u16) -> String {
    format!(
        "[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\ndefault_port = {port}\n\
         model_dir = \"models\"\nprompt_cache = false\n\n\
         [backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n\
         [presets.balanced]\nargs = []\n\n\
         [[models]]\nkey = \"alpha\"\nfile = \"alpha.gguf\"\nalias = \"alpha\"\npurpose = \"test\"\n\
         context = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\n\
         backend_kind = \"llama-cpp\"\nhint = \"test\"\nargs = []\n"
    )
}

struct Run {
    tmp: TempDir,
    service: ProductService,
    enter: Receiver<()>,
    release: Sender<()>,
}

impl Run {
    /// A service opened on catalog `first` (port 8081); `second` (port 9090) is another file.
    fn new() -> Self {
        let tmp = TempDir::new("product-binding");
        tmp.write("first/catalog.toml", catalog(8081));
        tmp.write("second/catalog.toml", catalog(9090));
        let (validator, enter, release) = Gated::new();
        let mut paths = ProductPaths::from_root(tmp.join("data"));
        paths.catalog = tmp.join("first/catalog.toml");
        let service =
            ProductService::open_with_validator(paths, "unused".into(), Arc::new(validator))
                .expect("a service");
        Self {
            tmp,
            service,
            enter,
            release,
        }
    }

    fn first(&self) -> PathBuf {
        self.tmp.join("first/catalog.toml")
    }

    fn second(&self) -> PathBuf {
        self.tmp.join("second/catalog.toml")
    }

    fn text(path: &Path) -> String {
        std::fs::read_to_string(path).expect("a catalog")
    }

    /// Waits for the job `id` to end and returns its snapshot.
    fn ended(&self, id: &str) -> crate::product::JobSnapshot {
        let mut found = None;
        wait_until("the job ends", PATIENCE, || {
            found = self
                .service
                .snapshot()
                .jobs
                .into_iter()
                .find(|job| job.id == id)
                .filter(|job| !matches!(job.status, JobStatus::Queued | JobStatus::Running));
            found.is_some()
        });
        found.expect("the job ended")
    }

    /// Lets the job standing in the validator go, once it is there.
    #[cfg(unix)]
    fn let_go(&self) {
        self.enter
            .recv_timeout(PATIENCE)
            .expect("the job reached its validator");
        // best effort: a job that has gone already needs no release
        let _ = self.release.send(());
    }
}

fn settings() -> ProductAction {
    ProductAction::SaveSettings {
        settings: serde_json::json!({"default_port": 8082}),
    }
}

#[test]
fn a_change_under_way_is_refused_when_the_service_moves_to_another_catalog() {
    let run = Run::new();
    let id = run.service.dispatch(settings()).expect("queued");
    run.enter
        .recv_timeout(PATIENCE)
        .expect("the job is inside its validator, past the read of the first catalog");
    // the daemon is reloaded onto another catalog while the job stands there
    assert!(
        run.service
            .bind(CatalogBinding::of(&run.second()))
            .is_some()
    );
    run.release.send(()).expect("release");
    let job = run.ended(&id);
    assert_eq!(job.status, JobStatus::Failed);
    let words = job.error.unwrap_or_default();
    assert!(
        words.contains("moved") && words.contains("nothing was written"),
        "the refusal says so: {words}"
    );
    assert!(
        Run::text(&run.first()).contains("default_port = 8081"),
        "text of the old file never reached the new one, nor changed the old"
    );
    assert!(Run::text(&run.second()).contains("default_port = 9090"));
}

#[test]
fn a_change_queued_for_one_catalog_is_refused_when_it_starts_on_another() {
    let run = Run::new();
    let pinned = run.service.binding();
    // the change waited behind a long job; meanwhile the service moved
    run.service.bind(CatalogBinding::of(&run.second()));
    let id = run
        .service
        .dispatch_pinned(settings(), pinned)
        .expect("queued");
    let job = run.ended(&id);
    assert_eq!(job.status, JobStatus::Failed);
    assert!(job.error.unwrap_or_default().contains("moved"));
    assert!(Run::text(&run.first()).contains("default_port = 8081"));
    assert!(Run::text(&run.second()).contains("default_port = 9090"));
}

#[test]
fn a_whole_text_save_is_pinned_like_a_field_edit() {
    let run = Run::new();
    let id = run
        .service
        .dispatch(ProductAction::SaveCatalog {
            toml: catalog(7000),
        })
        .expect("queued");
    run.enter
        .recv_timeout(PATIENCE)
        .expect("inside the validator");
    run.service.bind(CatalogBinding::of(&run.second()));
    run.release.send(()).expect("release");
    assert_eq!(run.ended(&id).status, JobStatus::Failed);
    assert!(Run::text(&run.second()).contains("default_port = 9090"));
    assert!(Run::text(&run.first()).contains("default_port = 8081"));
}

#[test]
fn a_catalog_replaced_under_a_change_is_not_overwritten() {
    let run = Run::new();
    let id = run.service.dispatch(settings()).expect("queued");
    run.enter
        .recv_timeout(PATIENCE)
        .expect("inside the validator");
    // somebody replaces the file the job read
    std::fs::write(run.first(), catalog(5555)).expect("replace");
    run.release.send(()).expect("release");
    let job = run.ended(&id);
    assert_eq!(job.status, JobStatus::Failed);
    assert!(
        job.error.unwrap_or_default().contains("changed while"),
        "the refusal says the file changed"
    );
    assert!(
        Run::text(&run.first()).contains("default_port = 5555"),
        "what the other writer wrote is still there"
    );
}

#[test]
fn a_bind_shows_the_new_catalog_to_a_window_and_says_what_it_replaced() {
    let run = Run::new();
    let previous = run
        .service
        .bind(CatalogBinding::of(&run.second()))
        .expect("a move");
    assert_eq!(previous.catalog, run.first());
    let snapshot = run.service.snapshot();
    assert_eq!(snapshot.paths.catalog, run.second());
    assert_eq!(snapshot.catalog_state, CatalogState::Present);
    assert!(
        snapshot.catalog.toml.contains("default_port = 9090"),
        "the document is the new file's"
    );
    assert!(
        run.service
            .bind(CatalogBinding::of(&run.second()))
            .is_none(),
        "binding what is bound changes nothing"
    );
    let gone = run.tmp.join("gone/catalog.toml");
    run.service.bind(CatalogBinding::of(&gone));
    assert_eq!(
        run.service.snapshot().catalog_state,
        CatalogState::Missing { path: gone.clone() }
    );
    assert!(!run.service.snapshot().catalog.configured);
    assert!(!gone.exists(), "binding makes no file");
}

#[test]
fn a_catalog_that_does_not_parse_is_said_not_shown_as_the_old_one() {
    let run = Run::new();
    run.tmp.write("broken/catalog.toml", "[settings\n");
    run.service
        .bind(CatalogBinding::of(&run.tmp.join("broken/catalog.toml")));
    let snapshot = run.service.snapshot();
    assert!(
        !snapshot.catalog.configured,
        "the old catalog is not shown for the new path"
    );
    assert!(snapshot.last_error.is_some(), "the window is told why");
}

#[test]
fn a_refresh_that_read_the_old_catalog_does_not_undo_a_move() {
    let run = Run::new();
    let stale = run
        .service
        .read_refresh()
        .expect("a read of the first catalog");
    run.service.bind(CatalogBinding::of(&run.second()));
    run.service.apply_refresh(stale);
    let snapshot = run.service.snapshot();
    assert_eq!(snapshot.paths.catalog, run.second());
    assert!(snapshot.catalog.toml.contains("default_port = 9090"));
}

#[cfg(unix)]
mod on_unix {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn a_symlinked_catalog_stays_a_link_and_keeps_its_mode() {
        let run = Run::new();
        let target = run.tmp.join("dotfiles/catalog.toml");
        run.tmp.write("dotfiles/catalog.toml", catalog(8081));
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).expect("mode");
        let link = run.tmp.join("linked/catalog.toml");
        std::fs::create_dir_all(link.parent().expect("a parent")).expect("dir");
        symlink(&target, &link).expect("a link");
        run.service.bind(CatalogBinding::of(&link));
        let id = run.service.dispatch(settings()).expect("queued");
        run.let_go();
        assert_eq!(run.ended(&id).status, JobStatus::Succeeded);
        assert!(
            std::fs::symlink_metadata(&link)
                .expect("the link")
                .is_symlink(),
            "the link is still a link"
        );
        assert!(
            Run::text(&target).contains("default_port = 8082"),
            "the target was rewritten"
        );
        let mode = std::fs::metadata(&target)
            .expect("target")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o644, "the file keeps the mode its owner gave it");
    }

    /// A service whose roles go to `user` (the file the daemon names), with this thread's own
    /// configuration directory somewhere else.
    fn role_run(user: Option<UserCatalog>) -> (Run, PathBuf, PathBuf) {
        let run = Run::new();
        let own_home = run.tmp.join("own-home");
        let daemon_user = run.tmp.join("daemon-home/catalog.toml");
        if let Some(user) = user {
            let user = match user {
                UserCatalog::Named(_) => UserCatalog::Named(daemon_user.clone()),
                other => other,
            };
            run.service.bind(CatalogBinding {
                catalog: run.first(),
                user_catalog: user,
                local_config: None,
            });
        }
        (run, own_home, daemon_user)
    }

    fn set_role(run: &Run) -> Result<(serde_json::Value, String), ProductError> {
        let job = run
            .service
            .inner
            .jobs
            .create("test", run.tmp.join("job.log"));
        run.service.run_action(
            ProductAction::SetRole {
                name: "coder".into(),
                model: "alpha".into(),
                mode: None,
            },
            &job,
        )
    }

    #[test]
    fn a_role_lands_in_the_user_catalog_the_binding_names() {
        let (run, own_home, daemon_user) = role_run(Some(UserCatalog::Named(PathBuf::new())));
        crate::host_config::with_user_config_home(&own_home, || set_role(&run))
            .expect("the role is written");
        assert!(
            Run::text(&daemon_user).contains("coder"),
            "the role is in the daemon's user catalog"
        );
        assert!(
            !own_home.join("inference-brain/catalog.toml").exists(),
            "and not in the one this process's environment would name"
        );
    }

    #[test]
    fn a_role_has_no_file_when_the_daemon_publishes_no_user_catalog() {
        let (run, own_home, _) = role_run(Some(UserCatalog::Unknown));
        let error = crate::host_config::with_user_config_home(&own_home, || set_role(&run))
            .expect_err("nowhere to write");
        assert!(matches!(error, ProductError::UserCatalogUnknown), "{error}");
        assert!(!own_home.join("inference-brain/catalog.toml").exists());
    }
}
