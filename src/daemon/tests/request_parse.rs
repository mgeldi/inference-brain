//! The daemon reads each request through `http_lite`: line, headers and the whole body.
use super::{ControlState, post_to_context_probe};
use crate::context_probe::ContextProbeManager;
use crate::gpu::GpuCollector;
use crate::supervisor::Supervisor;
use crate::telemetry::RequestHistory;
use crate::testkit::TempDir;
use crate::testkit::backend::{config_with_fake_server, ready_script};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn a_body_with_a_blank_line_inside_it_reaches_its_route_whole() {
    let temp = TempDir::new("daemon");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let requests = Arc::new(Mutex::new(RequestHistory::new(8)));
    let gpu = Arc::new(GpuCollector::new());
    let context_probe = Arc::new(ContextProbeManager::new_with_timeouts(
        temp.join("benchmark-results"),
        Duration::from_millis(50),
        Duration::from_millis(50),
    ));
    // Valid JSON whose whitespace holds a blank line: cut at it, the route would see
    // `{"model":"moe-test",` and refuse it.
    let body = "{\"model\":\"moe-test\",\r\n\r\n\"preset\":\"balanced\"}";
    let response = post_to_context_probe(
        ControlState {
            supervisor,
            requests,
            gpu,
            context_probe,
        },
        "/context-probe/estimate",
        body,
    );
    assert!(response.contains("HTTP/1.1 200 OK"), "{response}");
    assert!(response.contains(r#""model":"moe-test""#), "{response}");
}
