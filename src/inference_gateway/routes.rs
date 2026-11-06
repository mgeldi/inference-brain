//! The route words of the gateway: which paths it refuses outright, which of them the model has
//! to serve, and how it reads a path before it decides.
//!
//! A refusal that compares the path as the client wrote it is a refusal a client can step around:
//! a backend reads `//unload`, `/./unload` and `/%75nload` as `/unload`, so the gateway compares
//! the path the way the backend will resolve it ([`canonical`]) and refuses a whole subtree by
//! prefix ([`under`]). [`classify`] is that rule applied: the lifecycle routes belong to the
//! control socket, and a slot mutation is only worth making against a backend that is loaded.

use super::error::GatewayError;
use crate::hibernation::{Hibernation, Phase};
use std::borrow::Cow;

/// The routes that load or unload the model. The model lifecycle belongs to the control socket, so
/// a request to the public port that reached a backend with one of these would change the model
/// behind the gateway's back. Each is refused with everything under it, for every method: the
/// `/load` and `/unload` of a native backend, and the `/models/load` and `/models/unload` of a
/// llama.cpp router. They are taken from the root of the path: a backend started with an API
/// prefix of its own (llama.cpp's `--api-prefix`) serves them below that prefix, which is not
/// covered, and no catalog entry uses one.
pub(super) const LIFECYCLE_PREFIXES: [&str; 4] =
    ["/load", "/unload", "/models/load", "/models/unload"];

/// The routes that change a slot of the backend: its save, restore and erase actions, by `POST`. A
/// slot is only worth changing while the model is loaded.
pub(super) const SLOT_PREFIX: &str = "/slots";

/// Whether `path` is `prefix` or lies under it, whatever the case. The match is on whole segments:
/// `/unload/x` is under `/unload`, `/unloaded` is not.
pub(super) fn under(path: &str, prefix: &str) -> bool {
    let Some((head, rest)) = path
        .get(..prefix.len())
        .and_then(|head| Some((head, path.get(prefix.len()..)?)))
    else {
        return false;
    };
    head.eq_ignore_ascii_case(prefix) && (rest.is_empty() || rest.starts_with('/'))
}

/// Whether `path` is one of the slot routes of the backend (see [`SLOT_PREFIX`]), whatever the
/// case.
pub(super) fn is_slot(path: &str) -> bool {
    path.get(..SLOT_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(SLOT_PREFIX))
}

/// Whether `path` is a lifecycle route (see [`LIFECYCLE_PREFIXES`]).
pub(super) fn is_lifecycle(path: &str) -> bool {
    LIFECYCLE_PREFIXES.iter().any(|prefix| under(path, prefix))
}

/// The path as a backend resolves it: percent escapes decoded, a backslash read as a slash, empty
/// and `.` segments dropped, a `..` segment removing the one before it, and a leading `/`. A path
/// that is already in that form is returned as it is, without a copy.
pub(super) fn canonical(path: &str) -> Cow<'_, str> {
    let plain = path.starts_with('/')
        && !path.contains(['%', '\\'])
        && path
            .split('/')
            .skip(1)
            .all(|segment| !matches!(segment, "" | "." | ".."))
        || path == "/";
    if plain {
        return Cow::Borrowed(path);
    }
    let decoded = decode_percent(path).replace('\\', "/");
    let mut segments: Vec<&str> = Vec::new();
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    Cow::Owned(format!("/{}", segments.join("/")))
}

/// `text` with every `%XX` escape replaced by its byte. A `%` that is not followed by two hex
/// digits stays as it is; bytes that are not UTF-8 become U+FFFD, which no route contains.
fn decode_percent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| bytes.get(index + 1..index + 3))
            .flatten()
            .and_then(hex_pair);
        match escaped {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_pair(pair: &[u8]) -> Option<u8> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let [high, low] = pair else {
        return None;
    };
    u8::try_from(digit(*high)? * 16 + digit(*low)?).ok()
}

/// The routes the gateway refuses outright, before the request is read: the model's lifecycle is
/// the daemon's to drive, and a slot is only worth changing while the model is loaded. The path is
/// read as the backend resolves it, so a refused route cannot be asked for in another spelling.
pub(super) fn classify(
    method: &hyper::Method,
    path: &str,
    admission: &Hibernation,
) -> Result<(), GatewayError> {
    let path = canonical(path);
    // Whatever the method: no route under these prefixes is one a client has a use for.
    if is_lifecycle(&path) {
        return Err(GatewayError::LifecycleOwned);
    }
    if method == hyper::Method::POST && is_slot(&path) && admission.phase() != Phase::Loaded {
        return Err(GatewayError::SlotMutationNeedsLoaded);
    }
    Ok(())
}

/// Which requests the model has to serve: every `POST` to the public port, of any path, except
/// the discovery and utility routes a client uses to ask a backend about itself. Unknown `POST`
/// dialects are conservatively admitted, because a route the gateway does not know may still be
/// one that computes; a utility route is never one that wakes an idle model, and is never routed.
/// A `POST` below the port's own list path is decided before this and is never the model's to
/// serve: `model_list::is_subtree` answers the whole subtree (R-M3-30).
pub(super) fn is_inference(method: &str, path: &str) -> bool {
    if method != "POST" {
        return false;
    }
    let path = path.split('?').next().unwrap_or(path);
    // Unknown POST dialects are conservatively admitted. Discovery utilities do not poke idle.
    !matches!(
        path,
        "/tokenize"
            | "/detokenize"
            | "/apply-template"
            | "/props"
            | "/settings"
            | "/load"
            | "/unload"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_covers_its_subtree_and_not_a_longer_word() {
        for path in [
            "/unload",
            "/unload/",
            "/unload/x",
            "/models/unload",
            "/models/unload/x/y",
            "/load",
            "/models/load",
        ] {
            assert!(is_lifecycle(path), "{path}");
        }
        for path in [
            "/",
            "/unloaded",
            "/loader",
            "/models",
            "/models/",
            "/models/list",
            "/models/unloaded",
            "/models/reload",
            "/v1/models",
            "/v1/unload",
            "/x/unload",
            "/v1/chat/completions",
        ] {
            assert!(!is_lifecycle(path), "{path}");
        }
        assert!(under("/slots/0", SLOT_PREFIX));
        assert!(under("/slots", SLOT_PREFIX));
        assert!(!under("/slotsx", SLOT_PREFIX));
        // Case is not a difference between routes.
        assert!(under("/UNLOAD/x", "/unload"));
        assert!(!under("/UNLOADED", "/unload"));
        assert!(is_slot("/Slots/0"));
        assert!(is_slot("/slotsx"));
        assert!(!is_slot("/v1/slots"));
    }

    #[test]
    fn a_path_is_read_the_way_the_backend_resolves_it() {
        for (written, resolved) in [
            ("/unload", "/unload"),
            ("//unload", "/unload"),
            ("/./unload", "/unload"),
            ("/models/../unload", "/unload"),
            ("/a/b/../../unload", "/unload"),
            ("/../unload", "/unload"),
            ("/%75nload", "/unload"),
            ("/%75%6Eload", "/unload"),
            ("/models%2Funload", "/models/unload"),
            ("/models/%2e%2e/unload", "/unload"),
            ("/unload/", "/unload"),
            ("/", "/"),
            ("", "/"),
            ("/%", "/%"),
            ("/%zz", "/%zz"),
            ("/%4", "/%4"),
            ("/v1/chat/completions", "/v1/chat/completions"),
        ] {
            assert_eq!(canonical(written), resolved, "{written}");
        }
    }

    #[test]
    fn a_lifecycle_route_cannot_be_written_around() {
        for written in [
            "//unload",
            "/./unload",
            "/%75nload",
            "/models/./unload/",
            "/x/../models/unload",
            "/MODELS/../models/%75nload/x",
            // A server that reads its routes without regard to case.
            "/UNLOAD",
            "/Unload",
            "/%55nload",
            "/MODELS/UNLOAD",
            "/Models/Unload",
            "/Load",
            "/MODELS/LOAD",
            "/models/%4Coad",
            // A backslash is a separator to some servers, written or escaped.
            "/\\unload",
            "/models\\unload",
            "/models%5Cunload",
            "/%5Cunload",
            "/models/..\\unload",
        ] {
            assert!(is_lifecycle(&canonical(written)), "{written}");
        }
    }

    #[test]
    fn a_path_in_its_canonical_form_is_not_copied() {
        assert!(matches!(canonical("/v1/models"), Cow::Borrowed(_)));
        assert!(matches!(canonical("/"), Cow::Borrowed(_)));
        assert!(matches!(canonical("/a//b"), Cow::Owned(_)));
    }
}
