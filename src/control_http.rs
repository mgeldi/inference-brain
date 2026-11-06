//! Small, bounded request framing for the one-request-per-socket control API.

use crate::http_lite::{ContentLengthError, note_content_length};
use crate::platform::ipc::{IpcError, UnixStream, time_left};
use std::io::Read;
use std::time::{Duration, Instant};

const MAX_HEADERS: usize = 64 * 1024;
const MAX_BODY: usize = 1024 * 1024;

/// Why a request could not be read off the control socket. All of them are the client's to fix,
/// so the daemon answers `400` (see `daemon::connection`).
#[derive(Debug, thiserror::Error)]
pub(crate) enum RequestReadError {
    #[error(transparent)]
    Deadline(#[from] IpcError),
    #[error(transparent)]
    SetTimeout(std::io::Error),
    #[error("read control request: {0}")]
    Read(#[source] std::io::Error),
    #[error("incomplete control request")]
    Incomplete,
    #[error("request headers too large")]
    HeadersTooLarge,
    #[error("request headers are not UTF-8")]
    HeadersNotUtf8,
    #[error("malformed request header")]
    MalformedHeader,
    #[error("request Transfer-Encoding unsupported")]
    TransferEncoding,
    #[error("invalid request Content-Length")]
    InvalidContentLength,
    #[error("duplicate request Content-Length")]
    DuplicateContentLength,
    #[error("request body too large: {length} bytes (max {MAX_BODY})")]
    BodyTooLarge { length: usize },
    #[error("request exceeds declared Content-Length")]
    ExceedsContentLength,
}

pub(crate) fn read_request(
    stream: &mut UnixStream,
    buffer: &mut Vec<u8>,
    timeout: Duration,
) -> Result<(), RequestReadError> {
    let deadline = Instant::now() + timeout;
    let mut expected = None;
    let mut chunk = [0; 8192];
    loop {
        stream
            .set_read_timeout(Some(time_left(deadline)?))
            .map_err(RequestReadError::SetTimeout)?;
        let count = match stream.read(&mut chunk) {
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            // The read timeout is the time left, so a read that times out (Linux reports
            // `WouldBlock`, Windows `TimedOut`) has used up the deadline: the next turn's
            // `time_left` says so.
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(error) => return Err(RequestReadError::Read(error)),
        };
        if count == 0 {
            return Err(RequestReadError::Incomplete);
        }
        buffer.extend_from_slice(&chunk[..count]);
        if expected.is_none() {
            expected = expected_length(buffer)?;
        }
        if let Some(expected) = expected
            && is_complete(buffer.len(), expected)?
        {
            return Ok(());
        }
    }
}

/// The length the whole request must have, once its headers have arrived (`None` before that).
fn expected_length(buffer: &[u8]) -> Result<Option<usize>, RequestReadError> {
    let Some(header_end) = buffer.windows(4).position(|part| part == b"\r\n\r\n") else {
        return if buffer.len() > MAX_HEADERS {
            Err(RequestReadError::HeadersTooLarge)
        } else {
            Ok(None)
        };
    };
    if header_end > MAX_HEADERS {
        return Err(RequestReadError::HeadersTooLarge);
    }
    let headers =
        std::str::from_utf8(&buffer[..header_end]).map_err(|_| RequestReadError::HeadersNotUtf8)?;
    let length = declared_body_length(headers)?;
    if length > MAX_BODY {
        return Err(RequestReadError::BodyTooLarge { length });
    }
    Ok(Some(header_end + 4 + length))
}

/// The body length the headers declare, `0` when none does. The `Content-Length` rule is the
/// transport's own ([`note_content_length`]); only the wording of its failures is the request's.
fn declared_body_length(headers: &str) -> Result<usize, RequestReadError> {
    let mut content_length = None;
    for line in headers.split("\r\n").skip(1) {
        let (name, value) = line
            .split_once(':')
            .ok_or(RequestReadError::MalformedHeader)?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(RequestReadError::TransferEncoding);
        }
        if name.eq_ignore_ascii_case("content-length") {
            note_content_length(&mut content_length, value.trim())
                .map_err(|error| content_length_fault(&error))?;
        }
    }
    Ok(content_length.unwrap_or(0))
}

/// A refused `Content-Length`, worded as the control socket's request error. A repeat, equal or
/// not, is a duplicate there.
fn content_length_fault(error: &ContentLengthError) -> RequestReadError {
    match error {
        ContentLengthError::Invalid(_) => RequestReadError::InvalidContentLength,
        ContentLengthError::Duplicate | ContentLengthError::Conflicting { .. } => {
            RequestReadError::DuplicateContentLength
        }
    }
}

/// Whether `length` bytes are the whole request; more than `expected` is an error.
fn is_complete(length: usize, expected: usize) -> Result<bool, RequestReadError> {
    match length.cmp(&expected) {
        std::cmp::Ordering::Less => Ok(false),
        std::cmp::Ordering::Equal => Ok(true),
        std::cmp::Ordering::Greater => Err(RequestReadError::ExceedsContentLength),
    }
}

#[cfg(test)]
mod limits_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::PATIENCE;
    use std::io::Write;

    #[test]
    fn rejects_truncated_conflicting_and_oversized_requests() {
        for (request, expected) in [
            (
                "POST /switch HTTP/1.1\r\nContent-Length: 3\r\n\r\nx",
                "incomplete control request",
            ),
            (
                "POST /switch HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nxx",
                "duplicate request Content-Length",
            ),
            (
                "POST /switch HTTP/1.1\r\nContent-Length: 999999999\r\n\r\n",
                "request body too large: 999999999 bytes (max 1048576)",
            ),
            (
                "POST /switch HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
                "request Transfer-Encoding unsupported",
            ),
        ] {
            let (mut client, mut server) = UnixStream::pair().unwrap();
            client.write_all(request.as_bytes()).unwrap();
            client.shutdown(std::net::Shutdown::Write).unwrap();
            let error =
                read_request(&mut server, &mut Vec::new(), Duration::from_millis(100)).unwrap_err();
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn error_text_is_unchanged() {
        let io = || std::io::Error::other("denied");
        let cases = [
            (
                RequestReadError::Deadline(IpcError::DeadlineExceeded),
                "request deadline exceeded".to_owned(),
            ),
            (RequestReadError::SetTimeout(io()), "denied".into()),
            (
                RequestReadError::Read(io()),
                "read control request: denied".into(),
            ),
            (
                RequestReadError::Incomplete,
                "incomplete control request".into(),
            ),
            (
                RequestReadError::HeadersTooLarge,
                "request headers too large".into(),
            ),
            (
                RequestReadError::HeadersNotUtf8,
                "request headers are not UTF-8".into(),
            ),
            (
                RequestReadError::MalformedHeader,
                "malformed request header".into(),
            ),
            (
                RequestReadError::TransferEncoding,
                "request Transfer-Encoding unsupported".into(),
            ),
            (
                RequestReadError::InvalidContentLength,
                "invalid request Content-Length".into(),
            ),
            (
                RequestReadError::DuplicateContentLength,
                "duplicate request Content-Length".into(),
            ),
            (
                RequestReadError::BodyTooLarge { length: 2_000_000 },
                "request body too large: 2000000 bytes (max 1048576)".into(),
            ),
            (
                RequestReadError::ExceedsContentLength,
                "request exceeds declared Content-Length".into(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    /// One byte every 10 ms, until the reader hangs up. It is bounded by `PATIENCE`, so a reader
    /// that never hangs up ends the test with the writer's end of the stream and not with a hang.
    fn drip_bytes(client: &mut UnixStream) {
        for _ in 0..PATIENCE.as_millis() / 10 {
            if client.write_all(b"x").is_err() {
                break;
            }
            // negative assertion: bounded observation window (the pace of the drip)
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn slow_drip_cannot_restart_the_total_deadline() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let writer = std::thread::spawn(move || drip_bytes(&mut client));
        // The writer does not stop on its own within PATIENCE: a deadline that each byte
        // restarted would end this read only when the writer gave up, and with another error.
        let error =
            read_request(&mut server, &mut Vec::new(), Duration::from_millis(60)).unwrap_err();
        assert!(
            matches!(
                error,
                RequestReadError::Deadline(IpcError::DeadlineExceeded)
            ),
            "{error:?}"
        );
        drop(server);
        writer.join().unwrap();
    }
}
