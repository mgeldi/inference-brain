//! What the window may hand to the system browser: web addresses, and nothing a program or an
//! option could be made of. The spawn itself is not run here (it would open the owner's browser).

use super::web_address;
use crate::desktop::error::DesktopError;

#[test]
fn a_web_address_is_handed_over_as_it_is() {
    for url in [
        "https://huggingface.co/org/model",
        "http://example.org/a?b=c#d",
        "HTTPS://Example.org",
    ] {
        assert_eq!(web_address(url).ok(), Some(url), "{url}");
    }
}

#[test]
fn anything_else_is_refused_by_name() {
    for url in [
        "file:///usr/bin/true",
        "javascript:alert(1)",
        "-o ProxyCommand=true",
        "tauri://localhost/",
        "mailto:someone@example.org",
        "https://example.org/a b",
        "https://example.org/\nfile:///x",
        "",
    ] {
        assert!(
            matches!(
                web_address(url),
                Err(DesktopError::Refused {
                    action: "open_url",
                    ..
                })
            ),
            "{url:?} must not reach the system browser"
        );
    }
}
