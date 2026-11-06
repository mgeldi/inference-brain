#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::process::Command;

mod common;

use common::tempdir::TempDir;

#[test]
fn client_commands_work_with_a_broken_catalog_and_report_http_errors() {
    for (command, status) in [
        ("status", 200),
        ("stop", 200),
        ("unload", 200),
        ("start", 200),
        ("shutdown", 200),
        ("status", 503),
    ] {
        let dir = TempDir::new("cli");
        let config = dir.join("broken.toml");
        fs::write(&config, "[broken").unwrap();
        let socket = dir.join("control.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut request = String::new();
            stream.read_to_string(&mut request).unwrap();
            assert!(request.starts_with(&format!(
                "{} /{command} HTTP/1.1",
                if command == "status" { "GET" } else { "POST" }
            )));
            let body = if status == 200 {
                "{\"ok\":true}"
            } else {
                "{\"error\":\"busy\"}"
            };
            write!(
                stream,
                "HTTP/1.1 {status} Reply\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let output = Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("INFERENCE_BRAIN_SOCKET", &socket)
            .arg("--config")
            .arg(&config)
            .arg(command)
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            status == 200,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        server.join().unwrap();
    }
}
