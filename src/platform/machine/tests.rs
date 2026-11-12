//! The machine facts against the host they run on and, for the files below a `sysfs` root,
//! against a directory standing in for it.
use super::*;

#[cfg(unix)]
#[test]
fn the_memory_total_is_read_in_kib_and_returned_in_bytes() {
    let meminfo = "MemFree:         1000 kB\nMemTotal:       16384 kB\nBuffers: 5 kB\n";
    assert_eq!(meminfo_bytes(meminfo, "MemTotal"), Some(16_384 * 1024));
    assert_eq!(meminfo_bytes("MemFree: 1 kB\n", "MemTotal"), None);
    assert_eq!(meminfo_bytes("MemTotal: lots kB\n", "MemTotal"), None);
    assert_eq!(meminfo_bytes("", "MemTotal"), None);
}

#[cfg(unix)]
#[test]
fn a_field_is_matched_whole_so_a_longer_name_is_not_taken_for_it() {
    let meminfo = "MemAvailable:     2048 kB\nMemAvailableExtra: 1 kB\n";
    assert_eq!(meminfo_bytes(meminfo, "MemAvailable"), Some(2048 * 1024));
    assert_eq!(meminfo_bytes("MemTotalPlus: 5 kB\n", "MemTotal"), None);
}

#[cfg(unix)]
#[test]
fn the_host_memory_is_total_and_available_in_bytes_of_one_bounded_read() {
    use crate::testkit::TempDir;
    let temp = TempDir::new("meminfo");
    temp.write(
        "meminfo",
        b"MemTotal:       16384 kB\nMemFree:          500 kB\nMemAvailable:     4096 kB\n",
    );

    assert_eq!(
        host_memory_at(&temp.path().join("meminfo")),
        Some(HostMemory {
            total_bytes: 16_384 * 1024,
            available_bytes: Some(4_096 * 1024),
            commit_available_bytes: None,
            commit_limit: crate::platform::pagefile::CommitLimit::Unknown,
        })
    );
}

#[cfg(unix)]
#[test]
fn a_kernel_that_names_no_available_line_says_nothing_of_it() {
    use crate::testkit::TempDir;
    let temp = TempDir::new("meminfo");
    temp.write("meminfo", b"MemTotal:  16384 kB\nMemFree: 500 kB\n");

    assert_eq!(
        host_memory_at(&temp.path().join("meminfo")),
        Some(HostMemory {
            total_bytes: 16_384 * 1024,
            available_bytes: None,
            commit_available_bytes: None,
            commit_limit: crate::platform::pagefile::CommitLimit::Unknown,
        })
    );
}

#[cfg(unix)]
#[test]
fn a_meminfo_without_a_total_is_no_memory_at_all() {
    use crate::testkit::TempDir;
    let temp = TempDir::new("meminfo");
    temp.write("meminfo", b"MemFree: 500 kB\nMemAvailable: 4096 kB\n");

    assert_eq!(host_memory_at(&temp.path().join("meminfo")), None);
    assert_eq!(host_memory_at(&temp.path().join("nothing")), None);
}

#[cfg(unix)]
#[test]
fn the_meminfo_read_stops_at_its_bound() {
    use crate::testkit::TempDir;
    let temp = TempDir::new("meminfo");
    // The total is the first line, a filler runs past the bound and `MemAvailable` stands after
    // it: a reader of the whole file answers it, a bounded one never sees it.
    let filler = "x".repeat(usize::try_from(MEMINFO_BOUND).unwrap_or(usize::MAX));
    temp.write(
        "meminfo",
        format!("MemTotal:       16384 kB\n{filler}\nMemAvailable:     4096 kB\n").as_bytes(),
    );

    let read = meminfo_at(&temp.path().join("meminfo")).expect("a readable file");
    assert!(
        u64::try_from(read.len()).unwrap_or(u64::MAX) <= MEMINFO_BOUND,
        "the read is bounded"
    );
    assert_eq!(meminfo_bytes(&read, "MemTotal"), Some(16_384 * 1024));
    assert_eq!(meminfo_bytes(&read, "MemAvailable"), None);
}

#[cfg(target_os = "linux")]
#[test]
fn the_host_reports_its_memory_and_its_boot() {
    let total = memory_total().expect("/proc/meminfo on Linux");
    assert!(total > 0);
    assert!(memory_available().is_none_or(|available| available <= total));
    assert_eq!(
        host_memory().map(|memory| memory.total_bytes),
        Some(total),
        "one file, one total"
    );
    assert!(!boot_id().unwrap().trim().is_empty());
    assert_eq!(boot_id().unwrap(), boot_id().unwrap(), "one boot, one id");
}

#[cfg(all(target_os = "linux", feature = "host-performance"))]
mod host_performance {
    use super::*;
    use crate::testkit::TempDir;

    #[test]
    fn the_scheduler_is_the_trimmed_text_of_the_ops_file() {
        let sysfs = TempDir::new("sysfs");
        assert_eq!(sched_ext_scheduler_in(sysfs.path()), None, "no sched_ext");

        sysfs.write("kernel/sched_ext/root/ops", b"lavd_1.0\n");

        assert_eq!(
            sched_ext_scheduler_in(sysfs.path()).as_deref(),
            Some("lavd_1.0")
        );
    }

    #[test]
    fn the_policies_are_the_policy_directories_and_their_files_read_trimmed() {
        let sysfs = TempDir::new("sysfs");
        assert!(cpu_policies_in(sysfs.path()).is_empty(), "no cpufreq");
        let cpufreq = "devices/system/cpu/cpufreq";
        sysfs.write(
            format!("{cpufreq}/policy0/scaling_governor"),
            b"performance\n",
        );
        sysfs.write(
            format!("{cpufreq}/policy1/scaling_governor"),
            b"powersave\n",
        );
        sysfs.write(format!("{cpufreq}/boost"), b"1\n");

        let mut governors: Vec<_> = cpu_policies_in(sysfs.path())
            .iter()
            .map(|policy| policy.read("scaling_governor").unwrap())
            .collect();
        governors.sort();

        assert_eq!(governors, ["performance", "powersave"]);
        let policies = cpu_policies_in(sysfs.path());
        assert_eq!(
            policies[0].read("scaling_driver").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(policies[0].file("scaling_driver").starts_with(sysfs.path()));
    }

    #[test]
    fn random_bytes_are_the_length_asked_and_never_the_same_twice() {
        let first = random_bytes(32).unwrap();
        let second = random_bytes(32).unwrap();

        assert_eq!(first.len(), 32);
        assert_eq!(second.len(), 32);
        assert_ne!(first, second, "one boot, one pool, two answers");
        assert_eq!(random_bytes(0).unwrap(), Vec::<u8>::new());
    }
}
