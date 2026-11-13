//! The `port_in_use` code of a lifecycle refusal: the start stopped because another program holds
//! the public port the launch was to listen on (WIN-220).
//!
//! The words name the port and the remedy in English, for the log and a client that reads no
//! code; the window branches on this code and the `port` beside it and words the refusal in its
//! own language (rule 3). The code is read from the typed `ListenError::PortInUse` behind the
//! control category, found by walking the `source()` chain, as `member_missing` reads its own.

use crate::control_error::ControlError;
use crate::inference_gateway::ListenError;
use crate::protocol::error::PORT_IN_USE;
use crate::supervisor::SupervisorError;

/// The public port another program holds, when that is why `error` refused.
pub(super) fn port_in_use(error: &ControlError) -> Option<u16> {
    std::iter::successors(error.inner(), |cause| std::error::Error::source(*cause)).find_map(
        |cause| {
            // `SupervisorError::Gateway` is transparent: its `source()` skips the `ListenError`
            // it holds, so the variant is read where it is held as well as on its own.
            let listen = cause.downcast_ref::<ListenError>().or_else(|| {
                match cause.downcast_ref::<SupervisorError>() {
                    Some(SupervisorError::Gateway(listen)) => Some(listen),
                    _ => None,
                }
            });
            match listen {
                Some(ListenError::PortInUse { public, .. }) => Some(public.get()),
                _ => None,
            }
        },
    )
}

/// The refusal with its code and the port, beside the words and the status it always had.
pub(super) fn reply(error: &ControlError, port: u16) -> (u16, String) {
    let body = serde_json::json!({
        "ok": false,
        "error": error.to_string(),
        "error_code": PORT_IN_USE,
        "port": port,
    });
    (error.status(), body.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::Port;

    /// WIN-220: a start whose public port another program holds is refused with the code and the
    /// port, and words that name the port and the remedy and carry no operating-system line.
    #[test]
    fn a_start_whose_port_another_program_holds_is_coded_with_the_port() {
        let refused = ControlError::from(SupervisorError::Gateway(ListenError::PortInUse {
            host: "127.0.0.1".to_owned(),
            public: Port::from(8083),
        }));
        assert_eq!(port_in_use(&refused), Some(8083));
        let (_, body) = super::super::outcome(Err(refused));
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error_code"], PORT_IN_USE);
        assert_eq!(body["port"], 8083);
        let words = body["error"].as_str().unwrap();
        assert!(
            words.contains("8083") && words.contains("another port"),
            "{words}"
        );
        assert!(!words.contains("os error"), "{words}");

        let other = ControlError::from(SupervisorError::Gateway(ListenError::PortCollision));
        assert_eq!(port_in_use(&other), None);
    }
}
