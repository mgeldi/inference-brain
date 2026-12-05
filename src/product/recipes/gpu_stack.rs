//! What the libraries of this PC offer a llama.cpp build for a graphics card: whether Vulkan can be
//! used (its loader, and a driver for the card's maker) and which CUDA runtimes are installed.
//! The hardware inventory says which cards there are; this says whether a build that drives them
//! would load its GPU backend (a build whose libraries are missing still starts, and runs on the
//! processor only). [`choose`](super::llama_build::choose) reads both.
//!
//! Start at [`GpuStack::read`]. On Linux it reads files only and never starts a program, and what it
//! reads has a bound: at most 64 KiB of a text file (the linker's conf, a driver manifest), 16 MiB
//! of the linker's cache, and the first five bytes of a library:
//!
//! - **the libraries** are looked up the way the dynamic linker looks them up: the files
//!   `LD_LIBRARY_PATH` names, then the file the binary cache of the linker (`/etc/ld.so.cache`)
//!   resolves the name to (the cache is what the linker asks; `/etc/ld.so.conf` is read only by
//!   `ldconfig`, which builds the cache, so a directory on the conf that has not reached the cache
//!   is not searched — the conf's directories stand in only when the cache is not there to read),
//!   then the system directories the linker searches. A library counts when the file the lookup
//!   ends at is a 64-bit ELF file of the exact name the build asks the linker for
//!   (`libvulkan.so.1`; `libcudart.so.12` together with `libcublas.so.12` for CUDA 12, the same for
//!   13): `lib32` directories sit on the linker's list on many systems, and a 32-bit library of the
//!   same name is none the 64-bit build can load. A CUDA runtime counts only whole, and only when
//!   both of its libraries state a version the build would load (the names the links end at);
//! - **the Vulkan drivers** are the manifests the Vulkan loader reads, in its order: the files
//!   `VK_ADD_DRIVER_FILES` names, the `vulkan/icd.d` of the person's config directory and of the
//!   directories `XDG_CONFIG_DIRS` names, `/etc/vulkan/icd.d`, `/usr/local/etc/vulkan/icd.d`, the
//!   `vulkan/icd.d` of the data directories and of the person's data directory; `VK_DRIVER_FILES`
//!   or `VK_ICD_FILENAMES` replace those places, as they do for the loader. A manifest counts when
//!   it parses and names a library, and belongs to the maker its file name says
//!   (`nvidia_icd.json`, `radeon_icd.x86_64.json`, `intel_icd.x86_64.json`).
//!
//! On Windows the Vulkan loader (`vulkan-1.dll`) is part of the graphics driver and its drivers are
//! registered outside the files, so only the loader is looked for. The managed CUDA build brings
//! its own DLLs. The tests drive [`GpuStack::scan`] with a [`Places`] below a directory of their own.

use super::ld_cache;
use crate::backend_kind::GpuVendor;
use crate::platform::fs::open_regular_within;
use serde::Deserialize;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The most bytes read of one file of the scan.
const READ_LIMIT: u64 = 64 * 1024;

/// The most directories one scan collects, and the most manifests it reads in one directory.
const MAX_ENTRIES: usize = 64;

/// How deep `include` lines of `ld.so.conf` are followed.
const MAX_INCLUDE_DEPTH: usize = 3;

/// The first five bytes of a 64-bit ELF file: the magic number and the class (`EI_CLASS`, 2).
const ELF_64: [u8; 5] = [0x7f, b'E', b'L', b'F', 2];

/// The CUDA runtimes a build exists for: for each, the major and the minor version the build
/// links against (the pinned release's: `b12977` builds CUDA 13 with 13.5).
pub(crate) const CUDA_BUILDS: [(u32, u32); 2] = [(12, 8), (13, 5)];

/// Whether the runtime of a major version a build links against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CudaRuntime {
    /// Both of its libraries state a version the build would load.
    Fits,
    /// The runtime is there, but older than the build links against, or states no version.
    Old,
}

/// Directories the dynamic linker searches without being told, below the root.
const SYSTEM_LIBRARY_DIRS: [&str; 6] = [
    "lib",
    "usr/lib",
    "lib64",
    "usr/lib64",
    "lib/x86_64-linux-gnu",
    "usr/lib/x86_64-linux-gnu",
];

/// What the libraries of this PC offer a build for a graphics card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GpuStack {
    /// The Vulkan loader is installed.
    pub(crate) vulkan_loader: bool,
    /// The makers Vulkan has a driver for.
    pub(crate) vulkan_drivers: Vec<GpuVendor>,
    /// The CUDA runtimes that are installed whole (`libcudart` and `libcublas` of the major), each
    /// with whether the versions their files state are new enough for the build.
    pub(crate) cuda_runtimes: Vec<(u32, CudaRuntime)>,
}

impl GpuStack {
    /// The stack of this PC.
    pub(crate) fn read() -> Self {
        if cfg!(windows) {
            Self::windows()
        } else {
            Self::scan(&Places::current())
        }
    }

    /// Windows: the loader ships with the graphics driver, which also registers the drivers.
    fn windows() -> Self {
        let loader = std::env::var_os("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32").join("vulkan-1.dll"))
            .is_some_and(|path| path.is_file());
        Self {
            vulkan_loader: loader,
            vulkan_drivers: if loader {
                vec![GpuVendor::Nvidia, GpuVendor::Amd, GpuVendor::Intel]
            } else {
                Vec::new()
            },
            cuda_runtimes: Vec::new(),
        }
    }

    /// The stack `places` describes.
    pub(crate) fn scan(places: &Places) -> Self {
        let cache = ld_cache::Cache::read(&places.root.join("etc/ld.so.cache"));
        let has = |name: &str| places.library_file(name, cache.as_ref()).is_some();
        Self {
            vulkan_loader: has("libvulkan.so.1"),
            vulkan_drivers: vulkan_drivers(&places.icd_locations()),
            cuda_runtimes: cuda_state(places, cache.as_ref()),
        }
    }

    /// Whether Vulkan has a driver for `vendor`.
    pub(crate) fn drives(&self, vendor: GpuVendor) -> bool {
        self.vulkan_drivers.contains(&vendor)
    }
}

/// Where a scan looks: a directory that stands for `/` and the environment the loaders read.
#[derive(Clone, Debug)]
pub(crate) struct Places {
    root: PathBuf,
    ld_library_path: OsString,
    /// The person's config directory (`$XDG_CONFIG_HOME`, else `~/.config`), when there is one.
    xdg_config_home: Option<PathBuf>,
    xdg_config_dirs: OsString,
    xdg_data_dirs: OsString,
    /// The person's data directory (`$XDG_DATA_HOME`, else `~/.local/share`), when there is one.
    data_home: Option<PathBuf>,
    /// `VK_DRIVER_FILES`, else `VK_ICD_FILENAMES`; empty when neither is set.
    vulkan_files: OsString,
    /// `VK_ADD_DRIVER_FILES`; empty when not set. The loader reads these files in addition to its
    /// standard places.
    vulkan_add_files: OsString,
}

impl Places {
    /// This system: `/` and the environment of this process.
    fn current() -> Self {
        let var = |name: &str| std::env::var_os(name).unwrap_or_default();
        let config_home = match (var("XDG_CONFIG_HOME"), var("HOME")) {
            (set, _) if !set.is_empty() => Some(PathBuf::from(set)),
            (_, home) if !home.is_empty() => Some(PathBuf::from(home).join(".config")),
            _ => None,
        };
        let data_home = match (var("XDG_DATA_HOME"), var("HOME")) {
            (set, _) if !set.is_empty() => Some(PathBuf::from(set)),
            (_, home) if !home.is_empty() => Some(PathBuf::from(home).join(".local/share")),
            _ => None,
        };
        let vulkan_files = match var("VK_DRIVER_FILES") {
            set if !set.is_empty() => set,
            _ => var("VK_ICD_FILENAMES"),
        };
        Self {
            root: PathBuf::from("/"),
            ld_library_path: var("LD_LIBRARY_PATH"),
            xdg_config_home: config_home,
            xdg_config_dirs: var("XDG_CONFIG_DIRS"),
            xdg_data_dirs: var("XDG_DATA_DIRS"),
            data_home,
            vulkan_files,
            vulkan_add_files: var("VK_ADD_DRIVER_FILES"),
        }
    }

    /// Places below `root`, with no environment: for a test that builds a file system of its own.
    #[cfg(test)]
    pub(crate) fn below(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            ld_library_path: OsString::new(),
            xdg_config_home: Some(root.join("home/.config")),
            xdg_config_dirs: OsString::new(),
            xdg_data_dirs: OsString::new(),
            data_home: Some(root.join("home/.local/share")),
            vulkan_files: OsString::new(),
            vulkan_add_files: OsString::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_library_path(mut self, value: &str) -> Self {
        self.ld_library_path = value.into();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_vulkan_files(mut self, value: &str) -> Self {
        self.vulkan_files = value.into();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_vulkan_add_files(mut self, value: &str) -> Self {
        self.vulkan_add_files = value.into();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_config_dirs(mut self, value: &str) -> Self {
        self.xdg_config_dirs = value.into();
        self
    }

    /// The absolute system path `path` below the root of this scan; `None` for a relative path,
    /// which names a place that depends on where the program runs.
    fn under(&self, path: &Path) -> Option<PathBuf> {
        path.strip_prefix("/")
            .ok()
            .map(|relative| self.root.join(relative))
    }

    /// The file `name` (a soname) resolves to, the way the dynamic linker resolves it: a file of
    /// `LD_LIBRARY_PATH`, then the file the cache resolves the name to, then the fallback
    /// directories; `None` when no file there is a 64-bit ELF of the name.
    fn library_file(&self, name: &str, cache: Option<&ld_cache::Cache>) -> Option<PathBuf> {
        for dir in std::env::split_paths(&self.ld_library_path) {
            let file = self.under(&dir).map(|dir| dir.join(name));
            if let Some(file) = file.filter(|file| is_library(file)) {
                return Some(file);
            }
        }
        let file = cache
            .and_then(|cache| cache.resolve(name).map(PathBuf::from))
            .filter(|file| is_library(file));
        if let Some(file) = file {
            return Some(file);
        }
        self.fallback_dirs(cache.is_some())
            .iter()
            .map(|dir| dir.join(name))
            .find(|file| is_library(file))
    }

    /// The directories the scan falls back to: the ones the conf names — only when the cache is
    /// not there to read, for the conf is read by `ldconfig`, which builds the cache, not by the
    /// linker — and the system directories the linker searches after the cache.
    fn fallback_dirs(&self, cache_present: bool) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if !cache_present {
            self.conf_dirs(&self.root.join("etc/ld.so.conf"), 0, &mut dirs);
        }
        dirs.extend(SYSTEM_LIBRARY_DIRS.iter().map(|dir| self.root.join(dir)));
        dirs
    }

    /// Adds the directories `file` (an `ld.so.conf` file) lists, and follows its `include` lines.
    fn conf_dirs(&self, file: &Path, depth: usize, dirs: &mut Vec<PathBuf>) {
        let Some(text) = read_text(file) else {
            return;
        };
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if dirs.len() >= MAX_ENTRIES || line.is_empty() {
                continue;
            }
            match include_pattern(line) {
                Some(pattern) => self.include(pattern, depth, dirs),
                None => dirs.extend(self.under(Path::new(line))),
            }
        }
    }

    /// Follows an `include` line found at `depth`, as far as [`MAX_INCLUDE_DEPTH`] allows.
    fn include(&self, pattern: &str, depth: usize, dirs: &mut Vec<PathBuf>) {
        if depth >= MAX_INCLUDE_DEPTH {
            return;
        }
        for included in self.expand(pattern) {
            self.conf_dirs(&included, depth + 1, dirs);
        }
    }

    /// The files a pattern of an `include` line names: a path, or a path whose last part holds one
    /// `*` (`/etc/ld.so.conf.d/*.conf`), in name order.
    fn expand(&self, pattern: &str) -> Vec<PathBuf> {
        let Some(path) = self.under(Path::new(pattern)) else {
            return Vec::new();
        };
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return Vec::new();
        };
        let Some((prefix, suffix)) = name.split_once('*') else {
            return vec![path];
        };
        let Some(dir) = path.parent() else {
            return Vec::new();
        };
        let mut files = sorted_entries(dir, |entry| {
            entry.starts_with(prefix)
                && entry.ends_with(suffix)
                && entry.len() >= prefix.len() + suffix.len()
        });
        files.truncate(MAX_ENTRIES);
        files
    }

    /// The places the Vulkan loader reads driver manifests from, in its order: the files and
    /// directories the replacing variable names alone, or else the additive files, the config
    /// directories and the standard places of the loader.
    fn icd_locations(&self) -> Vec<PathBuf> {
        if !self.vulkan_files.is_empty() {
            return self.named(&self.vulkan_files);
        }
        let mut places = self.named(&self.vulkan_add_files);
        if let Some(home) = &self.xdg_config_home {
            places.push(home.join("vulkan/icd.d"));
        }
        places.extend(
            self.config_dirs()
                .into_iter()
                .map(|dir| dir.join("vulkan/icd.d")),
        );
        places.push(self.root.join("etc/vulkan/icd.d"));
        places.push(self.root.join("usr/local/etc/vulkan/icd.d"));
        if let Some(home) = &self.data_home {
            places.push(home.join("vulkan/icd.d"));
        }
        places.extend(
            self.data_dirs()
                .into_iter()
                .map(|dir| dir.join("vulkan/icd.d")),
        );
        places
    }

    /// The places a list of the environment names, below this scan's root.
    fn named(&self, list: &OsString) -> Vec<PathBuf> {
        std::env::split_paths(list)
            .filter_map(|path| self.under(&path))
            .collect()
    }

    /// The directories `XDG_CONFIG_DIRS` names, else the one the loader uses by default.
    fn config_dirs(&self) -> Vec<PathBuf> {
        let dirs: Vec<PathBuf> = if self.xdg_config_dirs.is_empty() {
            vec![PathBuf::from("/etc/xdg")]
        } else {
            std::env::split_paths(&self.xdg_config_dirs).collect()
        };
        dirs.into_iter()
            .filter_map(|dir| self.under(&dir))
            .collect()
    }

    /// The directories `XDG_DATA_DIRS` names, else the two the loader uses by default.
    fn data_dirs(&self) -> Vec<PathBuf> {
        let dirs: Vec<PathBuf> = if self.xdg_data_dirs.is_empty() {
            vec![
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]
        } else {
            std::env::split_paths(&self.xdg_data_dirs).collect()
        };
        dirs.into_iter()
            .filter_map(|dir| self.under(&dir))
            .collect()
    }
}

/// The CUDA runtimes of the scan: each major of a build for which both of the libraries are there,
/// with whether the versions the files state are new enough for the build.
fn cuda_state(places: &Places, cache: Option<&ld_cache::Cache>) -> Vec<(u32, CudaRuntime)> {
    CUDA_BUILDS
        .into_iter()
        .filter_map(|(major, needed)| {
            let cudart = places.library_file(&format!("libcudart.so.{major}"), cache)?;
            let cublas = places.library_file(&format!("libcublas.so.{major}"), cache)?;
            let state =
                if version_minor(&cudart, major, needed) && version_minor(&cublas, major, needed) {
                    CudaRuntime::Fits
                } else {
                    CudaRuntime::Old
                };
            Some((major, state))
        })
        .collect()
}

/// Whether the library at `path`, followed to the file it ends at, states a version of at least
/// `major`.`needed`.
fn version_minor(path: &Path, major: u32, needed: u32) -> bool {
    // The links the library sits behind are followed to the file they end at: its name states the version.
    let Ok(target) = std::fs::canonicalize(path) else {
        return false;
    };
    let Some(name) = target.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    stated_minor(name, major).is_some_and(|minor| minor >= needed)
}

/// The minor the library's name states after its `.so.major`, when the name states that major and
/// a number after it: `libcudart.so.13.4.92` states 4 of 13.
fn stated_minor(name: &str, major: u32) -> Option<u32> {
    let version = name.rsplit_once(&format!(".so.{major}."))?;
    version.1.split('.').next()?.parse::<u32>().ok()
}

/// Whether `path` is a library this program's linker can load: a regular file (a link is followed,
/// and one to nothing is none) that begins as a 64-bit ELF file does. Only the first five bytes are
/// read.
fn is_library(path: &Path) -> bool {
    let Ok(mut file) = open_regular_within(path, u64::MAX) else {
        return false;
    };
    let mut header = [0_u8; ELF_64.len()];
    file.read_exact(&mut header).is_ok() && header == ELF_64
}

/// The pattern of an `include` line of `ld.so.conf`, `None` for any other line.
fn include_pattern(line: &str) -> Option<&str> {
    line.strip_prefix("include")
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .map(str::trim)
}

/// The paths in `dir` whose file name `accepts`, by name; none for a directory that cannot be listed.
fn sorted_entries(dir: &Path, accepts: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(listing) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<PathBuf> = listing
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(&accepts))
        .map(|entry| entry.path())
        .collect();
    names.sort();
    names
}

/// The text of the regular file at `path`, at most [`READ_LIMIT`] bytes; `None` when it is not one.
fn read_text(path: &Path) -> Option<String> {
    let file = open_regular_within(path, READ_LIMIT).ok()?;
    let mut text = String::new();
    file.take(READ_LIMIT).read_to_string(&mut text).ok()?;
    Some(text)
}

/// The shape of a Vulkan driver manifest that matters here.
#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "ICD")]
    icd: ManifestDriver,
}

#[derive(Deserialize)]
struct ManifestDriver {
    library_path: String,
}

/// The makers that have a driver manifest in `locations` (files, or directories holding `*.json`).
fn vulkan_drivers(locations: &[PathBuf]) -> Vec<GpuVendor> {
    let mut makers = Vec::new();
    for location in locations {
        let files = if location.is_dir() {
            let mut files = sorted_entries(location, |name| name.ends_with(".json"));
            files.truncate(MAX_ENTRIES);
            files
        } else {
            vec![location.clone()]
        };
        for file in files {
            if let Some(maker) = manifest_maker(&file)
                && !makers.contains(&maker)
            {
                makers.push(maker);
            }
        }
    }
    makers
}

/// The maker a driver manifest belongs to, when it parses, names a library and is named for a maker.
fn manifest_maker(file: &Path) -> Option<GpuVendor> {
    let name = file.file_name()?.to_str()?.to_ascii_lowercase();
    let maker = if name.contains("nvidia") {
        GpuVendor::Nvidia
    } else if name.contains("radeon") || name.contains("amd") {
        GpuVendor::Amd
    } else if name.contains("intel") {
        GpuVendor::Intel
    } else {
        return None;
    };
    let manifest: Manifest = serde_json::from_str(&read_text(file)?).ok()?;
    (!manifest.icd.library_path.trim().is_empty()).then_some(maker)
}

#[cfg(test)]
mod tests;
