//! The first read of an artifact's figures is made with the Supervisor lock released (T-09S,
//! after the T-09N2 review; T-09G3 widened the read from a GGUF's cache dimensions to the whole
//! artifact): the publisher asks the supervisor which artifacts a rebuild of the model list
//! would read, reads them without the lock, and builds with the figures in the memo
//! (`supervisor::kv_shapes`). The memo and what the build does with a figure are in
//! `tests::projector_rows`; this file holds the order of the two. The memo reads **every local
//! artifact of a catalog** (the fixture's llama.cpp and NInfer files, a split GGUF, a directory),
//! so the counts here are of artifacts, as everywhere in `projector_rows`.

use super::model_rows::{catalog_daemon, model_mut};
use super::projector_rows::{KEY, dense_model, vision_daemon, write_model};
use super::*;
use crate::context_probe::ContextProbeManager;
use crate::control_plane::ControlPlane;
use crate::gpu::GpuCollector;
use crate::sync::LockExt;
use crate::testkit::Gguf;
use std::sync::atomic::AtomicBool;

const CALIBRATED_BASE_WITH_SHAPE: u64 = 1_024 + 2_048 + 19_200;

#[test]
fn the_files_a_rebuild_would_read_are_read_ahead_and_the_build_reads_nothing() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(0), &[]);
    write_model(&daemon, &dense_model(32), 1_024);

    let reads = daemon.kv_shape_reads();
    assert_eq!(
        reads.files().len(),
        2,
        "this row's model file and NInfer's are not known yet"
    );
    assert_eq!(
        daemon.kv_shapes.reads(),
        0,
        "naming the files reads nothing"
    );

    reads.run();
    assert_eq!(
        (daemon.kv_shapes.reads(), daemon.kv_shapes.warmed()),
        (2, 2),
        "the reads happened in `run`"
    );

    // The list is built from the shape in the memo: the file is not opened again.
    assert_eq!(
        super::model_rows::row_of(&daemon, KEY)["vram_estimate_mib"],
        CALIBRATED_BASE_WITH_SHAPE
    );
    assert_eq!(daemon.kv_shapes.reads(), 2, "the build read nothing");
}

#[test]
fn a_list_that_is_current_or_a_file_that_is_known_has_nothing_to_read() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(0), &[]);
    write_model(&daemon, &dense_model(32), 1_024);
    super::model_rows::row_of(&daemon, KEY);

    // The build above read the file itself (nothing warmed it) and the list is current.
    assert!(daemon.kv_shape_reads().files().is_empty());
    // A new availability window rebuilds the list, but the file is the version that was read.
    daemon.expire_availability_for_test();
    assert!(daemon.kv_shape_reads().files().is_empty());
}

#[test]
fn a_replaced_file_and_a_file_that_states_nothing_are_each_read_ahead_once() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(0), &[]);

    // The fixture's model file is empty: not a GGUF the reader can parse. It is read once, ahead of
    // the build, and the failure is remembered with that version of the file.
    daemon.kv_shape_reads().run();
    daemon.expire_availability_for_test();
    assert!(daemon.kv_shape_reads().files().is_empty());
    assert_eq!(
        daemon.kv_shapes.reads(),
        2,
        "this row's empty file and NInfer's, one read each"
    );

    // Replaced by a model of another size: a new version, asked for again.
    write_model(&daemon, &dense_model(16), 1_025);
    daemon.expire_availability_for_test();
    let reads = daemon.kv_shape_reads();
    assert_eq!(reads.files().len(), 1);
    reads.run();
    assert_eq!(
        (daemon.kv_shapes.reads(), daemon.kv_shapes.warmed()),
        (3, 3),
        "only the replaced file is read again"
    );
}

#[test]
fn a_publish_reads_a_model_file_before_it_takes_the_lock_to_build() {
    let temp = TempDir::new("supervisor");
    let daemon = vision_daemon(&temp, Some(0), &[]);
    write_model(&daemon, &dense_model(32), 1_024);
    let supervisor = Arc::new(Mutex::new(daemon));
    let gpu = Arc::new(GpuCollector::new());
    let probe = Arc::new(ContextProbeManager::new(PathBuf::from(
        "unused-probe-output",
    )));

    // `start` publishes once before it returns.
    let plane = ControlPlane::start(
        Arc::clone(&supervisor),
        gpu,
        probe,
        None,
        Arc::new(AtomicBool::new(false)),
    );
    plane.publish(&supervisor);

    let guard = supervisor.lock_recover();
    assert_eq!(
        guard.kv_shapes.reads(),
        2,
        "each artifact of the catalog was read once"
    );
    assert_eq!(
        guard.kv_shapes.warmed(),
        2,
        "and ahead of the build, not inside it"
    );
    drop(guard);
    let (status, body) = plane.read("/models").expect("the list is published");
    assert_eq!(status, 200);
    assert!(
        body.contains(&CALIBRATED_BASE_WITH_SHAPE.to_string()),
        "the published row is sized from the shape: {body}"
    );
}

const SPLIT: &str = "split";
const SHARD_1: &str = "model-00001-of-00002.gguf";
const SHARD_2: &str = "model-00002-of-00002.gguf";
const FREETOKEN: &str = "freetoken-test";
/// What the directory artifact of `FREETOKEN` weighs.
const DIRECTORY_BYTES: usize = 3_072;
/// Of the split GGUF: a 1024 x 1024 dense tensor in the first shard and 8 experts of the same
/// size in the second, both at f16.
const DENSE_BYTES: u64 = 2 * 1_048_576;
const EXPERT_BYTES: u64 = 16 * 1_048_576;

fn shard_metadata() -> Vec<u8> {
    // Sixteen layers of 8 key/value heads of 128 + 128 values: the dimensions of the cache.
    Gguf::new()
        .string("general.architecture", "llama")
        .number("llama.block_count", 16)
        .number("llama.embedding_length", 4_096)
        .number("llama.attention.head_count", 32)
        .number("llama.attention.head_count_kv", 8)
        .number("llama.attention.key_length", 128)
        .number("llama.attention.value_length", 128)
        .tensor("token_embd.weight", &[1_024, 1_024], 1, 0)
        .bytes()
}

fn second_shard() -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "llama")
        .tensor("blk.0.ffn_gate_exps.weight", &[1_024, 1_024, 8], 1, 0)
        .bytes()
}

/// A daemon whose `llama-test` is a two-shard split GGUF and whose `freetoken-test` is a
/// directory artifact, over the fixture catalog: none of them has been read.
fn cold_catalog(temp: &TempDir) -> Supervisor {
    catalog_daemon(temp, |config| {
        let models = config.settings.model_dir.clone();
        model_mut(config, KEY).file = format!("{SPLIT}/{SHARD_1}");
        fs::create_dir_all(models.join(SPLIT)).expect("the split model's folder");
        fs::write(models.join(SPLIT).join(SHARD_1), shard_metadata()).expect("write shard 1");
        fs::write(models.join(SPLIT).join(SHARD_2), second_shard()).expect("write shard 2");
        let directory = models.join(&model_mut(config, FREETOKEN).file);
        fs::remove_file(&directory).expect("the fixture's file artifact");
        fs::create_dir(&directory).expect("the directory artifact");
        fs::write(
            directory.join("weights.safetensors"),
            vec![0_u8; DIRECTORY_BYTES],
        )
        .expect("write the directory's weights");
    })
}

fn bytes_of(daemon: &Supervisor, names: &[&str]) -> u64 {
    names
        .iter()
        .map(|name| {
            fs::metadata(daemon.config.settings.model_dir.join(SPLIT).join(name))
                .expect("the shard is there")
                .len()
        })
        .sum()
}

#[test]
fn a_cold_catalog_with_a_split_gguf_and_a_directory_is_read_before_the_lock_to_build() {
    let temp = TempDir::new("supervisor");
    let daemon = cold_catalog(&temp);
    let split_bytes = bytes_of(&daemon, &[SHARD_1, SHARD_2]);
    let first_shard = daemon.config.settings.model_dir.join(SPLIT).join(SHARD_1);
    let directory = daemon
        .config
        .settings
        .model_dir
        .join(&daemon.config.model(FREETOKEN).expect("the model").file);

    // The supervisor names the artifacts the build looks up: the split GGUF by the file the row
    // names (its shards are the memo's to walk), the directory itself, and NInfer's file.
    let named = daemon.kv_shape_reads().files().to_vec();
    assert_eq!(named.len(), 3, "{named:?}");
    assert!(named.contains(&first_shard), "{named:?}");
    assert!(named.contains(&directory), "{named:?}");
    assert_eq!(
        daemon.kv_shapes.reads(),
        0,
        "naming the artifacts reads none"
    );

    let supervisor = Arc::new(Mutex::new(daemon));
    let gpu = Arc::new(GpuCollector::new());
    let probe = Arc::new(ContextProbeManager::new(PathBuf::from(
        "unused-probe-output",
    )));
    let plane = ControlPlane::start(
        Arc::clone(&supervisor),
        gpu,
        probe,
        None,
        Arc::new(AtomicBool::new(false)),
    );
    plane.publish(&supervisor);

    // The publisher read every artifact with the lock released, and the build found them all.
    let guard = supervisor.lock_recover();
    assert_eq!(
        (guard.kv_shapes.reads(), guard.kv_shapes.warmed()),
        (3, 3),
        "one read per artifact, none of them inside the build"
    );
    let figures = guard.kv_shapes.figures_of(&first_shard);
    assert!(figures.shape.is_some(), "the cache dimensions of shard 1");
    let weights = figures.weights.expect("the tensors of both shards, added");
    assert_eq!(
        (weights.dense_bytes, weights.expert_bytes, weights.tensors),
        (DENSE_BYTES, EXPERT_BYTES, 2),
        "the dense part from shard 1 and the experts from shard 2"
    );
    assert_eq!(figures.bytes, Some(split_bytes));
    assert_eq!(guard.kv_shapes.reads(), 3, "asking again reads nothing");
    drop(guard);

    let (status, body) = plane.read("/models").expect("the list is published");
    assert_eq!(status, 200);
    let list: serde_json::Value = serde_json::from_str(&body).expect("a JSON list");
    let row = |key: &str| {
        list["models"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["key"] == key))
            .unwrap_or_else(|| panic!("the list has {key}: {body}"))
            .clone()
    };
    assert_eq!(row(KEY)["artifact_bytes"], split_bytes, "every shard");
    assert_eq!(row(FREETOKEN)["artifact_bytes"], DIRECTORY_BYTES as u64);
}

#[test]
fn an_artifact_replaced_between_the_two_locks_is_still_read_by_the_build() {
    let temp = TempDir::new("supervisor");
    let daemon = cold_catalog(&temp);
    let before = bytes_of(&daemon, &[SHARD_1, SHARD_2]);

    // Read ahead, as the publisher does with the lock released.
    daemon.kv_shape_reads().run();
    let warmed = daemon.kv_shapes.warmed();
    assert_eq!(warmed, 3);
    assert_eq!(daemon.kv_shapes.reads(), warmed);

    // A shard is replaced before the publisher takes the lock again: the memo holds a version
    // that is gone, so the build reads the artifact once, at the version it has now.
    fs::write(
        daemon.config.settings.model_dir.join(SPLIT).join(SHARD_2),
        Gguf::new().bytes(),
    )
    .expect("replace shard 2");
    let after = bytes_of(&daemon, &[SHARD_1, SHARD_2]);
    assert_ne!(before, after, "the replacement is another size");
    assert_eq!(
        super::model_rows::row_of(&daemon, KEY)["artifact_bytes"],
        after
    );
    assert_eq!(
        (daemon.kv_shapes.reads(), daemon.kv_shapes.warmed()),
        (warmed + 1, warmed),
        "the build read the replaced artifact on demand, and nothing else"
    );

    // And the next list, with the artifact in its new version, reads nothing.
    daemon.expire_availability_for_test();
    assert!(daemon.kv_shape_reads().files().is_empty());
}
