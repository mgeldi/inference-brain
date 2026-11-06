//! The builder steps the six backend adapters share, so that each adapter reads as what is
//! particular to its server: resolving the preset, adding a default option the model and the
//! request did not set, refusing options a backend owns or cannot take and the start arguments
//! that would fix a field the engine reads on the request (R-13), deriving the identity
//! and port a server is launched under, and assembling the `LaunchCommand`. The Strata family
//! (Strata and PolyStrata) shares its policy parser and its runtime prelude here too.
//!
//! Launch arguments are the wire contract with the real servers: a helper here never reorders
//! or rewrites an argument, and every refusal keeps the text its adapter had before it was
//! shared (`backends::tests` pins both).

use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::RequestField;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::ValueRule;
use crate::config::{Config, ModelConfig};
use crate::launch::argv::{self, has_option, matches_abbreviation, matches_option};
use crate::launch::{ArgSource, LaunchCommand, LaunchError, LaunchRequest};
use crate::units::Port;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The preset arguments the request names.
pub(crate) fn resolve_preset<'a>(
    config: &'a Config,
    request: &LaunchRequest,
) -> Result<&'a [String], LaunchError> {
    config
        .presets
        .get(&request.preset)
        .map(Vec::as_slice)
        .ok_or_else(|| LaunchError::UnknownPreset {
            preset: request.preset.clone(),
        })
}

/// The three places launch options come from, lowest priority first.
pub(crate) fn launch_sources<'a>(
    model: &'a ModelConfig,
    preset_args: &'a [String],
    request: &'a LaunchRequest,
) -> [(ArgSource, &'a [String]); 3] {
    [
        (ArgSource::Model, &model.args),
        (ArgSource::Preset, preset_args),
        (ArgSource::Request, &request.extra_args),
    ]
}

/// The four places the options of a Strata-family launch come from, lowest priority first: the
/// row's typed knobs rendered as arguments (`typed`), the row's own arguments (`row`), the preset's
/// and the request's. A later source overrides an earlier one: Strata's adapter script is an
/// `argparse` parser (the last occurrence wins; `--batch` and `--slots` are one option) and
/// PolyStrata's engine assigns each option as it reads it. PolyStrata's server reads the first
/// `--batch` and the first `--draft-model` for display only (a log line, the model listing).
pub(crate) fn typed_launch_sources<'a>(
    (typed, row): (&'a [String], &'a [String]),
    preset_args: &'a [String],
    request: &'a LaunchRequest,
) -> [(ArgSource, &'a [String]); 4] {
    [
        (ArgSource::Model, typed),
        (ArgSource::Model, row),
        (ArgSource::Preset, preset_args),
        (ArgSource::Request, &request.extra_args),
    ]
}

/// True when any of `sources` already names `name`, as `name value` or `name=value`.
pub(crate) fn is_set(sources: [&[String]; 2], name: &str) -> bool {
    sources.iter().any(|args| has_option(args, name))
}

/// Pushes `name value` unless one of `sources` already sets `name`.
pub(crate) fn push_default_option(
    args: &mut Vec<String>,
    sources: [&[String]; 2],
    name: &str,
    value: impl Into<String>,
) {
    if !is_set(sources, name) {
        args.push(name.to_string());
        args.push(value.into());
    }
}

/// What an adapter has built; `assemble_command` adds the rest of the `LaunchCommand`.
pub(crate) struct CommandParts {
    pub port: Port,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// The command for `model` on `backend`. The program is resolved last, so an argument error
/// is reported before a missing runtime.
pub(crate) fn assemble_command(
    config: &Config,
    model: &ModelConfig,
    backend: BackendKind,
    parts: CommandParts,
) -> Result<LaunchCommand, LaunchError> {
    Ok(LaunchCommand {
        program: config.backend_program(model)?,
        args: parts.args,
        env: parts.env,
        model_key: model.key.clone(),
        port: parts.port,
        backend,
        backend_label: model.backend.clone(),
    })
}

/// How a family matches the options it reserves.
#[derive(Clone, Copy)]
pub(crate) enum ReservedMatch {
    /// An option, or `option=value`. The first reserved option in table order is reported.
    Exact,
    /// What an argparse CLI accepts: also an unambiguous prefix (`--ho` for `--host`). The
    /// first offending argument is reported.
    Abbreviated {
        /// Options that would move the server out of the supervised process group. Only an
        /// abbreviating family declares any, so an exact family cannot carry a list that
        /// nothing would read.
        process_group_escapes: &'static [&'static str],
    },
}

/// Options a backend owns or cannot take; the llama.cpp-only ones are refused so that a
/// catalog written for llama.cpp fails here rather than starting a server that ignores them.
pub(crate) struct ArgPolicy {
    pub family: &'static str,
    pub reserved: &'static [&'static str],
    pub reserved_match: ReservedMatch,
    pub llama_only: &'static [&'static str],
}

/// Refuses the first reserved, process-group-escaping or llama.cpp-only option in the model
/// arguments, the preset and the request, in that order.
pub(crate) fn validate_compatible_args(
    policy: &ArgPolicy,
    model: &ModelConfig,
    preset_args: &[String],
    request: &LaunchRequest,
) -> Result<(), LaunchError> {
    for (origin, args) in launch_sources(model, preset_args, request) {
        match policy.reserved_match {
            ReservedMatch::Exact => reject_reserved_exact(policy, origin, args)?,
            ReservedMatch::Abbreviated {
                process_group_escapes,
            } => reject_reserved_abbreviated(policy, process_group_escapes, origin, args)?,
        }
        reject_llama_only(policy, origin, args)?;
    }
    Ok(())
}

fn reserved_error(family: &'static str, origin: ArgSource, option: &str) -> LaunchError {
    LaunchError::ReservedOption {
        origin,
        family,
        option: option.to_owned(),
    }
}

fn reject_reserved_exact(
    policy: &ArgPolicy,
    origin: ArgSource,
    args: &[String],
) -> Result<(), LaunchError> {
    match policy
        .reserved
        .iter()
        .find(|option| args.iter().any(|arg| matches_option(arg, option)))
    {
        Some(option) => Err(reserved_error(policy.family, origin, option)),
        None => Ok(()),
    }
}

fn reject_reserved_abbreviated(
    policy: &ArgPolicy,
    process_group_escapes: &[&str],
    origin: ArgSource,
    args: &[String],
) -> Result<(), LaunchError> {
    for argument in args {
        let name = argument
            .split_once('=')
            .map_or(argument.as_str(), |pair| pair.0);
        if let Some(option) = process_group_escapes
            .iter()
            .find(|option| matches_abbreviation(name, option))
        {
            return Err(LaunchError::ProcessGroupEscape {
                origin,
                family: policy.family,
                name: name.to_owned(),
                option: (*option).to_owned(),
            });
        }
        if let Some(option) = policy
            .reserved
            .iter()
            .find(|option| matches_abbreviation(name, option))
        {
            return Err(reserved_error(policy.family, origin, option));
        }
    }
    Ok(())
}

fn reject_llama_only(
    policy: &ArgPolicy,
    origin: ArgSource,
    args: &[String],
) -> Result<(), LaunchError> {
    match policy
        .llama_only
        .iter()
        .find(|option| args.iter().any(|arg| matches_option(arg, option)))
    {
        Some(option) => Err(LaunchError::LlamaOnlyOption {
            origin,
            family: policy.family,
            option: (*option).to_owned(),
        }),
        None => Ok(()),
    }
}

/// Whether any of `args` names `option` the way an argparse CLI reads it: in full, as an
/// unambiguous abbreviation (`--gp` for `--gpu`) or with `=value`. The one test of the
/// abbreviation is `launch::argv`'s, beside the value reading of the same spelling.
pub(crate) fn names_option_abbreviated(args: &[String], option: &str) -> bool {
    argv::names_option_abbreviated(args, option)
}

/// R-13: what an engine reads on the request is the client's to send, never the launch's to fix
/// once for every request. The fields are data on the kind (`capabilities().request_fields`), so
/// this reads them and nothing else: it refuses the first argument of the row, the preset or the
/// request — in that order — that sets a declared field, in any spelling that engine's parser
/// reads, and says which source named it.
pub(crate) fn reject_request_fields(
    spec: &EngineSpec,
    model: &ModelConfig,
    preset_args: &[String],
    request: &LaunchRequest,
) -> Result<(), LaunchError> {
    for (origin, args) in launch_sources(model, preset_args, request) {
        if let Some((field, name)) = sets_request_field(spec, args) {
            return Err(LaunchError::RequestFieldArgument {
                origin,
                family: spec.label,
                name,
                field: field.word,
            });
        }
    }
    Ok(())
}

/// The first argument of `args` that sets a request field this engine declares, with the field,
/// and the option as it was written: that is the text the caller has to fix.
fn sets_request_field(spec: &EngineSpec, args: &[String]) -> Option<(RequestField, String)> {
    for argument in args {
        let name = argument
            .split_once('=')
            .map_or(argument.as_str(), |pair| pair.0);
        for field in spec.caps.request_fields.iter().copied() {
            if sets_declared_option(spec, field, name) {
                return Some((field, name.to_owned()));
            }
        }
    }
    None
}

/// Whether `name` is one of the spellings in which this engine reads the field's options: in full,
/// and as an unambiguous abbreviation where its parser takes one (`long_option_prefixes`), which is
/// how the rows of every other option of such an engine are read.
fn sets_declared_option(spec: &EngineSpec, field: RequestField, name: &str) -> bool {
    field.options.iter().any(|option| {
        if spec.long_option_prefixes {
            matches_abbreviation(name, option)
        } else {
            name == *option
        }
    })
}

/// The id a server reports the model under: the configured `served_model_id`, else the first
/// alias. A model without any alias is refused even when it configures an id.
pub(crate) fn served_model_id<'a>(
    family: &'static str,
    model: &'a ModelConfig,
) -> Result<&'a str, LaunchError> {
    let canonical_alias = model
        .alias
        .split(',')
        .map(str::trim)
        .find(|alias| !alias.is_empty())
        .ok_or_else(|| LaunchError::MissingAlias {
            family,
            model: model.key.clone(),
        })?;
    match model.served_model_id.as_deref() {
        Some(value) if value.trim().is_empty() => Err(LaunchError::EmptyServedModelId {
            family,
            model: model.key.clone(),
        }),
        Some(value) => Ok(value.trim()),
        None => Ok(canonical_alias),
    }
}

/// The port the request names, else the catalog's default port. The one place that decides it;
/// each family adds its own refusal of port `0`.
pub(crate) fn requested_port(config: &Config, request: &LaunchRequest) -> Port {
    request.port.unwrap_or(config.settings.default_port)
}

/// The port the request launches on, which a server must be able to bind.
pub(crate) fn listen_port(
    family: &'static str,
    config: &Config,
    request: &LaunchRequest,
) -> Result<Port, LaunchError> {
    let port = requested_port(config, request);
    if port.get() == 0 {
        return Err(LaunchError::ZeroListenPort { family });
    }
    Ok(port)
}

/// Reads one source of policy arguments against the option table of `spec`: the options it
/// reserves, and its knob rows, where a row whose rule is `Flag` is a flag, any other is a value
/// option judged by its rule, and every spelling of a row is the option. The value options are
/// collected into `values` (a later source overrides an earlier one), the flags given are
/// returned.
pub(crate) fn parse_policy<'a>(
    spec: &EngineSpec,
    origin: ArgSource,
    args: &'a [String],
    values: &mut BTreeMap<&'a str, &'a str>,
    context: u32,
) -> Result<BTreeSet<&'a str>, LaunchError> {
    let family = spec.label;
    let mut flags = BTreeSet::new();
    let mut rest = args.iter();
    while let Some(argument) = rest.next() {
        let (name, inline) = argument
            .split_once('=')
            .map_or((argument.as_str(), None), |(name, value)| {
                (name, Some(value))
            });
        if spec.reserved.contains(&name) {
            return Err(reserved_error(family, origin, name));
        }
        let row = spec.row_of(name).filter(|row| {
            // A flag takes no value: written with one, it is not an option of the table.
            row.value != ValueRule::Flag || inline.is_none()
        });
        let Some(row) = row else {
            return Err(LaunchError::UnsupportedOption {
                origin,
                family,
                name: name.to_owned(),
            });
        };
        if row.value == ValueRule::Flag {
            flags.insert(name);
            continue;
        }
        let value = match inline {
            Some(value) => value,
            None => rest.next().map(String::as_str).unwrap_or_default(),
        };
        check_policy_value(family, origin, (name, value), (row.value, context))?;
        values.insert(name, value);
    }
    Ok(flags)
}

fn check_policy_value(
    family: &'static str,
    origin: ArgSource,
    (name, value): (&str, &str),
    (rule, context): (ValueRule, u32),
) -> Result<(), LaunchError> {
    if value.is_empty() || (value.starts_with('-') && value.parse::<f64>().is_err()) {
        return Err(LaunchError::OptionNeedsValue {
            origin,
            family,
            name: name.to_owned(),
        });
    }
    if !rule.accepts(value, context) {
        return Err(LaunchError::InvalidOptionValue {
            family,
            name: name.to_owned(),
            value: value.to_owned(),
        });
    }
    Ok(())
}

/// A policy value the backend cannot launch without.
pub(crate) fn required_value<'a>(
    family: &'static str,
    values: &BTreeMap<&str, &'a str>,
    name: &'static str,
) -> Result<&'a str, LaunchError> {
    values
        .get(name)
        .copied()
        .ok_or(LaunchError::MissingPolicyValue { family, name })
}

/// What a Strata-family launch derives the same way once its policy is parsed.
pub(crate) struct StrataLaunch<'a> {
    /// The runtime checkout, which holds the server script and the engine.
    pub root: &'a Path,
    pub served_model_id: &'a str,
    pub port: Port,
}

/// The runtime directory, the id and the port of a Strata-family launch.
pub(crate) fn strata_launch<'a>(
    family: &'static str,
    config: &'a Config,
    model: &'a ModelConfig,
    request: &LaunchRequest,
) -> Result<StrataLaunch<'a>, LaunchError> {
    let runtime = config.backend_runtime(model)?;
    let root = runtime
        .runtime_dir
        .as_deref()
        .ok_or_else(|| LaunchError::MissingRuntimeDir {
            family,
            runtime: model.backend_runtime.clone(),
        })?;
    if model.context == 0 {
        return Err(LaunchError::ZeroContext { family });
    }
    let served_model_id = model
        .served_model_id
        .as_deref()
        .unwrap_or_else(|| model.alias.split(',').next().unwrap_or_default())
        .trim();
    if served_model_id.is_empty() {
        return Err(LaunchError::MissingServedModelId {
            family,
            model: model.key.clone(),
        });
    }
    let port = requested_port(config, request);
    if port.get() == 0 {
        return Err(LaunchError::ZeroPort { family });
    }
    Ok(StrataLaunch {
        root,
        served_model_id,
        port,
    })
}

/// Appends `name path` for each option.
pub(crate) fn push_path_options(
    args: &mut Vec<String>,
    options: impl IntoIterator<Item = (&'static str, PathBuf)>,
) {
    for (name, path) in options {
        args.extend([name.to_string(), path.display().to_string()]);
    }
}

/// Appends the identity the server reports, where it listens and how much context it serves.
pub(crate) fn push_server_identity(args: &mut Vec<String>, launch: &StrataLaunch, context: u32) {
    args.extend([
        "--served-model-name".into(),
        launch.served_model_id.into(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        launch.port.to_string(),
        "--max-context".into(),
        context.to_string(),
    ]);
}

/// The model's environment with the catalog's policy pinned: an inherited desktop preset must
/// not overlay it.
pub(crate) fn strata_env(model: &ModelConfig) -> BTreeMap<String, String> {
    let mut env: BTreeMap<_, _> = model.env.iter().cloned().collect();
    env.insert("STRATA_NO_PRESET".into(), "1".into());
    env
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::knobs::{Knob, KnobDecl};

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_default_option_is_pushed_only_when_neither_source_sets_it() {
        let inline = args(&["--host=0.0.0.0"]);
        let split = args(&["--host", "0.0.0.0"]);
        let longer = args(&["--hostname", "x"]);
        let none: Vec<String> = Vec::new();
        for (sources, pushed) in [
            ([inline.as_slice(), none.as_slice()], false),
            ([none.as_slice(), split.as_slice()], false),
            ([none.as_slice(), none.as_slice()], true),
            // A longer option that starts with the name is another option.
            ([longer.as_slice(), none.as_slice()], true),
        ] {
            let mut written = Vec::new();
            push_default_option(&mut written, sources, "--host", "127.0.0.1");
            let expected = if pushed {
                args(&["--host", "127.0.0.1"])
            } else {
                Vec::new()
            };
            assert_eq!(written, expected, "{sources:?}");
        }
    }

    const TOY_ROWS: &[KnobDecl] = &[
        KnobDecl::new(Knob::Passthrough, "on", &["--on"], ValueRule::Flag),
        KnobDecl::new(
            Knob::Passthrough,
            "level",
            &["--level"],
            ValueRule::UInt {
                min: 0,
                max: Some(10),
            },
        ),
    ];

    /// An engine of two options and one reserved: a flag and a number up to ten.
    fn toy() -> EngineSpec {
        EngineSpec {
            label: "Toy",
            reserved: &["--own"],
            knobs: TOY_ROWS,
            ..*BackendKind::Vllm.spec()
        }
    }

    fn parse<'a>(
        list: &'a [String],
        values: &mut BTreeMap<&'a str, &'a str>,
    ) -> Result<BTreeSet<&'a str>, LaunchError> {
        parse_policy(&toy(), ArgSource::Request, list, values, 10)
    }

    #[test]
    fn the_policy_parser_returns_the_flags_and_keeps_the_last_value() {
        let list = args(&["--on", "--level", "3", "--level=4"]);
        let mut values = BTreeMap::new();
        assert_eq!(parse(&list, &mut values).unwrap(), BTreeSet::from(["--on"]));
        assert_eq!(values, BTreeMap::from([("--level", "4")]));
        // A later source overrides an earlier one through the same map.
        let later = args(&["--level=5"]);
        parse(&later, &mut values).unwrap();
        assert_eq!(values, BTreeMap::from([("--level", "5")]));
    }

    #[test]
    fn the_policy_parser_names_the_source_the_family_and_the_option() {
        for (list, error) in [
            (
                &["--own"][..],
                "request arguments cannot override reserved Toy option `--own`",
            ),
            (
                &["--own=1"],
                "request arguments cannot override reserved Toy option `--own`",
            ),
            (
                &["--on=1"],
                "request option `--on` is not supported by supervised Toy",
            ),
            (
                &["--other"],
                "request option `--other` is not supported by supervised Toy",
            ),
            (
                &["--level"],
                "request Toy option `--level` requires a value",
            ),
            (
                &["--level", "--on"],
                "request Toy option `--level` requires a value",
            ),
            (
                &["--level="],
                "request Toy option `--level` requires a value",
            ),
            (&["--level=bad"], "invalid Toy option `--level` value `bad`"),
            (
                &["--level", "11"],
                "invalid Toy option `--level` value `11`",
            ),
            // A negative number is a value, and then the validator judges it.
            (
                &["--level", "-1"],
                "invalid Toy option `--level` value `-1`",
            ),
        ] {
            let list = args(list);
            assert_eq!(
                parse(&list, &mut BTreeMap::new()).unwrap_err().to_string(),
                error,
                "{list:?}"
            );
        }
    }

    #[test]
    fn a_required_value_names_the_family() {
        let values = BTreeMap::from([("--level", "3")]);
        assert_eq!(required_value("Toy", &values, "--level").unwrap(), "3");
        assert_eq!(
            required_value("Toy", &values, "--pack")
                .unwrap_err()
                .to_string(),
            "Toy requires `--pack`"
        );
    }
}

#[cfg(test)]
mod limits_tests;
