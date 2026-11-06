//! The colours the owner chose in the Settings pop-up or in `tui.toml`'s `[colors]` table.
//!
//! A [`ColorChoice`] is `auto` (what the palette gives), one of the terminal's own palette
//! entries (by name, `magenta` or `bright-magenta`, or by index, `13`), or a hex colour
//! (`#ff5fd7`). Hex colours are sent as true colour when the terminal says it has it and
//! mapped to the nearest xterm-256 colour otherwise. [`ColorSettings`] holds the mode choice,
//! the accent and one colour per number [`Family`]; its text forms are what `tui.toml` stores.

use super::theme::{Family, Mode, Rgb};
use ratatui::style::Color;

/// The terminal's 16 palette colours, by the names the settings file and the pop-up use.
pub(crate) const PALETTE_NAMES: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "bright-black",
    "bright-red",
    "bright-green",
    "bright-yellow",
    "bright-blue",
    "bright-magenta",
    "bright-cyan",
    "bright-white",
];

/// A handful of vivid colours that stand out on any palette, offered after the palette's own.
pub(crate) const VIVID: [(&str, Rgb); 6] = [
    ("hot pink", (0xff, 0x5f, 0xd7)),
    ("orange", (0xff, 0x87, 0x00)),
    ("teal", (0x00, 0xd7, 0xaf)),
    ("sky", (0x5f, 0xaf, 0xff)),
    ("lime", (0xaf, 0xff, 0x00)),
    ("violet", (0xaf, 0x87, 0xff)),
];

/// One colour setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ColorChoice {
    /// What the palette gives (see `theme::family_pool`), or the blue the accent always was.
    #[default]
    Auto,
    /// An entry of the terminal's palette: 0-15 are the 16 named colours, up to 255 the xterm
    /// cube and the greys.
    Palette(u8),
    Rgb(Rgb),
}

impl ColorChoice {
    /// A value as `tui.toml` writes it: `auto`, a palette name or index, or `#rrggbb`; the
    /// pop-up's vivid names (`hot pink`, `teal`) are read too. Case and surrounding blanks are
    /// ignored; `bright magenta` and `bright_magenta` read as `bright-magenta`.
    pub(crate) fn parse(text: &str) -> Option<ColorChoice> {
        let text = text.trim().to_ascii_lowercase().replace([' ', '_'], "-");
        if text == "auto" {
            return Some(ColorChoice::Auto);
        }
        if text.starts_with('#') {
            return parse_hex(&text).map(ColorChoice::Rgb);
        }
        if let Some(index) = PALETTE_NAMES
            .iter()
            .position(|name| *name == text)
            .and_then(|index| u8::try_from(index).ok())
        {
            return Some(ColorChoice::Palette(index));
        }
        if let Some((_, rgb)) = VIVID
            .iter()
            .find(|(name, _)| name.replace(' ', "-") == text)
        {
            return Some(ColorChoice::Rgb(*rgb));
        }
        (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
            .map(ColorChoice::Palette)
    }

    /// The value as `tui.toml` stores it: `auto`, a palette name (an index above 15), or hex.
    pub(crate) fn text(self) -> String {
        match self {
            ColorChoice::Auto => "auto".to_string(),
            ColorChoice::Palette(n) => PALETTE_NAMES
                .get(usize::from(n))
                .map_or_else(|| n.to_string(), |name| (*name).to_string()),
            ColorChoice::Rgb((r, g, b)) => format!("#{r:02x}{g:02x}{b:02x}"),
        }
    }

    /// The value as the pop-up shows it: `auto`, `bright magenta`, `hot pink #ff5fd7`.
    pub(crate) fn name(self) -> String {
        match self {
            ColorChoice::Rgb(rgb) => match VIVID.iter().find(|(_, vivid)| *vivid == rgb) {
                Some((name, _)) => format!("{name} {}", self.text()),
                None => self.text(),
            },
            ColorChoice::Palette(n) if n > 15 => format!("palette {n}"),
            other => other.text().replace('-', " "),
        }
    }

    /// Every colour the pop-up cycles through: `auto`, the 16 palette colours, the vivid ones.
    pub(crate) fn presets() -> Vec<ColorChoice> {
        let mut all = vec![ColorChoice::Auto];
        all.extend((0..16).map(ColorChoice::Palette));
        all.extend(VIVID.iter().map(|(_, rgb)| ColorChoice::Rgb(*rgb)));
        all
    }

    /// The next preset or the one before it, round again. A colour that is no preset (a hex
    /// the owner typed) steps to the first one going forward and the last one going back.
    pub(crate) fn cycle(self, forward: bool) -> ColorChoice {
        let presets = ColorChoice::presets();
        let last = presets.len() - 1;
        let at = presets.iter().position(|preset| *preset == self);
        let next = match (at, forward) {
            (Some(at), true) => (at + 1) % presets.len(),
            (Some(at), false) => (at + last) % presets.len(),
            (None, true) => 0,
            (None, false) => last,
        };
        presets[next]
    }

    /// What to paint with: `None` for `auto`; a palette index as itself; hex as true colour,
    /// or the nearest xterm-256 colour when the terminal has no true colour.
    pub(crate) fn color(self, truecolor: bool) -> Option<Color> {
        match self {
            ColorChoice::Auto => None,
            ColorChoice::Palette(n) => Some(Color::Indexed(n)),
            ColorChoice::Rgb((r, g, b)) if truecolor => Some(Color::Rgb(r, g, b)),
            ColorChoice::Rgb(rgb) => Some(Color::Indexed(nearest_256(rgb))),
        }
    }
}

/// `#rrggbb`, or `rrggbb` without the hash; six hex digits and nothing else.
pub(crate) fn parse_hex(text: &str) -> Option<Rgb> {
    let digits = text.trim().trim_start_matches('#');
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    // best effort: an invalid hex digit rejects the colour
    let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some((byte(0)?, byte(2)?, byte(4)?))
}

/// Whether `COLORTERM` says the terminal takes 24-bit colour.
pub(crate) fn truecolor_from(colorterm: Option<&str>) -> bool {
    colorterm.is_some_and(|value| {
        let value = value.trim().to_ascii_lowercase();
        value == "truecolor" || value == "24bit"
    })
}

/// The xterm-256 colour (16-255: the 6x6x6 cube and the 24 greys) nearest to `rgb`.
pub(crate) fn nearest_256((r, g, b): Rgb) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let distance = |a: Rgb, b: Rgb| {
        let d = |x: u8, y: u8| i32::from(x) - i32::from(y);
        d(a.0, b.0).pow(2) + d(a.1, b.1).pow(2) + d(a.2, b.2).pow(2)
    };
    let step = |channel: u8| {
        (0..6_usize)
            .min_by_key(|&at| (i32::from(LEVELS[at]) - i32::from(channel)).abs())
            .unwrap_or(0)
    };
    let (cr, cg, cb) = (step(r), step(g), step(b));
    let cube = (LEVELS[cr], LEVELS[cg], LEVELS[cb]);
    let cube_index = 16 + 36 * cr + 6 * cg + cb;
    // The greys 232-255 are 8, 18, ... 238.
    let mean = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
    let grey_at = ((mean.saturating_sub(3)) / 10).min(23) as u8;
    let level = 8 + 10 * grey_at;
    let grey = (level, level, level);
    if distance((r, g, b), grey) < distance((r, g, b), cube) {
        232 + grey_at
    } else {
        u8::try_from(cube_index).unwrap_or(u8::MAX)
    }
}

/// The mode as Settings has it: automatic, or one of the three.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ModeChoice {
    #[default]
    Auto,
    Semantic,
    Accent,
    Mono,
}

impl ModeChoice {
    const ALL: [ModeChoice; 4] = [
        ModeChoice::Auto,
        ModeChoice::Semantic,
        ModeChoice::Accent,
        ModeChoice::Mono,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            ModeChoice::Auto => "auto",
            ModeChoice::Semantic => "semantic",
            ModeChoice::Accent => "accent",
            ModeChoice::Mono => "mono",
        }
    }

    /// A `tui.toml` value, any case, surrounding blanks ignored.
    pub(crate) fn parse(text: &str) -> Option<ModeChoice> {
        let text = text.trim().to_ascii_lowercase();
        ModeChoice::ALL
            .into_iter()
            .find(|choice| choice.name() == text)
    }

    /// The mode chosen, `None` for automatic.
    pub(crate) fn mode(self) -> Option<Mode> {
        match self {
            ModeChoice::Auto => None,
            ModeChoice::Semantic => Some(Mode::Semantic),
            ModeChoice::Accent => Some(Mode::Accent),
            ModeChoice::Mono => Some(Mode::Mono),
        }
    }

    pub(crate) fn cycle(self, forward: bool) -> ModeChoice {
        let at = ModeChoice::ALL
            .iter()
            .position(|choice| *choice == self)
            .unwrap_or(0);
        let count = ModeChoice::ALL.len();
        ModeChoice::ALL[(at + if forward { 1 } else { count - 1 }) % count]
    }
}

/// A colour the owner can set: the accent, or the colour of a family of numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    Accent,
    /// The prompt line in SPEED.
    Prompt,
    Family(Family),
}

impl Slot {
    pub(crate) const ALL: [Slot; 8] = [
        Slot::Accent,
        Slot::Prompt,
        Slot::Family(Family::Speed),
        Slot::Family(Family::Time),
        Slot::Family(Family::Cache),
        Slot::Family(Family::Tokens),
        Slot::Family(Family::Energy),
        Slot::Family(Family::Gpu),
    ];

    /// The key in `[colors]`.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Slot::Accent => "accent",
            Slot::Prompt => "prompt",
            Slot::Family(Family::Speed) => "speed",
            Slot::Family(Family::Time) => "time",
            Slot::Family(Family::Cache) => "cache",
            Slot::Family(Family::Tokens) => "tokens",
            Slot::Family(Family::Energy) => "energy",
            Slot::Family(Family::Gpu) => "gpu",
        }
    }

    /// What the colour is for, as the pop-up says it.
    pub(crate) fn about(self) -> &'static str {
        match self {
            Slot::Accent => "headings, big number, bars",
            Slot::Prompt => "the prompt line in SPEED",
            Slot::Family(Family::Speed) => "tok/s, t/s, draft accept",
            Slot::Family(Family::Time) => "first token, total, ETA",
            Slot::Family(Family::Cache) => "cache hit %",
            Slot::Family(Family::Tokens) => "token counts",
            Slot::Family(Family::Energy) => "Wh, J/tok, euros",
            Slot::Family(Family::Gpu) => "VRAM, W, °C, MHz",
        }
    }

    fn index(self) -> usize {
        Slot::ALL.iter().position(|slot| *slot == self).unwrap_or(0)
    }
}

/// Everything `[colors]` holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ColorSettings {
    pub mode: ModeChoice,
    choices: [ColorChoice; 8],
}

impl ColorSettings {
    pub(crate) fn choice(&self, slot: Slot) -> ColorChoice {
        self.choices[slot.index()]
    }

    pub(crate) fn set(&mut self, slot: Slot, choice: ColorChoice) {
        self.choices[slot.index()] = choice;
    }
}
