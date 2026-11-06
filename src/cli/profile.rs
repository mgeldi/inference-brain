//! `ib profile set`: set one knob of a row's typed profile and show what it does before anything
//! is written.
//!
//! `ib [--config PATH] profile set KEY FIELD=VALUE [--write]`. The field is a place of the profile
//! as the catalog names it (`sampling.temperature`, `placement.gpu_layers`, `slots`; the engine of
//! the row decides which exist). The edit goes through the lift (`launch::lift`): the arguments
//! that state the field, and the fields that go with it, move out of the row's `args` into its
//! profile and the field takes the value, and the lift refuses what it cannot move without
//! changing what the engine does. The command prints the launch command before and after, and the
//! speed-history profile id and the prompt-cache identity before and after (or that neither
//! changed: sampling, reasoning and the output length are in neither). `--write` then writes the
//! catalog through `config_edit`; without it nothing is written.
//!
//! The lift works on the file's own values, never on the loaded catalog: `${model_dir}` and
//! `${config_dir}` are expanded in the loaded one, and a machine path must not reach the file. The
//! after side is the rewritten text loaded the way the daemon will load it, from the text
//! (`PreparedConfigEdit::loaded_candidate`: the catalog's path only names the directory its
//! relative paths resolve in), so what is shown (paths expanded) is what would run, and a file that
//! would not load is refused before it is written. A dry run loads from text and touches no disk
//! (it works in a read-only directory); only `--write` writes, through `config_edit`. The lift and
//! the text edit are `profile_edit`'s, the engine the desktop's profile action shares
//! (`profile_edit::apply`); the checks a writer makes before it writes (`require_schema_2`,
//! `require_effect`) are its too, and this module only words their refusals.
//!
//! A catalog without `schema` is refused ("run `ib migrate`"): this never converts a file.

use std::path::Path;

use super::error::CliError;
use super::launch::preview;
use crate::args::take_flag;
use crate::config::{Config, ConfigError};
use crate::config_edit::{ConfigEditError, PreparedConfigEdit};
use crate::launch::knobs::PrecedenceNote;
use crate::launch::lift::LiftError;
use crate::launch::plan::LaunchPlan;
use crate::launch::{LaunchError, LaunchRequest};
use crate::launcher::identity::{IdentityDiff, identity_diff};
use crate::profile_edit::{
    self, Applied, KnobEdit, ProfileEditError, RewriteError, require_effect, require_schema_2,
};

#[cfg(test)]
mod command_tests;

/// What the command line says once, for the usage errors.
const USAGE: &str = "set KEY FIELD=VALUE [--write]";

/// Why `ib profile set` stopped. Nothing is written for any of them, except `Write` after the
/// catalog was changed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProfileCommandError {
    #[error("profile needs a command; the only one is `{USAGE}`")]
    NeedsCommand,
    #[error("unknown profile command: {command}; the only one is `{USAGE}`")]
    UnknownCommand { command: String },
    #[error("profile set needs KEY FIELD=VALUE [--write]")]
    NeedsEdit,
    #[error("`{argument}` is not FIELD=VALUE")]
    NotAnAssignment { argument: String },
    #[error("unexpected argument to profile set: {argument}")]
    UnexpectedArgument { argument: String },
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// Reading the catalog, a v1 file ("run `ib migrate`"), a row the user catalog overrides,
    /// and the write itself.
    #[error(transparent)]
    Edit(#[from] ConfigEditError),
    #[error(transparent)]
    Rewrite(#[from] RewriteError),
    #[error(transparent)]
    Launch(#[from] LaunchError),
    #[error("model {model} has no field `{field}`; the fields of {engine} are: {known}")]
    UnknownField {
        model: String,
        field: String,
        engine: &'static str,
        known: String,
    },
    #[error("model {model} is defined in the user catalog, not in the catalog being edited")]
    NotInCatalog { model: String },
    #[error("model {model}: {source}")]
    Lift {
        model: String,
        #[source]
        source: LiftError,
    },
    /// The rewritten text does not say what the lift made; nothing was written.
    #[error(
        "model {model}: the rewritten catalog does not read back as the edit made it; nothing was changed"
    )]
    NotReproduced { model: String },
}

/// What was asked of `ib profile set`.
struct Plan {
    key: String,
    field: String,
    value: String,
    write: bool,
}

/// An edit that changes the catalog, with what it does to the launch.
struct Preview {
    key: String,
    /// What left `args` for the profile, as the lift lists it.
    lifted: Vec<String>,
    notes: Vec<PrecedenceNote>,
    before: LaunchPlan,
    after: LaunchPlan,
    diff: IdentityDiff,
    /// The catalog with the edit applied, ready to be written.
    edit: PreparedConfigEdit,
}

pub(super) fn profile(catalog: &Path, args: Vec<String>) -> Result<(), CliError> {
    Ok(run(catalog, args)?)
}

fn run(catalog: &Path, args: Vec<String>) -> Result<(), ProfileCommandError> {
    let plan = parse(args)?;
    let Some(preview) = prepare(catalog, &plan)? else {
        println!(
            "{}: {} is already {}; nothing to change",
            plan.key, plan.field, plan.value
        );
        return Ok(());
    };
    for line in report(&preview, &plan) {
        println!("{line}");
    }
    for note in &preview.notes {
        eprintln!("note: {}", note_text(note));
    }
    if plan.write {
        preview.edit.commit()?;
        println!("written: {}", catalog.display());
    } else {
        println!(
            "dry run: {} is not changed; add --write to apply",
            catalog.display()
        );
    }
    Ok(())
}

fn parse(mut args: Vec<String>) -> Result<Plan, ProfileCommandError> {
    let write = take_flag(&mut args, "--write");
    let mut words = args.into_iter();
    match words.next().as_deref() {
        None => return Err(ProfileCommandError::NeedsCommand),
        Some("set") => {}
        Some(command) => {
            return Err(ProfileCommandError::UnknownCommand {
                command: command.to_owned(),
            });
        }
    }
    let (Some(key), Some(assignment)) = (words.next(), words.next()) else {
        return Err(ProfileCommandError::NeedsEdit);
    };
    if let Some(argument) = words.next() {
        return Err(ProfileCommandError::UnexpectedArgument { argument });
    }
    let (field, value) = assignment
        .split_once('=')
        .filter(|(field, value)| !field.is_empty() && !value.is_empty())
        .ok_or_else(|| ProfileCommandError::NotAnAssignment {
            argument: assignment.clone(),
        })?;
    Ok(Plan {
        key,
        field: field.to_owned(),
        value: value.to_owned(),
        write,
    })
}

/// The edit `plan` asks of the catalog, worked out and loaded, or `None` when the catalog already
/// says it. Nothing is written.
fn prepare(catalog: &Path, plan: &Plan) -> Result<Option<Preview>, ProfileCommandError> {
    let edit = PreparedConfigEdit::read(catalog)?;
    require_schema_2(edit.original()).map_err(|error| refusal(error, catalog))?;
    let config = Config::load(catalog)?;
    let model = config.resolve_model(&plan.key)?;
    let word = KnobEdit::new(&plan.field, &plan.value);
    let applied = profile_edit::apply(edit.original(), &model.key, &[word])
        .map_err(|error| refusal(error, catalog))?;
    if applied.text == edit.original() {
        return Ok(None);
    }
    let Applied {
        text,
        lifted,
        notes,
    } = applied;
    let edit = edit.with_output(text);
    let after_config = edit.loaded_candidate()?;
    let request = LaunchRequest {
        model: model.key.clone(),
        preset: config.settings.default_preset.clone(),
        port: None,
        extra_args: Vec::new(),
    };
    require_effect(&config, &after_config, &model.key)?;
    let (before, after) = (
        preview(&config, &request)?,
        preview(&after_config, &request)?,
    );
    let diff = identity_diff((&config, &before), (&after_config, &after)).ok_or_else(|| {
        ConfigError::UnknownModel {
            requested: model.key.clone(),
        }
    })?;
    Ok(Some(Preview {
        key: model.key.clone(),
        lifted,
        notes,
        diff,
        before,
        after,
        edit,
    }))
}

/// The refusal of the shared engine, in the words of this command.
fn refusal(error: ProfileEditError, catalog: &Path) -> ProfileCommandError {
    match error {
        ProfileEditError::Parse(source) => RewriteError::Parse(source).into(),
        ProfileEditError::NeedsMigration => ConfigEditError::NeedsMigration {
            path: catalog.to_path_buf(),
        }
        .into(),
        ProfileEditError::ModelNotRegistered { model } => {
            ProfileCommandError::NotInCatalog { model }
        }
        ProfileEditError::UnknownField {
            model,
            field,
            engine,
            known,
        } => ProfileCommandError::UnknownField {
            model,
            field,
            engine,
            known,
        },
        ProfileEditError::Lift { model, source } => ProfileCommandError::Lift { model, source },
        ProfileEditError::Text {
            source: RewriteError::NotReproduced { model },
        } => ProfileCommandError::NotReproduced { model },
        ProfileEditError::Text { source } => source.into(),
        ProfileEditError::Config(source) => source.into(),
    }
}

/// A note of the lift, worded for an edit that has already moved the arguments it speaks of.
fn note_text(note: &PrecedenceNote) -> String {
    match note {
        PrecedenceNote::RawOverridesTyped { knob } => format!(
            "the row's raw arguments for {} outranked its typed value; the edit moved them into the profile, so the typed value is the one that counts now",
            knob.name()
        ),
        other => other.to_string(),
    }
}

/// The lines the command prints for an edit that changes the catalog.
fn report(preview: &Preview, plan: &Plan) -> Vec<String> {
    let mut lines = vec![format!(
        "profile set {}: {} = {}",
        preview.key, plan.field, plan.value
    )];
    if !preview.lifted.is_empty() {
        lines.push(format!("lifted from args: {}", preview.lifted.join(", ")));
    }
    lines.push(format!("before: {}", preview.before.built()));
    lines.push(format!("after:  {}", preview.after.built()));
    lines.extend(identity_lines(&preview.diff));
    lines
}

/// The identity lines: one when neither id moved, else one per id.
fn identity_lines(diff: &IdentityDiff) -> Vec<String> {
    if diff.profile.0 == diff.profile.1 && diff.cache.0 == diff.cache.1 {
        return vec![format!(
            "identity unchanged: profile {}, cache {}",
            diff.profile.0, diff.cache.0
        )];
    }
    let line = |label: &str, (before, after): &(String, String)| {
        if before == after {
            format!("{label}: {before} (unchanged)")
        } else {
            format!("{label}: {before} -> {after}")
        }
    };
    vec![
        line("profile id", &diff.profile),
        line("cache identity", &diff.cache),
    ]
}
