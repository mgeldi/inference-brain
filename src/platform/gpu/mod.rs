//! The GPU as the operating system gives it to us: NVML, loaded from the driver's library, and
//! how it is found and called ([`nvml`]).
//!
//! The `nvidia-smi` helper that stands in when NVML is not there runs under the platform's
//! bounded runner (`process::OwnedProcess::wait_with_output_within`); its process queue and its
//! deadlines belong to `gpu`, because they depend on the spawn worker, which sits above
//! `platform`.

pub(crate) mod nvml;
