//! The product's own refusals of a raw argument, as a word and the argument it names: what a window
//! words in its own language, where the `Display` of the refusal stays English for the
//! log. Only refusals Inference Brain makes itself are here — an option it sets itself, an option
//! the installed engine's files do not name, an option the supervised adapter does not pass to
//! its engine, an option the engine's upstream removed, a vLLM tool-call parser the model's
//! tokenizer cannot serve, an option value the launch builder refuses. An
//! engine's own words never come this way: they reach the window raw.
//!
//! Start at [`DesktopError::raw_refusal`]. Every platform.

use super::DesktopError;
use super::preview::PreviewError;
use crate::backends::managed::ManagedArgument;
use crate::launch::LaunchError;

/// Why the product refused a raw argument: the closed set of words a page branches on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawWord {
    /// The port the engine listens on, which the gateway sets.
    Listen,
    /// The memory, which the Memory control sets.
    Memory,
    /// The model file, which is the row's own.
    ModelFile,
    /// An option the installed engine's files do not name.
    UnknownOption,
    /// An option the supervised adapter does not pass to its engine.
    UnsupportedOption,
    /// An option the engine's upstream removed; the refusal's value is what replaces it.
    RemovedOption,
    /// A vLLM tool-call parser the model's tokenizer cannot serve; the refusal's value is the
    /// token the parser needs.
    ToolParserToken,
    /// An option written without the value it needs.
    NeedsValue,
    /// A value the launch builder refuses.
    InvalidValue,
}

impl RawWord {
    /// The word as the window reads it: `raw_listen`, `raw_memory`, `raw_model_file`,
    /// `raw_unknown_option`, `raw_unsupported_option`, `raw_removed_option`,
    /// `raw_tool_parser_token`, `raw_needs_value` or `raw_invalid_value`.
    pub fn word(self) -> &'static str {
        match self {
            Self::Listen => "raw_listen",
            Self::Memory => "raw_memory",
            Self::ModelFile => "raw_model_file",
            Self::UnknownOption => "raw_unknown_option",
            Self::UnsupportedOption => "raw_unsupported_option",
            Self::RemovedOption => "raw_removed_option",
            Self::ToolParserToken => "raw_tool_parser_token",
            Self::NeedsValue => "raw_needs_value",
            Self::InvalidValue => "raw_invalid_value",
        }
    }
}

impl std::fmt::Display for RawWord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.word())
    }
}

/// One refused raw argument: the word a page branches on, the option as typed and, for a refused
/// value, the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawRefusal {
    pub word: RawWord,
    pub option: String,
    pub value: Option<String>,
}

impl RawRefusal {
    fn of(word: RawWord, option: &str, value: Option<&str>) -> Self {
        Self {
            word,
            option: option.to_owned(),
            value: value.map(str::to_owned),
        }
    }
}

impl DesktopError {
    /// The refused raw argument this error is, when it is one of the product's own refusals.
    pub fn raw_refusal(&self) -> Option<RawRefusal> {
        match self {
            Self::Preview(preview) => preview.raw_refusal(),
            _ => None,
        }
    }
}

impl PreviewError {
    /// The refused raw argument of a preview, when the preview refused one.
    pub fn raw_refusal(&self) -> Option<RawRefusal> {
        match self {
            Self::Managed(cause) => match cause.get().downcast_ref::<ManagedArgument>()? {
                ManagedArgument::Listen { option } => {
                    Some(RawRefusal::of(RawWord::Listen, option, None))
                }
                ManagedArgument::Memory { option } => {
                    Some(RawRefusal::of(RawWord::Memory, option, None))
                }
                ManagedArgument::ModelFile { option } => {
                    Some(RawRefusal::of(RawWord::ModelFile, option, None))
                }
            },
            Self::UnknownOption { option } => {
                Some(RawRefusal::of(RawWord::UnknownOption, option, None))
            }
            Self::Launch { source, .. } => match source.get().downcast_ref::<LaunchError>()? {
                // An option the supervised adapter does not pass to its engine: the
                // product's own refusal, whatever the engine's files say of it.
                LaunchError::UnsupportedOption { name, .. } => {
                    Some(RawRefusal::of(RawWord::UnsupportedOption, name, None))
                }
                LaunchError::RemovedOption { name, instead, .. } => {
                    Some(RawRefusal::of(RawWord::RemovedOption, name, Some(instead)))
                }
                LaunchError::ToolParserToken { parser, token, .. } => Some(RawRefusal::of(
                    RawWord::ToolParserToken,
                    &format!("--tool-call-parser {parser}"),
                    Some(token),
                )),
                LaunchError::OptionNeedsValue { name, .. } => {
                    Some(RawRefusal::of(RawWord::NeedsValue, name, None))
                }
                LaunchError::InvalidOptionValue { name, value, .. } => {
                    Some(RawRefusal::of(RawWord::InvalidValue, name, Some(value)))
                }
                _ => None,
            },
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_error::Cause;

    #[test]
    fn a_value_the_launch_builder_refuses_is_named_with_its_option_and_value() {
        let error = PreviewError::Launch {
            model: "swift".into(),
            source: Cause::new(LaunchError::InvalidOptionValue {
                family: "Strata",
                name: "--kv".into(),
                value: "f16".into(),
            }),
        };
        assert_eq!(
            error.raw_refusal(),
            Some(RawRefusal::of(RawWord::InvalidValue, "--kv", Some("f16")))
        );
        assert_eq!(
            DesktopError::Preview(error)
                .raw_refusal()
                .map(|raw| raw.word.word()),
            Some("raw_invalid_value")
        );
    }

    #[test]
    fn an_option_the_supervised_adapter_does_not_pass_is_a_refusal_of_the_product() {
        // "model strata-swift: model option `--gibts-nicht` is not supported by
        // supervised Strata" reached the German page in English.
        let error = PreviewError::Launch {
            model: "swift".into(),
            source: Cause::new(LaunchError::UnsupportedOption {
                origin: crate::launch::ArgSource::Model,
                family: "Strata",
                name: "--gibts-nicht".into(),
            }),
        };
        assert_eq!(
            error.raw_refusal(),
            Some(RawRefusal::of(
                RawWord::UnsupportedOption,
                "--gibts-nicht",
                None
            ))
        );
    }

    #[test]
    fn an_option_upstream_removed_is_named_with_what_replaces_it() {
        let error = PreviewError::Launch {
            model: "gale".into(),
            source: Cause::new(LaunchError::RemovedOption {
                origin: crate::launch::ArgSource::Model,
                family: "llama.cpp",
                name: "--no-mmap".into(),
                instead: "--load-mode none",
            }),
        };
        let refusal = error.raw_refusal();
        assert_eq!(
            refusal,
            Some(RawRefusal::of(
                RawWord::RemovedOption,
                "--no-mmap",
                Some("--load-mode none")
            ))
        );
        assert_eq!(
            refusal.map(|raw| raw.word.word()),
            Some("raw_removed_option")
        );
    }

    #[test]
    fn a_tool_parser_the_tokenizer_cannot_serve_is_named_with_the_token_it_needs() {
        let error = PreviewError::Launch {
            model: "tiny".into(),
            source: Cause::new(LaunchError::ToolParserToken {
                origin: crate::launch::ArgSource::Model,
                parser: "mistral".into(),
                token: "[TOOL_CALLS]",
            }),
        };
        let refusal = error.raw_refusal();
        assert_eq!(
            refusal,
            Some(RawRefusal::of(
                RawWord::ToolParserToken,
                "--tool-call-parser mistral",
                Some("[TOOL_CALLS]")
            ))
        );
        assert_eq!(
            refusal.map(|raw| raw.word.word()),
            Some("raw_tool_parser_token")
        );
    }

    #[test]
    fn an_engine_text_or_another_launch_error_is_no_raw_refusal() {
        let engine = PreviewError::Launch {
            model: "swift".into(),
            source: Cause::message("engine said: pack is a native (IQ) pack"),
        };
        assert_eq!(engine.raw_refusal(), None);
    }
}
