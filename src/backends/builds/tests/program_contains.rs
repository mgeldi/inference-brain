//! The rule that reads the engine's program, and the shared libraries beside it, for a needle: a
//! program that links in what it has, one that keeps it in a library, and the programs and
//! layouts that cannot be read, which say nothing about the build. A feature is absent only when
//! a file read has the text of the option parser and none has the needle. Synthetic files in a
//! `TempDir`; nothing is run.

use super::*;
use crate::backends::builds::rules::{Scanned, Scans};

const NEEDLE: &str = "--load-mode";
const PARSER: &str = "--ctx-size";

fn rule(libraries: &'static [&'static str]) -> Detect {
    Detect::ProgramContains {
        libraries,
        needle: NEEDLE,
        parser: PARSER,
    }
}

fn read(dir: &TempDir, program: &Path, libraries: &'static [&'static str]) -> FeatureState {
    let spec = spec_with(vec![declare(SERVES, rule(libraries))], Vec::new());
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    let runtime = runtime(program, Some(dir.path()));
    pass(&builds, &runtime, &idle());
    build(&builds, &runtime).features.state(SERVES)
}

#[test]
fn a_program_that_holds_the_needle_itself_is_present_and_one_that_does_not_is_absent() {
    let dir = TempDir::new("program-contains-static");
    // Larger than the chunk the scan reads at a time, with the needle at the very end.
    let mut big = vec![b'x'; 3 * 1024 * 1024];
    big.extend_from_slice(NEEDLE.as_bytes());
    let with = dir.write("bin/with", &big);
    // A static program has the parser in it: that it lacks the needle is a verdict.
    let without = dir.write("bin/without", format!("options: {PARSER}"));
    assert_eq!(read(&dir, &with, &[]), FeatureState::Present);
    assert_eq!(read(&dir, &without, &[]), FeatureState::Absent);
}

#[test]
fn a_program_without_the_parser_text_or_a_library_that_has_it_says_nothing() {
    let dir = TempDir::new("program-contains-no-parser");
    // A launcher: it loads libraries, and none is beside it that the rule knows.
    let launcher = dir.write("bin/server", "a small program that loads libraries");
    assert_eq!(read(&dir, &launcher, &[]), FeatureState::Unknown);
    assert_eq!(
        read(&dir, &launcher, &["libcommon.so", "common.dll"]),
        FeatureState::Unknown,
        "libraries that are not there prove nothing"
    );
    // Libraries that are there but are not the parser's do not prove it either.
    dir.write("bin/libother.so", "nothing of the kind");
    assert_eq!(
        read(&dir, &launcher, &["libother.so"]),
        FeatureState::Unknown
    );
}

#[test]
fn a_program_that_links_its_libraries_is_read_through_the_ones_that_are_there() {
    let dir = TempDir::new("program-contains-shared");
    let shim = dir.write("bin/server", "a small program that loads libraries");
    dir.write("bin/libcommon.so", format!("options: {PARSER}, {NEEDLE}"));
    dir.write("bin/libparser.so", format!("options: {PARSER}"));
    dir.write("bin/libother.so", "nothing");
    // The library that has it, among those that do not exist or do not have it.
    assert_eq!(
        read(
            &dir,
            &shim,
            &["libmissing.so", "libother.so", "libcommon.so"]
        ),
        FeatureState::Present
    );
    // The library with the parser has no needle: that build was read, and lacks the feature.
    assert_eq!(
        read(
            &dir,
            &shim,
            &["libmissing.so", "libother.so", "libparser.so"]
        ),
        FeatureState::Absent
    );
}

#[test]
fn a_program_that_cannot_be_read_says_nothing_about_the_build() {
    let dir = TempDir::new("program-contains-unreadable");
    dir.write("bin/libcommon.so", format!("{PARSER} {NEEDLE}"));
    std::fs::create_dir(dir.join("bin/a-directory")).unwrap();
    let libraries: &'static [&'static str] = &["libcommon.so"];
    // The libraries have it, but the program is not there to be the build: nothing is known.
    assert_eq!(
        read(&dir, &dir.join("bin/missing"), libraries),
        FeatureState::Unknown
    );
    assert_eq!(
        read(&dir, &dir.join("bin/a-directory"), libraries),
        FeatureState::Unknown
    );
    assert_eq!(
        read(&dir, &dir.join("no-such-directory/server"), libraries),
        FeatureState::Unknown
    );
    // A bare name that `PATH` does not find is no file in the working directory.
    assert_eq!(
        read(&dir, Path::new("llama-server-that-is-nowhere"), libraries),
        FeatureState::Unknown
    );
}

#[test]
fn a_library_that_exists_and_cannot_be_read_leaves_the_rule_unevaluated() {
    let dir = TempDir::new("program-contains-library-unreadable");
    let shim = dir.write("bin/server", format!("small {PARSER}"));
    std::fs::create_dir(dir.join("bin/libcommon.so")).unwrap();
    assert_eq!(read(&dir, &shim, &["libcommon.so"]), FeatureState::Unknown);
    // The needle in another library is still found.
    dir.write("bin/libother.so", NEEDLE);
    assert_eq!(
        read(&dir, &shim, &["libcommon.so", "libother.so"]),
        FeatureState::Present
    );
}

#[test]
fn a_build_read_in_full_is_verified_and_one_with_an_unreadable_program_is_not() {
    let dir = TempDir::new("program-contains-verification");
    let shim = dir.write("bin/server", format!("{PARSER} {NEEDLE}"));
    let spec = spec_with(vec![declare(SERVES, rule(&[]))], Vec::new());
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    let installed = runtime(&shim, None);
    pass(&builds, &installed, &idle());
    assert_eq!(
        build(&builds, &installed).verification,
        BuildVerification::Verified
    );
    let gone = runtime(&dir.join("bin/gone"), None);
    pass(&builds, &gone, &idle());
    assert_eq!(
        build(&builds, &gone).verification,
        BuildVerification::Unverified
    );
}

#[test]
fn a_library_replaced_behind_an_unchanged_program_is_read_again() {
    let dir = TempDir::new("program-contains-upgrade");
    let shim = dir.write("bin/server", "small");
    let library = dir.write("bin/libcommon.so", format!("options: {PARSER}"));
    let libraries: &'static [&'static str] = &["libcommon.so"];
    let spec = spec_with(vec![declare(SERVES, rule(libraries))], Vec::new());
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), spec);
    let runtime = runtime(&shim, None);
    // A program and a library of one build share a time, as a build leaves them.
    set_modified(&shim, 5);
    set_modified(&library, 5);

    pass(&builds, &runtime, &idle());
    assert_eq!(
        build(&builds, &runtime).features.state(SERVES),
        FeatureState::Absent
    );

    // The package behind the shim is upgraded: the shim is the same file and the times are as
    // they were, but the library is not the same size.
    std::fs::write(
        &library,
        format!("options: {PARSER}, {NEEDLE}, and a few more"),
    )
    .unwrap();
    set_modified(&library, 5);
    set_modified(&shim, 5);
    pass(&builds, &runtime, &idle());
    assert_eq!(
        build(&builds, &runtime).features.state(SERVES),
        FeatureState::Present,
        "the key of the build noticed neither the new library nor its size"
    );
}

#[cfg(unix)]
#[test]
fn a_launcher_reached_through_a_link_finds_the_libraries_beside_the_real_file() {
    let dir = TempDir::new("program-contains-link");
    let real = dir.write("build/bin/server", "a small program");
    dir.write("build/bin/libcommon.so", format!("{PARSER} {NEEDLE}"));
    std::fs::create_dir_all(dir.join("local/bin")).unwrap();
    let link = dir.join("local/bin/server");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let libraries: &'static [&'static str] = &["libcommon.so"];

    // Beside the link there is nothing; the loader looks beside the file the link leads to.
    assert_eq!(read(&dir, &link, libraries), FeatureState::Present);
    assert_eq!(read(&dir, &real, libraries), FeatureState::Present);
    // And a link to a launcher with no library the rule knows is unknown, not absent.
    assert_eq!(read(&dir, &link, &["libother.so"]), FeatureState::Unknown);
}

#[test]
fn a_file_is_read_once_for_all_the_texts_of_all_the_rules() {
    let dir = TempDir::new("program-contains-once");
    let program = dir.write("bin/server", format!("{PARSER} {NEEDLE}"));
    let rules = [
        declare(SERVES, rule(&[])),
        declare(
            OTHER,
            Detect::ProgramContains {
                libraries: &[],
                needle: "--not-there",
                parser: PARSER,
            },
        ),
    ];
    let scans = Scans::of(&rules);

    let first = scans.scanned(&program);
    // The file is gone, and the second answer is the first one: nothing was read again.
    std::fs::remove_file(&program).unwrap();
    let second = scans.scanned(&program);

    let found = |scanned: Scanned| match scanned {
        Scanned::Read(found) => found,
        Scanned::Missing | Scanned::Unreadable => Vec::new(),
    };
    // The needles of both rules and the parser text, in the order the rules name them.
    assert_eq!(found(first), [true, true, false]);
    assert_eq!(found(second), [true, true, false]);
}
