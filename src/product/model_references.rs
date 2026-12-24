//! What a catalog says of a model outside its row, taken out with the row: the three model settings,
//! the `skip_models` of the pre-start hooks and the catalog's own `[roles]`. The loader refuses a
//! catalog that names a model it does not have, so one name left behind blocks the whole removal.
//! `catalog::remove_model` calls [`forget`]; the roles of the user's own file are
//! `service::orphan_roles`.

use super::catalog::SETUP_REQUIRED;
use crate::config::{Config, parse_config};
use toml::Value;
use toml::map::Map;

/// The names by which the settings of one catalog may mean one model.
pub(super) struct Names<'a> {
    key: &'a str,
    /// The catalog before the removal, when it reads on its own: it resolves an alias or a file.
    before: Option<Config>,
}

impl<'a> Names<'a> {
    /// The names of `key` in the catalog `text`, which still has its row.
    pub(super) fn of(text: &str, key: &'a str) -> Self {
        Self {
            key,
            before: parse_config(text).ok(),
        }
    }

    fn mean(&self, value: Option<&Value>) -> bool {
        let Some(name) = value.and_then(Value::as_str) else {
            return false;
        };
        name == self.key
            || self
                .before
                .as_ref()
                .and_then(|config| config.resolve_model(name).ok())
                .is_some_and(|model| model.key == self.key)
    }
}

/// Takes every reference to the removed model out of `root`, whose row is gone already. The default
/// moves to the first model that can start.
pub(super) fn forget(root: &mut Map<String, Value>, names: &Names<'_>) {
    let next = first_live(root);
    if let Some(settings) = root.get_mut("settings").and_then(Value::as_table_mut) {
        if names.mean(settings.get("default_model")) {
            settings.insert("default_model".into(), Value::String(next));
        }
        for setting in ["fallback_model", "approval_model"] {
            if names.mean(settings.get(setting)) {
                settings.remove(setting);
            }
        }
        forget_in_hooks(settings, names.key);
    }
    if let Some(roles) = root.get_mut("roles").and_then(Value::as_table_mut) {
        roles.retain(|_, role| role.get("model").and_then(Value::as_str) != Some(names.key));
    }
}

/// Whether a catalog row is a model that can start: an archived card is not.
pub(super) fn is_live(row: &Value) -> bool {
    row.get("archive").is_none()
}

fn first_live(root: &Map<String, Value>) -> String {
    root.get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| is_live(row))
        .find_map(|row| row.get("key").and_then(Value::as_str))
        .unwrap_or(SETUP_REQUIRED)
        .to_owned()
}

fn forget_in_hooks(settings: &mut Map<String, Value>, key: &str) {
    let hooks = settings
        .get_mut("pre_start_hooks")
        .and_then(Value::as_array_mut);
    for hook in hooks.into_iter().flatten() {
        if let Some(skipped) = hook.get_mut("skip_models").and_then(Value::as_array_mut) {
            skipped.retain(|model| model.as_str() != Some(key));
        }
    }
}
