//! Loading the catalog for this machine: `Config::load` reads the committed catalog, applies what
//! belongs to the machine on top, and returns the effective `Config`.
//!
//! The order is the precedence, lowest first: the catalog (`parse_config`), the user catalog
//! (`platform::paths::user_catalog_path`; whole values by key, skipped when absent, see
//! `docs/configuration.md#user-catalog`), the local overlay (`inference-brain.local.toml` beside
//! the catalog, or the file `INFERENCE_BRAIN_LOCAL_CONFIG` names, which must exist), then the
//! environment. The overlay sets the model and cache directories, the host settings and the
//! program and runtime directory of runtimes the catalogs already declare, nothing else. Last,
//! `${model_dir}` and `${config_dir}` in model arguments expand and every role is checked.
//!
//! Paths resolve beside the file that holds them (`${config_dir}` too), environment values beside
//! the catalog. `load_with_env` takes the environment as a function, so tests do not touch the
//! real one; `load` hides the user configuration directory from every test process — the
//! library's unit tests and the test binaries under `tests/` alike (`process_environment`
//! answers the check `platform::paths::is_test_process` makes, so a test that calls the
//! library from outside gets the hiding too). A unit test that wants a user catalog passes one
//! with `with_user_config_home`; an integration test names a configuration directory of its own
//! in the environment of a re-executed child, and the in-process load still sees none.
//!
//! The load is two steps, and a caller that has already read the text keeps the first: the parse
//! (`ParsedCatalog`, what `parse_config` makes of a text) and the layers laid over it
//! (`Config::load_parsed`). `load_text` is both.

use crate::config::user_catalog::{UserCatalog, parse_user_catalog};
use crate::config::{
    BackendProgramOrigin, BackendRuntime, Config, ConfigError, ModelConfig, Settings,
};
use crate::launch::LaunchError;
use crate::launch::resolve::check_profile;
use crate::platform::exec::find_executable_on_path;
use crate::platform::paths::user_catalog_path;
use crate::runtime_modes::overlay::effective_profile;
use crate::runtime_modes::preset_mode_launch_for_model_with_preserve;
use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Component, Path, PathBuf};

mod parsed;

pub(crate) use parsed::ParsedCatalog;

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLocalConfig {
    #[serde(default)]
    settings: RawLocalSettings,
    #[serde(default)]
    backends: std::collections::BTreeMap<String, RawLocalBackend>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLocalSettings {
    model_dir: Option<PathBuf>,
    prompt_cache_dir: Option<PathBuf>,
    prompt_cache_stage_dir: Option<PathBuf>,
    /// The GPU index FreeToken runs on (`HostSettings::gpu`).
    gpu: Option<u32>,
    /// The threads llama.cpp generates with (`HostSettings::threads`); at least 1.
    threads: Option<NonZeroU32>,
    /// The threads llama.cpp processes a prompt with (`HostSettings::threads_batch`); at least 1.
    threads_batch: Option<NonZeroU32>,
    /// The `MemoryHigh` of each backend's systemd scope, in MiB (`HostSettings::backend_memory_high_mib`); at least 1.
    backend_memory_high_mib: Option<NonZeroU64>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLocalBackend {
    program: Option<PathBuf>,
    runtime_dir: Option<PathBuf>,
}

impl Config {
    pub(crate) fn load(path: &Path) -> Result<Self, ConfigError> {
        Self::load_with_env(path, process_environment)
    }

    /// [`Self::load`] for a daemon that starts: a row whose typed profile cannot launch stays in
    /// the catalog, where its own launch is refused, and its refusal is returned. A reload has the
    /// catalog it had to fall back on; a start has none, and one row must not take every model away.
    pub(crate) fn load_to_start(path: &Path) -> Result<(Self, Vec<ConfigError>), ConfigError> {
        Self::load_source(path, None, process_environment)
    }

    pub(crate) fn load_with_env<F>(path: &Path, environment: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        Self::load_source(path, None, environment).and_then(without_refusal)
    }

    /// The catalog `input` loaded as if it were the file at `path`, which names the directory
    /// that relative paths, `${config_dir}` and the machine overlay resolve against and is not
    /// read. Everything else is `load`: the overlay, the user catalog, the environment and the
    /// checks. For a text that is not on disk yet.
    pub(crate) fn load_text(path: &Path, input: &str) -> Result<Self, ConfigError> {
        Self::load_text_with_env(path, input, process_environment)
    }

    pub(crate) fn load_text_with_env<F>(
        path: &Path,
        input: &str,
        environment: F,
    ) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        Self::load_source(path, Some(input), environment).and_then(without_refusal)
    }

    /// [`Self::load_text`] for a catalog text that was read already, as `ParsedCatalog::parse`
    /// reads it: the layers are laid over `parsed` and the text is not parsed again. `path` is
    /// what `load_text` takes it for. A caller that holds the parse of a text (the read-back of an
    /// edit's candidate) gets the same `Config` as `load_text` of that text, one parse cheaper.
    pub(crate) fn load_parsed(path: &Path, parsed: ParsedCatalog) -> Result<Self, ConfigError> {
        Self::load_parsed_with_env(path, parsed, process_environment)
    }

    pub(crate) fn load_parsed_with_env<F>(
        path: &Path,
        parsed: ParsedCatalog,
        environment: F,
    ) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let shared_path = absolute_path(path)?;
        Self::layered(parsed.config, &shared_path, environment).and_then(without_refusal)
    }

    fn load_source<F>(
        path: &Path,
        text: Option<&str>,
        environment: F,
    ) -> Result<(Self, Vec<ConfigError>), ConfigError>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let shared_path = absolute_path(path)?;
        // a path with no directory is refused before the file is read
        catalog_directory(&shared_path)?;
        let read;
        let input = match text {
            Some(text) => text,
            None => {
                read = fs::read_to_string(&shared_path).map_err(|source| ConfigError::Read {
                    path: shared_path.clone(),
                    source,
                })?;
                read.as_str()
            }
        };
        let parsed = ParsedCatalog::of_file(&shared_path, input)?;
        Self::layered(parsed.config, &shared_path, environment)
    }

    /// The catalog `config`, as `parse_config` read it from the file at `shared_path`, with the
    /// layers of this machine laid over it, and the rows whose typed profile cannot launch.
    fn layered<F>(
        mut config: Config,
        shared_path: &Path,
        environment: F,
    ) -> Result<(Self, Vec<ConfigError>), ConfigError>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let shared_dir = catalog_directory(shared_path)?;
        let home = environment("HOME")
            .or_else(|| environment("USERPROFILE"))
            .map(PathBuf::from);
        let executable_path = environment("PATH");

        validate_environment_key_collisions(&config)?;

        resolve_shared_paths(
            &mut config,
            shared_dir,
            home.as_deref(),
            executable_path.as_deref(),
        )?;
        let user_path = user_catalog_path(&environment);
        let user_layer = apply_user_catalog(
            &mut config,
            shared_path,
            user_path.as_deref(),
            home.as_deref(),
            executable_path.as_deref(),
        )?;
        if user_layer.is_some() {
            validate_environment_key_collisions(&config)?;
        }

        let (local_path, local_exists) =
            apply_overlay_file(&mut config, shared_dir, home.as_deref(), &environment)?;
        apply_environment_overrides(&mut config, shared_dir, home.as_deref(), &environment)?;
        expand_model_args(&mut config, shared_dir, user_layer.as_ref())?;
        check_roles(&config, user_layer.as_ref())?;
        let refusals = typed_profile_refusals(&config, user_layer.as_ref());
        config.local_config_path = Some(local_path);
        config.local_config_loaded = local_exists;
        config.user_catalog_path = user_path;
        Ok((config, refusals))
    }

    pub(crate) fn local_config_path(&self) -> &Path {
        self.local_config_path
            .as_deref()
            .unwrap_or_else(|| Path::new(""))
    }

    /// Where the user catalog is looked for, whether or not a file is there.
    pub(crate) fn user_catalog_path(&self) -> Option<&Path> {
        self.user_catalog_path.as_deref()
    }

    pub(crate) fn local_config_loaded(&self) -> bool {
        self.local_config_loaded
    }
}

/// Finds the machine overlay (`INFERENCE_BRAIN_LOCAL_CONFIG`, else beside the catalog) and applies
/// it. Returns the path that was looked at and whether a file was there; a file the variable names
/// must exist.
fn apply_overlay_file<F>(
    config: &mut Config,
    shared_dir: &Path,
    home: Option<&Path>,
    environment: &F,
) -> Result<(PathBuf, bool), ConfigError>
where
    F: Fn(&str) -> Option<OsString>,
{
    let explicit_local = environment("INFERENCE_BRAIN_LOCAL_CONFIG");
    let local_path = match explicit_local.as_deref() {
        Some(selected) => resolve_path(
            Path::new(selected),
            shared_dir,
            home,
            "INFERENCE_BRAIN_LOCAL_CONFIG",
        )?,
        None => shared_dir.join("inference-brain.local.toml"),
    };
    let local_exists = local_path
        .try_exists()
        .map_err(|source| ConfigError::InspectLocal {
            path: local_path.clone(),
            source,
        })?;
    if explicit_local.is_some() && !local_exists {
        return Err(ConfigError::ExplicitLocalMissing { path: local_path });
    }
    if local_exists {
        apply_local_overlay(config, &local_path, home, explicit_local.is_some())?;
    }
    Ok((local_path, local_exists))
}

/// The directory that holds the catalog file at `shared_path`: where its relative paths resolve.
fn catalog_directory(shared_path: &Path) -> Result<&Path, ConfigError> {
    shared_path.parent().ok_or_else(|| ConfigError::NoParent {
        path: shared_path.to_path_buf(),
    })
}

fn resolve_shared_paths(
    config: &mut Config,
    shared_dir: &Path,
    home: Option<&Path>,
    executable_path: Option<&OsStr>,
) -> Result<(), ConfigError> {
    resolve_settings_paths(&mut config.settings, shared_dir, home, "shared")?;
    resolve_runtime_paths(
        &mut config.backends,
        shared_dir,
        home,
        executable_path,
        "shared",
    )
}

/// Resolves the directories of a `[settings]` table beside the file that holds it; `origin`
/// ("shared", "user") names the file in a refusal.
fn resolve_settings_paths(
    settings: &mut Settings,
    directory: &Path,
    home: Option<&Path>,
    origin: &str,
) -> Result<(), ConfigError> {
    settings.model_dir = resolve_path(
        &settings.model_dir,
        directory,
        home,
        &format!("{origin} settings.model_dir"),
    )?;
    settings.prompt_cache_stage_dir = resolve_path(
        &settings.prompt_cache_stage_dir,
        directory,
        home,
        &format!("{origin} settings.prompt_cache_stage_dir"),
    )?;
    Ok(())
}

/// Resolves the program and the runtime directory of every runtime beside the file that holds it.
fn resolve_runtime_paths(
    backends: &mut BTreeMap<String, BackendRuntime>,
    directory: &Path,
    home: Option<&Path>,
    executable_path: Option<&OsStr>,
    origin: &str,
) -> Result<(), ConfigError> {
    for (id, runtime) in backends {
        let program = match runtime.program_origin {
            BackendProgramOrigin::Declared => resolve_path(
                &runtime.program,
                directory,
                home,
                &format!("{origin} backends.{id}.program"),
            )?,
            BackendProgramOrigin::LegacyImplicitCommand => {
                resolve_legacy_command(&runtime.program, executable_path)
            }
        };
        runtime.program = program;
        if let Some(runtime_dir) = &runtime.runtime_dir {
            runtime.runtime_dir = Some(resolve_path(
                runtime_dir,
                directory,
                home,
                &format!("{origin} backends.{id}.runtime_dir"),
            )?);
        }
    }
    Ok(())
}

/// What the user catalog supplied: the file and its directory (`${config_dir}` in its rows is that
/// directory, not the shared catalog's), and the rows and roles it carried.
struct UserLayer {
    path: PathBuf,
    directory: PathBuf,
    model_keys: Vec<String>,
    role_names: Vec<String>,
}

/// Layers the user catalog over `config` when the environment names one. A file that is absent
/// (or has no directory to be in), or is the shared catalog itself, changes nothing. Any refusal
/// names the file.
fn apply_user_catalog(
    config: &mut Config,
    shared_path: &Path,
    user_path: Option<&Path>,
    home: Option<&Path>,
    executable_path: Option<&OsStr>,
) -> Result<Option<UserLayer>, ConfigError> {
    let Some(path) = user_path else {
        return Ok(None);
    };
    layer_user_catalog(config, path, shared_path, home, executable_path).map_err(|source| {
        ConfigError::UserCatalog {
            path: path.to_path_buf(),
            source: Box::new(source),
        }
    })
}

fn layer_user_catalog(
    config: &mut Config,
    path: &Path,
    shared_path: &Path,
    home: Option<&Path>,
    executable_path: Option<&OsStr>,
) -> Result<Option<UserLayer>, ConfigError> {
    if same_file(path, shared_path) {
        return Ok(None);
    }
    let input = match fs::read_to_string(path) {
        Ok(input) => input,
        // No file, or a path that runs through a file: there is no user catalog.
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(source) => {
            return Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let directory = path
        .parent()
        .ok_or_else(|| ConfigError::NoParent {
            path: path.to_path_buf(),
        })?
        .to_path_buf();
    let mut user = parse_user_catalog(&input)?;
    resolve_user_paths(&mut user, &directory, home, executable_path)?;
    let model_keys = user.models.iter().map(|model| model.key.clone()).collect();
    let role_names = user.roles.keys().cloned().collect();
    config.merge_user_catalog(user)?;
    Ok(Some(UserLayer {
        path: path.to_path_buf(),
        directory,
        model_keys,
        role_names,
    }))
}

/// Whether two paths are the same file, links followed; paths that cannot be resolved are the same
/// only when they are equal. The product asks the same question before it writes a role: a catalog
/// that *is* the user catalog has no user layer to write into.
pub(crate) fn same_file(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn resolve_user_paths(
    user: &mut UserCatalog,
    directory: &Path,
    home: Option<&Path>,
    executable_path: Option<&OsStr>,
) -> Result<(), ConfigError> {
    if let Some(settings) = user.settings.as_mut() {
        resolve_settings_paths(settings, directory, home, "user")?;
    }
    resolve_runtime_paths(&mut user.backends, directory, home, executable_path, "user")
}

/// Whether `model` has the runtime mode `mode`, asked the way `POST /mode` asks: its backend applies
/// modes by restarting, and the mode table of its profile has the name.
fn mode_is_supported(model: &ModelConfig, mode: &str) -> bool {
    preset_mode_launch_for_model_with_preserve(model, mode, true).is_ok()
}

/// Checks the roles of the merged catalog. A refusal the user catalog can have caused (the role is
/// its own, or the model is a row it supplied) names that file.
fn check_roles(config: &Config, user_layer: Option<&UserLayer>) -> Result<(), ConfigError> {
    config.validate_roles(mode_is_supported).map_err(|error| {
        let (ConfigError::RoleModelMissing { role, model }
        | ConfigError::RoleModeUnsupported { role, model, .. }) = &error
        else {
            return error;
        };
        match user_layer {
            Some(layer) if layer.role_names.contains(role) || layer.model_keys.contains(model) => {
                ConfigError::UserCatalog {
                    path: layer.path.clone(),
                    source: Box::new(error),
                }
            }
            _ => error,
        }
    })
}

/// Whether the typed profile of `model`, its `sampling.preset` expanded, can launch on its engine
/// with the arguments of the default preset `preset`.
fn check_model_profile(model: &ModelConfig, preset: &[String]) -> Result<(), LaunchError> {
    let Some(profile) = model.profile.as_ref() else {
        return Ok(());
    };
    let spec = model.backend_kind().spec();
    let effective = effective_profile(
        spec,
        &model.key,
        profile,
        model.runtime_mode_profile.as_ref(),
    )?;
    check_profile(spec, model, &effective, preset)
}

/// The loaded catalog, or the first refusal of its rows.
fn without_refusal((config, refusals): (Config, Vec<ConfigError>)) -> Result<Config, ConfigError> {
    refusals.into_iter().next().map_or(Ok(config), Err)
}

/// The rows whose typed profile cannot launch on their engine, judged from the row and
/// the default preset (`check_profile`): a sampling preset that is not one, a knob its engine has
/// no option for, a value its option does not take, a rule its typed knobs break. A refusal is an
/// error of the catalog, naming the model, the engine and the knob, so that a reload keeps the
/// config it had and `ib doctor` says why; only a start leaves it for the launch to find
/// ([`Config::load_to_start`]). One the user catalog can have caused (the row is its own) names
/// that file.
fn typed_profile_refusals(config: &Config, user_layer: Option<&UserLayer>) -> Vec<ConfigError> {
    let preset = config.presets.get(&config.settings.default_preset);
    let preset = preset.map_or(&[][..], Vec::as_slice);
    let refusal_of = |model: &ModelConfig| {
        let refusal = check_model_profile(model, preset).err()?;
        let error = ConfigError::TypedProfile {
            reason: refusal.to_string(),
        };
        Some(match user_layer {
            Some(layer) if layer.model_keys.contains(&model.key) => ConfigError::UserCatalog {
                path: layer.path.clone(),
                source: Box::new(error),
            },
            _ => error,
        })
    };
    config.models.iter().filter_map(refusal_of).collect()
}

/// The user configuration directory a test process sees: one that cannot exist
/// (`platform::paths::impossible_dir`), so a read or a write derived from it fails at once
/// instead of touching the person's own places or the root of the filesystem.
fn no_user_config_dir() -> PathBuf {
    crate::platform::paths::impossible_dir("inference-brain-tests-have-no-user-config")
}

/// The process environment. A test process — the library's own unit tests and the test binaries
/// under `tests/`, which the same check as the guard sees (`platform::paths::is_test_process`) —
/// sees a user configuration directory that does not exist, so no test depends on the
/// developer's home: the developer's own user catalog never decides whether a test passes. The
/// seam a unit test names its own directory through (`with_user_config_home`) is a test build
/// only, so a shipping build never reads it.
pub(crate) fn process_environment(key: &str) -> Option<OsString> {
    if crate::platform::paths::is_test_process() {
        return match key {
            // The seam a unit test names its own directory through is a test build only.
            "XDG_CONFIG_HOME" | "APPDATA" => {
                #[cfg(test)]
                {
                    Some(
                        USER_CONFIG_HOME
                            .with(|home| home.borrow().clone())
                            .unwrap_or_else(|| no_user_config_dir().into_os_string()),
                    )
                }
                #[cfg(not(test))]
                {
                    Some(no_user_config_dir().into_os_string())
                }
            }
            _ => env::var_os(key),
        };
    }
    env::var_os(key)
}

#[cfg(test)]
thread_local! {
    /// The user configuration directory `Config::load` sees on this thread, when a unit test
    /// chose one.
    static USER_CONFIG_HOME: std::cell::RefCell<Option<OsString>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `body` with `Config::load` on this thread looking for the user catalog in `config_home`
/// (`<config_home>/inference-brain/catalog.toml`), for a test of what the library does with the
/// real load path. The directory is the thread's again when `body` returns or panics.
#[cfg(all(test, unix))]
pub(crate) fn with_user_config_home<T>(config_home: &Path, body: impl FnOnce() -> T) -> T {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            USER_CONFIG_HOME.with(|home| *home.borrow_mut() = None);
        }
    }
    USER_CONFIG_HOME.with(|home| *home.borrow_mut() = Some(config_home.as_os_str().to_owned()));
    let _restore = Restore;
    body()
}

fn apply_local_overlay(
    config: &mut Config,
    local_path: &Path,
    home: Option<&Path>,
    explicit: bool,
) -> Result<(), ConfigError> {
    let input = fs::read_to_string(local_path).map_err(|source| ConfigError::ReadLocal {
        path: local_path.to_path_buf(),
        explicit,
        source,
    })?;
    let overlay =
        toml::from_str::<RawLocalConfig>(&input).map_err(|source| ConfigError::ParseLocal {
            path: local_path.to_path_buf(),
            explicit,
            source: Box::new(source),
        })?;
    let local_dir = local_path
        .parent()
        .ok_or_else(|| ConfigError::LocalNoParent {
            path: local_path.to_path_buf(),
        })?;

    if let Some(model_dir) = overlay.settings.model_dir {
        config.settings.model_dir =
            resolve_path(&model_dir, local_dir, home, "local settings.model_dir")?;
    }
    if let Some(prompt_cache_dir) = overlay.settings.prompt_cache_dir {
        config.settings.prompt_cache_dir = resolve_path(
            &prompt_cache_dir,
            local_dir,
            home,
            "local settings.prompt_cache_dir",
        )?;
    }
    if let Some(directory) = overlay.settings.prompt_cache_stage_dir {
        config.settings.prompt_cache_stage_dir = resolve_path(
            &directory,
            local_dir,
            home,
            "local settings.prompt_cache_stage_dir",
        )?;
    }
    config.host.gpu = overlay.settings.gpu.or(config.host.gpu);
    config.host.threads = overlay
        .settings
        .threads
        .map(NonZeroU32::get)
        .or(config.host.threads);
    config.host.threads_batch = overlay
        .settings
        .threads_batch
        .map(NonZeroU32::get)
        .or(config.host.threads_batch);
    config.host.backend_memory_high_mib = overlay
        .settings
        .backend_memory_high_mib
        .map(NonZeroU64::get)
        .or(config.host.backend_memory_high_mib);
    apply_local_backends(config, overlay.backends, local_dir, home)
}

/// Applies the overlay's per-runtime program and runtime directory to the declared runtimes.
fn apply_local_backends(
    config: &mut Config,
    backends: std::collections::BTreeMap<String, RawLocalBackend>,
    local_dir: &Path,
    home: Option<&Path>,
) -> Result<(), ConfigError> {
    for (id, local_backend) in backends {
        let runtime = config
            .backends
            .get_mut(&id)
            .ok_or_else(|| ConfigError::UnknownLocalRuntime { id: id.clone() })?;
        if local_backend.program.is_none() && local_backend.runtime_dir.is_none() {
            return Err(ConfigError::EmptyLocalBackend { id });
        }
        if let Some(program) = local_backend.program {
            let program = resolve_path(
                &program,
                local_dir,
                home,
                &format!("local backends.{id}.program"),
            )?;
            runtime.replace_with_declared_program(program);
        }
        if let Some(directory) = local_backend.runtime_dir {
            runtime.runtime_dir = Some(resolve_path(
                &directory,
                local_dir,
                home,
                &format!("local backends.{id}.runtime_dir"),
            )?);
        }
    }
    Ok(())
}

fn apply_environment_overrides<F>(
    config: &mut Config,
    shared_dir: &Path,
    home: Option<&Path>,
    environment: &F,
) -> Result<(), ConfigError>
where
    F: Fn(&str) -> Option<OsString>,
{
    if let Some(value) = environment("INFERENCE_BRAIN_MODEL_DIR") {
        config.settings.model_dir = resolve_path(
            Path::new(&value),
            shared_dir,
            home,
            "INFERENCE_BRAIN_MODEL_DIR",
        )?;
    }
    if let Some(value) = environment("INFERENCE_BRAIN_PROMPT_CACHE_DIR") {
        config.settings.prompt_cache_dir = resolve_path(
            Path::new(&value),
            shared_dir,
            home,
            "INFERENCE_BRAIN_PROMPT_CACHE_DIR",
        )?;
    }
    if let Some(value) = environment("INFERENCE_BRAIN_PROMPT_CACHE_STAGE_DIR") {
        config.settings.prompt_cache_stage_dir = resolve_path(
            Path::new(&value),
            shared_dir,
            home,
            "INFERENCE_BRAIN_PROMPT_CACHE_STAGE_DIR",
        )?;
    }
    for (id, runtime) in &mut config.backends {
        let variable = format!(
            "INFERENCE_BRAIN_BACKEND_{}_PROGRAM",
            normalize_runtime_id(id)
        );
        if let Some(value) = environment(&variable) {
            let program = resolve_path(Path::new(&value), shared_dir, home, variable.as_str())?;
            runtime.replace_with_declared_program(program);
        }
        let variable = format!(
            "INFERENCE_BRAIN_BACKEND_{}_RUNTIME_DIR",
            normalize_runtime_id(id)
        );
        if let Some(value) = environment(&variable) {
            runtime.runtime_dir = Some(resolve_path(
                Path::new(&value),
                shared_dir,
                home,
                variable.as_str(),
            )?);
        }
    }
    Ok(())
}

fn normalize_runtime_id(id: &str) -> String {
    id.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn validate_environment_key_collisions(config: &Config) -> Result<(), ConfigError> {
    let mut runtimes_by_key = std::collections::BTreeMap::new();
    for id in config.backends.keys() {
        let variable = format!(
            "INFERENCE_BRAIN_BACKEND_{}_PROGRAM",
            normalize_runtime_id(id)
        );
        if let Some(previous) = runtimes_by_key.insert(variable.clone(), id.as_str()) {
            return Err(ConfigError::EnvironmentKeyCollision {
                first: previous.to_owned(),
                second: id.clone(),
                variable,
            });
        }
    }
    Ok(())
}

fn resolve_legacy_command(value: &Path, executable_path: Option<&OsStr>) -> PathBuf {
    find_executable_on_path(value.as_os_str(), executable_path)
        .unwrap_or_else(|| value.to_path_buf())
}

fn resolve_path(
    value: &Path,
    base: &Path,
    home: Option<&Path>,
    label: &str,
) -> Result<PathBuf, ConfigError> {
    let mut components = value.components();
    let first = components.next();
    let expanded = if matches!(first, Some(Component::Normal(name)) if name == OsStr::new("~")) {
        home.ok_or_else(|| ConfigError::HomeUnavailable {
            label: label.to_owned(),
        })?
        .join(components.as_path())
    } else if matches!(first, Some(Component::Normal(name)) if starts_with_ascii_tilde(name)) {
        return Err(ConfigError::NamedUserHome {
            path: value.to_path_buf(),
            label: label.to_owned(),
        });
    } else if value.is_absolute() {
        value.to_path_buf()
    } else {
        base.join(value)
    };
    Ok(expanded)
}

#[cfg(unix)]
fn starts_with_ascii_tilde(value: &OsStr) -> bool {
    use std::os::unix::ffi::OsStrExt;

    value.as_bytes().first() == Some(&b'~')
}

#[cfg(not(unix))]
fn starts_with_ascii_tilde(value: &OsStr) -> bool {
    value.to_str().is_some_and(|value| value.starts_with('~'))
}

/// A path as the daemon resolves it: the path itself when it is absolute, else beside the working
/// directory. The catalog load uses it, and `control_plane::snapshot` publishes the result, so a
/// read names the file the daemon reads and not the text one of its callers was handed.
pub(crate) fn absolute_path(path: &Path) -> Result<PathBuf, ConfigError> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let cwd = env::current_dir().map_err(ConfigError::CurrentDirectory)?;
    Ok(cwd.join(path))
}

fn expand_model_args(
    config: &mut Config,
    shared_dir: &Path,
    user_layer: Option<&UserLayer>,
) -> Result<(), ConfigError> {
    let model_dir = config.settings.model_dir.clone();
    for model in &mut config.models {
        let config_dir = user_layer
            .filter(|layer| layer.model_keys.contains(&model.key))
            .map_or(shared_dir, |layer| layer.directory.as_path());
        for argument in &mut model.args {
            *argument = expand_model_argument(argument, &model_dir, config_dir, &model.key)?;
        }
        expand_profile_paths(model, &model_dir, config_dir)?;
    }
    Ok(())
}

/// The paths of the row's typed profile, expanded as its `args` are: one place for every backend,
/// so that a typed `speculative.model = "${model_dir}/draft.gguf"` reaches the engine as the path
/// the same text would be in `args`.
fn expand_profile_paths(
    model: &mut ModelConfig,
    model_dir: &Path,
    config_dir: &Path,
) -> Result<(), ConfigError> {
    let Some(profile) = model.profile.as_mut() else {
        return Ok(());
    };
    for path in profile.paths_mut() {
        *path = expand_model_argument(path, model_dir, config_dir, &model.key)?;
    }
    Ok(())
}

fn expand_model_argument(
    input: &str,
    model_dir: &Path,
    config_dir: &Path,
    model_key: &str,
) -> Result<String, ConfigError> {
    const MODEL_DIR: &str = "${model_dir}";
    const CONFIG_DIR: &str = "${config_dir}";
    let mut output = String::with_capacity(input.len());
    let mut remaining = input;
    while let Some(index) = remaining.find("${") {
        output.push_str(&remaining[..index]);
        remaining = &remaining[index..];
        if let Some(rest) = remaining.strip_prefix(MODEL_DIR) {
            let value = model_dir
                .to_str()
                .ok_or_else(|| ConfigError::ModelDirectoryNotUtf8 {
                    model: model_key.to_owned(),
                })?;
            output.push_str(value);
            remaining = rest;
        } else if let Some(rest) = remaining.strip_prefix(CONFIG_DIR) {
            let value = config_dir
                .to_str()
                .ok_or_else(|| ConfigError::ConfigDirectoryNotUtf8 {
                    model: model_key.to_owned(),
                })?;
            output.push_str(value);
            remaining = rest;
        } else {
            output.push_str("${");
            remaining = &remaining[2..];
        }
    }
    output.push_str(remaining);
    Ok(output)
}

#[cfg(test)]
mod parsed_tests;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod typed_path_tests;
#[cfg(test)]
mod typed_profile_tests;
#[cfg(test)]
mod typed_value_tests;
#[cfg(test)]
mod user_catalog_tests;

#[cfg(test)]
mod tests {
    use crate::config::{Config, ConfigError};
    use crate::testkit::TempDir;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};

    #[test]
    fn stage_directory_uses_host_overlay_and_environment_precedence_without_creating_files() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("models.toml");
        let local = temp.join("machine.toml");
        fs::write(&shared, shared_config("models", "bin/llama-server")).unwrap();
        fs::write(
            &local,
            "[settings]\nprompt_cache_stage_dir = \"host-stages\"\n",
        )
        .unwrap();
        let loaded = Config::load_with_env(&shared, |key| match key {
            "INFERENCE_BRAIN_LOCAL_CONFIG" => Some(local.as_os_str().to_owned()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            loaded.settings.prompt_cache_stage_dir,
            temp.join("host-stages")
        );
        let loaded = Config::load_with_env(&shared, |key| match key {
            "INFERENCE_BRAIN_LOCAL_CONFIG" => Some(local.as_os_str().to_owned()),
            "INFERENCE_BRAIN_PROMPT_CACHE_STAGE_DIR" => Some("environment-stages".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            loaded.settings.prompt_cache_stage_dir,
            temp.join("environment-stages")
        );
        assert!(!temp.join("host-stages").exists());
        assert!(!temp.join("environment-stages").exists());
    }

    #[test]
    fn prompt_cache_directory_supports_host_overlay_and_environment_precedence() {
        let temp = TempDir::new("host-config");
        let shared_dir = temp.join("shared");
        let local_dir = temp.join("host");
        fs::create_dir_all(&shared_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let shared = shared_dir.join("models.toml");
        let local = local_dir.join("machine.toml");
        let catalog = shared_config("models", "bin/llama-server").replace(
            "[settings]",
            "[settings]\nprompt_cache_dir = \"/portable/cache\"",
        );
        fs::write(&shared, catalog).unwrap();
        assert_eq!(
            Config::load_with_env(&shared, |_| None)
                .unwrap()
                .settings
                .prompt_cache_dir,
            PathBuf::from("/portable/cache")
        );

        for value in ["nvme-slot-cache", "~/.local/state/inference-brain/slots"] {
            fs::write(
                &local,
                format!("[settings]\nprompt_cache_dir = \"{value}\"\n"),
            )
            .unwrap();
            let config = Config::load_with_env(&shared, |key| match key {
                "INFERENCE_BRAIN_LOCAL_CONFIG" => Some(local.as_os_str().to_owned()),
                "HOME" => Some(temp.path().as_os_str().to_owned()),
                _ => None,
            })
            .unwrap();
            let expected = if value.starts_with('~') {
                temp.join(".local/state/inference-brain/slots")
            } else {
                local_dir.join(value)
            };
            assert_eq!(config.settings.prompt_cache_dir, expected);
            assert!(
                !expected.exists(),
                "configuration loading must not create checkpoints"
            );
        }
        let config = Config::load_with_env(&shared, |key| match key {
            "INFERENCE_BRAIN_LOCAL_CONFIG" => Some(local.as_os_str().to_owned()),
            "INFERENCE_BRAIN_PROMPT_CACHE_DIR" => Some("environment/slot-cache".into()),
            "HOME" => Some(temp.path().as_os_str().to_owned()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            config.settings.prompt_cache_dir,
            shared_dir.join("environment/slot-cache")
        );
    }

    #[test]
    fn strata_runtime_directory_obeys_shared_local_environment_precedence() {
        let temp = TempDir::new("host-config");
        let shared_dir = temp.join("shared");
        let local_dir = temp.join("host");
        fs::create_dir_all(&shared_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let shared = shared_dir.join("inference-brain.models.toml");
        let local = local_dir.join("strata.local.toml");
        fs::write(&shared, format!("{}\n[backends.strata]\nkind = \"strata\"\nprogram = \"runtimes/strata/.venv/bin/python\"\nruntime_dir = \"runtimes/strata\"\n", shared_config("models", "bin/llama-server"))).unwrap();
        let config = Config::load_with_env(&shared, |_| None).unwrap();
        assert_eq!(
            config.backends["strata"].runtime_dir.as_deref(),
            Some(shared_dir.join("runtimes/strata").as_path())
        );
        fs::write(&local, "[backends.strata]\nruntime_dir = \"checkout\"\n").unwrap();
        let local_config = Config::load_with_env(&shared, |key| match key {
            "INFERENCE_BRAIN_LOCAL_CONFIG" => Some(local.as_os_str().to_owned()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            local_config.backends["strata"].runtime_dir.as_deref(),
            Some(local_dir.join("checkout").as_path())
        );
        assert_eq!(
            local_config.backends["strata"].program,
            shared_dir.join("runtimes/strata/.venv/bin/python")
        );
        let env_config = Config::load_with_env(&shared, |key| match key {
            "INFERENCE_BRAIN_LOCAL_CONFIG" => Some(local.as_os_str().to_owned()),
            "INFERENCE_BRAIN_BACKEND_STRATA_RUNTIME_DIR" => Some("environment/checkout".into()),
            "INFERENCE_BRAIN_BACKEND_STRATA_PROGRAM" => Some("environment/python".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            env_config.backends["strata"].runtime_dir.as_deref(),
            Some(shared_dir.join("environment/checkout").as_path())
        );
        assert_eq!(
            env_config.backends["strata"].program,
            shared_dir.join("environment/python")
        );
    }

    #[test]
    fn sibling_overlay_resolves_local_values_against_its_own_directory() {
        let temp = TempDir::new("host-config");
        let shared_dir = temp.join("shared");
        let local_dir = temp.join("host");
        fs::create_dir_all(&shared_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        let shared = shared_dir.join("inference-brain.models.toml");
        let local = shared_dir.join("inference-brain.local.toml");
        fs::write(&shared, shared_config("models", "bin/llama-server")).unwrap();
        fs::write(
            &local,
            "[settings]\nmodel_dir = \"../host/models\"\n\n[backends.llama-cpp]\nprogram = \"../host/bin/llama-server\"\n",
        )
        .unwrap();

        let config = Config::load_with_env(&shared, |_| None).unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(config.settings.model_dir, shared_dir.join("../host/models"));
        assert_eq!(
            config.backend_program(model).unwrap(),
            shared_dir.join("../host/bin/llama-server")
        );
        assert_eq!(config.local_config_path(), &local);
        assert!(config.local_config_loaded());
    }

    #[cfg(unix)]
    #[test]
    fn explicit_shared_bare_program_is_config_relative_even_when_path_has_a_match() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let bin = temp.join("bin");
        fs::create_dir_all(&bin).unwrap();
        write_executable(&bin.join("server"));
        fs::write(&shared, shared_config("models", "server")).unwrap();

        let config = Config::load_with_env(&shared, |key| {
            (key == "PATH").then(|| bin.as_os_str().to_os_string())
        })
        .unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(config.backend_program(model).unwrap(), temp.join("server"));
    }

    #[cfg(unix)]
    #[test]
    fn explicit_local_bare_program_is_local_config_relative_even_when_path_has_a_match() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let local_dir = temp.join("host");
        let local = local_dir.join("selected.toml");
        let bin = temp.join("bin");
        fs::create_dir_all(&local_dir).unwrap();
        fs::create_dir_all(&bin).unwrap();
        write_executable(&bin.join("server"));
        fs::write(&shared, shared_config("models", "shared/server")).unwrap();
        fs::write(&local, "[backends.llama-cpp]\nprogram = \"server\"\n").unwrap();

        let config = Config::load_with_env(&shared, |key| match key {
            "INFERENCE_BRAIN_LOCAL_CONFIG" => Some(local.as_os_str().to_os_string()),
            "PATH" => Some(bin.as_os_str().to_os_string()),
            _ => None,
        })
        .unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(
            config.backend_program(model).unwrap(),
            local_dir.join("server")
        );
    }

    #[test]
    fn missing_automatic_overlay_is_allowed_and_reported() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        fs::write(&shared, shared_config("models", "bin/llama-server")).unwrap();

        let config = Config::load_with_env(&shared, |_| None).unwrap();

        assert_eq!(config.settings.model_dir, temp.join("models"));
        assert_eq!(
            config.local_config_path(),
            temp.join("inference-brain.local.toml")
        );
        assert!(!config.local_config_loaded());
    }

    #[test]
    fn explicit_overlay_must_exist_and_parse() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let missing = temp.join("selected.toml");
        fs::write(&shared, shared_config("models", "bin/llama-server")).unwrap();
        let selected = missing.as_os_str().to_os_string();

        let error = Config::load_with_env(&shared, |key| {
            (key == "INFERENCE_BRAIN_LOCAL_CONFIG").then(|| selected.clone())
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("explicit local config"));
        assert!(error.contains(missing.to_str().unwrap()));

        fs::write(&missing, "this is not toml = [").unwrap();
        let error = Config::load_with_env(&shared, |key| {
            (key == "INFERENCE_BRAIN_LOCAL_CONFIG").then(|| selected.clone())
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("parse explicit local config"));
    }

    #[test]
    fn local_overlay_rejects_unknown_fields_and_backend_ids() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let local = temp.join("inference-brain.local.toml");
        fs::write(&shared, shared_config("models", "bin/llama-server")).unwrap();

        fs::write(&local, "[settings]\ndefault_port = 9000\n").unwrap();
        let error = Config::load_with_env(&shared, |_| None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("default_port"));

        fs::write(
            &local,
            "[backends.not-configured]\nprogram = \"bin/server\"\n",
        )
        .unwrap();
        let error = Config::load_with_env(&shared, |_| None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown backend runtime `not-configured`"));
    }

    #[test]
    fn environment_overrides_local_and_shared_paths_with_normalized_runtime_ids() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let local = temp.join("inference-brain.local.toml");
        fs::write(
            &shared,
            shared_config("shared-models", "shared/bin/llama-server"),
        )
        .unwrap();
        fs::write(
            &local,
            "[settings]\nmodel_dir = \"local-models\"\n\n[backends.llama-cpp]\nprogram = \"local/bin/llama-server\"\n",
        )
        .unwrap();
        let env = BTreeMap::from([
            (
                "INFERENCE_BRAIN_MODEL_DIR".to_string(),
                std::ffi::OsString::from("env-models"),
            ),
            (
                "INFERENCE_BRAIN_BACKEND_LLAMA_CPP_PROGRAM".to_string(),
                std::ffi::OsString::from("env/bin/llama-server"),
            ),
        ]);

        let config = Config::load_with_env(&shared, |key| env.get(key).cloned()).unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(config.settings.model_dir, temp.join("env-models"));
        assert_eq!(
            config.backend_program(model).unwrap(),
            temp.join("env/bin/llama-server")
        );
    }

    #[test]
    fn local_and_environment_overrides_apply_to_synthetic_legacy_model_runtime() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let local = temp.join("inference-brain.local.toml");
        fs::write(&shared, legacy_model_config("shared/model-llama")).unwrap();
        fs::write(
            &local,
            "[backends.legacy-model-llama-cpp-minimal]\nprogram = \"local/llama-server\"\n",
        )
        .unwrap();

        let local_config = Config::load_with_env(&shared, |_| None).unwrap();
        let model = local_config.model("minimal").unwrap();
        assert_eq!(
            local_config.backend_program(model).unwrap(),
            temp.join("local/llama-server")
        );

        let env_config = Config::load_with_env(&shared, |key| {
            (key == "INFERENCE_BRAIN_BACKEND_LEGACY_MODEL_LLAMA_CPP_MINIMAL_PROGRAM")
                .then(|| std::ffi::OsString::from("env/llama-server"))
        })
        .unwrap();
        let model = env_config.model("minimal").unwrap();
        assert_eq!(
            env_config.backend_program(model).unwrap(),
            temp.join("env/llama-server")
        );
    }

    #[cfg(unix)]
    #[test]
    fn bare_legacy_executable_is_selected_from_injected_path() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let bin = temp.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let vllm = bin.join("vllm");
        write_executable(&vllm);
        fs::write(&shared, legacy_vllm_config()).unwrap();

        let config = Config::load_with_env(&shared, |key| {
            (key == "PATH").then(|| bin.as_os_str().to_os_string())
        })
        .unwrap();
        let model = config.model("minimal").unwrap();

        assert_eq!(config.backend_program(model).unwrap(), vllm);
    }

    #[test]
    fn normalized_runtime_environment_keys_must_be_unique() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let input = shared_config("models", "bin/llama-server").replacen(
            "[[models]]",
            "[backends.a-b]\nkind = \"llama-cpp\"\nprogram = \"a\"\n\n[backends.a_b]\nkind = \"llama-cpp\"\nprogram = \"b\"\n\n[[models]]",
            1,
        );
        fs::write(&shared, input).unwrap();

        let error = Config::load_with_env(&shared, |_| None)
            .unwrap_err()
            .to_string();

        assert!(error.contains("a-b"));
        assert!(error.contains("a_b"));
        assert!(error.contains("INFERENCE_BRAIN_BACKEND_A_B_PROGRAM"));
    }

    #[test]
    fn placeholder_replacement_does_not_rescan_inserted_path_text() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let mut input = shared_config("${config_dir}/models", "bin/llama-server");
        input = input.replace("args = []", "args = [\"${model_dir}/chat.jinja\"]");
        fs::write(&shared, input).unwrap();

        let config = Config::load_with_env(&shared, |_| None).unwrap();
        let argument = &config.model("minimal").unwrap().args[0];

        assert_eq!(
            argument,
            &temp
                .join("${config_dir}/models/chat.jinja")
                .to_string_lossy()
        );
    }

    #[cfg(unix)]
    #[test]
    fn relative_paths_preserve_parent_components_across_symlinks() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new("host-config");
        let physical_config = temp.join("physical/config");
        fs::create_dir_all(&physical_config).unwrap();
        let linked_config = temp.join("linked-config");
        symlink(&physical_config, &linked_config).unwrap();
        let shared = linked_config.join("inference-brain.models.toml");
        fs::write(&shared, shared_config("../models", "bin/llama-server")).unwrap();

        let config = Config::load_with_env(&shared, |_| None).unwrap();

        assert_eq!(config.settings.model_dir, linked_config.join("../models"));
    }

    #[cfg(unix)]
    #[test]
    fn explicit_non_utf8_local_config_path_is_honored() {
        use std::os::unix::ffi::OsStringExt;

        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        fs::write(&shared, shared_config("models", "bin/llama-server")).unwrap();
        let local_name = std::ffi::OsString::from_vec(b"local-\xff.toml".to_vec());
        let local = temp.join(local_name);
        fs::write(&local, "[settings]\nmodel_dir = \"local-models\"\n").unwrap();
        let selected = local.as_os_str().to_os_string();

        let config = Config::load_with_env(&shared, |key| {
            (key == "INFERENCE_BRAIN_LOCAL_CONFIG").then(|| selected.clone())
        })
        .unwrap();

        assert_eq!(config.local_config_path(), local);
        assert_eq!(config.settings.model_dir, temp.join("local-models"));
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_placeholder_value_is_an_explicit_error() {
        use std::os::unix::ffi::OsStringExt;

        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let mut input = shared_config("models", "bin/llama-server");
        input = input.replace("args = []", "args = [\"${model_dir}/chat.jinja\"]");
        fs::write(&shared, input).unwrap();
        let non_utf8 = std::ffi::OsString::from_vec(b"models-\xff".to_vec());

        let error = Config::load_with_env(&shared, |key| {
            (key == "INFERENCE_BRAIN_MODEL_DIR").then(|| non_utf8.clone())
        })
        .unwrap_err()
        .to_string();

        assert!(error.contains("model_dir"));
        assert!(error.contains("UTF-8"));
        assert!(error.contains("model `minimal` argument"));
    }

    #[test]
    fn tilde_expands_from_injected_home_but_named_users_are_rejected() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let home = temp.join("home");
        fs::write(&shared, shared_config("~/models", "~/bin/llama-server")).unwrap();

        let config = Config::load_with_env(&shared, |key| {
            (key == "HOME").then(|| home.as_os_str().to_os_string())
        })
        .unwrap();
        let model = config.model("minimal").unwrap();
        assert_eq!(config.settings.model_dir, home.join("models"));
        assert_eq!(
            config.backend_program(model).unwrap(),
            home.join("bin/llama-server")
        );

        fs::write(
            &shared,
            shared_config("~colleague/models", "bin/llama-server"),
        )
        .unwrap();
        let error = Config::load_with_env(&shared, |key| {
            (key == "HOME").then(|| home.as_os_str().to_os_string())
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("unsupported named-user home path `~colleague/models`"));
    }

    #[test]
    fn model_args_expand_only_supported_literal_placeholders() {
        let temp = TempDir::new("host-config");
        let shared = temp.join("inference-brain.models.toml");
        let mut input = shared_config("models", "bin/llama-server");
        input = input.replace(
            "args = []",
            "args = [\"${model_dir}/chat.jinja\", \"${config_dir}/templates/chat.jinja\", \"$HOME/untouched\", \"${OTHER}/untouched\"]",
        );
        fs::write(&shared, input).unwrap();

        let config = Config::load_with_env(&shared, |_| None).unwrap();
        let args = &config.model("minimal").unwrap().args;

        // Compared as paths: the literal `/templates/...` after the directory is a forward slash,
        // which Windows accepts next to the backslashes of the directory.
        assert_eq!(Path::new(&args[0]), temp.join("models/chat.jinja"));
        assert_eq!(Path::new(&args[1]), temp.join("templates/chat.jinja"));
        assert_eq!(args[2], "$HOME/untouched");
        assert_eq!(args[3], "${OTHER}/untouched");
    }

    fn shared_config(model_dir: &str, program: &str) -> String {
        format!(
            r#"[settings]
default_model = "minimal"
default_preset = "balanced"
default_port = 8081
model_dir = "{model_dir}"

[backends.llama-cpp]
kind = "llama-cpp"
program = "{program}"

[[models]]
key = "minimal"
file = "minimal.gguf"
alias = "minimal"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = []
"#
        )
    }

    fn legacy_model_config(model_llama_dir: &str) -> String {
        format!(
            r#"[settings]
default_model = "minimal"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "default-llama"
model_dir = "models"

[[models]]
key = "minimal"
file = "minimal.gguf"
llama_cpp_dir = "{model_llama_dir}"
alias = "minimal"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = []
"#
        )
    }

    #[cfg(unix)]
    fn legacy_vllm_config() -> &'static str {
        r#"[settings]
default_model = "minimal"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "default-llama"
model_dir = "models"

[[models]]
key = "minimal"
file = "remote-model"
model_ref = "owner/remote-model"
alias = "minimal"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "vllm-nightly"
hint = "test"
args = []
"#
    }

    #[cfg(unix)]
    fn write_executable(path: &Path) {
        use std::os::unix::fs::PermissionsExt;

        fs::write(path, "#!/bin/sh\n").unwrap();
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn error_text_is_unchanged() {
        let path = || PathBuf::from("/c/models.toml");
        let io = || std::io::Error::other("denied");
        let text = |value: &str| value.to_owned();
        let toml_error = toml::from_str::<toml::Table>("a = ").unwrap_err();
        let toml_text = toml_error.to_string();
        let cases = [
            (
                ConfigError::NoParent { path: path() },
                "config path has no parent: /c/models.toml".to_owned(),
            ),
            (
                ConfigError::Read {
                    path: path(),
                    source: io(),
                },
                "read /c/models.toml: denied".to_owned(),
            ),
            (
                ConfigError::Parse {
                    path: path(),
                    source: Box::new(ConfigError::EmptyModelKey),
                },
                "parse /c/models.toml: model key must not be empty".to_owned(),
            ),
            (
                ConfigError::EnvironmentKeyCollision {
                    first: text("a-b"),
                    second: text("a_b"),
                    variable: text("INFERENCE_BRAIN_BACKEND_A_B_PROGRAM"),
                },
                "backend runtime ids `a-b` and `a_b` collide on environment key `INFERENCE_BRAIN_BACKEND_A_B_PROGRAM`".to_owned(),
            ),
            (
                ConfigError::HomeUnavailable {
                    label: text("local settings.model_dir"),
                },
                "local settings.model_dir uses `~` but HOME is unavailable".to_owned(),
            ),
            (
                ConfigError::NamedUserHome {
                    path: PathBuf::from("~bob/models"),
                    label: text("INFERENCE_BRAIN_MODEL_DIR"),
                },
                "unsupported named-user home path `~bob/models` in INFERENCE_BRAIN_MODEL_DIR"
                    .to_owned(),
            ),
            (
                ConfigError::InspectLocal {
                    path: path(),
                    source: io(),
                },
                "inspect local config /c/models.toml: denied".to_owned(),
            ),
            (
                ConfigError::ExplicitLocalMissing { path: path() },
                "explicit local config does not exist: /c/models.toml".to_owned(),
            ),
            (
                ConfigError::ReadLocal {
                    path: path(),
                    explicit: false,
                    source: io(),
                },
                "read local config /c/models.toml: denied".to_owned(),
            ),
            (
                ConfigError::ReadLocal {
                    path: path(),
                    explicit: true,
                    source: io(),
                },
                "read explicit local config /c/models.toml: denied".to_owned(),
            ),
            (
                ConfigError::ParseLocal {
                    path: path(),
                    explicit: true,
                    source: Box::new(toml_error),
                },
                format!("parse explicit local config /c/models.toml: {toml_text}"),
            ),
            (
                ConfigError::LocalNoParent { path: path() },
                "local config path has no parent: /c/models.toml".to_owned(),
            ),
            (
                ConfigError::UnknownLocalRuntime { id: text("gpu") },
                "unknown backend runtime `gpu` in local config".to_owned(),
            ),
            (
                ConfigError::EmptyLocalBackend { id: text("gpu") },
                "local backends.gpu must set program or runtime_dir".to_owned(),
            ),
            (
                ConfigError::CurrentDirectory(io()),
                "current_dir: denied".to_owned(),
            ),
            (
                ConfigError::ModelDirectoryNotUtf8 { model: text("m") },
                "model `m` argument cannot expand model_dir because the path is not valid UTF-8"
                    .to_owned(),
            ),
            (
                ConfigError::ConfigDirectoryNotUtf8 { model: text("m") },
                "model `m` argument cannot expand config_dir because the path is not valid UTF-8"
                    .to_owned(),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }
}
