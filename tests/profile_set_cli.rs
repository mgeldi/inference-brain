#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
//! `ib profile set`, run as the real binary on synthetic catalogs: the argv and identity diff it
//! prints, what `--write` changes in the file (and what it leaves alone: placeholders, comments,
//! line endings, the byte order mark), and what it refuses. Every case runs in a temporary
//! directory with a cleared environment; no model, daemon or keyring is touched.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

mod common;

use common::tempdir::TempDir;

/// What one run left behind.
struct Outcome {
    stdout: String,
    stderr: String,
    success: bool,
}

impl Outcome {
    /// The text after `prefix` on the first stdout line that starts with it.
    fn line(&self, prefix: &str) -> &str {
        self.stdout
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap_or_else(|| panic!("no `{prefix}` line in:\n{}", self.stdout))
    }

    /// The error line of a run that must have failed without printing a result.
    fn error(&self) -> &str {
        assert!(!self.success, "{}", self.stdout);
        assert!(self.stdout.is_empty(), "{}", self.stdout);
        self.stderr.trim_end()
    }
}

/// The catalog every case starts from, with `@ROOT@` for the temporary directory. Two llama.cpp
/// rows: `first` states its draft model as a raw argument, `second` in its typed profile; both
/// with the placeholder the catalog loader expands. Comments sit on lines the edits touch and on
/// lines they do not.
const CATALOG: &str = r#"# the catalog
schema = 2

[settings]
default_model = "first"
default_preset = "balanced"
default_port = 18081
model_dir = "@ROOT@"
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "@ROOT@/bin/llama-server"

[presets.balanced]
args = []

# the first row
[[models]]
key = "first"
file = "first.gguf"
alias = "first"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = [
  "-t", "4", "-tb", "4",
  "-ngl", "99",       # every layer on the GPU
  "--jinja",          # the chat template
  "--temp", "0.8",    # a hot start
  "-n", "1000",
  "--model-draft", "${model_dir}/draft.gguf",   # the draft
]

# the second row
[[models]]
key = "second"
file = "second.gguf"
alias = "second"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-t", "4", "-tb", "4", "-ngl", "99"]

[models.profile.speculative]
mode = "draft"
model = "${model_dir}/typed-draft.gguf"   # the typed draft
"#;

/// A vLLM row, whose context ceiling is the per-request figure the row's `context` states.
const VLLM_ROW: &str = r#"
[backends.vllm]
kind = "vllm"
program = "@ROOT@/bin/vllm"

[[models]]
key = "served"
file = "unused.gguf"
model_ref = "example/model"
alias = "served"
purpose = "test"
context = 16384
quant = "Q4"
kv = "auto"
backend = "vllm"
backend_kind = "vllm"
hint = "test"
args = []
"#;

/// One Strata row, which names a projector in the catalog while its launch carries none (Strata
/// passes a projector only to a vision launch). `@PROJECTOR@` is the `mmproj` line or nothing.
const STRATA_CATALOG: &str = r#"schema = 2

[settings]
default_model = "third"
default_preset = "balanced"
default_port = 18081
model_dir = "@ROOT@"
prompt_cache = false

[backends.strata]
kind = "strata"
program = "@ROOT@/bin/engine"
runtime_dir = "@ROOT@/runtime"

[presets.balanced]
args = []

[[models]]
key = "third"
file = "third.gguf"
@PROJECTOR@alias = "third"
purpose = "test"
context = 4096
quant = "backend-defined"
kv = "int8"
backend = "Strata"
backend_kind = "strata"
backend_runtime = "strata"
hint = "test"
args = ["--pack", "@ROOT@/pack", "--mtp", "@ROOT@/mtp", "--kv", "int8"]
"#;

struct Workspace {
    dir: TempDir,
    catalog: PathBuf,
}

impl Workspace {
    fn new(text: &str) -> Self {
        let dir = TempDir::new("profile-set-cli");
        let text = text.replace("@ROOT@", dir.path().to_str().unwrap());
        dir.write("first.gguf", "weights");
        dir.write("second.gguf", "weights");
        let catalog = dir.write("catalog.toml", text);
        Self { dir, catalog }
    }

    fn standard() -> Self {
        Self::new(CATALOG)
    }

    fn run(&self, args: &[&str]) -> Outcome {
        self.run_with(&[], args)
    }

    fn run_with(&self, environment: &[(&str, &str)], args: &[&str]) -> Outcome {
        let output = Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .envs(environment.iter().copied())
            .arg("--config")
            .arg(&self.catalog)
            .args(args)
            .current_dir(self.dir.path())
            .output()
            .unwrap();
        Outcome {
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
            success: output.status.success(),
        }
    }

    /// `ib profile set KEY ASSIGNMENT [more...]`.
    fn set(&self, key: &str, assignment: &str, more: &[&str]) -> Outcome {
        self.run(&[&["profile", "set", key, assignment], more].concat())
    }

    fn text(&self) -> String {
        fs::read(&self.catalog)
            .map(|bytes| String::from_utf8(bytes).unwrap())
            .unwrap()
    }

    /// The names of the files in the catalog's directory, sorted.
    fn listing(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn root(&self) -> String {
        self.dir.path().to_str().unwrap().to_owned()
    }
}

/// The catalog text a workspace starts from.
fn original(work: &Workspace) -> String {
    CATALOG.replace("@ROOT@", &work.root())
}

#[test]
fn profile_set_prints_the_diff_and_writes_nothing_by_default() {
    let work = Workspace::standard();
    let before_files = work.listing();
    let before_text = work.text();

    let outcome = work.set("first", "sampling.temperature=0.6", &[]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert_eq!(work.text(), before_text, "the catalog is not touched");
    assert_eq!(work.listing(), before_files, "no file is left behind");
    assert_eq!(
        outcome.line("profile set first: "),
        "sampling.temperature = 0.6"
    );
    assert_eq!(outcome.line("lifted from args: "), "--temp 0.8");
    let (argv_before, argv_after) = (outcome.line("before: "), outcome.line("after:  "));
    assert!(argv_before.contains("--temp 0.8"), "{argv_before}");
    assert!(argv_after.contains("--temp 0.6"), "{argv_after}");
    assert!(!argv_after.contains("--temp 0.8"), "{argv_after}");
    // The path the command shows is the one the daemon would run; the file keeps the placeholder.
    let draft = format!("{}/draft.gguf", work.root());
    assert!(argv_before.contains(&draft) && argv_after.contains(&draft));
    assert!(outcome.stdout.contains("dry run: "), "{}", outcome.stdout);
    assert!(
        outcome.stdout.contains("--write"),
        "the dry run says how to apply it: {}",
        outcome.stdout
    );
}

#[test]
fn a_dry_run_works_in_a_read_only_directory_and_writes_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let work = Workspace::standard();
    let (text, files) = (work.text(), work.listing());
    let mode = fs::metadata(work.dir.path()).unwrap().permissions().mode();
    fs::set_permissions(work.dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let read_only = fs::write(work.dir.join("probe"), "x").is_err();
    let outcome = work.set("first", "sampling.temperature=0.6", &[]);
    // Back to what it was, so that the directory can be removed whatever happens next.
    fs::set_permissions(work.dir.path(), fs::Permissions::from_mode(mode)).unwrap();

    if !read_only {
        // A user who can write anywhere (root) shows nothing here.
        eprintln!("skipped: the permissions of the directory do not stop this user");
        return;
    }
    assert!(outcome.success, "{}", outcome.stderr);
    assert_eq!(outcome.line("lifted from args: "), "--temp 0.8");
    assert!(outcome.line("after:  ").contains("--temp 0.6"));
    assert!(outcome.stdout.contains("dry run: "), "{}", outcome.stdout);
    assert_eq!(work.text(), text);
    assert_eq!(work.listing(), files, "nothing was left, nothing was made");
}

#[test]
fn the_last_item_of_args_may_carry_a_comment_and_no_trailing_comma() {
    let text = CATALOG.replace(
        "args = [\"-t\", \"4\", \"-tb\", \"4\", \"-ngl\", \"99\"]",
        "args = [\n  \"-t\", \"4\",\n  \"-ngl\", \"99\"   # all\n]",
    );
    let work = Workspace::new(&text);

    let outcome = work.set("second", "placement.gpu_layers=40", &["--write"]);

    assert!(outcome.success, "{}", outcome.stderr);
    // The comment stays, on a line of its own, and the bracket keeps its line.
    let expected = text
        .replace("@ROOT@", &work.root())
        .replace("  \"-ngl\", \"99\"   # all\n]", "  # all\n]")
        .replace("\"-t\", \"4\",\n  # all", "\"-t\", \"4\"\n  # all")
        + "\n[models.profile.placement]\ngpu_layers = 40\n";
    assert_eq!(work.text(), expected);
    assert!(work.run(&["dry-run", "second"]).stdout.contains("-ngl 40"));
}

#[test]
fn profile_set_write_changes_only_the_lifted_tokens() {
    let work = Workspace::standard();

    let outcome = work.set("first", "sampling.temperature=0.6", &["--write"]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert!(outcome.stdout.contains("written: "), "{}", outcome.stdout);
    let expected = original(&work)
        .replace(
            "  \"--temp\", \"0.8\",    # a hot start\n",
            "  # a hot start\n",
        )
        .replace(
            "\n# the second row\n",
            "\n[models.profile.sampling]\ntemperature = \"0.6\"\n\n# the second row\n",
        );
    assert_eq!(work.text(), expected);
    // What was written loads, and launches the way the dry run showed.
    let dry = work.run(&["dry-run", "first"]);
    assert!(dry.success, "{}", dry.stderr);
    assert!(dry.stdout.contains("--temp 0.6"), "{}", dry.stdout);
    assert!(!dry.stdout.contains("--temp 0.8"), "{}", dry.stdout);
}

#[test]
fn the_ids_in_the_diff_are_the_computed_before_and_after_ids() {
    let work = Workspace::standard();
    // A neutral edit prints the ids the launch has now.
    let now = work.set("first", "sampling.temperature=0.8", &[]);
    let line = now.line("identity unchanged: ");
    let (profile_now, cache_now) = line.split_once(", ").unwrap();
    let profile_now = profile_now.strip_prefix("profile ").unwrap();
    let cache_now = cache_now.strip_prefix("cache ").unwrap();

    let moved = work.set("first", "kv.k=q4_0", &[]);
    let (before, after) = moved.line("profile id: ").split_once(" -> ").unwrap();
    let (cache_before, cache_after) = moved.line("cache identity: ").split_once(" -> ").unwrap();
    assert_eq!((before, cache_before), (profile_now, cache_now));
    assert_ne!(after, before);
    assert_ne!(cache_after, cache_before);

    // Once the edit is written, the launch computes the ids the diff announced.
    assert!(work.set("first", "kv.k=q4_0", &["--write"]).success);
    let written = work.set("first", "sampling.temperature=0.8", &[]);
    assert_eq!(
        written.line("identity unchanged: "),
        format!("profile {after}, cache {cache_after}")
    );
}

#[test]
fn the_profile_id_of_a_row_includes_the_projector_the_catalog_names_whatever_the_engine() {
    let id_of = |projector: &str| {
        let work = Workspace::new(&STRATA_CATALOG.replace("@PROJECTOR@", projector));
        let outcome = work.set("third", "sampling.temperature=0.8", &[]);
        assert!(outcome.success, "{}", outcome.stderr);
        let line = outcome.line("identity unchanged: profile ").to_owned();
        line.split_once(", ").unwrap().0.to_owned()
    };

    let with = id_of("mmproj = \"third-projector.gguf\"\n");
    let without = id_of("");

    // The daemon hashes the projector of the catalog entry, so the id printed here has to: the
    // launch of a Strata row never names it.
    assert_ne!(with, without);
    assert_eq!(with.len(), 32);
}

#[test]
fn sampling_and_max_output_edits_report_identity_unchanged() {
    let work = Workspace::standard();
    let unchanged = |assignment: &str| {
        let outcome = work.set("first", assignment, &[]);
        assert!(outcome.success, "{assignment}: {}", outcome.stderr);
        outcome.line("identity unchanged: ").to_owned()
    };

    let ids = unchanged("sampling.temperature=0.6");
    assert_eq!(unchanged("sampling.top_k=20"), ids);
    assert_eq!(unchanged("max_output_tokens=2000"), ids);
    assert_eq!(unchanged("reasoning.mode=off"), ids);
    let moved = work.set("first", "placement.gpu_layers=40", &[]);
    assert!(moved.success, "{}", moved.stderr);
    assert!(
        !moved.stdout.contains("identity unchanged"),
        "{}",
        moved.stdout
    );
}

#[test]
fn an_edit_on_a_v1_file_is_refused() {
    let v1 = CATALOG
        .replace("schema = 2\n\n", "")
        .replace("[models.profile.speculative]\nmode = \"draft\"\nmodel = \"${model_dir}/typed-draft.gguf\"   # the typed draft\n", "");
    let work = Workspace::new(&v1);
    let before = work.text();
    assert!(!before.contains("schema"));

    let outcome = work.set("first", "sampling.temperature=0.6", &["--write"]);

    assert_eq!(
        outcome.error(),
        format!(
            "error: the catalog {} is schema v1; run `ib migrate`",
            work.catalog.display()
        )
    );
    assert_eq!(work.text(), before);
}

#[test]
fn placeholders_and_comments_survive_a_written_edit() {
    let work = Workspace::standard();
    let root = work.root();

    // An unrelated knob: the raw placeholder, the typed one and every comment stay.
    assert!(work.set("first", "sampling.top_k=20", &["--write"]).success);
    assert!(
        work.set("second", "placement.gpu_layers=40", &["--write"])
            .success
    );
    let text = work.text();
    for kept in [
        "# the catalog\n",
        "# the first row\n",
        "# the second row\n",
        "      # every layer on the GPU\n",
        "# the chat template\n",
        "# the draft\n",
        "# the typed draft\n",
        "\"--model-draft\", \"${model_dir}/draft.gguf\",",
        "model = \"${model_dir}/typed-draft.gguf\"",
    ] {
        assert!(
            text.contains(kept.trim_start()),
            "lost `{kept}` in:\n{text}"
        );
    }
    // The comment of a lifted token stays in the file, on a line of its own.
    assert!(text.contains("  # a hot start\n"), "{text}");
    assert_eq!(
        text.matches(root.as_str()).count(),
        2,
        "the machine path is in [settings] and [backends] only:\n{text}"
    );

    // A lift of the path knob itself: the raw argument goes, the placeholder is written as given.
    let outcome = work.set(
        "first",
        "speculative.model=${model_dir}/other.gguf",
        &["--write"],
    );
    assert!(outcome.success, "{}", outcome.stderr);
    let text = work.text();
    assert!(!text.contains("--model-draft"), "{text}");
    assert!(
        text.contains("model = \"${model_dir}/other.gguf\"\n"),
        "{text}"
    );
    assert_eq!(text.matches(root.as_str()).count(), 2, "{text}");
    // Only the command the person reads shows the expanded path.
    assert!(
        outcome
            .line("after:  ")
            .contains(&format!("{root}/other.gguf")),
        "{}",
        outcome.stdout
    );
}

#[test]
fn an_unknown_field_is_refused_naming_the_known_fields() {
    let work = Workspace::standard();
    let before = work.text();

    let outcome = work.set("first", "sampling.warmth=1", &["--write"]);

    let error = outcome.error();
    assert!(
        error.starts_with("error: model first has no field `sampling.warmth`"),
        "{error}"
    );
    for field in [
        "sampling.temperature",
        "reasoning.mode",
        "reasoning.preserve",
        "placement.gpu_layers",
        "max_output_tokens",
        "slots",
    ] {
        assert!(error.contains(field), "{field} is not in: {error}");
    }
    assert!(
        !error.contains("sampling.preset"),
        "no engine has that field: {error}"
    );
    assert_eq!(work.text(), before);
    // A name without a value is an argument error, not a field.
    let bare = work.set("first", "sampling.temperature", &[]);
    assert_eq!(
        bare.error(),
        "error: `sampling.temperature` is not FIELD=VALUE"
    );
}

/// How a file is framed: its line endings and whether it starts with a byte order mark.
#[derive(Clone, Copy, Debug)]
struct Framing {
    crlf: bool,
    bom: bool,
}

/// `text` as a file with the line endings and the byte order mark of `framing`.
fn framed(text: &str, framing: Framing) -> String {
    let body = if framing.crlf {
        text.replace('\n', "\r\n")
    } else {
        text.to_owned()
    };
    if framing.bom {
        format!("\u{feff}{body}")
    } else {
        body
    }
}

#[test]
fn a_written_edit_keeps_the_files_line_endings_and_byte_order_mark() {
    let multi_line = |text: &str| {
        text.replace(
            "hint = \"test\"",
            "hint = \"\"\"\nfirst line\nsecond line\"\"\"",
        )
    };
    let lf = Workspace::new(&multi_line(CATALOG));
    assert!(
        lf.set("first", "sampling.temperature=0.6", &["--write"])
            .success
    );
    let expected_lf = lf.text();
    assert!(
        expected_lf.contains("[models.profile.sampling]"),
        "{expected_lf}"
    );

    let framings = [(false, true), (true, false), (true, true)];
    for (crlf, bom) in framings {
        let framing = Framing { crlf, bom };
        let text = framed(&multi_line(CATALOG), framing);
        let work = Workspace::new(&text);
        let outcome = work.set("first", "sampling.temperature=0.6", &["--write"]);
        assert!(outcome.success, "{framing:?}: {}", outcome.stderr);
        assert_eq!(
            work.text(),
            framed(&expected_lf.replace(&lf.root(), &work.root()), framing),
            "{framing:?}"
        );
        let bytes = fs::read(&work.catalog).unwrap();
        assert_eq!(bytes.starts_with("\u{feff}".as_bytes()), bom);
        assert_eq!(
            bytes.windows(2).any(|pair| pair == b"\r\n"),
            crlf,
            "{framing:?}"
        );
        assert!(
            !bytes.windows(3).any(|triple| triple == b"\r\r\n"),
            "no doubled carriage return"
        );
        if crlf {
            // Every line feed has its carriage return, the multi-line string's included.
            let lone = bytes
                .iter()
                .enumerate()
                .filter(|(at, byte)| **byte == b'\n' && (*at == 0 || bytes[at - 1] != b'\r'))
                .count();
            assert_eq!(lone, 0);
        }
    }
}

#[test]
fn a_file_whose_last_line_is_open_stays_open() {
    for crlf in [false, true] {
        let framing = Framing { crlf, bom: false };
        let work = Workspace::new(&framed(CATALOG.trim_end(), framing));
        assert!(!work.text().ends_with('\n'));

        let outcome = work.set("second", "sampling.top_k=20", &["--write"]);

        assert!(outcome.success, "{framing:?}: {}", outcome.stderr);
        let after = work.text();
        assert!(!after.ends_with('\n'), "{framing:?}: {after:?}");
        assert!(after.ends_with("top_k = 20"), "{framing:?}: {after:?}");
        assert!(after.contains("top_k = 20"), "{after:?}");
    }
}

#[test]
fn a_value_the_file_states_is_replaced_in_a_file_the_render_would_not_reproduce() {
    let mixed = CATALOG.replacen("key = \"first\"\n", "key = \"first\"\r\n", 1);
    let work = Workspace::new(&mixed);

    let outcome = work.set("second", "speculative.mode=mtp", &["--write"]);

    assert!(outcome.success, "{}", outcome.stderr);
    // Only the value changed: the mixed line endings and every other byte are the file's own.
    let expected = mixed
        .replace("@ROOT@", &work.root())
        .replace("mode = \"draft\"", "mode = \"mtp\"");
    assert_eq!(work.text(), expected);
}

#[test]
fn a_file_with_mixed_line_endings_is_refused_and_left_alone() {
    let mixed = CATALOG.replacen("key = \"first\"\n", "key = \"first\"\r\n", 1);
    let work = Workspace::new(&mixed);
    let before = fs::read(&work.catalog).unwrap();
    let files = work.listing();

    let outcome = work.set("first", "sampling.temperature=0.6", &["--write"]);

    let error = outcome.error();
    assert!(
        error.contains("cannot be rewritten byte for byte")
            && error.contains("nothing was changed"),
        "{error}"
    );
    assert_eq!(fs::read(&work.catalog).unwrap(), before);
    assert_eq!(work.listing(), files);
}

#[test]
fn lifting_the_ceiling_moves_the_rows_context_key_into_the_profile() {
    let work = Workspace::new(&format!("{CATALOG}{VLLM_ROW}"));

    let outcome = work.set("served", "context_per_slot=8192", &["--write"]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert_eq!(outcome.line("lifted from args: "), "context = 16384");
    let text = work.text();
    let row = &text[text.find("key = \"served\"").unwrap()..];
    assert!(!row.contains("context = 16384"), "the key goes: {row}");
    assert!(
        row.contains("[models.profile]\ncontext_per_slot = 8192\n"),
        "{row}"
    );
    // The file loads, and the launch is the one the dry run printed.
    let dry = work.run(&["dry-run", "served"]);
    assert!(dry.success, "{}", dry.stderr);
    assert!(dry.stdout.contains("8192"), "{}", dry.stdout);
}

#[test]
fn a_refused_lift_names_the_field_and_writes_nothing() {
    let work = Workspace::standard();
    let before = work.text();

    // Out of the range the option takes.
    let outcome = work.set("first", "sampling.temperature=7", &["--write"]);
    assert_eq!(
        outcome.error(),
        "error: model first: `7` is not a value of `temperature`"
    );
    // A raw argument of another name sets the same thing later in the command.
    let carrier = Workspace::new(&CATALOG.replace(
        "\"-n\", \"1000\",",
        "\"-n\", \"1000\", \"--chat-template-kwargs\", \"{\\\"enable_thinking\\\": true}\",",
    ));
    let before_carrier = carrier.text();
    let outcome = carrier.set("first", "reasoning.mode=off", &["--write"]);
    assert!(
        outcome.error().contains("--chat-template-kwargs"),
        "{}",
        outcome.stderr
    );
    assert_eq!(work.text(), before);
    assert_eq!(carrier.text(), before_carrier);
}

#[test]
fn an_edit_that_changes_nothing_writes_nothing() {
    let work = Workspace::standard();
    assert!(
        work.set("second", "placement.gpu_layers=40", &["--write"])
            .success
    );
    let before = work.text();

    let outcome = work.set("second", "placement.gpu_layers=40", &["--write"]);

    assert!(outcome.success, "{}", outcome.stderr);
    assert_eq!(
        outcome.stdout,
        "second: placement.gpu_layers is already 40; nothing to change\n"
    );
    assert_eq!(work.text(), before);
}

#[test]
fn an_unknown_model_and_a_missing_command_are_refused() {
    let work = Workspace::standard();
    let before = work.text();

    // The same words `ib dry-run` finds for a model that is not in the catalog.
    let unknown = work.set("nothing-like-it", "sampling.top_k=20", &["--write"]);
    let as_dry_run = work.run(&["dry-run", "nothing-like-it"]);
    assert_eq!(unknown.error(), as_dry_run.stderr.trim_end());
    let none = work.run(&["profile"]);
    assert_eq!(
        none.error(),
        "error: profile needs a command; the only one is `set KEY FIELD=VALUE [--write]`"
    );
    let other = work.run(&["profile", "unset", "first", "x=1"]);
    assert_eq!(
        other.error(),
        "error: unknown profile command: unset; the only one is `set KEY FIELD=VALUE [--write]`"
    );
    let short = work.run(&["profile", "set", "first"]);
    assert_eq!(
        short.error(),
        "error: profile set needs KEY FIELD=VALUE [--write]"
    );
    let extra = work.set("first", "sampling.top_k=20", &["surplus"]);
    assert_eq!(
        extra.error(),
        "error: unexpected argument to profile set: surplus"
    );
    assert_eq!(work.text(), before);
}

/// A user catalog with the row `first` (so it wins over the catalog's) and a row of its own.
const USER_CATALOG: &str = r#"schema = 2

[[models]]
key = "first"
file = "first.gguf"
alias = "first"
purpose = "test"
context = 2048
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["--temp", "0.1"]

[[models]]
key = "mine"
file = "first.gguf"
alias = "mine"
purpose = "test"
context = 2048
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["--temp", "0.1"]
"#;

#[test]
fn a_row_the_user_catalog_defines_is_not_edited_in_the_shared_catalog() {
    let work = Workspace::standard();
    work.dir
        .write("cfg/inference-brain/catalog.toml", USER_CATALOG);
    let config_home = work.dir.join("cfg");
    let environment = [("XDG_CONFIG_HOME", config_home.to_str().unwrap())];
    let before = work.text();
    let set = |key: &str| {
        work.run_with(
            &environment,
            &["profile", "set", key, "sampling.temperature=0.6", "--write"],
        )
    };

    // The user catalog wins over the row of the shared one: the edit would change nothing.
    assert_eq!(
        set("first").error(),
        "error: model first is also defined in the user catalog, which wins over the catalog being edited; nothing was changed"
    );
    // A row that only the user catalog has is not in the file to edit.
    assert_eq!(
        set("mine").error(),
        "error: model mine is defined in the user catalog, not in the catalog being edited"
    );
    // Another row of the shared catalog is edited as usual.
    assert!(set("second").success);
    assert_ne!(work.text(), before);
}

#[test]
fn a_kv_stated_as_one_string_becomes_a_table_when_one_side_is_set() {
    let text = CATALOG.replace(
        "[models.profile.speculative]\nmode",
        "[models.profile]\nkv = \"f16\"\n\n[models.profile.speculative]\nmode",
    );
    let work = Workspace::new(&text);

    let outcome = work.set("second", "kv.v=turbo4", &["--write"]);

    assert!(outcome.success, "{}", outcome.stderr);
    let after = work.text();
    assert!(!after.contains("kv = \"f16\""), "{after}");
    assert!(
        after.contains("[models.profile.kv]\nk = \"f16\"\nv = \"turbo4\"\n"),
        "{after}"
    );
    assert!(
        work.run(&["dry-run", "second"])
            .stdout
            .contains("-ctv turbo4")
    );
}

#[test]
fn a_catalog_with_an_inline_array_of_rows_is_edited_in_place() {
    let inline = |args: &str, profile: &str| {
        format!(
            "schema = 2\nmodels = [\n  {{ key = \"a\", file = \"first.gguf\", alias = \"a\", purpose = \"t\", context = 4096, quant = \"Q4\", kv = \"q8\", backend = \"llama-cpp\", backend_kind = \"llama-cpp\", hint = \"t\", args = [{args}]{profile} }},\n]\n\n[settings]\ndefault_model = \"a\"\ndefault_preset = \"balanced\"\ndefault_port = 18081\nmodel_dir = \"@ROOT@\"\nprompt_cache = false\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"@ROOT@/bin/llama-server\"\n\n[presets.balanced]\nargs = []\n"
        )
    };
    let work = Workspace::new(&inline(
        "\"-ngl\", \"99\", \"--jinja\"",
        ", profile = { slots = 2 }",
    ));

    let lines = work.text().lines().count();

    let outcome = work.set("a", "placement.gpu_layers=40", &["--write"]);

    assert!(outcome.success, "{}", outcome.stderr);
    // The row stays one inline table: its arguments lose the lifted pair and its profile gains
    // the field (a space before the comma is how the inline table is rendered).
    let after = work.text();
    let row = after.lines().nth(2).unwrap();
    assert!(row.contains("args = [\"--jinja\"]"), "{row}");
    assert!(
        row.contains("profile = { slots = 2 , placement = { gpu_layers = 40 } } },"),
        "{row}"
    );
    assert_eq!(after.lines().count(), lines, "{after}");
    assert!(work.run(&["dry-run", "a"]).stdout.contains("-ngl 40"));
}

#[test]
fn a_switch_field_is_written_as_a_boolean_that_loads_and_reads_back() {
    // `reasoning.preserve` is a TOML boolean; the cell speaks `on` and `off`.
    let flag = "  \"--reasoning-preserve\",   # keep the thinking\n";
    let text = CATALOG.replace(
        "  \"--jinja\",          # the chat template\n",
        &format!("  \"--jinja\",          # the chat template\n{flag}"),
    );
    let work = Workspace::new(&text);

    // A lone raw flag is lifted; neither identity reads the option, so the diff says so.
    let dry = work.set("first", "reasoning.preserve=true", &[]);
    assert!(dry.success, "{}", dry.stderr);
    assert_eq!(dry.line("lifted from args: "), "--reasoning-preserve");
    assert!(dry.line("after:  ").contains("--reasoning-preserve"));
    assert!(
        dry.stdout.contains("identity unchanged: "),
        "{}",
        dry.stdout
    );

    let outcome = work.set("first", "reasoning.preserve=true", &["--write"]);
    assert!(outcome.success, "{}", outcome.stderr);
    let after = work.text();
    assert!(
        after.contains("\n[models.profile.reasoning]\npreserve = true\n"),
        "{after}"
    );
    assert_eq!(after.matches("--reasoning-preserve").count(), 0, "{after}");
    assert!(
        after.contains("  # keep the thinking\n"),
        "the comment stays: {after}"
    );
    let launch = work.run(&["dry-run", "first"]);
    assert!(launch.success, "{}", launch.stderr);
    assert!(
        launch.stdout.contains(" --reasoning-preserve "),
        "{}",
        launch.stdout
    );
}

#[test]
fn a_switch_is_replaced_where_it_stands_and_a_row_without_one_gets_it() {
    let work = Workspace::standard();
    let on = work.set("first", "reasoning.preserve=true", &["--write"]);
    assert!(on.success, "{}", on.stderr);
    let off = work.set("first", "reasoning.preserve=false", &["--write"]);
    assert!(off.success, "{}", off.stderr);
    assert!(work.text().contains("\npreserve = false\n"));
    assert!(
        work.run(&["dry-run", "first"])
            .stdout
            .contains("--no-reasoning-preserve")
    );
    let again = work.set("first", "reasoning.preserve=off", &["--write"]);
    assert!(
        again.stdout.contains("nothing to change"),
        "{}",
        again.stdout
    );

    // A row without the flag gets the key as well.
    let none = work.set("second", "reasoning.preserve=on", &["--write"]);
    assert!(none.success, "{}", none.stderr);
    assert!(
        none.stdout.contains("identity unchanged: "),
        "{}",
        none.stdout
    );
    assert!(
        work.text()
            .contains("[models.profile.reasoning]\npreserve = true\n")
    );
    assert!(work.run(&["dry-run", "second"]).success);
    // Neither a word of the cells nor a boolean: refused by the lift, nothing written.
    let before = work.text();
    let bad = work.set("second", "reasoning.preserve=maybe", &["--write"]);
    assert_eq!(
        bad.error(),
        "error: model second: `maybe` is not a value of `preserve`"
    );
    assert_eq!(work.text(), before);
}

/// One `FIELD=VALUE` per field a llama.cpp row can take, with the raw arguments of the row that
/// state some of them.
const EVERY_FIELD: &[&str] = &[
    "context_per_slot=2048",
    "slots=2",
    "slot_policy=shared_pool",
    "kv_pool=2048",
    "placement.gpu_layers=all",
    "placement.mode=fit",
    "placement.offload_rules=blk.0.ffn=CPU",
    "placement.moe_experts_in_ram=12",
    "placement.moe_experts_in_ram=all",
    "kv.k=q8_0",
    "kv.v=q8_0",
    "speculative.mode=mtp",
    "speculative.depth=3",
    "speculative.depth_min=1",
    "speculative.p_min=0.5",
    "speculative.model=${model_dir}/x.gguf",
    "speculative.ngram_match=4",
    "speculative.ngram_min=1",
    "speculative.ngram_max=8",
    "reasoning.mode=off",
    "reasoning.budget=0",
    "reasoning.preserve=true",
    "sampling.temperature=0.6",
    "sampling.top_k=20",
    "sampling.top_p=0.9",
    "sampling.min_p=0.05",
    "sampling.repeat_penalty=1.1",
    "sampling.presence_penalty=0.5",
    "sampling.frequency_penalty=0.5",
    "vision.projector=off",
    "max_output_tokens=512",
    "prefill_chunk=256",
    "rope.scaling=yarn",
    "rope.scale=2",
    "rope.original_context=4096",
];

/// The assignments above that llama.cpp refuses, and what the refusal says.
const REFUSED: &[(&str, &str)] = &[
    ("slot_policy=shared_pool", "state the count first"),
    ("kv_pool=2048", "has no field `kv_pool`"),
    ("placement.mode=fit", "rule R-03"),
    ("rope.scale=2", "rule R-16"),
    ("rope.original_context=4096", "rule R-16"),
];

#[test]
fn every_field_writes_a_catalog_that_loads_or_is_refused_with_nothing_changed() {
    for assignment in EVERY_FIELD {
        let work = Workspace::standard();
        let before = work.text();

        let outcome = work.set("first", assignment, &["--write"]);

        let refused = REFUSED.iter().find(|(refused, _)| refused == assignment);
        if let Some((_, reason)) = refused {
            assert!(
                outcome.error().contains(reason),
                "{assignment}: {}",
                outcome.stderr
            );
            assert_eq!(work.text(), before, "{assignment}");
            continue;
        }
        assert!(outcome.success, "{assignment}: {}", outcome.stderr);
        assert_ne!(work.text(), before, "{assignment}");
        let dry = work.run(&["dry-run", "first"]);
        assert!(dry.success, "{assignment}: {}", dry.stderr);
        // What was written says the same thing again.
        let again = work.set("first", assignment, &[]);
        assert!(again.success, "{assignment}: {}", again.stderr);
        assert!(
            again.stdout.contains("nothing to change"),
            "{assignment} is a fixed point: {}",
            again.stdout
        );
    }
}

/// One row for each of three more engines, with a raw argument or two that the lifts can move.
const OTHER_ENGINES: &str = r#"
[backends.ninfer]
kind = "ninfer"
program = "@ROOT@/bin/ninfer"

[backends.vllm]
kind = "vllm"
program = "@ROOT@/bin/vllm"

[backends.freetoken]
kind = "freetoken"
program = "@ROOT@/bin/freetoken"

[[models]]
key = "ninfer-row"
file = "x.ninfer"
alias = "ninfer-row"
purpose = "test"
context = 32768
quant = "NVFP4"
kv = "FP8"
backend = "ninfer"
backend_kind = "ninfer"
hint = "test"
args = ["--max-concurrency", "4", "--kv-capacity", "262144"]

[[models]]
key = "vllm-row"
file = "unused.gguf"
model_ref = "example/model"
alias = "vllm-row"
purpose = "test"
context = 4096
quant = "Q4"
kv = "auto"
backend = "vllm"
backend_kind = "vllm"
hint = "test"
args = ["--max-num-seqs", "8", "--temperature", "0.7"]

[[models]]
key = "freetoken-row"
file = "x.ftw"
alias = "freetoken-row"
purpose = "test"
context = 4096
quant = "NVFP4"
kv = "native"
backend = "freetoken"
backend_kind = "freetoken"
hint = "test"
args = ["--max-running-requests", "4"]
"#;

/// A value for the field `name` that some engine takes.
fn sample(name: &str) -> &'static str {
    match name {
        "context_per_slot" | "rope.original_context" | "speculative.ngram_match" => "4096",
        "slots" => "2",
        "slot_policy" => "shared_pool",
        "kv_pool" => "auto",
        "placement.gpu_layers" => "all",
        "placement.mode" => "manual",
        "placement.offload_rules" => "blk.0.ffn=CPU",
        "placement.moe_experts_in_ram" | "speculative.depth" => "8",
        "kv.k" | "kv.v" | "kv" => "q8_0",
        "speculative.mode" => "mtp",
        "speculative.depth_min" | "speculative.ngram_min" | "speculative.ngram_max" => "2",
        "speculative.model" => "${model_dir}/draft.gguf",
        "reasoning.mode" => "off",
        "reasoning.budget" | "sampling.min_p" | "sampling.presence_penalty" => "0",
        "vision.projector" => "off",
        "reasoning.preserve" => "true",
        "max_output_tokens" | "prefill_chunk" | "sampling.top_k" => "20",
        "rope.scaling" => "yarn",
        "rope.scale" => "2",
        _ => "0.5",
    }
}

/// The fields a row's engine takes, as the refusal of an unknown one lists them.
fn fields_of(work: &Workspace, key: &str) -> Vec<String> {
    let refusal = work.set(key, "no.such.field=1", &[]);
    let list = refusal.error().split("are: ").nth(1).unwrap();
    list.split(", ").map(str::to_owned).collect()
}

#[test]
fn no_field_of_any_engine_breaks_the_rewrite_of_its_row() {
    let catalog = format!("{CATALOG}{OTHER_ENGINES}");
    // Nothing a rewrite does wrong: a refusal for a rule of the engine or of the lift is fine.
    let ours = [
        "does not read back",
        "TOML parse error",
        "cannot take the edit",
        "invalid type",
        "parse the catalog",
        "exactly once",
        "is not a list",
        "is not a table",
    ];
    let mut written = 0;
    for key in ["first", "ninfer-row", "vllm-row", "freetoken-row"] {
        let fields = fields_of(&Workspace::new(&catalog), key);
        assert!(fields.len() >= 3, "{key}: {fields:?}");
        for field in fields {
            let assignment = format!("{field}={}", sample(&field));
            let work = Workspace::new(&catalog);
            let before = work.text();

            let outcome = work.set(key, &assignment, &["--write"]);

            if !outcome.success {
                let error = outcome.error();
                assert!(
                    ours.iter().all(|bad| !error.contains(bad)),
                    "{key} {assignment}: {error}"
                );
                assert_eq!(work.text(), before, "{key} {assignment}");
                continue;
            }
            written += 1;
            let dry = work.run(&["dry-run", key]);
            assert!(dry.success, "{key} {assignment}: {}", dry.stderr);
            let again = work.set(key, &assignment, &[]);
            assert!(
                again.stdout.contains("nothing to change"),
                "{key} {assignment} is a fixed point: {}{}",
                again.stdout,
                again.stderr
            );
        }
    }
    assert!(written >= 40, "only {written} edits were written");
}
