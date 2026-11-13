//! Whether the option parser of an installed engine knows the long options a row's raw arguments
//! name, read from its files the way the feature rules read them: no process is started (M-21),
//! nothing is written. An argument the engine does not know made the start fail after the model
//! that served had been stopped, which the window then called a crash (WIN-224); the preview of
//! typed raw arguments asks here first and refuses such an argument in plain words.
//!
//! Where the options live is the engine's own data: the program-scanning feature rules whose
//! needle is an option (`--load-mode`) name the libraries beside the program that hold the option
//! names and the `parser` text that proves a file read holds the parser. An engine with no such
//! rule, a file that cannot be read, or a set of files none of which holds the parser text says
//! nothing: only an option missing from files that do hold the parser is unknown to the engine.
//! Start at [`unknown_option`].

use super::rules::{library_paths, program_path, stream_find};
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::features::Detect;
use crate::config::BackendRuntime;
use std::fs::File;
use std::path::PathBuf;

/// The files the engine's option names are in and the text that proves a file holds its parser,
/// from its first program rule whose needle is an option.
fn option_files(
    spec: &EngineSpec,
    runtime: &BackendRuntime,
) -> Option<(Vec<PathBuf>, &'static str)> {
    let (libraries, parser) = spec.features.iter().find_map(|decl| match decl.detect {
        Detect::ProgramContains {
            libraries,
            needle,
            parser,
        } if needle.starts_with("--") => Some((libraries, parser)),
        _ => None,
    })?;
    let program = program_path(runtime)?;
    let mut files = vec![program];
    files.extend(
        library_paths(runtime, libraries)
            .into_iter()
            .filter(|path| path.is_file()),
    );
    Some((files, parser))
}

/// The long options `args` name (`--threads`, `--flag=value` read as `--flag`), each once.
fn long_options(args: &[String]) -> Vec<&str> {
    let mut options: Vec<&str> = Vec::new();
    for arg in args {
        let Some(name) = arg
            .strip_prefix("--")
            .map(|_| arg.split('=').next().unwrap_or(arg))
        else {
            continue;
        };
        if name.len() > 2 && !options.contains(&name) {
            options.push(name);
        }
    }
    options
}

/// The first long option of `args` that the engine's parser does not have, when its files can
/// say so; `None` when every option is there or the files cannot tell.
pub(crate) fn unknown_option(
    spec: &EngineSpec,
    runtime: &BackendRuntime,
    args: &[String],
) -> Option<String> {
    let options = long_options(args);
    if options.is_empty() {
        return None;
    }
    let (files, parser) = option_files(spec, runtime)?;
    let mut needles: Vec<&[u8]> = vec![parser.as_bytes()];
    needles.extend(options.iter().map(|option| option.as_bytes()));
    let mut found = vec![false; needles.len()];
    for path in files {
        // A file that cannot be read leaves the answer unknown: a part of the parser may be in it.
        let mut file = File::open(&path).ok()?;
        let hits = stream_find(&mut file, &needles).ok()?;
        for (seen, hit) in found.iter_mut().zip(hits) {
            *seen |= hit;
        }
    }
    let parsed = found.first().copied().unwrap_or(false);
    if !parsed {
        return None;
    }
    options
        .iter()
        .zip(found.iter().skip(1))
        .find(|(_, seen)| !**seen)
        .map(|(option, _)| (*option).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use crate::config::BackendProgramOrigin;
    use crate::testkit::TempDir;

    fn runtime(dir: &TempDir, program: &[u8]) -> BackendRuntime {
        let path = dir.write("bin/llama-server", program);
        BackendRuntime {
            kind: BackendKind::LlamaCpp,
            program: path,
            runtime_dir: None,
            program_origin: BackendProgramOrigin::Declared,
        }
    }

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn an_option_the_parser_does_not_have_is_named() {
        let dir = TempDir::new("engine-options");
        let program = b"\0--ctx-size\0--threads\0--port\0usage: llama-server\0";
        let runtime = runtime(&dir, program);
        let spec = BackendKind::LlamaCpp.spec();
        assert_eq!(
            unknown_option(spec, &runtime, &args(&["--gibts-nicht", "5"])),
            Some("--gibts-nicht".into())
        );
        assert_eq!(
            unknown_option(spec, &runtime, &args(&["--threads=6", "-ngl", "99"])),
            None
        );
    }

    #[test]
    fn files_that_do_not_hold_the_parser_say_nothing() {
        let dir = TempDir::new("engine-options-unknown");
        let runtime = runtime(&dir, b"a launcher with no option names");
        let spec = BackendKind::LlamaCpp.spec();
        assert_eq!(
            unknown_option(spec, &runtime, &args(&["--gibts-nicht", "5"])),
            None
        );
        // An engine without an option rule says nothing either.
        assert_eq!(
            unknown_option(
                BackendKind::Vllm.spec(),
                &runtime,
                &args(&["--gibts-nicht"])
            ),
            None
        );
    }
}
