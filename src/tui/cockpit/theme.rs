//! The terminal's own palette, and the style roles the cockpit paints with.
//!
//! At startup [`query_terminal`] asks the terminal for its foreground, background and ANSI
//! colours 0-7 (OSC 10, 11 and 4), [`classify`] decides how much colour the palette can carry
//! ([`Mode`]), and `Theme::resolve` turns that into a fixed set of [`Style`] roles. Views paint
//! only through those roles, which name palette *indices* (`Indexed(n)`), never RGB values:
//! the terminal's theme stays in charge of what red or blue looks like.
//!
//! Numbers get a second kind of colour besides the accent and the meaning colours (red, and in
//! Semantic mode green and yellow): a [`Family`] says what a number *measures*, never whether
//! it is good or bad, so even a pastel palette can use them. [`family_pool`] picks the
//! palette colours that can carry them.

use super::colors::{ColorSettings, ModeChoice, Slot};
use ratatui::style::{Color, Modifier, Style};
#[cfg(unix)]
use std::os::fd::BorrowedFd;
#[cfg(unix)]
use std::time::{Duration, Instant};

pub(crate) type Rgb = (u8, u8, u8);

/// What a terminal answered about its colours. Any field a terminal did not answer is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PaletteReply {
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    /// ANSI colours 0-7: black, red, green, yellow, blue, magenta, cyan, white.
    pub colors: [Option<Rgb>; 8],
}

// ---- parsing ----------------------------------------------------------------------------------

/// Reads OSC 10, 11 and 4 replies out of raw terminal input, ST (`ESC \`) or BEL terminated,
/// with one to four hex digits per channel. Anything else in `bytes` (the DA1 answer, key
/// presses, garbage) is skipped, and a malformed or unterminated reply is ignored.
#[cfg(any(unix, test))]
pub(crate) fn parse_replies(bytes: &[u8]) -> PaletteReply {
    let mut reply = PaletteReply::default();
    let mut rest = bytes;
    while let Some(start) = rest.windows(2).position(|pair| pair == b"\x1b]") {
        let body = &rest[start + 2..];
        let Some(end) = body.iter().position(|&byte| byte == 0x07 || byte == 0x1b) else {
            break;
        };
        apply_osc(&mut reply, &body[..end]);
        // BEL and ST end the reply; a bare ESC starts the next sequence and is kept.
        let terminator = match (body[end], body.get(end + 1)) {
            (0x07, _) => 1,
            (_, Some(b'\\')) => 2,
            _ => 0,
        };
        rest = &body[end + terminator..];
    }
    reply
}

/// One OSC payload: `10;spec`, `11;spec` or `4;index;spec[;index;spec...]`.
#[cfg(any(unix, test))]
fn apply_osc(reply: &mut PaletteReply, payload: &[u8]) {
    let Ok(text) = std::str::from_utf8(payload) else {
        return;
    };
    let mut parts = text.split(';');
    match parts.next() {
        Some("10") => reply.fg = parts.next().and_then(parse_color).or(reply.fg),
        Some("11") => reply.bg = parts.next().and_then(parse_color).or(reply.bg),
        Some("4") => {
            while let (Some(index), Some(spec)) = (parts.next(), parts.next()) {
                let slot = index
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| reply.colors.get_mut(n));
                if let (Some(slot), Some(color)) = (slot, parse_color(spec)) {
                    *slot = Some(color);
                }
            }
        }
        _ => {}
    }
}

/// `rgb:RR/GG/BB` with one to four hex digits per channel, each scaled to `0..=255`.
#[cfg(any(unix, test))]
fn parse_color(spec: &str) -> Option<Rgb> {
    let mut channels = spec.trim().strip_prefix("rgb:")?.split('/');
    let mut channel = || {
        let digits = channels.next()?;
        if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let max = (1u32 << (4 * digits.len())) - 1;
        let value = u32::from_str_radix(digits, 16).ok()?;
        u8::try_from((value * 255 + max / 2) / max).ok()
    };
    let color = (channel()?, channel()?, channel()?);
    channels.next().is_none().then_some(color)
}

// ---- the query --------------------------------------------------------------------------------

/// The questions: foreground, background, palette 0-7, then a DA1 request. Every terminal
/// answers DA1, and answers in order, so its reply marks the end of the colour answers, also
/// for terminals that ignore the OSC queries.
#[cfg(unix)]
mod terminal_query {
    use super::{BorrowedFd, Duration, Instant, PaletteReply, parse_replies};
    use crate::platform::tty::{self, Interest, Wait};
    fn queries() -> Vec<u8> {
        let mut out = b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\".to_vec();
        for n in 0..8 {
            out.extend_from_slice(format!("\x1b]4;{n};?\x1b\\").as_bytes());
        }
        out.extend_from_slice(b"\x1b[c");
        out
    }

    /// How long stragglers are read and thrown away after the answers.
    const DRAIN: Duration = Duration::from_millis(20);

    /// Asks the terminal on `tty` for its colours and returns what it answered.
    ///
    /// Run it once at startup, after raw mode is on and before anything else reads input. It
    /// writes the queries, then reads until the DA1 answer arrives or the time is up, then
    /// discards whatever else arrives for up to 20 ms, so a slow terminal's late replies are not
    /// read as key presses later, and finally flushes what is still queued when the descriptor
    /// is a terminal. The whole call, drain included, stays within `timeout`; a terminal that
    /// never answers (tmux without passthrough, the Linux console) costs exactly that. Failures
    /// of any kind give an empty reply.
    pub(crate) fn query_terminal(tty: BorrowedFd<'_>, timeout: Duration) -> PaletteReply {
        query_terminal_with(tty, timeout, DRAIN)
    }

    /// [`query_terminal`] with the drain window supplied, so a test controls how long stragglers
    /// are waited for. The drain never takes more than half of `timeout`.
    pub(crate) fn query_terminal_with(
        tty: BorrowedFd<'_>,
        timeout: Duration,
        drain: Duration,
    ) -> PaletteReply {
        let started = Instant::now();
        let end = started + timeout;
        let drain = drain.min(timeout / 2);
        let wait_end = end.checked_sub(drain).unwrap_or(started);

        write_all(tty, &queries(), end);

        let mut received = Vec::with_capacity(512);
        let mut chunk = [0u8; 256];
        while !contains_da1(&received) {
            match tty::wait(tty, Interest::Readable, wait_end) {
                Wait::Ready => match read_some(tty, &mut chunk) {
                    Read::Bytes(count) => received.extend_from_slice(&chunk[..count]),
                    Read::Again => {}
                    Read::End | Read::Failed => break,
                },
                Wait::Interrupted => {}
                Wait::TimedOut | Wait::Failed => break,
            }
        }

        let drain_end = (Instant::now() + drain).min(end);
        loop {
            match tty::wait(tty, Interest::Readable, drain_end) {
                Wait::Ready => match read_some(tty, &mut chunk) {
                    Read::Bytes(_) | Read::Again => {}
                    Read::End | Read::Failed => break,
                },
                Wait::Interrupted => {}
                Wait::TimedOut | Wait::Failed => break,
            }
        }
        // A reply later than the drain window must not reach the key reader either: a stray `d`
        // would open the debug pop-up.
        tty::discard_pending_input(tty);
        parse_replies(&received)
    }

    /// Whether `bytes` holds a DA1 answer: `ESC [ ? Ps ; Ps ... c`.
    fn contains_da1(bytes: &[u8]) -> bool {
        bytes
            .windows(3)
            .enumerate()
            .filter(|(_, head)| head == b"\x1b[?")
            .any(|(at, _)| {
                let tail = &bytes[at + 3..];
                let params = tail
                    .iter()
                    .take_while(|b| b.is_ascii_digit() || **b == b';')
                    .count();
                tail.get(params) == Some(&b'c')
            })
    }

    enum Read {
        Bytes(usize),
        /// End of input: the other side hung up.
        End,
        /// Nothing to read after all (a signal, or a non-blocking descriptor): poll again.
        Again,
        Failed,
    }

    fn read_some(fd: BorrowedFd<'_>, buffer: &mut [u8]) -> Read {
        match tty::read_some(fd, buffer) {
            Ok(0) => Read::End,
            Ok(read) => Read::Bytes(read),
            Err(error) => match error.kind() {
                std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock => Read::Again,
                _ => Read::Failed,
            },
        }
    }

    /// Writes all of `bytes` before `until`, or as much as the descriptor takes: a failure is not
    /// an error here (the descriptor may be read-only), the reply is simply empty.
    fn write_all(fd: BorrowedFd<'_>, mut bytes: &[u8], until: Instant) {
        while !bytes.is_empty() {
            match tty::write_some(fd, bytes) {
                Ok(written) => bytes = &bytes[written..],
                Err(error) => match error.kind() {
                    std::io::ErrorKind::Interrupted => {}
                    std::io::ErrorKind::WouldBlock if writable_before(fd, until) => {}
                    _ => return,
                },
            }
        }
    }

    /// Whether the descriptor can take more before `until` (an interrupted wait is worth
    /// another try).
    fn writable_before(fd: BorrowedFd<'_>, until: Instant) -> bool {
        matches!(
            tty::wait(fd, Interest::Writable, until),
            Wait::Ready | Wait::Interrupted
        )
    }
}
#[cfg(unix)]
pub(super) use terminal_query::*;
// ---- classification ---------------------------------------------------------------------------

/// How much colour the terminal's palette can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Red, green, yellow and blue are all distinct: green means ok, yellow means warn.
    Semantic,
    /// A muted palette (or no answer): the accent, red and chips only.
    Accent,
    /// No colour at all: bold, dim and reverse.
    Mono,
}

impl Mode {
    /// A `INFERENCE_BRAIN_TUI_COLORS` value, any case, surrounding blanks ignored.
    fn from_name(name: &str) -> Option<Mode> {
        match name.trim().to_ascii_lowercase().as_str() {
            "semantic" => Some(Mode::Semantic),
            "accent" => Some(Mode::Accent),
            "mono" => Some(Mode::Mono),
            _ => None,
        }
    }
}

/// Picks the mode. `forced` is the `INFERENCE_BRAIN_TUI_COLORS` value (an invalid one is ignored) and
/// wins over everything; `no_color` is whether `NO_COLOR` is set and non-empty.
///
/// `Semantic` needs red, green and yellow (ANSI 1-3) to be saturated (HSL saturation of at
/// least 0.25) and far enough apart in hue (red-green 60 degrees, green-yellow 25, red-yellow
/// 20), with blue (ANSI 4) answered too. A palette that fails any of these (wallpaper-derived
/// pastels where green is nearly yellow, say) or that did not answer is `Accent`.
pub(crate) fn classify(reply: &PaletteReply, no_color: bool, forced: Option<&str>) -> Mode {
    if let Some(mode) = forced.and_then(Mode::from_name) {
        return mode;
    }
    if no_color {
        return Mode::Mono;
    }
    let [_, Some(red), Some(green), Some(yellow), Some(_blue), ..] = reply.colors else {
        return Mode::Accent;
    };
    let (red, green, yellow) = (hsl(red), hsl(green), hsl(yellow));
    let saturated = [red, green, yellow]
        .iter()
        .all(|(_, saturation, _)| *saturation >= 0.25);
    let distinct = hue_distance(red.0, green.0) >= 60.0
        && hue_distance(green.0, yellow.0) >= 25.0
        && hue_distance(red.0, yellow.0) >= 20.0;
    if saturated && distinct {
        Mode::Semantic
    } else {
        Mode::Accent
    }
}

/// `(hue in degrees, saturation, lightness)`, the last two in `0..=1`.
fn hsl((r, g, b): Rgb) -> (f64, f64, f64) {
    let (r, g, b) = (
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let spread = max - min;
    if spread == 0.0 {
        return (0.0, 0.0, lightness);
    }
    let saturation = spread / (1.0 - (2.0 * lightness - 1.0).abs());
    let sector = if max == r {
        ((g - b) / spread).rem_euclid(6.0)
    } else if max == g {
        (b - r) / spread + 2.0
    } else {
        (r - g) / spread + 4.0
    };
    (sector * 60.0, saturation, lightness)
}

/// The shorter way round the hue circle, in degrees.
fn hue_distance(a: f64, b: f64) -> f64 {
    let apart = (a - b).abs();
    apart.min(360.0 - apart)
}

/// Whether the background is light: WCAG relative luminance above 0.5. No answer counts as
/// dark.
pub(crate) fn is_light(bg: Option<Rgb>) -> bool {
    bg.is_some_and(|bg| luminance(bg) > 0.5)
}

// ---- what decides the theme -------------------------------------------------------------------

/// Everything outside the settings file that decides the theme: what the terminal answered
/// about its palette, the environment, and whether it takes true colour. Kept for the whole
/// run so that a change in the Settings pop-up can build the theme again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ThemeInputs {
    pub reply: PaletteReply,
    /// `NO_COLOR` is set and non-empty: mono unless Settings or `INFERENCE_BRAIN_TUI_COLORS` choose a mode.
    pub no_color: bool,
    /// The terminal has no colours at all (`TERM=dumb`, fewer than 8): always mono.
    pub colourless: bool,
    /// `INFERENCE_BRAIN_TUI_COLORS` as set (a value that is no mode is ignored).
    pub forced: Option<String>,
    /// `COLORTERM` says 24-bit colour.
    pub truecolor: bool,
}

impl ThemeInputs {
    /// The mode the palette (or the environment) gives when Settings chooses none.
    pub(crate) fn detected(&self) -> Mode {
        classify(
            &self.reply,
            self.no_color || self.colourless,
            self.forced.as_deref(),
        )
    }

    /// What decides the mode before Settings gets a say: `INFERENCE_BRAIN_TUI_COLORS` when it names a
    /// mode, or a terminal without colours, else nothing. `NO_COLOR` is not one of them: it is
    /// the default, and a mode chosen in Settings (a user-level setting, which the `NO_COLOR`
    /// convention lets win) overrides it. That matters because `NO_COLOR` is inherited: a tray
    /// app started from a shell that sets it hands it to every dashboard it opens.
    pub(crate) fn locked_by(&self) -> Option<String> {
        if let Some(forced) = self
            .forced
            .as_deref()
            .filter(|f| Mode::from_name(f).is_some())
        {
            return Some(format!("INFERENCE_BRAIN_TUI_COLORS={}", forced.trim()));
        }
        self.colourless
            .then(|| "a terminal without colours".to_string())
    }

    /// The mode in force: the environment's if it locks one, else the owner's choice, else the
    /// detected one (mono under `NO_COLOR`).
    pub(crate) fn mode(&self, choice: ModeChoice) -> Mode {
        if self.locked_by().is_some() {
            return self.detected();
        }
        choice.mode().unwrap_or_else(|| self.detected())
    }
}

// ---- families ---------------------------------------------------------------------------------

/// What a number measures. A family only helps the eye find the same kind of number again; it
/// carries no good or bad (that is what red, and green and yellow in Semantic mode, are for).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Family {
    /// tok/s, t/s and the draft accept rate (what the speed owes to the draft).
    Speed,
    /// Durations: first token, total, ETA, elapsed.
    Time,
    /// How much of a prompt came from the cache.
    Cache,
    /// Token counts.
    Tokens,
    /// Energy and what it costs: Wh, J/tok, euros.
    Energy,
    /// GPU readings: VRAM, watts, degrees, MHz.
    Gpu,
}

impl Family {
    /// In the order the palette's colours are handed out.
    pub(crate) const ALL: [Family; 6] = [
        Family::Speed,
        Family::Time,
        Family::Cache,
        Family::Tokens,
        Family::Energy,
        Family::Gpu,
    ];
}

/// The ANSI colours numbers may take, in the order they are tried: the accent (blue) first, so
/// speeds, the first family, share the big number's colour.
const FAMILY_CANDIDATES: [u8; 5] = [4, 6, 5, 3, 2];
/// At least this WCAG contrast against the background (bold text, so under the 4.5 of body text).
const MIN_CONTRAST: f64 = 2.5;
/// At least this CIE76 distance from the foreground: below it a colour reads as plain text
/// (Noctalia's grey-lavender is 11, its lavender and pink 16 and 17).
const MIN_FOREGROUND_DISTANCE: f64 = 14.0;
/// Colours closer than this to one already taken are the same colour as far as the eye goes.
const MIN_DISTANCE_BETWEEN: f64 = 12.0;
/// What an unanswered foreground and background count as: a dark terminal.
const DEFAULT_FG: Rgb = (229, 229, 229);
const DEFAULT_BG: Rgb = (0, 0, 0);

/// The ANSI colours that carry meaning in `mode` and so never go to a family: red everywhere
/// (danger), and in Semantic mode green and yellow (ok, warn) too.
fn meaning_colors(mode: Mode) -> &'static [u8] {
    match mode {
        Mode::Semantic => &[1, 2, 3],
        _ => &[1],
    }
}

/// The palette indices (of ANSI 2-6) that can carry the families on this palette, best first.
///
/// A colour qualifies when the terminal answered it, it carries no meaning in `mode`, it has
/// [`MIN_CONTRAST`] against the background, it is [`MIN_FOREGROUND_DISTANCE`] away from the
/// foreground (so it does not read as plain text), and it is not a twin of one taken before
/// it. A palette that did not answer has none, and neither has Mono.
pub(crate) fn family_pool(mode: Mode, reply: &PaletteReply) -> Vec<u8> {
    let (fg, bg) = (
        reply.fg.unwrap_or(DEFAULT_FG),
        reply.bg.unwrap_or(DEFAULT_BG),
    );
    let mut pool: Vec<u8> = Vec::new();
    if mode == Mode::Mono {
        return pool;
    }
    for n in FAMILY_CANDIDATES {
        let Some(color) = reply.colors[usize::from(n)] else {
            continue;
        };
        let twin = pool.iter().any(|taken| {
            reply.colors[usize::from(*taken)]
                .is_some_and(|other| color_distance(color, other) < MIN_DISTANCE_BETWEEN)
        });
        if meaning_colors(mode).contains(&n)
            || contrast(color, bg) < MIN_CONTRAST
            || color_distance(color, fg) < MIN_FOREGROUND_DISTANCE
            || twin
        {
            continue;
        }
        pool.push(n);
    }
    pool
}

/// The palette colours the prompt line may take (of the eight the palette query asks for); on a
/// tie the earlier wins (cyan first).
const PROMPT_CANDIDATES: [u8; 4] = [6, 2, 5, 3];

/// The palette index of the prompt line in SPEED: of the colours readable on the background
/// (and not a meaning colour), the one that stands farthest from both the foreground and the
/// accent the bars take, so that the line fades into neither the labels nor the bars. A pastel
/// palette's cyan is often a grey-blue next to its foreground (Noctalia's `#b3c8e9` is 18 from
/// it, its blue `#a4c9ff` 29). Cyan when the palette did not answer or nothing qualifies.
pub(crate) fn prompt_index(mode: Mode, reply: &PaletteReply) -> u8 {
    let (fg, bg) = (
        reply.fg.unwrap_or(DEFAULT_FG),
        reply.bg.unwrap_or(DEFAULT_BG),
    );
    let accent = reply.colors[4];
    let score = |n: u8| {
        let color = reply.colors.get(usize::from(n)).copied().flatten()?;
        if meaning_colors(mode).contains(&n) || contrast(color, bg) < MIN_CONTRAST {
            return None;
        }
        let from_accent = accent.map_or(f64::MAX, |accent| color_distance(color, accent));
        Some(color_distance(color, fg).min(from_accent))
    };
    let mut best: Option<(u8, f64)> = None;
    for n in PROMPT_CANDIDATES {
        if let Some(points) = score(n)
            && best.is_none_or(|(_, top)| points > top)
        {
            best = Some((n, points));
        }
    }
    best.map_or(6, |(n, _)| n)
}

/// The palette index each family takes: the pool handed out in the order of [`Family::ALL`],
/// round again when it runs out. `None` (the bold foreground) for every family when the pool
/// is empty.
pub(crate) fn family_indices(mode: Mode, reply: &PaletteReply) -> [Option<u8>; 6] {
    let pool = family_pool(mode, reply);
    Family::ALL.map(|family| pool.get(family as usize % pool.len().max(1)).copied())
}

/// WCAG relative luminance.
fn luminance((r, g, b): Rgb) -> f64 {
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG contrast ratio, `1..=21`.
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// CIE76 distance between two colours in Lab (D65), about 2.3 for a just noticeable
/// difference.
fn color_distance(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (lab(a), lab(b));
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt()
}

fn lab((r, g, b): Rgb) -> (f64, f64, f64) {
    let (r, g, b) = (linear(r), linear(g), linear(b));
    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883;
    let f = |t: f64| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
}

// ---- roles ------------------------------------------------------------------------------------

/// Every style the cockpit paints with. Colours are palette indices, so the terminal's theme
/// stays in charge; the background is never painted except for the selected row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Theme {
    pub mode: Mode,
    /// Whether the terminal background is light (the track and selection shades swap).
    pub light: bool,
    /// Section labels, the big number, filled gauges, key letters, borders.
    pub accent: Style,
    pub accent_chip: Style,
    /// Errors, crashes, VRAM at 98 % or more, temperature at 85 degrees or more.
    pub danger: Style,
    pub danger_chip: Style,
    /// Semantic mode only: green. In the other modes the same as `value`.
    pub ok: Style,
    /// Semantic mode only: yellow. In the other modes the same as `value`.
    pub warn: Style,
    pub warn_chip: Style,
    /// Bold default foreground.
    pub value: Style,
    /// Labels and units.
    pub label: Style,
    pub rule: Style,
    /// The unfilled part of a gauge.
    pub track: Style,
    /// The selected row: the only place a background is painted.
    pub selection: Style,
    pub prompt_line: Style,
    /// What each [`Family`] of numbers is painted in, indexed by the family: bold, and a
    /// colour of the palette; the bold foreground where the palette has none to give (and in
    /// Mono).
    families: [Style; 6],
}

impl Theme {
    /// The roles for `mode` without a palette to look at: the families are the bold foreground.
    #[cfg(test)]
    pub(crate) fn new(mode: Mode, light: bool) -> Theme {
        Theme::from_palette(mode, light, &PaletteReply::default())
    }

    /// The roles for `mode` on the terminal that gave `reply`: its background says whether it is
    /// light, and its colours decide what the families take (see [`family_pool`]).
    pub(crate) fn with_palette(mode: Mode, reply: &PaletteReply) -> Theme {
        Theme::from_palette(mode, is_light(reply.bg), reply)
    }

    /// The theme for what the terminal and the environment say, with the owner's colours on
    /// top. Mono ignores them (it has no colour to override); in the other modes the accent and
    /// the families take the colours chosen, whatever the palette gives.
    pub(crate) fn resolve(inputs: &ThemeInputs, settings: &ColorSettings) -> Theme {
        let mode = inputs.mode(settings.mode);
        let mut theme = Theme::with_palette(mode, &inputs.reply);
        if mode == Mode::Mono {
            return theme;
        }
        let painted = |slot: Slot| settings.choice(slot).color(inputs.truecolor);
        if let Some(color) = painted(Slot::Prompt) {
            theme.prompt_line = Style::new().fg(color);
        }
        if let Some(color) = painted(Slot::Accent) {
            theme.accent = Style::new().fg(color);
            theme.accent_chip = theme
                .accent
                .add_modifier(Modifier::REVERSED | Modifier::BOLD);
        }
        for family in Family::ALL {
            if let Some(color) = painted(Slot::Family(family)) {
                theme.families[family as usize] =
                    Style::new().fg(color).add_modifier(Modifier::BOLD);
            }
        }
        theme
    }

    /// The style of a [`Family`] of numbers.
    pub(crate) fn family(&self, family: Family) -> Style {
        self.families[family as usize]
    }

    fn from_palette(mode: Mode, light: bool, reply: &PaletteReply) -> Theme {
        let chip = |style: Style| style.add_modifier(Modifier::REVERSED | Modifier::BOLD);
        if mode == Mode::Mono {
            let plain = Style::new().fg(Color::Reset);
            let bold = plain.add_modifier(Modifier::BOLD);
            let dim = plain.add_modifier(Modifier::DIM);
            return Theme {
                mode,
                light,
                accent: bold,
                accent_chip: chip(plain),
                // Reversed, so a danger value still differs from a plain one without colour.
                danger: bold.add_modifier(Modifier::REVERSED),
                danger_chip: chip(plain),
                ok: bold,
                warn: bold,
                warn_chip: chip(plain),
                value: bold,
                label: dim,
                rule: dim,
                track: dim,
                selection: plain.add_modifier(Modifier::REVERSED),
                prompt_line: plain,
                families: [bold; 6],
            };
        }
        let indexed = |n: u8| Style::new().fg(Color::Indexed(n));
        let value = Style::new().add_modifier(Modifier::BOLD);
        let (ok, warn) = match mode {
            Mode::Semantic => (indexed(2), indexed(3)),
            _ => (value, value),
        };
        let track_shade = if light { 7 } else { 0 };
        let families = family_indices(mode, reply)
            .map(|index| index.map_or(value, |n| indexed(n).add_modifier(Modifier::BOLD)));
        Theme {
            mode,
            light,
            accent: indexed(4),
            accent_chip: chip(indexed(4)),
            danger: indexed(1),
            danger_chip: chip(indexed(1)),
            ok,
            warn,
            warn_chip: chip(warn),
            value,
            label: indexed(8),
            rule: indexed(8),
            track: indexed(track_shade),
            selection: Style::new().bg(Color::Indexed(track_shade)),
            prompt_line: indexed(prompt_index(mode, reply)),
            families,
        }
    }
}
