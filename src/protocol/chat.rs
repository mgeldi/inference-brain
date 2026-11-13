//! What the public port checks of a chat request's `messages` before it forwards it (WIN-191).
//!
//! An engine answers an empty list, or a message with a role it does not know, with an invented
//! text (or a template error) rather than the 400 a client's mistake deserves. The port reads the
//! list once, at the edge, into a [`MessagesCheck`]: each message's `role` and nothing else, so a
//! valid request is forwarded as the client sent it. Start at [`MessagesCheck::refusal`].

/// The roles a chat message may carry, as the OpenAI chat API names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChatRole {
    System,
    Developer,
    User,
    Assistant,
    Tool,
    Function,
}

impl ChatRole {
    /// The role a message names, `None` for a word the chat API does not have.
    pub(crate) fn parse(role: &str) -> Option<Self> {
        Some(match role {
            "system" => Self::System,
            "developer" => Self::Developer,
            "user" => Self::User,
            "assistant" => Self::Assistant,
            "tool" => Self::Tool,
            "function" => Self::Function,
            _ => return None,
        })
    }
}

/// The `messages` member of a request body, as the port read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MessagesCheck {
    /// The body has no `messages` member: nothing to check (a completion, an embedding).
    #[default]
    Absent,
    /// A list of one or more messages, each an object with a known `role`.
    Valid,
    /// An empty list.
    Empty,
    /// Not a list.
    NotAList,
    /// A message that is not an object, has no `role`, or names a role the chat API does not have.
    BadMessage,
}

impl MessagesCheck {
    /// The sentence a chat request is refused with, `None` for one that may be forwarded. A body
    /// with no `messages` member is forwarded: the engine's own answer to it is a refusal, and
    /// the port does not second-guess a shape it was never asked about.
    pub(crate) fn refusal(self) -> Option<&'static str> {
        match self {
            Self::Absent | Self::Valid => None,
            Self::Empty => Some("`messages` is empty; send at least one message"),
            Self::NotAList => Some("`messages` must be a list of messages"),
            Self::BadMessage => Some(
                "every message needs a `role` of system, developer, user, assistant, tool or function",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_list_of_known_roles_is_forwarded() {
        assert_eq!(ChatRole::parse("user"), Some(ChatRole::User));
        assert_eq!(ChatRole::parse("bogus"), None);
        assert_eq!(MessagesCheck::Valid.refusal(), None);
        assert_eq!(MessagesCheck::Absent.refusal(), None);
        for refused in [
            MessagesCheck::Empty,
            MessagesCheck::NotAList,
            MessagesCheck::BadMessage,
        ] {
            assert!(refused.refusal().is_some(), "{refused:?}");
        }
    }
}
