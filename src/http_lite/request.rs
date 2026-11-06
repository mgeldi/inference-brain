//! What a call sends: a `Request` (method, path, headers, body) and its encoding as the bytes of an
//! HTTP/1.1 request. Nothing is added to what the caller gives; see `Request`. The module does no
//! I/O: `transport` sends the bytes.

/// One request. The headers are written exactly as given, in order, and nothing is added: a
/// caller that sends a body names `Content-Length` itself, so each call site keeps the bytes
/// it has always put on the wire.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: &'a [u8],
}

impl Request<'_> {
    /// The request line, the headers, the blank line and the body.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut bytes = format!("{} {} HTTP/1.1\r\n", self.method, self.path).into_bytes();
        for (name, value) in self.headers {
            bytes.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        }
        bytes.extend_from_slice(b"\r\n");
        bytes.extend_from_slice(self.body);
        bytes
    }
}
