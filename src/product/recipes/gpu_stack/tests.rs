//! The scan of a PC's libraries, on a file system the test builds below a directory of its own, so
//! that no test depends on what the machine it runs on has installed.
use super::*;
use crate::product::recipes::ld_cache::synthetic;
use crate::testkit::TempDir;

const MANIFEST: &str = r#"{"file_format_version": "1.0.0", "ICD": {"library_path": "libdriver.so.0", "api_version": "1.3.0"}}"#;

fn scan(tmp: &TempDir) -> GpuStack {
    GpuStack::scan(&Places::below(tmp.path()))
}

/// A 64-bit ELF file, as far as the scan reads one: the magic number and the class byte.
const ELF_64_FILE: &[u8] = &[0x7f, b'E', b'L', b'F', 2, 1, 1, 0];
/// The same header of a 32-bit file, what a `lib32` directory holds.
const ELF_32_FILE: &[u8] = &[0x7f, b'E', b'L', b'F', 1, 1, 1, 0];

fn touch(tmp: &TempDir, relative: &str) {
    tmp.write(relative, ELF_64_FILE);
}

#[test]
fn a_pc_with_no_such_files_offers_nothing() {
    let tmp = TempDir::new("gpu-stack-empty");
    assert_eq!(scan(&tmp), GpuStack::default());
}

#[test]
fn the_loader_and_a_driver_are_found_where_a_debian_style_system_keeps_them() {
    let tmp = TempDir::new("gpu-stack-debian");
    touch(&tmp, "usr/lib/x86_64-linux-gnu/libvulkan.so.1");
    tmp.write(
        "usr/share/vulkan/icd.d/nvidia_icd.json",
        MANIFEST.as_bytes(),
    );
    let stack = scan(&tmp);
    assert!(stack.vulkan_loader);
    assert_eq!(stack.vulkan_drivers, [GpuVendor::Nvidia]);
    assert!(stack.drives(GpuVendor::Nvidia));
    assert!(!stack.drives(GpuVendor::Amd));
    assert!(stack.cuda_runtimes.is_empty());
}

#[test]
fn a_driver_manifest_belongs_to_the_maker_its_file_name_says() {
    let tmp = TempDir::new("gpu-stack-makers");
    for name in [
        "radeon_icd.x86_64.json",
        "intel_icd.x86_64.json",
        "amd_pro_icd64.json",
    ] {
        tmp.write(format!("etc/vulkan/icd.d/{name}"), MANIFEST.as_bytes());
    }
    // A software renderer is no driver for a card.
    tmp.write("etc/vulkan/icd.d/lvp_icd.x86_64.json", MANIFEST.as_bytes());
    let stack = scan(&tmp);
    assert_eq!(stack.vulkan_drivers.len(), 2, "{:?}", stack.vulkan_drivers);
    assert!(stack.drives(GpuVendor::Amd) && stack.drives(GpuVendor::Intel));
    assert!(!stack.drives(GpuVendor::Nvidia));
}

#[test]
fn a_manifest_that_does_not_parse_or_names_no_library_is_no_driver() {
    let tmp = TempDir::new("gpu-stack-bad-manifest");
    tmp.write("usr/share/vulkan/icd.d/nvidia_icd.json", b"{ not json");
    tmp.write(
        "usr/share/vulkan/icd.d/radeon_icd.json",
        br#"{"ICD": {"library_path": "  "}}"#,
    );
    tmp.write("usr/share/vulkan/icd.d/intel_icd.json", b"{\"ICD\": {}}");
    assert!(scan(&tmp).vulkan_drivers.is_empty());
}

#[test]
fn the_environment_of_the_vulkan_loader_replaces_the_standard_places() {
    let tmp = TempDir::new("gpu-stack-vk-files");
    tmp.write(
        "usr/share/vulkan/icd.d/nvidia_icd.json",
        MANIFEST.as_bytes(),
    );
    tmp.write("custom/radeon_icd.json", MANIFEST.as_bytes());
    let places = Places::below(tmp.path()).with_vulkan_files("/custom/radeon_icd.json");
    let stack = GpuStack::scan(&places);
    assert_eq!(
        stack.vulkan_drivers,
        [GpuVendor::Amd],
        "the standard directory is not read"
    );
}

#[test]
fn a_directory_in_the_variable_is_read_for_its_manifests() {
    let tmp = TempDir::new("gpu-stack-vk-dir");
    tmp.write("custom/icd/intel_icd.json", MANIFEST.as_bytes());
    let places = Places::below(tmp.path()).with_vulkan_files("/custom/icd");
    assert_eq!(GpuStack::scan(&places).vulkan_drivers, [GpuVendor::Intel]);
}

#[test]
fn the_files_the_additive_variable_names_are_read_together_with_the_standard_places() {
    let tmp = TempDir::new("gpu-stack-vk-add");
    tmp.write(
        "usr/share/vulkan/icd.d/nvidia_icd.json",
        MANIFEST.as_bytes(),
    );
    tmp.write("custom/radeon_icd.json", MANIFEST.as_bytes());
    let places = Places::below(tmp.path()).with_vulkan_add_files("/custom/radeon_icd.json");
    assert_eq!(
        GpuStack::scan(&places).vulkan_drivers,
        [GpuVendor::Amd, GpuVendor::Nvidia],
        "the added file comes first, and the standard directory is read as well"
    );
}

#[test]
fn the_manifests_of_the_persons_config_directory_are_read() {
    let tmp = TempDir::new("gpu-stack-xdg-config-home");
    tmp.write(
        "home/.config/vulkan/icd.d/intel_icd.json",
        MANIFEST.as_bytes(),
    );
    assert_eq!(scan(&tmp).vulkan_drivers, [GpuVendor::Intel]);
}

#[test]
fn the_manifests_below_the_directories_the_config_list_names_are_read() {
    let tmp = TempDir::new("gpu-stack-xdg-config-dirs");
    tmp.write(
        "opt/xdg/vulkan/icd.d/amd_pro_icd64.json",
        MANIFEST.as_bytes(),
    );
    let places = Places::below(tmp.path()).with_config_dirs("/opt/xdg");
    assert_eq!(GpuStack::scan(&places).vulkan_drivers, [GpuVendor::Amd]);
}

/// The cache file of a test: the entries resolve to the files the test puts below its root.
fn cache_into(tmp: &TempDir, entries: &[(&str, &str)]) -> Vec<u8> {
    let owned: Vec<(String, String)> = entries
        .iter()
        .map(|&(name, relative)| {
            let path = tmp.join(relative);
            (
                name.to_owned(),
                path.to_str()
                    .expect("the test's paths are names")
                    .to_owned(),
            )
        })
        .collect();
    let refs: Vec<(&str, &str)> = owned
        .iter()
        .map(|(name, path)| (name.as_str(), path.as_str()))
        .collect();
    synthetic(&refs)
}

#[test]
fn the_file_the_cache_resolves_a_name_to_is_a_library_wherever_it_sits() {
    let tmp = TempDir::new("gpu-stack-cache-hit");
    touch(&tmp, "opt/nvidia/libvulkan.so.1");
    tmp.write(
        "etc/ld.so.cache",
        cache_into(&tmp, &[("libvulkan.so.1", "opt/nvidia/libvulkan.so.1")]),
    );
    assert!(
        scan(&tmp).vulkan_loader,
        "the cache resolves the name to the file, and the file is a 64-bit ELF"
    );
}

#[test]
fn a_directory_in_the_conf_is_no_place_the_linker_searches() {
    let tmp = TempDir::new("gpu-stack-cache-conf");
    // A directory on the conf with a loader in it, not yet in the cache: `ldconfig` would read the
    // conf, but the linker does not.
    tmp.write("etc/ld.so.conf", b"/srv/extra\n");
    touch(&tmp, "srv/extra/libvulkan.so.1");
    tmp.write("etc/ld.so.cache", cache_into(&tmp, &[]));
    assert!(
        !scan(&tmp).vulkan_loader,
        "the conf is read by ldconfig, not by the linker"
    );
}

#[test]
fn a_cache_entry_that_points_to_a_gone_file_is_no_library() {
    let tmp = TempDir::new("gpu-stack-cache-gone");
    tmp.write(
        "etc/ld.so.cache",
        cache_into(&tmp, &[("libvulkan.so.1", "opt/gone/libvulkan.so.1")]),
    );
    assert!(
        !scan(&tmp).vulkan_loader,
        "the file the cache names is not there"
    );
}

#[test]
fn a_cache_that_cannot_be_read_leaves_the_conf_directories_in_its_place() {
    let tmp = TempDir::new("gpu-stack-cache-bad");
    tmp.write("etc/ld.so.conf", b"/srv/lib\n");
    tmp.write("etc/ld.so.cache", b"not a cache");
    touch(&tmp, "srv/lib/libvulkan.so.1");
    assert!(
        scan(&tmp).vulkan_loader,
        "the conf's directories stand in for the cache"
    );
}

#[test]
fn with_a_cache_the_system_directories_the_linker_searches_are_still_searched() {
    let tmp = TempDir::new("gpu-stack-cache-system-dirs");
    tmp.write("etc/ld.so.conf", b"/srv/extra\n");
    tmp.write("etc/ld.so.cache", cache_into(&tmp, &[]));
    touch(&tmp, "srv/extra/libvulkan.so.1");
    touch(&tmp, "usr/lib/libvulkan.so.1");
    assert!(
        scan(&tmp).vulkan_loader,
        "the system directories the linker searches after the cache are searched"
    );
}

/// The library `soname` below `dir`, with the link ending at the versioned file `target`, as the
/// toolkit lays it out.
#[cfg(unix)]
fn versioned_library(tmp: &TempDir, dir: &str, soname: &str, target: &str) {
    tmp.write(format!("{dir}/{target}"), ELF_64_FILE);
    std::fs::create_dir_all(tmp.join(dir)).unwrap();
    std::os::unix::fs::symlink(target, tmp.join(dir).join(soname)).unwrap();
}

#[cfg(unix)]
#[test]
fn the_cuda_runtime_counts_with_a_version_the_build_would_load() {
    let tmp = TempDir::new("gpu-stack-cuda-fits");
    versioned_library(&tmp, "usr/lib", "libcudart.so.13", "libcudart.so.13.4.92");
    versioned_library(&tmp, "usr/lib", "libcublas.so.13", "libcublas.so.13.8.0.4");
    assert_eq!(scan(&tmp).cuda_runtimes, [(13, CudaRuntime::Fits)]);
}

#[cfg(unix)]
#[test]
fn a_cuda_runtime_older_than_the_build_reads_as_old_not_absent() {
    let tmp = TempDir::new("gpu-stack-cuda-old");
    versioned_library(&tmp, "usr/lib", "libcudart.so.12", "libcudart.so.12.0.55");
    versioned_library(&tmp, "usr/lib", "libcublas.so.12", "libcublas.so.12.0.3");
    assert_eq!(scan(&tmp).cuda_runtimes, [(12, CudaRuntime::Old)]);
}

#[cfg(unix)]
#[test]
fn a_cuda_runtime_of_the_apt_layout_is_reached_through_the_cache_the_link_and_the_version() {
    let tmp = TempDir::new("gpu-stack-cuda-apt");
    // Ubuntu's CUDA 12.0 (`nvidia-cuda-toolkit`): the soname is a link in the multiarch directory to
    // the file that states the version. The arm64 directory is none the linker searches by default,
    // so only the cache (what `ldconfig` wrote for the package) leads to it.
    let dir = "usr/lib/aarch64-linux-gnu";
    versioned_library(&tmp, dir, "libcudart.so.12", "libcudart.so.12.0.146");
    versioned_library(&tmp, dir, "libcublas.so.12", "libcublas.so.12.0.2.224");
    assert!(
        scan(&tmp).cuda_runtimes.is_empty(),
        "no cache, no way there"
    );
    tmp.write(
        "etc/ld.so.cache",
        cache_into(
            &tmp,
            &[
                (
                    "libcublas.so.12",
                    "usr/lib/aarch64-linux-gnu/libcublas.so.12",
                ),
                (
                    "libcudart.so.12",
                    "usr/lib/aarch64-linux-gnu/libcudart.so.12",
                ),
            ],
        ),
    );
    assert_eq!(scan(&tmp).cuda_runtimes, [(12, CudaRuntime::Old)]);

    // The same layout with the files of the CUDA 12.8 the build links against fits.
    let tmp = TempDir::new("gpu-stack-cuda-apt-new");
    versioned_library(&tmp, dir, "libcudart.so.12", "libcudart.so.12.8.90");
    versioned_library(&tmp, dir, "libcublas.so.12", "libcublas.so.12.8.4.1");
    tmp.write(
        "etc/ld.so.cache",
        cache_into(
            &tmp,
            &[
                (
                    "libcublas.so.12",
                    "usr/lib/aarch64-linux-gnu/libcublas.so.12",
                ),
                (
                    "libcudart.so.12",
                    "usr/lib/aarch64-linux-gnu/libcudart.so.12",
                ),
            ],
        ),
    );
    assert_eq!(scan(&tmp).cuda_runtimes, [(12, CudaRuntime::Fits)]);
}

#[test]
fn a_cuda_runtime_that_states_no_version_reads_as_old() {
    let tmp = TempDir::new("gpu-stack-cuda-unversioned");
    touch(&tmp, "usr/lib/libcudart.so.12");
    touch(&tmp, "usr/lib/libcublas.so.12");
    assert_eq!(scan(&tmp).cuda_runtimes, [(12, CudaRuntime::Old)]);
}

#[cfg(unix)]
#[test]
fn a_link_that_ends_at_a_library_of_another_major_states_no_version() {
    let tmp = TempDir::new("gpu-stack-cuda-wrong-major");
    versioned_library(&tmp, "usr/lib", "libcudart.so.12", "libcudart.so.11.8.0");
    versioned_library(&tmp, "usr/lib", "libcublas.so.12", "libcublas.so.12.0.3");
    assert_eq!(scan(&tmp).cuda_runtimes, [(12, CudaRuntime::Old)]);
}

#[test]
fn a_major_without_its_blas_library_is_not_a_runtime() {
    let tmp = TempDir::new("gpu-stack-cuda-one-lib");
    touch(&tmp, "usr/lib/libcudart.so.13");
    touch(&tmp, "usr/lib/libcudart.so.12");
    touch(&tmp, "usr/lib/libcublas.so.12");
    assert_eq!(scan(&tmp).cuda_runtimes, [(12, CudaRuntime::Old)]);
}

#[test]
fn a_directory_the_linker_configuration_lists_is_searched() {
    let tmp = TempDir::new("gpu-stack-ldconf");
    tmp.write(
        "etc/ld.so.conf",
        b"# the usual\ninclude /etc/ld.so.conf.d/*.conf\n\n/srv/extra # a comment\n",
    );
    tmp.write("etc/ld.so.conf.d/cuda.conf", b"/opt/cuda/lib64\n");
    tmp.write("etc/ld.so.conf.d/notes.txt", b"/not/read\n");
    touch(&tmp, "opt/cuda/lib64/libcudart.so.13");
    touch(&tmp, "opt/cuda/lib64/libcublas.so.13");
    touch(&tmp, "srv/extra/libvulkan.so.1");
    touch(&tmp, "not/read/libcudart.so.12");
    touch(&tmp, "not/read/libcublas.so.12");
    let stack = scan(&tmp);
    assert_eq!(
        stack.cuda_runtimes,
        [(13, CudaRuntime::Old)],
        "the conf's directories stand in for the cache, and the files there state no version"
    );
    assert!(stack.vulkan_loader);
}

#[test]
fn a_configuration_that_includes_itself_ends() {
    let tmp = TempDir::new("gpu-stack-ldconf-loop");
    tmp.write(
        "etc/ld.so.conf",
        b"include /etc/ld.so.conf\ninclude /etc/ld.so.conf\n/srv/lib\n",
    );
    touch(&tmp, "srv/lib/libvulkan.so.1");
    assert!(scan(&tmp).vulkan_loader);
}

#[test]
fn a_directory_of_the_library_path_is_searched_and_a_relative_one_is_not() {
    let tmp = TempDir::new("gpu-stack-ldpath");
    touch(&tmp, "own/libvulkan.so.1");
    touch(&tmp, "libvulkan.so.1");
    let relative = Places::below(tmp.path()).with_library_path("own:.:");
    assert!(
        !GpuStack::scan(&relative).vulkan_loader,
        "`own` and `.` name places that depend on where the program runs"
    );
    let absolute = Places::below(tmp.path()).with_library_path("/own");
    assert!(GpuStack::scan(&absolute).vulkan_loader);
}

#[test]
fn a_file_past_the_read_limit_is_not_read() {
    let tmp = TempDir::new("gpu-stack-big");
    let mut text = b"/srv/lib\n".to_vec();
    text.resize(usize::try_from(READ_LIMIT).unwrap() + 1, b'\n');
    tmp.write("etc/ld.so.conf", &text);
    touch(&tmp, "srv/lib/libvulkan.so.1");
    assert!(!scan(&tmp).vulkan_loader);
}

#[cfg(unix)]
#[test]
fn a_link_to_nothing_is_no_library() {
    let tmp = TempDir::new("gpu-stack-dangling");
    std::fs::create_dir_all(tmp.join("usr/lib")).unwrap();
    std::os::unix::fs::symlink("libvulkan.so.1.4.0", tmp.join("usr/lib/libvulkan.so.1")).unwrap();
    assert!(!scan(&tmp).vulkan_loader);
    touch(&tmp, "usr/lib/libvulkan.so.1.4.0");
    assert!(scan(&tmp).vulkan_loader);
}

#[test]
fn a_32_bit_library_of_the_same_name_is_none_the_64_bit_build_can_load() {
    let tmp = TempDir::new("gpu-stack-lib32");
    // `lib32-glibc.conf` and the like put these on the linker's list.
    tmp.write("etc/ld.so.conf", b"/usr/lib32\n");
    tmp.write("usr/lib32/libvulkan.so.1", ELF_32_FILE);
    tmp.write("usr/lib32/libcudart.so.13", ELF_32_FILE);
    tmp.write("usr/lib32/libcublas.so.13", ELF_32_FILE);
    let stack = scan(&tmp);
    assert!(!stack.vulkan_loader, "a 32-bit loader is no loader");
    assert!(stack.cuda_runtimes.is_empty());

    // The 64-bit one, in another directory the linker lists, is found.
    touch(&tmp, "usr/lib/libvulkan.so.1");
    assert!(scan(&tmp).vulkan_loader);
}

#[test]
fn a_file_that_is_no_elf_file_is_no_library() {
    let tmp = TempDir::new("gpu-stack-not-elf");
    tmp.write("usr/lib/libvulkan.so.1", b"a text file");
    tmp.write("usr/lib/libcudart.so.12", b"");
    tmp.write("usr/lib/libcublas.so.12", b"\x7fEL");
    let stack = scan(&tmp);
    assert!(!stack.vulkan_loader);
    assert!(stack.cuda_runtimes.is_empty());
}

#[test]
fn the_cuda_floors_are_named_in_the_words_of_the_window() {
    // The two sentences that say what the CUDA build needs (the plan's reason `nvidia_old_cuda`, the
    // build's `old_cuda_libraries`) name the versions of `CUDA_BUILDS`; a new floor changes them.
    // The words are read through a parse of the catalog's exported constant, so a reformat of the
    // file cannot make the test pass or fail wrongly.
    for language in ["en", "de"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("desktop/ui/src/i18n/{language}.ts"));
        let text = std::fs::read_to_string(&path).expect("the window's words are in the checkout");
        let entries = catalog_entries(&text, language);
        for key in ["nvidia_old_cuda", "old_cuda_libraries"] {
            let sentence = find_sentence(&entries, key)
                .unwrap_or_else(|| panic!("{language}.ts has no words for {key}"));
            for (major, minor) in CUDA_BUILDS {
                assert!(
                    sentence.contains(&format!("{major}.{minor}")),
                    "{language}.ts: the words for {key} do not name CUDA {major}.{minor}"
                );
            }
        }
    }
}

/// One entry of the catalog's exported constant: the sentence the window shows, or the group
/// of entries it contains.
enum Entry {
    /// The sentence itself.
    Sentence(String),
    /// The entries below it, by their key.
    Group(std::collections::BTreeMap<String, Entry>),
    /// The name of the constant the file imports and the entry refers to. Recorded so the
    /// parse is complete; the test reads only the sentences.
    Ref(
        #[expect(
            dead_code,
            reason = "the name is recorded for the completeness of the parse, and the test reads no reference"
        )]
        String,
    ),
}

/// To the end of the line comment the `//` at `pos` opens, which the caller still skips as
/// whitespace.
fn skip_line_comment(bytes: &[u8], pos: &mut usize) {
    while let Some(&byte) = bytes.get(*pos) {
        if byte == b'\n' {
            break;
        }
        *pos += 1;
    }
}

/// To the close of the block comment the `/*` at `pos` opens, which it consumes.
fn skip_block_comment(bytes: &[u8], pos: &mut usize) {
    while let Some(&byte) = bytes.get(*pos) {
        if byte == b'*' && bytes.get(*pos + 1) == Some(&b'/') {
            *pos += 2;
            break;
        }
        *pos += 1;
    }
}

/// What may sit between two tokens of the catalogs: whitespace, a `//` line comment and a
/// `/* */` block comment.
fn skip_separators(bytes: &[u8], pos: &mut usize) {
    while let Some(&byte) = bytes.get(*pos) {
        if byte.is_ascii_whitespace() {
            *pos += 1;
        } else if bytes[*pos..].starts_with(b"//") {
            skip_line_comment(bytes, pos);
        } else if bytes[*pos..].starts_with(b"/*") {
            skip_block_comment(bytes, pos);
        } else {
            return;
        }
    }
}

/// The string the catalog holds from `pos`, which is at its opening quote, unescaped.
fn read_string(bytes: &[u8], pos: &mut usize) -> String {
    let quote = bytes[*pos];
    *pos += 1;
    let mut text = Vec::new();
    while let Some(&byte) = bytes.get(*pos) {
        *pos += 1;
        if byte == b'\\' {
            let escaped = bytes
                .get(*pos)
                .copied()
                .unwrap_or_else(|| panic!("the catalog's string ends in a backslash"));
            *pos += 1;
            text.push(escaped);
        } else if byte == quote {
            return String::from_utf8(text)
                .unwrap_or_else(|_| panic!("the catalog's words are not UTF-8"));
        } else {
            text.push(byte);
        }
    }
    panic!("the catalog's string has no closing quote")
}

/// The key at `pos`: a plain name, or a quoted one.
fn read_key(bytes: &[u8], pos: &mut usize) -> String {
    let Some(&byte) = bytes.get(*pos) else {
        panic!("the catalog's group ends without a closing brace");
    };
    if byte == b'\'' || byte == b'"' {
        return read_string(bytes, pos);
    }
    if !(byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80) {
        panic!("the catalog's key is not a name");
    }
    read_identifier(bytes, pos)
}

/// The name at `pos`: a run of identifier bytes, the shape of the catalogs' keys and of the
/// references their values take at the end of the file.
fn read_identifier(bytes: &[u8], pos: &mut usize) -> String {
    let start = *pos;
    while let Some(&byte) = bytes.get(*pos) {
        if byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80 {
            *pos += 1;
        } else {
            break;
        }
    }
    String::from_utf8(bytes[start..*pos].to_vec())
        .unwrap_or_else(|_| panic!("the catalog's name is not UTF-8"))
}

/// The object literal the catalog exports under `const_name`: its entries, recursively. The
/// reader knows only what the catalogs use — plain or quoted keys, single- or double-quoted
/// sentences, the references to the imported constants at the end of the file, separators and
/// a comma after every entry — and fails plainly on anything else, so a reformat of the file
/// cannot change what the test reads.
fn catalog_entries(text: &str, const_name: &str) -> std::collections::BTreeMap<String, Entry> {
    let marker = format!("export const {const_name}");
    let bytes = text.as_bytes();
    let mut pos = text
        .find(&marker)
        .unwrap_or_else(|| panic!("the window's words do not export const {const_name}"))
        + marker.len();
    while pos < bytes.len() && bytes[pos] != b'=' {
        pos += 1;
    }
    if pos == bytes.len() {
        panic!("the window's words do not export const {const_name} as an object");
    }
    pos += 1;
    read_object(bytes, &mut pos)
}

/// The object literal from `pos`, which is at its opening brace, to its close.
fn read_object(bytes: &[u8], pos: &mut usize) -> std::collections::BTreeMap<String, Entry> {
    skip_separators(bytes, pos);
    if bytes.get(*pos) != Some(&b'{') {
        panic!("the catalog's constant does not open with an object");
    }
    *pos += 1;
    let mut entries = std::collections::BTreeMap::new();
    loop {
        skip_separators(bytes, pos);
        if bytes.get(*pos) == Some(&b'}') {
            *pos += 1;
            return entries;
        }
        let key = read_key(bytes, pos);
        skip_separators(bytes, pos);
        let next = *bytes.get(*pos).unwrap_or(&0);
        let entry = if next == b':' {
            *pos += 1;
            skip_separators(bytes, pos);
            let Some(&byte) = bytes.get(*pos) else {
                panic!("the catalog's entry for {key} ends the file");
            };
            if byte == b'{' {
                Entry::Group(read_object(bytes, pos))
            } else if byte == b'\'' || byte == b'"' {
                Entry::Sentence(read_string(bytes, pos))
            } else if byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80 {
                Entry::Ref(read_identifier(bytes, pos))
            } else {
                panic!("the catalog's value for {key} is not a sentence, a group or a name");
            }
        } else if next == b',' || next == b'}' {
            // A shorthand entry: `key` alone stands for the constant of the same name.
            Entry::Ref(key.clone())
        } else {
            panic!("the catalog's entry for {key} has no value");
        };
        skip_separators(bytes, pos);
        let Some(&after) = bytes.get(*pos) else {
            panic!("the catalog's entry for {key} ends the file");
        };
        if after != b',' && after != b'}' {
            panic!("the catalog's entry for {key} is not closed by a comma or the group");
        }
        entries.insert(key, entry);
        if after == b'}' {
            *pos += 1;
            return entries;
        }
        *pos += 1;
    }
}

/// The sentence under `key` somewhere in the parsed catalog, where it is.
fn find_sentence<'a>(
    entries: &'a std::collections::BTreeMap<String, Entry>,
    key: &str,
) -> Option<&'a str> {
    for (name, entry) in entries {
        if name == key
            && let Entry::Sentence(sentence) = entry
        {
            return Some(sentence);
        }
        if let Entry::Group(nested) = entry
            && let Some(sentence) = find_sentence(nested, key)
        {
            return Some(sentence);
        }
    }
    None
}
