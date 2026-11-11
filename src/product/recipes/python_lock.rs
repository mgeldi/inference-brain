//! The hash-locked package sets of the Python engines the product installs.
//!
//! A managed install of vLLM or FreeToken installs exactly what a lock lists: every package of the
//! closure at one version, with the hashes of its files, from `python-locks/<engine>/<platform>/`.
//! The files are written by `scripts/generate-python-locks.py` from `python-locks/spec.toml` and
//! embedded by the generated `python_lock_data` module, so the pin of an engine has one home: this
//! module reads it back (`pinned_version`), and the installer asks for the text by the id and digest
//! a plan carries (`by_reference`), so a plan that names another lock is refused.
//!
//! Start at [`for_engine`] for the Linux locks, or [`by_reference`] for an install plan.
use super::python_lock_data::LOCKS;
use crate::product::types::PythonLockRef;
use sha2::{Digest, Sha256};

/// The platform the locks are written for, as the lock directories name it.
const PLATFORM: &str = "linux-x86_64";

/// The CPython minor versions (`3.<low>` to `3.<high>`) an engine's wheels exist for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PythonRange {
    pub(crate) low: u8,
    pub(crate) high: u8,
}

impl PythonRange {
    /// Whether CPython `3.<minor>` is inside the range.
    pub(crate) fn contains(self, minor: u8) -> bool {
        (self.low..=self.high).contains(&minor)
    }

    /// The range as a person reads it (`3.10 to 3.13`).
    pub(crate) fn words(self) -> String {
        format!("3.{} to 3.{}", self.low, self.high)
    }
}

/// One engine's pinned, hash-locked package set.
#[derive(Debug)]
pub(crate) struct PythonLock {
    /// The engine's id: the id of its runtime and of its plan (`vllm`).
    pub(crate) engine: &'static str,
    /// The package on the Python package index (`vllm`). It is also the name the validation
    /// imports, for both engines.
    pub(crate) distribution: &'static str,
    /// The exact version of the distribution.
    pub(crate) version: &'static str,
    /// The requirement the lock was resolved from (`freetoken[accel]==0.1.3`).
    pub(crate) requirement: &'static str,
    /// The platform the lock is for (`linux-x86_64`).
    pub(crate) platform: &'static str,
    /// The Python versions the engine's wheels exist for.
    pub(crate) python: PythonRange,
    /// The text of `requirements.txt`: `name==version ; marker` lines with `--hash=sha256:` lines.
    pub(crate) text: &'static str,
}

impl PythonLock {
    /// The id a plan names the lock by: engine, version and platform.
    pub(crate) fn id(&self) -> String {
        format!("{}-{}-{}", self.engine, self.version, self.platform)
    }

    /// The SHA-256 of the lock's text, as lowercase hex.
    pub(crate) fn sha256(&self) -> String {
        format!("{:x}", Sha256::digest(self.text.as_bytes()))
    }

    /// The reference a plan carries: which lock, and the digest of its text.
    pub(crate) fn reference(&self) -> PythonLockRef {
        PythonLockRef {
            id: self.id(),
            sha256: self.sha256(),
        }
    }

    /// How many package files the lock lists: the lines that pin a package.
    pub(crate) fn package_count(&self) -> usize {
        self.text
            .lines()
            .filter(|line| {
                !line.starts_with(['#', ' ', '\t']) && (line.contains("==") || line.contains(" @ "))
            })
            .count()
    }
}

/// The lock of `engine` for this release's platform, `None` for an engine that has none.
pub(crate) fn for_engine(engine: &str) -> Option<&'static PythonLock> {
    LOCKS
        .iter()
        .find(|lock| lock.engine == engine && lock.platform == PLATFORM)
}

/// The pinned version of `engine`'s distribution, `None` for an engine that has no lock.
pub(crate) fn pinned_version(engine: &str) -> Option<&'static str> {
    for_engine(engine).map(|lock| lock.version)
}

/// What a plan's lock reference names, `None` when no lock has that id or its text is another one
/// than the plan was made for.
pub(crate) fn by_reference(reference: &PythonLockRef) -> Option<&'static PythonLock> {
    LOCKS
        .iter()
        .chain(super::windows_python::LOCKS.iter())
        .find(|lock| lock.id() == reference.id && lock.sha256() == reference.sha256)
}

/// A reference to a lock the product has (vLLM's), for the tests that build a Python plan by hand.
#[cfg(test)]
pub(crate) fn test_reference() -> PythonLockRef {
    LOCKS[LOCKS.len() - 1].reference()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The name and version a pin line states (`torch==2.13.0 ; marker \`), `None` for any other line.
    fn pin_of(line: &str) -> Option<(String, String)> {
        let (name, rest) = line.split_once("==")?;
        let version = rest.split([' ', ';']).next().unwrap_or_default();
        Some((name.to_ascii_lowercase(), version.to_owned()))
    }

    /// Whether `line` is one `--hash=sha256:<64 hex digits>` line, with or without the `\` after it.
    fn is_hash(line: &str) -> bool {
        let digest = line
            .trim_end_matches(" \\")
            .trim_start_matches("--hash=sha256:");
        line.starts_with("--hash=sha256:") && digest.len() == 64
    }

    #[test]
    fn every_lock_is_a_pinned_set_with_hashes_and_the_engine_at_its_version() {
        for lock in &LOCKS {
            assert!(
                lock.text.contains("--require-hashes"),
                "{}: the header says how it is installed",
                lock.engine
            );
            let lines: Vec<&str> = lock
                .text
                .lines()
                .filter(|line| !line.starts_with('#'))
                .map(str::trim)
                .collect();
            let pinned: BTreeSet<(String, String)> =
                lines.iter().filter_map(|line| pin_of(line)).collect();
            let hashes = lines.iter().filter(|line| is_hash(line)).count();
            let strangers: Vec<&&str> = lines
                .iter()
                .filter(|line| pin_of(line).is_none() && !is_hash(line))
                .collect();
            assert!(strangers.is_empty(), "{}: {strangers:?}", lock.engine);
            assert!(
                hashes >= pinned.len(),
                "{}: a pin without a hash",
                lock.engine
            );
            assert!(
                pinned.contains(&(lock.distribution.to_owned(), lock.version.to_owned())),
                "{}: the engine itself is not pinned at {}",
                lock.engine,
                lock.version
            );
            assert!(lock.requirement.ends_with(&format!("=={}", lock.version)));
            assert!(lock.package_count() >= pinned.len());
        }
    }

    #[test]
    fn a_plan_reference_finds_its_lock_and_only_that_one() {
        let lock = for_engine("vllm").unwrap();
        let reference = lock.reference();
        assert_eq!(by_reference(&reference).unwrap().engine, "vllm");
        let other = PythonLockRef {
            sha256: "0".repeat(64),
            ..reference.clone()
        };
        assert!(
            by_reference(&other).is_none(),
            "another digest is another lock"
        );
        let unknown = PythonLockRef {
            id: "vllm-0.0.1-linux-x86_64".into(),
            ..reference
        };
        assert!(by_reference(&unknown).is_none());
        assert!(for_engine("llama-cpp").is_none());
    }

    #[test]
    fn the_python_range_reads_as_words_and_bounds_the_minor() {
        let range = PythonRange { low: 10, high: 13 };
        assert_eq!(range.words(), "3.10 to 3.13");
        assert!(range.contains(10) && range.contains(13));
        assert!(!range.contains(9) && !range.contains(14));
    }
}
