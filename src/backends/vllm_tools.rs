//! The tool-call parsers of vLLM that need a token of the model's tokenizer, and what the vLLM
//! adapter does when the tokenizer of a local model folder certainly lacks it.
//!
//! vLLM builds the parser that `--tool-call-parser` names. `mistral` needs `[TOOL_CALLS]` and
//! `llama3_json` / `llama4_json` need `<|python_tag|>` in the tokenizer's vocabulary, or the
//! parser's constructor raises (`vllm/parser/mistral.py`, `vllm/tool_parsers/llama_tool_parser.py`
//! of 0.33.0). Up to 0.31 vLLM built the parser on the first chat request, so such a server started
//! and answered every chat with a 500; from 0.32 on it builds it at the start (vLLM #59749) and
//! stops there with a `TypeError`. The other parsers the adapter writes (`qwen3_coder`) need no
//! token at their start. Read here, from the folder's `tokenizer.json` and
//! `tokenizer_config.json`, without starting anything:
//!
//! - the adapter's own parser, chosen by the model's name, is left out when the token is certainly
//!   missing ([`lacks_token`]): the row starts without tool calling, as a family the adapter's table
//!   does not know;
//! - a parser the row or the request names itself is refused before anything is stopped
//!   ([`refusal`]), naming the token it needs.
//!
//! Anything uncertain lets the launch go on as written: a hub id vLLM fetches, a file, a folder
//! without `tokenizer.json`, a folder with Mistral's `tekken.json`, a row or request that names its
//! own tokenizer (`--tokenizer`, `--tokenizer-mode`), a file larger than [`LIMIT`] or one that
//! cannot be read. A token is present when its JSON string appears in either file, so a token
//! the files mention anywhere counts as present: the reading can only err towards the launch as it
//! was.
//!
//! Start at [`refusal`].

use crate::backends::common::is_set;
use crate::launch::argv::last_option_value;
use crate::launch::{ArgSource, LaunchError};
use std::path::Path;

/// The parsers that need a token of the tokenizer at their start, with the token.
const TOKEN_PARSERS: [(&str, &str); 3] = [
    ("mistral", "[TOOL_CALLS]"),
    ("llama3_json", "<|python_tag|>"),
    ("llama4_json", "<|python_tag|>"),
];

/// The spellings of the option that names the parser.
const PARSER_OPTIONS: [&str; 2] = ["--tool-call-parser", "--tool_call_parser"];

/// The options that make vLLM read another tokenizer than the folder's `tokenizer.json`.
const TOKENIZER_OPTIONS: [&str; 3] = ["--tokenizer", "--tokenizer-mode", "--tokenizer_mode"];

/// The largest tokenizer file read: a tokenizer of a large vocabulary is about 30 MB.
pub(crate) const LIMIT: u64 = 64 * 1024 * 1024;

/// What a tokenizer file gave.
enum Text {
    Absent,
    Read(String),
    Unread,
}

fn read_text(path: &Path) -> Text {
    match std::fs::metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Text::Absent,
        Ok(meta) if meta.is_file() && meta.len() <= LIMIT => {
            std::fs::read_to_string(path).map_or(Text::Unread, Text::Read)
        }
        _ => Text::Unread,
    }
}

/// Whether `text` holds `token` as a JSON string, written plainly or with `<` and `>` escaped.
fn names(text: &str, token: &str) -> bool {
    let escaped = token.replace('<', "\\u003c").replace('>', "\\u003e");
    text.contains(&format!("\"{token}\"")) || text.contains(&format!("\"{escaped}\""))
}

/// The token `parser` needs at vLLM's start, `None` for a parser that needs none here.
pub(crate) fn needed_token(parser: &str) -> Option<&'static str> {
    TOKEN_PARSERS
        .iter()
        .find(|(name, _)| *name == parser)
        .map(|(_, token)| *token)
}

/// True only when the tokenizer of the model folder `model` certainly lacks `token`: the folder
/// has a readable `tokenizer.json`, neither it nor `tokenizer_config.json` names the token, and
/// nothing makes vLLM read another tokenizer.
pub(crate) fn lacks_token(model: &Path, sources: [&[String]; 2], token: &str) -> bool {
    if !model.is_dir()
        || TOKENIZER_OPTIONS.iter().any(|name| is_set(sources, name))
        || model.join("tekken.json").exists()
    {
        return false;
    }
    let Text::Read(main) = read_text(&model.join("tokenizer.json")) else {
        return false;
    };
    match read_text(&model.join("tokenizer_config.json")) {
        Text::Unread => false,
        Text::Read(config) => !names(&main, token) && !names(&config, token),
        Text::Absent => !names(&main, token),
    }
}

/// The refusal of the parser the row or the request names, when that parser needs a token the
/// model folder's tokenizer certainly lacks. The request's arguments follow the row's in the
/// command, so its parser is the one vLLM reads when both name one.
pub(crate) fn refusal(model: &Path, row: &[String], request: &[String]) -> Option<LaunchError> {
    let (origin, parser) = [(ArgSource::Request, request), (ArgSource::Model, row)]
        .into_iter()
        .find_map(|(origin, args)| Some((origin, last_option_value(args, &PARSER_OPTIONS)?)))?;
    let token = needed_token(&parser)?;
    lacks_token(model, [row, request], token).then_some(LaunchError::ToolParserToken {
        origin,
        parser,
        token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    /// A model folder whose `tokenizer.json` holds `tokens` as added tokens.
    fn folder(root: &TempDir, name: &str, tokens: &[&str]) -> std::path::PathBuf {
        let folder = root.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let added: Vec<_> = tokens
            .iter()
            .map(|token| serde_json::json!({"content": token, "special": true}))
            .collect();
        let body = serde_json::json!({"added_tokens": added, "model": {"vocab": {"a": 0}}});
        std::fs::write(folder.join("tokenizer.json"), body.to_string()).unwrap();
        folder
    }

    #[test]
    fn a_parser_the_tokenizer_cannot_serve_is_refused_with_the_token_it_needs() {
        let root = TempDir::new("vllm-parser-token");
        let plain = folder(&root, "plain", &["<|im_start|>"]);
        let row = args(&["--enable-auto-tool-choice", "--tool-call-parser", "mistral"]);
        let refused = refusal(&plain, &row, &[]).expect("refused");
        assert_eq!(
            refused.to_string(),
            "model option `--tool-call-parser mistral` needs the token `[TOOL_CALLS]`, which this \
             model's tokenizer does not have; vLLM would stop at its start"
        );
        // The request's parser is the one vLLM reads, in either spelling.
        let request = args(&["--tool_call_parser=llama3_json"]);
        assert!(matches!(
            refusal(&plain, &row, &request),
            Some(LaunchError::ToolParserToken {
                origin: ArgSource::Request,
                token: "<|python_tag|>",
                ..
            })
        ));
        // A parser that needs no token here, and a tokenizer that has it, start as written.
        assert!(refusal(&plain, &args(&["--tool-call-parser", "qwen3_coder"]), &[]).is_none());
        let mistral = folder(&root, "mistral", &["[TOOL_CALLS]"]);
        assert!(refusal(&mistral, &row, &[]).is_none());
    }

    #[test]
    fn only_a_tokenizer_read_in_full_can_lack_a_token() {
        let root = TempDir::new("vllm-parser-unknown");
        let token = "[TOOL_CALLS]";
        let plain = folder(&root, "plain", &[]);
        assert!(lacks_token(&plain, [&[], &[]], token));
        // `tokenizer_config.json` names the token: present.
        std::fs::write(
            plain.join("tokenizer_config.json"),
            r#"{"added_tokens_decoder": {"5": {"content": "[TOOL_CALLS]"}}}"#,
        )
        .unwrap();
        assert!(!lacks_token(&plain, [&[], &[]], token));
        // An escaped `<` and `>` is the same string.
        let escaped = folder(&root, "escaped", &[]);
        std::fs::write(
            escaped.join("tokenizer.json"),
            r#"{"added_tokens": [{"content": "<|python_tag|>"}]}"#,
        )
        .unwrap();
        assert!(!lacks_token(&escaped, [&[], &[]], "<|python_tag|>"));
        // Another tokenizer, Mistral's own file, a hub id or a folder without the file: unknown.
        let other = folder(&root, "other", &[]);
        let tokenizer = args(&["--tokenizer", "mistralai/Mistral-7B-Instruct-v0.3"]);
        assert!(!lacks_token(&other, [&tokenizer, &[]], token));
        assert!(!lacks_token(
            &other,
            [&[], &args(&["--tokenizer-mode=mistral"])],
            token
        ));
        std::fs::write(other.join("tekken.json"), "{}").unwrap();
        assert!(!lacks_token(&other, [&[], &[]], token));
        assert!(!lacks_token(
            Path::new("mistralai/Mistral-7B-v0.1"),
            [&[], &[]],
            token
        ));
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(!lacks_token(&empty, [&[], &[]], token));
    }
}
