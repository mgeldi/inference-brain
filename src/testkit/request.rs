//! Reading one HTTP request off a connection, for a hand-written fake backend that chooses its
//! answer from the request.

use std::io::BufRead;

/// The head of the request on `reader` (the request line and the headers, each with its line
/// ending, without the blank line that ends them) and its `Content-Length` body. Panics when the
/// connection closes inside the head.
pub(crate) fn read_head_and_body(reader: &mut impl BufRead) -> (String, Vec<u8>) {
    let mut head = String::new();
    let mut content_length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(
            !line.is_empty(),
            "the connection closed inside the request head"
        );
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            content_length = value.trim().parse::<usize>().unwrap();
        }
        head.push_str(&line);
    }
    let mut body = vec![0; content_length];
    reader.read_exact(&mut body).unwrap();
    (head, body)
}

/// The request line (with its line ending) and the body of the request on `reader`; the headers
/// are read up to the blank line and only their `Content-Length` is used.
pub(crate) fn read_request_line_and_body(reader: &mut impl BufRead) -> (String, Vec<u8>) {
    let (head, body) = read_head_and_body(reader);
    let line_end = head.find('\n').map_or(head.len(), |index| index + 1);
    (head[..line_end].to_string(), body)
}

/// The request on `stream` (see [`read_head_and_body`]): the head and the `Content-Length` body.
/// The stream is read through a buffer, so it serves one request.
pub(crate) fn read_stream_request(stream: &mut std::net::TcpStream) -> (String, Vec<u8>) {
    read_head_and_body(&mut std::io::BufReader::new(stream))
}

/// The request on `stream` as the text it was sent: head, blank line and body, for a fake
/// backend that matches on what it received.
pub(crate) fn read_stream_request_text(stream: &mut std::net::TcpStream) -> String {
    let (head, body) = read_stream_request(stream);
    format!("{head}\r\n{}", String::from_utf8(body).unwrap())
}
