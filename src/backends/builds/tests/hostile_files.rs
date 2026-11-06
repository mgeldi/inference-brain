//! A path a rule reads may name something that is not a file to scan: a FIFO that has no writer, a
//! link to a device that never ends, a file too long to read. The rule is `Unknown` then, and the
//! pass returns. Each test runs the pass on a thread of its own (`finishes`), so that a regression
//! fails the test instead of hanging it. Synthetic files in a `TempDir`; nothing is run. Unix
//! only: the subject is a FIFO, a device and a sparse file.

use super::*;
use crate::backends::builds::rules::MAX_SCAN_BYTES;
use crate::testkit::finishes;

const PARSER: &str = "--ctx-size";
const LIBRARIES: &[&str] = &["libcommon.so"];

fn program_rule(feature: Feature) -> FeatureDecl {
    declare(
        feature,
        Detect::ProgramContains {
            libraries: LIBRARIES,
            needle: "--load-mode",
            parser: PARSER,
        },
    )
}

fn file_rule(feature: Feature, path: &'static str) -> FeatureDecl {
    declare(
        feature,
        Detect::FileContains {
            anchor: Anchor::RuntimeDir,
            path,
            needle: "needle",
        },
    )
}

fn json_rule(feature: Feature, path: &'static str) -> FeatureDecl {
    declare(
        feature,
        Detect::JsonField {
            anchor: Anchor::RuntimeDir,
            path,
            pointer: "/version",
            at_least: None,
        },
    )
}

fn hash_rule(feature: Feature, path: &'static str) -> FeatureDecl {
    declare(
        feature,
        Detect::SourceHashes {
            anchor: Anchor::RuntimeDir,
            files: Box::leak(Box::new([(path, 1)])),
        },
    )
}

/// What a pass over `program` and the runtime directory `dir` finds for each rule, and the
/// verdict of the build, with the pass run where a hang fails the test.
fn read_all(
    dir: PathBuf,
    program: PathBuf,
    rules: Vec<FeatureDecl>,
) -> (Vec<FeatureState>, BuildVerification) {
    finishes("the pass over hostile files", move || {
        let features: Vec<Feature> = rules.iter().map(|rule| rule.feature).collect();
        let builds = builds_with(
            Some(ScriptedHost::new(Vec::new())),
            spec_with(rules, Vec::new()),
        );
        let runtime = runtime(&program, Some(&dir));
        pass(&builds, &runtime, &idle());
        let found = build(&builds, &runtime);
        (
            features
                .into_iter()
                .map(|f| found.features.state(f))
                .collect(),
            found.verification,
        )
    })
}

/// Every rule kind that opens a file, over `path`: the program is `path`, and so is the one file
/// each other rule names (`runtime_dir/data`).
fn every_rule_over(dir: &TempDir, path: &Path) -> (Vec<FeatureState>, BuildVerification) {
    let data = dir.join("data");
    std::os::unix::fs::symlink(path, &data).expect("link the hostile path in");
    read_all(
        dir.path().to_path_buf(),
        path.to_path_buf(),
        vec![
            program_rule(Feature("program")),
            file_rule(Feature("contains"), "data"),
            json_rule(Feature("json"), "data"),
            hash_rule(Feature("hashes"), "data"),
        ],
    )
}

fn all_unknown(found: &(Vec<FeatureState>, BuildVerification)) {
    assert_eq!(found.0, vec![FeatureState::Unknown; 4], "{:?}", found.0);
    assert_eq!(found.1, BuildVerification::Unverified);
}

#[test]
fn a_fifo_in_the_runtime_directory_is_unknown_for_every_rule_that_would_open_it() {
    let dir = TempDir::new("hostile-fifo");
    let fifo = dir.join("pipe");
    crate::testkit::make_fifo(&fifo);

    all_unknown(&every_rule_over(&dir, &fifo));
}

#[test]
fn a_library_beside_the_program_that_is_a_fifo_leaves_the_rule_unknown() {
    let dir = TempDir::new("hostile-library-fifo");
    // A program that holds the parser and not the needle, so only the library keeps the rule from
    // being absent.
    let program = dir.write("bin/server", format!("options: {PARSER}"));
    crate::testkit::make_fifo(&dir.join("bin/libcommon.so"));

    let found = read_all(
        dir.path().to_path_buf(),
        program,
        vec![program_rule(Feature("program"))],
    );

    assert_eq!(found.0, vec![FeatureState::Unknown]);
}

#[test]
fn a_link_to_a_device_that_never_ends_is_unknown_for_every_rule_and_never_read() {
    let dir = TempDir::new("hostile-device");

    all_unknown(&every_rule_over(&dir, Path::new("/dev/zero")));
}

#[test]
fn a_file_past_the_cap_is_unknown_for_every_rule_and_is_not_read() {
    let dir = TempDir::new("hostile-too-large");
    let big = dir.join("big");
    let made = std::fs::File::create(&big).and_then(|file| file.set_len(MAX_SCAN_BYTES + 1));
    if let Err(error) = made {
        return crate::testkit::skip(&format!(
            "a sparse file past 4 GiB is not made here: {error}"
        ));
    }

    all_unknown(&every_rule_over(&dir, &big));
}
