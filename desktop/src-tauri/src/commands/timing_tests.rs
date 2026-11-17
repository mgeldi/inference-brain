//! The command layer, timed: with the probes on, every command of the table leaves its samples
//! under its own name, and no other name, whatever the wrapper is called. The table is walked on
//! the mock runtime of `core_tests`, which answers from a fake core.

use std::sync::Arc;

use inference_brain::desktop::timing::{Kind, Timing, install};

use super::Bridge;
use super::core_tests::{DOCUMENTED, Fake, every_call, mock_app};

#[test]
fn every_command_of_the_table_leaves_a_sample_under_its_own_name() {
    let probes = install(Timing::on());
    let (fake, _calls, _events, _pasted) = Fake::new();
    let app = mock_app(fake as Arc<dyn Bridge>);

    every_call(&app);

    for name in DOCUMENTED {
        let stats = probes
            .stats(Kind::Command, name)
            .unwrap_or_else(|| panic!("`{name}` was called and left no sample"));
        assert!(stats.count >= 1, "{name}: {stats:?}");
    }
    let filed: Vec<String> = probes
        .lines("test")
        .iter()
        .filter(|line| line.contains(" kind=command "))
        .filter_map(|line| line.split(' ').find_map(|word| word.strip_prefix("name=")))
        .map(str::to_owned)
        .collect();
    assert_eq!(
        filed.len(),
        DOCUMENTED.len(),
        "one name per command: {filed:?}"
    );
    for name in &filed {
        assert!(
            DOCUMENTED.contains(&name.as_str()),
            "`{name}` is filed as a command and is none: the wrapper's closure is named by a path \
             the naming does not read"
        );
    }
}
