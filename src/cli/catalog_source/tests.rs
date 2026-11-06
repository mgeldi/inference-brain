//! The lookup of the catalog an `ib` command reads, on temporary directories: each source alone,
//! the order between them, and what is passed over. Nothing here touches the person's own
//! `app.toml`, state or control socket: every place is a value the test names (the s03 guard).

use super::*;
use crate::cli::help::HELP_TEXT;
use crate::testkit::{TempDir, toml_path};

/// A search that finds nothing but the working directory `cwd`.
fn nothing_but(cwd: &Path) -> Search<'_> {
    Search {
        option: None,
        variable: None,
        app_config: None,
        daemon_socket: None,
        working_dir: cwd,
    }
}

/// An `app.toml` in `dir` with the given text, and the path of it.
fn app_toml(dir: &TempDir, text: &str) -> PathBuf {
    dir.write("config-home/inference-brain/app.toml", text.as_bytes())
}

/// A catalog file `name` in `dir`: the lookup only asks that it is a file.
fn catalog(dir: &TempDir, name: &str) -> PathBuf {
    dir.write(name, b"schema = 2\n")
}

#[test]
fn with_nothing_named_the_catalog_is_the_one_in_the_working_directory() {
    let cwd = TempDir::new("catalog-lookup-cwd");

    let found = nothing_but(cwd.path()).resolve();

    assert_eq!(found.path, cwd.path().join("inference-brain.models.toml"));
    assert_eq!(found.source, Source::WorkingDirectory);
    assert!(found.passed_over.is_empty());
    assert!(
        found.is_nowhere(),
        "the file is not there, which the command is told beside its error"
    );
    catalog(&cwd, "inference-brain.models.toml");
    assert!(!nothing_but(cwd.path()).resolve().is_nowhere());
}

#[test]
fn the_option_wins_over_every_other_source() {
    let dir = TempDir::new("catalog-lookup-option");
    let pinned = catalog(&dir, "pinned.toml");
    let app = app_toml(&dir, &format!("config = {}\n", toml_path(&pinned)));

    let found = Search {
        option: Some(PathBuf::from("typed.toml")),
        variable: Some(OsString::from("variable.toml")),
        app_config: Some(app.as_path()),
        ..nothing_but(dir.path())
    }
    .resolve();

    assert_eq!(found.path, PathBuf::from("typed.toml"));
    assert_eq!(found.source, Source::Option);
}

#[test]
fn the_variable_wins_over_the_pin_and_an_empty_one_is_unset() {
    let dir = TempDir::new("catalog-lookup-variable");
    let pinned = catalog(&dir, "pinned.toml");
    let app = app_toml(&dir, &format!("config = {}\n", toml_path(&pinned)));
    let search = |variable: &str| Search {
        variable: Some(OsString::from(variable)),
        app_config: Some(app.as_path()),
        ..nothing_but(dir.path())
    };

    let named = search("named.toml").resolve();
    let empty = search("").resolve();

    assert_eq!(named.path, PathBuf::from("named.toml"));
    assert_eq!(named.source, Source::Variable);
    assert_eq!(empty.path, pinned, "an empty variable is no variable");
    assert_eq!(empty.source, Source::AppConfig { file: app.clone() });
}

#[test]
fn the_catalog_app_toml_pins_is_read_from_its_config_key() {
    let dir = TempDir::new("catalog-lookup-pin");
    let pinned = catalog(&dir, "elsewhere/pinned.toml");
    let app = app_toml(&dir, &format!("config = {}\n", toml_path(&pinned)));
    let cwd = TempDir::new("catalog-lookup-pin-cwd");

    let found = Search {
        app_config: Some(app.as_path()),
        ..nothing_but(cwd.path())
    }
    .resolve();

    assert_eq!(
        found.path, pinned,
        "a directory with no catalog of its own reads the pinned one"
    );
    assert_eq!(found.source, Source::AppConfig { file: app });
    assert!(found.passed_over.is_empty());
}

/// A folder with its own catalog and an `app.toml` that pins another: the folder's catalog is the
/// answer, so a command run there reads and writes the file the person is standing by and never
/// the desktop's.
#[test]
fn a_catalog_in_the_working_directory_beats_the_pin() {
    let dir = TempDir::new("catalog-lookup-own");
    let pinned = catalog(&dir, "desktop/inference-brain.models.toml");
    let app = app_toml(&dir, &format!("config = {}\n", toml_path(&pinned)));
    let cwd = TempDir::new("catalog-lookup-own-cwd");
    let own = catalog(&cwd, "inference-brain.models.toml");

    let found = Search {
        app_config: Some(app.as_path()),
        ..nothing_but(cwd.path())
    }
    .resolve();

    assert_eq!(found.path, own);
    assert_eq!(found.source, Source::WorkingDirectory);
    assert!(
        found.passed_over.is_empty(),
        "the pin is not looked at when the folder has a catalog"
    );
}

/// The variable is an explicit choice and stays above the folder's catalog.
#[test]
fn the_variable_beats_the_catalog_of_the_working_directory() {
    let cwd = TempDir::new("catalog-lookup-order");
    let own = catalog(&cwd, "inference-brain.models.toml");

    let by_variable = Search {
        variable: Some(OsString::from("variable.toml")),
        ..nothing_but(cwd.path())
    }
    .resolve();
    let by_folder = nothing_but(cwd.path()).resolve();

    assert_eq!(by_variable.source, Source::Variable);
    assert_eq!(by_folder.path, own);
    assert_eq!(by_folder.source, Source::WorkingDirectory);
}

#[test]
fn a_relative_pin_is_below_the_workdir_the_app_names() {
    let dir = TempDir::new("catalog-lookup-workdir");
    let pinned = catalog(&dir, "work/catalogs/main.toml");
    let work = pinned.parent().unwrap().parent().unwrap().to_path_buf();
    let app = app_toml(
        &dir,
        &format!(
            "workdir = {}\nconfig = \"catalogs/main.toml\"\n",
            toml_path(&work)
        ),
    );

    let found = Search {
        app_config: Some(app.as_path()),
        ..nothing_but(dir.path())
    }
    .resolve();

    assert_eq!(
        found.path, pinned,
        "the app resolves a relative `config` below its `workdir`, and so does the lookup"
    );
}

#[test]
fn an_app_toml_that_pins_nothing_names_no_catalog() {
    let dir = TempDir::new("catalog-lookup-no-pin");
    let app = app_toml(&dir, "autostart = false\n");
    let missing = dir.join("config-home/absent/app.toml");

    for file in [app.as_path(), missing.as_path()] {
        let found = Search {
            app_config: Some(file),
            ..nothing_but(dir.path())
        }
        .resolve();

        assert_eq!(found.source, Source::WorkingDirectory, "{}", file.display());
        assert!(found.passed_over.is_empty(), "{}", file.display());
    }
}

#[test]
fn a_pin_to_a_catalog_that_is_gone_is_passed_over_and_said_so() {
    let dir = TempDir::new("catalog-lookup-gone");
    let gone = dir.join("gone.toml");
    let app = app_toml(&dir, &format!("config = {}\n", toml_path(&gone)));

    let found = Search {
        app_config: Some(app.as_path()),
        ..nothing_but(dir.path())
    }
    .resolve();

    assert_eq!(found.source, Source::WorkingDirectory);
    assert_eq!(
        found.passed_over,
        [PassedOver::PinnedCatalogMissing {
            file: app,
            catalog: gone
        }]
    );
}

#[test]
fn an_app_toml_that_cannot_be_read_is_passed_over_and_said_so() {
    let dir = TempDir::new("catalog-lookup-broken");
    let app = app_toml(&dir, "config = [this is not toml\n");

    let found = Search {
        app_config: Some(app.as_path()),
        ..nothing_but(dir.path())
    }
    .resolve();

    assert_eq!(found.source, Source::WorkingDirectory);
    assert_eq!(
        found.passed_over,
        [PassedOver::AppConfigUnreadable { file: app }]
    );
}

#[test]
fn every_source_says_where_it_came_from_in_one_line() {
    let at = |source| Resolved {
        path: PathBuf::from("catalog.toml"),
        source,
        passed_over: Vec::new(),
    };

    assert_eq!(
        at(Source::Option).line(),
        "catalog catalog.toml (from --config)"
    );
    assert_eq!(
        at(Source::Variable).line(),
        "catalog catalog.toml (from INFERENCE_BRAIN_CONFIG)"
    );
    assert_eq!(
        at(Source::AppConfig {
            file: PathBuf::from("app.toml")
        })
        .line(),
        "catalog catalog.toml (from app.toml app.toml)"
    );
    assert_eq!(
        at(Source::Daemon {
            socket: PathBuf::from("control.sock")
        })
        .line(),
        "catalog catalog.toml (from the running daemon on control.sock)"
    );
    assert_eq!(
        at(Source::WorkingDirectory).line(),
        "catalog catalog.toml (from the working directory)"
    );
    assert!(
        Source::Option.is_spelled_out() && Source::WorkingDirectory.is_spelled_out(),
        "the two the person types or is used to are not announced by `ib doctor`"
    );
    assert!(!Source::Variable.is_spelled_out());
}

/// Only a command that reads may take its catalog from the daemon: the list is the one the help
/// text documents, and none of the commands that write a catalog, start a model or are the daemon
/// is on it.
#[test]
fn only_the_commands_that_read_may_ask_the_daemon() {
    for command in READ_ONLY {
        assert!(is_read_only(Some(command)), "{command}");
        assert!(
            command == "--list" || HELP_TEXT.contains(&format!("ib {command}")),
            "{command} is a command the help text lists"
        );
    }
    for command in [
        "launch",
        "daemon",
        "migrate",
        "profile",
        "import-history",
        "switch",
        "status",
    ] {
        assert!(!is_read_only(Some(command)), "{command}");
    }
    assert!(
        !is_read_only(None),
        "the terminal UI session starts a daemon: it is no read"
    );
}

/// When the line that names the catalog is due: always with `--verbose`; for `ib doctor` when the
/// source was a lookup; and **before** any command that is not read-only, unless the path was
/// typed (`--config`) or no catalog is there to name.
#[test]
fn a_command_that_changes_something_names_the_catalog_unless_the_path_was_typed() {
    let nowhere = TempDir::new("catalog-lookup-says-nowhere");
    let there = TempDir::new("catalog-lookup-says-there");
    let file = catalog(&there, "inference-brain.models.toml");
    let resolved = |source: Source, path: &Path| Resolved {
        path: path.to_owned(),
        source,
        passed_over: Vec::new(),
    };
    let request = |verbose| CatalogRequest {
        option: None,
        working_dir: PathBuf::new(),
        verbose,
    };
    let pin = Source::AppConfig {
        file: PathBuf::from("app.toml"),
    };
    let missing = nowhere.join("inference-brain.models.toml");

    for command in ["migrate", "profile", "import-history", "launch", "daemon"] {
        let says =
            |source: Source| request(false).says_where(&resolved(source, &file), Some(command));

        assert!(says(pin.clone()), "{command} from the pin");
        assert!(says(Source::Variable), "{command} from the variable");
        assert!(says(Source::WorkingDirectory), "{command} in its folder");
        assert!(
            !says(Source::Option),
            "{command}: the person typed the path"
        );
    }
    assert!(
        request(false).says_where(&resolved(pin.clone(), &file), None),
        "the bare session starts a daemon: it names its catalog too"
    );
    assert!(
        !request(false).says_where(
            &resolved(Source::WorkingDirectory, &missing),
            Some("migrate")
        ),
        "no catalog to name: the note on how to name one is said instead"
    );
    for command in ["models", "health", "print-env", "dry-run"] {
        assert!(
            !request(false).says_where(&resolved(pin.clone(), &file), Some(command)),
            "{command} only reads: nothing is said unless asked"
        );
        assert!(request(true).says_where(&resolved(pin.clone(), &file), Some(command)));
    }
    let doctor =
        |source: Source| request(false).says_where(&resolved(source, &file), Some("doctor"));
    assert!(doctor(pin) && doctor(Source::Variable));
    assert!(!doctor(Source::Option) && !doctor(Source::WorkingDirectory));
}

#[cfg(unix)]
mod daemon {
    //! The daemon as a source, against a fake one on a socket of the test's own.

    use super::*;
    use crate::http_lite::fake_daemon_tests::serve_reply;
    use crate::testkit::http_ok;

    /// What a daemon that runs `catalog` answers to `GET /status`.
    fn status_of(catalog: Option<&Path>) -> Vec<u8> {
        let catalog = serde_json::json!(catalog.map(|path| path.to_string_lossy().into_owned()));
        http_ok(&serde_json::json!({"configuration": {"catalog_path": catalog}}).to_string())
    }

    /// Releases the fake daemon a test did not need to ask: one request, answered and joined.
    fn release(socket: &Path, server: std::thread::JoinHandle<Vec<u8>>) {
        assert!(ControlClient::new(socket).ping());
        server.join().unwrap();
    }

    #[test]
    fn a_read_only_command_takes_the_catalog_the_running_daemon_names() {
        let dir = TempDir::new("catalog-lookup-daemon");
        let running = catalog(&dir, "running.toml");
        let cwd = TempDir::new("catalog-lookup-daemon-cwd");
        let (socket, server) = serve_reply(&dir, &status_of(Some(&running)));

        let found = Search {
            daemon_socket: Some(socket.as_path()),
            ..nothing_but(cwd.path())
        }
        .resolve();
        server.join().unwrap();

        assert_eq!(
            found.path, running,
            "a directory with no catalog asks the daemon"
        );
        assert_eq!(found.source, Source::Daemon { socket });
    }

    #[test]
    fn a_catalog_in_the_working_directory_is_read_before_the_daemon_is_asked() {
        let dir = TempDir::new("catalog-lookup-daemon-own");
        let running = catalog(&dir, "running.toml");
        let cwd = TempDir::new("catalog-lookup-daemon-own-cwd");
        let own = catalog(&cwd, "inference-brain.models.toml");
        let (socket, server) = serve_reply(&dir, &status_of(Some(&running)));

        let found = Search {
            daemon_socket: Some(socket.as_path()),
            ..nothing_but(cwd.path())
        }
        .resolve();
        release(&socket, server);

        assert_eq!(found.path, own);
        assert_eq!(found.source, Source::WorkingDirectory);
    }

    #[test]
    fn the_pin_wins_over_the_daemon_and_the_variable_over_both() {
        let dir = TempDir::new("catalog-lookup-daemon-order");
        let running = catalog(&dir, "running.toml");
        let pinned = catalog(&dir, "pinned.toml");
        let app = app_toml(&dir, &format!("config = {}\n", toml_path(&pinned)));
        let (socket, server) = serve_reply(&dir, &status_of(Some(&running)));

        let by_pin = Search {
            app_config: Some(app.as_path()),
            daemon_socket: Some(socket.as_path()),
            ..nothing_but(dir.path())
        }
        .resolve();
        let by_variable = Search {
            variable: Some(OsString::from("variable.toml")),
            app_config: Some(app.as_path()),
            daemon_socket: Some(socket.as_path()),
            ..nothing_but(dir.path())
        }
        .resolve();
        release(&socket, server);

        assert_eq!(by_pin.path, pinned);
        assert_eq!(by_variable.path, PathBuf::from("variable.toml"));
    }

    #[test]
    fn a_daemon_nobody_answers_for_is_no_source() {
        let dir = TempDir::new("catalog-lookup-no-daemon");

        let found = Search {
            daemon_socket: Some(dir.join("nobody.sock").as_path()),
            ..nothing_but(dir.path())
        }
        .resolve();

        assert_eq!(found.source, Source::WorkingDirectory);
        assert!(
            found.passed_over.is_empty(),
            "an absent daemon is no finding"
        );
    }

    #[test]
    fn a_daemon_that_loaded_no_catalog_file_is_no_source() {
        let dir = TempDir::new("catalog-lookup-no-file");
        let (socket, server) = serve_reply(&dir, &status_of(None));

        let found = Search {
            daemon_socket: Some(socket.as_path()),
            ..nothing_but(dir.path())
        }
        .resolve();
        server.join().unwrap();

        assert_eq!(found.source, Source::WorkingDirectory);
    }

    #[test]
    fn a_catalog_the_daemon_names_that_is_gone_is_passed_over_and_said_so() {
        let dir = TempDir::new("catalog-lookup-daemon-gone");
        let gone = dir.join("gone.toml");
        let (socket, server) = serve_reply(&dir, &status_of(Some(&gone)));

        let found = Search {
            daemon_socket: Some(socket.as_path()),
            ..nothing_but(dir.path())
        }
        .resolve();
        server.join().unwrap();

        assert_eq!(found.source, Source::WorkingDirectory);
        assert_eq!(
            found.passed_over,
            [PassedOver::DaemonCatalogMissing { catalog: gone }]
        );
    }
}
