//! The total parameters of a model, as the header of its GGUF file states them.
//!
//! The Models screen ranks a model by what it is, and what a model is can be told by its **total**
//! parameters: a mixture of experts that reads six billion of them per token is still a model of
//! many times that. The catalog's `active_parameters_b` is the active share, so the `/models` row
//! also carries `total_parameters_b`, which [`total_of`] works out of the artifact's own header and
//! the supervisor's memoised read of the artifact hands to the row (`supervisor::kv_shapes`).
//!
//! Three witnesses, in this order:
//!
//! 1. `general.parameter_count`, when a converter states the total as a number.
//! 2. `general.size_label`, the size class the converter wrote: `27B`, `1.7B`, `80B-A3B` (the
//!    total is the part before `-A`), `8x7B` (the experts times one expert's size, which is the
//!    class llama.cpp's own naming writes for a mixture of experts).
//! 3. The tensor-info table: the elements of every tensor of every shard, added up. This is the
//!    exact count of what the file stores, and it needs no label.
//!
//! A stated total that the tensor table contradicts is not believed: when the two differ by more
//! than a factor of two, the tensor table's count stands. That is not a hypothetical. The size
//! class of a mixture of experts is `<experts>x<size of one expert>`, and a converter that sizes
//! the expert wrongly writes a class such as `512x56B` for a model of about a hundred billion
//! parameters. A file whose tensors were not all read (a missing or unreadable shard) has no
//! tensor count, and then the stated total stands alone; a file with neither is unknown, and
//! unknown is `None`, never a guess.
//!
//! Nothing here reads a file: the header is parsed by `gguf`, and this module reads what it kept.

use super::gguf::GgufFacts;

/// A count of parameters, in single parameters. Exact where the file states it as a number or the
/// tensor table is counted, and as exact as the class says where a size label is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ParameterCount(u64);

impl ParameterCount {
    /// `count` parameters; none is no count at all.
    fn of(count: u64) -> Option<Self> {
        (count > 0).then_some(Self(count))
    }

    /// The count in billions, the unit the `/models` row serves it in.
    pub(crate) fn billions(self) -> f64 {
        self.0 as f64 / 1e9
    }
}

/// The unit letters of a size class, case-insensitively: thousands, millions, billions, trillions.
fn unit_of(letter: char) -> Option<u128> {
    match letter.to_ascii_uppercase() {
        'K' => Some(1_000),
        'M' => Some(1_000_000),
        'B' => Some(1_000_000_000),
        'T' => Some(1_000_000_000_000),
        _ => None,
    }
}

/// Whether `text` is one or more ASCII digits and nothing else (`str::parse` also takes a sign).
fn digits(text: &str) -> Option<u128> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// One amount of a size class, `27B`, `1.7B`, `135M`: whole digits, at most twelve fraction digits
/// after a point, and a unit letter. Integer arithmetic, so `1.7B` is exactly 1,700,000,000.
fn amount(text: &str) -> Option<u128> {
    let unit_letter = text.chars().next_back()?;
    let unit = unit_of(unit_letter)?;
    let number = text.strip_suffix(unit_letter)?;
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let whole = digits(whole)?;
    if fraction.is_empty() && number.contains('.') {
        return None;
    }
    let scale = 10_u128.checked_pow(
        u32::try_from(fraction.len())
            .ok()
            .filter(|len| *len <= 12)?,
    )?;
    let part = if fraction.is_empty() {
        0
    } else {
        digits(fraction)?
    };
    whole
        .checked_mul(unit)?
        .checked_add(part.checked_mul(unit)? / scale)
}

/// The total of a size class (`general.size_label`) in parameters: `27B`, `1.7B`, `135M`, the
/// total before the active share of `80B-A3B`, and the experts times one expert for `8x7B` (56
/// billion). Any other shape (`A3B` alone, `E4B`, a word, no unit, zero) is `None`.
pub(crate) fn parse_size_label(label: &str) -> Option<ParameterCount> {
    let label = label.trim();
    let (class, active) = match label.split_once('-') {
        Some((class, active)) => (class, Some(active)),
        None => (label, None),
    };
    // `A3B`: the parameters a token reads. It must be well formed, and it is not the total.
    if let Some(active) = active {
        amount(active.strip_prefix(['A', 'a'])?)?;
    }
    let (experts, size) = match class.split_once(['x', 'X']) {
        Some((experts, size)) => (digits(experts)?, size),
        None => (1, class),
    };
    let total = experts.checked_mul(amount(size)?)?;
    ParameterCount::of(u64::try_from(total).ok()?)
}

/// The parameters the tensor tables of every shard add up to: `None` when a shard was not read or
/// states no tensor table (the count of a model is never a part-known sum).
fn counted(shards: &[Option<GgufFacts>]) -> Option<ParameterCount> {
    let mut sum = 0_u64;
    for shard in shards {
        sum = sum.saturating_add(shard.as_ref()?.tensor_elements?);
    }
    ParameterCount::of(sum)
}

/// Whether a stated total and the counted one are the same model: within a factor of two.
fn agree(stated: ParameterCount, counted: ParameterCount) -> bool {
    let (stated, counted) = (u128::from(stated.0), u128::from(counted.0));
    stated <= counted * 2 && counted <= stated * 2
}

/// The total parameters of the model held in `shards` (the reads of every file of a split GGUF, in
/// shard order; a file that is one piece is one shard). The statement is the first shard's, which
/// carries the metadata of the whole model.
pub(crate) fn total_of(shards: &[Option<GgufFacts>]) -> Option<ParameterCount> {
    let first = shards.first()?.as_ref()?;
    let stated = first
        .parameter_count
        .and_then(ParameterCount::of)
        .or_else(|| first.size_label.as_deref().and_then(parse_size_label));
    match (stated, counted(shards)) {
        (Some(stated), Some(counted)) if !agree(stated, counted) => Some(counted),
        (Some(stated), _) => Some(stated),
        (None, counted) => counted,
    }
}
