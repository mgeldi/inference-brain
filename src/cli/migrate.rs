//! `ib migrate`: rewrite the v1 catalog (`--config`) as a schema 2 catalog.
//!
//! `ib [--config PATH] migrate (--out PATH | --in-place) [--rename runtime_mode_profile:OLD=NEW]...
//! [--overlay PATH]`. The text is migrated by `config::migrate`; this module reads the files and
//! writes through `config_edit`, which never replaces a file it was not told to: a new file for
//! `--out` (and the overlay copy), the input itself only with `--in-place`, after its backup is
//! written. The input of a plain `--out` and the overlay source are never touched. A catalog put
//! in another directory is read relative to that directory, so the command says which of its
//! values and which overlay that changes; it rewrites no path.

use std::fs;
use std::path::{Path, PathBuf};

use super::error::CliError;
use crate::args::{ArgsError, take_flag, take_option};
use crate::config::migrate::{MigrateError, Migration, RenameTable, migrate_v1_to_v2};
use crate::config_edit::{ConfigEditError, PreparedConfigEdit, create_file, require_absent};

/// The overlay copy goes where the catalog loader looks for one: beside the migrated catalog.
const OVERLAY_NAME: &str = "inference-brain.local.toml";
/// The suffix of the backup `--in-place` keeps of the v1 file.
const BACKUP_SUFFIX: &str = ".v1.bak";

/// Why `ib migrate` stopped. Nothing is written once the arguments, the catalog and the targets
/// are checked, and the catalog is written last (the overlay copy after it).
#[derive(Debug, thiserror::Error)]
pub(crate) enum MigrateCommandError {
    #[error(transparent)]
    Args(#[from] ArgsError),
    #[error("migrate needs --out PATH, or --in-place to rewrite the catalog where it is")]
    OutRequired,
    #[error("{option} needs a path, not an empty one")]
    EmptyPath { option: &'static str },
    #[error("--in-place rewrites the catalog itself: drop --out, or name the catalog as --out")]
    InPlaceWithOtherOut,
    #[error(
        "--out {} is the catalog itself; add --in-place to rewrite it (its backup is kept)",
        .path.display()
    )]
    OverwritesInput { path: PathBuf },
    #[error("unexpected argument to migrate: {argument}")]
    UnexpectedArgument { argument: String },
    #[error(transparent)]
    Migrate(#[from] MigrateError),
    #[error(transparent)]
    Write(#[from] ConfigEditError),
    #[error("read overlay {}: {source}", .path.display())]
    ReadOverlay {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("the overlay {} is already where the copy would go", .path.display())]
    OverlayAlreadyThere { path: PathBuf },
    /// The backup of an earlier run differs from the catalog, so it is not this catalog's.
    #[error(
        "the backup {} exists and is not a copy of this catalog; move it away to migrate in place",
        .path.display()
    )]
    BackupDiffers { path: PathBuf },
    /// The catalog is written; the overlay copy that came after it is not.
    #[error("{} was written, but the overlay was not copied: {source}", .written.display())]
    OverlayNotCopied {
        written: PathBuf,
        #[source]
        source: ConfigEditError,
    },
}

/// What was asked of `ib migrate`, with the paths made specific.
struct Plan {
    out: PathBuf,
    in_place: bool,
    renames: RenameTable,
    overlay: Option<PathBuf>,
}

/// An overlay to copy: where it is, where the copy goes, and its bytes.
struct OverlayCopy {
    source: PathBuf,
    destination: PathBuf,
    bytes: Vec<u8>,
}

/// What `run` wrote, for the report.
struct Written {
    out: PathBuf,
    backup: Option<Backup>,
    overlay: Option<PathBuf>,
}

/// The backup of an in-place run, and whether an earlier run had already made it.
struct Backup {
    path: PathBuf,
    reused: bool,
}

pub(super) fn migrate(catalog: &Path, args: Vec<String>) -> Result<(), CliError> {
    Ok(run(catalog, args)?)
}

fn run(catalog: &Path, args: Vec<String>) -> Result<(), MigrateCommandError> {
    let plan = parse(catalog, args)?;
    let input = PreparedConfigEdit::read(catalog)?;
    let migration = migrate_v1_to_v2(input.original(), &plan.renames)?;
    let overlay = plan
        .overlay
        .as_deref()
        .map(|source| read_overlay(source, &plan.out))
        .transpose()?;
    let backup = plan
        .in_place
        .then(|| plan_backup(catalog, input.original()))
        .transpose()?;
    // Every file this creates is checked before any is written, so a refusal leaves nothing behind.
    let new_files = [
        (!plan.in_place).then_some(&plan.out),
        backup.as_ref().filter(|b| !b.reused).map(|b| &b.path),
        overlay.as_ref().map(|copy| &copy.destination),
    ];
    for path in new_files.into_iter().flatten() {
        require_absent(path)?;
    }
    if let Some(backup) = backup.as_ref().filter(|backup| !backup.reused) {
        create_file(&backup.path, input.original().as_bytes(), catalog)?;
    }
    if plan.in_place {
        input.with_output(migration.text.clone()).commit()?;
    } else {
        create_file(&plan.out, migration.text.as_bytes(), catalog)?;
    }
    if let Some(copy) = &overlay {
        create_file(&copy.destination, &copy.bytes, &copy.source).map_err(|source| {
            MigrateCommandError::OverlayNotCopied {
                written: plan.out.clone(),
                source,
            }
        })?;
    }
    let written = Written {
        out: plan.out.clone(),
        backup,
        overlay: overlay.map(|copy| copy.destination),
    };
    report(catalog, &migration, &written);
    print_notes(catalog, &plan, &migration, &written);
    Ok(())
}

/// The options of the command, with the checks that need no file but the catalog's own path.
fn parse(catalog: &Path, mut args: Vec<String>) -> Result<Plan, MigrateCommandError> {
    let in_place = take_flag(&mut args, "--in-place");
    let out = take_option(&mut args, "--out")?;
    let overlay = take_option(&mut args, "--overlay")?;
    let mut specs = Vec::new();
    while let Some(spec) = take_option(&mut args, "--rename")? {
        specs.push(spec);
    }
    if let Some(argument) = args.into_iter().next() {
        return Err(MigrateCommandError::UnexpectedArgument { argument });
    }
    for (option, value) in [("--out", &out), ("--overlay", &overlay)] {
        if value.as_deref().is_some_and(str::is_empty) {
            return Err(MigrateCommandError::EmptyPath { option });
        }
    }
    let renames = RenameTable::from_specs(&specs)?;
    let out = match (out, in_place) {
        (None, false) => return Err(MigrateCommandError::OutRequired),
        (None, true) => catalog.to_path_buf(),
        (Some(out), in_place) => {
            let out = PathBuf::from(out);
            match (is_same_file(&out, catalog), in_place) {
                (true, false) => return Err(MigrateCommandError::OverwritesInput { path: out }),
                (false, true) => return Err(MigrateCommandError::InPlaceWithOtherOut),
                _ => out,
            }
        }
    };
    Ok(Plan {
        out,
        in_place,
        renames,
        overlay: overlay.map(PathBuf::from),
    })
}

/// Whether `candidate` is the file `catalog`, links followed. A path that is not there is not.
fn is_same_file(candidate: &Path, catalog: &Path) -> bool {
    match (fs::canonicalize(candidate), fs::canonicalize(catalog)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// The overlay to copy: its bytes, and where the copy goes (beside `out`).
fn read_overlay(source: &Path, out: &Path) -> Result<OverlayCopy, MigrateCommandError> {
    let bytes = fs::read(source).map_err(|error| MigrateCommandError::ReadOverlay {
        path: source.to_path_buf(),
        source: error,
    })?;
    let destination = directory_of(out).join(OVERLAY_NAME);
    if is_same_file(&destination, source) {
        return Err(MigrateCommandError::OverlayAlreadyThere { path: destination });
    }
    Ok(OverlayCopy {
        source: source.to_path_buf(),
        destination,
        bytes,
    })
}

fn directory_of(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn backup_path(catalog: &Path) -> PathBuf {
    let mut name = catalog.file_name().unwrap_or_default().to_owned();
    name.push(BACKUP_SUFFIX);
    catalog.with_file_name(name)
}

/// The backup of an in-place run. One that is already there is the leftover of a run whose
/// rewrite failed when it is a byte-for-byte copy of this catalog, and is kept; any other file
/// at that name is not ours to replace.
fn plan_backup(catalog: &Path, original: &str) -> Result<Backup, MigrateCommandError> {
    let path = backup_path(catalog);
    match fs::read(&path) {
        Ok(existing) if existing == original.as_bytes() => Ok(Backup { path, reused: true }),
        Ok(_) => Err(MigrateCommandError::BackupDiffers { path }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Backup {
            path,
            reused: false,
        }),
        Err(source) => Err(ConfigEditError::Read { path, source }.into()),
    }
}

fn report(input: &Path, migration: &Migration, written: &Written) {
    println!(
        "migrated {} to schema 2: {}",
        input.display(),
        written.out.display()
    );
    println!("rows: {}", migration.rows);
    let applied = || migration.renames.iter().filter(|rename| rename.rows > 0);
    if applied().next().is_none() {
        println!("renames: none");
    }
    for rename in applied() {
        println!(
            "renamed {} {} -> {} in {} {}",
            rename.key.as_str(),
            rename.from,
            rename.to,
            rename.rows,
            if rename.rows == 1 { "row" } else { "rows" }
        );
    }
    println!("untouched rows: {}", migration.untouched_rows);
    if let Some(backup) = &written.backup {
        let kept = if backup.reused {
            " (kept from an earlier run)"
        } else {
            ""
        };
        println!("backup: {}{kept}", backup.path.display());
    }
    if let Some(path) = &written.overlay {
        println!("overlay copied: {}", path.display());
    }
}

/// What the person who runs the command should look at, on stderr like the other `note:` lines:
/// a rename that matched nothing, and, when the catalog now sits in another directory, the values
/// that are read relative to it and the overlay that stays behind.
fn print_notes(catalog: &Path, plan: &Plan, migration: &Migration, written: &Written) {
    for rename in migration.renames.iter().filter(|rename| rename.rows == 0) {
        eprintln!(
            "note: --rename {}:{}={} matched no row",
            rename.key.as_str(),
            rename.from,
            rename.to
        );
    }
    let (from, to) = (directory_of(catalog), directory_of(&written.out));
    let moved = match (fs::canonicalize(from), fs::canonicalize(to)) {
        (Ok(from), Ok(to)) => from != to,
        _ => true,
    };
    if !moved {
        return;
    }
    let mut noted = false;
    for path_use in &migration.path_uses {
        eprintln!("note: {path_use}");
        noted = true;
    }
    let left_behind = from.join(OVERLAY_NAME);
    if plan.overlay.is_none() && left_behind.exists() {
        eprintln!(
            "note: {} sits beside the catalog and was not copied (--overlay PATH copies it)",
            left_behind.display()
        );
        noted = true;
    }
    if noted {
        eprintln!(
            "note: the migrated catalog resolves these relative to {}, not {}",
            to.display(),
            from.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_is_unchanged() {
        let path = || PathBuf::from("/c/models.toml");
        let cases = [
            (
                MigrateCommandError::OutRequired,
                "migrate needs --out PATH, or --in-place to rewrite the catalog where it is"
                    .to_owned(),
            ),
            (
                MigrateCommandError::InPlaceWithOtherOut,
                "--in-place rewrites the catalog itself: drop --out, or name the catalog as --out"
                    .to_owned(),
            ),
            (
                MigrateCommandError::OverwritesInput { path: path() },
                "--out /c/models.toml is the catalog itself; add --in-place to rewrite it (its backup is kept)"
                    .to_owned(),
            ),
            (
                MigrateCommandError::UnexpectedArgument {
                    argument: "x".to_owned(),
                },
                "unexpected argument to migrate: x".to_owned(),
            ),
            (
                MigrateCommandError::EmptyPath { option: "--out" },
                "--out needs a path, not an empty one".to_owned(),
            ),
            (
                MigrateCommandError::OverlayAlreadyThere { path: path() },
                "the overlay /c/models.toml is already where the copy would go".to_owned(),
            ),
            (
                MigrateCommandError::BackupDiffers { path: path() },
                "the backup /c/models.toml exists and is not a copy of this catalog; move it away to migrate in place"
                    .to_owned(),
            ),
            (
                MigrateCommandError::OverlayNotCopied {
                    written: path(),
                    source: ConfigEditError::AlreadyExists { path: path() },
                },
                "/c/models.toml was written, but the overlay was not copied: /c/models.toml already exists; it is never overwritten"
                    .to_owned(),
            ),
            (
                MigrateCommandError::ReadOverlay {
                    path: path(),
                    source: std::io::Error::other("denied"),
                },
                "read overlay /c/models.toml: denied".to_owned(),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn the_backup_sits_beside_the_catalog_under_its_own_name() {
        assert_eq!(
            backup_path(Path::new("/c/inference-brain.models.toml")),
            Path::new("/c/inference-brain.models.toml.v1.bak")
        );
    }

    #[test]
    fn a_path_that_is_not_there_is_not_the_catalog() {
        assert!(!is_same_file(
            Path::new("/definitely/not/there.toml"),
            Path::new("/definitely/not/there.toml")
        ));
    }
}
