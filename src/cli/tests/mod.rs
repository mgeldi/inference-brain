//! CLI tests, one file per module under test. `session` drives a whole in-process daemon with the
//! client helpers.
mod client;
mod dry_run;
mod dry_run_effective;
mod file_rule_notes;
mod foreground_decoration;
mod health;
mod invocation;
#[cfg(unix)]
mod launch;
#[cfg(unix)]
mod launch_reader;
mod notes;
mod session;
mod session_last_words;
mod session_resume;
mod sigpipe;
mod switch_override;
mod wire;
