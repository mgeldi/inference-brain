//! The options of a launch that Inference Brain sets itself, and that a row's raw arguments
//! therefore cannot state: the port the engine listens on (the gateway gives it a private port at
//! every start), the memory (the row's `context`, which the adapter writes and
//! after which it drops every other context option of the row), and the model file (the row's
//! `file`). A raw argument for one of them is dropped or rewritten at the start, so the window that
//! accepted it would show a launch that does not run (WIN-225).
//!
//! The host option is not one of them: the start reads it as the host the gateway's public port
//! binds (`Listen::public_host`), so `--host 0.0.0.0` in the raw arguments is how the port is made
//! reachable from the home network, and it is accepted.
//!
//! The one rule, read from the engine's data (`EngineSpec::listen`, the knob whose row key is the
//! context, the artifact's model options), never from a list per call site. Start at
//! [`managed_option`]. The preview of typed raw arguments and the save of a row's `args` both ask
//! it, so a managed option is refused in plain words when it is entered. A launch is never refused
//! for it: a catalog written by hand keeps starting as it always did.

use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::RowKey;
use crate::launch::argv::matches_option;

/// What sets a managed option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ManagedBy {
    /// The gateway: the port the engine listens on.
    Listen,
    /// The Memory control: the row's `context`.
    Memory,
    /// The row's model file.
    ModelFile,
}

/// A raw argument that states an option Inference Brain sets itself, in words a person reads.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ManagedArgument {
    #[error(
        "the raw argument `{option}` is refused: Inference Brain sets the port the engine listens on (the gateway gives it a private port at every start). Remove it from the raw arguments"
    )]
    Listen { option: String },
    #[error(
        "the raw argument `{option}` is refused: the memory is set with the Memory control (the row's `context`). Remove it from the raw arguments and set the memory there"
    )]
    Memory { option: String },
    #[error(
        "the raw argument `{option}` is refused: the model file is the row's own file, which Inference Brain passes itself. Remove it from the raw arguments"
    )]
    ModelFile { option: String },
}

impl ManagedArgument {
    fn new(by: ManagedBy, option: &str) -> Self {
        let option = option.to_owned();
        match by {
            ManagedBy::Listen => Self::Listen { option },
            ManagedBy::Memory => Self::Memory { option },
            ManagedBy::ModelFile => Self::ModelFile { option },
        }
    }
}

/// The options of `spec` that Inference Brain sets itself, each with what sets it.
fn managed_options(spec: &EngineSpec) -> impl Iterator<Item = (ManagedBy, &'static str)> {
    // The host flag is the gateway's public host, read at the start, so it stays the row's own.
    let listen = [spec.listen.port_flag]
        .into_iter()
        .filter(|flag| !flag.is_empty())
        .map(|flag| (ManagedBy::Listen, flag));
    let memory = spec
        .knobs
        .iter()
        .filter(|decl| decl.row_key == Some(RowKey::Context))
        .flat_map(|decl| decl.flags.iter().copied())
        .map(|flag| (ManagedBy::Memory, flag));
    let model = spec
        .artifacts
        .model_options
        .iter()
        .copied()
        .map(|flag| (ManagedBy::ModelFile, flag));
    listen.chain(memory).chain(model)
}

/// The first of `args` that states an option Inference Brain sets itself, unless `kept` (the
/// arguments the row already has) states the same option: a row written by hand keeps what it has
/// until its raw arguments are changed.
pub(crate) fn managed_option(
    spec: &EngineSpec,
    args: &[String],
    kept: &[String],
) -> Option<ManagedArgument> {
    let states = |list: &[String], option: &str| list.iter().any(|arg| matches_option(arg, option));
    managed_options(spec)
        .find(|(_, option)| states(args, option) && !states(kept, option))
        .map(|(by, option)| ManagedArgument::new(by, option))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_port_the_memory_and_the_model_file_are_refused() {
        let spec = BackendKind::LlamaCpp.spec();
        for (typed, expected) in [
            (
                &["--threads", "6", "--port", "9999"][..],
                ManagedArgument::Listen {
                    option: "--port".into(),
                },
            ),
            (
                &["-c", "4096"],
                ManagedArgument::Memory {
                    option: "-c".into(),
                },
            ),
            (
                &["--ctx-size=4096"],
                ManagedArgument::Memory {
                    option: "--ctx-size".into(),
                },
            ),
            (
                &["-m", "other.gguf"],
                ManagedArgument::ModelFile {
                    option: "-m".into(),
                },
            ),
        ] {
            assert_eq!(
                managed_option(spec, &args(typed), &[]),
                Some(expected),
                "{typed:?}"
            );
        }
        let refusal = managed_option(spec, &args(&["--port", "9999"]), &[]).unwrap();
        assert!(
            refusal.to_string().contains("`--port` is refused"),
            "{refusal}"
        );
    }

    #[test]
    fn other_options_and_what_the_row_already_has_pass() {
        let spec = BackendKind::LlamaCpp.spec();
        assert_eq!(
            managed_option(spec, &args(&["--threads", "6", "-cb", "--cpu-moe"]), &[]),
            None
        );
        // An option that only starts like a managed one is another option.
        assert_eq!(managed_option(spec, &args(&["-cb"]), &[]), None);
        let saved = args(&["--host", "0.0.0.0"]);
        assert_eq!(
            managed_option(
                spec,
                &args(&["--host", "0.0.0.0", "--threads", "6"]),
                &saved
            ),
            None
        );
    }

    /// The host option makes the gateway's public port reachable from the home network, so it is
    /// accepted; the plan reads it as the public host (`launcher::plan` tests) and a bind on
    /// `0.0.0.0` is what the gateway read reports as `lan_exposed` (`gateway_read_tests`).
    #[test]
    fn the_host_option_is_accepted_so_the_port_can_be_exposed() {
        for kind in BackendKind::ALL {
            let spec = kind.spec();
            let flag = spec.listen.host_flag;
            if flag.is_empty() {
                continue;
            }
            let split = args(&[flag, "0.0.0.0"]);
            let inline = vec![format!("{flag}=0.0.0.0")];
            for typed in [split, inline] {
                assert_eq!(
                    managed_option(spec, &typed, &[]),
                    None,
                    "{}: {typed:?}",
                    kind.as_str()
                );
            }
        }
    }

    #[test]
    fn every_engine_names_where_it_listens() {
        for kind in BackendKind::ALL {
            let spec = kind.spec();
            let port = vec![spec.listen.port_flag.to_owned(), "1".to_owned()];
            assert!(
                matches!(
                    managed_option(spec, &port, &[]),
                    Some(ManagedArgument::Listen { .. })
                ),
                "{}",
                kind.as_str()
            );
        }
    }
}
