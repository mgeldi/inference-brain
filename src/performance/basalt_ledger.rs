//! Basalt's cumulative time figures, kept from the engine's per-request records.
//!
//! The server's `totals.decode_ms` and `totals.prompt_ms` are not the times its own rates stand on
//! (a 600-token request reads 782 tokens/s from `totals` while the record of the same request, and
//! the engine's console line, say 387.4), and `prompt_ms` is near zero for a long prompt, whose read
//! runs on a side thread. The figures that hold are the per-request ones, so the times are summed
//! from them: a request's decode time is `output_tokens / decode_tok_s` and its prompt time is its
//! `ttft_s` (what a person waits for a prompt), over the tokens read anew (`prompt_tokens` less
//! `reused`).
//!
//! `requests` is a bounded history of the newest finished requests, so each reading shows some
//! records the ledger has already counted. A record is counted once, by the number of its `id`
//! (`r_0001`, `r_0002`, ...), which the server restarts with `totals.since`; a session is one
//! process, so the number is an identity for its whole life. The numbers counted are kept (at most
//! [`SEEN_CAP`], far more than the history holds, so one that left the history cannot come back and
//! be counted twice), which also makes a reading that arrives late harmless: a record is counted
//! whenever it is first seen, and never twice. A reading that shows another `since` is a server that
//! started again, and the ledger starts again (without a `since` on either side, fewer requests
//! than the ledger counted say the same).
//!
//! What the ledger states beside the cumulative tokens the reading takes from `totals`:
//!
//! - `decode_work_tokens` and `decode_seconds`: the tokens of the counted records that have a
//!   decode rate, and the time they took. The pair belongs together (`decode_work_tokens` is "the
//!   tokens `decode_seconds` accounts for"), so a request the ledger never saw or one the engine
//!   gave no rate (it wrote no token) leaves both alone;
//! - `prompt_seconds`: the time to first token of the counted records that read something anew. It
//!   pairs with `evaluated_prompt_tokens`, which `totals` states for every request, so it is stated
//!   only when the two cover the same requests (the ledger's tokens equal the engine's), and is
//!   `None` otherwise (a server the session joined late, a request that never produced a first
//!   token), never a time for other tokens than the ones it sits beside;
//! - `drafted_tokens` and `accepted_draft_tokens`: the sums of `drafts_offered` and
//!   `drafts_accepted`, the draft tokens the engine proposed and the verifier kept. The engine's
//!   documents do not define the two words; the figures of real records read as llama.cpp's and
//!   NInfer's draft counts do (90 offered, 76 accepted for 99 written tokens; 370 and 242 for
//!   600), and a record whose accepted count exceeds its offered one is not counted for them.
//!
//! The averages are the ledger's own pairs, whatever `totals` covers: tokens over the time they
//! took, over the requests seen, so the decode rate is the tokens-per-second of those requests and
//! not a mean of rates.

use super::{PerformanceAverages, PerformanceSnapshot, reading_count, reading_number};
use serde_json::Value;
use std::collections::BTreeSet;

/// How many request numbers the ledger remembers. The server's history holds a few dozen records,
/// so a record that is old enough to be forgotten is long gone from every reading.
const SEEN_CAP: usize = 4096;

/// Tokens and the seconds they took.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Work {
    tokens: u64,
    seconds: f64,
}

impl Work {
    fn add(&mut self, other: Work) {
        self.tokens = self.tokens.saturating_add(other.tokens);
        self.seconds += other.seconds;
    }

    fn rate(self) -> Option<f64> {
        super::finite_rate(Some(self.tokens), Some(self.seconds))
    }
}

/// The draft tokens a request's engine proposed and the ones it kept.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Drafts {
    offered: u64,
    accepted: u64,
}

/// What one finished request adds to the ledger.
#[derive(Clone, Debug, PartialEq)]
struct Account {
    number: u64,
    decode: Option<Work>,
    prompt: Option<Work>,
    drafts: Option<Drafts>,
}

impl Account {
    /// The account of one record; `None` for a record whose `id` is no `r_<number>`.
    fn of(record: &Value) -> Option<Self> {
        let number = record
            .get("id")?
            .as_str()?
            .strip_prefix("r_")?
            .parse::<u64>()
            .ok()?;
        let count = |key: &str| record.get(key).and_then(Value::as_u64);
        let seconds = |key: &str| reading_number(Some(record), key).filter(|value| *value > 0.0);
        let output = count("output_tokens").unwrap_or(0);
        let read_anew = count("prompt_tokens")
            .unwrap_or(0)
            .saturating_sub(count("reused").unwrap_or(0));
        Some(Self {
            number,
            decode: seconds("decode_tok_s")
                .filter(|_| output > 0)
                .map(|rate| Work {
                    tokens: output,
                    seconds: output as f64 / rate,
                }),
            prompt: seconds("ttft_s")
                .filter(|_| read_anew > 0)
                .map(|ttft| Work {
                    tokens: read_anew,
                    seconds: ttft,
                }),
            drafts: count("drafts_offered")
                .zip(count("drafts_accepted"))
                .filter(|(offered, accepted)| accepted <= offered)
                .map(|(offered, accepted)| Drafts { offered, accepted }),
        })
    }
}

/// The accounts of one `/metrics` answer, with what tells a new server from an old one.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BasaltAccounts {
    /// `totals.since`: when the server started.
    since: Option<u64>,
    /// `totals.requests`: how many requests the server has finished.
    requests: Option<u64>,
    records: Vec<Account>,
}

impl BasaltAccounts {
    /// The accounts of the `requests` records of a parsed `/metrics` answer.
    pub(super) fn of(root: &Value) -> Self {
        let totals = root.get("totals");
        Self {
            since: reading_count(totals, "since"),
            requests: reading_count(totals, "requests"),
            records: root
                .get("requests")
                .and_then(Value::as_array)
                .map(|records| records.iter().filter_map(Account::of).collect())
                .unwrap_or_default(),
        }
    }
}

/// Everything the records of one server run have said so far, each record counted once.
#[derive(Clone, Debug, Default)]
pub(super) struct BasaltLedger {
    since: Option<u64>,
    /// The request numbers counted, oldest forgotten first.
    seen: BTreeSet<u64>,
    /// How many records were counted since the ledger started.
    counted: u64,
    decode: Work,
    prompt: Work,
    drafts: Option<Drafts>,
}

impl BasaltLedger {
    /// Counts the records of `accounts` the ledger has not seen, then states its figures in
    /// `snapshot`: the times and drafts of `totals`, and the two rates of the averages.
    pub(super) fn fill(&mut self, accounts: BasaltAccounts, snapshot: &mut PerformanceSnapshot) {
        self.count(accounts);
        let totals = &mut snapshot.totals;
        totals.decode_work_tokens = Some(self.decode.tokens);
        totals.decode_seconds = Some(self.decode.seconds);
        totals.prompt_seconds = (totals.evaluated_prompt_tokens == Some(self.prompt.tokens))
            .then_some(self.prompt.seconds);
        totals.drafted_tokens = self.drafts.map(|drafts| drafts.offered);
        totals.accepted_draft_tokens = self.drafts.map(|drafts| drafts.accepted);
        snapshot.averages = PerformanceAverages {
            prompt_tps: self.prompt.rate(),
            decode_tps: self.decode.rate(),
            ..PerformanceAverages::of(totals)
        };
    }

    fn count(&mut self, accounts: BasaltAccounts) {
        let BasaltAccounts {
            since,
            requests,
            records,
        } = accounts;
        // The server's own start time tells a new server; a document without it is told by a count
        // of requests below what the ledger counted. A late reading with fewer requests than a
        // newer one is no new server when `since` is there to say so.
        let new_server = match since.zip(self.since) {
            Some((now, then)) => now != then,
            None => requests.is_some_and(|requests| requests < self.counted),
        };
        if new_server {
            *self = Self::default();
        }
        self.since = since.or(self.since);
        for account in records {
            if !self.seen.insert(account.number) {
                continue;
            }
            if self.seen.len() > SEEN_CAP {
                self.seen.pop_first();
            }
            self.add(&account);
        }
    }

    fn add(&mut self, account: &Account) {
        self.counted = self.counted.saturating_add(1);
        if let Some(decode) = account.decode {
            self.decode.add(decode);
        }
        if let Some(prompt) = account.prompt {
            self.prompt.add(prompt);
        }
        if let Some(drafts) = &account.drafts {
            let held = self.drafts.get_or_insert_with(Drafts::default);
            held.offered = held.offered.saturating_add(drafts.offered);
            held.accepted = held.accepted.saturating_add(drafts.accepted);
        }
    }
}
