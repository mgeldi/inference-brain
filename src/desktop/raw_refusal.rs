//! The product's own refusals of a raw argument, as a word and the argument it names: what a window
//! words in its own language (WIN-272), where the `Display` of the refusal stays English for the
//! log. Only refusals Inference Brain makes itself are here — an option it sets itself, an option
//! the installed engine's files do not name, an option the supervised adapter does not pass to
//! its engine, an option value the launch builder refuses. An
//! engine's own words never come this way: they reach the window raw.
//!
//! Start at [`DesktopError::raw_refusal`]. Every platform.

use super::DesktopError;
use super::preview::PreviewError;
use crate::backends::managed::ManagedArgument;
use crate::launch::LaunchError;

/// One refused raw argument: the word a page branches on, the option as typed and, for a refused
/// value, the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawRefusal {
    /// `raw_listen`, `raw_memory`, `raw_model_file`, `raw_unknown_option`,
    /// `raw_unsupported_option`, `raw_needs_value` or `raw_invalid_value`.
    pub word: &'static str,
    pub option: String,
    pub value: Option<String>,
}

impl RawRefusal {
    fn of(word: &'static str, option: &str, value: Option<&str>) -> Self {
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
                    Some(RawRefusal::of("raw_listen", option, None))
                }
                ManagedArgument::Memory { option } => {
                    Some(RawRefusal::of("raw_memory", option, None))
                }
                ManagedArgument::ModelFile { option } => {
                    Some(RawRefusal::of("raw_model_file", option, None))
                }
            },
            Self::UnknownOption { option } => {
                Some(RawRefusal::of("raw_unknown_option", option, None))
            }
            Self::Launch { source, .. } => match source.get().downcast_ref::<LaunchError>()? {
                // An option the supervised adapter does not pass to its engine (WIN-297): the
                // product's own refusal, whatever the engine's files say of it.
                LaunchError::UnsupportedOption { name, .. } => {
                    Some(RawRefusal::of("raw_unsupported_option", name, None))
                }
                LaunchError::OptionNeedsValue { name, .. } => {
                    Some(RawRefusal::of("raw_needs_value", name, None))
                }
                LaunchError::InvalidOptionValue { name, value, .. } => {
                    Some(RawRefusal::of("raw_invalid_value", name, Some(value)))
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
            Some(RawRefusal::of("raw_invalid_value", "--kv", Some("f16")))
        );
        assert_eq!(
            DesktopError::Preview(error)
                .raw_refusal()
                .map(|raw| raw.word),
            Some("raw_invalid_value")
        );
    }

    #[test]
    fn an_option_the_supervised_adapter_does_not_pass_is_a_refusal_of_the_product() {
        // WIN-297: "model strata-swift: model option `--gibts-nicht` is not supported by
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
                "raw_unsupported_option",
                "--gibts-nicht",
                None
            ))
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
