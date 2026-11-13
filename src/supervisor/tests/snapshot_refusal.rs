//! An engine that refuses every conversation snapshot does not keep its model awake. The
//! sleep goes on as a cold one (the default `unsupported_backend = "unload"`), the refusal is
//! asked once and remembered, and the next request loads the model cold. A save the engine
//! answered but this side could not keep sleeps cold too, is asked again at the next launch, and
//! never turns a request into a refusal.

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
    ask(port, "A");
}

/// One chat request of the conversation that starts with `content`; the status it got.
fn ask(port: u16, content: &str) -> u16 {
    let body = serde_json::json!({"messages":[{"role":"user","content":content}]}).to_string();
    let limits = crate::http_lite::Limits::new(Duration::from_secs(5), 1024 * 1024);
    crate::backend_http::post_json(
        Port::from(port),
        "/v1/chat/completions",
        body.as_bytes(),
        &limits,
    )
    .unwrap()
    .status
}

fn saves(tape: &Path) -> usize {
    fs::read_to_string(tape)
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == "save")
        .count()
}

/// `REFUSING_ENGINE` writing to `tape`.
fn refusing_engine(tape: &Path) -> String {
    REFUSING_ENGINE.replace("TAPE", &format!("{:?}", tape.display().to_string()))
}

/// The fake engine of `REFUSING_ENGINE`, but its `save` answers that it saved and writes
/// nothing: the export this side then reads is empty, a save it cannot keep (as the Windows
/// flush that failed with os error 5 was).
fn unkeepable_save_engine(tape: &Path) -> String {
    refusing_engine(tape).replace(
        "event('save');self.reply({'error':{'message':'conversation snapshot: invalid K/V extent'}},500)",
        "event('save');self.reply({'n_saved':1})",
    )
}

/// A one-slot fallback behind the gateway with sleep on after one idle minute, on the engine
/// `script` builds for its tape, loaded and ready. The clock is the gate's.
struct Rig {
    _temp: TempDir,
    _disk: TempDir,
    tape: PathBuf,
    owner: Arc<Mutex<Supervisor>>,
    admission: crate::hibernation::Hibernation,
    clock: Arc<Mutex<Duration>>,
    public: u16,
}

impl Rig {
    fn new(name: &str, script: fn(&Path) -> String) -> Self {
        let temp = TempDir::new(name);
        let disk = TempDir::new_in(&target_dir(), &format!("{name}-archive"));
        let tape = temp.join("requests.log");
        let mut config = config_with_fake_server(&temp, &script(&tape));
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
        Rig {
            _temp: temp,
            _disk: disk,
            tape,
            owner,
            admission,
            clock,
            public,
        }
    }

    fn quiet(&self) {
        wait_until("no admitted request", PATIENCE, || {
            self.admission.admitted_requests() == 0
        });
    }

    /// The gate's clock at `secs`, then one maintenance tick.
    fn idle_until(&self, secs: u64) {
        *self.clock.lock_recover() = Duration::from_secs(secs);
        self.owner.lock_recover().maintain_hibernation();
    }

    fn saves(&self) -> usize {
        saves(&self.tape)
    }

    fn events(&self) -> String {
        self.owner.lock_recover().events_json()
    }
}

#[test]
fn a_refused_snapshot_sleeps_cold_and_is_not_asked_again() {
    let rig = Rig::new("snapshot-refusal", refusing_engine);
    let admission = &rig.admission;
    generate(rig.public);
    rig.quiet();

    rig.idle_until(60);
    assert_eq!(rig.saves(), 1, "the engine is asked once");
    assert_eq!(
        admission.phase(),
        crate::hibernation::Phase::Sleeping,
        "the refusal does not keep the model awake"
    );
    assert!(rig.owner.lock_recover().primary.child.is_none());
    assert_eq!(
        admission.target().unwrap().restore_mode,
        crate::hibernation::RestoreMode::ColdReload
    );
    assert!(
        rig.events()
            .contains("the engine refused to save the conversation")
    );

    // The next request loads the model cold; the next sleep asks the engine nothing.
    generate(rig.public);
    wait_loaded(&rig.owner);
    assert_eq!(
        admission.target().unwrap().restore_mode,
        crate::hibernation::RestoreMode::ColdReload,
        "a launch of the same command is not asked again"
    );
    rig.quiet();
    rig.idle_until(180);
    assert_eq!(admission.phase(), crate::hibernation::Phase::Sleeping);
    assert_eq!(rig.saves(), 1, "{}", fs::read_to_string(&rig.tape).unwrap());
    rig.owner.lock_recover().shutdown();
}

/// A sleep whose save this side could not keep (Windows once refused to flush the export) does
/// not keep the model loaded and blocked: it sleeps cold, the request after it is answered, and
/// the next launch is asked to save again, because the failure was not the engine's.
#[test]
fn a_save_this_side_cannot_keep_sleeps_cold_and_asks_again_next_launch() {
    let rig = Rig::new("unkeepable-save-sleep", unkeepable_save_engine);
    let admission = &rig.admission;
    assert_eq!(ask(rig.public, "A"), 200);
    rig.quiet();

    rig.idle_until(60);
    assert_eq!(rig.saves(), 1);
    assert_eq!(
        admission.phase(),
        crate::hibernation::Phase::Sleeping,
        "{}",
        rig.events()
    );
    assert_eq!(admission.blocked_reason(), None);
    assert!(rig.events().contains("the conversation could not be saved"));

    assert_eq!(ask(rig.public, "A"), 200, "the next request wakes it");
    wait_loaded(&rig.owner);
    assert_eq!(
        admission.target().unwrap().restore_mode,
        crate::hibernation::RestoreMode::NativeCache,
        "a failure of this side is not remembered as the engine's"
    );
    rig.quiet();
    rig.idle_until(180);
    assert_eq!(admission.phase(), crate::hibernation::Phase::Sleeping);
    assert_eq!(rig.saves(), 2, "{}", fs::read_to_string(&rig.tape).unwrap());
    rig.owner.lock_recover().shutdown();
}

/// A conversation change whose save of the conversation it replaces fails is served, not
/// refused: before, every request of the model answered 409 with the text of the failed save.
#[test]
fn a_conversation_change_whose_save_fails_is_served_not_refused() {
    let rig = Rig::new("unkeepable-save-request", unkeepable_save_engine);
    assert_eq!(ask(rig.public, "A"), 200);
    rig.quiet();

    assert_eq!(ask(rig.public, "B"), 200, "{}", rig.events());
    rig.quiet();
    assert_eq!(ask(rig.public, "C"), 200);

    assert!(rig.saves() >= 1);
    assert!(rig.events().contains("the request is served without it"));
    assert_eq!(rig.admission.phase(), crate::hibernation::Phase::Loaded);
    rig.owner.lock_recover().shutdown();
}
