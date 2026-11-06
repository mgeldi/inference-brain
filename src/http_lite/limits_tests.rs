//! The steps the transport's connect and read loops were split into.
use super::transport::tcp_connect_failed;
use super::*;
use std::time::Instant;

fn address() -> std::net::SocketAddr {
    "127.0.0.1:9".parse().unwrap()
}

#[test]
fn a_refused_tcp_connect_keeps_the_text_of_a_connect_failure_under_its_own_name() {
    let refused = io::Error::from(io::ErrorKind::ConnectionRefused);
    let deadline = Instant::now() + Duration::from_secs(60);
    let error = tcp_connect_failed(&address(), &refused, deadline);
    assert!(matches!(&error, HttpError::Refused(text) if text.starts_with("connect :9: ")));
    let other = io::Error::from(io::ErrorKind::HostUnreachable);
    let error = tcp_connect_failed(&address(), &other, deadline);
    assert!(matches!(&error, HttpError::Connect(text) if text.starts_with("connect :9: ")));
}

#[test]
fn a_connect_error_that_arrives_after_the_deadline_is_the_deadline() {
    let refused = io::Error::from(io::ErrorKind::ConnectionRefused);
    let past = Instant::now();
    std::thread::sleep(Duration::from_millis(2));
    let error = tcp_connect_failed(&address(), &refused, past);
    assert!(matches!(error, HttpError::Timeout), "{error:?}");
}

#[test]
fn the_control_sockets_content_length_rule_is_the_one_the_transport_applies() {
    let mut declared = None;
    note_content_length(&mut declared, "12").unwrap();
    assert_eq!(declared, Some(12));
    assert_eq!(
        note_content_length(&mut declared, "12"),
        Err(ContentLengthError::Duplicate)
    );
    assert_eq!(
        note_content_length(&mut declared, "13"),
        Err(ContentLengthError::Conflicting {
            first: 12,
            second: 13
        })
    );
    for invalid in ["", "+1", "1 2", "0x1", "-1"] {
        let mut none = None;
        assert_eq!(
            note_content_length(&mut none, invalid),
            Err(ContentLengthError::Invalid(invalid.to_owned())),
            "{invalid:?}"
        );
    }
}

#[test]
fn each_refusal_reads_in_the_transport_as_the_error_it_always_was() {
    for (error, text) in [
        (
            ContentLengthError::Invalid("x".into()),
            "invalid Content-Length: x",
        ),
        (
            ContentLengthError::Duplicate,
            "duplicate Content-Length header",
        ),
        (
            ContentLengthError::Conflicting {
                first: 1,
                second: 2,
            },
            "conflicting Content-Length headers: 1 and 2",
        ),
    ] {
        assert_eq!(error.to_string(), text);
        assert_eq!(HttpError::from(error).to_string(), text);
    }
}
