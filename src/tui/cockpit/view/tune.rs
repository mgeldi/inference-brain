//! The tune pop-up: the runtime modes with the sampling each sets, the electricity price (read
//! only, the field is in Settings), and the context probe.

use super::{
    At, Segment, frame, natural_width, pair, popup_rect, price_readout, priority_below, put,
    put_sides, right_cell, tab_row, text,
};
use crate::protocol::models::RuntimeModeProfile;
use crate::runtime_modes::PRESET_MODE_LABELS;
use crate::tui::cockpit::derive;
use crate::tui::cockpit::model::{
    Phase, ProbeActive, ProbeEstimate, ProbeResult, ProbeRow, RUNTIME_PARAMS,
};
use crate::tui::cockpit::state::{Cockpit, TuneTab};
use crate::tui::cockpit::theme::Theme;
use crate::tui::probe::context_probe_mtp_summary;
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

/// The columns of a row's label.
const LABEL_WIDTH: usize = 20;
/// The columns of a value in the sampling table, and of its parameter names.
const VALUE_WIDTH: usize = 9;
const PARAM_WIDTH: usize = 18;
/// Rows the pop-up spends besides its content: the tabs and a blank row.
const CHROME_ROWS: usize = 2;
/// The pop-up is at least this wide.
const MIN_WIDTH: usize = 58;

/// One row of the pop-up: what sits at the left and what sits flush right. A row with neither
/// is blank.
#[derive(Default)]
struct Row {
    left: Vec<Segment>,
    right: Vec<Segment>,
}

/// A value the daemon may not have given, or a dash.
fn words(value: Option<&String>) -> String {
    value.map_or_else(|| "—".to_string(), Clone::clone)
}

/// A context size in tokens, compact, or a dash.
fn context(tokens: Option<u64>) -> String {
    tokens.map_or_else(|| "—".to_string(), derive::compact)
}

/// A count, or a dash.
fn number(value: Option<u64>) -> String {
    value.map_or_else(|| "—".to_string(), |n| n.to_string())
}

fn row(left: Vec<Segment>) -> Row {
    Row {
        left,
        right: Vec::new(),
    }
}

fn blank() -> Row {
    Row::default()
}

/// A row that starts with `label` in its own column.
fn labelled(cockpit: &Cockpit, label: &str, mut content: Vec<Segment>) -> Row {
    let theme = &cockpit.theme;
    let mut left = vec![text(100, "", format!("{label:<LABEL_WIDTH$}"), theme.label)];
    left.append(&mut content);
    row(left)
}

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit, tab: TuneTab) {
    let theme = &cockpit.theme;
    let rows = match tab {
        TuneTab::Modes => modes(cockpit),
        TuneTab::Probe => probe(cockpit),
    };
    let wide = rows
        .iter()
        .map(|row| natural_width(&row.left) + natural_width(&row.right))
        .max()
        .unwrap_or(0)
        .max(MIN_WIDTH);
    let rect = popup_rect(area, wide + 6, rows.len() + CHROME_ROWS + 2);
    let inner = frame(buffer, rect, theme, "Tune");
    if inner.height < 2 || inner.width < 12 {
        return;
    }
    let bounds = (inner.x + 2, inner.right() - 2);
    tab_row(
        buffer,
        At {
            x: bounds.0,
            y: inner.y,
            right: inner.right(),
        },
        &[
            ("Modes", tab == TuneTab::Modes),
            ("Context probe", tab == TuneTab::Probe),
        ],
        theme,
    );
    let visible = usize::from(inner.height).saturating_sub(CHROME_ROWS);
    let clipped = rows.len().saturating_sub(visible);
    for (offset, row) in rows.into_iter().take(visible).enumerate() {
        let y =
            inner.y + saturating_u16_from_usize(CHROME_ROWS) + saturating_u16_from_usize(offset);
        // A pop-up shorter than its content says so on its last row.
        if clipped > 0 && offset + 1 == visible {
            let more = format!("… {} more rows: the terminal is short", clipped + 1);
            put(buffer, At::row(bounds, y), &more, theme.label);
            break;
        }
        put_sides(buffer, y, bounds, (row.left, row.right), theme.label);
    }
}

// ---- modes ------------------------------------------------------------------------------------

fn modes(cockpit: &Cockpit) -> Vec<Row> {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let mut rows = Vec::new();
    let loaded = matches!(vm.phase, Phase::Running(_) | Phase::Ready);
    if loaded {
        let active = vm.header.mode.as_deref();
        rows.push(labelled(
            cockpit,
            "runtime mode",
            mode_selector(cockpit, active),
        ));
        rows.push(labelled(
            cockpit,
            "preserve thinking",
            vec![
                text(
                    100,
                    "",
                    if cockpit.preserve_thinking() {
                        "on"
                    } else {
                        "off"
                    },
                    theme.value,
                ),
                text(
                    50,
                    "   ",
                    "v toggles; the next mode applies it",
                    theme.label,
                ),
            ],
        ));
        rows.push(blank());
        rows.extend(sampling_table(cockpit, active));
        rows.push(blank());
    } else {
        rows.push(labelled(
            cockpit,
            "runtime mode",
            vec![text(
                100,
                "",
                "no model is loaded: modes apply to the loaded model",
                theme.label,
            )],
        ));
        rows.push(blank());
    }
    rows.push(price_row(cockpit));
    rows
}

/// The numbered modes, the one `active` marked.
fn mode_selector(cockpit: &Cockpit, active: Option<&str>) -> Vec<Segment> {
    let theme = &cockpit.theme;
    PRESET_MODE_LABELS
        .iter()
        .enumerate()
        .map(|(index, mode)| {
            let is_active = active == Some(*mode);
            let mut parts = vec![
                (format!("{}", index + 1), theme.accent),
                (
                    format!(" {mode}"),
                    if is_active {
                        theme.accent.add_modifier(Modifier::BOLD)
                    } else {
                        theme.value
                    },
                ),
            ];
            if is_active {
                parts.push((" ●".to_string(), theme.accent));
            }
            Segment::parts(
                priority_below(90, index),
                if index == 0 { "" } else { "   " },
                parts,
            )
        })
        .collect()
}

/// The parameters the loaded model runs with now, beside what each of the four modes sets.
/// The table is the Qwen 3.8 one when the model has those modes, the preset one otherwise.
fn sampling_table(cockpit: &Cockpit, active: Option<&str>) -> Vec<Row> {
    let tuning = &cockpit.vm.tuning;
    let mut rows = vec![row(sampling_head(cockpit, active))];
    for name in RUNTIME_PARAMS {
        let now = tuning.params.iter().find(|param| param.name == name);
        let per_mode: Vec<Option<&String>> = tuning
            .modes
            .iter()
            .map(|preview| {
                preview
                    .params
                    .iter()
                    .find(|(param, _)| *param == name)
                    .map(|(_, value)| value)
            })
            .collect();
        if now.is_none() && per_mode.iter().all(Option::is_none) {
            continue;
        }
        rows.push(row(sampling_cells(
            cockpit,
            (name, active),
            now.map(|param| &param.value),
            &per_mode,
        )));
    }
    rows
}

/// A right-aligned value of the sampling table.
fn value_cell(priority: u8, value: &str, style: Style) -> Segment {
    right_cell(priority, VALUE_WIDTH, value, style)
}

/// The table's head: what the table is for, the "now" column and a column per mode.
fn sampling_head(cockpit: &Cockpit, active: Option<&str>) -> Vec<Segment> {
    let (theme, tuning) = (&cockpit.theme, &cockpit.vm.tuning);
    let mut head = vec![
        text(
            100,
            "",
            format!(
                "{:<PARAM_WIDTH$}",
                match tuning.mode_profile {
                    Some(RuntimeModeProfile::Qwen38) => "qwen 3.8",
                    Some(RuntimeModeProfile::Qwen40b) => "qwen 40b",
                    _ => "preset",
                }
            ),
            theme.accent.add_modifier(Modifier::BOLD),
        )
        .at_least(PARAM_WIDTH),
        value_cell(95, "now", theme.label),
    ];
    for (index, preview) in tuning.modes.iter().enumerate() {
        let style = if active == Some(preview.mode) {
            theme.accent.add_modifier(Modifier::BOLD)
        } else {
            theme.label
        };
        head.push(value_cell(priority_below(90, index), preview.mode, style));
    }
    head
}

/// The cells of the parameter `name`: its value now and the value each mode sets. `active` is
/// the mode in force, whose column is in the value colour.
fn sampling_cells(
    cockpit: &Cockpit,
    (name, active): (&str, Option<&str>),
    now: Option<&String>,
    per_mode: &[Option<&String>],
) -> Vec<Segment> {
    let (theme, tuning) = (&cockpit.theme, &cockpit.vm.tuning);
    let shown = |value: Option<&String>| value.map_or_else(|| "—".to_string(), Clone::clone);
    let mut cells = vec![
        text(100, "", format!("{name:<PARAM_WIDTH$}"), theme.label).at_least(PARAM_WIDTH),
        value_cell(95, &shown(now), theme.value),
    ];
    for (index, (value, preview)) in per_mode.iter().zip(&tuning.modes).enumerate() {
        let style = if active == Some(preview.mode) {
            theme.value
        } else {
            theme.label
        };
        cells.push(value_cell(priority_below(90, index), &shown(*value), style));
    }
    cells
}

/// The electricity price, read only: the field is in the Settings pop-up, which `p` opens on it.
fn price_row(cockpit: &Cockpit) -> Row {
    let content = price_readout(
        cockpit,
        (
            "p edits it in Settings",
            "p sets it: cost then shows in SESSION",
        ),
    );
    labelled(cockpit, "electricity price", content)
}

// ---- context probe ----------------------------------------------------------------------------

fn probe(cockpit: &Cockpit) -> Vec<Row> {
    let (theme, probe) = (&cockpit.theme, &cockpit.vm.probe);
    let mut rows = match &probe.estimate {
        Some(estimate) => estimate_rows(cockpit, estimate),
        None => vec![labelled(
            cockpit,
            "estimate",
            vec![text(
                100,
                "",
                "not calculated: e estimates the context",
                theme.label,
            )],
        )],
    };
    rows.push(blank());

    match &probe.active {
        Some(active) => rows.extend(active_rows(cockpit, active)),
        None => rows.push(labelled(
            cockpit,
            "running probe",
            vec![text(
                100,
                "",
                "none: Q runs a quick one, D a deep one",
                theme.label,
            )],
        )),
    }
    rows.push(blank());

    match &probe.last {
        Some(last) => rows.extend(result_rows(cockpit, last, probe.can_apply)),
        None => rows.push(labelled(
            cockpit,
            "last result",
            vec![text(100, "", "none yet", theme.label)],
        )),
    }
    let output = probe
        .active
        .as_ref()
        .and_then(|active| active.output_dir.as_ref())
        .or_else(|| {
            probe
                .last
                .as_ref()
                .and_then(|last| last.output_dir.as_ref())
        });
    if let Some(output) = output {
        rows.push(blank());
        rows.push(labelled(
            cockpit,
            "output",
            vec![text(100, "", output.clone(), theme.label)],
        ));
    }
    rows
}

/// The two rows of the context estimate.
fn estimate_rows(cockpit: &Cockpit, estimate: &ProbeEstimate) -> Vec<Row> {
    let theme = &cockpit.theme;
    let ProbeEstimate {
        model,
        confidence,
        estimated_context,
        configured_context,
        metadata_context,
        safety_margin_mib,
    } = estimate;
    vec![
        labelled(
            cockpit,
            "estimate",
            vec![
                pair(100, "", "target", context(*estimated_context), theme),
                pair(80, "   ", "confidence", words(confidence.as_ref()), theme),
                pair(60, "   ", "model", words(model.as_ref()), theme),
            ],
        ),
        labelled(
            cockpit,
            "",
            vec![
                pair(100, "", "configured", context(*configured_context), theme),
                pair(90, "   ", "metadata", context(*metadata_context), theme),
                pair(
                    70,
                    "   ",
                    "safety margin",
                    safety_margin_mib.map_or_else(|| "—".to_string(), |mib| format!("{mib} MiB")),
                    theme,
                ),
            ],
        ),
    ]
}

fn active_rows(cockpit: &Cockpit, active: &ProbeActive) -> Vec<Row> {
    let theme = &cockpit.theme;
    let mut rows = vec![labelled(
        cockpit,
        "running probe",
        vec![
            text(
                100,
                "",
                format!(
                    "#{} {} {}",
                    number(active.id),
                    words(active.profile.as_ref()),
                    words(active.status.as_ref())
                ),
                theme.value,
            ),
            pair(80, "   ", "model", words(active.model.as_ref()), theme),
            pair(70, "   ", "at", context(active.current_context), theme),
        ],
    )];
    rows.push(labelled(
        cockpit,
        "",
        vec![
            pair(
                100,
                "",
                "cases",
                format!(
                    "{} done · {} ok · {} failed",
                    number(active.completed_cases),
                    number(active.ok_cases),
                    number(active.failed_cases)
                ),
                theme,
            ),
            pair(
                60,
                "   ",
                "last",
                format!(
                    "{} {}",
                    context(active.last_case_context),
                    words(active.last_case_status.as_ref())
                ),
                theme,
            ),
        ],
    ));
    rows
}

fn result_rows(cockpit: &Cockpit, last: &ProbeResult, can_apply: bool) -> Vec<Row> {
    let theme = &cockpit.theme;
    let mut headline = vec![
        text(
            100,
            "",
            format!("#{} {}", number(last.id), words(last.status.as_ref())),
            theme.value,
        ),
        pair(
            90,
            "   ",
            "recommended",
            context(last.recommended_context),
            theme,
        ),
        pair(70, "   ", "model", words(last.model.as_ref()), theme),
    ];
    if can_apply {
        headline.push(Segment::chip(
            95,
            "   ",
            "A applies it".to_string(),
            theme.accent_chip,
        ));
    }
    let mut rows = vec![labelled(cockpit, "last result", headline)];
    if last.rows.is_empty() {
        return rows;
    }
    let head =
        |priority: u8, width: usize, label: &str| right_cell(priority, width, label, theme.label);
    rows.push(labelled(
        cockpit,
        "",
        vec![
            head(100, 8, "ctx"),
            head(90, 9, "reported"),
            head(95, 12, "status"),
            head(60, 13, "VRAM MiB"),
            head(80, 8, "tok/s"),
            head(50, 14, "MTP"),
        ],
    ));
    rows.extend(
        last.rows
            .iter()
            .map(|result| labelled(cockpit, "", result_cells(result, theme))),
    );
    rows
}

/// The cells of one probed context: asked for, reported, how it went, the VRAM before and after,
/// the speed and the MTP summary.
fn result_cells(result: &ProbeRow, theme: &Theme) -> Vec<Segment> {
    let mib = |value: Option<u64>| value.map_or_else(|| "—".to_string(), |mib| mib.to_string());
    let value = theme.value;
    vec![
        right_cell(100, 8, &context(result.requested_context), value),
        right_cell(90, 9, &context(result.reported_context), value),
        right_cell(95, 12, &words(result.status.as_ref()), value),
        right_cell(
            60,
            13,
            &format!(
                "{}→{}",
                mib(result.ready_model_mib),
                mib(result.after_model_mib)
            ),
            value,
        ),
        right_cell(
            80,
            8,
            &result
                .decode_tps
                .map_or_else(|| "—".to_string(), |tps| format!("{tps:.2}")),
            value,
        ),
        right_cell(
            50,
            14,
            &result
                .draft_acceptance
                .as_deref()
                .map_or_else(|| "—".to_string(), context_probe_mtp_summary),
            value,
        ),
    ]
}
