//! The two figures of an NVIDIA card that an engine's build is chosen by: the compute capability
//! the card reports (`nvidia-smi --query-gpu=compute_cap`, `8.6`) and the version of the driver
//! that runs it (`driver_version`, `580.65.06` on Linux, `576.80` on Windows).
//!
//! Both are parsed once, where the inventory is read (`GpuDevice`), so that nothing downstream
//! compares text. A value that is not a figure of that shape is an error here and reads as `None`
//! at the edge: a driver that does not report a column, or prints `[N/A]` for it, never leads to a
//! guessed figure. The capability crosses to the window as the text it was read from (`"12.0"`).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Why a text is not a figure of an NVIDIA card.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GpuFactError {
    /// The text is not `<major>.<minor>`.
    #[error("`{text}` is not a compute capability such as `8.6`")]
    ComputeCap { text: String },
    /// The text is not a dotted number such as `580.65` or `580.65.06`.
    #[error("`{text}` is not an NVIDIA driver version such as `580.65`")]
    Driver { text: String },
}

/// The compute capability of a card: `12.0` is major 12, minor 0. Ordered as the numbers are, so
/// `8.9 < 12.0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ComputeCap {
    pub major: u8,
    pub minor: u8,
}

impl ComputeCap {
    pub const fn new(major: u8, minor: u8) -> Self {
        Self { major, minor }
    }
}

impl FromStr for ComputeCap {
    type Err = GpuFactError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || GpuFactError::ComputeCap {
            text: text.to_owned(),
        };
        let (major, minor) = text.split_once('.').ok_or_else(invalid)?;
        Ok(Self {
            major: digits(major).ok_or_else(invalid)?,
            minor: digits(minor).ok_or_else(invalid)?,
        })
    }
}

impl fmt::Display for ComputeCap {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.major, self.minor)
    }
}

impl Serialize for ComputeCap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ComputeCap {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// The version of an NVIDIA driver, as far as an engine's floor looks at it: major and minor
/// (`580.65`). The patch part some platforms print (`580.65.06`) is read and dropped, so
/// `580.65.06` meets a floor of `580.65`. Ordered as the numbers are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DriverVersion {
    pub major: u32,
    pub minor: u32,
}

impl DriverVersion {
    pub const fn new(major: u32, minor: u32) -> Self {
        Self { major, minor }
    }
}

impl FromStr for DriverVersion {
    type Err = GpuFactError;

    /// One to three numbers separated by dots; a lone `570` is `570.0`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || GpuFactError::Driver {
            text: text.to_owned(),
        };
        let mut parts = text.split('.');
        let major = parts.next().and_then(digits).ok_or_else(invalid)?;
        let minor = parts.next().map_or(Some(0), digits).ok_or_else(invalid)?;
        let patch = parts.next().map_or(Some(0_u32), digits);
        if patch.is_none() || parts.next().is_some() {
            return Err(invalid());
        }
        Ok(Self { major, minor })
    }
}

impl fmt::Display for DriverVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.major, self.minor)
    }
}

/// A non-empty run of ASCII digits as a number: no sign, no space, no overflow.
fn digits<T: FromStr>(text: &str) -> Option<T> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests;
