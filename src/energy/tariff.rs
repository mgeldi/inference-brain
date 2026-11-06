//! The electricity tariff: a price timeline, the rules that change it, and its file.
//!
//! [`PricePerKwh`] and [`Currency`] are the validators of a price a person types; the desktop's
//! preferences re-export them (`desktop::energy_price`), so one validator serves the daemon, the
//! window and the terminal. A [`Tariff`] is one currency and a sorted list of steps, the first at
//! 0: the first price ever applies to the whole history, a later one from the moment it is set
//! (or to the whole history when asked), and a different currency applies to the whole history.
//! [`apply`] is the one function that changes a timeline; [`load`] and [`save`] are its file
//! (`<energy dir>/tariff.json`, written atomically, deleted by a clear). Start at [`apply`].
//! Pure apart from the file functions; no clock is read.

use crate::platform::fs::{Mode, write_atomic};
use crate::protocol::energy::{AppliesWord, PriceStepDto, TariffDto, TariffRequest};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// The most steps one timeline holds.
pub(crate) const MAX_STEPS: usize = 256;

/// Why a price or a currency was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PriceError {
    /// The amount is not a number (`NaN` or infinite).
    #[error("the price of a kilowatt hour must be a number")]
    NotANumber,
    /// The amount is below zero.
    #[error("the price of a kilowatt hour cannot be negative")]
    Negative,
    /// The amount is more than any tariff: a typo, not a price.
    #[error("the price of a kilowatt hour cannot be more than {max}", max = PricePerKwh::MAX)]
    TooHigh,
    /// The currency is not three letters.
    #[error("a currency is a code of three letters")]
    NotACurrency,
}

/// The price of one kilowatt hour, in the currency beside it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PricePerKwh(f64);

impl PricePerKwh {
    /// The most a kilowatt hour can cost for a field to accept it. The window's price dialog
    /// refuses the same number (`MAX_PRICE` of `screens/activity/price.ts`).
    pub const MAX: f64 = 10.0;

    /// `amount` as a price, or why it is not one. Zero is a price (a tariff that is free).
    pub fn new(amount: f64) -> Result<Self, PriceError> {
        if !amount.is_finite() {
            Err(PriceError::NotANumber)
        } else if amount < 0.0 {
            Err(PriceError::Negative)
        } else if amount > Self::MAX {
            Err(PriceError::TooHigh)
        } else {
            Ok(Self(amount))
        }
    }

    /// The amount.
    pub fn get(self) -> f64 {
        self.0
    }
}

impl<'de> Deserialize<'de> for PricePerKwh {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(f64::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

/// A currency code: three ASCII letters, kept in capitals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Currency([u8; 3]);

impl Currency {
    /// The code as text.
    pub fn as_str(&self) -> &str {
        // the three bytes are ASCII capitals by construction
        std::str::from_utf8(&self.0).unwrap_or("EUR")
    }
}

impl Default for Currency {
    /// The euro: the currency of the price a person is first asked for.
    fn default() -> Self {
        Self(*b"EUR")
    }
}

impl FromStr for Currency {
    type Err = PriceError;

    fn from_str(code: &str) -> Result<Self, Self::Err> {
        let bytes = code.trim().as_bytes();
        let Ok(letters) = <[u8; 3]>::try_from(bytes) else {
            return Err(PriceError::NotACurrency);
        };
        if !letters.iter().all(u8::is_ascii_alphabetic) {
            return Err(PriceError::NotACurrency);
        }
        Ok(Self(letters.map(|letter| letter.to_ascii_uppercase())))
    }
}

impl std::fmt::Display for Currency {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for Currency {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Currency {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        code.parse().map_err(serde::de::Error::custom)
    }
}

/// One step of the timeline: `per_kwh` holds from `from_ms` until the next step.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct PriceStep {
    pub from_ms: u64,
    pub per_kwh: PricePerKwh,
}

/// The price timeline: one currency, steps sorted by `from_ms`, the first at 0, one to
/// [`MAX_STEPS`] of them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tariff {
    currency: Currency,
    steps: Vec<PriceStep>,
}

impl Tariff {
    /// A timeline of one price that holds for the whole history.
    pub(crate) fn flat(currency: Currency, per_kwh: PricePerKwh) -> Self {
        Self {
            currency,
            steps: vec![PriceStep {
                from_ms: 0,
                per_kwh,
            }],
        }
    }

    pub(crate) fn currency(&self) -> Currency {
        self.currency
    }

    #[cfg(test)]
    pub(crate) fn steps(&self) -> &[PriceStep] {
        &self.steps
    }

    /// The price in force now: the last step. A timeline is never empty.
    pub(crate) fn current(&self) -> PriceStep {
        self.steps.last().copied().unwrap_or(PriceStep {
            from_ms: 0,
            per_kwh: PricePerKwh(0.0),
        })
    }

    /// The price at `t_ms`: the last step that began at or before it.
    pub(crate) fn price_at(&self, t_ms: u64) -> f64 {
        let after = self.steps.partition_point(|step| step.from_ms <= t_ms);
        after
            .checked_sub(1)
            .and_then(|index| self.steps.get(index))
            .map_or(0.0, |step| step.per_kwh.get())
    }

    /// The timeline as `GET /energy/tariff` states it.
    pub(crate) fn dto(&self, revision: u64) -> TariffDto {
        let current = self.current();
        TariffDto {
            currency: Some(self.currency.to_string()),
            steps: self.steps.iter().map(step_dto).collect(),
            current: Some(crate::protocol::energy::CurrentPriceDto {
                per_kwh: current.per_kwh.get(),
                since_ms: current.from_ms,
            }),
            revision,
        }
    }

    /// The steps that matter to the range `[from_ms, to_ms)`: the one in force at its start and
    /// every one that begins inside it.
    pub(crate) fn steps_overlapping(&self, from_ms: u64, to_ms: u64) -> Vec<PriceStepDto> {
        let first = self
            .steps
            .partition_point(|step| step.from_ms <= from_ms)
            .saturating_sub(1);
        self.steps
            .iter()
            .skip(first)
            .take_while(|step| step.from_ms < to_ms || step.from_ms <= from_ms)
            .map(step_dto)
            .collect()
    }
}

fn step_dto(step: &PriceStep) -> PriceStepDto {
    PriceStepDto {
        from_ms: step.from_ms,
        per_kwh: step.per_kwh.get(),
    }
}

/// The document of "no tariff": what `GET /energy/tariff` answers without a price.
pub(crate) fn empty_dto(revision: u64) -> TariffDto {
    TariffDto {
        currency: None,
        steps: Vec::new(),
        current: None,
        revision,
    }
}

/// From when a new price holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Applies {
    FromNow,
    WholeHistory,
}

/// A change to the timeline.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TariffChange {
    Set {
        per_kwh: PricePerKwh,
        currency: Currency,
        applies: Applies,
        /// Only when there is no tariff yet (the clients' one-time migrations).
        if_absent: bool,
    },
    Clear,
}

/// Why a request body is no change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RequestError {
    #[error(transparent)]
    Price(#[from] PriceError),
    #[error("a request sets a price (`per_kwh`) or clears it (`clear`)")]
    NothingToDo,
    #[error("a request that clears the price carries no other key")]
    ClearWithPrice,
}

impl TariffChange {
    /// The change a validated `POST /energy/tariff` body asks for. The currency is the euro unless
    /// the body names one.
    pub(crate) fn from_request(request: &TariffRequest) -> Result<Self, RequestError> {
        if request.clear {
            let carries_more = request.per_kwh.is_some() || request.currency.is_some();
            return if carries_more {
                Err(RequestError::ClearWithPrice)
            } else {
                Ok(Self::Clear)
            };
        }
        let amount = request.per_kwh.ok_or(RequestError::NothingToDo)?;
        let currency = match request.currency.as_deref() {
            Some(code) => code.parse()?,
            None => Currency::default(),
        };
        Ok(Self::Set {
            per_kwh: PricePerKwh::new(amount)?,
            currency,
            applies: match request.applies {
                AppliesWord::FromNow => Applies::FromNow,
                AppliesWord::WholeHistory => Applies::WholeHistory,
            },
            if_absent: request.if_absent,
        })
    }
}

/// Whether a change moved the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Applied {
    Changed,
    Unchanged,
}

/// Why a change is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum TariffError {
    #[error("a new currency applies to the whole history")]
    CurrencyNeedsWholeHistory,
    #[error("the price history holds {max} changes at most")]
    Full { max: usize },
}

impl TariffError {
    /// The stable word the 409 carries.
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::CurrencyNeedsWholeHistory => "currency_needs_whole_history",
            Self::Full { .. } => "tariff_full",
        }
    }
}

/// The timeline after `change` at `now_ms`, and whether it moved.
///
/// The first price covers the whole history; a `FromNow` price adds a step at `now_ms` (or, when
/// the clock went back, replaces the last one), unless it is the price already in force; a
/// `WholeHistory` price, or a clear, replaces the timeline.
pub(crate) fn apply(
    current: Option<Tariff>,
    change: &TariffChange,
    now_ms: u64,
) -> Result<(Option<Tariff>, Applied), TariffError> {
    let (per_kwh, currency, applies, if_absent) = match change {
        TariffChange::Clear => {
            let applied = if current.is_some() {
                Applied::Changed
            } else {
                Applied::Unchanged
            };
            return Ok((None, applied));
        }
        TariffChange::Set {
            per_kwh,
            currency,
            applies,
            if_absent,
        } => (*per_kwh, *currency, *applies, *if_absent),
    };
    let Some(mut tariff) = current else {
        return Ok((Some(Tariff::flat(currency, per_kwh)), Applied::Changed));
    };
    if if_absent {
        return Ok((Some(tariff), Applied::Unchanged));
    }
    if applies == Applies::WholeHistory {
        return Ok((Some(Tariff::flat(currency, per_kwh)), Applied::Changed));
    }
    if currency != tariff.currency {
        return Err(TariffError::CurrencyNeedsWholeHistory);
    }
    let applied = from_now(&mut tariff, per_kwh, now_ms)?;
    Ok((Some(tariff), applied))
}

/// A `FromNow` price on an existing timeline of the same currency.
fn from_now(
    tariff: &mut Tariff,
    per_kwh: PricePerKwh,
    now_ms: u64,
) -> Result<Applied, TariffError> {
    let last = tariff.current();
    if last.per_kwh == per_kwh {
        return Ok(Applied::Unchanged);
    }
    if now_ms <= last.from_ms {
        if let Some(step) = tariff.steps.last_mut() {
            step.per_kwh = per_kwh;
        }
        return Ok(Applied::Changed);
    }
    if tariff.steps.len() >= MAX_STEPS {
        return Err(TariffError::Full { max: MAX_STEPS });
    }
    tariff.steps.push(PriceStep {
        from_ms: now_ms,
        per_kwh,
    });
    Ok(Applied::Changed)
}

/// What the file of the tariff could not do.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TariffFileError {
    #[error("cannot read {}: {source}", .path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("{} is not a tariff: {source}", .path.display())]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("{} is not a tariff: {reason}", .path.display())]
    Invalid { path: PathBuf, reason: &'static str },
    #[error("cannot write {}: {source}", .path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("cannot remove {}: {source}", .path.display())]
    Remove { path: PathBuf, source: io::Error },
}

/// The file's document.
#[derive(Serialize, Deserialize)]
struct TariffFile {
    schema: u32,
    currency: Currency,
    steps: Vec<PriceStep>,
}

const SCHEMA: u32 = 1;

/// The tariff in the file at `path`; `Ok(None)` when there is no file. A file that is
/// unreadable, invalid or unsorted is an error: there is no tariff then.
pub(crate) fn load(path: &Path) -> Result<Option<Tariff>, TariffFileError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(TariffFileError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let file: TariffFile =
        serde_json::from_str(&text).map_err(|source| TariffFileError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
    let invalid = |reason| TariffFileError::Invalid {
        path: path.to_path_buf(),
        reason,
    };
    if file.schema != SCHEMA {
        return Err(invalid("its schema is not 1"));
    }
    if file.steps.is_empty() || file.steps.len() > MAX_STEPS {
        return Err(invalid("it holds no steps, or too many"));
    }
    if file.steps.first().map(|step| step.from_ms) != Some(0) {
        return Err(invalid("its first step does not begin at 0"));
    }
    if file
        .steps
        .windows(2)
        .any(|pair| pair[0].from_ms >= pair[1].from_ms)
    {
        return Err(invalid("its steps are not in order"));
    }
    Ok(Some(Tariff {
        currency: file.currency,
        steps: file.steps,
    }))
}

/// Writes `tariff` to `path` atomically; `None` deletes the file (a missing file is no error).
pub(crate) fn save(path: &Path, tariff: Option<&Tariff>) -> Result<(), TariffFileError> {
    let Some(tariff) = tariff else {
        return match std::fs::remove_file(path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                Err(TariffFileError::Remove {
                    path: path.to_path_buf(),
                    source,
                })
            }
            _ => Ok(()),
        };
    };
    let file = TariffFile {
        schema: SCHEMA,
        currency: tariff.currency,
        steps: tariff.steps.clone(),
    };
    let mut bytes = crate::protocol::to_json(&file).into_bytes();
    bytes.push(b'\n');
    write_atomic(path, &bytes, Mode::Private).map_err(|source| TariffFileError::Write {
        path: path.to_path_buf(),
        source,
    })
}
