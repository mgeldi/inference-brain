//! Quantities that cross module boundaries, each in a type of its own, so a signature that takes a
//! process id, a TCP port, a lifecycle generation and an amount of device memory cannot be called
//! with the arguments in the wrong order (`docs/development/style.md`, rule 14).
//!
//! Every type is a transparent wrapper: it serialises as the plain number it wraps, so a status
//! document, a state file or a catalog reads and writes the same bytes it did before the type
//! existed. Inside a function, `get()` gives the number back; a type that must reach the operating
//! system (`libc::pid_t`) does so in `platform`, never here.
//!
//! The functions after the types are the crate's width changes that cannot use `try_from` because
//! there is no error to hand back: a counter, a length, a duration in milliseconds or a rate has no
//! sensible failure, and a value that does not fit stops at the end of the range instead of
//! wrapping around. The lints against a narrowing or sign-changing `as` are denied crate-wide;
//! these functions hold the casts of that kind, each under a commented `allow`, and the only
//! others are in `platform`.

use serde::{Deserialize, Serialize};
use std::fmt;

/// An operating-system process id, as the platform reports it. Recycled by the system: a PID
/// that outlives its process is only meaningful together with a birth time
/// (`platform::process::ProcessIdentity`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Pid(u32);

impl Pid {
    pub(crate) const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for Pid {
    fn from(raw: u32) -> Self {
        Self(raw)
    }
}

impl fmt::Display for Pid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A TCP port on the loopback interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Port(u16);

impl Port {
    pub(crate) const fn get(self) -> u16 {
        self.0
    }
}

impl From<u16> for Port {
    fn from(raw: u16) -> Self {
        Self(raw)
    }
}

impl fmt::Display for Port {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// The count of one launch or lifecycle claim of the supervisor: a number that grows with every
/// claim until the counter is exhausted. `checked_next` then returns `None`; the lifecycle counter
/// starts again at 1 and the process counter refuses the launch. Before that, two values name the
/// same claim exactly when they are equal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Generation(u64);

impl Generation {
    pub(crate) const fn get(self) -> u64 {
        self.0
    }

    /// The generation after this one; `None` when the counter is exhausted.
    pub(crate) fn checked_next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

impl From<u64> for Generation {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl fmt::Display for Generation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// An amount of device memory in MiB (2^20 bytes), the unit `nvidia-smi` and NVML report in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Mib(u64);

impl Mib {
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for Mib {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl fmt::Display for Mib {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// `value` as a `u32`, or `u32::MAX` when it is larger.
pub(crate) const fn saturating_u32(value: u64) -> u32 {
    if value > u32::MAX as u64 {
        u32::MAX
    } else {
        // why: the branch above kept `value` within `u32`.
        #[allow(clippy::cast_possible_truncation)]
        let narrowed = value as u32;
        narrowed
    }
}

/// `value` as a `u16`, or `u16::MAX` when it is larger.
pub(crate) const fn saturating_u16(value: u64) -> u16 {
    if value > u16::MAX as u64 {
        u16::MAX
    } else {
        // why: the branch above kept `value` within `u16`.
        #[allow(clippy::cast_possible_truncation)]
        let narrowed = value as u16;
        narrowed
    }
}

/// `value` as an `i64`, or `i64::MAX` when it is larger.
pub(crate) const fn to_i64_saturating(value: u64) -> i64 {
    if value > i64::MAX as u64 {
        i64::MAX
    } else {
        // why: the branch above kept `value` within `i64`.
        #[allow(clippy::cast_possible_wrap)]
        let narrowed = value as i64;
        narrowed
    }
}

/// `value` as a `usize`, or `usize::MAX` when it is larger (a 32-bit target).
pub(crate) fn saturating_usize(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// A length or an index as the `u32` an operating-system structure carries, `u32::MAX` when it
/// is larger.
pub(crate) fn saturating_u32_from_usize(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// A length or an index as a terminal row, column or width, `u16::MAX` when it is larger.
pub(crate) fn saturating_u16_from_usize(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

/// Serializes an optional quantity rounded to a tenth, for the documents that publish rates and
/// seconds that way (`serialize_with`); `None` is `null`.
pub(crate) fn serialize_tenths<S: serde::Serializer>(
    value: &Option<f64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(value) => serializer.serialize_f64((value * 10.0).round() / 10.0),
        None => serializer.serialize_none(),
    }
}

/// A rate or a duration, rounded by the caller, as a whole number: `NaN` and anything below zero
/// read 0, anything beyond `u64::MAX` reads `u64::MAX`. (This is what `as` does between a float
/// and an integer, said once, in words.)
pub(crate) fn f64_to_u64_saturating(value: f64) -> u64 {
    // why: a float-to-integer `as` saturates by definition, which is the contract above.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = value as u64;
    whole
}

/// [`f64_to_u64_saturating`] for a count of cells or elements.
pub(crate) fn f64_to_usize_saturating(value: f64) -> usize {
    saturating_usize(f64_to_u64_saturating(value))
}

/// `size_of::<T>()` as the `u32` that Win32 and NVML structures carry in their size field,
/// `u32::MAX` for a type of 4 GiB or more (which no such structure is).
pub(crate) const fn size_of_u32<T>() -> u32 {
    saturating_u32(size_of::<T>() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn port_serializes_as_a_plain_number() {
        assert_eq!(serde_json::to_string(&Port::from(8081)).unwrap(), "8081");
        assert_eq!(serde_json::to_value(Port::from(8081)).unwrap(), json!(8081));
        assert_eq!(serde_json::from_str::<Port>("65535").unwrap().get(), 65535);
        // The width is the one `u16` had: a port that does not fit is still refused.
        assert!(serde_json::from_str::<Port>("65536").is_err());
        assert!(serde_json::from_str::<Port>("-1").is_err());
        assert!(serde_json::from_str::<Port>("\"8081\"").is_err());
    }

    #[test]
    fn generation_deserializes_from_a_plain_number() {
        let generation: Generation = serde_json::from_str("7").unwrap();
        assert_eq!(generation, Generation::from(7));
        assert_eq!(generation.get(), 7);
        assert_eq!(serde_json::to_string(&generation).unwrap(), "7");
        assert!(serde_json::from_str::<Generation>("null").is_err());
        let optional: Option<Generation> = serde_json::from_str("null").unwrap();
        assert_eq!(optional, None);
    }

    #[test]
    fn pid_and_mib_are_plain_numbers_on_the_wire() {
        assert_eq!(serde_json::to_string(&Pid::from(4242)).unwrap(), "4242");
        assert_eq!(serde_json::from_str::<Pid>("4242").unwrap().get(), 4242);
        assert_eq!(serde_json::to_string(&Mib::from(24_576)).unwrap(), "24576");
        assert_eq!(serde_json::from_str::<Mib>("24576").unwrap().get(), 24_576);
        let record = json!({"pid": 9, "mib": 3});
        #[derive(Deserialize, Serialize, PartialEq, Debug)]
        struct Row {
            pid: Pid,
            mib: Mib,
        }
        let row: Row = serde_json::from_value(record.clone()).unwrap();
        assert_eq!(
            row,
            Row {
                pid: Pid::from(9),
                mib: Mib::from(3)
            }
        );
        assert_eq!(serde_json::to_value(&row).unwrap(), record);
    }

    #[test]
    fn display_is_the_bare_number() {
        assert_eq!(Pid::from(31).to_string(), "31");
        assert_eq!(format!("{:>5}", Port::from(80)), "   80");
        assert_eq!(Generation::from(2).to_string(), "2");
        assert_eq!(Mib::from(512).to_string(), "512");
    }

    #[test]
    fn a_generation_counter_stops_at_the_end_of_the_range() {
        assert_eq!(
            Generation::from(1).checked_next(),
            Some(Generation::from(2))
        );
        assert_eq!(Generation::from(u64::MAX).checked_next(), None);
    }

    #[test]
    fn saturating_u32_keeps_what_fits_and_stops_at_the_maximum() {
        assert_eq!(saturating_u32(0), 0);
        assert_eq!(saturating_u32(u64::from(u32::MAX)), u32::MAX);
        assert_eq!(saturating_u32(u64::from(u32::MAX) + 1), u32::MAX);
        assert_eq!(saturating_u32(u64::MAX), u32::MAX);
        assert_eq!(saturating_u32_from_usize(7), 7);
        assert_eq!(saturating_u32_from_usize(usize::MAX), u32::MAX);
    }

    #[test]
    fn saturating_u16_keeps_what_fits_and_stops_at_the_maximum() {
        assert_eq!(saturating_u16(0), 0);
        assert_eq!(saturating_u16(u64::from(u16::MAX)), u16::MAX);
        assert_eq!(saturating_u16(u64::from(u16::MAX) + 1), u16::MAX);
        assert_eq!(saturating_u16(u64::MAX), u16::MAX);
        assert_eq!(saturating_u16_from_usize(80), 80);
        assert_eq!(
            saturating_u16_from_usize(usize::from(u16::MAX) + 1),
            u16::MAX
        );
        assert_eq!(saturating_u16_from_usize(usize::MAX), u16::MAX);
    }

    #[test]
    fn to_i64_saturating_keeps_what_fits_and_stops_at_the_maximum() {
        assert_eq!(to_i64_saturating(0), 0);
        assert_eq!(to_i64_saturating(i64::MAX.unsigned_abs()), i64::MAX);
        assert_eq!(to_i64_saturating(i64::MAX.unsigned_abs() + 1), i64::MAX);
        assert_eq!(to_i64_saturating(u64::MAX), i64::MAX);
    }

    #[test]
    fn saturating_usize_keeps_what_fits() {
        assert_eq!(saturating_usize(0), 0);
        assert_eq!(saturating_usize(4096), 4096);
        // On a 64-bit host every `u64` fits; on a narrower one the end of the range holds.
        assert_eq!(
            saturating_usize(u64::MAX),
            usize::try_from(u64::MAX).unwrap_or(usize::MAX)
        );
    }

    #[test]
    fn a_float_becomes_a_whole_number_that_never_wraps() {
        assert_eq!(f64_to_u64_saturating(0.0), 0);
        assert_eq!(f64_to_u64_saturating(1_500.0), 1_500);
        assert_eq!(f64_to_u64_saturating(-3.0), 0);
        assert_eq!(f64_to_u64_saturating(f64::NAN), 0);
        assert_eq!(f64_to_u64_saturating(f64::INFINITY), u64::MAX);
        assert_eq!(f64_to_u64_saturating(1e300), u64::MAX);
        assert_eq!(f64_to_usize_saturating(12.0), 12);
        assert_eq!(f64_to_usize_saturating(-0.5), 0);
    }

    #[test]
    fn a_structure_size_is_a_u32() {
        const SIZE: u32 = size_of_u32::<[u8; 40]>();
        assert_eq!(SIZE, 40);
        assert_eq!(size_of_u32::<()>(), 0);
    }
}
