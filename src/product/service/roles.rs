//! The role assignments of this user: `SetRole` and `ClearRole` write the **user catalog**, the
//! file the daemon layers over the catalog it loads (`docs/configuration.md#user-catalog`).
//!
//! A role is the user's own: the shared catalog is the machine's file and is never written here.
//! That is why this module does not go through `save_catalog` like the model actions do — the
//! product's catalog file is not where a role lives, and rewriting a whole catalog text to change
//! one line is not what a person's hand-written config file deserves.
//!
//! The write is the `config_edit` path: read the file, edit **only the bytes of the one role**
//! (`toml_edit` spans, so comments, blank lines, quote styles, the file's own line endings and every
//! other table are left exactly as they are), validate the candidate exactly as the daemon loads it
//! (the shared catalog, this candidate as the user catalog, then the overlay and the environment,
//! with the role rules of `config::roles`: the model exists, the mode is one its table has, the name
//! is a name the port can route), and publish it atomically and privately. Start at `set_role` and
//! `clear_role`; the surgery of the text is `set_role_text` and `clear_role_text`, and the entry
//! keeps the form the file wrote it in — an inline value stays an inline value, a `[roles.<name>]`
//! block stays a block, and a new entry joins the roles region in the form that region is written in.
//!
//! Publishing with a new stamp **is** the trigger: the daemon's refresher watches the user catalog
//! like the catalog and the overlay (`control_plane::ControlPlane::reload_config`) and reloads the
//! catalog when it changes. Nothing is restarted and no model is touched; the next request that
//! names the role is routed.
//!
//! Where the role goes is the binding the change was pinned to (`binding`): the user catalog the
//! daemon names (`UserCatalog::Named`), refused when the daemon does not say (`Unknown`), and only
//! for a service with no daemon to ask (`Derived`) the file this process's own environment names.
//! A role written to a file the daemon does not read would "succeed" and change nothing.
//!
//! The lock: `operation_lock` (`begin_roles`) is held for the whole read-edit-validate-publish,
//! so two role writes from one process cannot interleave, and the publish is refused when the
//! service has been moved to another catalog or another user catalog meanwhile. The `config_edit` commit is optimistic: a
//! file that changed on disk since it was read is refused, not overwritten. The validation copy of
//! the candidate lives under the product's own `staging` directory and is removed on every path out
//! of the check.

use super::actions::ActionResult;
use super::binding::{Operation, config_home_environment};
use super::with_warnings;
use super::{CatalogBinding, ProductService, UserCatalog};
use crate::config::Config;
use crate::config::user_catalog::parse_user_catalog;
use crate::config_edit::{PreparedConfigEdit, require_absent};
use crate::platform::fs::{PrivateOpen, private_directory, private_file};
use crate::product::storage;
use crate::product::types::{RoleAssigned, RoleAssignment, RoleCleared};
use crate::product::{Cause, ProductError};
use serde_json::Value;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use toml_edit::{Document, InlineTable, Item, Value as TomlValue};

/// Set one role of the user catalog: `name` dispatches to `model`, in `mode` when one is given.
pub(super) fn set_role(
    service: &ProductService,
    pin: &CatalogBinding,
    name: &str,
    model: &str,
    mode: Option<&str>,
) -> ActionResult {
    let operation = service.begin_roles(pin)?;
    let path = user_catalog_file(&operation)?;
    let text = storage::read_or_empty(&path).map_err(ProductError::Storage)?;
    let candidate = set_role_text(&text, name, model, mode)?;
    let config = validate_candidate(service, &pin.catalog, &path, &candidate)?;
    operation.still_bound()?;
    publish(&path, &candidate)?;
    assigned(&config, &path, name, model, mode)
}

/// Remove one role from the user catalog.
pub(super) fn clear_role(
    service: &ProductService,
    pin: &CatalogBinding,
    name: &str,
) -> ActionResult {
    let operation = service.begin_roles(pin)?;
    let path = user_catalog_file(&operation)?;
    let text = storage::read_or_empty(&path).map_err(ProductError::Storage)?;
    if !user_roles(&text)?.iter().any(|own| own == name) {
        return Err(if shared_has_role(&pin.catalog, name)? {
            ProductError::RoleOfSharedCatalog {
                name: name.to_owned(),
            }
        } else {
            ProductError::RoleNotSet {
                name: name.to_owned(),
            }
        });
    }
    let candidate = clear_role_text(&text, name)?;
    validate_candidate(service, &pin.catalog, &path, &candidate)?;
    operation.still_bound()?;
    publish(&path, &candidate)?;
    let cleared = RoleCleared {
        role: name.to_owned(),
        path,
    };
    Ok((
        serde_json::to_value(cleared).map_err(ProductError::Json)?,
        format!("Role `{name}` removed from your catalog"),
    ))
}

/// The user catalog file this change writes: the one the binding names. A service with no daemon to
/// ask derives it the way the daemon does, from the environment. A catalog that *is* its own user
/// catalog is refused, because the only thing a "role of the user catalog" write could do there is
/// write the shared file.
pub(super) fn user_catalog_file(operation: &Operation<'_>) -> Result<PathBuf, ProductError> {
    let shared = &operation.pin().catalog;
    let path = match &operation.pin().user_catalog {
        UserCatalog::Named(path) => path.clone(),
        UserCatalog::Unknown => return Err(ProductError::UserCatalogUnknown),
        // Not asked of the loaded configuration: a role to be repaired is why that does not load.
        UserCatalog::Derived => {
            crate::platform::paths::user_catalog_path(crate::host_config::process_environment)
                .ok_or(ProductError::NoUserCatalogDirectory)?
        }
    };
    if crate::host_config::same_file(&path, shared) {
        return Err(ProductError::UserCatalogIsShared);
    }
    Ok(path)
}

/// Whether the catalog as the daemon loads it has a role of this name: a role that is not in the
/// user's own file but is in the loaded configuration comes from the shared one.
fn shared_has_role(shared: &Path, name: &str) -> Result<bool, ProductError> {
    let config =
        Config::load(shared).map_err(|source| ProductError::UserCatalog(Cause::new(source)))?;
    Ok(config.roles.contains_key(name))
}

/// The role names of the user catalog text itself, as the catalog reader builds them. The merged
/// config is no guide here: a name of the shared catalog is in it too, and that one is not the
/// user's to remove.
fn user_roles(text: &str) -> Result<Vec<String>, ProductError> {
    parse_user_catalog(text)
        .map(|user| user.roles.keys().cloned().collect())
        .map_err(|source| ProductError::UserCatalog(Cause::new(source)))
}

/// The candidate as the daemon will load it: the shared catalog, with the candidate staged as this
/// user's catalog in its own directory, the overlay and the environment after it. A refusal is the
/// loader's own words, and nothing has been written for it.
fn validate_candidate(
    service: &ProductService,
    shared: &Path,
    path: &Path,
    text: &str,
) -> Result<Config, ProductError> {
    let staging = service
        .inner
        .paths
        .staging
        .join(format!("user-catalog-check-{}", std::process::id()));
    // best effort: a copy an earlier run of this process id left is scratch, not the user's file
    let _ = std::fs::remove_dir_all(&staging);
    let result = stage(&staging, text).and_then(|()| load_staged(shared, path, &staging));
    // best effort: the staged copy is a scratch file of this check
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// Writes the candidate to `<staging>/inference-brain/catalog.toml`, the place the loader looks.
fn stage(staging: &Path, text: &str) -> Result<(), ProductError> {
    let directory = staging.join("inference-brain");
    private_directory(&directory)
        .map_err(|source| ProductError::UserCatalog(Cause::new(source)))?;
    let staged = directory.join("catalog.toml");
    let mut file = private_file(&staged, PrivateOpen::CreateNew)
        .map_err(|source| ProductError::UserCatalog(Cause::new(source)))?;
    file.write_all(text.as_bytes())
        .map_err(|source| ProductError::UserCatalog(Cause::new(source)))
}

/// Loads the shared catalog with the staged directory as the user's configuration directory: every
/// rule of `host_config` runs on the candidate, the roles included. The shared catalog is the file
/// the change is pinned to, which is the daemon's own for a shell that attached to one.
fn load_staged(shared: &Path, path: &Path, staging: &Path) -> Result<Config, ProductError> {
    Config::load_with_env(shared, config_home_environment(staging.to_path_buf())).map_err(
        |source| ProductError::RoleCandidate {
            path: path.to_path_buf(),
            source: Cause::new(source),
        },
    )
}

/// Publishes the candidate. A file that is there goes through the `config_edit` commit, which
/// compares the file's version right before the rename: one that changed on disk since it was read
/// is refused, not overwritten, and the published file keeps the permissions it had. A file that is
/// not there is made private (0600: a user catalog holds paths and may hold model arguments), and
/// only if nothing is at the path: `config_edit::require_absent` is the door that never replaces a
/// file it did not read.
pub(super) fn publish(path: &Path, text: &str) -> Result<(), ProductError> {
    if path.exists() {
        return PreparedConfigEdit::read(path)
            .and_then(|edit| edit.with_output(text.to_owned()).commit())
            .map_err(|source| ProductError::UserCatalog(Cause::new(source)));
    }
    require_absent(path).map_err(|source| ProductError::UserCatalog(Cause::new(source)))?;
    storage::write_private(path, text.as_bytes()).map_err(ProductError::Storage)
}

/// What the write reports: the role as the catalog has it now, and every other role of the same
/// model, because a mode between two of them is a restart the person should hear about first.
fn assigned(
    config: &Config,
    path: &Path,
    name: &str,
    model: &str,
    mode: Option<&str>,
) -> Result<(Value, String), ProductError> {
    let others: Vec<RoleAssignment> = config
        .roles_of(model)
        .into_iter()
        .filter(|role| role.name != name)
        .map(|role| RoleAssignment {
            name: role.name.clone(),
            model: role.model.clone(),
            mode: role.mode.clone(),
        })
        .collect();
    // The roles of this model that ask a mode of their own: each of them is a restart away.
    let clash: Vec<&RoleAssignment> = others
        .iter()
        .filter(|other| other.mode.as_deref() != mode)
        .collect();
    let conflict = !clash.is_empty();
    let words = format!(
        "Role `{name}` set to model `{model}`{}",
        mode.map(|mode| format!(" in mode `{mode}`"))
            .unwrap_or_default()
    );
    let warnings: Vec<String> = clash
        .iter()
        .map(|other| {
            format!(
                "role `{}` asks model `{model}` in {} of its own: a request that moves between them restarts the model",
                other.name,
                other
                    .mode
                    .as_deref()
                    .map_or("no mode".to_owned(), |mode| format!("mode `{mode}`"))
            )
        })
        .collect();
    let assigned = RoleAssigned {
        role: name.to_owned(),
        model: model.to_owned(),
        mode: mode.map(str::to_owned),
        path: path.to_path_buf(),
        other_roles: others,
        mode_conflict: conflict,
    };
    Ok((
        serde_json::to_value(assigned).map_err(ProductError::Json)?,
        with_warnings(&words, &warnings),
    ))
}

// ---- the surgery of the text -------------------------------------------------------------------

/// One byte edit of the file's text: `range` becomes `with`. An insertion is an empty range.
struct Edit {
    range: Range<usize>,
    with: String,
}

/// Applies the edits, rightmost first, so no offset moves under a later one.
fn apply(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start));
    let mut out = text.to_owned();
    for edit in edits {
        out.replace_range(edit.range, &edit.with);
    }
    out
}

/// The replacement of `range` by `with`.
fn replace(range: Range<usize>, with: String) -> Edit {
    Edit { range, with }
}

/// The insertion of `with` at `at`.
fn insert(at: usize, with: String) -> Edit {
    Edit {
        range: at..at,
        with,
    }
}

/// One role entry as the file wrote it: the bytes of its inline value, or the bytes of the keys of
/// its `[roles.<name>]` block and of the block's header.
enum Entry {
    Value(Range<usize>),
    Block {
        header: Option<Range<usize>>,
        model: Range<usize>,
        mode: Option<Range<usize>>,
    },
}

/// The user catalog text, parsed so that every value knows the bytes it sits on.
fn parse(text: &str) -> Result<Document<&str>, ProductError> {
    Document::parse(text).map_err(|source| ProductError::UserCatalog(Cause::new(source)))
}

/// The `[roles]` node of a parsed document, in whichever of the four forms a hand-written file
/// uses: a `[roles]` header, `[roles.<name>]` blocks, root dotted keys, or one inline table.
fn roles_node<'a>(document: &'a Document<&str>) -> Option<&'a Item> {
    document.get("roles").filter(|item| item.is_table_like())
}

/// The entry of one role name: the bytes a write to it touches.
fn entry(document: &Document<&str>, name: &str) -> Option<Entry> {
    let item = roles_node(document)?.as_table_like()?.get(name)?;
    if let Some(table) = item.as_table() {
        let model = table.get("model").and_then(Item::span)?;
        return Some(Entry::Block {
            header: table.span(),
            model,
            mode: table.get("mode").and_then(Item::span),
        });
    }
    item.span().map(Entry::Value)
}

/// The text with role `name` set to `model` and `mode`, in the form the entry is written in.
fn set_role_text(
    text: &str,
    name: &str,
    model: &str,
    mode: Option<&str>,
) -> Result<String, ProductError> {
    let document = parse(text)?;
    let edits = match entry(&document, name) {
        Some(Entry::Value(span)) => vec![replace(span, role_value(model, mode))],
        Some(Entry::Block {
            header,
            model: at,
            mode: has_mode,
        }) => {
            let mut edits = vec![replace(at.clone(), quoted(model))];
            match (mode, has_mode) {
                (Some(mode), Some(span)) => edits.push(replace(span, quoted(mode))),
                // A mode line of a *dotted* entry (`[roles]` + `coder.model = "a"`) would have to be
                // written with the dotted key, and the dotted key of the entry is not in the bytes
                // this edit sees. Such a file is the person's to edit; this app says so.
                (Some(_), None) if header.is_none() => {
                    return Err(no_shape(
                        "a role entry of dotted keys, which has no mode line of its own to add",
                    ));
                }
                (Some(mode), None) => {
                    edits.push(insert(
                        next_line(text, at.end),
                        line(text, &at, "mode", &quoted(mode)),
                    ));
                }
                (None, Some(span)) => edits.push(replace(line_range(text, span), String::new())),
                (None, None) => {}
            }
            edits
        }
        None => return add_entry(text, &document, name, model, mode),
    };
    Ok(apply(text, edits))
}

/// The refusal of a form the surgery does not touch, in the words of `ProductError::RoleTableShape`.
fn no_shape(shape: &'static str) -> ProductError {
    ProductError::RoleTableShape { shape }
}

/// The text with role `name` gone: its line, or its whole block, and every other byte as it was.
pub(super) fn clear_role_text(text: &str, name: &str) -> Result<String, ProductError> {
    let document = parse(text)?;
    let entry = entry(&document, name).ok_or_else(|| ProductError::RoleNotSet {
        name: name.to_owned(),
    })?;
    if let Some(whole) = roles_node(&document)
        .filter(|item| item.is_inline_table())
        .and_then(Item::span)
    {
        return clear_inline(text, whole, name);
    }
    let edits = match entry {
        Entry::Value(span) => vec![replace(line_range(text, span), String::new())],
        Entry::Block {
            header: Some(header),
            model,
            mode,
        } => {
            let last = mode.map_or(model.end, |mode| mode.end);
            vec![replace(
                line_start(text, header.start)..next_line(text, header.end.max(last)),
                String::new(),
            )]
        }
        Entry::Block {
            header: None,
            model,
            mode,
        } => key_line_edits(text, model, mode),
    };
    Ok(apply(text, edits))
}

/// The text with role `name` out of the one inline table at `whole`: its line holds the others too.
fn clear_inline(text: &str, whole: Range<usize>, name: &str) -> Result<String, ProductError> {
    let mut table = text
        .get(whole.clone())
        .and_then(|inline| inline.trim().parse::<TomlValue>().ok())
        .and_then(|value| value.as_inline_table().cloned())
        .ok_or_else(|| no_shape("an inline roles table that does not read on its own"))?;
    table.remove(name);
    Ok(apply(text, vec![replace(whole, table.to_string())]))
}

/// The lines of a `[roles.<name>]` table that has no header of its own (a dotted entry): each key's
/// line goes on its own, since there is no block to take.
fn key_line_edits(text: &str, model: Range<usize>, mode: Option<Range<usize>>) -> Vec<Edit> {
    let mut edits = vec![replace(line_range(text, model), String::new())];
    if let Some(mode) = mode {
        edits.push(replace(line_range(text, mode), String::new()));
    }
    edits
}

/// Where a new role joins the file, in the form the roles region is written in.
enum Region {
    /// Under a `[roles]` header, after its own entries.
    Header(usize),
    /// Among root dotted keys `roles.<name> = { ... }`.
    Dotted(usize),
    /// After the last `[roles.<name>]` block.
    Blocks(usize),
    /// Inside one `roles = { ... }` inline table.
    Inline(usize, bool),
    /// The file has no roles table: it gains one at its end.
    Missing,
}

/// The text with a new entry added, in the shape of the region that holds the roles.
fn add_entry(
    text: &str,
    document: &Document<&str>,
    name: &str,
    model: &str,
    mode: Option<&str>,
) -> Result<String, ProductError> {
    let key = key_name(name);
    let ending = ending_of(text);
    let role = role_value(model, mode);
    let (at, added) = match region(text, document) {
        Region::Header(at) => (at, format!("{key} = {role}{ending}")),
        Region::Dotted(at) => (at, format!("roles.{key} = {role}{ending}")),
        Region::Blocks(at) => (at, block(text, &key, model, mode)),
        Region::Inline(at, first) => (
            at,
            format!("{}{key} = {role}", if first { " " } else { ", " }),
        ),
        Region::Missing => {
            let head = if text.trim().is_empty() {
                format!("[roles]{ending}")
            } else {
                format!("{ending}[roles]{ending}")
            };
            (text.len(), format!("{head}{key} = {role}{ending}"))
        }
    };
    Ok(apply(text, vec![insert(at, added)]))
}

/// The roles region of a parsed document, and the offset a new entry is written at.
fn region(text: &str, document: &Document<&str>) -> Region {
    let Some(item) = roles_node(document) else {
        return Region::Missing;
    };
    if let Some(inline) = item.as_inline_table() {
        let last = inline
            .iter()
            .filter_map(|(_, value)| value.span())
            .max_by_key(|span| span.end);
        return Region::Inline(
            last.clone().map_or_else(
                || {
                    item.span()
                        .map_or(text.len(), |span| span.end.saturating_sub(1))
                },
                |span| span.end,
            ),
            last.is_none(),
        );
    }
    let Some(table) = item.as_table() else {
        return Region::Missing;
    };
    // An implicit table (blocks, dotted keys) reports the span of the `roles` part of the first key
    // that made it, so only the `[` of the text tells a real `[roles]` header from that.
    let header = table
        .span()
        .filter(|span| starts_with_bracket(text, Some(span.clone())));
    if let Some(header) = header {
        return Region::Header(
            entries_end(text, table, true).unwrap_or_else(|| next_line(text, header.end)),
        );
    }
    let blocks = table
        .iter()
        .any(|(_, item)| starts_with_bracket(text, item.span()));
    let at = entries_end(text, table, false).unwrap_or(text.len());
    if blocks {
        Region::Blocks(at)
    } else {
        Region::Dotted(at)
    }
}

/// Whether the bytes at the start of this item are a table header: `[roles.<name>]` blocks and
/// root dotted keys are told apart by what their item's first byte is.
fn starts_with_bracket(text: &str, span: Option<Range<usize>>) -> bool {
    span.is_some_and(|span| {
        text.get(span.start..span.end)
            .is_some_and(|head| head.starts_with('['))
    })
}

/// The start of the line after the last entry of `table`: `direct` counts only the entries written
/// under the table's own header, never its sub-tables, so a new line stays in the right section.
fn entries_end(text: &str, table: &dyn toml_edit::TableLike, direct: bool) -> Option<usize> {
    let mut end = None;
    for (_, item) in table.iter() {
        if direct && item.is_table() {
            continue;
        }
        for span in spans_of(item) {
            end = Some(end.map_or(span.end, |seen: usize| seen.max(span.end)));
        }
    }
    end.map(|end| next_line(text, end))
}

/// Every byte range one item occupies: its own value, and for a table its header and every key's.
fn spans_of(item: &Item) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    if let Some(table) = item.as_table() {
        found.extend(table.span());
        for (_, child) in table.iter() {
            found.extend(spans_of(child));
        }
    } else {
        found.extend(item.span());
    }
    found
}

/// A `[roles.<name>]` block for a new entry, in the shape of the blocks the file already has.
fn block(text: &str, key: &str, model: &str, mode: Option<&str>) -> String {
    let ending = ending_of(text);
    let mut keys = format!("model = {}{ending}", quoted(model));
    if let Some(mode) = mode {
        keys.push_str(&format!("mode = {}{ending}", quoted(mode)));
    }
    format!("{ending}[roles.{key}]{ending}{keys}{ending}")
}

/// A `key = value` line with the indentation of the line `at` sits on.
fn line(text: &str, at: &Range<usize>, key: &str, value: &str) -> String {
    format!(
        "{}{key} = {value}{}",
        indent_of_line(text, at.start),
        ending_of(text)
    )
}

/// The whole lines covering `range`, with the line break that ends them.
fn line_range(text: &str, range: Range<usize>) -> Range<usize> {
    line_start(text, range.start)
        ..text[range.end..]
            .find('\n')
            .map_or(text.len(), |at| range.end + at + 1)
}

/// The offset the line holding `at` starts at.
fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |at| at + 1)
}

/// The start of the line after the one that holds `at`.
fn next_line(text: &str, at: usize) -> usize {
    text[at..]
        .find('\n')
        .map_or(text.len(), |offset| at + offset + 1)
}

/// The whitespace a key's line opens with.
fn indent_of_line(text: &str, at: usize) -> &str {
    let line = &text[line_start(text, at)..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// The line break this file uses: the one it already has.
fn ending_of(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// A value as the file writes it: a quoted basic string, escaped.
fn quoted(value: &str) -> String {
    TomlValue::from(value).to_string()
}

/// A role as one inline table: `{ model = "alpha", mode = "thinking" }`.
fn role_value(model: &str, mode: Option<&str>) -> String {
    let mut table = InlineTable::new();
    table.insert("model", TomlValue::from(model));
    if let Some(mode) = mode {
        table.insert("mode", TomlValue::from(mode));
    }
    table.to_string()
}

/// A role name as a key: bare where its characters allow it, quoted where they do not (the
/// catalog's names may hold a `.`, which TOML reads as a dotted key).
fn key_name(name: &str) -> String {
    let bare = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if bare { name.to_owned() } else { quoted(name) }
}
