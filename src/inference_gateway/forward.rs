//! The forward of one admitted request: the dial to the backend, and the two ways its answer is
//! relayed.
//!
//! A request that reached this module has its place on the model: the hibernation gate admitted it
//! (`permit`) and the slot ledger gave it a slot (`slot`, `slots`). Both are handed to the relay,
//! which keeps them until the backend has finished: the streaming path to
//! [`super::relay::ResponseDrain`], the verified path to [`super::routing::Relay`]. A client that
//! closes its connection ends its request, before the answer as well as in it: the connection to
//! the backend is closed, the engine stops, and both are given back. A body that ends in a transport error makes the
//! gate's permit *uncertain* — the ledger's ticket is not the gate's account to settle, and it
//! comes back with the request's end.
//!
//! The dispatch is before the answer, not after: a permit whose authority ended between the
//! admission and the dial is the request's own cancellation (`CancelledBeforeDispatch`), and
//! nothing is sent to the model on a generation that is gone. A request whose send to the backend
//! failed **after** the dispatch marks the permit uncertain, as it always did, and its ticket drops
//! with the failure. That is the ledger's whole part in it: the place comes back with the request,
//! and the gate is the one that records the activity as unknown — a model that was handed a request
//! whose send failed may still be computing on it, and the ledger keeps no clock of its own to wait
//! out what it cannot observe. A send that failed **before** the dispatch is a request that
//! ran on no slot.
//!
//! Locks: none. The permit, the ticket, the task driving the backend connection and the
//! conversation the host prepared are values this module owns for the life of the response.

use super::Auth;
use super::ProxyBody;
use super::budget::Held;
use super::counters::{Metered, RequestMeter};
use super::error::GatewayError;
use super::relay::{ChannelBody, ResponseDrain, unless};
use super::routing::{Expectation, Relay};
use super::slots::Ticket;
use crate::hibernation::RequestPermit;
use crate::inference_gateway::{ContextPrepared, GatewayHost};
use crate::units::Port;
use http_body_util::BodyExt;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use std::net::Ipv4Addr;
use std::sync::Weak;
use tokio::net::TcpStream;
use tokio::sync::mpsc;

/// The context a host prepared for a request, and the host to complete it with. Its fields are the
/// gateway's own: `relay` and `routing` read them at the end of an answer, which is where the
/// host is asked to complete what it prepared.
pub(crate) struct Completion {
    pub(super) host: Weak<dyn GatewayHost>,
    pub(super) prepared: ContextPrepared,
}

/// What one forwarded request holds while its answer runs: the place on the model, the slot of it,
/// the conversation the host prepared, and the id the answer has to name. The bundle is one value
/// because the relay hands all of it to the drain, and a request that never dispatches gives all
/// of it back.
pub(super) struct Forward {
    pub(super) port: Port,
    pub(super) permit: Option<RequestPermit>,
    pub(super) slot: Option<Ticket>,
    pub(super) completion: Option<Completion>,
    pub(super) expectation: Option<Expectation>,
    /// The request's count (`counters`): finished when its answer ends, failed on any other end.
    pub(super) meter: Option<RequestMeter>,
}

/// Forwards `request` to the backend on `forward.port` and relays the answer. The worker owns
/// admission before dispatch and prefill, not just after headers.
pub(super) async fn proxy(
    request: Request<Held>,
    forward: Forward,
) -> Result<Response<ProxyBody>, GatewayError> {
    let (mut tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        // When the client leaves before its answer began, dropping the worker closes the connection
        // to the backend and gives the request's place back.
        if let Some(result) = unless(proxy_worker(request, forward), tx.closed()).await {
            // best effort: the receiver is gone when the client disconnected
            let _ = tx.send(result);
        }
    });
    rx.await.map_err(|_| GatewayError::UpstreamStopped)?
}

async fn proxy_worker(
    request: Request<Held>,
    forward: Forward,
) -> Result<Response<ProxyBody>, GatewayError> {
    let Forward {
        port,
        permit,
        slot,
        completion,
        expectation,
        mut meter,
    } = forward;
    let (mut sender, driver) = connect_backend(port).await?;
    if permit.as_ref().is_some_and(|permit| !permit.is_current()) {
        return Err(GatewayError::CancelledBeforeDispatch);
    }
    let response = match sender.send_request(request).await {
        Ok(response) => response,
        Err(error) => {
            if let Some(permit) = &permit {
                permit.uncertain("backend request failed after dispatch; completion is unknown, automatic unload blocked until explicit launch");
            }
            return Err(GatewayError::backend_request(error));
        }
    };
    let (mut parts, incoming) = response.into_parts();
    answer_headers(&mut parts.headers);
    if let Some(meter) = meter.as_mut() {
        meter.answered(parts.status.as_u16());
    }
    let relay = Relay {
        permit,
        slot,
        driver,
        completion,
        meter,
    };
    // A routed request that asked for one answer is read whole, and its `model` is the routed id
    // or the answer is refused. Every other answer, and every stream, is relayed as it comes.
    if let Some(expectation) = expectation.filter(|expectation| expectation.applies(&parts)) {
        return super::routing::verified(Response::from_parts(parts, incoming), expectation, relay)
            .await;
    }
    Ok(streamed(parts, incoming, relay))
}

/// The streamed answer: the backend's frames reach the client as they came, and the drain task
/// owns the request's place on the model and its slot until the backend has finished (R-9).
fn streamed(
    parts: hyper::http::response::Parts,
    incoming: hyper::body::Incoming,
    relay: Relay,
) -> Response<ProxyBody> {
    let Relay {
        permit,
        slot,
        driver,
        completion,
        meter,
    } = relay;
    let (tx, rx) = mpsc::channel(8);
    let (finished_tx, finished_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(
        ResponseDrain {
            incoming,
            tx,
            permit,
            slot,
            driver,
            finished: finished_rx,
            completion,
            metered: meter.map(Metered::new),
        }
        .run(),
    );
    Response::from_parts(
        parts,
        ChannelBody {
            receiver: rx,
            finished: Some(finished_tx),
        }
        .boxed_unsync(),
    )
}

/// The task that drives one connection to the backend. Dropping it closes the connection, on
/// every path a request can end by; an engine takes that as the word to stop.
pub(super) struct Driver(tokio::task::JoinHandle<()>);

impl Driver {
    /// Closes the connection and waits until it is closed.
    pub(super) async fn close(mut self) {
        self.0.abort();
        // best effort: an aborted task reports a cancellation, which is the intent
        let _ = (&mut self.0).await;
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A connection to the backend on `port`, and the task that drives it.
async fn connect_backend(
    port: Port,
) -> Result<(hyper::client::conn::http1::SendRequest<Held>, Driver), GatewayError> {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port.get()))
        .await
        .map_err(GatewayError::BackendConnect)?;
    let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(GatewayError::BackendHandshake)?;
    let driver = tokio::spawn(async move {
        // best effort: a connection that ended in an error has nothing left to serve
        let _ = connection.await;
    });
    Ok((sender, Driver(driver)))
}

/// The request as the backend receives it: hop headers and the gateway's own control header
/// removed, the target in origin form. Host reaches the backend; the client's authorization
/// reaches it — the **gateway's own token is stripped** (`auth`: the backend is not
/// this port's client), and the override never reaches it.
pub(super) fn backend_request(
    mut parts: hyper::http::request::Parts,
    body: Held,
    auth: &Auth,
) -> Result<hyper::Request<Held>, GatewayError> {
    remove_hop_headers(&mut parts.headers);
    parts.headers.remove(super::routing::OVERRIDE_HEADER);
    auth.strip_own_token(&mut parts.headers);
    let path_query = parts
        .uri
        .path_and_query()
        .map_or("/", |value| value.as_str());
    parts.uri = path_query.parse::<hyper::Uri>()?;
    Ok(hyper::Request::from_parts(parts, body))
}

/// The headers of the backend's answer as the client gets them: the hop headers removed, and
/// **every `Access-Control-*` header** the engine sends. llama.cpp answers a request
/// that carries an `Origin` with `access-control-allow-origin` set to that origin (and
/// `allow-credentials`), which would let any page on a loopback origin read the model's answers
/// of an open port; this port answers no CORS preflight and sends no such header, whatever the
/// engine behind it does.
fn answer_headers(headers: &mut hyper::HeaderMap) {
    remove_hop_headers(headers);
    let cors: Vec<hyper::header::HeaderName> = headers
        .keys()
        .filter(|name| name.as_str().starts_with("access-control-"))
        .cloned()
        .collect();
    for name in cors {
        headers.remove(name);
    }
}

/// The hop-by-hop headers, as `Connection` names them and as the fixed list states them.
fn remove_hop_headers(headers: &mut hyper::HeaderMap) {
    if let Some(connection) = headers
        .get(hyper::header::CONNECTION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
    {
        for name in connection.split(',').map(str::trim) {
            headers.remove(name);
        }
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-connection",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::answer_headers;
    use hyper::HeaderMap;
    use hyper::header::HeaderValue;

    /// An engine's CORS headers never reach the client of the public port; the rest of
    /// its answer's headers do.
    #[test]
    fn the_engines_cors_headers_are_stripped_from_its_answer() {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("access-control-allow-origin", "http://localhost:3000"),
            ("access-control-allow-credentials", "true"),
            ("access-control-allow-methods", "GET, POST"),
            ("access-control-allow-headers", "*"),
            ("Access-Control-Expose-Headers", "x-anything"),
            ("content-type", "application/json"),
            ("server", "llama.cpp"),
            ("keep-alive", "timeout=5"),
        ] {
            headers.insert(
                hyper::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_static(value),
            );
        }
        answer_headers(&mut headers);
        assert!(
            headers
                .keys()
                .all(|name| !name.as_str().starts_with("access-control-")),
            "{headers:?}"
        );
        assert_eq!(headers.get("content-type").unwrap(), "application/json");
        assert_eq!(headers.get("server").unwrap(), "llama.cpp");
        assert!(headers.get("keep-alive").is_none(), "hop headers still go");
    }
}
