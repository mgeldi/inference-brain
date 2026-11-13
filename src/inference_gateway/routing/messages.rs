//! The read of a chat body's `messages` member into a [`MessagesCheck`] (WIN-191), in the same
//! single visit as the scan's other fields: each message's `role` is read, every other member
//! (the content above all) is read past and built into nothing. Start at [`MessagesValue`].

use super::scan::ModelValue;
use crate::protocol::chat::{ChatRole, MessagesCheck};
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt;

/// The value of the `messages` member, as the check it passes or fails. Any JSON value is read:
/// a value of the wrong shape is a refusal of the chat route, not a body the port cannot read.
pub(super) struct MessagesValue(pub(super) MessagesCheck);

impl<'de> Deserialize<'de> for MessagesValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(List).map(Self)
    }
}

/// The visitor of the list: every element is one [`Message`], and anything but a list is
/// `NotAList`.
struct List;

impl<'de> Visitor<'de> for List {
    type Value = MessagesCheck;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list of messages")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<MessagesCheck, A::Error> {
        let mut count = 0_usize;
        let mut all_valid = true;
        while let Some(Message(valid)) = seq.next_element::<Message>()? {
            count += 1;
            all_valid &= valid;
        }
        Ok(match (count, all_valid) {
            (0, _) => MessagesCheck::Empty,
            (_, true) => MessagesCheck::Valid,
            (_, false) => MessagesCheck::BadMessage,
        })
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<MessagesCheck, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(MessagesCheck::NotAList)
    }

    fn visit_bool<E: serde::de::Error>(self, _value: bool) -> Result<MessagesCheck, E> {
        Ok(MessagesCheck::NotAList)
    }

    fn visit_i64<E: serde::de::Error>(self, _value: i64) -> Result<MessagesCheck, E> {
        Ok(MessagesCheck::NotAList)
    }

    fn visit_u64<E: serde::de::Error>(self, _value: u64) -> Result<MessagesCheck, E> {
        Ok(MessagesCheck::NotAList)
    }

    fn visit_f64<E: serde::de::Error>(self, _value: f64) -> Result<MessagesCheck, E> {
        Ok(MessagesCheck::NotAList)
    }

    fn visit_str<E: serde::de::Error>(self, _value: &str) -> Result<MessagesCheck, E> {
        Ok(MessagesCheck::NotAList)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<MessagesCheck, E> {
        Ok(MessagesCheck::NotAList)
    }
}

/// One element of the list: whether it is an object whose `role` the chat API has.
struct Message(bool);

impl<'de> Deserialize<'de> for Message {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(MessageVisitor).map(Self)
    }
}

struct MessageVisitor;

impl<'de> Visitor<'de> for MessageVisitor {
    type Value = bool;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a message")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
        let mut known = false;
        while let Some(RoleKey(is_role)) = map.next_key::<RoleKey>()? {
            if is_role {
                let role = map.next_value::<ModelValue>()?.into_text();
                known = role.as_deref().and_then(ChatRole::parse).is_some();
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(known)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<bool, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(false)
    }

    fn visit_bool<E: serde::de::Error>(self, _value: bool) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_i64<E: serde::de::Error>(self, _value: i64) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_u64<E: serde::de::Error>(self, _value: u64) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_f64<E: serde::de::Error>(self, _value: f64) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_str<E: serde::de::Error>(self, _value: &str) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<bool, E> {
        Ok(false)
    }
}

/// A key of a message: whether it is `role`, with no key kept.
struct RoleKey(bool);

impl<'de> Deserialize<'de> for RoleKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(RoleKeyVisitor).map(Self)
    }
}

struct RoleKeyVisitor;

impl<'de> Visitor<'de> for RoleKeyVisitor {
    type Value = bool;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a key of a message")
    }

    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<bool, E> {
        Ok(key == "role")
    }
}

#[cfg(test)]
mod tests {
    use super::super::scan::scan;
    use crate::protocol::chat::MessagesCheck;

    fn messages(body: &str) -> MessagesCheck {
        let scan = scan(body.as_bytes());
        assert!(!scan.malformed, "{body}");
        scan.messages
    }

    #[test]
    fn the_messages_of_a_chat_body_are_read_for_their_roles() {
        assert_eq!(messages(r#"{"model":"m"}"#), MessagesCheck::Absent);
        assert_eq!(
            messages(r#"{"messages":[{"role":"user","content":"hi"}]}"#),
            MessagesCheck::Valid
        );
        assert_eq!(messages(r#"{"messages":[]}"#), MessagesCheck::Empty);
        assert_eq!(messages(r#"{"messages":"hi"}"#), MessagesCheck::NotAList);
        assert_eq!(messages(r#"{"messages":{"a":1}}"#), MessagesCheck::NotAList);
        for bad in [
            r#"{"messages":[{"role":"bogus","content":"hi"}]}"#,
            r#"{"messages":[{"content":"hi"}]}"#,
            r#"{"messages":[{"role":"user"},"hi"]}"#,
            r#"{"messages":[{"role":7}]}"#,
            r#"{"messages":[[1]]}"#,
        ] {
            assert_eq!(messages(bad), MessagesCheck::BadMessage, "{bad}");
        }
    }
}
