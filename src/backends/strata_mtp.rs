//! Strata's draft layers (MTP) at launch: a row that names `--mtp <folder>` runs with them only
//! when the folder holds the four files the engine reads (`MTP_FILES`: the dense part, its
//! description, the experts and the draft vocabulary), each a regular file that is not empty.
//!
//! A folder that is missing or incomplete (a setup whose MTP steps failed or were never run, a
//! download cut short, a file removed by hand) never fails the start: the line loses `--mtp` and
//! `--spec-min-p` (the adapter drops the latter without `--mtp`, as upstream does) and the model
//! runs as before, drafting from the prompt alone (`--spec` stays). The effective line is what the
//! window reads, so the model page says MTP only when the start carries it. Building the line is
//! pure and says nothing of the drop: [`dropped`] tells it afterwards from the row and the built
//! command, and the places that have a reason to say it ask — the supervisor when it installs a
//! launch (a `draft_layers_unavailable` warning, once per run for each folder and problem) and
//! `ib doctor` (a note). Start at [`usable_policy`].

use crate::backend_kind::BackendKind;
use crate::backends::strata::MTP_FILES;
use crate::config::Config;
use crate::launch::LaunchCommand;
use crate::launch::argv::{filter_options, has_option, last_stated_value};
use std::fmt;
use std::path::{Path, PathBuf};

/// The options that go with the draft layers and leave the line with them.
const MTP_OPTIONS: &[&str] = &["--mtp", "--spec-min-p"];

/// `policy` as the launch passes it on: unchanged when it names no `--mtp`, a complete folder or a
/// relative one (the engine resolves that against its own working directory, which is not this
/// process's), else without the MTP options.
pub(crate) fn usable_policy(policy: Vec<String>, mtp: Option<&str>) -> Vec<String> {
    if unusable(mtp).is_some() {
        filter_options(&policy, MTP_OPTIONS)
    } else {
        policy
    }
}

/// The folder `mtp` names and what is wrong with it, for an absolute folder that is not complete.
fn unusable(mtp: Option<&str>) -> Option<(&Path, Problem)> {
    let folder = Path::new(mtp?);
    if folder.is_absolute() {
        problem(folder).map(|problem| (folder, problem))
    } else {
        None
    }
}

/// What keeps a folder from being a complete MTP folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Problem {
    /// The folder is not there.
    NoFolder,
    /// This file of [`MTP_FILES`] is not there, or is no regular file.
    Missing(&'static str),
    /// This file of [`MTP_FILES`] has no bytes.
    Empty(&'static str),
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFolder => formatter.write_str("is missing"),
            Self::Missing(file) => write!(formatter, "has no {file}"),
            Self::Empty(file) => write!(formatter, "has an empty {file}"),
        }
    }
}

/// The first thing wrong with `folder` as an MTP folder: it must hold every file of
/// [`MTP_FILES`], each a regular file with bytes in it. `None` for a complete one.
fn problem(folder: &Path) -> Option<Problem> {
    if !folder.is_dir() {
        return Some(Problem::NoFolder);
    }
    MTP_FILES
        .iter()
        .find_map(|&file| match std::fs::metadata(folder.join(file)) {
            Ok(meta) if meta.is_file() && meta.len() > 0 => None,
            Ok(meta) if meta.is_file() => Some(Problem::Empty(file)),
            _ => Some(Problem::Missing(file)),
        })
}

/// A launch that runs a model without the draft layers its row names, and why.
#[derive(Debug)]
pub(crate) struct Dropped {
    model: String,
    folder: PathBuf,
    problem: Problem,
}

impl fmt::Display for Dropped {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "model {}: the --mtp folder {} {}, so the model starts without its draft layers and runs slower",
            self.model,
            self.folder.display(),
            self.problem
        )
    }
}

/// What `command`, the line [`usable_policy`] shaped for a Strata row, left out of the row's
/// `--mtp`: `Some` when the row states an absolute folder that is not complete and the line carries
/// no `--mtp` (so a complete folder of the preset or the request, which the line keeps, says
/// nothing). A folder only a preset or a request names is not read. Stats the folder.
pub(crate) fn dropped(config: &Config, command: &LaunchCommand) -> Option<Dropped> {
    if command.backend != BackendKind::Strata || has_option(&command.args, "--mtp") {
        return None;
    }
    let row = config.model(&command.model_key)?;
    let (folder, problem) = unusable(last_stated_value(&row.args, "--mtp"))?;
    Some(Dropped {
        model: row.key.clone(),
        folder: folder.to_path_buf(),
        problem,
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
        assert_eq!(problem(&folder), None);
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
        assert_eq!(
            problem(&folder),
            Some(Problem::Empty(MTP_FILES.first().unwrap())),
            "an empty file is no file"
        );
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
