//! What a body costs **counted**, before a byte of it is built into a tree.
//!
//! A body is not the whole of what a request costs the gateway. The conversation identity is
//! parsed out of the bytes into a `serde_json::Value` tree — a node per value, a `String` per
//! object key, a table per object — and the preparation hashes that identity from canonically
//! sorted text of the same tree, and keeps a digest per item of the sequence the prompt is made
//! of. The peak of all of that is what the body budget has to bound (BC-13), and a fixed
//! multiple of the body's bytes does not bound it: `{"messages":[0,0,…]}` puts a whole node's
//! slot behind two bytes of text, and an object of tiny members puts a key, a map entry and an
//! index slot behind six.
//!
//! So the charge is **counted, not guessed**. One pass over the body — a serde visitor that builds
//! no tree and only counts: values, array elements, object members, numbers, key and string bytes
//! and nesting — yields the shape of the tree the parse would build. [`Counted`] turns that shape
//! into bytes with the constants below, each one `size_of` of the real type it stands for plus the
//! container slack the allocation rule of that type allows, and each named for what it pays for.
//! `a_constant_is_never_smaller_than_the_type_it_stands_for` pins the first half of that claim;
//! `the_counted_charge_covers_what_the_parse_actually_builds` measures the second with a counting
//! allocator, over the bodies that are worst case for the shape.
//!
//! The pass is not literally allocation-free, and does not claim to be: serde_json's reader
//! decodes a string that carries an escape into its own scratch vector, which grows by doubling
//! up to the length of the longest decoded string — bounded by the body it is reading, whose bytes
//! the request already holds reserved. What the pass builds is no tree, and it runs **before** the
//! money is promised because its own cost is one pass over bytes that are paid for, and not a copy
//! of what the parse will stand up (M-N1).
//!
//! The count is **never below** what the parse builds, and the two shapes that used to hide under
//! it are charged for what they cost (R-M3-55): an object key the body repeats charges **every**
//! occurrence, because the map keeps one of them and no-one can tell in advance which of them is
//! the larger; and a number is charged by an upper bound of the text the canonical writer writes
//! for it — the fixed [`NUMBER_CANONICAL`], the most any `f64`, `i64` or `u64` canonical form is —
//! and not by the bytes of its input, which is four where `1e15` is written and eighteen where
//! `1000000000000000.0` stands.
//!
//! A body that is not one JSON document is refused, not counted: the pass is the same reading
//! `from_slice` does — the one value, and only blank space behind it — and a body that fails it,
//! one that cannot be read or carries text behind its value, is answered as an unparseable body:
//! no room is asked for a tree, and no parse runs (C-N1).
//!
//! [`Counted::peak`] is the split the preparation spends: the tree and the copies that live and
//! die with it, and the identity that outlives them — one part given back when the tree is
//! dropped, one riding the request's completion, one riding the archive's live context.

use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt;
use std::mem::size_of;

/// The `serde_json::Value` slot of one node: the enum itself, which carries the `String`, `Vec`
/// or `Number` payload inline. An array's header is a `Vec<Value>` (24 bytes) inside this slot,
/// so an array pays no header on top of its node. An object's `serde_json::Map` is an `IndexMap`
/// (`preserve_order` in `Cargo.toml`) and sits **inline** in the slot too — the node is as large
/// as the map — so an object pays its node's slot and the map's own tables, which are
/// [`OBJECT_FLOOR`] and the per-member terms. `a_constant_is_never_smaller_than_the_type_it_stands_for`
/// pins the sizes, and the measured test pins the rest.
const VALUE_NODE: usize = size_of::<serde_json::Value>();

/// One member of an object's `IndexMap`, as the vector of entries stores it: the key's `String`
/// header and the member's `Value`. The member's slot is also counted in [`VALUE_NODE`] for the
/// node itself; charging it twice is the slack this model takes for the entries vector's growth
/// by doubling, and `the_counted_charge_covers_what_the_parse_actually_builds` measures the total.
const KEY_ENTRY: usize = size_of::<(String, serde_json::Value)>();

/// One bucket of an `IndexMap`: the stored hash, the key and the value — the `Bucket` record its
/// entries vector holds, and the widest thing its index table stores is a word of it. A member is
/// charged **two** of these: the record it occupies and the index table's slots, whose capacity
/// is the next group width above nine eighths of the length. The model does not measure the table;
/// it charges the widest record twice and measures that the bound holds.
const BUCKET_ENTRY: usize = size_of::<(usize, String, serde_json::Value)>();

/// The `String` header of an object key, beside the bytes of its text.
const KEY_HEADER: usize = size_of::<String>();

/// The allocator's slack of one small string: glibc hands out a chunk of the requested bytes plus
/// its 8-byte header, rounded up to a multiple of 16, and never under 32 — so a string of `n`
/// bytes costs at most `align16(n + 9) ≤ n + 24` of it, **except** below `n = 8`, where the 32
/// floor is above that. 32 is the one number that covers both, at worst with 8 bytes to spare.
/// The same slack covers the key's text and a string value's.
const STRING_SLACK: usize = 32;

/// The header words of an object's map: `Value::Object` carries the `IndexMap` **inline** (its
/// `Core` is two vectors' headers, plus the builder), so the node's slot already pays for them.
/// This is the model's standing slack per object — the space its first allocations' headers take
/// beside the node — and it is the reason [`OBJECT_FLOOR`] is more than the sum of the records.
const MAP_SLACK: usize = size_of::<serde_json::Map<String, serde_json::Value>>();

/// The floor of an object's first allocation: the map's header words as slack, and the 8 index
/// slots and 4 entry records an `IndexMap` starts its first member with. A body of one-member
/// objects pays this per object, and `the_counted_charge_covers_what_the_parse_actually_builds`
/// measures it.
const OBJECT_FLOOR: usize = MAP_SLACK + 8 * BUCKET_ENTRY + 4 * KEY_ENTRY;

/// The floor of an array's first allocation: `Vec::push` grows by doubling from an empty
/// vector, and serde_json's sequence visitor pushes without a `with_capacity`, so the capacity
/// behind `n` elements is the smallest power of two at least `n`, and no more than double it.
/// Four slots are charged per array (the floor of that growth) and [`ELEMENT_SLACK`] per element.
const ARRAY_FLOOR: usize = 4 * VALUE_NODE;

/// The slack of one array element: the empty half of the capacity its doubling leaves, **plus**
/// the block the last doubling copied out of. Growing a `Vec` to twice its capacity takes a new
/// block and, for as long as the copy lasts, keeps the old one: the peak of an array of `n`
/// elements is its `n` slots, the capacity's other half, and up to the whole of the previous
/// capacity — three slots each, which is what a counting allocator sees and what the measured
/// test pins (R-M3-55).
const ELEMENT_SLACK: usize = 2 * VALUE_NODE;

/// The scratch a canonically sorted write needs per object: the keys of the object collected as
/// references and sorted, [`KEY_SORTED`] bytes each, held while its members are written and so
/// alive at once along the path the writer is standing on. Charged for every member of the tree,
/// which is the upper bound of that path.
const KEY_SORTED: usize = size_of::<&String>();

/// One digest of the identity chain: the 16-hex `String` per item of the sequence, its header
/// plus its chunk. 24 + 32 = 56 is what it really costs; 64 is the rounded number the model
/// spends, and `a_prefix_digest_fits_its_constant` pins it.
pub(crate) const PREFIX_ENTRY: usize = 64;

/// The two digests a context holds beside its chain: the scope hash and, when the caller sent
/// one, the hashed conversation id.
const CONTEXT_DIGESTS: usize = 2 * PREFIX_ENTRY;

/// The header and the allocator's slack of the `text` a string prompt keeps: the string's own
/// bytes are charged as string bytes.
const TEXT_HEADER: usize = KEY_HEADER + STRING_SLACK;

/// The canonical text of the items, written straight from the borrowed tree into one buffer that
/// is reserved to the body's length and reused across the items: a string, a bool, a null and a
/// container's own brackets are written in no more bytes than the body spent on them, so the
/// buffer is one body's bytes and nothing grows. **Numbers are the exception** and are charged
/// beside it by [`NUMBER_CANONICAL`], not by their span.
const CANONICAL_BODY_FACTOR: usize = 1;

/// The most bytes the canonical text of **any** number is: `f64` is written by ryu's shortest
/// form — a sign, at most 17 digits, a dot, an `e`, a sign and at most three digits, which is
/// what `f64::MAX` measures at, 24 bytes — an `i64` is at most 20 (`-9223372036854775808`) and a
/// `u64` at most 20. A number of four input bytes (`1e15`) is therefore written as eighteen, and
/// `-0` as `-0.0`: the span of the body is no bound for it, and the fixed word is.
/// `the_canonical_text_of_a_number_never_exceeds_its_constant` measures the constant over the
/// extremes and a hundred thousand bit patterns, and the counted peak is charged one per number.
const NUMBER_CANONICAL: usize = 24;

/// The scope text the context hash is taken over: `path` and the canonical text of the rest of
/// the document, in one `String`. Its bytes are the body's plus the path's.
const SCOPE_BODY_FACTOR: usize = 1;

/// The room a splice's copy of a body costs, counted from the documents it allocates. The step
/// holds a copy of the body's bytes while it walks them and writes an answer that is the body
/// with one member's value replaced: `body` bytes, then `body + edit` bytes, and the answer's
/// buffer growing by doubling when the edit is longer than the text it replaces — a `String` that
/// runs past its reserved capacity takes a block of twice its length. The peak is therefore the
/// copy of the body plus **twice** the answer, with the allocator's chunks of the small strings
/// (the quoted key, the value's own text) beside them.
///
/// The walk that finds the place allocates nothing: no table of members, no decoded key per
/// member, which is what [`crate::launch::json_keys::set_member`] is for (I-4).
/// `the_splice_charge_covers_the_copy_the_writer_actually_makes` measures the number against the
/// real allocation of a body of 5 000 members.
pub(crate) fn splice_charge(body: usize, edit: usize) -> usize {
    body.saturating_mul(3)
        .saturating_add(edit.saturating_mul(2))
        .saturating_add(2 * STRING_SLACK)
}

/// What the counting pass saw of one body: the shape of the tree a parse of it would build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counted {
    /// The bytes of the body itself.
    pub(crate) body: usize,
    /// The bytes of the request path the scope text is built with.
    pub(crate) path: usize,
    /// Every value of the document, the root included: one `Value` slot each.
    nodes: usize,
    /// Containers, counted by kind.
    arrays: usize,
    objects: usize,
    /// The direct children of every array of the subtree, added up, and the members of every
    /// object. A nested array's children are counted at the parent's level as well, which is
    /// above the length of any one of them: the conservative direction, and the reason a chat
    /// body's content-part arrays over-charge its chain (M-N2).
    elements: usize,
    members: usize,
    /// The decoded bytes of every object key and of every string value.
    key_bytes: usize,
    string_bytes: usize,
    strings: usize,
    /// Every number of the document: one canonical text each, of at most [`NUMBER_CANONICAL`]
    /// bytes, written by the canonical writer.
    numbers: usize,
    /// The deepest nesting the document reaches. Nesting costs the parser stack, which
    /// serde_json bounds at 128 levels (`MAX_DEPTH`, and `a_deep_body_is_refused_by_the_parser`),
    /// and no heap byte of its own.
    depth: usize,
    /// The item count of the sequence the conversation identity is chained over: the charge of
    /// **every** occurrence of the first of `messages`, `input` and `prompt` the body names — an
    /// array's elements, one for a string prompt and for any other single value — and zero when
    /// the body names none of the three.
    sequence: usize,
    /// The bytes of the string prompts the identity keeps whole as its `text`, summed over the
    /// occurrences of the key it reads them from.
    text_bytes: usize,
    /// The kind of the value itself.
    root: Kind,
    /// What each of `messages`, `input` and `prompt` names, in that precedence.
    messages: Named,
    input: Named,
    prompt: Named,
}

/// What the pass saw of the value one of the three sequence keys names. The identity is chained
/// over the **one** value the map keeps, and serde_json's map keeps the last of a repeated key
/// while the pass cannot tell which of them is the larger: so every occurrence is charged, and
/// the sum is the bound (R-M3-55).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Named {
    /// The key's kind, from the first occurrence that has one. `Missing` is the body not naming
    /// the key at all, and presence is what decides the precedence.
    kind: Kind,
    /// The chain items every occurrence of the key costs: an array its elements (one for the
    /// array that is empty, chained as the one value it is), any other value the one item it is.
    sequence: usize,
    /// The bytes every occurrence of the key that is a string costs: the context keeps a string
    /// prompt whole as its `text`.
    text: usize,
}

impl Named {
    /// The body names this key nowhere.
    const NONE: Named = Named {
        kind: Kind::Missing,
        sequence: 0,
        text: 0,
    };
}

/// The kind of one counted value: all the shapes the identity of a request cares about.
/// `Missing` is not a shape of a value — it is the shape of a key the body does not carry, and
/// the precedence of the sequence keys is by presence, so the two are kept apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    /// A key the body does not name, and no value's kind.
    #[default]
    Missing,
    /// An object, a number, a bool or a null: a value the chain holds as the one item it is.
    Other,
    Array,
    String,
}

impl Counted {
    /// The zero charge: the pass counted nothing. A body that is not one JSON document does not
    /// come back from [`count`] as this one — it is refused with [`CountError`], and the
    /// preparation answers it as an unparseable body, building no tree and asking no room of a
    /// tree (C-N1) — it is the zero value the pass's arithmetic starts from.
    const NOTHING: Counted = Counted {
        body: 0,
        path: 0,
        nodes: 0,
        arrays: 0,
        objects: 0,
        elements: 0,
        members: 0,
        key_bytes: 0,
        string_bytes: 0,
        strings: 0,
        numbers: 0,
        depth: 0,
        sequence: 0,
        text_bytes: 0,
        root: Kind::Missing,
        messages: Named::NONE,
        input: Named::NONE,
        prompt: Named::NONE,
    };

    /// The shape the identity is built from, for the tests that pin the pass against what
    /// `RequestContext::from_request` really builds: the chain's length, the bytes of a string
    /// prompt, the node count and the deepest nesting.
    #[cfg(test)]
    pub(crate) fn shape(&self) -> (usize, usize, usize, usize) {
        (self.sequence, self.text_bytes, self.nodes, self.depth)
    }

    /// The bytes of the tree and of everything the preparation holds and drops with it: the
    /// `Value` tree, the canonical writer's buffer and its key scratch, the canonical text of
    /// every number, the scope text, and one copy of the identity — the copy the archive's capture
    /// makes while the tree stands.
    pub(crate) fn tree(&self) -> usize {
        let tree = self
            .nodes
            .saturating_mul(VALUE_NODE)
            .saturating_add(self.arrays.saturating_mul(ARRAY_FLOOR))
            .saturating_add(self.elements.saturating_mul(ELEMENT_SLACK))
            .saturating_add(self.objects.saturating_mul(OBJECT_FLOOR))
            .saturating_add(
                self.members
                    .saturating_mul(KEY_ENTRY + 2 * BUCKET_ENTRY + KEY_HEADER + STRING_SLACK),
            )
            .saturating_add(self.key_bytes)
            .saturating_add(
                self.string_bytes
                    .saturating_add(self.strings.saturating_mul(STRING_SLACK)),
            );
        let writing = self
            .body
            .saturating_mul(CANONICAL_BODY_FACTOR + SCOPE_BODY_FACTOR)
            .saturating_add(self.path)
            .saturating_add(self.members.saturating_mul(KEY_SORTED))
            .saturating_add(self.numbers.saturating_mul(NUMBER_CANONICAL));
        tree.saturating_add(writing).saturating_add(self.retained())
    }

    /// The bytes of **one** copy of the identity the request keeps after the tree is gone: the
    /// digest chain, the whole text of a string prompt, and the scope and caller digests.
    pub(crate) fn retained(&self) -> usize {
        self.sequence
            .saturating_mul(PREFIX_ENTRY)
            .saturating_add(if self.text_bytes == 0 {
                0
            } else {
                self.text_bytes.saturating_add(TEXT_HEADER)
            })
            .saturating_add(CONTEXT_DIGESTS)
    }

    /// The whole of the peak of one preparation: the tree with what lives and dies beside it, and
    /// the two copies of the identity that outlive the tree — the one the request's completion
    /// carries and the one the archive's live context carries.
    pub(crate) fn peak(&self) -> usize {
        self.tree()
            .saturating_add(self.retained().saturating_mul(2))
    }

    /// The three parts of [`Self::peak`], in the order the guards hand them back: the tree's part
    /// — [`Self::tree`], which already carries the transient copy the preparation makes of the
    /// identity — then the completion's, then the archive's. The three sum to [`Self::peak`].
    pub(crate) fn parts(&self) -> (usize, usize, usize) {
        (self.tree(), self.retained(), self.retained())
    }
}

/// One object key, counted and named, never built: the pass reads the key's bytes and which of
/// the three keys the identity sequence is read from it is, and copies nothing.
#[derive(Clone, Copy, Debug, Default)]
struct Key {
    bytes: usize,
    name: Name,
}

/// Which of the keys the conversation sequence is read from an object member is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Name {
    #[default]
    None,
    Messages,
    Input,
    Prompt,
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(KeyCount)
    }
}

struct KeyCount;

impl<'de> Visitor<'de> for KeyCount {
    type Value = Key;
    fn expecting(&self, form: &mut fmt::Formatter<'_>) -> fmt::Result {
        form.write_str("an object key, counted")
    }
    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Key, E> {
        Ok(Key {
            bytes: v.len(),
            name: named(v),
        })
    }
    fn visit_borrowed_str<E: serde::de::Error>(self, v: &'de str) -> Result<Key, E> {
        self.visit_str(v)
    }
    fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Key, E> {
        self.visit_str(&v)
    }
    fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> Result<Key, E> {
        Ok(Key {
            bytes: v.len(),
            name: Name::None,
        })
    }
    fn visit_byte_buf<E: serde::de::Error>(self, v: Vec<u8>) -> Result<Key, E> {
        self.visit_bytes(&v)
    }
}

/// The name of the sequence key `v` is, if it is one.
fn named(v: &str) -> Name {
    match v {
        "messages" => Name::Messages,
        "input" => Name::Input,
        "prompt" => Name::Prompt,
        _ => Name::None,
    }
}

impl Counted {
    /// The counts of one node that is not a container.
    fn scalar(root: Kind, string_bytes: usize) -> Self {
        Counted {
            nodes: 1,
            depth: 1,
            root,
            string_bytes,
            strings: usize::from(root == Kind::String),
            ..Self::NOTHING
        }
    }

    /// The counts of one number: the node it is, and the canonical text the writer makes of it,
    /// which its span does not bound ([`NUMBER_CANONICAL`]).
    fn number() -> Self {
        Counted {
            numbers: 1,
            ..Self::scalar(Kind::Other, 0)
        }
    }

    /// The counts of a subtree, added into the parent that holds it.
    fn merge(&mut self, item: Counted) {
        self.nodes = self.nodes.saturating_add(item.nodes);
        self.arrays = self.arrays.saturating_add(item.arrays);
        self.objects = self.objects.saturating_add(item.objects);
        self.elements = self.elements.saturating_add(item.elements);
        self.members = self.members.saturating_add(item.members);
        self.key_bytes = self.key_bytes.saturating_add(item.key_bytes);
        self.string_bytes = self.string_bytes.saturating_add(item.string_bytes);
        self.strings = self.strings.saturating_add(item.strings);
        self.numbers = self.numbers.saturating_add(item.numbers);
        self.depth = self.depth.max(item.depth.saturating_add(1));
    }

    /// What one occurrence of one of the three sequence keys at the top level costs: its kind, and
    /// the chain and the kept text of its value. Presence decides the precedence, as
    /// `messages.or(input)` does, and **every** occurrence of the name is charged (R-M3-55): the
    /// map keeps the last value of a repeated key and drops the others, and the sum over the
    /// occurrences is the bound that does not depend on which of them the body meant to win.
    fn note(&mut self, name: Name, value: &Counted) {
        let slot = match name {
            Name::None => return,
            Name::Messages => &mut self.messages,
            Name::Input => &mut self.input,
            Name::Prompt => &mut self.prompt,
        };
        if slot.kind == Kind::Missing {
            slot.kind = value.root;
        }
        // An empty array is chained as the one value it is, and so is any value that is neither
        // an array nor a string; an array of items is chained over them.
        slot.sequence = slot.sequence.saturating_add(match value.root {
            Kind::Array => value.elements.max(1),
            _ => 1,
        });
        slot.text = slot.text.saturating_add(if value.root == Kind::String {
            value.string_bytes
        } else {
            0
        });
    }

    /// The length of the chain the identity is built from, and the text a string prompt keeps: the
    /// sum over every occurrence of the key the precedence selects.
    fn finish(&mut self) {
        // The precedence is by name, not by the order the body writes the keys in: `from_request`
        // removes `messages`, then `input`, then `prompt`, and chains the first that is there.
        let named = [self.messages, self.input, self.prompt]
            .into_iter()
            .find(|named| named.kind != Kind::Missing)
            .unwrap_or(Named::NONE);
        // No sequence key at all: the chain is empty, and only a caller id makes the request an
        // identity the archive can use.
        self.sequence = named.sequence;
        self.text_bytes = named.text;
    }
}

/// The visitor of the counting pass: it builds nothing, and counts what a parse of the same bytes
/// would build.
struct Counting {
    /// The map being visited is the body's top level, where the sequence keys live.
    top: bool,
}

impl<'de> Visitor<'de> for Counting {
    type Value = Counted;
    fn expecting(&self, form: &mut fmt::Formatter<'_>) -> fmt::Result {
        form.write_str("a JSON value, counted and not built")
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<Counted, E> {
        Ok(Counted::scalar(Kind::Other, 0))
    }
    fn visit_none<E: serde::de::Error>(self) -> Result<Counted, E> {
        Ok(Counted::scalar(Kind::Other, 0))
    }
    fn visit_bool<E: serde::de::Error>(self, _value: bool) -> Result<Counted, E> {
        Ok(Counted::scalar(Kind::Other, 0))
    }
    fn visit_i64<E: serde::de::Error>(self, _value: i64) -> Result<Counted, E> {
        Ok(Counted::number())
    }
    fn visit_u64<E: serde::de::Error>(self, _value: u64) -> Result<Counted, E> {
        Ok(Counted::number())
    }
    fn visit_f64<E: serde::de::Error>(self, _value: f64) -> Result<Counted, E> {
        Ok(Counted::number())
    }
    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Counted, E> {
        Ok(Counted::scalar(Kind::String, value.len()))
    }
    fn visit_borrowed_str<E: serde::de::Error>(self, value: &'de str) -> Result<Counted, E> {
        self.visit_str(value)
    }
    fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Counted, E> {
        self.visit_str(&value)
    }
    fn visit_bytes<E: serde::de::Error>(self, value: &[u8]) -> Result<Counted, E> {
        Ok(Counted::scalar(Kind::String, value.len()))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Counted, A::Error> {
        let mut seen = Counted {
            nodes: 1,
            arrays: 1,
            depth: 1,
            root: Kind::Array,
            ..Counted::NOTHING
        };
        while let Some(item) = seq.next_element::<Counted>()? {
            seen.elements += 1;
            seen.merge(item);
        }
        Ok(seen)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Counted, A::Error> {
        let mut seen = Counted {
            nodes: 1,
            objects: 1,
            depth: 1,
            root: Kind::Other,
            ..Counted::NOTHING
        };
        while let Some(key) = map.next_key::<Key>()? {
            let value = map.next_value::<Counted>()?;
            seen.members += 1;
            seen.key_bytes += key.bytes;
            if self.top {
                seen.note(key.name, &value);
            }
            seen.merge(value);
        }
        Ok(seen)
    }
}

impl<'de> Deserialize<'de> for Counted {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(Counting { top: false })
    }
}

/// The refusal of a body by the counting pass, its one error (C-N1): the bytes are not one JSON
/// document — they cannot be read, or they carry non-blank text behind their value. A body the
/// pass refuses builds no tree and takes no room of the body budget: the preparation answers it
/// as an unparseable body, as a body the archive cannot parse does today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the body is not one JSON document")]
pub(crate) enum CountError {
    NotDocument,
}

/// The one allocation-free pass over the body of a request: what a parse of these bytes into a
/// tree would cost, counted from the shape of the document. `path` is the request path, which
/// the scope hash of the identity is written with. The pass is the same reading `from_slice`
/// does — the one value, and only blank space behind it — and a body that fails it is refused
/// with [`CountError`], not counted: the parse that would build a tree from it fails, and a
/// refusal stands up nothing.
pub(crate) fn count(body: &[u8], path: &str) -> Result<Counted, CountError> {
    let mut reader = serde_json::Deserializer::from_slice(body);
    let mut counted = reader
        .deserialize_any(Counting { top: true })
        .and_then(|counted| reader.end().map(|()| counted))
        .map_err(|_| CountError::NotDocument)?;
    counted.body = body.len();
    counted.path = path.len();
    counted.finish();
    Ok(counted)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every constant of this model is `size_of` of the type it stands for, or more: the half of
    /// the claim that the counted charge is not under the tree. The container slack each one
    /// states is the second half, and `the_counted_charge_covers_what_the_parse_actually_builds`
    /// measures that against the allocations of the real parse.
    #[test]
    fn a_constant_is_never_smaller_than_the_type_it_stands_for() {
        assert_eq!(VALUE_NODE, size_of::<serde_json::Value>());
        assert_eq!(KEY_ENTRY, size_of::<(String, serde_json::Value)>());
        assert_eq!(
            BUCKET_ENTRY,
            size_of::<(usize, String, serde_json::Value)>(),
            "an IndexMap bucket is its hash, its key and its value"
        );
        assert_eq!(KEY_HEADER, size_of::<String>());
        assert_eq!(KEY_SORTED, size_of::<&String>());
        // A node's slot carries the header of an array it is (a `Vec<Value>` fits inside it) **and**
        // the `IndexMap` of an object it is: with `preserve_order` the map is inline, not boxed, so
        // the node is as large as the map and `MAP_SLACK` is the model's slack beside it, not a box.
        assert!(VALUE_NODE >= size_of::<Vec<serde_json::Value>>());
        assert!(
            VALUE_NODE >= size_of::<serde_json::Map<String, serde_json::Value>>(),
            "an object node carries its map inline"
        );
        assert!(VALUE_NODE >= size_of::<String>());
        assert!(
            KEY_ENTRY >= size_of::<(String, serde_json::Value)>(),
            "one member of the map's entries, beside its hash"
        );
        // The allocator's chunk of a small string: align16(n + 9) with a minimum of 32, of which
        // the header of the `String` that points at it is 24 — and the 16-hex digest text plus its
        // NUL is 17, so a chunk of 32 and a header of 24 is the pair `PREFIX_ENTRY` stands for.
        assert!(PREFIX_ENTRY >= size_of::<String>() + 32);
        // The 32-byte floor of glibc's chunk is above `n + 24` for a string under eight bytes,
        // which is why the slack is 32 and not 24 (M-N3).
        assert_eq!(STRING_SLACK, 32);
        // The allocation rules the model's floors stand for are constants of this module, and
        // are checked at compile time: a floor that stops covering its rule does not build.
        const {
            assert!(OBJECT_FLOOR >= MAP_SLACK + 8 * BUCKET_ENTRY + 4 * KEY_ENTRY);
            assert!(ARRAY_FLOOR >= 4 * VALUE_NODE);
            assert!(STRING_SLACK >= 32);
            assert!(ELEMENT_SLACK >= 2 * VALUE_NODE);
            assert!(NUMBER_CANONICAL >= 24);
            assert!(CANONICAL_BODY_FACTOR + SCOPE_BODY_FACTOR >= 2);
        }
    }

    /// What one digest of the chain really costs, against the constant that pays for it: the
    /// 16-hex text of the identity's running hash, its `String` header, and the allocator's chunk
    /// of it — with the smallest string the model can be handed (of 0 bytes) beside it.
    #[test]
    fn a_prefix_digest_fits_its_constant() {
        let context = crate::conversation_cache::RequestContext::from_request(
            "/v1/chat/completions",
            None,
            br#"{"messages":[{"role":"user","content":"hi"},{"role":"user","content":"ho"}]}"#,
        )
        .expect("a document the identity is built from");
        let digest = context.a_digest_of_the_chain();
        assert_eq!(digest.len(), 16, "the chain's digests are 16 hex digits");
        assert!(
            PREFIX_ENTRY >= size_of::<String>() + 32,
            "the header of the `String` and the chunk of a 17-byte text, of which 32 is the floor"
        );
        // The 32-byte floor of glibc's chunk is above `n + 24` for a string under eight bytes,
        // which is why the slack is 32 and not 24 (M-N3): every length the model can price.
        for bytes in 0..=512usize {
            let chunk = (bytes + 9).next_multiple_of(16).max(32);
            assert!(
                bytes + STRING_SLACK >= chunk,
                "a string of {bytes} bytes is served by a chunk of {chunk}, within its text plus \
                 the slack"
            );
        }
    }

    /// A number's canonical text is what the writer pays for, and it is longer than the bytes that
    /// were parsed: `1e15` is eighteen, `-0` is four, and `f64::MAX` is the widest of all. The
    /// constant is the bound of every `f64`, `i64` and `u64` serde_json can write, measured over
    /// the extremes and over a hundred thousand bit patterns (R-M3-55).
    #[test]
    fn the_canonical_text_of_a_number_never_exceeds_its_constant() {
        let mut longest = 0usize;
        let mut widest = String::new();
        let mut numbers = vec![
            serde_json::Value::from(f64::MAX),
            serde_json::Value::from(f64::MIN),
            serde_json::Value::from(f64::EPSILON),
            serde_json::Value::from(-f64::EPSILON),
            serde_json::Value::from(5e-324),
            serde_json::Value::from(-5e-324),
            serde_json::Value::from(1e15),
            serde_json::Value::from(1e16),
            serde_json::Value::from(1e308),
            serde_json::Value::from(1e-308),
            serde_json::Value::from(9_007_199_254_740_993.0),
            serde_json::Value::from(0.0),
            serde_json::Value::from(-0.0),
            serde_json::Value::from(i64::MIN),
            serde_json::Value::from(i64::MAX),
            serde_json::Value::from(u64::MAX),
            serde_json::Value::from(0),
        ];
        // Every extreme spelled the way a body spells it, not the way a `Value` is built.
        for text in [
            "1e15",
            "-1e15",
            "1E+308",
            "5e-324",
            "0e0",
            "-0",
            "0.0",
            "18446744073709551615",
            "-9223372036854775808",
            "9007199254740993",
            "1.7976931348623157e308",
        ] {
            let value: serde_json::Value =
                serde_json::from_str(text).expect("the literal is a number");
            numbers.push(value);
        }
        // A walk over the exponent and mantissa space ryu chooses its shortest form from.
        let mut bits = 0x1234_5678_9abc_def0u64;
        for _ in 0..100_000 {
            bits ^= bits << 13;
            bits ^= bits >> 7;
            bits ^= bits << 17;
            let value = f64::from_bits(bits & ((1u64 << 63) - 1));
            if value.is_finite() {
                numbers.push(serde_json::Value::from(value));
            }
        }
        for value in &numbers {
            let text = serde_json::to_string(value).expect("a number writes");
            if text.len() > longest {
                longest = text.len();
                widest = text;
            }
        }
        assert!(
            longest <= NUMBER_CANONICAL,
            "the widest canonical text of {} numbers is {longest} ({widest}), within the \
             {NUMBER_CANONICAL} the model charges for one",
            numbers.len()
        );
        // The shape the constant is there for: a body of four-byte numbers the writer lengthens.
        let body = format!(r#"{{"x":[{}]}}"#, vec!["1e15"; 40_000].join(",")).into_bytes();
        let counted = count(&body, "/completion").expect("the body is one JSON document");
        assert_eq!(
            counted.numbers, 40_000,
            "every number of the body is counted"
        );
        assert!(
            counted.tree() >= 40_000 * NUMBER_CANONICAL,
            "the writing term carries a canonical text per number"
        );
    }

    /// Every occurrence of a key the body repeats is charged (R-M3-55): the map keeps one value —
    /// serde_json's insert replaces in place, so the last — and the pass cannot tell which of them
    /// the chain will be built from, so the sum of them is the bound. The mirror shape, an array
    /// first and a long string last, is the same charge seen from the other side.
    #[test]
    fn a_duplicate_sequence_key_charges_every_occurrence() {
        for (name, body, items, text) in [
            // A string first, an array of 400 last: counted by the **first** kind, the chain of
            // the value the map kept was invisible to the model (the I-N2 hole).
            (
                "string-then-array",
                format!(
                    r#"{{"messages":"","messages":[{}]}}"#,
                    vec!["0"; 400].join(",")
                ),
                401,
                0,
            ),
            // An array first, a long string last: the kept text of the last is what the context
            // holds, and the sum covers it.
            (
                "array-then-string",
                format!(r#"{{"prompt":[],"prompt":"{}"}}"#, "u".repeat(500)),
                2,
                500,
            ),
            // The same key three times, all arrays, and the middle one the longest.
            (
                "three-times",
                format!(
                    r#"{{"messages":[{}],"messages":[{}],"messages":[{}]}}"#,
                    ["0"; 10].join(","),
                    vec!["0"; 300].join(","),
                    ["0"; 1].join(",")
                ),
                311,
                0,
            ),
        ] {
            let counted =
                count(body.as_bytes(), "/v1/chat/completions").expect("the body is a document");
            let (sequence, text_bytes, _, _) = counted.shape();
            assert_eq!(
                (sequence, text_bytes),
                (items, text),
                "{name}: every occurrence is charged, not the first kind and not the last"
            );
            let context = crate::conversation_cache::RequestContext::from_request(
                "/v1/chat/completions",
                None,
                body.as_bytes(),
            )
            .expect("the body is a document the identity is built from");
            assert!(
                sequence >= context.chain_len(),
                "{name}: counted {sequence} items, and the chain the identity built is {}",
                context.chain_len()
            );
            assert!(
                text_bytes >= context.kept_text(),
                "{name}: counted {text_bytes} text bytes, and the context keeps {}",
                context.kept_text()
            );
        }
    }

    /// The shapes that broke a fixed multiplier and the shapes that hid under the count, and the
    /// peak each really reaches: the counted charge of the same body is never under it. Measured
    /// with the counting allocator (`testkit::alloc`), which sees the requested sizes and not the
    /// allocator's chunks, so the slack the constants carry is what closes the gap. The last four
    /// rows are R-M3-55's: the alignment the array's doubling leaves, the repeated key whose kind
    /// the model used to read from the wrong occurrence, the number whose canonical text is longer
    /// than its span, and the prompt the map keeps as a string after an array of the same name.
    #[test]
    fn the_counted_charge_covers_what_the_parse_actually_builds() {
        for (name, body) in [
            // One node behind two bytes of text: the shape a fixed 8x lost by a factor of ten.
            (
                "scalars",
                format!(r#"{{"messages":[{}]}}"#, vec!["0"; 50_000].join(",")),
            ),
            // One key, one entry, one bucket, one node behind nine bytes of text.
            (
                "objects",
                format!("[{}]", vec![r#"{"a":0}"#; 5_000].join(",")),
            ),
            // A chain of containers: every level is an array whose capacity is four slots.
            ("deep", deep_chain(120, 500)),
            // One long string, the shape a multiplier overpays for and this model charges twice:
            // the tree's copy of it and the canonical text written from it.
            (
                "text",
                format!(r#"{{"messages":"{}"}}"#, "u".repeat(200_000)),
            ),
            // The array whose length is one past a power of two: the doubling lands on twice the
            // elements, the thinnest margin the shape has (2**16 + 1 items of `0`).
            (
                "worst-alignment",
                format!(r#"{{"x":[{}]}}"#, vec!["0"; 65_537].join(",")),
            ),
            // The key the body repeats, the second value an array of 40 000 items the map keeps.
            (
                "duplicate-key",
                format!(
                    r#"{{"messages":"","messages":[{}]}}"#,
                    vec!["0"; 40_000].join(",")
                ),
            ),
            // Four bytes of number, eighteen of canonical text: the span is no bound for it.
            (
                "number-expansion",
                format!(r#"{{"messages":[{}]}}"#, vec!["1e15"; 40_000].join(",")),
            ),
            // The same, with no sequence key: only the scope text of the numbers is written.
            (
                "numbers-in-scope",
                format!(
                    r#"{{"a":[{}],"b":{}}}"#,
                    vec!["1e-300"; 20_000].join(","),
                    "1e308"
                ),
            ),
            // A string prompt the map keeps after an array of the same name: the whole text is
            // kept, and the chain has its one digest.
            (
                "duplicate-string",
                format!(r#"{{"prompt":[],"prompt":"{}"}}"#, "u".repeat(100_000)),
            ),
        ] {
            let body = body.into_bytes();
            let counted = count(&body, "/v1/chat/completions")
                .unwrap_or_else(|error| panic!("{name}: the body is a document: {error:?}"));
            let expected = counted.tree();
            let bytes = body.clone();
            let ((), peak) = crate::testkit::measured(move || {
                let context = crate::conversation_cache::RequestContext::from_request(
                    "/v1/chat/completions",
                    None,
                    &bytes,
                );
                // The context is dropped inside the window, so the whole of what the
                // preparation built — tree, copies, chain — stands in the peak.
                drop(context);
                drop(bytes);
            });
            assert!(
                expected >= peak,
                "{name}: the counted peak of {} body bytes is {expected}, and the parse built {peak}",
                body.len()
            );
        }
    }

    /// The splice's counted charge, pinned against the allocation the walk and the copy really
    /// make (I-4): a body of many tiny members is written one member by, and the peak of that
    /// edit is the body's two copies — the table of members the general writer builds was many
    /// times more, and was charged nothing beside one copy of the body.
    #[test]
    fn the_splice_charge_covers_the_copy_the_writer_actually_makes() {
        let body = format!("{{{}\"prompt\":\"hi\"}}", r#""a":1,"#.repeat(5_000));
        let value = "7".to_string();
        let edit = format!(r#"{{"id_slot":{value}}}"#);
        let charged = splice_charge(body.len(), edit.len());
        let bytes = body.clone().into_bytes();
        let ((), peak) = crate::testkit::measured(move || {
            // The copy the step makes of the body, and the answer the walk writes out.
            let text = bytes.to_owned();
            let out = crate::launch::json_keys::set_member(
                std::str::from_utf8(&text).unwrap_or_default(),
                "id_slot",
                &value,
            );
            drop(out);
            drop(text);
        });
        assert!(
            charged >= peak,
            "the splice charges {charged} for an edit that built {peak} of a {}-byte body",
            body.len()
        );
        // What the walk does **not** build: one `Member` and one decoded key `String` per
        // member, plus the vector's doubling. That is the shape the charge is bounded by.
        type Member = (String, std::ops::Range<usize>);
        let table = 5_000 * (size_of::<Member>() + 24 + 16);
        assert!(
            table > body.len(),
            "a table of these members is {table}, more than the body of {} it is built from",
            body.len()
        );
    }

    /// `[[[["0"]]]]` chained `chains` times, `levels` deep.
    fn deep_chain(levels: usize, chains: usize) -> String {
        let one = format!("{}\"0\"{}", "[".repeat(levels), "]".repeat(levels));
        format!(
            r#"{{"messages":[{}]}}"#,
            (0..chains)
                .map(|_| one.as_str())
                .collect::<Vec<_>>()
                .join(",")
        )
    }

    /// Every node of a tree the parse really built: the number the counting pass is pinned to.
    fn tree_nodes(value: &serde_json::Value) -> usize {
        1 + match value {
            serde_json::Value::Array(items) => items.iter().map(tree_nodes).sum::<usize>(),
            serde_json::Value::Object(map) => map.values().map(tree_nodes).sum::<usize>(),
            _ => 0,
        }
    }

    /// The counting pass reads the body the way the parse does, and agrees with it at every
    /// depth: a body the parser refuses is a body that builds no tree, and the count refuses
    /// it as well. That agreement is what makes the count safe to charge from — the pass
    /// never promises room for a document the parse will not stand up, and never refuses one
    /// it will.
    #[test]
    fn a_deep_body_is_refused_by_the_parser_and_the_count_alike() {
        for depth in [1usize, 20, 40, 60, 80, 100, 120, 126, 127, 128, 200, 400] {
            let body = format!(
                r#"{{"messages":{}}}"#,
                "[".repeat(depth) + &"]".repeat(depth)
            );
            let parsed: Result<serde_json::Value, _> = serde_json::from_slice(body.as_bytes());
            let counted = count(body.as_bytes(), "/completion");
            assert_eq!(
                parsed.is_ok(),
                counted.is_ok(),
                "depth {depth}: the count and the parse agree about the document"
            );
            if let (Ok(tree), Ok(counted)) = (&parsed, &counted) {
                assert_eq!(
                    counted.nodes,
                    tree_nodes(tree),
                    "depth {depth}: the count sees every node the tree has"
                );
                assert!(counted.tree() >= depth * ARRAY_FLOOR);
            }
        }
        // The bound itself: past it, no tree, and no charge.
        let deep = format!(r#"{{"messages":{}}}"#, "[".repeat(200) + &"]".repeat(200));
        let parsed: Result<serde_json::Value, _> = serde_json::from_slice(deep.as_bytes());
        assert!(parsed.is_err(), "the parse that would build the tree fails");
        assert!(
            count(deep.as_bytes(), "/completion").is_err(),
            "the count refuses the body the parse refuses it"
        );
    }

    /// A body that is no document at all is refused by the count, and answered as an
    /// unparseable body: a multipart upload, a truncated object, a stray byte, or text
    /// behind the value. The tree parse that would follow fails on it and stands up no
    /// memory, and the refusal stands up nothing beside it — no charge, and no room of a
    /// tree the preparation asks for (C-N1).
    #[test]
    fn a_body_that_is_no_document_is_refused_by_the_count() {
        for body in [
            "",
            "not json at all",
            "--boundary\r\nContent-Disposition: form-data\r\n\r\n",
            r#"{"messages":"#,
            r#"{"messages":[0]} extra"#,
        ] {
            assert!(
                count(body.as_bytes(), "/completion").is_err(),
                "{body:?}: not one JSON document"
            );
        }
    }

    /// The chain the identity is built from, counted: the same length `from_request` builds, for
    /// every shape of the three keys and their precedence. Each body here names each of its keys
    /// **once**, which is where the count is exact; a body that repeats one is
    /// `a_duplicate_sequence_key_charges_every_occurrence`, where the charge is above the chain by
    /// the occurrences the map dropped.
    #[test]
    fn the_counted_chain_is_the_one_the_identity_is_built_from() {
        for (body, items, text) in [
            (r#"{"messages":[{"role":"user"},{"role":"user"}]}"#, 2, 0),
            (r#"{"messages":[]}"#, 1, 0),
            (r#"{"messages":null}"#, 1, 0),
            (r#"{"messages":7}"#, 1, 0),
            (r#"{"input":[1,2,3,4]}"#, 4, 0),
            (r#"{"prompt":"a long prompt of 25 chars"}"#, 1, 25),
            // The precedence is by name, and it is presence that decides: `messages` wins over a
            // longer `prompt` written first, and an empty `messages` wins over an `input`.
            (r#"{"prompt":"hello","messages":[1,2]}"#, 2, 0),
            (r#"{"input":[1,2,3],"messages":""}"#, 1, 0),
            (r#"{"prompt":[1,2,3]}"#, 3, 0),
            (r#"{"model":"m"}"#, 0, 0),
        ] {
            let counted =
                count(body.as_bytes(), "/v1/chat/completions").expect("the body is a document");
            let (sequence, text_bytes, _, _) = counted.shape();
            assert_eq!(
                (sequence, text_bytes),
                (items, text),
                "{body}: counted chain {sequence} items and {text_bytes} text bytes"
            );
            let Ok(context) = crate::conversation_cache::RequestContext::from_request(
                "/v1/chat/completions",
                None,
                body.as_bytes(),
            ) else {
                continue;
            };
            assert_eq!(
                context.chain_len(),
                items,
                "{body}: the charge counts the chain the context builds"
            );
            assert_eq!(
                context.kept_text(),
                text,
                "{body}: the charge counts the text the context keeps"
            );
        }
    }

    /// The charge of an ordinary request is near what it costs, not a multiple of it: a chat body
    /// of a few KB is bounded by the tree's own bytes and pays for nothing else. The bound is a
    /// ratio, and the ratio is the reason the cap still admits real traffic.
    #[test]
    fn an_ordinary_body_is_charged_near_what_it_costs() {
        let body = format!(
            r#"{{"model":"m","messages":[{}],"stream":true}}"#,
            (0..40)
                .map(|i| format!(r#"{{"role":"user","content":"a message of about 40 b {i}"}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        let counted =
            count(body.as_bytes(), "/v1/chat/completions").expect("the body is one JSON document");
        let bytes = body.into_bytes();
        let ((), peak) = crate::testkit::measured(move || {
            let context = crate::conversation_cache::RequestContext::from_request(
                "/v1/chat/completions",
                None,
                &bytes,
            );
            drop(context);
            drop(bytes);
        });
        assert!(
            counted.peak() >= peak,
            "the counted peak {peak} is not under the {} it bounds",
            counted.peak()
        );
        assert!(
            counted.peak() <= 12 * peak,
            "{} charges an ordinary body of {} at most twelve times what it costs: the cap has to \
             stay reachable",
            counted.peak(),
            peak
        );
    }
}
