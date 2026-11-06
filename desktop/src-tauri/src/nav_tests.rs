//! Which addresses the window may navigate to.

use tauri::Url;

use crate::nav::navigation_allowed;

fn url(text: &str) -> Url {
    Url::parse(text).expect("a literal address")
}

#[test]
fn the_apps_own_pages_are_let_through() {
    for page in [
        "tauri://localhost/",
        "tauri://localhost/index.html#/models",
        "http://tauri.localhost/",
        "https://tauri.localhost/index.html",
        "about:blank",
    ] {
        assert!(navigation_allowed(&url(page), None), "{page}");
    }
}

#[test]
fn a_remote_address_a_file_and_a_script_are_not() {
    for page in [
        "https://huggingface.co/org/model",
        "http://127.0.0.1:1420/",
        "https://tauri.localhost.example.org/",
        "tauri://evil/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,<p>x</p>",
        "about:srcdoc",
        "ipc://localhost/anything",
    ] {
        assert!(!navigation_allowed(&url(page), None), "{page}");
    }
}

#[test]
fn only_the_dev_server_of_a_dev_build_is_let_through_beside() {
    let dev = url("http://127.0.0.1:1420");

    assert!(navigation_allowed(
        &url("http://127.0.0.1:1420/src/main.tsx"),
        Some(&dev)
    ));
    assert!(
        !navigation_allowed(&url("http://127.0.0.1:1421/"), Some(&dev)),
        "another port"
    );
    assert!(
        !navigation_allowed(&url("http://localhost:1420/"), Some(&dev)),
        "another host"
    );
    assert!(
        !navigation_allowed(&url("https://127.0.0.1:1420/"), Some(&dev)),
        "another scheme"
    );
}
