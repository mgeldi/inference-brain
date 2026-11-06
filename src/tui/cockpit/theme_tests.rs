//! The palette query, the mode classifier and the style roles.

use super::colors::{ColorChoice, ColorSettings, ModeChoice, Slot, nearest_256, truecolor_from};
use super::theme::{
    Family, Mode, PaletteReply, Rgb, Theme, ThemeInputs, classify, family_indices, family_pool,
    is_light, parse_replies,
};
#[cfg(unix)]
use super::theme::{query_terminal, query_terminal_with};
#[cfg(unix)]
use crate::platform::ipc::UnixStream;
#[cfg(unix)]
use crate::platform::tty::{self, Interest, Wait};
use ratatui::style::{Color, Modifier, Style};
#[cfg(unix)]
use std::io::Write;
#[cfg(unix)]
use std::os::fd::{AsFd, BorrowedFd};
#[cfg(unix)]
use std::time::{Duration, Instant};

/// `"ffb4ab"` as a colour.
fn hex(text: &str) -> Rgb {
    let byte = |at: usize| u8::from_str_radix(&text[at..at + 2], 16).expect("hex");
    (byte(0), byte(2), byte(4))
}

/// What a terminal answers for one colour: `rgb:` with four-digit channels.
fn spec(text: &str) -> String {
    let (r, g, b) = hex(text);
    format!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}")
}

/// A full reply as a terminal would type it: foreground, background, palette 0-7 (missing
/// ones skipped), then the DA1 answer.
fn wire(fg: Option<&str>, bg: Option<&str>, colors: [Option<&str>; 8]) -> Vec<u8> {
    let mut out = String::new();
    if let Some(fg) = fg {
        out += &format!("\x1b]10;{}\x1b\\", spec(fg));
    }
    if let Some(bg) = bg {
        out += &format!("\x1b]11;{}\x1b\\", spec(bg));
    }
    for (index, color) in colors.iter().enumerate() {
        if let Some(color) = color {
            out += &format!("\x1b]4;{index};{}\x07", spec(color));
        }
    }
    out += "\x1b[?62;4c";
    out.into_bytes()
}

/// Palette entries 1-4 (red, green, yellow, blue) on a background.
fn reply(bg: &str, red: &str, green: &str, yellow: &str, blue: &str) -> PaletteReply {
    parse_replies(&wire(
        Some("e3e2e6"),
        Some(bg),
        [
            None,
            Some(red),
            Some(green),
            Some(yellow),
            Some(blue),
            None,
            None,
            None,
        ],
    ))
}

// ---- parsing ----------------------------------------------------------------------------------

#[test]
fn parses_st_and_bel_terminated_replies() {
    let st = parse_replies(b"\x1b]10;rgb:e3e3/e2e2/e6e6\x1b\\\x1b]11;rgb:1313/1313/1515\x1b\\");
    assert_eq!(st.fg, Some((0xe3, 0xe2, 0xe6)));
    assert_eq!(st.bg, Some((0x13, 0x13, 0x15)));

    let bel = parse_replies(b"\x1b]11;rgb:1313/1313/1515\x07\x1b]4;1;rgb:ffff/b4b4/abab\x07");
    assert_eq!(bel.bg, Some((0x13, 0x13, 0x15)));
    assert_eq!(bel.colors[1], Some((0xff, 0xb4, 0xab)));

    let mixed = parse_replies(b"\x1b]4;0;rgb:00/00/00\x07\x1b]4;7;rgb:ee/ee/ec\x1b\\");
    assert_eq!(mixed.colors[0], Some((0, 0, 0)));
    assert_eq!(mixed.colors[7], Some((0xee, 0xee, 0xec)));
}

#[test]
fn parses_two_and_four_digit_channels_alike_and_scales_short_ones() {
    let two = parse_replies(b"\x1b]4;2;rgb:c1/c5/de\x07");
    let four = parse_replies(b"\x1b]4;2;rgb:c1c1/c5c5/dede\x07");
    assert_eq!(two.colors[2], Some((0xc1, 0xc5, 0xde)));
    assert_eq!(two, four);
    // One and three digits scale to the full range: f is 255, 0 is 0, 800 is half.
    let odd = parse_replies(b"\x1b]4;3;rgb:f/0/8\x07\x1b]4;4;rgb:fff/000/800\x07");
    assert_eq!(odd.colors[3], Some((255, 0, 136)));
    assert_eq!(odd.colors[4], Some((255, 0, 128)));
}

#[test]
fn parse_skips_noise_and_bad_replies() {
    let noisy = parse_replies(
        b"junk\x1b[?62;4c\x1b]4;9;rgb:11/22/33\x07\x1b]4;1;rgb:zz/00/00\x07\x1b]4;2;rgb:11/22\x07\
          \x1b]11;rgb:1313/1313/1515\x1b\\\x1b]4;3;rgb:11/22/33",
    );
    assert_eq!(noisy.bg, Some((0x13, 0x13, 0x15)));
    assert_eq!(
        noisy.colors, [None; 8],
        "index 9, bad hex, two channels, unterminated"
    );
    assert_eq!(parse_replies(b""), PaletteReply::default());
    assert_eq!(parse_replies(&[0xff, 0x1b, b']']), PaletteReply::default());
}

// ---- classification --------------------------------------------------------------------------

#[test]
fn owner_wallpaper_palette_is_accent() {
    let owner = reply("131315", "ffb4ab", "c1c5de", "c5c6d1", "dcbed2");
    assert_eq!(owner.colors[2], Some(hex("c1c5de")));
    assert_eq!(classify(&owner, false, None), Mode::Accent);
    assert!(!is_light(owner.bg));
}

#[test]
fn breeze_palette_is_semantic() {
    let breeze = reply("fcfcfc", "ed1515", "11d116", "f67400", "1d99f3");
    assert_eq!(classify(&breeze, false, None), Mode::Semantic);
}

#[test]
fn xterm_default_palette_is_semantic() {
    let xterm = reply("000000", "cd0000", "00cd00", "cdcd00", "0000ee");
    assert_eq!(classify(&xterm, false, None), Mode::Semantic);
}

#[test]
fn each_threshold_alone_demotes_a_good_palette_to_accent() {
    let good = ("ed1515", "11d116", "f67400");
    let semantic = |red: &str, green: &str, yellow: &str| {
        classify(&reply("131315", red, green, yellow, "1d99f3"), false, None)
    };
    assert_eq!(semantic(good.0, good.1, good.2), Mode::Semantic);
    // Red and green 48 degrees apart (needs 60).
    assert_eq!(semantic("ff0000", "ffcc00", "0000ff"), Mode::Accent);
    // Green and yellow 19 degrees apart (needs 25).
    assert_eq!(semantic("ff0000", "00cd00", "40cd00"), Mode::Accent);
    // Red and yellow 12 degrees apart (needs 20).
    assert_eq!(semantic("ff0000", "00cd00", "ff3300"), Mode::Accent);
    // Grey-ish yellow: saturation 0.12 (needs 0.25).
    assert_eq!(semantic("ed1515", "11d116", "cdcdc0"), Mode::Accent);
    // Grey-ish red and green.
    assert_eq!(semantic("cfc4c4", "11d116", "f67400"), Mode::Accent);
    assert_eq!(semantic("ed1515", "c4cfc4", "f67400"), Mode::Accent);
}

#[test]
fn a_reply_missing_red_green_yellow_or_blue_is_accent() {
    assert_eq!(
        classify(&PaletteReply::default(), false, None),
        Mode::Accent
    );
    let mut breeze = reply("fcfcfc", "ed1515", "11d116", "f67400", "1d99f3");
    assert_eq!(classify(&breeze, false, None), Mode::Semantic);
    for missing in 1..=4 {
        let saved = breeze.colors[missing].take();
        assert_eq!(
            classify(&breeze, false, None),
            Mode::Accent,
            "colour {missing}"
        );
        breeze.colors[missing] = saved;
    }
    // Only the ANSI 0 and 5-7 entries: still no reply for the four that matter.
    let mut edges = PaletteReply::default();
    edges.colors[0] = Some((0, 0, 0));
    edges.colors[7] = Some((255, 255, 255));
    assert_eq!(classify(&edges, false, None), Mode::Accent);
}

#[test]
fn light_background_is_detected() {
    assert!(is_light(Some(hex("fcfcfc"))));
    assert!(!is_light(Some(hex("131315"))));
    assert!(!is_light(Some(hex("000000"))));
    assert!(is_light(Some(hex("ffffff"))));
    assert!(!is_light(None), "no reply counts as dark");
}

#[test]
fn no_color_forces_mono_and_env_override_wins() {
    let breeze = reply("fcfcfc", "ed1515", "11d116", "f67400", "1d99f3");
    let owner = reply("131315", "ffb4ab", "c1c5de", "c5c6d1", "dcbed2");
    assert_eq!(classify(&breeze, true, None), Mode::Mono);
    assert_eq!(classify(&owner, true, None), Mode::Mono);
    assert_eq!(classify(&PaletteReply::default(), true, None), Mode::Mono);
    // The override beats NO_COLOR and the detection, in any case.
    assert_eq!(classify(&owner, true, Some("semantic")), Mode::Semantic);
    assert_eq!(classify(&breeze, false, Some("accent")), Mode::Accent);
    assert_eq!(classify(&breeze, false, Some("MONO")), Mode::Mono);
    assert_eq!(classify(&owner, false, Some(" Semantic ")), Mode::Semantic);
    // An invalid value is ignored, so the rest of the rules decide.
    assert_eq!(classify(&breeze, false, Some("rainbow")), Mode::Semantic);
    assert_eq!(classify(&breeze, true, Some("")), Mode::Mono);
    assert_eq!(classify(&owner, false, Some("")), Mode::Accent);
}

// ---- roles ------------------------------------------------------------------------------------

fn fg(n: u8) -> Style {
    Style::new().fg(Color::Indexed(n))
}

const CHIP: Modifier = Modifier::REVERSED.union(Modifier::BOLD);

#[test]
fn semantic_roles_use_the_terminal_palette_by_index() {
    let t = Theme::new(Mode::Semantic, false);
    assert_eq!((t.mode, t.light), (Mode::Semantic, false));
    assert_eq!(t.accent, fg(4));
    assert_eq!(t.accent_chip, fg(4).add_modifier(CHIP));
    assert_eq!(t.danger, fg(1));
    assert_eq!(t.danger_chip, fg(1).add_modifier(CHIP));
    assert_eq!(t.ok, fg(2));
    assert_eq!(t.warn, fg(3));
    assert_eq!(t.warn_chip, fg(3).add_modifier(CHIP));
    assert_eq!(t.value, Style::new().add_modifier(Modifier::BOLD));
    assert_eq!(t.label, fg(8));
    assert_eq!(t.rule, fg(8));
    assert_eq!(t.track, fg(0));
    assert_eq!(t.selection, Style::new().bg(Color::Indexed(0)));
    assert_eq!(t.prompt_line, fg(6));
}

#[test]
fn accent_mode_drops_green_and_yellow_but_keeps_red_and_chips() {
    let t = Theme::new(Mode::Accent, false);
    assert_eq!(t.ok, t.value);
    assert_eq!(t.warn, t.value);
    assert_eq!(t.warn_chip, t.value.add_modifier(CHIP));
    assert_eq!(t.danger, fg(1));
    assert_eq!(t.accent, fg(4));
    assert!(t.warn_chip.add_modifier.contains(Modifier::REVERSED));
}

#[test]
fn a_light_background_swaps_the_track_and_selection_shades() {
    let dark = Theme::new(Mode::Semantic, false);
    let light = Theme::new(Mode::Semantic, true);
    assert!(light.light);
    assert_eq!(light.track, fg(7));
    assert_eq!(light.selection, Style::new().bg(Color::Indexed(7)));
    assert_ne!(dark.track, light.track);
    assert_eq!(dark.accent, light.accent, "only the shades swap");
    assert_eq!(Theme::new(Mode::Accent, true).track, fg(7));
}

#[test]
fn mono_uses_only_reset_and_modifiers() {
    for light in [false, true] {
        let t = Theme::new(Mode::Mono, light);
        let all = [
            t.accent,
            t.accent_chip,
            t.danger,
            t.danger_chip,
            t.ok,
            t.warn,
            t.warn_chip,
            t.value,
            t.label,
            t.rule,
            t.track,
            t.selection,
            t.prompt_line,
        ];
        for style in all {
            assert_eq!(style.fg, Some(Color::Reset), "{style:?}");
            assert!(matches!(style.bg, None | Some(Color::Reset)), "{style:?}");
            assert_eq!(style.underline_color, None);
            assert!(style.sub_modifier.is_empty());
        }
        assert!(t.accent.add_modifier.contains(Modifier::BOLD));
        assert!(t.accent_chip.add_modifier.contains(CHIP));
        assert!(t.danger_chip.add_modifier.contains(Modifier::REVERSED));
        assert!(t.warn_chip.add_modifier.contains(Modifier::REVERSED));
        assert!(t.label.add_modifier.contains(Modifier::DIM));
        assert!(t.rule.add_modifier.contains(Modifier::DIM));
        assert!(t.track.add_modifier.contains(Modifier::DIM));
        assert!(t.selection.add_modifier.contains(Modifier::REVERSED));
        assert!(t.value.add_modifier.contains(Modifier::BOLD));
    }
}

#[test]
fn no_role_paints_a_background_except_the_selection() {
    for mode in [Mode::Semantic, Mode::Accent, Mode::Mono] {
        let t = Theme::new(mode, false);
        let others = [
            t.accent,
            t.accent_chip,
            t.danger,
            t.danger_chip,
            t.ok,
            t.warn,
            t.warn_chip,
            t.value,
            t.label,
            t.rule,
            t.track,
            t.prompt_line,
        ];
        for style in others {
            assert_eq!(style.bg, None, "{mode:?}: {style:?}");
        }
    }
}

// ---- the terminal query ----------------------------------------------------------------------

/// Whether a byte is waiting on `fd` right now.
#[cfg(unix)]
fn readable(fd: BorrowedFd<'_>) -> bool {
    tty::wait(fd, Interest::Readable, Instant::now()) == Wait::Ready
}

#[cfg(unix)]
#[test]
fn query_times_out_without_reply() {
    // A pipe whose write end is held open and never written to: a terminal that ignores
    // the queries. (Writing the queries to a pipe's read end fails; that must not matter.)
    let (reader, _writer) = std::io::pipe().expect("pipe");
    let started = Instant::now();
    let answer = query_terminal(reader.as_fd(), Duration::from_millis(150));
    let took = started.elapsed();
    assert_eq!(answer, PaletteReply::default());
    assert!(
        took >= Duration::from_millis(100),
        "gave up too early: {took:?}"
    );
    assert!(
        took < Duration::from_millis(200),
        "kept the user waiting: {took:?}"
    );
}

#[cfg(unix)]
#[test]
fn late_reply_bytes_are_drained_not_keys() {
    let (reader, mut writer) = std::io::pipe().expect("pipe");
    let fd = reader.as_fd();
    // The DA1 answer is there first, so the wait ends at once ...
    writer.write_all(b"\x1b[?62;4c").expect("da1");
    // ... and the colour replies straggle in 10 ms later, far inside a 400 ms drain window
    // that this test, not the clock of a loaded machine, decides.
    let straggler = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        writer
            .write_all(b"\x1b]11;rgb:1313/1313/1515\x1b\\\x1b]4;1;rgb:ffff/b4b4/abab\x1b\\")
            .expect("late replies");
        writer
    });
    let answer = query_terminal_with(fd, Duration::from_millis(1_000), Duration::from_millis(400));
    let writer = straggler.join().expect("writer thread");
    assert!(!readable(fd), "late reply bytes are still in the pipe");
    assert_eq!(
        answer,
        PaletteReply::default(),
        "drained bytes are discarded, not parsed"
    );
    drop(writer);
}

#[cfg(unix)]
#[test]
fn query_writes_the_questions_and_stops_at_the_da1_answer() {
    let (terminal, mut emulator) = UnixStream::pair().expect("socket pair");
    emulator
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("timeout");
    emulator
        .write_all(&wire(
            Some("e3e2e6"),
            Some("131315"),
            [
                Some("000000"),
                Some("ed1515"),
                Some("11d116"),
                Some("f67400"),
                Some("1d99f3"),
                None,
                None,
                Some("eeeeec"),
            ],
        ))
        .expect("replies");

    let started = Instant::now();
    let answer = query_terminal(terminal.as_fd(), Duration::from_millis(150));
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "the DA1 answer ends the wait early: {:?}",
        started.elapsed()
    );
    assert_eq!(answer.fg, Some(hex("e3e2e6")));
    assert_eq!(answer.bg, Some(hex("131315")));
    assert_eq!(answer.colors[1], Some(hex("ed1515")));
    assert_eq!(answer.colors[4], Some(hex("1d99f3")));
    assert_eq!(answer.colors[7], Some(hex("eeeeec")));
    assert_eq!(answer.colors[5], None);
    assert_eq!(classify(&answer, false, None), Mode::Semantic);

    let mut expected = String::from("\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
    for n in 0..8 {
        expected += &format!("\x1b]4;{n};?\x1b\\");
    }
    expected += "\x1b[c";
    let mut asked = vec![0u8; expected.len()];
    std::io::Read::read_exact(&mut emulator, &mut asked).expect("the queries");
    assert_eq!(String::from_utf8(asked).expect("ascii"), expected);
}

#[cfg(unix)]
#[test]
fn a_descriptor_at_the_end_of_its_input_gives_an_empty_reply_at_once() {
    // `/dev/null` opened read-only: the questions cannot be written and the read ends at once.
    let null = std::fs::File::open("/dev/null").expect("/dev/null");
    let started = Instant::now();
    assert_eq!(
        query_terminal(null.as_fd(), Duration::from_millis(150)),
        PaletteReply::default()
    );
    assert!(started.elapsed() < Duration::from_millis(50));
}

#[test]
fn mono_danger_differs_from_value() {
    for light in [false, true] {
        let t = Theme::new(Mode::Mono, light);
        assert_ne!(t.danger, t.value);
        assert!(t.danger.add_modifier.contains(Modifier::REVERSED));
        assert!(!t.value.add_modifier.contains(Modifier::REVERSED));
    }
}

// ---- families ---------------------------------------------------------------------------------

/// A full palette answer: foreground, background and ANSI 0-7.
fn palette(fg: &str, bg: &str, colors: [&str; 8]) -> PaletteReply {
    parse_replies(&wire(Some(fg), Some(bg), colors.map(Some)))
}

/// The Noctalia theme: pastel, so its green is a lavender and its cyan a grey.
fn noctalia() -> PaletteReply {
    palette(
        "e5e2e3",
        "131315",
        [
            "46464c", "ffb4ab", "c1c5de", "c5c6d1", "dcbed2", "c1c5de", "c5c6d1", "e5e2e3",
        ],
    )
}

/// KDE's Breeze: saturated, so Semantic mode.
fn breeze() -> PaletteReply {
    palette(
        "fcfcfc",
        "232627",
        [
            "232627", "ed1515", "11d116", "f67400", "1d99f3", "9b59b6", "1abc9c", "fcfcfc",
        ],
    )
}

fn color_of(style: ratatui::style::Style) -> Option<ratatui::style::Color> {
    style.fg
}

#[test]
fn a_pastel_palette_gives_the_families_its_two_usable_colours() {
    let reply = noctalia();
    assert_eq!(classify(&reply, false, None), Mode::Accent);
    // Red is danger; the grey-lavender (3 and 6) is too close to the foreground to be seen as a
    // colour; ANSI 2 is a twin of ANSI 5 (the same lavender, which is tried first). Pink (4, the
    // accent) and the lavender (5) are what is left, accent first.
    assert_eq!(family_pool(Mode::Accent, &reply), vec![4, 5]);
    assert_eq!(
        family_indices(Mode::Accent, &reply),
        [Some(4), Some(5), Some(4), Some(5), Some(4), Some(5)]
    );
    let theme = Theme::with_palette(Mode::Accent, &reply);
    assert_eq!(
        color_of(theme.family(Family::Speed)),
        Some(Color::Indexed(4)),
        "speeds share the big number's colour"
    );
    assert_eq!(
        color_of(theme.family(Family::Time)),
        Some(Color::Indexed(5))
    );
    for family in Family::ALL {
        assert!(
            theme.family(family).add_modifier.contains(Modifier::BOLD),
            "{family:?} stays bold like the values it replaces"
        );
    }
}

#[test]
fn a_saturated_palette_keeps_green_yellow_and_red_for_their_meaning() {
    let reply = breeze();
    assert_eq!(classify(&reply, false, None), Mode::Semantic);
    // In Semantic mode ANSI 1-3 are danger, ok and warn: the families get blue (the accent),
    // cyan and magenta, handed out round again.
    assert_eq!(family_pool(Mode::Semantic, &reply), vec![4, 6, 5]);
    assert_eq!(
        family_indices(Mode::Semantic, &reply),
        [Some(4), Some(6), Some(5), Some(4), Some(6), Some(5)]
    );
    // Accent mode on the same palette does not need green and yellow for anything: they join.
    assert_eq!(family_pool(Mode::Accent, &reply), vec![4, 6, 5, 3, 2]);
}

#[test]
fn a_colour_that_cannot_be_read_on_the_background_is_not_a_family() {
    // Breeze on its own light variant: cyan (2.35) and yellow-green (2.0) are too faint on white;
    // blue, 2.97, still passes the 2.5 bar.
    let light = palette(
        "232627",
        "fcfcfc",
        [
            "232627", "ed1515", "11d116", "f67400", "1d99f3", "9b59b6", "1abc9c", "fcfcfc",
        ],
    );
    assert_eq!(family_pool(Mode::Semantic, &light), vec![4, 5]);
    // A dark blue on a black background is as bad.
    let dim = palette(
        "e5e5e5",
        "000000",
        [
            "000000", "cd0000", "00cd00", "cdcd00", "0000ee", "cd00cd", "00cdcd", "e5e5e5",
        ],
    );
    assert!(!family_pool(Mode::Semantic, &dim).contains(&4));
    assert_eq!(family_pool(Mode::Semantic, &dim), vec![6, 5]);
}

#[test]
fn a_colour_that_looks_like_the_foreground_is_not_a_family() {
    // Every colour of this palette is the foreground, near enough: nothing to tell numbers apart.
    let grey = palette(
        "dddddd",
        "101010",
        [
            "101010", "dddddd", "dcdcdc", "dedede", "dddddd", "dbdbdb", "dddddd", "dddddd",
        ],
    );
    assert!(family_pool(Mode::Accent, &grey).is_empty());
    assert_eq!(family_indices(Mode::Accent, &grey), [None; 6]);
    let theme = Theme::with_palette(Mode::Accent, &grey);
    for family in Family::ALL {
        assert_eq!(theme.family(family), theme.value, "{family:?} falls back");
    }
}

#[test]
fn an_unanswered_palette_and_mono_keep_the_bold_foreground() {
    for mode in [Mode::Accent, Mode::Semantic, Mode::Mono] {
        let theme = Theme::with_palette(mode, &PaletteReply::default());
        for family in Family::ALL {
            assert_eq!(theme.family(family), theme.value, "{mode:?} {family:?}");
        }
        let theme = Theme::new(mode, false);
        for family in Family::ALL {
            assert_eq!(theme.family(family), theme.value, "{mode:?} {family:?}");
        }
    }
    // Mono ignores a palette that has colours to give.
    let mono = Theme::with_palette(Mode::Mono, &breeze());
    for family in Family::ALL {
        assert_eq!(mono.family(family), mono.value);
        assert_eq!(mono.family(family).fg, Some(Color::Reset));
    }
}

#[test]
fn a_partly_answered_palette_uses_the_colours_it_has() {
    // Only blue and magenta came back (a terminal that answers some OSC 4 queries).
    let reply = parse_replies(&wire(
        Some("e3e2e6"),
        Some("131315"),
        [
            None,
            None,
            None,
            None,
            Some("1d99f3"),
            Some("9b59b6"),
            None,
            None,
        ],
    ));
    assert_eq!(family_pool(Mode::Accent, &reply), vec![4, 5]);
}

// ---- the owner's overrides ---------------------------------------------------------------------

fn inputs(reply: PaletteReply, truecolor: bool) -> ThemeInputs {
    ThemeInputs {
        reply,
        no_color: false,
        colourless: false,
        forced: None,
        truecolor,
    }
}

fn pink() -> ColorChoice {
    ColorChoice::Rgb((0xff, 0x5f, 0xd7))
}

#[test]
fn without_overrides_the_resolved_theme_is_the_detected_one() {
    for reply in [noctalia(), breeze(), PaletteReply::default()] {
        let inputs = inputs(reply.clone(), true);
        let theme = Theme::resolve(&inputs, &ColorSettings::default());
        assert_eq!(theme.mode, inputs.detected());
        assert_eq!(theme, Theme::with_palette(inputs.detected(), &reply));
    }
}

#[test]
fn an_accent_override_reaches_the_accent_and_its_chip_and_nothing_else() {
    let mut colors = ColorSettings::default();
    colors.set(Slot::Accent, pink());
    let inputs = inputs(noctalia(), true);
    let theme = Theme::resolve(&inputs, &colors);
    let base = Theme::with_palette(Mode::Accent, &noctalia());
    assert_eq!(theme.accent.fg, Some(Color::Rgb(0xff, 0x5f, 0xd7)));
    assert_eq!(theme.accent_chip.fg, Some(Color::Rgb(0xff, 0x5f, 0xd7)));
    assert!(theme.accent_chip.add_modifier.contains(Modifier::REVERSED));
    assert_eq!(theme.danger, base.danger);
    assert_eq!(theme.label, base.label);
    assert_eq!(theme.value, base.value);
    for family in Family::ALL {
        assert_eq!(theme.family(family), base.family(family), "{family:?}");
    }
}

#[test]
fn a_family_override_beats_the_palette_and_keeps_the_numbers_bold() {
    let mut colors = ColorSettings::default();
    colors.set(Slot::Family(Family::Time), ColorChoice::Palette(13));
    colors.set(Slot::Family(Family::Gpu), pink());
    let theme = Theme::resolve(&inputs(breeze(), true), &colors);
    let time = theme.family(Family::Time);
    assert_eq!(time.fg, Some(Color::Indexed(13)));
    assert!(time.add_modifier.contains(Modifier::BOLD));
    assert_eq!(
        theme.family(Family::Gpu).fg,
        Some(Color::Rgb(0xff, 0x5f, 0xd7))
    );
    // The families without an override keep what the palette gave.
    let base = Theme::with_palette(Mode::Semantic, &breeze());
    assert_eq!(theme.family(Family::Speed), base.family(Family::Speed));
    // An override needs no palette: a terminal that never answered still takes it.
    let blind = Theme::resolve(&inputs(PaletteReply::default(), true), &colors);
    assert_eq!(blind.family(Family::Time).fg, Some(Color::Indexed(13)));
    assert_eq!(blind.family(Family::Speed), blind.value);
}

#[test]
fn hex_is_true_colour_where_the_terminal_has_it_and_the_nearest_256_colour_where_not() {
    let mut colors = ColorSettings::default();
    colors.set(Slot::Accent, pink());
    let truecolor = Theme::resolve(&inputs(noctalia(), true), &colors);
    assert_eq!(truecolor.accent.fg, Some(Color::Rgb(0xff, 0x5f, 0xd7)));
    let plain = Theme::resolve(&inputs(noctalia(), false), &colors);
    // #ff5fd7 is entry 206 of the xterm cube exactly.
    assert_eq!(plain.accent.fg, Some(Color::Indexed(206)));
    // A palette entry is the palette's own either way.
    colors.set(Slot::Accent, ColorChoice::Palette(5));
    for has in [true, false] {
        let theme = Theme::resolve(&inputs(noctalia(), has), &colors);
        assert_eq!(theme.accent.fg, Some(Color::Indexed(5)));
    }
}

#[test]
fn the_nearest_256_colour_is_a_cube_corner_a_grey_or_the_closest_of_the_two() {
    assert_eq!(nearest_256((0, 0, 0)), 16);
    assert_eq!(nearest_256((255, 255, 255)), 231);
    assert_eq!(nearest_256((0xff, 0x5f, 0xd7)), 206);
    assert_eq!(nearest_256((0xff, 0x87, 0x00)), 208);
    assert_eq!(nearest_256((0x00, 0xd7, 0xaf)), 43);
    assert_eq!(nearest_256((0xaf, 0xff, 0x00)), 154);
    // Greys come from the ramp: 128 is between cube level 135 (index 102) and the ramp's 128.
    assert_eq!(nearest_256((128, 128, 128)), 244);
    assert_eq!(nearest_256((8, 8, 8)), 232);
    assert_eq!(nearest_256((238, 238, 238)), 255);
    // Something saturated is never a grey.
    assert!(nearest_256((200, 30, 30)) >= 16 && nearest_256((200, 30, 30)) < 232);
}

#[test]
fn colorterm_says_whether_there_is_true_colour() {
    assert!(truecolor_from(Some("truecolor")));
    assert!(truecolor_from(Some("24bit")));
    assert!(truecolor_from(Some(" TrueColor ")));
    assert!(!truecolor_from(Some("yes")));
    assert!(!truecolor_from(Some("")));
    assert!(!truecolor_from(None));
}

#[test]
fn mono_ignores_every_override() {
    let mut colors = ColorSettings::default();
    colors.mode = ModeChoice::Mono;
    colors.set(Slot::Accent, pink());
    colors.set(Slot::Family(Family::Speed), pink());
    let theme = Theme::resolve(&inputs(breeze(), true), &colors);
    assert_eq!(theme.mode, Mode::Mono);
    assert_eq!(theme.accent.fg, Some(Color::Reset));
    assert_eq!(theme.family(Family::Speed).fg, Some(Color::Reset));
    // A terminal without colours is Mono too, whatever Settings says.
    colors.mode = ModeChoice::Semantic;
    let mut colourless = inputs(breeze(), true);
    colourless.colourless = true;
    let theme = Theme::resolve(&colourless, &colors);
    assert_eq!(theme.mode, Mode::Mono);
    assert_eq!(theme.accent.fg, Some(Color::Reset));
}

#[test]
fn no_color_is_the_default_that_a_mode_chosen_in_settings_overrides() {
    // NO_COLOR is inherited (a tray app started from a shell that sets it passes it to every
    // dashboard), so it only decides while Settings says auto.
    let mut colors = ColorSettings::default();
    colors.set(Slot::Accent, pink());
    let mut no_color = inputs(breeze(), true);
    no_color.no_color = true;
    assert_eq!(no_color.locked_by(), None, "NO_COLOR locks nothing");
    assert_eq!(Theme::resolve(&no_color, &colors).mode, Mode::Mono, "auto");
    colors.mode = ModeChoice::Accent;
    let theme = Theme::resolve(&no_color, &colors);
    assert_eq!(theme.mode, Mode::Accent);
    assert_eq!(
        theme.accent.fg,
        Some(Color::Rgb(0xff, 0x5f, 0xd7)),
        "the override shows"
    );
    colors.mode = ModeChoice::Semantic;
    assert_eq!(Theme::resolve(&no_color, &colors).mode, Mode::Semantic);
    // INFERENCE_BRAIN_TUI_COLORS still beats both.
    no_color.forced = Some("mono".to_string());
    assert_eq!(Theme::resolve(&no_color, &colors).mode, Mode::Mono);
}

#[test]
fn the_mode_choice_applies_unless_the_environment_decides() {
    let mut colors = ColorSettings::default();
    let plain = inputs(noctalia(), true);
    assert_eq!(plain.mode(ModeChoice::Auto), Mode::Accent, "detected");
    colors.mode = ModeChoice::Semantic;
    assert_eq!(Theme::resolve(&plain, &colors).mode, Mode::Semantic);
    colors.mode = ModeChoice::Mono;
    assert_eq!(Theme::resolve(&plain, &colors).mode, Mode::Mono);
    assert_eq!(plain.locked_by(), None);
    // INFERENCE_BRAIN_TUI_COLORS wins over the settings (and says so).
    let mut forced = plain.clone();
    forced.forced = Some("accent".to_string());
    colors.mode = ModeChoice::Semantic;
    assert_eq!(Theme::resolve(&forced, &colors).mode, Mode::Accent);
    assert_eq!(
        forced.locked_by().as_deref(),
        Some("INFERENCE_BRAIN_TUI_COLORS=accent")
    );
    // A value that is no mode is ignored, as it is by `classify`.
    forced.forced = Some("loud".to_string());
    assert_eq!(forced.locked_by(), None);
    assert_eq!(Theme::resolve(&forced, &colors).mode, Mode::Semantic);
    // A terminal without colours wins too.
    let mut colourless = plain;
    colourless.colourless = true;
    assert!(
        colourless
            .locked_by()
            .expect("a reason")
            .contains("without colours")
    );
    colors.mode = ModeChoice::Accent;
    assert_eq!(Theme::resolve(&colourless, &colors).mode, Mode::Mono);
}

#[test]
fn the_mode_choice_cycles_and_reads_its_names() {
    let mut mode = ModeChoice::Auto;
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push(mode.name());
        mode = mode.cycle(true);
    }
    assert_eq!(seen, ["auto", "semantic", "accent", "mono"]);
    assert_eq!(mode, ModeChoice::Auto);
    assert_eq!(ModeChoice::Auto.cycle(false), ModeChoice::Mono);
    assert_eq!(ModeChoice::parse(" Semantic "), Some(ModeChoice::Semantic));
    assert_eq!(ModeChoice::parse("loud"), None);
}

#[test]
fn the_presets_cycle_through_auto_the_palette_and_the_vivid_colours() {
    let presets = ColorChoice::presets();
    assert_eq!(presets.len(), 1 + 16 + 6);
    assert_eq!(presets[0], ColorChoice::Auto);
    assert_eq!(presets[1], ColorChoice::Palette(0));
    assert_eq!(presets[16], ColorChoice::Palette(15));
    assert_eq!(presets[17], pink(), "hot pink first");
    // Forward and back go round.
    let mut at = ColorChoice::Auto;
    for expected in presets.iter().skip(1) {
        at = at.cycle(true);
        assert_eq!(at, *expected);
    }
    assert_eq!(at.cycle(true), ColorChoice::Auto);
    assert_eq!(ColorChoice::Auto.cycle(false), *presets.last().unwrap());
    // A typed colour that is no preset steps to the first or the last one.
    let odd = ColorChoice::Rgb((1, 2, 3));
    assert_eq!(odd.cycle(true), ColorChoice::Auto);
    assert_eq!(odd.cycle(false), *presets.last().unwrap());
    // Names the pop-up shows.
    assert_eq!(ColorChoice::Palette(13).name(), "bright magenta");
    assert_eq!(pink().name(), "hot pink #ff5fd7");
    assert_eq!(ColorChoice::Rgb((1, 2, 3)).name(), "#010203");
    assert_eq!(ColorChoice::Auto.name(), "auto");
}

// ---- the prompt line --------------------------------------------------------------------------

#[test]
fn the_prompt_line_takes_the_colour_farthest_from_the_text_and_the_bars() {
    // Noctalia: cyan is a grey-blue next to the foreground, so the blue (ANSI 2) takes the line.
    let theme = Theme::with_palette(Mode::Accent, &noctalia());
    assert_eq!(theme.prompt_line.fg, Some(Color::Indexed(2)));
    // Breeze: its teal cyan stands apart, and green and yellow mean ok and warn.
    let theme = Theme::with_palette(Mode::Semantic, &breeze());
    assert_eq!(theme.prompt_line.fg, Some(Color::Indexed(6)));
    // No answer: cyan.
    let theme = Theme::with_palette(Mode::Accent, &PaletteReply::default());
    assert_eq!(theme.prompt_line.fg, Some(Color::Indexed(6)));
}

#[test]
fn the_prompt_line_has_its_own_override() {
    let mut colors = ColorSettings::default();
    colors.set(Slot::Prompt, pink());
    let theme = Theme::resolve(&inputs(noctalia(), true), &colors);
    assert_eq!(theme.prompt_line.fg, Some(Color::Rgb(0xff, 0x5f, 0xd7)));
    assert_eq!(Slot::Prompt.key(), "prompt");
}
