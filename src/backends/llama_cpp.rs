//! The llama.cpp adapter: the launch command of `llama-server`.
//!
//! The command names the model file under `model_dir`, the alias, the optional multimodal
//! projector and the context size, which comes from the request, then the preset, then the row
//! (for a typed row, the per-slot context times the slots). The row is its typed knobs in the
//! order the spec declares them, then its raw arguments, through the same rules: a context option
//! is dropped so the one chosen here wins, as is what a runtime mode in the request sets, and a
//! preset with any argument replaces the row's `-n`, `-b` and `-ub`. Defaults are added only when
//! the arguments and the request do not set them: the thread counts, the port, and the
//! `--slot-save-path` that makes a switch recoverable (when the prompt cache is enabled). An option
//! upstream removed is refused or left out of every source first (`llama_retired`).
//!
//! Start at `build_command`; `Sourced` is what is left of the sources, and the notes of its drops.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backends::adapter::{EngineAdapter, PassedOn, RenderInput, ResolveInput};
use crate::backends::common::{
    CommandParts, assemble_command, push_default_option, requested_port, resolve_preset,
};
use crate::backends::program::{Hosting, ProgramSpec, RuntimeDir, VersionFile, VersionRead};
use crate::backends::{llama_retired, llama_template};
use crate::config::schema_v2::VisionProjector;
use crate::launch::argv::{
    CONTEXT_OPTIONS, add_default_thread_args, option_value, split_conflicting_args, split_options,
};
use crate::launch::knobs::PrecedenceNote;
use crate::launch::resolve::TypedRow;
use crate::launch::{ArgSource, LaunchCommand, LaunchError, LaunchRequest};
use crate::runtime_modes::split_mode_conflicting_args;

/// `llama-server`, found in the folder of a release download, in `bin/` of an install and in
/// `build/bin/` (`build/bin/Release/` for a Visual Studio build) of a source build. Its libraries
/// sit beside it, and it prints its build number for `--version`.
const PROGRAM: ProgramSpec = ProgramSpec {
    names: &["llama-server"],
    hosting: Hosting::Native,
    runtime_dir: RuntimeDir::ProgramFolder,
    files: &[VersionFile::LlamaBuildInfo, VersionFile::GitCheckout],
    version: VersionRead::LlamaBuild {
        args: &["--version"],
    },
};

/// The adapter of `llama-server`.
pub(crate) struct LlamaCppAdapter;

impl EngineAdapter for LlamaCppAdapter {
    fn spec(&self) -> &'static EngineSpec {
        BackendKind::LlamaCpp.spec()
    }

    fn program(&self) -> &'static ProgramSpec {
        &PROGRAM
    }

    fn render(&self, input: &RenderInput<'_>) -> Result<LaunchCommand, LaunchError> {
        let typed = input.typed_knobs(self.spec())?;
        build_command(input, &typed)
    }

    /// What of the three sources is left in the command, with the context option the adapter
    /// chose written into the source that stated it, and a note for each option left out. The
    /// typed knobs of the row are a source of their own (`Row`), below the row's raw arguments.
    fn passed_on(&self, input: &ResolveInput<'_>) -> PassedOn {
        let render = RenderInput::of(*input);
        // A row whose typed knobs the engine refuses never gets here: `render` fails first.
        let typed = render.typed_knobs(self.spec()).unwrap_or_default();
        let row = RowSource {
            typed: &typed.args,
            raw: render.raw,
            context: render.context(),
        };
        let mut passed = Sourced::of(&row, input.preset(), input.request).passed_on();
        passed.notes.extend(typed.notes);
        passed
    }
}

/// Where the context of a launch comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContextFrom {
    Request,
    Preset,
    /// The row's `context` key: no source states a context option that counts.
    Row,
}

/// The context the command is given, and who stated it.
#[derive(Clone, Copy, Debug)]
struct Context {
    value: u32,
    from: ContextFrom,
}

impl Context {
    /// The first context option of the request, else of the preset, as a number; the row's
    /// `context` when there is none, or when the one that counts is not a number (an unparsable
    /// request value hides a valid preset one).
    fn chosen(request: &[String], preset: &[String], row: u32) -> Self {
        let (stated, from) = match option_value(request, &CONTEXT_OPTIONS) {
            Some(value) => (Some(value), ContextFrom::Request),
            None => (option_value(preset, &CONTEXT_OPTIONS), ContextFrom::Preset),
        };
        match stated.and_then(|value| value.parse::<u32>().ok()) {
            Some(value) => Self { value, from },
            None => Self {
                value: row,
                from: ContextFrom::Row,
            },
        }
    }
}

/// What the adapter takes of the three sources of a launch, before it builds anything: the
/// context it chose and the arguments of each source that stay, with the notes for those that do
/// not. The command and `passed_on` both read this, so they cannot disagree about what was
/// dropped. Every one of these drops used to be silent: the command is the same bytes as before
/// (the arguments are rendered verbatim, in the order of the catalog), and the knob rows add
/// readings and nothing else.
struct Sourced {
    context: Context,
    /// The row's typed knobs, rendered, with the same options taken out as from `row`.
    typed: Vec<String>,
    /// The row's arguments without the context options, without the output length and batch
    /// sizes when the preset has arguments, and without what the request's mode sets.
    row: Vec<String>,
    /// The preset's arguments without the context options and what the request's mode sets.
    preset: Vec<String>,
    /// The request's arguments without the context options.
    request: Vec<String>,
    notes: Vec<PrecedenceNote>,
}

/// The row of a launch as the adapter takes it: its typed knobs rendered, its raw arguments and
/// the context its catalog entry states.
struct RowSource<'a> {
    typed: &'a [String],
    raw: &'a [String],
    context: u32,
}

/// What a preset with arguments and the request's mode leave of the row's arguments, whether
/// they are the typed knobs or the raw tail: the drop table is one, whichever way a knob is
/// stated. `dropped` names what the context rule and the preset take, `shadowed` what the mode
/// takes.
struct RowTaken {
    kept: Vec<String>,
    dropped: Vec<PrecedenceNote>,
    shadowed: Vec<PrecedenceNote>,
}

fn take_row(args: &[String], preset: &[String], request: &LaunchRequest) -> RowTaken {
    let taken = if preset.is_empty() {
        split_options(args, &CONTEXT_OPTIONS)
    } else {
        split_conflicting_args(args)
    };
    let row = split_mode_conflicting_args(&taken.kept, &request.extra_args);
    RowTaken {
        kept: row.kept,
        dropped: row_notes(&request.preset, &taken.removed),
        shadowed: row
            .removed
            .into_iter()
            .map(|option| PrecedenceNote::ModeShadowsOption { option })
            .collect(),
    }
}

impl Sourced {
    fn of(row: &RowSource<'_>, preset: &[String], request: &LaunchRequest) -> Self {
        let (raw, mut notes) = llama_retired::without_dropped(ArgSource::Model, row.raw);
        let (preset, preset_notes) = llama_retired::without_dropped(ArgSource::Preset, preset);
        let (mode, mode_notes) =
            llama_retired::without_dropped(ArgSource::Request, &request.extra_args);
        notes.extend(preset_notes);
        notes.extend(mode_notes);
        let request = &LaunchRequest {
            extra_args: mode,
            ..request.clone()
        };
        let preset = preset.as_slice();
        let context = Context::chosen(&request.extra_args, preset, row.context);
        // The request's arguments, a runtime mode's among them, win over the row's and the
        // preset's by deletion.
        let mode = request.extra_args.as_slice();
        let typed = take_row(row.typed, preset, request);
        let raw = take_row(&raw, preset, request);
        let preset_taken = split_options(preset, &CONTEXT_OPTIONS);
        let preset_kept = split_mode_conflicting_args(&preset_taken.kept, mode);
        let request_taken = split_options(mode, &CONTEXT_OPTIONS);

        let counted = |from| usize::from(context.from == from);
        notes.extend(typed.dropped);
        notes.extend(raw.dropped);
        notes.extend(context_notes(
            ArgSource::Preset,
            &preset_taken.removed,
            counted(ContextFrom::Preset),
        ));
        notes.extend(context_notes(
            ArgSource::Request,
            &request_taken.removed,
            counted(ContextFrom::Request),
        ));
        notes.extend(typed.shadowed);
        notes.extend(raw.shadowed);
        notes.extend(
            preset_kept
                .removed
                .iter()
                .map(|option| PrecedenceNote::ModeShadowsOption {
                    option: option.clone(),
                }),
        );
        Self {
            context,
            typed: typed.kept,
            row: raw.kept,
            preset: preset_kept.kept,
            request: request_taken.kept,
            notes: deduplicated(notes),
        }
    }

    fn passed_on(self) -> PassedOn {
        let Self {
            context,
            typed,
            row,
            preset,
            request,
            notes,
        } = self;
        // The command writes the one context first; the source that stated it carries it as a
        // single `-c`, so the readings credit the right source.
        let stating = |from: ContextFrom, mut args: Vec<String>| {
            if context.from == from {
                args.splice(0..0, ["-c".to_owned(), context.value.to_string()]);
            }
            args
        };
        PassedOn {
            typed_row: typed,
            row: Some(row),
            preset: Some(stating(ContextFrom::Preset, preset)),
            request: Some(stating(ContextFrom::Request, request)),
            notes,
        }
    }
}

/// The notes for what the context rule and a preset with arguments take out of the row (`taken`
/// names every option that was taken, in argument order): the context options, none of which the
/// row ever gets counted, and the output length and batch sizes.
fn row_notes(preset: &str, taken: &[String]) -> Vec<PrecedenceNote> {
    taken
        .iter()
        .map(|option| {
            if CONTEXT_OPTIONS.contains(&option.as_str()) {
                PrecedenceNote::ContextOptionDropped {
                    source: ArgSource::Model,
                    option: option.clone(),
                }
            } else {
                PrecedenceNote::PresetShadowsRowOption {
                    preset: preset.to_owned(),
                    option: option.clone(),
                }
            }
        })
        .collect()
}

/// The notes for the context options of `source` that were taken, in argument order. The first
/// `counted` of them is the one the launch uses, so it is no drop.
fn context_notes(source: ArgSource, taken: &[String], counted: usize) -> Vec<PrecedenceNote> {
    taken
        .iter()
        .skip(counted)
        .map(|option| PrecedenceNote::ContextOptionDropped {
            source,
            option: option.clone(),
        })
        .collect()
}

/// `notes` without a note that an earlier one repeats.
fn deduplicated(notes: Vec<PrecedenceNote>) -> Vec<PrecedenceNote> {
    let mut unique: Vec<PrecedenceNote> = Vec::new();
    for note in notes {
        if !unique.contains(&note) {
            unique.push(note);
        }
    }
    unique
}

/// The options the adapter owns at the front of the command: the weights, the alias and the
/// projector, unless the profile says none is loaded.
fn command_prefix(input: &RenderInput<'_>) -> Vec<String> {
    let ResolveInput { config, model, .. } = input.resolve;
    let mut args = vec![
        "-m".to_string(),
        config
            .settings
            .model_dir
            .join(&model.file)
            .display()
            .to_string(),
        "--alias".to_string(),
        model.alias.clone(),
    ];
    let projector_off = input
        .profile
        .vision
        .as_ref()
        .and_then(|vision| vision.projector.as_ref())
        == Some(&VisionProjector::Off);
    if let Some(mmproj) = model
        .mmproj_path(&config.settings.model_dir)
        .filter(|_| !projector_off)
    {
        args.push("--mmproj".to_string());
        args.push(mmproj.display().to_string());
    }
    args
}

fn build_command(input: &RenderInput<'_>, typed: &TypedRow) -> Result<LaunchCommand, LaunchError> {
    let ResolveInput {
        config,
        model,
        request,
        ..
    } = input.resolve;
    let mut args = command_prefix(input);
    let preset_args = resolve_preset(config, request)?;
    if let Some(refused) = llama_retired::refusal(&[
        (ArgSource::Model, input.raw),
        (ArgSource::Preset, preset_args),
        (ArgSource::Request, &request.extra_args),
    ]) {
        return Err(refused);
    }
    let row = RowSource {
        typed: &typed.args,
        raw: input.raw,
        context: input.context(),
    };
    let sourced = Sourced::of(&row, preset_args, request);
    args.push("-c".to_string());
    args.push(sourced.context.value.to_string());
    args.extend(sourced.typed);
    args.extend(sourced.row);
    args.extend(sourced.preset);
    add_default_thread_args(&mut args, &request.extra_args, &config.host);
    let port = requested_port(config, request);
    // The defaults are collected apart so that the check reads the options built so far.
    let sources = [args.as_slice(), request.extra_args.as_slice()];
    let mut defaults = Vec::new();
    push_default_option(&mut defaults, sources, "--port", port.to_string());
    // The slot save path is what makes a switch recoverable; a model that sets
    // its own path keeps it.
    // Directory preparation belongs to spawn so previews remain pure.
    if config.prompt_cache_enabled(model) {
        let dir = config.settings.prompt_cache_dir.display().to_string();
        push_default_option(&mut defaults, sources, "--slot-save-path", dir);
    }
    args.extend(defaults);
    let file = config.settings.model_dir.join(&model.file);
    args.extend(
        llama_template::stand_in(&file, [&args, &sourced.request])
            .into_iter()
            .flatten(),
    );
    args.extend(sourced.request);
    assemble_command(
        config,
        model,
        BackendKind::LlamaCpp,
        CommandParts {
            port,
            args,
            env: model.env.clone(),
        },
    )
}
