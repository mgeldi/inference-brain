//! What the window stages on a model row before it saves: the typed fields to set and the typed
//! fields that leave the row. Start at [`StagedEdits`].
//!
//! The preview command takes this as its `edits` argument, in either of two forms. The list form,
//! `[{"field": "context_per_slot", "value": "262144"}]`, is what it always was and sets fields. The
//! object form adds the fields that leave:
//!
//! ```json
//! { "set": [ { "field": "context_per_slot", "value": "262144" } ],
//!   "unset": [ "rope.scale", "rope.original_context", "rope.scaling" ] }
//! ```
//!
//! `unset` names profile fields (as the catalog writes them) that are taken out of the row before
//! `set` is applied: the typed key is removed (a table left empty goes with it) and every raw
//! occurrence of the field's options leaves `args`, listed in the answer's `lift_required` like any
//! lifted token. A field the engine does not declare, or the memory itself, is refused as an
//! unknown field is; a field the row does not state is no change.

use serde::{Deserialize, Deserializer, Serialize};

use crate::profile_edit::KnobEdit;

/// The edits of one preview: fields to set, then fields that leave. Applied in the order `unset`,
/// `set`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StagedEdits {
    /// Fields to give a value, as the catalog writes the field and the value.
    pub set: Vec<KnobEdit>,
    /// Fields that leave the row.
    pub unset: Vec<String>,
}

impl StagedEdits {
    /// Edits that only set fields: the list form.
    pub fn setting(set: &[KnobEdit]) -> Self {
        Self {
            set: set.to_vec(),
            unset: Vec::new(),
        }
    }

    /// Whether nothing is staged.
    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.unset.is_empty()
    }
}

/// The two forms the window may send.
#[derive(Deserialize)]
#[serde(untagged)]
enum Form {
    List(Vec<KnobEdit>),
    Object {
        #[serde(default)]
        set: Vec<KnobEdit>,
        #[serde(default)]
        unset: Vec<String>,
    },
}

impl<'de> Deserialize<'de> for StagedEdits {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Form::deserialize(deserializer)? {
            Form::List(set) => Self {
                set,
                unset: Vec::new(),
            },
            Form::Object { set, unset } => Self { set, unset },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_form_sets_fields() {
        let edits: StagedEdits =
            serde_json::from_str(r#"[{"field":"context_per_slot","value":"4096"}]"#)
                .expect("the list form");
        assert_eq!(
            edits,
            StagedEdits::setting(&[KnobEdit::new("context_per_slot", "4096")])
        );
        assert!(edits.unset.is_empty());
    }

    #[test]
    fn the_object_form_sets_and_unsets() {
        let edits: StagedEdits = serde_json::from_str(
            r#"{"set":[{"field":"context_per_slot","value":"262144"}],"unset":["rope.scale","rope.scaling"]}"#,
        )
        .expect("the object form");
        assert_eq!(edits.set, [KnobEdit::new("context_per_slot", "262144")]);
        assert_eq!(edits.unset, ["rope.scale", "rope.scaling"]);
    }

    #[test]
    fn either_member_of_the_object_form_may_be_left_out() {
        let only_unset: StagedEdits =
            serde_json::from_str(r#"{"unset":["rope.scale"]}"#).expect("unset alone");
        assert!(only_unset.set.is_empty());
        let nothing: StagedEdits = serde_json::from_str("{}").expect("an empty object");
        assert!(nothing.is_empty());
        let empty_list: StagedEdits = serde_json::from_str("[]").expect("an empty list");
        assert!(empty_list.is_empty());
    }

    #[test]
    fn a_word_that_is_neither_form_is_refused() {
        assert!(serde_json::from_str::<StagedEdits>(r#""rope.scale""#).is_err());
        assert!(serde_json::from_str::<StagedEdits>(r#"{"unset":"rope.scale"}"#).is_err());
        assert!(serde_json::from_str::<StagedEdits>("3").is_err());
    }

    #[test]
    fn it_serialises_as_the_object_form() {
        let edits = StagedEdits {
            set: vec![KnobEdit::new("context_per_slot", "262144")],
            unset: vec!["rope.scale".to_owned()],
        };
        let text = serde_json::to_string(&edits).expect("serialises");
        assert_eq!(
            serde_json::from_str::<StagedEdits>(&text).expect("reads back"),
            edits
        );
    }
}
