//! Palette: the terminal's own, as in rounds and drawer. Every colour is
//! the terminal's default or one of its 16 ANSI slots, so remold matches
//! any theme and follows it when the theme changes.

use ratatui::style::{Color, Modifier, Style};

use crate::kind::Family;

/// Primary text: the terminal's foreground.
pub const TEXT: Color = Color::Reset;
/// Secondary text: ANSI white.
pub const SECONDARY: Color = Color::Indexed(7);
/// The selected row's background: a shade just off the terminal's own
/// background, worked out at start (see `detect`). None leaves rows
/// unfilled, so text is never put on a colour it may not read on.
static SEL: std::sync::OnceLock<Option<Color>> = std::sync::OnceLock::new();

pub fn selection() -> Option<Color> {
    SEL.get().copied().flatten()
}

/// For pictures of the screen, which draw slot 8 as a soft grey.
#[cfg(test)]
pub fn set_selection(c: Option<Color>) {
    let _ = SEL.set(c);
}

/// Ask the terminal for its background (OSC 11) and pick a selection shade a
/// little darker on a light theme, a little lighter on a dark one. Only the
/// 16 ANSI colours are used for text, so this is the one colour remold picks
/// itself. Call it once, in raw mode, before anything else reads input.
pub fn detect() {
    let bg = query_background().or_else(colorfgbg);
    let _ = SEL.set(bg.map(|rgb| shade(rgb, truecolor())));
}

/// The shade for a background: 7% toward black on light, 11% toward white on
/// dark; the nearest of the 256-colour greys when truecolor isn't there.
pub fn shade((r, g, b): (u8, u8, u8), truecolor: bool) -> Color {
    let lum = 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
    let light = lum > 128.0;
    let mix = |c: u8| -> u8 {
        let c = f64::from(c);
        (if light { c * 0.93 } else { c + (255.0 - c) * 0.11 }).round() as u8
    };
    let (r2, g2, b2) = (mix(r), mix(g), mix(b));
    if truecolor {
        return Color::Rgb(r2, g2, b2);
    }
    // xterm's greys: 232..=255 are 8, 18, ... 238.
    let target = 0.2126 * f64::from(r2) + 0.7152 * f64::from(g2) + 0.0722 * f64::from(b2);
    let i = ((target - 8.0) / 10.0).round().clamp(0.0, 23.0) as u8;
    Color::Indexed(232 + i)
}

fn truecolor() -> bool {
    let has = |k: &str, words: &[&str]| {
        std::env::var(k).is_ok_and(|v| words.iter().any(|w| v.to_ascii_lowercase().contains(w)))
    };
    has("COLORTERM", &["truecolor", "24bit"])
        || has("TERM_PROGRAM", &["iterm", "wezterm", "ghostty", "vscode", "warp", "tabby", "hyper"])
        || has("TERM", &["direct", "kitty", "ghostty", "alacritty", "foot"])
        || std::env::var_os("WT_SESSION").is_some()
}

/// `COLORFGBG=15;0`, as some terminals set it: 0-6 and 8 are dark.
fn colorfgbg() -> Option<(u8, u8, u8)> {
    let v = std::env::var("COLORFGBG").ok()?;
    let bg: u8 = v.rsplit(';').next()?.parse().ok()?;
    Some(if matches!(bg, 7 | 15) { (250, 250, 250) } else { (24, 24, 24) })
}

/// `rgb:ffff/ffff/ffff` (1 to 4 hex digits a channel) as 8-bit RGB.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn parse_osc11(reply: &str) -> Option<(u8, u8, u8)> {
    let rest = &reply[reply.find("rgb:")? + 4..];
    let end = rest.find(['\x07', '\x1b']).unwrap_or(rest.len());
    let mut parts = rest[..end].split('/');
    let mut chan = || -> Option<u8> {
        let h = parts.next()?.trim();
        if h.is_empty() || h.len() > 4 {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        let max = (1u32 << (4 * h.len())) - 1;
        Some((v * 255 / max) as u8)
    };
    Some((chan()?, chan()?, chan()?))
}

#[cfg(unix)]
fn query_background() -> Option<(u8, u8, u8)> {
    use std::io::Write;
    if std::env::var_os("REMOLD_NO_QUERY").is_some() {
        return None;
    }
    let mut out = std::io::stdout();
    // The background, then the device attributes, which every terminal
    // answers: once that reply is in, nothing more is coming, so a terminal
    // that ignores the first question never leaves its answer to be read
    // as keys later.
    out.write_all(b"\x1b]11;?\x07\x1b[c").ok()?;
    out.flush().ok()?;
    let mut got = Vec::new();
    let until = std::time::Instant::now() + std::time::Duration::from_millis(400);
    while std::time::Instant::now() < until && got.len() < 256 {
        let left = until.saturating_duration_since(std::time::Instant::now()).as_millis() as i32;
        let mut fd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd for stdin.
        if unsafe { libc::poll(&mut fd, 1, left.max(1)) } <= 0 {
            break;
        }
        let mut b = [0u8; 64];
        // SAFETY: reads into a buffer of its own length.
        let n = unsafe { libc::read(0, b.as_mut_ptr().cast(), b.len()) };
        if n <= 0 {
            break;
        }
        got.extend_from_slice(&b[..n as usize]);
        if da1_done(&got) {
            break;
        }
    }
    parse_osc11(&String::from_utf8_lossy(&got))
}

/// The device-attributes reply, `ESC [ ? … c`, has arrived.
#[cfg(unix)]
fn da1_done(got: &[u8]) -> bool {
    got.windows(3).position(|w| w == b"\x1b[?").is_some_and(|i| got[i..].contains(&b'c'))
}

/// Windows: no query (the console may not answer); COLORFGBG if it's set.
#[cfg(not(unix))]
fn query_background() -> Option<(u8, u8, u8)> {
    None
}
/// Popup borders.
pub const FOCUS_RULE: Color = Color::Indexed(4);
/// Only on what can be acted on right now: key hints, the selected name.
pub const LIVE: Color = Color::Indexed(3);
/// The brand colour: the "re" in the wordmark.
pub const ACCENT: Color = Color::Indexed(6);
pub const OK: Color = Color::Indexed(2);
pub const ERR: Color = Color::Indexed(1);
pub const WARN: Color = Color::Indexed(3);

pub fn st(c: Color) -> Style {
    Style::new().fg(c)
}

pub fn bold(s: Style) -> Style {
    s.add_modifier(Modifier::BOLD)
}

/// Tertiary text: the foreground, dimmed by the terminal.
pub fn faint() -> Style {
    Style::new().fg(TEXT).add_modifier(Modifier::DIM)
}

/// A key drawn as a keycap, in the terminal's own reverse video.
pub fn keycap() -> Style {
    Style::new().fg(SECONDARY).add_modifier(Modifier::REVERSED | Modifier::BOLD)
}

pub fn meta() -> Style {
    st(SECONDARY).add_modifier(Modifier::ITALIC)
}

/// One colour and mark per kind of file.
pub fn family(f: Family) -> (&'static str, Color) {
    match f {
        Family::Image => ("◩", Color::Indexed(5)),
        Family::Video => ("▶", Color::Indexed(4)),
        Family::Audio => ("♪", Color::Indexed(6)),
        Family::Pdf => ("▤", Color::Indexed(1)),
        Family::Doc => ("¶", Color::Indexed(12)),
        Family::Sheet => ("▦", Color::Indexed(2)),
        Family::Slides => ("◫", Color::Indexed(13)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selection_is_a_shade_off_the_background() {
        assert_eq!(parse_osc11("\x1b]11;rgb:ffff/ffff/ffff\x07"), Some((255, 255, 255)));
        assert_eq!(parse_osc11("\x1b]11;rgb:1e/1e/2e\x1b\\"), Some((30, 30, 46)));
        assert_eq!(parse_osc11("nothing"), None);
        // Light: a touch darker, never the slate grey of slot 8.
        assert_eq!(shade((255, 255, 255), true), Color::Rgb(237, 237, 237));
        assert_eq!(shade((255, 255, 255), false), Color::Indexed(255));
        // Dark: a touch lighter.
        assert_eq!(shade((30, 30, 46), true), Color::Rgb(55, 55, 69));
        assert!(matches!(shade((30, 30, 46), false), Color::Indexed(n) if (235..=238).contains(&n)));
    }
}
