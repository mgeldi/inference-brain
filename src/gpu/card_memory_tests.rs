//! The first row of `nvidia-smi --query-gpu=memory.total,memory.free` becomes the total and free
//! memory of the card the preflight reads; a row that is not two numbers is an error, never zero.

use super::*;

fn card(total: u64, free: u64) -> CardMemory {
    CardMemory {
        total: Mib::from(total),
        free: Mib::from(free),
    }
}

#[test]
fn the_first_row_is_the_card() {
    assert_eq!(
        parse_card_memory("32607, 2446\n").unwrap(),
        card(32607, 2446)
    );
    // Several cards: the first one, as the rest of the daemon reads it.
    assert_eq!(
        parse_card_memory("32607, 2446\n24576, 24000\n").unwrap(),
        card(32607, 2446)
    );
}

#[test]
fn a_row_that_is_not_two_numbers_is_an_error() {
    assert!(matches!(parse_card_memory(""), Err(GpuError::NoRows)));
    for row in ["32607", "32607,", "a, b", "32607, [N/A]", "-1, 5"] {
        assert!(
            matches!(parse_card_memory(row), Err(GpuError::MalformedRow)),
            "{row}"
        );
    }
}
