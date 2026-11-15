//! Reading a request body's own scalars — `model`, `stream`, `id_slot` — and whether a picture
//! rides in its `messages` or `input`, by a single top-level visit.
//!
//! Every other member of the object is read past and built into nothing, so a body of a million
//! members costs its own bytes and no tree, and the bytes of a picture are read past the same way.
//! The scan is pure over bytes: it takes no lock, runs on a blocking thread, and owns the byte
//! span the splice writes the routed id over. Start at [`scan`]; [`names_a_model`] decides which
//! bodies have a name to read out of them, and [`Field`], [`Scalars`] and [`SlotNumber`] are the
//! visitors that read one member each.

use super::super::slots::SlotPin;
use super::messages::MessagesValue;
use crate::launch::json_keys::value_at;
use crate::protocol::chat::MessagesCheck;
use hyper::body::Bytes;
use hyper::header::CONTENT_TYPE;
use hyper::http::request::Parts as RequestParts;
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt;
use std::ops::Range;

/// The one member of a request body whose value the port reads a name out of, and the one member the
/// splice writes its id over.
const MODEL_KEY: &str = "model";

/// The scalars of a request body's top level that the gateway owns. Every other member of the
/// object is read past and thrown away: nothing of a body is kept but these, and the place of the
/// one value the splice writes over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::inference_gateway) struct Scan {
    /// The `model` the request names, `None` when it names none, names a value that is not text,
    /// or has no top level to name it in.
    pub(in crate::inference_gateway) model: Option<String>,
    /// How many members of the top level were named `model`. More than one is a body the gateway
    /// will not route: the port and the backend do not agree on which of them the client meant,
    /// and a name the gateway did not route is a name the answer will not match.
    pub(in crate::inference_gateway) models: usize,
    /// The bytes of the top-level `model` value: the range of its own text in the body, the blank
    /// space around it excluded. The splice writes the routed id over exactly this span, in one
    /// copy of the body. `None` when the body names no model, names more than one, has no top-level
    /// object, or is not text the port can read. The walk that finds it copies nothing: a body of a
    /// million members costs its bytes, and no string per member.
    pub(in crate::inference_gateway) model_at: Option<Range<usize>>,
    /// The `stream` the request states: `None` is the request's silence, which is a stream of one
    /// answer.
    pub(in crate::inference_gateway) stream: Option<bool>,
    /// What the body said of a slot: a number the client wrote, the client's word for
    /// "you choose" (`-1`, `null`, absent), or a value the port has no slot for. The ledger
    /// honours the first only on a pinned launch, and the port writes a number into a body only
    /// for the second.
    pub(in crate::inference_gateway) slot: SlotPin,
    /// What the body's `messages` member is: the chat route refuses a list that is
    /// empty, is not a list, or holds a message without a known role.
    pub(in crate::inference_gateway) messages: MessagesCheck,
    /// Whether a content part of the body's `messages` or `input` is a picture (`messages.rs`
    /// says which `type` words are). The routing table refuses such a request for a model that
    /// reads none, and forwards every other as the client sent it.
    pub(in crate::inference_gateway) images: bool,
    /// The top level could not be read: the body is not a JSON object, is nested deeper than the
    /// reader goes, or breaks part-way through. The gateway refuses such a body, and does not
    /// answer for a model it could not read out of it. Only a body the port reads a name out of is
    /// ever marked: a body that is not JSON names no model and is forwarded.
    pub(in crate::inference_gateway) malformed: bool,
    /// How many members of the top level the visit read. A test reads this as its bound: a body
    /// tree would count its nested keys too, and this is the one number that says it did not.
    #[cfg(all(test, unix))]
    pub(in crate::inference_gateway) keys: usize,
}

/// One value of the top level, read as the scalar it is and nothing more. A container is visited
/// to be skipped, so that its bytes are paid for once and no tree stands behind them.
enum Scalar {
    Text(String),
    Bool(bool),
    Nothing,
}

impl Scalar {
    /// The text of the value, `None` for anything that is not text.
    fn text(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The truth of the value, `None` for anything that is not a truth.
    fn boolean(self) -> Option<bool> {
        match self {
            Self::Bool(on) => Some(on),
            _ => None,
        }
    }
}

/// The kind of value one of the gateway's two scalar fields owns: the model is text, the stream is
/// a truth. The third, `id_slot`, is read by its own visitor, because what it is says what the
/// ledger may do with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owns {
    Text,
    Truth,
}

/// The visitor of one scalar, of the kind the field it stands in owns. Anything that is not of that
/// kind is `Nothing`: the gateway has no field for it, and its shape is not this module's business.
/// A value of another kind is read past and copies nothing of itself, so a client that writes a
/// 60 MiB string where a truth belongs costs the gateway nothing it has not already paid for with
/// the body.
struct Scalars {
    owns: Owns,
}

impl<'de> Visitor<'de> for Scalars {
    type Value = Scalar;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a scalar of a request body")
    }

    fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Scalar, E> {
        Ok(match self.owns {
            Owns::Truth => Scalar::Bool(value),
            Owns::Text => Scalar::Nothing,
        })
    }

    /// A number is neither a model's name nor a stream's truth: read past, and kept as nothing.
    /// The slot's visitor (`SlotNumber`) is the one that reads a number.
    fn visit_i64<E: serde::de::Error>(self, _value: i64) -> Result<Scalar, E> {
        Ok(Scalar::Nothing)
    }

    fn visit_u64<E: serde::de::Error>(self, _value: u64) -> Result<Scalar, E> {
        Ok(Scalar::Nothing)
    }

    fn visit_f64<E: serde::de::Error>(self, _value: f64) -> Result<Scalar, E> {
        Ok(Scalar::Nothing)
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Scalar, E> {
        // The only text of a client's body the gateway ever holds: the name of its model, bounded
        // by the body the budget already pays for.
        Ok(match self.owns {
            Owns::Text => Scalar::Text(value.to_owned()),
            Owns::Truth => Scalar::Nothing,
        })
    }

    fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Scalar, E> {
        Ok(match self.owns {
            Owns::Text => Scalar::Text(value),
            Owns::Truth => Scalar::Nothing,
        })
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<Scalar, E> {
        Ok(Scalar::Nothing)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Scalar, E> {
        Ok(Scalar::Nothing)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Scalar, D::Error> {
        deserializer.deserialize_any(Scalars { owns: self.owns })
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Scalar, D::Error> {
        deserializer.deserialize_any(Scalars { owns: self.owns })
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Scalar, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Scalar::Nothing)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Scalar, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(Scalar::Nothing)
    }
}

/// The value of the `model` member, read for its text (and a message's `role` and a content part's
/// `type`, by `messages`).
pub(super) struct ModelValue(Scalar);

impl ModelValue {
    /// The text of the value, `None` for anything that is not text.
    pub(super) fn into_text(self) -> Option<String> {
        self.0.text()
    }
}

impl<'de> Deserialize<'de> for ModelValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer
            .deserialize_any(Scalars { owns: Owns::Text })
            .map(Self)
    }
}

/// The value of the `stream` member, read for its truth.
struct TruthValue(Scalar);

impl<'de> Deserialize<'de> for TruthValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer
            .deserialize_any(Scalars { owns: Owns::Truth })
            .map(Self)
    }
}

/// The value of the `id_slot` member, read for what it says of a slot: a whole number the client
/// wrote is a name it gave, `-1` and `null` are its word for "you choose", and a value that is not
/// a whole number — a string, a truth, a float, a container — is a value the port has no slot for.
/// This is the one field of the body whose **kind** the gateway keeps: read as a plain
/// number, a client's `"id_slot":"1"` and its silence would look the same, and the first is a
/// request the engine is owed to answer in its own words.
struct SlotValue(SlotPin);

impl<'de> Deserialize<'de> for SlotValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(SlotNumber).map(Self)
    }
}

/// The reader of one `id_slot` value. A container is visited to be skipped, so that its bytes are
/// paid for once and no tree stands behind them, as in [`Scalars`].
struct SlotNumber;

impl<'de> Visitor<'de> for SlotNumber {
    type Value = SlotPin;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a slot number, `null`, or a value the port has no slot for")
    }

    /// **Only** `-1` is the client's word for "you choose" (llama.cpp spells the automatic slot
    /// `-1`); every other negative is a value the launch has no slot for, and a number too wide for
    /// any count a launch states names no slot the port has.
    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<SlotPin, E> {
        Ok(match value {
            -1 => SlotPin::Unnamed,
            // A negative the launch has no slot for: `-2` is a name the engine is owed to answer,
            // not the port's to choose.
            ..0 => SlotPin::Foreign,
            _ => u32::try_from(value).map_or(SlotPin::Foreign, SlotPin::Named),
        })
    }

    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<SlotPin, E> {
        Ok(u32::try_from(value).map_or(SlotPin::Foreign, SlotPin::Named))
    }

    fn visit_f64<E: serde::de::Error>(self, _value: f64) -> Result<SlotPin, E> {
        Ok(SlotPin::Foreign)
    }

    fn visit_bool<E: serde::de::Error>(self, _value: bool) -> Result<SlotPin, E> {
        Ok(SlotPin::Foreign)
    }

    fn visit_str<E: serde::de::Error>(self, _value: &str) -> Result<SlotPin, E> {
        Ok(SlotPin::Foreign)
    }

    fn visit_string<E: serde::de::Error>(self, _value: String) -> Result<SlotPin, E> {
        Ok(SlotPin::Foreign)
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<SlotPin, E> {
        Ok(SlotPin::Unnamed)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<SlotPin, E> {
        Ok(SlotPin::Unnamed)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<SlotPin, D::Error> {
        deserializer.deserialize_any(SlotNumber)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<SlotPin, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(SlotPin::Foreign)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<SlotPin, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(SlotPin::Foreign)
    }
}

/// Which member of the body's top level the visit stands at. The names the gateway has a field
/// for are read, and every other member's value is read past as an `IgnoredAny`, so the only text
/// of a body the gateway ever holds is the name of its model.
enum Field {
    Model,
    Stream,
    Slot,
    Messages,
    Input,
    Other,
}

/// The reader of a member's name: a whole-string compare, with no key kept.
struct Fields;

impl<'de> Visitor<'de> for Fields {
    type Value = Field;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a key of a request body")
    }

    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<Field, E> {
        Ok(match key {
            MODEL_KEY => Field::Model,
            "stream" => Field::Stream,
            "id_slot" => Field::Slot,
            "messages" => Field::Messages,
            "input" => Field::Input,
            _ => Field::Other,
        })
    }
}

impl<'de> Deserialize<'de> for Field {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(Fields)
    }
}

/// The visitor of a body's top level: its members, one at a time, and the fields the gateway owns
/// kept out of them.
struct ScanVisitor;

impl<'de> Visitor<'de> for ScanVisitor {
    type Value = Scan;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Scan, A::Error> {
        let mut scan = Scan::default();
        while let Some(field) = map.next_key::<Field>()? {
            counted(&mut scan);
            match field {
                Field::Model => {
                    scan.models += 1;
                    scan.model = map.next_value::<ModelValue>()?.0.text();
                }
                Field::Stream => scan.stream = map.next_value::<TruthValue>()?.0.boolean(),
                Field::Slot => scan.slot = map.next_value::<SlotValue>()?.0,
                Field::Messages => {
                    let messages = map.next_value::<MessagesValue>()?;
                    scan.messages = messages.check;
                    scan.images |= messages.images;
                }
                // The responses route's `input`: read for its pictures only.
                Field::Input => scan.images |= map.next_value::<MessagesValue>()?.images,
                // Every other member: read past, and built into nothing.
                Field::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(scan)
    }
}

/// Counts a member of the top level, for the test that reads the count as its bound.
#[cfg(all(test, unix))]
fn counted(scan: &mut Scan) {
    scan.keys += 1;
}

#[cfg(not(all(test, unix)))]
fn counted(_scan: &mut Scan) {}

/// The fields of a request body the gateway owns, read by a single top-level visit. A body whose
/// top level cannot be read — not a JSON object, nested deeper than the reader goes, broken
/// part-way through — is marked as such: the gateway refuses it, where a silent fall back to the
/// model it has would answer a request the client did not send.
///
/// The read is the same end-of-input rule the count applies (C-N1): the one value, and only blank
/// space behind it. A body that carries non-blank text behind its value is one document and
/// nothing else, and it is nameless as a body that is not JSON: no `model` is read, the port
/// answers for the model it answers for, and the backend gets the body as the client sent it.
///
/// This is a pure read over bytes and runs on a blocking thread ([`route`], [`verified`]). The
/// answer of a backend is read the same way, which is one pass over bytes the port already holds
/// and builds nothing.
pub(in crate::inference_gateway) fn scan(body: &[u8]) -> Scan {
    let mut reader = serde_json::de::Deserializer::from_slice(body);
    let mut scan = match reader.deserialize_any(ScanVisitor) {
        Ok(scan) => scan,
        Err(_) => {
            return Scan {
                malformed: true,
                ..Scan::default()
            };
        }
    };
    // The same end-of-input rule the count applies: only blank space may follow the value. A
    // body that carries non-blank text behind it is one document and nothing else, and it is
    // nameless as a body that is not JSON: no `model` is read, and the port rewrites nothing
    // (C-N1).
    if reader.end().is_err() {
        return Scan::default();
    }
    // The place of the `model` value, for the splice to write its id over in one copy: a second
    // read of the same bytes that copies nothing, and one only for a body that named exactly one
    // model. A body that is not UTF-8 text has no place to write: the port cannot rewrite bytes it
    // cannot read as text, and [`splice`] says so once in the log.
    scan.model_at = (scan.models == 1)
        .then(|| std::str::from_utf8(body).ok())
        .flatten()
        .and_then(|text| value_at(text, MODEL_KEY));
    scan
}

/// Whether the port reads a name out of this request's body: a body that is not empty, is JSON by
/// its own head (`application/json` and the `application` tree's `name+json` types, their parameters
/// read without regard to case) or — when the head names no content type at all — opens as an object
/// after blank space.
///
/// A body of any other content type — a multipart upload to an audio or an image route, plain text,
/// a form — and an empty body, the shape of `POST /slots/{n}?action=erase` and of every other route
/// the port only conservatively admits, name no model: the port reads no name out of them, rewrites
/// nothing, and answers them as a request that names none. They are not bodies the client was
/// asked to write JSON in, and a 400 for a shape a route never carried turns a working route into a
/// broken one. Only a body that is JSON and cannot be read is the 400.
pub(super) fn names_a_model(parts: &RequestParts, bytes: &Bytes) -> bool {
    if bytes.is_empty() {
        // The head of a request with no body asks for nothing, and says nothing about its shape.
        return false;
    }
    match parts
        .headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    {
        Some(declared) => declares_json(declared),
        None => opens_as_object(bytes),
    }
}

/// A body that names no content type and opens as an object: the first byte of substance is an
/// object's brace. Blank space in front of it is JSON's own, and no body that starts any other way
/// is one the port reads a name out of.
fn opens_as_object(bytes: &Bytes) -> bool {
    bytes
        .iter()
        .find(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        == Some(&b'{')
}

/// Whether a `Content-Type` is JSON: the type and its parameters read without regard to case, which
/// is how every server writes it. JSON is `application/json` **and every structured type of the
/// `application` tree whose subtype ends in `+json`, with a name in front of the `+`** —
/// `application/vnd.api+json`, `application/geo+json`, `application/problem+json`,
/// `application/ld+json`: those bodies name a model exactly like the first does, and a client of
/// this port writes them. A `+json` with nothing in front of it names no type of anybody's, and a
/// structured suffix of another tree (`text/csv+json`) is not a body this port was ever asked to
/// write JSON in: neither is scanned.
pub(super) fn declares_json(value: &str) -> bool {
    let head = value.split(';').next().unwrap_or(value).trim();
    let Some((tree, subtype)) = head.split_once('/') else {
        return false;
    };
    if !tree.eq_ignore_ascii_case("application") {
        return false;
    }
    subtype.eq_ignore_ascii_case("json")
        || subtype
            .rsplit_once('+')
            .is_some_and(|(name, suffix)| !name.is_empty() && suffix.eq_ignore_ascii_case("json"))
}
