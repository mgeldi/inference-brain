//! The bytes a client writes for a request, with no transport in the way.
use super::Request;

const STATUS: Request<'static> = Request {
    method: "GET",
    path: "/status",
    headers: &[("Content-Length", "0")],
    body: b"",
};

#[test]
fn request_bytes_are_the_line_the_headers_in_order_and_the_body() {
    let request = Request {
        method: "POST",
        path: "/switch",
        headers: &[
            ("Host", "inference-brain"),
            ("Content-Length", "2"),
            ("Content-Type", "application/json"),
        ],
        body: b"{}",
    };
    assert_eq!(
        request.encode(),
        b"POST /switch HTTP/1.1\r\nHost: inference-brain\r\nContent-Length: 2\r\nContent-Type: application/json\r\n\r\n{}"
    );
    assert_eq!(
        STATUS.encode(),
        b"GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n"
    );
    let bare = Request {
        headers: &[],
        ..STATUS
    };
    assert_eq!(bare.encode(), b"GET /status HTTP/1.1\r\n\r\n");
}
