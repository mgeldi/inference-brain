//! The role writes of the user catalog: what lands in the file, what is refused, and what the
//! daemon makes of it. Every test injects its own user configuration directory
//! (`host_config::with_user_config_home`) and works inside a `TempDir`: nothing reads the
//! developer's home, and the shared catalog is compared byte for byte to prove it stays untouched.
//!
//! The service is called through `run_action`, synchronously: the user configuration directory is
//! a thread-local injection, and a job thread would not see it.

use super::*;
use crate::host_config::with_user_config_home;
use crate::product::jobs::JobHandle;
use crate::testkit::TempDir;
use serde_json::Value;

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

/// A llama.cpp row. `extra` lines come before `args`.
fn row(key: &str, extra: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"test\"\n{extra}args = []\n\n"
    )
}

/// The shared catalog: `alpha` has the built-in `qwen` mode table (`thinking`, `instruct`),
/// `plain` has none, and one role comes from this file.
fn shared_catalog() -> String {
    let settings = "[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"shared-models\"\nprompt_cache = false\n\n";
    let backends =
        "[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/shared-server\"\n\n";
    let presets = "[presets.balanced]\nargs = []\n\n";
    let roles =
        "[roles]\n# a role of the machine, not of this user\napproval = { model = \"plain\" }\n\n";
    format!(
        "{settings}{backends}{presets}{roles}{}{}",
        row("alpha", "runtime_mode_profile = \"qwen\"\n"),
        row("plain", "")
    )
}

/// A user catalog a person wrote: a comment above the file, a comment above an entry, a comment
/// beside it, another table, and a role in the block form.
fn user_catalog() -> &'static str {
    "# my own catalog, by hand\n\
     [roles]\n\
     # the coder role\n\
     coder = { model = \"alpha\", mode = \"thinking\" } # the mode word\n\
     chat = { model = \"plain\" }\n\
     \n\
     [presets.deep]\n\
     args = [\"-np\", \"4\"]\n"
}

struct Workspace {
    tmp: TempDir,
    paths: ProductPaths,
    service: ProductService,
}

impl Workspace {
    /// A service on the shared catalog, with `user` as the user catalog's text (`None`: the file is
    /// not there). Every call runs inside `write`, which injects the user configuration directory.
    fn new(user: Option<&str>) -> Self {
        let tmp = TempDir::new("product-roles");
        let paths = ProductPaths::from_root(tmp.join("app"));
        tmp.write("app/inference-brain.models.toml", shared_catalog());
        if let Some(user) = user {
            tmp.write("config-home/inference-brain/catalog.toml", user);
        }
        let service = ProductService::open_with_validator(
            paths.clone(),
            "unused-control-binary".into(),
            Arc::new(AcceptAll),
        )
        .unwrap();
        Self {
            tmp,
            paths,
            service,
        }
    }

    fn user_path(&self) -> PathBuf {
        self.tmp.join("config-home/inference-brain/catalog.toml")
    }

    fn user_text(&self) -> String {
        std::fs::read_to_string(self.user_path()).unwrap_or_else(|error| {
            panic!("read {}: {error}", self.user_path().display());
        })
    }

    fn shared_text(&self) -> String {
        std::fs::read_to_string(&self.paths.catalog).unwrap()
    }

    fn job(&self) -> JobHandle {
        self.service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"))
    }

    /// One action, run to its end: the value and the line the job ends with.
    fn run(&self, action: ProductAction) -> Result<(Value, String), ProductError> {
        let job = self.job();
        self.service.run_action(action, &job)
    }

    /// Runs `body` with the user catalog at this workspace's configuration directory.
    fn write<T>(&self, body: impl FnOnce() -> T) -> T {
        with_user_config_home(&self.tmp.join("config-home"), body)
    }
}

fn set_role(name: &str, model: &str, mode: Option<&str>) -> ProductAction {
    ProductAction::SetRole {
        name: name.into(),
        model: model.into(),
        mode: mode.map(str::to_owned),
    }
}

fn clear_role(name: &str) -> ProductAction {
    ProductAction::ClearRole { name: name.into() }
}

/// The role names of the user catalog text, as the catalog reader sees them.
fn user_role_names(text: &str) -> Vec<String> {
    let root = text.parse::<toml::Table>().unwrap();
    root.get("roles")
        .and_then(toml::Value::as_table)
        .map(|roles| roles.keys().cloned().collect())
        .unwrap_or_default()
}

// ---- the writes ---------------------------------------------------------------------------

#[test]
fn set_role_writes_the_user_catalog_and_keeps_comments() {
    let workspace = Workspace::new(Some(user_catalog()));
    workspace.write(|| {
        let (value, message) = workspace
            .run(set_role("worker", "plain", None))
            .expect("the write succeeds");
        assert_eq!(value["role"], "worker");
        assert_eq!(value["model"], "plain");
        assert!(value["mode"].is_null(), "no mode: {value}");
        assert_eq!(value["mode_conflict"], false);
        assert_eq!(
            PathBuf::from(value["path"].as_str().unwrap()),
            workspace.user_path()
        );
        assert!(message.contains("worker"), "{message}");

        let after = workspace.user_text();
        // Every line the person wrote is still there, in its own spelling.
        for line in [
            "# my own catalog, by hand",
            "# the coder role",
            "coder = { model = \"alpha\", mode = \"thinking\" } # the mode word",
            "chat = { model = \"plain\" }",
            "[presets.deep]",
            "args = [\"-np\", \"4\"]",
        ] {
            assert!(after.contains(line), "{line:?} lost from:\n{after}");
        }
        assert!(after.contains("worker = { model = \"plain\" }"), "{after}");
        assert_eq!(
            user_role_names(&after),
            ["chat", "coder", "worker"],
            "the file's roles"
        );
        assert!(
            workspace
                .shared_text()
                .contains("# a role of the machine, not of this user"),
            "the shared catalog keeps its own roles"
        );
    });
}

#[test]
fn a_role_naming_an_unknown_model_is_a_typed_error() {
    let workspace = Workspace::new(Some(user_catalog()));
    let before = workspace.user_text();
    workspace.write(|| {
        let error = workspace
            .run(set_role("coder", "ghost", None))
            .expect_err("a role of no model is refused");
        let ProductError::RoleCandidate { source, .. } = &error else {
            panic!("expected the loader's refusal, got {error}");
        };
        let source = source
            .get()
            .downcast_ref::<ConfigError>()
            .unwrap_or_else(|| panic!("the cause is not a ConfigError: {source}"));
        assert!(
            matches!(source, ConfigError::UserCatalog { source, .. }
                if matches!(&**source, ConfigError::RoleModelMissing { role, model }
                    if role == "coder" && model == "ghost")),
            "{source}"
        );
        assert_eq!(workspace.user_text(), before, "nothing was written");
    });
}

#[test]
fn a_role_mode_the_model_has_not_is_a_typed_error() {
    let workspace = Workspace::new(Some(user_catalog()));
    workspace.write(|| {
        let error = workspace
            .run(set_role("deep", "plain", Some("thinking")))
            .expect_err("a mode the row has no table for is refused");
        assert!(
            error
                .to_string()
                .contains("asks model `plain` for mode `thinking`"),
            "{error}"
        );
    });
}

#[test]
fn two_roles_on_one_model_in_different_modes_are_allowed_and_reported() {
    let workspace = Workspace::new(Some(user_catalog()));
    workspace.write(|| {
        let (value, message) = workspace
            .run(set_role("deep", "alpha", Some("instruct")))
            .expect("two modes of one model are the catalog's own business");
        assert_eq!(value["mode_conflict"], true, "{value}");
        let others: Vec<&str> = value["other_roles"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|role| role["name"].as_str().expect("a name"))
            .collect();
        assert_eq!(others, ["coder"], "{value}");
        assert_eq!(
            value["other_roles"][0]["mode"].as_str(),
            Some("thinking"),
            "{value}"
        );
        assert!(message.contains("restarts"), "{message}");

        // The same mode as one of them is a conflict with the other: the model has two modes.
        let (again, words) = workspace
            .run(set_role("worker", "alpha", Some("thinking")))
            .expect("allowed");
        assert_eq!(again["mode_conflict"], true, "{again}");
        assert!(
            words.contains("instruct") && words.contains("restarts"),
            "{words}"
        );

        // A model whose other roles ask no mode of their own is no conflict: the report lists them
        // across both catalogs, and the modes say why none of them costs a restart.
        let (alone, _) = workspace
            .run(set_role("helper", "plain", None))
            .expect("allowed");
        assert_eq!(alone["mode_conflict"], false, "{alone}");
        let names: Vec<&str> = alone["other_roles"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|role| role["name"].as_str().expect("a name"))
            .collect();
        assert_eq!(names, ["approval", "chat"], "{alone}");
        assert!(
            alone["other_roles"]
                .as_array()
                .expect("a list")
                .iter()
                .all(|role| role["mode"].is_null()),
            "{alone}"
        );
    });
}

// ---- the removal -----------------------------------------------------------------------------

#[test]
fn clear_role_removes_only_that_key() {
    let workspace = Workspace::new(Some(user_catalog()));
    workspace.write(|| {
        let (value, message) = workspace
            .run(clear_role("coder"))
            .expect("the removal succeeds");
        assert_eq!(value["role"], "coder");
        assert_eq!(
            PathBuf::from(value["path"].as_str().unwrap()),
            workspace.user_path()
        );
        assert!(message.contains("coder"), "{message}");

        let after = workspace.user_text();
        // The entry's line is gone; the comment above it is the person's, and stays.
        assert_eq!(
            after,
            "# my own catalog, by hand\n\
             [roles]\n\
             # the coder role\n\
             chat = { model = \"plain\" }\n\
             \n\
             [presets.deep]\n\
             args = [\"-np\", \"4\"]\n"
        );
        assert_eq!(user_role_names(&after), ["chat"], "only that key went");
    });
}

#[test]
fn clear_role_refuses_a_role_the_user_catalog_does_not_own() {
    let workspace = Workspace::new(Some(user_catalog()));
    let before = workspace.user_text();
    workspace.write(|| {
        // The machine's own role: removing it would mean writing the shared catalog.
        let shared = workspace
            .run(clear_role("approval"))
            .expect_err("a role of the shared catalog is not the user's to clear");
        assert!(
            matches!(shared, ProductError::RoleOfSharedCatalog { ref name } if name == "approval"),
            "{shared}"
        );
        // A name no catalog states.
        let nothing = workspace
            .run(clear_role("ghost"))
            .expect_err("no role of that name");
        assert!(
            matches!(nothing, ProductError::RoleNotSet { ref name } if name == "ghost"),
            "{nothing}"
        );
        assert_eq!(workspace.user_text(), before, "nothing was written");
    });
}

#[test]
fn the_shared_catalog_is_never_written() {
    let workspace = Workspace::new(Some(user_catalog()));
    let before = workspace.shared_text();
    workspace.write(|| {
        workspace.run(set_role("worker", "plain", None)).unwrap();
        workspace.run(set_role("coder", "alpha", None)).unwrap();
        workspace.run(clear_role("chat")).unwrap();
    });
    assert_eq!(workspace.shared_text(), before, "byte for byte");
}

#[test]
fn the_role_write_leaves_no_staged_file_behind() {
    let workspace = Workspace::new(Some(user_catalog()));
    workspace.write(|| {
        workspace.run(set_role("worker", "plain", None)).unwrap();
        workspace.run(clear_role("worker")).unwrap();
    });
    for directory in [
        workspace.paths.staging.clone(),
        workspace.user_path().parent().expect("a directory").into(),
    ] {
        let left: Vec<String> = std::fs::read_dir(&directory)
            .unwrap_or_else(|error| panic!("read {}: {error}", directory.display()))
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with('.'))
            .collect();
        assert!(
            left.is_empty(),
            "staged files left in {directory:?}: {left:?}"
        );
    }
}

// ---- where the file is, and what the daemon makes of it ----------------------------------------

#[test]
fn set_role_creates_the_user_catalog_when_there_is_none() {
    let workspace = Workspace::new(None);
    workspace.write(|| {
        workspace
            .run(set_role("coder", "alpha", Some("thinking")))
            .expect("a first role makes the file");
        let after = workspace.user_text();
        assert!(after.contains("[roles]"), "{after}");
        assert!(
            after.contains("coder = { model = \"alpha\", mode = \"thinking\" }"),
            "{after}"
        );
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(workspace.user_path())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o077,
            0,
            "a private file, not a public one: {mode:#o}"
        );
    });
}

#[test]
fn a_catalog_that_is_also_the_user_catalog_is_refused() {
    // The owner pointed the product's catalog at the very file the loader reads as the user
    // catalog: writing a "role of the user catalog" here would write the shared file.
    let temp = TempDir::new("product-roles-same");
    let config_home = temp.join("config-home");
    let user = temp.write("config-home/inference-brain/catalog.toml", shared_catalog());
    let paths = ProductPaths::from_root(temp.join("app"));
    std::fs::create_dir_all(&paths.root).unwrap();
    std::os::unix::fs::symlink(&user, &paths.catalog).unwrap();
    let service = ProductService::open_existing(paths, "unused-control-binary".into()).unwrap();

    with_user_config_home(&config_home, || {
        let job = service.inner.jobs.create("test", temp.join("job.log"));
        let error = service
            .run_action(set_role("coder", "alpha", None), &job)
            .expect_err("the shared catalog is not written");
        assert!(
            matches!(error, ProductError::UserCatalogIsShared),
            "{error}"
        );
    });
}

#[test]
fn the_daemon_reload_picks_the_change_up() {
    let workspace = Workspace::new(Some(user_catalog()));
    workspace.write(|| {
        // The daemon's refresher watches the file `Config::load` names as this user's catalog, and
        // reloads the catalog when its identity moves (`control_plane::ControlPlane::reload_config`
        // and `control_plane::user_catalog_tests`). So: the same path, a new identity, and the
        // same loader the reload calls.
        let watched = Config::load(&workspace.paths.catalog)
            .expect("the shared catalog loads")
            .user_catalog_path()
            .expect("this user has a catalog")
            .to_path_buf();
        assert_eq!(watched, workspace.user_path());
        let before = crate::model_profile::file_identity(&watched);

        workspace
            .run(set_role("deep", "alpha", Some("instruct")))
            .expect("the write lands in the watched file");

        assert_ne!(
            crate::model_profile::file_identity(&watched),
            before,
            "the stamp moved, so the reload parses"
        );
        let loaded = Config::load(&workspace.paths.catalog).expect("the catalog loads");
        let deep = loaded
            .roles_of("alpha")
            .into_iter()
            .find(|role| role.name == "deep")
            .expect("the daemon's catalog has the role");
        assert_eq!(deep.mode.as_deref(), Some("instruct"));
        assert!(
            loaded
                .roles_of("alpha")
                .into_iter()
                .any(|role| role.name == "coder"),
            "the person's own role is still there"
        );
    });
}

// ---- the forms a hand-written file comes in -----------------------------------------------------

#[test]
fn set_role_keeps_the_form_of_a_roles_sub_table() {
    let workspace = Workspace::new(Some(
        "# by hand, in blocks\n[roles.coder]\nmodel = \"alpha\"\nmode = \"thinking\" # the word\n",
    ));
    workspace.write(|| {
        workspace
            .run(set_role("coder", "plain", None))
            .expect("the block form is edited in place");
        let after = workspace.user_text();
        assert_eq!(
            after, "# by hand, in blocks\n[roles.coder]\nmodel = \"plain\"\n",
            "the entry keeps its table; the mode the action drops goes with it"
        );
    });
}

#[test]
fn set_role_keeps_a_file_that_uses_windows_line_endings() {
    let workspace = Workspace::new(Some(
        "[roles]\r\ncoder = { model = \"alpha\" } # mine\r\nchat = { model = \"plain\" }\r\n",
    ));
    workspace.write(|| {
        workspace
            .run(set_role("worker", "alpha", Some("thinking")))
            .expect("the write succeeds");
        let after = workspace.user_text();
        assert_eq!(
            after,
            "[roles]\r\ncoder = { model = \"alpha\" } # mine\r\nchat = { model = \"plain\" }\r\nworker = { model = \"alpha\", mode = \"thinking\" }\r\n",
            "the file's own line endings, and its comments, are untouched"
        );
    });
}

#[test]
fn a_role_name_the_catalog_refuses_is_a_typed_error() {
    let workspace = Workspace::new(Some(user_catalog()));
    workspace.write(|| {
        let error = workspace
            .run(set_role("bad name", "alpha", None))
            .expect_err("a name with a space is no role name");
        assert!(
            error.to_string().contains("role name must use only ASCII"),
            "{error}"
        );
    });
}

#[test]
fn set_role_adds_a_roles_table_to_a_user_catalog_that_has_none() {
    let workspace = Workspace::new(Some(
        "# my own presets\n[presets.deep]\nargs = [\"-np\", \"4\"]\n",
    ));
    workspace.write(|| {
        workspace
            .run(set_role("coder", "alpha", Some("thinking")))
            .expect("the file gains the table");
        assert_eq!(
            workspace.user_text(),
            "# my own presets\n[presets.deep]\nargs = [\"-np\", \"4\"]\n\n[roles]\ncoder = { model = \"alpha\", mode = \"thinking\" }\n",
            "the person's text is untouched and the roles table joins it at the end"
        );
    });
}

#[test]
fn set_role_adds_an_entry_among_root_dotted_role_keys() {
    let workspace = Workspace::new(Some(
        "# dotted, as the owner writes it\nroles.coder = { model = \"alpha\" }\n[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"own-models\"\nprompt_cache = false\n",
    ));
    workspace.write(|| {
        workspace
            .run(set_role("chat", "plain", None))
            .expect("the dotted form is edited in its own form");
        let after = workspace.user_text();
        assert!(
            after.contains(
                "roles.coder = { model = \"alpha\" }\nroles.chat = { model = \"plain\" }\n"
            ),
            "{after}"
        );
        assert!(
            after.starts_with("# dotted, as the owner writes it\n"),
            "{after}"
        );
        assert!(
            after.contains("[settings]\ndefault_model = \"alpha\""),
            "{after}"
        );
    });
}

#[test]
fn set_role_adds_an_entry_below_the_role_blocks() {
    let workspace = Workspace::new(Some(
        "[roles.coder]\nmodel = \"alpha\"\nmode = \"thinking\"\n\n[roles.chat]\nmodel = \"plain\"\n",
    ));
    workspace.write(|| {
        workspace
            .run(set_role("worker", "alpha", Some("instruct")))
            .expect("the block form gains a block");
        assert_eq!(
            workspace.user_text(),
            "[roles.coder]\nmodel = \"alpha\"\nmode = \"thinking\"\n\n[roles.chat]\nmodel = \"plain\"\n\n[roles.worker]\nmodel = \"alpha\"\nmode = \"instruct\"\n\n",
            "the blocks keep their shape, and the new one follows them"
        );
    });
}

#[test]
fn set_role_adds_an_entry_to_an_inline_roles_table() {
    let workspace = Workspace::new(Some(
        "roles = { coder = { model = \"alpha\" } } # one line\n",
    ));
    workspace.write(|| {
        workspace
            .run(set_role("chat", "plain", None))
            .expect("an inline roles table is edited in place");
        assert_eq!(
            workspace.user_text(),
            "roles = { coder = { model = \"alpha\" }, chat = { model = \"plain\" } } # one line\n",
            "the entry joins the braces, the comment stays"
        );
    });
}
