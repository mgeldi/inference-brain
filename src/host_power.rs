//! Power and energy of the whole CPU package, read from sysfs.
//!
//! The daemon has no privileges, so the RAPL counter (root-only on most
//! systems) comes first only where it is readable; a hwmon input that reports
//! the package's power is the fallback, and where neither exists nothing is
//! reported at all. Nothing here reads a clock or touches sysfs at import time:
//! the caller names the sysfs root and hands in the time.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The longest time between two samples that still counts as one interval,
/// for every source. Across a longer gap (the daemon was busy) what the
/// package drew is unknown, and a counter may have wrapped more than once.
/// A suspend is not caught by this: the monotonic clock stops while the
/// machine sleeps, so the first tick after a resume looks like an ordinary
/// interval. `MAX_PACKAGE_W` catches what a suspend does to the readings.
pub(crate) const MAX_GAP: Duration = Duration::from_secs(5);

/// The most power an interval may imply, in watts, for every source. Beyond it
/// the source restarted instead of measuring: a RAPL counter that restarts near
/// zero across a suspend reads as a wrap of nearly its whole range, and drivers
/// such as zenpower take any decrease for a 32-bit wrap over a time span that
/// leaves the suspend out. No CPU package draws 2 kW, so such an interval is
/// not energy the package used.
const MAX_PACKAGE_W: f64 = 2_000.0;

/// The labels a hwmon input carries when it reports the package's power, in
/// the spelling of zenpower and of the drivers that follow RAPL's names.
const PACKAGE_LABELS: [&str; 3] = ["RAPL_P_Package", "Package", "Ppkg"];

/// Where the package's power comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CpuSource {
    /// The powercap package domain's `energy_uj`: a counter in µJ that wraps
    /// around at `max_range_uj`.
    Rapl { path: PathBuf, max_range_uj: u64 },
    /// A hwmon `power*_input`, in µW.
    Hwmon { path: PathBuf },
}

impl CpuSource {
    fn path(&self) -> &Path {
        match self {
            Self::Rapl { path, .. } | Self::Hwmon { path } => path,
        }
    }
}

/// The first source the daemon may read under `sysfs_root` (`/sys` on a real
/// machine): the RAPL package counter, else a hwmon package-power input.
pub(crate) fn detect(sysfs_root: &Path) -> Option<CpuSource> {
    detect_sources(sysfs_root, &sysfs_root.join("class/powercap/intel-rapl:0"))
}

fn detect_sources(sysfs_root: &Path, rapl_domain: &Path) -> Option<CpuSource> {
    detect_rapl(rapl_domain).or_else(|| detect_hwmon(sysfs_root))
}

fn read_u64(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Whether a file the daemon just tried to read is a source it may use: it
/// held a number, or the driver said "try again". zenpower does that to a read
/// that follows another one within a millisecond, whoever made the other one,
/// and it says nothing against the source.
fn is_source(read: io::Result<String>) -> bool {
    match read {
        Ok(text) => text.trim().parse::<u64>().is_ok(),
        Err(error) => error.kind() == io::ErrorKind::WouldBlock,
    }
}

/// The counter is root-only on most systems, so only a successful read shows
/// that the daemon may use it. Without the range it cannot be unwrapped.
fn detect_rapl(domain: &Path) -> Option<CpuSource> {
    let path = domain.join("energy_uj");
    if !is_source(fs::read_to_string(&path)) {
        return None;
    }
    let max_range_uj = read_u64(&domain.join("max_energy_range_uj")).filter(|range| *range > 0)?;
    Some(CpuSource::Rapl { path, max_range_uj })
}

/// The paths under `directory`, in a fixed order: hwmon numbers are not stable
/// between boots, and the first match must not depend on the listing order.
fn sorted_entries(directory: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    entries.sort();
    entries
}

/// Chips are found by what their inputs are labelled, never by their index.
fn detect_hwmon(sysfs_root: &Path) -> Option<CpuSource> {
    sorted_entries(&sysfs_root.join("class/hwmon"))
        .iter()
        .find_map(|chip| package_power_input(chip))
}

/// The `power<N>_input` of `chip` whose `power<N>_label` names the package,
/// when the daemon can read it.
fn package_power_input(chip: &Path) -> Option<CpuSource> {
    sorted_entries(chip).iter().find_map(|label| {
        let name = label.file_name()?.to_str()?;
        let index = name.strip_prefix("power")?.strip_suffix("_label")?;
        if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let text = fs::read_to_string(label).ok()?;
        let text = text.trim();
        if !PACKAGE_LABELS
            .iter()
            .any(|package| package.eq_ignore_ascii_case(text))
        {
            return None;
        }
        let path = chip.join(format!("power{index}_input"));
        is_source(fs::read_to_string(&path)).then_some(CpuSource::Hwmon { path })
    })
}

/// What one sample of the package says. `energy_j` is what the meter has
/// accumulated since it was created or reset; `lifetime_j` and `lifetime_s` are the energy and the
/// time the meter has counted since it was created, which a reset does not clear (the energy
/// ledger differences them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CpuReading {
    pub power_w: Option<f64>,
    pub energy_j: f64,
    pub lifetime_j: f64,
    pub lifetime_s: f64,
}

/// The meter's lifetime totals at one sample, with the power of that sample: what the energy
/// ledger reads. Two of them difference into the energy of the time between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CpuLifetime {
    pub joules: f64,
    pub seconds: f64,
    pub power_w: Option<f64>,
}

impl CpuReading {
    /// The lifetime totals of this sample.
    pub(crate) fn lifetime(&self) -> CpuLifetime {
        CpuLifetime {
            joules: self.lifetime_j,
            seconds: self.lifetime_s,
            power_w: self.power_w,
        }
    }
}

/// Turns the readings of one source into power and accumulated energy. It
/// keeps the previous reading only: every call is O(1), one small file read.
pub(crate) struct CpuMeter {
    source: CpuSource,
    /// The raw reading (µJ or µW) and when it was taken.
    last: Option<(u64, Instant)>,
    energy_j: f64,
    /// The energy and the time `energy_j` was integrated over, since the meter was created. Only
    /// `sample` grows them, exactly where it grows `energy_j`; `reset` leaves them.
    lifetime_j: f64,
    lifetime_s: f64,
    /// Changes when an interval is omitted, even if accumulated energy stays monotonic.
    coverage_epoch: u64,
}

impl CpuMeter {
    pub(crate) fn new(source: CpuSource) -> Self {
        Self {
            source,
            last: None,
            energy_j: 0.0,
            lifetime_j: 0.0,
            lifetime_s: 0.0,
            coverage_epoch: 0,
        }
    }

    /// `"rapl"` or `"hwmon"`, as `host.cpu_source` names it.
    pub(crate) fn source_name(&self) -> &'static str {
        match self.source {
            CpuSource::Rapl { .. } => "rapl",
            CpuSource::Hwmon { .. } => "hwmon",
        }
    }

    /// Identifies one continuous span of CPU energy observations. A changed
    /// epoch means subtracting two otherwise monotonic readings could cross
    /// an unmeasured interval.
    pub(crate) fn coverage_epoch(&self) -> u64 {
        self.coverage_epoch
    }

    /// Marks a skipped external observation and discards its old baseline.
    /// The next successful sample establishes a baseline without integrating
    /// across the missing observation.
    pub(crate) fn mark_gap(&mut self) {
        self.last = None;
        self.advance_coverage_epoch();
    }

    fn advance_coverage_epoch(&mut self) {
        self.coverage_epoch = self.coverage_epoch.saturating_add(1);
    }

    /// Reads the source at `now`. `None` when the source cannot be read: the
    /// package's power is then unknown, not zero.
    ///
    /// hwmon: a reading is the average power since the previous read (exactly
    /// what zenpower reports, whoever made that read), so it is multiplied by
    /// the interval it covers. RAPL: the counter's delta.
    ///
    /// The first reading after creation, after `reset()` or after a gap over
    /// `MAX_GAP` only sets the baseline, for either source; the energy of the
    /// time before it is not counted. Neither is an interval that implies more
    /// than `MAX_PACKAGE_W`: its reading is the new baseline, and no power is
    /// reported for the tick. Every omitted interval advances the coverage
    /// epoch so request accounting can reject windows spanning it.
    pub(crate) fn sample(&mut self, now: Instant) -> Option<CpuReading> {
        let Some(raw) = read_u64(self.source.path()) else {
            self.mark_gap();
            return None;
        };
        if let CpuSource::Rapl { max_range_uj, .. } = self.source
            && (max_range_uj == 0 || raw > max_range_uj)
        {
            self.mark_gap();
            return Some(self.reading(None));
        }
        let mut discontinuity = false;
        // The previous reading and the seconds since it, when they form one interval.
        let interval = self.last.replace((raw, now)).and_then(|(before, at)| {
            match now.checked_duration_since(at) {
                Some(gap) if !gap.is_zero() && gap <= MAX_GAP => Some((before, gap.as_secs_f64())),
                _ => {
                    discontinuity = true;
                    None
                }
            }
        });
        let power_w = match &self.source {
            CpuSource::Rapl { max_range_uj, .. } => {
                let max_range_uj = *max_range_uj;
                self.rapl_power(raw, max_range_uj, interval, &mut discontinuity)
            }
            CpuSource::Hwmon { .. } => self.hwmon_power(raw, interval, &mut discontinuity),
        };
        if discontinuity {
            self.advance_coverage_epoch();
        }
        Some(self.reading(power_w))
    }

    /// The reading of the meter as it stands, with `power_w` as this sample's power.
    fn reading(&self, power_w: Option<f64>) -> CpuReading {
        CpuReading {
            power_w,
            energy_j: self.energy_j,
            lifetime_j: self.lifetime_j,
            lifetime_s: self.lifetime_s,
        }
    }

    /// Counts `joules` used over `seconds`: the energy since the reset and the lifetime totals,
    /// together, so the lifetime time is exactly the time the lifetime energy covers.
    fn add_energy(&mut self, joules: f64, seconds: f64) {
        self.energy_j += joules;
        self.lifetime_j += joules;
        self.lifetime_s += seconds;
    }

    /// RAPL: the counter grows by the energy used and wraps around at its range. An interval
    /// the counter cannot explain, or one that implies more than `MAX_PACKAGE_W`, sets
    /// `discontinuity` and reports no power.
    fn rapl_power(
        &mut self,
        raw: u64,
        max_range_uj: u64,
        interval: Option<(u64, f64)>,
        discontinuity: &mut bool,
    ) -> Option<f64> {
        let (before, seconds) = interval?;
        let Some(step_uj) = raw
            .checked_sub(before)
            .or_else(|| max_range_uj.checked_sub(before)?.checked_add(raw))
        else {
            *discontinuity = true;
            return None;
        };
        let step_j = step_uj as f64 / 1e6;
        if step_j > MAX_PACKAGE_W * seconds {
            *discontinuity = true;
            return None;
        }
        self.add_energy(step_j, seconds);
        (seconds > 0.0).then(|| step_j / seconds)
    }

    /// hwmon: the reading is already a power. A reading above `MAX_PACKAGE_W` sets
    /// `discontinuity` and reports none; the energy grows by the power over the interval.
    fn hwmon_power(
        &mut self,
        raw: u64,
        interval: Option<(u64, f64)>,
        discontinuity: &mut bool,
    ) -> Option<f64> {
        let power_w = raw as f64 / 1e6;
        if power_w > MAX_PACKAGE_W {
            *discontinuity = true;
            return None;
        }
        if let Some((_, seconds)) = interval {
            self.add_energy(power_w * seconds, seconds);
        }
        Some(power_w)
    }

    /// Starts the energy over at zero. The next reading is a new baseline.
    pub(crate) fn reset(&mut self) {
        self.mark_gap();
        self.energy_j = 0.0;
    }
}

#[cfg(test)]
mod lifetime_tests;
#[cfg(test)]
mod limits_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    /// A directory standing in for `/sys`.
    struct Sysfs(TempDir);

    impl Sysfs {
        fn new() -> Self {
            Self(TempDir::new("host-power"))
        }

        fn root(&self) -> &Path {
            self.0.path()
        }

        fn file(&self, relative: &str, contents: &str) -> PathBuf {
            self.0.write(relative, contents)
        }

        /// A directory where a file belongs. Reading it fails the way a
        /// root-only counter does for the daemon, whoever runs the test.
        fn unreadable(&self, relative: &str) {
            fs::create_dir_all(self.0.join(relative)).unwrap();
        }
    }

    const RAPL: &str = "class/powercap/package";

    // Keep the sensor arithmetic portable: Windows cannot create Linux's colon-named domain.
    fn detect(root: &Path) -> Option<CpuSource> {
        detect_sources(root, &root.join(RAPL))
    }

    /// What these tests have always compared of a reading: the power and the energy since reset.
    fn basics(reading: Option<CpuReading>) -> Option<(Option<f64>, f64)> {
        reading.map(|reading| (reading.power_w, reading.energy_j))
    }

    fn rapl_domain(sysfs: &Sysfs, counter: &str, range: &str) -> PathBuf {
        sysfs.file(&format!("{RAPL}/max_energy_range_uj"), range);
        sysfs.file(&format!("{RAPL}/energy_uj"), counter)
    }

    fn zenpower(sysfs: &Sysfs, label: &str) -> PathBuf {
        sysfs.file("class/hwmon/hwmon3/name", "zenpower\n");
        sysfs.file("class/hwmon/hwmon3/power1_label", label);
        sysfs.file("class/hwmon/hwmon3/power1_input", "60875087\n")
    }

    #[test]
    fn detects_readable_rapl_first() {
        let sysfs = Sysfs::new();
        let counter = rapl_domain(&sysfs, "123456789\n", "262143328850\n");
        zenpower(&sysfs, "RAPL_P_Package\n");
        assert_eq!(
            detect(sysfs.root()),
            Some(CpuSource::Rapl {
                path: counter,
                max_range_uj: 262_143_328_850
            })
        );
    }

    #[test]
    fn falls_back_to_hwmon_package_power() {
        // The counter of the target machine: there, but root-only.
        let sysfs = Sysfs::new();
        sysfs.unreadable(&format!("{RAPL}/energy_uj"));
        sysfs.file(&format!("{RAPL}/max_energy_range_uj"), "262143328850\n");
        // Chips that report other power, and chips without any.
        sysfs.file("class/hwmon/hwmon0/name", "nvme\n");
        sysfs.file("class/hwmon/hwmon2/power1_label", "PPT\n");
        sysfs.file("class/hwmon/hwmon2/power1_input", "9000000\n");
        let input = zenpower(&sysfs, "RAPL_P_Package\n");
        sysfs.file("class/hwmon/hwmon3/power2_label", "SVI2_P_Core\n");
        sysfs.file("class/hwmon/hwmon3/power2_input", "1000000\n");
        assert_eq!(detect(sysfs.root()), Some(CpuSource::Hwmon { path: input }));

        // A counter without its range cannot be unwrapped: not a source either.
        let sysfs = Sysfs::new();
        sysfs.file(&format!("{RAPL}/energy_uj"), "5\n");
        let input = zenpower(&sysfs, "RAPL_P_Package\n");
        assert_eq!(detect(sysfs.root()), Some(CpuSource::Hwmon { path: input }));

        // Other drivers name the package differently, and case does not matter.
        for label in ["Package", "Ppkg", "rapl_p_package", "PACKAGE\n"] {
            let sysfs = Sysfs::new();
            let input = zenpower(&sysfs, label);
            assert_eq!(
                detect(sysfs.root()),
                Some(CpuSource::Hwmon { path: input }),
                "{label}"
            );
        }
    }

    #[test]
    fn no_source_means_none() {
        assert_eq!(detect(Sysfs::new().root()), None, "an empty sysfs");

        let sysfs = Sysfs::new();
        sysfs.unreadable(&format!("{RAPL}/energy_uj"));
        sysfs.file(&format!("{RAPL}/max_energy_range_uj"), "262143328850\n");
        sysfs.file("class/hwmon/hwmon2/power1_label", "SVI2_P_Core\n");
        sysfs.file("class/hwmon/hwmon2/power1_input", "9000000\n");
        // A package label whose input cannot be read is no source.
        sysfs.file("class/hwmon/hwmon3/power1_label", "Package\n");
        sysfs.unreadable("class/hwmon/hwmon3/power1_input");
        assert_eq!(detect(sysfs.root()), None);
    }

    #[test]
    fn a_driver_asking_to_try_again_is_still_a_source() {
        assert!(is_source(Ok("60875087\n".into())));
        assert!(is_source(Err(io::ErrorKind::WouldBlock.into())));
        assert!(!is_source(Err(io::ErrorKind::PermissionDenied.into())));
        assert!(!is_source(Err(io::ErrorKind::NotFound.into())));
        assert!(!is_source(Ok("not a number".into())));
    }

    fn rapl_meter(sysfs: &Sysfs, range: u64) -> (CpuMeter, PathBuf) {
        let counter = rapl_domain(sysfs, "0\n", &range.to_string());
        let meter = CpuMeter::new(CpuSource::Rapl {
            path: counter.clone(),
            max_range_uj: range,
        });
        (meter, counter)
    }

    fn hwmon_meter(sysfs: &Sysfs) -> (CpuMeter, PathBuf) {
        let input = zenpower(sysfs, "RAPL_P_Package\n");
        let meter = CpuMeter::new(CpuSource::Hwmon {
            path: input.clone(),
        });
        (meter, input)
    }

    fn set(path: &Path, value: u64) {
        fs::write(path, format!("{value}\n")).unwrap();
    }

    fn after(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn rapl_counter_wraparound_is_handled() {
        let sysfs = Sysfs::new();
        let (mut meter, counter) = rapl_meter(&sysfs, 1_000_000_000);
        let start = Instant::now();

        set(&counter, 990_000_000);
        assert_eq!(meter.coverage_epoch(), 0);
        assert_eq!(
            basics(meter.sample(start)),
            Some((None, 0.0)),
            "the first reading only sets the baseline"
        );
        set(&counter, 999_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 1_000))),
            Some((Some(9.0), 9.0))
        );
        // The counter wrapped: 1 kJ - 999 J + 1 J = 2 J in the second.
        set(&counter, 1_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 2_000))),
            Some((Some(2.0), 11.0))
        );
        assert_eq!(
            meter.coverage_epoch(),
            0,
            "valid wraps keep complete coverage"
        );
        // The counter is gone: no reading, and no zero in its place.
        fs::remove_file(&counter).unwrap();
        assert_eq!(meter.sample(after(start, 3_000)), None);
    }

    #[test]
    fn hwmon_energy_is_reading_times_interval() {
        let sysfs = Sysfs::new();
        let (mut meter, input) = hwmon_meter(&sysfs);
        let start = Instant::now();

        set(&input, 50_000_000);
        assert_eq!(basics(meter.sample(start)), Some((Some(50.0), 0.0)));
        assert_eq!(
            meter.coverage_epoch(),
            0,
            "contiguous valid samples preserve coverage"
        );
        // A reading is the average power since the previous read: 70 W over
        // the second before it is 70 J, whatever the reading before said.
        set(&input, 70_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 1_000))),
            Some((Some(70.0), 70.0))
        );
        // 60 W over half a second: 30 J more.
        set(&input, 60_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 1_500))),
            Some((Some(60.0), 100.0))
        );
    }

    #[test]
    fn long_gap_is_not_integrated() {
        let sysfs = Sysfs::new();
        let (mut meter, input) = hwmon_meter(&sysfs);
        let start = Instant::now();
        set(&input, 50_000_000);
        meter.sample(start);

        // Exactly 5 s is still one interval: 50 W for 5 s.
        assert_eq!(meter.sample(after(start, 5_000)).unwrap().energy_j, 250.0);
        assert_eq!(meter.coverage_epoch(), 0);
        // Longer says nothing about what happened in between; the reading
        // becomes the new baseline.
        set(&input, 60_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 10_001))),
            Some((Some(60.0), 250.0))
        );
        assert_eq!(meter.coverage_epoch(), 1);
        assert_eq!(meter.sample(after(start, 11_001)).unwrap().energy_j, 310.0);
        assert_eq!(
            meter.coverage_epoch(),
            1,
            "resuming must preserve the earlier gap signal"
        );

        // A counter is exact, but over a long gap it may have wrapped more
        // than once: the same rule.
        let sysfs = Sysfs::new();
        let (mut meter, counter) = rapl_meter(&sysfs, 1_000_000_000);
        set(&counter, 1_000_000);
        meter.sample(start);
        set(&counter, 900_000_000);
        assert_eq!(basics(meter.sample(after(start, 5_001))), Some((None, 0.0)));
        assert_eq!(meter.coverage_epoch(), 1);
        set(&counter, 902_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 6_001))),
            Some((Some(2.0), 2.0))
        );
        assert_eq!(meter.coverage_epoch(), 1);
    }

    #[test]
    fn a_counter_that_restarts_is_not_energy() {
        // The range of the target machine's package counter.
        let sysfs = Sysfs::new();
        let (mut meter, counter) = rapl_meter(&sysfs, 262_143_328_850);
        let start = Instant::now();
        set(&counter, 5_000_000_000);
        meter.sample(start);
        set(&counter, 5_005_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 250))),
            Some((Some(20.0), 5.0))
        );

        // Across a suspend the counter restarts near zero, and the monotonic
        // clock did not run: read as a wrap this is 257 kJ in 250 ms. The
        // reading is the new baseline, and it is neither energy nor power.
        set(&counter, 1_000_000);
        assert_eq!(basics(meter.sample(after(start, 500))), Some((None, 5.0)));
        assert_eq!(
            meter.coverage_epoch(),
            1,
            "an impossible wrap is a coverage gap"
        );
        set(&counter, 6_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 750))),
            Some((Some(20.0), 10.0))
        );
        assert_eq!(meter.coverage_epoch(), 1);

        // The ceiling itself is still a package: 500 J in 250 ms is 2 kW.
        set(&counter, 506_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 1_000))),
            Some((Some(2_000.0), 510.0))
        );
        assert_eq!(
            meter.coverage_epoch(),
            1,
            "the plausible power ceiling is valid"
        );
        set(&counter, 1_006_000_001);
        assert_eq!(
            basics(meter.sample(after(start, 1_250))),
            Some((None, 510.0))
        );
        assert_eq!(meter.coverage_epoch(), 2);
    }

    #[test]
    fn an_implausible_hwmon_reading_is_dropped() {
        let sysfs = Sysfs::new();
        let (mut meter, input) = hwmon_meter(&sysfs);
        let start = Instant::now();
        set(&input, 50_000_000);
        meter.sample(start);
        assert_eq!(meter.sample(after(start, 250)).unwrap().energy_j, 12.5);

        // The driver took a restart of its counter for a wrap: 1e5 W.
        set(&input, 100_000_000_000);
        assert_eq!(basics(meter.sample(after(start, 500))), Some((None, 12.5)));
        assert_eq!(meter.coverage_epoch(), 1);
        set(&input, 50_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 750))),
            Some((Some(50.0), 25.0))
        );
        assert_eq!(meter.coverage_epoch(), 1);
        // 2 kW is the ceiling, and still a package.
        set(&input, 2_000_000_000);
        assert_eq!(
            basics(meter.sample(after(start, 1_000))),
            Some((Some(2_000.0), 525.0))
        );
    }

    #[test]
    fn reset_starts_over() {
        let sysfs = Sysfs::new();
        let (mut meter, input) = hwmon_meter(&sysfs);
        let start = Instant::now();
        set(&input, 50_000_000);
        meter.sample(start);
        assert_eq!(meter.sample(after(start, 1_000)).unwrap().energy_j, 50.0);

        meter.reset();
        assert_eq!(meter.coverage_epoch(), 1);
        // The next reading is a baseline again, not a step from before the reset.
        assert_eq!(
            basics(meter.sample(after(start, 2_000))),
            Some((Some(50.0), 0.0))
        );
        assert_eq!(meter.sample(after(start, 3_000)).unwrap().energy_j, 50.0);
        assert_eq!(meter.coverage_epoch(), 1);
    }

    #[test]
    fn an_unreadable_or_invalid_source_does_not_bridge_missing_energy() {
        for rapl in [false, true] {
            let sysfs = Sysfs::new();
            let (mut meter, path) = if rapl {
                rapl_meter(&sysfs, 1_000_000_000)
            } else {
                hwmon_meter(&sysfs)
            };
            let start = Instant::now();
            set(&path, 50_000_000);
            meter.sample(start);
            set(&path, 60_000_000);
            let before = meter.sample(after(start, 1000)).unwrap().energy_j;
            fs::write(&path, "not a reading\n").unwrap();
            assert_eq!(meter.sample(after(start, 2000)), None);
            assert_eq!(meter.coverage_epoch(), 1);
            set(&path, 80_000_000);
            assert_eq!(meter.sample(after(start, 3000)).unwrap().energy_j, before);
            assert_eq!(meter.coverage_epoch(), 1);
            set(&path, 90_000_000);
            let after_gap = meter.sample(after(start, 4000)).unwrap().energy_j;
            assert_eq!(after_gap, before + if rapl { 10.0 } else { 90.0 });
            assert_eq!(meter.coverage_epoch(), 1);
        }
    }

    #[test]
    fn explicitly_marked_gaps_and_clock_discontinuities_keep_energy_unmeasured() {
        let sysfs = Sysfs::new();
        let (mut meter, input) = hwmon_meter(&sysfs);
        let start = Instant::now();
        set(&input, 50_000_000);
        meter.sample(start);
        assert_eq!(meter.sample(after(start, 1000)).unwrap().energy_j, 50.0);
        meter.mark_gap();
        assert_eq!(meter.coverage_epoch(), 1);
        assert_eq!(meter.sample(after(start, 2000)).unwrap().energy_j, 50.0);
        assert_eq!(meter.sample(after(start, 3000)).unwrap().energy_j, 100.0);
        assert_eq!(meter.coverage_epoch(), 1);
        // Retrograde and zero-duration ticks cannot establish covered intervals.
        assert_eq!(meter.sample(after(start, 2500)).unwrap().energy_j, 100.0);
        assert_eq!(meter.coverage_epoch(), 2);
        assert_eq!(meter.sample(after(start, 2500)).unwrap().energy_j, 100.0);
        assert_eq!(meter.coverage_epoch(), 3);
        assert_eq!(meter.sample(after(start, 3500)).unwrap().energy_j, 150.0);
        assert_eq!(meter.coverage_epoch(), 3);
    }

    #[test]
    fn rapl_readings_outside_the_counter_range_are_not_a_valid_baseline() {
        let sysfs = Sysfs::new();
        let (mut meter, counter) = rapl_meter(&sysfs, 1_000_000_000);
        let start = Instant::now();
        set(&counter, 50_000_000);
        meter.sample(start);
        set(&counter, 60_000_000);
        assert_eq!(meter.sample(after(start, 1000)).unwrap().energy_j, 10.0);
        set(&counter, 1_000_000_001);
        assert_eq!(meter.sample(after(start, 2000)).unwrap().energy_j, 10.0);
        assert_eq!(meter.coverage_epoch(), 1);
        set(&counter, 80_000_000);
        assert_eq!(meter.sample(after(start, 3000)).unwrap().energy_j, 10.0);
        set(&counter, 90_000_000);
        assert_eq!(meter.sample(after(start, 4000)).unwrap().energy_j, 20.0);
        assert_eq!(meter.coverage_epoch(), 1);
    }

    #[test]
    #[ignore = "reads the real /sys of the machine it runs on"]
    fn live_host_power_on_this_machine() {
        let Some(source) = detect(Path::new("/sys")) else {
            println!("detected source: none");
            return;
        };
        println!("detected source: {source:?}");
        let mut meter = CpuMeter::new(source);
        println!("cpu_source: {}", meter.source_name());
        // The detection just read the file: zenpower would answer "try again".
        std::thread::sleep(Duration::from_millis(250));
        println!("first reading:  {:?}", meter.sample(Instant::now()));
        std::thread::sleep(Duration::from_secs(2));
        let second = meter.sample(Instant::now());
        println!("second reading: {second:?}");
        let second = second.expect("the source reads");
        assert!(second.power_w.unwrap() > 0.0);
        assert!(second.energy_j > 0.0);
    }
}
