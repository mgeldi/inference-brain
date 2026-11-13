//! The policy file an earlier build wrote somewhere else, moved once to where the file lives now.
//!
//! Before the policy file sat beside `app.toml`, its default was `$XDG_CONFIG_HOME/inference-brain`
//! or `$HOME/.config/inference-brain`; a Windows session has no `HOME`, so the file landed below
//! the daemon's working directory (`.config\inference-brain\hibernation.json`) and an update that
//! moved the default lost "Sleep when idle" (WIN-253). Start at [`adopt_legacy`]: it reads the old
//! file only when the new one does not exist, publishes it at the new place atomically (rule 7,
//! through `HibernationPolicy::save`) and then removes the old one. A file at the new place always
//! wins; nothing is merged.

use super::{HibernationPolicy, PolicyError, regular_or_missing};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Where an earlier build put the policy file by default: the configuration directory the
/// environment names (`XDG_CONFIG_HOME`, else `HOME/.config`), else `.config` below `cwd`, which
/// is where a session without `HOME` resolved the old relative default.
pub(crate) fn legacy_policy_path_in(
    xdg_config_home: Option<OsString>,
    home: Option<OsString>,
    cwd: &Path,
) -> PathBuf {
    let config_dir = xdg_config_home
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(home.unwrap_or_default()).join(".config"));
    let path = config_dir.join("inference-brain").join("hibernation.json");
    if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    }
}

/// The old default of this process's environment, or `None` when the working directory cannot be
/// read (an old relative default then has nothing to be relative to).
pub(crate) fn legacy_policy_path() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    Some(legacy_policy_path_in(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
        &cwd,
    ))
}

/// Moves the policy at `legacy` to `target` when `target` does not exist yet: the old file is read
/// and checked, written to `target` atomically and removed. `Some(legacy)` names a file that was
/// moved, `None` says there was nothing to move (no old file, the same place, or a file at
/// `target` already). An old file that cannot be read or checked is left where it is.
pub(crate) fn adopt_legacy(target: &Path, legacy: &Path) -> Result<Option<PathBuf>, PolicyError> {
    if legacy == target || regular_or_missing(target)? || !regular_or_missing(legacy)? {
        return Ok(None);
    }
    let policy = HibernationPolicy::load(legacy)?;
    policy.save(target)?;
    // best effort: the new file is published; an old one left behind is never read again, because the new one wins
    let _ = std::fs::remove_file(legacy);
    Ok(Some(legacy.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    fn enabled_after(minutes: u64) -> HibernationPolicy {
        HibernationPolicy {
            enabled: true,
            idle_minutes: minutes,
            ..HibernationPolicy::default()
        }
    }

    #[test]
    fn a_session_without_home_had_its_old_default_below_the_working_directory() {
        let temp = TempDir::new("hibernation-legacy-path");
        let cwd = temp.join("inference-brain");
        let home = temp.join("home");
        let xdg = temp.join("xdg");
        let file = Path::new("inference-brain").join("hibernation.json");
        assert_eq!(
            legacy_policy_path_in(None, None, &cwd),
            cwd.join(".config").join(&file)
        );
        assert_eq!(
            legacy_policy_path_in(None, Some(home.clone().into()), &cwd),
            home.join(".config").join(&file)
        );
        assert_eq!(
            legacy_policy_path_in(Some(xdg.clone().into()), Some(home.into()), &cwd),
            xdg.join(&file)
        );
    }

    #[test]
    fn the_old_file_moves_to_the_new_place_once() {
        let temp = TempDir::new("hibernation-legacy");
        let target = temp.join("hibernation.json");
        let legacy = temp.join(".config/inference-brain/hibernation.json");
        enabled_after(5).save(&legacy).unwrap();
        assert_eq!(
            adopt_legacy(&target, &legacy).unwrap(),
            Some(legacy.clone())
        );
        assert_eq!(HibernationPolicy::load(&target).unwrap(), enabled_after(5));
        assert!(
            !legacy.exists(),
            "the old file is gone once the new one is published"
        );
        assert_eq!(adopt_legacy(&target, &legacy).unwrap(), None);
    }

    #[test]
    fn a_file_at_the_new_place_wins_over_the_old_one() {
        let temp = TempDir::new("hibernation-legacy-kept");
        let target = temp.join("hibernation.json");
        let legacy = temp.join(".config/inference-brain/hibernation.json");
        enabled_after(30).save(&target).unwrap();
        enabled_after(5).save(&legacy).unwrap();
        assert_eq!(adopt_legacy(&target, &legacy).unwrap(), None);
        assert_eq!(HibernationPolicy::load(&target).unwrap(), enabled_after(30));
        assert!(
            legacy.exists(),
            "an old file is not touched when the new one exists"
        );
    }

    #[test]
    fn a_broken_old_file_is_reported_and_left_alone() {
        let temp = TempDir::new("hibernation-legacy-broken");
        let target = temp.join("hibernation.json");
        let legacy = temp.join("old.json");
        std::fs::write(&legacy, b"{not json").unwrap();
        assert!(adopt_legacy(&target, &legacy).is_err());
        assert!(legacy.exists());
        assert!(!target.exists());
        assert_eq!(
            adopt_legacy(&temp.join("none.json"), &temp.join("missing.json")).unwrap(),
            None
        );
    }
}
