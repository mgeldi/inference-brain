//! WIN-261: an engine that refuses every conversation snapshot does not keep its model awake. The
//! sleep goes on as a cold one (the default `unsupported_backend = "unload"`), the refusal is
//! asked once and remembered, and the next request loads the model cold.

use super::*;

/// A fake engine whose `save` always answers 500, as the Strata build of WIN-261 did; every save
/// asked of it is one line `save` on the tape.
pub(super) const REFUSING_ENGINE: &str = r#"#!/usr/bin/env python3
import http.server,json,pathlib,sys
args=sys.argv[1:]
def option(name): return args[args.index(name)+1]
tape=pathlib.Path(TAPE)
def event(value):
    with tape.open('a') as f: f.write(value+'\n')
class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(self,*args): pass
    def reply(self,value,code=200):
        data=json.dumps(value).encode();self.send_response(code);self.send_header('Content-Length',str(len(data)));self.send_header('Connection','close');self.end_headers();self.wfile.write(data)
    def do_GET(self):
        if self.path=='/slots': self.reply([{'id':0,'is_processing':False}])
        elif self.path=='/health': self.reply({'status':'ok'})
        else: self.reply({})
    def do_POST(self):
        json.loads(self.rfile.read(int(self.headers.get('Content-Length',0))))
        if self.path.startswith('/slots/0?action=save'):
            event('save');self.reply({'error':{'message':'conversation snapshot: invalid K/V extent'}},500)
        elif self.path.startswith('/slots/0?action=restore'):
            event('restore');self.reply({'error':{'message':'no saved session'}},404)
        else:
            event('generate');self.reply({'choices':[]})
server=http.server.ThreadingHTTPServer(('127.0.0.1',int(option('--port'))),Handler)
event('launch');print('main: starting the main loop...',file=sys.stderr,flush=True);print('srv  update_slots: all slots are idle',file=sys.stderr,flush=True)
server.serve_forever()
"#;

pub(super) fn wait_loaded(owner: &Arc<Mutex<Supervisor>>) {
    wait_for_describing("the model to be ready behind the gateway", PATIENCE, || {
        let mut supervisor = owner.lock_recover();
        supervisor.refresh_hibernation_readiness();
        if supervisor.startup_is_ready()
            && supervisor.sleep.phase() == crate::hibernation::Phase::Loaded
        {
            Ok(())
        } else {
            Err(supervisor.status_value().to_string())
        }
    });
}

fn generate(port: u16) {
    let body = serde_json::json!({"messages":[{"role":"user","content":"A"}]}).to_string();
    let limits = crate::http_lite::Limits::new(Duration::from_secs(5), 1024 * 1024);
    crate::backend_http::post_json(
        Port::from(port),
        "/v1/chat/completions",
        body.as_bytes(),
        &limits,
    )
    .unwrap();
}

fn saves(tape: &Path) -> usize {
    fs::read_to_string(tape)
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == "save")
        .count()
}

#[test]
fn a_refused_snapshot_sleeps_cold_and_is_not_asked_again() {
    let temp = TempDir::new("snapshot-refusal");
    let disk = TempDir::new_in(&target_dir(), "snapshot-refusal-archive");
    let tape = temp.join("requests.log");
    let script = REFUSING_ENGINE.replace("TAPE", &format!("{:?}", tape.display().to_string()));
    let mut config = config_with_fake_server(&temp, &script);
    let public = crate::test_ports::reserve_gateway_port_claimed(true);
    config.settings.default_port = Port::from(public);
    config.settings.prompt_cache_dir = disk.path().to_path_buf();
    config.settings.prompt_cache_writeback = false;
    config.settings.prompt_cache_timeout_ms = 2_000;
    for model in &mut config.models {
        if model.key == FALLBACK_MODEL_KEY {
            model.args.retain(|arg| arg != "--parallel" && arg != "-np");
            model.args.extend(["--parallel".into(), "1".into()]);
        }
    }
    let clock = Arc::new(Mutex::new(Duration::ZERO));
    let reader = clock.clone();
    let policy = crate::hibernation_policy::HibernationPolicy {
        enabled: true,
        idle_minutes: 1,
        ..Default::default()
    };
    let mut supervisor = Supervisor::new(config, None);
    supervisor.lease.set_blind_wait_for_test(Duration::ZERO);
    supervisor.fake().on_release_sample(|_| None);
    supervisor.fake().on_free_mib(|| Ok(Mib::from(u64::MAX)));
    supervisor
        .sleep
        .set_admission_for_test(crate::hibernation::Hibernation::with_clock(
            policy.clone(),
            Arc::new(move || *reader.lock_recover()),
        ));
    let owner = Arc::new(Mutex::new(supervisor));
    let admission = owner.lock_recover().sleep.admission();
    let events = owner.lock_recover().event_log();
    let gateway =
        crate::inference_gateway::GatewayPorts::new(&owner, events, admission.clone()).unwrap();
    owner
        .lock_recover()
        .configure_gateway(gateway, &policy, temp.join("preferences.json"))
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    wait_loaded(&owner);
    assert_eq!(
        admission.target().unwrap().restore_mode,
        crate::hibernation::RestoreMode::NativeCache
    );
    generate(public);
    wait_until("no admitted request", PATIENCE, || {
        admission.admitted_requests() == 0
    });

    *clock.lock_recover() = Duration::from_secs(60);
    owner.lock_recover().maintain_hibernation();
    assert_eq!(saves(&tape), 1, "the engine is asked once");
    assert_eq!(
        admission.phase(),
        crate::hibernation::Phase::Sleeping,
        "the refusal does not keep the model awake"
    );
    assert!(owner.lock_recover().primary.child.is_none());
    assert_eq!(
        admission.target().unwrap().restore_mode,
        crate::hibernation::RestoreMode::ColdReload
    );
    assert!(
        owner
            .lock_recover()
            .events_json()
            .contains("the engine refused to save the conversation")
    );

    // The next request loads the model cold; the next sleep asks the engine nothing.
    generate(public);
    wait_loaded(&owner);
    assert_eq!(
        admission.target().unwrap().restore_mode,
        crate::hibernation::RestoreMode::ColdReload,
        "a launch of the same command is not asked again"
    );
    wait_until("no admitted request", PATIENCE, || {
        admission.admitted_requests() == 0
    });
    *clock.lock_recover() = Duration::from_secs(180);
    owner.lock_recover().maintain_hibernation();
    assert_eq!(admission.phase(), crate::hibernation::Phase::Sleeping);
    assert_eq!(saves(&tape), 1, "{}", fs::read_to_string(&tape).unwrap());
    owner.lock_recover().shutdown();
}
