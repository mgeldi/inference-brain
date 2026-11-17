//! `ib launch`, `ib dry-run` and `ib performance-run`: start a backend or a protected command in
//! the foreground.
use super::error::CliError;
use crate::args::{take_flag, take_option};
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::credentials::SystemKeyring;
use crate::inference_gateway::private_port;
use crate::launch::plan::{DecorateCtx, LaunchPlan, LaunchRole};
use crate::launch::{LaunchError, LaunchRequest};
use crate::process_lifecycle::backend_process;
use crate::units::Port;
use crate::{host_performance, prompt_cache};
use std::process::Command;

/// What a launch request is asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LaunchMode {
    /// `ib dry-run`: print the command as the adapter renders it.
    DryRun,
    /// `ib dry-run --effective`: print the command the daemon would spawn behind its gateway, as
    /// far as that is known without a daemon.
    DryRunEffective,
    /// `ib launch`: run the backend in the foreground.
    Run,
}

impl LaunchMode {
    /// The mode once `--effective` is known: only a dry run can show an effective command.
    fn with_effective(self, effective: bool) -> Result<Self, CliError> {
        match (self, effective) {
            (Self::DryRun, true) => Ok(Self::DryRunEffective),
            (Self::Run, true) => Err(CliError::EffectiveNeedsDryRun),
            (mode, _) => Ok(mode),
        }
    }
}

pub(super) fn launch(
    config: &Config,
    mut args: Vec<String>,
    mode: LaunchMode,
) -> Result<(), CliError> {
    let mode = mode.with_effective(take_flag(&mut args, "--effective"))?;
    let preset =
        take_option(&mut args, "--preset")?.unwrap_or(config.settings.default_preset.clone());
    let port = take_option(&mut args, "--port")?
        .map(|port| {
            port.parse::<u16>()
                .map(Port::from)
                .map_err(|_| CliError::InvalidPort { port })
        })
        .transpose()?;
    if args.is_empty() {
        return Err(CliError::NeedsModel { command: "launch" });
    }
    let request = LaunchRequest {
        model: args.remove(0),
        preset,
        port,
        extra_args: args,
    };
    match mode {
        LaunchMode::DryRun => {
            let mut plan = preview(config, &request)?;
            print_notes(&mut plan);
            println!("{}", plan.built());
            return Ok(());
        }
        LaunchMode::DryRunEffective => {
            let mut plan = effective_plan(config, &request)?;
            print_notes(&mut plan);
            println!("{}", plan.command());
            return Ok(());
        }
        LaunchMode::Run => {}
    }
    let mut plan = LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Foreground,
    )?;
    plan.check(config)?;
    print_notes(&mut plan);
    let host_performance =
        host_performance::HostPerformance::host().with_policy(config.settings.performance_hold);
    let lease = host_performance.acquire()?;
    let plan = plan.decorate(&cache_decoration(config, &plan));
    let process = foreground_process(config, &plan)?;
    let status = host_performance::run_protected(process, lease)?;
    host_performance::exit_like_child(status)
}

/// What the prompt cache asks of the foreground launch: the cache is prepared against the built
/// command, and a directory it cannot use takes the slot-cache options Inference Brain added out
/// of the launch again. The failure is reported and never stops the launch.
pub(super) fn cache_decoration(config: &Config, plan: &LaunchPlan) -> DecorateCtx {
    let mut ctx = DecorateCtx::default();
    if let Some(model) = config.model(&plan.built().model_key)
        && config.prompt_cache_enabled(model)
    {
        let cache = prompt_cache::prepare(config.prompt_cache_settings(), plan);
        if let Some(error) = cache.preparation_error() {
            eprintln!("prompt cache unavailable: {error}; starting without cache");
            ctx.strip_slot_cache = cache.strips_slot_save_path();
        }
    }
    ctx
}

/// The plan `ib dry-run` describes for `request`: its built command is the line `ib dry-run`
/// prints, exactly as the adapter renders it, its `@credential:` markers unresolved. Builds
/// nothing but the plan: nothing is created, read or started, and nothing is printed. (The model
/// file is read afterwards, by [`file_rule_lines`], by the command that prints the plan.)
pub(super) fn preview(config: &Config, request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
}

/// The lines for what the launch did with a source that its command does not show, one `note:`
/// each.
pub(super) fn note_lines(plan: &LaunchPlan) -> Vec<String> {
    plan.printed_precedence()
        .map(|note| format!("note: {note}"))
        .collect()
}

/// The `note:` lines for the rules that need a fact of the model file (R-02, R-10): the plan's
/// launch is judged against the GGUF artifact it names, which is read as far as those rules could
/// look (nothing for a launch no rule can fire on), and each finding is one line naming the
/// numbers of the file and is kept on the plan. A file that cannot be read says nothing. This is
/// the CLI's, which holds no lock: the daemon never reads a model file while it resolves a plan.
pub(super) fn file_rule_lines(plan: &mut LaunchPlan) -> Vec<String> {
    plan.judge_model_file()
        .iter()
        .map(|finding| format!("note: {finding}"))
        .collect()
}

/// Prints the [`note_lines`] of the plan, then its [`file_rule_lines`], on stderr, once, so that
/// stdout stays the command line.
fn print_notes(plan: &mut LaunchPlan) {
    for line in note_lines(plan).into_iter().chain(file_rule_lines(plan)) {
        eprintln!("{line}");
    }
}

/// The plan `ib dry-run --effective` describes for `request`: the plan of a daemon start as far as
/// it can be known without the daemon, in the form it is spawned behind the inference gateway
/// (the private port, bound to the loopback), so its command is the line the command prints.
/// Three of the six stages apply:
///
/// - S0 takes a staging transport option out,
/// - S2 adds the metrics flag where the engine has one, and
/// - S6 gives the engine the private port.
///
/// S1, S3, S4 and S5 are left out: they need the cache directory, the request log and the
/// conversation policy of a running daemon. The `@credential:` markers stay unresolved, and
/// nothing is created, read, started or printed: the notes are the plan's, like a dry run's, and
/// the command that asked for it prints them once (with the file rules' lines, which it gets by
/// reading the model file afterwards: [`file_rule_lines`]).
pub(super) fn effective_plan(
    config: &Config,
    request: &LaunchRequest,
) -> Result<LaunchPlan, CliError> {
    let plan = LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Primary,
    )?;
    let backend_port = private_port(plan.built().port)?;
    Ok(plan.started(backend_port))
}

/// The process `ib launch` runs for `plan`: the backend with its credentials resolved, as the
/// daemon starts it, after the engine's launch template has been made what this start needs
/// (`launcher::reader_template`, which the daemon's spawn applies too). `ib dry-run` prints the
/// command as written and never gets here, so no secret is ever printed and nothing is written.
pub(super) fn foreground_process(config: &Config, plan: &LaunchPlan) -> Result<Command, CliError> {
    crate::launcher::reader_template::apply(config, plan.command())?;
    let secrets = plan.materialize(&SystemKeyring::new())?;
    Ok(backend_process(plan.command(), &secrets)?)
}

pub(super) fn performance_run(args: &[String]) -> Result<(), CliError> {
    let delimiter = args
        .iter()
        .position(|arg| arg == "--")
        .ok_or(CliError::PerformanceRunDelimiter)?;
    let mut options = args[..delimiter].to_vec();
    let application =
        take_option(&mut options, "--application-id")?.unwrap_or_else(|| "inference-brain".into());
    let reason =
        take_option(&mut options, "--reason")?.unwrap_or_else(|| "Protected command".into());
    if let Some(option) = options.into_iter().next() {
        return Err(CliError::PerformanceRunOption { option });
    }
    let command_args = &args[delimiter + 1..];
    let Some(program) = command_args.first() else {
        return Err(CliError::PerformanceRunCommand);
    };
    let guard = host_performance::HostPerformance::for_application(&application, &reason);
    let lease = guard.acquire()?;
    let mut command = Command::new(program);
    command.args(&command_args[1..]);
    let status = host_performance::run_protected(command, lease)?;
    host_performance::exit_like_child(status)
}
