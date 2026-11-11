//! What an engine needs on the machine to build a kernel its prebuilt cache lacks, as data.
//!
//! An engine with such a fallback names its tools here and `capabilities().kernel_jit` points at
//! the table; `launcher::kernel_jit` looks the tools up. FreeToken is the only one so far. Its
//! Windows list is what the 0.2.2 runtime was seen to search: `nvcc` through `CUDA_HOME`,
//! `CUDA_PATH`, `PATH` or the default toolkit folder; the MSVC host compiler `cl` through
//! `VsDevCmd.bat`, which `vswhere.exe` locates; `ninja` on `PATH`. The tools of other platforms
//! are not established, so their list is empty and nothing is said about them.

/// One tool of the build chain and the places it may come from.
#[derive(Debug, PartialEq, Eq)]
pub struct JitTool {
    /// How the tool is named to the owner.
    pub label: &'static str,
    /// The program name, without the platform's executable suffix.
    pub program: &'static str,
    /// Variables naming an install root whose `bin` folder holds the program.
    pub home_vars: &'static [&'static str],
    /// A variable and a folder under it whose versioned subfolders each hold a `bin` folder.
    pub install_parent: Option<(&'static str, &'static str)>,
    /// Variables that, when set, name the program themselves; their value is not checked.
    pub program_vars: &'static [&'static str],
    /// A variable and a file under it. When the file exists, a launcher the check does not run
    /// may supply the tool, so its absence from the other places proves nothing.
    pub launcher: Option<(&'static str, &'static str)>,
}

/// The tools a kernel build needs; empty where they are not established.
#[derive(Debug, PartialEq, Eq)]
pub struct KernelJit {
    pub tools: &'static [JitTool],
}

const VSWHERE: Option<(&str, &str)> = Some((
    "ProgramFiles(x86)",
    r"Microsoft Visual Studio\Installer\vswhere.exe",
));

const FREETOKEN_WINDOWS_TOOLS: [JitTool; 3] = [
    JitTool {
        label: "nvcc (CUDA Toolkit)",
        program: "nvcc",
        home_vars: &["CUDA_HOME", "CUDA_PATH"],
        install_parent: Some(("ProgramFiles", r"NVIDIA GPU Computing Toolkit\CUDA")),
        program_vars: &[],
        launcher: None,
    },
    JitTool {
        label: "cl (C++ build tools)",
        program: "cl",
        home_vars: &[],
        install_parent: None,
        program_vars: &["CXX", "CC"],
        launcher: VSWHERE,
    },
    JitTool {
        label: "ninja",
        program: "ninja",
        home_vars: &[],
        install_parent: None,
        program_vars: &[],
        launcher: VSWHERE,
    },
];

pub(super) const FREETOKEN_JIT: KernelJit = KernelJit {
    tools: if cfg!(windows) {
        &FREETOKEN_WINDOWS_TOOLS
    } else {
        &[]
    },
};
