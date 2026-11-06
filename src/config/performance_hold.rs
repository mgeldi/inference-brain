//! `[settings].performance_hold`: what a failed power-profile hold means for the start that asked
//! for it.
//!
//! The daemon holds the PC's performance power profile around a model's start and run
//! (`host_performance`). A PC without a system bus, or without a power-profiles service, cannot
//! give that hold, and it is no reason to refuse to load a model: `best_effort` (the default)
//! starts the model without the hold and says so once, in plain words, with the cause in the
//! daemon log. `required` is the old behaviour, for a person who wants a start refused whenever
//! the hold cannot be taken.

/// What a hold that cannot be taken means for the start that asked for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HoldPolicy {
    /// The start goes ahead without the hold, and the person is told once.
    #[default]
    BestEffort,
    /// The start is refused: the hold is a condition of it.
    Required,
}
