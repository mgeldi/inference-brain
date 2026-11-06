//! The slots endpoint of the backend that runs. With no backend there is no endpoint: the llama.cpp
//! one is not a default for a model that is not running, and the callers say "not running"
//! themselves.

use crate::backend_kind::BackendKind;
use crate::backends::current_slots_path;

#[test]
fn current_slots_path_has_no_llama_default() {
    assert_eq!(current_slots_path(None), None);
    // A running backend answers with its own, as it always did.
    assert_eq!(
        current_slots_path(Some(BackendKind::LlamaCpp)),
        Some("/slots")
    );
    for kind in BackendKind::ALL {
        assert_eq!(
            current_slots_path(Some(kind)),
            kind.capabilities().slots_path,
            "{}",
            kind.as_str()
        );
    }
    assert_eq!(current_slots_path(Some(BackendKind::Vllm)), None);
}
