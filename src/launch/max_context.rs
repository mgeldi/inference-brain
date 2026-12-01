//! The most context a row's model can serve: the length the file states, widened by the rope
//! scaling the launch applies.
//!
//! A window that offers a ladder of context sizes has to know where to stop. The row's `context`
//! is what it runs today; the model's **own** maximum is a fact of the GGUF metadata
//! (`<arch>.context_length`, the length it was trained at), and a launch that stretches it
//! (`--rope-scaling yarn` with a `--rope-scale`) can serve more than that. This module reads the
//! pair off a resolved plan and the metadata a caller read, and answers in tokens: `None` when
//! the file says nothing, which is an unknown and never a small number — a ladder with no top is
//! the ladder a client had before this figure was on the wire.
//!
//! The rope scaling is the launch's, read the way the launch reads it (the engine's knob rows):
//! a scaling of `none`, a scale of 1, and a scale that is not a number all leave the trained
//! length alone. What the scale multiplies is the context the model was trained at **before**
//! the scaling, as the engine reads it: for `yarn`, the launch's `--yarn-orig-ctx`, else the
//! file's own `<arch>.rope.scaling.original_context_length`, else what the engine falls back to
//! ([`unstated_original`]: llama.cpp the trained length, Strata the 262,144 it compiles in); for
//! `linear`, the trained length (llama.cpp ignores `--yarn-orig-ctx` then). A file whose trained
//! length already is the extended one (gpt-oss: 131072, from an original of 4096) is therefore not
//! widened by the scale that made it.
//! `launch::file_rules` is the sibling that judges the other facts of the same file; the read is
//! the caller's, as it is there — this module opens nothing.

use super::plan::LaunchPlan;
use crate::backend_kind::knobs::Knob;
use crate::model_file::gguf::GgufFacts;
use crate::units::f64_to_u64_saturating;

/// The maximum context of a row, and the way it was reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ModelCeiling {
    /// The tokens the launch can serve.
    pub(crate) tokens: u64,
    /// The rope scaling the launch states stretches the length the file states.
    pub(crate) widened_by_rope_scaling: bool,
}

/// The three rope fields of a launch as it states them, each in the engine's own spelling: what
/// the ceiling is worked out from. A plan states them in its command ([`of_plan`]); a caller with
/// no plan reads them off a row's arguments and profile ([`of_words`]).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RopeWords<'a> {
    /// `--rope-scaling`: `none`, `linear` or `yarn`.
    pub(crate) scaling: Option<&'a str>,
    /// `--rope-scale`.
    pub(crate) scale: Option<&'a str>,
    /// `--yarn-orig-ctx`.
    pub(crate) original_context: Option<&'a str>,
    /// The engine's own start of a `yarn` scaling when nothing states one
    /// (`BackendCapabilities::rope_original_fixed`).
    pub(crate) fixed_original: Option<u64>,
}

/// The greatest context `plan`'s launch can serve over `facts`, the metadata of the file that
/// launch names: the trained length, multiplied by the rope scale when the launch states a
/// scaling that is not `none`. `None` for a file that states no length, for an artifact that is
/// not a GGUF, and for a launch the caller read no file for.
pub(crate) fn of_plan(plan: &LaunchPlan, facts: &GgufFacts) -> Option<ModelCeiling> {
    // Basalt accepts the raw YaRN pair for the two Qwen3.8 architectures. A saved
    // profile with it can still select its extended context after reading the native pack.
    if plan.built().backend == crate::backend_kind::BackendKind::Basalt
        && matches!(facts.architecture.as_deref(), Some("qwen35" | "qwen4exp"))
    {
        let args = &plan.command().args;
        let scaling = crate::args::last_stated_value(args, "--rope-scaling");
        return of_words(
            RopeWords {
                scaling: scaling.filter(|value| *value == "yarn"),
                scale: crate::args::last_stated_value(args, "--rope-scale"),
                ..RopeWords::default()
            },
            facts,
        );
    }
    let stated = |field: &str| plan.command_states(Knob::Rope, field);
    of_words(
        RopeWords {
            scaling: stated("scaling"),
            scale: stated("scale"),
            original_context: stated("original_context"),
            fixed_original: plan.spec().caps.rope_original_fixed,
        },
        facts,
    )
}

/// [`of_plan`] for a launch that is known by its rope `words` alone.
pub(crate) fn of_words(words: RopeWords<'_>, facts: &GgufFacts) -> Option<ModelCeiling> {
    let trained = facts.context_length?;
    match rope_ceiling(words, facts, trained) {
        Some(widened) if widened > trained => Some(ModelCeiling {
            tokens: widened,
            widened_by_rope_scaling: true,
        }),
        _ => Some(ModelCeiling {
            tokens: trained,
            widened_by_rope_scaling: false,
        }),
    }
}

/// The context a `yarn` scaling starts from when the launch states no `--yarn-orig-ctx`: the
/// file's own original context, else the engine's compiled-in one (`fixed`, Strata's 262,144), else
/// the length the file states (llama.cpp's `--yarn-orig-ctx 0`, the model's training context).
pub(crate) fn unstated_original(facts: &GgufFacts, fixed: Option<u64>, trained: u64) -> u64 {
    facts
        .rope_original_context
        .filter(|original| *original > 0)
        .or(fixed)
        .unwrap_or(trained)
}

/// What the launch's rope scaling makes of a trained length of `trained` tokens: the context the
/// scaling starts from times the scale it states, and `None` for a launch that states no scaling
/// above 1. The start is the launch's `--yarn-orig-ctx` or the file's original context under
/// `yarn`, and the trained length under any other method.
fn rope_ceiling(words: RopeWords<'_>, facts: &GgufFacts, trained: u64) -> Option<u64> {
    let scaling = words.scaling?;
    // A scaling of `none` widens nothing, and neither does a launch that states no scale, a
    // scale that is not a number, or a scale of one.
    let scale: f64 = (scaling != "none")
        .then_some(words.scale)
        .flatten()?
        .parse()
        .ok()?;
    if !scale.is_finite() || scale <= 1.0 {
        return None;
    }
    let base = if scaling == "yarn" {
        words
            .original_context
            .and_then(|base| base.parse::<u64>().ok())
            .filter(|base| *base > 0)
            .unwrap_or_else(|| unstated_original(facts, words.fixed_original, trained))
    } else {
        trained
    };
    // The scale multiplies a count of tokens: a decimal by its nature, and the product is what
    // a ladder needs — floored, capped at the largest figure the wire carries, and only ever a
    // widening of the base it started from.
    let widened = f64_to_u64_saturating(base as f64 * scale);
    (widened > base).then_some(widened)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::builds::EngineBuilds;
    use crate::config::{Config, parse_config};
    use crate::launch::LaunchRequest;
    use crate::launch::plan::{LaunchPlan, LaunchRole};

    const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

    fn plan_of(key: &str, args: &[&str]) -> LaunchPlan {
        let mut config: Config = parse_config(CATALOG).expect("parse the fixture catalog");
        let model = config
            .models
            .iter_mut()
            .find(|model| model.key == key)
            .expect("the fixture has the model");
        model.args = args.iter().map(ToString::to_string).collect();
        let request = LaunchRequest {
            model: key.to_owned(),
            preset: "balanced".to_owned(),
            port: None,
            extra_args: Vec::new(),
        };
        LaunchPlan::resolve(
            &config,
            &EngineBuilds::static_only(),
            &request,
            LaunchRole::Preview,
        )
        .expect("the fixture launch resolves")
    }

    fn llama(args: &[&str]) -> LaunchPlan {
        plan_of("llama-test", args)
    }

    /// A file trained at `trained` tokens.
    fn trained(trained: u64) -> GgufFacts {
        GgufFacts {
            context_length: Some(trained),
            ..GgufFacts::default()
        }
    }

    #[test]
    fn the_file_states_the_maximum_of_a_launch_that_scales_nothing() {
        let max = of_plan(&llama(&["-ngl", "99"]), &trained(131_072)).expect("the file speaks");
        assert_eq!(
            (max.tokens, max.widened_by_rope_scaling),
            (131_072, false),
            "the trained length, and the row's 153600-token context is no maximum of its own"
        );
    }

    #[test]
    fn a_file_that_states_no_length_leaves_the_maximum_unknown() {
        assert_eq!(of_plan(&llama(&[]), &GgufFacts::default()), None);
    }

    #[test]
    fn a_rope_scaling_widens_the_length_the_file_states() {
        let yarn =
            |args: &[&str]| of_plan(&llama(args), &trained(32_768)).expect("the file speaks");
        let scaled = yarn(&["--rope-scaling", "yarn", "--rope-scale", "4"]);
        assert_eq!(
            (scaled.tokens, scaled.widened_by_rope_scaling),
            (131_072, true),
            "4 times the trained length"
        );
        // The original context the launch states is what the scale multiplies, and a product
        // that lands back on the length the file states is no widening of it.
        let with_orig = yarn(&[
            "--rope-scaling",
            "yarn",
            "--rope-scale",
            "2",
            "--yarn-orig-ctx",
            "16384",
        ]);
        assert_eq!(
            (with_orig.tokens, with_orig.widened_by_rope_scaling),
            (32_768, false),
            "2 x 16384 is the trained length the file states"
        );
        let past = yarn(&[
            "--rope-scaling",
            "yarn",
            "--rope-scale",
            "2",
            "--yarn-orig-ctx",
            "65536",
        ]);
        assert_eq!(
            (past.tokens, past.widened_by_rope_scaling),
            (131_072, true),
            "a scaling over an original context larger than the trained length widens it"
        );
    }

    #[test]
    fn a_scaling_that_widens_nothing_leaves_the_file_in_charge() {
        for args in [
            &["--rope-scaling", "none"][..],
            &["--rope-scaling", "none", "--rope-scale", "4"][..],
            &["--rope-scale", "1"][..],
            &["--rope-scaling", "yarn"][..],
        ] {
            let max = of_plan(&llama(args), &trained(65_536)).expect("the file speaks");
            assert_eq!(
                (max.tokens, max.widened_by_rope_scaling),
                (65_536, false),
                "{args:?}: a scale of 1, no scale, and no scaling are the trained length"
            );
        }
    }

    #[test]
    fn a_scale_that_is_not_a_number_says_nothing_about_widening() {
        let max = of_plan(
            &llama(&["--rope-scaling", "yarn", "--rope-scale", "auto"]),
            &trained(8_192),
        )
        .expect("the file speaks");
        assert_eq!(
            (max.tokens, max.widened_by_rope_scaling),
            (8_192, false),
            "the estimate never guesses a scale"
        );
    }

    #[test]
    fn a_file_that_states_its_original_context_starts_a_yarn_scaling_there() {
        // gpt-oss: trained (extended) to 131072 from an original of 4096. A scale of 32 over the
        // original is the trained length, not a widening of it.
        let oss = GgufFacts {
            context_length: Some(131_072),
            rope_original_context: Some(4_096),
            ..GgufFacts::default()
        };
        let same = of_plan(
            &llama(&["--rope-scaling", "yarn", "--rope-scale", "32"]),
            &oss,
        )
        .expect("the file speaks");
        assert_eq!(
            (same.tokens, same.widened_by_rope_scaling),
            (131_072, false),
            "32 x 4096 is the length the file already has"
        );
        // A scale past that does widen it, from the original and not from the extended length.
        let past = of_plan(
            &llama(&["--rope-scaling", "yarn", "--rope-scale", "64"]),
            &oss,
        )
        .expect("the file speaks");
        assert_eq!(
            (past.tokens, past.widened_by_rope_scaling),
            (262_144, true),
            "64 x 4096, and not 64 x 131072"
        );
        // The launch's own original context wins over the file's.
        let own = of_plan(
            &llama(&[
                "--rope-scaling",
                "yarn",
                "--rope-scale",
                "2",
                "--yarn-orig-ctx",
                "131072",
            ]),
            &oss,
        )
        .expect("the file speaks");
        assert_eq!((own.tokens, own.widened_by_rope_scaling), (262_144, true));
    }

    #[test]
    fn a_linear_scaling_starts_from_the_trained_length_and_ignores_the_yarn_original() {
        let file = GgufFacts {
            context_length: Some(32_768),
            rope_original_context: Some(4_096),
            ..GgufFacts::default()
        };
        let linear = of_plan(
            &llama(&[
                "--rope-scaling",
                "linear",
                "--rope-scale",
                "2",
                "--yarn-orig-ctx",
                "16384",
            ]),
            &file,
        )
        .expect("the file speaks");
        assert_eq!(
            (linear.tokens, linear.widened_by_rope_scaling),
            (65_536, true),
            "llama.cpp reads --yarn-orig-ctx for yarn only: 2 x 32768"
        );
    }
}
