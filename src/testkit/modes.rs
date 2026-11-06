//! A mode launch from the text of a `POST /mode` body, for tests that start from the wire.

use crate::protocol::requests::ModeRequest;
use crate::runtime_modes::{ModeLaunch, mode_launch_for_request};
use std::error::Error;

/// Parses `body` as the daemon does and builds the launch it asks for. The error is whichever
/// step refused the body: the parse (`RequestError`) or the tables (`ModeError`).
pub(crate) fn mode_launch_from_body(body: &str) -> Result<ModeLaunch, Box<dyn Error>> {
    Ok(mode_launch_for_request(&ModeRequest::parse(body)?)?)
}
