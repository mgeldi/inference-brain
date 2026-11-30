//! The vLLM adapter: the launch command of `vllm serve`.
//!
//! The model is the row's `model_ref` (a hub id or a path), or its file under `model_dir`; a hub
//! id whose copy is there (`ModelConfig::hub_copy`, a pair set up by button) runs from the copy. The
//! adapter adds `--host 127.0.0.1`, the port, `--served-model-name` (the row's aliases) and
//! `--max-model-len` (the context) unless the row or the request already sets them, and
//! `--enable-auto-tool-choice --tool-call-parser P` for a model family vLLM has a parser for
//! ([`TOOL_PARSERS`]) unless either is set there or the tokenizer of the model folder certainly
//! lacks the token that parser needs (`vllm_tools`), then appends
//! the row's typed knobs, its own arguments and the request's. Unlike the llama.cpp adapter it
//! removes nothing, so an option written there reaches vLLM as written. Of the preset only a
//! context option in the llama.cpp spellings (`-c`, `--ctx-size`, `--ctx_size`) is read, for
//! `--max-model-len`; its other arguments are not passed on. [`VllmAdapter::passed_on`] says which
//! tokens of the preset reach the command and names each one that does not, with its reason, so
//! that the launch can report it.
//!
//! The one argument it refuses is a start argument that sets a field the engine reads on the
//! request (R-13): vLLM's `thinking_token_budget` is the client's to send with each request, and a
//! server that fixed it at the start would answer every request with one client's number. The words
//! are the kind's declaration (`capabilities().request_fields`), not a list kept here, and
//! `common::reject_request_fields` reads them for the row, the preset and the request. It also
//! refuses a `--tool-call-parser` of the row or the request that needs a token the model folder's
//! tokenizer certainly lacks (`vllm_tools::refusal`): vLLM 0.32 and newer stop at the start with it.
//!
//! Start at `build_command`.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::Knob;
use crate::backends::adapter::{
    EngineAdapter, PassedOn, RenderInput, ResolveInput, typed_passed_on,
};
use crate::backends::common::{
    CommandParts, assemble_command, is_set, push_default_option, reject_request_fields,
    requested_port, resolve_preset,
};
use crate::backends::program::{Hosting, ProgramSpec, RuntimeDir, VersionFile, VersionRead};
use crate::backends::vllm_tools;
use crate::config::{Config, ModelConfig};
use crate::launch::argv::{CONTEXT_OPTIONS, option_occurrences};
use crate::launch::knobs::{IgnoredBecause, PrecedenceNote};
use crate::launch::resolve::TypedRow;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use std::path::{Path, PathBuf};

/// The option vLLM reads its context from, and the adapter's default for it.
const CONTEXT_FLAG: &str = "--max-model-len";
/// The Windows start of `vllm serve` through the environment's Python. Its standard streams are a
/// pipe in the code page of the PC (cp1252 here), where vLLM's progress bars (`█`) end in
/// "--- Logging error --- UnicodeEncodeError" (build B acceptance): they are UTF-8 here, as the
/// product reads them. `CUDA_HOME` points at the compiler triton ships.
const WINDOWS_ENTRYPOINT: &str = r#"
import os, sys
from pathlib import Path

for stream in (sys.stdout, sys.stderr):
    try:
        stream.reconfigure(encoding='utf-8', errors='replace')
    except (AttributeError, ValueError):
        pass

cuda = Path(sys.executable).parent / 'Lib/site-packages/triton/backends/nvidia'
if (cuda / 'bin/ptxas.exe').is_file():
    os.environ.setdefault('CUDA_HOME', str(cuda))
    os.environ.setdefault('CUDA_PATH', str(cuda))
    os.environ['PATH'] = str(cuda / 'bin') + os.pathsep + os.environ.get('PATH', '')
from vllm.entrypoints.cli.main import main
main()
"#;

/// The `vllm` console script of a Python environment, in its `bin` folder. The environment's
/// package metadata states the version. The script is never run for it: importing vLLM is slow and
/// loads the GPU libraries, so the version is left for the person to fill in when the metadata
/// does not state it.
const PROGRAM: ProgramSpec = ProgramSpec {
    names: &["vllm"],
    hosting: Hosting::Native,
    runtime_dir: RuntimeDir::Environment,
    files: &[VersionFile::Package {
        distribution: "vllm",
    }],
    version: VersionRead::Unread,
};

/// The adapter of `vllm serve`.
pub(crate) struct VllmAdapter;

impl EngineAdapter for VllmAdapter {
    fn spec(&self) -> &'static EngineSpec {
        BackendKind::Vllm.spec()
    }

    fn program(&self) -> &'static ProgramSpec {
        &PROGRAM
    }

    fn render(&self, input: &RenderInput<'_>) -> Result<LaunchCommand, LaunchError> {
        let (row, typed) = input.typed(self.spec())?;
        let resolve = &input.resolve;
        build_command(resolve.config, resolve.request, &row, &typed)
    }

    /// Of the preset only its context option survives, and only as the default of
    /// `--max-model-len`: passed on as that option, unless the row or the request sets the option
    /// itself, in any spelling the knob declaration lists. The row's and the request's arguments
    /// are passed on whole. Every other option of the preset, and a context option that does not
    /// count, gets a note.
    fn passed_on(&self, input: &ResolveInput<'_>) -> PassedOn {
        let preset = input.preset();
        let own = [
            input.model.args.as_slice(),
            input.request.extra_args.as_slice(),
        ];
        let fates = context_fates(preset, overriding_spelling(own).as_deref());
        let context = fates
            .iter()
            .find_map(|(_, fate)| fate.as_ref().ok().copied());
        let typed = typed_passed_on(self.spec(), input);
        let mut notes = notes_of(&input.request.preset, preset, &fates);
        notes.extend(typed.notes);
        PassedOn {
            preset: Some(
                context
                    .map(|context| vec![CONTEXT_FLAG.to_owned(), context.to_string()])
                    .unwrap_or_default(),
            ),
            notes,
            ..typed
        }
    }
}

/// The flags of the knob declaration for the context, as vLLM's argument parser reads them.
fn ceiling_flags() -> &'static [&'static str] {
    BackendKind::Vllm
        .spec()
        .knobs
        .iter()
        .find(|decl| (decl.knob, decl.field) == (Knob::Slots, "ceiling"))
        .map_or(&[], |decl| decl.flags)
}

/// The spelling in which the row or the request sets the context itself, as written without a
/// value. vLLM reads `--max_model_len` as `--max-model-len`, so every listed spelling counts.
fn overriding_spelling(sources: [&[String]; 2]) -> Option<String> {
    sources.iter().find_map(|args| {
        let (index, _) = *option_occurrences(args, ceiling_flags()).first()?;
        args[index].split('=').next().map(str::to_owned)
    })
}

/// What becomes of each context option of the preset, with the index of its argument: `Ok` is
/// the context that counts. The first one counts when it is a number and the row and the request
/// do not set the context themselves; every other one is not used, and the reason is the fate.
fn context_fates(
    preset: &[String],
    overridden_by: Option<&str>,
) -> Vec<(usize, Result<u32, IgnoredBecause>)> {
    let occurrences = option_occurrences(preset, &CONTEXT_OPTIONS);
    occurrences
        .into_iter()
        .enumerate()
        .map(|(position, (index, value))| {
            let fate = match (overridden_by, position) {
                (Some(by), _) => Err(IgnoredBecause::OverriddenBy(by.to_owned())),
                (None, 0) => value
                    .and_then(|text| text.parse::<u32>().ok())
                    .ok_or(IgnoredBecause::NotANumber),
                (None, _) => Err(IgnoredBecause::Repeated),
            };
            (index, fate)
        })
        .collect()
}

/// The context the preset asks for: its first context option, when that is a number. What
/// `build_command` defaults `--max-model-len` to, and the one decision `passed_on` shares with it.
fn preset_context(preset: &[String]) -> Option<u32> {
    let fates = context_fates(preset, None);
    fates
        .first()
        .and_then(|(_, fate)| fate.as_ref().ok().copied())
}

/// The options `args` states with the index of their argument. An option is an argument that
/// starts with `-` and is not a number (`-1` is a value); `--name=value` is the option `--name`.
fn options_of(args: &[String]) -> Vec<(usize, &str)> {
    args.iter()
        .enumerate()
        .filter(|(_, arg)| arg.starts_with('-') && arg.len() > 1 && arg.parse::<f64>().is_err())
        .map(|(index, arg)| (index, arg.split('=').next().unwrap_or(arg)))
        .collect()
}

/// One note for each option of the preset that does not count, once for each reason.
fn notes_of(
    preset_name: &str,
    preset: &[String],
    fates: &[(usize, Result<u32, IgnoredBecause>)],
) -> Vec<PrecedenceNote> {
    let mut notes: Vec<PrecedenceNote> = Vec::new();
    for (index, option) in options_of(preset) {
        let fate = fates.iter().find(|(at, _)| *at == index);
        let reason = match fate {
            Some((_, Ok(_))) => continue,
            Some((_, Err(reason))) => reason.clone(),
            None => IgnoredBecause::Backend(BackendKind::Vllm.spec().label),
        };
        let note = PrecedenceNote::PresetArgumentIgnored {
            preset: preset_name.to_owned(),
            option: option.to_owned(),
            reason,
        };
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    notes
}

/// vLLM's tool-call parser for a model family, first match wins. Without one, vLLM
/// answers every request that carries `tools` with a 400, `tool_choice` or not; with one it
/// returns `tool_calls` as llama.cpp does from the model's own template. The words are vLLM's
/// parser names; the families are the ones whose parser vLLM documents. Plain Qwen and its
/// relatives are not in it: vLLM's parser for them bears the name this repository may not carry
/// (`tests/test_repository_boundary.py`), so their rows state the two options in `args`.
const TOOL_PARSERS: &[(&str, &str)] = &[
    ("qwen3-coder", "qwen3_coder"),
    ("qwen3coder", "qwen3_coder"),
    ("llama-3", "llama3_json"),
    ("llama3", "llama3_json"),
    ("mistral", "mistral"),
];

/// The parser of the row's model family: its `architecture` when it names one, else the name of
/// its model (`model_ref`, `file`). `None` for a family vLLM's table does not know, which leaves
/// the launch as it was: tool calling then depends on the arguments the row passes.
fn tool_parser(model: &ModelConfig) -> Option<&'static str> {
    let parser_of = |name: &str| {
        let name = name.to_ascii_lowercase();
        TOOL_PARSERS
            .iter()
            .find(|(family, _)| name.contains(family))
            .map(|(_, parser)| *parser)
    };
    if !model.architecture.is_empty() {
        return parser_of(&model.architecture);
    }
    model
        .model_ref
        .as_deref()
        .and_then(parser_of)
        .or_else(|| parser_of(&model.file))
}

/// Turns on vLLM's tool calling for a model family it has a parser for, unless the row or the
/// request already says anything about it, or the parser needs a token the tokenizer of the model
/// folder `served` certainly lacks (`vllm_tools`): vLLM would stop at its start with it.
fn push_tool_calling(
    args: &mut Vec<String>,
    sources: [&[String]; 2],
    model: &ModelConfig,
    served: &Path,
    program: Option<&Path>,
) {
    if is_set(sources, "--enable-auto-tool-choice") || is_set(sources, "--tool-call-parser") {
        return;
    }
    let Some(parser) = tool_parser(model) else {
        return;
    };
    if vllm_tools::needed_token(parser, program)
        .is_some_and(|token| vllm_tools::lacks_token(served, sources, token))
    {
        return;
    }
    args.push("--enable-auto-tool-choice".to_owned());
    args.push("--tool-call-parser".to_owned());
    args.push(parser.to_owned());
}

fn build_command(
    config: &Config,
    request: &LaunchRequest,
    model: &ModelConfig,
    typed: &TypedRow,
) -> Result<LaunchCommand, LaunchError> {
    let preset_args = resolve_preset(config, request)?;
    reject_request_fields(BackendKind::Vllm.spec(), model, preset_args, request)?;
    let context = preset_context(preset_args).unwrap_or(model.context);
    let port = requested_port(config, request);
    // A hub id with its downloaded copy runs from the copy: vLLM would fetch the id again.
    let model_dir = &config.settings.model_dir;
    let model_ref = model
        .hub_copy(model_dir)
        .map(|copy| copy.display().to_string())
        .or_else(|| model.model_ref.clone())
        .unwrap_or_else(|| model_dir.join(&model.file).display().to_string());
    let sources = [model.args.as_slice(), request.extra_args.as_slice()];
    let served = PathBuf::from(&model_ref);
    let program = config
        .backend_runtime(model)
        .ok()
        .map(|runtime| runtime.program.as_path());
    if let Some(refused) = vllm_tools::refusal(&served, sources[0], sources[1], program) {
        return Err(refused);
    }
    let mut args = vec!["serve".to_string(), model_ref];
    push_default_option(&mut args, sources, "--host", "127.0.0.1");
    push_default_option(&mut args, sources, "--port", port.to_string());
    if !is_set(sources, "--served-model-name") {
        args.push("--served-model-name".to_string());
        args.extend(
            model
                .alias
                .split(',')
                .map(|alias| alias.trim().to_string())
                .filter(|alias| !alias.is_empty()),
        );
    }
    push_default_option(&mut args, sources, CONTEXT_FLAG, context.to_string());
    push_tool_calling(&mut args, sources, model, &served, program);
    args.extend(typed.args.iter().cloned());
    args.extend(model.args.clone());
    args.extend(request.extra_args.clone());
    let mut command = assemble_command(
        config,
        model,
        BackendKind::Vllm,
        CommandParts {
            port,
            args,
            env: model.env.clone(),
        },
    )?;
    if cfg!(windows) && command.program.ends_with(super::program::WINDOWS_PYTHON) {
        command
            .args
            .splice(..0, ["-I", "-c", WINDOWS_ENTRYPOINT].map(String::from));
    }
    Ok(command)
}

#[cfg(test)]
mod entrypoint_tests {
    use super::WINDOWS_ENTRYPOINT;

    #[test]
    fn the_windows_start_makes_both_streams_utf8_before_vllm_is_imported() {
        // vLLM's progress bars print `█`; in the PC's code page they ended in "--- Logging error".
        let reconfigure = WINDOWS_ENTRYPOINT
            .find("stream.reconfigure(encoding='utf-8', errors='replace')")
            .expect("the streams are reconfigured");
        let import = WINDOWS_ENTRYPOINT
            .find("from vllm.entrypoints.cli.main import main")
            .expect("vLLM is started");
        assert!(reconfigure < import);
        assert!(WINDOWS_ENTRYPOINT.contains("for stream in (sys.stdout, sys.stderr):"));
    }
}
