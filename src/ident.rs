//! The one check for a name that becomes part of a catalog, a credential store or a path: ASCII
//! letters, digits, `.`, `_` and `-`, within a length the caller sets, and not made of dots only
//! (`.` and `..` name the directory itself and its parent, never a child of it).
//! Runtime version folders additionally accept `+`, as used by PEP 440 local versions.
//!
//! Leaf module: it depends on nothing in the crate.

/// The most bytes a catalog key (a model key, a runtime ID, a preset name) or a name that becomes a
/// folder (a runtime ID or version) may have.
pub(crate) const MAX_KEY_BYTES: usize = 96;

/// What a name is for. It carries the label the refusal speaks of and picks the words of it, so
/// each caller keeps the text it always showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IdentKind<'a> {
    /// A key, ID or name in a catalog or a credential store; the refusal lists the characters
    /// that are allowed.
    Key(&'a str),
    /// A component that becomes a folder name; the refusal says it cannot be one safely.
    Folder(&'a str),
    /// A runtime version or its complete install folder; `+` is a safe local-version separator.
    VersionFolder(&'a str),
}

/// Why a name was refused. The `Display` text is what callers show. It is public because the
/// product's errors carry it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IdentError {
    #[error("{label} must use only ASCII letters, digits, '.', '_' or '-'")]
    NotKey { label: String },
    #[error("{label} contains characters that cannot be used safely as a folder name")]
    NotFolderSafe { label: String },
}

/// Accepts `value` when it is not empty, at most `max_len` bytes, made of ASCII letters, digits,
/// `.`, `_` and `-` only, and not made of dots only.
pub(crate) fn validate(kind: IdentKind<'_>, value: &str, max_len: usize) -> Result<(), IdentError> {
    let version = matches!(kind, IdentKind::VersionFolder(_));
    let allowed = !value.is_empty()
        && value.len() <= max_len
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'_' | b'-' | b'.')
                || (version && byte == b'+')
        })
        && !value.bytes().all(|byte| byte == b'.');
    if allowed {
        return Ok(());
    }
    Err(match kind {
        IdentKind::Key(label) => IdentError::NotKey {
            label: label.to_owned(),
        },
        IdentKind::Folder(label) | IdentKind::VersionFolder(label) => IdentError::NotFolderSafe {
            label: label.to_owned(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_versions_are_safe_folders_but_do_not_expand_catalog_keys() {
        for value in [
            "0.2.2+g9866a699f",
            "2.14.1+cu130",
            "freetoken-0.2.2+g9866a699f",
        ] {
            assert!(validate(IdentKind::VersionFolder("runtime version"), value, 96).is_ok());
            assert!(validate(IdentKind::Key("model key"), value, 96).is_err());
            assert!(validate(IdentKind::Folder("runtime ID"), value, 96).is_err());
        }
        for value in [
            "../1+cuda",
            "1+cuda/other",
            "1+cuda\\other",
            "C:1+cuda",
            "1+cuda\0",
            "..",
            "",
        ] {
            assert!(validate(IdentKind::VersionFolder("runtime version"), value, 96).is_err());
        }
    }

    /// A name made only of dots: the one thing `validate` refuses that the former checks accepted.
    fn only_dots(value: &str) -> bool {
        value.bytes().all(|byte| byte == b'.')
    }

    /// `credentials::validate_name` as it was before `validate` replaced it, plus the dots rule.
    fn former_credential_name(name: &str) -> Result<(), String> {
        if name.is_empty()
            || only_dots(name)
            || name.len() > 128
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        {
            Err("credential name must use only ASCII letters, digits, '.', '_' or '-'".into())
        } else {
            Ok(())
        }
    }

    /// `product::catalog::validate_key` as it was before `validate` replaced it, plus the dots rule.
    fn former_key(value: &str, label: &str) -> Result<(), String> {
        if value.is_empty()
            || only_dots(value)
            || value.len() > 96
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        {
            return Err(format!(
                "{label} must use only ASCII letters, digits, '.', '_' or '-'"
            ));
        }
        Ok(())
    }

    /// `product::service::validate_component` as it was before `validate` replaced it, plus the
    /// dots rule.
    fn former_component(value: &str, label: &str) -> Result<(), String> {
        if value.is_empty()
            || only_dots(value)
            || value.len() > 96
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        {
            Err(format!(
                "{label} contains characters that cannot be used safely as a folder name"
            ))
        } else {
            Ok(())
        }
    }

    fn inputs() -> Vec<String> {
        let mut inputs: Vec<String> = [
            "",
            "a",
            "HF_TOKEN",
            "qwen3.6-35b",
            "v1.2.3",
            "with space",
            "slash/inside",
            "back\\slash",
            "..",
            "dot.",
            "colon:name",
            "tab\tname",
            "new\nline",
            "ünïcode",
            "名前",
            "nul\0byte",
            "-",
            "_",
            ".",
            "...",
        ]
        .map(String::from)
        .into();
        // The edges of the two length limits, with a valid and an invalid character at the end.
        for length in [95, 96, 97, 127, 128, 129] {
            inputs.push("a".repeat(length));
            inputs.push(format!("{}/", "a".repeat(length - 1)));
        }
        inputs
    }

    #[test]
    fn ident_validate_keeps_each_callers_error_text() {
        for value in inputs() {
            let credential =
                validate(IdentKind::Key("credential name"), &value, 128).map_err(|e| e.to_string());
            assert_eq!(credential, former_credential_name(&value), "{value:?}");

            for label in ["runtime ID", "model key", "preset name"] {
                let key = validate(IdentKind::Key(label), &value, 96).map_err(|e| e.to_string());
                assert_eq!(key, former_key(&value, label), "{label} {value:?}");
            }
            for label in ["runtime ID", "runtime version"] {
                let component =
                    validate(IdentKind::Folder(label), &value, 96).map_err(|e| e.to_string());
                assert_eq!(
                    component,
                    former_component(&value, label),
                    "{label} {value:?}"
                );
            }
        }
    }

    #[test]
    fn names_made_only_of_dots_are_refused_with_each_callers_text() {
        for value in [".", "..", "...", "......"] {
            assert_eq!(
                validate(IdentKind::Key("runtime ID"), value, 96).unwrap_err(),
                IdentError::NotKey {
                    label: "runtime ID".into()
                },
                "{value}"
            );
            let folder = validate(IdentKind::Folder("runtime version"), value, 96)
                .unwrap_err()
                .to_string();
            assert_eq!(
                folder,
                "runtime version contains characters that cannot be used safely as a folder name"
            );
        }
        for value in [".a", "a.", "a..b", "1.0", "..hidden", "v1.2.3"] {
            assert!(
                validate(IdentKind::Folder("runtime version"), value, 96).is_ok(),
                "{value}"
            );
        }
    }

    #[test]
    fn the_limit_counts_bytes_and_is_inclusive() {
        assert!(validate(IdentKind::Key("name"), &"a".repeat(96), 96).is_ok());
        assert!(validate(IdentKind::Key("name"), &"a".repeat(97), 96).is_err());
        assert!(validate(IdentKind::Key("name"), &"a".repeat(97), 128).is_ok());
        assert!(validate(IdentKind::Folder("name"), "", 96).is_err());
    }

    #[test]
    fn a_refusal_reads_as_the_text_callers_show() {
        let error = validate(IdentKind::Key("model key"), "no good", 96).unwrap_err();
        assert_eq!(
            error,
            IdentError::NotKey {
                label: "model key".into()
            }
        );
        assert_eq!(
            error.to_string(),
            "model key must use only ASCII letters, digits, '.', '_' or '-'"
        );
        let folder = validate(IdentKind::Folder("runtime ID"), "a/b", 96)
            .unwrap_err()
            .to_string();
        assert_eq!(
            folder,
            "runtime ID contains characters that cannot be used safely as a folder name"
        );
    }
}
