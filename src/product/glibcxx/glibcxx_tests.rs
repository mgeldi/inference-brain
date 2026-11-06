//! The reader of `GLIBCXX_*` versions and the refusal built on it, against libraries this test
//! builds itself: a minimal ELF64 file with a string table and a `.gnu.version_d` section, and
//! broken variants of it. Every folder is passed explicitly; nothing reads the host's libraries.

use super::{ElfProblem, GlibcxxError, Version, defined_versions, library_dirs, require};
use crate::testkit::TempDir;
use std::path::PathBuf;

const SHT_STRTAB: u32 = 3;
const SHT_GNU_VERDEF: u32 = 0x6fff_fffd;

fn push_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_u64(bytes: &mut Vec<u8>, value: u64) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

/// One 64-byte ELF64 section header.
fn section_header(kind: u32, offset: usize, size: usize, link: u32, info: u32) -> Vec<u8> {
    let mut header = Vec::new();
    push_u32(&mut header, 0); // sh_name
    push_u32(&mut header, kind);
    push_u64(&mut header, 0); // sh_flags
    push_u64(&mut header, 0); // sh_addr
    push_u64(&mut header, offset as u64);
    push_u64(&mut header, size as u64);
    push_u32(&mut header, link);
    push_u32(&mut header, info);
    push_u64(&mut header, 1); // sh_addralign
    push_u64(&mut header, 0); // sh_entsize
    header
}

/// A library that defines `versions`: header, string table, version definitions, section headers
/// (null, string table, definitions).
pub(in crate::product) fn library(versions: &[&str]) -> Vec<u8> {
    let mut strings = vec![0u8];
    let mut name_at = Vec::new();
    for version in versions {
        name_at.push(u32::try_from(strings.len()).unwrap());
        strings.extend_from_slice(version.as_bytes());
        strings.push(0);
    }
    let mut definitions = Vec::new();
    for (index, at) in name_at.iter().enumerate() {
        let last = index + 1 == name_at.len();
        push_u16(&mut definitions, 1); // vd_version
        push_u16(&mut definitions, 0); // vd_flags
        push_u16(&mut definitions, u16::try_from(index + 1).unwrap()); // vd_ndx
        push_u16(&mut definitions, 1); // vd_cnt
        push_u32(&mut definitions, 0); // vd_hash
        push_u32(&mut definitions, 20); // vd_aux
        push_u32(&mut definitions, if last { 0 } else { 28 }); // vd_next
        push_u32(&mut definitions, *at); // vda_name
        push_u32(&mut definitions, 0); // vda_next
    }
    let strings_at = 64;
    let definitions_at = strings_at + strings.len();
    let table_at = definitions_at + definitions.len();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"\x7fELF");
    bytes.extend_from_slice(&[2, 1, 1, 0]); // 64-bit, little endian, version, ABI
    bytes.resize(0x28, 0);
    push_u64(&mut bytes, table_at as u64); // e_shoff
    bytes.resize(0x3a, 0);
    push_u16(&mut bytes, 64); // e_shentsize
    push_u16(&mut bytes, 3); // e_shnum
    push_u16(&mut bytes, 0); // e_shstrndx
    bytes.resize(strings_at, 0);
    bytes.extend_from_slice(&strings);
    bytes.extend_from_slice(&definitions);
    bytes.extend_from_slice(&section_header(0, 0, 0, 0, 0));
    bytes.extend_from_slice(&section_header(SHT_STRTAB, strings_at, strings.len(), 0, 0));
    bytes.extend_from_slice(&section_header(
        SHT_GNU_VERDEF,
        definitions_at,
        definitions.len(),
        1,
        u32::try_from(versions.len()).unwrap(),
    ));
    bytes
}

/// A folder holding a `libstdc++.so.6` with `contents`.
pub(in crate::product) fn folder(tmp: &TempDir, name: &str, contents: &[u8]) -> PathBuf {
    tmp.write(format!("{name}/libstdc++.so.6"), contents);
    tmp.join(name)
}

fn minimum(text: &str) -> Version {
    text.parse().unwrap()
}

#[test]
fn the_reader_lists_the_versions_a_library_defines() {
    let bytes = library(&[
        "GLIBCXX_3.4",
        "GLIBCXX_3.4.29",
        "CXXABI_1.3",
        "GLIBCXX_3.4.30",
    ]);

    assert_eq!(
        defined_versions(&bytes).unwrap(),
        [
            "GLIBCXX_3.4",
            "GLIBCXX_3.4.29",
            "CXXABI_1.3",
            "GLIBCXX_3.4.30"
        ]
    );
}

#[test]
fn a_library_new_enough_is_accepted_and_the_highest_version_decides() {
    let tmp = TempDir::new("glibcxx-ok");
    let dirs = [folder(
        &tmp,
        "lib",
        &library(&[
            "GLIBCXX_3.4.9",
            "GLIBCXX_3.4.30",
            "GLIBCXX_3.4.5",
            "GLIBCXX_DEBUG_MESSAGE_LENGTH",
        ]),
    )];

    require(&minimum("3.4.30"), &dirs).unwrap();
    require(&minimum("3.4.9"), &dirs).unwrap();
}

#[test]
fn a_library_too_old_is_refused_in_plain_words() {
    let tmp = TempDir::new("glibcxx-old");
    let dirs = [folder(
        &tmp,
        "lib",
        &library(&["GLIBCXX_3.4", "GLIBCXX_3.4.29"]),
    )];

    let error = require(&minimum("3.4.30"), &dirs).unwrap_err();

    let GlibcxxError::TooOld { found, needed, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!((found.as_str(), needed.as_str()), ("3.4.29", "3.4.30"));
    let text = error.to_string();
    assert!(
        text.contains("libstdc++ is too old for the engine"),
        "{text}"
    );
    assert!(text.contains("GLIBCXX_3.4.29 at most"), "{text}");
    assert!(text.contains("the engine needs GLIBCXX_3.4.30"), "{text}");
    assert!(
        text.contains("Update the system's C++ runtime library"),
        "{text}"
    );
}

#[test]
fn a_system_without_the_library_is_refused_in_plain_words() {
    let tmp = TempDir::new("glibcxx-none");
    tmp.write("empty/other.so", b"");
    let dirs = [tmp.join("empty"), tmp.join("missing")];

    let error = require(&minimum("3.4.30"), &dirs).unwrap_err();

    assert!(matches!(error, GlibcxxError::NotFound { .. }), "{error:?}");
    assert!(
        error
            .to_string()
            .starts_with("This system has no libstdc++ in the usual library folders"),
        "{error}"
    );
}

#[test]
fn any_folder_with_a_new_enough_library_is_enough() {
    let tmp = TempDir::new("glibcxx-any");
    let dirs = [
        folder(&tmp, "old", &library(&["GLIBCXX_3.4.20"])),
        folder(&tmp, "broken", b"not a library"),
        folder(&tmp, "new", &library(&["GLIBCXX_3.4.33"])),
    ];

    require(&minimum("3.4.30"), &dirs).unwrap();
}

#[test]
fn the_message_names_the_newest_library_when_all_are_too_old() {
    let tmp = TempDir::new("glibcxx-all-old");
    let dirs = [
        folder(&tmp, "a", &library(&["GLIBCXX_3.4.20"])),
        folder(&tmp, "b", &library(&["GLIBCXX_3.4.28"])),
    ];

    let error = require(&minimum("3.4.30"), &dirs).unwrap_err();

    let GlibcxxError::TooOld { path, found, .. } = error else {
        panic!("not too old");
    };
    assert_eq!(found, "3.4.28");
    assert!(path.ends_with("b/libstdc++.so.6"), "{}", path.display());
}

#[test]
fn a_file_that_is_not_a_library_is_unreadable_and_never_a_panic() {
    let tmp = TempDir::new("glibcxx-broken");
    let good = library(&["GLIBCXX_3.4.30"]);
    let verdef_header = good.len() - 64;
    let mut wild_offset = good.clone();
    wild_offset[0x28..0x30].copy_from_slice(&u64::MAX.to_le_bytes());
    let mut wild_section = good.clone();
    wild_section[verdef_header + 24..verdef_header + 32].copy_from_slice(&u64::MAX.to_le_bytes());
    let mut wild_link = good.clone();
    wild_link[verdef_header + 40..verdef_header + 44].copy_from_slice(&u32::MAX.to_le_bytes());
    let cases: [(&str, Vec<u8>); 8] = [
        ("empty", Vec::new()),
        ("text", b"GLIBCXX_3.4.30\0".to_vec()),
        ("magic only", b"\x7fELF".to_vec()),
        ("cut in the header", good[..0x30].to_vec()),
        ("cut in the section table", good[..good.len() - 40].to_vec()),
        ("section table far away", wild_offset),
        ("definitions far away", wild_section),
        ("string table far away", wild_link),
    ];
    for (what, bytes) in cases {
        let dirs = [folder(&tmp, what, &bytes)];

        let error = require(&minimum("3.4.30"), &dirs).expect_err(what);

        assert!(
            matches!(error, GlibcxxError::Unreadable { .. }),
            "{what}: {error:?}"
        );
        assert!(
            error.to_string().starts_with("cannot read "),
            "{what}: {error}"
        );
    }
}

#[test]
fn a_big_endian_or_32_bit_file_is_not_read() {
    let mut big_endian = library(&["GLIBCXX_3.4.30"]);
    big_endian[5] = 2;
    let mut thirty_two = library(&["GLIBCXX_3.4.30"]);
    thirty_two[4] = 1;

    assert_eq!(defined_versions(&big_endian), Err(ElfProblem::Unsupported));
    assert_eq!(defined_versions(&thirty_two), Err(ElfProblem::Unsupported));
    assert_eq!(defined_versions(b"MZ"), Err(ElfProblem::NotElf));
}

#[test]
fn a_library_that_defines_no_glibcxx_version_is_unreadable_for_this_purpose() {
    let tmp = TempDir::new("glibcxx-none-defined");
    let dirs = [folder(&tmp, "lib", &library(&["CXXABI_1.3", "GLIBC_2.34"]))];

    let error = require(&minimum("3.4.30"), &dirs).unwrap_err();

    assert!(
        error.to_string().contains("defines no GLIBCXX version"),
        "{error}"
    );
}

#[test]
fn versions_compare_by_number_and_missing_parts_are_zero() {
    assert!(minimum("3.4.9") < minimum("3.4.30"));
    assert!(minimum("3.5") > minimum("3.4.30"));
    assert_eq!(minimum("3.4"), minimum("3.4"));
    assert_eq!(
        minimum("3.4").cmp(&minimum("3.4.0")),
        std::cmp::Ordering::Equal
    );
    assert_eq!(minimum("3.4.30").to_string(), "3.4.30");
    for bad in [
        "",
        "3.",
        ".4",
        "3.x",
        "3.4.30.1.2",
        "-3",
        "3..4",
        "GLIBCXX_3.4",
    ] {
        assert!(bad.parse::<Version>().is_err(), "{bad}");
    }
}

#[test]
fn the_search_path_comes_first_then_the_distributions_folders() {
    let dirs = library_dirs(Some(std::ffi::OsStr::new("/opt/a::/opt/b")));

    assert_eq!(
        dirs[..2],
        [PathBuf::from("/opt/a"), PathBuf::from("/opt/b")]
    );
    assert!(dirs.contains(&PathBuf::from("/usr/lib64")));
    assert!(dirs.contains(&PathBuf::from("/usr/lib")));
    assert_eq!(library_dirs(None)[0], PathBuf::from("/usr/lib64"));
}

#[test]
fn the_search_path_is_split_on_colons_whatever_the_host_and_keeps_semicolons() {
    let dirs = library_dirs(Some(std::ffi::OsStr::new(":/opt/a;b:/opt/c:")));

    assert_eq!(
        dirs[..2],
        [PathBuf::from("/opt/a;b"), PathBuf::from("/opt/c")]
    );
    assert_eq!(
        dirs[2],
        PathBuf::from("/usr/lib64"),
        "empty entries are dropped"
    );
}
