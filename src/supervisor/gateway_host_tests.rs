//! The supervisor's gateway-host tests, beside `gateway_host.rs`: the host calls the gateway's
//! flow makes on the lifecycle lock — the publish of a view, a context preparation, a fenced
//! switch, a wake — over a `Supervisor` whose gateway is configured and whose launches are bash
//! fakes. They moved to their own file because `gateway_host.rs` is on the do-not-grow list of
//! `AGENTS.md`: a fix to one of these tests must not change the size of the module under test.
//!
//! Every public port of these fixtures is the pool's **claimed pair**
//! (`test_ports::reserve_gateway_port_claimed(true)`): the number goes into the config of a
//! launch whose backend child binds the port derived from it, and the gateway binds the public
//! one, so both have to be settled at the draw. A port the kernel binds at the ask
//! (`testkit::Bound`) is the shape for a test that listens on the number itself.

use super::{Supervisor, SupervisorError};
use crate::backend_kind::BackendKind;
use crate::control_error::ControlError;
use crate::hibernation::{Hibernation, SwitchFence, SwitchReservation};
use crate::hibernation::{Phase, RememberedTarget};
use crate::hibernation_policy::HibernationPolicy;
use crate::host_config::with_user_config_home;
use crate::inference_gateway::{Allowance, GatewayPorts};
use crate::inference_gateway::{
    ContextRequest, GatewayError, GatewayHost, SwitchAnswer, SwitchTarget,
};
use crate::launch::LaunchCommand;
use crate::protocol::status::TransitionPhase;
use crate::supervisor::gateway_host::host_refusal;
use crate::sync::LockExt;
use crate::testkit::backend::{config_with_fake_server, isolate_cache_dirs, ready_script};
use crate::testkit::{LocalServer, PATIENCE};
use crate::testkit::{
    TempDir, http_ok, serve_once, target_dir, wait_for_describing, wait_for_file_contains,
    wait_until,
};
use crate::units::{Pid, Port};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The fixture catalog, with two roles on the default model and one on the NInfer row, two
/// extra aliases for the default model, an alias of the NInfer row that is not its key, a
/// row that sets `served_model_id` and whose first alias is not its key, and two rows tagged
/// with the catalog's pool token — one at four stated slots, one at one — so the ability has
/// every shape it is derived from: every name and every slot fact the view has to tell apart.
const CATALOG_WITH_ROLES: &str = concat!(
    include_str!("../../tests/fixtures/catalog.toml"),
    "\n[[models]]\nkey = \"served-test\"\nfile = \"served.gguf\"\nalias = \"first-alias, served-test\"\nserved_model_id = \"reported-served\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"auto\"\nbackend = \"ninfer\"\nbackend_kind = \"ninfer\"\nhint = \"Synthetic fixture\"\nargs = []\n\n[[models]]\nkey = \"pool-test\"\nfile = \"pool.gguf\"\nalias = \"pool-test\"\npurpose = \"test\"\ncontext = 8192\nquant = \"Q4\"\nkv = \"auto\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\npreferred_roles = [\"swarm\"]\nprompt_cache = false\nhint = \"Synthetic fixture\"\nargs = [\"--parallel\", \"4\"]\n\n[[models]]\nkey = \"pool-single-test\"\nfile = \"pool-single.gguf\"\nalias = \"pool-single-test\"\npurpose = \"test\"\ncontext = 8192\nquant = \"Q4\"\nkv = \"auto\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\npreferred_roles = [\"swarm\"]\nprompt_cache = false\nhint = \"Synthetic fixture\"\nargs = [\"--parallel\", \"1\"]\n\n[roles]\ncoder = { model = \"llama-test\" }\nauditor = { model = \"llama-test\" }\nfast = { model = \"ninfer-test\" }\n",
);
/// The same catalog with a second routable model, and `coder` moved to it: what a reload
/// installs.
const CATALOG_RELOADED: &str = concat!(
    include_str!("../../tests/fixtures/catalog.toml"),
    "\n[[models]]\nkey = \"second-test\"\nfile = \"second.gguf\"\nalias = \"second-test, second\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"auto\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"Synthetic fixture\"\nargs = []\n\n[roles]\ncoder = { model = \"second-test\" }\n",
);

/// The catalog with `llama-test` under three aliases and `ninfer-test` tagged as a worker
/// pool, as a parsed config ready to install.
fn catalog_with_roles() -> crate::config::Config {
    let catalog = CATALOG_WITH_ROLES
        .replace(
            "alias = \"llama-test\"",
            "alias = \"llama-test, llama, quick\"",
        )
        .replace(
            "key = \"ninfer-test\"",
            "key = \"ninfer-test\"\npreferred_roles = [\"swarm\"]\ncapabilities = [\"pool\"]",
        )
        .replace(
            "alias = \"ninfer-test\"",
            "alias = \"ninfer-alias, ninfer-test\"",
        );
    let mut config = crate::config::parse_config(&catalog).unwrap();
    config.settings.default_port =
        Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config
}
/// A gateway the daemon created and has not published to: its ports are bound, its view is
/// the empty one it starts with.
fn unpublished_gateway(
    config: crate::config::Config,
) -> (Arc<Mutex<Supervisor>>, Arc<GatewayPorts>, Hibernation) {
    let owner = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let admission = owner.lock_recover().sleep.admission();
    let events = owner.lock_recover().event_log();
    let gateway = GatewayPorts::new(&owner, events, admission.clone()).unwrap();
    (owner, gateway, admission)
}
/// The same gateway, with the daemon's first publish behind it.
fn published_gateway(
    temp: &TempDir,
    config: crate::config::Config,
) -> (Arc<Mutex<Supervisor>>, Arc<GatewayPorts>, Hibernation) {
    let (owner, gateway, admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            gateway.clone(),
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    (owner, gateway, admission)
}

/// A supervisor with the gateway configured, so that it prepares contexts for real.
fn configured_supervisor(temp: &TempDir) -> (Arc<Mutex<Supervisor>>, Hibernation) {
    let mut config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    config.settings.default_port =
        Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    let owner = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let admission = owner.lock_recover().sleep.admission();
    let events = owner.lock_recover().event_log();
    let gateway = GatewayPorts::new(&owner, events, admission.clone()).unwrap();
    owner
        .lock_recover()
        .configure_gateway(
            gateway,
            &crate::hibernation_policy::HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    (owner, admission)
}
fn request(admission: &Hibernation, epoch: u64) -> ContextRequest {
    ContextRequest {
        path: "/completion".into(),
        conversation_id: None,
        body: br#"{"prompt":"hi"}"#.as_slice().into(),
        epoch,
        admission: admission.clone(),
        // The host-side tests have no gateway behind their request: the tree this one is
        // parsed into is charged to a budget that measures this request alone.
        allowance: Allowance::unbacked(),
    }
}

/// The native cache of a launch that prepares conversations: a llama.cpp row with one slot,
/// exporting into `dir`, whose slot is proven idle on the port the test answers. The same
/// shape `Supervisor::adopt_prompt_cache` keeps after a start.
fn conversation_launch(dir: &Path, port: u16) -> crate::prompt_cache::CacheLaunch {
    crate::prompt_cache::prepare_conversations(
        crate::config::PromptCacheSettings {
            enabled: true,
            dir: dir.into(),
            timeout: Duration::from_secs(2),
            max_entries: 1,
            max_bytes: 64 * 1024,
        },
        &crate::testkit::plan_of(&LaunchCommand {
            program: "/missing/native".into(),
            args: vec![
                "--parallel".into(),
                "1".into(),
                "--slot-save-path".into(),
                dir.display().to_string(),
            ],
            env: vec![],
            model_key: "llama-test".into(),
            port: Port::from(port),
            backend: BackendKind::LlamaCpp,
            backend_label: "fixture".into(),
        }),
    )
}

/// A supervisor that **will** build the tree of a request it is asked to prepare: the gateway
/// is configured, the hibernation policy is on, the launch's export is prepared, the archive
/// accounts for the directory the native cache exports into, and that cache is
/// conversation-supported with its slot proven idle on `slots`. Every launch and caching fact
/// of `conversation_launch_for_request` says "prepare" on this host, so its parse runs for
/// real (I-3). `archive` is on disk, as the archive insists.
fn preparing_host(
    temp: &TempDir,
    archive: &Path,
    slots: &LocalServer,
) -> (Arc<Mutex<Supervisor>>, Hibernation) {
    let mut config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    config.settings.default_port =
        Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.prompt_cache_dir = archive.to_path_buf();
    config.settings.prompt_cache_writeback = false;
    let owner = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let policy = HibernationPolicy {
        enabled: true,
        idle_minutes: 1,
        max_cache_bytes: 64 * 1024,
        ..HibernationPolicy::default()
    };
    let admission = owner.lock_recover().sleep.admission();
    let events = owner.lock_recover().event_log();
    let gateway = GatewayPorts::new(&owner, events, admission.clone()).unwrap();
    owner
        .lock_recover()
        .configure_gateway(gateway, &policy, temp.join("preferences.json"))
        .unwrap();
    let mut supervisor = owner.lock_recover();
    supervisor.set_current_prompt_cache_for_test(Some(conversation_launch(archive, slots.port)));
    supervisor.set_current_backend_for_test(Some(BackendKind::LlamaCpp));
    supervisor.set_current_port_for_test(Some(Port::from(slots.port)));
    // The launch exports its conversations into the accounted directory: the fact
    // `adopt_prompt_cache` sets at a start, and the last gate before a parse.
    supervisor.sleep.begin_launch(true);
    drop(supervisor);
    // The assertion that this host reaches the parse is in the tests: a preparation that
    // answers with no conversation has taken no room, and the ordering test below would see
    // none standing.
    (owner, admission)
}

/// The idle slot the host proves before it touches the archive: one slot, id 0, not processing.
fn idle_slots() -> LocalServer {
    serve_once(vec![http_ok(r#"[{"id":0,"is_processing":false}]"#)])
}

/// BC-13 and R-M3-53, at the real host that **will** build a tree: a body whose **counted**
/// peak the budget will not pay for is refused as a refusal. The call answers the gateway's
/// own 503 of a full body budget, and the lifecycle is left exactly as it was: no tree is
/// built, the archive is never asked, and the endpoint's activity is **not** declared unknown
/// — a capacity that is soon free must not flip the warm-hibernation rule. The refusal takes
/// nothing of the room it was asked for, and the launch admits nothing of a request that is
/// never forwarded (M-O2).
#[test]
fn a_request_whose_counted_peak_has_no_room_is_refused_by_the_host() {
    let temp = TempDir::new("supervisor-gateway");
    let disk = TempDir::new_in(&target_dir(), "gateway-host-tree");
    let slots = idle_slots();
    let (owner, admission) = preparing_host(&temp, disk.path(), &slots);
    let body = br#"{"messages":[{"role":"user","content":"a request of some bytes here"}]}"#;
    let allowance = Allowance::over(1_000, 1_000, None);
    let request = ContextRequest {
        path: "/completion".into(),
        conversation_id: None,
        body: body.as_slice().into(),
        epoch: admission.epoch(),
        admission: admission.clone(),
        allowance: allowance.clone(),
    };
    let counted = request.count().expect("the body is one JSON document");
    assert!(
        counted.peak() > 1_000 - body.len(),
        "the counted peak of {} body bytes is {}, past the 1 000 the budget holds",
        body.len(),
        counted.peak()
    );
    assert!(!admission.activity_is_unknown());

    let refused = owner.prepare_context(&request);

    assert!(
        matches!(refused, Err(GatewayError::BodyBufferFull)),
        "the body budget's own refusal, not a conflict: {refused:?}"
    );
    assert_eq!(refused.err().map(|error| error.status()), Some(503));
    assert_eq!(
        allowance.held(),
        0,
        "a refusal of the peak charges no part of it, and nothing of the body's own bytes"
    );
    assert!(
        !admission.activity_is_unknown(),
        "no `unknown_activity` is recorded for a request the budget refused"
    );
    assert!(
        owner
            .lock_recover()
            .sleep
            .conversation_cache()
            .is_some_and(|cache| cache.usage().contexts == 0),
        "the archive was never asked for a request the budget refused"
    );
}

/// R-M3-54 at the real host: the request the archive does **not** serve — the policy off,
/// which is the default, and no native cache to key — is charged as the body it is and asked
/// for no tree room. A budget that cannot hold the counted peak of a tree this host will not
/// build answers `Ok`, not the 503, and charges nothing.
#[test]
fn a_host_that_builds_no_tree_asks_for_no_room() {
    let temp = TempDir::new("supervisor-gateway");
    let (owner, admission) = configured_supervisor(&temp);
    let body = br#"{"messages":[{"role":"user","content":"a request of some bytes here"}]}"#;
    let base = ContextRequest {
        path: "/completion".into(),
        conversation_id: None,
        body: body.as_slice().into(),
        epoch: admission.epoch(),
        admission,
        allowance: Allowance::unbacked(),
    };
    let counted = base.count().expect("the body is one JSON document");
    // A budget roomier than the body and smaller than the body plus its counted peak: the
    // shape `a_request_whose_counted_peak_has_no_room_is_refused_by_the_host` refuses when a
    // tree is to be built.
    let allowance = Allowance::over(body.len() + counted.peak() - 1, usize::MAX, None);
    let request = ContextRequest {
        allowance: allowance.clone(),
        ..base
    };

    let prepared = owner
        .prepare_context(&request)
        .expect("no tree, no refusal: the request is served as one the archive does not serve");

    assert!(
        prepared.conversation().is_none(),
        "this supervisor has no native cache to prepare a conversation for"
    );
    assert_eq!(
        allowance.held(),
        0,
        "a preparation that builds no tree charges nothing beside the body"
    );
}

/// The ordering of BC-13, pinned at the real host's parse path (I-3): the room for the counted
/// peak is taken **before** a byte of the tree exists, the tree's part is given back **when the
/// parse returns** — while the archive is being asked, not after it — and the two parts of the
/// identity go to their own owners: the completion's rides the answer and leaves when the
/// answer does, the archive's rides the live context and leaves when that context is
/// discarded. The preparation is stood still at the archive step
/// (`testkit::park_the_archive`) so that the budget can be read **inside** the ordering, where
/// the mutations the re-review names are visible: a preparation that never handed the tree's
/// part to the parse, one that released it after the archive step, and one that handed the
/// completion's and the archive's parts out wrongly all fail here.
#[test]
fn the_counted_charge_leaves_with_the_preparation_that_took_it() {
    let temp = TempDir::new("supervisor-gateway");
    let disk = TempDir::new_in(&target_dir(), "gateway-host-order");
    let slots = idle_slots();
    let (owner, admission) = preparing_host(&temp, disk.path(), &slots);
    let body = br#"{"messages":[{"role":"user","content":"a request of some bytes here"}]}"#;
    let allowance = Allowance::over(1_000_000, 1_000_000, None);
    let request = ContextRequest {
        path: "/completion".into(),
        conversation_id: None,
        body: body.as_slice().into(),
        epoch: admission.epoch(),
        admission,
        allowance: allowance.clone(),
    };
    let counted = request.count().expect("the body is one JSON document");
    let (tree, completion, archive) = counted.parts();
    assert!(tree > 0 && completion > 0 && archive > 0);
    let release = crate::testkit::park_the_archive();
    let host = Arc::clone(&owner);
    let prepared = std::thread::spawn(move || host.prepare_context(&request));

    // The parse is over and the archive has not been asked yet: the tree's part is given back,
    // and only the two identity parts stand charged.
    wait_for_describing(
        "the tree's room to be handed back at the archive step",
        PATIENCE,
        || {
            let held = allowance.held();
            (held == completion + archive)
                .then_some(())
                .ok_or(format!("{held} held, {} expected", completion + archive))
        },
    );
    release
        .send(())
        .expect("the preparation is standing at the archive step");
    let prepared = prepared
        .join()
        .expect("the preparation ran")
        .expect("the room was there: the preparation answers");

    // The answer carries the completion's part, the live context carries the archive's.
    assert!(
        prepared.conversation().is_some(),
        "the host parsed this request into a conversation"
    );
    assert_eq!(
        allowance.held(),
        completion + archive,
        "the whole of the tree's part left with the tree"
    );
    drop(prepared);
    assert_eq!(
        allowance.held(),
        archive,
        "the completion's part left with the answer that rode it"
    );
    owner
        .lock_recover()
        .sleep
        .conversation_cache_mut()
        .expect("the archive the preparation wrote to")
        .discard_live();
    assert_eq!(
        allowance.held(),
        0,
        "the archive's part left with the live context it paid for"
    );
}

/// C-N1: a body the count rejects — a document with text behind its value — must not stand
/// up the tree the parse would build and then throw away. The host answers it as a body
/// the archive cannot parse: no room is asked for a tree, the parse is never run, the
/// archive captures its active context and the endpoint's activity is unknown. The
/// counting allocator's tally of the whole preparation, on a thread of its own, stays in
/// the tally of the unparseable path — measured beside it, on a fresh host, with a body
/// the archive cannot parse, whose parse fails at the first byte and never builds a tree:
/// a body charged nothing that still stands up its whole tree is the failure C-N1 rules
/// out.
#[test]
fn a_body_with_trailing_text_builds_no_tree() {
    // The control: a body the archive cannot parse. Its parse fails at the first byte
    // and no tree is ever built, so its tally is the tally of the unparseable path.
    let control_temp = TempDir::new("supervisor-gateway");
    let control_disk = TempDir::new_in(&target_dir(), "gateway-host-trailing-control");
    let control_slots = idle_slots();
    let (control_owner, control_admission) =
        preparing_host(&control_temp, control_disk.path(), &control_slots);
    let control_request = ContextRequest {
        path: "/completion".into(),
        conversation_id: None,
        body: br#"{x"#.as_slice().into(),
        epoch: control_admission.epoch(),
        admission: control_admission,
        allowance: Allowance::unbacked(),
    };
    let (_, control_peak) = crate::testkit::measured(move || {
        control_owner
            .prepare_context(&control_request)
            .expect("a body the archive cannot parse is answered, not refused")
    });

    let temp = TempDir::new("supervisor-gateway");
    let disk = TempDir::new_in(&target_dir(), "gateway-host-trailing");
    let slots = idle_slots();
    let (owner, admission) = preparing_host(&temp, disk.path(), &slots);
    // The document the count reads, and the one byte of text behind its value. The parse
    // of the body would stand up the document's whole tree before it fails on that byte,
    // so the count's rejection of the body is what keeps the tree from standing.
    let doc = format!(r#"{{"messages":[{}]}}"#, vec!["0"; 200_000].join(","));
    let request = ContextRequest {
        path: "/completion".into(),
        conversation_id: None,
        body: format!("{doc}x").into(),
        epoch: admission.epoch(),
        admission: admission.clone(),
        allowance: Allowance::unbacked(),
    };
    let (prepared, peak) = crate::testkit::measured(move || {
        owner
            .prepare_context(&request)
            .expect("a body the count rejects is answered, not refused")
    });

    assert!(
        prepared.conversation().is_none(),
        "answered as an unparseable body: no conversation was prepared for it"
    );
    assert!(
        admission.activity_is_unknown(),
        "the endpoint's activity is declared unknown, as for a body the archive cannot \
         parse"
    );
    assert!(
        peak <= control_peak * 8,
        "no tree-sized allocation: the preparation's tally ({} bytes) stays in the tally \
         of the unparseable path ({} bytes); a body charged nothing that still stands up \
         its whole tree is the failure C-N1 rules out",
        peak,
        control_peak
    );
}

#[test]
fn a_refusal_is_a_conflict_while_current_and_a_stale_request_is_unavailable() {
    let temp = TempDir::new("supervisor-gateway");
    let (owner, admission) = configured_supervisor(&temp);
    let before = request(&admission, 0);
    assert!(before.is_current());
    // Shutting down refuses every preparation, and moves the lifecycle to a new epoch.
    owner.lock_recover().request_shutdown();
    let current = request(&admission, 1);
    assert!(current.is_current() && !before.is_current());

    let refused = owner.prepare_context(&current).unwrap_err();
    assert!(matches!(refused, GatewayError::Conflict(_)), "{refused:?}");
    assert_eq!(refused.to_string(), "daemon is shutting down");
    assert_eq!(refused.status(), 409);
    // A request of the old generation never reaches the supervisor: the epoch is tested
    // under the lock, and the answer is not the supervisor's own refusal.
    let stale = owner.prepare_context(&before).unwrap_err();
    assert!(matches!(stale, GatewayError::StaleAuthority), "{stale:?}");
    assert_eq!(
        stale.to_string(),
        "lifecycle authority changed before context preparation"
    );
    assert_eq!(stale.status(), 503);
}

#[test]
fn a_context_nothing_was_prepared_for_is_empty() {
    let (owner, admission) = {
        let config =
            crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
        let owner = Arc::new(Mutex::new(Supervisor::new(config, None)));
        let admission = owner.lock_recover().sleep.admission();
        (owner, admission)
    };
    // Without a configured gateway the supervisor has no conversation state to prepare.
    let prepared = owner.prepare_context(&request(&admission, 0)).unwrap();
    assert!(prepared.conversation().is_none());
    owner.complete_context(0, &prepared);
}

#[test]
fn a_failed_wake_is_unavailable() {
    let temp = TempDir::new("supervisor-gateway");
    let (owner, admission) = configured_supervisor(&temp);
    owner.lock_recover().request_shutdown();
    let target = RememberedTarget {
        command: LaunchCommand {
            program: "/bin/false".into(),
            args: vec![],
            env: vec![],
            model_key: "fixture".into(),
            port: Port::from(1),
            backend: BackendKind::LlamaCpp,
            backend_label: "fixture".into(),
        },
        preset: "exact".into(),
        mode: None,
        public_port: Port::from(1),
        restore_mode: crate::hibernation::RestoreMode::ColdReload,
    };

    let error = owner
        .wake_hibernated(target, admission.epoch())
        .unwrap_err();

    assert!(matches!(error, GatewayError::Unavailable(_)), "{error:?}");
    assert_eq!(error.to_string(), "daemon is shutting down");
    assert_eq!(error.status(), 503);
}

#[test]
fn refreshing_readiness_never_waits_for_the_lifecycle_lock() {
    let config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    let owner = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let held = owner.lock_recover();
    let (done, finished) = std::sync::mpsc::channel();
    let caller = Arc::clone(&owner);
    let thread = std::thread::spawn(move || {
        caller.refresh_readiness();
        done.send(()).unwrap();
    });

    let outcome = finished.recv_timeout(Duration::from_secs(3));

    drop(held);
    thread.join().unwrap();
    outcome.expect("refresh_readiness returned while the lock was held");
}

/// The view the gateway's cache holds is the empty one until the daemon publishes the first:
/// the gateway names no model, and its view is of no launch, so a reader treats it as stale.
#[test]
fn the_view_is_empty_before_the_first_publish() {
    let temp = TempDir::new("supervisor-gateway");
    let config = catalog_with_roles();
    let models = config.models.len();
    let (owner, gateway, admission) = unpublished_gateway(config);

    let empty = gateway.routing_view();
    assert!(
        empty.is_empty(),
        "a gateway nobody published to names no model"
    );
    assert_eq!(empty.models.len(), 0);
    assert_eq!(
        empty.version,
        crate::protocol::routing::UNPUBLISHED,
        "the empty view has no version: nothing has been published"
    );
    assert!(
        !empty.is_current(admission.epoch()),
        "the empty view belongs to no launch"
    );
    assert_eq!(
        gateway.routing_view().models.len(),
        0,
        "the read is repeatable"
    );

    // Configuring the gateway is the daemon's first publish: every catalog model is named,
    // and none of them is loaded.
    owner
        .lock_recover()
        .configure_gateway(
            gateway.clone(),
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    let view = gateway.routing_view();
    assert!(!view.is_empty(), "the first publish names the catalog");
    assert!(view.version > 0, "a publish takes the next version");
    assert_eq!(view.models.len(), models);
    assert!(
        view.is_current(admission.epoch()),
        "the view is of this launch"
    );
    assert_eq!(view.default.as_deref(), Some("llama-test"));
    assert_eq!(view.serving, None, "nothing runs at a daemon's start");
    assert!(
        view.models.iter().all(|model| !model.loaded),
        "no model is loaded before the first launch"
    );
}

/// The view is the whole catalog knowledge the public port needs to answer a name: every
/// key, every alias, the id the server reports, and every role that resolves to the model.
#[test]
fn the_view_names_every_key_alias_and_role() {
    let temp = TempDir::new("supervisor-gateway");
    let config = catalog_with_roles();
    let models = config.models.len();
    let (_owner, gateway, _admission) = published_gateway(&temp, config);

    let view = gateway.routing_view();
    assert_eq!(
        view.models.len(),
        models,
        "every catalog model is a name a client can send"
    );
    let llama = view.row("llama-test").expect("the default model has a row");
    assert_eq!(llama.key, "llama-test");
    assert_eq!(llama.aliases, ["llama-test", "llama", "quick"]);
    assert_eq!(llama.served_model_id, "llama-test");
    assert_eq!(llama.role_names(), ["auditor", "coder"]);
    assert!(llama.is_default, "the catalog's default model is marked");
    assert_eq!(
        view.row("ninfer-test").expect("a row").role_names(),
        ["fast"],
        "a role stands only under the model it names"
    );
    assert_eq!(
        view.row("vllm-test").expect("a row").role_names(),
        Vec::<String>::new()
    );
    for (name, key) in [
        ("llama-test", "llama-test"),
        ("quick", "llama-test"),
        ("llama", "llama-test"),
        ("coder", "llama-test"),
        ("auditor", "llama-test"),
        ("ninfer-test", "ninfer-test"),
        ("fast", "ninfer-test"),
    ] {
        let found = view
            .resolve(name)
            .unwrap_or_else(|| panic!("`{name}` resolves"));
        assert_eq!(found.model.key, key, "`{name}` resolves to its model");
    }
    assert!(view.resolve("no-such-name").is_none(), "an unknown name");

    // The id a row is served under is the catalog's `served_model_id`, and the public row
    // carries it. A fixture whose first alias equals its key cannot tell that rule from the
    // first alias, and neither can it tell the first alias from the key, so `served-test`
    // names an id and a first alias that are its own, and `ninfer-test` a first alias that is
    // not its key.
    let served = view.row("served-test").expect("a row that sets an id");
    assert_eq!(served.aliases, ["first-alias", "served-test"]);
    assert_eq!(served.served_model_id, "reported-served");
    assert_eq!(served.public(view.created).id, "reported-served");
    assert_eq!(served.public(view.created).model_key, "served-test");
    assert_eq!(
        view.row("ninfer-test").expect("a row").served_model_id,
        "ninfer-alias",
        "a row with no id of its own is served under its first alias, not under its key"
    );

    // The tiers a name is read in: the exact key of a row first, then the aliases, then the id
    // a server reports it under, and last the role names, which the port routes to in the
    // mode the role asked for.
    for (name, key) in [
        ("served-test", "served-test"),
        ("first-alias", "served-test"),
        ("reported-served", "served-test"),
        ("ninfer-alias", "ninfer-test"),
        ("ninfer-test", "ninfer-test"),
        ("coder", "llama-test"),
    ] {
        let found = view
            .resolve(name)
            .unwrap_or_else(|| panic!("`{name}` resolves in tiers"));
        assert_eq!(found.model.key, key, "`{name}` resolves to its model");
    }
    assert_eq!(
        view.named("coder").map(|model| model.key.as_str()),
        None,
        "a role name is not in this list: `resolve` is the form that knows it, with the mode \
         the role asked for"
    );
    assert_eq!(
        view.named("quick").map(|model| model.key.as_str()),
        Some("llama-test"),
        "an alias is the second tier, and the port reads it"
    );

    // The public row is an allowlist: the keys a client has a use for, and no key that is not
    // one of them. `views` states the facts of a model and the row is **derived** from
    // them, so the six private keys of a catalog row have no field to be written into, and the
    // catalog's own words — its `traits` and `capabilities` lists — are not keys here either.
    let public = serde_json::to_value(llama.public(view.created)).unwrap();
    let mut keys: Vec<&str> = public
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "aliases",
            "context_length",
            "context_window",
            "created",
            "effective_slots",
            "engine",
            "id",
            "loaded",
            "meta",
            "model_key",
            "object",
            "owned_by",
            "parallel_slots",
            "roles",
            "slot_admission",
            "slot_context",
            "slot_policy",
            "vision",
            "worker_pool",
        ],
        "the row names the allowlist, and the allowlist is the row"
    );
    assert_eq!(public["id"], "llama-test");
    assert_eq!(public["model_key"], "llama-test");
    assert_eq!(public["object"], "model");
    assert_eq!(public["context_window"], 153_600);
    assert_eq!(
        public["context_length"], public["context_window"],
        "the context under the name OpenAI-compatible clients read"
    );
    assert_eq!(
        public["meta"]["n_ctx"], 153_600,
        "and the llama.cpp-style one"
    );
    assert_eq!(
        public["engine"], "llama-cpp",
        "the engine kind is the catalog entry's `backend_kind`"
    );
    assert_eq!(
        serde_json::to_value(view.row("ninfer-test").expect("a row").public(view.created)).unwrap()
            ["engine"],
        "ninfer"
    );
    assert_eq!(
        public["loaded"],
        serde_json::json!(false),
        "nothing runs in this fixture, so no row is loaded"
    );
    assert_eq!(
        public["created"],
        serde_json::json!(view.created),
        "the row carries the second the catalog it is built from was loaded (R-M3-27)"
    );
    assert_eq!(
        public["aliases"],
        serde_json::json!(["llama-test", "llama", "quick"]),
        "every alias of the row is in the public row"
    );
    assert_eq!(
        public["roles"],
        serde_json::json!(["auditor", "coder"]),
        "every role that resolves to the model is in the public row"
    );
    // The slot facts of the row, and the one ability they derive (R-10): the
    // catalog's pool token **and** the slots, never the slots alone.
    assert_eq!(
        public["worker_pool"],
        serde_json::json!(false),
        "this llama.cpp row names no `swarm` role, so the engine's default of four slots \
         claims no ability: the row is an ordinary model of one server (R-10)"
    );
    assert!(
        !view
            .row("ninfer-test")
            .expect("a row")
            .public(view.created)
            .worker_pool,
        "the catalog's `swarm` token marks nothing on its own: a row that carries it and runs \
         one slot of its engine claims no ability (R-10)"
    );
    for private in [
        "local_path",
        "file",
        "backend_program",
        "hint",
        "performance_history",
        "model_ref",
        "traits",
        "capabilities",
        // The catalog files the control socket names are no key of a public row.
        "catalog_path",
        "local_config_path",
        "user_catalog_path",
    ] {
        assert!(
            public.get(private).is_none(),
            "`{private}` is not a public key"
        );
    }
}

/// T-09D, the privacy half of the change: `GET /status` names the catalog the daemon runs on,
/// its machine overlay and its user catalog, and **nothing of that reaches the public port**.
/// The rows of a daemon whose three catalog files are real are the plain allowlist: no key of
/// the three, and no path in any value of any row.
#[test]
fn the_public_rows_carry_no_path_of_the_catalogs_the_daemon_runs_on() {
    let temp = TempDir::new("supervisor-gateway-catalog-path");
    let mut config = catalog_with_roles();
    config.local_config_path = Some(temp.join("inference-brain.local.toml"));
    config.user_catalog_path = Some(temp.join("config-home/inference-brain/catalog.toml"));
    let (_owner, gateway, _admission) = published_gateway(&temp, config);

    let view = gateway.routing_view();
    assert!(
        !view.models.is_empty(),
        "the publish names the catalog's rows"
    );
    for model in &view.models {
        let row = serde_json::to_value(model.public(view.created)).unwrap();
        let keys: Vec<&str> = row
            .as_object()
            .expect("a row is an object")
            .keys()
            .map(String::as_str)
            .collect();
        for path_key in ["catalog_path", "local_config_path", "user_catalog_path"] {
            assert!(
                !keys.contains(&path_key),
                "`{path_key}` is no key of a public row: {row}"
            );
        }
        assert!(
            !row.to_string().contains('/'),
            "a public row names no file, directory or program: {row}"
        );
    }
}

/// The row's `worker_pool` is the catalog's pool token **and** a
/// launch of at least two slots. The llama.cpp row that names no `-np` runs at the engine's
/// default of four slots and claims nothing; the tagged row whose launch states four is the
/// pool; a tagged row that states one slot is no pool, and neither is a tagged row the engine
/// runs at one.
#[test]
fn a_llama_row_that_states_no_slot_count_is_no_worker_pool() {
    let temp = TempDir::new("supervisor-gateway");
    let (_owner, gateway, _admission) = published_gateway(&temp, catalog_with_roles());
    let view = gateway.routing_view();
    let ability = |key: &str| {
        view.row(key)
            .unwrap_or_else(|| panic!("`{key}` has a row"))
            .public(view.created)
            .worker_pool
    };

    assert_eq!(
        view.row("llama-test").expect("a row").effective_slots,
        Some(4),
        "a launch that states no count carries the engine's default, and this row states none"
    );
    assert!(
        !ability("llama-test"),
        "an untagged llama.cpp row the engine runs at four slots is no worker pool: a harness \
         that selects pools by this key must not be pointed at an ordinary model (R-10)"
    );
    assert!(
        ability("pool-test"),
        "the token and four stated slots are the ability"
    );
    assert!(
        !ability("pool-single-test"),
        "the token and one stated slot are no pool: one slot is a single worker"
    );
    assert!(
        !ability("ninfer-test"),
        "a tagged row the engine runs at one slot claims nothing"
    );
}

/// The view carries the second the daemon **loaded the catalog** its rows are
/// built from, and every public row of that view carries the same number: it is a whole-seconds
/// integer, it is the same across publishes of one catalog — a client polling the list sees no
/// movement — and a catalog reload is the one thing that moves it.
#[test]
fn the_view_created_is_the_catalogs_load_second() {
    let temp = TempDir::new("supervisor-gateway");
    let load_at = crate::clock::unix_seconds();
    let (owner, gateway, _admission) = published_gateway(&temp, catalog_with_roles());
    let loaded_by = crate::clock::unix_seconds();

    let view = gateway.routing_view();
    assert!(
        (load_at..=loaded_by).contains(&view.created),
        "the catalog was loaded between {load_at} and {loaded_by}, and the view says {}",
        view.created
    );
    assert!(
        view.models
            .iter()
            .all(|model| model.public(view.created).created == view.created),
        "every row of the publish carries the view's second, and no number of its own"
    );
    let again = gateway.routing_view();
    assert_eq!(
        again.created, view.created,
        "a publish of the same catalog restates the same second: the list does not move \
         between requests"
    );

    // R-M3-27's second half, made able to fail (C2, fix5 M-N1). The read above is a clone of
    // the leaf cache, so the cache's number is one number by construction and pins nothing: a
    // build that stamped `unix_seconds()` on **every** `routing_view()` passed it too. What the
    // rule speaks of is the **publish**: the view a launch builds, twice, for one catalog. The
    // stamp is the supervisor's `catalog_loaded_at`, read when the catalog was loaded and by no
    // step afterwards — so plant a second no clock can read, publish twice, and the cache
    // carries the planted number both times.
    owner.lock_recover().catalog_loaded_at = 1_000;
    owner.lock_recover().publish_routing_view();
    let first_publish = gateway.routing_view();
    owner.lock_recover().publish_routing_view();
    let second_publish = gateway.routing_view();
    assert_eq!(
        first_publish.created, 1_000,
        "the publish restates the catalog's second, not the clock's"
    );
    assert_eq!(
        second_publish.created, first_publish.created,
        "two publishes of one catalog are one second: the stamp is the catalog's load, not a \
         reading of the wall clock at the publish"
    );
    assert!(
        second_publish.version > first_publish.version,
        "the second publish really is a newer view of the cache: {}",
        second_publish.version
    );

    let reload_at = crate::clock::unix_seconds();
    owner
        .lock_recover()
        .replace_config(catalog_with_roles())
        .unwrap();
    let reloaded_by = crate::clock::unix_seconds();
    let reloaded = gateway.routing_view();
    assert!(
        (reload_at..=reloaded_by).contains(&reloaded.created),
        "a catalog reload is what moves it: the reload ran between {reload_at} and \
         {reloaded_by}, and the view says {}",
        reloaded.created
    );
    assert!(
        reloaded.created >= view.created,
        "the stamp never runs backwards"
    );
}

/// A launch publishes the view of the state it installed: the slot facts of the plan that
/// runs, and not the ones the listing states for the same model, and the cache is of the
/// launch as it stands afterwards — current on arrival, with no refresh needed to serve.
#[test]
fn the_view_carries_the_slot_facts_of_the_running_launch() {
    use crate::launch::LaunchRequest;
    use crate::telemetry::EventKind;
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let mut config = config_with_fake_server(&temp, &ready_script(&log));
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let running = config
        .fallback_model()
        .expect("the fixture catalog names a fallback model")
        .key
        .clone();
    let preset = config.settings.default_preset.clone();
    for model in &mut config.models {
        if model.key == running {
            model.args.retain(|arg| arg != "--parallel" && arg != "-np");
            model.args.extend(["--parallel".into(), "4".into()]);
        }
    }
    let (owner, gateway, admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            gateway.clone(),
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();

    // The request says two slots; the catalog row says four. The listing reads the row, the
    // running launch reads the request, and the view reads the running launch.
    owner
        .lock_recover()
        .switch(
            LaunchRequest {
                model: running.clone(),
                preset,
                port: Some(public),
                extra_args: vec!["--parallel".into(), "2".into()],
            },
            EventKind::Switched,
        )
        .unwrap();
    wait_for_file_contains(&log, "fake");

    let view = gateway.routing_view();
    let model = view.row(&running).expect("the launched model has a row");
    let facts = owner
        .lock_recover()
        .primary
        .plan
        .as_ref()
        .expect("a running launch keeps its plan")
        .admission();
    assert_eq!(
        facts.effective_slots,
        Some(2),
        "the launch of this request runs two slots"
    );
    assert_eq!(
        model.effective_slots,
        Some(2),
        "the view carries the running plan, not the catalog row"
    );
    let listed: serde_json::Value =
        serde_json::from_str(&owner.lock_recover().models_json()).unwrap();
    let row = listed["models"]
        .as_array()
        .expect("the listing has rows")
        .iter()
        .find(|row| row["key"] == running.as_str())
        .expect("the launched model is listed");
    assert_eq!(
        row["effective_slots"], 4,
        "the listing states the catalog's four slots for the same model: the view of the \
         running launch is not a copy of the listing"
    );
    assert_eq!(model.pin, facts.pin);
    assert_eq!(
        model.slot_policy.as_deref(),
        facts.policy.map(|policy| policy.as_str()),
        "the policy of this launch, not of a preset"
    );
    assert!(model.loaded, "the model the launch installed is loaded");
    let public = model.public(view.created);
    assert!(
        public.loaded,
        "the public row of the model the launch installed says it is loaded"
    );
    assert_eq!(
        public.engine,
        model.engine.as_str(),
        "the engine kind of the row is the kind of the entry that runs"
    );
    assert!(
        view.models
            .iter()
            .filter(|other| other.key != running)
            .all(|other| !other.public(view.created).loaded),
        "and no other public row does"
    );
    assert_eq!(view.serving.as_deref(), Some(running.as_str()));
    assert!(
        view.models
            .iter()
            .filter(|other| other.key != running)
            .all(|other| !other.loaded),
        "one model runs at a time"
    );
    // The publish ran when the state was final: the gate's epoch, the primary and its plan are
    // all of the launch that runs, so the cache answers without a refresh.
    assert!(
        view.is_current(admission.epoch()),
        "a successful start leaves a cache that is current on arrival"
    );
    owner.lock_recover().shutdown();
}

/// A start that fails after the public side was bound publishes nothing: the view the port
/// reads is the state the daemon is in — the model that still runs, loaded — and not the one
/// the failed launch named.
#[test]
fn a_failed_launch_leaves_the_previous_view_current() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let mut config = config_with_fake_server(&temp, &ready_script(&log));
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    // The catalog requires the hold: without that, a hold that fails is a start without one.
    config.settings.performance_hold = crate::config::HoldPolicy::Required;
    let running = config
        .fallback_model()
        .expect("the fixture catalog names a fallback model")
        .key
        .clone();
    let (owner, gateway, admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            gateway.clone(),
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&log, "fake");

    let before = gateway.routing_view();
    assert_eq!(before.serving.as_deref(), Some(running.as_str()));
    assert!(before.is_current(admission.epoch()));

    // The step between the bind of the public side and the install of the launch refuses it:
    // the power-profile hold. The daemon did not change, and neither did the port's view.
    owner
        .lock_recover()
        .performance
        .set_host_performance_for_test(crate::host_performance::HostPerformance::test_provider(
            Box::new(FailingProfile),
        ));
    let error = owner.lock_recover().start_fallback().unwrap_err();
    assert!(
        error.to_string().contains("performance power profile"),
        "{error}"
    );

    let after = gateway.routing_view();
    assert_eq!(
        after.serving.as_deref(),
        Some(running.as_str()),
        "the view is the model that still runs, not the launch that failed"
    );
    assert!(
        after
            .models
            .iter()
            .any(|model| model.key == running && model.loaded),
        "and it is loaded"
    );
    assert_eq!(
        after.version, before.version,
        "a start that failed published nothing"
    );
    assert!(
        after.is_current(admission.epoch()),
        "the cache that stands is of the launch that stands"
    );
    owner.lock_recover().shutdown();
}

/// A power-profile provider that refuses the hold, which is the step between the bind of the
/// public side and the install of the launch.
#[derive(Debug)]
struct FailingProfile;

impl crate::host_performance::ProfileProvider for FailingProfile {
    fn hold(&mut self) -> Result<u32, crate::host_performance::ProviderError> {
        Err("test PPD failure".into())
    }
    fn release(&mut self, _: u32) {}
    fn state(&mut self) -> Result<(String, Vec<u32>), crate::host_performance::ProviderError> {
        Ok(("performance".to_owned(), Vec::new()))
    }
}

/// A model whose process exits, and stays stopped, moves the view off itself: the port stops
/// marking a dead launch loaded, and its version moves with the state.
#[test]
fn an_unexpected_exit_moves_the_view_off_the_dead_model() {
    use crate::supervisor::spawn_exit_watchdog;
    use crate::test_ports;
    use crate::testkit::{PATIENCE, wait_until};
    use std::time::Duration;
    let temp = TempDir::new("supervisor-gateway");
    // Ready at once, and gone a moment later: the watchdog finds an exit it did not cause.
    let mut config = config_with_fake_server(
        &temp,
        "#!/usr/bin/env bash\necho 'srv  update_slots: all slots are idle' >&2\nsleep 0.05\nexit 42\n",
    );
    let public = Port::from(test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let running = config
        .fallback_model()
        .expect("the fixture catalog names a fallback model")
        .key
        .clone();
    let (owner, gateway, admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            gateway.clone(),
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    let loaded = gateway.routing_view();
    assert_eq!(loaded.serving.as_deref(), Some(running.as_str()));
    let version = loaded.version;

    let _watchdog = spawn_exit_watchdog(Arc::clone(&owner), Duration::from_millis(10));
    wait_until("the view to leave the model that exited", PATIENCE, || {
        let view = gateway.routing_view();
        view.serving.is_none() && view.models.iter().all(|model| !model.loaded)
    });
    let after = gateway.routing_view();
    assert!(
        after.version > version,
        "the exit moved the view: {} against {}",
        after.version,
        version
    );
    // The cache is of the launch the gate names, and so is the view the host builds on a
    // refresh: the reader of a stale cache is answered with the state the daemon is in, which
    // names no loaded model.
    let from_the_host = owner.lock_recover().routing_view();
    assert!(
        from_the_host.is_current(admission.epoch()),
        "the view the host builds is stamped with the launch that runs"
    );
    assert_eq!(
        from_the_host.serving, after.serving,
        "and it says the same: the model that exited is not loaded"
    );
    assert!(
        from_the_host.version > after.version,
        "a read of the host is a publish, and it carries the next version"
    );
    owner.lock_recover().shutdown();
}

/// A child that exited and was reaped leaves its identity standing until the recovery clears
/// it, and in that window the view marks nothing loaded: `serving` and `loaded` are the
/// child's, not the name the last start left behind. The reap is a publish point, so the
/// gateway's own cache — the view the public port routes from, not only the host's rebuild —
/// says so the moment the child is gone: a recovery that is delayed by backoff, or refused
/// before it stops anything, leaves no port answering for a dead process.
#[test]
fn a_reaped_exit_leaves_the_view_with_nothing_loaded() {
    use crate::testkit::{PATIENCE, wait_until};
    let temp = TempDir::new("supervisor-gateway");
    // Ready at once, gone a moment later, and no watchdog: the reap is the test's to make.
    let mut config = config_with_fake_server(
        &temp,
        "#!/usr/bin/env bash\necho 'srv  update_slots: all slots are idle' >&2\nsleep 0.05\nexit 42\n",
    );
    config.settings.default_port =
        Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    let running = config
        .fallback_model()
        .expect("the fixture catalog names a fallback model")
        .key
        .clone();
    let (owner, gateway, _admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            Arc::clone(&gateway),
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    assert!(
        owner
            .lock_recover()
            .routing_view()
            .row(&running)
            .expect("a row")
            .loaded,
        "the launch that installed itself is the loaded model"
    );
    let published = gateway.routing_view();
    assert!(
        published.row(&running).is_some_and(|row| row.loaded),
        "and the gateway's cache names it loaded"
    );

    // The test's own read of `/status` reaps the child that exited, and the cache with it.
    wait_until("the reap to republish the cache", PATIENCE, || {
        let _ = owner.lock_recover().status_json();
        let cached = gateway.routing_view();
        cached.serving.is_none() && cached.models.iter().all(|model| !model.loaded)
    });
    assert!(
        owner.lock_recover().primary.model.is_some(),
        "the identity is the recovery's to clear, and no recovery ran here"
    );
    let cached = gateway.routing_view();
    assert!(
        cached.version > published.version,
        "the reap published the next version of the view: {} after {}",
        cached.version,
        published.version
    );
    assert_eq!(
        cached.serving, None,
        "the cache the public port routes from answers for no model"
    );
    assert!(
        cached.models.iter().all(|model| !model.loaded),
        "and no row of it claims to be loaded"
    );
    let view = owner.lock_recover().routing_view();
    assert_eq!(
        view.serving, None,
        "the dead model is not what the port answers for"
    );
    assert!(
        view.models.iter().all(|model| !model.loaded),
        "and no row claims to be loaded"
    );
    owner.lock_recover().shutdown();
}

/// Every publish of a view is a newer version of it, and every change of what the view
/// describes takes one: a catalog reload, a launch, a stop.
#[test]
fn every_publish_moves_the_view_version() {
    let temp = TempDir::new("supervisor-gateway");
    let (owner, gateway, _admission) = published_gateway(&temp, catalog_with_roles());
    let first = gateway.routing_view();
    assert!(first.version > 0, "a publish is never version 0");

    owner
        .lock_recover()
        .replace_config(catalog_with_roles())
        .unwrap();
    let reloaded = gateway.routing_view();
    assert!(
        reloaded.version > first.version,
        "a reload of the same catalog is a publish, and its version moves"
    );
    assert!(
        !gateway.publish_routing_view(Arc::clone(&first)),
        "the view of the state that is gone lands nowhere"
    );
    assert!(
        Arc::ptr_eq(&gateway.routing_view(), &reloaded),
        "the cache kept the newer version"
    );
    owner.lock_recover().shutdown();
}

/// A catalog reload moves the view the public port reads: the models, the roles and the
/// names that resolve, all of them, without a new launch.
#[test]
fn a_config_reload_moves_the_view() {
    let temp = TempDir::new("supervisor-gateway");
    let (owner, gateway, admission) = published_gateway(&temp, catalog_with_roles());
    let before = gateway.routing_view();
    assert!(
        before.row("second-test").is_none(),
        "the first catalog has no such model"
    );
    assert_eq!(
        before
            .resolve("coder")
            .map(|model| model.model.key.as_str()),
        Some("llama-test")
    );

    let mut reloaded =
        crate::config::parse_config(CATALOG_RELOADED).expect("the reloaded catalog parses");
    reloaded.settings.default_port = owner.lock_recover().config.settings.default_port;
    owner.lock_recover().replace_config(reloaded).unwrap();

    let after = gateway.routing_view();
    assert_ne!(
        Arc::as_ptr(&after),
        Arc::as_ptr(&before),
        "the reload published a new view"
    );
    assert!(
        after.version > before.version,
        "the reload is a newer version of the view, and a cache never takes the older one"
    );
    let second = after.row("second-test").expect("the new model has a row");
    assert_eq!(second.aliases, ["second-test", "second"]);
    assert_eq!(
        after
            .resolve("second")
            .map(|model| model.model.key.as_str()),
        Some("second-test"),
        "a new alias resolves at once"
    );
    assert_eq!(
        after.resolve("coder").map(|model| model.model.key.as_str()),
        Some("second-test"),
        "the role moved with the catalog that names it"
    );
    assert_eq!(
        after.resolve("auditor"),
        None,
        "a role the new catalog does not have is no name any more"
    );
    assert!(
        after.is_current(admission.epoch()),
        "a reload moves no launch, so the view stays of this one"
    );
}
// ---- the routed switch: `GatewayHost::switch_to` on the real lifecycle
//
// The fence is the gateway's: these tests take it on the gate with
// `admission.reserve_switch` and keep the reservation alive, as the flow's guard does, and
// then call the host — one attempt on a quiet fenced endpoint, with the cheap checks first
// (C-1). The host never hands the fence back: its `Drop` is the gateway's token.

/// More than any machine's VRAM and RAM together, as the preflight reads them.
const TIB: u64 = 1 << 40;

/// The daemon's gateway over a fake backend: a launch that runs, the public port a request
/// comes in on, the gate, and the two catalog keys a routed switch moves between.
fn live_host(
    temp: &TempDir,
    log: &Path,
) -> (Arc<Mutex<Supervisor>>, Port, Hibernation, String, String) {
    let mut config = config_with_fake_server(temp, &ready_script(log));
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let running = config
        .fallback_model()
        .expect("the fixture catalog names a fallback model")
        .key
        .clone();
    let other = config
        .models
        .iter()
        .map(|model| model.key.clone())
        .find(|key| *key != running)
        .expect("the fixture catalog has a second model");
    let (owner, gateway, admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            gateway,
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(log, "fake");
    // The log line is the fake's first act; the transition that launch owns settles only when
    // its readiness watcher reports, which is later. A test that asks the host for a switch at
    // the line can find the transition moving, and the host's answer in that state is
    // `Waiting`: that is the shape these tests showed on a loaded gate. The fixture's promise
    // is a host a switch starts from, so the helper waits for that state, not for the line.
    let transition = owner.lock_recover().transition.clone();
    wait_until("the first launch's transition to settle", PATIENCE, || {
        !transition.lock_recover().phase.is_moving()
    });
    // The readiness watcher is the gateway's `refresh_readiness`, which a test drives
    // directly: the launch is up, and the gate says so.
    admission.mark_ready();
    (owner, public, admission, running, other)
}

/// The launches the fake backend has recorded: one line each.
fn launches(log: &Path) -> usize {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("fake "))
        .count()
}

#[test]
fn an_unloaded_model_waits_for_a_fresh_inference_request() {
    let temp = TempDir::new("supervisor-gateway-unload");
    let log = temp.join("fake.log");
    let (owner, public, admission, running, _) = live_host(&temp, &log);
    let outcome = owner.lock_recover().unload_outcome().unwrap();

    assert_eq!(outcome.unloaded_model, Some(running.clone()));
    assert_eq!(admission.phase(), Phase::Sleeping);
    assert_eq!(launches(&log), 1);

    let stale = admission.admit(public).unwrap();
    let stale_target = stale.claim_wake().unwrap().unwrap();
    owner.lock_recover().unload_outcome().unwrap();
    assert!(matches!(
        owner.wake_hibernated(stale_target, stale.epoch()),
        Err(GatewayError::Admission(
            crate::hibernation::AdmissionError::AuthorityChangedWhileWaiting
        ))
    ));
    assert_eq!(admission.phase(), Phase::Sleeping);
    assert_eq!(launches(&log), 1);
    drop(stale);

    let request = admission.admit(public).unwrap();
    let target = request.claim_wake().unwrap().unwrap();
    assert_eq!(target.command.model_key, running);
    assert_eq!(
        target.restore_mode,
        crate::hibernation::RestoreMode::ColdReload
    );
    owner.wake_hibernated(target, request.epoch()).unwrap();
    wait_until("the fresh request's launch", PATIENCE, || {
        launches(&log) == 2
    });
}

/// The gate's fence for one routed switch, taken as the flow takes it and kept alive by the
/// caller: while this stands the endpoint admits nothing new.
fn take_fence(admission: &Hibernation, public: Port, model: &str) -> Box<SwitchReservation> {
    match admission.reserve_switch(public, model, None, Duration::ZERO) {
        SwitchFence::Fenced(reservation) => reservation,
        other => panic!("a quiet endpoint fences at once, not {other:?}"),
    }
}

/// One switch ask: the model the request named, on the port it came in, with the gateway's
/// bound for the lifecycle lock.
fn switch_target(public: Port, model_key: String, overridden: bool) -> SwitchTarget {
    SwitchTarget {
        public,
        model_key,
        mode: None,
        overridden,
        lock_budget: Duration::from_secs(30),
    }
}

/// One switch ask that carries a mode: what a request that named a **role** asks the host
/// for, the model the role names and the mode the role asks it to run in (R-7).
fn role_switch_target(public: Port, model_key: String, mode: &str) -> SwitchTarget {
    SwitchTarget {
        public,
        model_key,
        overridden: false,
        lock_budget: Duration::from_secs(30),
        mode: Some(mode.to_owned()),
    }
}

/// The last launch the fake backend recorded, as its own line.
fn last_launch(log: &Path) -> String {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .rfind(|line| line.starts_with("fake "))
        .unwrap_or_default()
        .to_owned()
}

/// A quiet endpoint, fenced by the flow: the host reads the credentials, runs the preflight
/// and starts the model the request named — once, answering `Switched`; the view then loads
/// it, and the launch log counts the two steps.
#[test]
fn the_fence_of_a_quiet_endpoint_switches_and_the_view_loads_the_second_model() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let (owner, public, admission, running, other) = live_host(&temp, &log);
    let _fence = take_fence(&admission, public, &other);

    let answer = owner.switch_to(&switch_target(public, other.clone(), false));

    assert_eq!(answer.unwrap(), SwitchAnswer::Switched);
    assert_eq!(admission.target().unwrap().command.model_key, other);
    // The switch installed the launch; its readiness is the gateway's poll to wait for, the
    // same `mark_ready` the daemon's watcher reaches. A request that triggered a switch is
    // admitted under this epoch and waits for exactly this step.
    assert_eq!(
        admission.phase(),
        Phase::Loading,
        "a switched launch comes up; it does not arrive loaded"
    );
    admission.mark_ready();
    let view = owner.lock_recover().routing_view();
    assert_eq!(view.serving.as_deref(), Some(other.as_str()));
    assert!(view.row(&other).expect("a row").loaded);
    assert!(
        !view.row(&running).expect("a row").loaded,
        "one model runs at a time"
    );
    assert_eq!(
        launches(&log),
        2,
        "the switch stopped the old launch and started the one the request named"
    );
    drop(_fence);
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "a fence the launch consumed opens nothing"
    );
    owner.lock_recover().shutdown();
}

/// A running stream keeps the fence in `Draining`: the host asked on it answers `Waiting`,
/// launches nothing, and touches no credential (C-1). When the endpoint is quiet, the next
/// attempt switches.
#[test]
fn a_running_permit_answers_waiting_and_launches_nothing() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let (owner, public, admission, _running, other) = live_host(&temp, &log);
    let mut permit = admission.admit(public).expect("the stream's ticket");
    permit
        .try_start()
        .expect("the endpoint is up")
        .expect("it runs");
    let fence = take_fence(&admission, public, &other);

    assert_eq!(
        owner
            .switch_to(&switch_target(public, other.clone(), false))
            .unwrap(),
        SwitchAnswer::Waiting,
        "the fence drains before it asks the host"
    );
    assert_eq!(launches(&log), 1, "a draining fence launches nothing");
    assert_eq!(
        admission.blocked_reason(),
        Some(crate::hibernation::BlockReason::Switching {
            model: other.clone()
        }),
        "and the fence stands for its model"
    );
    drop(fence);
    drop(permit);
    let fence = take_fence(&admission, public, &other);

    assert_eq!(
        owner
            .switch_to(&switch_target(public, other, false))
            .unwrap(),
        SwitchAnswer::Switched,
        "the same call, on a quiet fenced endpoint, switches"
    );
    assert_eq!(launches(&log), 2);
    drop(fence);
    owner.lock_recover().shutdown();
}

/// A GPU lease that lands while the switch drains is answered by the gate, before the
/// keyring: the fence is lost, the refusal is the lease's own 503, the credential is asked
/// for nothing, and no launch starts (R-5).
#[test]
fn a_leased_gate_refuses_the_switch_at_once_and_reads_no_credential() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let (owner, public, admission, _running, other) = live_host(&temp, &log);
    let source = crate::testkit::credentials::StandInSource::storing(&[("hf-token", "synthetic")]);
    owner.lock_recover().use_keyring(source.keyring());
    let fence = take_fence(&admission, public, &other);
    owner
        .lock_recover()
        .acquire_gpu_lease("training", Pid::from(std::process::id()), None)
        .expect("the lease takes the card");

    let error = owner
        .switch_to(&switch_target(public, other, false))
        .expect_err("a leased endpoint is no state to switch from");

    assert_eq!(error.status(), 503);
    assert_eq!(error.to_string(), "GPU lease is active");
    assert!(
        source.asked_for().is_empty(),
        "the lease is answered before the keyring: {:?}",
        source.asked_for()
    );
    assert_eq!(launches(&log), 1, "a refusal starts nothing");
    drop(fence);
    assert_eq!(
        admission.phase(),
        Phase::Leased,
        "the fence was handed back to the lease, and opens nothing"
    );
    owner.lock_recover().shutdown();
}

/// A lifecycle transition that is moving is not a state to start a switch from, exactly as
/// the control plane's worker treats it: the answer is `Waiting` and nothing launches. The
/// fence stays: admission is closed for its model, and the endpoint admits again
/// when the flow hands the fence back.
#[test]
fn a_moving_transition_answers_waiting_and_launches_nothing() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let (owner, public, admission, _running, other) = live_host(&temp, &log);
    let fence = take_fence(&admission, public, &other);
    let phase = TransitionPhase::Spawning;
    owner
        .lock_recover()
        .transition_handle()
        .lock_recover()
        .phase = phase;

    let answer = owner
        .switch_to(&switch_target(public, other, false))
        .expect("a moving transition is an answer, not a failure");

    assert_eq!(answer, SwitchAnswer::Waiting);
    assert_eq!(launches(&log), 1, "nothing started");
    assert_eq!(admission.phase(), Phase::Stopped, "the fence stands");
    assert!(
        admission.admit(public).is_err(),
        "a fenced endpoint admits no new request (BC-19)"
    );
    drop(fence);
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "and the handback reopens it"
    );
    assert!(admission.admit(public).is_ok());
    owner.lock_recover().shutdown();
}

/// The memory preflight of the gateway's switch is the control API's: the 409 carries the
/// sentence that names `ib switch --override`, nothing stopped, and the fence the flow took
/// stands until its guard hands it back. The same switch, with `overridden: true`, goes
/// ahead: the host honours the override — it is the gateway that ignores the client header
/// on the public port.
#[test]
fn the_preflight_block_surfaces_the_control_words_and_the_override_opens_the_same_switch() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let mut config = config_with_fake_server(&temp, &ready_script(&log));
    for model in &mut config.models {
        model
            .args
            .extend(["-ngl", "99", "-fit", "off"].map(String::from));
    }
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let running = config
        .fallback_model()
        .expect("the fixture catalog names a fallback model")
        .key
        .clone();
    let other = config
        .models
        .iter()
        .map(|model| model.key.clone())
        .find(|key| *key != running)
        .expect("the fixture catalog has a second model");
    let weights = config
        .settings
        .model_dir
        .join(config.model(&other).unwrap().file.clone());
    std::fs::File::create(weights)
        .and_then(|file| file.set_len(TIB))
        .expect("size the target's weights past any machine");
    let (owner, gateway, admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            gateway,
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&log, "fake");
    admission.mark_ready();
    {
        let guard = owner.lock_recover();
        guard.fake().on_memory_mib(|| {
            Ok(crate::platform::host::CardMemory {
                total: crate::units::Mib::from(10),
                free: crate::units::Mib::from(10),
            })
        });
        guard
            .fake()
            .on_release_sample(|_| Some((crate::units::Mib::from(0), crate::units::Mib::from(0))));
    }
    let fence = take_fence(&admission, public, &other);

    let error = owner
        .switch_to(&switch_target(public, other.clone(), false))
        .expect_err("the weights do not fit");
    assert_eq!(error.status(), 409);
    let words = error.to_string();
    assert!(words.contains("cannot fit"), "{words}");
    assert!(
        words.contains("ib switch --override"),
        "the client of the public port reads the control API's own sentence: {words}"
    );
    assert!(
        !words.contains('/'),
        "the preflight sentence names MiB and the override, no local path: {words}"
    );
    assert_eq!(
        launches(&log),
        1,
        "the preflight refused before anything stopped"
    );
    assert_eq!(
        admission.phase(),
        Phase::Stopped,
        "the host leaves the fence it was asked under to its owner"
    );
    drop(fence);
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "and the flow's guard hands it back to the model that was serving"
    );
    assert_eq!(admission.target().unwrap().command.model_key, running);
    assert!(admission.admit(public).is_ok(), "admission is open again");

    let fence = take_fence(&admission, public, &other);
    let overridden = switch_target(public, other.clone(), true);
    assert_eq!(
        owner.switch_to(&overridden).unwrap(),
        SwitchAnswer::Switched
    );
    assert_eq!(
        launches(&log),
        2,
        "the override is the control socket's decision, and the switch goes ahead"
    );
    assert_eq!(admission.target().unwrap().command.model_key, other);
    drop(fence);
    owner.lock_recover().shutdown();
}

/// A credential the switch's launch names and cannot read is the refusal: the fence the
/// flow took stands until its guard hands it back, the model that serves keeps serving,
/// and nothing is launched.
#[test]
fn a_credential_that_cannot_be_read_leaves_the_fence_untaken_and_the_model_serving() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let mut config = config_with_fake_server(&temp, &ready_script(&log));
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let running = config
        .fallback_model()
        .expect("the fixture catalog names a fallback model")
        .key
        .clone();
    let other = config
        .models
        .iter()
        .map(|model| model.key.clone())
        .find(|key| *key != running)
        .expect("the fixture catalog has a second model");
    for model in &mut config.models {
        if model.key == other {
            model.env = vec![("HF_TOKEN".into(), "@credential:hf-token".into())];
        }
    }
    let (owner, gateway, admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            gateway,
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&log, "fake");
    admission.mark_ready();
    let source = crate::testkit::credentials::StandInSource::storing(&[]);
    owner.lock_recover().use_keyring(source.keyring());
    let fence = take_fence(&admission, public, &other);

    let key = other.clone();
    let error = owner
        .switch_to(&switch_target(public, other, false))
        .expect_err("a credential the switch needs and cannot read is the refusal");

    assert_eq!(error.status(), 503);
    // N-m2: the refusal is the **pre-stop** class, said where the keyring is read. The
    // client's words are the host refusal's generic sentence and its code is
    // `model_unavailable` — unchanged from the `SwitchFailed` answer — while
    // the keyring's own sentence rides `detail()` to the event log. The switch flow reads
    // this variant as a refusal that stopped nothing, which is what gives its place back.
    assert!(
        matches!(error, GatewayError::CredentialRefused { .. }),
        "a credential the keyring would not give is refused before the lock and before any \
         stop: {error}"
    );
    assert_eq!(
        error.code(),
        crate::protocol::gateway::GatewayCode::ModelUnavailable,
        "and the word the client acts on does not move: {error}"
    );
    assert_eq!(
        error.to_string(),
        format!("this port could not start {key}; the daemon's log says why"),
        "the client hears the model it named and nothing of the keyring"
    );
    assert!(
        !error.to_string().contains("keyring"),
        "the keyring's sentence is in `detail()`, not on the wire: {error}"
    );
    assert!(
        error.detail().is_some(),
        "the keyring's sentence is there for the log"
    );
    assert_eq!(
        source.asked_for(),
        ["hf-token".to_owned()],
        "the credential was asked for, outside the lifecycle lock"
    );
    assert_eq!(launches(&log), 1, "and nothing was launched");
    drop(fence);
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the fence of the refused switch is handed back, and the old model serves"
    );
    assert_eq!(admission.target().unwrap().command.model_key, running);
    owner.lock_recover().shutdown();
}

/// C2 (fix8b M-3): the keyring is read **twice** on the switch's path — outside the lifecycle
/// lock (`read_credentials`), and again under it when the caller was handed
/// `Credentials::BeforeStop` (`start.rs::read_before_stop`, reached when the lifecycle is
/// reserved or the catalog generation moved). Both reads run before any stop. The first is
/// `CredentialRefused` and gives the attempt's place in the switch window back; the second went
/// through `SupervisorError::Credential`, which the flow classes as a launch that died after
/// the stop, and kept a place for a switch that stopped nothing. The two reads now answer in
/// the same class, and the client's words do not move. The place itself is pinned at the port
/// by the `CredentialRefused` leg of `switch_limit_tests`.
#[test]
fn the_under_lock_keyring_refusal_is_classed_as_a_switch_that_stopped_nothing() {
    let before_stop = host_refusal(
        ControlError::from(SupervisorError::CredentialBeforeStop(
            crate::credentials::CredentialError::EmptyValue,
        )),
        "alpha".to_owned(),
    );
    assert!(
        matches!(before_stop, GatewayError::CredentialRefused { .. }),
        "the under-lock read is the pre-stop class: {before_stop}"
    );
    assert_eq!(before_stop.status(), 503);
    assert_eq!(
        before_stop.code(),
        crate::protocol::gateway::GatewayCode::ModelUnavailable,
        "the word the client acts on is unchanged"
    );
    assert_eq!(
        before_stop.to_string(),
        "this port could not start alpha; the daemon's log says why",
        "and the client hears the model it named and nothing of the keyring"
    );
    assert!(
        !before_stop.to_string().contains("keyring"),
        "the keyring's sentence rides `detail()`, not the wire: {before_stop}"
    );
    assert!(before_stop.detail().is_some(), "the cause reaches the log");

    // The same keyring sentence of a read that runs at the **spawn** — after the stop, with the
    // endpoint moved — keeps its old class, and the window keeps that attempt's place.
    let after_stop = host_refusal(
        ControlError::from(SupervisorError::Credential(
            crate::credentials::CredentialError::EmptyValue,
        )),
        "alpha".to_owned(),
    );
    assert!(
        matches!(after_stop, GatewayError::SwitchFailed { .. }),
        "a credential the spawn read is a launch that moved the endpoint: {after_stop}"
    );
    assert_eq!(after_stop.to_string(), before_stop.to_string());
}

/// C-1, pinned at the host: a call that arrives **without** the gate's fence starts nothing
/// and reads nothing. A hundred calls on a model that names a credential: the keyring is
/// asked for nothing, no launch starts, and the machine is never measured — no `nvidia-smi`
/// group read, no free-memory read, no release sample. The cheap leaf checks answer first.
#[test]
fn a_host_asked_without_a_fence_starts_nothing_and_reads_no_credential() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let mut config = config_with_fake_server(&temp, &ready_script(&log));
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let running = config
        .fallback_model()
        .expect("the fixture catalog names a fallback model")
        .key
        .clone();
    let other = config
        .models
        .iter()
        .map(|model| model.key.clone())
        .find(|key| *key != running)
        .expect("the fixture catalog has a second model");
    for model in &mut config.models {
        if model.key == other {
            model.env = vec![("HF_TOKEN".into(), "@credential:hf-token".into())];
        }
    }
    let (owner, gateway, admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            gateway,
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&log, "fake");
    admission.mark_ready();
    let source = crate::testkit::credentials::StandInSource::storing(&[("hf-token", "synthetic")]);
    owner.lock_recover().use_keyring(source.keyring());
    // The start read the card for the baseline of the model's share; only what follows counts.
    let started = owner.lock_recover().fake().calls().len();

    for _ in 0..100 {
        assert_eq!(
            owner
                .switch_to(&switch_target(public, other.clone(), false))
                .unwrap(),
            SwitchAnswer::Waiting,
            "no fence, no start: the answer is ask-again"
        );
    }

    assert!(
        source.asked_for().is_empty(),
        "100 unasked-for calls read no credential: {:?}",
        source.asked_for()
    );
    assert_eq!(launches(&log), 1, "and start nothing");
    let measured = owner.lock_recover().fake().calls()[started..]
        .iter()
        .any(|call| {
            matches!(
                call,
                crate::supervisor::tests::fake_host::HostCall::MemoryMib
                    | crate::supervisor::tests::fake_host::HostCall::FreeMib
                    | crate::supervisor::tests::fake_host::HostCall::ReleaseSample { .. }
            )
        });
    assert!(!measured, "100 unasked-for calls measure no machine");
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "and fence nothing: the old model keeps serving"
    );
    owner.lock_recover().shutdown();
}

/// The fence is the gateway's token: a reservation its guard hands back (the flow's failure
/// paths, §4) reopens the endpoint — the phase, the reason and admission all return to what
/// the fence took — and a host asked on the reopened endpoint starts nothing.
#[test]
fn a_fence_handed_back_by_the_gateway_reopens_the_endpoint() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let (owner, public, admission, running, other) = live_host(&temp, &log);
    let fence = take_fence(&admission, public, &other);
    assert_eq!(admission.phase(), Phase::Stopped, "the fence closed");
    assert!(admission.admit(public).is_err(), "and admits nothing new");

    drop(fence);

    assert_eq!(admission.phase(), Phase::Loaded, "the handback reopens");
    assert!(
        !matches!(
            admission.blocked_reason(),
            Some(crate::hibernation::BlockReason::Switching { .. })
        ),
        "the fence's reason goes back with it: {:?}",
        admission.blocked_reason()
    );
    assert_eq!(
        admission.target().unwrap().command.model_key,
        running,
        "to the model that was serving"
    );
    assert!(admission.admit(public).is_ok());
    assert_eq!(
        owner
            .switch_to(&switch_target(public, other, false))
            .unwrap(),
        SwitchAnswer::Waiting,
        "the host without a fence asks again, and starts nothing"
    );
    assert_eq!(launches(&log), 1);
    owner.lock_recover().shutdown();
}

/// BC-18, on the real lifecycle: the named model's launch fails after the stop and the
/// fallback starts. The host answers `SwitchFellBack` and launches nothing more; the fence
/// was consumed by the fallback's launch, the port is left serving the fallback, and the
/// words of the answer name the model and the fallback, not the failure's path.
#[test]
fn the_fallback_of_a_routed_switch_is_answered_and_the_port_keeps_the_fallback() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let mut config = config_with_fake_server(&temp, &ready_script(&log));
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let running = config
        .fallback_model()
        .expect("the fixture catalog names a fallback model")
        .key
        .clone();
    let other = config
        .models
        .iter()
        .map(|model| model.key.clone())
        .find(|key| *key != running)
        .expect("the fixture catalog has a second model");
    // A model that passes every check and then cannot be exec'd: the switch fails after
    // the old model is gone, and the fallback starts in its place.
    let program = temp.join("unspawnable-backend");
    crate::testkit::backend::write_fake_server(
        &program,
        "#!/no-such-interpreter-for-inference-test\n",
    );
    let runtime_id = format!("test-{other}");
    {
        let model = config
            .models
            .iter_mut()
            .find(|model| model.key == other)
            .expect("the second model has a row");
        config.backends.insert(
            runtime_id.clone(),
            crate::config::BackendRuntime::declared(model.backend_kind(), program),
        );
        model.backend_runtime = runtime_id;
    }
    let (owner, gateway, admission) = unpublished_gateway(config);
    owner
        .lock_recover()
        .configure_gateway(
            gateway,
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&log, "fake");
    admission.mark_ready();
    let fence = take_fence(&admission, public, &other);

    let error = owner
        .switch_to(&switch_target(public, other.clone(), false))
        .expect_err("the named model cannot start");

    assert_eq!(error.status(), 503);
    let GatewayError::SwitchFellBack {
        model,
        cause,
        serving,
    } = &error
    else {
        panic!("the driven path is the fallback, not {error:?}");
    };
    assert_eq!(model, &other);
    assert!(cause.contains("spawn"), "{cause}");
    assert_eq!(serving, &running);
    assert_eq!(
        error.to_string(),
        format!("{other} did not start; this port answers for the fallback {running}"),
        "the client's sentence names the model and the fallback, not the cause"
    );
    assert_eq!(
        launches(&log),
        2,
        "the old model stopped and the fallback started: both launches"
    );
    admission.mark_ready();
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the port is left serving, not fenced"
    );
    assert_eq!(
        admission.target().unwrap().command.model_key,
        running,
        "and it answers for the fallback"
    );
    drop(fence);
    assert_eq!(
        admission.phase(),
        Phase::Loaded,
        "the fence was consumed by the fallback's launch: the handback opens nothing"
    );
    assert!(admission.admit(public).is_ok(), "the port stays open");
    owner.lock_recover().shutdown();
}

/// A role of the user catalog replaces the shared catalog's of the same name **as a whole**,
/// and what the public port is told follows the layering: the name resolves to the user
/// catalog's model, and the mode the shared role asked for is gone with the value it was
/// written into (`config` layers whole values by key). The port reads this from the view the
/// host publishes: the merge is the daemon's, and the gateway owns no catalog.
#[test]
fn a_role_of_the_user_catalog_wins_for_the_gateway() {
    let temp = TempDir::new("gateway-host-user-role");
    let home = temp.join("config-home");
    temp.write(
        "config-home/inference-brain/catalog.toml",
        "[roles]\ncoder = { model = \"ninfer-test\" }\n",
    );
    with_user_config_home(&home, || {
        let mut config = crate::config::Config::load_text(
            &temp.join("catalog.toml"),
            &format!(
                "{}\n[roles]\ncoder = {{ model = \"llama-test\", mode = \"thinking\" }}\n\
                 planner = {{ model = \"llama-test\", mode = \"deep\" }}\n",
                include_str!("../../tests/fixtures/catalog.toml")
            ),
        )
        .expect("the layered catalog loads");
        isolate_cache_dirs(&mut config, &temp);
        config.settings.default_port =
            Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
        let (_owner, gateway, _admission) = published_gateway(&temp, config);
        let view = gateway.routing_view();

        let user = view.row("ninfer-test").expect("a row of the catalog");
        assert_eq!(
            user.roles,
            [crate::protocol::routing::ModelRole::named("coder")],
            "the name is the user catalog's role, and it names this model"
        );
        assert_eq!(user.roles[0].mode, None, "the whole value: no mode");
        assert!(
            user.modes.is_empty(),
            "and the row it names applies no mode, which is the pair the port refuses (R-7)"
        );
        let shared = view.row("llama-test").expect("a row of the catalog");
        assert_eq!(
            shared.roles,
            [crate::protocol::routing::ModelRole::asking(
                "planner", "deep"
            )],
            "the shared role the user catalog did not replace stays, mode and all"
        );
        assert!(
            shared.modes.iter().any(|mode| mode == "deep")
                && shared.modes.iter().any(|mode| mode == "thinking"),
            "the row states the mode names it can apply: {:?}",
            shared.modes
        );
        let resolved = view.resolve("coder").expect("the role name routes");
        assert_eq!(resolved.model.key, "ninfer-test");
        assert_eq!(resolved.mode, None, "and it carries no mode to the switch");
        assert_eq!(
            view.resolve("planner")
                .expect("the shared role routes")
                .mode,
            Some("deep"),
            "a role's mode crosses the seam with its model, in the pair the request asks for"
        );
    });
}

/// The mode a role asked for **rides the switch** (R-7), at the lifecycle step that
/// applies it. The host starts the model the request named **with that mode's arguments**, and
/// knows the launch it installed by the mode, so the next request naming the same role and mode
/// is `Served` and launches nothing, and a request naming the same model in **another** mode is
/// the switch that relaunches it in that other mode. Without the mode in the host's
/// served-model rule the switch would answer `Served` for the model alone and the mode would
/// never be applied; without the arguments on the launch it would answer `Switched` for a
/// launch of the row's own mode.
#[test]
fn the_switch_of_a_role_mode_starts_the_model_in_that_mode() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let (owner, public, admission, _running, other) = live_host(&temp, &log);
    let _fence = take_fence(&admission, public, &other);

    let answer = owner.switch_to(&role_switch_target(public, other.clone(), "coding"));

    assert_eq!(answer.unwrap(), SwitchAnswer::Switched);
    let line = last_launch(&log);
    assert!(
        line.contains("--reasoning-budget") && line.contains("--temp 0.6"),
        "the launch carries the mode's arguments, not the row's alone: {line}"
    );
    assert_eq!(
        admission.target().unwrap().command.model_key,
        other,
        "the switch installed the model the role named"
    );
    assert_eq!(launches(&log), 2, "one stop and one start");
    drop(_fence);
    admission.mark_ready();

    // The launch that runs is in the mode the role asked for: the same target is served, and
    // the port starts nothing a second time for it.
    let fence = take_fence(&admission, public, &other);
    assert_eq!(
        owner
            .switch_to(&role_switch_target(public, other.clone(), "coding"))
            .unwrap(),
        SwitchAnswer::Served,
        "a mode the running launch is already in is no switch"
    );
    assert_eq!(launches(&log), 2, "and it launched nothing");
    drop(fence);

    // The same model, asked for in another mode: the launch that runs is not the pair this
    // request named, so the host relaunches it, and the arguments of the new mode are on the
    // launch that answers.
    let deep = take_fence(&admission, public, &other);
    assert_eq!(
        owner
            .switch_to(&role_switch_target(public, other, "deep"))
            .unwrap(),
        SwitchAnswer::Switched,
        "a mode the running launch is not in is the switch"
    );
    let line = last_launch(&log);
    assert!(
        line.contains("--temp 1.0"),
        "the second mode is the launch's arguments: {line}"
    );
    assert_eq!(
        launches(&log),
        3,
        "the model that serves is stopped and started in the mode"
    );
    drop(deep);
    owner.lock_recover().shutdown();
}

/// The mode rides the **ask**, not a step taken after the launch is
/// published. The switch of a role's mode publishes the view with that mode, remembers it in
/// the hibernation target, and the wake of a launch that slept in the mode comes back **in**
/// it: the pair is what the port reads, so a request of the same role after a wake asks for no
/// relaunch of a model that is already right. A mode written after the publish — the state this
/// rule replaces — left the view, the remembered target and the wake each saying something
/// else than the launch that ran.
#[test]
fn the_mode_of_a_role_switch_is_the_mode_the_launch_wakes_in() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let (owner, public, admission, _running, other) = live_host(&temp, &log);
    let fence = take_fence(&admission, public, &other);

    let answer = owner.switch_to(&role_switch_target(public, other.clone(), "coding"));

    assert_eq!(answer.unwrap(), SwitchAnswer::Switched);
    drop(fence);
    admission.mark_ready();

    // The view the port reads after the switch carries the mode: the ask installed it, and the
    // publish of the launch went with it.
    let view = owner.lock_recover().routing_view();
    assert_eq!(
        view.row(&other).expect("a row").mode.as_deref(),
        Some("coding"),
        "the published view says the launch runs the mode the role asked for"
    );
    assert_eq!(
        admission
            .target()
            .expect("the switch installed a launch")
            .mode
            .as_deref(),
        Some("coding"),
        "and the hibernation target remembers the pair, which is what a wake restores"
    );
    assert_eq!(
        owner.lock_recover().current_mode.as_deref(),
        Some("coding"),
        "the host's own eye on its launch is the mode of the ask"
    );

    // The sleep and the wake: the wake is the restart the stop named, in the mode the launch
    // slept in.
    owner.lock_recover().sleep.return_to_sleep_for_test();
    let target = admission
        .target()
        .expect("the sleeping launch is remembered");
    let woken = owner.wake_hibernated(target, admission.epoch());

    assert!(woken.is_ok(), "the wake of the pair: {woken:?}");
    admission.mark_ready();
    assert_eq!(
        owner.lock_recover().current_mode.as_deref(),
        Some("coding"),
        "the launch that came back runs the mode it slept in"
    );
    let view = owner.lock_recover().routing_view();
    assert_eq!(
        view.row(&other).expect("a row").mode.as_deref(),
        Some("coding"),
        "and the view the port reads says so"
    );
    let line = last_launch(&log);
    assert!(
        line.contains("--reasoning-budget") && line.contains("--temp 0.6"),
        "the wake's launch carries the mode's arguments, as the switch's did: {line}"
    );
    owner.lock_recover().shutdown();
}

/// A mode the row cannot apply — a name its profile's table does not have — is refused by the
/// host **before** anything stops: 409 `mode_not_applied`, no launch, and the mode of the
/// launch that serves is untouched (R-7). The catalog check is the same door (`POST /mode`
/// asks it the same way); this is the lifecycle step that must not start a launch on a mode it
/// cannot build.
#[test]
fn a_switch_naming_a_mode_the_row_cannot_apply_is_refused() {
    let temp = TempDir::new("supervisor-gateway");
    let log = temp.join("fake.log");
    let (owner, public, admission, _running, other) = live_host(&temp, &log);
    let fence = take_fence(&admission, public, &other);

    let refused = owner.switch_to(&role_switch_target(public, other, "not-a-mode"));

    let error = refused.expect_err("a mode the row lacks is a refusal");
    assert_eq!(error.status(), 409, "{error}");
    assert_eq!(
        error.code(),
        crate::protocol::gateway::GatewayCode::ModeNotApplied,
        "{error}"
    );
    assert_eq!(
        launches(&log),
        1,
        "the refusal stopped nothing and started nothing"
    );
    assert_eq!(
        owner.lock_recover().current_mode,
        None,
        "the launch that serves keeps its mode"
    );
    drop(fence);
    assert_eq!(admission.phase(), Phase::Loaded, "the port admits again");
    assert!(admission.admit(public).is_ok(), "and the endpoint is open");
    owner.lock_recover().shutdown();
}
