//! The binary cache of library names the dynamic linker keeps (`/etc/ld.so.cache`), and the
//! lookup of a name in it.
//!
//! When the linker is asked for a library, it looks the name up in the cache (a soname,
//! `libcudart.so.12`): each entry of the cache pairs such a name with the file the linker loads
//! for it. `/etc/ld.so.conf` is read only by `ldconfig`, which builds the cache from it; a
//! directory that sits on the conf but not yet in the cache is no place the linker searches, and
//! counting the libraries in it would promise a load that fails.
//!
//! The format (`CACHEMAGIC_VERSION_NEW`, glibc's `dl-cache.h`): the header — the magic
//! `glibc-ld.so.cache1.1`, the count of the entries and of the string table, the endianness in the
//! flags — then 24-byte entries (a flags word, the offsets of the key and the value, an unused
//! word, a hardware capability), then the string table of `len_strings` bytes. In this format the
//! string table starts at the beginning of the file, so the offsets are absolute into the file:
//! the value is the full path of the file, and the key is the soname, which points into the last
//! part of that path. Only a cache of this magic, of this endianness, whose entries and strings sit
//! inside the file, is read; for anything else the reader returns `None` and the scan falls back
//! to the directories the conf lists. That includes the "compat" file `ldconfig` wrote before
//! glibc 2.32 (the old `ld.so-1.7.0` header with this cache behind it): the linker still reads it,
//! this reader does not, and a PC that has one is judged by the conf's directories.
//!
//! The file is kept as it was read (at most 16 MiB) and a name is looked up in place: the keys are
//! compared with the bytes of the file, at most the name's length and one byte per entry, and the
//! one string that is found is returned as a borrow of the file. A cache written by hand that points
//! all its entries at one long string therefore costs what the file costs, and its lookup a few
//! bytes per entry. The entries the linker would not take (a `libx32` or a 32-bit one, by their
//! flags) are not matched.

use std::io::Read;
use std::path::Path;

/// The magic of the header: `CACHEMAGIC_NEW` ("glibc-ld.so.cache") and the version ("1.1"), the
/// twenty bytes glibc compares.
const MAGIC: &[u8; 20] = b"glibc-ld.so.cache1.1";

/// The length of the header: the magic and the version, the counts, the flags, the extension
/// offset and the unused words.
const HEADER: usize = 48;

/// One entry: a flags word, the offsets of the key and the value, an unused word, a hardware
/// capability.
const ENTRY: usize = 24;

/// The endianness the entries of this target are of; the flag without endianness information is
/// read as well, as the linker reads it.
const LITTLE: u8 = 2;

/// The most bytes read of the one cache file: the caches of a working system are small, and a
/// file past that is not one the linker would read either.
const CACHE_LIMIT: u64 = 16 * 1024 * 1024;

/// The longest string the lookup follows. A path of this system is no longer (`PATH_MAX`), so a
/// longer value is none the linker could load, and the work of one lookup stays a few kilobytes
/// however the file is laid out.
const STRING_LIMIT: usize = 4096;

/// The flags of an entry for a library of this target's own ABI (`_DL_CACHE_DEFAULT_ID` of glibc's
/// `dl-cache.h`: the ELF type 3 with the architecture's byte). The linker takes an entry of these
/// flags, or of the plain ELF type (1), and no other: a 32-bit library of a multilib system, or a
/// `libx32` one, sits in the same cache under the same name and is none the linker loads here.
const NATIVE: u32 = if cfg!(target_arch = "x86_64") {
    0x0303
} else if cfg!(target_arch = "aarch64") {
    0x0a03
} else if cfg!(target_arch = "riscv64") {
    0x1003
} else {
    0x0003
};

/// The plain ELF type the linker accepts for any architecture.
const PLAIN_ELF: u32 = 1;

/// A cache file, read in place: the lookup compares the bytes of the file and allocates nothing,
/// so what it holds is the file (at most [`CACHE_LIMIT`]) and a count, however the entries point.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Cache {
    /// The file. Its header, its entry table and the offsets in every entry were checked to lie
    /// inside it; the strings are read from it when a name is looked up.
    data: Vec<u8>,
    /// The entries the header counts.
    entries: usize,
}

/// One entry of the table: its flags and the file offsets of its key and value strings.
#[derive(Clone, Copy)]
struct Entry {
    flags: u32,
    key: usize,
    value: usize,
}

impl Cache {
    /// The cache at `path`; `None` for a file that is not one (or not of the format this reader
    /// reads). At most [`CACHE_LIMIT`] bytes are read: a file that grew past it after the open is
    /// none either.
    pub(crate) fn read(path: &Path) -> Option<Self> {
        let file = crate::platform::fs::open_regular_within(path, CACHE_LIMIT).ok()?;
        let mut data = Vec::new();
        file.take(CACHE_LIMIT + 1).read_to_end(&mut data).ok()?;
        if u64::try_from(data.len()).ok()? > CACHE_LIMIT {
            return None;
        }
        parse(data)
    }

    /// The file the linker loads for `name` (a soname), when the cache resolves it: the first entry
    /// of the name whose flags the linker accepts, as the linker takes it.
    pub(crate) fn resolve(&self, name: &str) -> Option<&Path> {
        let hit = (0..self.entries)
            .filter_map(|index| self.entry(index))
            .find(|entry| is_native(entry.flags) && self.key_is(entry.key, name))?;
        string_at(&self.data, hit.value).map(Path::new)
    }

    /// The names the cache holds, in the order of the file.
    #[cfg(test)]
    pub(crate) fn names(&self) -> Vec<&str> {
        (0..self.entries)
            .filter_map(|index| self.entry(index))
            .filter_map(|entry| string_at(&self.data, entry.key))
            .collect()
    }

    /// The entry `index` of the table.
    fn entry(&self, index: usize) -> Option<Entry> {
        let at = index.checked_mul(ENTRY)?.checked_add(HEADER)?;
        Some(Entry {
            flags: u32_at(&self.data, at)?,
            key: usize::try_from(u32_at(&self.data, at.checked_add(4)?)?).ok()?,
            value: usize::try_from(u32_at(&self.data, at.checked_add(8)?)?).ok()?,
        })
    }

    /// Whether the string at `offset` is `name`: at most `name.len() + 1` bytes of the file are
    /// compared, however long the string is.
    fn key_is(&self, offset: usize, name: &str) -> bool {
        let wanted = name.as_bytes();
        let Some(end) = offset.checked_add(wanted.len()) else {
            return false;
        };
        self.data.get(offset..end) == Some(wanted) && self.data.get(end) == Some(&0)
    }
}

/// Whether the linker takes an entry of these flags for a library of this target.
fn is_native(flags: u32) -> bool {
    flags == PLAIN_ELF || flags == NATIVE
}

/// The cache in `data`; `None` when the file is not one this reader reads. The header and the
/// table are checked here, and each offset in the table must lie inside the file; the strings are
/// read when a name is looked up, so that nothing is copied out of the file.
fn parse(data: Vec<u8>) -> Option<Cache> {
    if data.len() < HEADER || data[..MAGIC.len()] != *MAGIC {
        return None;
    }
    // The endianness the entries are of, the lowest two bits of the flags; a flag without the
    // information is read as the linker reads it, any other endianness is none.
    if data[28] & 3 != 0 && data[28] & 3 != LITTLE {
        return None;
    }
    let nlibs = usize::try_from(u32_at(&data, 20)?).ok()?;
    let len_strings = usize::try_from(u32_at(&data, 24)?).ok()?;
    let extension = usize::try_from(u32_at(&data, 32)?).ok()?;
    let entries_end = nlibs.checked_mul(ENTRY)?.checked_add(HEADER)?;
    let strings_end = entries_end.checked_add(len_strings)?;
    if strings_end > data.len() || (extension != 0 && extension < strings_end) {
        return None;
    }
    let cache = Cache {
        data,
        entries: nlibs,
    };
    let inside = |offset: usize| offset < cache.data.len();
    (0..nlibs)
        .all(|index| {
            cache
                .entry(index)
                .is_some_and(|entry| inside(entry.key) && inside(entry.value))
        })
        .then_some(cache)
}

/// The 32-bit little-endian value at `at`.
fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// The NUL-terminated string that starts at the file-absolute offset `at`, when one of at most
/// [`STRING_LIMIT`] bytes, valid UTF-8, sits in the file there.
fn string_at(data: &[u8], at: usize) -> Option<&str> {
    let rest = data.get(at..)?;
    let window = &rest[..rest.len().min(STRING_LIMIT + 1)];
    let end = window.iter().position(|byte| *byte == 0)?;
    std::str::from_utf8(&window[..end]).ok()
}

/// A cache file laid out as glibc writes one: the header, the table of `(flags, key, value)` entries
/// (the offsets absolute into the file, as the format has them) and the `strings`. The offsets of
/// [`synthetic`] are computed from the string table's start, [`table_end`].
#[cfg(test)]
fn assemble(table: &[(u32, u32, u32)], strings: &[u8]) -> Vec<u8> {
    let nlibs = u32::try_from(table.len()).expect("a test table");
    let mut file = Vec::with_capacity(HEADER + ENTRY * table.len() + strings.len());
    file.extend_from_slice(MAGIC);
    file.extend_from_slice(&nlibs.to_le_bytes());
    file.extend_from_slice(
        &u32::try_from(strings.len())
            .expect("a test table")
            .to_le_bytes(),
    );
    file.push(LITTLE);
    file.extend_from_slice(&[0, 0, 0]);
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&[0; 12]);
    for &(flags, key, value) in table {
        file.extend_from_slice(&flags.to_le_bytes());
        file.extend_from_slice(&key.to_le_bytes());
        file.extend_from_slice(&value.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&0u64.to_le_bytes());
    }
    file.extend_from_slice(strings);
    file
}

/// Where the string table of a file with `entries` entries starts.
#[cfg(test)]
fn table_end(entries: usize) -> u32 {
    u32::try_from(HEADER + ENTRY * entries).expect("a test table")
}

/// A cache file of `entries` (a name and the file it resolves to), as the tests write one below a
/// directory of their own. Every entry has the flags of a library of this target.
#[cfg(test)]
pub(crate) fn synthetic(entries: &[(&str, &str)]) -> Vec<u8> {
    flagged(
        &entries
            .iter()
            .map(|&(name, path)| (NATIVE, name, path))
            .collect::<Vec<_>>(),
    )
}

/// [`synthetic`] with the flags of each entry named.
#[cfg(test)]
pub(crate) fn flagged(entries: &[(u32, &str, &str)]) -> Vec<u8> {
    let base = table_end(entries.len());
    let mut strings: Vec<u8> = Vec::new();
    let mut table: Vec<(u32, u32, u32)> = Vec::with_capacity(entries.len());
    for &(flags, name, path) in entries {
        assert!(
            path.ends_with(name),
            "the key is the last part of the value"
        );
        let at = u32::try_from(strings.len()).expect("a test table");
        strings.extend_from_slice(path.as_bytes());
        strings.push(0);
        // The offsets of the format are absolute into the file, and the strings sit after the
        // entries; the key points into the last part of the value.
        let key = base + at + u32::try_from(path.len() - name.len()).expect("a test table");
        table.push((flags, key, base + at));
    }
    assemble(&table, &strings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::measured;

    fn parsed(file: Vec<u8>) -> Cache {
        parse(file).expect("a cache of this format is read")
    }

    #[test]
    fn a_cache_is_read_with_its_names_and_the_files_they_point_to() {
        let cache = parsed(synthetic(&[
            ("libcudart.so.13", "/usr/local/cuda/lib64/libcudart.so.13"),
            ("libvulkan.so.1", "/usr/lib/x86_64-linux-gnu/libvulkan.so.1"),
        ]));
        assert_eq!(cache.names(), ["libcudart.so.13", "libvulkan.so.1"]);
        assert_eq!(
            cache.resolve("libcudart.so.13"),
            Some(Path::new("/usr/local/cuda/lib64/libcudart.so.13"))
        );
        assert_eq!(
            cache.resolve("libvulkan.so.1"),
            Some(Path::new("/usr/lib/x86_64-linux-gnu/libvulkan.so.1"))
        );
        assert_eq!(cache.resolve("libcudart.so.12"), None);
    }

    #[test]
    fn a_name_is_the_whole_key_not_the_end_of_a_longer_one() {
        let cache = parsed(synthetic(&[(
            "libcudart.so.12.0",
            "/usr/lib/libcudart.so.12.0",
        )]));
        assert_eq!(
            cache.resolve("libcudart.so.12"),
            None,
            "a prefix is no match"
        );
        assert_eq!(cache.resolve("cudart.so.12.0"), None, "nor is a suffix");
        assert!(cache.resolve("libcudart.so.12.0").is_some());
    }

    #[test]
    fn a_file_that_is_not_a_cache_is_none() {
        assert_eq!(parse(b"not a cache".to_vec()), None, "a short file is none");
        let mut old = [0_u8; HEADER];
        old[..11].copy_from_slice(b"ld.so-1.7.0");
        assert_eq!(parse(old.to_vec()), None, "the old format is none");
        let mut wrong = synthetic(&[("libc.so.6", "/usr/lib/libc.so.6")]);
        wrong[28] = 3;
        assert_eq!(parse(wrong), None, "the endianness does not match");
        let mut flags = synthetic(&[("libc.so.6", "/usr/lib/libc.so.6")]);
        flags[28] = 1;
        assert_eq!(
            parse(flags),
            None,
            "a flag that marks the file invalid is none"
        );
    }

    #[test]
    fn the_compat_cache_that_ldconfig_wrote_before_glibc_2_32_is_refused() {
        // The old header (`ld.so-1.7.0`) with the new cache after it: the linker still reads it, this
        // reader does not, and the scan then falls back to the directories of the conf.
        let mut compat = b"ld.so-1.7.0".to_vec();
        compat.resize(16, 0);
        compat.extend_from_slice(&synthetic(&[("libc.so.6", "/usr/lib/libc.so.6")]));
        assert_eq!(parse(compat), None);
    }

    #[test]
    fn an_entry_that_points_past_the_file_is_none() {
        let mut file = synthetic(&[("libcudart.so.13", "/usr/local/cuda/lib64/libcudart.so.13")]);
        file[HEADER + 4..HEADER + 8].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        assert_eq!(parse(file), None, "the key sits past the end of the file");
    }

    #[test]
    fn a_header_that_counts_more_entries_than_the_file_holds_is_none() {
        let mut file = synthetic(&[("libc.so.6", "/usr/lib/libc.so.6")]);
        file[20..24].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(parse(file), None);
    }

    #[test]
    fn a_string_that_is_no_utf8_resolves_to_nothing() {
        let mut file = synthetic(&[("libcudart.so.13", "/usr/local/cuda/lib64/libcudart.so.13")]);
        let at = file
            .windows(5)
            .position(|window| window == b"/usr/")
            .expect("the value string is there");
        file[at] = 0xff;
        assert_eq!(parsed(file).resolve("libcudart.so.13"), None);
    }

    #[test]
    fn a_string_without_its_end_resolves_to_nothing() {
        let mut file = synthetic(&[("libc.so.6", "/usr/lib/libc.so.6")]);
        file.pop();
        let cache = parse(file);
        assert_eq!(
            cache.and_then(|cache| cache.resolve("libc.so.6").map(Path::to_path_buf)),
            None
        );
    }

    #[test]
    fn a_flag_without_endianness_information_is_read_as_the_linker_reads_it() {
        let mut file = synthetic(&[("libc.so.6", "/usr/lib/libc.so.6")]);
        file[28] = 0;
        assert_eq!(
            parsed(file).resolve("libc.so.6"),
            Some(Path::new("/usr/lib/libc.so.6"))
        );
    }

    #[test]
    fn only_an_entry_of_this_targets_own_abi_resolves() {
        // `ldconfig` sorts the entries of a name by flags, higher first, so a `libx32` entry (0x0803)
        // stands ahead of the 64-bit one (0x0303) in a real cache; the 32-bit one (0x0003) and an
        // entry of a foreign type follow. The linker takes the first entry it accepts.
        let cache = parsed(flagged(&[
            (0x0803, "libcudart.so.12", "/usr/libx32/libcudart.so.12"),
            (NATIVE, "libcudart.so.12", "/usr/lib64/libcudart.so.12"),
            (0x0003, "libcudart.so.12", "/usr/lib32/libcudart.so.12"),
        ]));
        let found = cache.resolve("libcudart.so.12");
        if NATIVE == 0x0303 {
            assert_eq!(found, Some(Path::new("/usr/lib64/libcudart.so.12")));
        }
        assert_ne!(found, Some(Path::new("/usr/libx32/libcudart.so.12")));
        assert_ne!(found, Some(Path::new("/usr/lib32/libcudart.so.12")));
        let only_foreign = parsed(flagged(&[(0x0803, "libc.so.6", "/usr/libx32/libc.so.6")]));
        assert_eq!(only_foreign.resolve("libc.so.6"), None);
        let plain = parsed(flagged(&[(1, "libc.so.6", "/usr/lib/libc.so.6")]));
        assert_eq!(
            plain.resolve("libc.so.6"),
            Some(Path::new("/usr/lib/libc.so.6"))
        );
    }

    /// A cache of `entries` entries that all point their key and value at one string of
    /// `string_len` bytes, and one genuine entry of `name` after them.
    fn crafted(entries: usize, string_len: usize, name: &str) -> Vec<u8> {
        let base = table_end(entries + 1);
        let mut strings = vec![b'x'; string_len];
        strings.push(0);
        let genuine = u32::try_from(strings.len()).expect("a test table");
        strings.extend_from_slice(format!("/usr/lib/{name}\0").as_bytes());
        let mut table = vec![(NATIVE, base, base); entries];
        table.push((NATIVE, base + genuine + 9, base + genuine));
        assemble(&table, &strings)
    }

    #[test]
    fn a_crafted_cache_is_read_in_place_and_holds_no_more_than_its_file() {
        // 2 000 entries share one 100 000-byte string. A reader that copies the strings of every
        // entry holds 2 000 * 2 * 100 000 bytes = 400 MB for this 148 KB file; the lookup here
        // allocates nothing for the entries, the keys it compares or the hit it returns.
        let file = crafted(2_000, 100_000, "libcudart.so.12");
        assert!(file.len() < 160_000, "{}", file.len());
        let ((hit, miss), peak) = measured(move || {
            let cache = parse(file).expect("the table is inside the file");
            let hit = cache.resolve("libcudart.so.12").map(Path::to_path_buf);
            let miss = cache.resolve("libvulkan.so.1").map(Path::to_path_buf);
            (hit, miss)
        });
        assert_eq!(hit.as_deref(), Some(Path::new("/usr/lib/libcudart.so.12")));
        assert_eq!(miss, None);
        assert!(peak <= 1024, "a lookup allocated {peak} bytes");
    }

    #[test]
    fn a_value_longer_than_a_path_is_no_file() {
        let base = table_end(1);
        let mut strings = b"libcudart.so.12\0".to_vec();
        let value = base + u32::try_from(strings.len()).expect("a test table");
        strings.extend(std::iter::repeat_n(b'x', STRING_LIMIT + 1));
        strings.push(0);
        let cache = parsed(assemble(&[(NATIVE, base, value)], &strings));
        assert_eq!(cache.resolve("libcudart.so.12"), None);
    }

    #[test]
    fn a_cache_file_is_read_through_the_regular_file_open() {
        let tmp = crate::testkit::TempDir::new("ld-cache-read");
        tmp.write(
            "ld.so.cache",
            synthetic(&[("libc.so.6", "/usr/lib/libc.so.6")]),
        );
        let cache = Cache::read(&tmp.join("ld.so.cache")).expect("a cache of this format");
        assert_eq!(
            cache.resolve("libc.so.6"),
            Some(Path::new("/usr/lib/libc.so.6"))
        );
        assert_eq!(Cache::read(&tmp.join("absent")), None);
    }
}
