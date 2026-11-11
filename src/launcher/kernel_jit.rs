//! The kernel-build precondition of an engine (`capabilities().kernel_jit`): which of its tools
//! this machine lacks, and the doctor's note about it.
//!
//! The lookup reads paths and the environment and starts nothing. A tool whose place cannot be
//! ruled out (a variable names it, or a launcher the check does not run may supply it) is
//! unknown, and an unknown tool is never reported as missing. The note is information: models
//! whose kernels are prebuilt start without the tools.

use crate::backend_kind::BackendKind;
use crate::backend_kind::kernel_jit::{JitTool, KernelJit};
use crate::platform::exec::{find_executable_on_path, is_executable_file};
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

/// The labels of the tools of `need` that are certainly not on this machine.
pub(crate) fn missing_tools(
    need: &KernelJit,
    var: &impl Fn(&str) -> Option<OsString>,
) -> Vec<&'static str> {
    need.tools
        .iter()
        .filter(|tool| is_absent(tool, var))
        .map(|tool| tool.label)
        .collect()
}

fn is_absent(tool: &JitTool, var: &impl Fn(&str) -> Option<OsString>) -> bool {
    let set = |name: &&str| var(name).is_some_and(|value| !value.is_empty());
    let file = format!("{}{}", tool.program, std::env::consts::EXE_SUFFIX);
    let homes = tool
        .home_vars
        .iter()
        .filter_map(|name| var(name))
        .map(|home| PathBuf::from(home).join("bin"));
    let installed = tool.install_parent.iter().flat_map(|(name, folder)| {
        let parent = var(name).map(|root| PathBuf::from(root).join(folder));
        let versions = parent.and_then(|parent| std::fs::read_dir(parent).ok());
        versions
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|version| version.path().join("bin"))
    });
    let found = homes
        .chain(installed)
        .any(|directory| is_executable_file(&directory.join(&file)))
        || find_executable_on_path(OsStr::new(&file), var("PATH").as_deref()).is_some();
    let launcher = tool.launcher.is_some_and(|(name, path)| {
        var(name).is_some_and(|root| PathBuf::from(root).join(path).exists())
    });
    !(found || launcher || tool.program_vars.iter().any(set))
}

/// The doctor's note when `kind` has a kernel build fallback and tools of it are missing.
pub(crate) fn note(kind: BackendKind, var: &impl Fn(&str) -> Option<OsString>) -> Option<String> {
    let missing = missing_tools(kind.capabilities().kernel_jit?, var);
    (!missing.is_empty()).then(|| {
        format!(
            "{}: a kernel its prebuilt cache lacks is built with tools not found on this \
             machine ({}). Models whose kernels are prebuilt start without them; any other \
             model needs them to start",
            kind.as_str(),
            missing.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;
    use std::collections::HashMap;
    use std::path::Path;

    fn tool_file(root: &Path, relative: &str, program: &str) {
        let directory = root.join(relative);
        std::fs::create_dir_all(&directory).unwrap();
        let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
        std::fs::write(directory.join(file), b"").unwrap();
    }

    const NEED: KernelJit = KernelJit {
        tools: &[
            JitTool {
                label: "nvcc",
                program: "nvcc",
                home_vars: &["CUDA_HOME"],
                install_parent: Some(("Root", "cuda")),
                program_vars: &[],
                launcher: None,
            },
            JitTool {
                label: "cl",
                program: "cl",
                home_vars: &[],
                install_parent: None,
                program_vars: &["CXX"],
                launcher: Some(("Root", "vswhere")),
            },
        ],
    };

    fn missing(env: &[(&str, &OsStr)]) -> Vec<&'static str> {
        let env: HashMap<_, _> = env.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
        missing_tools(&NEED, &|name| env.get(name).cloned())
    }

    #[test]
    fn nothing_found_reports_every_tool() {
        assert_eq!(missing(&[]), ["nvcc", "cl"]);
    }

    #[test]
    fn a_home_a_default_folder_or_path_finds_nvcc() {
        let root = TempDir::new("kernel-jit");
        tool_file(root.path(), "home/bin", "nvcc");
        let home = root.path().join("home");
        assert_eq!(missing(&[("CUDA_HOME", home.as_os_str())]), ["cl"]);
        let bin = home.join("bin");
        assert_eq!(missing(&[("PATH", bin.as_os_str())]), ["cl"]);
        tool_file(root.path(), "cuda/v13.0/bin", "nvcc");
        assert_eq!(missing(&[("Root", root.path().as_os_str())]), ["cl"]);
    }

    #[test]
    fn a_complete_toolchain_reports_nothing() {
        let root = TempDir::new("kernel-jit");
        tool_file(root.path(), "bin", "nvcc");
        tool_file(root.path(), "bin", "cl");
        let bin = root.path().join("bin");
        assert!(missing(&[("PATH", bin.as_os_str())]).is_empty());
    }

    #[test]
    fn a_tool_that_may_come_from_elsewhere_is_unknown_not_missing() {
        let root = TempDir::new("kernel-jit");
        assert_eq!(missing(&[("CXX", OsStr::new("cl"))]), ["nvcc"]);
        std::fs::write(root.path().join("vswhere"), b"").unwrap();
        assert_eq!(missing(&[("Root", root.path().as_os_str())]), ["nvcc"]);
    }

    #[test]
    fn only_an_engine_with_a_fallback_has_a_note() {
        let nothing = |_: &str| None;
        assert_eq!(note(BackendKind::LlamaCpp, &nothing), None);
        let text = note(BackendKind::FreeToken, &nothing);
        // The tools of the other platforms are not established: nothing is said there.
        assert_eq!(text.is_some(), cfg!(windows), "{text:?}");
    }
}
