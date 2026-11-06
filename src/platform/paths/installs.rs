//! Where an install of *another* program lives, as each operating system names those places.
//!
//! The desktop shell's read-only scan (`desktop::scan`: the wizard's "found → adopt, nothing is
//! copied") may look at these and nothing else, which is why the literals that name them are
//! written here and not at a call site. The scan takes its roots as data, so a test points it at a
//! synthetic tree: no gate run ever walks a real home directory.
//!
//! Nothing here touches the disk. The answer is candidate paths in the order they are looked for,
//! and a candidate that is not there is not an error. Like `user_catalog_path_in`,
//! [`install_roots_in`] reads an injected environment and a [`ConfigLayout`], so each layout's
//! shape is checked on any host: a Windows leaf is joined from its text with `\`, because `Path` on
//! a Unix host knows nothing about that separator.
//!
//! The vendor layouts, as their publishers name them:
//!
//! - LM Studio keeps the models it downloaded in `<home>/.lmstudio/models` (its older releases:
//!   `<home>/.cache/lm-studio/models`), and its own llama.cpp builds below `<home>/.lmstudio/`:
//!   `server-builds/<build>`, `extensions/llama/<build>/bin`, and `bin` for the active one.
//! - The Hugging Face cache follows that library's own variables: `HF_HUB_CACHE`, else
//!   `HUGGINGFACE_HUB_CACHE` (the older name of the same thing), else `HF_HOME` with `hub` below
//!   it, else `huggingface/hub` below the user's cache directory — `XDG_CACHE_HOME`, else
//!   `<home>/.cache`, and on Windows `%USERPROFILE%\.cache`. Its repositories are the
//!   `models--<org>--<repo>` folders below it.
//! - The engine programs of the host are the directories of `PATH`, split by the host's own
//!   separator, and the one name the scan looks for there is `llama-server` (`SERVER_NAMES`, with
//!   its Windows `.exe`).
//!
//! The leaf names a build's program sits under, the repository prefix and the program names are
//! constants of this module for the same reason as the folders: the scan is to name no path of
//! another program at its own call site.
//!
//! An empty variable, or one that is not an absolute path for the layout it is read for, counts as
//! unset: a place that depends on the directory the program was started in names no place. A layout
//! with no home to build below answers with no vendor roots, which the scan reads as "nothing
//! found", never as a failure; the `PATH` directories do not depend on a home, so they are named
//! even when there is none.

use super::ConfigLayout;
use super::windows_absolute;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// LM Studio's own folder below the home, and the folder of its older releases below the cache.
const LM_STUDIO_DIR: &str = ".lmstudio";
const LM_STUDIO_CACHE_DIR: &str = "lm-studio";
/// The folder of model files inside each of them.
const MODELS_DIR: &str = "models";
/// Where LM Studio's runtime builds live below `.lmstudio`, and the active one.
const SERVER_BUILDS_DIR: &str = "server-builds";
const EXTENSIONS_DIR: &str = "extensions";
const LLAMA_DIR: &str = "llama";
/// The folder a runtime build's program sits in, when it is not at the build's top: the scan of
/// `desktop::scan` looks there too, so it is one literal here.
pub(crate) const RUNTIME_BIN_LEAF: &str = "bin";
/// The prefix of one repository's folder inside a hub cache: `models--<org>--<repo>`.
pub(crate) const HUB_REPO_PREFIX: &str = "models--";
/// The name of the engine program the scan looks for. Windows builds of llama.cpp ship
/// `llama-server.exe`; a bare `llama-server` there is a file with no extension, which a Windows
/// host does not run, so the two names are the whole answer.
#[cfg(not(windows))]
pub(crate) const SERVER_NAMES: [&str; 1] = ["llama-server"];
#[cfg(windows)]
pub(crate) const SERVER_NAMES: [&str; 2] = ["llama-server.exe", "llama-server"];
/// The Hugging Face cache: `huggingface/hub` below the user's cache directory, whose own default
/// is `.cache` below the home.
const HUGGINGFACE_DIR: &str = "huggingface";
const HUB_DIR: &str = "hub";
const DOT_CACHE: &str = ".cache";
/// The variables that name the hub cache, in the order the library itself reads them.
const HF_HUB_CACHE: &str = "HF_HUB_CACHE";
const HUGGINGFACE_HUB_CACHE: &str = "HUGGINGFACE_HUB_CACHE";
const HF_HOME: &str = "HF_HOME";
/// The variable that names a user's home, per layout, and the Unix one that moves the cache.
const HOME_VARIABLES: [(&str, bool); 2] = [("HOME", false), ("USERPROFILE", true)];
const XDG_CACHE_HOME: &str = "XDG_CACHE_HOME";
/// The variable that names the program directories of this host.
const PATH_VARIABLE: &str = "PATH";

/// The places the read-only scan may look, in the order it looks at them. Every path is absolute,
/// and a path that is not there is simply absent from the answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct InstallRoots {
    /// Folders that hold the model files LM Studio downloaded.
    pub(crate) lm_studio_models: Vec<PathBuf>,
    /// Folders below LM Studio's home that hold one of its runtime builds.
    pub(crate) lm_studio_runtimes: Vec<PathBuf>,
    /// The Hugging Face hub cache: the folder whose `models--<org>--<repo>` trees hold downloads.
    pub(crate) huggingface_hub: Vec<PathBuf>,
    /// The directories of `PATH`, each read for an engine program in it.
    pub(crate) path_dirs: Vec<PathBuf>,
}

/// The roots of this host, from this process's environment.
pub(crate) fn install_roots() -> InstallRoots {
    install_roots_in(ConfigLayout::HOST, |name| std::env::var_os(name))
}

/// The roots for `layout`, read from `environment` alone: no file is looked at and no process
/// variable is read, so each layout can be checked on any host.
pub(crate) fn install_roots_in<F>(layout: ConfigLayout, environment: F) -> InstallRoots
where
    F: Fn(&str) -> Option<OsString>,
{
    let set = |name: &str| environment(name).filter(|value| !value.is_empty());
    let windows = matches!(layout, ConfigLayout::WindowsAppData);
    let path_dirs = program_directories(&set);
    let Some(bases) = resolve_bases(windows, &set) else {
        return InstallRoots {
            path_dirs,
            ..InstallRoots::default()
        };
    };
    InstallRoots {
        lm_studio_models: vec![
            bases.below_home(&[LM_STUDIO_DIR, MODELS_DIR]),
            bases.below_cache(&[LM_STUDIO_CACHE_DIR, MODELS_DIR]),
        ],
        lm_studio_runtimes: vec![
            bases.below_home(&[LM_STUDIO_DIR, SERVER_BUILDS_DIR]),
            bases.below_home(&[LM_STUDIO_DIR, EXTENSIONS_DIR, LLAMA_DIR]),
            bases.below_home(&[LM_STUDIO_DIR, RUNTIME_BIN_LEAF]),
        ],
        huggingface_hub: vec![hub_cache(&bases, &set)],
        path_dirs,
    }
}

/// The directories of `PATH`, in its own order, split by the host's own separator. An empty
/// entry names no directory, so it is left out; no `PATH` names none at all.
fn program_directories<F>(set: &F) -> Vec<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    set(PATH_VARIABLE).map_or_else(Vec::new, |path| {
        std::env::split_paths(&path)
            .filter(|dir| !dir.as_os_str().is_empty())
            .collect()
    })
}

/// The two roots every vendor folder is built below, and the separator of the layout.
struct Bases {
    home: PathBuf,
    cache: PathBuf,
    windows: bool,
}

impl Bases {
    /// `leaf`'s components below the user's home.
    fn below_home(&self, leaf: &[&str]) -> PathBuf {
        below(&self.home, leaf, self.windows)
    }

    /// `leaf`'s components below the user's cache directory.
    fn below_cache(&self, leaf: &[&str]) -> PathBuf {
        below(&self.cache, leaf, self.windows)
    }
}

/// The home and the cache directory of `windows`, from `set`: no home, no bases.
fn resolve_bases<F>(windows: bool, set: &F) -> Option<Bases>
where
    F: Fn(&str) -> Option<OsString>,
{
    let (name, _) = HOME_VARIABLES
        .into_iter()
        .find(|(_, is_windows)| *is_windows == windows)?;
    let value = set(name).filter(|value| is_absolute(value, windows))?;
    let home = PathBuf::from(value);
    Some(Bases {
        home: home.clone(),
        cache: cache_dir(windows, &home, set),
        windows,
    })
}

/// The user's cache directory: `XDG_CACHE_HOME` when a Unix layout names one, else `.cache` below
/// the home (the default of every layout).
fn cache_dir<F>(windows: bool, home: &Path, set: &F) -> PathBuf
where
    F: Fn(&str) -> Option<OsString>,
{
    let default = below(home, &[DOT_CACHE], windows);
    if windows {
        return default;
    }
    set(XDG_CACHE_HOME)
        .filter(|value| is_absolute(value, false))
        .map_or(default, PathBuf::from)
}

/// The hub cache: the variable that names it, else `HF_HOME` with `hub` below it, else
/// `huggingface/hub` below the user's cache directory.
fn hub_cache<F>(bases: &Bases, set: &F) -> PathBuf
where
    F: Fn(&str) -> Option<OsString>,
{
    for name in [HF_HUB_CACHE, HUGGINGFACE_HUB_CACHE, HF_HOME] {
        if let Some(value) = set(name).filter(|value| is_absolute(value, bases.windows)) {
            let base = PathBuf::from(value);
            return if name == HF_HOME {
                below(&base, &[HUB_DIR], bases.windows)
            } else {
                base
            };
        }
    }
    bases.below_cache(&[HUGGINGFACE_DIR, HUB_DIR])
}

/// `base` with `leaf`'s components below it: joined from the text with `\` for a Windows layout,
/// and with `Path::join` for every other one.
fn below(base: &Path, leaf: &[&str], windows: bool) -> PathBuf {
    if windows {
        let mut text = base.display().to_string();
        for part in leaf {
            text.push('\\');
            text.push_str(part);
        }
        return PathBuf::from(text);
    }
    leaf.iter()
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

/// Is `value` an absolute path for this layout? On a Windows layout the shape is read from the
/// text, because `Path::is_absolute` answers for the host it runs on.
fn is_absolute(value: &OsString, windows: bool) -> bool {
    if windows {
        return value.to_str().is_some_and(windows_absolute);
    }
    Path::new(value).is_absolute()
}
