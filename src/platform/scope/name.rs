//! The names a scope is given: the unit name systemd lists it under, and the description
//! `systemctl --user status` prints. Pure text, so every platform builds and tests it.

use super::{ScopeRequest, ScopeRole};

/// The longest piece of a model key that goes into a unit name. A unit name is at most 255 bytes;
/// the fixed words and the process id take well under a quarter of that.
const KEY_BUDGET: usize = 64;

/// `inference-brain-backend-<model-key>-<pid>.scope` for a backend, `inference-brain-daemon-<pid>.scope`
/// for the daemon. The key is reduced to the characters a unit name takes without escaping (ASCII
/// letters, digits, `_` and `.`; anything else becomes `-`), and the process id keeps two starts of
/// one model apart, so a stale unit that has not been collected yet never collides with a new one.
pub(crate) fn unit_name(request: &ScopeRequest<'_>) -> String {
    match request.role {
        ScopeRole::Backend => format!(
            "inference-brain-backend-{}-{}.scope",
            sanitized_key(request.label),
            request.pid
        ),
        ScopeRole::Daemon => format!("inference-brain-daemon-{}.scope", request.pid),
    }
}

/// The line `systemctl --user status` shows next to the unit name.
pub(crate) fn description(request: &ScopeRequest<'_>) -> String {
    match request.role {
        ScopeRole::Backend => format!(
            "Inference Brain backend {} (pid {})",
            sanitized_key(request.label),
            request.pid
        ),
        ScopeRole::Daemon => format!("Inference Brain daemon (pid {})", request.pid),
    }
}

/// `key` as one unit-name word: runs of other characters collapse to a single `-`, the ends are
/// trimmed of `-` and `.`, and at most [`KEY_BUDGET`] characters stay. An empty result is `model`.
fn sanitized_key(key: &str) -> String {
    let mut word = String::new();
    for character in key.chars() {
        if character.is_ascii_alphanumeric() || character == '_' || character == '.' {
            word.push(character);
        } else if !word.ends_with('-') {
            word.push('-');
        }
        if word.len() >= KEY_BUDGET {
            break;
        }
    }
    let trimmed = word.trim_matches(|c| c == '-' || c == '.');
    if trimmed.is_empty() {
        "model".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::Pid;

    fn backend<'a>(label: &'a str, pid: u32) -> ScopeRequest<'a> {
        ScopeRequest {
            role: ScopeRole::Backend,
            label,
            pid: Pid::from(pid),
            memory_high: None,
        }
    }

    #[test]
    fn a_backend_unit_carries_its_model_and_its_process_id() {
        assert_eq!(
            unit_name(&backend("freetoken-test", 4242)),
            "inference-brain-backend-freetoken-test-4242.scope"
        );
    }

    #[test]
    fn the_daemon_unit_has_no_model_in_its_name() {
        let request = ScopeRequest {
            role: ScopeRole::Daemon,
            label: "ignored",
            pid: Pid::from(77),
            memory_high: None,
        };
        assert_eq!(unit_name(&request), "inference-brain-daemon-77.scope");
        assert_eq!(description(&request), "Inference Brain daemon (pid 77)");
    }

    #[test]
    fn characters_a_unit_name_must_escape_become_dashes() {
        // `@` makes a template instance, `\` and `/` and spaces are escapes: none may get through
        for (key, word) in [
            ("a b/c", "a-b-c"),
            ("tpl@x", "tpl-x"),
            ("back\\slash", "back-slash"),
            ("ümlaut-ok", "mlaut-ok"),
            ("semi:colon", "semi-colon"),
            ("--edge--", "edge"),
            (".dot.", "dot"),
            ("", "model"),
            ("///", "model"),
        ] {
            assert_eq!(sanitized_key(key), word, "{key:?}");
        }
    }

    #[test]
    fn a_very_long_key_keeps_the_name_within_a_unit_names_limit() {
        let key = "k".repeat(500);
        let name = unit_name(&backend(&key, 4_000_000));

        assert!(name.len() < 255, "{} bytes", name.len());
        assert!(name.starts_with("inference-brain-backend-kkkk"));
        assert!(name.ends_with("-4000000.scope"));
    }

    #[test]
    fn a_unit_name_holds_only_characters_systemd_takes_unescaped() {
        let name = unit_name(&backend("we!rd name/with \u{1F600} stuff", 9));

        assert!(
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')),
            "{name}"
        );
    }
}
