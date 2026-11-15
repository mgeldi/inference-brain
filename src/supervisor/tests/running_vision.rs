//! The `vision` word of the model that runs is the word of the launch that runs. A request's
//! arguments, a preset or a runtime mode can add the picture reader to a launch that its row's
//! default does not have, and a catalog edit that has not been restarted into can leave the row
//! with a reader the running launch never loaded: the list, the routing view and the public port's
//! refusal follow the launch, over the daemon's own gateway and a fake backend.

use super::*;
use crate::hibernation::Hibernation;
use crate::hibernation_policy::HibernationPolicy;
use crate::inference_gateway::GatewayPorts;
use crate::launch::LaunchRequest;
use crate::sync::LockExt;
use crate::telemetry::EventKind;
use crate::units::Port;
use serde_json::{Value, json};
use std::io::Read;
use std::net::TcpStream;

/// The model the catalog row of which has no reader and a launch can be given one, and the model
/// whose row has one.
const PLAIN: &str = "dense-test";
const READING: &str = "vision-test";

/// A daemon over the supervisor fixture whose gateway listens on `public`, after `edit` changed
/// the catalog. Nothing runs yet.
fn daemon(
    temp: &TempDir,
    log: &Path,
    edit: impl FnOnce(&mut crate::config::Config),
) -> (Arc<Mutex<Supervisor>>, Arc<GatewayPorts>, Hibernation, Port) {
    let mut config = config_with_fake_server(temp, &ready_script(log));
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    edit(&mut config);
    let owner = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let admission = owner.lock_recover().sleep.admission();
    let events = owner.lock_recover().event_log();
    let gateway = GatewayPorts::new(&owner, events, admission.clone()).unwrap();
    owner
        .lock_recover()
        .configure_gateway(
            gateway.clone(),
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    (owner, gateway, admission, public)
}

/// Starts `key` as a routed switch would, under the request arguments `extra`, and waits for the
/// fake backend to be up and the gate to say so.
fn run(
    owner: &Arc<Mutex<Supervisor>>,
    admission: &Hibernation,
    log: &Path,
    key: &str,
    extra: &[&str],
) {
    let (preset, public) = {
        let daemon = owner.lock_recover();
        (
            daemon.config.settings.default_preset.clone(),
            daemon.config.settings.default_port,
        )
    };
    owner
        .lock_recover()
        .switch(
            LaunchRequest {
                model: key.to_owned(),
                preset,
                port: Some(public),
                extra_args: extra.iter().map(ToString::to_string).collect(),
            },
            EventKind::Switched,
        )
        .unwrap();
    wait_for_file_contains(log, "fake");
    admission.mark_ready();
}

/// The `vision` of the row of `key` in each of the three places it is stated: the daemon's own
/// model list, the routing view, and the public row the port serves.
fn words(owner: &Arc<Mutex<Supervisor>>, gateway: &GatewayPorts, key: &str) -> [Value; 3] {
    let listed: Value = serde_json::from_str(&owner.lock_recover().models_json()).unwrap();
    let list = listed["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == key)
        .unwrap_or_else(|| panic!("the daemon lists {key}"))["vision"]
        .clone();
    let view = gateway.routing_view();
    let model = view.row(key).expect("the view names the model");
    [
        list,
        json!(model.vision),
        json!(model.public(view.created).vision),
    ]
}

/// A chat request that carries an image, sent to the public port, and the whole answer.
fn send_image(public: Port, model: &str) -> String {
    let body = format!(
        r#"{{"model":"{model}","messages":[{{"role":"user","content":[{{"type":"image_url","image_url":{{"url":"data:,"}}}}]}}]}}"#
    );
    let mut stream = TcpStream::connect(("127.0.0.1", public.get())).unwrap();
    write!(
        stream,
        "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

/// The request arguments add the reader the row does not have: the launch reads images, the list
/// and the view say so, and the gateway sends the image on (it reaches a backend that is not
/// listening, which is a 502 and never the gateway's own 400).
#[test]
fn a_running_launch_that_adds_the_reader_reads_images_whatever_its_row_says() {
    let temp = TempDir::new("supervisor-running-vision");
    let log = temp.join("fake.log");
    let (owner, gateway, admission, public) = daemon(&temp, &log, |_| {});
    assert_eq!(
        words(&owner, &gateway, PLAIN),
        [json!(false), json!(false), json!(false)],
        "the row's default launch has no reader"
    );

    let reader = temp.join("models/vision/mmproj.gguf").display().to_string();
    run(&owner, &admission, &log, PLAIN, &["--mmproj", &reader]);

    assert_eq!(
        words(&owner, &gateway, PLAIN),
        [json!(true), json!(true), json!(true)],
        "the launch that runs loads a reader"
    );
    assert_eq!(
        words(&owner, &gateway, "moe-test")[1],
        json!(false),
        "a model that does not run keeps the word of its default launch"
    );
    let answer = send_image(public, PLAIN);
    assert!(
        answer.starts_with("HTTP/1.1 502 ") && !answer.contains("vision_unavailable"),
        "the image is forwarded, not refused: {answer}"
    );
    owner.lock_recover().shutdown();
}

/// The row gained its reader by an edit and the model runs on, as it was started: the launch loads
/// none, the word says so, and the gateway refuses the image before the engine does.
#[test]
fn a_running_launch_without_the_reader_its_row_has_since_gained_is_refused() {
    let temp = TempDir::new("supervisor-running-vision");
    let log = temp.join("fake.log");
    let (owner, gateway, admission, public) = daemon(&temp, &log, |config| {
        config
            .models
            .iter_mut()
            .find(|model| model.key == READING)
            .expect("the fixture has the model")
            .mmproj = None;
    });
    run(&owner, &admission, &log, READING, &[]);
    assert_eq!(words(&owner, &gateway, READING)[1], json!(false));

    let mut edited = config_with_fake_server(&temp, &ready_script(&log));
    edited.settings.default_port = public;
    owner.lock_recover().replace_config(edited).unwrap();

    assert_eq!(
        words(&owner, &gateway, READING),
        [json!(false), json!(false), json!(false)],
        "the catalog now names a reader, the launch that runs does not load it"
    );
    assert_eq!(
        words(&owner, &gateway, "cached-vision-test")[1],
        json!(true),
        "a model that does not run states what its default launch would load"
    );
    let answer = send_image(public, READING);
    assert!(answer.starts_with("HTTP/1.1 400 "), "{answer}");
    assert!(
        answer.contains("\"code\":\"vision_unavailable\""),
        "{answer}"
    );
    assert!(
        answer.contains(&format!("{READING} runs with images off")),
        "{answer}"
    );
    owner.lock_recover().shutdown();
}
