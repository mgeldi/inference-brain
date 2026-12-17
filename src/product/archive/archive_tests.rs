//! What a hostile or broken release archive can and cannot do to `archive::extract`, and the
//! install-plan rules that run before any byte is downloaded. Archives are built in memory
//! (TAR members are written as raw header bytes, because `tar::Header::set_path` refuses the
//! very names these tests need) and put below a `TempDir`; nothing here touches the network.
//!
//! Every hostile name or link target stays inside the test's own `TempDir`, so a regression
//! that lets one through writes into the directory the test removes, never outside it.

use super::{
    ArchiveError, ArchiveFormat, Extraction, InstallPlan, InstallSource, MAX_ARCHIVE_ENTRIES,
    MAX_EXTRACTED_BYTES, Scratch, copy_limited, extract, install, make_executable, run_checked,
    strip_path, validate_payload,
};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::types::ProductPlatform;
use crate::testkit::TempDir;
use std::fs::File;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

// ---- archive builders -------------------------------------------------------------------

pub(super) type TarMember = (tar::Header, Vec<u8>);

fn header(
    name: &str,
    kind: tar::EntryType,
    mode: u32,
    size: u64,
    link: Option<&str>,
) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
    header.set_entry_type(kind);
    header.set_mode(mode);
    header.set_size(size);
    if let Some(link) = link {
        header.set_link_name(link).unwrap();
    }
    header.set_cksum();
    header
}

pub(super) fn file(name: &str, mode: u32, data: &[u8]) -> TarMember {
    let header = header(name, tar::EntryType::Regular, mode, data.len() as u64, None);
    (header, data.to_vec())
}

pub(super) fn directory(name: &str) -> TarMember {
    (
        header(name, tar::EntryType::Directory, 0o755, 0, None),
        Vec::new(),
    )
}

pub(super) fn symlink(name: &str, target: &str) -> TarMember {
    (
        header(name, tar::EntryType::Symlink, 0o777, 0, Some(target)),
        Vec::new(),
    )
}

pub(super) fn special(name: &str, kind: tar::EntryType, link: Option<&str>) -> TarMember {
    (header(name, kind, 0o644, 0, link), Vec::new())
}

pub(super) fn tar_of(members: Vec<TarMember>) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (header, data) in members {
        builder.append(&header, data.as_slice()).unwrap();
    }
    builder.into_inner().unwrap()
}

pub(super) fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

pub(super) enum ZipMember<'a> {
    File(&'a str, &'a [u8]),
    /// A file whose Unix mode, as the archive stores it, is the third field.
    #[cfg(unix)]
    FileWithMode(&'a str, &'a [u8], u32),
    Directory(&'a str),
    Symlink(&'a str, &'a str),
}

fn zip_options() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .unix_permissions(0o644)
}

pub(super) fn zip_of(members: &[ZipMember<'_>]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for member in members {
        match member {
            ZipMember::File(name, data) => {
                writer.start_file(*name, zip_options()).unwrap();
                writer.write_all(data).unwrap();
            }
            #[cfg(unix)]
            ZipMember::FileWithMode(name, data, mode) => {
                writer
                    .start_file(*name, zip_options().unix_permissions(*mode))
                    .unwrap();
                writer.write_all(data).unwrap();
            }
            ZipMember::Directory(name) => writer.add_directory(*name, zip_options()).unwrap(),
            ZipMember::Symlink(name, target) => {
                writer.add_symlink(*name, *target, zip_options()).unwrap();
            }
        }
    }
    writer.finish().unwrap().into_inner()
}

/// The archive with the "version made by" host system byte of every central-directory entry
/// replaced (0 is MS-DOS, 3 Unix, 10 NTFS). The attribute bits stay as the writer put them.
fn with_host_system(mut zip: Vec<u8>, host: u8) -> Vec<u8> {
    const CENTRAL_ENTRY: &[u8; 4] = b"PK\x01\x02";
    // The host byte is the sixth byte of the entry: signature, then the 2-byte version made by.
    const HOST_OFFSET: usize = 5;
    let starts: Vec<usize> = zip
        .windows(CENTRAL_ENTRY.len())
        .enumerate()
        .filter(|(_, window)| *window == CENTRAL_ENTRY)
        .map(|(start, _)| start)
        .collect();
    assert!(!starts.is_empty(), "no central-directory entry to patch");
    for start in starts {
        zip[start + HOST_OFFSET] = host;
    }
    zip
}

// ---- fixture ----------------------------------------------------------------------------

/// A temporary directory holding `backend.download` and an empty `payload/`, the layout
/// `install` hands to `extract`, plus a job to cancel.
struct Staged {
    tmp: TempDir,
    store: JobStore,
    job: JobHandle,
}

impl Staged {
    fn new() -> Self {
        let tmp = TempDir::new("product-extract");
        std::fs::create_dir(tmp.join("payload")).unwrap();
        let store = JobStore::default();
        let job = store.create("extract", tmp.join("job.log"));
        Self { tmp, store, job }
    }

    fn with_archive(bytes: &[u8]) -> Self {
        let staged = Self::new();
        staged.put(bytes);
        staged
    }

    fn put(&self, bytes: &[u8]) {
        self.tmp.write("backend.download", bytes);
    }

    fn payload(&self) -> PathBuf {
        self.tmp.join("payload")
    }

    /// An absolute path that points into this test's directory, for a hostile entry name.
    fn absolute_name(&self, leaf: &str) -> String {
        format!("{}/{leaf}", self.tmp.path().display())
    }

    fn extract(&self, format: &ArchiveFormat, strip: usize) -> Result<(), ArchiveError> {
        extract(&Extraction {
            archive: &self.tmp.join("backend.download"),
            destination: &self.payload(),
            format,
            executable: Path::new("tool"),
            strip,
            job: &self.job,
        })
    }

    /// Everything below the payload directory, sorted, directories with a trailing `/`.
    fn extracted(&self) -> Vec<String> {
        listing(&self.payload())
    }

    /// Nothing was written beside the payload and nothing at all was extracted.
    fn assert_untouched(&self, what: &str) {
        assert_eq!(
            listing(self.tmp.path()),
            ["backend.download", "payload/"],
            "{what}: something was written outside the payload"
        );
        assert!(
            self.extracted().is_empty(),
            "{what}: {:?}",
            self.extracted()
        );
    }
}

fn listing(root: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let relative = entry.path().strip_prefix(base).unwrap().to_owned();
            let name = relative.to_string_lossy().replace('\\', "/");
            if entry.file_type().unwrap().is_dir() {
                found.push(format!("{name}/"));
                walk(base, &entry.path(), found);
            } else {
                found.push(name);
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found
}

// ---- ZIP rules --------------------------------------------------------------------------

#[test]
fn zip_rejects_parent_directory_entries() {
    for name in ["../escaped.txt", "top/../../escaped.txt", "..\\escaped.txt"] {
        let staged = Staged::with_archive(&zip_of(&[ZipMember::File(name, b"x")]));
        let error = staged
            .extract(&ArchiveFormat::Zip, 0)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unsafe path"), "{name}: {error}");
        staged.assert_untouched(name);
    }
}

/// A drive-letter name was refused. On Windows `C:/x` is an absolute path and is reported as
/// one; every other form (`C:x`, `top/C:/x`) is a drive-letter path on every host.
fn is_drive_refusal(error: &str) -> bool {
    error.contains("drive-letter path") || error.contains("absolute path")
}

/// A rooted name (`/etc/x`, `\x`) or an absolute one was refused. On Unix a leading `/` makes a path
/// absolute. On Windows `/etc/x` and `\x` are rooted without a drive, so they are not absolute:
/// `strip_path` turns them away as unsafe paths (the root component) instead. Either way the name
/// is refused.
fn is_rooted_refusal(error: &str) -> bool {
    error.contains("absolute path") || (cfg!(windows) && error.contains("unsafe path"))
}

#[test]
fn zip_rejects_drive_letter_paths() {
    // ZIP names are read with `\` as a separator: `top\C:\escaped.txt` is `top/C:/escaped.txt`.
    for name in [
        "C:/escaped.txt",
        "C:\\escaped.txt",
        "c:escaped.txt",
        "top/C:/escaped.txt",
        "top\\C:\\escaped.txt",
        "a/C:escaped.txt",
    ] {
        for strip in [0, 1] {
            let staged = Staged::with_archive(&zip_of(&[ZipMember::File(name, b"x")]));
            let error = staged
                .extract(&ArchiveFormat::Zip, strip)
                .unwrap_err()
                .to_string();
            assert!(is_drive_refusal(&error), "{name} (strip {strip}): {error}");
            staged.assert_untouched(name);
        }
    }
}

#[test]
fn tar_rejects_a_drive_letter_below_the_stripped_component() {
    // After one stripped component `top/C:/escaped.txt` is `C:/escaped.txt`: a Windows host
    // would resolve it against the drive, not the destination.
    let staged = Staged::with_archive(&tar_of(vec![file("top/C:/escaped.txt", 0o644, b"x")]));

    let error = staged
        .extract(&ArchiveFormat::Tar, 1)
        .unwrap_err()
        .to_string();

    assert!(is_drive_refusal(&error), "{error}");
    staged.assert_untouched("top/C:/escaped.txt");
}

#[test]
fn zip_rejects_absolute_paths() {
    let staged = Staged::new();
    let absolute = staged.absolute_name("absolute.txt");
    for name in [absolute.as_str(), "\\absolute.txt"] {
        staged.put(&zip_of(&[ZipMember::File(name, b"x")]));
        let error = staged
            .extract(&ArchiveFormat::Zip, 0)
            .unwrap_err()
            .to_string();
        assert!(is_rooted_refusal(&error), "{name}: {error}");
        staged.assert_untouched(name);
    }
}

#[test]
fn zip_rejects_symlinks_pointing_outside_the_root() {
    let staged = Staged::new();
    let absolute = staged.absolute_name("outside");
    for target in ["../outside", absolute.as_str()] {
        staged.put(&zip_of(&[ZipMember::Symlink("link", target)]));
        let error = staged
            .extract(&ArchiveFormat::Zip, 0)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("cannot contain symbolic links"),
            "{target}: {error}"
        );
        staged.assert_untouched(target);
    }
}

/// TAR allows a relative symlink inside the root; ZIP refuses every symlink, including one that
/// stays inside it. The stricter side is safe, and this pins the policy.
#[test]
fn zip_rejects_every_symlink_even_one_that_stays_inside_the_root() {
    let staged = Staged::with_archive(&zip_of(&[
        ZipMember::File("lib/libx.so.1", b"lib"),
        ZipMember::Symlink("lib/libx.so", "libx.so.1"),
    ]));

    let error = staged
        .extract(&ArchiveFormat::Zip, 0)
        .unwrap_err()
        .to_string();

    assert!(error.contains("cannot contain symbolic links"), "{error}");
}

/// The refusal reads the file type the archive stores, not the host system the entry names. An
/// entry that says it was made on MS-DOS but carries a symlink mode in its high attribute bits
/// is still a symlink to an extractor that honours the bits; zip 9's own `unix_mode` reads such
/// an entry from the DOS attributes alone and calls it a plain file.
#[test]
fn zip_rejects_a_symlink_whatever_host_system_the_entry_names() {
    for host in [0u8, 3, 10] {
        let staged = Staged::with_archive(&with_host_system(
            zip_of(&[ZipMember::Symlink("link", "../outside")]),
            host,
        ));

        let error = staged
            .extract(&ArchiveFormat::Zip, 0)
            .unwrap_err()
            .to_string();

        assert!(
            error.contains("cannot contain symbolic links"),
            "host {host}: {error}"
        );
        staged.assert_untouched(&format!("host {host}"));
    }
}

#[test]
fn zip_extracts_nested_files_and_directories() {
    let staged = Staged::with_archive(&zip_of(&[
        ZipMember::Directory("bin/"),
        ZipMember::File("bin/tool", b"binary"),
        ZipMember::File("share/doc/readme.txt", b"docs"),
    ]));

    staged.extract(&ArchiveFormat::Zip, 0).unwrap();

    assert_eq!(
        staged.extracted(),
        [
            "bin/",
            "bin/tool",
            "share/",
            "share/doc/",
            "share/doc/readme.txt"
        ]
    );
    assert_eq!(
        std::fs::read(staged.payload().join("bin/tool")).unwrap(),
        b"binary"
    );
}

#[test]
fn zip_with_more_entries_than_the_cap_is_rejected_before_anything_is_extracted() {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..=MAX_ARCHIVE_ENTRIES {
        writer
            .start_file(format!("f{index}"), zip_options())
            .unwrap();
    }
    let staged = Staged::with_archive(&writer.finish().unwrap().into_inner());

    let error = staged
        .extract(&ArchiveFormat::Zip, 0)
        .unwrap_err()
        .to_string();

    assert!(error.contains("too many entries"), "{error}");
    staged.assert_untouched("entry cap");
}

// ---- TAR rules --------------------------------------------------------------------------

#[test]
fn tar_rejects_parent_directory_entries() {
    for name in ["../escaped.txt", "top/../../escaped.txt"] {
        let staged = Staged::with_archive(&tar_of(vec![file(name, 0o644, b"x")]));
        let error = staged
            .extract(&ArchiveFormat::Tar, 0)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unsafe path"), "{name}: {error}");
        staged.assert_untouched(name);
    }
}

#[test]
fn tar_rejects_absolute_paths() {
    let staged = Staged::new();
    let name = staged.absolute_name("absolute.txt");
    staged.put(&tar_of(vec![file(&name, 0o644, b"x")]));

    let error = staged
        .extract(&ArchiveFormat::Tar, 0)
        .unwrap_err()
        .to_string();

    assert!(error.contains("absolute path"), "{error}");
    staged.assert_untouched("absolute path");
}

/// Windows refuses every tar symlink instead (`links_tests`).
#[cfg(unix)]
#[test]
fn tar_rejects_symlinks_pointing_outside_the_root() {
    let staged = Staged::new();
    let absolute = staged.absolute_name("outside");
    for target in ["../outside", "lib/../../outside", absolute.as_str()] {
        staged.put(&tar_of(vec![symlink("link", target)]));
        let error = staged
            .extract(&ArchiveFormat::Tar, 0)
            .unwrap_err()
            .to_string();
        let expected = if target == absolute {
            "relative and contain no traversal"
        } else {
            "leads outside the runtime"
        };
        assert!(error.contains(expected), "{target}: {error}");
        staged.assert_untouched(target);
    }
}

#[test]
fn tar_rejects_hard_links() {
    for target in ["tool", "../outside"] {
        let member = special("alias", tar::EntryType::Link, Some(target));
        let staged = Staged::with_archive(&tar_of(vec![file("tool", 0o755, b"x"), member]));
        let error = staged
            .extract(&ArchiveFormat::Tar, 0)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("hard link or special file"),
            "{target}: {error}"
        );
        assert!(!staged.payload().join("alias").exists(), "{target}");
    }
}

#[test]
fn tar_rejects_device_nodes_and_pipes() {
    for kind in [
        tar::EntryType::Char,
        tar::EntryType::Block,
        tar::EntryType::Fifo,
    ] {
        let staged = Staged::with_archive(&tar_of(vec![special("dev/node", kind, None)]));
        let error = staged
            .extract(&ArchiveFormat::Tar, 0)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("hard link or special file"),
            "{kind:?}: {error}"
        );
        assert!(!staged.payload().join("dev/node").exists(), "{kind:?}");
    }
}

#[test]
fn tar_with_more_entries_than_the_cap_is_rejected() {
    // One-component names with a strip count of one are skipped without touching the disk, so
    // the cap is what stops the loop. The 128 MiB of headers go straight to a file (gzip would
    // cost seconds of CPU for the same check).
    let staged = Staged::new();
    let output =
        std::io::BufWriter::new(File::create(staged.tmp.join("backend.download")).unwrap());
    let mut builder = tar::Builder::new(output);
    for index in 0..=MAX_ARCHIVE_ENTRIES {
        let (header, _) = file(&format!("f{index}"), 0o644, b"");
        builder.append(&header, &b""[..]).unwrap();
    }
    builder.into_inner().unwrap().into_inner().unwrap();

    let error = staged
        .extract(&ArchiveFormat::Tar, 1)
        .unwrap_err()
        .to_string();

    assert!(error.contains("too many entries"), "{error}");
    staged.assert_untouched("entry cap");
}

#[test]
fn tar_member_declaring_more_than_the_extracted_size_cap_is_rejected_before_any_write() {
    // The header claims 12 GiB + 1 byte and no data follows: the declared size alone is refused.
    let oversized = header(
        "big.bin",
        tar::EntryType::Regular,
        0o644,
        MAX_EXTRACTED_BYTES + 1,
        None,
    );
    let staged = Staged::with_archive(oversized.as_bytes());

    let error = staged
        .extract(&ArchiveFormat::Tar, 0)
        .unwrap_err()
        .to_string();

    assert!(error.contains("extracted size safety limit"), "{error}");
    staged.assert_untouched("declared size");
}

#[test]
fn extracted_size_cap_counts_bytes_across_members_and_stops_at_the_limit() {
    let mut total = MAX_EXTRACTED_BYTES - 10;
    let mut sink = Vec::new();

    copy_limited(&mut &[7u8; 10][..], &mut sink, &mut total).unwrap();
    assert_eq!(
        total, MAX_EXTRACTED_BYTES,
        "exactly the cap is still allowed"
    );

    let error = copy_limited(&mut &[7u8; 1][..], &mut sink, &mut total)
        .unwrap_err()
        .to_string();
    assert!(error.contains("extracted size safety limit"), "{error}");
    assert_eq!(sink.len(), 10, "the byte over the cap was written");
}

#[test]
fn tar_gz_extracts_nested_files_and_empty_directories() {
    let archive = gzip(&tar_of(vec![
        directory("top/"),
        directory("top/empty/"),
        file("top/bin/tool", 0o755, b"binary"),
        file("top/lib/libx.so", 0o644, b"library"),
    ]));
    let staged = Staged::with_archive(&archive);

    staged.extract(&ArchiveFormat::TarGz, 0).unwrap();

    assert_eq!(
        staged.extracted(),
        [
            "top/",
            "top/bin/",
            "top/bin/tool",
            "top/empty/",
            "top/lib/",
            "top/lib/libx.so"
        ]
    );
    assert_eq!(
        std::fs::read(staged.payload().join("top/lib/libx.so")).unwrap(),
        b"library"
    );
}

#[test]
fn tar_gz_reads_every_member_of_a_concatenated_gzip_stream() {
    let tar = tar_of(vec![
        file("BUILD.json", 0o644, b"build"),
        file("libcublas.so.13", 0o755, &[b'x'; 8192]),
        file("SYSTEM-LIBS.txt", 0o644, b"libs"),
    ]);
    let split = tar.len() / 2;
    let mut archive = gzip(&tar[..split]);
    archive.extend_from_slice(&gzip(&tar[split..]));
    let staged = Staged::with_archive(&archive);

    staged.extract(&ArchiveFormat::TarGz, 0).unwrap();

    assert_eq!(
        staged.extracted(),
        ["BUILD.json", "SYSTEM-LIBS.txt", "libcublas.so.13"]
    );
    assert_eq!(
        std::fs::read(staged.payload().join("libcublas.so.13"))
            .unwrap()
            .len(),
        8192
    );
}

#[test]
fn tar_gz_extracts_members_named_with_a_leading_dot() {
    let archive = gzip(&tar_of(vec![
        directory("./"),
        file("./strata-vision", 0o755, b"vision"),
        directory("./profiles/"),
        file("./profiles/qwen4.prof", 0o644, b"profile"),
        file("./strata-poly", 0o755, b"engine"),
    ]));
    let staged = Staged::with_archive(&archive);

    staged.extract(&ArchiveFormat::TarGz, 0).unwrap();

    assert_eq!(
        staged.extracted(),
        [
            "profiles/",
            "profiles/qwen4.prof",
            "strata-poly",
            "strata-vision"
        ]
    );
}

// ---- strip components -------------------------------------------------------------------

#[test]
fn strip_components_removes_the_leading_directory() {
    let members = || {
        vec![
            directory("release-1/"),
            file("release-1/bin/tool", 0o755, b"binary"),
            file("release-1/lib/libx.so", 0o644, b"library"),
        ]
    };
    let zipped = zip_of(&[
        ZipMember::Directory("release-1/"),
        ZipMember::File("release-1/bin/tool", b"binary"),
        ZipMember::File("release-1/lib/libx.so", b"library"),
    ]);
    for (format, archive) in [
        (ArchiveFormat::Tar, tar_of(members())),
        (ArchiveFormat::TarGz, gzip(&tar_of(members()))),
        (ArchiveFormat::Zip, zipped),
    ] {
        let staged = Staged::with_archive(&archive);
        staged.extract(&format, 1).unwrap();
        assert_eq!(
            staged.extracted(),
            ["bin/", "bin/tool", "lib/", "lib/libx.so"],
            "{format:?}"
        );
    }
}

#[test]
fn strip_components_applies_the_count_to_every_member() {
    let staged = Staged::with_archive(&tar_of(vec![file("a/b/c/tool", 0o755, b"x")]));

    staged.extract(&ArchiveFormat::Tar, 2).unwrap();

    assert_eq!(staged.extracted(), ["c/", "c/tool"]);
}

/// Members shallower than the strip count are skipped, not rejected: the top-level directory
/// entry of a release archive has exactly that depth, and a root-level file is dropped with it.
#[test]
fn strip_components_skips_entries_shallower_than_the_strip_count() {
    let staged = Staged::with_archive(&tar_of(vec![
        directory("release-1/"),
        file("README", 0o644, b"top-level file"),
        file("release-1/tool", 0o755, b"binary"),
    ]));

    staged.extract(&ArchiveFormat::Tar, 1).unwrap();

    assert_eq!(
        staged.extracted(),
        ["tool"],
        "the root-level README is dropped"
    );
}

#[test]
fn strip_path_removes_leading_components_and_refuses_unsafe_names() {
    let stripped = |name, count| strip_path(name, count).unwrap();
    assert_eq!(stripped("top/bin/tool", 1), Some(PathBuf::from("bin/tool")));
    assert_eq!(
        stripped("top/bin/tool", 0),
        Some(PathBuf::from("top/bin/tool"))
    );
    assert_eq!(stripped("top", 1), None);
    assert_eq!(stripped("top/", 1), None);
    assert_eq!(stripped("a/b", 5), None);
    assert_eq!(stripped("./", 0), None);
    assert_eq!(stripped("./", 1), None);
    assert_eq!(
        stripped("./top/bin/tool", 0),
        Some(PathBuf::from("top/bin/tool"))
    );
    assert_eq!(
        stripped("./top/bin/tool", 1),
        Some(PathBuf::from("bin/tool"))
    );

    assert!(
        strip_path("../x", 0)
            .unwrap_err()
            .to_string()
            .contains("unsafe path")
    );
    assert!(
        strip_path("a/../x", 1)
            .unwrap_err()
            .to_string()
            .contains("unsafe path")
    );
    assert!(is_rooted_refusal(
        &strip_path("/etc/x", 0).unwrap_err().to_string()
    ));
    // The strip count never hides an unsafe leading component: it is judged before stripping.
    assert!(
        strip_path("../top/x", 2)
            .unwrap_err()
            .to_string()
            .contains("unsafe path")
    );
}

#[test]
fn strip_path_refuses_a_drive_letter_in_any_component_whatever_the_host_and_the_strip_count() {
    let names = [
        "C:/x", "C:\\x", "c:/x", "C:x", "C:", "C:/top/x", "top/C:/x", "top/C:x", "a/C:x",
        "a/b/c:/x",
        // Any `<letter>:` component is refused, also one that is not a drive on Unix.
        "a:b/file",
    ];
    for name in names {
        for strip in [0, 1, 2] {
            let error = strip_path(name, strip).unwrap_err().to_string();
            assert!(is_drive_refusal(&error), "{name} (strip {strip}): {error}");
        }
    }
    // A longer first component, or a colon that is not the second byte, is an ordinary name.
    #[cfg(unix)]
    {
        for name in ["CD:/x", "top/CD:/x", "a/bc:d", "top/:x"] {
            assert_eq!(
                strip_path(name, 0).unwrap(),
                Some(PathBuf::from(name)),
                "{name}"
            );
        }
    }
}

// ---- raw binaries, payload checks, cancellation -----------------------------------------

#[test]
fn raw_binary_is_installed_as_is_and_made_executable() {
    let bytes = b"\x7fELF not really, but byte for byte".to_vec();
    let staged = Staged::with_archive(&bytes);
    let executable = Path::new("bin/llama-server");

    extract(&Extraction {
        archive: &staged.tmp.join("backend.download"),
        destination: &staged.payload(),
        format: &ArchiveFormat::RawExecutable,
        executable,
        strip: 0,
        job: &staged.job,
    })
    .unwrap();
    validate_payload(&staged.payload(), executable, &[]).unwrap();
    let installed = staged.payload().join(executable);
    make_executable(&installed).unwrap();

    assert_eq!(std::fs::read(&installed).unwrap(), bytes);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&installed).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "owner-only and executable");
    }
}

#[test]
fn payload_must_contain_the_executable_and_every_required_file() {
    let staged = Staged::with_archive(&tar_of(vec![
        file("bin/tool", 0o755, b"x"),
        file("lib/libx.so", 0o644, b"x"),
        directory("share/"),
    ]));
    staged.extract(&ArchiveFormat::Tar, 0).unwrap();
    let payload = staged.payload();
    let tool = Path::new("bin/tool");

    validate_payload(
        &payload,
        tool,
        &[PathBuf::from("lib/libx.so"), PathBuf::from("share")],
    )
    .unwrap();
    let missing_executable = validate_payload(&payload, Path::new("bin/other"), &[]);
    assert!(
        missing_executable
            .unwrap_err()
            .to_string()
            .contains("missing executable")
    );
    let missing_file = validate_payload(&payload, tool, &[PathBuf::from("lib/missing.so")]);
    assert!(
        missing_file
            .unwrap_err()
            .to_string()
            .contains("missing required file")
    );
    let traversal = validate_payload(&payload, tool, &[PathBuf::from("../backend.download")]);
    assert!(traversal.unwrap_err().to_string().contains("no traversal"));
    let escaping_executable = validate_payload(&payload, Path::new("../backend.download"), &[]);
    assert!(
        escaping_executable
            .unwrap_err()
            .to_string()
            .contains("no traversal")
    );
}

#[test]
fn extraction_stops_when_the_job_is_cancelled() {
    let staged = Staged::with_archive(&tar_of(vec![file("tool", 0o755, b"x")]));
    staged.store.cancel(staged.job.id()).unwrap();

    let error = staged
        .extract(&ArchiveFormat::Tar, 0)
        .unwrap_err()
        .to_string();

    assert_eq!(error, "operation cancelled");
    staged.assert_untouched("cancelled extraction");
}

#[test]
fn a_cancelled_job_does_not_start_the_program() {
    let tmp = TempDir::new("product-run-cancelled");
    let store = JobStore::default();
    let job = store.create("run", tmp.join("job.log"));
    store.cancel(job.id()).unwrap();

    // The program does not exist, so starting it would fail with a different error.
    let program = tmp.join("never-started");
    let error = run_checked(
        &program,
        &[],
        Duration::from_secs(5),
        &job,
        Scratch::default(),
    )
    .unwrap_err()
    .to_string();

    assert_eq!(error, "operation cancelled");
}

// ---- install plan rules (checked before the stage directory exists) ---------------------

fn archive_plan(url: &str, sha256: &str, executable: &str) -> InstallPlan {
    InstallPlan {
        id: "demo".into(),
        backend: "llama-cpp".into(),
        label: "demo runtime".into(),
        version: "b1".into(),
        platform: ProductPlatform::current(),
        architecture: "x86_64".into(),
        source: InstallSource::Archive {
            url: url.into(),
            sha256: sha256.into(),
            format: ArchiveFormat::TarGz,
            executable: PathBuf::from(executable),
            required_files: Vec::new(),
            strip_components: 1,
        },
        validation_args: vec!["--version".into()],
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

fn good_plan() -> InstallPlan {
    archive_plan(
        "https://downloads.example.invalid/demo.tar.gz",
        &"ab".repeat(32),
        "tool",
    )
}

/// `install` must refuse `plan` with `expected` in the message before it creates the stage.
fn assert_install_refused(plan: &InstallPlan, expected: &str, what: &str) {
    let tmp = TempDir::new("product-plan");
    let stage = tmp.join("stage");
    let job = JobStore::default().create("plan", tmp.join("job.log"));

    let error = install(plan, &stage, &job).unwrap_err().to_string();

    assert!(error.contains(expected), "{what}: {error}");
    assert!(
        !stage.exists(),
        "{what}: the stage was created for a refused plan"
    );
}

#[test]
fn install_refuses_urls_that_are_not_https() {
    for url in [
        "http://downloads.example.invalid/demo.tar.gz",
        "http://127.0.0.1:1/demo.tar.gz",
        "ftp://downloads.example.invalid/demo.tar.gz",
        "file:///etc/passwd",
        "//downloads.example.invalid/demo.tar.gz",
        "",
    ] {
        let plan = archive_plan(url, &"ab".repeat(32), "tool");
        assert_install_refused(&plan, "must use HTTPS", url);
    }
}

#[test]
fn install_requires_a_well_formed_sha256_for_a_remote_archive() {
    let url = "https://downloads.example.invalid/demo.tar.gz";
    for digest in [
        "",
        "ab",
        &"a".repeat(63),
        &"a".repeat(65),
        &format!("{}g", "a".repeat(63)),
    ] {
        let plan = archive_plan(url, digest, "tool");
        assert_install_refused(&plan, "64-digit SHA-256", digest);
    }
}

#[test]
fn install_refuses_an_executable_path_that_could_leave_the_runtime() {
    for executable in ["", "../tool", "/usr/bin/tool", "bin/../../tool", "."] {
        let mut plan = good_plan();
        if let InstallSource::Archive {
            executable: path, ..
        } = &mut plan.source
        {
            *path = PathBuf::from(executable);
        }
        assert_install_refused(&plan, "relative and contain no traversal", executable);
    }
}

#[test]
fn install_refuses_a_plan_without_a_safe_identity_or_validation_command() {
    type Edit = fn(&mut InstallPlan);
    let cases: [(&str, Edit); 4] = [
        ("empty id", |plan| plan.id.clear()),
        ("empty version", |plan| plan.version.clear()),
        ("no validation command", |plan| plan.validation_args.clear()),
        ("NUL in a validation argument", |plan| {
            plan.validation_args.push("a\0b".into())
        }),
    ];
    for (what, edit) in cases {
        let mut plan = good_plan();
        edit(&mut plan);
        assert_install_refused(
            &plan,
            "missing a safe ID, version, or validation command",
            what,
        );
    }
}

// ---- isolated Python environment installs (a bash script stands in for the interpreter) --

#[cfg(unix)]
mod python_environment {
    use super::super::{BUSY_RETRY_DELAYS, retry_while_busy, spawn_checked};
    use super::*;
    use crate::testkit::backend::write_fake_server;
    use crate::testkit::{PATIENCE, wait_for};

    const PIP_OK: &str = "exit 0";
    const CHECK_OK: &str = "exit 0";

    /// A stand-in interpreter. Every call is appended to `calls.log`; `-m venv DIR` makes
    /// `DIR/bin/python` a copy of the script; `pip_body` and `check_body` decide what `-m pip`
    /// and `-c` do.
    fn fake_python(tmp: &TempDir, pip_body: &str, check_body: &str) -> PathBuf {
        let script = format!(
            r#"#!/usr/bin/env bash
echo "$0 $*" >> {log}
[ "$1" = "-I" ] && shift
if [ "$1" = "-m" ] && [ "$2" = "venv" ]; then
  mkdir -p "$3/bin" && cp "$0" "$3/bin/python"
elif [ "$1" = "-m" ] && [ "$2" = "pip" ]; then
  {pip_body}
elif [ "$1" = "-c" ] && [[ "$2" == *version_info* ]]; then
  echo 3.12
elif [ "$1" = "-c" ]; then
  {check_body}
fi
"#,
            log = tmp.join("calls.log").display()
        );
        let python = tmp.join("host-python");
        write_fake_server(&python, &script);
        python
    }

    fn python_plan(python: &Path) -> InstallPlan {
        InstallPlan {
            source: InstallSource::PythonEnvironment {
                python: python.to_owned(),
                packages: vec!["demo==1.0".into()],
                executable: PathBuf::from("bin/python"),
                lock: crate::product::recipes::python_lock::test_reference(),
            },
            validation_args: vec!["-c".into(), "import demo".into()],
            ..good_plan()
        }
    }

    fn calls(tmp: &TempDir) -> Vec<String> {
        std::fs::read_to_string(tmp.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn new_job(tmp: &TempDir) -> (JobStore, JobHandle) {
        let store = JobStore::default();
        let job = store.create("install", tmp.join("job.log"));
        (store, job)
    }

    fn alive(pid: u32) -> bool {
        Path::new(&format!("/proc/{pid}")).exists()
    }

    #[test]
    fn install_creates_the_environment_then_installs_pinned_packages_then_validates() {
        let tmp = TempDir::new("product-python-ok");
        let python = fake_python(&tmp, PIP_OK, CHECK_OK);
        let stage = tmp.join("stage");
        let (_store, job) = new_job(&tmp);

        let payload = install(&python_plan(&python), &stage, &job).unwrap();

        assert_eq!(payload, stage);
        let interpreter = stage.join("bin/python");
        let lock = stage.join("ib-requirements.lock");
        assert_eq!(
            calls(&tmp),
            [
                format!(
                    "{} -I -c import sys; print('%d.%d' % sys.version_info[:2])",
                    python.display()
                ),
                format!("{} -I -m venv {}", python.display(), stage.display()),
                format!(
                    "{} -I -m pip install --disable-pip-version-check --no-input --no-cache-dir --progress-bar off --require-hashes --no-deps --only-binary=:all: -r {}",
                    interpreter.display(),
                    lock.display()
                ),
                format!("{} -I -c import demo", interpreter.display()),
            ]
        );
        assert_eq!(
            std::fs::read_to_string(&lock).unwrap(),
            crate::product::recipes::python_lock::for_engine("vllm")
                .unwrap()
                .text,
            "the environment keeps the lock it was installed from"
        );
    }

    #[test]
    fn a_failing_package_install_fails_the_install_before_validation() {
        let tmp = TempDir::new("product-python-pip");
        let python = fake_python(&tmp, "exit 3", CHECK_OK);
        let (_store, job) = new_job(&tmp);

        let error = install(&python_plan(&python), &tmp.join("stage"), &job)
            .unwrap_err()
            .to_string();

        assert_eq!(
            error,
            "Installing the packages failed: the installer stopped with an error"
        );
        assert!(
            !calls(&tmp)
                .iter()
                .any(|call| call.contains("-c import demo")),
            "{:?}",
            calls(&tmp)
        );
    }

    #[test]
    fn a_failing_validation_command_fails_the_install() {
        let tmp = TempDir::new("product-python-check");
        let python = fake_python(&tmp, PIP_OK, "exit 1");
        let (_store, job) = new_job(&tmp);

        let error = install(&python_plan(&python), &tmp.join("stage"), &job)
            .unwrap_err()
            .to_string();

        assert_eq!(
            error,
            "Checking the installed engine failed: the engine did not pass its start-up check"
        );
    }

    #[test]
    fn an_environment_without_the_expected_interpreter_is_rejected() {
        let tmp = TempDir::new("product-python-empty-venv");
        let python = tmp.join("host-python");
        write_fake_server(
            &python,
            "#!/usr/bin/env bash\n[ \"$1\" = \"-I\" ] && shift\n[ \"$1\" = \"-c\" ] && echo 3.12\nexit 0\n",
        );
        let (_store, job) = new_job(&tmp);

        let error = install(&python_plan(&python), &tmp.join("stage"), &job)
            .unwrap_err()
            .to_string();

        assert!(error.contains("did not create"), "{error}");
    }

    #[test]
    fn job_cancelled_before_start_never_runs_its_action() {
        let tmp = TempDir::new("product-python-precancel");
        let python = fake_python(&tmp, PIP_OK, CHECK_OK);
        let (store, job) = new_job(&tmp);
        store.cancel(job.id()).unwrap();

        let error = install(&python_plan(&python), &tmp.join("stage"), &job)
            .unwrap_err()
            .to_string();

        assert_eq!(error, "operation cancelled");
        assert!(
            calls(&tmp).is_empty(),
            "the interpreter ran: {:?}",
            calls(&tmp)
        );
    }

    #[test]
    fn job_cancelled_while_a_step_runs_kills_that_step() {
        let tmp = TempDir::new("product-python-cancel");
        let pid_file = tmp.join("pip.pid");
        let pip = format!("echo $$ > {}; exec sleep 60", pid_file.display());
        let python = fake_python(&tmp, &pip, CHECK_OK);
        let (store, job) = new_job(&tmp);
        let job_id = job.id().to_owned();
        let plan = python_plan(&python);
        let stage = tmp.join("stage");
        let installing = std::thread::spawn(move || install(&plan, &stage, &job));

        let pid: u32 = wait_for("the package step to start", PATIENCE, || {
            std::fs::read_to_string(&pid_file).ok()?.trim().parse().ok()
        });
        store.cancel(&job_id).unwrap();
        let error = installing.join().unwrap().unwrap_err().to_string();

        assert_eq!(error, "operation cancelled");
        assert!(!alive(pid), "the cancelled step is still running");
    }

    #[test]
    fn a_step_that_never_finishes_is_killed_at_its_timeout() {
        let tmp = TempDir::new("product-python-timeout");
        let pid_file = tmp.join("step.pid");
        let script = tmp.join("step");
        write_fake_server(
            &script,
            &format!(
                "#!/usr/bin/env bash\necho $$ > {}\nexec sleep 60\n",
                pid_file.display()
            ),
        );
        let (_store, job) = new_job(&tmp);

        let error = run_checked(
            &script,
            &[],
            Duration::from_millis(300),
            &job,
            Scratch::default(),
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("did not finish within"), "{error}");
        let pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(!alive(pid), "the timed-out step is still running");
    }

    // ---- a program that is briefly busy ("Text file busy") ------------------------------

    /// A script that exits 0, and an open writer on it: the kernel refuses to run a file that
    /// is open for writing, the way it does for the copy of a descriptor held by a child that
    /// another thread forked and has not exec'd yet.
    fn busy_script(tmp: &TempDir) -> (PathBuf, File) {
        let script = tmp.join("busy");
        write_fake_server(&script, "#!/bin/sh\nexit 0\n");
        let writer = std::fs::OpenOptions::new()
            .write(true)
            .open(&script)
            .unwrap();
        (script, writer)
    }

    /// A command that starts `script` the way `spawn_checked` does.
    fn start(script: &Path) -> std::process::Command {
        let mut command = std::process::Command::new(script);
        command.stdin(std::process::Stdio::null());
        command
    }

    #[test]
    fn the_installer_retries_a_busy_program_after_20_to_320_ms() {
        assert_eq!(
            BUSY_RETRY_DELAYS,
            [20, 40, 80, 160, 320].map(Duration::from_millis)
        );
    }

    #[test]
    fn spawn_checked_retries_a_program_that_is_briefly_busy() {
        let tmp = TempDir::new("product-busy-wiring");
        let (script, writer) = busy_script(&tmp);
        let (_store, job) = new_job(&tmp);
        // The first attempt is refused at once; the writer goes away a moment later, well inside
        // the 620 ms the real delays allow.
        let releasing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            drop(writer);
        });

        let mut child = spawn_checked(&script, &[], &job, Scratch::default()).unwrap();

        releasing.join().unwrap();
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn a_program_that_is_briefly_busy_is_retried_until_it_runs() {
        let tmp = TempDir::new("product-busy-retry");
        let (script, writer) = busy_script(&tmp);
        let (_store, job) = new_job(&tmp);
        let mut writer = Some(writer);
        let mut command = start(&script);
        let mut attempts = 0;

        // The writer goes away at the third attempt. A child forked by another test may hold a
        // copy of it a little longer, so the budget is generous and the count is a minimum.
        let mut child = retry_while_busy(&script, &[Duration::from_millis(10); 100], &job, || {
            attempts += 1;
            if attempts == 3 {
                writer.take();
            }
            command.spawn()
        })
        .unwrap();

        assert!(attempts >= 3, "{attempts} attempts");
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn a_program_that_stays_busy_fails_with_the_original_error_once_the_retries_are_used_up() {
        let tmp = TempDir::new("product-busy-fails");
        let (script, _writer) = busy_script(&tmp);
        let (_store, job) = new_job(&tmp);
        let mut command = start(&script);
        let mut attempts = 0;

        let error = retry_while_busy(&script, &[Duration::from_millis(1); 5], &job, || {
            attempts += 1;
            command.spawn()
        })
        .unwrap_err()
        .to_string();

        assert_eq!(attempts, 6, "the first try and one per delay");
        assert!(error.starts_with("run busy:"), "{error}");
        assert!(error.contains("Text file busy"), "{error}");
    }

    #[test]
    fn cancelling_while_a_program_is_busy_ends_the_wait() {
        let tmp = TempDir::new("product-busy-cancel");
        let (script, _writer) = busy_script(&tmp);
        let (store, job) = new_job(&tmp);
        let job_id = job.id().to_owned();
        let mut command = start(&script);
        let mut attempts = 0;

        let error = retry_while_busy(&script, &[Duration::from_millis(1); 5], &job, || {
            attempts += 1;
            if attempts == 2 {
                store.cancel(&job_id).unwrap();
            }
            command.spawn()
        })
        .unwrap_err()
        .to_string();

        assert_eq!(error, "operation cancelled");
        assert_eq!(attempts, 2, "no attempt after the cancel");
    }

    #[test]
    fn a_program_that_does_not_exist_is_not_retried() {
        let tmp = TempDir::new("product-busy-missing");
        let (_store, job) = new_job(&tmp);
        let missing = tmp.join("no-such-program");
        let mut command = start(&missing);
        let mut attempts = 0;

        let error = retry_while_busy(&missing, &[Duration::from_millis(1); 5], &job, || {
            attempts += 1;
            command.spawn()
        })
        .unwrap_err()
        .to_string();

        assert!(error.contains("No such file"), "{error}");
        assert_eq!(attempts, 1);
    }

    #[test]
    fn install_refuses_an_unusable_interpreter_or_unpinned_packages() {
        let tmp = TempDir::new("product-python-plan");
        let python = fake_python(&tmp, PIP_OK, CHECK_OK);
        let missing = python_plan(&tmp.join("no-such-python"));
        assert_install_refused(&missing, "is unavailable", "missing interpreter");

        for packages in [
            vec![],
            vec!["demo".to_owned()],
            vec!["demo==1\npip".to_owned()],
        ] {
            let mut plan = python_plan(&python);
            if let InstallSource::PythonEnvironment {
                packages: pinned, ..
            } = &mut plan.source
            {
                *pinned = packages.clone();
            }
            assert_install_refused(
                &plan,
                "exact-version, single-line",
                &format!("{packages:?}"),
            );
        }
    }
}

// ---- file modes and links on Unix -------------------------------------------------------

#[cfg(unix)]
mod unix_files {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode_of(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn tar_allows_a_relative_symlink_inside_the_root() {
        let staged = Staged::with_archive(&tar_of(vec![
            file("lib/libx.so.1", 0o644, b"library"),
            symlink("lib/libx.so", "libx.so.1"),
        ]));

        staged.extract(&ArchiveFormat::Tar, 0).unwrap();

        let link = staged.payload().join("lib/libx.so");
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("libx.so.1"));
        assert_eq!(std::fs::read(&link).unwrap(), b"library");
    }

    /// A member keeps the owner's execute bit from the archive and nothing else.
    #[test]
    fn extracted_files_keep_only_the_owner_execute_bit_of_the_archive_mode() {
        let staged = Staged::with_archive(&tar_of(vec![
            file("owner-exec", 0o744, b"x"),
            file("setuid", 0o4755, b"x"),
            file("setgid", 0o2755, b"x"),
            file("sticky-world-writable", 0o1777, b"x"),
            file("plain", 0o644, b"x"),
            file("world-writable", 0o666, b"x"),
            file("group-exec-only", 0o010, b"x"),
            file("other-exec-only", 0o001, b"x"),
        ]));

        staged.extract(&ArchiveFormat::Tar, 0).unwrap();

        let modes: Vec<(String, u32)> = staged
            .extracted()
            .into_iter()
            .map(|name| (name.clone(), mode_of(&staged.payload().join(&name))))
            .collect();
        assert_eq!(
            modes,
            [
                ("group-exec-only".to_owned(), 0o600),
                ("other-exec-only".to_owned(), 0o600),
                ("owner-exec".to_owned(), 0o700),
                ("plain".to_owned(), 0o600),
                ("setgid".to_owned(), 0o700),
                ("setuid".to_owned(), 0o700),
                ("sticky-world-writable".to_owned(), 0o700),
                ("world-writable".to_owned(), 0o600),
            ]
        );
    }

    #[test]
    fn tar_gz_round_trip_preserves_file_modes() {
        let staged = Staged::with_archive(&gzip(&tar_of(vec![
            file("bin/helper", 0o755, b"#!/bin/sh\n"),
            file("share/data", 0o644, b"data"),
        ])));

        staged.extract(&ArchiveFormat::TarGz, 0).unwrap();

        assert_eq!(mode_of(&staged.payload().join("bin/helper")), 0o700);
        assert_eq!(mode_of(&staged.payload().join("share/data")), 0o600);
    }

    #[test]
    fn zip_members_follow_the_same_mode_rule_as_tar_members() {
        let staged = Staged::with_archive(&zip_of(&[
            ZipMember::FileWithMode("bin/helper", b"x", 0o755),
            ZipMember::FileWithMode("setuid", b"x", 0o4755),
            ZipMember::FileWithMode("share/data", b"x", 0o644),
            ZipMember::FileWithMode("world-writable", b"x", 0o666),
            ZipMember::FileWithMode("group-exec-only", b"x", 0o010),
            ZipMember::File("default-mode", b"x"),
        ]));

        staged.extract(&ArchiveFormat::Zip, 0).unwrap();

        let mode = |name: &str| mode_of(&staged.payload().join(name));
        assert_eq!(mode("bin/helper"), 0o700);
        assert_eq!(mode("setuid"), 0o700);
        assert_eq!(mode("share/data"), 0o600);
        assert_eq!(mode("world-writable"), 0o600);
        assert_eq!(mode("group-exec-only"), 0o600);
        assert_eq!(mode("default-mode"), 0o600);
    }

    /// The mode rule reads the bits the archive stores, whatever host system the entry names:
    /// zip 9's own `unix_mode` would read an MS-DOS entry from its DOS attributes alone and
    /// lose the execute bit of a helper that was packed with one.
    #[test]
    fn zip_members_keep_their_stored_execute_bit_whatever_host_system_they_name() {
        for host in [0u8, 3, 10] {
            let staged = Staged::with_archive(&with_host_system(
                zip_of(&[
                    ZipMember::FileWithMode("bin/helper", b"x", 0o755),
                    ZipMember::FileWithMode("share/data", b"x", 0o644),
                ]),
                host,
            ));

            staged.extract(&ArchiveFormat::Zip, 0).unwrap();

            let mode = |name: &str| mode_of(&staged.payload().join(name));
            assert_eq!(mode("bin/helper"), 0o700, "host {host}");
            assert_eq!(mode("share/data"), 0o600, "host {host}");
        }
    }

    #[test]
    fn make_executable_gives_the_owner_alone_read_write_and_execute() {
        let tmp = TempDir::new("product-chmod");
        let path = tmp.write("tool", b"x");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();

        make_executable(&path).unwrap();

        assert_eq!(mode_of(&path), 0o700);
    }
}
