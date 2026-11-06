//! The header line: the product mark, the state chip (glyph and word, never a hue alone), the
//! model, and on the right the runtime mode, uptime and port.

use super::{At, INDENT, Segment, fit_segments, put_segments, right_edge, total_width};
use crate::protocol::status::{StartupState, TransitionPhase};
use crate::tui::cockpit::derive;
use crate::tui::cockpit::model::{Loading, Phase, ViewModel};
use crate::tui::cockpit::state::Cockpit;
use crate::tui::cockpit::theme::Theme;
use crate::units::{saturating_u16_from_usize, saturating_usize};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

/// The spinner's frames, one per 125 ms.
const SPINNER: [char; 4] = ['◐', '◓', '◑', '◒'];

/// The chip for the phase: glyph, word and style. A loading switch reads the daemon's
/// transition phase first, so the chip says what is going on now, not the outgoing model's
/// startup state.
fn chip(cockpit: &Cockpit) -> (String, Style) {
    let theme = &cockpit.theme;
    let neutral = theme
        .label
        .add_modifier(Modifier::REVERSED | Modifier::BOLD);
    match &cockpit.vm.phase {
        Phase::Running(_) | Phase::Ready => ("● RUNNING".to_string(), theme.accent_chip),
        Phase::Loading(_) => {
            let frame = SPINNER[saturating_usize(cockpit.spinner % SPINNER.len() as u64)];
            (format!("{frame} LOADING"), theme.warn_chip)
        }
        Phase::Lent(_) => ("◌ GPU LENT".to_string(), theme.warn_chip),
        Phase::Crashed(_) => ("✕ CRASHED".to_string(), theme.danger_chip),
        Phase::Idle => ("○ IDLE".to_string(), neutral),
        Phase::Disconnected(_) => ("✕ NO DAEMON".to_string(), theme.danger_chip),
        Phase::Unreadable(_) => ("! STATUS UNREADABLE".to_string(), theme.warn_chip),
        Phase::Connecting => ("◌ CONNECTING".to_string(), neutral),
    }
}

/// What a loading model is doing right now, from the daemon's transition phase; the model's
/// own startup state only tells once the switch has got as far as its process.
fn loading_step(loading: &Loading) -> &'static str {
    match loading.transition_phase {
        Some(TransitionPhase::SavingCache) => "saving the cache",
        Some(TransitionPhase::Stopping) => "stopping the old model",
        Some(TransitionPhase::ReleasingGpu) => "releasing the GPU",
        Some(TransitionPhase::RestoringCache) => "restoring the cache",
        Some(TransitionPhase::Spawning) => "starting",
        // A phase this build has no word for is said so, not guessed from the launch.
        Some(TransitionPhase::Unknown) => "unknown",
        _ => match loading.state {
            Some(StartupState::MainLoop) => "warming up",
            Some(StartupState::RestoringCache) => "restoring the cache",
            Some(StartupState::Failed) => "startup failed",
            // A word this build has no name for is said so, not guessed.
            Some(StartupState::Unknown) => "unknown",
            _ => "loading weights",
        },
    }
}

/// The name of the model the header is about: the one being loaded while a switch is under
/// way (the running one is on its way out), else the running one, or the one that crashed.
pub(super) fn model_name(vm: &ViewModel) -> Option<String> {
    let by_key = |key: &str| {
        vm.all_models
            .iter()
            .find(|row| row.key == key)
            .map_or_else(|| key.to_string(), |row| row.name.clone())
    };
    match &vm.phase {
        Phase::Loading(loading) => loading
            .target
            .as_deref()
            .map(by_key)
            .or_else(|| vm.header.display.clone()),
        Phase::Crashed(crash) => crash.model.as_deref().map(by_key),
        _ => vm.header.display.clone(),
    }
}

/// The header's segments, the left side first, and how many belong to the left side.
fn segments(cockpit: &Cockpit, theme: &Theme) -> (Vec<Segment>, usize) {
    let mut segments = left_segments(cockpit, theme);
    let left_len = segments.len();
    segments.extend(right_segments(&cockpit.vm, theme));
    (segments, left_len)
}

/// The mark, the state chip, the warnings, the model with what it is doing, and its context.
fn left_segments(cockpit: &Cockpit, theme: &Theme) -> Vec<Segment> {
    let vm = &cockpit.vm;
    let (chip_text, chip_style) = chip(cockpit);
    let mut left = vec![
        Segment::text(
            100,
            "",
            "◆ INFERENCE BRAIN".to_string(),
            theme.accent.add_modifier(Modifier::BOLD),
        ),
        Segment::chip(100, " ", chip_text, chip_style),
    ];
    // What the daemon says is wrong, in the warn style right after the state: the reason is
    // on a NOW line.
    for warning in &vm.warnings {
        left.push(Segment::chip(
            96,
            " ",
            format!("▲ {}", warning.badge),
            theme.warn_chip,
        ));
    }
    let name = model_name(vm);
    if let Some(name) = &name {
        left.push(Segment::text(90, " ", name.clone(), theme.value));
    }
    if let Phase::Loading(loading) = &vm.phase {
        left.push(Segment::text(
            80,
            " · ",
            loading_step(loading).to_string(),
            theme.value,
        ));
    }
    // A model's display name usually carries its context already (`… · 262k`).
    if let Some(context) = shown_context(vm).map(derive::context_k)
        && name.as_ref().is_some_and(|name| !name.contains(&context))
    {
        left.push(Segment::text(60, " · ", context, theme.label));
    }
    left
}

/// The context to show beside the model's name. While a switch is under way it is the
/// target's, not the outgoing model's.
fn shown_context(vm: &ViewModel) -> Option<u64> {
    match &vm.phase {
        Phase::Loading(Loading {
            target: Some(target),
            ..
        }) => vm
            .all_models
            .iter()
            .find(|row| row.key == *target)
            .and_then(|row| row.context),
        _ => vm.header.context,
    }
}

/// The runtime mode, the uptime and the port.
fn right_segments(vm: &ViewModel, theme: &Theme) -> Vec<Segment> {
    let dim = theme.label;
    // While a switch is under way the runtime, and so the mode and the uptime, is still the
    // outgoing model's: the right-hand side says nothing until the new one is up. A phase this
    // build has no word for says nothing about a switch, so the runtime is shown as it is.
    let switching = matches!(
        &vm.phase,
        Phase::Loading(Loading {
            transition_phase: Some(phase),
            ..
        }) if *phase != TransitionPhase::Unknown
    );
    let mut right = Vec::new();
    let mode = match (&vm.header.mode, vm.header.think) {
        (Some(mode), Some(think)) => Some(format!(
            "{mode} · think {}",
            if think { "on" } else { "off" }
        )),
        (Some(mode), None) => Some(mode.clone()),
        (None, Some(think)) => Some(format!("think {}", if think { "on" } else { "off" })),
        (None, None) => None,
    };
    // The first right-hand segment's lead is the least gap kept between the two sides.
    if let Some(mode) = mode.filter(|_| !switching) {
        right.push(Segment::text(40, "    ", mode, dim));
    }
    if let Some(uptime) = vm.header.uptime_ms.filter(|_| !switching) {
        right.push(Segment::text(
            30,
            "   ",
            format!("up {}", derive::uptime(uptime)),
            dim,
        ));
    }
    if let Some(port) = vm.header.port {
        right.push(Segment::text(20, "   ", format!(":{port}"), dim));
    }
    right
}

pub(in crate::tui::cockpit) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    if area.is_empty() {
        return;
    }
    let theme = &cockpit.theme;
    let (segments, left_len) = segments(cockpit, theme);
    let width = usize::from(area.width);
    // The same gutter at both edges as the sections under it.
    let keep = fit_segments(&segments, width.saturating_sub(2 * usize::from(INDENT)));

    let (left, right) = segments.split_at(left_len);
    let (keep_left, keep_right) = keep.split_at(left_len);
    let edge = right_edge(area);
    put_segments(
        buffer,
        At {
            x: area.x + INDENT,
            y: area.y,
            right: edge,
        },
        left,
        keep_left,
        theme.label,
    );
    if keep_right.iter().any(|kept| *kept) {
        // Right-aligned, the gutter short of the edge. The kept width has no lead in front,
        // so the gap the fit reserved stays between the two sides.
        let used = saturating_u16_from_usize(total_width(right, keep_right));
        let start = edge.saturating_sub(used);
        put_segments(
            buffer,
            At {
                x: start,
                y: area.y,
                right: edge,
            },
            right,
            keep_right,
            theme.label,
        );
    }
}
