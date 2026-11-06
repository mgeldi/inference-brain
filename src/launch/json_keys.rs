//! Setting keys in a JSON object without writing the rest of it again (M-8). An argument such as
//! `--chat-template-kwargs '{"preserve_thinking":true,"enable_thinking":false}'` is text the
//! engine reads; an edit of one key rewrites the text of that key's value and leaves every other
//! byte of the object (its other keys, their order, the blank space between them) as it was.
//!
//! Start at `set_keys` for an edit that writes the object again around one key, and at `value_at`
//! for the place of one value: `value_at` walks the members and names the byte range of one key's
//! value, and copies nothing on the way — no key decoded into a string, no value built, no table of
//! members — which is what a caller that splices one value into a copy of the bytes pays for. The
//! public inference port's splice of a request body is that caller.
//!
//! A leaf of the catalog and of the backend adapters: it names nothing but `serde_json`, which
//! only decodes the text of a key.

use std::ops::Range;

/// One member of an object: the decoded key and the bytes of its value.
struct Member {
    key: String,
    value: Range<usize>,
}

/// A reader over the bytes of an object's text.
struct Scan<'a> {
    text: &'a str,
    at: usize,
}

impl Scan<'_> {
    fn skip_blank(&mut self) {
        while self.text[self.at..].starts_with([' ', '\t', '\n', '\r']) {
            self.at += 1;
        }
    }

    fn eat(&mut self, byte: char) -> bool {
        self.skip_blank();
        let found = self.text[self.at..].starts_with(byte);
        if found {
            self.at += byte.len_utf8();
        }
        found
    }

    /// A string literal at the cursor: the range of its quotes included.
    fn string(&mut self) -> Option<Range<usize>> {
        self.skip_blank();
        let start = self.at;
        let mut chars = self.text[start..].char_indices();
        chars.next().filter(|(_, quote)| *quote == '"')?;
        let mut escaped = false;
        for (offset, ch) in chars {
            match (escaped, ch) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => {
                    self.at = start + offset + 1;
                    return Some(start..self.at);
                }
                _ => {}
            }
        }
        None
    }

    /// A value at the cursor: a string, a container with its brackets matched, or a literal up
    /// to the next `,` or closing bracket. Its range excludes the blank space around it.
    fn value(&mut self) -> Option<Range<usize>> {
        self.skip_blank();
        let start = self.at;
        let mut depth = 0usize;
        while let Some(ch) = self.text[self.at..].chars().next() {
            match ch {
                '"' => {
                    self.string()?;
                    continue;
                }
                '{' | '[' => depth += 1,
                '}' | ']' if depth == 0 => break,
                '}' | ']' => depth -= 1,
                ',' if depth == 0 => break,
                _ => {}
            }
            self.at += ch.len_utf8();
        }
        let end = start + self.text[start..self.at].trim_end().len();
        (end > start).then_some(start..end)
    }

    fn member(&mut self) -> Option<Member> {
        let key = self.string()?;
        let key = serde_json::from_str::<String>(&self.text[key]).ok()?;
        self.eat(':').then_some(())?;
        Some(Member {
            key,
            value: self.value()?,
        })
    }
}

/// The members of the object `text`, and the offset of its closing brace. `None` when `text` is
/// not one JSON object.
fn members(text: &str) -> Option<(Vec<Member>, usize)> {
    let mut scan = Scan { text, at: 0 };
    scan.eat('{').then_some(())?;
    let mut found = Vec::new();
    if scan.eat('}') {
        return Some((found, scan.at - 1));
    }
    loop {
        found.push(scan.member()?);
        if scan.eat('}') {
            return Some((found, scan.at - 1));
        }
        scan.eat(',').then_some(())?;
    }
}

/// Whether the JSON object `blob` has the key `key`; `None` when `blob` is not one JSON object.
pub(super) fn has_key(blob: &str, key: &str) -> Option<bool> {
    let (existing, _) = members(blob)?;
    Some(existing.iter().any(|member| member.key == key))
}

/// The bytes of the value of the top-level `key` of the object `text`: the range of the value's own
/// text, the blank space around it excluded. `None` when `text` is not one JSON object, and `None`
/// when it has no such member.
///
/// This is the reader for a caller that needs the *place* of one value and nothing else: it walks
/// the members, reads each value's range, and copies nothing — no key is decoded into a string on
/// the way (the compare decodes as it walks), no value is built, and no table of members stands
/// behind the bytes. A body of ten million members costs the time of its bytes and no memory beyond
/// them, which is what the public port's splice of a body pays for.
pub(crate) fn value_at(text: &str, key: &str) -> Option<Range<usize>> {
    let mut scan = Scan { text, at: 0 };
    scan.eat('{').then_some(())?;
    if scan.eat('}') {
        return None;
    }
    loop {
        let literal = scan.string()?;
        scan.eat(':').then_some(())?;
        let value = scan.value()?;
        if key_matches(&text[literal], key) {
            return Some(value);
        }
        if scan.eat('}') {
            return None;
        }
        scan.eat(',').then_some(())?;
    }
}

/// Whether the key written as the string literal `raw` (its quotes included) is `key`. A key
/// without an escape is compared as the bytes between the quotes; an escaped one is decoded as the
/// walk goes, and nothing is copied. An escape JSON does not spell, and a `\u` that is not four
/// hex digits of a character, are no key at all: `false`.
fn key_matches(raw: &str, key: &str) -> bool {
    let Some(inner) = raw
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    else {
        return false;
    };
    if !inner.contains('\\') {
        return inner == key;
    }
    let mut wanted = key.chars();
    let bytes = inner.as_bytes();
    let mut at = 0usize;
    while at < bytes.len() {
        let (decoded, advance) = if bytes[at] == b'\\' {
            match escape(&bytes[at + 1..]) {
                Some((decoded, used)) => (decoded, used + 1),
                None => return false,
            }
        } else {
            match inner[at..].chars().next() {
                Some(ch) => (ch, ch.len_utf8()),
                None => break,
            }
        };
        if wanted.next() != Some(decoded) {
            return false;
        }
        at += advance;
    }
    wanted.next().is_none()
}

/// The character the escape at `tail` (the bytes behind the backslash) stands for, and how many of
/// those bytes it takes.
fn escape(tail: &[u8]) -> Option<(char, usize)> {
    let decoded = match tail {
        [b'"', ..] => '"',
        [b'\\', ..] => '\\',
        [b'/', ..] => '/',
        [b'b', ..] => '\u{8}',
        [b'f', ..] => '\u{c}',
        [b'n', ..] => '\n',
        [b'r', ..] => '\r',
        [b't', ..] => '\t',
        [b'u', rest @ ..] => return unicode(rest).map(|(ch, used)| (ch, used + 1)),
        _ => return None,
    };
    Some((decoded, 1))
}

/// The character of a `\uXXXX` escape at `rest` (the bytes behind the `u`), and how many of them it
/// takes: four hex digits, and a low surrogate's six following a high one. A lone surrogate is not
/// a character, and no key of a catalog is spelled with one.
fn unicode(rest: &[u8]) -> Option<(char, usize)> {
    let first = hex4(rest)?;
    let behind = rest.get(4..)?;
    if !(0xD800..0xDC00).contains(&first) {
        return Some((char::from_u32(first)?, 4));
    }
    // A high surrogate is the first half of one character, spelled by the escape that follows it.
    let tail = behind.strip_prefix(b"\\u")?;
    let second = hex4(tail).filter(|code| (0xDC00..0xE000).contains(code))?;
    let combined = 0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00);
    Some((char::from_u32(combined)?, 10))
}

/// The value of the four hex digits at the front of `bytes`, `None` when there are not four of them
/// or one is not a digit.
fn hex4(bytes: &[u8]) -> Option<u32> {
    let mut value = 0u32;
    for digit in bytes.get(..4)? {
        value = value
            .checked_mul(16)?
            .checked_add(char::from(*digit).to_digit(16)?)?;
    }
    Some(value)
}

/// The place of one top-level member of an object: the range of its value when the body names it,
/// the offset a member is written at when it does not, and whether the object is empty (an added
/// member of an empty object needs no separator).
struct Place {
    value: Option<Range<usize>>,
    insert: usize,
    empty: bool,
}

/// Where the member `key` of the object `text` is, and where a member goes when it is not. The
/// walk reads each member's key **as it goes** ([`key_matches`], no string per member), takes each
/// value's range, and builds nothing: no table of members, no decoded key, no value. A body of ten
/// million members costs the time of its bytes and no memory beside them, which is what a caller
/// editing one member of a client's body pays for (R-M3-52). `None` when `text` is not one JSON
/// object.
fn member_place(text: &str, key: &str) -> Option<Place> {
    let mut scan = Scan { text, at: 0 };
    scan.eat('{').then_some(())?;
    if scan.eat('}') {
        return Some(Place {
            value: None,
            insert: scan.at - 1,
            empty: true,
        });
    }
    loop {
        let literal = scan.string()?;
        scan.eat(':').then_some(())?;
        let value = scan.value()?;
        if key_matches(&text[literal], key) {
            return Some(Place {
                value: Some(value.clone()),
                insert: value.end,
                empty: false,
            });
        }
        if scan.eat('}') {
            return Some(Place {
                value: None,
                insert: value.end,
                empty: false,
            });
        }
        scan.eat(',').then_some(())?;
    }
}

/// `text` with the member `key` set to the literal `value`: the member `text` has gets its value
/// replaced in place, and one it lacks is added after the last member, in the same shape
/// [`set_keys`] writes it. `None` when `text` is not one JSON object.
///
/// This is the writer for a caller that edits **one** member of a body it has read: the peak of
/// the edit is the bytes of `text` and the bytes of the answer, and the walk that finds the place
/// allocates nothing (see [`member_place`]). [`set_keys`] is the general edit, and it pays for a
/// table of every member of both documents; a public port handed a client's body has no reason to
/// build one.
pub(crate) fn set_member(text: &str, key: &str, value: &str) -> Option<String> {
    let place = member_place(text, key)?;
    let quoted = serde_json::to_string(key).ok()?;
    let mut out = String::with_capacity(
        text.len()
            .saturating_add(quoted.len())
            .saturating_add(value.len())
            .saturating_add(2),
    );
    let tail = &text[place.insert..];
    match place.value {
        Some(range) => {
            out.push_str(&text[..range.start]);
            out.push_str(value);
            out.push_str(&text[range.end..]);
        }
        None => {
            out.push_str(&text[..place.insert]);
            if !place.empty {
                out.push(',');
            }
            out.push_str(&quoted);
            out.push(':');
            out.push_str(value);
            out.push_str(tail);
        }
    }
    Some(out)
}

/// `blob` with the keys of the object `edit` set: a key `blob` has gets the text `edit` gives
/// its value, in place, and a key it lacks is added after the last member. `None` when either is
/// not a JSON object.
pub(crate) fn set_keys(blob: &str, edit: &str) -> Option<String> {
    let (existing, close) = members(blob)?;
    let (changes, _) = members(edit)?;
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut added = String::new();
    for change in &changes {
        let value = edit[change.value.clone()].to_owned();
        match existing.iter().find(|member| member.key == change.key) {
            Some(member) => {
                edits.retain(|(range, _)| *range != member.value);
                edits.push((member.value.clone(), value));
            }
            None => {
                if !(added.is_empty() && existing.is_empty()) {
                    added.push(',');
                }
                let key = serde_json::to_string(&change.key).ok()?;
                added.push_str(&format!("{key}:{value}"));
            }
        }
    }
    if !added.is_empty() {
        let at = existing.last().map_or(close, |member| member.value.end);
        edits.push((at..at, added));
    }
    // From the back, so that the ranges still point at the text they were taken from.
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut text = blob.to_owned();
    for (range, replacement) in edits {
        text.replace_range(range, &replacement);
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The single-member writer, on the shapes the port's pinning splice meets: the same bytes
    /// [`set_keys`] writes, and a walk that builds no member table to write them.
    #[test]
    fn set_member_writes_one_member_and_leaves_the_rest_of_the_text_as_it_was() {
        assert_eq!(
            set_member(r#"{"model":"m","stream":true}"#, "id_slot", "1").as_deref(),
            Some(r#"{"model":"m","stream":true,"id_slot":1}"#)
        );
        assert_eq!(
            set_member(r#"{}"#, "id_slot", "0").as_deref(),
            Some(r#"{"id_slot":0}"#)
        );
        assert_eq!(
            set_member(r#"{ }"#, "id_slot", "0").as_deref(),
            Some(r#"{ "id_slot":0}"#),
            "the added member goes at the closing brace, exactly where set_keys put it"
        );
        assert_eq!(
            set_member(r#"{"id_slot":-1,"model":"m"}"#, "id_slot", "2").as_deref(),
            Some(r#"{"id_slot":2,"model":"m"}"#),
            "a number the client wrote is replaced in place, as the splice always did"
        );
        assert_eq!(
            set_member(r#"{"id_slot":null}"#, "id_slot", "3").as_deref(),
            Some(r#"{"id_slot":3}"#)
        );
        assert_eq!(
            set_member(
                r#"{ "model" : "m" ,
   "stream" : true }"#,
                "id_slot",
                "1"
            )
            .as_deref(),
            Some(
                r#"{ "model" : "m" ,
   "stream" : true,"id_slot":1 }"#
            ),
            "the blank space and the order of what the client wrote are left alone"
        );
        // The escaped key is the key: the walk decodes as it goes and copies nothing.
        assert_eq!(
            set_member(r#"{"id\u005fslot":-1}"#, "id_slot", "4").as_deref(),
            Some(r#"{"id\u005fslot":4}"#)
        );
        for text in ["", "[1,2]", "null", "{", r#"{"a"}"#, r#"{"a":1,}"#] {
            assert_eq!(set_member(text, "id_slot", "1"), None, "{text:?}");
        }
    }

    /// The two writers agree wherever [`set_keys`] is given one key: the splice of a body is the
    /// same text, written by a walk that charges no table.
    #[test]
    fn one_key_through_set_member_is_the_edit_set_keys_would_give() {
        for body in [
            r#"{"model":"m","messages":[]}"#,
            r#"{"messages":[{"role":"user","content":"hi"}],"max_tokens":20}"#,
            r#"{}"#,
            r#"{"id_slot":0}"#,
            r#"{"id_slot":-1,"n":1.5,"s":"a b"}"#,
            r#"  {  "a" : [ 1 , { "b" : null } ] , "c" : "x" }  "#,
        ] {
            let edit = r#"{"id_slot":7}"#;
            assert_eq!(
                set_member(body, "id_slot", "7").as_deref(),
                set_keys(body, edit).as_deref(),
                "{body:?}"
            );
        }
    }

    #[test]
    fn a_key_the_object_has_is_replaced_in_place() {
        let blob = r#"{"preserve_thinking":true,"enable_thinking":false}"#;
        assert_eq!(
            set_keys(blob, r#"{"enable_thinking":true}"#).as_deref(),
            Some(r#"{"preserve_thinking":true,"enable_thinking":true}"#)
        );
    }

    #[test]
    fn a_key_it_lacks_is_added_after_the_last_member() {
        assert_eq!(
            set_keys(r#"{"a":1}"#, r#"{"b":[1,2]}"#).as_deref(),
            Some(r#"{"a":1,"b":[1,2]}"#)
        );
        assert_eq!(set_keys("{}", r#"{"b":2}"#).as_deref(), Some(r#"{"b":2}"#));
        assert_eq!(
            set_keys("{ }", r#"{"b":2}"#).as_deref(),
            Some(r#"{ "b":2}"#)
        );
    }

    #[test]
    fn the_blank_space_and_the_other_keys_are_untouched() {
        let blob = "{ \"a\" : [1, 2],\n  \"b\": {\"x\": 1} , \"c\":\"s\" }";
        assert_eq!(
            set_keys(blob, r#"{"a":0,"c":false,"d":1}"#).as_deref(),
            Some("{ \"a\" : 0,\n  \"b\": {\"x\": 1} , \"c\":false,\"d\":1 }")
        );
    }

    #[test]
    fn strings_with_brackets_commas_and_escapes_are_one_value() {
        let blob = r#"{"t":"a,}\"{","u":1}"#;
        assert_eq!(
            set_keys(blob, r#"{"u":2}"#).as_deref(),
            Some(r#"{"t":"a,}\"{","u":2}"#)
        );
        // A key is compared decoded.
        assert_eq!(
            set_keys(r#"{"a":1}"#, r#"{"a":2}"#).as_deref(),
            Some(r#"{"a":2}"#)
        );
    }

    #[test]
    fn text_that_is_not_one_object_is_refused() {
        for bad in ["", "[]", "{", r#"{"a"}"#, r#"{"a":1,}"#, "1"] {
            assert_eq!(set_keys(bad, "{}"), None, "{bad}");
            assert_eq!(set_keys("{}", bad), None, "{bad}");
        }
    }

    /// The place of one key's value, read out of an object: the value's own bytes, blank space
    /// excluded. An escaped key is the key it decodes to, a key inside a value is a value, and a
    /// text that is not one object has no place to name. This is the reader a caller that edits one
    /// value by concatenation needs, and it builds no member of the body on the way to it.
    #[test]
    fn the_place_of_one_keys_value_is_read_without_building_the_body() {
        let body = r#"{"a":1,"model"  : "quick" ,"b":[1,{"model":"decoy"}]}"#;
        let at = body.find("\"quick\"").unwrap();
        assert_eq!(value_at(body, "model"), Some(at..at + 7));
        // The key of a value is not a key of the object, and the member the scan read is the
        // top-level one.
        let nested = r#"{"p":"{\"model\":\"decoy\"}","model":"x"}"#;
        let at = nested.find("\"x\"").unwrap();
        assert_eq!(value_at(nested, "model"), Some(at..at + 3));
        // A key decoded from escapes is the key it spells, surrogate pair included.
        let escaped = r#"{ "模式\u0061" : 1, "\u006d\u006fdel":"quick" }"#;
        let at = escaped.find("\"quick\"").unwrap();
        assert_eq!(value_at(escaped, "model"), Some(at..at + 7));
        let pair = r#"{"\ud83d\ude00":1,"model":2}"#;
        let at = pair.find('2').unwrap();
        assert_eq!(value_at(pair, "model"), Some(at..at + 1));
        // An escape JSON does not spell is no key, and the walk goes on to the next member.
        let broken = r#"{"\q":1,"model":2}"#;
        let at = broken.find('2').unwrap();
        assert_eq!(value_at(broken, "model"), Some(at..at + 1));
        // A member the object does not have, and a text that is not one object, name no place.
        for text in [
            r#"{"a":1}"#,
            r#"{}"#,
            "{ }",
            "",
            "[]",
            "{",
            r#"{"a":1,}"#,
            r#"{"model""quick"}"#,
            r#"{model:"quick"}"#,
            r#"{"model"}"#,
        ] {
            assert_eq!(value_at(text, "model"), None, "{text}");
        }
        // A number that is a value, not a key, keeps its own bytes: no exponent is swallowed.
        let numbers = r#"{"a":1e3,"model":-2.5e-1,"b":3}"#;
        let at = numbers.find("-2.5e-1").unwrap();
        assert_eq!(value_at(numbers, "model"), Some(at..at + 7));
    }

    /// A body of many tiny members, the shape that costs a table of the members its many strings:
    /// the place of one key is the range of its value, and the splice of that range is a copy of the
    /// body's own bytes and the value, of the size the budget is asked for.
    #[test]
    fn a_body_of_many_members_is_read_to_its_value() {
        let body = format!(
            r#"{{"model":"quick",{}"b":2}}"#,
            r#""a":1,"#.repeat(100_000)
        );
        let at = body.find("\"quick\"").unwrap();
        let range = value_at(&body, "model").expect("the body has the member");
        assert_eq!(range, at..at + 7);
        let spliced = format!(
            "{}{}{}",
            &body[..range.start],
            r#""served-alpha""#,
            &body[range.end..]
        );
        assert_eq!(
            spliced.len(),
            body.len() - range.len() + r#""served-alpha""#.len()
        );
        assert!(spliced.starts_with(r#"{"model":"served-alpha","a":1,"#));
        assert!(spliced.ends_with(r#""a":1,"b":2}"#));
    }
}
