# 0003. Typed errors

Status: Accepted. The migration is complete.

## Context

Errors started as `String`s. A `Result<_, String>` that crosses a module boundary
drops the cause, leaves a caller nothing to match on but the text, and puts
decisions such as the HTTP status of a reply into comparisons of message wording.
Before the migration, most modules worked this way.

## Decision

Errors are enums derived with `thiserror`, which is the only dependency added for
this (`thiserror = "2"`). `anyhow` is not used.

- Each module or area defines its own enum with `Display`, `source()` and `From`
  for the errors it wraps (`io::Error`, `serde_json::Error`, a lower module's
  enum).
- No `Result<_, String>` across a module boundary, and no branching on error text.
- The `Display` text of a converted error equals the string it replaces, so the
  control-API replies, the command-line output and the event log stay
  byte-compatible. Each conversion adds a table test that pins the text.
- At the control boundary, `ControlError` names the categories: request
  validation 400, lifecycle conflict 409, shutting down 503, launch 502, I/O 500.
  `ControlError::status()` returns that HTTP status, module errors convert into
  `ControlError` (`From<SupervisorError>`, or the constructor of the category a
  route always answers with), and the status is a function of the type. Each
  category keeps the module's own error whole, so the reply text is its `Display`
  and its `source()` chain survives.
- The migration went bottom-up, so each commit compiled. Code that was moved or
  merged kept its error type until its module converted. While a neighbour was
  unconverted, the boundary call used `.map_err(|e| e.to_string())`; those calls
  were removed as the neighbour converted. New code starts typed.

## Consequences

- Causes survive through `source()`, tests assert on variants, and a status code
  cannot change because a message was reworded.
- More types and `From` impls than a string.
- The old wording is pinned, including wording that is awkward.
- State at the time of writing: every module returns a typed error. They exist in:
  - `protocol`, `http_lite`, `platform::{host, ipc, paths, process, signals}`,
    `electricity`, `args`, `backend_kind`, `config`, `host_config`, `config_edit`,
    `launch`, `launcher`, `backends`, `runtime_modes`, `doctor`, `credentials`,
    `hibernation_policy`, the GPU and NVML reads;
  - `host_performance`, `readiness`, `backend_shutdown`, the prompt cache and
    conversation archive, `hibernation`, `inference_gateway`, `context_probe`,
    `supervisor`, `control_http`, `control_plane`, `control_protocol`, `daemon`,
    `product`, `app`, `tui` and `cli`.
  - `ControlError::status()` exists and no code maps a message to a status.
  - The `.map_err(|error| error.to_string())` calls at the borders are gone, and
    the style gate's `Result<_, String>` ratchet is empty.
  - The egui front end (`gui`) turns the errors it shows into text and is replaced,
    not migrated.

The error model as it runs is in [Error model](../architecture.md#error-model).
