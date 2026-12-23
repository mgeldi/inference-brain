//! Which installed folder of a Strata shape engine a start runs.
//!
//! A shape engine (Qwen4, Inkling, Muse) lies beside the main engine in the runtime folder, in a
//! folder that ends in its version (`q4-lite-0.1.93`). This build installs the version it pins, but
//! a runtime an earlier build of this app set up holds the one that build pinned: a start then runs
//! that one, instead of naming a folder nothing ever made. A Strata newer than this build gets its
//! shape engines from Strata's own updater, which keeps them below `components/shapes`.

use std::path::{Path, PathBuf};

/// The folder of the shape engine `pinned` (`<name>-<version>`) in the runtime folder `root`: the
/// pinned one, unless only another version holds the program (the newest of several), else the one
/// Strata's updater installed for `shape`.
pub(crate) fn installed(
    root: &Path,
    (pinned, shape): (&str, &str),
    program: fn(&Path) -> PathBuf,
) -> PathBuf {
    let own = root.join(pinned);
    if program(&own).is_file() {
        return own;
    }
    other_version(root, pinned, program)
        .or_else(|| updated(root, shape, program))
        .unwrap_or(own)
}

/// The newest package of `shape` Strata's updater installed
/// (`components/shapes/<shape>/engine/<version>-<platform>-<build>`).
fn updated(root: &Path, shape: &str, program: fn(&Path) -> PathBuf) -> Option<PathBuf> {
    let packages = super::strata_setup::components(root)
        .join("shapes")
        .join(shape)
        .join("engine");
    std::fs::read_dir(packages)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let folder = entry.file_name();
            let order = numbers(folder.to_str()?.split('-').next()?)?;
            let path = entry.path();
            program(&path).is_file().then_some((order, path))
        })
        .max()
        .map(|(_, path)| path)
}

fn other_version(root: &Path, pinned: &str, program: fn(&Path) -> PathBuf) -> Option<PathBuf> {
    let (name, _) = pinned.rsplit_once('-')?;
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let folder = entry.file_name();
            let version = folder.to_str()?.strip_prefix(name)?.strip_prefix('-')?;
            let order = numbers(version)?;
            let path = entry.path();
            program(&path).is_file().then_some((order, path))
        })
        .max()
        .map(|(_, path)| path)
}

/// `0.1.84` as numbers, so that `0.1.100` is newer than `0.1.93`.
fn numbers(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    fn engine(folder: &Path) -> PathBuf {
        folder.join("engine")
    }

    #[test]
    fn the_pinned_version_wins_and_an_older_install_still_starts() {
        let t = TempDir::new("strata-component");
        let root = t.join("runtime");
        assert_eq!(
            installed(&root, ("q4-lite-0.1.93", "q4_lite"), engine),
            root.join("q4-lite-0.1.93")
        );
        let updated = "components/shapes/q4_lite/engine/0.1.100-windows-x86_64-cuda-cuda13";
        t.write(format!("runtime/{updated}/engine"), b"x");
        t.write(
            "runtime/components/shapes/q4_lite/engine/0.1.99-windows-x86_64-cuda-cuda13/engine",
            b"x",
        );
        assert_eq!(
            installed(&root, ("q4-lite-0.1.93", "q4_lite"), engine),
            root.join(updated)
        );
        t.write("runtime/q4-lite-0.1.84/engine", b"x");
        t.write("runtime/q4-lite-0.1.100/engine", b"x");
        t.write("runtime/inkling-0.1.200/engine", b"x");
        std::fs::create_dir_all(root.join("q4-lite-0.1.300")).unwrap();
        assert_eq!(
            installed(&root, ("q4-lite-0.1.93", "q4_lite"), engine),
            root.join("q4-lite-0.1.100")
        );
        t.write("runtime/q4-lite-0.1.93/engine", b"x");
        assert_eq!(
            installed(&root, ("q4-lite-0.1.93", "q4_lite"), engine),
            root.join("q4-lite-0.1.93")
        );
    }
}
