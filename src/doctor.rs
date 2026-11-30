//! `ib doctor`: checks a catalog against this machine's backends and artifacts. [`report`] builds
//! the text; the CLI prints it ([`run`]) and the product service reads it in process. The launches
//! it validates may carry notes (an argument of a preset the backend ignores); the CLI prints
//! them on stderr as `note:` lines and the text stays as it was. One of the notes is the memory
//! preflight's: a model whose weights would not fit this machine, or would fit but for the free
//! VRAM, is named; a model that fits or cannot be judged gets no line. The rules that need a fact
//! of the model file (R-02, R-10) are notes too: one per row whose artifact is a GGUF that exists
//! and breaks one, and no line for a file whose facts cannot be read, which is an unknown. A row
//! is read only when a rule could fire on its launch (it states a cache type, or asks for MTP),
//! and a run that keeps no notes reads no file. A Strata row whose `--mtp` folder is not complete
//! is a note too: the launch runs without its draft layers (`backends::strata_mtp`).

use crate::backend_kind::engine::VariantReading;
use crate::backends::builds::{EngineBuilds, installed_variant};
use crate::backends::strata_mtp;
use crate::config::{Config, ConfigError, ModelConfig};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchError, LaunchRequest};
use crate::launcher::preflight::MemoryFacts;
use crate::platform::paths;
use std::collections::BTreeSet;
use std::fmt::Display;
use std::path::{Path, PathBuf};

#[cfg(all(test, unix))]
mod archived_tests;
pub(crate) mod codes;
#[cfg(test)]
mod codes_tests;
mod telemetry;

pub(crate) use codes::ModelIssue;

/// Why a doctor run failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DoctorError {
    #[error("unknown doctor option: {option}")]
    UnknownOption { option: String },
    #[error("doctor accepts at most one model selector")]
    TooManySelectors,
    #[error("doctor --strict and --inventory are mutually exclusive")]
    StrictWithInventory,
    /// The selector or a configured model does not resolve in the catalog.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// At least one model that must launch does not.
    #[error("doctor validation failed: {}", join(.failures))]
    Validation { failures: Vec<ModelFailure> },
}

/// One reason a model fails the doctor's verdict.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ModelFailure {
    #[error("{model}: {source}")]
    Launch {
        model: String,
        #[source]
        source: LaunchError,
    },
    #[error("{model}: {}", codes::pool_reason(.problems))]
    WorkerPool {
        model: String,
        problems: Vec<String>,
    },
}

/// The failures, one after the other, as the verdict line lists them.
fn join(failures: &[ModelFailure]) -> String {
    failures
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Default)]
struct Options<'a> {
    model: Option<&'a str>,
    strict: bool,
    inventory: bool,
}

impl<'a> Options<'a> {
    fn parse(args: &'a [String]) -> Result<Self, DoctorError> {
        let mut options = Self::default();
        for arg in args {
            match arg.as_str() {
                "--strict" => options.strict = true,
                "--inventory" => options.inventory = true,
                arg if arg.starts_with('-') => {
                    return Err(DoctorError::UnknownOption {
                        option: arg.to_owned(),
                    });
                }
                model if options.model.is_none() => options.model = Some(model),
                _ => return Err(DoctorError::TooManySelectors),
            }
        }
        if options.strict && options.inventory {
            return Err(DoctorError::StrictWithInventory);
        }
        Ok(options)
    }
}

/// The report `ib doctor` prints: the environment, then one inventory line per model, then (unless
/// `--inventory`) the verdict on the models that must launch. An error carries no partial report:
/// a selector the catalog does not hold and a flag the report does not take refuse before the
/// first line. [`run`] keeps the lines gathered before a failure. The daemon's places are named
/// by the caller: what `ib doctor` names is what the process that checked would default to.
pub(crate) fn report(
    config_path: &Path,
    config: &Config,
    args: &[String],
    places: &DaemonPlaces,
) -> Result<String, DoctorError> {
    // A flag the report does not take refuses it with no report at all, as when the check
    // itself parsed the arguments before printing anything.
    Options::parse(args)?;
    let mut text = String::new();
    // The notes are dropped here, and so is the measuring of the machine they would need.
    let findings = Findings {
        notes: &mut Vec::new(),
        machine: None,
        reads_files: false,
    };
    check(
        &ReportContext {
            config_path,
            config,
            places,
        },
        args,
        &mut text,
        findings,
    )?;
    Ok(text)
}

/// Prints the [`report`]. When a check fails, the lines gathered before it are printed first,
/// as they were when the checks printed line by line.
pub(crate) fn run(
    config_path: &Path,
    config: &Config,
    args: &[String],
    places: &DaemonPlaces,
) -> Result<(), DoctorError> {
    // The arguments are refused before a line is printed, so an unknown flag prints nothing.
    Options::parse(args)?;
    let mut text = String::new();
    let mut notes = Vec::new();
    // The machine is measured at most once per run, and judged as if nothing ran on it.
    let machine = sampled_once(|| MemoryFacts::sample(&crate::gpu::SystemGpuProbe, None).emptied());
    let findings = Findings {
        notes: &mut notes,
        machine: Some(&machine),
        reads_files: true,
    };
    let outcome = check(
        &ReportContext {
            config_path,
            config,
            places,
        },
        args,
        &mut text,
        findings,
    );
    print!("{text}");
    for note in &notes {
        eprintln!("note: {note}");
    }
    outcome
}

/// Inventory is informational. Normal operation gates only the selected model
/// and fallback; strict operation checks every catalog entry. The environment goes to the
/// output after the selector is resolved, as it did when the checks printed line by line:
/// a selector the catalog does not hold refuses before the first line.
fn check(
    context: &ReportContext<'_>,
    args: &[String],
    out: &mut String,
    findings: Findings<'_>,
) -> Result<(), DoctorError> {
    let ReportContext {
        config_path,
        config,
        places,
    } = context;
    let options = Options::parse(args)?;
    let selected = options
        .model
        .map(|name| config.resolve_model(name))
        .transpose()?;
    out.push_str(&env_report(config_path, config, places));
    push_line(
        out,
        format_args!("FALLBACK_MODEL={}", config.fallback_model_key()),
    );
    push_line(out, "checks:");
    push_line(
        out,
        format_args!("  model_dir_exists={}", config.settings.model_dir.is_dir()),
    );
    push_line(
        out,
        format_args!(
            "  missing_projectors={}",
            config.missing_mmproj_files().len()
        ),
    );
    for model in &config.models {
        // An archived row is a card kept without its model: its weights are gone because the owner
        // deleted them, so it has no artifact to inventory, no launch to validate and no file for
        // the rules of the model file to judge. The count below is where the summary says they are.
        if model.is_archived() {
            continue;
        }
        push_model_inventory(out, config, model)?;
        push_worker_pool_inventory(out, config, model);
        findings.notes.extend(variant_note(config, model));
        let jit =
            crate::launcher::kernel_jit::note(model.backend_kind(), &|name| std::env::var_os(name));
        findings
            .notes
            .extend(jit.filter(|note| !findings.notes.contains(note)));
        if findings.reads_files {
            findings.notes.extend(file_rule_notes(config, model));
        }
    }
    let archived = config.archived_count();
    if archived > 0 {
        push_line(out, format_args!("  archived={archived}"));
    }
    // A served id several rows share is a family name, and the catalog shape that
    // loads says so: one note per shared id, naming the id and the number of rows that carry
    // it. A note, never a refusal.
    findings.notes.extend(shared_served_id_notes(config));
    // A role that names an archived row routes to a card: a warning the owner acts on, never a
    // refusal of the catalog that holds it.
    findings.notes.extend(archived_role_notes(config));
    if options.inventory {
        return Ok(());
    }
    require_valid_launches(config, selected, options.strict, findings)?;
    push_line(out, "  required_launches_valid=true");
    Ok(())
}

/// Appends `line` and a newline. Writing to a `String` cannot fail.
fn push_line(out: &mut String, line: impl Display) {
    out.push_str(&line.to_string());
    out.push('\n');
}

/// Where a run puts its notes, and how it measures the machine for the preflight's (only when a
/// model has weights worth judging). A run that keeps no notes measures nothing: `None`.
struct Findings<'a> {
    notes: &'a mut Vec<String>,
    machine: Option<&'a dyn Fn() -> MemoryFacts>,
    /// Whether the run reads the model file of each row for the rules that need a fact of it
    /// (R-02, R-10). A run that drops its notes has no use for what the read would find.
    reads_files: bool,
}

/// `sample`, run on the first call and remembered: one run reads the card once, whatever the
/// number of models it judges.
fn sampled_once(sample: impl Fn() -> MemoryFacts) -> impl Fn() -> MemoryFacts {
    let cell = std::cell::OnceCell::new();
    move || *cell.get_or_init(&sample)
}

fn require_valid_launches(
    config: &Config,
    selected: Option<&ModelConfig>,
    strict: bool,
    findings: Findings<'_>,
) -> Result<(), DoctorError> {
    let Findings {
        notes,
        machine,
        reads_files,
    } = findings;
    let required = if strict {
        config.models.iter().collect::<Vec<_>>()
    } else {
        vec![
            selected.unwrap_or(config.default_model()?),
            config.fallback_model()?,
        ]
    };
    let mut seen = BTreeSet::new();
    let mut failures = required
        .into_iter()
        // An archived row is not a launch: the strict run checks the models the catalog can start,
        // and the summary already counts the cards.
        .filter(|model| !model.is_archived())
        .filter(|model| seen.insert(model.key.as_str()))
        .filter_map(|model| {
            validate_model(
                config,
                model,
                Findings {
                    notes: &mut *notes,
                    machine,
                    reads_files,
                },
            )
            .err()
            .map(|source| ModelFailure::Launch {
                model: model.key.clone(),
                source,
            })
        })
        .collect::<Vec<_>>();
    // A worker-pool entry is a catalog rule, not a launch check: it needs no weights on this
    // machine, so every one is held to it whichever model was selected.
    failures.extend(
        config
            .models
            .iter()
            .filter(|model| !model.is_archived())
            .filter(|model| crate::model_slots::is_worker_pool_entry(model))
            .filter_map(|model| {
                let problems = crate::model_slots::worker_pool_problems(config, model);
                (!problems.is_empty()).then(|| ModelFailure::WorkerPool {
                    model: model.key.clone(),
                    problems,
                })
            }),
    );
    if failures.is_empty() {
        Ok(())
    } else {
        Err(DoctorError::Validation { failures })
    }
}

/// Resolves the launch of `model` with the default preset and checks it; the notes of the launch
/// go to `notes`, named after the model.
fn validate_model(
    config: &Config,
    model: &ModelConfig,
    findings: Findings<'_>,
) -> Result<(), LaunchError> {
    let Findings { notes, machine, .. } = findings;
    let request = preview_request(config, model);
    let plan = LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )?;
    notes.extend(
        plan.printed_precedence()
            .map(|note| format!("model {}: {note}", model.key)),
    );
    notes.extend(preflight_note(config, &plan, machine));
    notes.extend(strata_mtp::dropped(config, plan.built()).map(|dropped| dropped.to_string()));
    plan.check(config)
}

/// The request that describes `model`'s launch as the catalog states it: the default preset, the
/// default port, and nothing added to it.
fn preview_request(config: &Config, model: &ModelConfig) -> LaunchRequest {
    LaunchRequest {
        model: model.key.clone(),
        preset: config.settings.default_preset.clone(),
        port: Some(config.settings.default_port),
        extra_args: Vec::new(),
    }
}

/// One note per role that names an **archived** row: the role routes to a card, and a card starts
/// nothing. The catalog that holds such a role loads and runs, so this is the doctor's warning and
/// never a refusal; the fix is the owner's (point the role at a live model, or unarchive the row
/// once its file is there again).
fn archived_role_notes(config: &Config) -> Vec<String> {
    config
        .roles_naming_archived()
        .into_iter()
        .map(|(role, model)| {
            format!(
                "model {}: role `{}` names an archived card: its data was deleted, it starts \
                 nothing, and a request naming the role is answered as a name the port does not \
                 have",
                model.key, role.name
            )
        })
        .collect()
}

/// The rules that need a fact of the model file (R-02, R-10), for `model`: one note per finding
/// the row's own launch breaks, named after the model and kept on the plan beside the findings of
/// its arguments. The file is read as far as those rules could look at this launch
/// (`LaunchPlan::judge_model_file`): not at all for a row that states no cache type and asks for
/// no MTP, and for an engine that has no such rule.
///
/// Nothing is said for a row whose artifact is not a GGUF that exists, for a file the reader
/// cannot parse, and for a launch that does not resolve: the state of the file is then unknown,
/// never "missing", and a note is never a refusal.
fn file_rule_notes(config: &Config, model: &ModelConfig) -> Vec<String> {
    if model.backend_kind().spec().file_rules.is_empty() {
        return Vec::new();
    }
    let request = preview_request(config, model);
    let Ok(mut plan) = LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    ) else {
        return Vec::new();
    };
    plan.judge_model_file()
        .into_iter()
        .map(|finding| format!("model {}: {finding}", model.key))
        .collect()
}

/// What the memory preflight would say about `plan` on this machine, as the note says: judged
/// against the whole card and all the RAM, since the doctor reports on the machine and not on what
/// runs on it today. Its warning or its block, and nothing for a launch that fits or that cannot
/// be judged (`LaunchPlan::judgeable_artifacts`: the machine is not even measured for it, and
/// neither the projector the card would hold nor the model file is read for it).
fn preflight_note(
    config: &Config,
    plan: &LaunchPlan,
    machine: Option<&dyn Fn() -> MemoryFacts>,
) -> Option<String> {
    let machine = machine?;
    let files = plan.judgeable_artifacts(config)?;
    let line = plan
        .preflight_shaped(
            Some(files.weights_bytes),
            files.projector,
            files.shape,
            &machine(),
        )
        .report()?;
    Some(format!(
        "{line} (judged against the whole card and all the RAM, not what is free now)"
    ))
}

/// One note per served model id **shared** by rows of the catalog: the id names a
/// family, the count says how many rows carry it, and the note says what the name routes and
/// what it resolves to. A row of the family that aliases the id names it — the family's
/// preferred member — and the note names that member beside the count. A note,
/// never a refusal.
fn shared_served_id_notes(config: &Config) -> Vec<String> {
    config
        .shared_served_ids()
        .into_iter()
        .map(|(id, rows)| {
            let resolution = config.preferred_member(id).map_or_else(
                || "a command that must name one model takes a key or an alias".to_owned(),
                |member| {
                    format!(
                        "a request naming it while a stranger runs switches to its preferred \
                         member `{}`, and a command that must name one model resolves it to \
                         that member",
                        member.key
                    )
                },
            );
            format!(
                "served model id `{id}` names {rows} models: it is a family name, a request \
                 of the public port naming it is served by the model of the family that runs, \
                 and {resolution}"
            )
        })
        .collect()
}

/// The note for a model whose catalog kind and runtime disagree about which variant of an engine
/// family is installed: PolyStrata is the `poly` variant of Strata and runs the engine at
/// `engine-poly/strata-poly`, which the kind `strata` does not. The runtime's files are read now,
/// by the rule the prober uses; a runtime they cannot be read from says nothing, and so does an
/// engine with no variant rule. A warning, never a refusal.
fn variant_note(config: &Config, model: &ModelConfig) -> Option<String> {
    let kind = model.backend_kind();
    let spec = kind.spec();
    let runtime = config.backend_runtime(model).ok()?;
    let installed = installed_variant(spec, runtime);
    let engine = spec
        .rule(spec.variant_rule?.feature)
        .and_then(|rule| rule.detect.path())?;
    let describe = |variant: Option<&str>| {
        variant.map_or_else(
            || format!("the main line of {}", spec.family.as_str()),
            |variant| format!("the {variant} variant of {}", spec.family.as_str()),
        )
    };
    let found = match installed {
        VariantReading::Unread => return None,
        VariantReading::Is(variant) if spec.variant == Some(variant) => return None,
        VariantReading::MainLine if spec.variant.is_none() => return None,
        VariantReading::Is(variant) => {
            format!(
                "holds `{engine}`, the engine of {}",
                describe(Some(variant))
            )
        }
        VariantReading::MainLine => {
            format!(
                "does not hold `{engine}`, the engine of {}",
                describe(spec.variant)
            )
        }
    };
    Some(format!(
        "model {}: backend_kind `{}` is {}, but the runtime directory {} {found}",
        model.key,
        kind.as_str(),
        describe(spec.variant),
        runtime
            .runtime_dir
            .as_deref()
            .map_or_else(String::new, |dir| dir.display().to_string()),
    ))
}

/// One line per worker-pool entry: the slots Inference Brain will publish for it and whether it
/// keeps the worker-pool rules. The inventory reports; only the normal and strict runs fail on it.
fn push_worker_pool_inventory(out: &mut String, config: &Config, model: &ModelConfig) {
    if !crate::model_slots::is_worker_pool_entry(model) {
        return;
    }
    let slots = crate::model_slots::for_model(config, model);
    let problems = crate::model_slots::worker_pool_problems(config, model);
    let show = |value: Option<u32>| value.map_or("unknown".to_string(), |value| value.to_string());
    push_line(
        out,
        format_args!(
            "  model {} worker_pool parallel_slots={} slot_context={} context={} worker_pool_rules_valid={}{}",
            model.key,
            show(slots.parallel_slots),
            show(slots.slot_context),
            model.context,
            problems.is_empty(),
            if problems.is_empty() {
                String::new()
            } else {
                format!(" worker_pool_problems={:?}", problems.join(", "))
            }
        ),
    );
}

fn push_model_inventory(
    out: &mut String,
    config: &Config,
    model: &ModelConfig,
) -> Result<(), DoctorError> {
    let capabilities = model.backend_kind().capabilities();
    let artifact_path = config.settings.model_dir.join(&model.file);
    let backend_program = config.backend_program(model)?;
    push_line(
        out,
        format_args!(
            "  model {} backend={} runtime={} backend_program={} backend_executable={} source={} artifact_required={} artifact_kind={} artifact_available={} local_file={} local_directory={}",
            model.key,
            model.backend,
            model.backend_runtime,
            backend_program.display(),
            crate::platform::exec::is_executable_file(&backend_program),
            model.model_ref.as_deref().unwrap_or(&model.file),
            model.local_artifact(&config.settings.model_dir).is_some(),
            capabilities.artifact_policy.kind_for(&artifact_path),
            capabilities.artifact_available(model.model_ref.as_deref(), &artifact_path),
            artifact_path.is_file(),
            artifact_path.is_dir()
        ),
    );
    push_line(
        out,
        format_args!(
            "  model {} {}",
            model.key,
            telemetry::fields(capabilities.telemetry)
        ),
    );
    if let Some(path) = model.mmproj_path(&config.settings.model_dir) {
        push_line(
            out,
            format_args!(
                "  model {} mmproj={} mmproj_file={}",
                model.key,
                path.display(),
                path.is_file()
            ),
        );
    }
    Ok(())
}

pub(crate) fn print_env(config_path: &Path, config: &Config, places: &DaemonPlaces) {
    print!("{}", env_report(config_path, config, places));
}

/// What the report names: the catalog the report is about, and the places a daemon this process
/// would start. Named by the caller, so a test process never resolves the person's own places.
struct ReportContext<'a> {
    config_path: &'a Path,
    config: &'a Config,
    places: &'a DaemonPlaces,
}

/// The socket a daemon listens on and the directory it logs in, as the report names them. The
/// caller names the places, so a test process never resolves the person's own (`refuse_in_test_process`
/// in the resolvers a process default would come from).
#[derive(Clone, Debug)]
pub(crate) struct DaemonPlaces {
    /// The control socket.
    pub(crate) socket: PathBuf,
    /// The log directory.
    pub(crate) log_dir: Option<PathBuf>,
}

impl DaemonPlaces {
    /// The places the daemon of this process would take: the environment, then the person's own,
    /// which a test process with no explicit values is refused.
    pub(crate) fn of_this_process() -> Self {
        Self {
            socket: paths::default_socket_path(),
            log_dir: paths::default_log_dir(),
        }
    }

    /// The fixed places the tests name: a directory of the test's own, so a test compares the
    /// report against a known socket and log directory without resolving anything the person's
    /// own. Not a testkit `TempDir` — the report's lines are pinned to these.
    #[cfg(test)]
    pub(crate) fn of_testkit() -> Self {
        Self {
            socket: PathBuf::from("/inference-brain-tests/control.sock"),
            log_dir: Some(PathBuf::from("/inference-brain-tests/logs")),
        }
    }
}

/// The `KEY=value` lines of `print-env`, one per line, each ending in a newline.
pub(crate) fn env_report(config_path: &Path, config: &Config, places: &DaemonPlaces) -> String {
    let local_config_status = if config.local_config_loaded() {
        "loaded"
    } else {
        "missing"
    };
    let mut lines = vec![
        format!("CONFIG={}", config_path.display()),
        format!("DEFAULT_MODEL={}", config.settings.default_model),
        format!("DEFAULT_PRESET={}", config.settings.default_preset),
        format!("DEFAULT_PORT={}", config.settings.default_port),
        format!(
            "APPROVAL_MODEL={}",
            config.settings.approval_model.as_deref().unwrap_or("")
        ),
        format!("APPROVAL_PRESET={}", config.settings.approval_preset),
        format!("APPROVAL_PORT={}", config.settings.approval_port),
        format!("MODEL_DIR={}", config.settings.model_dir.display()),
        format!("LOCAL_CONFIG={}", config.local_config_path().display()),
        format!("LOCAL_CONFIG_STATUS={local_config_status}"),
    ];
    lines.extend(backend_runtime_records(config));
    lines.push(format!("SOCKET={}", places.socket.display()));
    lines.push(format!(
        "LOG_DIR={}",
        places
            .log_dir
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
    ));
    lines.iter().map(|line| format!("{line}\n")).collect()
}

fn backend_runtime_records(config: &Config) -> Vec<String> {
    config
        .backends
        .iter()
        .map(|(id, runtime)| {
            format!(
                "BACKEND_RUNTIME id={} kind={} program={} executable={}",
                id,
                runtime.kind.as_str(),
                runtime.program.display(),
                crate::platform::exec::is_executable_file(&runtime.program)
            )
        })
        .collect()
}

#[cfg(all(test, unix))]
mod draft_layers_tests;

#[cfg(test)]
mod file_rule_tests;

#[cfg(all(test, unix))]
mod preflight_tests;

#[cfg(all(test, unix))]
mod projector_tests;

#[cfg(test)]
mod telemetry_dto_tests;
#[cfg(test)]
mod telemetry_tests;

#[cfg(test)]
mod variant_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    #[test]
    fn environment_records_include_ninfer_from_generic_runtime_catalog() {
        let config =
            config::parse_config(include_str!("../tests/fixtures/supervisor-catalog.toml"))
                .unwrap();

        let records = backend_runtime_records(&config);

        assert!(
            records
                .iter()
                .any(|record| record.starts_with("BACKEND_RUNTIME id=ninfer kind=ninfer ")),
            "{records:?}"
        );
    }

    /// The doctor's text and notes for a catalog, inventory only: the shared-id rule reads the
    /// catalog, it launches nothing.
    fn inventory(config: &Config) -> (Result<(), DoctorError>, Vec<String>) {
        let (mut text, mut notes) = (String::new(), Vec::new());
        let result = check(
            &ReportContext {
                config_path: Path::new("catalog.toml"),
                config,
                places: &DaemonPlaces::of_testkit(),
            },
            &["--inventory".to_owned()],
            &mut text,
            Findings {
                notes: &mut notes,
                machine: None,
                reads_files: false,
            },
        );
        let _ = text;
        (result, notes)
    }

    /// A served model id shared by several rows is a family name, and the doctor
    /// **notes** it: one `note:` line per shared served id, naming the id and the number of
    /// rows that carry it. A note, never a refusal.
    #[test]
    fn a_shared_served_id_is_a_doctor_note_naming_the_count() {
        let mut config = config::parse_config(include_str!("../tests/fixtures/catalog.toml"))
            .expect("the fixture catalog is valid");
        config.models[0].served_model_id = Some("fam".to_owned());
        config.models[1].served_model_id = Some("fam".to_owned());
        config.settings.default_model = config.models[0].key.clone();
        let (result, notes) = inventory(&config);
        result.expect("a shared served id is a note, never a refusal");
        let family: Vec<&String> = notes
            .iter()
            .filter(|note| note.contains("served model id `fam`"))
            .collect();
        assert_eq!(family.len(), 1, "{notes:?}");
        assert!(family[0].contains("2"), "{}", family[0]);
    }

    /// The note is for shared ids only: a catalog whose served ids each name one row — the
    /// fixture's shape, where none is set at all — gets no family note.
    #[test]
    fn served_ids_no_rows_share_get_no_note() {
        let config = config::parse_config(include_str!("../tests/fixtures/catalog.toml"))
            .expect("the fixture catalog is valid");
        let (result, notes) = inventory(&config);
        result.expect("inventory answers for every row");
        assert!(
            notes.iter().all(|note| !note.contains("served model id")),
            "{notes:?}"
        );
    }

    /// The note for a shared id **names the preferred member** when there is one —
    /// the row of the family that aliases the id — and a family no row aliases keeps the
    /// note without a member.
    #[test]
    fn a_shared_id_with_a_preferred_member_names_it_in_the_note() {
        let mut config = config::parse_config(include_str!("../tests/fixtures/catalog.toml"))
            .expect("the fixture catalog is valid");
        config.models[0].served_model_id = Some("fam".to_owned());
        config.models[1].served_model_id = Some("fam".to_owned());
        config.models[0].alias.push_str(", fam");
        config.settings.default_model = config.models[0].key.clone();
        let (result, notes) = inventory(&config);
        result.expect("a shared served id is a note, never a refusal");
        let family: Vec<&String> = notes
            .iter()
            .filter(|note| note.contains("served model id `fam`"))
            .collect();
        assert_eq!(family.len(), 1, "{notes:?}");
        assert!(family[0].contains("2"), "{}", family[0]);
        assert!(
            family[0].contains(&format!("`{}`", config.models[0].key)),
            "the note names the member the alias of the id names: {}",
            family[0]
        );
    }

    #[test]
    fn error_text_is_unchanged() {
        let failure = ModelFailure::Launch {
            model: "a".to_owned(),
            source: LaunchError::UnknownPreset {
                preset: "p".to_owned(),
            },
        };
        let pool = ModelFailure::WorkerPool {
            model: "b".to_owned(),
            problems: vec!["x".to_owned(), "y".to_owned()],
        };
        let cases = [
            (
                DoctorError::UnknownOption {
                    option: "--nope".to_owned(),
                },
                "unknown doctor option: --nope",
            ),
            (
                DoctorError::TooManySelectors,
                "doctor accepts at most one model selector",
            ),
            (
                DoctorError::StrictWithInventory,
                "doctor --strict and --inventory are mutually exclusive",
            ),
            (
                DoctorError::Config(ConfigError::UnknownModel {
                    requested: "x".to_owned(),
                }),
                "unknown model: x",
            ),
            (
                DoctorError::Validation {
                    failures: vec![failure, pool],
                },
                "doctor validation failed: a: unknown preset: p; b: worker pool entry: x, y",
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }
}
