//! How far a registered build is known, from what the daemon's own build reading says
//! (`BuildVerification`) and the versions this release has tried.
//!
//! The daemon's reading says whether every rule of an engine's spec could be evaluated against the
//! files, and, for an engine whose spec qualifies versions, whether the version it found is one of
//! them. It does not know the versions the install recipes pin, and for an engine whose spec pins
//! none it calls a build it could read "verified". The screen's `tested` means more: the version is
//! one this release has tried. So the verdict here is the reading **and** the tried versions:
//!
//! - the reading said `Untested`, or it could not read a build that has rules: nothing more is
//!   claimed (`Untested`, `Unverified`);
//! - the version is a tried one, and it is a fact (the product installed it, or the files said it):
//!   `Tested`. A version somebody typed when adopting a build is a word, not a fact: `Unverified`;
//! - the version is not a tried one: `Untested`, and so is a readable build of an engine of which no
//!   version was ever tried. An engine with no rules and no tried version is `Unverified`: nothing
//!   was read and nothing is known to compare it to;
//! - except that the build the product installed **as the version this release pins** is never
//!   `Untested`: on Windows no model launch of an engine but llama.cpp is qualified, so its tried
//!   versions are none, and the pin it installed is `Unverified` (its installation was checked; a
//!   model that answered on this PC is the window's next fact, `EngineBuildFact::answered_here`).

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineBuild;
use crate::backend_kind::features::BuildVerification;

use super::Verification;

/// What the verdict is made of.
pub(super) struct Reading<'a> {
    /// What the daemon's reading of the build's files found.
    pub(super) build: &'a EngineBuild,
    /// The engine's spec declares rules to read (an engine without any is never read).
    pub(super) rules: bool,
    /// The registration's version is a fact, not somebody's word: the product installed the build
    /// (the plan's version), or the build is the catalog's own and its files stated the version
    /// (`product::engine_version`).
    pub(super) managed: bool,
    /// The version the registration states.
    pub(super) version: &'a str,
    /// The versions this release has tried for the engine.
    pub(super) tried: &'a [&'static str],
    /// The product installed the build as the version this release pins for the engine.
    pub(super) pinned_install: bool,
}

/// The versions this release has tried for `kind`: the pin of its recipe and the versions its spec
/// qualifies.
pub(super) fn tried(kind: BackendKind, pinned: Option<&'static str>) -> Vec<&'static str> {
    let mut tried: Vec<&'static str> = pinned.into_iter().collect();
    tried.extend(kind.spec().qualified_versions.iter().copied());
    tried
}

/// The verdict for one build.
pub(super) fn of(reading: &Reading<'_>) -> Verification {
    let read = reading.build.verification;
    if read == BuildVerification::Untested {
        return Verification::Untested;
    }
    if reading.rules && read == BuildVerification::Unverified {
        return Verification::Unverified;
    }
    let probed = reading.build.version.as_deref();
    let version = probed.unwrap_or(reading.version);
    if reading.tried.contains(&version) {
        return if reading.managed || probed.is_some() {
            Verification::Tested
        } else {
            Verification::Unverified
        };
    }
    if reading.pinned_install {
        return Verification::Unverified;
    }
    if !reading.tried.is_empty() || read == BuildVerification::Verified {
        Verification::Untested
    } else {
        Verification::Unverified
    }
}
