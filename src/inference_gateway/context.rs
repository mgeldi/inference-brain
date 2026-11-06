//! The two values that cross the `GatewayHost` seam for one admitted inference request: what the
//! host is asked to prepare a conversation from, and what it hands back to be completed when the
//! answer has drained.
//!
//! `ContextRequest` is the request as the lifecycle sees it: the path, the caller's conversation
//! header, the body the gateway read whole and paid for in its body budget, and the epoch the
//! request was admitted under — the host asks under its own lock, so a stale request is refused
//! before it changes any state. It carries one more thing: the handle of that body's reservation,
//! which is what the peak of the host's parse is charged to, on top of the body's bytes and
//! against the same cap and the same share of the address (BC-13). The handle is not a second
//! reservation: a request has one place in the budget.
//!
//! The host asks the body what it will cost ([`ContextRequest::count`], one pass over the bytes
//! that builds no tree) and takes the room for that counted peak ([`ContextRequest::room`],
//! [`ParseRoom`]) **before** anything is built from them — and only **where the host will build a
//! tree at all** (R-M3-54): the launch and caching decision comes first, and a request the archive
//! does not serve is charged as the body it is and asked for no tree room. A body whose peak the
//! budget will not pay for is answered the 503 of a full budget, and stands up no tree, no
//! canonical text and no digest chain. A body the count **refuses** — one that is not a single
//! JSON document, text behind the value included — takes the path of a body the archive cannot
//! parse: it is answered as an unparseable body, no room is asked for a tree, and no parse runs
//! (C-N1). The room is split into the parts the preparation spends it in, each given back at the
//! end of what it pays for: with the tree, with the completion, and with the archive's live
//! context.
//!
//! `ContextPrepared` is the host's answer: no conversation, or the launch and the request context
//! a wake will restore, kept until the response has drained and handed back through
//! `GatewayHost::complete_context`. It carries the part of the charge that outlives the tree —
//! the identity the context holds — so the bytes leave the budget exactly when the identity
//! does.
//!
//! The layering is the gateway's: catalog knowledge crosses the seam as these values and nothing
//! else, and `supervisor` (L4) is never imported here.

use crate::conversation_cache::RequestContext;
use crate::hibernation::Hibernation;
use crate::inference_gateway::{
    Allowance, CountError, Counted, GatewayError, ParseCharge, ParseRoom,
};
use crate::prompt_cache::CacheLaunch;
use hyper::body::Bytes;

/// One admitted inference request, as the host sees it.
#[derive(Clone, Debug)]
pub(crate) struct ContextRequest {
    pub(crate) path: String,
    /// The caller's `x-inference-brain-conversation-id`, when it sent one.
    pub(crate) conversation_id: Option<String>,
    pub(crate) body: Bytes,
    /// The lifecycle epoch the request was admitted under.
    pub(crate) epoch: u64,
    /// The admission state `epoch` belongs to.
    pub(crate) admission: Hibernation,
    /// The handle of the reservation that holds this body's bytes: what the tree the host parses
    /// from `body` is charged to, for as long as that tree lives (BC-13).
    pub(crate) allowance: Allowance,
}

impl ContextRequest {
    /// Whether the lifecycle still belongs to the generation that admitted the request. A host
    /// asks under its own lock, so a stale request is refused before it changes any state.
    pub(crate) fn is_current(&self) -> bool {
        self.admission.is_epoch(self.epoch)
    }

    /// The one pass over this request's body: what a parse of it costs, counted from its shape.
    /// It builds **no tree**, which is the whole of why it can run **before** the money is
    /// promised; its reader's own scratch is bounded by the body's bytes, which are reserved
    /// already (M-N1). It is the same read of the bytes every part of the preparation is charged
    /// from — the host's tree, the archive's identity, and the copy a splice makes. The pass is
    /// the same reading `from_slice` does — the one value, and only blank space behind it — so a
    /// body that is not one JSON document comes back as [`CountError`], and the preparation
    /// answers it as an unparseable body, asking no room for a tree and running no parse
    /// (C-N1).
    pub(crate) fn count(&self) -> Result<Counted, CountError> {
        super::budget::parse_cost::count(self.body.as_ref(), self.path.as_str())
    }

    /// The room for the counted peak of this request's preparation, charged on top of the bytes
    /// the gateway already holds for its body. Only the preparation that **will** parse asks
    /// (R-M3-54). `Ok` carries the parts of it ([`ParseRoom`]), each given back at the end of what
    /// it pays for. `Err` is the budget saying there is no room for the peak: the host builds
    /// **no tree at all**, the request is not forwarded, and the answer is the 503 of a full
    /// budget with its `Retry-After: 1` (BC-13). A refusal of the room takes nothing, so the
    /// body's own reservation stands where it was.
    pub(crate) fn room(&self, counted: &Counted) -> Result<ParseRoom, GatewayError> {
        self.allowance.room(counted)
    }
}

/// What the host prepared for one request: kept until the response has drained, then handed
/// back through `GatewayHost::complete_context`. It carries the identity of the request the
/// answer is for, and the part of the body budget that identity is charged to: the charge rides
/// the completion and is given back when the completion is dropped, which is the rule of BC-13
/// for everything a preparation keeps after its tree is gone.
#[derive(Debug, Default)]
pub(crate) struct ContextPrepared {
    /// The launch and the identity, **shared** with the archive's live context: the answer that
    /// rides the completion and the `Active` the archive keeps are one context, and a clone of
    /// either holds no bytes the charge does not name (R-M3-56).
    conversation: Option<(CacheLaunch, std::sync::Arc<RequestContext>)>,
    /// The room of the counted peak that lives as long as this answer does.
    identity: Option<ParseCharge>,
}

impl ContextPrepared {
    /// The request has no conversation state to prepare or complete.
    pub(crate) fn nothing() -> Self {
        Self::default()
    }
    pub(crate) fn of(launch: CacheLaunch, context: std::sync::Arc<RequestContext>) -> Self {
        Self {
            conversation: Some((launch, context)),
            identity: None,
        }
    }
    /// The answer, with the part of the body budget its identity is charged to riding it.
    #[must_use = "the charge of an identity must ride the answer that carries it"]
    pub(crate) fn with_identity(mut self, charge: Option<ParseCharge>) -> Self {
        self.identity = charge;
        self
    }
    /// The launch and request context to complete, when the host prepared any.
    pub(crate) fn conversation(&self) -> Option<(&CacheLaunch, &std::sync::Arc<RequestContext>)> {
        self.conversation
            .as_ref()
            .map(|(launch, context)| (launch, context))
    }
}
