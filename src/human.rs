//! Quantities as a person reads them.
//!
//! Leaf module: it depends on nothing in the crate.

/// A byte count in the largest of B, KiB, MiB and GiB that keeps it below 1024, with one
/// decimal: `1.5 KiB`. Beyond 1024 GiB the number only grows.
pub(crate) fn bytes(count: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = count as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_bytes_formats_known_values() {
        for (count, text) in [
            (0, "0.0 B"),
            (1, "1.0 B"),
            (1_023, "1023.0 B"),
            (1_024, "1.0 KiB"),
            (1_536, "1.5 KiB"),
            (1_048_575, "1024.0 KiB"),
            (1_048_576, "1.0 MiB"),
            (123_456_789, "117.7 MiB"),
            (1_073_741_824, "1.0 GiB"),
            (5 * 1_073_741_824, "5.0 GiB"),
            // GiB is the largest unit: more of it only makes the number longer.
            (1_024 * 1_073_741_824, "1024.0 GiB"),
            (u64::MAX, "17179869184.0 GiB"),
        ] {
            assert_eq!(bytes(count), text, "{count} bytes");
        }
    }

    /// Sizes people know by heart, and the places where the one decimal rounds: the text is
    /// written out here, not worked out by a copy of the formula.
    #[test]
    fn bytes_formats_decimal_sizes_and_rounding_edges() {
        for (count, text) in [
            // One megabyte, gigabyte and terabyte as a disk vendor counts them.
            (1_000_000, "976.6 KiB"),
            (1_000_000_000, "953.7 MiB"),
            (1_000_000_000_000, "931.3 GiB"),
            // 1.0498 and 1.0508 KiB: either side of the rounding to one decimal.
            (1_075, "1.0 KiB"),
            (1_076, "1.1 KiB"),
            (10_240, "10.0 KiB"),
            (1_047_552, "1023.0 KiB"),
            // One byte short of the next unit still counts in the unit below, rounded to 1024.0.
            (1_073_741_823, "1024.0 MiB"),
            (1_099_511_627_775, "1024.0 GiB"),
            (1_048_577, "1.0 MiB"),
            (1_572_864, "1.5 MiB"),
            (1_610_612_736, "1.5 GiB"),
            // Large powers of two: the number only grows, the unit stays GiB.
            (1 << 50, "1048576.0 GiB"),
            (1 << 63, "8589934592.0 GiB"),
        ] {
            assert_eq!(bytes(count), text, "{count} bytes");
        }
    }
}
