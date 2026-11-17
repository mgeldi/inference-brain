//! A catalog text read once, for the caller that needs it as the file states it and as this
//! machine loads it.
//!
//! `Config::load_text` is two steps: `parse_config` reads the text into rows, and the layers (the
//! user catalog, the overlay, the environment, the expansion of arguments) are laid over them.
//! [`ParsedCatalog`] is the first step kept, so that a caller that has already read the text (the
//! edit engine's read-back of a candidate, the preview's read of the saved file) hands it to
//! [`Config::load_parsed`] instead of having the text parsed a second time. The parse of a 150 KB
//! catalog is the larger part of a load, which is why this exists.
//!
//! Start at [`ParsedCatalog::parse`]. What a reader must not break: a `ParsedCatalog` is only made
//! from a text (there is no other constructor), so what it holds is always what `parse_config`
//! makes of some text, and `load_parsed` of it equals `load_text` of that text. Platform neutral.

use std::path::Path;

use super::absolute_path;
use crate::config::{Config, ConfigError, ModelConfig, parse_config};

/// What `parse_config` made of a catalog text: the rows as the file states them, before any layer
/// of this machine is laid over them.
#[derive(Clone, Debug)]
pub(crate) struct ParsedCatalog {
    pub(super) config: Config,
}

/// How many times each catalog text was parsed through [`ParsedCatalog::parse`], by the first line
/// of the text (`testkit::first_line`), for the tests that pin "once".
#[cfg(test)]
static PARSES: crate::testkit::Tally = crate::testkit::Tally::new();

impl ParsedCatalog {
    /// The text read as a catalog, refused as `parse_config` refuses it.
    pub(crate) fn parse(input: &str) -> Result<Self, ConfigError> {
        #[cfg(test)]
        PARSES.note(crate::testkit::first_line(input));
        parse_config(input).map(|config| Self { config })
    }

    /// The text of the catalog file at `path`, refused as a load of that file refuses it: the
    /// parser's words under the file's absolute path (`ConfigError::Parse`).
    pub(crate) fn of_file(path: &Path, input: &str) -> Result<Self, ConfigError> {
        let shared_path = absolute_path(path)?;
        Self::parse(input).map_err(|source| ConfigError::Parse {
            path: shared_path,
            source: Box::new(source),
        })
    }

    /// The rows as the file states them (placeholders unexpanded, no layer applied), in file
    /// order.
    pub(crate) fn models(&self) -> &[ModelConfig] {
        &self.config.models
    }

    /// How many times a text named `name` was parsed here (test builds).
    #[cfg(test)]
    pub(crate) fn parses_of(name: &str) -> usize {
        PARSES.count(name)
    }
}
