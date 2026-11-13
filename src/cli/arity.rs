//! The commands that take no argument, and the refusal of one given anyway (WIN-204).
//!
//! `ib status extra`, `ib version extra` and `ib events --bogus` did their normal work and exited
//! 0, so a typo in an option was never reported. The commands of `HELP_TEXT` that take nothing
//! after their word (or after their subcommand: `gateway token`, `hibernation settings`) are named
//! here once, and [`refuse_extra`] is asked before any of them runs: an extra word is refused with
//! the command's usage line and exit 1, like an unknown command. A command that takes arguments
//! parses them itself (`switch`, `doctor`, `launch`, ...) and refuses what it does not know there.
//! Every platform.

use super::error::CliError;
use super::help::HELP_TEXT;

/// The command words, with the subcommand where they have one, that take no further argument.
const NO_ARGUMENTS: &[&[&str]] = &[
    &["help"],
    &["--help"],
    &["-h"],
    &["version"],
    &["--version"],
    &["-V"],
    &["status"],
    &["hibernation"],
    &["hibernation", "settings"],
    &["telemetry"],
    &["stats"],
    &["events"],
    &["requests"],
    &["logs"],
    &["gateway", "token"],
    &["health"],
    &["print-env"],
    &["tui"],
    &["stop"],
    &["unload"],
    &["start"],
    &["fallback"],
    &["restart"],
    &["shutdown"],
    &["models"],
    &["--list"],
];

/// Refuses `args` (the command line after `ib`'s own options) when its command takes no argument
/// and more follow. The longest matching command wins, so `hibernation settings` is a command of
/// its own and `hibernation extra` is refused.
pub(super) fn refuse_extra(args: &[String]) -> Result<(), CliError> {
    let Some(command) = NO_ARGUMENTS
        .iter()
        .filter(|words| {
            args.len() >= words.len() && words.iter().zip(args).all(|(word, arg)| word == arg)
        })
        .max_by_key(|words| words.len())
    else {
        return Ok(());
    };
    let Some(extra) = args.get(command.len()) else {
        return Ok(());
    };
    let command = command.join(" ");
    Err(CliError::UnexpectedArgument {
        usage: usage_of(&command),
        command,
        extra: extra.clone(),
    })
}

/// The usage line `ib --help` prints for `command`, its comment cut off; the bare form for a
/// command the text spells another way (`--version`).
fn usage_of(command: &str) -> String {
    let head = format!("ib {command}");
    HELP_TEXT
        .lines()
        .map(str::trim)
        .find(|line| {
            line.strip_prefix(&head)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
        .map(|line| line.split("  #").next().unwrap_or(line).trim().to_owned())
        .unwrap_or(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    /// WIN-204: an extra word after a command that takes none is refused with its usage; the
    /// command alone, and a command that takes arguments, are not.
    #[test]
    fn an_argument_a_command_does_not_take_is_refused_with_its_usage() {
        let refused = refuse_extra(&args(&["status", "extra"])).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "ib status takes no argument, and `extra` was given; usage: ib status"
        );
        let bogus = refuse_extra(&args(&["events", "--bogus"])).unwrap_err();
        assert!(bogus.to_string().contains("`--bogus`"), "{bogus}");
        let version = refuse_extra(&args(&["version", "extra"])).unwrap_err();
        assert!(
            version.to_string().contains("usage: ib version"),
            "{version}"
        );
        let gateway = refuse_extra(&args(&["gateway", "token", "x"])).unwrap_err();
        assert!(
            gateway.to_string().starts_with("ib gateway token "),
            "{gateway}"
        );
        let hibernation = refuse_extra(&args(&["hibernation", "nonsense"])).unwrap_err();
        assert!(
            hibernation
                .to_string()
                .contains("usage: ib hibernation [settings]"),
            "{hibernation}"
        );

        for fine in [
            &["status"][..],
            &["hibernation", "settings"],
            &["gateway", "token"],
            &["switch", "--port", "8191", "beta"],
            &["doctor", "--strict"],
            &["launch", "beta", "--threads", "4"],
        ] {
            assert!(refuse_extra(&args(fine)).is_ok(), "{fine:?}");
        }
    }
}
