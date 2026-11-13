//! Windows process families are owned by private, non-inheritable Job handles.
//! Children start suspended: assignment cannot race backend initialization.
use super::{Birth, ExitState, Signal, SignalOutcome};
use crate::platform::stdio::error_line;
use crate::platform::windows::OwnedHandle;
use crate::sync::LockExt;
use crate::units::Pid;
use std::collections::HashMap;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, DETACHED_PROCESS,
    GetProcessTimes, OpenProcess, OpenThread, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW, ResumeThread, THREAD_SUSPEND_RESUME, WaitForSingleObject,
};

/// A Job object. Closing its handle ends every process left in it (`KILL_ON_JOB_CLOSE`).
#[derive(Debug)]
struct Job(OwnedHandle);
fn jobs() -> &'static Mutex<HashMap<Pid, Job>> {
    static JOBS: OnceLock<Mutex<HashMap<Pid, Job>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}
/// `read` of the Job `root` was started in, under the table's lock; `None` when this process
/// holds no Job for `root`.
pub(super) fn with_job<R>(root: Pid, read: impl FnOnce(&OwnedHandle) -> R) -> Option<R> {
    jobs().lock_recover().get(&root).map(|job| read(&job.0))
}

pub(crate) fn spawn(command: &mut Command) -> io::Result<Child> {
    use std::os::windows::process::CommandExt;
    // SAFETY: both arguments are null (no security attributes, an unnamed job), so the call takes
    // no pointers; the handle it returns is new and is adopted here by its only owner.
    let created =
        unsafe { OwnedHandle::from_raw(CreateJobObjectW(std::ptr::null(), std::ptr::null())) };
    let Some(job) = created else {
        return Err(io::Error::last_os_error());
    };
    let job = Job(job);
    // SAFETY: `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` is a C struct of integers and pointer-sized
    // values, valid when all zero.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `job` is an open job handle, and `limits` is a live struct of exactly the size
    // `JobObjectExtendedLimitInformation` describes; the call only reads it.
    if unsafe {
        SetInformationJobObject(
            job.0.as_raw(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            crate::units::size_of_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // A backend is a console program started by a daemon that has no console (it runs detached):
    // without CREATE_NO_WINDOW Windows would open a console window for every launch. Its output
    // is piped to the logs either way.
    command.creation_flags(CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    let mut child = command.spawn()?;
    // SAFETY: `job` is an open job handle, and `child` owns the process handle it lends for the
    // call.
    let assignment = unsafe { AssignProcessToJobObject(job.0.as_raw(), child.as_raw_handle()) };
    let pid = Pid::from(child.id());
    let resumed = if assignment != 0 {
        resume_initial_thread(pid)
    } else {
        Err(io::Error::last_os_error())
    };
    if let Err(error) = resumed {
        super::kill_and_reap(&mut child);
        return Err(error);
    }
    jobs().lock_recover().insert(pid, job);
    Ok(child)
}

/// Start `command` detached from this process's console and its group, with no standard streams,
/// and reap it from a thread that ends when the child does. The one kind of unowned spawn allowed:
/// a window of the user's own (a terminal, `explorer`) that must outlive the app that opened it.
pub(super) fn spawn_detached(command: &mut Command) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // No console of ours and no group of ours to signal: the window belongs to the session.
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    let mut child = command.spawn()?;
    // Ends when the child exits; its exit status is not needed.
    let reaper = std::thread::Builder::new()
        .name(format!("detached-reaper-{}", child.id()))
        .spawn(move || {
            let _ = child.wait(); // best effort: the status is not needed, only the reap
        });
    if let Err(error) = reaper {
        // best effort: without the thread the child is left unreaped until this process exits
        error_line!("[inference-brain] could not start the reaper of a detached process: {error}");
    }
    Ok(())
}
fn resume_initial_thread(pid: Pid) -> io::Result<()> {
    // SAFETY: the call takes no pointers (all threads, no process filter); the handle it returns
    // is new and is adopted here by its only owner, which closes it on every path out.
    let snapshot = unsafe { OwnedHandle::from_raw(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)) };
    let Some(snapshot) = snapshot else {
        return Err(io::Error::last_os_error());
    };
    // SAFETY: `THREADENTRY32` is a C struct of integers, valid when all zero.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = crate::units::size_of_u32::<THREADENTRY32>();
    // SAFETY: `snapshot` is an open snapshot handle and `entry` is a live struct whose `dwSize`
    // is set, as the call requires.
    let mut found = unsafe { Thread32First(snapshot.as_raw(), &mut entry) } != 0;
    loop {
        if !found {
            return Err(io::Error::other(
                "suspended process initial thread not found",
            ));
        }
        if entry.th32OwnerProcessID == pid.get() {
            // SAFETY: the call takes no pointers; the handle it returns is new and is adopted
            // here by its only owner.
            let thread = unsafe {
                OwnedHandle::from_raw(OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID))
            };
            let Some(thread) = thread else {
                return Err(io::Error::last_os_error());
            };
            // SAFETY: `thread` is an open thread handle with the `THREAD_SUSPEND_RESUME` right.
            let resumed = unsafe { ResumeThread(thread.as_raw()) };
            return (resumed == u32::MAX)
                .then(io::Error::last_os_error)
                .map_or(Ok(()), Err);
        }
        // SAFETY: `snapshot` is an open snapshot handle and `entry` is the live struct with
        // `dwSize` set that `Thread32First` already filled.
        found = unsafe { Thread32Next(snapshot.as_raw(), &mut entry) } != 0;
    }
}
/// Operates only on a job created by this process, never on arbitrary PIDs.
pub(crate) fn terminate_owned(pid: Pid) -> io::Result<()> {
    let jobs = jobs().lock_recover();
    let job = jobs.get(&pid).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "process family is not owned by this supervisor",
        )
    })?;
    // SAFETY: `job` is in this process's own table, so it is an open handle to a job this
    // process created (never an arbitrary process), and the table lock keeps it open for the call.
    if unsafe { TerminateJobObject(job.0.as_raw(), 1) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
pub(crate) fn release_owned(pid: Pid) {
    jobs().lock_recover().remove(&pid);
}
/// The façade's `spawn_owned`: every Windows spawn already runs in a private Job.
pub(super) fn spawn_owned(command: Command) -> io::Result<Child> {
    spawn_child(command)
}
/// The façade's `spawn_child`: the Job is the owner-death mechanism, and no thread's lifetime
/// matters to it.
pub(super) fn spawn_child(mut command: Command) -> io::Result<Child> {
    spawn(&mut command)
}
/// The Job kills its processes when its handle closes (`KILL_ON_JOB_CLOSE`), whichever signal
/// was asked for.
pub(super) fn die_with_owner(_command: &mut Command, _signal: Signal) {}
/// A process whose creation time cannot be read is "no such process" only when Windows says the
/// PID is invalid; a refused query (a protected process) stays unreadable.
pub(super) fn read_birth(pid: Pid) -> Birth {
    match birth(pid) {
        Some(birth) => Birth::At(birth),
        None if !alive(pid) => Birth::NoSuchProcess,
        None => Birth::Unreadable,
    }
}
/// Both signals terminate the Job: Windows has no graceful group signal.
pub(super) fn signal_owned(child: &Child, _signal: Signal) -> io::Result<()> {
    terminate_owned(Pid::from(child.id()))
}
/// A Job exists only for a process this process spawned, so a PID with no Job of ours holds
/// nothing to signal.
pub(super) fn signal_group(pid: Pid, _signal: Signal) -> io::Result<SignalOutcome> {
    match terminate_owned(pid) {
        Ok(()) => Ok(SignalOutcome::Sent),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(SignalOutcome::Gone),
        Err(error) => Err(error),
    }
}
/// Closing the Job also ends whatever is left in it (`KILL_ON_JOB_CLOSE`).
pub(super) fn release(child: &Child) {
    release_owned(Pid::from(child.id()));
}
/// Whether `child` is running or has exited. The child's handle keeps its exit visible, so it is
/// never `Collected`.
pub(crate) fn exit_state(child: &Child) -> io::Result<ExitState> {
    // SAFETY: `child` owns the process handle it lends for the call; a zero timeout makes the
    // call a poll that does not block.
    match unsafe { WaitForSingleObject(child.as_raw_handle(), 0) } {
        0 => Ok(ExitState::Exited),
        258 => Ok(ExitState::Running),
        _ => Err(io::Error::last_os_error()),
    }
}
/// Windows has no error for a child that was collected by somebody else.
pub(crate) fn was_collected_elsewhere(_error: &io::Error) -> bool {
    false
}
fn birth(pid: Pid) -> Option<u64> {
    let process = open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    // SAFETY: `FILETIME` is a pair of integers, valid when all zero.
    let mut created = unsafe { std::mem::zeroed() };
    let mut exited = created;
    let mut kernel = created;
    let mut user = created;
    // SAFETY: `process` is an open handle with the query right, and the four pointers are live,
    // distinct `FILETIME` locals the call may write.
    let result = unsafe {
        GetProcessTimes(
            process.as_raw(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    (result != 0).then_some((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64)
}
/// A handle to `pid` with `access`, or `None` when it cannot be opened (the process is gone, or
/// Windows refuses the access). The error code of the refusal is left for the caller to read.
pub(super) fn open_process(access: u32, pid: Pid) -> Option<OwnedHandle> {
    // SAFETY: the call takes no pointers; the handle it returns is new and is adopted here by its
    // only owner. `OwnedHandle::from_raw` makes no system call, so the error code is untouched.
    unsafe { OwnedHandle::from_raw(OpenProcess(access, 0, pid.get())) }
}
pub(crate) fn alive(pid: Pid) -> bool {
    let Some(process) = open_process(
        PROCESS_QUERY_LIMITED_INFORMATION | windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE,
        pid,
    ) else {
        // SAFETY: `GetLastError` takes no arguments and reads this thread's error code, which is
        // still the one `OpenProcess` set.
        return unsafe { windows_sys::Win32::Foundation::GetLastError() } != 87;
    };
    // SAFETY: `process` is an open handle with the `SYNCHRONIZE` right; a zero timeout makes the
    // call a poll that does not block.
    let state = unsafe { WaitForSingleObject(process.as_raw(), 0) };
    state != 0
}

pub(crate) fn family(pid: Pid) -> Option<Pid> {
    let process = open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    let jobs = jobs().lock_recover();
    jobs.iter().find_map(|(root, job)| {
        let mut member = 0;
        // SAFETY: `process` and `job` are open handles (the job is in this process's own table,
        // locked for the call) and `member` is a live local the call may write.
        let in_job = unsafe { IsProcessInJob(process.as_raw(), job.0.as_raw(), &mut member) };
        (in_job != 0 && member != 0).then_some(*root)
    })
}
/// Windows has no per-process read counter this module reads.
pub(crate) fn io_read_bytes(_pid: Pid) -> Option<u64> {
    None
}
pub(crate) fn name(pid: Pid) -> Option<String> {
    let process = open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    let mut buffer = vec![0u16; 32768];
    let mut count = crate::units::saturating_u32_from_usize(buffer.len());
    // SAFETY: `process` is an open handle with the query right; `buffer` holds `count` UTF-16
    // units, which the call is told, and `count` is a live local it overwrites with the length
    // written.
    let result =
        unsafe { QueryFullProcessImageNameW(process.as_raw(), 0, buffer.as_mut_ptr(), &mut count) };
    if result == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buffer[..count as usize]);
    Some(
        std::path::Path::new(&path)
            .file_name()?
            .to_string_lossy()
            .into_owned(),
    )
}

/// There is no out-of-memory killer to steer on Windows (commit failure is what it has instead):
/// nothing to set, and nothing failed.
pub(crate) fn set_oom_score_adj(_pid: Pid, _adj: i32) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
    };
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::JobObjects::{
        JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        QueryInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// Ends its child when dropped, and the job the child owns, so that a failed assertion leaves
    /// no fixture process holding the pipe of whoever captures the test run.
    struct KillOnDrop {
        child: Child,
        owned: bool,
    }
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            if self.owned {
                let pid = Pid::from(self.child.id());
                let _ = terminate_owned(pid); // best effort: the job may be released already
                release_owned(pid);
            }
            let _ = self.child.kill(); // best effort: the child may have ended already
            let _ = self.child.wait(); // best effort: a failed wait leaves nothing to undo
        }
    }

    /// Whether `handle` was inheritable, after setting it to `inherit`. `None`: it is no usable
    /// handle.
    fn set_inherit(handle: HANDLE, inherit: bool) -> Option<bool> {
        let mut flags = 0;
        // SAFETY: `flags` is a live local the call may write; a handle that is not valid makes the
        // call fail, which is the `None`.
        if unsafe { GetHandleInformation(handle, &mut flags) } == 0 {
            return None;
        }
        let wanted = if inherit { HANDLE_FLAG_INHERIT } else { 0 };
        // SAFETY: the handle was just read, so it is valid; only its inherit flag is written.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, wanted) };
        Some(flags & HANDLE_FLAG_INHERIT != 0)
    }

    /// Runs `start` with the standard handles of this process not inheritable. `CreateProcessW`
    /// inherits every inheritable handle, and `Stdio::null()` does not change that: a fixture
    /// started otherwise holds the stdout pipe of the caller of `cargo test`, which then never
    /// sees the end of the output.
    fn without_inherited_output<T>(start: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let handles = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| {
            // SAFETY: `GetStdHandle` takes a constant and returns this process's own handle or null.
            unsafe { GetStdHandle(which) }
        });
        let before = handles.map(|handle| set_inherit(handle, false));
        let started = start();
        for (handle, was) in handles.into_iter().zip(before) {
            if was == Some(true) {
                set_inherit(handle, true);
            }
        }
        started
    }

    /// What the test process says about the job it runs in, for the log of a failed run.
    fn outer_job_report() -> String {
        let mut in_job = 0;
        // SAFETY: a null job asks about any job, the pseudo handle of this process is always
        // valid, and `in_job` is a live local the call may write.
        let asked =
            unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut in_job) };
        if asked == 0 || in_job == 0 {
            return format!("test process in a job: no (asked {asked})");
        }
        // SAFETY: the struct is plain integers, valid when all zero.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a null job reads the job of the calling process; `limits` is a live struct of
        // the size the class describes, and the length out-pointer may be null.
        let read = unsafe {
            QueryInformationJobObject(
                std::ptr::null_mut(),
                JobObjectExtendedLimitInformation,
                (&mut limits as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                crate::units::size_of_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
                std::ptr::null_mut(),
            )
        };
        let flags = limits.BasicLimitInformation.LimitFlags;
        format!(
            "test process in a job: yes; limits read: {}; flags {flags:#x}; breakaway ok: {}; silent breakaway ok: {}",
            read != 0,
            flags & JOB_OBJECT_LIMIT_BREAKAWAY_OK != 0,
            flags & JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK != 0,
        )
    }
    /// Re-enters this test binary, so fixtures need no shell or installed backend.
    // The spawned children are descendants the tests inspect and tear down through the job.
    #[allow(clippy::zombie_processes)]
    #[test]
    fn owned_child_fixture() {
        let Some(mode) = std::env::var_os("INFERENCE_BRAIN_JOB_FIXTURE") else {
            return;
        };
        let marker = std::env::var_os("INFERENCE_BRAIN_JOB_MARKER").unwrap();
        if mode == "owner" {
            let mut command = fixture("tree", &marker);
            let _child = spawn(&mut command).unwrap();
        } else if mode == "tree" {
            let _child = fixture("leaf", &marker).spawn().unwrap();
        } else {
            std::fs::write(marker, std::process::id().to_string()).unwrap();
        }
        // A bounded life: a fixture a failed test left behind ends by itself after a minute.
        for _ in 0..120 {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    fn fixture(mode: &str, marker: &std::ffi::OsStr) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "platform::process::windows::tests::owned_child_fixture",
                "--nocapture",
            ])
            .env("INFERENCE_BRAIN_JOB_FIXTURE", mode)
            .env("INFERENCE_BRAIN_JOB_MARKER", marker)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        command
    }
    fn read_pid(path: &std::path::Path) -> Pid {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(raw) = std::fs::read_to_string(path)
                && let Ok(pid) = raw.parse::<u32>()
            {
                return Pid::from(pid);
            }
            assert!(
                Instant::now() < deadline,
                "fixture did not report its process identity"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn assert_dead(pid: Pid) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while alive(pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!alive(pid), "owned descendant {pid} survived teardown");
    }
    #[test]
    #[cfg_attr(
        windows,
        ignore = "Windows: under wine the Toolhelp snapshot gives no parent for the descendant, so family() is None; needs the native Windows run (M5)"
    )]
    fn job_teardown_kills_descendants_and_preserves_foreign_process() {
        let temp = crate::testkit::TempDir::new("job-teardown");
        let path = temp.join("owned");
        let foreign_path = temp.join("foreign");
        let mut foreign_command = fixture("leaf", foreign_path.as_os_str());
        let foreign = without_inherited_output(|| foreign_command.spawn()).unwrap();
        let mut foreign = KillOnDrop {
            child: foreign,
            owned: false,
        };
        let foreign_pid = read_pid(&foreign_path);
        let mut command = fixture("tree", path.as_os_str());
        let root = without_inherited_output(|| spawn(&mut command)).unwrap();
        let root = KillOnDrop {
            child: root,
            owned: true,
        };
        let descendant = read_pid(&path);
        let root_pid = Pid::from(root.child.id());
        let found = family(descendant);
        eprintln!("{}", outer_job_report());
        eprintln!("family({descendant}) = {found:?}, expected {root_pid}");
        assert_eq!(found, Some(root_pid));
        terminate_owned(root_pid).unwrap();
        // SAFETY: `root` owns the process handle it lends for the wait.
        let ended = unsafe { WaitForSingleObject(root.child.as_raw_handle(), 10_000) };
        assert_eq!(
            ended, 0,
            "the job root {root_pid} did not end after TerminateJobObject"
        );
        release_owned(root_pid);
        assert_dead(descendant);
        assert!(
            alive(foreign_pid),
            "a foreign process must remain untouched"
        );
        foreign.child.kill().unwrap();
        foreign.child.wait().unwrap();
    }
    #[test]
    fn abrupt_owner_exit_closes_job_and_kills_owned_tree() {
        let temp = crate::testkit::TempDir::new("job-owner-exit");
        let path = temp.join("marker");
        let mut owner = fixture("owner", path.as_os_str()).spawn().unwrap();
        let descendant = read_pid(&path);
        let leaf = open_process(
            windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE,
            descendant,
        );
        owner.kill().unwrap();
        owner.wait().unwrap();
        let leaf = leaf.expect("the fixture was running before the owner exited");
        // SAFETY: the handle was opened while the fixture was alive and remains open for the wait.
        let state = unsafe { WaitForSingleObject(leaf.as_raw(), 10_000) };
        assert_eq!(state, 0, "owned descendant {descendant} did not exit");
    }
    #[test]
    fn live_process_identity_and_foreign_kill_rejection() {
        let pid = Pid::from(std::process::id());
        assert!(alive(pid));
        assert!(birth(pid).is_some());
        assert!(name(pid).is_some());
        assert!(terminate_owned(pid).is_err());
    }
}
