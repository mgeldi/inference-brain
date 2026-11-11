//! The memory preflight of a switch, read from the daemon's reply.
//!
//! `POST /switch` says one of three things about the memory of the machine
//! ([`docs/control-api.md`]'s "Memory preflight"): a plain success, a success whose reply
//! carries a `preflight` line (the switch goes ahead, the model *may not fit*, or the request
//! overrode a block), and a `409` that refuses a launch whose weights alone exceed the machine
//! (nothing stopped, *cannot fit*, `"override": true` is the door). `of_reply` turns the answer
//! of one switch into a [`Finding`]; nothing here draws, keeps state, or asks the owner
//! anything — the cockpit decides what a finding is worth on screen (`cockpit::preflight`).
//!
//! The block is recognised by its code and by nothing else: the daemon's `409` carries
//! `"error_code": "preflight_blocked"` (`protocol::error::PREFLIGHT_BLOCKED`, the one spelling
//! the daemon and this reader share), so a reworded sentence cannot turn the question off. A
//! daemon that predates the code answers the same words without it; the cockpit then shows the
//! refusal as it shows any other, which asks nothing and starts nothing.
//!
//! The figures come from the reply's typed `preflight_facts` object
//! (`protocol::preflight`) when the reply has one, and from the daemon's line when it has none:
//! `needs_and_available` and `weights_and_machine` read them in that order, so the words are
//! parsed (`facts`, `figures`, `overrode`) only as the fallback for a daemon that predates the
//! object, for one release. The tests feed these readers what the daemon's own writers produce
//! (`launcher::preflight`, `control_protocol::outcome`).

use crate::protocol::error::{ClientError, ErrorBody, PREFLIGHT_BLOCKED};
use crate::protocol::preflight::PreflightFacts;
use crate::tui::error::TuiError;
use serde::Deserialize;

/// The status of a switch the preflight refused: a lifecycle conflict, as `ControlError`
/// answers with it for `SupervisorError::PreflightBlocked`.
const CONFLICT: u16 = 409;
/// How the daemon's line ends when the request overrode a block
/// (`launcher::preflight::OVERRODE_TAIL`).
const OVERRODE_TAIL: &str = "; the request overrode it";
/// Where the daemon's refusal turns from the facts to the advice for a command line
/// (`; send "override": true (ib switch --override) to start it anyway`), which means nothing
/// in a dashboard that asks the question itself.
const ADVICE: &str = "; send \"override\": true";

/// What the preflight had to say about a switch. `facts` is the typed object of the same reply:
/// present when the daemon wrote one, absent for a daemon that only has the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Finding {
    /// The switch went ahead; the daemon's line says what may not fit.
    Warning {
        line: String,
        facts: Option<PreflightFacts>,
    },
    /// The switch went ahead over a block: the request carried `"override": true`.
    Overridden {
        line: String,
        facts: Option<PreflightFacts>,
    },
    /// The switch was refused and nothing stopped. `words` are the daemon's own, without the
    /// advice for a command line. Only `"override": true` starts it.
    Blocked {
        words: String,
        facts: Option<PreflightFacts>,
    },
}

/// The keys of a `POST /switch` reply that the preflight writes.
#[derive(Deserialize)]
struct SwitchReply {
    /// The preflight's line, present only when the check found something to say.
    #[serde(default)]
    preflight: Option<String>,
    /// The same finding as figures, read leniently: a daemon that writes no such key, or writes
    /// one this build cannot read, leaves the words to stand on their own.
    #[serde(default, deserialize_with = "crate::protocol::preflight::facts_field")]
    preflight_facts: Option<PreflightFacts>,
}

/// What the reply of a switch says about the memory of the machine: `None` when it says
/// nothing — a plain success, any other refusal, or a call that never reached the daemon.
pub(crate) fn of_reply(reply: &Result<String, TuiError>) -> Option<Finding> {
    match reply {
        Ok(body) => warned_from(body),
        Err(TuiError::Request(ClientError::Status(status))) if status.code == CONFLICT => {
            blocked_from(&status.body)
        }
        Err(_) => None,
    }
}

/// The `preflight` line of a successful reply, when it carries a non-empty one, with the figures
/// the same reply carries beside it.
fn warned_from(body: &str) -> Option<Finding> {
    let reply = serde_json::from_str::<SwitchReply>(body).ok()?;
    let line = reply.preflight?;
    let facts = reply.preflight_facts;
    if line.trim().is_empty() {
        return None;
    }
    Some(if overrode(&line) {
        Finding::Overridden { line, facts }
    } else {
        Finding::Warning { line, facts }
    })
}

/// The block a `409` carries, by its code and by nothing else, with the figures of the check:
/// `None` for every other `409`, whatever it says.
fn blocked_from(body: &str) -> Option<Finding> {
    let refusal = ErrorBody::parse(body)?;
    (refusal.error_code.as_deref() == Some(PREFLIGHT_BLOCKED)).then(|| Finding::Blocked {
        words: facts(&refusal.error),
        facts: refusal.preflight_facts,
    })
}

/// The refusal's words up to the advice for a command line, or all of them when it has none.
fn facts(error: &str) -> String {
    error
        .split_once(ADVICE)
        .map_or(error, |(facts, _)| facts)
        .trim()
        .to_string()
}

/// Whether the daemon's line says the request overrode a block.
fn overrode(line: &str) -> bool {
    line.trim_end().ends_with(OVERRODE_TAIL)
}

/// What a warning states: the MiB the launch is estimated to need, and the MiB the new model will
/// have. The object's two figures when the reply has them, the pair the daemon's line states when
/// it has none.
pub(crate) fn needs_and_available(
    facts: Option<&PreflightFacts>,
    line: &str,
) -> Option<(u64, u64)> {
    from_object_or_line(
        facts.and_then(|facts| facts.estimate_mib.zip(facts.available_mib)),
        line,
    )
}

/// What a block states: the MiB of the weights, and the MiB of the machine they exceed. The
/// object's weights and the sum of its two totals when the reply has them, the pair the daemon's
/// line states when it has none.
pub(crate) fn weights_and_machine(
    facts: Option<&PreflightFacts>,
    line: &str,
) -> Option<(u64, u64)> {
    from_object_or_line(
        facts.and_then(|facts| facts.weights_mib.zip(facts.machine_mib())),
        line,
    )
}

/// A pair of figures from the typed object, or the two the line states: a figure the host did not
/// report is absent from the object, and then the words are all there is.
fn from_object_or_line(object: Option<(u64, u64)>, line: &str) -> Option<(u64, u64)> {
    object.or_else(|| figures(line))
}

/// The two memory figures of the daemon's line, in MiB and in the order it states them: what
/// the model needs and what is available to it (a warning), or the weights and what the
/// machine has (a block). `None` unless the line has exactly two, so that a line this build
/// cannot read is shown whole.
pub(crate) fn figures(line: &str) -> Option<(u64, u64)> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let mut found = words
        .windows(2)
        .filter(|pair| pair[1].trim_end_matches([',', ';', '.']) == "MiB")
        .filter_map(|pair| pair[0].parse::<u64>().ok());
    let (first, second) = (found.next()?, found.next()?);
    found.next().is_none().then_some((first, second))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_protocol::outcome;
    use crate::launcher::preflight::{
        MemoryFacts, OVERRODE_TAIL as DAEMON_TAIL, Preflight, PreflightVerdict,
    };
    use crate::supervisor::SupervisorError;
    use crate::tui::error::{failure_with_text, refusal};
    use serde_json::json;

    const MODEL: &str = "example-27b-mtp";
    const MIB: u64 = 1_048_576;

    /// The daemon's own finding for a launch that may not fit, and the machine it measured.
    fn warning() -> Preflight {
        Preflight {
            model: MODEL.to_string(),
            verdict: PreflightVerdict::Warn {
                estimate_mib: 45_000,
                free_mib: 32_000,
            },
        }
    }

    /// The machine of the warning: a card, its free memory, the host's RAM, nothing running.
    fn warning_machine() -> MemoryFacts {
        MemoryFacts {
            vram_total_mib: Some(32_768),
            vram_free_mib: Some(32_000),
            ram_total_mib: Some(65_536),
            commit_free_mib: None,
            engine_holds_mib: None,
        }
    }

    /// The daemon's own finding for a launch that cannot fit, and the machine it measured.
    fn blocking() -> Preflight {
        Preflight {
            model: MODEL.to_string(),
            verdict: PreflightVerdict::Block {
                weights_mib: 100_000,
                machine_mib: 92_000,
            },
        }
    }

    fn block_machine() -> MemoryFacts {
        MemoryFacts {
            vram_total_mib: Some(32_000),
            vram_free_mib: Some(30_000),
            ram_total_mib: Some(60_000),
            commit_free_mib: None,
            engine_holds_mib: Some(2_000),
        }
    }

    /// The daemon's own line for a launch that may not fit, as `launcher::preflight` writes it.
    fn warning_line() -> String {
        warning().report().expect("a warning has a line")
    }

    /// The daemon's own line for a launch that cannot fit.
    fn block_line() -> String {
        blocking().report().expect("a block has a line")
    }

    /// The figures of the warning, as the daemon's writer makes them.
    fn warning_facts() -> PreflightFacts {
        warning().facts(&warning_machine(), 40_000 * MIB)
    }

    /// The figures of the block, as the daemon's writer makes them.
    fn block_facts() -> PreflightFacts {
        blocking().facts(&block_machine(), 100_000 * MIB)
    }

    /// The `409` the control route writes for a block, byte for byte.
    fn block_reply() -> TuiError {
        let refusal_of = SupervisorError::PreflightBlocked {
            model: MODEL.to_string(),
            weights_mib: 100_000,
            machine_mib: 92_000,
            facts: Box::new(block_facts()),
        };
        let (status, body) = outcome(Err(refusal_of.into()));
        refusal(status, &body)
    }

    /// The reply of a switch that went ahead and was warned about: of a daemon that writes the
    /// line only, and of one that writes the figures beside it.
    fn reply_with(line: &str) -> Result<String, TuiError> {
        Ok(format!(
            "{{\"ok\":true,\"active_model\":\"{MODEL}\",\"preflight\":{}}}",
            serde_json::to_string(line).expect("a string serializes")
        ))
    }

    fn reply_with_object(line: &str, facts: &PreflightFacts) -> Result<String, TuiError> {
        Ok(
            json!({"ok": true, "active_model": MODEL, "preflight": line, "preflight_facts": facts})
                .to_string(),
        )
    }

    #[test]
    fn a_reply_with_a_preflight_line_is_a_warning() {
        let line = warning_line();

        assert_eq!(
            of_reply(&reply_with(&line)),
            Some(Finding::Warning { line, facts: None })
        );
    }

    #[test]
    fn a_reply_with_the_object_is_a_warning_with_the_figures_of_the_check() {
        let line = warning_line();

        assert_eq!(
            of_reply(&reply_with_object(&line, &warning_facts())),
            Some(Finding::Warning {
                line,
                facts: Some(warning_facts())
            })
        );
    }

    #[test]
    fn a_reply_that_says_the_request_overrode_a_block_is_an_overridden_switch() {
        let line = format!("{}{DAEMON_TAIL}", block_line());

        assert_eq!(
            of_reply(&reply_with(&line)),
            Some(Finding::Overridden {
                line: line.clone(),
                facts: None
            })
        );
        assert_eq!(
            of_reply(&reply_with_object(&line, &block_facts())),
            Some(Finding::Overridden {
                line,
                facts: Some(block_facts())
            })
        );
    }

    #[test]
    fn the_tail_this_reader_looks_for_is_the_one_the_daemon_writes() {
        assert_eq!(OVERRODE_TAIL, DAEMON_TAIL);
    }

    #[test]
    fn a_reply_with_nothing_to_say_is_no_finding() {
        for body in [
            r#"{"ok":true,"active_model":"example-27b-mtp"}"#,
            // The key is there and empty: the check said nothing.
            r#"{"ok":true,"preflight":""}"#,
            r#"{"ok":true,"preflight":null}"#,
            r#"{"ok":true,"preflight":7}"#,
            // The figures of a check with no line: nothing for the footer to show.
            r#"{"ok":true,"preflight_facts":{"model":"x","weights_mib":1}}"#,
            "not json",
            "[]",
        ] {
            assert_eq!(of_reply(&Ok(body.to_string())), None, "{body}");
        }
    }

    #[test]
    fn the_daemons_409_for_a_block_is_a_typed_block_without_the_command_line_advice() {
        assert_eq!(
            of_reply(&Err(block_reply())),
            Some(Finding::Blocked {
                words: block_line(),
                facts: Some(block_facts())
            })
        );
    }

    #[test]
    fn a_block_is_recognised_by_its_code_and_by_nothing_else() {
        let words = "model x cannot fit: its weights alone are 9 MiB and the machine has 8 MiB \
                     of VRAM and RAM together";
        let body = |code: &str| {
            let code = if code.is_empty() {
                String::new()
            } else {
                format!(",\"error_code\":\"{code}\"")
            };
            format!("{{\"ok\":false,\"error\":\"{words}\"{code}}}")
        };
        // The code makes it a block, whatever else the reply says.
        assert_eq!(
            of_reply(&Err(refusal(409, &body("preflight_blocked")))),
            Some(Finding::Blocked {
                words: words.to_string(),
                facts: None
            })
        );
        // The same words without the code (an older daemon), or under another code, are
        // an ordinary refusal; so is the code outside a 409.
        for (status, code) in [
            (409, ""),
            (409, "conflict"),
            (409, "lifecycle_conflict"),
            (503, "preflight_blocked"),
            (400, "preflight_blocked"),
        ] {
            assert_eq!(
                of_reply(&Err(refusal(status, &body(code)))),
                None,
                "{status} {code:?}"
            );
        }
    }

    #[test]
    fn the_tui_reads_the_code_first() {
        // The code, not the words and not the figures, is what makes a `409` the preflight's
        // block: the daemon's numbers ride beside a sentence it reworded, and the same numbers
        // under no code are an ordinary refusal.
        let with_code = json!({
            "ok": false,
            "error": "no room for x",
            "error_code": PREFLIGHT_BLOCKED,
            "preflight_facts": block_facts(),
        })
        .to_string();
        assert_eq!(
            of_reply(&Err(refusal(409, &with_code))),
            Some(Finding::Blocked {
                words: "no room for x".to_string(),
                facts: Some(block_facts())
            })
        );
        for body in [
            // The block's own words, and its figures, with no code: an older daemon's refusal.
            json!({"ok": false, "error": block_line(), "preflight_facts": block_facts()})
                .to_string(),
            // A code of its own, with the preflight's figures beside it.
            json!({"ok": false, "error": block_line(), "error_code": "conflict", "preflight_facts": block_facts()})
                .to_string(),
        ] {
            assert_eq!(of_reply(&Err(refusal(409, &body))), None, "{body}");
        }
    }

    #[test]
    fn the_wording_of_a_block_does_not_matter_to_recognising_it() {
        let reworded = r#"{"ok":false,"error":"no room for x","error_code":"preflight_blocked"}"#;

        assert_eq!(
            of_reply(&Err(refusal(409, reworded))),
            Some(Finding::Blocked {
                words: "no room for x".to_string(),
                facts: None
            })
        );
    }

    #[test]
    fn any_other_refusal_is_no_finding() {
        for (status, body) in [
            (409, r#"{"ok":false,"error":"transition already running"}"#),
            (409, r#"{"ok":false,"error":"port 8081 is busy"}"#),
            (409, "transition already running"),
            (409, "[]"),
            (503, r#"{"ok":false,"error":"daemon is shutting down"}"#),
        ] {
            assert_eq!(of_reply(&Err(refusal(status, body))), None, "{body}");
        }
        // A call that never reached the daemon says nothing about memory.
        assert_eq!(
            of_reply(&Err(failure_with_text("connection refused"))),
            None
        );
    }

    #[test]
    fn the_figures_are_the_two_the_daemons_lines_state() {
        assert_eq!(figures(&warning_line()), Some((45_000, 32_000)));
        assert_eq!(figures(&block_line()), Some((100_000, 92_000)));
        assert_eq!(
            figures(&format!("{}{DAEMON_TAIL}", block_line())),
            Some((100_000, 92_000))
        );
        // A line this build cannot read is no pair of figures, and is shown whole.
        for line in [
            "",
            "model x may not fit",
            "it needs 45000 MiB",
            "a 1 MiB b 2 MiB c 3 MiB",
            "about 4.5 MiB and 7 MiB",
        ] {
            assert_eq!(figures(line), None, "{line:?}");
        }
    }

    #[test]
    fn the_object_of_the_reply_is_read_before_the_words_of_the_line() {
        // A reworded line whose figures the object states: the object is what the dashboard shows.
        let line = "model x may not fit: it needs about 4 MiB and 5 MiB are available to it";
        let weights = "model x cannot fit: its weights alone are 6 MiB and the machine has 7 MiB \
                       of VRAM and RAM together";

        assert_eq!(
            needs_and_available(Some(&warning_facts()), line),
            Some((45_000, 32_000))
        );
        assert_eq!(
            weights_and_machine(Some(&block_facts()), weights),
            Some((100_000, 92_000)),
            "the machine of the object is the sum of its two totals"
        );
    }

    #[test]
    fn a_reply_of_an_older_daemon_falls_back_to_the_figures_of_the_line() {
        assert_eq!(
            needs_and_available(None, &warning_line()),
            Some((45_000, 32_000))
        );
        assert_eq!(
            weights_and_machine(None, &block_line()),
            Some((100_000, 92_000))
        );
        // A figure the host did not report is absent from the object, and the words are all
        // there is: the line's pair, not a missing number.
        let no_available = PreflightFacts {
            available_mib: None,
            ..warning_facts()
        };
        assert_eq!(
            needs_and_available(Some(&no_available), &warning_line()),
            Some((45_000, 32_000))
        );
        let no_weights = PreflightFacts {
            weights_mib: None,
            ..block_facts()
        };
        assert_eq!(
            weights_and_machine(Some(&no_weights), &block_line()),
            Some((100_000, 92_000))
        );
        let half_a_machine = PreflightFacts {
            ram_total_mib: None,
            ..block_facts()
        };
        assert_eq!(
            weights_and_machine(Some(&half_a_machine), &block_line()),
            Some((100_000, 92_000)),
            "one total is no machine"
        );
    }
}
