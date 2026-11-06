//! Reading a request off a `TcpStream`.
use super::{read_stream_request, read_stream_request_text};
use std::io::Write;
use std::net::{TcpListener, TcpStream};

/// Sends `request` to a listener and returns the accepted end.
fn deliver(request: &[u8]) -> TcpStream {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client.write_all(request).unwrap();
    listener.accept().unwrap().0
}

#[test]
fn a_stream_request_is_its_head_and_its_declared_body() {
    let mut stream =
        deliver(b"POST /slots/0?action=save HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello");

    let (head, body) = read_stream_request(&mut stream);

    assert_eq!(
        head,
        "POST /slots/0?action=save HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n"
    );
    assert_eq!(body, b"hello");
}

#[test]
fn a_request_without_a_body_has_an_empty_one() {
    let mut stream = deliver(b"GET /status HTTP/1.1\r\nHost: x\r\n\r\n");

    let (head, body) = read_stream_request(&mut stream);

    assert!(head.starts_with("GET /status "));
    assert!(body.is_empty());
}

#[test]
fn the_text_form_is_what_was_sent_head_blank_line_and_body() {
    let sent = "POST /unload HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}";
    let mut stream = deliver(sent.as_bytes());

    assert_eq!(read_stream_request_text(&mut stream), sent);
}
