//! Argument filters for the hand-rolled command lines of `ib`, its daemon and the tray app.

/// Why a command line could not be read.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ArgsError {
    /// An option that takes a value was the last argument.
    #[error("option {name} needs a value")]
    MissingValue { name: String },
}

pub(crate) fn take_flag(args: &mut Vec<String>, name: &str) -> bool {
    match args.iter().position(|arg| arg == name) {
        Some(index) => {
            args.remove(index);
            true
        }
        None => false,
    }
}

pub(crate) fn take_option(args: &mut Vec<String>, name: &str) -> Result<Option<String>, ArgsError> {
    let Some(index) = args.iter().position(|arg| arg == name) else {
        return Ok(None);
    };
    args.remove(index);
    if index < args.len() {
        Ok(Some(args.remove(index)))
    } else {
        Err(ArgsError::MissingValue {
            name: name.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_option_removes_option_and_value() {
        let mut args = vec![
            "--preset".to_string(),
            "fast".to_string(),
            "qwen".to_string(),
        ];

        assert_eq!(
            take_option(&mut args, "--preset").unwrap().as_deref(),
            Some("fast")
        );
        assert_eq!(args, vec!["qwen"]);
    }

    #[test]
    fn take_option_rejects_missing_value() {
        let mut args = vec!["--preset".to_string()];

        let error = take_option(&mut args, "--preset").unwrap_err();

        assert_eq!(
            error,
            ArgsError::MissingValue {
                name: "--preset".to_owned()
            }
        );
    }

    #[test]
    fn error_text_is_unchanged() {
        let error = ArgsError::MissingValue {
            name: "--preset".to_owned(),
        };

        assert_eq!(error.to_string(), "option --preset needs a value");
    }
}
