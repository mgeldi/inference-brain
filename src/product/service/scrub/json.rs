//! Structured scrubbing: a JSON tree is walked field by field instead of being read as text, which
//! is how the product's own logs are written (one compact record per line, no space between a
//! record's keys and the backend's words). A field whose name is a secret is removed whole, a
//! string is scrubbed as a line, an argument list hides the value after a secret flag, and an
//! object that is a name and a value (`{"name": "HF_TOKEN", "value": …}`, in any case:
//! `{"Name": …, "Value": …}`) hides the value. A key is text too — a map can be keyed by a URL
//! with a token in it or by a path under the home — so every key is scrubbed as a line and
//! collapsed. Start at [`scrub_json`].
use super::home::Home;
use super::names::{fold, is_env_name, is_flag, is_mode_label, is_name_word, is_secret_name};
use super::shapes::is_secret_shape;
use super::{REMOVED, scrub_line};
use serde_json::{Map, Value};

/// How deep a string that holds JSON is parsed again.
const NESTED_JSON: usize = 2;
/// The fields that label the value beside them in a list of settings.
const LABELS: [&str; 9] = [
    "name",
    "key",
    "variable",
    "var",
    "header",
    "param",
    "parameterkey",
    "setting",
    "option",
];
/// The fields that hold the value a label names.
const VALUES: [&str; 7] = [
    "value",
    "val",
    "data",
    "content",
    "secret",
    "parametervalue",
    "valuefrom",
];

/// Whether the field names of a document are judged or taken as they are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Names {
    /// A field whose name is a secret is removed: the default, for a document nobody vetted.
    Judged,
    /// The names are a list this module's caller wrote (the configuration allow-list), so only the
    /// values are scrubbed.
    Trusted,
}

/// A walk over a document.
struct Walk<'a> {
    home: &'a Home,
    names: Names,
}

/// `value` with every secret field removed, every string scrubbed and the home collapsed.
pub(crate) fn scrub_json(value: &Value, home: &Home) -> Value {
    Walk {
        home,
        names: Names::Judged,
    }
    .value(value, 0)
}

/// [`scrub_json`] for a document whose field names are known to be harmless: only values go.
pub(crate) fn scrub_json_values(value: &Value, home: &Home) -> Value {
    Walk {
        home,
        names: Names::Trusted,
    }
    .value(value, 0)
}

impl Walk<'_> {
    fn value(&self, value: &Value, depth: usize) -> Value {
        match value {
            Value::Object(map) => Value::Object(self.object(map, depth)),
            Value::Array(items) => Value::Array(self.array(items, depth)),
            Value::String(text) => Value::String(self.string(text, depth)),
            other => other.clone(),
        }
    }

    /// A string: JSON text inside a string is read as JSON, anything else as a line.
    fn string(&self, text: &str, depth: usize) -> String {
        let trimmed = text.trim_start();
        if depth < NESTED_JSON
            && trimmed.starts_with(['{', '['])
            && let Ok(inner @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str(trimmed)
        {
            return self.value(&inner, depth + 1).to_string();
        }
        // A header or a flag works to the end of its line, and a string can hold several lines.
        let lines: Vec<String> = text.split('\n').map(scrub_line).collect();
        self.home.collapse(&lines.join("\n"))
    }

    /// A key as it is written out: scrubbed as a line, and with the home collapsed.
    fn key(&self, key: &str) -> String {
        if is_secret_shape(key) {
            return REMOVED.to_owned();
        }
        self.home.collapse(&scrub_line(key))
    }

    fn object(&self, map: &Map<String, Value>, depth: usize) -> Map<String, Value> {
        let judged = self.names == Names::Judged;
        let hides_values = judged && is_labelled_secret(map);
        map.iter()
            .map(|(key, found)| {
                let hidden =
                    (judged && is_secret_name(key)) || (hides_values && is_value_field(key));
                let kept = if hidden {
                    hide(key, found)
                } else {
                    self.value(found, depth)
                };
                (self.key(key), kept)
            })
            .collect()
    }

    /// A list of strings, which is an argument vector as often as not: the element after a flag
    /// that names a secret is its value.
    fn array(&self, items: &[Value], depth: usize) -> Vec<Value> {
        let mut out = Vec::with_capacity(items.len());
        let mut after_secret_flag = false;
        for item in items {
            if after_secret_flag {
                after_secret_flag = false;
                out.push(hide("", item));
                continue;
            }
            after_secret_flag = item.as_str().is_some_and(|text| {
                is_secret_flag(text)
                    || (is_secret_word(text) && (items.len() == 2 || is_env_name(text)))
            });
            out.push(self.value(item, depth));
        }
        out
    }
}

/// An object like `{"name": "HF_TOKEN", "value": "…"}`: a label that names a secret.
fn is_labelled_secret(map: &Map<String, Value>) -> bool {
    map.iter().any(|(key, value)| {
        LABELS.contains(&field_name(key).as_str()) && value.as_str().is_some_and(is_secret_name)
    })
}

/// Whether `key` is a field that holds the value a label names, in any case.
fn is_value_field(key: &str) -> bool {
    VALUES.contains(&field_name(key).as_str())
}

/// A field name as the label and value lists spell it: folded, in lower case.
fn field_name(key: &str) -> String {
    fold(key).to_ascii_lowercase()
}

/// The value of a secret field: gone, except what cannot hold one — null, a flag, the closed word
/// of a guard's mode.
fn hide(key: &str, value: &Value) -> Value {
    match value {
        Value::Null | Value::Bool(_) => value.clone(),
        Value::String(word) if is_mode_label(key, word) => value.clone(),
        _ => Value::String(REMOVED.to_owned()),
    }
}

fn is_secret_flag(text: &str) -> bool {
    is_flag(text) && !text.contains('=') && is_secret_name(text)
}

/// A bare name word that is a secret's name: the first of a `[name, value]` pair.
fn is_secret_word(text: &str) -> bool {
    is_name_word(text) && is_secret_name(text)
}
