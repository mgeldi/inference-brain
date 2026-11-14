//! Strata's draft layers (MTP) at launch: a row that names `--mtp <folder>` runs with them only
//! when the folder holds the four files the engine reads (`MTP_FILES`: the dense part, its
//! description, the experts and the draft vocabulary), each a regular file that is not empty.
//!
//! A folder that is missing or incomplete (a setup whose MTP steps failed or were never run, a
//! download cut short, a file removed by hand) never fails the start: the line loses `--mtp` and
//! `--spec-min-p` (the adapter drops the latter without `--mtp`, as upstream does) and the model
//! runs as before, drafting from the prompt alone (`--spec` stays). The effective line is what the
//! window reads, so the model page says MTP only when the start carries it. Start at
//! [`usable_policy`].

use crate::backends::strata::MTP_FILES;
use crate::launch::argv::filter_options;
use std::path::Path;

/// The options that go with the draft layers and leave the line with them.
const MTP_OPTIONS: &[&str] = &["--mtp", "--spec-min-p"];

/// `policy` as the launch passes it on: unchanged when it names no `--mtp`, a complete folder or a
/// relative one (the engine resolves that against its own working directory, which is not this
/// process's), else without the MTP options.
pub(crate) fn usable_policy(policy: Vec<String>, mtp: Option<&str>) -> Vec<String> {
    match mtp.map(Path::new) {
        Some(folder) if folder.is_absolute() && !complete(folder) => {
            filter_options(&policy, MTP_OPTIONS)
        }
        _ => policy,
    }
}

/// Whether `folder` holds every file of [`MTP_FILES`], each a regular file with bytes in it.
pub(crate) fn complete(folder: &Path) -> bool {
    MTP_FILES.iter().all(|name| {
        std::fs::metadata(folder.join(name)).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    fn line(folder: &Path) -> Vec<String> {
        [
            "--pack",
            "pack",
            "--spec",
            "4",
            "--spec-min-p",
            "0.5",
            "--mtp",
            &folder.display().to_string(),
            "--kv",
            "int8",
        ]
        .iter()
        .map(ToString::to_string)
        .collect()
    }

    #[test]
    fn a_complete_folder_keeps_the_draft_layers_on_the_line() {
        let temp = TempDir::new("strata-mtp-complete");
        for name in MTP_FILES {
            temp.write(format!("rt/{name}"), b"bytes");
        }
        let folder = temp.join("rt");
        let folder_text = folder.display().to_string();
        assert!(complete(&folder));
        assert_eq!(
            usable_policy(line(&folder), Some(&folder_text)),
            line(&folder)
        );
    }

    #[test]
    fn a_missing_or_incomplete_folder_drops_mtp_and_keeps_the_rest() {
        let temp = TempDir::new("strata-mtp-incomplete");
        let folder = temp.join("rt");
        let folder_text = folder.display().to_string();
        let without = ["--pack", "pack", "--spec", "4", "--kv", "int8"].map(String::from);
        assert_eq!(
            usable_policy(line(&folder), Some(&folder_text)),
            without,
            "no folder at all"
        );
        for name in MTP_FILES.iter().skip(1) {
            temp.write(format!("rt/{name}"), b"bytes");
        }
        temp.write(format!("rt/{}", MTP_FILES.first().unwrap()), b"");
        assert!(!complete(&folder), "an empty file is no file");
        assert_eq!(usable_policy(line(&folder), Some(&folder_text)), without);
    }

    #[test]
    fn a_line_without_mtp_or_with_a_relative_folder_is_left_as_it_is() {
        let args = ["--pack", "pack", "--spec", "4"].map(String::from).to_vec();
        assert_eq!(usable_policy(args.clone(), None), args);
        let relative = line(Path::new("relative/mtp"));
        assert_eq!(
            usable_policy(relative.clone(), Some("relative/mtp")),
            relative
        );
    }
}
