//! The refusal of a typed edit as data (PL1): one stable code per `LiftError`, the names its
//! sentence fills, and the sentence itself unchanged. The window words the code in its own language,
//! so a German page shows no English sentence the library owns; the text stays for a code this
//! build has no words for.

use super::lift::{LiftError, Refusal};
use crate::backend_kind::knobs::Knob;

/// A refusal as the window reads it: `code`, the field, the option, and the sentence.
fn of(error: &LiftError) -> (String, Option<String>, Option<String>, String) {
    let Refusal {
        code,
        field,
        option,
        text,
    } = error.refusal();
    (code.to_owned(), field, option, text)
}

#[test]
fn every_refusal_carries_its_code_its_names_and_its_own_sentence() {
    let cases: Vec<(LiftError, &str, Option<&str>, Option<&str>)> = vec![
        (
            LiftError::UnknownField {
                knob: Knob::Kv,
                field: "nothing",
            },
            "unknown_field",
            Some("nothing"),
            None,
        ),
        (
            LiftError::ValueRefused {
                field: "kv.k",
                value: "turbo9".to_owned(),
            },
            "value_refused",
            Some("kv.k"),
            None,
        ),
        (
            LiftError::NoTypedForm { field: "kv.k" },
            "no_typed_form",
            Some("kv.k"),
            None,
        ),
        (
            LiftError::OrderNotRepresentable {
                field: "tensor_overrides",
            },
            "order_not_representable",
            Some("tensor_overrides"),
            None,
        ),
        (
            LiftError::CarrierInTail {
                field: "tensor_overrides",
                option: "-ot",
            },
            "carrier_in_tail",
            Some("tensor_overrides"),
            Some("-ot"),
        ),
        (
            LiftError::SlotCountUnstated,
            "slot_count_unstated",
            None,
            None,
        ),
        (
            LiftError::SlotCountUnreadable,
            "slot_count_unreadable",
            None,
            None,
        ),
        (
            LiftError::RawOutranksKey {
                field: "context_per_slot",
                option: "-c",
            },
            "raw_outranks_key",
            Some("context_per_slot"),
            Some("-c"),
        ),
        (
            LiftError::AmbiguousAbbreviation {
                field: "kv.k",
                option: "--k".to_owned(),
            },
            "ambiguous_abbreviation",
            Some("kv.k"),
            Some("--k"),
        ),
    ];
    for (error, code, field, option) in cases {
        let (got_code, got_field, got_option, text) = of(&error);
        assert_eq!(got_code, code, "{error}");
        assert_eq!(got_field.as_deref(), field, "{error}");
        assert_eq!(got_option.as_deref(), option, "{error}");
        assert_eq!(
            text,
            error.to_string(),
            "{error}: the text stays the library's sentence"
        );
    }
}

#[test]
fn the_offload_rule_refusal_is_the_one_the_german_page_words() {
    let Refusal {
        code, field, text, ..
    } = LiftError::OrderNotRepresentable {
        field: "tensor_overrides",
    }
    .refusal();

    assert_eq!(code, "order_not_representable");
    assert_eq!(field.as_deref(), Some("tensor_overrides"));
    // The sentence the window shows in English, word for word the library's own.
    assert_eq!(
        text,
        "`tensor_overrides` cannot be written in the order its options have in `args` (the first rule that matches a tensor decides): edit `args`"
    );
}

#[test]
fn two_refusals_of_one_code_differ_only_in_their_names() {
    let one = LiftError::CarrierInTail {
        field: "tensor_overrides",
        option: "-ot",
    }
    .refusal();
    let other = LiftError::CarrierInTail {
        field: "kv.k",
        option: "-ctk",
    }
    .refusal();

    assert_eq!(one.code, other.code);
    assert_eq!(one.option.as_deref(), Some("-ot"));
    assert_eq!(other.option.as_deref(), Some("-ctk"));
    assert_ne!(one.text, other.text);
}
