//! Build script of the desktop shell: `tauri-build`, with the Windows manifest embedded by the linker.
//!
//! `tauri-build` embeds its manifest (Common Controls v6) for the bin targets only, so the unit-test
//! executable of the lib has none, binds comctl32 v5 and exits with STATUS_ENTRYPOINT_NOT_FOUND
//! (0xc0000139) before the first test. On MSVC the manifest is therefore left out of `tauri-build`
//! and handed to the linker for every target, from `windows-app-manifest.xml`, a copy of the one
//! `tauri-build` uses. Other targets are built as before.

use std::path::PathBuf;
use std::process::exit;

use tauri_build::{Attributes, WindowsAttributes};

fn main() {
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let windows = if msvc {
        WindowsAttributes::new_without_app_manifest()
    } else {
        WindowsAttributes::new()
    };
    if let Err(error) = tauri_build::try_build(Attributes::new().windows_attributes(windows)) {
        eprintln!("{error:#}");
        exit(1);
    }
    if msvc {
        let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default())
            .join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFESTUAC:NO");
    }
}
