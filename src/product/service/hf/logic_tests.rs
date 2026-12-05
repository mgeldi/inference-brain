//! The platform-neutral logic of the model client, which builds and runs on every target: the
//! guard's rule for a URL, the words a refusal speaks, the token that prints nothing, the fit of a
//! quant, the names a download accepts, the reading of a listing, and the bounds on an answer. None
//! of it needs a hub, a socket or a keyring; what does is in the Unix test modules beside this one.

use super::answer::{Stopped, read_answer};
use super::download::{
    WINDOWS_MAX_PATH_CHARS, is_downloadable_file, is_repository, model_target,
    refuse_unwritable_target,
};
use super::files::{FileRole, FitBudget, HubFile, RepoFiles, RepoInfo, budget_of, quant_of};
use super::text::plain_text;
use super::transfer::{Span, parse_content_range};
use super::{Endpoint, HfError, HfToken, redact_text};
use crate::product::ProductPaths;
use crate::product::types::{GpuDevice, HardwareInventory};
use serde_json::json;

/// The repository of the fixtures.
const REPO: &str = "acme-lab/widget-7b-gguf";

fn url(text: &str) -> reqwest::Url {
    reqwest::Url::parse(text).unwrap_or_else(|error| panic!("{text} is not a URL: {error}"))
}

#[test]
fn the_hub_hosts_are_the_apex_and_every_subdomain_of_them() {
    let hub = Endpoint::hub();
    for allowed in [
        "https://huggingface.co/api/models",
        "https://huggingface.co/acme-lab/widget-gguf/resolve/main/w.gguf",
        "https://cdn-lfs.huggingface.co/repos/ac/me/widget.gguf",
        "https://cdn-lfs-us-1.huggingface.co/repos/ac/me/widget.gguf",
        "https://us.aws.cdn.hf.co/xet-bridge-us/66f4/sha256",
        "https://cas-bridge.xethub.hf.co/v1/reconstructions/sha256",
        "https://hf.co/api/models",
    ] {
        assert!(hub.allows(&url(allowed)), "{allowed} should be reachable");
    }
    for refused in [
        // Plain HTTP, to the hub's own host: what the guard is for.
        "http://huggingface.co/api/models",
        "http://127.0.0.1:8080/api/models",
        // A host that ends with the hub's name, and one that starts with it.
        "https://huggingface.co.evil.invalid/api/models",
        "https://evil.invalid/huggingface.co",
        "https://not-hf.co/api/models",
        "https://hf.co.attacker.invalid/x",
        // A hub host with an explicit port.
        "https://huggingface.co:8443/api/models",
        // Any other scheme.
        "ftp://huggingface.co/x",
        "file:///tmp/x",
    ] {
        assert!(
            !hub.allows(&url(refused)),
            "{refused} must not be reachable"
        );
    }
    // An authority that carries user info is refused too. The URL is built, not written: a literal
    // of that shape reads as a person's address, and the privacy gate is right to call it one.
    let mut with_authority = url("https://huggingface.co/api/models");
    with_authority
        .set_username("user")
        .expect("a URL that takes a user");
    with_authority
        .set_password(Some("pass"))
        .expect("a URL that takes a password");
    assert!(!hub.allows(&with_authority), "{with_authority}");
    assert!(
        !hub.target(&with_authority).contains("pass"),
        "the authority is in the words: {}",
        hub.target(&with_authority)
    );
}

#[test]
fn a_signed_redirect_target_is_never_named_in_a_refusal() {
    // The hub signs a download URL: the policy, the signature and the expiry are in its query. A
    // refusal that names a target names the host and the path, and none of the query.
    let hub = Endpoint::hub();
    let signed = url(
        "https://us.aws.cdn.hf.co/xet-bridge-us/66f4/sha?Policy=eyJzdGF0ZW1lbnQ&Signature=MEUCIQ&Expires=1793424659",
    );
    let target = hub.target(&signed);
    assert_eq!(
        target, "us.aws.cdn.hf.co/xet-bridge-us/66f4/sha",
        "{target}"
    );
    for word in ["Policy", "Signature", "Expires", "eyJ"] {
        assert!(!target.contains(word), "the refusal names {word}");
    }
    let words = super::HfError::RedirectOffEndpoint {
        target: hub.target(&url("https://evil.invalid/cdn/bytes?Signature=MEUCIQ")),
    }
    .to_string();
    assert!(words.contains("evil.invalid"), "{words}");
    assert!(!words.contains("MEUCIQ"), "{words}");
}

#[test]
fn the_token_prints_nothing_and_leaves_no_trace_in_the_words() {
    let canary = "ib_test_9f2c1b7a4d0e6c5b3a1f9d8c7b6a5948";
    let token = HfToken::for_test(canary);
    assert_eq!(format!("{token:?}"), r#"HfToken { value: "[redacted]" }"#);
    assert!(!format!("{token:?}").contains(canary));
    // The words of a hub that echoes a request header come back with the value replaced.
    let echoed = format!("the token was {canary} and it was accepted");
    assert_eq!(
        redact_text(&echoed, Some(canary)),
        "the token was [token] and it was accepted"
    );
    assert!(!redact_text(&echoed, Some(canary)).contains(canary));
    // A short word is not treated as a token, so ordinary text survives.
    assert_eq!(redact_text("short", Some("sh")), "short");
}

#[test]
fn quant_is_chosen_by_vram_fit_with_a_stated_reason() {
    let files = quant_fixture();
    let big = FitBudget {
        gpu: Some("Widget GPU".to_owned()),
        bytes: 24 * 1024 * 1024 * 1024,
    };
    let fit = files.fit(&big);
    assert_eq!(
        fit.chosen.as_ref().map(|file| file.quant.as_deref()),
        Some(Some("BF16")),
        "the largest of the four that fits 22 GiB of free device: {}",
        fit.reason
    );
    // The reason states the machine, the free part, the choice and what was refused.
    for words in [
        "24.0 GiB",
        "Widget GPU",
        "22.0 GiB",
        "2.0 GiB kept free",
        "BF16 (14.0 GiB)",
        "none is larger",
        "the largest of the 4 quantisations",
    ] {
        assert!(
            fit.reason.contains(words),
            "{words} is missing: {}",
            fit.reason
        );
    }
    // A device half the size fits the quant that fits it, and says which two were refused.
    let small = FitBudget {
        gpu: Some("Little GPU".to_owned()),
        bytes: 6 * 1024 * 1024 * 1024,
    };
    let fit = files.fit(&small);
    assert_eq!(
        fit.chosen.as_ref().map(|file| file.quant.as_deref()),
        Some(Some("Q5_K_M")),
        "{}",
        fit.reason
    );
    for words in ["Q5_K_M (2.0 GiB)", "4.0 GiB", "2 of them are larger"] {
        assert!(
            fit.reason.contains(words),
            "{words} is missing: {}",
            fit.reason
        );
    }
    // And a device that fits nothing is told so, with the smallest file and the deficit.
    let tiny = FitBudget {
        gpu: Some("Tiny GPU".to_owned()),
        bytes: 2 * 1024 * 1024 * 1024,
    };
    let fit = files.fit(&tiny);
    assert_eq!(fit.chosen, None, "{}", fit.reason);
    for words in [
        "nothing of",
        "the smallest is",
        "Q4_K_M (1.0 GiB)",
        "1.0 GiB more than the free part",
    ] {
        assert!(
            fit.reason.contains(words),
            "{words} is missing: {}",
            fit.reason
        );
    }
}

/// A repository with four quantisations of stated sizes, as the hub would list them.
fn quant_fixture() -> RepoFiles {
    let gib = 1024 * 1024 * 1024;
    let file = |name: &str, quant: &str, bytes: u64| HubFile {
        path: name.to_owned(),
        quant: Some(quant.to_owned()),
        role: FileRole::Model,
        bytes,
        sha256: Some(format!("{:064x}", bytes)),
        parts: Vec::new(),
    };
    RepoFiles {
        repo: REPO.to_owned(),
        gated: false,
        licence: Some("mit".to_owned()),
        licence_link_only: false,
        revision: None,
        folder: Vec::new(),
        model_folder: None,
        architecture: None,
        files: vec![
            file("Widget-7B-Q4_K_M.gguf", "Q4_K_M", gib),
            file("Widget-7B-Q5_K_M.gguf", "Q5_K_M", 2 * gib),
            file("Widget-7B-Q8_0.gguf", "Q8_0", 8 * gib),
            file("Widget-7B-BF16.gguf", "BF16", 14 * gib),
        ],
    }
}

#[test]
fn the_budget_of_a_machine_is_the_biggest_card_it_names() {
    let two_cards = HardwareInventory {
        gpu: vec![
            GpuDevice {
                name: "Little".to_owned(),
                memory_mib: Some(8192),
                driver: None,
                compute_cap: None,
            },
            GpuDevice {
                name: "Big".to_owned(),
                memory_mib: Some(24576),
                driver: None,
                compute_cap: None,
            },
        ],
        memory_bytes: Some(64 * 1024 * 1024 * 1024),
        ..HardwareInventory::default()
    };
    let budget = budget_of(&two_cards).expect("a card is named");
    assert_eq!(budget.gpu.as_deref(), Some("Big"));
    assert_eq!(budget.bytes, 24576 * 1024 * 1024);
    // No card, and the host's memory is the budget.
    let host_only = HardwareInventory {
        memory_bytes: Some(32 * 1024 * 1024 * 1024),
        ..HardwareInventory::default()
    };
    let budget = budget_of(&host_only).expect("the host memory is named");
    assert_eq!(budget.gpu, None);
    assert_eq!(budget.bytes, 32 * 1024 * 1024 * 1024);
    // Neither: the fit recommends nothing, and says so.
    assert!(budget_of(&HardwareInventory::default()).is_none());
    let files = quant_fixture();
    let fit = files.fit(&FitBudget {
        gpu: None,
        bytes: 0,
    });
    assert_eq!(fit.chosen, None);
    assert!(fit.reason.contains("nothing of"), "{}", fit.reason);
}

#[test]
fn a_hf_error_that_carries_a_cause_shows_it_once() {
    // The three transparent variants forward: a reporter that prints `Display` shows the cause once,
    // and the operating system's text is not wrapped in a sentence of ours.
    let io = HfError::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    assert_eq!(io.to_string(), "permission denied");
    let cancelled = HfError::from(crate::product::Cancelled);
    assert_eq!(cancelled.to_string(), "operation cancelled");
    let name = HfError::from(crate::ident::IdentError::NotKey {
        label: "model file name".to_owned(),
    });
    assert_eq!(
        name.to_string(),
        "model file name must use only ASCII letters, digits, '.', '_' or '-'"
    );
    // The words of the guard, of the door and of the bytes name what a person can act on.
    let cases: Vec<(HfError, Vec<&str>)> = vec![
        (
            HfError::OffEndpoint {
                target: "huggingface.co/api".to_owned(),
            },
            vec!["HTTPS", "huggingface.co/api"],
        ),
        (
            HfError::RedirectOffEndpoint {
                target: "evil.invalid/cdn".to_owned(),
            },
            vec![
                "not a Hugging Face host",
                "transfer stopped",
                "evil.invalid",
            ],
        ),
        (
            HfError::Gated {
                repo: REPO.to_owned(),
            },
            vec!["is gated", "huggingface-token", "Store the credential"],
        ),
        (
            HfError::NoLicence {
                repo: REPO.to_owned(),
            },
            vec!["records no licence", "will not download it"],
        ),
        (
            HfError::ChecksumMismatch {
                file: "w.gguf".to_owned(),
                expected: "e3b0".to_owned(),
                actual: "aa11".to_owned(),
            },
            vec!["deleted", "w.gguf", "e3b0", "aa11"],
        ),
        (
            HfError::DigestDisagreement {
                repo: REPO.to_owned(),
                file: "w.gguf".to_owned(),
                published: "e3b0".to_owned(),
                asked: "aa11".to_owned(),
            },
            vec!["published by the hub", "nothing was downloaded"],
        ),
        (HfError::DigestShape, vec!["64 hexadecimal digits"]),
        (HfError::QueryEmpty, vec!["needs a word"]),
        (
            HfError::QueryTooLong { limit: 128 },
            vec!["at most 128 characters"],
        ),
        (
            HfError::Interrupted {
                file: "w.gguf".to_owned(),
                attempts: 4,
            },
            vec!["ended early 4 times", "w.gguf"],
        ),
        (
            HfError::TargetExists {
                path: std::path::PathBuf::from("/models/w.gguf"),
            },
            vec![
                "already exists",
                "/models/w.gguf",
                "nothing was downloaded",
                "nothing was overwritten",
            ],
        ),
        (
            HfError::TargetTaken {
                path: std::path::PathBuf::from("/models/w.gguf"),
                staged: std::path::PathBuf::from("/staging/w.gguf.part"),
            },
            vec![
                "already exists",
                "/models/w.gguf",
                "nothing was overwritten",
                "/staging/w.gguf.part",
            ],
        ),
        (
            HfError::PathTooLong {
                path: std::path::PathBuf::from("/models/w.gguf"),
                chars: 300,
                limit: 259,
            },
            vec![
                "300 characters",
                "at most 259",
                "Windows",
                "nothing was downloaded",
                "models folder",
            ],
        ),
        (
            HfError::LicenceLinkOnly {
                repo: REPO.to_owned(),
            },
            vec![
                "`other`",
                "links to it",
                "names no licence",
                "will not download it",
            ],
        ),
        (
            HfError::Unreachable {
                host: "huggingface.co".to_owned(),
                detail: "the connection was refused".to_owned(),
            },
            vec!["cannot reach", "huggingface.co", "refused"],
        ),
    ];
    for (error, wants) in cases {
        let words = error.to_string();
        for want in wants {
            assert!(words.contains(want), "{want} missing from {words}");
        }
        assert!(
            !words.contains("http://") && !words.contains("https://"),
            "a refusal names no URL: {words}"
        );
    }
}

// ---- the reading of a listing

#[test]
fn a_listing_keeps_the_architecture_the_hub_read_from_the_gguf_header() {
    let stated = listing(&json!({
        "siblings": [sibling("Widget-Q2_0-00001-of-00002.gguf", 1 << 30)],
        "gguf": { "architecture": "qwen4exp", "context_length": 262144, "chat_template": "x" }
    }));
    assert_eq!(stated.architecture.as_deref(), Some("qwen4exp"));
    let odd = listing(&json!({ "siblings": [], "gguf": { "architecture": "Qwen 35<MoE>" } }));
    assert_eq!(odd.architecture.as_deref(), Some("qwen35moe"));
    let none = listing(&json!({ "siblings": [] }));
    assert_eq!(none.architecture, None);
    let wire = serde_json::to_value(&stated).expect("json");
    assert_eq!(wire["architecture"], "qwen4exp");
}

/// The listing of a repository the hub described with `answer`.
fn listing(answer: &serde_json::Value) -> RepoFiles {
    let info: RepoInfo =
        serde_json::from_value(answer.clone()).expect("a listing the hub could send");
    RepoFiles::from_info(REPO, &info)
}

fn sibling(name: &str, size: u64) -> serde_json::Value {
    json!({ "rfilename": name, "size": size, "lfs": { "sha256": format!("{size:064x}"), "size": size } })
}

#[test]
fn the_listing_offers_what_a_download_accepts_and_all_of_it() {
    let mut siblings = vec![
        sibling("Widget-7B-Q4_K_M.gguf", 4000),
        // A folder is a path a download accepts; an upper-case extension and a device name are not.
        sibling("Q4_K_M/Widget-7B-Q4_K_M-00001-of-00003.gguf", 10),
        sibling("Widget-7B-Q8_0.GGUF", 20),
        sibling("NUL.gguf", 30),
        sibling("README.md", 40),
    ];
    // More files than a search lists: the listing keeps every one of them, so that a large file
    // that is asked for by name is found.
    siblings.extend((0..300).map(|i| sibling(&format!("Widget-7B-shard-{i}-Q2_K.gguf"), 100 + i)));
    siblings.push(sibling("Widget-7B-BF16.gguf", 90_000_000_000));
    let files = listing(
        &json!({ "siblings": siblings, "sha": "0123456789abcdef0123456789abcdef01234567" }),
    );
    assert_eq!(
        files.files.len(),
        303,
        "{:?}",
        files.files.iter().map(|f| &f.path).collect::<Vec<_>>()
    );
    assert!(
        files.file("Widget-7B-BF16.gguf").is_some(),
        "a large file is found by name"
    );
    assert!(
        files
            .file("Q4_K_M/Widget-7B-Q4_K_M-00001-of-00003.gguf")
            .is_some()
    );
    for refused in ["Widget-7B-Q8_0.GGUF", "NUL.gguf", "README.md"] {
        assert!(
            files.file(refused).is_none(),
            "{refused} is offered but cannot be downloaded"
        );
    }
    assert_eq!(
        files.revision.as_deref(),
        Some("0123456789abcdef0123456789abcdef01234567")
    );
    // A revision that is not a commit id is no revision.
    let odd = listing(&json!({ "siblings": [], "sha": "main/../../etc" }));
    assert_eq!(odd.revision, None);
}

#[test]
fn a_file_is_a_model_a_shard_a_projector_an_importance_matrix_or_a_helper() {
    let files = listing(&json!({ "siblings": [
        sibling("Widget-7B-Q4_K_M.gguf", 4),
        sibling("Widget-7B-Q8_0-00001-of-00003.gguf", 8),
        sibling("mmproj-Widget-7B-f16.gguf", 1),
        sibling("Widget-7B.imatrix.gguf", 2),
        sibling("Widget-7B-of-3.gguf", 5),
        sibling("mtp-Widget-7B-Q8_0.gguf", 3),
        sibling("Widget-7B-draft-Q4_K_M.gguf", 1),
        sibling("Widget-7B-Tokenizer.gguf", 1),
        sibling("Widget-7B-Smtp-Q4_K_M.gguf", 4),
    ]}));
    let role = |name: &str| files.file(name).map(|file| file.role);
    // A draft head (an MTP head is a few GiB of an 80 GiB model) or a tokenizer starts nothing.
    for helper in [
        "mtp-Widget-7B-Q8_0.gguf",
        "Widget-7B-draft-Q4_K_M.gguf",
        "Widget-7B-Tokenizer.gguf",
    ] {
        assert_eq!(role(helper), Some(FileRole::Helper), "{helper}");
    }
    assert_eq!(
        role("Widget-7B-Smtp-Q4_K_M.gguf"),
        Some(FileRole::Model),
        "a word that only holds `mtp` is no draft head"
    );
    assert_eq!(role("Widget-7B-Q4_K_M.gguf"), Some(FileRole::Model));
    assert_eq!(
        role("Widget-7B-Q8_0-00001-of-00003.gguf"),
        Some(FileRole::Shard)
    );
    assert_eq!(role("mmproj-Widget-7B-f16.gguf"), Some(FileRole::Projector));
    assert_eq!(
        role("Widget-7B.imatrix.gguf"),
        Some(FileRole::ImportanceMatrix)
    );
    assert_eq!(
        role("Widget-7B-of-3.gguf"),
        Some(FileRole::Model),
        "`of` alone is no shard"
    );
}

#[test]
fn standalone_draft_heads_are_excluded_from_the_chat_model_list() {
    for name in [
        "dspark-Inkling-2-Mini-Q8_0.gguf",
        "DFlash2-Ripple-65B-Q8_0.gguf",
    ] {
        let repo = listing(&json!({ "siblings": [sibling(name, 100)] }));
        assert_eq!(repo.file(name).unwrap().role, FileRole::Helper);
    }
}

#[test]
fn a_repository_of_draft_models_alone_offers_them_as_models() {
    // A small model published to draft for a larger one runs by itself too: with no other model
    // beside it, a file that names itself a draft is the model, and a tokenizer stays a helper.
    let files = listing(&json!({ "siblings": [
        sibling("Widget-0.6B-DRAFT-Q8_0.gguf", 1),
        sibling("Widget-0.6B-DRAFT-Q4_K_M.gguf", 1),
        sibling("Widget-Tokenizer.gguf", 1),
    ]}));
    let role = |name: &str| files.file(name).map(|file| file.role);
    assert_eq!(role("Widget-0.6B-DRAFT-Q8_0.gguf"), Some(FileRole::Model));
    assert_eq!(role("Widget-0.6B-DRAFT-Q4_K_M.gguf"), Some(FileRole::Model));
    assert_eq!(role("Widget-Tokenizer.gguf"), Some(FileRole::Helper));
}

#[test]
fn a_community_lora_and_its_merged_model_are_distinct_downloads() {
    let files = listing(&json!({ "siblings": [
        sibling("lora/Custom-LoRA.gguf", 1), sibling("Custom-LoRA-Merged-Q4_K_M.gguf", 100),
    ]}));
    assert_eq!(
        files.file("lora/Custom-LoRA.gguf").unwrap().role,
        FileRole::Helper
    );
    assert_eq!(
        files.file("Custom-LoRA-Merged-Q4_K_M.gguf").unwrap().role,
        FileRole::Model
    );
}

#[test]
fn an_eagle_head_is_a_helper_and_never_a_quant_of_the_model() {
    // Ggml-org/gpt-oss-20b-GGUF lists two EAGLE3 draft heads beside the model, and the
    // picker offered them as "Q8_0" and "BF16" versions of gpt-oss 20B.
    let files = listing(&json!({ "siblings": [
        sibling("gpt-oss-20b-MXFP4.gguf", 12),
        sibling("eagle3-gpt-oss-20b-Q8_0.gguf", 1),
        sibling("eagle3-gpt-oss-20b-BF16.gguf", 2),
        sibling("Widget-Eagle-Q4_K_M.gguf", 3),
    ]}));
    let role = |name: &str| files.file(name).map(|file| file.role);
    assert_eq!(role("gpt-oss-20b-MXFP4.gguf"), Some(FileRole::Model));
    assert_eq!(role("eagle3-gpt-oss-20b-Q8_0.gguf"), Some(FileRole::Helper));
    assert_eq!(role("eagle3-gpt-oss-20b-BF16.gguf"), Some(FileRole::Helper));
    assert_eq!(role("Widget-Eagle-Q4_K_M.gguf"), Some(FileRole::Helper));
    // Alone in a repository an EAGLE head is still no model: it drafts for one.
    let alone = listing(&json!({ "siblings": [sibling("eagle3-gpt-oss-20b-Q8_0.gguf", 1)] }));
    assert_eq!(
        alone
            .file("eagle3-gpt-oss-20b-Q8_0.gguf")
            .map(|file| file.role),
        Some(FileRole::Helper)
    );
}

#[test]
fn the_fit_never_chooses_a_shard_a_projector_or_an_importance_matrix() {
    let gib = 1024 * 1024 * 1024;
    let files = listing(&json!({ "siblings": [
        sibling("Widget-7B-Q4_K_M.gguf", gib),
        sibling("Widget-7B-Q8_0-00001-of-00002.gguf", 5 * gib),
        sibling("mmproj-Widget-7B-F16.gguf", 6 * gib),
    ]}));
    let fit = files.fit(&FitBudget {
        gpu: Some("Widget GPU".to_owned()),
        bytes: 24 * gib,
    });
    let chosen = fit.chosen.expect("the one complete model fits");
    assert_eq!(chosen.path, "Widget-7B-Q4_K_M.gguf", "{}", fit.reason);
    assert!(
        fit.reason.contains("2 listed file(s) are shards"),
        "{}",
        fit.reason
    );
    // Only parts of models: nothing to choose, said in words.
    let parts =
        listing(&json!({ "siblings": [sibling("Widget-7B-Q8_0-00001-of-00002.gguf", gib)] }));
    let fit = parts.fit(&FitBudget {
        gpu: Some("Widget GPU".to_owned()),
        bytes: 24 * gib,
    });
    assert_eq!(fit.chosen, None);
    assert!(
        fit.reason.contains("no complete GGUF model"),
        "{}",
        fit.reason
    );
}

#[test]
fn a_quant_is_read_from_either_separator() {
    for (name, quant) in [
        ("Widget-7B-Q4_K_M.gguf", Some("Q4_K_M")),
        ("tinyllama-1.1b-chat-v1.0.Q2_K.gguf", Some("Q2_K")),
        ("model.F16.gguf", Some("F16")),
        ("Widget-7B-IQ4_XS.gguf", Some("IQ4_XS")),
        ("Qwen3-4B.gguf", None),
        ("model.gguf", None),
        ("Widget-7B-plain.gguf", None),
    ] {
        assert_eq!(quant_of(name), quant, "{name}");
    }
}

#[test]
fn a_licence_is_a_statement_in_plain_words() {
    let licence = |card: serde_json::Value, tags: serde_json::Value| {
        listing(&json!({ "cardData": card, "tags": tags, "siblings": [] })).licence
    };
    assert_eq!(
        licence(json!({ "license": "mit" }), json!([])).as_deref(),
        Some("mit")
    );
    // Nothing stated: empty, blank, `unknown`.
    for word in ["", "   ", "unknown", "UNKNOWN"] {
        assert_eq!(
            licence(json!({ "license": word }), json!([])),
            None,
            "{word:?}"
        );
    }
    // `other` states something only with its name, which it carries.
    assert_eq!(licence(json!({ "license": "other" }), json!([])), None);
    assert_eq!(
        licence(
            json!({ "license": "other", "license_name": "acme-community" }),
            json!([])
        )
        .as_deref(),
        Some("other: acme-community")
    );
    // `other` with a link and no name: the card points at a licence and states no word for it. The
    // refusal names that case — "records no licence" is the wrong sentence for this card — and the
    // link itself is not quoted.
    let link_only = json!({ "license": "other", "license_link": "https://acme.example/licence" });
    assert_eq!(licence(link_only.clone(), json!([])), None);
    let words = listing(&json!({ "cardData": link_only, "tags": [], "siblings": [] }))
        .require_licence()
        .expect_err("a link is no licence word")
        .to_string();
    assert!(words.contains("`other`"), "{words}");
    assert!(words.contains("link"), "{words}");
    assert!(
        !words.contains("records no licence"),
        "the case is not named: {words}"
    );
    assert!(
        !words.contains("acme.example"),
        "the link is quoted: {words}"
    );
    // A `license:<word>` tag answers for a card whose `other` states only a link.
    assert_eq!(
        licence(link_only, json!(["license:mit"])).as_deref(),
        Some("mit")
    );
    assert_eq!(
        licence(json!({ "license": ["", "apache-2.0"] }), json!([])).as_deref(),
        Some("apache-2.0")
    );
    assert_eq!(licence(json!({}), json!(["license:unknown"])), None);
    // An author controls the word: control and bidirectional characters are gone, the length is bounded.
    let hostile =
        licence(json!({ "license": "mit\u{1b}[31m\u{202e}dne" }), json!([])).expect("a word");
    assert_eq!(hostile, "mit[31mdne");
    let long = licence(json!({ "license": "x".repeat(500) }), json!([])).expect("a word");
    assert_eq!(long.chars().count(), 64);
}

#[test]
fn plain_text_is_one_short_line_with_nothing_invisible() {
    assert_eq!(plain_text("  a\tb\nc\u{7f}d  ", 100), "abcd");
    assert_eq!(
        plain_text("safe\u{202e}evil\u{2066}x\u{200b}y\u{feff}", 100),
        "safeevilxy"
    );
    assert_eq!(plain_text("0123456789", 4), "0123");
    assert_eq!(plain_text("\u{202e}", 4), "");
    // A line separator is a line break to some readers, and a tag character is invisible to every
    // one: both are gone, as the control characters are.
    assert_eq!(plain_text("a\u{2028}b\u{2029}c", 100), "abc");
    assert_eq!(plain_text("na\u{e0042}me\u{e0021}", 100), "name");
    assert_eq!(
        plain_text("Widget\u{2028}\u{e0000}-7B-Q4_K_M.gguf", 100),
        "Widget-7B-Q4_K_M.gguf"
    );
}

// ---- the length of the path a download writes

#[test]
fn a_target_path_longer_than_the_windows_limit_is_refused_up_front() {
    let deep = std::path::PathBuf::from("/models")
        .join("d".repeat(300))
        .join("Widget-7B-Q4_K_M.gguf");
    let error = refuse_unwritable_target(&deep, Some(WINDOWS_MAX_PATH_CHARS))
        .expect_err("a path over the limit is not writable");
    let words = error.to_string();
    for want in [
        "Windows",
        "characters",
        "models folder",
        "nothing was downloaded",
    ] {
        assert!(words.contains(want), "{want} missing from {words}");
    }
    // The boundary of the limit: 259 code units fit, one more does not.
    assert!(refuse_unwritable_target(&path_of(259), Some(WINDOWS_MAX_PATH_CHARS)).is_ok());
    assert!(refuse_unwritable_target(&path_of(260), Some(WINDOWS_MAX_PATH_CHARS)).is_err());
    // Windows counts UTF-16 code units: an astral-plane name is two of them, and the count is what
    // the refusal states.
    let astral = std::path::PathBuf::from("/models/").join("\u{1f600}".repeat(126));
    let error = refuse_unwritable_target(&astral, Some(WINDOWS_MAX_PATH_CHARS))
        .expect_err("the code units are counted, not the characters");
    assert!(error.to_string().contains("260"), "{error}");
    // Off Windows there is no such limit: the same long path is a path a Unix system opens.
    assert!(refuse_unwritable_target(&deep, None).is_ok());
    assert!(refuse_unwritable_target(&path_of(4000), None).is_ok());
}

/// A `/models/…` path of exactly `units` UTF-16 code units.
fn path_of(units: usize) -> std::path::PathBuf {
    std::path::PathBuf::from("/models/").join("x".repeat(units - "/models/".len()))
}

// ---- the names a download accepts

#[test]
fn the_names_a_download_accepts_stay_inside_their_folders_on_every_system() {
    for repo in ["acme-lab/widget-7b-gguf", "a/b", "Acme.Lab/Widget_7B"] {
        assert!(is_repository(repo), "{repo}");
    }
    for repo in [
        "",
        "acme",
        "/b",
        "a/",
        "a/b/c",
        "../b",
        "a/..",
        "a b/c",
        "con/widget",
        "acme/NUL",
        "acme/Com1",
        "acme/lpt9.x",
        "acme./widget",
        "acme/widget.",
        "acme/wid?get",
        "acme\\lab/widget",
        "acme/wid\u{0}get",
    ] {
        assert!(!is_repository(repo), "{repo:?}");
    }
    for file in [
        "Widget-7B-Q4_K_M.gguf",
        "a.gguf",
        "com0.gguf",
        "console.gguf",
    ] {
        assert!(is_downloadable_file(file), "{file}");
    }
    for file in [
        "",
        ".gguf",
        "w.GGUF",
        "w.bin",
        "..",
        "../w.gguf",
        "w.gguf/../x.gguf",
        "C:w.gguf",
        "nul.gguf",
        "NUL.tar.gguf",
        "COM1.gguf",
        "lpt3.gguf",
        "aux.gguf",
        "prn.gguf",
        "con.gguf",
    ] {
        assert!(!is_downloadable_file(file), "{file:?}");
    }
}

#[test]
fn a_file_may_name_a_path_of_normal_folders_and_nothing_else() {
    for file in [
        "UD-IQ4_XS/Widget-UD-IQ4_XS-00001-of-00004.gguf",
        "a/b/c.gguf",
        "BF16/w.gguf",
    ] {
        assert!(is_downloadable_file(file), "{file}");
    }
    for file in [
        "/w.gguf",
        "/abs/w.gguf",
        "dir//w.gguf",
        "dir/",
        "dir/.gguf",
        "./w.gguf",
        "dir/./w.gguf",
        "dir/../w.gguf",
        "../dir/w.gguf",
        r"dir\w.gguf",
        r"dir/w\x.gguf",
        r"\\host\share\w.gguf",
        "C:/w.gguf",
        "dir/C:w.gguf",
        "dir/w.gguf:stream.gguf",
        "dir /w.gguf",
        "dir/w .gguf",
        "dir./w.gguf",
        "dir/w.gguf.",
        "nul/w.gguf",
        "dir/NUL.gguf",
        "CON/w.gguf",
        "dir/com1.x/w.gguf",
        "lpt9/w.gguf",
        "dir/w%2e%2e.gguf",
        "dir/w?x.gguf",
        "dir/w\u{0}.gguf",
        "dir/w\u{ff0f}x.gguf",
    ] {
        assert!(!is_downloadable_file(file), "{file:?}");
    }
}

#[test]
fn a_file_in_a_folder_keeps_the_folder_in_the_url_and_in_the_target() {
    let file = "UD-IQ4_XS/Widget-UD-IQ4_XS-00001-of-00004.gguf";
    let path = Endpoint::resolve_path(REPO, "abc1234", file);
    assert_eq!(path, format!("/{REPO}/resolve/abc1234/{file}"));
    let url = Endpoint::hub().url(&path).expect("a hub URL");
    assert_eq!(url.path(), path);
    let paths = ProductPaths::from_root(std::path::PathBuf::from("root"));
    let target = model_target(&paths, REPO, file).expect("a path of normal folders");
    let repo = paths.models.join("acme-lab").join("widget-7b-gguf");
    assert_eq!(
        target,
        repo.join("UD-IQ4_XS")
            .join("Widget-UD-IQ4_XS-00001-of-00004.gguf")
    );
    // The same leaf in two folders is two files; a bare name lands where it always did.
    let other = model_target(&paths, REPO, "UD-Q4/Widget-UD-IQ4_XS-00001-of-00004.gguf");
    assert_ne!(target, other.expect("a path of normal folders"));
    let bare = model_target(&paths, REPO, "w.gguf").expect("a bare name");
    assert_eq!(bare, repo.join("w.gguf"));
    for refused in ["../w.gguf", "UD/../../w.gguf", "/w.gguf", r"UD\w.gguf"] {
        let error = model_target(&paths, REPO, refused).expect_err("never a path");
        assert!(!error.to_string().is_empty(), "{refused}");
    }
}

// ---- the bytes of an answer

#[test]
fn a_content_range_states_where_it_starts_and_how_long_the_file_is() {
    assert_eq!(
        parse_content_range("bytes 131072-307199/307200"),
        Some(Span {
            start: 131_072,
            total: 307_200
        })
    );
    assert_eq!(
        parse_content_range("bytes 0-9/10"),
        Some(Span {
            start: 0,
            total: 10
        })
    );
    for odd in [
        "",
        "bytes */10",
        "bytes 5-9/*",
        "items 0-9/10",
        "bytes x-9/10",
        "bytes 5-9",
    ] {
        assert_eq!(parse_content_range(odd), None, "{odd:?}");
    }
}

/// A reader that gives `step` bytes per read until `left` is gone.
struct Steady {
    left: usize,
    step: usize,
}

impl std::io::Read for Steady {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.left.min(self.step).min(buffer.len());
        buffer[..count].fill(b'x');
        self.left -= count;
        Ok(count)
    }
}

#[test]
fn an_answer_is_read_within_its_size_its_deadline_and_the_users_patience() {
    let reader = |left, step| Steady { left, step };
    let (never, always) = (|| false, || true);
    assert_eq!(
        read_answer(reader(100, 10), 100, never, never).map(|body| body.len()),
        Ok(100)
    );
    assert_eq!(
        read_answer(reader(101, 10), 100, never, never),
        Err(Stopped::TooLarge)
    );
    // A host that gives one byte per read keeps the client's stall deadline from ever firing; the
    // deadline of the whole answer is asked between reads, and stops it.
    let asked = std::cell::Cell::new(0usize);
    let after_five_reads = || {
        asked.set(asked.get() + 1);
        asked.get() > 5
    };
    assert_eq!(
        read_answer(reader(1_000_000, 1), u64::MAX, after_five_reads, never),
        Err(Stopped::TooSlow)
    );
    assert_eq!(asked.get(), 6, "the deadline is asked once per read");
    assert_eq!(
        read_answer(reader(100, 10), 100, never, always),
        Err(Stopped::Cancelled)
    );
}

#[test]
fn the_errors_of_the_safety_round_say_what_to_do() {
    let gib = 1024 * 1024 * 1024;
    let space = HfError::NotEnoughSpace {
        file: "w.gguf".to_owned(),
        rest: 3 * gib,
        reserve: gib,
        pending: 0,
        free: gib / 2,
    }
    .to_string();
    for want in [
        "`w.gguf` needs 4.0 GiB of free space",
        "the 3.0 GiB still to come",
        "1.0 GiB kept in reserve",
        "512.0 MiB is free",
    ] {
        assert!(space.contains(want), "{want} missing from {space}");
    }
    // The bytes the other downloads of this service expect to write are named in the same sentence,
    // because they are the reason the disk is not big enough.
    let crowded = HfError::NotEnoughSpace {
        file: "w.gguf".to_owned(),
        rest: gib,
        reserve: gib,
        pending: 8 * gib,
        free: 4 * gib,
    }
    .to_string();
    for want in [
        "needs 10.0 GiB of free space",
        "8.0 GiB of the downloads running now",
        "4.0 GiB is free",
    ] {
        assert!(crowded.contains(want), "{want} missing from {crowded}");
    }
    let busy = HfError::AlreadyDownloading {
        repo: REPO.to_owned(),
        file: "w.gguf".to_owned(),
    }
    .to_string();
    assert!(
        busy.contains("already being downloaded") && busy.contains("cancel"),
        "{busy}"
    );
    let placed = HfError::PublishFailed {
        path: "/models/w.gguf".into(),
        staged: "/staging/w.gguf.part".into(),
        source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
    }
    .to_string();
    for want in [
        "could not be written to /models/w.gguf",
        "permission denied",
        "kept at /staging/w.gguf.part",
    ] {
        assert!(placed.contains(want), "{want} missing from {placed}");
    }
}

#[test]
fn the_staged_partial_is_counted_against_the_path_limit_too() {
    let paths = ProductPaths::from_root(std::path::PathBuf::from("root"));
    let file = "UD-IQ4_XS/Widget-UD-IQ4_XS-00001-of-00004.gguf";
    let target = model_target(&paths, REPO, file).expect("a path of normal folders");
    let part = super::download::Names::read(REPO, file)
        .expect("a path of normal folders")
        .part(&paths, &"a".repeat(64));
    // `.<16 digits>.part` after the name, and `staging` for `models`, make the partial the longer.
    let units = |path: &std::path::Path| path.to_string_lossy().chars().count();
    let (target_units, part_units) = (units(&target), units(&part));
    assert!(part_units > target_units);
    assert!(refuse_unwritable_target(&part, Some(part_units - 1)).is_err());
    assert!(refuse_unwritable_target(&part, Some(part_units)).is_ok());
}

#[test]
fn a_model_folder_is_never_listed_and_its_files_in_git_take_the_digest_the_caller_states() {
    let stated = "b".repeat(64);
    let files = listing(&json!({ "siblings": [
        sibling("model-00001-of-00002.safetensors", 4000),
        // A small file the hub keeps in git: a size and no LFS digest.
        { "rfilename": "config.json", "size": 726 },
        sibling("Widget-7B-Q4_K_M.gguf", 4000),
    ] }));
    // The picker lists the GGUF file alone; the folder's files are found by name.
    assert_eq!(files.files.len(), 1);
    assert!(files.file("config.json").is_some());
    let weights = files.checksum_or("model-00001-of-00002.safetensors", Some(&stated));
    assert_eq!(
        weights.expect("published"),
        format!("{:064x}", 4000),
        "the hub's digest wins"
    );
    let config = files
        .checksum_or("config.json", Some(&stated))
        .expect("the stated digest");
    assert_eq!(config, stated);
    // Without a stated digest nothing stands in for the hub's.
    assert!(files.checksum_or("config.json", None).is_err());
    // The download takes the folder's files by name and still refuses any other kind.
    let paths = ProductPaths::from_root(std::path::PathBuf::from("root"));
    assert!(model_target(&paths, REPO, "config.json").is_ok());
    assert!(model_target(&paths, REPO, "README.md").is_err());
}
