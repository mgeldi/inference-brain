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
    /// What to install so the engine can build a kernel itself, in the words of a refusal.
    pub install_hint: &'static str,
    /// The environment variable that turns the build off; the engine then runs prebuilt kernels
    /// only.
    pub disable_env: &'static str,
    /// Which kernels a model needs and where the engine ships them; `None` where that is not
    /// established.
    pub cache: Option<&'static KernelCache>,
}

/// The prebuilt kernels and their naming rule for the listed engine versions.
/// Other versions have unknown requirements.
#[derive(Debug, PartialEq, Eq)]
pub struct KernelCache {
    /// The folder of the Python packages, relative to the folder of the engine's program.
    pub site_packages: &'static str,
    /// Metadata folders of versions that use these same kernel names.
    pub pins: &'static [&'static str],
    /// The folder of `site_packages` that holds one folder per prebuilt kernel.
    pub dir: &'static str,
    /// The `architectures[0]` of a model `kernels` is confirmed for (dense, one KV group).
    pub architectures: &'static [&'static str],
    /// The `torch_dtype` values of 2 bytes per element, which the rule assumes.
    pub dtypes: &'static [&'static str],
    pub kernels: &'static [KernelFamily],
    /// Variables that replace or turn off the packaged cache: when one is set, which kernels are
    /// there is unknown.
    pub replaced_by: &'static [&'static str],
    /// Options that change the width of a row (dtype, tensor parallelism); the rule assumes the
    /// defaults, so a launch that states one is unknown.
    pub width_options: &'static [&'static str],
}

/// The model-dependent kernels, each a closed formula of the model's `config.json` as the engine
/// derives it (`freetoken/kernel/aot_models.py`, `index.py`); not a rule language.
#[derive(Debug, PartialEq, Eq)]
pub enum KernelFamily {
    /// The embedding lookup: a row of `hidden_size` values of 2 bytes, split 4, 2 or 1 ways.
    Index,
    /// The KV store: a row of `num_key_value_heads * head_dim` values of 2 bytes.
    Store,
}

impl KernelFamily {
    /// The name of the kernel `config` needs; `None` when a key it reads is not there.
    pub fn name(&self, config: &serde_json::Value) -> Option<String> {
        let number = |key: &str| config.get(key)?.as_u64();
        match self {
            Self::Index => {
                let row = number("hidden_size")?.checked_mul(2)?;
                let splits = [(2048, 4), (1024, 2)]
                    .into_iter()
                    .find_map(|(unit, splits)| (row % unit == 0).then_some(splits))
                    .unwrap_or(1);
                Some(format!("freetoken__index_{row}_{splits}_128_1_false"))
            }
            Self::Store => {
                let row = number("num_key_value_heads")?
                    .checked_mul(number("head_dim")?)?
                    .checked_mul(2)?;
                Some(format!("freetoken__store_{row}_128_1_false"))
            }
        }
    }
}

const FREETOKEN_CACHE: KernelCache = KernelCache {
    site_packages: "Lib/site-packages",
    pins: &[
        "freetoken-0.2.5+g8a920adc1.dist-info",
        "freetoken-0.2.4+g86eea7515.dist-info",
        "freetoken-0.2.3+g5d1655d72.dist-info",
        "freetoken-0.2.2+g9866a699f.dist-info",
    ],
    dir: "freetoken_kernel_cache/jit_cache",
    architectures: &[
        "LlamaForCausalLM",
        "MistralForCausalLM",
        "Qwen2ForCausalLM",
        "Qwen3ForCausalLM",
    ],
    dtypes: &["bfloat16", "float16"],
    kernels: &[KernelFamily::Index, KernelFamily::Store],
    replaced_by: &[
        "FREETOKEN_KERNEL_CACHE_DIR",
        "FREETOKEN_DISABLE_KERNEL_CACHE",
    ],
    width_options: &["--dtype", "--tensor-parallel-size", "--tp-size"],
};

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
    install_hint: "the CUDA Toolkit 13 with the MSVC build tools and ninja",
    disable_env: "FREETOKEN_DISABLE_JIT",
    // Only the Windows layout of the cache is established.
    cache: if cfg!(windows) {
        Some(&FREETOKEN_CACHE)
    } else {
        None
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_is_the_version_the_installer_locks() {
        let version = FREETOKEN_CACHE.pins[0].trim_start_matches("freetoken-");
        let version = version.trim_end_matches(".dist-info");
        let locks = include_str!("../product/recipes/python_lock_data.rs");
        assert!(locks.contains(&format!("requirement: \"freetoken=={version}\"")));
    }
}
