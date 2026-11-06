//! Making the scripts of a staged Python environment survive the move to the folder it is kept in.
//!
//! An environment is built in the staging folder and moved into place when it is complete. pip
//! writes every console script (`bin/vllm`, `bin/ft`, and its own `bin/pip`) with the path of the
//! interpreter it ran under in the first line, so after the move the script names a folder that is
//! gone and the system says "bad interpreter". `venv` itself does not mind the move: the interpreter
//! finds its environment from the path it is started by (`pyvenv.cfg` beside `bin/`).
//!
//! [`make_relocatable`] rewrites the first line of each such script to the form `uv venv
//! --relocatable` writes: a `/bin/sh` header that starts the `python` beside the script, whichever
//! folder the environment is in. It touches nothing but the scripts of `bin/` that name an
//! interpreter of the staged environment (`python`, `python3`, `python3.12`: pip's own scripts name
//! `python3`), and it keeps their mode; a script for another interpreter, a binary and a link are
//! left as they are.
//!
//! pip writes the interpreter in three ways, all handled: `#!<path>`; and, for a path of more than
//! 127 bytes (the limit of a shebang line) or with a space, a `/bin/sh` form whose second line names
//! the path in double quotes when it has a space and bare when it has not. A staging folder under a
//! long data root (a models drive under `/run/media/<user>/...`) gets the bare one.
//!
//! Start at [`make_relocatable`].
use super::ArchiveError;
use std::path::Path;

/// The header that starts the `python` beside the script. In `sh` it is a command; to Python it is
/// a string that is never used, so the rest of the file runs as the script it was.
const HEADER: &str = "#!/bin/sh\n'''exec' \"$(dirname -- \"$(realpath -- \"$0\")\")\"/'python' \"$0\" \"$@\"\n' '''\n";

/// The second line of pip's `/bin/sh` form begins like this, and ends with [`EXEC_END`]; between
/// them is the interpreter.
const EXEC_START: &str = "'''exec' ";
const EXEC_END: &str = " \"$0\" \"$@\"";
/// The third line of that form.
const EXEC_CLOSE: &str = "' '''";

/// The longest script that is rewritten: a console script is a few lines.
const MAX_SCRIPT_BYTES: u64 = 1024 * 1024;

/// Rewrites the scripts of `stage/bin` that name one of its interpreters, and returns how many.
pub(super) fn make_relocatable(stage: &Path) -> Result<usize, ArchiveError> {
    let bin = stage.join("bin");
    let folder = bin.to_string_lossy().into_owned();
    let mut rewritten = 0;
    for entry in std::fs::read_dir(&bin)? {
        let path = entry?.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if !metadata.is_file() || metadata.len() > MAX_SCRIPT_BYTES {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            // not text, so not a script
            continue;
        };
        if let Some(script) = relocated(&text, &folder) {
            // the staged environment is scratch until it is published; a rewrite in place keeps the mode
            std::fs::write(&path, script)?;
            rewritten += 1;
        }
    }
    Ok(rewritten)
}

/// Whether `interpreter` is `<folder>/python`, `<folder>/python3` or `<folder>/python3.12`: a path
/// of the staged environment that the move takes away.
fn is_staged_python(interpreter: &str, folder: &str) -> bool {
    interpreter
        .strip_prefix(folder)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|name| name.strip_prefix("python"))
        .is_some_and(|version| version.chars().all(|ch| ch.is_ascii_digit() || ch == '.'))
}

/// `script` started by the `python` beside it, when its first line names an interpreter of `folder`
/// (`#!<interpreter>`, or pip's `/bin/sh` form, see the module header); `None` for any other text.
fn relocated(script: &str, folder: &str) -> Option<String> {
    let (first, rest) = script.split_once('\n')?;
    if first
        .strip_prefix("#!")
        .is_some_and(|interpreter| is_staged_python(interpreter, folder))
    {
        return Some(format!("{HEADER}{rest}"));
    }
    let mut lines = script.splitn(4, '\n');
    let (first, second, third, rest) = (lines.next()?, lines.next()?, lines.next()?, lines.next()?);
    let named = second.strip_prefix(EXEC_START)?.strip_suffix(EXEC_END)?;
    let interpreter = named
        .strip_prefix('"')
        .and_then(|quoted| quoted.strip_suffix('"'))
        .unwrap_or(named);
    (first == "#!/bin/sh" && third == EXEC_CLOSE && is_staged_python(interpreter, folder))
        .then(|| format!("{HEADER}{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = "/data/staging/vllm-0.29.0-7/bin";
    const BODY: &str = "# -*- coding: utf-8 -*-\nimport sys\n";

    /// pip's `/bin/sh` form around `interpreter`, as distlib writes it.
    fn sh_form(interpreter: &str) -> String {
        format!("#!/bin/sh\n{EXEC_START}{interpreter}{EXEC_END}\n{EXEC_CLOSE}\n{BODY}")
    }

    #[test]
    fn a_script_that_names_the_staged_interpreter_is_started_by_the_python_beside_it() {
        let found = relocated(&format!("#!{FOLDER}/python\n{BODY}"), FOLDER).unwrap();
        assert_eq!(found, format!("{HEADER}{BODY}"));
        assert!(!found.contains("staging"), "{found}");
    }

    #[test]
    fn the_scripts_of_pip_itself_name_python3_and_are_rewritten_too() {
        for name in ["python", "python3", "python3.12"] {
            let found = relocated(&format!("#!{FOLDER}/{name}\n{BODY}"), FOLDER);
            assert_eq!(found, Some(format!("{HEADER}{BODY}")), "{name}");
        }
    }

    #[test]
    fn the_form_pip_writes_for_a_spaced_path_quotes_the_interpreter_and_is_replaced() {
        let folder = "/data/my models/staging/vllm-7/bin";
        let found = relocated(&sh_form(&format!("\"{folder}/python\"")), folder);
        assert_eq!(found, Some(format!("{HEADER}{BODY}")));
    }

    #[test]
    fn the_form_pip_writes_for_a_path_over_127_bytes_has_no_quotes_and_is_replaced() {
        // distlib quotes the interpreter only when its path has a space; a long path has none.
        let folder = format!(
            "/run/media/user/{}/staging/vllm-0.29.0-7/bin",
            "a-long-folder/".repeat(10)
        );
        assert!(folder.len() > 127);
        let found = relocated(&sh_form(&format!("{folder}/python")), &folder).unwrap();
        assert!(!found.contains("a-long-folder"), "{found}");
        assert_eq!(found, format!("{HEADER}{BODY}"));
    }

    #[test]
    fn any_other_script_is_left_alone() {
        for script in [
            "#!/usr/bin/env python3\nimport sys\n".to_owned(),
            "#!/data/staging/other/bin/python\nimport sys\n".to_owned(),
            format!("#!{FOLDER}/pythonista\nimport sys\n"),
            format!("#!{FOLDER}/vllm\nimport sys\n"),
            "#!/bin/sh\nexec ls\n".to_owned(),
            sh_form("/data/staging/other/bin/python"),
            sh_form(&format!("{FOLDER}/vllm")),
            "import sys\n".to_owned(),
            String::new(),
            format!("#!{FOLDER}/python"),
        ] {
            assert_eq!(relocated(&script, FOLDER), None, "{script:?}");
        }
    }
}
