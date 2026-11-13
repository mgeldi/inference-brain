use super::*;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

#[test]
fn temp_dir_is_removed_on_drop() {
    let temp = TempDir::new("removed-on-drop");
    let path = temp.path().to_path_buf();
    temp.write("nested/file.txt", "kept until the drop");
    assert!(path.join("nested/file.txt").is_file());

    drop(temp);

    assert!(!path.exists(), "{} survived the drop", path.display());
}

#[test]
fn temp_dir_is_removed_when_the_test_panics() {
    let mut path = None;
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let temp = TempDir::new("removed-on-panic");
        temp.write("file.txt", "left behind by a failing test");
        path = Some(temp.path().to_path_buf());
        panic!("the test fails with its temporary directory in use");
    }));

    assert!(outcome.is_err());
    let path = path.expect("the closure recorded the directory");
    assert!(!path.exists(), "{} survived the panic", path.display());
}

#[test]
fn temp_dir_names_are_random_and_carry_the_label() {
    let first = TempDir::new("labelled");
    let second = TempDir::new("labelled");

    assert_ne!(first.path(), second.path());
    for temp in [&first, &second] {
        let name = temp.path().file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("labelled-"), "{name}");
    }
}

#[test]
#[should_panic(expected = "names a directory, not a path")]
fn temp_dir_rejects_a_label_with_a_path_separator() {
    TempDir::new("nested/label");
}

#[test]
fn temp_dir_debug_shows_its_path() {
    let temp = TempDir::new("debug");

    // Debug escapes a backslash, so look for the path as Debug writes it.
    assert!(format!("{temp:?}").contains(&format!("{:?}", temp.path())));
}

#[test]
fn temp_dir_join_and_write_create_files_inside_the_directory() {
    let temp = TempDir::new("join-and-write");

    let joined = temp.join("not-created.txt");
    assert_eq!(joined, temp.path().join("not-created.txt"));
    assert!(!joined.exists(), "join only builds a path");

    let written = temp.write("a/b/c.txt", "inside");
    assert_eq!(written, temp.path().join("a/b/c.txt"));
    assert_eq!(fs::read_to_string(&written).unwrap(), "inside");
    let bytes = temp.write("raw.bin", [0u8, 159, 255]);
    assert_eq!(fs::read(bytes).unwrap(), [0u8, 159, 255]);
}

#[test]
fn temp_dir_new_in_creates_below_the_given_base_and_cleans_up() {
    let base = TempDir::new("new-in-base");
    let inner = base.join("disk");
    fs::create_dir_all(&inner).unwrap();

    let temp = TempDir::new_in(&inner, "archive");

    assert_eq!(temp.path().parent(), Some(inner.as_path()));
    let name = temp.path().file_name().unwrap().to_string_lossy();
    assert!(name.starts_with("archive-"), "{name}");
    assert_ne!(temp.path(), TempDir::new_in(&inner, "archive").path());
    temp.write("nested/file.txt", "kept until the drop");
    let path = temp.path().to_path_buf();
    assert!(path.join("nested/file.txt").is_file());

    drop(temp);

    assert!(!path.exists(), "{} survived the drop", path.display());
    assert!(inner.is_dir(), "only the TempDir is removed, not its base");
}

#[test]
fn temp_dir_new_in_is_removed_when_the_test_panics() {
    let base = TempDir::new("new-in-panic-base");
    let mut path = None;
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let temp = TempDir::new_in(base.path(), "removed-on-panic");
        path = Some(temp.path().to_path_buf());
        panic!("the test fails with its temporary directory in use");
    }));

    assert!(outcome.is_err());
    let path = path.expect("the closure recorded the directory");
    assert!(!path.exists(), "{} survived the panic", path.display());
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: CARGO_MANIFEST_DIR is the Linux path baked in by the cross build, so it is not absolute on Windows; a native build has a drive path (M5)"
)]
fn target_dir_is_the_repository_target_directory_and_hosts_temp_dirs() {
    let base = target_dir();

    assert!(base.is_dir());
    assert_eq!(
        base,
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target")
    );
    let temp = TempDir::new_in(&base, "on-disk");
    assert_eq!(temp.path().parent(), Some(base.as_path()));
}

#[test]
#[should_panic(expected = "names a directory, not a path")]
fn temp_dir_new_in_rejects_a_label_with_a_path_separator() {
    TempDir::new_in(&std::env::temp_dir(), "nested/label");
}

#[test]
fn wait_until_returns_as_soon_as_the_condition_holds() {
    let start = Instant::now();

    wait_until("the flag", PATIENCE, || {
        start.elapsed() >= Duration::from_millis(20)
    });

    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn wait_until_evaluates_the_condition_even_with_no_time_to_wait() {
    wait_until("an already true condition", Duration::ZERO, || true);
}

#[test]
#[should_panic(expected = "waiting for the marker")]
fn wait_until_panics_with_the_label_on_timeout() {
    wait_until("the marker", Duration::from_millis(50), || false);
}

#[test]
fn wait_until_reports_the_timeout_it_was_given() {
    let outcome = catch_unwind(|| wait_until("the marker", Duration::from_millis(30), || false));

    let payload = outcome.unwrap_err();
    let message = payload.downcast_ref::<String>().expect("a formatted panic");
    assert_eq!(message, "timed out after 30ms waiting for the marker");
}

#[test]
fn wait_for_returns_the_value_once_it_appears() {
    let start = Instant::now();
    let mut probes = 0;

    let value = wait_for("the third probe", PATIENCE, || {
        probes += 1;
        (probes >= 3).then(|| format!("found after {probes} probes"))
    });

    assert_eq!(value, "found after 3 probes");
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn wait_for_reports_the_timeout_it_was_given() {
    let outcome = catch_unwind(|| wait_for("a value", Duration::from_millis(30), || None::<u8>));

    let payload = outcome.unwrap_err();
    let message = payload.downcast_ref::<String>().expect("a formatted panic");
    assert_eq!(message, "timed out after 30ms waiting for a value");
}

#[test]
fn wait_for_describing_returns_the_value_once_the_probe_succeeds() {
    let start = Instant::now();
    let mut probes = 0;

    let value = wait_for_describing("the third probe", PATIENCE, || {
        probes += 1;
        if probes >= 3 {
            Ok(format!("found after {probes} probes"))
        } else {
            Err(format!("only {probes} probes so far"))
        }
    });

    assert_eq!(value, "found after 3 probes");
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn wait_for_describing_names_the_last_description_on_timeout() {
    let mut probes = 0;
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        wait_for_describing::<u8>("a state", Duration::from_millis(30), || {
            probes += 1;
            Err(format!("state {probes}"))
        })
    }));

    let payload = outcome.unwrap_err();
    let message = payload.downcast_ref::<String>().expect("a formatted panic");
    assert!(probes > 1, "the probe is polled until the deadline");
    assert_eq!(
        *message,
        format!("timed out after 30ms waiting for a state; last observed: state {probes}")
    );
}

#[test]
fn wait_for_describing_probes_even_with_no_time_to_wait() {
    let value = wait_for_describing("an already true probe", Duration::ZERO, || {
        Ok::<_, String>(7)
    });

    assert_eq!(value, 7);
}

#[test]
fn wait_for_file_contains_sees_a_file_written_later() {
    let temp = TempDir::new("wait-for-file");
    let log = temp.join("fake.log");
    let writer = std::thread::spawn({
        let log = log.clone();
        move || {
            std::thread::sleep(Duration::from_millis(20));
            fs::write(&log, "launched twice\n").unwrap();
        }
    });

    wait_for_file_contains(&log, "launched");

    writer.join().unwrap();
}

#[test]
fn serve_once_answers_each_request_in_order() {
    let server = serve_once(vec![http_ok("first"), http_ok("second")]);

    let first = exchange(&server, "GET /one HTTP/1.1\r\nHost: test\r\n\r\n");
    let second = exchange(
        &server,
        "POST /two HTTP/1.1\r\nContent-Length: 5\r\n\r\nhello",
    );

    assert!(first.starts_with("HTTP/1.1 200 OK\r\n"), "{first}");
    assert!(first.ends_with("\r\n\r\nfirst"), "{first}");
    assert!(second.ends_with("\r\n\r\nsecond"), "{second}");
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].starts_with(b"GET /one HTTP/1.1\r\n"));
    assert!(requests[1].starts_with(b"POST /two HTTP/1.1\r\n"));
    assert!(
        requests[1].ends_with(b"\r\n\r\nhello"),
        "the body is read too"
    );
}

#[test]
fn http_ok_declares_the_body_length() {
    let response = String::from_utf8(http_ok("{\"ok\":true}")).unwrap();

    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(response.contains("\r\nContent-Length: 11\r\n"));
    assert!(response.ends_with("\r\n\r\n{\"ok\":true}"));
}

#[test]
fn dropping_a_server_with_unused_responses_does_not_hang() {
    let server = serve_once(vec![http_ok("never asked for")]);
    let start = Instant::now();

    drop(server);

    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn poison_marks_the_mutex_poisoned() {
    let mutex = Mutex::new(7);
    assert!(!mutex.is_poisoned());

    poison(&mutex);

    assert!(mutex.is_poisoned());
    assert_eq!(*mutex.lock_recover(), 7);
}

#[test]
fn poison_rwlock_marks_the_lock_poisoned() {
    let lock = RwLock::new(7);
    assert!(!lock.is_poisoned());

    poison_rwlock(&lock);

    assert!(lock.is_poisoned());
    assert_eq!(*lock.read_recover(), 7);
}

#[cfg(unix)]
#[test]
fn config_with_fake_server_launches_the_script() {
    let temp = TempDir::new("fake-server");
    let log = temp.join("launches.log");
    let script = format!(
        "#!/usr/bin/env bash\necho launched \"$@\" >> {}\nsleep 60\n",
        log.display()
    );

    let config = backend::config_with_fake_server(&temp, &script);
    let model = config.default_model().unwrap();
    assert!(config.settings.model_dir.join(&model.file).is_file());
    assert!(config.presets.contains_key("fast"));
    assert!(config.settings.prompt_cache_dir.starts_with(temp.path()));
    assert!(
        config
            .settings
            .prompt_cache_stage_dir
            .starts_with(temp.path())
    );
    let mut supervisor = crate::supervisor::Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    wait_for_file_contains(&log, "launched");
    supervisor.shutdown();

    assert_eq!(supervisor.current_pids(), (None, None));
}

#[cfg(unix)]
#[test]
fn isolate_cache_dirs_moves_both_cache_directories_into_the_temp_dir() {
    let temp = TempDir::new("isolate");
    let mut config =
        crate::config::parse_config(include_str!("../../tests/fixtures/supervisor-catalog.toml"))
            .unwrap();
    // The product defaults are what a catalog without the keys gets: a live app's directories.
    assert_eq!(
        config.settings.prompt_cache_dir,
        crate::platform::paths::default_slot_cache_dir()
    );
    assert_eq!(
        config.settings.prompt_cache_stage_dir,
        crate::platform::paths::default_cache_staging_dir()
    );

    backend::isolate_cache_dirs(&mut config, &temp);

    assert!(config.settings.prompt_cache_dir.starts_with(temp.path()));
    assert!(
        config
            .settings
            .prompt_cache_stage_dir
            .starts_with(temp.path())
    );
    assert_ne!(
        config.settings.prompt_cache_dir,
        config.settings.prompt_cache_stage_dir
    );
}

#[cfg(unix)]
#[test]
fn cache_dir_settings_are_read_back_from_a_catalog_on_disk() {
    let temp = TempDir::new("cache-dir-settings");
    let catalog = include_str!("../../tests/fixtures/supervisor-catalog.toml").replacen(
        "[settings]\n",
        &format!("[settings]\n{}", backend::cache_dir_settings(&temp)),
        1,
    );
    let path = temp.write("catalog.toml", catalog.as_bytes());

    let config = crate::config::Config::load(&path).unwrap();

    assert_eq!(config.settings.prompt_cache_dir, temp.join("prompt-cache"));
    assert_eq!(
        config.settings.prompt_cache_stage_dir,
        temp.join("cache-staging")
    );
}

#[cfg(unix)]
#[test]
fn ready_script_logs_each_launch_and_lets_the_startup_finish() {
    // a space and an apostrophe in the path: the log path must be quoted in the script
    let temp = TempDir::new("ready script's dir");
    let log = temp.join("fake.log");

    let config = backend::config_with_fake_server(&temp, &backend::ready_script(&log));
    let mut supervisor = crate::supervisor::Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    wait_for_file_contains(&log, "fake ");
    wait_until("the startup to be ready", PATIENCE, || {
        supervisor.startup_is_ready()
    });
    supervisor.shutdown();

    let launches = fs::read_to_string(&log).unwrap();
    assert!(launches.starts_with("fake "), "{launches}");
    assert!(launches.contains("--port 0"), "{launches}");
}

#[cfg(unix)]
#[test]
fn write_fake_server_makes_the_script_executable() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("write-fake-server");
    let path = temp.join("bin/server");

    backend::write_fake_server(&path, "#!/bin/sh\nexit 0\n");

    assert_eq!(fs::read_to_string(&path).unwrap(), "#!/bin/sh\nexit 0\n");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o111,
        0o111
    );
}

fn exchange(server: &LocalServer, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn a_path_is_a_toml_value_that_reads_back_whatever_it_holds() {
    for path in [
        r"C:\Users\someone\AppData\Local\Temp\desktop-preview-x\models",
        r"\\?\C:\data\u0041\new\tab",
        r#"/tmp/a "quoted" 'name'/models"#,
        "/tmp/plain/models",
    ] {
        let text = format!("model_dir = {}\n", toml_path(Path::new(path)));

        let table: toml::Table = text
            .parse()
            .unwrap_or_else(|error| panic!("{text:?} is not TOML: {error}"));

        assert_eq!(table["model_dir"].as_str(), Some(path), "{text:?}");
    }
}
