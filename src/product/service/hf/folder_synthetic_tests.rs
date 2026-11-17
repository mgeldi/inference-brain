//! A synthetic Edge0 model folder on a loopback hub, for the tests of the folder download: a few
//! small files the hub keeps in git (with their real bytes and their real git object ids), the
//! large ones it keeps in LFS (a size and a digest, no bytes: the plan never asks for them), the
//! picture reader a release of the folder holds (a member of it), and what lies beside the folder.
//! [`Synthetic::without_reader`] is a release of an older revision, which holds none. Every name
//! and byte is invented; nothing reaches the real hub.

#[cfg(unix)]
use super::fake_hub_tests::{FakeHub, Serving};
use super::git_blob::object_id;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The commit the synthetic listing names.
pub(super) const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// The repository of the synthetic folder.
pub(super) const REPO: &str = "Edge0/Edge0-Test-NVFP4";

/// The release a synthetic folder states in its `model.json`.
pub(super) const MODEL: &str = "edge0-145b-fp4";

/// The picture reader of a release: path and size, in bytes. A member of the folder, so that the
/// setup downloads it with the rest; the size is as small and arbitrary as the others.
pub(super) const READER: (&str, u64) = ("mmproj-BF16.gguf", 9_075);

/// The large files of a folder: path and size, in bytes. `latent_dense_q8.bin` is the default
/// projection of a launch; the sizes are small and arbitrary.
const LARGE: [(&str, u64); 10] = [
    ("experts.bin", 40_000),
    ("labels.bin", 98),
    ("dense.bin", 1_500),
    ("model-skeleton.gguf", 6_000),
    ("ple-fp8.gguf", 51_000),
    ("profile.bin", 196),
    ("mtp/dense.bin", 116),
    ("mtp/experts.bin", 707),
    ("mtp/draft_vocab.bin", 425),
    ("latent_dense_q8.bin", 3_743),
];

/// The small files of a folder, which the hub keeps in git: path and a line of their own words.
const SMALL: [(&str, &str); 5] = [
    ("index.txt", "layer 0 experts 512\nlayer 1 experts 512\n"),
    ("native_experts.txt", "native experts: 512\n"),
    ("mtp/dense.txt", "mtp dense: 1\n"),
    ("tokenizer/merges.txt", "#version: 0.2\nt h\nth e\n"),
    ("tokenizer/vocab.json", "{\"the\": 1, \"a\": 2}"),
];

/// What lies beside the folder in the repository: notes, a picture, a licence text, the start
/// script and the release's own notes. `true` is a file kept in LFS.
const BESIDE: [(&str, u64, bool); 7] = [
    (".gitattributes", 1_801, false),
    ("README.md", 40_727, false),
    ("start.sh", 1_058, false),
    ("release-scope.json", 2_534, false),
    ("assets/hero.png", 1_048_576, true),
    ("third-party/Qwen-LICENSE.txt", 3_235, false),
    ("LICENSE", 13_059, false),
];

/// A folder's `model.json` bytes, which name `name` as the model.
pub(super) fn model_json(name: &str) -> Vec<u8> {
    format!("{{\"model_name\": \"{name}\", \"layers\": 48}}").into_bytes()
}

/// The SHA-256 of `bytes`, in lowercase hex.
pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The digest the hub is made to publish for a large file: the SHA-256 of its path, so that no two
/// files share one and a test can state it again.
pub(super) fn published(path: &str) -> String {
    sha256_hex(format!("lfs:{path}").as_bytes())
}

/// One synthetic folder: the files the hub lists, and the bytes it serves for the small ones.
#[derive(Clone)]
pub(super) struct Synthetic {
    /// The small files by path, with their bytes: listed with the object id of exactly these.
    pub(super) git: Vec<(String, Vec<u8>)>,
    /// The large files by path, with their size.
    pub(super) lfs: Vec<(String, u64)>,
    /// The commit of the listing, when it names one.
    pub(super) sha: Option<String>,
    /// The licence the card states.
    pub(super) licence: Option<String>,
}

impl Synthetic {
    /// The NVFP4 release: `model.json` stating `model_name` and the files of a folder, no scales.
    pub(super) fn nvfp4(model_name: &str) -> Self {
        let mut git = vec![("model.json".to_owned(), model_json(model_name))];
        git.extend(
            SMALL
                .iter()
                .map(|(path, text)| ((*path).to_owned(), text.as_bytes().to_vec())),
        );
        Self {
            git,
            lfs: LARGE
                .iter()
                .chain([&READER])
                .map(|(path, size)| ((*path).to_owned(), *size))
                .collect(),
            sha: Some(COMMIT.to_owned()),
            licence: Some("other".to_owned()),
        }
    }

    /// The same release at an older revision: no picture reader among its files.
    pub(super) fn without_reader(mut self) -> Self {
        self.lfs.retain(|(path, _)| path != READER.0);
        self
    }

    /// The Q3_K release: the NVFP4 files and a scales file of each of `layers` layers.
    pub(super) fn q3k(layers: usize) -> Self {
        let mut folder = Self::nvfp4("edge0-145b-q3k");
        folder
            .lfs
            .extend((0..layers).map(|layer| (format!("scales/l{layer}.f32"), 7_168)));
        folder
    }

    /// The bytes of a small file.
    pub(super) fn bytes_of(&self, path: &str) -> &[u8] {
        &self
            .git
            .iter()
            .find(|(name, _)| name == path)
            .unwrap_or_else(|| panic!("{path} is a small file of the folder"))
            .1
    }

    /// Replaces the bytes the hub will serve for a small file (the listing keeps the old id).
    #[cfg(unix)]
    pub(super) fn serving(&self, path: &str, bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        self.git
            .iter()
            .map(|(name, body)| {
                let body = if name == path {
                    bytes.to_vec()
                } else {
                    body.clone()
                };
                (name.clone(), body)
            })
            .collect()
    }

    /// The bytes the hub serves: every small file as listed.
    #[cfg(unix)]
    pub(super) fn served(&self) -> Vec<(String, Vec<u8>)> {
        self.git.clone()
    }

    /// The paths of the folder's files, sorted: what the plan lists.
    pub(super) fn members(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .git
            .iter()
            .map(|(path, _)| path.clone())
            .chain(self.lfs.iter().map(|(path, _)| path.clone()))
            .collect();
        paths.sort();
        paths
    }

    /// The sum of the folder's files, in bytes.
    pub(super) fn bytes(&self) -> u64 {
        let git: u64 = self.git.iter().map(|(_, body)| body.len() as u64).sum();
        git + self.lfs.iter().map(|(_, size)| size).sum::<u64>()
    }

    /// The paths of what lies beside the folder, sorted: what the plan leaves out.
    pub(super) fn left_out(&self) -> Vec<String> {
        let mut paths: Vec<String> = BESIDE
            .iter()
            .map(|(path, _, _)| (*path).to_owned())
            .collect();
        paths.sort();
        paths
    }

    /// The `siblings` of the listing: a small file with its size and the object id of its bytes, a
    /// large one with its size and the SHA-256 the hub publishes.
    pub(super) fn siblings(&self) -> Vec<Value> {
        let small = self.git.iter().map(|(path, body)| {
            json!({ "rfilename": path, "size": body.len(), "blobId": object_id(body) })
        });
        let large = self.lfs.iter().map(|(path, size)| lfs_entry(path, *size));
        let beside = BESIDE.iter().map(|(path, size, lfs)| {
            if *lfs {
                lfs_entry(path, *size)
            } else {
                json!({ "rfilename": path, "size": size, "blobId": object_id(path.as_bytes()) })
            }
        });
        small.chain(large).chain(beside).collect()
    }

    /// The hub's answer for the repository: its commit, its licence and its files.
    pub(super) fn info(&self) -> Value {
        let mut info = json!({
            "id": REPO,
            "gated": false,
            "tags": ["gguf"],
            "cardData": { "license": self.licence, "license_name": "edge0-community-model-1.0" },
            "siblings": self.siblings(),
        });
        if let Some(sha) = &self.sha {
            info["sha"] = json!(sha);
        }
        info
    }

    /// A hub that lists this folder and serves `bytes` for the small files.
    #[cfg(unix)]
    pub(super) fn hub(&self, bytes: Vec<(String, Vec<u8>)>) -> FakeHub {
        FakeHub::start(vec![(REPO, self.info())], json!([]), Serving::ByPath(bytes))
    }
}

/// A file kept in LFS: its pointer's object id (which no check reads), its size and its digest.
fn lfs_entry(path: &str, size: u64) -> Value {
    json!({
        "rfilename": path, "size": size, "blobId": object_id(format!("pointer:{path}").as_bytes()),
        "lfs": { "sha256": published(path), "size": size, "pointerSize": 134 }
    })
}
