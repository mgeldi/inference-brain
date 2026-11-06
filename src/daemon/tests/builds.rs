//! The daemon's engine builds: a bare supervisor reads nothing, and the daemon installs the builds
//! that do before the control plane takes them.

use crate::config::parse_config;
use crate::daemon::install_engine_builds;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use std::sync::Mutex;

#[test]
fn the_daemon_installs_probing_builds_where_a_bare_supervisor_has_static_ones() {
    let config = parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    let supervisor = Mutex::new(Supervisor::new(config, None));
    assert!(!supervisor.lock_recover().engine_builds().is_probing());
    install_engine_builds(&supervisor);
    assert!(supervisor.lock_recover().engine_builds().is_probing());
}
