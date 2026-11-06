//! SESSION: one line of what the loaded model has done since it started: tokens, cache,
//! speed, the energy it took and, once the owner has set a price, what that cost.

use super::{
    INDENT, Segment, gateway, header, heading, now, put_sides, quantity, reading, right_edge, text,
};
use crate::tui::cockpit::derive;
use crate::tui::cockpit::model::{HostView, Loading, Phase, SessionView, ViewModel};
use crate::tui::cockpit::state::Cockpit;
use crate::tui::cockpit::theme::{Family, Theme};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    if area.is_empty() || area.width < 8 {
        return;
    }
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let mut line = vec![heading(theme, "SESSION")];
    match &vm.session {
        Some(session) => line.extend(counters(session, cockpit)),
        None => {
            let note = match &vm.phase {
                Phase::Running(_) | Phase::Ready => {
                    // The row's own width decides how much of the declared reason fits on it (U1).
                    let width = usize::from(right_edge(area).saturating_sub(area.x + INDENT));
                    line.extend(gateway::session_note(cockpit, width));
                    None
                }
                Phase::Loading(loading) => Some(loading_note(vm, loading)),
                Phase::Lent(_) | Phase::Crashed(_) | Phase::Idle => {
                    Some("no model loaded".to_string())
                }
                Phase::Connecting | Phase::Disconnected(_) | Phase::Unreadable(_) => None,
            };
            if let Some(note) = note {
                line.push(text(90, "  ", note, theme.label));
            }
        }
    }
    put_sides(
        buffer,
        area.y,
        (area.x + INDENT, right_edge(area)),
        (line, Vec::new()),
        theme.label,
    );
}

/// What is loading and for how long: `loading <model> · 12 s`. The time counts only once the
/// model's own startup has begun; before that the daemon's figures are the outgoing model's.
fn loading_note(vm: &ViewModel, loading: &Loading) -> String {
    let mut note = match header::model_name(vm) {
        Some(name) => format!("loading {name}"),
        None => "loading a model".to_string(),
    };
    if let Some(elapsed) = loading.elapsed_ms.filter(|_| now::own_startup(loading)) {
        note.push_str(&format!(" · {}", derive::secs(elapsed as f64 / 1000.0)));
    }
    note
}

/// The details in order, each dropped whole when the terminal is narrow: the higher the
/// priority, the longer it stays.
fn counters(session: &SessionView, cockpit: &Cockpit) -> Vec<Segment> {
    let theme = &cockpit.theme;
    let mut pieces: Vec<Segment> = Vec::new();
    if let Some(generated) = session.generated {
        pieces.push(Segment::parts(
            90,
            "",
            quantity(
                theme,
                Family::Tokens,
                derive::compact(generated),
                " tok out",
            ),
        ));
    }
    if let Some(evaluated) = session.evaluated {
        let mut parts = quantity(theme, Family::Tokens, derive::compact(evaluated), " prompt");
        if let Some(pct) = session.cached_pct {
            parts.push((" (".to_string(), theme.label));
            parts.extend(quantity(
                theme,
                Family::Cache,
                format!("{pct:.0}"),
                " % cached)",
            ));
        }
        pieces.push(Segment::parts(70, "", parts));
    }
    if let Some(tps) = session.avg_decode_tps {
        pieces.push(Segment::parts(
            60,
            "",
            quantity(theme, Family::Speed, derive::rate(tps), " tok/s avg"),
        ));
    }
    if let Some(requests) = session.requests {
        pieces.push(text(50, "", format!("{requests} requests"), theme.value));
    }
    pieces.extend(energy(session, &cockpit.vm.host, theme));
    pieces.extend(cost(session, cockpit));
    for (index, piece) in pieces.iter_mut().enumerate() {
        if index == 0 {
            piece.lead = "  ";
        } else if piece.lead.is_empty() {
            piece.lead = " · ";
        }
    }
    pieces
}

/// A label, then a reading of `family`: `GPU 560 Wh`.
fn labelled_reading(
    label: &str,
    words: &str,
    family: Family,
    theme: &Theme,
) -> Vec<(String, ratatui::style::Style)> {
    let mut parts = vec![(label.to_string(), theme.label)];
    parts.extend(reading(theme, family, words));
    parts
}

/// The energy since load: the board's, the CPU package's when the daemon reads one, and their
/// total, which is what the run cost is priced from. The CPU figure is the whole package, every
/// process, and says `pkg`; where the reading comes from and the power right now follow it when
/// there is room. The total outlives both parts, so no width shows a part of what the cost is
/// made of and hides the sum.
fn energy(session: &SessionView, host: &HostView, theme: &Theme) -> Vec<Segment> {
    let mut pieces = Vec::new();
    if let Some(gpu) = session.energy_j {
        pieces.push(Segment::parts(
            63,
            "",
            labelled_reading("GPU ", &derive::energy(gpu), Family::Energy, theme),
        ));
    }
    if let Some(cpu) = session.cpu_energy_j {
        pieces.push(Segment::parts(
            45,
            "",
            labelled_reading("CPU pkg ", &derive::energy(cpu), Family::Energy, theme),
        ));
        let mut note: Vec<String> = host.cpu_source.clone().into_iter().collect();
        note.extend(host.cpu_power_w.map(|watts| format!("{watts:.0} W now")));
        if !note.is_empty() {
            pieces.push(text(
                20,
                " ",
                format!("({})", note.join(" · ")),
                theme.label,
            ));
        }
    }
    if let Some((gpu, cpu)) = session.energy_j.zip(session.cpu_energy_j) {
        pieces.push(Segment::parts(
            64,
            "",
            labelled_reading("Total ", &derive::energy(gpu + cpu), Family::Energy, theme),
        ));
    }
    pieces
}

/// The run's electricity including idle, at the price the background service applies,
/// alongside the token-weighted request average for this model/runtime profile. Both figures
/// are the daemon's (it prices them at its tariff). A daemon without an `energy` component
/// cannot take a price and gets no hint; otherwise, without a tariff the hint toward the price
/// row stays for any launch with an energy reading or a rate.
fn cost(session: &SessionView, cockpit: &Cockpit) -> Vec<Segment> {
    let theme = &cockpit.theme;
    let energy = cockpit.vm.energy.as_ref();
    let tariff = energy.and_then(|energy| energy.tariff.as_ref());
    if tariff.is_none() {
        if energy.is_none() || (session.energy_j.is_none() && session.rate.is_none()) {
            return Vec::new();
        }
        return vec![Segment::parts(
            65,
            " · ",
            vec![
                ("p".to_string(), theme.accent),
                (" → price".to_string(), theme.label),
            ],
        )];
    }
    if session.cost_since_load.is_none() && session.rate.is_none() {
        return Vec::new();
    }
    let mut pieces = Vec::new();
    if let Some(cost) = session.cost_since_load.as_ref() {
        let mut parts = quantity(
            theme,
            Family::Energy,
            derive::money(cost.total, &cost.currency),
            "",
        );
        if cost.cpu.is_none() {
            parts.push((" GPU only".to_string(), theme.label));
        }
        pieces.push(Segment::parts(72, " · ", parts));
    }
    if let Some(parts) = average_cost(session.rate.as_ref(), theme) {
        // Keep all qualifiers with the rate, including when whole details are dropped to fit.
        pieces.push(Segment::parts(71, " · ", parts));
    }
    pieces
}

/// The token-weighted average cost per million output tokens, with its qualifiers (the basis,
/// the coverage, the approximations); `None` when the daemon publishes no rate or the rate has
/// no price applied.
fn average_cost(
    rate: Option<&crate::protocol::energy::ElectricityRateDto>,
    theme: &Theme,
) -> Option<Vec<(String, Style)>> {
    let rate = rate?;
    let cost = rate.cost_per_million_output?;
    let currency = rate.currency.as_deref().unwrap_or("EUR");
    let mut parts = vec![("avg ".to_string(), theme.label)];
    parts.extend(quantity(
        theme,
        Family::Energy,
        derive::money(cost, currency),
        "/1M out",
    ));
    if rate.basis == crate::protocol::energy::RateBasis::Gpu {
        parts.push((" GPU only".to_string(), theme.label));
    }
    if let Some(measured) = rate.measured_pct {
        parts.push((format!(" · {measured}% measured"), theme.label));
    }
    if rate.approximate {
        parts.push((" · approx".to_string(), theme.label));
    }
    if rate.few {
        parts.push((" · few".to_string(), theme.label));
    }
    Some(parts)
}
