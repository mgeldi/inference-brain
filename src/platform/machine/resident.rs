//! The memory of a backend as the kernel's own files state it: what the model server's processes
//! hold in RAM (`of_backend`), and of the model's own files how much they have mapped and how much
//! of that is not in RAM (`mapped_of_backend`) — which is what of the running model stands on the
//! disk and is read when the engine touches it. Beside the device memory the board reports.
//!
//! The resident memory, two readings in this order:
//!
//! - the **scope**: every backend runs in a systemd user scope of its own
//!   (`platform::scope`), so the scope's `memory.stat` under the cgroup mount is the whole
//!   family's figure — the process the daemon spawned and every worker it started, moved into
//!   the scope together. `anon` and `shmem` are what is resident; `file` (the page cache) is
//!   not, because the weights a memory-mapped engine reads are dropped when memory is short
//!   and must not be counted as held.
//! - the **processes**: where there is no scope to read (no systemd-scope build, cgroup v1,
//!   the move was refused), `VmRSS` of `/proc/<pid>/status`, summed over the backend's process
//!   family. This counts each process's own resident memory and no shared pages twice, which
//!   is close enough for a bar and is what the person's `ps` shows.
//!
//! A figure that cannot be read is `None`: on Windows, for a process that is gone, for a file
//! that is not there. Every read is capped (`READ_LIMIT`, `SMAPS_LIMIT`) and no process is
//! started. Entry points: [`of_backend`] and [`mapped_of_backend`]. Linux only; the host's memory,
//! the sysfs root and the scope of a model's files are `platform::machine`'s (rule 6).

use crate::platform::machine::{ModelFiles, ModelMapping};
use crate::units::{Mib, Pid};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The most bytes of a kernel report this module reads. `memory.stat` is a few tens of lines and
/// a `status` a hundred; a file that has grown past this is not the file this expects, and the
/// read stops at the bound.
const READ_LIMIT: u64 = 64 * 1024;
/// The most process ids `/proc` is asked about in one reading, so that a host with an enormous
/// process count cannot make this loop run away.
const PROCESS_SCAN_LIMIT: usize = 4096;
/// The bytes of one MiB.
const BYTES_PER_MIB: u64 = 1024 * 1024;

/// The backend's resident system memory: the scope's figure, else the sum of the family's
/// `VmRSS`, else `None`.
pub(crate) fn of_backend(pid: Pid) -> Option<Mib> {
    scope_resident(pid).or_else(|| family_resident(pid))
}

/// The scope figure: the `memory.stat` of the cgroup `pid` is in. `None` for a process with no
/// cgroup to read, for a cgroup with no `memory.stat` (cgroup v1, a container without the mount),
/// and for a file that cannot be read.
fn scope_resident(pid: Pid) -> Option<Mib> {
    let cgroup = crate::platform::scope::cgroup::path_of(pid).ok()?;
    let directory = scope_directory(crate::platform::machine::sysfs_root(), &cgroup)?;
    stat_resident_mib(&read_capped(&directory.join("memory.stat"))?)
}

/// The sum of the `VmRSS` of `root` and of every process that descends from it; `None` when not
/// one of them can be read, which is a process that is gone.
fn family_resident(root: Pid) -> Option<Mib> {
    let mut total = 0u64;
    let mut seen = false;
    for pid in listed_pids() {
        if !crate::platform::process::in_family(pid, root) {
            continue;
        }
        let Some(mib) = read_capped(&status_path(pid)).and_then(|text| status_rss_mib(&text))
        else {
            continue;
        };
        total = total.saturating_add(mib.get());
        seen = true;
    }
    seen.then(|| Mib::from(total))
}

/// The directory of the cgroup `cgroup` below the `sysfs` root; `None` for the root of the
/// hierarchy itself, which is nobody's scope.
fn scope_directory(sysfs: &Path, cgroup: &str) -> Option<PathBuf> {
    let cgroup = cgroup.trim_start_matches('/');
    (!cgroup.is_empty()).then(|| sysfs.join("fs/cgroup").join(cgroup))
}

/// The resident part of a cgroup's `memory.stat`: `anon` and `shmem` together, in MiB. `file`,
/// where a memory-mapped engine's weights sit while the kernel may drop them, is not resident.
/// `None` when the text names neither key whole, and when it names one whose number it cannot
/// read: that file is not the one this expects.
fn stat_resident_mib(stat: &str) -> Option<Mib> {
    let mut total = 0u64;
    let mut named = false;
    for line in stat.lines() {
        let Some((key, value)) = line.split_once(' ') else {
            continue;
        };
        if key != "anon" && key != "shmem" {
            continue;
        }
        total = total.saturating_add(value.trim().parse::<u64>().ok()?);
        named = true;
    }
    named.then(|| Mib::from(total / BYTES_PER_MIB))
}

/// The resident memory of one `/proc/<pid>/status` text: its `VmRSS`, which the kernel writes in
/// KiB, as MiB. `None` when the text names no `VmRSS` or its number cannot be read.
fn status_rss_mib(status: &str) -> Option<Mib> {
    let kib = status.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key != "VmRSS" {
            return None;
        }
        value.split_whitespace().next()?.parse::<u64>().ok()
    })?;
    Some(Mib::from(kib.saturating_mul(1024) / BYTES_PER_MIB))
}

/// The most bytes of one `smaps` file this module reads. A backend that maps a 78 GiB model has a
/// mapping per region, ten lines to a mapping and tens of bytes a line, so a thousand mappings are
/// a few hundred kilobytes. Past the bound the reading is no answer but a part of one, and a part
/// of a mapping list is not a figure: the answer is `None`.
const SMAPS_LIMIT: u64 = 8 * 1024 * 1024;
/// The suffix the kernel puts on a mapping of a file that was deleted while it stayed mapped.
const DELETED: &str = " (deleted)";
/// The KiB of one MiB.
const KIB: u64 = 1024;

/// The file-backed mappings of one `smaps` text, each carrying the `Size` and the `Rss` of its
/// block. A mapping of no file — the engine's heap, a stack, `[vvar]` and its kin, whose name is
/// no absolute path — names no model file and is left out. A block that names a figure the text
/// cannot be read as leaves it at zero.
fn file_mappings(smaps: &str) -> Vec<Mapping> {
    let mut found = Vec::new();
    let mut open: Option<Mapping> = None;
    for line in smaps.lines() {
        if let Some(header) = mapping_header(line) {
            if let Some(done) = open.replace(header) {
                found.push(done);
            }
            continue;
        }
        let Some(block) = open.as_mut() else {
            continue;
        };
        if let Some(kib) = figure_kib(line, "Size") {
            block.size = kib.saturating_mul(KIB);
        } else if let Some(kib) = figure_kib(line, "Rss") {
            block.resident = kib.saturating_mul(KIB);
        }
    }
    found.extend(open);
    found
}

/// The header of a mapping: `address-permissions-offset-dev-inode-path`, as the kernel writes the
/// line. `None` for anything else, so a figure line and a `VmFlags` line are no header.
fn mapping_header(line: &str) -> Option<Mapping> {
    let path = header_path(line)?;
    let mut fields = line.split_whitespace();
    let range = fields.next()?;
    fields.next()?; // the permissions: `rw-p`, `r--s`; which of them mapped the file is not asked
    let offset = u64::from_str_radix(fields.next()?, 16).ok()?;
    let dev = fields.next()?.to_owned();
    let inode = fields.next()?.to_owned();
    range.contains('-').then_some(())?;
    Some(Mapping {
        store: (dev, inode),
        offset,
        path: PathBuf::from(path),
        size: 0,
        resident: 0,
    })
}

/// The file a mapping header names: the text after its fifth field, with the kernel's ` (deleted)`
/// off it. `None` for a line with fewer than five fields, and for a mapping whose name is no
/// absolute path: an anonymous mapping has no name, and `[stack]` is not a file.
fn header_path(header: &str) -> Option<&str> {
    let mut rest = header;
    for _ in 0..5 {
        let body = rest.trim_start();
        let gap = body.find(char::is_whitespace)?;
        rest = &body[gap..];
    }
    let path = rest.trim_start();
    let path = path.strip_suffix(DELETED).unwrap_or(path);
    path.starts_with('/').then_some(path)
}

/// The number of one figure of a mapping's block (`Size:  47104 kB`), in KiB: `None` for a line
/// that is not that figure, and for a number the text does not state.
fn figure_kib(line: &str, figure: &str) -> Option<u64> {
    let (key, value) = line.split_once(':')?;
    (key.trim_end() == figure)
        .then(|| value.split_whitespace().next())??
        .parse::<u64>()
        .ok()
}

/// What the mappings of a backend's processes say of the model's files: every region of a file in
/// scope, counted once. A backend that forks a worker maps the same file in both of them, and the
/// kernel's `Size` of the region is the same pages twice over, so a region of one dev, inode,
/// offset and size is summed once. `disk_only` is the mapped size less the resident part: what
/// stands on the disk now and is read when the engine touches it, never a negative.
fn model_mapping(mappings: &[Mapping], files: &ModelFiles) -> ModelMapping {
    let mut seen = std::collections::BTreeSet::new();
    let mut mapped = 0u64;
    let mut resident = 0u64;
    for mapping in mappings {
        if !files.holds(&mapping.path) || !seen.insert(region_of(mapping)) {
            continue;
        }
        mapped = mapped.saturating_add(mapping.size);
        resident = resident.saturating_add(mapping.resident);
    }
    ModelMapping {
        mapped: Mib::from(mapped / BYTES_PER_MIB),
        disk_only: Mib::from(mapped.saturating_sub(resident) / BYTES_PER_MIB),
    }
}

/// What one mapping is of: its file's dev and inode, its offset in it and its size. The key that
/// tells the same pages, mapped twice, from two mappings of two files.
fn region_of(mapping: &Mapping) -> (&str, &str, u64, u64) {
    (
        &mapping.store.0,
        &mapping.store.1,
        mapping.offset,
        mapping.size,
    )
}

/// What `root` and everything it started have mapped of the model's files, read of the kernel: the
/// mappings of every process of the family, unioned. `None` when not one of them can be read — a
/// process that is gone, a system with no such file, a list past the bound.
pub(crate) fn mapped_of_backend(root: Pid, files: &ModelFiles) -> Option<ModelMapping> {
    let mut all: Vec<Mapping> = Vec::new();
    let mut read_one = false;
    for pid in listed_pids() {
        if !crate::platform::process::in_family(pid, root) {
            continue;
        }
        let Some(text) = read_smaps_capped(&smaps_path(pid)) else {
            continue;
        };
        read_one = true;
        all.extend(file_mappings(&text));
    }
    read_one.then(|| model_mapping(&all, files))
}

/// The text of one `smaps` file, read up to [`SMAPS_LIMIT`] bytes plus one; `None` for a file that
/// is not there, cannot be opened, is empty, is not text, or is past the bound.
fn read_smaps_capped(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    file.take(SMAPS_LIMIT + 1).read_to_string(&mut text).ok()?;
    (!text.is_empty()).then_some(())?;
    (u64::try_from(text.len()).unwrap_or(u64::MAX) <= SMAPS_LIMIT).then_some(text)
}

/// The `smaps` file of `pid`: one block per mapping, with the kernel's figures of it.
fn smaps_path(pid: Pid) -> PathBuf {
    PathBuf::from(format!("/proc/{pid}/smaps"))
}

/// One file-backed mapping of a `smaps` text: the file it is of, and what the kernel says of the
/// region.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mapping {
    /// The backing store the header names, `dev` and `inode`: the pages of one file that two
    /// processes map are the same pages, and this is what tells them apart from two files.
    store: (String, String),
    /// The offset in the file the mapping starts at, as the header writes it in hex.
    offset: u64,
    /// The path of the file.
    path: PathBuf,
    /// `Size`: the bytes of the file this region maps.
    size: u64,
    /// `Rss`: the bytes of it that stand in RAM.
    resident: u64,
}

/// The text of `path`, read up to [`READ_LIMIT`] bytes; `None` for a file that is not there,
/// cannot be opened, is empty, or is not text.
fn read_capped(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    file.take(READ_LIMIT).read_to_string(&mut text).ok()?;
    (!text.is_empty()).then_some(text)
}

/// Every process id `/proc` lists, at most [`PROCESS_SCAN_LIMIT`] of them.
fn listed_pids() -> Vec<Pid> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .map(Pid::from)
        .take(PROCESS_SCAN_LIMIT)
        .collect()
}

/// The `status` file of `pid`.
fn status_path(pid: Pid) -> PathBuf {
    PathBuf::from(format!("/proc/{pid}/status"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;
    use std::fs;

    #[test]
    fn anon_and_shmem_are_the_scope_resident_memory() {
        let stat = "anon 1048576\nfile 999999999\nshmem 2097152\nslab_reclaimable 4096\n";
        assert_eq!(stat_resident_mib(stat), Some(Mib::from(3)));
    }

    #[test]
    fn a_stat_naming_neither_anon_nor_shmem_is_no_figure() {
        assert_eq!(stat_resident_mib("file 1048576\ninactive_anon 2\n"), None);
        assert_eq!(stat_resident_mib(""), None);
        assert_eq!(
            stat_resident_mib("anon not-a-number\nshmem 1048576\n"),
            None
        );
    }

    #[test]
    fn the_page_cache_is_not_resident_memory() {
        // A memory-mapped model's weights are `file`: read when needed, gone when memory is short.
        assert_eq!(
            stat_resident_mib("anon 0\nfile 90000000000\nshmem 0\n"),
            Some(Mib::from(0))
        );
    }

    #[test]
    fn a_stat_key_is_matched_whole() {
        // `anon_thp` is a different line; only the whole key `anon` counts.
        let stat = "anon_thp 104857600\nanon 1048576\nshmem 0\n";
        assert_eq!(stat_resident_mib(stat), Some(Mib::from(1)));
    }

    #[test]
    fn a_sum_past_the_unit_saturates() {
        let stat = format!("anon {}\nshmem {}\n", u64::MAX, u64::MAX);
        assert_eq!(
            stat_resident_mib(&stat),
            Some(Mib::from(u64::MAX / BYTES_PER_MIB))
        );
    }

    #[test]
    fn the_vm_rss_of_a_status_is_read_in_kib() {
        let status =
            "Name: model-server\nState: S (sleeping)\nVmRSS:\t  2048 kB\nVmSize:\t 999999 kB\n";
        assert_eq!(status_rss_mib(status), Some(Mib::from(2)));
    }

    #[test]
    fn a_status_without_a_readable_vm_rss_is_no_figure() {
        assert_eq!(status_rss_mib("Name: x\nVmSize:\t1 kB\n"), None);
        assert_eq!(status_rss_mib("VmRSS:\tnot a number kB\n"), None);
    }

    #[test]
    fn the_scope_directory_is_below_the_cgroup_mount() {
        // The unit name of the user manager is built, not written, so that no line reads as an
        // e-mail address.
        let manager = format!("user{}1000.service", '@');
        let cgroup = format!(
            "/user.slice/user-1000.slice/{manager}/app.slice/inference-brain-backend-m-9.scope"
        );
        assert_eq!(
            scope_directory(Path::new("/sys"), &cgroup),
            Some(
                PathBuf::from("/sys/fs/cgroup/user.slice/user-1000.slice")
                    .join(manager)
                    .join("app.slice/inference-brain-backend-m-9.scope")
            )
        );
    }

    #[test]
    fn the_root_of_the_hierarchy_is_nobody_s_scope() {
        assert_eq!(scope_directory(Path::new("/sys"), "/"), None);
        assert_eq!(scope_directory(Path::new("/sys"), ""), None);
    }

    #[test]
    fn a_read_stops_at_the_bound() {
        let temp = TempDir::new("resident-bound");
        let path = temp.path().join("memory.stat");
        // The keys sit past the bound: a reading that stopped at the bound finds neither.
        let filler = "x".repeat(usize::try_from(READ_LIMIT).unwrap() + 1024);
        fs::write(&path, format!("{filler}\nanon 1048576\nshmem 1048576\n")).unwrap();
        let text = read_capped(&path).expect("the file is readable");
        assert_eq!(
            u64::try_from(text.len()).expect("a length is a count"),
            READ_LIMIT
        );
        assert_eq!(stat_resident_mib(&text), None);
        // The same keys within the bound are read.
        fs::write(&path, "anon 1048576\nshmem 1048576\n").unwrap();
        assert_eq!(
            stat_resident_mib(&read_capped(&path).expect("the file is readable")),
            Some(Mib::from(2))
        );
    }

    #[test]
    fn a_file_that_is_not_there_is_no_figure() {
        let temp = TempDir::new("resident-missing");
        assert_eq!(read_capped(&temp.path().join("memory.stat")), None);
    }

    #[test]
    fn a_process_that_is_not_there_holds_nothing() {
        // above the kernel's pid limit, so no process can ever have it
        assert_eq!(of_backend(Pid::from(u32::MAX)), None);
    }

    #[test]
    fn this_process_holds_its_own_memory() {
        // Read of the running test: scope where the machine has one, `VmRSS` where it has none.
        let held = of_backend(Pid::from(std::process::id()));
        assert!(
            held.is_some_and(|mib| mib.get() > 0),
            "a live process holds memory: {held:?}"
        );
    }

    // --- what of the model's files stands on the disk (Task AA4) -------------------------------

    /// One file mapping of a synthetic `smaps`, as the kernel writes its block: a header naming
    /// the file, then the figures of the region. `index` moves the address, the offset and the
    /// inode, so that two blocks of one path are two mappings and not one repeated.
    fn file_mapping(index: usize, path: &str, size_kib: u64, rss_kib: u64) -> String {
        format!(
            "7f000{index:04x}000-7f000{index:04x}fff rw-p 000{index:04x}0 08:01 {} {path}\nSize: {size_kib} kB\nRss: {rss_kib} kB\nPss: {rss_kib} kB\n",
            1000 + index
        )
    }

    /// A mapping of no file: the engine's own memory, the heap, a stack.
    fn anon_mapping(index: usize, size_kib: u64, rss_kib: u64) -> String {
        format!(
            "55000{index:04x}000-55000{index:04x}fff rw-p 00000000 00:00 0\nSize: {size_kib} kB\nRss: {rss_kib} kB\nPss: {rss_kib} kB\n",
        )
    }

    /// The scope of the synthetic model: an artifact in a directory of its own.
    fn scope() -> ModelFiles {
        ModelFiles::of_artifact(Path::new("/models/aster/aster.gguf"))
            .expect("an artifact has a scope")
    }

    #[test]
    fn the_mapped_and_resident_bytes_of_the_model_files_are_summed() {
        let smaps = format!(
            "{}{}",
            anon_mapping(1, 4_194_304, 2_097_152),
            file_mapping(2, "/models/aster/aster.gguf", 47_104, 33_792)
        );
        let read = model_mapping(&file_mappings(&smaps), &scope());
        // 46 GiB mapped of the model's own file, 33 GiB of it in RAM: 13 GiB stays on the disk.
        assert_eq!(read.mapped, Mib::from(46));
        assert_eq!(read.disk_only, Mib::from(13));
    }

    #[test]
    fn a_mapping_outside_the_model_directory_is_ignored() {
        let smaps = format!(
            "{}{}{}",
            file_mapping(1, "/usr/lib/libc.so", 8_192, 8_192),
            file_mapping(2, "/models/other/other.gguf", 8_192, 1_024),
            file_mapping(3, "/models/aster/aster-00002-of-00002.gguf", 8_192, 2_048)
        );
        let read = model_mapping(&file_mappings(&smaps), &scope());
        // The engine's own libraries and another model's file are not this model's weights; the
        // shard beside it is.
        assert_eq!(read.mapped, Mib::from(8));
        assert_eq!(read.disk_only, Mib::from(6));
    }

    #[test]
    fn the_same_mapping_of_two_processes_is_counted_once() {
        let block = file_mapping(1, "/models/aster/aster.gguf", 47_104, 33_792);
        let once = file_mappings(&block);
        let mut twice = once.clone();
        twice.extend(file_mappings(&block));
        // A backend that forks a worker maps its model in both of them: the same pages, one
        // figure. The kernel's `Size` of a region is not additive across processes.
        assert_eq!(
            model_mapping(&once, &scope()),
            model_mapping(&twice, &scope())
        );
    }

    #[test]
    fn two_regions_of_one_file_are_two_mappings() {
        let mut mappings =
            file_mappings(&file_mapping(1, "/models/aster/aster.gguf", 47_104, 33_792));
        mappings.extend(file_mappings(&file_mapping(
            2,
            "/models/aster/aster.gguf",
            47_104,
            33_792,
        )));
        let read = model_mapping(&mappings, &scope());
        assert_eq!(read.mapped, Mib::from(92));
        assert_eq!(read.disk_only, Mib::from(26));
    }

    #[test]
    fn the_disk_part_is_never_a_negative() {
        // A region can be listed with more resident than mapped (a shared page counted in both of
        // the processes that map it): what stands on the disk is then nothing.
        let read = model_mapping(
            &file_mappings(&file_mapping(1, "/models/aster/aster.gguf", 1_024, 2_048)),
            &scope(),
        );
        assert_eq!(read.mapped, Mib::from(1));
        assert_eq!(read.disk_only, Mib::from(0));
    }

    #[test]
    fn a_file_deleted_while_it_stays_mapped_is_the_model_file() {
        let block = "7f000001000-7f000001fff rw-p 00000000 08:01 1001 /models/aster/aster.gguf (deleted)\nSize: 47104 kB\nRss: 33792 kB\n";
        let read = model_mapping(&file_mappings(block), &scope());
        assert_eq!(read.mapped, Mib::from(46));
    }

    #[test]
    fn the_scope_of_an_artifact_is_the_artifact_and_its_directory() {
        let files = scope();
        assert!(files.holds(Path::new("/models/aster/aster.gguf")));
        assert!(files.holds(Path::new("/models/aster/aster-00002-of-00002.gguf")));
        assert!(files.holds(Path::new("/models/aster/pack/layers/0000.gguf")));
        assert!(!files.holds(Path::new("/models/aster2/aster.gguf")));
        assert!(!files.holds(Path::new("/models/other/other.gguf")));
        assert!(!files.holds(Path::new("/usr/lib/libc.so")));
    }

    #[test]
    fn a_scope_at_the_root_of_the_filesystem_is_the_file_alone() {
        let files =
            ModelFiles::of_artifact(Path::new("/aster.gguf")).expect("the root has the file");
        assert!(files.holds(Path::new("/aster.gguf")));
        // A scope of `/` would be every file the process maps, which is no model's files.
        assert!(!files.holds(Path::new("/models/aster/aster.gguf")));
    }

    #[test]
    fn an_artifact_that_names_no_directory_is_its_own_scope() {
        // A row whose file is a bare name has no directory to state; the file still counts.
        let files =
            ModelFiles::of_artifact(Path::new("aster.gguf")).expect("the file alone is a scope");
        assert!(files.holds(Path::new("aster.gguf")));
        assert!(!files.holds(Path::new("/models/aster/aster.gguf")));
        assert!(ModelFiles::of_artifact(Path::new("/")).is_none());
    }

    #[test]
    fn a_smaps_past_the_bound_is_no_figure() {
        let temp = TempDir::new("smaps-bound");
        let path = temp.path().join("smaps");
        // One mapping within the bound is read; a file past it is not a list this answers from.
        fs::write(
            &path,
            file_mapping(1, "/models/aster/aster.gguf", 47_104, 33_792),
        )
        .unwrap();
        let text = read_smaps_capped(&path).expect("a small file is readable");
        assert!(text.contains("aster.gguf"), "{text}");
        let filler = "x".repeat(usize::try_from(SMAPS_LIMIT).unwrap() + 1024);
        fs::write(&path, filler).unwrap();
        assert_eq!(read_smaps_capped(&path), None);
        assert_eq!(read_smaps_capped(&temp.path().join("absent")), None);
    }

    #[test]
    fn a_process_that_is_not_there_maps_nothing() {
        // above the kernel's pid limit, so no process can ever have it
        assert_eq!(mapped_of_backend(Pid::from(u32::MAX), &scope()), None);
    }

    #[test]
    fn this_process_maps_nothing_of_a_model_directory_it_did_not_open() {
        let temp = TempDir::new("smaps-live");
        let files =
            ModelFiles::of_artifact(&temp.path().join("aster.gguf")).expect("a file has a scope");
        // Read of the running test: the kernel answers, and the model's directory is not mapped.
        assert_eq!(
            mapped_of_backend(Pid::from(std::process::id()), &files),
            Some(ModelMapping {
                mapped: Mib::from(0),
                disk_only: Mib::from(0),
            })
        );
    }
}
