//! Reading a request on the server side of the control socket.
use super::parse_request;

/// What the daemon's connection handler made of a request before `parse_request` replaced its
/// own splitter: the method, the path, the body, and the client header it looked at.
fn former_split(request: &str) -> (String, String, String, Option<String>) {
    fn header_value<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
        headers.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
    let mut parts = request.split("\r\n\r\n");
    let header = parts.next().unwrap_or_default();
    let body = parts.next().unwrap_or_default();
    let request_line = header.lines().next().unwrap_or_default();
    let mut tokens = request_line.split_whitespace();
    let method = tokens.next().unwrap_or_default();
    let path = tokens.next().unwrap_or_default();
    (
        method.to_owned(),
        path.to_owned(),
        body.to_owned(),
        header_value(header, "X-Inference-Brain-Client").map(str::to_owned),
    )
}

#[test]
fn parse_request_agrees_with_the_former_daemon_splitter() {
    let requests = [
        "GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n",
        "GET /telemetry HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: 0\r\n\r\n",
        "GET /gpu HTTP/1.1\r\nx-inference-brain-client:   tui-poll  \r\nContent-Length: 0\r\n\r\n",
        "POST /switch HTTP/1.1\r\nContent-Length: 20\r\n\r\n{\"model\":\"dense-test\"}",
        "POST /mode HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}",
        "POST /switch HTTP/1.1\r\nX-Inference-Brain-Client: other\r\nContent-Length: 2\r\n\r\n{}",
        // Lines end in a bare LF, or the head has no headers at all.
        "GET /status HTTP/1.1\n\r\n\r\n",
        "GET /status\r\n\r\n",
        // Fewer words than a request line has.
        "GET\r\n\r\n",
        "\r\n\r\n",
        "\r\n\r\nbody",
        "",
        // The head is all there is: no blank line ever arrived.
        "GET /status HTTP/1.1\r\nContent-Length: 0",
        "GET /status HTTP/1.1",
        // More space than one between the words, and a tab.
        "GET   /status\tHTTP/1.1\r\n\r\n",
        // A colon in the path is not a header.
        "GET /a:b HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\n\r\n",
    ];
    for request in requests {
        let (method, path, body, client) = former_split(request);
        let parsed = parse_request(request);
        assert_eq!(parsed.method, method, "method of {request:?}");
        assert_eq!(parsed.path, path, "path of {request:?}");
        assert_eq!(parsed.body, body, "body of {request:?}");
        assert_eq!(
            parsed.header("X-Inference-Brain-Client"),
            client.as_deref(),
            "client header of {request:?}"
        );
    }
}

#[test]
fn a_body_keeps_a_blank_line_inside_it() {
    // The former splitter took the text between the first and the second blank line for the
    // body, so a JSON body with one inside it arrived cut short. The request's framing has
    // already counted the body by its Content-Length: it is everything after the first blank line.
    let body = "{\"model\":\r\n\r\n\"moe-test\"}";
    let request = format!(
        "POST /context-probe/estimate HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    assert_eq!(parse_request(&request).body, body);
    assert_eq!(former_split(&request).2, "{\"model\":");
    // Nothing but blank lines is a body too.
    assert_eq!(
        parse_request("POST /x HTTP/1.1\r\n\r\n\r\n\r\n").body,
        "\r\n\r\n"
    );
}

#[test]
fn headers_match_in_any_case_are_trimmed_and_the_first_one_wins() {
    let request = parse_request(
        "POST /switch HTTP/1.1\r\nX-One: a\r\nx-one: b\r\nX-Two:\r\nX-Three:  spaced \t\r\n\r\n",
    );
    assert_eq!(request.header("x-one"), Some("a"));
    assert_eq!(request.header("X-ONE"), Some("a"));
    assert_eq!(request.header("X-Two"), Some(""));
    assert_eq!(request.header("X-Three"), Some("spaced"));
    assert_eq!(request.header("X-Four"), None);
    // A header named in the body is not one.
    let in_body = parse_request("POST /x HTTP/1.1\r\n\r\nX-One: a");
    assert_eq!(in_body.header("X-One"), None);
}
