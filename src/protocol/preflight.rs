//! The `preflight_facts` object a switch reply carries when the memory preflight had something
//! to say: this module is the path the replies and their readers name. The type itself lives in
//! [`crate::preflight_facts`], a foundation module, because the daemon's event log writes the
//! same object on a `preflight_warning` event and `telemetry` (L0) cannot use `protocol` (L1);
//! what the object is, and how a reader falls back to the sentence of an older daemon, is said
//! there.

pub(crate) use crate::preflight_facts::{PreflightFacts, facts_field};
