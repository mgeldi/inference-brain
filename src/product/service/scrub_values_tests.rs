//! The value side of a secret pair (security review of Task 13, fix round 2): where an unquoted
//! value ends, what stands before the credential and must not shield it, the labels and keys of a
//! JSON record, and the names, flags, shapes and spellings the first round missed. Every case is
//! `(input, the secret words that may not survive)` and a case is also held to keep the words
//! around the secret, so a scrubber that removes the whole line does not pass.
use super::scrub::{Home, scrub_json, scrub_line, scrub_text};
use serde_json::{Value, json};

/// `line` scrubbed, asserting no word of `secrets` survives and each of `kept` does.
fn assert_scrubbed(line: &str, secrets: &[&str], kept: &[&str]) {
    let out = scrub_line(line);
    for secret in secrets {
        assert!(
            !out.contains(secret),
            "{secret} survives in {line:?} -> {out:?}"
        );
    }
    for word in kept {
        assert!(
            out.contains(word),
            "{word} is lost from {line:?} -> {out:?}"
        );
    }
}

#[test]
fn an_unquoted_value_runs_to_the_next_space_whatever_it_holds() {
    for (line, secrets) in [
        ("DB_PASSWORD=qz1#qt1", &["qz1", "qt1"][..]),
        ("PGPASSWORD=qz2:qt2", &["qz2", "qt2"]),
        ("MYSQL_PWD=qz3;qt3", &["qz3", "qt3"]),
        ("REDIS_PASSWORD=qz4&qt4", &["qz4", "qt4"]),
        ("API_SECRET=qz5,qt5", &["qz5", "qt5"]),
        ("ADMIN_PASS=qz6(qt6)", &["qz6", "qt6"]),
        ("ADMIN_PASS=qz7(qt7", &["qz7", "qt7"]),
        ("--api-key qz8#qt8 --port 8080", &["qz8", "qt8"]),
        ("password: a<b|c>d", &["a<b", "c>d"]),
    ] {
        assert_scrubbed(line, secrets, &[REMOVED]);
    }
    assert_eq!(
        scrub_line("DB_PASSWORD=a#b --port 8080"),
        "DB_PASSWORD=[removed] --port 8080"
    );
}

const REMOVED: &str = "[removed]";

#[test]
fn an_unquoted_value_stops_at_the_bracket_or_the_quote_that_encloses_the_pair() {
    assert_eq!(
        scrub_line("(HF_TOKEN=abc#d) next"),
        "(HF_TOKEN=[removed]) next"
    );
    assert_eq!(scrub_line("{Token:qz9 Host:x}"), "{Token:[removed] Host:x}");
    assert_eq!(
        scrub_line(r#"{"text":"HF_TOKEN=abc#d","pid":7}"#),
        r#"{"text":"HF_TOKEN=[removed]","pid":7}"#
    );
    assert_eq!(
        scrub_line(r#"msg \"token=abc#d\" done"#),
        r#"msg \"token=[removed]\" done"#
    );
}

#[test]
fn a_scheme_or_a_wrapper_never_shields_the_credential_behind_it() {
    for (line, secrets) in [
        ("token: Bearer qz10", &["qz10"][..]),
        ("access_token: Bearer qz11", &["qz11"]),
        ("auth: Basic dXNlcjpxejEy=", &["dXNlcjpxejEy"]),
        ("Authorization: Bearer qz13", &["qz13"]),
        ("api_key: Token qz14", &["qz14"]),
        (r#"Config { token: Some("qz15") }"#, &["qz15"]),
        ("api_key: Some(qz16)", &["qz16"]),
        (r#"secret = Secret(Box("qz17"))"#, &["qz17"]),
        (r#"x: SecretString("qz18") , y: 1"#, &["qz18"]),
    ] {
        assert_scrubbed(line, secrets, &[REMOVED]);
    }
    assert_eq!(scrub_line("token: Bearer qz19"), "token: Bearer [removed]");
    assert_eq!(
        scrub_line("Authorization: Bearer qz19"),
        "Authorization: Bearer [removed]"
    );
    // The comma after an unquoted value is part of the run to the next space, since a password
    // may end in one.
    assert_eq!(
        scrub_line(r#"Config { token: Some("qz20"), host: "x" }"#),
        r#"Config { token: [removed] host: "x" }"#
    );
}

#[test]
fn a_secret_shape_is_removed_before_the_word_is_taken_for_a_name() {
    let pat = concat!("github", "_pat_Zk3Qp9Lm2Xv7Rt5Ny8Bc4Hd6Jf1Gs0Wa7Ue2Io5P");
    assert_eq!(
        scrub_line(&format!("plain {pat} words")),
        "plain [removed] words"
    );
}

fn scrub_value(value: &Value) -> Value {
    scrub_json(value, &Home::none())
}

#[test]
fn a_label_and_its_value_are_found_in_any_case_and_any_spelling() {
    for (record, secret) in [
        (json!({"Name": "HF_TOKEN", "Value": "qz21"}), "qz21"),
        (json!({"Key": "DB_PASSWORD", "Value": "qz22"}), "qz22"),
        (
            json!({"ParameterKey": "DbPassword", "ParameterValue": "qz23"}),
            "qz23",
        ),
        (json!({"name": "HF_TOKEN", "valueFrom": "qz24"}), "qz24"),
        (json!({"NAME": "HF_TOKEN", "VALUE": "qz25"}), "qz25"),
        (
            json!({"env": [{"Name": "HF_TOKEN", "Value": "qz26"}]}),
            "qz26",
        ),
    ] {
        let out = scrub_value(&record).to_string();
        assert!(
            !out.contains(secret),
            "{secret} survives in {record} -> {out}"
        );
    }
    let harmless = scrub_value(&json!({"Name": "LOG_LEVEL", "Value": "debug"}));
    assert_eq!(harmless, json!({"Name": "LOG_LEVEL", "Value": "debug"}));
}

#[test]
fn a_key_is_text_and_is_scrubbed_and_collapsed_like_a_value() {
    let home = Home::of(&["/home/someone".into()]);
    let out = scrub_json(
        &json!({
            "https://u:qz27@h.example/x": 1,
            "/v1/x?api_key=qz28": 2,
            "/home/someone/models/a.gguf": 3,
            "plain": 4
        }),
        &home,
    );

    let keys: Vec<&str> = out
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "https://[removed]@h.example/x",
            "/v1/x?api_key=[removed]",
            "~/models/a.gguf",
            "plain"
        ]
    );
}

#[test]
fn an_env_name_in_an_argument_list_hides_the_value_after_it_and_a_tag_list_is_left_alone() {
    let out = scrub_value(&json!({"x": ["-e", "HF_TOKEN", "qz29"]}));
    assert_eq!(out, json!({"x": ["-e", "HF_TOKEN", "[removed]"]}));
    let tags = scrub_value(&json!({"traits": ["high-throughput", "token-saver", "x"]}));
    assert_eq!(
        tags,
        json!({"traits": ["high-throughput", "token-saver", "x"]})
    );
}

#[test]
fn the_names_flags_and_shapes_the_first_round_missed_are_found() {
    for (line, secret) in [
        ("MY_SERVICE_PW=qz30", "qz30"),
        ("export GH_PAT=qz31", "qz31"),
        ("llama-server -hft qz32 -hf org/repo", "qz32"),
        ("curl -u admin:qz33 https://x.example", "qz33"),
        ("X-Authentication: qz34", "qz34"),
        ("https://h.example/x;jsessionid=qz35", "qz35"),
        ("https://h.example/reset?t=qz36", "qz36"),
        (
            "ya29.a0AfH6SMqz37AbCdEfGhIjKlMnOpQrStUvWxYz0123456789",
            "qz37",
        ),
    ] {
        assert_scrubbed(line, &[secret], &[REMOVED]);
    }
    assert_scrubbed(
        "llama-server -hft qz38 -hf org/repo",
        &["qz38"],
        &["-hf org/repo"],
    );
}

#[test]
fn a_webhook_url_loses_the_path_that_is_its_secret() {
    for (line, secret) in [
        (
            "https://hooks.slack.com/services/T0AAAAAAA/B0BBBBBBB/qz40",
            "qz40",
        ),
        (
            "https://discord.com/api/webhooks/123456789/qz41AbCdEf",
            "qz41",
        ),
        ("POST https://example.com/webhook/qz42?x=1 HTTP/1.1", "qz42"),
    ] {
        assert_scrubbed(line, &[secret], &["https://"]);
    }
    assert_eq!(
        scrub_line("https://hooks.slack.com/services/T0AAAAAAA/B0BBBBBBB/qz43 sent"),
        "https://hooks.slack.com/services/[removed] sent"
    );
    assert_eq!(
        scrub_line("https://example.com/services/a/b"),
        "https://example.com/services/a/b",
        "another host's /services/ is a path"
    );
}

#[test]
fn a_json_escaped_slash_is_unescaped_so_a_url_or_a_path_is_found() {
    assert_scrubbed(
        r#"url: "https:\/\/u:qz44@h.example\/x""#,
        &["qz44"],
        &["h.example"],
    );
    let home = Home::of(&["/home/someone".into()]);
    assert_eq!(
        scrub_text(r#"path "\/home\/someone\/x""#, &home),
        r#"path "~/x""#
    );
}
