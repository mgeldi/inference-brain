//! Roles: a name for a job, mapped to one model of the catalog and, optionally, a runtime mode of
//! it. `[roles] coder = { model = "key", mode = "thinking" }` in a catalog file; a role of the
//! user catalog wins over the shared catalog's of the same name, as a whole value.
//!
//! This build reads and checks the table, and dispatches on it: the view the public inference port
//! routes by takes the roles of a model of the merged catalog ([`Config::roles_of`], built in
//! `supervisor::views`), a role name in a request's `model` resolves to its model, and the mode
//! rides the switch (`inference_gateway::routing`, R-7). The whole table is the `roles` key of the
//! control socket's model document (`protocol::models::ModelsDto`).
//! A name uses the identifier rules of every catalog key. A role names a model by its key, and
//! its mode must be one the model's runtime-mode table has (`Config::validate_roles` asks the
//! caller, because that table is above this module). Both checks run on the catalog a role ends up
//! in, after the layers are merged, which is what makes a name of the table a name the port can
//! route. A role is a name for a **job**, not a second name of a model: a role named like **any
//! name of its own model** — its key, one of its aliases, the served model id of its entry — is
//! refused at the load (`ConfigError::RoleNamesItsOwnModel`, R-M3-36, C2 m6). The port reads a name
//! in tiers and the model's own names win, so such a role would route to its model and silently
//! drop the mode the role states.

use std::collections::BTreeMap;

use super::{Config, ConfigError, ModelConfig};
use crate::ident::{self, IdentKind, MAX_KEY_BYTES};

/// One role: which model does the job and in which runtime mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Role {
    pub(crate) name: String,
    pub(crate) model: String,
    pub(crate) mode: Option<String>,
}

/// A role as the file writes it: `name = { model = "key", mode = "..." }`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawRole {
    model: String,
    mode: Option<String>,
}

/// The roles of one file, with their names checked.
pub(super) fn build_roles(
    raw: BTreeMap<String, RawRole>,
) -> Result<BTreeMap<String, Role>, ConfigError> {
    raw.into_iter()
        .map(|(name, role)| {
            ident::validate(IdentKind::Key("role name"), &name, MAX_KEY_BYTES).map_err(
                |source| ConfigError::RoleName {
                    name: name.clone(),
                    source,
                },
            )?;
            let built = Role {
                name: name.clone(),
                model: role.model,
                mode: role.mode,
            };
            Ok((name, built))
        })
        .collect()
}

impl Config {
    /// Every role whose model is the row `key`, in name order: the roles the routing view carries
    /// on that row, and the names a request may send for it. A role names its model by its exact
    /// key (`validate_roles` refuses a role whose model the catalog does not have), so an alias, a
    /// file or a reference of the model is no name of a role.
    pub(crate) fn roles_of(&self, key: &str) -> Vec<&Role> {
        self.roles
            .values()
            .filter(|role| role.model == key)
            .collect()
    }

    /// Checks every role against this catalog: its model exists, and `mode_supported` says the
    /// model has the mode it asks for. The first role in name order that fails is reported.
    pub(crate) fn validate_roles(
        &self,
        mode_supported: impl Fn(&ModelConfig, &str) -> bool,
    ) -> Result<(), ConfigError> {
        for role in self.roles.values() {
            let Some(model) = self.models.iter().find(|model| model.key == role.model) else {
                return Err(ConfigError::RoleModelMissing {
                    role: role.name.clone(),
                    model: role.model.clone(),
                });
            };
            if let Some(mode) = role.mode.as_deref()
                && !mode_supported(model, mode)
            {
                return Err(ConfigError::RoleModeUnsupported {
                    role: role.name.clone(),
                    model: role.model.clone(),
                    mode: mode.to_owned(),
                });
            }
        }
        Ok(())
    }
}
