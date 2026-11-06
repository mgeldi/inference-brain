//! The diagnostic package (T-05D): one archive of the state a person hands a maintainer, redacted
//! on a best-effort basis — known secret names and shapes are removed, nothing more is promised,
//! and the person is told to read it before sharing. Start at `export`.
//!
//! The default package holds **structured, typed data only**: `metadata.json` (the versions and
//! platform of this build), `status.json` (`GET /status`, read as the daemon's own `StatusDto`),
//! `models.json` (the rows of `GET /models` through the public allowlist: a key that is not a field
//! of `PublicRow` cannot reach the package, and `PublicRow`'s keys are held to
//! `protocol::routing::PublicModelRow` by a test), `gateway.json` (`GET /gateway` projected to the
//! five keys of the read — it names the mode of the port's guard and never a token), `doctor.json`
//! (the configuration check, run in this process, with the model references taken out),
//! `hardware.json` (the snapshot's inventory), `configuration.json` (a typed view of the
//! configuration: the keys of the catalog's schema at every level, values of their type, and a
//! count of the fields left out — never a copy of the catalog, `config_view`) and `manifest.json`,
//! which lists what the package holds, what the scrubber looks for and what it does not. Two parts
//! are an explicit choice, because they hold text nobody typed into a typed field: `logs/<file>`
//! (the tail of each file of the product's log directory, `logs`, only when `Choices::logs`) and
//! `request-history.json` (`GET /requests`, only when `Choices::request_history`).
//!
//! The invariants:
//!
//! - **A catalog that does not load is never quoted.** A parser's error carries the line it could
//!   not read, which is where a credential pasted without its quotes sits. The doctor part, the
//!   configuration part and the daemon's `configuration.last_error` say the kind of fault, the
//!   file role, the line and the column (`fault`), and nothing of the words.
//! - **The export starts and stops nothing.** Every read of the daemon is a `GET` on the control
//!   socket, every file it touches is under the product's own directories, and the doctor check runs
//!   in this process: no lifecycle route is asked and the supervisor slot is not looked at.
//! - **Every byte of every part goes through the scrubber** (`service::scrub`): fields and keys that
//!   name a secret, URLs' userinfo and secret parameters, credential headers, `@credential:`
//!   references, secret shapes, and the home directory, replaced by `~`. A part cannot skip it, which
//!   is why a secret in a log, in a reply body or in the catalog is removed on the way out and not
//!   filtered part by part. The scrubber is a heuristic and the package says so: the job message and
//!   the manifest both say "best effort" and "review before you share".
//! - **Logs and history are asked for.** They are the parts a person can least afford to hand out,
//!   so each is read only when its choice is true.
//! - **The archive is private and never overwrites.** It is written atomically with `Mode::Private`
//!   (0600), create-only, into a folder that must already exist, at a path that ends in `.zip`.
//!
//! `GET /requests` has no DTO of its own: its body is the JSON the daemon answered, scrubbed field
//! by field (a body that is not JSON arrives from the client as the daemon's text in a `response`
//! field, and is scrubbed there) — the pass-through AD-3 keeps for a component with no type,
//! registered in `docs/development/style.md#exceptions`. Every part is capped at 512 KiB, and a log
//! file at its last 200 lines, so the package has a size a person can attach to a message.
//!
//! No lock is held across a socket read, a file read or the archive build: the snapshot lock is
//! taken and released per part.
mod config_view;
mod fault;
mod logs;

use super::actions::ActionResult;
use super::scrub::{Home, REMOVED, scrub_json};
use super::write_export;
use super::{ProductAction, ProductError, ProductService};
use crate::platform::fs::Mode;
use crate::protocol::models::{ModelRowDto, ModelsDto};
use crate::protocol::{routing::PublicModelRow, to_value};
use crate::sync::LockExt;
use fault::Fault;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// How long one control-socket read may take. A package for a daemon that does not answer says so;
/// it does not sit waiting for it.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
/// The last lines of one log file the package carries; a test reads the tail of a long log.
pub(super) const LOG_TAIL_LINES: usize = 200;
/// The largest one part. Beyond it the part is cut at a line and the cut is said.
const MAX_PART_BYTES: usize = 512 * 1024;
/// The version of this package's own layout, so a reader knows what it is looking at.
const PACKAGE_SCHEMA: u32 = 3;
/// The keys of `GET /gateway` the package carries: the whole of that document, which is five keys
/// and never a token (`protocol::gateway::GatewayDto`). A test pins this list to the type's fields.
const GATEWAY_KEYS: [&str; 5] = ["address", "auth", "lan_exposed", "listening", "port"];
/// What the job's message and the manifest say about the redaction. The words are chosen: the
/// package is a best effort, never a promise that nothing secret is in it.
pub(super) const NOTICE: &str = "Redacted on a best-effort basis: known secret names and shapes were removed, nothing more. Review the package before you share it";

/// What the person chose to add to the package beyond its typed default.
#[derive(Clone, Copy, Debug)]
pub(super) struct Choices {
    /// `GET /requests`: the control calls the daemon answered.
    pub(super) request_history: bool,
    /// The tail of the files of the log directory: free text a backend printed.
    pub(super) logs: bool,
}

/// One file of the package.
pub(super) struct Part {
    name: String,
    text: String,
}

/// The package for the action that asks for it: the destination and the two switches, read off the
/// action here, where the parts and their choices are owned, so the dispatch of an action stays one
/// call. `run_pinned` answers `ExportDiagnostics` with this; the refusal is the dispatch's shape
/// rule, naming the action, and no window can reach it.
pub(super) fn export_action(service: &ProductService, action: ProductAction) -> ActionResult {
    let ProductAction::ExportDiagnostics {
        destination,
        include_request_history,
        include_logs,
    } = action
    else {
        return Err(ProductError::PackageNeedsAction {
            label: super::action_label(&action),
        });
    };
    export(
        service,
        &destination,
        Choices {
            request_history: include_request_history,
            logs: include_logs,
        },
    )
}

/// Build the diagnostic package and publish it at `destination`: the parts, every one of them
/// scrubbed, and one private atomic write of the archive.
pub(super) fn export(
    service: &ProductService,
    destination: &Path,
    choices: Choices,
) -> ActionResult {
    require_zip(destination)?;
    let home = home();
    let mut parts = collect(service, choices, &home);
    let manifest = manifest_part(&parts, choices);
    parts.push(manifest);
    let entries: Vec<String> = parts.iter().map(|part| part.name.clone()).collect();
    let bytes = archive(&parts).map_err(|source| ProductError::WriteDiagnostics {
        path: destination.to_path_buf(),
        source,
    })?;
    // Private: a package names directories, models and jobs, so it starts out 0600 and the
    // person makes it readable when they hand it over.
    let warning = write_export(destination, &bytes, Mode::Private)?;
    let exported = format!("A diagnostic package was written. {NOTICE}");
    let message = match warning {
        Some(warning) => format!("{exported}. Warning: {warning}"),
        None => exported,
    };
    Ok((
        json!({
            "destination": destination,
            "entries": entries,
            "bytes": bytes.len(),
            "request_history": choices.request_history,
            "logs": choices.logs,
        }),
        message,
    ))
}

/// A diagnostic package is a `.zip` file: the person's dialog names one, and a path that ends
/// otherwise would write an archive under a name that hides what it is.
fn require_zip(destination: &Path) -> Result<(), ProductError> {
    let zip = destination
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"));
    if zip {
        Ok(())
    } else {
        Err(ProductError::DiagnosticsNeedZip {
            path: destination.to_path_buf(),
        })
    }
}

/// Every part of the package, in the order it is written.
fn collect(service: &ProductService, choices: Choices, home: &Home) -> Vec<Part> {
    let mut parts = vec![
        metadata_part(home),
        status_part(service, home),
        models_part(service, home),
        gateway_part(service, home),
        hardware_part(service, home),
        doctor_part(service, home),
        configuration_part(service, home),
    ];
    if choices.logs {
        parts.extend(logs::log_parts(&service.inner.paths.logs, home));
    }
    if choices.request_history {
        parts.push(request_history_part(service, home));
    }
    parts
}

/// The manifest: what the package holds, what the scrubber looks for and what it leaves.
fn manifest_part(parts: &[Part], choices: Choices) -> Part {
    json_part(
        "manifest.json",
        &json!({
            "package": "inference-brain diagnostics",
            "schema": PACKAGE_SCHEMA,
            "request_history": choices.request_history,
            "logs": choices.logs,
            "entries": parts.iter().map(|part| part.name.clone()).collect::<Vec<_>>(),
            "notice": NOTICE,
            "redacted": [
                "values of fields and keys whose names suggest a secret (token, key, password, secret, credential, authorization, cookie, session and their spellings)",
                "the user info and the secret parameters of a URL",
                "the value of an Authorization or Cookie header",
                "@credential: references",
                "values shaped like a token, a key or a long random string",
                "the gateway token, which is never read",
                "the home directory, replaced by ~",
                "the private keys of a model row",
                "the configuration is a typed view: only the keys of the catalog's schema, at every level, with values of their type; fields it does not know are counted, never copied",
                "the model references of the configuration check",
                "a catalog that does not load is reported by its kind, its line and its column and is never quoted",
            ],
            "not_covered": [
                "a secret written in prose, under a name and in a shape the scrubber does not know",
                "a value on the line after its name, a user:password@host without a scheme, a short flag such as -p",
                "the home directories of other users and a user name outside a home directory",
                "text in a log, which a backend writes as it likes",
            ],
            "not_included_unless_asked": ["logs", "request history"],
        }),
        &Home::none(),
    )
}

/// The versions and the platform of the build that wrote the package.
fn metadata_part(home: &Home) -> Part {
    json_part(
        "metadata.json",
        &json!({
            "product_version": env!("CARGO_PKG_VERSION"),
            "package_schema": PACKAGE_SCHEMA,
            "os": std::env::consts::OS,
            "architecture": std::env::consts::ARCH,
            "family": std::env::consts::FAMILY,
            "features": {
                "tray": cfg!(feature = "tray"),
                "host_performance": cfg!(feature = "host-performance"),
            },
        }),
        home,
    )
}

/// The daemon's status as the daemon writes it: the reply read as `StatusDto` and written back by
/// the same read the snapshot uses, so a key that is not the status document's cannot ride in.
fn status_part(service: &ProductService, home: &Home) -> Part {
    let value = match service.read_status() {
        Some(mut status) => {
            fault::reduce_daemon_error(&mut status);
            json!({"status": status})
        }
        None => unavailable("the daemon answered no status"),
    };
    json_part("status.json", &value, home)
}

/// The model list, through the public allowlist: the private keys of a row — its file, its local
/// path, its backend program, its hint, its reference, its history — are not fields of `PublicRow`.
fn models_part(service: &ProductService, home: &Home) -> Part {
    let value = match read(service, "/models") {
        Some(body) => match serde_json::from_value::<ModelsDto>(body) {
            Ok(document) => json!({"models": public_rows(&document)}),
            // The parser's words quote a fragment of what it read, and a newer daemon's document is
            // not a thing to hand out: the part says that it did not read, and nothing more.
            Err(_) => unavailable("the model list did not read as this build's own document"),
        },
        None => unavailable("the daemon answered no model list"),
    };
    json_part("models.json", &value, home)
}

/// The exposure of the public inference port, projected to the five keys of the read: the mode of
/// its guard, never its token.
fn gateway_part(service: &ProductService, home: &Home) -> Part {
    let value = match read(service, "/gateway") {
        Some(body) => project(&body, &GATEWAY_KEYS),
        None => unavailable("the daemon answered no gateway state"),
    };
    json_part("gateway.json", &value, home)
}

/// The hardware inventory of the snapshot: cards, threads, memory and the tools the product looked
/// for. No probe is run for the package.
fn hardware_part(service: &ProductService, home: &Home) -> Part {
    let inventory = service.inner.snapshot.lock_recover().hardware.clone();
    json_part("hardware.json", &to_json_value(&inventory), home)
}

/// The doctor report on the catalog this product owns, run in this process: no model is loaded and
/// nothing is started for it. The report names each model's `source=` — its reference or its file —
/// and the package keeps the references out of the catalog, so they are out of the report too. A
/// check that did not pass is reported by its fault and never by the checker's words, which quote
/// the catalog.
fn doctor_part(service: &ProductService, home: &Home) -> Part {
    let value = match service.catalog_text() {
        Err(_) => failed(&Fault::Unreadable),
        Ok(raw) => match service.preflight(None, false) {
            Ok(report) if report.valid => without_sources(to_json_value(&report)),
            _ => failed(&Fault::of_text(&raw)),
        },
    };
    json_part("doctor.json", &value, home)
}

/// The report of a check that did not pass: the verdict and where it failed.
fn failed(fault: &Fault) -> Value {
    json!({"valid": false, "error": fault.to_value()})
}

/// `value` with the `source=<reference>` words of every string replaced by `source=[removed]`.
fn without_sources(value: Value) -> Value {
    match value {
        Value::String(text) => Value::String(
            text.split_inclusive(char::is_whitespace)
                .map(|word| match word.strip_prefix("source=") {
                    Some(reference) => {
                        let trailing = &reference[reference.trim_end().len()..];
                        format!("source={REMOVED}{trailing}")
                    }
                    None => word.to_owned(),
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(without_sources).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, found)| (key, without_sources(found)))
                .collect(),
        ),
        other => other,
    }
}

/// The configuration, as the typed view of `config_view`. It is built from typed fields and is
/// not run through the name-judging JSON scrub: its key names are the schema's, and `key` is one.
fn configuration_part(service: &ProductService, home: &Home) -> Part {
    let text = match service.catalog_text() {
        Ok(raw) => config_view::configuration_text(&raw, home),
        Err(_) => config_view::unreadable_text(),
    };
    Part {
        name: "configuration.json".to_owned(),
        text: cap(text),
    }
}

/// The control call history, read only when it was asked for.
fn request_history_part(service: &ProductService, home: &Home) -> Part {
    let value =
        read(service, "/requests").unwrap_or_else(|| unavailable("the daemon answered no history"));
    json_part("request-history.json", &value, home)
}

/// One read of the control socket: `None` is a daemon that is not there, not a failed export.
fn read(service: &ProductService, path: &str) -> Option<Value> {
    service
        .control_request("GET", path, &Value::Null, READ_TIMEOUT)
        .ok()
}

/// A part that says the daemon, the file or the check did not answer, with the words it used.
fn unavailable(reason: &str) -> Value {
    json!({"unavailable": reason})
}

/// A value as JSON, with the marker that says it did not write when it cannot be written.
fn to_json_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or_else(|_| unavailable("the document did not write"))
}

/// One row of the model document as the package carries it: the keys of the public allowlist, and
/// nothing else. The list of keys a public row has is `protocol::routing::PublicModelRow`;
/// `public_row_keys` reads it from the type, and a test holds this struct to it.
#[derive(Clone, Debug, Serialize)]
struct PublicRow {
    model_key: String,
    context_window: u32,
    aliases: Vec<String>,
    roles: Vec<String>,
    parallel_slots: Option<u32>,
    slot_context: Option<u32>,
    effective_slots: Option<u32>,
    slot_policy: Option<String>,
}

/// The rows of `GET /models` as public rows, with the roles of the document's table resolved to the
/// model each names. Each row is written through the type and then kept to the keys of
/// [`public_row_keys`], so the allowlist is the filter as well as the shape: a field of `PublicRow`
/// that the public port does not publish reaches no package.
fn public_rows(document: &ModelsDto) -> Vec<Value> {
    let keys = public_row_keys();
    let allowed: Vec<&str> = keys.iter().map(String::as_str).collect();
    document
        .models
        .iter()
        .map(|row| public_row(row, role_names(document, row.key.as_str())))
        .map(|row| project(&to_json_value(&row), &allowed))
        .collect()
}

/// The row of one model document entry, as the public port publishes it.
fn public_row(row: &ModelRowDto, roles: Vec<String>) -> PublicRow {
    PublicRow {
        model_key: row.key.clone(),
        context_window: row.context,
        aliases: names(row.alias.as_str()),
        roles,
        parallel_slots: row.parallel_slots,
        slot_context: row.slot_context,
        effective_slots: row.effective_slots,
        slot_policy: row.slot_policy.clone(),
    }
}

/// The role names of the document's table that resolve to `key`, in name order.
fn role_names(document: &ModelsDto, key: &str) -> Vec<String> {
    document
        .roles
        .iter()
        .filter(|(_, role)| role.model == key)
        .map(|(name, _)| name.clone())
        .collect()
}

/// The names of one row, as the document writes them: a comma-separated list, empty for none.
fn names(list: &str) -> Vec<String> {
    list.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `value` with only `keys` of its top level kept, in the order they are listed. This is how the
/// gateway reply is held to its five documented keys: a key the daemon gains is a decision here.
fn project(value: &Value, keys: &[&str]) -> Value {
    let mut map = Map::new();
    for key in keys {
        if let Some(found) = value.get(*key) {
            map.insert((*key).to_owned(), found.clone());
        }
    }
    Value::Object(map)
}

/// The keys the public port publishes for one model: the contract `PublicRow` is held to, read from
/// the type so that a new public key is visible here.
pub(crate) fn public_row_keys() -> BTreeSet<String> {
    to_value(&PublicModelRow::default())
        .as_object()
        .into_iter()
        .flat_map(|map| map.keys().cloned())
        .collect()
}

/// A part of JSON: the tree scrubbed field by field, written pretty, and its paths collapsed. The
/// line scrubber is not run over JSON text, where a value sits on the line after its key and
/// replacing it there would break the document.
fn json_part(name: &str, value: &Value, home: &Home) -> Part {
    let text =
        serde_json::to_string_pretty(&scrub_json(value, home)).unwrap_or_else(|_| "{}\n".into());
    Part {
        name: name.to_owned(),
        text: cap(home.collapse(&text)),
    }
}

/// The bytes of one archive: every part, in the order it was built.
fn archive(parts: &[Part]) -> std::io::Result<Vec<u8>> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for part in parts {
        writer.start_file(part.name.as_str(), options)?;
        writer.write_all(part.text.as_bytes())?;
    }
    writer
        .finish()
        .map(std::io::Cursor::into_inner)
        .map_err(std::io::Error::other)
}

/// The homes of the current user as the paths of this machine know them: `$HOME` on Unix,
/// `%USERPROFILE%` on Windows, each also as the canonical path a link resolves to. Empty values name
/// no home, and a package with no `~` in it.
fn home() -> Home {
    let mut paths: Vec<PathBuf> = Vec::new();
    for name in ["HOME", "USERPROFILE"] {
        let Some(value) = std::env::var_os(name).filter(|value| !value.is_empty()) else {
            continue;
        };
        let path = PathBuf::from(value);
        paths.extend(std::fs::canonicalize(&path).ok());
        paths.push(path);
    }
    Home::of(&paths)
}

/// The last `lines` of `text`, saying how many were dropped.
fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    if all.len() <= lines {
        return text.to_owned();
    }
    let dropped = all.len() - lines;
    format!(
        "... {dropped} earlier lines dropped ...\n{}\n",
        all[dropped..].join("\n")
    )
}

/// A part that is too large: cut at a line boundary, with the cut said.
fn cap(text: String) -> String {
    if text.len() <= MAX_PART_BYTES {
        return text;
    }
    let mut cut = MAX_PART_BYTES;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = &text[..cut];
    let line_end = head.rfind('\n').unwrap_or(cut);
    format!(
        "{}\n... part cut at {line_end} bytes ...\n",
        &head[..line_end]
    )
}
