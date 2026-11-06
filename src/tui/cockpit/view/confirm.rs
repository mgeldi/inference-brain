//! The confirmation box: a small centered box that says what will happen, and asks.

use super::{At, frame, popup_rect, put, width_of, wrap_words};
use crate::protocol::requests::ProbeProfile;
use crate::tui::PendingAction;
use crate::tui::cockpit::derive;
use crate::tui::cockpit::model::Phase;
use crate::tui::cockpit::state::Cockpit;
use crate::tui::cockpit::theme::Theme;
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

/// The text of the box wraps at this many columns.
const TEXT_WIDTH: usize = 56;

/// The name a model goes by on screen: the catalog's, or the key.
fn model_name(cockpit: &Cockpit, key: &str) -> String {
    cockpit
        .vm
        .all_models
        .iter()
        .find(|row| row.key == key)
        .map_or_else(|| key.to_string(), |row| row.name.clone())
}

/// What is loaded now, for a sentence that names it.
fn loaded(cockpit: &Cockpit) -> String {
    cockpit
        .vm
        .header
        .display
        .clone()
        .unwrap_or_else(|| "the model".to_string())
}

/// What a request in flight would come to.
fn cut(cockpit: &Cockpit) -> Option<&'static str> {
    matches!(cockpit.vm.phase, Phase::Running(_)).then_some("The running request will be cut.")
}

/// What a switch to another model comes to in the state the daemon is in.
fn switch_line(cockpit: &Cockpit) -> Option<String> {
    let vm = &cockpit.vm;
    match &vm.phase {
        Phase::Running(_) => Some("The running request will be cut.".to_string()),
        Phase::Ready => Some(format!("{} is stopped first.", loaded(cockpit))),
        Phase::Loading(_) => Some("The model that is loading is dropped.".to_string()),
        // A client holds the GPU: the daemon refuses any change of model until it is back.
        Phase::Lent(lent) if !lent.holders.is_empty() => Some(format!(
            "The daemon refuses while the GPU is lent to {}.",
            lent.holders.join(", ")
        )),
        // The lease has ended: a model started now wins over the reload that waits, and starts
        // at once instead of waiting for the card.
        Phase::Lent(lent) => Some(match lent.reload.as_ref().and_then(|reload| reload.model.as_ref()) {
            Some(model) => format!(
                "It replaces the reload of {} that is waiting for the card, and starts at once, without waiting for the card to settle.",
                model_name(cockpit, model)
            ),
            None => "It replaces the reload that is waiting for the card, and starts at once, without waiting for the card to settle.".to_string(),
        }),
        _ => None,
    }
}

/// The clients that hold the GPU, as the take-back box lists them: `2 clients: a, b`, and
/// the first few when there are many.
fn holders(names: &[String]) -> String {
    const SHOWN: usize = 3;
    let more = names.len().saturating_sub(SHOWN);
    let list = names[..names.len() - more].join(", ");
    let tail = if more > 0 { ", …" } else { "" };
    format!(
        "{} client{}: {list}{tail}",
        names.len(),
        if names.len() == 1 { "" } else { "s" }
    )
}

/// The question and what confirming it does, one paragraph each.
fn question(cockpit: &Cockpit, action: &PendingAction) -> Vec<String> {
    match action {
        PendingAction::Switch { model } => switch_question(cockpit, model),
        PendingAction::SwitchAnyway { model } => blocked_question(cockpit, model),
        PendingAction::Stop => stop_question(cockpit),
        PendingAction::Restart => restart_question(cockpit),
        PendingAction::Fallback => fallback_question(cockpit),
        PendingAction::LeaseRevoke => revoke_question(cockpit),
        PendingAction::Mode {
            mode,
            preserve_thinking,
        } => mode_question(cockpit, mode, *preserve_thinking),
        PendingAction::ContextProbeStart { model, profile } => {
            probe_start_question(cockpit, model, *profile)
        }
        PendingAction::ContextProbeCancel => vec!["Cancel the running context probe?".into()],
        PendingAction::ContextProbeEstimate { model } => vec![format!(
            "Estimate the context for {}?",
            model_name(cockpit, model)
        )],
        PendingAction::ContextProbeApply => probe_apply_question(cockpit),
        // The price is saved straight from the settings field; these only name what the action
        // would do should a confirmation ever stand in front of it.
        PendingAction::SetTariff { per_kwh, currency } => vec![format!(
            "Set the electricity price to {}/kWh?",
            derive::price(*per_kwh, currency)
        )],
        PendingAction::ClearTariff => {
            vec!["Clear the electricity price? It goes away for every client.".to_string()]
        }
        PendingAction::MigrateTariff { per_kwh } => vec![format!(
            "Move the electricity price of {}/kWh to the background service?",
            derive::price(*per_kwh, "EUR")
        )],
    }
}

fn switch_question(cockpit: &Cockpit, model: &str) -> Vec<String> {
    // `R` on a crashed model: the daemon forgot it when it stopped, so it is started by
    // name (`/restart` would start the fallback model).
    if matches!(&cockpit.vm.phase, Phase::Crashed(crash) if crash.model.as_deref() == Some(model)) {
        return vec![
            format!("Start {} again?", model_name(cockpit, model)),
            "It stopped after an unexpected exit and stays stopped until started.".to_string(),
        ];
    }
    let mut paragraphs = vec![format!("Switch to {}?", model_name(cockpit, model))];
    paragraphs.extend(switch_line(cockpit));
    paragraphs
}

/// The memory preflight refused a switch: what it said, and the question that starts it
/// anyway. The words are the daemon's, kept by `cockpit::preflight` when the refusal came in;
/// the model goes by the name the catalog gives it, as everywhere in this box. A question whose
/// finding is gone states the fact and invents no reason.
fn blocked_question(cockpit: &Cockpit, model: &str) -> Vec<String> {
    let name = model_name(cockpit, model);
    let sentence = match &cockpit.preflight.blocked {
        Some(blocked) if blocked.model == model => blocked.sentence(&name),
        _ => format!("{name} cannot fit."),
    };
    vec![sentence, "Start anyway?".to_string()]
}

fn stop_question(cockpit: &Cockpit) -> Vec<String> {
    let mut paragraphs = vec![
        format!("Stop {}?", loaded(cockpit)),
        match &cockpit.vm.fallback_model {
            Some(fallback) => format!(
                "The fallback model {} starts in its place.",
                model_name(cockpit, fallback)
            ),
            None => "The fallback model starts in its place.".to_string(),
        },
    ];
    paragraphs.extend(cut(cockpit).map(str::to_string));
    paragraphs
}

fn restart_question(cockpit: &Cockpit) -> Vec<String> {
    let second = match &cockpit.vm.phase {
        Phase::Loading(_) => "The load starts over.".to_string(),
        _ => cut(cockpit)
            .unwrap_or("It reloads with the same settings.")
            .to_string(),
    };
    vec![format!("Restart {}?", loaded(cockpit)), second]
}

fn fallback_question(cockpit: &Cockpit) -> Vec<String> {
    let vm = &cockpit.vm;
    let mut paragraphs = vec![
        match &vm.fallback_model {
            Some(fallback) => {
                format!(
                    "Switch to the fallback model {}?",
                    model_name(cockpit, fallback)
                )
            }
            None => "Switch to the fallback model?".to_string(),
        },
        match &vm.phase {
            Phase::Idle => "Nothing is loaded, so it only starts.".to_string(),
            Phase::Crashed(_) => "The model that stopped stays stopped.".to_string(),
            _ => switch_line(cockpit).unwrap_or_default(),
        },
    ];
    paragraphs.retain(|paragraph| !paragraph.is_empty());
    paragraphs
}

fn revoke_question(cockpit: &Cockpit) -> Vec<String> {
    // What the daemon does: every lease ends and the model that was stopped for the
    // lend starts at once, without the wait for the card to settle.
    let clients = match &cockpit.vm.phase {
        Phase::Lent(lent) if !lent.holders.is_empty() => {
            format!(" ({})", holders(&lent.holders))
        }
        _ => String::new(),
    };
    // The daemon does not say which model it will start, and a lease taken while
    // nothing was loaded restores nothing.
    vec![
        "Take the GPU back?".to_string(),
        format!(
            "Every lease ends{clients} and the model stopped for the lend, if there was one, starts at once, without waiting for the card to settle."
        ),
    ]
}

fn mode_question(cockpit: &Cockpit, mode: &str, preserve_thinking: bool) -> Vec<String> {
    vec![
        format!(
            "Apply runtime mode {mode} with preserve thinking {}?",
            if preserve_thinking { "on" } else { "off" }
        ),
        match cut(cockpit) {
            Some(cut) => format!("{} restarts with it. {cut}", loaded(cockpit)),
            None => format!("{} restarts with it.", loaded(cockpit)),
        },
    ]
}

fn probe_start_question(cockpit: &Cockpit, model: &str, profile: ProbeProfile) -> Vec<String> {
    let consequence = match &cockpit.vm.phase {
        Phase::Running(_) => {
            "It stops the loaded model while it runs and starts it again afterwards. The running request will be cut."
                .to_string()
        }
        Phase::Ready | Phase::Loading(_) => {
            "It stops the loaded model while it runs and starts it again afterwards."
                .to_string()
        }
        Phase::Lent(lent) if !lent.holders.is_empty() => format!(
            "The daemon refuses while the GPU is lent to {}.",
            lent.holders.join(", ")
        ),
        // The lease has ended and a reload waits: the probe does not cancel it.
        Phase::Lent(lent) => {
            let waiting = match lent.reload.as_ref().and_then(|reload| reload.model.as_ref()) {
                Some(model) => format!("The reload of {}", model_name(cockpit, model)),
                None => "The reload".to_string(),
            };
            format!(
                "Nothing is loaded, so nothing is stopped. {waiting} that is waiting for the card stays armed."
            )
        }
        _ => "Nothing is loaded, so nothing is stopped and nothing is started again."
            .to_string(),
    };
    vec![
        format!(
            "Run a {profile} context probe on {}?",
            model_name(cockpit, model)
        ),
        consequence,
    ]
}

fn probe_apply_question(cockpit: &Cockpit) -> Vec<String> {
    let last = cockpit.vm.probe.last.as_ref();
    let recommendation = last
        .and_then(|last| last.recommended_context)
        .map_or_else(|| "the recommended context".to_string(), derive::compact);
    let model = last
        .and_then(|last| last.model.as_deref())
        .map(|model| format!(" for {}", model_name(cockpit, model)))
        .unwrap_or_default();
    vec![
        if cockpit.tune.run_finished {
            format!("The probe finished and recommends {recommendation}{model}. Apply it?")
        } else {
            format!("Apply {recommendation}{model}?")
        },
        "It is written to the model config; the running model needs a restart or a switch to use it."
            .into(),
    ]
}

/// The keys that answer the question. Most take `y` or ⏎ for yes; the one that starts a model
/// the memory preflight refused takes `y` alone, and ⏎ says no (`Scope::ConfirmAnyway`).
fn answers(theme: &Theme, action: &PendingAction) -> Vec<(&'static str, Style)> {
    let (key, text, gap) = (theme.accent, theme.value, theme.label);
    if matches!(action, PendingAction::SwitchAnyway { .. }) {
        return vec![
            ("y", key),
            (" yes", text),
            ("     ", gap),
            ("n", key),
            (" / ", gap),
            ("⏎", key),
            (" / ", gap),
            ("Esc", key),
            (" no", text),
        ];
    }
    vec![
        ("y", key),
        (" / ", gap),
        ("⏎", key),
        (" yes", text),
        ("     ", gap),
        ("n", key),
        (" / ", gap),
        ("Esc", key),
        (" no", text),
    ]
}

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit, action: &PendingAction) {
    let theme = &cockpit.theme;
    let room = TEXT_WIDTH
        .min(usize::from(area.width).saturating_sub(8))
        .max(12);
    let lines: Vec<String> = question(cockpit, action)
        .iter()
        .flat_map(|paragraph| wrap_words(paragraph, room))
        .collect();
    let answers = answers(theme, action);
    let answer_width: usize = answers.iter().map(|(text, _)| width_of(text)).sum();
    let wide = lines
        .iter()
        .map(|line| width_of(line))
        .max()
        .unwrap_or(0)
        .max(answer_width);
    // Borders and two columns of padding on each side; the question, a blank row, the answers.
    let rect = popup_rect(area, wide + 6, lines.len() + 2 + 2);
    let inner = frame(buffer, rect, theme, "Confirm");
    if inner.is_empty() {
        return;
    }
    let (x0, x1) = (inner.x + 2, inner.right().saturating_sub(1));
    for (offset, line) in lines.iter().enumerate() {
        let y = inner.y + saturating_u16_from_usize(offset);
        if y >= inner.bottom() {
            return;
        }
        put(buffer, At::row((x0, x1), y), line, theme.value);
    }
    let y = inner.y + saturating_u16_from_usize(lines.len()) + 1;
    if y >= inner.bottom() {
        return;
    }
    let mut x = x0;
    for (text, style) in answers {
        x = put(buffer, At { x, y, right: x1 }, text, style);
    }
}
