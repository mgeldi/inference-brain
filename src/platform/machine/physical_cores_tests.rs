//! The physical cores of a host as its `sysfs` topology says, against a directory standing in for
//! it, and the answer a test gives in place of the host's.
use super::*;
use crate::testkit::TempDir;

const CPUS: &str = "devices/system/cpu";

/// An online CPU whose core's hardware threads are `siblings` (a kernel list such as `0-1`).
fn online(sysfs: &TempDir, number: u32, siblings: &str) {
    sysfs.write(
        format!("{CPUS}/cpu{number}/topology/thread_siblings_list"),
        format!("{siblings}\n"),
    );
}

#[test]
fn cores_are_the_distinct_sibling_groups_of_the_online_cpus() {
    let sysfs = TempDir::new("sysfs-cores");
    for (cpu, siblings) in [(0, "0-1"), (1, "0-1"), (2, "2-3"), (3, "2-3")] {
        online(&sysfs, cpu, siblings);
    }
    // What else sits beside the CPUs is not one, and an offline CPU has no topology to count.
    sysfs.write(format!("{CPUS}/cpufreq/policy0/scaling_governor"), b"x\n");
    sysfs.write(format!("{CPUS}/cpuidle/state0/name"), b"C1\n");
    sysfs.write(format!("{CPUS}/online"), b"0-4\n");
    sysfs.write(format!("{CPUS}/cpu4/online"), b"0\n");

    assert_eq!(physical_cores_in(sysfs.path()), Some(2));
}

#[test]
fn a_host_without_smt_has_a_core_for_each_cpu() {
    let sysfs = TempDir::new("sysfs-no-smt");
    for (cpu, siblings) in [(0, "0"), (1, "1"), (2, "2")] {
        online(&sysfs, cpu, siblings);
    }
    assert_eq!(physical_cores_in(sysfs.path()), Some(3));
}

#[test]
fn a_hybrid_host_counts_each_core_once_whatever_its_threads() {
    let sysfs = TempDir::new("sysfs-hybrid");
    // Two threads on one performance core, then two efficiency cores of one thread each.
    for (cpu, siblings) in [(0, "0-1"), (1, "0-1"), (2, "2"), (3, "3")] {
        online(&sysfs, cpu, siblings);
    }
    assert_eq!(physical_cores_in(sysfs.path()), Some(3));
}

#[test]
fn a_kernel_that_calls_the_list_core_cpus_list_is_read_as_well() {
    let sysfs = TempDir::new("sysfs-core-cpus");
    for cpu in 0..4 {
        let siblings = if cpu < 2 { "0-1" } else { "2-3" };
        sysfs.write(
            format!("{CPUS}/cpu{cpu}/topology/core_cpus_list"),
            format!("{siblings}\n"),
        );
    }
    assert_eq!(physical_cores_in(sysfs.path()), Some(2));
}

#[test]
fn a_host_that_says_nothing_of_its_topology_answers_none() {
    let sysfs = TempDir::new("sysfs-silent");
    assert_eq!(physical_cores_in(sysfs.path()), None, "no sysfs at all");
    // CPUs without a topology directory, or with an empty list, say nothing either.
    sysfs.write(format!("{CPUS}/cpu0/online"), b"1\n");
    sysfs.write(format!("{CPUS}/cpu1/topology/thread_siblings_list"), b"\n");
    assert_eq!(physical_cores_in(sysfs.path()), None);
}

#[test]
fn the_host_answers_with_a_core_count_that_is_at_least_one_or_not_at_all() {
    // The injected answer is not set on this thread: this is the host's own.
    assert!(physical_cores().is_none_or(|cores| cores >= 1));
}

#[test]
fn a_test_gives_the_answer_for_its_own_thread_and_the_host_answer_comes_back() {
    let host = physical_cores();
    assert_eq!(with_physical_cores(Some(8), physical_cores), Some(8));
    assert_eq!(with_physical_cores(None, physical_cores), None);
    let nested = with_physical_cores(Some(4), || {
        with_physical_cores(Some(2), physical_cores).zip(physical_cores())
    });
    assert_eq!(nested, Some((2, 4)));
    assert_eq!(physical_cores(), host, "the injected answer is gone");
    let other = std::thread::spawn(|| with_physical_cores(Some(8), physical_cores));
    assert_eq!(other.join().unwrap(), Some(8));
    assert_eq!(physical_cores(), host);
}
