//! Select the native Strata lookup table using the discrete-GPU rule from
//! Strata v0.2.27's qwen4_fit.ple_for. Ranking and setup use the same file manifest.

use super::offer::Offer;
use crate::backends::strata_qwen4;
use crate::product::engine_recommendation::Machine;
use std::borrow::Cow;
use std::path::Path;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
const Q4: &str = "Qwen4-35B-A3B-PLE-Q4.gguf";
const Q8: &str = "Qwen4-35B-A3B-PLE-Q8_0.gguf";

pub(crate) fn for_machine<'a>(offer: &'a Offer, machine: &Machine) -> Cow<'a, Offer> {
    if !offer.is_strata_pack() || machine.processor_graphics {
        return Cow::Borrowed(offer);
    }
    let Some((bytes, digest)) = strata_qwen4::pin(Path::new(Q8)) else {
        return Cow::Borrowed(offer);
    };
    let card = machine
        .largest_card_mib()
        .unwrap_or_default()
        .saturating_mul(MIB);
    // FP16 KV plus sparse index per token, 30 layers of recurrent state and 1.5 GiB workspace.
    let workspace =
        u64::from(offer.context) * (20_480 + 1_280) + 30 * 32 * 128 * 128 * 4 + 3 * GIB / 2;
    let draft = offer
        .extra
        .iter()
        .find(|extra| extra.file == strata_qwen4::MTP_FILE)
        .map_or(0, |extra| extra.size_bytes);
    let spill = (offer.size_bytes.unwrap_or_default() + draft + workspace).saturating_sub(card);
    // Upstream keeps 6 GiB for the OS and 4 GiB free beside the higher-precision table.
    if machine.ram_mib.unwrap_or_default() < (bytes + spill + 10 * GIB).div_ceil(MIB) {
        return Cow::Borrowed(offer);
    }
    let mut selected = offer.clone();
    if let Some(table) = selected.extra.iter_mut().find(|extra| extra.file == Q4) {
        table.file = Q8.to_owned();
        table.size_bytes = bytes;
        table.sha256 = digest.to_owned();
    }
    Cow::Owned(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::pairs::synthetic::{machine, shipped_offer};

    #[test]
    fn host_memory_and_spilled_weights_decide_the_table_in_the_download() {
        let compact = shipped_offer("qwen4-strata-compact");
        assert_eq!(
            for_machine(compact, &machine(Some(12), 24)).extra[0].file,
            Q4
        );
        assert_eq!(
            for_machine(compact, &machine(Some(12), 48)).extra[0].file,
            Q8
        );
        let ultra = shipped_offer("qwen4-strata-ultra");
        assert_eq!(for_machine(ultra, &machine(Some(8), 32)).extra[0].file, Q4);
    }
}
