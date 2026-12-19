//! Palette: the terminal's own, as in rounds and drawer. Every colour is
//! the terminal's default or one of its 16 ANSI slots, so remold matches
//! any theme and follows it when the theme changes.

use ratatui::style::{Color, Modifier, Style};

use crate::kind::Family;

/// Primary text: the terminal's foreground.
pub const TEXT: Color = Color::Reset;
/// Secondary text: ANSI white.
pub const SECONDARY: Color = Color::Indexed(7);
/// Selected row: the theme's own selection grey.
pub const ROW_SEL: Color = Color::Indexed(8);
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
