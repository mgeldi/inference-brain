//! The key table: one row per binding, read by the dispatcher and by the help screen alike.
//!
//! A key is named by a short string: the character itself (`"m"`, `"S"`, `"?"`), or `Enter`,
//! `Esc`, `Tab`, `BackTab`, `Up`, `Down`, `Left`, `Right`, `PgUp`, `PgDn`, `Home`, `End`. Which
//! command a key means depends on the [`Scope`] that has the focus; the table says nothing
//! about *when* a command applies (`G` takes the GPU back only while it is lent), that stays
//! with the state that runs it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    Main,
    Picker,
    Tune,
    Settings,
    Energy,
    Debug,
    Help,
    Confirm,
    /// The "Start anyway?" question of a refused switch, which has keys of its own: only `y`
    /// says yes, so that a key pressed (or held) for something else cannot override a refusal.
    ConfirmAnyway,
}

impl Scope {
    /// The heading the help screen groups this scope's keys under.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Scope::Main => "Main screen",
            Scope::Picker => "Model picker",
            Scope::Tune => "Tune",
            Scope::Settings => "Settings",
            Scope::Energy => "Energy",
            Scope::Debug => "Debug",
            Scope::Help => "Help",
            Scope::Confirm => "Confirmation",
            Scope::ConfirmAnyway => "Start anyway?",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    OpenModels,
    OpenTune,
    OpenSettings,
    OpenPrice,
    OpenEnergy,
    OpenDebug,
    OpenHelp,
    Close,
    Quit,
    Load,
    Stop,
    Restart,
    Fallback,
    TakeBackGpu,
    CycleWindow,
    ToggleComparison,
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    NextTab,
    PrevTab,
    Filter,
    Sort,
    ShowAll,
    /// A runtime mode by its number, 1 to 4.
    Mode(u8),
    TogglePreserve,
    /// Type the electricity price.
    EditPrice,
    /// Settings: the previous and the next value of the selected row.
    PrevValue,
    NextValue,
    /// Settings: edit the selected row (a hex colour, the price), or step a mode forward.
    Edit,
    /// Settings: put the selected colour back to automatic.
    ResetValue,
    /// The logs tab's next stream.
    NextStream,
    ProbeEstimate,
    ProbeQuick,
    ProbeDeep,
    ProbeCancel,
    ProbeApply,
    Yes,
    No,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Binding {
    /// Any of these keys runs the command.
    pub keys: &'static [&'static str],
    pub scope: Scope,
    pub command: Command,
    /// What the help screen says, and what the footer means by the key.
    pub help: &'static str,
}

const fn bind(
    keys: &'static [&'static str],
    scope: Scope,
    command: Command,
    help: &'static str,
) -> Binding {
    Binding {
        keys,
        scope,
        command,
        help,
    }
}

pub(crate) static BINDINGS: &[Binding] = &[
    // The main screen: lowercase opens views, uppercase acts on the model and confirms.
    bind(
        &["m"],
        Scope::Main,
        Command::OpenModels,
        "model picker (from anywhere)",
    ),
    bind(
        &["Enter"],
        Scope::Main,
        Command::Load,
        "load the selected model, else the last one (idle only)",
    ),
    // The idle screen's model list; with a model loaded these keys do nothing.
    bind(
        &["Up", "k"],
        Scope::Main,
        Command::Up,
        "idle: move the ▸ up the model list",
    ),
    bind(
        &["Down", "j"],
        Scope::Main,
        Command::Down,
        "idle: move the ▸ down the model list",
    ),
    bind(
        &["PgUp"],
        Scope::Main,
        Command::PageUp,
        "idle: page up the model list",
    ),
    bind(
        &["PgDn"],
        Scope::Main,
        Command::PageDown,
        "idle: page down the model list",
    ),
    bind(
        &["g", "Home"],
        Scope::Main,
        Command::Top,
        "idle: first model",
    ),
    bind(&["End"], Scope::Main, Command::Bottom, "idle: last model"),
    bind(
        &["S"],
        Scope::Main,
        Command::Stop,
        "stop the model, confirmed",
    ),
    bind(
        &["R"],
        Scope::Main,
        Command::Restart,
        "restart the model, confirmed",
    ),
    bind(
        &["F"],
        Scope::Main,
        Command::Fallback,
        "fall back to the fallback model, confirmed",
    ),
    bind(
        &["G"],
        Scope::Main,
        Command::TakeBackGpu,
        "take the GPU back (only while a client holds it), confirmed",
    ),
    bind(
        &["t"],
        Scope::Main,
        Command::OpenTune,
        "tune: runtime modes and context probe",
    ),
    bind(
        &["s"],
        Scope::Main,
        Command::OpenSettings,
        "settings: colour mode, colours and the electricity price",
    ),
    bind(
        &["p"],
        Scope::Main,
        Command::OpenPrice,
        "settings, on the electricity price",
    ),
    bind(
        &["e"],
        Scope::Main,
        Command::OpenEnergy,
        "energy: what the CPU and the GPU used and cost, by period",
    ),
    bind(
        &["d"],
        Scope::Main,
        Command::OpenDebug,
        "debug: events, logs and control calls",
    ),
    bind(
        &["w"],
        Scope::Main,
        Command::CycleWindow,
        "speed window: 1 min, 10 min, 1 h",
    ),
    bind(
        &["b"],
        Scope::Main,
        Command::ToggleComparison,
        "pin/unpin the Models comparison (shown when the terminal has room)",
    ),
    bind(
        &["?"],
        Scope::Main,
        Command::OpenHelp,
        "this help (from anywhere)",
    ),
    bind(
        &["Esc"],
        Scope::Main,
        Command::Close,
        "dismiss an error message or a warning; nothing else",
    ),
    bind(&["q"], Scope::Main, Command::Quit, "quit"),
    // The model picker.
    bind(
        &["b"],
        Scope::Picker,
        Command::ToggleComparison,
        "pin/unpin the Models comparison and return to the dashboard",
    ),
    bind(
        &["Enter"],
        Scope::Picker,
        Command::Load,
        "load the selected model (asks first unless the daemon is idle)",
    ),
    bind(
        &["/"],
        Scope::Picker,
        Command::Filter,
        "filter by name (Enter keeps it, Esc clears it)",
    ),
    bind(
        &["o"],
        Scope::Picker,
        Command::Sort,
        "sort: name, decode speed, VRAM, last used",
    ),
    bind(
        &["a"],
        Scope::Picker,
        Command::ShowAll,
        "also show models that are not on disk",
    ),
    bind(&["Up", "k"], Scope::Picker, Command::Up, "move up"),
    bind(&["Down", "j"], Scope::Picker, Command::Down, "move down"),
    bind(&["PgUp"], Scope::Picker, Command::PageUp, "page up"),
    bind(&["PgDn"], Scope::Picker, Command::PageDown, "page down"),
    bind(&["g", "Home"], Scope::Picker, Command::Top, "first row"),
    bind(&["G", "End"], Scope::Picker, Command::Bottom, "last row"),
    bind(&["Esc"], Scope::Picker, Command::Close, "close the pop-up"),
    // The tune pop-up.
    bind(
        &["1"],
        Scope::Tune,
        Command::Mode(1),
        "runtime mode 1, confirmed",
    ),
    bind(
        &["2"],
        Scope::Tune,
        Command::Mode(2),
        "runtime mode 2, confirmed",
    ),
    bind(
        &["3"],
        Scope::Tune,
        Command::Mode(3),
        "runtime mode 3, confirmed",
    ),
    bind(
        &["4"],
        Scope::Tune,
        Command::Mode(4),
        "runtime mode 4, confirmed",
    ),
    bind(
        &["v"],
        Scope::Tune,
        Command::TogglePreserve,
        "toggle preserve-thinking",
    ),
    bind(
        &["p"],
        Scope::Tune,
        Command::EditPrice,
        "type the electricity price (Enter saves, Esc keeps the old one)",
    ),
    bind(
        &["e"],
        Scope::Tune,
        Command::ProbeEstimate,
        "context probe: estimate",
    ),
    bind(
        &["Q"],
        Scope::Tune,
        Command::ProbeQuick,
        "context probe: quick run, confirmed",
    ),
    bind(
        &["D"],
        Scope::Tune,
        Command::ProbeDeep,
        "context probe: deep run, confirmed",
    ),
    bind(
        &["c"],
        Scope::Tune,
        Command::ProbeCancel,
        "context probe: cancel, confirmed",
    ),
    bind(
        &["A"],
        Scope::Tune,
        Command::ProbeApply,
        "context probe: apply the result, confirmed",
    ),
    bind(&["Tab", "Right"], Scope::Tune, Command::NextTab, "next tab"),
    bind(
        &["BackTab", "Left"],
        Scope::Tune,
        Command::PrevTab,
        "previous tab",
    ),
    bind(&["Up", "k"], Scope::Tune, Command::Up, "move up"),
    bind(&["Down", "j"], Scope::Tune, Command::Down, "move down"),
    bind(&["PgUp"], Scope::Tune, Command::PageUp, "page up"),
    bind(&["PgDn"], Scope::Tune, Command::PageDown, "page down"),
    bind(&["g", "Home"], Scope::Tune, Command::Top, "first row"),
    bind(&["G", "End"], Scope::Tune, Command::Bottom, "last row"),
    bind(&["Esc"], Scope::Tune, Command::Close, "close the pop-up"),
    // The settings pop-up: colours and the price.
    bind(
        &["Left", "h"],
        Scope::Settings,
        Command::PrevValue,
        "previous value: the colour presets, the modes",
    ),
    bind(
        &["Right", "l"],
        Scope::Settings,
        Command::NextValue,
        "next value",
    ),
    bind(
        &["Enter"],
        Scope::Settings,
        Command::Edit,
        "type a hex colour or the price (Enter sets it, Esc cancels); on the mode, next mode",
    ),
    bind(
        &["x", "Backspace"],
        Scope::Settings,
        Command::ResetValue,
        "put the colour back to auto",
    ),
    bind(&["Up", "k"], Scope::Settings, Command::Up, "move up"),
    bind(&["Down", "j"], Scope::Settings, Command::Down, "move down"),
    bind(&["g", "Home"], Scope::Settings, Command::Top, "first row"),
    bind(&["G", "End"], Scope::Settings, Command::Bottom, "last row"),
    bind(
        &["Esc"],
        Scope::Settings,
        Command::Close,
        "close the pop-up and save the colours",
    ),
    // The energy pop-up: what the CPU and the GPU used, by period.
    bind(
        &["Tab", "Right"],
        Scope::Energy,
        Command::NextTab,
        "next period",
    ),
    bind(
        &["BackTab", "Left"],
        Scope::Energy,
        Command::PrevTab,
        "previous period",
    ),
    bind(&["Up", "k"], Scope::Energy, Command::Up, "scroll up"),
    bind(&["Down", "j"], Scope::Energy, Command::Down, "scroll down"),
    bind(&["PgUp"], Scope::Energy, Command::PageUp, "page up"),
    bind(&["PgDn"], Scope::Energy, Command::PageDown, "page down"),
    bind(&["g", "Home"], Scope::Energy, Command::Top, "first row"),
    bind(&["G", "End"], Scope::Energy, Command::Bottom, "last row"),
    bind(
        &["p"],
        Scope::Energy,
        Command::OpenPrice,
        "the price, as on the main screen",
    ),
    bind(&["Esc"], Scope::Energy, Command::Close, "close the pop-up"),
    // The debug pop-up: events, logs, control calls.
    bind(
        &["Tab", "Right"],
        Scope::Debug,
        Command::NextTab,
        "next tab",
    ),
    bind(
        &["BackTab", "Left"],
        Scope::Debug,
        Command::PrevTab,
        "previous tab",
    ),
    bind(
        &["s"],
        Scope::Debug,
        Command::NextStream,
        "logs: next stream (model or approval, stderr or stdout)",
    ),
    bind(&["Up", "k"], Scope::Debug, Command::Up, "move up"),
    bind(&["Down", "j"], Scope::Debug, Command::Down, "move down"),
    bind(&["PgUp"], Scope::Debug, Command::PageUp, "page up"),
    bind(&["PgDn"], Scope::Debug, Command::PageDown, "page down"),
    bind(&["g", "Home"], Scope::Debug, Command::Top, "first row"),
    bind(&["G", "End"], Scope::Debug, Command::Bottom, "last row"),
    bind(&["Esc"], Scope::Debug, Command::Close, "close the pop-up"),
    // The help screen.
    bind(&["Up", "k"], Scope::Help, Command::Up, "move up"),
    bind(&["Down", "j"], Scope::Help, Command::Down, "move down"),
    bind(&["PgUp"], Scope::Help, Command::PageUp, "page up"),
    bind(&["PgDn"], Scope::Help, Command::PageDown, "page down"),
    bind(&["g", "Home"], Scope::Help, Command::Top, "first row"),
    bind(&["G", "End"], Scope::Help, Command::Bottom, "last row"),
    bind(
        &["Esc", "?"],
        Scope::Help,
        Command::Close,
        "close the pop-up",
    ),
    // A confirmation box.
    bind(&["y", "Enter"], Scope::Confirm, Command::Yes, "do it"),
    bind(&["n", "Esc"], Scope::Confirm, Command::No, "cancel"),
    // The question that offers to start a model the memory preflight refused.
    bind(
        &["y"],
        Scope::ConfirmAnyway,
        Command::Yes,
        "start it anyway",
    ),
    bind(
        &["n", "Enter", "Esc"],
        Scope::ConfirmAnyway,
        Command::No,
        "do not start it",
    ),
];

/// Whether `name` is the key `code` (the modifiers were checked by the caller).
fn is_key(name: &str, code: KeyCode) -> bool {
    match code {
        KeyCode::Char(ch) => name.chars().eq(std::iter::once(ch)),
        KeyCode::Enter => name == "Enter",
        KeyCode::Backspace => name == "Backspace",
        KeyCode::Esc => name == "Esc",
        KeyCode::Tab => name == "Tab",
        KeyCode::BackTab => name == "BackTab",
        KeyCode::Up => name == "Up",
        KeyCode::Down => name == "Down",
        KeyCode::Left => name == "Left",
        KeyCode::Right => name == "Right",
        KeyCode::PageUp => name == "PgUp",
        KeyCode::PageDown => name == "PgDn",
        KeyCode::Home => name == "Home",
        KeyCode::End => name == "End",
        _ => false,
    }
}

/// How the help screen and the footer draw a key name.
pub(crate) fn key_label(name: &str) -> &str {
    match name {
        "Enter" => "⏎",
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        "Backspace" => "⌫",
        other => other,
    }
}

/// The command `key` means in `scope`, if any. Control, Alt and Super chords are never
/// commands (Shift is: it is how an uppercase letter arrives on some terminals). `m` and `?`
/// work from every scope but a confirmation, as the main screen's rows say.
pub(crate) fn dispatch(scope: Scope, key: KeyEvent) -> Option<Command> {
    let chord = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
    if key.modifiers.intersects(chord) {
        return None;
    }
    let find = |scope: Scope| {
        BINDINGS
            .iter()
            .find(|binding| {
                binding.scope == scope && binding.keys.iter().any(|name| is_key(name, key.code))
            })
            .map(|binding| binding.command)
    };
    find(scope).or_else(|| {
        let everywhere =
            |command: &Command| matches!(command, Command::OpenModels | Command::OpenHelp);
        find(Scope::Main)
            .filter(everywhere)
            .filter(|_| !matches!(scope, Scope::Confirm | Scope::ConfirmAnyway))
    })
}
