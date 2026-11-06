//! The scrubber of the diagnostic package (T-05D), one test per spelling class of a secret. The
//! security review of Task 13 (`I-1`..`I-4`, `M-5`) proved a secret leaves the machine in the
//! spellings its first draft never planted: a URL with `user:pass@`, a `?token=` query, the
//! product's own compact JSON log records, an `Authorization` header in any quoting, a key the word
//! list did not know, a tab where a space was. Every class has a test here, and the corpus test at
//! the end plants a canary in every combination of key, separator and wrapper.
//!
//! A canary is a value that is no token shape on its own, so a test passes only because of the
//! rule it names and never because the shape rule happened to catch it.
use super::scrub::{Home, scrub_json, scrub_text};
use serde_json::{Value, json};
use std::path::PathBuf;

/// The secret every test plants.
const CANARY: &str = "ib_canary_value";

/// Forty-one characters of mixed case and digits and no separator: the look of an API key nobody
/// named. The tests cut it at the threshold.
const RANDOM: &str = "Zk3Qp9Lm2Xv7Rt5Ny8Bc4Hd6Jf1Gs0Wa7Ue2Io5Pb";

fn scrub(text: &str) -> String {
    scrub_text(text, &Home::none())
}

fn scrub_value(value: &Value) -> Value {
    scrub_json(value, &Home::none())
}

/// `input`, scrubbed as a line of text, must not hold the canary.
fn assert_gone(input: &str) {
    let out = scrub(input);
    assert!(
        !out.contains(CANARY),
        "the canary survived\n  in:  {input:?}\n  out: {out:?}"
    );
}

/// A secret-shaped word assembled at run time, so that this file holds no token shape for the
/// privacy gate to find.
fn shaped(prefix: &[&str], length: usize) -> String {
    let body: String = RANDOM.chars().cycle().take(length).collect();
    format!("{}{body}", prefix.concat())
}

// ---- I-1: URLs

#[test]
fn a_url_loses_its_userinfo() {
    for input in [
        format!("GET https://user:{CANARY}@example.com/m.gguf"),
        format!("GET https://{CANARY}@example.com/m.gguf"),
        format!("clone ssh://git:{CANARY}@host.example/repo.git now"),
        format!("redis://:{CANARY}@cache.example:6379/0"),
    ] {
        assert_gone(&input);
    }
    assert_eq!(
        scrub(&format!("GET https://user:{CANARY}@example.com/m.gguf ok")),
        "GET https://[removed]@example.com/m.gguf ok",
        "the host and the path are what a maintainer needs, and they stay"
    );
}

#[test]
fn a_url_query_value_named_like_a_secret_is_removed() {
    for input in [
        format!("GET https://example.com/m.gguf?token={CANARY}"),
        format!("fetch /status?x=1&api_key={CANARY}"),
        format!("https://h.example/x?sig={CANARY}&se=2026"),
        format!("https://h.example/x?key={CANARY}"),
        format!("https://h.example/x?code={CANARY}#state=1"),
        format!("https://h.example/cb#access_token={CANARY}&type=bearer"),
        format!("https://h.example/x?X-Amz-Signature={CANARY}"),
        format!("https://h.example/x?a=1;password={CANARY}"),
        format!("(see https://h.example/x?client_secret={CANARY})"),
    ] {
        assert_gone(&input);
    }
    assert_eq!(
        scrub("GET https://h.example/x?download=1&name=a.gguf"),
        "GET https://h.example/x?download=1&name=a.gguf",
        "a query without a secret is kept as it is"
    );
}

#[test]
fn a_url_query_value_that_looks_like_a_token_is_removed_under_any_name() {
    let url = format!("https://h.example/x?id={RANDOM}&page=2");
    let out = scrub(&url);
    assert!(!out.contains(RANDOM), "{out}");
    assert!(out.contains("page=2"), "the rest of the query stays: {out}");
}

#[test]
fn a_url_in_a_json_field_is_scrubbed() {
    let value = json!({
        "model_ref": format!("https://user:{CANARY}@h.example/x.gguf"),
        "source": format!("https://h.example/x.gguf?token={CANARY}"),
        "nested": [{"url": format!("https://{CANARY}@h.example/")}],
    });

    let out = scrub_value(&value).to_string();

    assert!(!out.contains(CANARY), "{out}");
    assert!(out.contains("h.example"), "the host stays: {out}");
}

// ---- I-2: the product's own JSON

fn record(text: &str) -> String {
    json!({
        "timestamp_ms": 1,
        "role": "model",
        "stream": "stderr",
        "model": "alpha",
        "pid": 7,
        "text": text,
    })
    .to_string()
}

#[test]
fn a_jsonl_log_record_is_scrubbed_by_its_structure() {
    for text in [
        format!("HF_TOKEN={CANARY}"),
        format!("Authorization: \"Bearer {CANARY}\""),
        format!("GET https://user:{CANARY}@example.com/m.gguf"),
        format!("GET https://example.com/m.gguf?token={CANARY}"),
        format!("--api-key\t{CANARY}"),
    ] {
        let line = record(&text);
        let out = scrub(&line);
        assert!(!out.contains(CANARY), "in {line}\nout {out}");
        let parsed: Value = serde_json::from_str(&out).expect("the record is still JSON");
        assert_eq!(parsed["pid"], json!(7));
        assert_eq!(parsed["stream"], json!("stderr"));
        assert_eq!(parsed["model"], json!("alpha"));
    }
}

#[test]
fn a_json_array_hides_the_value_after_a_secret_flag() {
    for value in [
        json!({"args": ["--api-key", CANARY]}),
        json!({"command": ["llama-server", "--api-key", CANARY, "-c", "4096"]}),
        json!({"argv": ["x", "--auth", CANARY]}),
        json!([["--password", CANARY]]),
    ] {
        let out = scrub_value(&value).to_string();
        assert!(!out.contains(CANARY), "{value} -> {out}");
    }
    let kept =
        scrub_value(&json!({"command": ["llama-server", "--api-key", CANARY, "-c", "4096"]}));
    assert_eq!(
        kept["command"],
        json!(["llama-server", "--api-key", "[removed]", "-c", "4096"]),
        "only the value goes; the rest of the command is the diagnosis"
    );
}

#[test]
fn a_secret_flag_in_text_hides_its_value_and_a_toml_array_too() {
    assert_eq!(
        scrub(&format!("llama-server --api-key {CANARY} -c 4096")),
        "llama-server --api-key [removed] -c 4096"
    );
    assert_eq!(
        scrub(&format!(
            "args = [\"--api-key\", \"{CANARY}\", \"-c\", \"4096\"]"
        )),
        "args = [\"--api-key\", \"[removed]\", \"-c\", \"4096\"]"
    );
    assert_eq!(
        scrub(&format!("llama-server --api-key={CANARY} -c 4096")),
        "llama-server --api-key=[removed] -c 4096"
    );
}

#[test]
fn a_header_object_and_a_secret_field_are_removed_in_json() {
    for line in [
        format!("{{\"authorization\":\"Bearer {CANARY}\"}}"),
        format!("{{\"Authorization\": \"Bearer {CANARY}\"}}"),
        format!("{{\"headers\":{{\"Cookie\":\"sid={CANARY}\"}}}}"),
        format!("{{\"private_key\":\"{CANARY}\"}}"),
        format!("{{\"auth\":{{\"value\":\"{CANARY}\"}}}}"),
        format!("{{\"AWS_ACCESS_KEY_ID\":\"{CANARY}\"}}"),
    ] {
        assert_gone(&line);
    }
}

#[test]
fn key_value_text_inside_json_strings_is_found() {
    for value in [
        json!({"env": [format!("HF_TOKEN={CANARY}"), "CUDA_DEVICE_ORDER=PCI_BUS_ID"]}),
        json!({"text": format!("{{\"token\":\"{CANARY}\"}}")}),
        json!({"name": "HF_TOKEN", "value": CANARY}),
        json!({"variables": [{"name": "OPENAI_KEY", "value": CANARY}]}),
        json!({"message": format!("launch failed: env HF_TOKEN={CANARY} rejected")}),
    ] {
        let out = scrub_value(&value).to_string();
        assert!(!out.contains(CANARY), "{value} -> {out}");
    }
    let env = scrub_value(
        &json!({"env": [format!("HF_TOKEN={CANARY}"), "CUDA_DEVICE_ORDER=PCI_BUS_ID"]}),
    );
    assert_eq!(
        env["env"],
        json!(["HF_TOKEN=[removed]", "CUDA_DEVICE_ORDER=PCI_BUS_ID"])
    );
}

#[test]
fn the_tail_of_a_pretty_printed_json_file_is_scrubbed_line_by_line() {
    let tail = format!(
        "    \"stream\": \"stderr\",\n    \"api_key\": \"{CANARY}\",\n    \"text\": \"HF_TOKEN={CANARY}\",\n    \"authorization\": \"Bearer {CANARY}\"\n  }},\n"
    );

    let out = scrub(&tail);

    assert!(!out.contains(CANARY), "{out}");
    assert!(out.contains("\"stream\": \"stderr\""), "{out}");
}

// ---- I-3: headers

#[test]
fn a_header_is_removed_in_every_spelling() {
    for input in [
        format!("Authorization: \"Bearer {CANARY}\""),
        format!("Authorization:Bearer {CANARY}"),
        format!("Authorization=Bearer {CANARY}"),
        format!("Authorization: Token {CANARY}"),
        format!("Cookie: session={CANARY}"),
        format!("authorization : bearer {CANARY}"),
        format!("AUTHORIZATION: Basic {CANARY}"),
        format!("Proxy-Authorization: Digest {CANARY}"),
        format!("Set-Cookie: sid={CANARY}; HttpOnly"),
        format!("X-Api-Key: {CANARY}"),
        format!("x-api-key:{CANARY}"),
        format!("Token: {CANARY}"),
        format!("-H \"Authorization: Bearer {CANARY}\" --next"),
        format!("curl -H 'Cookie: a=b; c={CANARY}'"),
        format!("--> POST /v1/chat authorization:\tBearer\u{a0}{CANARY}"),
        format!("authorization: Bearer abc{CANARY} trailing words"),
    ] {
        assert_gone(&input);
    }
}

#[test]
fn a_header_keeps_its_scheme_and_what_surrounds_it() {
    assert_eq!(
        scrub(&format!("--> POST /v1/chat authorization: Bearer {CANARY}")),
        "--> POST /v1/chat authorization: Bearer [removed]"
    );
    assert_eq!(
        scrub(&format!(
            "curl -H \"Authorization: Bearer {CANARY}\" --next"
        )),
        "curl -H \"Authorization: Bearer [removed]\" --next",
        "a header inside quotes ends at its closing quote"
    );
}

// ---- I-4: names, separators and shapes

#[test]
fn a_key_spelling_the_word_list_did_not_know_is_removed() {
    for input in [
        format!("OPENAI_KEY={CANARY}"),
        format!("--key {CANARY}"),
        format!("--auth {CANARY}"),
        format!("DB_PASS={CANARY}"),
        format!("pwd={CANARY}"),
        format!("private_key={CANARY}"),
        format!("AWS_ACCESS_KEY_ID={CANARY}"),
        format!("client_secret: {CANARY}"),
        format!("sessionId={CANARY}"),
        format!("apiKey={CANARY}"),
        format!("accessToken: {CANARY}"),
        format!("signing-key = \"{CANARY}\""),
        format!("passphrase: {CANARY}"),
        format!("key={CANARY}"),
        format!("session={CANARY}"),
    ] {
        assert_gone(&input);
    }
}

#[test]
fn any_whitespace_separates_a_flag_from_its_value() {
    for gap in ["\t", "\u{a0}", "\u{2003}", "\u{3000}", "  ", "\u{a0}\t "] {
        assert_gone(&format!("--api-key{gap}{CANARY}"));
        assert_gone(&format!("HF_TOKEN{gap}={gap}{CANARY}"));
    }
}

#[test]
fn a_name_is_matched_without_case_width_or_hidden_marks() {
    for input in [
        format!("\u{ff34}\u{ff2f}\u{ff2b}\u{ff25}\u{ff2e}={CANARY}"),
        format!("TO\u{200b}KEN={CANARY}"),
        format!("ToKeN={CANARY}"),
        format!("api\u{2011}key {CANARY}"),
        format!("--API\u{ad}-KEY {CANARY}"),
        format!("SECRET\u{feff}={CANARY}"),
    ] {
        assert_gone(&input);
    }
}

#[test]
fn a_secret_shape_is_removed_whatever_its_key() {
    let shapes = [
        shaped(&["hf", "_"], 30),
        shaped(&["gh", "p_"], 36),
        shaped(&["github", "_pat_"], 40),
        shaped(&["gh", "s_"], 36),
        shaped(&["gh", "u_"], 36),
        shaped(&["gh", "r_"], 36),
        shaped(&["s", "k-"], 40),
        shaped(&["s", "k-ant-api03-"], 40),
        shaped(&["xo", "xb-"], 30),
        shaped(&["glp", "at-"], 20),
        shaped(&["AK", "IA"], 16).to_uppercase(),
        format!(
            "{}.{RANDOM}.{}",
            ["ey", "JhbGciOiJIUzI1NiJ9"].concat(),
            &RANDOM[..20]
        ),
    ];
    for shape in &shapes {
        for template in [
            "plain {} words",
            "repo = \"{}\"",
            "HUB={}",
            "'{}'",
            "(sent {})",
            "{{\"x\":\"{}\"}}",
            "path /x/{}/y",
        ] {
            let input = template.replace("{}", shape);
            let out = scrub(&input);
            assert!(!out.contains(shape.as_str()), "{input} -> {out}");
        }
    }
}

#[test]
fn a_long_run_of_random_characters_is_removed_and_the_threshold_is_32() {
    let at = &RANDOM[..32];
    let below = &RANDOM[..31];
    assert!(!scrub(&format!("loaded {at} ok")).contains(at));
    assert!(
        scrub(&format!("loaded {below} ok")).contains(below),
        "31 characters are below the threshold"
    );
    let hex = "0123456789abcdef0123456789abcdef0123456789abcdef";
    assert!(
        !scrub(&format!("sha256 {hex}")).contains(hex),
        "a hex run is removed"
    );
    assert!(!scrub(&format!("Bearer-less {RANDOM}")).contains(RANDOM));
}

#[test]
fn names_and_paths_that_merely_look_long_are_kept() {
    for input in [
        "loaded Qwen3-30B-A3B-Instruct-2507-UD-Q4_K_XL from disk",
        "model qwen3-coder-30b-a3b-instruct-2507-q4-k-xl is ready",
        "loading /models/Qwen3-30B-A3B-Instruct-2507-UD-Q4_K_XL/model-00001-of-00004.safetensors",
        "tokenizer: tokenizer.json",
        "--tokenizer /models/x/tokenizer.json -c 4096",
        "llama_model_loader: - tensor 0: token_embd.weight q4_K [ 5120, 151936 ]",
        "[2026-10-31 04:00:00] the token was refused by the server",
    ] {
        assert_eq!(scrub(input), input, "{input} is no secret");
    }
}

#[test]
fn a_token_named_by_its_purpose_is_a_secret_even_beside_a_count_word() {
    // Only the segment right next to `token` can make it a count, and the ambiguous words only
    // before the plural: these name credentials (a CI runner's input, a registry, a cache server).
    for name in [
        "INPUT_TOKEN",
        "INPUT_GITHUB_TOKEN",
        "IMAGE_REGISTRY_TOKEN",
        "CACHE_SERVER_TOKEN",
        "MAX_GITHUB_TOKEN",
        "CONTEXT_TOKEN",
    ] {
        let line = format!("{name}=ghx9Secret0value");
        assert!(
            !scrub(&line).contains("ghx9Secret0value"),
            "{name} names a credential: {}",
            scrub(&line)
        );
    }
}

#[test]
fn a_token_count_is_not_a_secret() {
    for input in [
        "max_output_tokens = 4096",
        "max_tokens=512",
        "tokens_per_second: 31.5",
        "token_count = 12",
        "prompt_tokens = 800",
        "completion_tokens: 12",
        "output_tokens 512",
        "generated_tokens = 900",
        "cached_tokens 7",
        "n_tokens 300",
        "token_counts: 3",
    ] {
        assert_eq!(scrub(input), input, "{input} counts tokens, it names none");
    }
    let counts = scrub_value(&json!({
        "max_tokens": 4096,
        "tokens_per_second": 31.5,
        "token_count": 12,
        "prompt_tokens": 800,
        "completion_tokens": 12,
        "max_output_tokens": 2048,
    }));
    assert_eq!(counts["max_tokens"], json!(4096));
    assert_eq!(counts["tokens_per_second"], json!(31.5));
    assert_eq!(counts["token_count"], json!(12));
    assert_eq!(counts["prompt_tokens"], json!(800));
    assert_eq!(counts["completion_tokens"], json!(12));
    assert_eq!(counts["max_output_tokens"], json!(2048));
    let secret = scrub_value(&json!({"token": 123_456, "api_key": CANARY}));
    assert_eq!(secret["api_key"], json!("[removed]"));
    assert_eq!(
        secret["token"],
        json!("[removed]"),
        "a number under the name `token` itself is a secret, not a count"
    );
    let plurals = scrub_value(&json!({
        "tokens": 123_456,
        "api_keys": [CANARY],
        "access_tokens": CANARY,
        "hf_tokens": CANARY,
    }));
    assert_eq!(
        plurals["tokens"],
        json!("[removed]"),
        "a bare `tokens` field is a credential list, not a count"
    );
    for key in ["api_keys", "access_tokens", "hf_tokens"] {
        assert_eq!(
            plurals[key],
            json!("[removed]"),
            "`{key}` names a credential"
        );
    }
    let oidc = scrub_value(&json!({
        "id_token": CANARY,
        "id_tokens": CANARY,
        "token_id": "abc123",
        "token_type": "bearer",
    }));
    assert_eq!(
        oidc["id_token"],
        json!("[removed]"),
        "the ID token of an OpenID Connect reply is a credential, singular or plural"
    );
    assert_eq!(oidc["id_tokens"], json!("[removed]"));
    assert_eq!(
        oidc["token_id"],
        json!("abc123"),
        "`token_id` names an identifier, not a token"
    );
    assert_eq!(
        oidc["token_type"],
        json!("bearer"),
        "`token_type` says which scheme, and holds no credential"
    );
}

#[test]
fn a_name_that_means_a_model_or_a_mode_is_kept() {
    let value = scrub_value(&json!({
        "model_key": "alpha",
        "auth": "token",
        "gateway_auth": "off",
        "default_key": "x",
        "cache_key": "y",
        "token_embd": "z",
        "model_keys": "alpha",
        "default_keys": "x",
        "cache_keys": "y",
        "public_keys": "z",
        "primary_keys": "k",
    }));
    assert_eq!(value["model_key"], json!("alpha"));
    assert_eq!(
        value["auth"],
        json!("token"),
        "the mode of a guard is not its token"
    );
    assert_eq!(value["gateway_auth"], json!("off"));
    assert_eq!(value["default_key"], json!("x"));
    assert_eq!(value["cache_key"], json!("y"));
    assert_eq!(value["token_embd"], json!("z"));
    for key in [
        "model_keys",
        "default_keys",
        "cache_keys",
        "public_keys",
        "primary_keys",
    ] {
        assert!(
            value[key] != json!("[removed]"),
            "a plural `{key}` keys what the word before it names: {value}"
        );
    }
    assert_eq!(scrub("auth=token mode"), "auth=token mode");
    for input in [
        "keyboard = logitech",
        "keyboards: 2",
        "keypad: 0",
        "keyring: default",
        "keys_per_table: 3",
        "tokenizer: tokenizer.json",
        "tokenizers: [llama, gpt2]",
        "tokenization: slow",
        "monkeys: 3",
        "donkeys: 1",
        "turkeys: 0",
        "valleys: green",
        "passages: 5",
    ] {
        assert_eq!(scrub(input), input, "{input} is no secret, plural or not");
    }
    let other = scrub_value(&json!({"auth": CANARY, "key": CANARY}));
    assert_eq!(
        other["auth"],
        json!("[removed]"),
        "any other word under `auth` is a credential"
    );
    assert_eq!(
        other["key"],
        json!("[removed]"),
        "a bare `key` field is removed: the safe side"
    );
    let plural = scrub_value(&json!({"auths": CANARY, "keys": CANARY}));
    assert_eq!(
        plural["auths"],
        json!("[removed]"),
        "the plural of `auth` is a credential, as `auth` is"
    );
    assert_eq!(
        plural["keys"],
        json!("[removed]"),
        "a bare `keys` field is removed: the safe side"
    );
}

#[test]
fn the_credential_marker_and_what_it_names_are_removed_in_text_and_json() {
    let text = scrub("env = [\"HF_TOKEN=@credential:hf-token\"]");
    assert!(
        !text.contains("hf-token") && !text.contains("@credential"),
        "{text}"
    );
    let json = scrub_value(&json!({"env": ["HF_TOKEN=@credential:hf-token"]})).to_string();
    assert!(
        !json.contains("hf-token") && !json.contains("@credential"),
        "{json}"
    );
}

#[test]
fn scrubbing_is_idempotent_and_keeps_the_shape_of_a_text() {
    let text = format!(
        "[2026-10-31 04:00:00] starting\n[2026-10-31 04:00:01] env HF_TOKEN={CANARY}\n\n  indented line\n"
    );
    let once = scrub(&text);
    assert_eq!(scrub(&once), once);
    assert_eq!(once.lines().count(), text.lines().count());
    assert!(once.ends_with('\n') && once.contains("  indented line"));
}

// ---- spellings the first review rounds did not name

#[test]
fn json_that_lost_its_parse_is_still_scrubbed_as_text() {
    for line in [
        format!("{{\\\"token\\\":\\\"{CANARY}\\\"}}"),
        format!("{{\\\"authorization\\\": \\\"Bearer {CANARY}\\\"}}"),
        format!("ey\":\"x\",\"text\":\"HF_TOKEN={CANARY}\"}}"),
        format!("$env:HF_TOKEN=\"{CANARY}\""),
        format!("--header=Authorization: Bearer {CANARY}"),
        format!("password=\"my {CANARY} phrase\""),
    ] {
        assert_gone(&line);
    }
}

#[test]
fn a_bearer_credential_needs_no_header_name() {
    assert_gone(&format!("using Bearer {CANARY} for the call"));
    assert_eq!(
        scrub("the bearer"),
        "the bearer",
        "a bearer with nothing after it hides nothing"
    );
}

#[test]
fn a_name_and_value_pair_in_a_list_hides_the_value() {
    let out = scrub_value(&json!({
        "headers": [["Authorization", format!("Bearer {CANARY}")], ["X-Api-Key", CANARY]],
        "env": [["HF_TOKEN", CANARY]],
        "traits": ["high-throughput", "token-saver", "x"],
    }));
    assert!(!out.to_string().contains(CANARY), "{out}");
    assert_eq!(
        out["traits"],
        json!(["high-throughput", "token-saver", "x"]),
        "a list that is not a pair does not hide its next element"
    );
}

#[test]
fn a_url_inside_a_url_is_scrubbed_too() {
    for input in [
        format!("https://a.example/redirect?next=https://user:{CANARY}@b.example/x"),
        format!("https://a.example/go/https://{CANARY}@b.example/x"),
    ] {
        assert_gone(&input);
    }
}

#[test]
fn a_header_in_a_json_member_ends_where_the_member_ends() {
    let out = scrub("log {\"cookie\": [1, 2], \"next\": 3} end");
    assert!(out.contains("\"next\": 3"), "{out}");
    assert_eq!(scrub(&scrub("Cookie':\t[a]")), scrub("Cookie':\t[a]"));
}

#[test]
fn a_string_with_several_lines_is_scrubbed_a_line_at_a_time() {
    let report =
        format!("CONFIG=/x\nAuthorization: Bearer {CANARY}\nGATEWAY_AUTH=token\nlast line\n");
    let out = scrub_value(&json!({"output": report, "notes": [report]}));
    assert!(!out.to_string().contains(CANARY), "{out}");
    assert_eq!(
        out["output"],
        json!("CONFIG=/x\nAuthorization: Bearer [removed]\nGATEWAY_AUTH=token\nlast line\n"),
        "a header ends with its line, and the lines around it are the diagnosis"
    );
}

// ---- the corpus

/// How a key and a value are written next to each other.
const PAIRS: [&str; 12] = [
    "{k}={v}",
    "{k}: {v}",
    "{k} = {v}",
    "{k} = \"{v}\"",
    "{k}=\"{v}\"",
    "\"{k}\":\"{v}\"",
    "\"{k}\": \"{v}\"",
    "--{k} {v}",
    "--{k}={v}",
    "--{k}\t{v}",
    "{k}\u{a0}=\u{a0}{v}",
    "'{k}': '{v}'",
];

/// What a key can be called. The plurals are the NEW-9 spellings: a secret word written in the
/// plural must hide its value under every separator and every wrapper below.
const KEYS: [&str; 42] = [
    "token",
    "HF_TOKEN",
    "api_key",
    "api-key",
    "apikey",
    "apiKey",
    "OPENAI_KEY",
    "key",
    "auth",
    "DB_PASS",
    "pwd",
    "password",
    "passphrase",
    "private_key",
    "AWS_ACCESS_KEY_ID",
    "client_secret",
    "secret",
    "session",
    "sessionId",
    "cookie",
    "accessToken",
    "authorization",
    "X-Api-Key",
    "bearer",
    "keys",
    "API_KEYS",
    "api_keys",
    "api-keys",
    "apiKeys",
    "HF_TOKENS",
    "accessTokens",
    "personal_access_tokens",
    "secrets",
    "passwords",
    "credentials",
    "sessions",
    "cookies",
    "signatures",
    "auths",
    "pws",
    "tokens",
    "X-Api-Keys",
];

/// What surrounds a line: a plain line, a log record of the product, a TOML line, a command.
fn wrappers(line: &str) -> Vec<String> {
    vec![
        line.to_owned(),
        format!("[2026-10-31 04:00:00] env {line} done"),
        record(line),
        format!("args = [\"x\", \"{}\", \"y\"]", line.replace('"', "'")),
        format!("llama-server -c 4096 {line}"),
        json!({"text": line, "list": [line]}).to_string(),
    ]
}

#[test]
fn no_canary_of_a_broad_corpus_survives() {
    let mut planted = 0;
    for key in KEYS {
        for pair in PAIRS {
            let line = pair.replace("{k}", key).replace("{v}", CANARY);
            for wrapped in wrappers(&line) {
                assert_gone(&wrapped);
                planted += 1;
            }
        }
    }
    assert!(planted > 1500, "the corpus is broad: {planted} lines");
}

#[test]
fn no_canary_of_a_value_corpus_survives_in_json_values() {
    for key in KEYS {
        let flat = scrub_value(&json!({ key: CANARY, "other": 1 })).to_string();
        let nested = scrub_value(&json!({"a": {"b": [{ key: CANARY }]}})).to_string();
        let as_object =
            scrub_value(&json!({ key: {"value": CANARY, "list": [CANARY]} })).to_string();
        for out in [flat, nested, as_object] {
            assert!(!out.contains(CANARY), "{key} -> {out}");
        }
    }
}

// ---- M-2: the home in every spelling

fn home_of(paths: &[&str]) -> Home {
    Home::of(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
}

#[test]
fn a_home_with_a_trailing_separator_collapses_what_is_below_it() {
    let home = home_of(&["/home/someone/"]);
    assert_eq!(
        home.collapse("/home/someone/models/a.gguf"),
        "~/models/a.gguf"
    );
    assert_eq!(home.collapse("at /home/someone, then"), "at ~, then");
    let longer = format!("/home/{}x/a", "someone");
    assert_eq!(home.collapse(&longer), longer);
}

#[test]
fn a_windows_home_collapses_in_any_case_and_with_escaped_backslashes() {
    let home = home_of(&["C:\\Users\\someone"]);
    for text in [
        "C:\\Users\\someone\\models\\a.gguf",
        "c:\\users\\SOMEONE\\models\\a.gguf",
        "C:/Users/someone/models/a.gguf",
        "C:\\\\Users\\\\someone\\\\models\\\\a.gguf",
    ] {
        let out = home.collapse(text);
        assert!(out.starts_with("~/models"), "{text} -> {out}");
        assert!(!out.to_lowercase().contains("someone"), "{text} -> {out}");
    }
    let document = json!({"path": "C:\\Users\\someone\\models", "list": ["c:\\USERS\\someone"]});
    let scrubbed = scrub_json(&document, &home);
    assert_eq!(scrubbed["path"], json!("~/models"));
    assert_eq!(scrubbed["list"], json!(["~"]));
    assert_eq!(
        home.collapse(&document.to_string()),
        json!({"path": "~/models", "list": ["~"]}).to_string(),
        "the serialised document holds the doubled backslashes, and they collapse too"
    );
}

#[test]
fn the_canonical_home_collapses_beside_the_one_the_environment_gave() {
    let home = home_of(&["/home/someone", "/var/home/someone"]);
    assert_eq!(home.collapse("/home/someone/a"), "~/a");
    assert_eq!(home.collapse("/var/home/someone/a"), "~/a");
}

#[test]
fn a_root_or_empty_home_collapses_nothing() {
    for home in [home_of(&["/"]), home_of(&[""]), Home::none()] {
        assert_eq!(home.collapse("/usr/bin/x"), "/usr/bin/x");
    }
}
