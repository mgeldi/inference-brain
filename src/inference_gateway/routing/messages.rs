//! The read of a chat body's `messages` member (and of a responses body's `input`) into a
//! [`MessagesCheck`] and whether a picture rides in it, in the same single visit as the scan's
//! other fields: each message's `role` is read, and a part of its `content` is a picture when its
//! `type` says so; every other member — a picture's own bytes above all — is read past and built
//! into nothing. Start at [`MessagesValue`].

use super::scan::ModelValue;
use crate::protocol::chat::{ChatRole, MessagesCheck};
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt;

/// The `type` of a content part that carries a picture: a chat `image_url`, an Anthropic `image`
/// and a responses `input_image`. A text that merely holds one of these words is a part's
/// `text`, and no `type`.
const PICTURE_PARTS: [&str; 3] = ["image_url", "image", "input_image"];

/// The scalar methods of a visitor that looks for a list or an object: a truth, a number, a text
/// or a null is read and answers `$answer`.
macro_rules! scalars_answer {
    ($answer:expr) => {
        fn visit_bool<E: serde::de::Error>(self, _value: bool) -> Result<Self::Value, E> {
            Ok($answer)
        }

        fn visit_i64<E: serde::de::Error>(self, _value: i64) -> Result<Self::Value, E> {
            Ok($answer)
        }

        fn visit_u64<E: serde::de::Error>(self, _value: u64) -> Result<Self::Value, E> {
            Ok($answer)
        }

        fn visit_f64<E: serde::de::Error>(self, _value: f64) -> Result<Self::Value, E> {
            Ok($answer)
        }

        fn visit_str<E: serde::de::Error>(self, _value: &str) -> Result<Self::Value, E> {
            Ok($answer)
        }

        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok($answer)
        }
    };
}

/// The value of the `messages` member, as the check it passes or fails and whether a picture is
/// in it. Any JSON value is read: a value of the wrong shape is a refusal of the chat route, not
/// a body the port cannot read. The `input` of a responses body is read the same way, for its
/// pictures only: its `check` is no one's.
pub(super) struct MessagesValue {
    pub(super) check: MessagesCheck,
    /// Whether a content part of one of the messages is a picture.
    pub(super) images: bool,
}

/// What anything but a list reads as: no messages, and no picture.
const NOT_A_LIST: MessagesValue = MessagesValue {
    check: MessagesCheck::NotAList,
    images: false,
};

impl<'de> Deserialize<'de> for MessagesValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(List)
    }
}

/// The visitor of the list: every element is one [`Message`], and anything but a list is
/// `NotAList`.
struct List;

impl<'de> Visitor<'de> for List {
    type Value = MessagesValue;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list of messages")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<MessagesValue, A::Error> {
        let mut count = 0_usize;
        let mut all_valid = true;
        let mut images = false;
        while let Some(message) = seq.next_element::<Message>()? {
            count += 1;
            all_valid &= message.known_role;
            images |= message.images;
        }
        let check = match (count, all_valid) {
            (0, _) => MessagesCheck::Empty,
            (_, true) => MessagesCheck::Valid,
            (_, false) => MessagesCheck::BadMessage,
        };
        Ok(MessagesValue { check, images })
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<MessagesValue, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(NOT_A_LIST)
    }

    scalars_answer!(NOT_A_LIST);
}

/// One element of the list: whether it is an object whose `role` the chat API has, and whether a
/// part of its `content` is a picture.
#[derive(Default)]
struct Message {
    known_role: bool,
    images: bool,
}

impl<'de> Deserialize<'de> for Message {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(MessageVisitor)
    }
}

struct MessageVisitor;

impl<'de> Visitor<'de> for MessageVisitor {
    type Value = Message;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a message")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Message, A::Error> {
        let mut message = Message::default();
        while let Some(key) = map.next_key::<Member>()? {
            match key {
                Member::Role => {
                    let role = map.next_value::<ModelValue>()?.into_text();
                    message.known_role = role.as_deref().and_then(ChatRole::parse).is_some();
                }
                Member::Content => message.images = map.next_value::<Parts>()?.0,
                Member::Type | Member::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(message)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Message, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Message::default())
    }

    scalars_answer!(Message::default());
}

/// The value of a message's `content`: whether a picture is in it. Only a list has parts; a text,
/// an object and everything else is read past and holds none.
struct Parts(bool);

impl<'de> Deserialize<'de> for Parts {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(PartsVisitor).map(Self)
    }
}

struct PartsVisitor;

impl<'de> Visitor<'de> for PartsVisitor {
    type Value = bool;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the content of a message")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<bool, A::Error> {
        let mut images = false;
        while let Some(Part(picture)) = seq.next_element::<Part>()? {
            images |= picture;
        }
        Ok(images)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(false)
    }

    scalars_answer!(false);
}

/// One content part: whether its `type` is one a picture is sent in. Every other member of the
/// part — the picture's `image_url`, its `source`, its bytes — is read past and built into nothing.
struct Part(bool);

impl<'de> Deserialize<'de> for Part {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(PartVisitor).map(Self)
    }
}

struct PartVisitor;

impl<'de> Visitor<'de> for PartVisitor {
    type Value = bool;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a content part")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
        let mut picture = false;
        while let Some(key) = map.next_key::<Member>()? {
            if key == Member::Type {
                let kind = map.next_value::<ModelValue>()?.into_text();
                picture = kind.is_some_and(|kind| PICTURE_PARTS.contains(&kind.as_str()));
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(picture)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<bool, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(false)
    }

    scalars_answer!(false);
}

/// The members of a message and of a content part the gateway reads.
#[derive(PartialEq, Eq)]
enum Member {
    Role,
    Content,
    Type,
    Other,
}

impl<'de> Deserialize<'de> for Member {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(MemberVisitor)
    }
}

/// The reader of a member's name: a whole-string compare, with no key kept.
struct MemberVisitor;

impl<'de> Visitor<'de> for MemberVisitor {
    type Value = Member;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a key of a message")
    }

    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<Member, E> {
        Ok(match key {
            "role" => Member::Role,
            "content" => Member::Content,
            "type" => Member::Type,
            _ => Member::Other,
        })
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
