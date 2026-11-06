//! A history answer: the rows of a range, bucketed, priced and summed.
//!
//! [`history`] gathers the rows of `[from, to)` (the fine tier for ten-second steps, otherwise
//! today's rows in memory and every day file the range touches), puts each row into the bucket
//! whose `[start, end)` holds the row's start, prices it at the price in force when it began, and
//! builds the document of `protocol::energy`. The step asked for is served coarser when the data
//! is (see [`served_step`]); hours, days and months follow the local wall clock through the
//! injected [`Env::offset`]; fixed steps are aligned to the epoch. A part nobody measured is
//! `null`, never 0. Start at [`history`]. The files are read here, so no lock of the ledger
//! may be held by the caller; the rows of the ledger arrive as a [`Snapshot`], a copy.

use super::EnergyError;
use super::buckets::{Row, Tier};
use super::calendar::{self, Offset, Unit};
use super::store::{Damaged, DayFiles, Loaded, MINUTE_DAYS};
use super::tariff::Tariff;
use super::{Owner, round_to};
use crate::protocol::energy::{
    BucketDto, EnergyHistoryDto, FiguresDto, HistoryQuery, MAX_BUCKETS, OwnerDto, OwnerKind,
    SourcesDto, Step, TotalsDto,
};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// The fine tier is kept this long, in milliseconds.
const FINE_KEEP_MS: u64 = 2 * 3_600_000;
const MJ_PER_WH: f64 = 3_600_000.0;

/// What a history answer reads from the world besides the rows.
pub(crate) struct Env<'a> {
    pub now_ms: u64,
    /// Seconds east of UTC at a Unix second: the local zone.
    pub offset: Offset<'a>,
    /// The display name of a model key, when the catalog still has it.
    pub names: &'a dyn Fn(&str) -> Option<String>,
}

/// A copy of what the ledger holds, taken under its lock.
pub(crate) struct Snapshot {
    /// The fine tier, for a ten-second answer.
    pub fine: Option<Tier>,
    /// Today and the days that wait to be written, for the other steps.
    pub days: Vec<(i64, Tier)>,
    pub tariff: Option<Tariff>,
    pub sources: SourcesDto,
}

/// The step the data can serve for `query`: ten seconds only within the fine tier, minutes only
/// within the days that are still minutes; hours beyond.
pub(crate) fn served_step(query: &HistoryQuery, now_ms: u64) -> Step {
    let mut step = query.step;
    if step == Step::TenSeconds && query.from_ms < now_ms.saturating_sub(FINE_KEEP_MS) {
        step = Step::Minute;
    }
    if matches!(step, Step::Minute | Step::FiveMinutes) {
        let first_day = calendar::utc_day(now_ms) - MINUTE_DAYS;
        let first_ms = u64::try_from(calendar::day_start_s(first_day)).unwrap_or(0) * 1_000;
        if query.from_ms < first_ms {
            step = Step::Hour;
        }
    }
    step
}

/// The buckets of an answer, as the Unix milliseconds their edges stand at: bucket `i` is
/// `[edges[i], edges[i + 1])`.
struct Buckets {
    edges: Vec<u64>,
    /// The end of the range, aligned up to the step.
    to_ms: u64,
}

impl Buckets {
    fn first_ms(&self) -> u64 {
        self.edges.first().copied().unwrap_or(0)
    }

    fn len(&self) -> usize {
        self.edges.len().saturating_sub(1)
    }

    fn end_ms(&self) -> u64 {
        self.edges.last().copied().unwrap_or(0)
    }

    /// The bucket whose `[start, end)` holds `at_ms`.
    fn index_of(&self, at_ms: u64) -> Option<usize> {
        if at_ms < self.first_ms() || at_ms >= self.end_ms() {
            return None;
        }
        Some(self.edges.partition_point(|edge| *edge <= at_ms) - 1)
    }
}

/// The local-calendar unit of a step, if it has one.
fn unit_of(step: Step) -> Option<Unit> {
    match step {
        Step::Hour => Some(Unit::Hour),
        Step::Day => Some(Unit::Day),
        Step::Month => Some(Unit::Month),
        Step::TenSeconds | Step::Minute | Step::FiveMinutes => None,
    }
}

/// The edges of the buckets that start before the end of the range or before now, and the end of
/// the range aligned up. More than [`MAX_BUCKETS`] is an error.
fn buckets(
    query: &HistoryQuery,
    step: Step,
    now_ms: u64,
    offset: Offset<'_>,
) -> Result<Buckets, EnergyError> {
    let stop_ms = query.to_ms.min(now_ms);
    match (step.fixed_seconds(), unit_of(step)) {
        (Some(seconds), _) => fixed_buckets(query, seconds * 1_000, stop_ms),
        (None, Some(unit)) => local_buckets(query, unit, stop_ms, offset),
        (None, None) => Ok(Buckets {
            edges: Vec::new(),
            to_ms: query.to_ms,
        }),
    }
}

fn too_many(count: usize) -> EnergyError {
    EnergyError::TooManyBuckets {
        count,
        max: MAX_BUCKETS,
    }
}

fn fixed_buckets(
    query: &HistoryQuery,
    width_ms: u64,
    stop_ms: u64,
) -> Result<Buckets, EnergyError> {
    let start = query.from_ms / width_ms * width_ms;
    let to_ms = query.to_ms.div_ceil(width_ms) * width_ms;
    let count =
        usize::try_from(stop_ms.saturating_sub(start).div_ceil(width_ms)).unwrap_or(usize::MAX);
    if count > MAX_BUCKETS {
        return Err(too_many(count));
    }
    let edges = (0..=count)
        .map(|index| start + width_ms * u64::try_from(index).unwrap_or(0))
        .collect();
    Ok(Buckets { edges, to_ms })
}

fn local_buckets(
    query: &HistoryQuery,
    unit: Unit,
    stop_ms: u64,
    offset: Offset<'_>,
) -> Result<Buckets, EnergyError> {
    let seconds = |ms: u64| i64::try_from(ms / 1_000).unwrap_or(i64::MAX);
    let millis = |s: i64| u64::try_from(s).unwrap_or(0) * 1_000;
    let start = calendar::align_down(seconds(query.from_ms), unit, offset);
    let last = calendar::align_down(seconds(query.to_ms), unit, offset);
    let to = if millis(last) == query.to_ms {
        last
    } else {
        calendar::next_boundary(last, unit, offset)
    };
    let stop = seconds(stop_ms);
    let mut edges = vec![millis(start)];
    let mut edge = start;
    while edge < stop {
        if edges.len() > MAX_BUCKETS {
            return Err(too_many(edges.len()));
        }
        edge = calendar::next_boundary(edge, unit, offset);
        edges.push(millis(edge));
    }
    Ok(Buckets {
        edges,
        to_ms: millis(to),
    })
}

/// What a bucket, an owner or the whole range has summed up.
#[derive(Clone, Debug, Default)]
struct Sum {
    cpu_mj: u64,
    gpu_mj: u64,
    recorded_ms: u64,
    cpu_ms: u64,
    gpu_ms: u64,
    cpu_peak_dw: u32,
    gpu_peak_dw: u32,
    total_peak_dw: u32,
    /// The price of each row's energy at its own start, summed.
    cpu_cost: f64,
    gpu_cost: f64,
}

impl Sum {
    fn add(&mut self, row: &Row, price: Option<f64>) {
        self.cpu_mj += row.cpu_mj;
        self.gpu_mj += row.gpu_mj;
        self.recorded_ms += u64::from(row.recorded_ms);
        self.cpu_ms += u64::from(row.cpu_ms);
        self.gpu_ms += u64::from(row.gpu_ms);
        self.cpu_peak_dw = self.cpu_peak_dw.max(row.cpu_peak_dw);
        self.gpu_peak_dw = self.gpu_peak_dw.max(row.gpu_peak_dw);
        self.total_peak_dw = self.total_peak_dw.max(row.total_peak_dw);
        if let Some(price) = price {
            self.cpu_cost += row.cpu_mj as f64 / MJ_PER_WH / 1_000.0 * price;
            self.gpu_cost += row.gpu_mj as f64 / MJ_PER_WH / 1_000.0 * price;
        }
    }

    fn cpu_wh(&self) -> Option<f64> {
        (self.cpu_ms > 0).then(|| self.cpu_mj as f64 / MJ_PER_WH)
    }

    fn gpu_wh(&self) -> Option<f64> {
        (self.gpu_ms > 0).then(|| self.gpu_mj as f64 / MJ_PER_WH)
    }

    fn total_wh(&self) -> Option<f64> {
        sum_of(self.cpu_wh(), self.gpu_wh())
    }

    /// The cost of a part, when there is a price and the part was measured.
    fn cost(wh: Option<f64>, cost: f64, priced: bool) -> Option<f64> {
        wh.filter(|_| priced).map(|_| cost)
    }

    fn total_cost(&self, priced: bool) -> Option<f64> {
        sum_of(
            Self::cost(self.cpu_wh(), self.cpu_cost, priced),
            Self::cost(self.gpu_wh(), self.gpu_cost, priced),
        )
    }

    fn figures(&self, priced: bool) -> FiguresDto {
        let mean = |wh: Option<f64>, ms: u64| wh.map(|wh| wh * 3_600.0 / (ms as f64 / 1_000.0));
        let cpu_mean = mean(self.cpu_wh(), self.cpu_ms);
        let gpu_mean = mean(self.gpu_wh(), self.gpu_ms);
        let peak = |dw: u32, on: bool| on.then(|| f64::from(dw) / 10.0);
        FiguresDto {
            cpu_wh: self.cpu_wh().map(|wh| round_to(wh, 4)),
            gpu_wh: self.gpu_wh().map(|wh| round_to(wh, 4)),
            total_wh: self.total_wh().map(|wh| round_to(wh, 4)),
            cpu_cost: Self::cost(self.cpu_wh(), self.cpu_cost, priced).map(|c| round_to(c, 6)),
            gpu_cost: Self::cost(self.gpu_wh(), self.gpu_cost, priced).map(|c| round_to(c, 6)),
            total_cost: self.total_cost(priced).map(|cost| round_to(cost, 6)),
            cpu_mean_w: cpu_mean.map(|watts| round_to(watts, 1)),
            gpu_mean_w: gpu_mean.map(|watts| round_to(watts, 1)),
            total_mean_w: sum_of(cpu_mean, gpu_mean).map(|watts| round_to(watts, 1)),
            cpu_peak_w: peak(self.cpu_peak_dw, self.cpu_ms > 0),
            gpu_peak_w: peak(self.gpu_peak_dw, self.gpu_ms > 0),
            total_peak_w: peak(self.total_peak_dw, self.cpu_ms > 0 || self.gpu_ms > 0),
            recorded_s: whole_seconds(self.recorded_ms),
            cpu_s: whole_seconds(self.cpu_ms),
            gpu_s: whole_seconds(self.gpu_ms),
        }
    }
}

/// The sum of the parts that are known, `None` when none is.
fn sum_of(cpu: Option<f64>, gpu: Option<f64>) -> Option<f64> {
    match (cpu, gpu) {
        (None, None) => None,
        (cpu, gpu) => Some(cpu.unwrap_or(0.0) + gpu.unwrap_or(0.0)),
    }
}

fn whole_seconds(ms: u64) -> u64 {
    (ms + 500) / 1_000
}

/// The tiers an answer reads: the snapshot's, and the day files of the range that it does not
/// hold. A file that cannot be used, or has rows that failed their checks, is read as what it can
/// give (nothing, or the rows that passed) and told in the second list.
fn tiers<'a>(
    snapshot: &'a Snapshot,
    files: Option<&DayFiles>,
    buckets: &Buckets,
    step: Step,
) -> (Vec<Cow<'a, Tier>>, Vec<Damaged>) {
    if step == Step::TenSeconds {
        return (
            snapshot.fine.iter().map(Cow::Borrowed).collect(),
            Vec::new(),
        );
    }
    let mut tiers: Vec<Cow<'a, Tier>> = snapshot
        .days
        .iter()
        .map(|(_, tier)| Cow::Borrowed(tier))
        .collect();
    let mut damaged = Vec::new();
    let (first, last) = (
        calendar::utc_day(buckets.first_ms()),
        calendar::utc_day(buckets.end_ms().saturating_sub(1)),
    );
    for day in files.map(DayFiles::days).unwrap_or_default() {
        let held = snapshot.days.iter().any(|(known, _)| *known == day);
        if held || day < first || day > last {
            continue;
        }
        match files.map(|files| files.load_day(day)) {
            Some(Loaded::Day { tier, dropped }) => {
                if dropped > 0 {
                    damaged.push(Damaged {
                        day,
                        what: format!("has {dropped} rows that failed their checks"),
                    });
                }
                tiers.push(Cow::Owned(tier));
            }
            Some(Loaded::Refused(reason)) => damaged.push(Damaged {
                day,
                what: format!("cannot be used: {reason}"),
            }),
            Some(Loaded::Missing) | None => {}
        }
    }
    (tiers, damaged)
}

/// The sums of every bucket, of every owner and of the range.
struct Sums {
    buckets: Vec<Sum>,
    owners: BTreeMap<Owner, Sum>,
    total: Sum,
}

impl Sums {
    fn add_tier(&mut self, tier: &Tier, range: &Buckets, tariff: Option<&Tariff>, now_ms: u64) {
        for row in tier.rows() {
            let start_ms = tier.start_ms(row);
            let Some(index) = range.index_of(start_ms).filter(|_| start_ms < now_ms) else {
                continue;
            };
            let price = tariff.map(|tariff| tariff.price_at(start_ms));
            if let Some(bucket) = self.buckets.get_mut(index) {
                bucket.add(row, price);
            }
            self.total.add(row, price);
            if let Some(owner) = tier.owner_of(row) {
                self.add_owner(owner, row, price);
            }
        }
    }

    fn add_owner(&mut self, owner: &Owner, row: &Row, price: Option<f64>) {
        if let Some(sum) = self.owners.get_mut(owner) {
            sum.add(row, price);
        } else {
            let mut sum = Sum::default();
            sum.add(row, price);
            self.owners.insert(owner.clone(), sum);
        }
    }
}

/// The owners that recorded anything, the biggest consumer first; a tie by owner.
fn owner_dtos(sums: &Sums, priced: bool, names: &dyn Fn(&str) -> Option<String>) -> Vec<OwnerDto> {
    let mut owners: Vec<(&Owner, &Sum)> = sums
        .owners
        .iter()
        .filter(|(_, sum)| sum.recorded_ms > 0)
        .collect();
    owners.sort_by(|(left_owner, left), (right_owner, right)| {
        let key = |sum: &Sum| sum.total_wh().unwrap_or(f64::NEG_INFINITY);
        key(right)
            .total_cmp(&key(left))
            .then_with(|| left_owner.cmp(right_owner))
    });
    owners
        .into_iter()
        .map(|(owner, sum)| {
            let (kind, model) = match owner {
                Owner::None => (OwnerKind::None, None),
                Owner::Lent => (OwnerKind::Lent, None),
                Owner::Model(key) => (OwnerKind::Model, Some(key.clone())),
            };
            let figures = sum.figures(priced);
            OwnerDto {
                kind,
                name: model
                    .as_deref()
                    .map(|key| names(key).unwrap_or_else(|| key.to_owned())),
                model,
                cpu_wh: figures.cpu_wh,
                gpu_wh: figures.gpu_wh,
                total_wh: figures.total_wh,
                total_cost: figures.total_cost,
                recorded_s: figures.recorded_s,
            }
        })
        .collect()
}

/// What a history answer is made of: the document, and the day files it could not fully read.
pub(crate) struct Answer {
    pub dto: EnergyHistoryDto,
    pub damaged: Vec<Damaged>,
}

/// The answer to `query` over `snapshot` and the day files, at `env.now_ms`.
pub(crate) fn history(
    snapshot: &Snapshot,
    files: Option<&DayFiles>,
    query: HistoryQuery,
    env: &Env<'_>,
) -> Result<Answer, EnergyError> {
    let step = served_step(&query, env.now_ms);
    let range = buckets(&query, step, env.now_ms, env.offset)?;
    let mut sums = Sums {
        buckets: vec![Sum::default(); range.len()],
        owners: BTreeMap::new(),
        total: Sum::default(),
    };
    let tariff = snapshot.tariff.as_ref();
    let (read, damaged) = tiers(snapshot, files, &range, step);
    for tier in &read {
        sums.add_tier(tier, &range, tariff, env.now_ms);
    }
    let priced = tariff.is_some();
    // Up to the aligned end, as the buckets reach it, so that the time recorded never exceeds it.
    let span_ms = range.to_ms.min(env.now_ms).saturating_sub(range.first_ms());
    let dto = EnergyHistoryDto {
        from_ms: range.first_ms(),
        to_ms: range.to_ms,
        step,
        now_ms: env.now_ms,
        sources: snapshot.sources,
        currency: tariff.map(|tariff| tariff.currency().to_string()),
        prices: tariff.map_or_else(Vec::new, |tariff| {
            tariff.steps_overlapping(range.first_ms(), range.to_ms)
        }),
        totals: TotalsDto {
            figures: sums.total.figures(priced),
            span_s: span_ms / 1_000,
        },
        buckets: range
            .edges
            .windows(2)
            .zip(&sums.buckets)
            .map(|(edges, sum)| BucketDto {
                start_ms: edges[0],
                end_ms: edges[1],
                figures: sum.figures(priced),
            })
            .collect(),
        owners: owner_dtos(&sums, priced, env.names),
    };
    Ok(Answer { dto, damaged })
}
