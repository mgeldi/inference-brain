//! The rows of the ledger and the tiers that hold them.
//!
//! A [`Row`] is the energy of one owner over one bucket, as integers (millijoules, milliseconds,
//! deciwatts), so sums never drift. A [`Tier`] is a sorted list of rows at one resolution and the
//! owners they index: the fine tier (10 s, absolute seconds, the last two hours, memory only) and
//! one tier per UTC day (60 s, or 3600 s once compacted; seconds into the day). Start at
//! [`Tier::add`] (a tick lands in the row of its end time) and [`Tier::compacted`] (minutes into
//! hours with the sums unchanged). Pure; no clock is read.

use super::Owner;
use super::meter::Tick;
use crate::units::{f64_to_u64_saturating, saturating_u16, saturating_u32};

/// The most owners one bucket holds; a fifth folds into the bucket's last row, whose owner stays.
pub(crate) const MAX_OWNERS_PER_BUCKET: usize = 4;

/// What one owner used in one bucket.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Row {
    /// The bucket's start: seconds into its UTC day (a day tier), or absolute Unix seconds (the
    /// fine tier).
    pub start_s: u32,
    /// The owner, as an index into the tier's owners.
    pub owner: u16,
    pub cpu_mj: u64,
    pub gpu_mj: u64,
    /// The time the sampler ran, and the time each part was measured.
    pub recorded_ms: u32,
    pub cpu_ms: u32,
    pub gpu_ms: u32,
    /// The highest power of one tick, in tenths of a watt. The total's is the highest sum of the
    /// parts at one tick where both were measured, else the one part's.
    pub cpu_peak_dw: u32,
    pub gpu_peak_dw: u32,
    pub total_peak_dw: u32,
}

impl Row {
    /// The rows of the same bucket and owner are one: this one gains the other's figures.
    fn absorb(&mut self, other: &Row, limit_ms: u32) {
        self.cpu_mj = self.cpu_mj.saturating_add(other.cpu_mj);
        self.gpu_mj = self.gpu_mj.saturating_add(other.gpu_mj);
        self.recorded_ms = self.recorded_ms.saturating_add(other.recorded_ms);
        self.cpu_ms = self.cpu_ms.saturating_add(other.cpu_ms);
        self.gpu_ms = self.gpu_ms.saturating_add(other.gpu_ms);
        self.cpu_peak_dw = self.cpu_peak_dw.max(other.cpu_peak_dw);
        self.gpu_peak_dw = self.gpu_peak_dw.max(other.gpu_peak_dw);
        self.total_peak_dw = self.total_peak_dw.max(other.total_peak_dw);
        self.clamp(limit_ms);
    }

    /// Time never exceeds the bucket, and a part is never measured longer than the sampler ran.
    fn clamp(&mut self, limit_ms: u32) {
        self.recorded_ms = self.recorded_ms.min(limit_ms);
        self.cpu_ms = self.cpu_ms.min(self.recorded_ms);
        self.gpu_ms = self.gpu_ms.min(self.recorded_ms);
    }
}

/// The row one tick makes in its bucket.
fn row_of(tick: &Tick, start_s: u32, owner: u16) -> Row {
    let millis = |seconds: f64| saturating_u32(f64_to_u64_saturating((seconds * 1_000.0).round()));
    let millijoules = |joules: f64| f64_to_u64_saturating((joules * 1_000.0).round());
    let deciwatts = |watts: f64| saturating_u32(f64_to_u64_saturating((watts * 10.0).round()));
    let cpu = tick.cpu;
    let gpu = tick.gpu;
    let total_w = match (cpu, gpu) {
        (Some(cpu), Some(gpu)) => cpu.watts + gpu.watts,
        (Some(part), None) | (None, Some(part)) => part.watts,
        (None, None) => 0.0,
    };
    Row {
        start_s,
        owner,
        cpu_mj: cpu.map_or(0, |part| millijoules(part.joules)),
        gpu_mj: gpu.map_or(0, |part| millijoules(part.joules)),
        recorded_ms: millis(tick.seconds),
        cpu_ms: cpu.map_or(0, |part| millis(part.seconds)),
        gpu_ms: gpu.map_or(0, |part| millis(part.seconds)),
        cpu_peak_dw: cpu.map_or(0, |part| deciwatts(part.watts)),
        gpu_peak_dw: gpu.map_or(0, |part| deciwatts(part.watts)),
        total_peak_dw: deciwatts(total_w),
    }
}

/// Rows at one resolution, sorted by bucket start, and the owners they index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tier {
    /// The Unix second `start_s` counts from: the start of the UTC day, or 0.
    base_s: u64,
    resolution_s: u32,
    owners: Vec<Owner>,
    rows: Vec<Row>,
}

impl Tier {
    pub(crate) fn new(base_s: u64, resolution_s: u32) -> Self {
        Self {
            base_s,
            resolution_s,
            owners: Vec::new(),
            rows: Vec::new(),
        }
    }

    /// A tier over rows read from a file; the caller has validated them.
    pub(crate) fn from_parts(
        base_s: u64,
        resolution_s: u32,
        owners: Vec<Owner>,
        rows: Vec<Row>,
    ) -> Self {
        Self {
            base_s,
            resolution_s,
            owners,
            rows,
        }
    }

    #[cfg(test)]
    pub(crate) fn base_s(&self) -> u64 {
        self.base_s
    }

    pub(crate) fn resolution_s(&self) -> u32 {
        self.resolution_s
    }

    pub(crate) fn owners(&self) -> &[Owner] {
        &self.owners
    }

    pub(crate) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The most a bucket of this tier can have recorded, in milliseconds.
    fn limit_ms(&self) -> u32 {
        self.resolution_s.saturating_mul(1_000)
    }

    /// The start of a row in Unix milliseconds.
    pub(crate) fn start_ms(&self, row: &Row) -> u64 {
        self.base_s
            .saturating_add(u64::from(row.start_s))
            .saturating_mul(1_000)
    }

    /// The owner a row names.
    pub(crate) fn owner_of(&self, row: &Row) -> Option<&Owner> {
        self.owners.get(usize::from(row.owner))
    }

    /// The index of `owner`, added when it is new. A tier past `u16` owners (it cannot be, with
    /// a catalog) folds the rest into its last.
    fn owner_index(&mut self, owner: &Owner) -> u16 {
        let index = match self.owners.iter().position(|known| known == owner) {
            Some(index) => index,
            None if self.owners.len() < usize::from(u16::MAX) => {
                self.owners.push(owner.clone());
                self.owners.len() - 1
            }
            None => self.owners.len() - 1,
        };
        saturating_u16(u64::try_from(index).unwrap_or(u64::MAX))
    }

    /// Adds a tick to the row of its end time and owner, or starts that row.
    ///
    /// The bucket is the one that holds `tick.at_ms`. Of the owners in one bucket the first four
    /// get a row each; a fifth is added to the bucket's last row, whose owner stays. A row never
    /// holds more time than its bucket, and a part is never measured longer than the sampler ran.
    pub(crate) fn add(&mut self, tick: &Tick) {
        let at_s = (tick.at_ms / 1_000).saturating_sub(self.base_s);
        let width = u64::from(self.resolution_s.max(1));
        let start_s = saturating_u32(at_s / width * width);
        let owner = self.owner_index(&tick.owner);
        let row = row_of(tick, start_s, owner);
        self.place(row, self.limit_ms());
    }

    /// The rows of `other` into this tier, merged by bucket and owner: the figures are summed, so
    /// neither writer's rows are overwritten. `other` must stand on the same day (`base`); a tier
    /// of another day is skipped, not asserted on. Its rows are re-bucketed to this tier's
    /// resolution. When `after` is `Some`, only the rows whose bucket starts strictly after it are
    /// taken: the rows at or before it cover time the other writer already wrote to disk, and
    /// taking them would count that energy twice at a takeover.
    pub(crate) fn merge_after(&mut self, other: &Tier, after: Option<u32>) {
        if self.base_s != other.base_s {
            return;
        }
        let resolution = u64::from(self.resolution_s.max(1));
        let limit_ms = self.limit_ms();
        for row in other.rows() {
            let start_s = u64::from(row.start_s) / resolution * resolution;
            if after.is_some_and(|after| start_s <= u64::from(after)) {
                continue;
            }
            let Some(owner) = other.owner_of(row) else {
                continue;
            };
            let owner = self.owner_index(owner);
            let mut row = *row;
            row.start_s = saturating_u32(start_s);
            row.owner = owner;
            self.place(row, limit_ms);
        }
    }

    /// Puts `row` into the tier: into the row of its bucket and owner when there is one (the
    /// figures are summed), else as a new row, else into the bucket's last row at the owners' cap.
    fn place(&mut self, row: Row, limit_ms: u32) {
        let after = self
            .rows
            .partition_point(|known| known.start_s <= row.start_s);
        let first = self.rows[..after]
            .iter()
            .rposition(|known| known.start_s < row.start_s)
            .map_or(0, |before| before + 1);
        let same = &mut self.rows[first..after];
        if let Some(found) = same.iter_mut().find(|known| known.owner == row.owner) {
            found.absorb(&row, limit_ms);
        } else if same.len() >= MAX_OWNERS_PER_BUCKET {
            if let Some(last) = same.last_mut() {
                last.absorb(&row, limit_ms);
            }
        } else {
            let mut row = row;
            row.clamp(limit_ms);
            self.rows.insert(after, row);
        }
    }

    /// Drops the rows that start before the Unix second `cutoff_s`, and the owners nothing names.
    pub(crate) fn drop_before(&mut self, cutoff_s: u64) {
        let base = self.base_s;
        let kept = self
            .rows
            .partition_point(|row| base.saturating_add(u64::from(row.start_s)) < cutoff_s);
        if kept > 0 {
            self.rows.drain(..kept);
            self.prune_owners();
        }
    }

    /// Removes the owners no row names and renumbers the rows.
    fn prune_owners(&mut self) {
        let mut used = vec![false; self.owners.len()];
        for row in &self.rows {
            if let Some(flag) = used.get_mut(usize::from(row.owner)) {
                *flag = true;
            }
        }
        let mut renumber = vec![0u16; self.owners.len()];
        let mut kept = Vec::new();
        for (index, owner) in self.owners.drain(..).enumerate() {
            if used[index] {
                renumber[index] = saturating_u16(u64::try_from(kept.len()).unwrap_or(u64::MAX));
                kept.push(owner);
            }
        }
        for row in &mut self.rows {
            row.owner = renumber[usize::from(row.owner)];
        }
        self.owners = kept;
    }

    /// The same energy and time at one hour per row: the rows of an hour and an owner summed, the
    /// peaks kept, the owners kept as they are. The sums do not change.
    pub(crate) fn compacted(&self) -> Self {
        const HOUR_S: u32 = 3_600;
        let mut hours = Self::new(self.base_s, HOUR_S);
        hours.owners.clone_from(&self.owners);
        for row in &self.rows {
            let start_s = row.start_s / HOUR_S * HOUR_S;
            let limit_ms = hours.limit_ms();
            let key = Row { start_s, ..*row };
            let at = hours
                .rows
                .partition_point(|known| (known.start_s, known.owner) < (start_s, row.owner));
            match hours.rows.get_mut(at) {
                Some(found) if (found.start_s, found.owner) == (start_s, row.owner) => {
                    found.absorb(&key, limit_ms);
                }
                _ => hours.rows.insert(at, key),
            }
        }
        hours
    }
}
