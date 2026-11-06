//! Shell quoting for display: a launch command rendered as the line a shell would run, which is
//! what `ib dry-run` prints and what the `Display` of `LaunchCommand` returns. A part made of
//! letters, digits and `-_./:=+` stays as it is; any other part is single-quoted with embedded
//! quotes escaped. Nothing here starts a process, which takes the argument list as it is.

pub(crate) fn shell_quote(program: &str, args: &[String]) -> String {
    std::iter::once(program.to_string())
        .chain(args.iter().cloned())
        .map(shell_quote_part)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn shell_quote_with_env(
    env: &[(String, String)],
    program: &str,
    args: &[String],
) -> String {
    env.iter()
        .map(|(key, value)| format!("{key}={}", shell_quote_part(value.clone())))
        .chain(std::iter::once(shell_quote(program, args)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn shell_quote_part(part: String) -> String {
    if !part.is_empty()
        && part
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "-_./:=+".contains(ch))
    {
        part
    } else {
        format!("'{}'", part.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_quote_preserves_spaces_and_quotes() {
        let quoted = shell_quote(
            "/tmp/fake server",
            &["--message".to_string(), "it's fine".to_string()],
        );

        assert_eq!(quoted, "'/tmp/fake server' --message 'it'\\''s fine'");
    }
}
