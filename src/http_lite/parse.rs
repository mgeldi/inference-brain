//! The response head: status line, headers and the strict `Content-Length` rules; and the request
//! the control socket's server reads.
use super::HttpError;

/// What the bytes up to the blank line say about the rest of the response.
#[derive(Debug)]
pub(super) struct Head {
    /// Offset of the first body byte.
    pub body_start: usize,
    /// Head plus body length when `Content-Length` declared one; `None` means "until EOF", or no
    /// body at all for a status that has none.
    pub expected_len: Option<usize>,
    pub status: u16,
    pub status_line: String,
    pub headers: Vec<(String, String)>,
}

/// Whether a reply with `status` has no body whatever its headers say (RFC 9112 section 6.3,
/// rule 1: `204` and `304`; a `304` often carries the `Content-Length` of the `200` it stands
/// for). Such a reply is whole at its head, and a peer that keeps the connection open after it
/// has nothing more to send. The reply does not know the request method, so a `HEAD` reply,
/// which ends at its head too, is not recognised; nothing here sends one.
fn status_has_no_body(status: u16) -> bool {
    matches!(status, 204 | 304)
}

impl Head {
    /// Whether the reply is whole at its head (see [`status_has_no_body`]).
    pub(super) fn ends_with_the_head(&self) -> bool {
        status_has_no_body(self.status)
    }
}

fn is_header_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

/// Reads the head of `response` once its blank line has arrived (`None` before that). A
/// declared length that puts the response past `max_response_bytes` fails here, before the
/// body is read.
pub(super) fn parse_head(
    response: &[u8],
    max_response_bytes: usize,
) -> Result<Option<Head>, HttpError> {
    let Some(head_end) = response.windows(4).position(|window| window == b"\r\n\r\n") else {
        return Ok(None);
    };
    let body_start = head_end + 4;
    let text = std::str::from_utf8(&response[..head_end])
        .map_err(|_| HttpError::Malformed("response headers are not UTF-8"))?;
    let mut lines = text.split("\r\n");
    let status_line = lines
        .next()
        .filter(|line| !line.is_empty())
        .ok_or(HttpError::Malformed("malformed HTTP response"))?;
    if !status_line.starts_with("HTTP/") {
        return Err(HttpError::Malformed("malformed HTTP response status line"));
    }
    let mut headers = Vec::new();
    let mut declared = None;
    for line in lines {
        let (name, value) = split_header(line)?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(if value.is_empty() {
                HttpError::Malformed("malformed Transfer-Encoding header")
            } else {
                HttpError::UnsupportedTransferEncoding(value.to_string())
            });
        }
        if name.eq_ignore_ascii_case("content-length") {
            note_content_length(&mut declared, value)?;
        }
        headers.push((name.to_string(), value.to_string()));
    }
    let status = status_code(status_line)?;
    // The declared length of a reply without a body is not a promise of bytes to come.
    let expected_len = declared
        .filter(|_| !status_has_no_body(status))
        .map(|length| {
            body_start
                .checked_add(length)
                .filter(|total| *total <= max_response_bytes)
                .ok_or(HttpError::TooLarge {
                    limit: max_response_bytes,
                })
        })
        .transpose()?;
    Ok(Some(Head {
        body_start,
        expected_len,
        status,
        status_line: status_line.to_string(),
        headers,
    }))
}

/// The name and the trimmed value of one header line.
fn split_header(line: &str) -> Result<(&str, &str), HttpError> {
    const MALFORMED: HttpError = HttpError::Malformed("malformed HTTP response header");
    let (name, value) = line.split_once(':').ok_or(MALFORMED)?;
    if name.is_empty() || !name.bytes().all(is_header_name_byte) {
        return Err(MALFORMED);
    }
    Ok((name, value.trim()))
}

/// Why a `Content-Length` value was refused. The transport words it as an [`HttpError`]; the
/// control socket words it for its own requests.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ContentLengthError {
    /// Not plain decimal digits, or too large for a `usize`.
    #[error("invalid Content-Length: {0}")]
    Invalid(String),
    /// A second header repeated the value of the first.
    #[error("duplicate Content-Length header")]
    Duplicate,
    /// A second header declared another value than the first.
    #[error("conflicting Content-Length headers: {first} and {second}")]
    Conflicting { first: usize, second: usize },
}

impl From<ContentLengthError> for HttpError {
    fn from(error: ContentLengthError) -> Self {
        match error {
            ContentLengthError::Invalid(value) => Self::InvalidContentLength(value),
            ContentLengthError::Duplicate => Self::DuplicateContentLength,
            ContentLengthError::Conflicting { first, second } => {
                Self::ConflictingContentLength { first, second }
            }
        }
    }
}

/// Records a `Content-Length` value: plain digits only, and only one header. The one rule for
/// the transport's responses and the control socket's requests.
pub(crate) fn note_content_length(
    declared: &mut Option<usize>,
    value: &str,
) -> Result<(), ContentLengthError> {
    let invalid = || ContentLengthError::Invalid(value.to_string());
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid());
    }
    let parsed = value.parse::<usize>().map_err(|_| invalid())?;
    match declared.replace(parsed) {
        None => Ok(()),
        Some(previous) if previous == parsed => Err(ContentLengthError::Duplicate),
        Some(previous) => Err(ContentLengthError::Conflicting {
            first: previous,
            second: parsed,
        }),
    }
}

fn status_code(status_line: &str) -> Result<u16, HttpError> {
    status_line
        .split_ascii_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or(HttpError::Malformed("malformed HTTP response status"))
}

/// One request as the control socket's server reads it, borrowed from the text it was read into.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ParsedRequest<'a> {
    /// The first word of the request line; empty when the line has none.
    pub method: &'a str,
    /// The second word of the request line; empty when the line has none.
    pub path: &'a str,
    /// Everything after the first blank line.
    pub body: &'a str,
    /// The request line and the headers, without the blank line.
    head: &'a str,
}

impl<'a> ParsedRequest<'a> {
    /// The trimmed value of the first line of the head named `name`, in any case.
    pub(crate) fn header(&self, name: &str) -> Option<&'a str> {
        self.head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

/// Splits a request into its line, headers and body.
///
/// Unlike [`parse_head`] it is lenient: the server has framed and size-checked the request
/// before it gets here (`control_http::read_request` counted the body by its `Content-Length`,
/// so everything after the first blank line is the body), and what is left to read is routed, or
/// answered as an unknown route. A request line with fewer than two words has an empty method
/// and path, and a request without a blank line has an empty body.
pub(crate) fn parse_request(request: &str) -> ParsedRequest<'_> {
    let (head, body) = request.split_once("\r\n\r\n").unwrap_or((request, ""));
    let mut words = head.lines().next().unwrap_or_default().split_whitespace();
    ParsedRequest {
        method: words.next().unwrap_or_default(),
        path: words.next().unwrap_or_default(),
        body,
        head,
    }
}
