//! Where the bytes come from: what the rounds of a transfer ask of a source, and the plain HTTPS
//! source of the archive installer.
//!
//! A [`Source`] answers one request: the body of the file from a byte (`Range: bytes=N-`), or a
//! reason to try again, or a refusal. The hub client has its own (`hf::transfer`): it adds the
//! token door, judges every redirect hop and words its refusals. [`HttpSource`] is the plain one: a
//! GET with `Range`, redirects followed by the client, and the **idle timeout** that makes a
//! transfer patient and not endless. Start at [`Source`].
//!
//! # The idle timeout
//!
//! The blocking client's timeout is applied again to **every** wait: the wait for the answer's
//! head and each read of the body. It is therefore the longest a server may stay silent, and no
//! limit on how long a download takes: a 900 MB package on a slow line finishes when it finishes,
//! as long as bytes keep arriving. There is no total deadline anywhere in the module;
//! `fetch_tests::a_slow_transfer_that_keeps_moving_outlasts_the_idle_timeout` pins that against a
//! client that changes its mind.

use super::error::{FetchError, Reach, Stop};
use super::version::Validator;
use std::convert::Infallible;
use std::time::Duration;

/// The client's name at the server, with this crate's version.
const USER_AGENT: &str = concat!("InferenceBrain/", env!("CARGO_PKG_VERSION"));

/// Why a round ended without the whole file: what the final refusal says when no round moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::product) enum Setback {
    /// The server went silent for longer than the idle timeout.
    Stalled,
    /// The connection ended before the body did, or before the answer's head.
    Dropped,
    /// The connection could not be made: nobody answered, and this says why.
    Unreachable(Reach),
}

/// What a source answers to a request that did not give a body.
#[derive(Debug)]
pub(in crate::product) enum Opening<E> {
    /// The connection failed: the next round asks again.
    Retry(Setback),
    /// A request with a `Range` that the server cannot satisfy: the partial is not a prefix of the
    /// file, and the file starts over.
    RangeRefused,
    /// The transfer ends here.
    Failed(Stop<E>),
}

impl<E> Opening<E> {
    /// The transfer ends with a refusal of the engine.
    pub(in crate::product) fn fail(error: FetchError) -> Self {
        Self::Failed(Stop::Fetch(error))
    }
}

/// A request for the rest of a file: from which byte, and of which version.
#[derive(Clone, Copy, Debug)]
pub(in crate::product) struct Resume<'a> {
    /// The first byte asked for (`Range: bytes=<from>-`).
    pub(in crate::product) from: u64,
    /// The version the partial holds, when the server named it (`If-Range`).
    pub(in crate::product) validator: Option<&'a Validator>,
}

/// What the rounds of a transfer need from the place the bytes come from.
pub(in crate::product) trait Source {
    /// The source's own refusals, worded by the source.
    type Error;

    /// The answer to a request for the file, or for the rest of it when `resume` is `Some`. The
    /// body stays unread.
    fn open(
        &self,
        resume: Option<Resume<'_>>,
    ) -> Result<reqwest::blocking::Response, Opening<Self::Error>>;

    /// A look before a round that asks for the bytes from `from` on, such as the room on the disk.
    /// Whatever it refuses ends the transfer.
    fn before_round(&self, _from: u64) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// The two deadlines of a connection.
#[derive(Clone, Copy, Debug)]
pub(in crate::product) struct Timeouts {
    /// How long a connection may take to be made.
    pub(in crate::product) connect: Duration,
    /// How long the server may stay silent: the wait for an answer's head and each read of a body.
    pub(in crate::product) idle: Duration,
}

/// A plain GET of one URL, with `Range` and an idle timeout. The scheme is the caller's to judge
/// (the install plan refuses anything but HTTPS before a request is made).
pub(in crate::product) struct HttpSource {
    client: reqwest::blocking::Client,
    url: String,
}

impl HttpSource {
    pub(in crate::product) fn new(url: &str, timeouts: Timeouts) -> Result<Self, FetchError> {
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(timeouts.connect)
            .timeout(timeouts.idle)
            .user_agent(USER_AGENT)
            .build()
            .map_err(FetchError::Client)?;
        Ok(Self {
            client,
            url: url.to_owned(),
        })
    }
}

impl Source for HttpSource {
    type Error = Infallible;

    fn open(
        &self,
        resume: Option<Resume<'_>>,
    ) -> Result<reqwest::blocking::Response, Opening<Infallible>> {
        let mut request = self.client.get(&self.url);
        if let Some(resume) = resume {
            request = request.header(reqwest::header::RANGE, format!("bytes={}-", resume.from));
            if let Some(validator) = resume.validator {
                request = request.header(reqwest::header::IF_RANGE, validator.if_range());
            }
        }
        judge_answer(request.send(), resume.is_some())
    }
}

/// What a request's outcome means for the round: a success is the body, a `416` to a resume starts
/// the file over, a connection that was never made says why (and a failed TLS handshake is not
/// tried again: the same certificate will fail the same way), a silent or dropped connection is
/// tried again, and nothing else is forgiven.
fn judge_answer(
    sent: reqwest::Result<reqwest::blocking::Response>,
    resuming: bool,
) -> Result<reqwest::blocking::Response, Opening<Infallible>> {
    match sent {
        Ok(answer) if answer.status().is_success() => Ok(answer),
        Ok(answer) if resuming && answer.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE => {
            Err(Opening::RangeRefused)
        }
        Ok(answer) => Err(Opening::fail(FetchError::Status(answer.status()))),
        Err(error) if error.is_builder() || error.is_redirect() => {
            Err(Opening::fail(FetchError::Request(error)))
        }
        Err(error) if error.is_connect() => match reach_of(&error) {
            Reach::Tls => Err(Opening::fail(FetchError::Unreachable {
                reach: Reach::Tls,
                attempts: 1,
            })),
            reach => Err(Opening::Retry(Setback::Unreachable(reach))),
        },
        Err(error) if error.is_timeout() => Err(Opening::Retry(Setback::Stalled)),
        Err(_) => Err(Opening::Retry(Setback::Dropped)),
    }
}

/// Why a connection could not be made, read from the chain of causes of the error.
pub(in crate::product) fn reach_of(error: &reqwest::Error) -> Reach {
    if error.is_timeout() {
        return Reach::TimedOut;
    }
    classify(&links_of(error))
}

/// One link of the chain of causes of a failed request.
#[derive(Debug)]
pub(in crate::product) enum Link<'a> {
    /// The client's own error.
    Client,
    /// An operating-system or library error from the I/O layer.
    Io(&'a std::io::Error),
    /// Anything between: the layers of the HTTP stack that wrap a cause.
    Layer,
}

/// The links of the chain of causes of `error`, outermost first.
fn links_of<'a>(error: &'a (dyn std::error::Error + 'static)) -> Vec<Link<'a>> {
    let mut links = Vec::new();
    let mut next = Some(error);
    while let Some(current) = next {
        links.push(if current.is::<reqwest::Error>() {
            Link::Client
        } else if let Some(io) = current.downcast_ref::<std::io::Error>() {
            Link::Io(io)
        } else {
            Link::Layer
        });
        next = current.source();
    }
    links
}

/// What a connection that could not be made stands for, from the error at the bottom of the chain.
///
/// - The kind of a socket error says "refused" or "timed out".
/// - Any other socket error carries an operating-system code, and has no word of its own here.
/// - An error with **no** code never reached a socket. The connector wraps the failures of the
///   resolver and of the TCP connection in a layer of its own (`dns error`, `tcp connect error`),
///   so a name that does not resolve has two layers above its `io::Error`; the TLS layer's failure
///   (a certificate or a message the TLS library refuses) arrives under the client's error alone.
///
/// The three real cases are pinned against a loopback in `unreachable_tests` (a closed port, a
/// server that is no TLS, a host name no resolver accepts): a dependency that changes the shape of
/// the chain fails them.
pub(in crate::product) fn classify(links: &[Link<'_>]) -> Reach {
    let root = links.iter().rev().find_map(|link| match link {
        Link::Io(io) => Some(*io),
        _ => None,
    });
    let Some(root) = root else {
        return Reach::Other;
    };
    match root.kind() {
        std::io::ErrorKind::ConnectionRefused => Reach::Refused,
        std::io::ErrorKind::TimedOut => Reach::TimedOut,
        _ if root.raw_os_error().is_some() => Reach::Other,
        _ => {
            let layers = links
                .iter()
                .filter(|link| matches!(link, Link::Layer))
                .count();
            if layers >= 2 {
                Reach::NameNotFound
            } else {
                Reach::Tls
            }
        }
    }
}
