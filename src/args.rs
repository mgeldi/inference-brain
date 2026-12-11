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

/// The value the last `option` states, read in order the way a server reads its arguments:
/// `option value` takes the next argument whatever it is, `option=value` is one argument, and an
/// `option` with nothing after it states an empty value. `None` when `option` never appears.
pub(crate) fn last_stated_value<'a>(args: &'a [String], option: &str) -> Option<&'a str> {
    last_stated_value_of(args, &[option])
}

/// Same reading when an option has several spellings.
pub(crate) fn last_stated_value_of<'a>(args: &'a [String], options: &[&str]) -> Option<&'a str> {
    let mut stated = None;
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        if options.contains(&argument.as_str()) {
            stated = Some(args.next().map_or("", String::as_str));
        } else if let Some((option, value)) = argument.split_once('=')
            && options.contains(&option)
        {
            stated = Some(value);
        }
    }
    stated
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
