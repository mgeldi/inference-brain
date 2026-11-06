//! Linux tests of what the kernel's process files say about a process: its group, its name, its
//! read counter, its birth time, and (for the host-performance hold) which processes run and how
//! they were started.
use super::*;

fn me() -> Pid {
    Pid::from(std::process::id())
}

#[test]
fn process_group_of_this_process_is_readable() {
    assert!(family(me()).is_some());
    assert!(family(Pid::from(u32::MAX)).is_none());
    assert!(
        family(Pid::from(0)).is_none(),
        "id 0 would answer for the caller"
    );
}

#[test]
fn a_group_leader_is_its_own_family() {
    let mut leader = Command::new("sleep");
    leader.arg("30");
    let mut leader = spawn_owned(&mut leader).unwrap();

    assert_eq!(family(leader.id()), Some(leader.id()));
    assert_eq!(
        family(me()),
        Some(Pid::from(u32::try_from(own_group_id()).unwrap()))
    );

    leader.kill_and_reap();
}

#[test]
fn the_name_of_a_process_is_the_kernels_short_name() {
    let name = name(me()).unwrap();
    assert!(!name.is_empty() && !name.contains('\n'), "{name:?}");
    assert_eq!(super::name(Pid::from(u32::MAX)), None);
}

#[test]
fn parse_proc_io_read_bytes() {
    const PROC_IO: &str = "rchar: 100\nwchar: 7\nread_bytes: 12345678\nwrite_bytes: 5\n";
    assert_eq!(unix::read_bytes_from_io(PROC_IO), Some(12_345_678));
    assert_eq!(unix::read_bytes_from_io("rchar: 1\nwrite_bytes: 5\n"), None);
    assert_eq!(unix::read_bytes_from_io("read_bytes: many\n"), None);
}

#[test]
fn a_process_reads_its_own_io_counter() {
    assert!(io_read_bytes(me()).is_some());
    assert_eq!(io_read_bytes(Pid::from(u32::MAX)), None);
}

#[test]
fn a_missing_birth_time_says_whether_the_process_is_gone() {
    assert_eq!(try_birth(me()).ok(), birth(me()));
    let gone = try_birth(Pid::from(u32::MAX)).unwrap_err();
    assert_eq!(gone.kind(), io::ErrorKind::NotFound);
}

#[cfg(feature = "host-performance")]
#[test]
fn the_running_processes_include_this_one_and_say_how_it_was_started() {
    assert!(linux::running_pids().unwrap().contains(&me()));
    let arguments = linux::command_line(me()).unwrap();
    assert!(!arguments.is_empty() && !arguments[0].is_empty());
    assert_eq!(linux::command_line(Pid::from(u32::MAX)), None);
}
