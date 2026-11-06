//! The two values a launch is made of: `LaunchRequest`, what a client asks for (model key,
//! preset, optional port, extra arguments), and `LaunchCommand`, what an adapter builds from it
//! (program, arguments, environment, and the model, port and backend it is for). The `Display` of a
//! command is its shell-quoted line.

use super::quote::shell_quote_with_env;
use crate::backend_kind::BackendKind;
use crate::units::Port;
use std::fmt;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LaunchRequest {
    pub model: String,
    pub preset: String,
    pub port: Option<Port>,
    pub extra_args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LaunchCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub model_key: String,
    pub port: Port,
    pub backend: BackendKind,
    pub backend_label: String,
}

impl fmt::Display for LaunchCommand {
    /// The command line a shell would run: environment, program and arguments, quoted.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&shell_quote_with_env(
            &self.env,
            &self.program.display().to_string(),
            &self.args,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_is_the_shell_quoted_command_line_with_its_environment() {
        let command = LaunchCommand {
            program: PathBuf::from("/opt/llama server/bin/server"),
            args: vec!["--alias".into(), "it's".into(), "-c".into(), "4096".into()],
            env: vec![
                ("GGML_TQ_NATIVE".into(), "1".into()),
                ("NOTE".into(), "two words".into()),
            ],
            model_key: "m".into(),
            port: Port::from(8081),
            backend: BackendKind::LlamaCpp,
            backend_label: "llama.cpp".into(),
        };

        assert_eq!(
            command.to_string(),
            "GGML_TQ_NATIVE=1 NOTE='two words' '/opt/llama server/bin/server' --alias 'it'\\''s' -c 4096"
        );
    }
}
