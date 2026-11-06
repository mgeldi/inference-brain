//! `$XDG_CONFIG_HOME/inference-brain/app.toml`: machine-specific paths for the tray app.
use super::error::AppError;
use crate::platform::fs::{Mode, resolve_symlink, write_atomic};
use crate::platform::paths::refuse_in_test_process;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct AppConfig {
    /// Model catalog the daemon loads.
    pub config: PathBuf,
    /// Working directory of the daemon (where the local overlay lives).
    pub workdir: PathBuf,
    pub log_dir: PathBuf,
    pub last_model_file: PathBuf,
    /// Control socket of the app's daemon. A file that leaves it out follows the session it runs
    /// in, so `save` leaves out the socket it resolved for itself: writing it would freeze this
    /// session's runtime directory into a file that outlives the session.
    #[serde(skip_serializing_if = "socket_is_runtime_default")]
    pub socket: PathBuf,
    /// Directories put in front of the inherited `PATH` (e.g. a CUDA toolkit).
    pub path_prepend: Vec<PathBuf>,
    /// Terminal command for the dashboard; `$TERMINAL` wins when set.
    pub terminal: Vec<String>,
    pub autostart: bool,
}

/// Which of the settings that place the catalog an `app.toml` names itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Named {
    /// `config`, the catalog.
    pub config: bool,
    /// `workdir`, the daemon's working directory.
    pub workdir: bool,
}

/// What the file at `path` names. A file that is not there, or that does not parse, names nothing
/// (`AppConfig::load` has already refused one that does not parse).
pub(crate) fn named_in(path: &Path) -> Named {
    let table = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .unwrap_or_default();
    Named {
        config: table.contains_key("config"),
        workdir: table.contains_key("workdir"),
    }
}

/// Whether `socket` is the socket this process resolves when a file names none: writing that to
/// the file would freeze the session that saved it into a file that outlives the session.
fn socket_is_runtime_default(socket: &Path) -> bool {
    // Only the socket resolves a real place here, so only it needs the refusal a test process
    // gets from it (rule 16): saving an `app.toml` needs no other default.
    session_default_socket().as_path() == socket
}

/// The socket a file that names none gets filled with: the test's own root in a test build, what
/// `default_socket_path` resolves in a shipping one.
fn session_default_socket() -> PathBuf {
    #[cfg(test)]
    {
        test_default_root().join("control.sock")
    }
    #[cfg(not(test))]
    {
        crate::platform::paths::default_socket_path()
    }
}

/// The file name of a model catalog, in the working directory and in the product's own directory.
pub(crate) const CATALOG_FILE: &str = "inference-brain.models.toml";

/// Whether a login entry is written when the app starts: the default `autostart` a running
/// program reads, and what a file that names none gets filled with.
pub(crate) const DEFAULT_AUTOSTART: bool = true;

/// The root the defaults of a test process name: one that cannot exist
/// (`platform::paths::impossible_dir`), so a test that reads or writes one of the defaults fails
/// at once instead of touching the person's own places or the root of the filesystem.
#[cfg(test)]
fn test_default_root() -> PathBuf {
    crate::platform::paths::impossible_dir("inference-brain-tests-have-no-app-config")
}

impl Default for AppConfig {
    fn default() -> Self {
        #[cfg(test)]
        {
            // A test process never resolves the person's own places (the resolvers the real
            // default calls refuse one, `refuse_in_test_process`): the defaults a unit test sees
            // name a directory of the test's own, so a test that relies on the person's own
            // places fails where the two are compared, not by reading them.
            let root = test_default_root();
            Self {
                config: root.join(CATALOG_FILE),
                workdir: root.clone(),
                log_dir: root.join("logs"),
                last_model_file: root.join("last-model"),
                socket: session_default_socket(),
                path_prepend: Vec::new(),
                terminal: default_terminal(),
                autostart: DEFAULT_AUTOSTART,
            }
        }
        #[cfg(not(test))]
        {
            let workdir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            Self {
                config: workdir.join(CATALOG_FILE),
                workdir,
                log_dir: crate::platform::paths::default_log_dir()
                    .unwrap_or_else(|| PathBuf::from("logs")),
                last_model_file: crate::platform::paths::default_last_model_file()
                    .unwrap_or_else(|| PathBuf::from("last-model")),
                socket: crate::platform::paths::default_socket_path(),
                path_prepend: Vec::new(),
                terminal: default_terminal(),
                autostart: DEFAULT_AUTOSTART,
            }
        }
    }
}

impl AppConfig {
    pub(crate) fn terminal_argv(
        &self,
        exe: &Path,
        args: &[&str],
        terminal: Option<&str>,
    ) -> Result<Vec<OsString>, AppError> {
        let mut argv = match terminal.filter(|value| !value.is_empty()) {
            Some(terminal) => vec![OsString::from(terminal), OsString::from("-e")],
            None => self.terminal.iter().map(OsString::from).collect(),
        };
        if argv.is_empty() || argv[0].is_empty() {
            return Err(AppError::NoTerminal);
        }
        argv.push(exe.as_os_str().to_owned());
        argv.extend(args.iter().map(OsString::from));
        Ok(argv)
    }
    /// The config of a front end that makes its own catalog (the desktop window), when `app.toml`
    /// names no `config`. The catalog is, in this order: the one in the product's own directory (the
    /// one that holds `app.toml`) when it is there; the one in the working directory when it is
    /// there (the default every earlier run used, which stays the one); else the product's own, to
    /// be made there. The daemon then runs in the product's directory unless `app.toml` names a
    /// `workdir`. A catalog is never made in the working directory: a window opened from a launcher
    /// or a terminal must not drop a file into wherever it happens to be. The first write of the
    /// setup pins the choice into `app.toml` (`pins_a_catalog_beside`, then `save`).
    pub(crate) fn with_product_catalog(self, app_config: &Path, working_dir: &Path) -> Self {
        let named = named_in(app_config);
        let Some(dir) = app_config.parent().filter(|_| !named.config) else {
            return self;
        };
        let product = dir.join(CATALOG_FILE);
        if !product.exists() && working_dir.join(CATALOG_FILE).exists() {
            return self;
        }
        let workdir = if named.workdir {
            self.workdir
        } else {
            dir.to_path_buf()
        };
        Self {
            config: product,
            workdir,
            ..self
        }
    }

    /// Whether this config's catalog sits beside the `app.toml` at `app_config` and that file does
    /// not name it: the choice of `with_product_catalog`, which the first write of the setup writes
    /// down.
    pub(crate) fn pins_a_catalog_beside(&self, app_config: &Path) -> bool {
        !named_in(app_config).config && self.config.parent() == app_config.parent()
    }

    /// A missing file means defaults; a present one fills in what it leaves out.
    pub(crate) fn load(path: &Path) -> Result<Self, AppError> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str::<Self>(&text)
                .map(|config| Self {
                    // An `app.toml` an older installer wrote names the old shared socket.
                    socket: crate::platform::paths::resolve_socket_setting(config.socket),
                    ..config
                })
                .map_err(|source| AppError::ParseConfig {
                    path: path.to_path_buf(),
                    source,
                }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(AppError::ReadConfig {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// Replaces the file whole, readable by the user only; the directory is made when missing.
    /// A symlinked file (kept in a dotfiles repository, say) stays a link: its target is what is
    /// replaced. A `socket` that is the runtime default is left out, so the file keeps following
    /// the session it is read in.
    pub(crate) fn save(&self, path: &Path) -> Result<(), AppError> {
        let text = toml::to_string(self).map_err(AppError::SerializeConfig)?;
        write_atomic(&resolve_symlink(path), text.as_bytes(), Mode::Private).map_err(|source| {
            AppError::WriteConfig {
                path: path.to_path_buf(),
                source,
            }
        })
    }

    /// The catalog file the daemon of this config loads, as an absolute path. `config` is
    /// resolved the way the daemon resolves it: it is started in `workdir`, so a relative `config`
    /// is a path below it (and a relative `workdir` is a path below this process's directory, which
    /// is where the daemon's own working directory is taken from). Everything that names the file
    /// goes through here — the `--config` argument of [`daemon_child::idle_daemon_command`] and the
    /// catalog the desktop's product service reads and edits — so the two cannot name different
    /// files.
    ///
    /// [`daemon_child::idle_daemon_command`]: crate::app::daemon_child::idle_daemon_command
    pub(crate) fn catalog_path(&self) -> PathBuf {
        let base = std::path::absolute(&self.workdir).unwrap_or_else(|_| self.workdir.clone());
        base.join(&self.config)
    }

    pub(crate) fn joined_path(&self, inherited: Option<&str>) -> String {
        let mut parts: Vec<String> = self
            .path_prepend
            .iter()
            .map(|dir| dir.to_string_lossy().into_owned())
            .collect();
        if let Some(inherited) = inherited.filter(|path| !path.is_empty()) {
            parts.push(inherited.to_string());
        }
        parts.join(if cfg!(windows) { ";" } else { ":" })
    }
}

#[cfg(unix)]
fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback)
        })
}

/// The person's own `app.toml`. A test never reads or saves it (`refuse_in_test_process`): it
/// names a file of its own (`DesktopOptions::app_config`, `--app-config`).
pub(crate) fn app_config_path() -> PathBuf {
    refuse_in_test_process(
        "app.toml (~/.config/inference-brain/app.toml)",
        "name an app.toml of the test's own (`DesktopOptions::app_config`, `--app-config`)",
    );
    xdg_dir("XDG_CONFIG_HOME", ".config").join("inference-brain/app.toml")
}

/// The person's own state directory, which holds `app.lock`: a test must not take the owner's lock.
pub(crate) fn app_state_dir() -> PathBuf {
    refuse_in_test_process(
        "state directory (~/.local/state/inference-brain, the owner's app.lock)",
        "name a state directory of the test's own (`Tuning::state_dir`, or `DesktopOptions::state_dir` from another crate)",
    );
    xdg_dir("XDG_STATE_HOME", ".local/state").join("inference-brain")
}

/// The directory a desktop session reads for programs to start with it: the tray app and the
/// desktop shell both put their entry here. It is the person's own, so a test never gets it
/// (`refuse_in_test_process`): code that writes there takes the directory as a parameter and a
/// test passes one of its own.
#[cfg(unix)]
pub(crate) fn xdg_autostart_dir() -> PathBuf {
    refuse_in_test_process(
        "autostart directory (~/.config/autostart)",
        "name an autostart directory of the test's own (`Tuning::autostart_dir`, or `DesktopOptions::autostart_dir` from another crate)",
    );
    // with neither variable the directory is relative, as `xdg_dir` has always made it
    crate::platform::paths::session_autostart_dir()
        .unwrap_or_else(|| PathBuf::from(".config").join("autostart"))
}

/// The same name on Windows, where the entry is a registry value and the directory is never
/// written.
#[cfg(windows)]
pub(crate) fn xdg_autostart_dir() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config").join("autostart")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    #[test]
    fn the_custom_settings_editor_uses_configured_terminal_tokens_without_a_shell() {
        let cfg = AppConfig {
            terminal: vec![
                "foot".into(),
                "--title".into(),
                "Inference Brain settings".into(),
                "-e".into(),
            ],
            ..AppConfig::default()
        };
        let args = cfg
            .terminal_argv(
                Path::new("/tmp/Inference Brain/control"),
                &["hibernation", "settings"],
                None,
            )
            .unwrap();
        assert_eq!(
            args,
            [
                "foot",
                "--title",
                "Inference Brain settings",
                "-e",
                "/tmp/Inference Brain/control",
                "hibernation",
                "settings"
            ]
            .map(OsString::from)
        );
        let args = cfg
            .terminal_argv(Path::new("/tmp/control"), &["tui"], Some("kitty"))
            .unwrap();
        assert_eq!(
            args,
            ["kitty", "-e", "/tmp/control", "tui"].map(OsString::from)
        );
        let cfg = AppConfig {
            terminal: Vec::new(),
            ..cfg
        };
        assert!(
            cfg.terminal_argv(Path::new("control"), &["hibernation", "settings"], None)
                .is_err()
        );
    }

    #[test]
    fn missing_app_config_uses_defaults_and_round_trips() {
        let dir = TempDir::new("app-config-roundtrip");
        let path = dir.join("inference-brain/app.toml");
        let loaded = AppConfig::load(&path).unwrap();
        assert_eq!(loaded, AppConfig::default());
        assert!(loaded.autostart);
        let mut changed = loaded;
        changed.autostart = false;
        changed.path_prepend = vec!["/opt/cuda/bin".into()];
        changed.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap(), changed);
    }

    /// The defaults of a test process name a directory that cannot exist (below `/dev/null` on
    /// Unix): a write derived from one fails at once, for root too, and never reaches `/`.
    #[test]
    fn the_defaults_of_a_test_process_can_never_be_created() {
        let cfg = AppConfig::default();
        let root = cfg.workdir.clone();

        #[cfg(unix)]
        assert!(
            std::fs::create_dir_all(&root).is_err(),
            "no one can create the defaults of a test process: {root:?}"
        );
        assert!(
            !root.exists(),
            "a default of a test process must never be created"
        );
        assert!(
            !cfg.log_dir.exists() && !cfg.last_model_file.exists(),
            "a default of a test process must never be created"
        );
    }

    #[test]
    fn partial_files_fill_in_defaults_and_bad_files_are_errors() {
        let dir = TempDir::new("app-config-partial");
        let path = dir.join("app.toml");
        std::fs::write(&path, "autostart = false\nterminal = [\"foot\", \"-e\"]\n").unwrap();
        let loaded = AppConfig::load(&path).unwrap();
        assert!(!loaded.autostart);
        assert_eq!(loaded.terminal, vec!["foot".to_string(), "-e".to_string()]);
        assert_eq!(loaded.socket, AppConfig::default().socket);
        std::fs::write(&path, "autostart = \"maybe\"\n").unwrap();
        assert!(AppConfig::load(&path).is_err());
    }

    /// A file that names the old shared default would take the app to the live control socket
    /// of the person's session, so a test process is refused it. The mapping's target is pinned
    /// on the mapping alone (the legacy socket's own tests).
    #[test]
    #[should_panic = "a test reached the person's real control socket"]
    fn a_test_process_is_refused_the_old_shared_default_socket_in_a_file() {
        let dir = TempDir::new("app-config-legacy-socket");
        let path = dir.join("app.toml");
        std::fs::write(
            &path,
            "socket = \"/tmp/inference-brain/control.sock\"\nautostart = false\n",
        )
        .unwrap();

        let _ = AppConfig::load(&path);
    }

    #[test]
    fn any_other_socket_in_a_file_is_used_as_written() {
        let dir = TempDir::new("app-config-explicit-socket");
        let path = dir.join("app.toml");
        std::fs::write(&path, "socket = \"/srv/ib/control.sock\"\n").unwrap();

        assert_eq!(
            AppConfig::load(&path).unwrap().socket,
            Path::new("/srv/ib/control.sock")
        );
    }

    #[test]
    fn a_saved_default_writes_no_socket_key_and_an_explicit_one_keeps_it() {
        // Writing the resolved default freezes this session's runtime directory into a file that
        // outlives the session; the first autostart toggle used to do exactly that.
        let dir = TempDir::new("app-config-save-socket");
        let path = dir.join("app.toml");
        AppConfig::default().save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            !saved.lines().any(|line| line.starts_with("socket")),
            "the default socket is written: {saved}"
        );
        assert_eq!(AppConfig::load(&path).unwrap(), AppConfig::default());

        let explicit = AppConfig {
            socket: PathBuf::from("/srv/ib/control.sock"),
            ..AppConfig::default()
        };
        explicit.save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("socket = \"/srv/ib/control.sock\"\n"),
            "an explicit socket is not kept: {saved}"
        );
        assert_eq!(AppConfig::load(&path).unwrap(), explicit);
    }

    #[test]
    fn a_relative_catalog_is_a_path_below_the_workdir_the_daemon_starts_in() {
        let cfg = AppConfig {
            config: PathBuf::from("models/ib.toml"),
            workdir: PathBuf::from("/srv/ib"),
            ..AppConfig::default()
        };
        assert_eq!(cfg.catalog_path(), Path::new("/srv/ib/models/ib.toml"));
        let absolute = AppConfig {
            config: PathBuf::from("/etc/ib/catalog.toml"),
            ..cfg
        };
        assert_eq!(
            absolute.catalog_path(),
            Path::new("/etc/ib/catalog.toml"),
            "an absolute config is not moved below the workdir"
        );
    }

    #[test]
    fn a_relative_workdir_is_taken_below_the_directory_of_this_process() {
        let cfg = AppConfig {
            config: PathBuf::from("ib.toml"),
            workdir: PathBuf::from("work"),
            ..AppConfig::default()
        };
        let here = std::env::current_dir().unwrap();
        assert_eq!(cfg.catalog_path(), here.join("work/ib.toml"));
    }

    #[test]
    fn the_daemon_is_started_with_the_catalog_path_the_desktop_edits() {
        let cfg = AppConfig {
            config: PathBuf::from("rel/ib.toml"),
            workdir: PathBuf::from("/srv/ib"),
            ..AppConfig::default()
        };
        let command = crate::app::daemon_child::idle_daemon_command(&cfg, Path::new("ib")).unwrap();
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args[0], "--config");
        assert_eq!(
            args[1],
            cfg.catalog_path().as_os_str(),
            "the daemon loads the file the product service edits"
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("/srv/ib")));
    }

    #[test]
    fn path_prepend_goes_in_front_of_the_inherited_path() {
        let cfg = AppConfig {
            path_prepend: vec!["/opt/cuda/bin".into(), "/x".into()],
            ..AppConfig::default()
        };
        assert_eq!(
            cfg.joined_path(Some("/usr/bin:/bin")),
            "/opt/cuda/bin:/x:/usr/bin:/bin"
        );
        assert_eq!(cfg.joined_path(None), "/opt/cuda/bin:/x");
    }
}

fn default_terminal() -> Vec<String> {
    #[cfg(unix)]
    {
        vec!["kitty".into(), "-e".into()]
    }
    #[cfg(windows)]
    {
        vec!["wt.exe".into()]
    }
}
#[cfg(windows)]
fn xdg_dir(_var: &str, _fallback: &str) -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}
