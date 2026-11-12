//! The host's memory figures, from a synthetic meminfo to the two numbers of the document, and
//! what `fill` leaves alone.

use crate::control_plane::host_memory::{Figures, figures, fill};
use crate::platform::machine::HostMemory;
use crate::protocol::host::HostDto;
use crate::protocol::to_value;

const GIB: u64 = 1024 * 1024 * 1024;

/// A stated reading of the machine's memory, for a plane whose served bytes are pinned: the golden
/// tests, the byte test and the fixture planes state `None`, which is what they served before the
/// `host` part carried any memory at all. Those planes are the Unix test builds', so this is for
/// them.
#[cfg(unix)]
pub(super) fn fixed(
    total: Option<u64>,
    used: Option<u64>,
) -> crate::control_plane::host_memory::Reader {
    Box::new(move || Figures {
        total_mib: total,
        used_mib: used,
        commit_free_mib: None,
    })
}

fn host(total_gib: u64, available: Option<u64>) -> Option<HostMemory> {
    Some(HostMemory {
        total_bytes: total_gib * GIB,
        available_bytes: available.map(|gib| gib * GIB),
        commit_available_bytes: None,
        commit_limit: crate::platform::pagefile::CommitLimit::Unknown,
    })
}

#[test]
fn the_two_lines_become_the_installed_size_and_the_use_in_mib() {
    assert_eq!(
        figures(host(16, Some(4))),
        Figures {
            total_mib: Some(16_384),
            used_mib: Some(12_288),
            commit_free_mib: None,
        }
    );
}

#[test]
fn a_kernel_that_names_no_available_figure_says_the_installed_size_alone() {
    assert_eq!(
        figures(host(16, None)),
        Figures {
            total_mib: Some(16_384),
            ..Figures::default()
        }
    );
}

#[test]
fn a_host_that_answers_nothing_says_neither_number() {
    assert_eq!(figures(None), Figures::default());
}

#[test]
fn an_available_figure_past_the_total_is_no_negative_use() {
    assert_eq!(
        figures(host(16, Some(20))),
        Figures {
            total_mib: Some(16_384),
            used_mib: Some(0),
            commit_free_mib: None,
        }
    );
}

#[test]
fn filling_the_host_part_leaves_the_power_and_the_source_where_they_are() {
    let mut dto = HostDto {
        cpu_power_w: Some(46.8),
        cpu_source: Some("hwmon".to_owned()),
        ..HostDto::default()
    };

    fill(&mut dto, figures(host(16, Some(4))));

    assert_eq!(
        dto.cpu_power_w,
        Some(46.8),
        "the power is not this module's"
    );
    assert_eq!(dto.cpu_source.as_deref(), Some("hwmon"), "nor the source");
    assert_eq!(dto.memory_total_mib, Some(16_384));
    assert_eq!(dto.memory_used_mib, Some(12_288));
}

#[test]
fn a_host_that_answers_nothing_leaves_both_keys_out_of_the_document() {
    let mut dto = HostDto {
        cpu_source: Some("rapl".to_owned()),
        ..HostDto::default()
    };

    fill(&mut dto, figures(None));

    let written = to_value(&dto);
    assert_eq!(
        written.get("memory_total_mib"),
        None,
        "an unknown size is absent, never null"
    );
    assert_eq!(written.get("memory_used_mib"), None);
    assert_eq!(
        written.get("cpu_source").and_then(|v| v.as_str()),
        Some("rapl")
    );
}
