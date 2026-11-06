//! llama.cpp's thread counts are host settings. The overlay's `threads` and `threads_batch` fill
//! in `-t` and `-tb` when no row, preset or request carries them; without a setting the default
//! is the host's physical cores, and a host that does not say adds neither option. The 15 the
//! adapter used to write for every machine is now the pin of the fixtures. An option of the
//! launch itself still wins, as it always did.

use super::{catalog, model_mut, request, strings};
use crate::config::Config;
use crate::launcher::build_command;
use crate::platform::machine::with_physical_cores;
use crate::testkit::TempDir;

const KEY: &str = "llama-test";

fn with_threads(mut config: Config, threads: Option<u32>, batch: Option<u32>) -> Config {
    config.host.threads = threads;
    config.host.threads_batch = batch;
    config
}

/// The command of the fixture row with a request that carries `extra`.
fn args_of(config: &Config, preset: &str, extra: &[&str]) -> Vec<String> {
    build_command(config, &request(KEY, preset, None, extra))
        .unwrap()
        .args
}

/// Every value that follows `flag` in `args`, in order.
fn values_of(args: &[String], flag: &str) -> Vec<String> {
    args.windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].clone())
        .collect()
}

#[test]
fn host_threads_replace_the_hardcoded_default() {
    let root = TempDir::new("host-threads-set");
    let base = catalog(&root);
    // What the host says about its cores does not matter once the settings answer.
    let args = |threads, batch| {
        with_physical_cores(Some(4), || {
            args_of(&with_threads(base.clone(), threads, batch), "balanced", &[])
        })
    };

    let both = args(Some(8), Some(8));
    assert_eq!(values_of(&both, "-t"), ["8"]);
    assert_eq!(values_of(&both, "-tb"), ["8"]);
    assert!(!both.iter().any(|arg| arg == "15"));

    // The batch follows the threads, and has a value of its own when it is set.
    assert_eq!(values_of(&args(Some(8), None), "-tb"), ["8"]);
    let apart = args(Some(8), Some(4));
    assert_eq!(values_of(&apart, "-t"), ["8"]);
    assert_eq!(values_of(&apart, "-tb"), ["4"]);
}

#[test]
fn without_a_setting_physical_cores_are_derived() {
    let root = TempDir::new("host-threads-derived");
    let config = with_threads(catalog(&root), None, None);

    let eight = with_physical_cores(Some(8), || args_of(&config, "balanced", &[]));
    assert_eq!(values_of(&eight, "-t"), ["8"]);
    assert_eq!(values_of(&eight, "-tb"), ["8"]);

    let six = with_physical_cores(Some(6), || args_of(&config, "balanced", &[]));
    assert_eq!(values_of(&six, "-t"), ["6"]);
    assert_eq!(values_of(&six, "-tb"), ["6"]);

    // Only the batch is set: the threads are the cores.
    let batch = with_threads(catalog(&root), None, Some(3));
    let args = with_physical_cores(Some(8), || args_of(&batch, "balanced", &[]));
    assert_eq!(values_of(&args, "-t"), ["8"]);
    assert_eq!(values_of(&args, "-tb"), ["3"]);
}

#[test]
fn no_answer_adds_no_thread_options() {
    let root = TempDir::new("host-threads-none");
    let silent = with_threads(catalog(&root), None, None);
    let pinned = with_threads(catalog(&root), Some(15), Some(15));

    let without = with_physical_cores(None, || args_of(&silent, "balanced", &[]));
    let with = args_of(&pinned, "balanced", &[]);

    assert!(!without.iter().any(|arg| arg == "-t" || arg == "-tb"));
    // Nothing else moves: the pinned command minus its four thread arguments.
    let mut expected = with;
    let at = expected.iter().position(|arg| arg == "-t").unwrap();
    expected.drain(at..at + 4);
    assert_eq!(without, expected);
}

#[test]
fn row_thread_options_still_win() {
    let root = TempDir::new("host-threads-win");
    let mut config = with_threads(catalog(&root), Some(15), Some(15));
    config
        .presets
        .insert("threaded".into(), strings(&["--threads-batch", "3"]));
    let host_is_irrelevant = |config: &Config, preset: &str, extra: &[&str]| {
        with_physical_cores(Some(8), || args_of(config, preset, extra))
    };

    // The row's `-t`: no `-t` of the host, and its `-tb` all the same.
    model_mut(&mut config, KEY)
        .args
        .extend(strings(&["-t", "4"]));
    let row = host_is_irrelevant(&config, "balanced", &[]);
    assert_eq!(values_of(&row, "-t"), ["4"]);
    assert_eq!(values_of(&row, "-tb"), ["15"]);

    // The preset's long spelling of the batch, and the request's long spelling of the threads.
    let preset = host_is_irrelevant(&config, "threaded", &[]);
    assert_eq!(values_of(&preset, "-t"), ["4"]);
    assert_eq!(values_of(&preset, "-tb"), Vec::<String>::new());
    assert_eq!(values_of(&preset, "--threads-batch"), ["3"]);
    let request = host_is_irrelevant(&config, "balanced", &["--threads=2", "-tb", "1"]);
    assert_eq!(values_of(&request, "-t"), ["4"]);
    assert!(request.iter().any(|arg| arg == "--threads=2"));
    assert_eq!(values_of(&request, "-tb"), ["1"]);

    // Derived defaults give way as well, and a missing answer adds nothing around them.
    let derived = with_threads(config.clone(), None, None);
    let args = with_physical_cores(None, || args_of(&derived, "balanced", &[]));
    assert_eq!(values_of(&args, "-t"), ["4"]);
    assert_eq!(values_of(&args, "-tb"), Vec::<String>::new());
}

#[cfg(all(unix, target_arch = "x86_64"))]
#[test]
fn pinned_overlay_threads_keep_argv_and_ids_byte_identical() {
    use super::identity_goldens::{IDENTITY_GOLDENS, neutral};
    use crate::model_profile::from_launch;
    use crate::testkit::isolate_cache_dirs;
    use std::path::Path;

    let root = TempDir::new("host-threads-overlay");
    // The fixture catalog with an overlay that pins what the adapter used to write itself.
    let catalog_file = root.write(
        "inference-brain.models.toml",
        include_str!("../../../tests/fixtures/catalog.toml"),
    );
    root.write(
        "inference-brain.local.toml",
        "[settings]\nthreads = 15\nthreads_batch = 15\n",
    );
    let mut loaded = Config::load_with_env(&catalog_file, |_| None).unwrap();
    loaded.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut loaded, &root);
    assert_eq!(
        (loaded.host.threads, loaded.host.threads_batch),
        (Some(15), Some(15))
    );

    let command =
        |config: &Config| build_command(config, &request(KEY, "balanced", None, &[])).unwrap();
    // A host with other cores than the one the pins were taken on: the settings answer.
    let from_overlay = with_physical_cores(Some(3), || command(&loaded));
    let pinned = command(&catalog(&root));

    assert_eq!(from_overlay.args, pinned.args);
    assert_eq!(values_of(&from_overlay.args, "-t"), ["15"]);
    assert_eq!(values_of(&from_overlay.args, "-tb"), ["15"]);
    // The speed-history profile id is the golden of "llama defaults".
    let golden = IDENTITY_GOLDENS
        .iter()
        .find(|(name, _)| *name == "llama defaults")
        .map(|(_, golden)| golden.profile_id)
        .unwrap();
    let neutral = neutral(from_overlay, &root.path().display().to_string());
    assert_eq!(
        from_launch(&neutral, Path::new("/synthetic/artifact"), None).id,
        golden
    );
}
