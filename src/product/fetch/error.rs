//! Why a download did not come to its end, and what the rounds of a transfer stop with.
//!
//! [`FetchError`] is the engine's own refusal. A caller maps it into the words of its module
//! (`ArchiveError` for the installer, `HfError` for the hub client): the `Display` text here is for
//! the log and for a test, never the last word a person reads. [`Stop`] is the result of a
//! transfer that ended in a failure, split by who worded it: the [`Source`](super::Source) of the
//! bytes (the hub client names its own refusals) or the engine.

use crate::product::Cancelled;
use std::convert::Infallible;
use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub(in crate::product) enum FetchError {
    /// The job was cancelled.
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    /// A file operation whose text has always been the operating system's alone.
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("open the partial download {}: {source}", path.display())]
    OpenPart {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// Another download of the same file holds the lock on the partial.
    #[error("the partial download {} is held by another download", path.display())]
    PartHeld { path: PathBuf },
    /// The HTTP client could not be built.
    #[error(transparent)]
    Client(reqwest::Error),
    /// A request that cannot be tried again: a redirect that loops, a URL the client cannot use.
    #[error("request failed: {0}")]
    Request(#[source] reqwest::Error),
    /// The server answered a status that is not a success.
    #[error("the server answered HTTP {0}")]
    Status(reqwest::StatusCode),
    /// The server announces more bytes than the transfer may carry; nothing was read.
    #[error("the server announces {announced} bytes, above the limit of {limit} bytes")]
    TooLarge { announced: u64, limit: u64 },
    /// More bytes arrived than the transfer may carry.
    #[error("the transfer passed the limit of {limit} bytes")]
    LimitExceeded { limit: u64 },
    /// The size an answer states is not the size the file has: the file changed on the server, or
    /// the server does not tell the truth.
    #[error("the file is {published} bytes and the server answered {answered}")]
    SizeDisagreement { published: u64, answered: u64 },
    /// A `206` answer that does not say which bytes it carries.
    #[error("a 206 answer carries no Content-Range")]
    NoContentRange,
    /// The server stopped sending for longer than the idle timeout, and the last rounds moved no
    /// byte past where the transfer had been.
    #[error("the server stopped sending data; {attempts} rounds in a row moved nothing")]
    Stalled { attempts: usize },
    /// The connection ended before the body was complete, and the last rounds moved no byte past
    /// where the transfer had been.
    #[error(
        "the connection ended early {attempts} times in a row and the transfer was given up on"
    )]
    Interrupted { attempts: usize },
    /// Nobody answered the last rounds. `reach` says why.
    #[error("cannot reach the server: {reach} (attempts: {attempts})")]
    Unreachable { reach: Reach, attempts: usize },
}

/// Why a connection could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(in crate::product) enum Reach {
    /// The resolver found no address for the host name.
    #[error("the host name could not be resolved")]
    NameNotFound,
    /// The host answered that nothing listens at the address.
    #[error("the connection was refused")]
    Refused,
    /// The TLS handshake failed: the certificate or the protocol was refused.
    #[error("the TLS handshake failed")]
    Tls,
    /// The connection was not made within the time allowed.
    #[error("the connection timed out")]
    TimedOut,
    /// Some other failure to connect.
    #[error("the connection could not be made")]
    Other,
}

/// How a transfer that failed ended: the source's own refusal, or the engine's.
#[derive(Debug)]
pub(in crate::product) enum Stop<E> {
    /// A refusal the source worded itself, such as the hub client's.
    Source(E),
    /// A refusal of the engine.
    Fetch(FetchError),
}

impl<E> From<FetchError> for Stop<E> {
    fn from(error: FetchError) -> Self {
        Self::Fetch(error)
    }
}

impl<E> From<io::Error> for Stop<E> {
    fn from(error: io::Error) -> Self {
        Self::Fetch(FetchError::Io(error))
    }
}

impl<E> From<Cancelled> for Stop<E> {
    fn from(cancelled: Cancelled) -> Self {
        Self::Fetch(FetchError::Cancelled(cancelled))
    }
}

/// A source with no refusals of its own (`HttpSource`) stops with the engine's alone.
impl From<Stop<Infallible>> for FetchError {
    fn from(stop: Stop<Infallible>) -> Self {
        match stop {
            Stop::Fetch(error) => error,
            Stop::Source(never) => match never {},
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_each_refusal_are_stable() {
        let denied = || io::Error::other("denied");
        let path = || PathBuf::from("/staging/runtime.part");
        let cases = [
            (
                FetchError::Cancelled(Cancelled),
                "operation cancelled".to_owned(),
            ),
            (FetchError::Io(denied()), "denied".to_owned()),
            (
                FetchError::OpenPart {
                    path: path(),
                    source: denied(),
                },
                "open the partial download /staging/runtime.part: denied".to_owned(),
            ),
            (
                FetchError::PartHeld { path: path() },
                "the partial download /staging/runtime.part is held by another download".to_owned(),
            ),
            (
                FetchError::Status(reqwest::StatusCode::NOT_FOUND),
                "the server answered HTTP 404 Not Found".to_owned(),
            ),
            (
                FetchError::TooLarge {
                    announced: 9,
                    limit: 4,
                },
                "the server announces 9 bytes, above the limit of 4 bytes".to_owned(),
            ),
            (
                FetchError::LimitExceeded { limit: 4 },
                "the transfer passed the limit of 4 bytes".to_owned(),
            ),
            (
                FetchError::SizeDisagreement {
                    published: 10,
                    answered: 12,
                },
                "the file is 10 bytes and the server answered 12".to_owned(),
            ),
            (
                FetchError::NoContentRange,
                "a 206 answer carries no Content-Range".to_owned(),
            ),
            (
                FetchError::Stalled { attempts: 4 },
                "the server stopped sending data; 4 rounds in a row moved nothing".to_owned(),
            ),
            (
                FetchError::Interrupted { attempts: 4 },
                "the connection ended early 4 times in a row and the transfer was given up on"
                    .to_owned(),
            ),
            (
                FetchError::Unreachable {
                    reach: Reach::NameNotFound,
                    attempts: 4,
                },
                "cannot reach the server: the host name could not be resolved (attempts: 4)"
                    .to_owned(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }
}
