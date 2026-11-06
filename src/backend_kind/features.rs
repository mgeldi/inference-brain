//! What a build of an engine can do, as data: the rules that detect a feature from the files and
//! the output of an installed engine (`FeatureDecl`, `Detect`), and what a detection found
//! (`FeatureSet`, `FeatureState`, `BuildVerification`).
//!
//! The rules are declared per backend kind in its `EngineSpec`; reading them against an installed
//! engine is `backends::builds`, which does it on its own thread after a catalog load, never under
//! a lock and never on the load's path. A rule that
//! cannot be evaluated (the program is missing, the probe timed out, the file cannot be read)
//! leaves its feature `Unknown`: shown as "unverified", never as "missing".
//!
//! A leaf of the catalog and of the launch types, like the rest of `backend_kind`.

/// A named capability of an engine build, such as an option a flag needs. The constants are
/// declared beside the first rule that detects them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Feature(pub(crate) &'static str);

/// One feature and the rule that detects it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FeatureDecl {
    pub(crate) feature: Feature,
    pub(crate) detect: Detect,
}

/// What a path in a rule is relative to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no rule is anchored at the program's directory yet; Strata's are at the runtime directory"
    )
)]
pub(crate) enum Anchor {
    /// The directory the engine's program sits in. A program named without a directory (found on
    /// `PATH`) has none, and the rule is `Unknown`.
    Program,
    /// The backend's runtime directory. A backend without one makes the rule `Unknown`.
    RuntimeDir,
}

/// How a feature is read off an installed engine.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "`FileExists` is declared from Task 28; `FileContains` and `VersionOutput` have no consumer in M2"
    )
)]
pub(crate) enum Detect {
    /// Present when the file exists.
    FileExists { anchor: Anchor, path: &'static str },
    /// Present when the file's bytes contain `needle`, however large the file (up to 4 GiB; a
    /// longer one, or a path that is not a regular file, is `Unknown`: the file is never opened);
    /// absent when they do not, or the file is missing.
    FileContains {
        anchor: Anchor,
        path: &'static str,
        needle: &'static str,
    },
    /// Present when the engine's program contains `needle`, or one of the shared `libraries` beside
    /// it does, however large the files (up to 4 GiB each; a longer file, or a path that is not a
    /// regular file, counts as a file that cannot be read, below): a program that links its
    /// libraries dynamically holds the strings of the engine in them, and one that links them in
    /// holds them itself. The program is the file `PATH` or a symbolic link leads to; the libraries
    /// sit beside the real file, and a library that is not there is skipped.
    ///
    /// Absent only with proof that the options were read: `parser` is a text only the engine's
    /// option parser holds, and some file read must have it while none has the needle. A launcher
    /// that keeps its parser in a library the rule did not find (another platform, a wrapper, a
    /// distribution's layout) leaves the rule `Unknown`, as does a program that cannot be read
    /// (missing, a directory, a FIFO, a bare name `PATH` does not find) and a library that exists and
    /// cannot be: the rule is not evaluated then, and says nothing about the build.
    ProgramContains {
        libraries: &'static [&'static str],
        needle: &'static str,
        parser: &'static str,
    },
    /// Present when the JSON file has a value at `pointer` (RFC 6901). A string there is the
    /// build's version; with `at_least`, the feature is present only when that version is not
    /// older. The file is parsed whole: one far larger than a version file is `Unknown`.
    JsonField {
        anchor: Anchor,
        path: &'static str,
        pointer: &'static str,
        at_least: Option<&'static str>,
    },
    /// Runs the program with `args` and reads a version from what it prints; present when the
    /// version is at least `at_least`. The only rule that starts a process: it is put off while a
    /// model serves, and its arguments must be ones that do not start a device runtime
    /// (`--version`, not `--help` of an engine that enumerates devices).
    VersionOutput {
        args: &'static [&'static str],
        at_least: &'static str,
    },
    /// Present when every file hashes to the pinned value (FNV-1a 64 of its bytes). Absent only
    /// when a file was read and differs; unknown when one is not there or cannot be read, or when
    /// the anchor has no directory to look in.
    SourceHashes {
        anchor: Anchor,
        files: &'static [(&'static str, u64)],
    },
}

impl Detect {
    /// The directory a rule's files are relative to; `None` for a rule that reads no file of its
    /// own (the program's strings, a process).
    #[cfg_attr(
        not(any(unix, test)),
        expect(
            dead_code,
            reason = "its only caller, the staged-capture gate, is Unix-only"
        )
    )]
    pub(crate) fn anchor(&self) -> Option<Anchor> {
        match *self {
            Self::FileExists { anchor, .. }
            | Self::FileContains { anchor, .. }
            | Self::JsonField { anchor, .. }
            | Self::SourceHashes { anchor, .. } => Some(anchor),
            Self::ProgramContains { .. } | Self::VersionOutput { .. } => None,
        }
    }

    /// The file a rule reads, relative to its anchor; `None` for a rule that reads no one file.
    pub(crate) fn path(&self) -> Option<&'static str> {
        match *self {
            Self::FileExists { path, .. }
            | Self::FileContains { path, .. }
            | Self::JsonField { path, .. } => Some(path),
            Self::ProgramContains { .. }
            | Self::VersionOutput { .. }
            | Self::SourceHashes { .. } => None,
        }
    }
}

/// What a detection found for one feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FeatureState {
    Present,
    Absent,
    /// The rule could not be evaluated. Not a verdict.
    Unknown,
}

/// The findings of one build, in the order of the spec's rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FeatureSet(Vec<(Feature, FeatureState)>);

impl FeatureSet {
    pub(crate) fn new(findings: Vec<(Feature, FeatureState)>) -> Self {
        Self(findings)
    }

    /// Every declared feature unknown: a build nothing has been read from yet.
    pub(crate) fn unknown(decls: &[FeatureDecl]) -> Self {
        Self(
            decls
                .iter()
                .map(|decl| (decl.feature, FeatureState::Unknown))
                .collect(),
        )
    }

    /// What is known of `feature`; `Unknown` for one the spec does not declare.
    pub(crate) fn state(&self, feature: Feature) -> FeatureState {
        self.0
            .iter()
            .find(|(found, _)| *found == feature)
            .map_or(FeatureState::Unknown, |(_, state)| *state)
    }
}

/// How far a build is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuildVerification {
    /// Every rule was evaluated, and the version is one the spec qualifies (or it pins none).
    Verified,
    /// Some rule could not be evaluated, or nothing has been read yet. Shown as "unverified".
    Unverified,
    /// Read in full, but the version is not one the spec qualifies. A warning, never a refusal.
    Untested,
}
