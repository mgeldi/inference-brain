//! Basalt's install recipes for Linux x86-64 and Windows x64: the release archive, the Python its
//! server runs under and the CUDA 13 runtime libraries. The runtime, with no model.
//!
//! Release `v0.11.0` of `jesdga95/basalt` attaches `basalt-v0.11.0-linux-x64.tar.gz` and
//! `basalt-v0.11.0-windows-x64.zip` (`docs/platforms.md`, "Release archives"): `bin/` (`basalt`,
//! `basalt-bench`, `basalt-device`, `basalt-vision`), `serve/`, `tools/`, `data/`, `pyproject.toml` and
//! `uv.lock`, under a top folder of the archive's own name (`cd basalt-vX.Y.Z-linux-x64`
//! after `tar xzf`, so the part is unpacked with one component stripped, at the runtime root).
//! The same page states what the archive does *not* hold, and this recipe installs each of the
//! three things it names:
//!
//! - **"An NVIDIA driver of the R580 branch or newer. The archives are built with CUDA 13.0.2,
//!   whose Linux minimum is 580.95.05"**, and `Linux x64 and Windows x64, NVIDIA Blackwell
//!   (sm_120)`: the card rule of both plans, a compute capability of exactly 12.0 and a driver of
//!   the R580 branch (the Linux floor to the patch the page states). A PC without such a card is
//!   refused before a byte is fetched; `docs/configuration/gpus.md` is blunt about what the engine
//!   does otherwise ("a card that is not Blackwell stops the start with an error").
//! - **"The CUDA 13 runtime libraries (cudart, cuBLAS) on the library path (`PATH` on Windows)"**:
//!   the plan brings them on both systems, from NVIDIA's own pinned packages, and asks nothing of
//!   the PC. On Windows the recipe puts the DLLs app-local beside `bin/basalt.exe`, which is how the
//!   llama.cpp CUDA 13 Windows plan gives its server `cudart64_13.dll`, `cublas64_13.dll` and
//!   `cublasLt64_13.dll`, and how the Edge0 and PolyStrata plans put cuBLAS beside their engine;
//!   Windows finds a DLL beside the program first, so the archive needs no `PATH`. On Linux the
//!   same three libraries come out of the two PyPI wheels of the CUDA 13.5 runtime
//!   ([`CUDA_RUNTIME_WHEEL`] and [`CUBLAS_WHEEL`], the wheels Edge0's Windows plan already uses),
//!   unpacked into `cuda/` beside `bin/`; `bin/basalt` asks for them by `RUNPATH
//!   /usr/local/cuda-13.0/targets/x86_64-linux/lib`, which the launch's `LD_LIBRARY_PATH` is
//!   searched before (`backends::basalt::library_path`). Nothing is copied into a system directory.
//! - **"Python 3.10+ with the requirements in a `.venv` at the archive's top directory, which
//!   `bin/basalt serve` uses when it is there"**: the interpreter comes from a pinned archive, the
//!   way the Strata recipe carries its own CPython (`strata::linux_python_part`,
//!   `strata::windows_python_part`), unpacked at the runtime root as `python/`. The launcher names
//!   it to the server with `--python` (see `backends::basalt`), because the folder this product
//!   stages is not named `.venv`. The Control bundle holds every package the server names but one:
//!   [`PYPDF_WHEEL`], the pin of the makers' `pyproject.toml`, is unpacked into the interpreter's
//!   `site-packages` (without it the server answers "this server cannot read PDF documents").
//!   `basalt serve` refuses to start when a package is not at the version its `uv.lock` pins, so
//!   the plan's check ([`SERVER_CHECK`]) compares the two: a release that pins other versions than
//!   the bundle holds is refused at the install, and the engine that runs stays.
//!
//! Nothing here downloads a model, starts one or needs a compiler. `bin/basalt --help` is the
//! engine's documented way to its flags (`docs/running.md`, "Diagnostic flags: `bin/basalt
//! --help`"); no doc line states what it exits with, so the checks run the Python layer only and
//! the file list proves the rest of the tree. `data/profiles` is on the list because the engine
//! "refuses to start without its expert profiles" and wants `data/` beside `bin/`
//! (`docs/changelog/0.3.2.md`).
//!
//! Start at [`linux_plan`] and [`windows_plan`]. Pure: they read the inventory they are given.

use super::notes::{BASELINE_LINUX, BASELINE_PYTHON, BASELINE_WINDOWS};
use super::windows_optional::{Release, Zip, total_bytes};
use super::{PcFacts, RecipeError, basalt_hardware, llama_url, strata};
use crate::product::types::{
    ArchiveFormat, ArchivePart, InstallPlan, InstallSource, ProductPlatform, ReleaseFile,
    ValidationCheck,
};
use std::path::PathBuf;

/// The repository Basalt publishes its releases in.
const REPOSITORY: &str = "jesdga95/basalt";

/// The release the recipe installs, by its tag. The archives' names carry it.
pub(super) const VERSION: &str = "0.11.0";

/// The Linux release archive: `bin/`, `serve/`, `tools/`, `data/`, `pyproject.toml` and `uv.lock`.
const RELEASE_LINUX: Release = Release {
    name: "basalt-v0.11.0-linux-x64.tar.gz",
    tag: "v0.11.0",
    sha256: "393250d0c20e77e64867fb1edc11b9703d5d31d4ea129343b500070515854fdc",
    bytes: 111_094_181,
};

/// The Windows release archive, the same tree.
const RELEASE_WINDOWS: Release = Release {
    name: "basalt-v0.11.0-windows-x64.zip",
    tag: "v0.11.0",
    sha256: "9858b53058cb57808cb44b49049cc90360767dee3efe430eceeefa06fdb1db65",
    bytes: 106_434_979,
};

/// Where the release archive of a Basalt build is served from: the one home of that address, asked
/// for by the release and the file's name. Nothing builds a Basalt download address any other way,
/// so a plan never points at a host the recipe did not choose.
fn release_url(tag: &str, name: &str) -> String {
    format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{name}")
}

/// The release archive of a Basalt build, as a part of a plan: the file of the release and the
/// tree of it the plan unpacks.
fn release_part(file: &ReleaseFile, format: ArchiveFormat) -> ArchivePart {
    ArchivePart {
        url: release_url(&file.tag, &file.name),
        sha256: file.sha256.clone(),
        bytes: file.bytes,
        format,
        dest: PathBuf::from(""),
        strip_components: 1,
        include: RELEASE_INCLUDE.iter().map(PathBuf::from).collect(),
        exclude: Vec::new(),
    }
}

/// The CUDA 13.5 runtime DLLs, the same pinned file the llama.cpp CUDA 13 Windows build puts
/// beside its server (`recipes::WINDOWS_CUDA_DLLS`): `cudart64_13.dll`, `cublas64_13.dll` and
/// `cublasLt64_13.dll`, flat at the root of the archive, unpacked here beside `bin/basalt.exe`.
fn cuda_dll_part() -> ArchivePart {
    ArchivePart {
        url: llama_url(super::LLAMA_RELEASE, super::WINDOWS_CUDA_DLLS.name),
        sha256: super::WINDOWS_CUDA_DLLS.sha256.to_string(),
        bytes: Some(super::WINDOWS_CUDA_DLLS.bytes),
        format: ArchiveFormat::Zip,
        dest: PathBuf::from("bin"),
        strip_components: 0,
        include: CUDA_DLL_NAMES.iter().map(PathBuf::from).collect(),
        exclude: Vec::new(),
    }
}

const CUDA_DLL_NAMES: [&str; 3] = ["cudart64_13.dll", "cublas64_13.dll", "cublasLt64_13.dll"];

/// NVIDIA's CUDA 13.5 runtime wheel: `libcudart.so.13` inside it. The same package family
/// `windows_optional::CUBLAS` and `edge0::CUBLAS` already download for Windows.
const CUDA_RUNTIME_WHEEL: Zip = Zip {
    url: "https://files.pythonhosted.org/packages/0b/7c/14b8f5518f8951e9dca57ea80f44f8ea8bcc8671812e6cc38009f3205e57/nvidia_cuda_runtime-13.5.37-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
    sha256: "df2b79a8852f10d1fef8c848489c49eebb5754051bf870202a862831412b179d",
    bytes: 2_504_024,
};

/// NVIDIA's cuBLAS 13.5 wheel: `libcublas.so.13` and `libcublasLt.so.13` inside it.
const CUBLAS_WHEEL: Zip = Zip {
    url: "https://files.pythonhosted.org/packages/ce/0d/cc77458e8fb0634597e3994650c2853ee785f2fc61bf370bbb304021cca1/nvidia_cublas-13.5.1.27-py3-none-manylinux_2_27_x86_64.whl",
    sha256: "db3a1f0c8bc24945a4d195ba199d83f27e650ffdfc0c32e6b8362c314f14d553",
    bytes: 407_748_877,
};

/// `pypdf` 7.0.1, the PDF reader of the makers' pinned `pyproject.toml`. A pure-Python wheel.
const PYPDF_WHEEL: Zip = Zip {
    url: "https://files.pythonhosted.org/packages/d5/a9/ae11deef21eaac5113f8c3848da1c42423b7abeca0abc349bfec7abf4c4e/pypdf-7.0.1-py3-none-any.whl",
    sha256: "6131b764b046282357037309e7ef2a1b7679d4a5c53eed3db2bfbf7c673ddc2b",
    bytes: 416_136,
};

/// The three libraries `bin/basalt` is linked against, by the wheel that holds them. Nothing else
/// of either wheel is unpacked: a wheel is a zip of a Python package too, and the Python half of
/// these two has no use here.
const CUDA_LIBRARIES: [&str; 1] = ["libcudart.so.13"];
const CUBLAS_LIBRARIES: [&str; 2] = ["libcublas.so.13", "libcublasLt.so.13"];

/// How deep the wheels keep their libraries: `nvidia/cu13/lib/`, so three components in front of
/// each name, which the part strips.
const WHEEL_LIBRARY_DEPTH: usize = 3;

/// The wheel folder of `site-packages`, of the interpreter the plan stages: the CPython 3.12 of
/// the Strata Control bundle, whose packages sit in `python/lib/python3.12/site-packages` on Linux
/// and `python/Lib/site-packages` on Windows (the layout `product::engine_version::files` reads).
fn site_packages(platform: &ProductPlatform) -> &'static str {
    if *platform == ProductPlatform::Windows {
        "python/Lib/site-packages"
    } else {
        "python/lib/python3.12/site-packages"
    }
}

/// `pypdf` and its own record of the pinned version, unpacked into the staged interpreter's
/// `site-packages`, which is the folder its `-I -c "import pypdf"` finds them in.
fn pypdf_part(platform: &ProductPlatform) -> ArchivePart {
    PYPDF_WHEEL.part(
        site_packages(platform),
        0,
        &["pypdf", "pypdf-7.0.1.dist-info"],
    )
}

/// The first file of the `pypdf` package, named as a required file of the runtime: the plan is
/// complete only when the PDF reader is where the interpreter looks for it.
fn pypdf_required_file(platform: &ProductPlatform) -> String {
    format!("{}/pypdf/__init__.py", site_packages(platform))
}

/// The two wheels' parts: the three CUDA 13 libraries, all of them into the one `cuda/` folder of
/// the runtime, which the launch puts on the loader's path.
fn cuda_library_parts() -> [ArchivePart; 2] {
    [
        CUDA_RUNTIME_WHEEL.part(
            crate::backends::basalt::CUDA_LIBRARIES_FOLDER,
            WHEEL_LIBRARY_DEPTH,
            &CUDA_LIBRARIES,
        ),
        CUBLAS_WHEEL.part(
            crate::backends::basalt::CUDA_LIBRARIES_FOLDER,
            WHEEL_LIBRARY_DEPTH,
            &CUBLAS_LIBRARIES,
        ),
    ]
}

/// The tree of the release, without the archive's own top folder.
const RELEASE_INCLUDE: [&str; 6] = ["bin", "serve", "tools", "data", "pyproject.toml", "uv.lock"];

/// Routing profiles the shipped Basalt models load from the managed runtime: the Qwen4 pair
/// (40 layers, 256 experts; 48 layers, 512 experts), Hy4-flash, Inkling 2 Mini, Gemma 4,
/// ERNIE 5.5 Flash, DeepSeek V4.1 Flash with its DSpark drafter, and Mistral 5 Nano
/// (72 layers, 512 experts).
const EXPERT_PROFILES: [&str; 9] = [
    "data/profiles/qwen4exp-40x256.prof",
    "data/profiles/qwen4exp-48x512.prof",
    "data/profiles/hy4flash-42x512.prof",
    "data/profiles/inkling2-24x128.prof",
    "data/profiles/gemma4-30x128.prof",
    "data/profiles/ernie55-43x512.prof",
    "data/profiles/deepseek41-40x384.prof",
    "data/profiles/deepseek41-dspark-3x128.prof",
    "data/profiles/mistral5-72x512.prof",
];

/// What the check of the install runs: the imports of the server's Python layer, then every direct
/// dependency of the project in the release's own `uv.lock` against the version the interpreter
/// holds, which is what `basalt serve` compares at each start (`serve/doctor.py`).
const SERVER_CHECK: &str = r"
import sys, tomllib
from importlib import metadata
from pathlib import Path

import numpy, jinja2, regex, yaml, psutil, PIL, pypdf

root = next(p for p in Path(sys.executable).parents if (p / 'uv.lock').is_file())
packages = tomllib.loads((root / 'uv.lock').read_text(encoding='utf-8')).get('package', [])
pins = {p['name']: p.get('version') for p in packages}
project = next((p for p in packages if p.get('source', {}).get('virtual') == '.'), {})
held = {d.metadata['Name'].lower().replace('_', '-'): d.version for d in metadata.distributions()}
wrong = [
    f'{name} {held.get(name)} (this release needs {pins.get(name)})'
    for name in (d['name'] for d in project.get('dependencies', []))
    if held.get(name) != pins.get(name)
]
sys.exit('Basalt would not start with ' + ', '.join(wrong) if wrong else 0)
";

/// The install plan for Basalt on Linux x86-64: the release archive, the Python that runs its
/// server and the CUDA 13 runtime libraries, all of it in the runtime's own folders.
pub(super) fn linux_plan(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    basalt_hardware::check(facts.hardware, basalt_hardware::LINUX_FLOOR)?;
    Ok(linux_plan_of(VERSION, &RELEASE_LINUX.file()))
}

/// The install plan for Basalt on Windows x64: the release archive, the CUDA 13 DLLs app-local
/// beside the program, and the Python that runs its server.
pub(super) fn windows_plan(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    basalt_hardware::check(facts.hardware, basalt_hardware::WINDOWS_FLOOR)?;
    Ok(windows_plan_of(VERSION, &RELEASE_WINDOWS.file()))
}

/// The install plan of a Basalt release the release feed found: the release archive of that
/// release, with the recipe's own Python, CUDA libraries and PDF reader.
///
/// What the card of the PC must be is not asked here: an offer exists only for an engine that is
/// installed on this PC, and the install it replaces met the rule.
pub(crate) fn release_plan(
    platform: &ProductPlatform,
    version: &str,
    file: &ReleaseFile,
) -> Result<InstallPlan, RecipeError> {
    match platform {
        ProductPlatform::Linux => Ok(linux_plan_of(version, file)),
        ProductPlatform::Windows => Ok(windows_plan_of(version, file)),
        ProductPlatform::Other => Err(RecipeError::NoInstaller {
            backend: "basalt",
            platform: platform.clone(),
        }),
    }
}

/// The plan of a Basalt build on Linux, with the release archive it installs.
fn linux_plan_of(version: &str, file: &ReleaseFile) -> InstallPlan {
    let mut parts = vec![release_part(file, ArchiveFormat::TarGz)];
    parts.extend(cuda_library_parts());
    parts.push(strata::linux_python_part(""));
    parts.push(pypdf_part(&ProductPlatform::Linux));
    let mut required = vec![
        "bin/basalt".to_owned(),
        "bin/basalt-vision".to_owned(),
        "pyproject.toml".to_owned(),
        "uv.lock".to_owned(),
        "serve/server.py".to_owned(),
        "tools/model_file.py".to_owned(),
        "python/bin/python3".to_owned(),
    ];
    required.extend(cuda_required_files());
    required.push(pypdf_required_file(&ProductPlatform::Linux));
    plan(Platform {
        platform: ProductPlatform::Linux,
        requirement: BASELINE_LINUX,
        parts,
        executable: "bin/basalt",
        required,
        python: "python/bin/python3",
        version: version.to_owned(),
    })
}

/// The plan of a Basalt build on Windows, with the release archive it installs.
fn windows_plan_of(version: &str, file: &ReleaseFile) -> InstallPlan {
    let mut parts = vec![release_part(file, ArchiveFormat::Zip), cuda_dll_part()];
    parts.push(strata::windows_python_part());
    parts.push(pypdf_part(&ProductPlatform::Windows));
    let mut required = vec![
        "bin/basalt.exe".to_owned(),
        "bin/basalt-vision.exe".to_owned(),
        "bin/cudart64_13.dll".to_owned(),
        "bin/cublas64_13.dll".to_owned(),
        "bin/cublasLt64_13.dll".to_owned(),
        "pyproject.toml".to_owned(),
        "uv.lock".to_owned(),
        "serve/server.py".to_owned(),
        "tools/model_file.py".to_owned(),
        "python/python.exe".to_owned(),
    ];
    required.push(pypdf_required_file(&ProductPlatform::Windows));
    plan(Platform {
        platform: ProductPlatform::Windows,
        requirement: BASELINE_WINDOWS,
        parts,
        executable: "bin/basalt.exe",
        required,
        python: "python/python.exe",
        version: version.to_owned(),
    })
}

/// The three CUDA 13 libraries as required files of the runtime, under the folder the launch names
/// to the loader.
fn cuda_required_files() -> Vec<String> {
    CUDA_LIBRARIES
        .iter()
        .chain(CUBLAS_LIBRARIES.iter())
        .map(|name| {
            format!(
                "{}/{}",
                crate::backends::basalt::CUDA_LIBRARIES_FOLDER,
                name
            )
        })
        .collect()
}

/// What a platform's plan is built from: the parts to unpack, the file the registration points at,
/// the files that prove the tree, the interpreter the check runs and the sentence that says what the
/// PC must have.
struct Platform<'a> {
    platform: ProductPlatform,
    requirement: &'static str,
    parts: Vec<ArchivePart>,
    executable: &'a str,
    required: Vec<String>,
    python: &'a str,
    /// The version of Basalt the plan installs: the pin, or the version a release names.
    version: String,
}

/// The plan both platforms share.
fn plan(desk: Platform<'_>) -> InstallPlan {
    let Platform {
        platform,
        requirement,
        parts,
        executable,
        required,
        python,
        version,
    } = desk;
    InstallPlan {
        id: "basalt".into(),
        backend: "basalt".into(),
        label: format!("Basalt {version} (CUDA 13)"),
        version,
        platform,
        architecture: "x86_64".into(),
        known_download_bytes: total_bytes(&parts),
        source: InstallSource::Archives {
            parts,
            executable: PathBuf::from(executable),
            required_files: required
                .into_iter()
                .map(PathBuf::from)
                .chain(EXPERT_PROFILES.map(PathBuf::from))
                .collect(),
            checks: vec![ValidationCheck {
                label: "the Python packages the Basalt server needs".into(),
                program: PathBuf::from(python),
                args: ["-B", "-I", "-c", SERVER_CHECK].map(String::from).to_vec(),
            }],
            system_requirements: Vec::new(),
        },
        validation_args: Vec::new(),
        requirements: vec![requirement.into(), BASELINE_PYTHON.into()],
        build: None,
        variant: None,
    }
}
