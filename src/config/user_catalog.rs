//! The user catalog: a catalog file in the user's configuration directory that layers over the
//! shared catalog. It has the same tables, so a catalog moved there needs no change, and each is
//! optional: a user catalog can be as small as one `[roles]` table or one row.
//!
//! Layering replaces whole values by key and never merges fields, so a lift (an edit of one knob)
//! cannot straddle two files: a row, a preset, a `[backends.<id>]` table and a role of the user
//! catalog replace the shared one of the same key, and a `[settings]` table replaces the shared
//! one as a whole (a key it leaves out is the default, not the shared value). A new key is added.
//! The file follows the schema rules of any catalog file (`schema_v2`), and the merged catalog is
//! validated as a whole. Where the file is found and where its paths resolve is `host_config`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::roles::{RawRole, build_roles};
use super::{
    BackendProgramOrigin, BackendRuntime, Config, ConfigError, DeclaredProfile,
    LEGACY_MODEL_RUNTIME_PREFIX, ModelConfig, RawBackendRuntime, RawModel, RawPreset, RawProfile,
    RawSettings, Role, Settings, build_mode_profiles, build_models, build_presets,
    checked_settings, declared_backends, schema_v2, validate_config,
};

/// The user catalog as read, before it is merged: each table that the file has.
pub(crate) struct UserCatalog {
    /// The `[settings]` table, which replaces the shared one when the file has it.
    pub(crate) settings: Option<Settings>,
    pub(crate) backends: BTreeMap<String, BackendRuntime>,
    pub(crate) presets: BTreeMap<String, Vec<String>>,
    /// The profiles the file declares as data; a name of the shared catalog is refused, so the
    /// file adds names and replaces no profile (R-T096-3).
    pub(crate) runtime_mode_profiles: BTreeMap<String, Arc<DeclaredProfile>>,
    pub(crate) models: Vec<ModelConfig>,
    pub(crate) roles: BTreeMap<String, Role>,
}

/// A user catalog file: a catalog whose `[settings]` is optional.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawUserCatalog {
    schema: Option<u32>,
    settings: Option<RawSettings>,
    #[serde(default)]
    backends: BTreeMap<String, RawBackendRuntime>,
    #[serde(default)]
    presets: BTreeMap<String, RawPreset>,
    #[serde(default)]
    runtime_mode_profiles: BTreeMap<String, RawProfile>,
    #[serde(default)]
    models: Vec<RawModel>,
    #[serde(default)]
    roles: BTreeMap<String, RawRole>,
}

/// Reads a user catalog with the checks a catalog file gets on its own.
pub(crate) fn parse_user_catalog(input: &str) -> Result<UserCatalog, ConfigError> {
    schema_v2::check_version(input)?;
    let raw = toml::from_str::<RawUserCatalog>(input).map_err(schema_v2::explain_layout)?;
    schema_v2::check_file(raw.schema, &raw.models, input)?;
    let mut backends = declared_backends(raw.backends);
    let settings = match raw.settings {
        Some(raw_settings) => {
            let (settings, legacy) = checked_settings(raw_settings)?;
            legacy.migrate_into(&mut backends);
            Some(settings)
        }
        None => None,
    };
    let models = build_models(raw.models, &mut backends)?;
    refuse_repeated_keys(&models)?;
    Ok(UserCatalog {
        settings,
        backends,
        presets: build_presets(raw.presets),
        runtime_mode_profiles: build_mode_profiles(raw.runtime_mode_profiles)?,
        models,
        roles: build_roles(raw.roles)?,
    })
}

/// A model key twice in the user catalog is refused as the shared catalog refuses it: layering
/// would otherwise let the second row replace the first without a word.
fn refuse_repeated_keys(models: &[ModelConfig]) -> Result<(), ConfigError> {
    let mut seen = BTreeSet::new();
    match models.iter().find(|model| !seen.insert(model.key.as_str())) {
        Some(model) => Err(ConfigError::DuplicateModelKey {
            key: model.key.clone(),
        }),
        None => Ok(()),
    }
}

impl Config {
    /// Layers `user` over this catalog and validates the result. A runtime that only stands for a
    /// legacy implicit command never replaces a runtime the catalog already has.
    pub(crate) fn merge_user_catalog(&mut self, user: UserCatalog) -> Result<(), ConfigError> {
        if let Some(settings) = user.settings {
            self.settings = settings;
        }
        for (id, runtime) in user.backends {
            let implicit = runtime.program_origin == BackendProgramOrigin::LegacyImplicitCommand;
            if !(implicit && self.backends.contains_key(&id)) {
                self.backends.insert(id, runtime);
            }
        }
        self.presets.extend(user.presets);
        // A profile of the user catalog **adds** a name: it overrides no profile of the catalog,
        // so a name both files declare is a refusal (R-T096-3), as a built-in name is.
        for name in user.runtime_mode_profiles.keys() {
            if self.runtime_mode_profiles.contains_key(name) {
                return Err(ConfigError::ModeProfileOverride {
                    profile: name.clone(),
                });
            }
        }
        self.runtime_mode_profiles
            .extend(user.runtime_mode_profiles);
        for model in user.models {
            match self.models.iter_mut().find(|own| own.key == model.key) {
                Some(own) => *own = model,
                None => self.models.push(model),
            }
        }
        self.roles.extend(user.roles);
        // The runtime a legacy `llama_cpp_dir` row registered for itself goes with the row.
        let models = &self.models;
        self.backends.retain(|id, _| {
            !id.starts_with(LEGACY_MODEL_RUNTIME_PREFIX)
                || models.iter().any(|model| &model.backend_runtime == id)
        });
        validate_config(self)
    }
}
