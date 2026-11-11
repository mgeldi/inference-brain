//! The refusals of the six builders, text for text, so that the shared validation steps in
//! `backends::common` keep saying exactly what each backend said before they were shared. Each
//! row changes a valid fixture just enough to hit one refusal.
use super::*;
use crate::units::Port;

type Tweak = fn(&mut Config, &mut LaunchRequest);

fn refusal(mut config: Config, mut request: LaunchRequest, tweak: Tweak) -> String {
    tweak(&mut config, &mut request);
    build_command(&config, &request).unwrap_err().to_string()
}

fn assert_refusals(
    name: &str,
    table: &[(&str, Tweak, &str)],
    base: impl Fn() -> (Config, LaunchRequest),
) {
    for (case, tweak, expected) in table {
        let (config, request) = base();
        assert_eq!(
            refusal(config, request, *tweak),
            *expected,
            "{name}: {case}"
        );
    }
}

const UNKNOWN_PRESET: &str = "unknown preset: nope";

fn with_preset(request: &mut LaunchRequest) {
    request.preset = "nope".into();
}

#[test]
fn llama_cpp_and_vllm_refuse_an_unknown_preset() {
    let root = TempDir::new("backends-errors");
    for key in ["llama-test", "vllm-test"] {
        let mut request = request(key, "balanced", None, &[]);
        with_preset(&mut request);
        assert_eq!(
            build_command(&catalog(&root), &request)
                .unwrap_err()
                .to_string(),
            UNKNOWN_PRESET,
            "{key}"
        );
    }
}

#[test]
fn llama_cpp_and_vllm_refuse_a_missing_backend_runtime() {
    let root = TempDir::new("backends-errors");
    for key in ["llama-test", "vllm-test"] {
        let mut config = catalog(&root);
        model_mut(&mut config, key).backend_runtime = "ghost".into();

        let error = build_command(&config, &request(key, "balanced", None, &[])).unwrap_err();

        assert_eq!(
            error.to_string(),
            format!("model `{key}` references missing backend runtime `ghost`"),
            "{key}"
        );
    }
}

/// A command with a missing backend runtime and an argument the backend refuses: the argument
/// is what the error says. The program is resolved when the command is assembled, after every
/// check of the arguments.
fn assert_argument_error_comes_first(
    name: &str,
    (mut config, mut request): (Config, LaunchRequest),
    key: &str,
    argument_error: Tweak,
    expected: &str,
) {
    argument_error(&mut config, &mut request);
    model_mut(&mut config, key).backend_runtime = "ghost".into();

    let error = build_command(&config, &request).unwrap_err();

    assert_eq!(error.to_string(), expected, "{name}");
}

#[test]
fn an_argument_error_is_reported_before_a_missing_runtime_by_every_backend() {
    let root = TempDir::new("backends-errors");
    let plain = |key: &str| (catalog(&root), request(key, "balanced", None, &[]));
    let reserved_host: Tweak = |_, r| r.extra_args = strings(&["--host", "x"]);
    let reserved_port: Tweak = |_, r| r.extra_args = strings(&["--port", "1"]);
    assert_argument_error_comes_first(
        "llama.cpp",
        plain("llama-test"),
        "llama-test",
        |_, r| with_preset(r),
        UNKNOWN_PRESET,
    );
    assert_argument_error_comes_first(
        "vllm",
        plain("vllm-test"),
        "vllm-test",
        |_, r| with_preset(r),
        UNKNOWN_PRESET,
    );
    assert_argument_error_comes_first(
        "freetoken",
        plain("freetoken-test"),
        "freetoken-test",
        reserved_host,
        "request arguments cannot override reserved FreeToken option `--host`",
    );
    assert_argument_error_comes_first(
        "ninfer",
        plain("ninfer-test"),
        "ninfer-test",
        reserved_host,
        "request arguments cannot override reserved NInfer option `--host`",
    );
    assert_argument_error_comes_first(
        "strata",
        strata_base(&root),
        "llama-test",
        reserved_port,
        "request arguments cannot override reserved Strata option `--port`",
    );
    assert_argument_error_comes_first(
        "polystrata",
        polystrata_base(&root),
        "polystrata-test",
        reserved_host,
        "request arguments cannot override reserved PolyStrata option `--host`",
    );
}

#[test]
fn freetoken_refusals_are_unchanged() {
    let root = TempDir::new("backends-errors");
    let base = || {
        (
            catalog(&root),
            request("freetoken-test", "balanced", None, &[]),
        )
    };
    let table: &[(&str, Tweak, &str)] = &[
        ("preset", |_, r| with_preset(r), "unknown preset: nope"),
        (
            "reserved in model",
            |c, _| model_mut(c, "freetoken-test").args = strings(&["--host", "x"]),
            "model arguments cannot override reserved FreeToken option `--host`",
        ),
        (
            "reserved inline in preset",
            |c, _| {
                c.presets
                    .get_mut("balanced")
                    .unwrap()
                    .push("--port=1".into())
            },
            "preset arguments cannot override reserved FreeToken option `--port`",
        ),
        (
            "reserved abbreviation",
            |_, r| r.extra_args = strings(&["--ho", "x"]),
            "request arguments cannot override reserved FreeToken option `--host`",
        ),
        (
            "abbreviation of several reserved",
            |_, r| r.extra_args = strings(&["--m", "x"]),
            "request arguments cannot override reserved FreeToken option `--model`",
        ),
        (
            "first reserved argument wins",
            |_, r| r.extra_args = strings(&["--port", "1", "--host", "x"]),
            "request arguments cannot override reserved FreeToken option `--port`",
        ),
        (
            "process group escape",
            |_, r| r.extra_args = strings(&["--shell-mode"]),
            "request option `--shell-mode` is not compatible with supervised FreeToken because `--shell-mode` escapes the Inference Brain process group",
        ),
        (
            "process group escape abbreviation",
            |_, r| r.extra_args = strings(&["--shell=1"]),
            "request option `--shell` is not compatible with supervised FreeToken because `--shell-mode` escapes the Inference Brain process group",
        ),
        (
            "llama only",
            |_, r| r.extra_args = strings(&["-c", "4096"]),
            "request option `-c` is not compatible with FreeToken",
        ),
        (
            "llama only inline",
            |c, _| model_mut(c, "freetoken-test").args = strings(&["--parallel=2"]),
            "model option `--parallel` is not compatible with FreeToken",
        ),
        (
            "reserved before llama only",
            |_, r| r.extra_args = strings(&["-t", "2", "--host", "x"]),
            "request arguments cannot override reserved FreeToken option `--host`",
        ),
        (
            "model before request",
            |c, r| {
                model_mut(c, "freetoken-test").args = strings(&["-t", "2"]);
                r.extra_args = strings(&["--host", "x"]);
            },
            "model option `-t` is not compatible with FreeToken",
        ),
        (
            "blank alias",
            |c, _| model_mut(c, "freetoken-test").alias = " , ".into(),
            "FreeToken model `freetoken-test` requires a non-empty alias",
        ),
        (
            "blank served id",
            |c, _| model_mut(c, "freetoken-test").served_model_id = Some("  ".into()),
            "FreeToken model `freetoken-test` requires a non-empty served_model_id when configured",
        ),
        (
            "port zero",
            |_, r| r.port = Some(Port::from(0)),
            "FreeToken option `--port` must be in 1..=65535, got `0`",
        ),
        (
            "missing runtime",
            |c, _| model_mut(c, "freetoken-test").backend_runtime = "ghost".into(),
            "model `freetoken-test` references missing backend runtime `ghost`",
        ),
    ];
    assert_refusals("freetoken", table, base);
}

#[test]
fn ninfer_refusals_are_unchanged() {
    let root = TempDir::new("backends-errors");
    let base = || {
        (
            catalog(&root),
            request("ninfer-test", "balanced", None, &[]),
        )
    };
    let table: &[(&str, Tweak, &str)] = &[
        ("preset", |_, r| with_preset(r), "unknown preset: nope"),
        (
            "reserved in model",
            |c, _| model_mut(c, "ninfer-test").args = strings(&["--host", "x"]),
            "model arguments cannot override reserved NInfer option `--host`",
        ),
        (
            "reserved inline in request",
            |_, r| r.extra_args = strings(&["--model-id=x"]),
            "request arguments cannot override reserved NInfer option `--model-id`",
        ),
        (
            "first reserved option in table order wins",
            |_, r| r.extra_args = strings(&["--port", "1", "--host", "x"]),
            "request arguments cannot override reserved NInfer option `--host`",
        ),
        (
            "request log is reserved",
            |c, _| {
                c.presets
                    .get_mut("balanced")
                    .unwrap()
                    .extend(strings(&["--request-log-jsonl", "x"]))
            },
            "preset arguments cannot override reserved NInfer option `--request-log-jsonl`",
        ),
        (
            "llama only",
            |_, r| r.extra_args = strings(&["-t", "2"]),
            "request option `-t` is not compatible with NInfer",
        ),
        (
            "llama only inline",
            |c, _| model_mut(c, "ninfer-test").args = strings(&["--alias=x"]),
            "model option `--alias` is not compatible with NInfer",
        ),
        (
            "reserved before llama only",
            |_, r| r.extra_args = strings(&["-t", "2", "--host", "x"]),
            "request arguments cannot override reserved NInfer option `--host`",
        ),
        (
            "max context without value",
            |_, r| r.extra_args = strings(&["--max-context"]),
            "NInfer option `--max-context` requires a value",
        ),
        (
            "max context followed by an option",
            |_, r| r.extra_args = strings(&["--max-context", "--verbose"]),
            "NInfer option `--max-context` requires a value",
        ),
        (
            "max context empty inline",
            |_, r| r.extra_args = strings(&["--max-context="]),
            "NInfer option `--max-context` requires a value",
        ),
        (
            "max context not a number",
            |_, r| r.extra_args = strings(&["--max-context", "big"]),
            "NInfer option `--max-context` must be in 1..=2147483647, got `big`",
        ),
        (
            "max context zero",
            |_, r| r.extra_args = strings(&["--max-context=0"]),
            "NInfer option `--max-context` must be in 1..=2147483647, got `0`",
        ),
        (
            "max context too large",
            |_, r| r.extra_args = strings(&["--max-context", "2147483648"]),
            "NInfer option `--max-context` must be in 1..=2147483647, got `2147483648`",
        ),
        (
            "model context zero",
            |c, _| model_mut(c, "ninfer-test").context = 0,
            "NInfer option `--max-context` must be in 1..=2147483647, got `0`",
        ),
        (
            "kv capacity not a number",
            |_, r| r.extra_args = strings(&["--kv-capacity", "lots"]),
            "NInfer option `--kv-capacity` must be in 1..=2147483647, got `lots`",
        ),
        (
            "kv capacity below context",
            |_, r| r.extra_args = strings(&["--kv-capacity", "100"]),
            "NInfer `--kv-capacity` (100) must be at least `--max-context` (4096)",
        ),
        (
            "kv capacity without value",
            |c, _| model_mut(c, "ninfer-test").args = strings(&["--kv-capacity"]),
            "NInfer option `--kv-capacity` requires a value",
        ),
        (
            "blank alias",
            |c, _| model_mut(c, "ninfer-test").alias = ",".into(),
            "NInfer model `ninfer-test` requires a non-empty alias",
        ),
        (
            "blank served id",
            |c, _| model_mut(c, "ninfer-test").served_model_id = Some(" ".into()),
            "NInfer model `ninfer-test` requires a non-empty served_model_id when configured",
        ),
        (
            "port zero",
            |_, r| r.port = Some(Port::from(0)),
            "NInfer option `--port` must be in 1..=65535, got `0`",
        ),
        (
            "missing runtime",
            |c, _| model_mut(c, "ninfer-test").backend_runtime = "ghost".into(),
            "model `ninfer-test` references missing backend runtime `ghost`",
        ),
    ];
    assert_refusals("ninfer", table, base);
}

#[test]
fn ninfer_does_not_read_abbreviations_as_reserved_options() {
    let root = TempDir::new("backends-errors");
    let command = build_command(
        &catalog(&root),
        &request("ninfer-test", "balanced", None, &["--ho", "x"]),
    )
    .unwrap();
    assert_eq!(command.args.last().map(String::as_str), Some("x"));
}

/// A refusal from the Strata family, with the runtime and request they need to get that far.
fn strata_base(root: &TempDir) -> (Config, LaunchRequest) {
    (
        strata_config(root),
        request("llama-test", "balanced", Some(18082), &[]),
    )
}

#[test]
fn strata_refusals_are_unchanged() {
    let root = TempDir::new("backends-errors");
    let table: &[(&str, Tweak, &str)] = &[
        ("preset", |_, r| with_preset(r), "unknown preset: nope"),
        (
            "reserved in model",
            |c, _| model_mut(c, "llama-test").args.push("--host".into()),
            "model arguments cannot override reserved Strata option `--host`",
        ),
        (
            "reserved inline in preset",
            |c, _| {
                c.presets
                    .get_mut("balanced")
                    .unwrap()
                    .push("--model=x".into())
            },
            "preset arguments cannot override reserved Strata option `--model`",
        ),
        (
            "reserved in request",
            |_, r| r.extra_args = strings(&["--port", "1"]),
            "request arguments cannot override reserved Strata option `--port`",
        ),
        (
            "unsupported in preset",
            |c, _| {
                c.presets
                    .get_mut("balanced")
                    .unwrap()
                    .push("--bogus".into())
            },
            "preset option `--bogus` is not supported by supervised Strata",
        ),
        (
            "flag with an inline value",
            |_, r| r.extra_args = strings(&["--vision=1"]),
            "request option `--vision` is not supported by supervised Strata",
        ),
        (
            "value option at the end",
            |_, r| r.extra_args = strings(&["--spec"]),
            "request Strata option `--spec` requires a value",
        ),
        (
            "value option followed by an option",
            |_, r| r.extra_args = strings(&["--spec", "--vision"]),
            "request Strata option `--spec` requires a value",
        ),
        (
            "empty inline value",
            |_, r| r.extra_args = strings(&["--pack="]),
            "request Strata option `--pack` requires a value",
        ),
        (
            "negative number is a value",
            |_, r| r.extra_args = strings(&["--temperature", "-1"]),
            "invalid Strata option `--temperature` value `-1`",
        ),
        (
            "invalid choice",
            |_, r| r.extra_args = strings(&["--kv", "fp16"]),
            "invalid Strata option `--kv` value `fp16`",
        ),
        (
            "invalid number",
            |_, r| r.extra_args = strings(&["--top-k", "99"]),
            "invalid Strata option `--top-k` value `99`",
        ),
        (
            "invalid against the context",
            |_, r| r.extra_args = strings(&["--default-max-tokens", "262144"]),
            "invalid Strata option `--default-max-tokens` value `262144`",
        ),
        (
            "unknown expert profile kind",
            |_, r| r.extra_args = strings(&["--expert-profile-kind=other"]),
            "invalid Strata option `--expert-profile-kind` value `other`",
        ),
        (
            "missing pack",
            |c, _| {
                model_mut(c, "llama-test")
                    .args
                    .retain(|a| !a.contains("pack") && a != "--pack")
            },
            "Strata requires `--pack`",
        ),
        (
            "table without embedding",
            |_, r| r.extra_args = strings(&["--ple-file", "x"]),
            "Strata options `--ple-file` and `--embd-file` must be given together",
        ),
        (
            "embedding without table",
            |_, r| r.extra_args = strings(&["--embd-file=x"]),
            "Strata options `--ple-file` and `--embd-file` must be given together",
        ),
        (
            "missing backend runtime",
            |c, _| model_mut(c, "llama-test").backend_runtime = "ghost".into(),
            "model `llama-test` references missing backend runtime `ghost`",
        ),
        (
            "runtime without directory",
            |c, _| c.backends.get_mut("strata").unwrap().runtime_dir = None,
            "Strata runtime `strata` requires runtime_dir separately from its Python program",
        ),
        (
            "context zero",
            |c, _| {
                let model = model_mut(c, "llama-test");
                model.context = 0;
                model.args.retain(|a| {
                    a != "--kv-resident"
                        && a != "32768"
                        && a != "--default-max-tokens"
                        && a != "100000"
                });
            },
            "Strata context must be greater than zero",
        ),
        (
            "blank served id",
            |c, _| model_mut(c, "llama-test").served_model_id = Some(" ".into()),
            "Strata model `llama-test` requires a non-empty served_model_id or alias",
        ),
        (
            "port zero",
            |_, r| r.port = Some(Port::from(0)),
            "Strata port must be in 1..=65535",
        ),
        (
            "vision without projector",
            |c, _| model_mut(c, "llama-test").mmproj = None,
            "Strata model `llama-test` enables vision but has no mmproj",
        ),
        (
            "vision without image budget",
            |c, _| {
                let args = &mut model_mut(c, "llama-test").args;
                let at = args.iter().position(|a| a == "--image-max-tokens").unwrap();
                args.drain(at..at + 2);
            },
            "Strata requires `--image-max-tokens`",
        ),
        (
            "vision without reserve",
            |c, _| {
                let args = &mut model_mut(c, "llama-test").args;
                let at = args.iter().position(|a| a == "--vram-reserve-mib").unwrap();
                args.drain(at..at + 2);
            },
            "Strata requires `--vram-reserve-mib`",
        ),
    ];
    assert_refusals("strata", table, || strata_base(&root));
}

#[test]
fn a_strata_row_without_mtp_is_no_refusal() {
    // `--mtp` is optional: the engine then runs without the draft layer (upstream's `--mtp off`).
    let root = TempDir::new("backends-errors");
    let (mut config, request) = strata_base(&root);
    let args = &mut model_mut(&mut config, "llama-test").args;
    let at = args.iter().position(|a| a == "--mtp").unwrap();
    args.drain(at..at + 2);
    let command = build_command(&config, &request).expect("a row without --mtp builds");
    assert!(!command.args.iter().any(|a| a == "--mtp"), "{command:?}");
}

fn polystrata_base(root: &TempDir) -> (Config, LaunchRequest) {
    (
        polystrata_config(root),
        request("polystrata-test", "balanced", Some(18083), &[]),
    )
}

#[test]
fn polystrata_refusals_are_unchanged() {
    let root = TempDir::new("backends-errors");
    let table: &[(&str, Tweak, &str)] = &[
        ("preset", |_, r| with_preset(r), "unknown preset: nope"),
        (
            "reserved in model",
            |c, _| model_mut(c, "polystrata-test").args.push("--host".into()),
            "model arguments cannot override reserved PolyStrata option `--host`",
        ),
        (
            "reserved inline in preset",
            |c, _| {
                c.presets
                    .get_mut("balanced")
                    .unwrap()
                    .push("--log=x".into())
            },
            "preset arguments cannot override reserved PolyStrata option `--log`",
        ),
        (
            "expert-skipping option",
            |_, r| r.extra_args = strings(&["--skip-weight", "1"]),
            "request arguments cannot override reserved PolyStrata option `--skip-weight`",
        ),
        (
            "unsupported in request",
            |_, r| r.extra_args = strings(&["--bogus"]),
            "request option `--bogus` is not supported by supervised PolyStrata",
        ),
        (
            "flag with an inline value",
            |_, r| r.extra_args = strings(&["--no-draft=1"]),
            "request option `--no-draft` is not supported by supervised PolyStrata",
        ),
        (
            "value option at the end",
            |_, r| r.extra_args = strings(&["--threads"]),
            "request PolyStrata option `--threads` requires a value",
        ),
        (
            "value option followed by an option",
            |_, r| r.extra_args = strings(&["--threads", "--any-node"]),
            "request PolyStrata option `--threads` requires a value",
        ),
        (
            "empty inline value",
            |_, r| r.extra_args = strings(&["--tokenizer="]),
            "request PolyStrata option `--tokenizer` requires a value",
        ),
        (
            "negative number is a value",
            |_, r| r.extra_args = strings(&["--temperature", "-1"]),
            "invalid PolyStrata option `--temperature` value `-1`",
        ),
        (
            "threads out of range",
            |_, r| r.extra_args = strings(&["--threads", "0"]),
            "invalid PolyStrata option `--threads` value `0`",
        ),
        (
            "prompt batch out of range",
            |_, r| r.extra_args = strings(&["--prompt-batch=5000"]),
            "invalid PolyStrata option `--prompt-batch` value `5000`",
        ),
        (
            "window out of range",
            |_, r| r.extra_args = strings(&["--window", "17"]),
            "invalid PolyStrata option `--window` value `17`",
        ),
        (
            "expert swaps out of range",
            |_, r| r.extra_args = strings(&["--expert-swaps", "65"]),
            "invalid PolyStrata option `--expert-swaps` value `65`",
        ),
        (
            "stage size zero",
            |_, r| r.extra_args = strings(&["--stage-mib", "0"]),
            "invalid PolyStrata option `--stage-mib` value `0`",
        ),
        (
            "cpu share out of range",
            |_, r| r.extra_args = strings(&["--cpu-share", "1.5"]),
            "invalid PolyStrata option `--cpu-share` value `1.5`",
        ),
        (
            "reasoning effort",
            |_, r| r.extra_args = strings(&["--reasoning-effort", "max"]),
            "invalid PolyStrata option `--reasoning-effort` value `max`",
        ),
        (
            "max tokens against the context",
            |_, r| r.extra_args = strings(&["--default-max-tokens", "131072"]),
            "invalid PolyStrata option `--default-max-tokens` value `131072`",
        ),
        (
            "missing tokenizer",
            |c, _| model_mut(c, "polystrata-test").args.clear(),
            "PolyStrata requires `--tokenizer`",
        ),
        (
            "missing backend runtime",
            |c, _| model_mut(c, "polystrata-test").backend_runtime = "ghost".into(),
            "model `polystrata-test` references missing backend runtime `ghost`",
        ),
        (
            "runtime without directory",
            |c, _| c.backends.get_mut("polystrata").unwrap().runtime_dir = None,
            "PolyStrata runtime `polystrata` requires runtime_dir separately from its Python program",
        ),
        (
            "context zero",
            |c, _| model_mut(c, "polystrata-test").context = 0,
            "PolyStrata context must be greater than zero",
        ),
        (
            "blank served id",
            |c, _| model_mut(c, "polystrata-test").served_model_id = Some(" ".into()),
            "PolyStrata model `polystrata-test` requires a non-empty served_model_id or alias",
        ),
        (
            "port zero",
            |_, r| r.port = Some(Port::from(0)),
            "PolyStrata port must be in 1..=65535",
        ),
    ];
    assert_refusals("polystrata", table, || polystrata_base(&root));
}
