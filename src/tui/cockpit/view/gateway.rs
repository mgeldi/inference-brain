//! What the cockpit says about a model's requests when the engine's own figures are missing or
//! silent (T-094): the reason its backend kind declares, and what the public port counted. The
//! daemon publishes both in `request_telemetry` of the status (`protocol::request_telemetry`);
//! this module words them for the SESSION line, the SPEED chart and the NOW section, which used
//! to say "telemetry unavailable", "no requests" and "waiting for requests" of a model that was
//! busy serving.
//!
//! The rule the wording keeps:
//!
//! - while the port's count shows activity (a request in flight, or one started in the hour) no
//!   line says there are no requests;
//! - the point of the reason is to say **why** the engine shows nothing, so where a row has room
//!   the words of the declaration are shown — the whole sentence, else its first clause — and the
//!   humanized code (`(not read)`) stands only where the width forces it (U1);
//! - a status without the key is an older daemon's, and reads as it always did.

use super::{Segment, natural_width, text, width_of};
use crate::protocol::request_telemetry::{GatewayRequestsDto, TelemetryGapDto};
use crate::tui::cockpit::derive;
use crate::tui::cockpit::model::ViewModel;
use crate::tui::cockpit::state::{Cockpit, SpeedWindow};
use crate::tui::cockpit::theme::{Family, Theme};

/// How many requests the port started in `window`.
fn started_in(gateway: &GatewayRequestsDto, window: SpeedWindow) -> u64 {
    match window {
        SpeedWindow::OneMin => gateway.started_1m,
        SpeedWindow::TenMin => gateway.started_10m,
        SpeedWindow::OneHour => gateway.started_1h,
    }
}

/// `1 request`, `2 requests`.
fn requests(count: u64) -> String {
    let noun = if count == 1 { "request" } else { "requests" };
    format!("{count} {noun}")
}

/// A reason code in words: `not_read` reads `not read`. The shortest form of the reason, for a
/// row that has room for nothing longer.
fn reason_words(code: &str) -> String {
    code.replace('_', " ")
}

/// The reason as the declaration writes it, in the forms a row may take: the whole sentence, its
/// first clause (what stands before the `;`), and the code in words.
fn reason_forms(gap: &TelemetryGapDto) -> Vec<String> {
    let clause = gap
        .reason
        .split(';')
        .next()
        .unwrap_or(gap.reason.as_str())
        .trim()
        .to_string();
    let code = format!("no engine telemetry ({})", reason_words(&gap.code));
    [gap.reason.clone(), clause, code]
        .into_iter()
        .filter(|words| !words.is_empty())
        .collect()
}

/// The longest of `forms` that is `room` columns wide, and the shortest of them when none is.
fn longest_fitting(forms: &[String], room: usize) -> &str {
    forms
        .iter()
        .find(|words| width_of(words) <= room)
        .map(String::as_str)
        .or_else(|| forms.last().map(String::as_str))
        .unwrap_or_default()
}

/// The requests the port started in the window the chart shows: `7 requests in the last 10 min`.
fn in_window(cockpit: &Cockpit) -> String {
    let started = started_in(&cockpit.vm.request_telemetry.gateway, cockpit.window);
    format!("{} in the {}", requests(started), cockpit.window.label())
}

/// What the port counted, as one line: `gateway: 7 requests in the last 10 min · 2 in flight`.
fn counts_line(cockpit: &Cockpit) -> String {
    let gateway = &cockpit.vm.request_telemetry.gateway;
    let mut counts = format!("gateway: {}", in_window(cockpit));
    if gateway.in_flight > 0 {
        counts.push_str(&format!(" · {} in flight", gateway.in_flight));
    }
    counts
}

/// The SESSION line's note for a model that has no lifetime telemetry to show: the reason the
/// engine gives nothing, in the longest words the row has room for, then the port's live counts.
/// Higher priorities stay on a narrow terminal, so the live count outlasts the counts of the
/// window and the tokens.
pub(super) fn session_note(cockpit: &Cockpit, width: usize) -> Vec<Segment> {
    let (vm, theme) = (&cockpit.vm, &cockpit.theme);
    let published = &vm.request_telemetry;
    if published.model.is_none() {
        return vec![text(90, "  ", "telemetry unavailable", theme.label)];
    }
    let gateway = &published.gateway;
    let mut counts = Vec::new();
    if gateway.in_flight > 0 {
        counts.push(text(
            85,
            " · ",
            format!("{} in flight", gateway.in_flight),
            theme.value,
        ));
    }
    counts.push(text(80, " · ", in_window(cockpit), theme.value));
    if gateway.usage_answers > 0 {
        counts.push(text(
            50,
            " · ",
            format!(
                "{} tok in, {} out",
                derive::compact(gateway.prompt_tokens),
                derive::compact(gateway.completion_tokens)
            ),
            theme.value,
        ));
    }
    if let Some(first) = counts.first_mut() {
        first.parts[0].0.insert_str(0, "gateway: ");
    }
    // The room the row has for the reason, once the section's name and the live count stand.
    let kept = width_of("SESSION") + 2 + 3 + natural_width(&counts[..1.min(counts.len())]);
    let words = published
        .gap
        .as_ref()
        .map(|gap| longest_fitting(&reason_forms(gap), width.saturating_sub(kept)).to_owned())
        .unwrap_or_else(|| "engine telemetry unavailable".to_owned());
    // `words` is the whole sentence whenever the row has room for it, so there is no tail to add
    // after the counts: the sentence is on the line once (N-3).
    let mut note = vec![text(90, "  ", words, theme.label)];
    note.extend(counts);
    note
}

/// Whether the port has words for the SPEED panel: a model is loaded, and either its engine
/// declares why it gives no figures or the port counted a request. The panel carries them
/// instead of a scale and a legend for a series nobody draws.
pub(super) fn speaks(cockpit: &Cockpit) -> bool {
    let published = &cockpit.vm.request_telemetry;
    published.model.is_some() && (published.gap.is_some() || published.gateway.is_active())
}

/// The SPEED chart's message when it has nothing to draw but the port has something to say, as
/// the rows of the panel: the port's counts for the chart's window, and under them the reason the
/// engine gives nothing, in the longest words a row of `width` has room for. `rows` is the room
/// the panel has for the message: with one row the reason shares it with the counts, in the form
/// that fits, and with two it stands on its own. `None` when the port counted nothing and the
/// engine declares no gap: the chart's own "no requests" is true then.
pub(super) fn chart_message(cockpit: &Cockpit, width: usize, rows: usize) -> Option<Vec<String>> {
    let published = &cockpit.vm.request_telemetry;
    if !speaks(cockpit) {
        return None;
    }
    let counts = counts_line(cockpit);
    let Some(gap) = published.gap.as_ref() else {
        return Some(vec![counts]);
    };
    let forms = reason_forms(gap);
    let joined = forms
        .iter()
        .map(|words| format!("{counts} · {words}"))
        .find(|message| width_of(message) <= width);
    let alone = rows > 1;
    let words = forms.iter().find(|words| width_of(words) <= width);
    if let (true, Some(words)) = (alone, words) {
        return Some(vec![counts, words.clone()]);
    }
    Some(vec![joined.unwrap_or(counts)])
}

/// The NOW section's words for a model that is up and that the engine reports idle, when the port
/// has requests in flight to it: the engine's silence is not the model's rest.
pub(super) fn busy_note(vm: &ViewModel) -> Option<String> {
    let in_flight = vm.request_telemetry.gateway.in_flight;
    (in_flight > 0).then(|| format!("busy · {in_flight} in flight (counted by the gateway)"))
}

/// The NOW rows of a model the engine reports idle while the port counts requests for it: what
/// the port counted, in the rows the section has empty (U3). Three rows at most, so the section
/// that has the fewest (three under its heading) shows every figure that there is (P3): the live
/// count with the chart's window, the totals since the model loaded, and the tokens the port
/// read. No row when the port counted nothing: then the section's rest is the truth.
pub(super) fn figure_rows(cockpit: &Cockpit, theme: &Theme) -> Vec<Segment> {
    let gateway = &cockpit.vm.request_telemetry.gateway;
    if cockpit.vm.request_telemetry.model.is_none() || !gateway.is_active() {
        return Vec::new();
    }
    let figures = theme.family(Family::Tokens);
    let mut rows = vec![Segment::parts(
        90,
        "",
        vec![
            ("in flight ".to_owned(), theme.label),
            (gateway.in_flight.to_string(), figures),
            (
                format!(
                    " · {} in the {}",
                    requests(started_in(gateway, cockpit.window)),
                    cockpit.window.label()
                ),
                theme.label,
            ),
        ],
    )];
    rows.push(Segment::parts(
        88,
        "",
        vec![
            ("since load ".to_owned(), theme.label),
            (
                format!("{} finished · {} failed", gateway.finished, gateway.failed),
                figures,
            ),
        ],
    ));
    if gateway.usage_answers > 0 {
        rows.push(Segment::parts(
            86,
            "",
            vec![
                ("tokens ".to_owned(), theme.label),
                (
                    format!(
                        "{} in, {} out",
                        derive::compact(gateway.prompt_tokens),
                        derive::compact(gateway.completion_tokens)
                    ),
                    figures,
                ),
            ],
        ));
    }
    rows
}
