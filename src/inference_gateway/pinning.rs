//! The slot the ledger named, written into the body of the one request that asked for none.
//!
//! A **pinned** launch is told which slot takes a request by its body's `id_slot` (R-9, R-M3-41,
//! R-M3-44): the ledger chose a number for a request whose body named none, and this module writes
//! that number into the copy of the body the backend gets, in place, with [`set_member`] — the
//! one-key writer, used here for a member the client's body may not have at all. The routed
//! `model` is spliced by [`crate::launch::json_keys::value_at`] for the same reason: a body
//! handed to this port is walked, and **no table of its members and no string per member is
//! built** on the way (R-M3-52). Every other body leaves this port as its client wrote it: a request that named its
//! own slot, a request whose `id_slot` the launch has no place for, and every request of a `Count`
//! launch or of an emulated pool. A number the launch has no slot for is the engine's to answer,
//! not the gateway's to rewrite, and a number the launch has is a name the client chose.
//!
//! The copy is paid for before a byte of it exists: the charge is asked on the async side, in the
//! request's own future, and the guard travels into the blocking step that makes the copy and comes
//! back out with it, so its bytes leave with the request on every path it ends by — answered,
//! refused, and **dropped at the `.await`**, which is what a client that resets its connection does
//! to a request standing in the ledger's line. What it is charged with is the counted peak of the
//! edit: the bytes of the body, the text written into them, and the answer that comes out — no
//! member table, because the walk builds none ([`splice_charge`]). The `Content-Length` of the head is put in step with
//! the body it names, exactly as the routing's model splice puts it in step with the id it wrote.
//!
//! A body the helper cannot be given is not an error: it goes to the backend as the client sent it,
//! and the event log names the loss, with the reason this port has for writing nothing into it. The
//! ledger of the launch says that **once per launch** (m5): the shape of a body is its client's to
//! repeat, and a warning per request is a log a client fills.
//!
//! Locks: none. Nothing here takes a lock: the budget's charge is a value this request owns, the
//! copy runs on a blocking thread, and the ledger's place rides in on the ticket the routing was
//! given. Start at [`write`].

use super::ConnectionContext;
use super::budget::Reservation;
use super::budget::parse_cost::splice_charge;
use super::error::GatewayError;
use super::routing::keep_length;
use super::slots::Ticket;
use crate::launch::json_keys::set_member;
use crate::telemetry::{EventKind, EventSeverity};
use hyper::body::Bytes;
use hyper::http::request::Parts as RequestParts;

/// The body for a request whose slot the ledger **named**: an unpinned request of a pinned launch
/// gets its `id_slot` written in. `None` from the ticket is the whole of the cases that write
/// nothing (R-M3-44), so this step asks the ledger's ticket and no shape of its own.
pub(super) async fn write(
    context: &ConnectionContext,
    slot: Option<&Ticket>,
    bytes: &Bytes,
    parts: &mut RequestParts,
    reservation: &mut Reservation,
) -> Result<Bytes, GatewayError> {
    let Some(ticket) = slot else {
        return Ok(bytes.clone());
    };
    let Some(number) = ticket.splice() else {
        return Ok(bytes.clone());
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        unrewritable(
            context,
            ticket,
            number,
            "its bytes are not text the port can write into",
        );
        return Ok(bytes.clone());
    };
    let edit = format!(r#"{{"id_slot":{number}}}"#);
    let charge = context
        .budget
        .reserve_for(splice_charge(text.len(), edit.len()), context.body_peer)?;
    let body = text.to_owned();
    let made = tokio::task::spawn_blocking(move || {
        (charge, set_member(&body, "id_slot", &number.to_string()))
    })
    .await;
    let applied = match made {
        // best effort: a copy whose thread died took its charge with it, and the client's own body
        // goes to the backend; the log names the loss, because a body the port meant to write and
        // did not is a fact an operator reads (M-7).
        Err(_) => {
            unrewritable(
                context,
                ticket,
                number,
                "the port's own copy of the body died on its thread",
            );
            return Ok(bytes.clone());
        }
        Ok((charge, Some(text))) => {
            // The guard's bytes are the request's to hand back from here on.
            reservation.adopt(charge);
            Bytes::from(text)
        }
        Ok((charge, None)) => {
            drop(charge);
            unrewritable(
                context,
                ticket,
                number,
                "its top level is not one JSON object",
            );
            return Ok(bytes.clone());
        }
    };
    keep_length(parts, &applied);
    Ok(applied)
}

/// The log's sentence for a body the port will not rewrite: the slot it named rides no body, the
/// reason this port has for writing nothing is named, and the engine is the one that places the
/// request. It is a fault of the shape, and the shape is a client's to choose over and over, so
/// the ledger of the launch says it **once** for that launch and is silent after (m5): the row
/// reaches the log past the throttle, as the identity mismatch does, and the launches bound the
/// number of them.
fn unrewritable(context: &ConnectionContext, ticket: &Ticket, number: u32, why: &str) {
    if !context.slots.note_unrewritable(ticket) {
        return;
    }
    context.notices.record(
        EventKind::GatewayRequestRouted,
        EventSeverity::Warn,
        format!(
            "a request the port admitted to slot {number} has a body the gateway cannot write \
             `id_slot` into ({why}): it went to the backend as the client sent it"
        ),
    );
}
