//! `ib gateway <what>`: the operator's doors to the public inference port.
//!
//! `ib gateway token` prints the gateway's bearer token — read from the OS keyring — to the
//! operator's terminal, the one sanctioned door the value passes through (T-043). It is the
//! value every peer of the public port must present (R-8), so this is how a person hands it
//! to a client. The read carries the keyring's patience: a locked store asks its owner.
//! Nothing is printed when the keyring has no token, and the answer says so in the words a
//! person can act on (R-M3-48): no daemon has stored one, so there is no value to hand a
//! client, and a token-mode port whose keyring was unreadable answers 503 to everyone. A
//! command's failure is `cli::error`; the token never reaches an argument list, a log, a
//! plan, or a control answer.

use super::error::CliError;
use crate::credentials::CredentialError;
use crate::daemon::gateway_token;

/// Runs `ib gateway ...`: the subcommand word selects the door; today there is one.
pub(crate) fn gateway(args: &[String]) -> Result<(), CliError> {
    match args.first().map(String::as_str) {
        Some("token") => match gateway_token::token_for_operator() {
            Ok(token) => {
                println!("{token}");
                Ok(())
            }
            // The keyring answered "no such item": there is no value to print. Anything else is
            // the keyring's own sentence (a locked store, an unreachable service), which names
            // the door the operator has to fix (R-M3-48).
            Err(read) if is_missing(&read) => Err(CliError::NoGatewayToken),
            Err(other) => Err(other.into()),
        },
        Some(word) => Err(CliError::UnknownCommand {
            command: format!("gateway {word}"),
        }),
        None => Err(CliError::UnknownCommand {
            command: "gateway (needs a subcommand: token)".to_owned(),
        }),
    }
}

/// Whether the keyring said the credential is simply not there, as opposed to refusing to answer:
/// the first is the operator's "which token?" question, the second is the keyring's own answer.
/// One question on both stores: `Missing` is Linux's bare exit 1 and Windows' `ERROR_NOT_FOUND`
/// (N-1), and every refusal of either is `Unreadable`, which is not an empty keyring.
fn is_missing(error: &CredentialError) -> bool {
    matches!(error, CredentialError::Missing { .. })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R-M3-48: the operator's door names the empty keyring in words that say what to do, and a
    /// keyring that could not be asked keeps its own sentence — neither of them a value. The two
    /// answers are the two variants both stores hand out, so the door tells the Windows operator
    /// "no daemon has stored a token" only when Credential Manager said there is none, and the
    /// refusal's own words when it refused (N-1).
    #[test]
    fn an_empty_keyring_is_answered_with_the_door_that_is_missing() {
        assert!(is_missing(&CredentialError::Missing {
            name: "gateway-token".to_owned()
        }));
        for refused in [
            CredentialError::Unreadable {
                name: "gateway-token".to_owned(),
                detail: "`secret-tool lookup` exited 2: The Secret Service is not running"
                    .to_owned(),
            },
            CredentialError::Unreadable {
                name: "gateway-token".to_owned(),
                detail: "No logon sessions exist. (os error 1312)".to_owned(),
            },
            CredentialError::Unreadable {
                name: "gateway-token".to_owned(),
                detail: "the credential carries no value".to_owned(),
            },
            #[cfg(unix)]
            CredentialError::TimedOut {
                name: "gateway-token".to_owned(),
            },
        ] {
            assert!(
                !is_missing(&refused),
                "a keyring that could not be asked is not an empty one: {refused}"
            );
        }

        let words = CliError::NoGatewayToken.to_string();
        assert!(words.contains("gateway-token"), "{words}");
        assert!(words.contains("gateway_auth"), "{words}");
        assert!(
            !words.contains("fake-secret-value"),
            "the sentence carries no value: {words}"
        );
    }
}
