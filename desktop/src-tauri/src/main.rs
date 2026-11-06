//! The `inference-brain` binary: argument-free entry point of the desktop shell (the crate
//! `inference-brain-desktop`).
//!
//! All logic lives in the library of this crate (style rule 13); start at
//! [`inference_brain_desktop::run`].

// A release build is a GUI application on Windows: no console window opens beside it, and closing
// such a window cannot end the app. A debug build keeps its console for the logs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    inference_brain_desktop::run()
}
