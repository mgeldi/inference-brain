//! The refusal of a picture sent to a model that runs without a picture reader.
//!
//! An engine answers such a request with a sentence about the engine's own setup, which is no
//! sentence of this product. The gateway refuses it first, in its own words and before anything is
//! forwarded or switched: [`refuse_images`] turns a decision to forward or switch into
//! [`Decision::VisionUnavailable`], and [`refuse`] makes the failure of it and says so in the event
//! log through the notices' throttle. Start at [`refuse_images`].
//!
//! Only a row that states `vision: false` is refused. A row that says nothing (`None`: the engine
//! decides by the model, or the launch does not resolve) and a row that reads images are forwarded
//! as the client sent them, so a client of an engine this port knows nothing of is never refused
//! for a picture.

use super::super::ConnectionContext;
use super::super::error::{GatewayError, NoVision};
use super::decide::Decision;
use super::scan::Scan;
use crate::backend_kind::vision::VisionSwitch;
use crate::protocol::routing::{RoutingModel, RoutingView};
use crate::telemetry::{EventKind, EventSeverity};

/// `decision`, or the refusal of its picture: the model it forwards or switches to is a row that
/// states it reads no images, and the request carries one. Every other decision, and every request
/// without a picture, is returned as it is.
pub(super) fn refuse_images(view: &RoutingView, scan: &Scan, decision: Decision) -> Decision {
    let refused = match &decision {
        Decision::Forward { key, .. } | Decision::Switch { key, .. } if scan.images => view
            .row(key)
            .and_then(|model| Some((key.clone(), unread(model)?))),
        _ => None,
    };
    match refused {
        Some((model, why)) => Decision::VisionUnavailable { model, why },
        None => decision,
    }
}

/// Why `model` reads no picture, when its row says it does not. The engine that declares no way
/// to read images at all cannot be helped by the window; every other engine reads them once its
/// launch is told to.
fn unread(model: &RoutingModel) -> Option<NoVision> {
    (model.vision == Some(false)).then(|| match model.engine.capabilities().vision {
        VisionSwitch::None => NoVision::Cannot,
        _ => NoVision::Off,
    })
}

/// The failure a refused picture answers with, after the event log says so: a warning that names
/// the model, at most one an interval, which is all a client that can reach the port may cost the
/// log.
pub(super) fn refuse(context: &ConnectionContext, model: &str, why: NoVision) -> GatewayError {
    let error = GatewayError::VisionUnavailable {
        model: model.to_owned(),
        why,
    };
    context.notices.report_about(
        model,
        EventKind::GatewayImageRefused,
        EventSeverity::Warn,
        format!(
            "public inference port {} refused a request that carries an image: {error}",
            context.public
        ),
    );
    error
}
