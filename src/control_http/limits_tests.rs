//! The steps `read_request` frames a control request with.
use super::*;

fn request(head: &str) -> Vec<u8> {
    head.as_bytes().to_vec()
}

#[test]
fn a_request_is_not_framed_before_its_blank_line() {
    let partial = request("POST /switch HTTP/1.1\r\nContent-Length: 3\r\n");
    assert!(matches!(expected_length(&partial), Ok(None)));
    assert!(matches!(expected_length(&[]), Ok(None)));
}

#[test]
fn the_expected_length_is_the_head_plus_the_declared_body() {
    let head = "POST /switch HTTP/1.1\r\nContent-Length: 3\r\n\r\n";
    assert!(matches!(
        expected_length(&request(head)),
        Ok(Some(length)) if length == head.len() + 3
    ));
    let bodyless = "GET /status HTTP/1.1\r\nHost: x\r\n\r\n";
    assert!(matches!(
        expected_length(&request(bodyless)),
        Ok(Some(length)) if length == bodyless.len()
    ));
}

#[test]
fn headers_without_an_end_stop_at_the_limit_and_a_head_beyond_it_is_refused() {
    let endless = vec![b'a'; MAX_HEADERS + 1];
    assert!(matches!(
        expected_length(&endless),
        Err(RequestReadError::HeadersTooLarge)
    ));
    let mut long = request("GET / HTTP/1.1\r\nX: ");
    long.extend(vec![b'a'; MAX_HEADERS]);
    long.extend(b"\r\n\r\n");
    assert!(matches!(
        expected_length(&long),
        Err(RequestReadError::HeadersTooLarge)
    ));
}

#[test]
fn head_faults_are_named() {
    let mut not_utf8 = request("GET / HTTP/1.1\r\nX: ");
    not_utf8.extend([0xff, 0xfe]);
    not_utf8.extend(b"\r\n\r\n");
    assert!(matches!(
        expected_length(&not_utf8),
        Err(RequestReadError::HeadersNotUtf8)
    ));
    assert!(matches!(
        expected_length(&request("GET / HTTP/1.1\r\nno colon\r\n\r\n")),
        Err(RequestReadError::MalformedHeader)
    ));
    assert!(matches!(
        expected_length(&request(
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n"
        )),
        Err(RequestReadError::TransferEncoding)
    ));
    let huge = format!(
        "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
        MAX_BODY + 1
    );
    assert!(matches!(
        expected_length(&request(&huge)),
        Err(RequestReadError::BodyTooLarge { length }) if length == MAX_BODY + 1
    ));
}

#[test]
fn the_content_length_rule_is_the_transports_with_the_requests_wording() {
    let length = |headers: &str| {
        let head = if headers.is_empty() {
            "POST / HTTP/1.1".to_owned()
        } else {
            format!("POST / HTTP/1.1\r\n{headers}")
        };
        declared_body_length(&head)
    };
    assert!(matches!(length(""), Ok(0)));
    assert!(matches!(length("content-length:  12 "), Ok(12)));
    for invalid in [
        "Content-Length: ",
        "Content-Length: -1",
        "Content-Length: 1x",
    ] {
        assert!(
            matches!(length(invalid), Err(RequestReadError::InvalidContentLength)),
            "{invalid}"
        );
    }
    // Equal or conflicting, a second declaration is a duplicate.
    for repeated in [
        "Content-Length: 1\r\nContent-Length: 1",
        "Content-Length: 1\r\nContent-Length: 2",
    ] {
        assert!(
            matches!(
                length(repeated),
                Err(RequestReadError::DuplicateContentLength)
            ),
            "{repeated}"
        );
    }
}

#[test]
fn a_request_is_complete_at_exactly_its_expected_length() {
    assert!(matches!(is_complete(4, 5), Ok(false)));
    assert!(matches!(is_complete(5, 5), Ok(true)));
    assert!(matches!(
        is_complete(6, 5),
        Err(RequestReadError::ExceedsContentLength)
    ));
}
