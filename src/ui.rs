//! Drawing. Nothing here changes state, except marking where each part is,
//! so a click finds what it landed on.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Widget};

use crossterm::event::KeyCode;

use crate::app::{Act, App, Cell, Item, ItemState, List, PickKind, Popup, Screen, Tone};
use crate::info::clock;
use crate::job::Outcome;
use crate::kind::Family;
use crate::preset::{Estimate, Recipe, Target, bytes, estimate};
use crate::route;
use crate::settings::{Out, tilde};
use crate::theme::*;

pub(crate) const MIN_W: u16 = 50;
pub(crate) const MIN_H: u16 = 12;

pub(crate) const SPIN: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Draw `line` at (x, y), cut to `w` columns.
pub(crate) fn put(buf: &mut Buffer, x: u16, y: u16, line: Line, w: u16) {
    let a = buf.area;
    if w > 0 && y >= a.y && y < a.bottom() && x >= a.x && x < a.right() {
        buf.set_line(x, y, &line, w.min(a.right() - x));
    }
}

/// A popup's lines from `app.scroll` on, stopping above its hint row, with
/// a scroll bar when they don't all fit.
fn lines_in(buf: &mut Buffer, app: &App, inner: Rect, lines: Vec<Line<'static>>) {
    let room = inner.height.saturating_sub(2) as usize;
    let max = lines.len().saturating_sub(room);
    app.scroll_max.set(max);
    let from = app.scroll.get().min(max);
    let n = lines.len();
    for (i, l) in lines.into_iter().skip(from).take(room).enumerate() {
        put(buf, inner.x, inner.y + i as u16, l, inner.width.saturating_sub(1));
    }
    if max > 0 {
        let track = Rect::new(inner.right(), inner.y, 1, room as u16);
        scrollbar(buf, app, track, n, from, room, List::Popup, true);
    }
}

/// Draw `line` centred in `area` on row `y`.
pub(crate) fn centre(buf: &mut Buffer, area: Rect, y: u16, line: Line) {
    let w = (line.width() as u16).min(area.width);
    put(buf, area.x + (area.width - w) / 2, y, line, w);
}

/// A rule across `w` columns.
pub(crate) fn rule(buf: &mut Buffer, x: u16, y: u16, w: u16, style: Style) {
    let a = buf.area;
    if y < a.y || y >= a.bottom() {
        return;
    }
    for i in 0..w {
        if x + i >= a.x && x + i < a.right() {
            buf[(x + i, y)].set_symbol("─").set_style(style);
        }
    }
}

/// Paint a row's background.
fn fill(buf: &mut Buffer, r: Rect, bg: ratatui::style::Color) {
    let a = buf.area;
    for y in r.y..r.bottom().min(a.bottom()) {
        for x in r.x..r.right().min(a.right()) {
            buf[(x, y)].set_bg(bg);
        }
    }
}

/// A thin scroll bar: the track, and a thumb for the part that shows. A
/// click or a drag on it jumps there.
#[allow(clippy::too_many_arguments)]
pub(crate) fn scrollbar(
    buf: &mut Buffer,
    app: &App,
    track: Rect,
    len: usize,
    offset: usize,
    visible: usize,
    list: List,
    popup: bool,
) {
    if len <= visible || track.height < 2 {
        return;
    }
    let h = track.height as usize;
    let thumb = (h * visible / len).clamp(1, h);
    let top = ((h - thumb) as f32 * offset as f32 / (len - visible).max(1) as f32).round() as usize;
    let hot = app.hovered(track);
    for i in 0..h {
        let y = track.y + i as u16;
        let on = i >= top && i < top + thumb;
        let (sym, style) = if on { ("┃", if hot { st(LIVE) } else { st(SECONDARY) }) } else { ("│", faint()) };
        if track.x < buf.area.right() && y < buf.area.bottom() {
            buf[(track.x, y)].set_symbol(sym).set_style(style);
        }
    }
    app.hit(track, Act::Track(list), popup);
}

/// A list's first row so that `sel` shows, keeping a row of context.
fn offset_for(sel: usize, len: usize, visible: usize) -> usize {
    if visible == 0 || len <= visible {
        return 0;
    }
    let want = sel.saturating_sub(visible.saturating_sub(2));
    want.min(len - visible)
}

/// Key hints drawn as keycaps: ` p ` preset. The one under the mouse lights up.
pub(crate) fn hints_lit(pairs: &[(&str, &str)], lit: Option<usize>) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, (k, l)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        let on = lit == Some(i);
        let cap = if on { keycap().fg(LIVE) } else { keycap() };
        spans.push(Span::styled(format!(" {k} "), cap));
        spans.push(Span::styled(format!(" {l}"), if on { bold(st(LIVE)) } else { st(SECONDARY) }));
    }
    Line::from(spans)
}

pub(crate) fn hints(pairs: &[(&str, &str)]) -> Line<'static> {
    hints_lit(pairs, None)
}

fn fitting(pairs: &[(&str, &str)], w: u16) -> usize {
    let mut n = pairs.len();
    while n > 0 && hints(&pairs[..n]).width() as u16 > w {
        n -= 1;
    }
    n
}

/// The key a hint stands for, so clicking the hint presses it.
pub(crate) fn key_of(label: &str) -> Option<KeyCode> {
    match label {
        "enter" => Some(KeyCode::Enter),
        "esc" => Some(KeyCode::Esc),
        "tab" => Some(KeyCode::Tab),
        "space" => Some(KeyCode::Char(' ')),
        "←" => Some(KeyCode::Left),
        "→" => Some(KeyCode::Right),
        "+ -" | "+" => Some(KeyCode::Char('+')),
        "−" | "-" => Some(KeyCode::Char('-')),
        k if k.chars().count() == 1 => k.chars().next().map(KeyCode::Char),
        _ => None,
    }
}

/// Draw the hints that fit, each one a button for the mouse.
pub(crate) fn put_hints(buf: &mut Buffer, app: &App, x: u16, y: u16, w: u16, pairs: &[(&str, &str)], popup: bool) {
    let n = fitting(pairs, w);
    let mut at = x;
    let mut lit = None;
    let mut areas = Vec::new();
    for (i, (k, l)) in pairs[..n].iter().enumerate() {
        if i > 0 {
            at += 2;
        }
        let width = (k.chars().count() + 3 + l.chars().count()) as u16;
        let r = Rect::new(at, y, width, 1);
        if key_of(k).is_some() && app.hovered(r) {
            lit = Some(i);
        }
        areas.push((r, key_of(k)));
        at += width;
    }
    put(buf, x, y, hints_lit(&pairs[..n], lit), w);
    for (r, code) in areas {
        if let Some(code) = code {
            app.hit(r, Act::Key(code), popup);
        }
    }
}

pub(crate) fn centre_hints(buf: &mut Buffer, app: &App, area: Rect, y: u16, pairs: &[(&str, &str)]) {
    let n = fitting(pairs, area.width);
    let w = hints(&pairs[..n]).width() as u16;
    put_hints(buf, app, area.x + (area.width - w) / 2, y, w, &pairs[..n], false);
}

/// Split `text` into lines of at most `w` columns, at spaces.
pub(crate) fn wrap(text: &str, w: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let need = line.chars().count() + usize::from(!line.is_empty()) + word.chars().count();
        if need > w && !line.is_empty() {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

pub(crate) fn cut(s: &str, w: usize) -> String {
    if s.chars().count() <= w {
        s.to_string()
    } else if w == 0 {
        String::new()
    } else {
        s.chars().take(w - 1).collect::<String>() + "…"
    }
}

/// A bar of `w` cells, `frac` filled.
pub(crate) fn bar(frac: f32, w: usize) -> (String, String) {
    let filled = ((frac.clamp(0.0, 1.0) * w as f32).round() as usize).min(w);
    ("▰".repeat(filled), "▱".repeat(w - filled))
}

/// `−73%` / `+4%`, only where a size change means something: shrinking
/// media, not turning a document into another kind of document.
fn change(it: &Item, before: u64, after: u64) -> String {
    if it.kind.family.is_office() || it.recipe.target == Target::Txt {
        String::new()
    } else {
        crate::cli::change(before, after)
    }
}

fn spinner(app: &App) -> &'static str {
    SPIN[app.frame() % SPIN.len()]
}

// --------------------------------------------------------------------- draw

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    if area.width < MIN_W || area.height < MIN_H {
        let buf = f.buffer_mut();
        let y = area.y + area.height / 2;
        centre(buf, area, y.saturating_sub(1), Line::styled("remold needs a bigger window", bold(st(TEXT))));
        let msg = format!("at least {MIN_W}×{MIN_H}; this one is {}×{}", area.width, area.height);
        centre(buf, area, y, Line::styled(msg, st(SECONDARY)));
        return;
    }
    if let Some(s) = &app.setup {
        crate::onboarding::draw(f, app, s);
        if let Some(Popup::Install(cmd)) = &app.popup {
            draw_install(f, app, area, cmd);
        }
        return;
    }
    {
        let buf = f.buffer_mut();
        draw_header(buf, app, area);
        let body = Rect::new(area.x + 2, area.y + 3, area.width - 4, area.height - 5);
        match app.screen {
            Screen::Files => draw_files(buf, app, body),
            Screen::Plan => draw_plan(buf, app, body),
            Screen::Queue => draw_queue(buf, app, body),
        }
        draw_footer(buf, app, area);
    }
    match &app.popup {
        None => {}
        Some(Popup::Help) => draw_help(f, app, area),
        Some(Popup::Settings(sel)) => draw_settings(f, app, area, *sel),
        Some(Popup::Doctor) => draw_doctor(f, app, area),
        Some(Popup::Quit) => draw_quit(f, app, area),
        Some(Popup::Install(cmd)) => draw_install(f, app, area, cmd),
        Some(Popup::Log(i)) => draw_log(f, app, area, *i),
        Some(Popup::Picker(_)) => draw_picker(f, app, area),
    }
}

/// `◆ remold`, with the "re" in the accent colour.
pub(crate) fn brand() -> Line<'static> {
    Line::from(vec![
        Span::styled(" ◆ ", bold(st(ACCENT))),
        Span::styled("re", bold(st(ACCENT))),
        Span::styled("mold", bold(st(TEXT))),
    ])
}

/// The three steps, each a button when it can be gone to.
fn draw_header(buf: &mut Buffer, app: &App, area: Rect) {
    put(buf, area.x, area.y, brand(), 12);
    let steps = [(Screen::Files, "files"), (Screen::Plan, "plan"), (Screen::Queue, "convert")];
    let at = steps.iter().position(|(s, _)| *s == app.screen).unwrap_or(0);
    let can = |s: Screen| match s {
        // A running batch stays in sight.
        Screen::Files | Screen::Plan if app.running() => false,
        Screen::Files => true,
        Screen::Plan => !app.items.is_empty() || !app.picked.is_empty(),
        Screen::Queue => app.runner.is_some(),
    };
    let labels: Vec<String> =
        steps.iter().enumerate().map(|(i, (_, n))| format!("{} {n}", ["①", "②", "③"][i])).collect();
    let total: u16 = labels.iter().map(|l| l.chars().count() as u16).sum::<u16>() + 4 * 2;
    if total + 14 > area.width {
        rule(buf, area.x, area.y + 1, area.width, faint());
        return;
    }
    let mut x = area.right() - total - 1;
    for (i, ((s, _), label)) in steps.iter().zip(&labels).enumerate() {
        if i > 0 {
            put(buf, x, area.y, Line::styled(" ── ", faint()), 4);
            x += 4;
        }
        let w = label.chars().count() as u16;
        let r = Rect::new(x, area.y, w, 1);
        let style = if i == at {
            bold(st(LIVE))
        } else if can(*s) && app.hovered(r) {
            bold(st(TEXT))
        } else if can(*s) {
            st(SECONDARY)
        } else {
            faint()
        };
        put(buf, x, area.y, Line::styled(label.clone(), style), w);
        if can(*s) && i != at {
            app.hit(r, Act::Go(*s), false);
        }
        x += w;
    }
    rule(buf, area.x, area.y + 1, area.width, faint());
}

fn draw_footer(buf: &mut Buffer, app: &App, area: Rect) {
    let y = area.bottom() - 1;
    let x = area.x + 1;
    let w = area.width - 2;
    if let Some((note, _)) = &app.note {
        let (mark, colour) = match app.tone {
            Tone::Info => ("●", LIVE),
            Tone::Good => ("✓", OK),
            Tone::Warn => ("!", WARN),
            Tone::Bad => ("✗", ERR),
        };
        put(
            buf,
            x,
            y,
            Line::from(vec![
                Span::styled(format!("{mark} "), bold(st(colour))),
                Span::styled(cut(note, w.saturating_sub(2) as usize), bold(st(TEXT))),
            ]),
            w,
        );
        return;
    }
    let running = app.running();
    let pairs: Vec<(&str, &str)> = match app.screen {
        Screen::Files if app.typing => vec![("enter", "done"), ("esc", "clear"), ("↑ ↓", "move")],
        Screen::Files => vec![
            ("space", "pick"),
            ("a", "all here"),
            ("enter", "next"),
            ("/", "find"),
            ("f", "kind"),
            ("←", "up"),
            ("?", "help"),
            (",", "settings"),
            ("q", "quit"),
        ],
        Screen::Plan => vec![
            ("enter", "start"),
            ("p", "preset"),
            ("t", "format"),
            ("+ -", "quality"),
            ("o", "where"),
            ("x", "drop"),
            ("a", "add files"),
            ("?", "help"),
        ],
        Screen::Queue if running => vec![("x", "stop this"), ("X", "stop all"), ("enter", "details"), ("q", "quit")],
        Screen::Queue => vec![
            ("n", "new batch"),
            ("r", "try again"),
            ("o", "open folder"),
            ("y", "copy path"),
            ("enter", "details"),
            ("q", "quit"),
        ],
    };
    put_hints(buf, app, x, y, w, &pairs, false);
}

// -------------------------------------------------------------------- files

/// The folder as clickable parts: `~ / Pictures / trip`, each one a way up.
fn crumbs(buf: &mut Buffer, app: &App, x: u16, y: u16, w: u16) {
    let path = tilde(&app.browser.dir);
    let sep = std::path::MAIN_SEPARATOR;
    let is_sep = |c: char| c == '/' || c == '\\';
    let mut parts: Vec<String> = Vec::new();
    if path.starts_with('/') {
        parts.push("/".into());
    }
    parts.extend(path.split(is_sep).filter(|p| !p.is_empty()).map(str::to_string));
    let n = parts.len();
    // Each part after the first is drawn with the separator before it.
    let label =
        |i: usize, p: &str| if i == 0 || (i == 1 && parts[0] == "/") { p.to_string() } else { format!("{sep}{p}") };
    let width = |from: usize| -> usize {
        (from..n).map(|i| label(i, &parts[i]).chars().count()).sum::<usize>() + if from > 0 { 1 } else { 0 }
    };
    let mut from = 0;
    while from + 1 < n && width(from) > w as usize {
        from += 1;
    }
    let mut at = x;
    if from > 0 {
        put(buf, at, y, Line::styled("…", faint()), 1);
        at += 1;
    }
    for (i, p) in parts.iter().enumerate().skip(from) {
        let text = if from > 0 && i == from { format!("{sep}{p}") } else { label(i, p) };
        let tw = text.chars().count() as u16;
        if at + tw > x + w {
            break;
        }
        let up = n - 1 - i;
        let r = Rect::new(at, y, tw, 1);
        let style = if up == 0 {
            bold(st(TEXT))
        } else if app.hovered(r) {
            bold(st(LIVE))
        } else {
            st(SECONDARY)
        };
        put(buf, at, y, Line::styled(text, style), tw);
        if up > 0 {
            app.hit(r, Act::Up(up), false);
        }
        at += tw;
    }
}

/// `All 24  ◩ Images 12  ▶ Video 3`: what's here, each a filter.
fn chips(buf: &mut Buffer, app: &App, x: u16, y: u16, w: u16) -> u16 {
    let b = &app.browser;
    if b.counts.is_empty() {
        return 0;
    }
    let mut at = x;
    let mut items: Vec<(Option<Family>, String)> = vec![(None, format!("All {}", b.total_files()))];
    for (f, n) in &b.counts {
        items.push((Some(*f), format!("{} {} {n}", family(*f).0, f.title())));
    }
    for (i, (f, text)) in items.iter().enumerate() {
        let tw = text.chars().count() as u16 + 2;
        if at + tw > x + w {
            break;
        }
        let r = Rect::new(at, y, tw, 1);
        let on = b.only == *f;
        let style = if on {
            bold(st(LIVE)).add_modifier(ratatui::style::Modifier::REVERSED)
        } else if app.hovered(r) {
            bold(st(TEXT))
        } else if let Some(f) = f {
            st(family(*f).1)
        } else {
            st(SECONDARY)
        };
        put(buf, at, y, Line::styled(format!(" {text} "), style), tw);
        app.hit(r, Act::Only(*f), false);
        at += tw + if i == 0 { 2 } else { 1 };
    }
    at - x
}

fn draw_files(buf: &mut Buffer, app: &App, area: Rect) {
    let b = &app.browser;
    let w = area.width;
    let picked_size: u64 = app
        .picked
        .iter()
        .map(|p| app.infos.get(p).map(|i| i.size).unwrap_or_else(|| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)))
        .sum();
    let right = match app.picked.len() {
        0 if app.items.is_empty() => Span::styled("tick files to convert", faint()),
        0 => Span::styled(format!("{} in the plan · tab shows it", app.items.len()), st(SECONDARY)),
        n => Span::styled(format!("{n} picked · {}", bytes(picked_size)), bold(st(LIVE))),
    };
    let rw = right.width() as u16;
    crumbs(buf, app, area.x, area.y, w.saturating_sub(rw + 2));
    put(buf, area.right() - rw, area.y, Line::from(right), rw);

    // The kinds here, and the filter you typed.
    let find = if app.typing || !b.filter.is_empty() {
        let cursor = if app.typing && (app.frame() / 6).is_multiple_of(2) { "▏" } else { " " };
        let shown = b.files().count();
        Line::from(vec![
            Span::styled("find ", faint()),
            Span::styled(b.filter.clone(), bold(st(LIVE))),
            Span::styled(cursor, st(LIVE)),
            Span::styled(format!(" {shown} of {}", b.total_files()), faint()),
        ])
    } else {
        Line::default()
    };
    let fw = find.width() as u16;
    chips(buf, app, area.x, area.y + 1, w.saturating_sub(fw + 2));
    if fw > 0 {
        put(buf, area.right() - fw, area.y + 1, find, fw);
    }

    let list = Rect::new(area.x, area.y + 3, w, area.height.saturating_sub(5));
    if let Some(e) = &b.error {
        put(buf, list.x, list.y, Line::styled(e.clone(), st(ERR)), w);
    }
    let visible = list.height as usize;
    let len = b.entries.len();
    let offset = offset_for(b.sel, len, visible);
    let bar_w = u16::from(len > visible);
    let rw = w - bar_w - u16::from(bar_w > 0);
    let size_w = 9;
    let kind_w = 7;
    let name_w = (rw as usize).saturating_sub(4 + 4 + 2 + kind_w + size_w + 2);
    for (row, (i, e)) in b.entries.iter().enumerate().skip(offset).take(visible).enumerate() {
        let y = list.y + row as u16;
        let sel = i == b.sel;
        let r = Rect::new(list.x, y, rw, 1);
        let hot = !sel && app.popup.is_none() && app.hovered(r);
        if sel && let Some(c) = selection() {
            fill(buf, r, c);
        }
        let picked = app.picked.contains(&e.path);
        let bar_span = Span::styled(
            if sel {
                "▌"
            } else if hot {
                "▏"
            } else {
                " "
            },
            st(LIVE),
        );
        let strong = |on: bool| if on { bold(st(TEXT)) } else { st(TEXT) };
        let line = if e.is_dir {
            let (mark, name) =
                if e.name == ".." { ("↰", "..  up a folder".to_string()) } else { ("▸", format!("{}/", e.name)) };
            Line::from(vec![
                bar_span,
                Span::raw("    "),
                Span::styled(format!("{mark} "), st(SECONDARY)),
                Span::styled(format!("{:<name_w$}", cut(&name, name_w)), strong(sel || hot)),
                Span::styled(format!("  {:<kind_w$}", if e.name == ".." { "" } else { "folder" }), faint()),
            ])
        } else {
            let fam = e.kind.map(|k| k.family).unwrap_or(Family::Image);
            let (mark, colour) = family(fam);
            Line::from(vec![
                bar_span,
                Span::styled(if picked { " [✓]" } else { " [ ]" }, if picked { bold(st(OK)) } else { faint() }),
                Span::raw(" "),
                Span::styled(format!("{mark} "), st(colour)),
                Span::styled(format!("{:<name_w$}", cut(&e.name, name_w)), strong(picked || sel || hot)),
                Span::styled(format!("  {:<kind_w$}", fam.word()), st(SECONDARY)),
                Span::styled(format!("{:>size_w$}", bytes(e.size)), st(SECONDARY)),
            ])
        };
        put(buf, r.x, y, line, rw);
        app.hit(r, Act::Row(i), false);
    }
    scrollbar(buf, app, Rect::new(list.right() - 1, list.y, 1, list.height), len, offset, visible, List::Files, false);

    let files = b.files().count();
    if files == 0 && b.error.is_none() {
        let y = list.y + len.min(visible) as u16 + 1;
        let msg: Vec<String> = if !b.filter.is_empty() {
            vec![format!("Nothing here matches “{}”. esc clears the filter.", b.filter)]
        } else if b.total_files() > 0 {
            vec!["Nothing of that kind here. esc shows everything.".into()]
        } else {
            let mut v = vec!["Nothing here that remold converts.".to_string()];
            v.extend(wrap(
                "It takes images, video, audio, PDFs, documents, spreadsheets and slides. ← goes up a folder, and you can paste or drop files from anywhere.",
                (w as usize).saturating_sub(4).min(80),
            ));
            v
        };
        for (k, m) in msg.into_iter().enumerate() {
            let y = y + k as u16;
            if y < list.bottom() {
                put(buf, list.x + 2, y, Line::styled(m, if k == 0 { st(SECONDARY) } else { faint() }), w - 2);
            }
        }
    }
    // The highlighted file, in detail.
    let dy = area.bottom().saturating_sub(1);
    rule(buf, area.x, dy.saturating_sub(1), w, faint());
    if let Some(e) = b.entries.get(b.sel).filter(|e| !e.is_dir) {
        let k = e.kind.expect("listed files have a kind");
        let facts = match app.infos.get(&e.path) {
            Some(i) => i.summary(),
            None => format!("{} reading…", spinner(app)),
        };
        let (mark, colour) = family(k.family);
        let mut spans = vec![
            Span::styled(format!("{mark} "), st(colour)),
            Span::styled(k.format.to_uppercase(), bold(st(TEXT))),
            Span::styled(format!("  {}", bytes(e.size)), st(SECONDARY)),
        ];
        if !facts.is_empty() {
            spans.push(Span::styled(format!("  {facts}"), st(SECONDARY)));
        }
        if !app.engines.ready(k.family) {
            spans.push(Span::styled("  can't convert here yet: d shows why", st(WARN)));
        }
        put(buf, area.x, dy, Line::from(spans), w);
    } else if b.others > 0 {
        let s = format!("{} other file{} here remold doesn't convert", b.others, if b.others == 1 { "" } else { "s" });
        put(buf, area.x, dy, Line::styled(s, faint()), w);
    }
}

// --------------------------------------------------------------------- plan

fn target_label(it: &Item) -> String {
    let r = &it.recipe;
    if r.target.is_folder(it.kind.family) && r.target != Target::CsvSheets {
        let what = if it.kind.family == Family::Slides { "slides" } else { "pages" };
        return format!("{} {what}", r.target.ext());
    }
    match (r.target.is_video(), r.max_px) {
        (true, Some(px)) => format!("{} {px}p", r.target.short()),
        _ => r.target.short().into(),
    }
}

fn est_text(it: &Item, r: &Recipe) -> String {
    let Some(info) = &it.info else { return "…".into() };
    match estimate(it.kind, info, r) {
        Estimate::About(n) => format!("~{}", bytes(n)),
        Estimate::AtMost(n) => format!("≤ {}", bytes(n)),
        Estimate::Unknown => "—".into(),
    }
}

fn est_label(it: &Item) -> String {
    est_text(it, &it.recipe)
}

/// `3 images, 1 video`.
fn kinds_line(items: &[Item]) -> String {
    let mut parts = Vec::new();
    for f in Family::ALL {
        let n = items.iter().filter(|i| i.kind.family == f).count();
        if n > 0 {
            let word = if n == 1 { f.word().to_string() } else { f.plural().to_string() };
            let word = match (f, n) {
                (Family::Pdf, 1) => "PDF".into(),
                (Family::Doc, 1) => "document".into(),
                (Family::Sheet, 1) => "spreadsheet".into(),
                (Family::Slides, 1) => "slide deck".into(),
                (Family::Audio, _) => {
                    if n == 1 {
                        "audio file".into()
                    } else {
                        "audio files".into()
                    }
                }
                _ => word,
            };
            parts.push(format!("{n} {word}"));
        }
    }
    parts.join(", ")
}

fn draw_plan(buf: &mut Buffer, app: &App, area: Rect) {
    let w = area.width;
    let n = app.items.len();
    let total: u64 = app.items.iter().map(Item::size).sum();
    let where_ = format!("results go {}", app.out.words());
    let ww = (where_.chars().count() as u16 + 4).min(w / 2);
    let count = format!("{n} file{} · {}", if n == 1 { "" } else { "s" }, bytes(total));
    let kinds = format!("   {}", kinds_line(&app.items));
    let mut head = vec![Span::styled(count.clone(), bold(st(TEXT)))];
    // The kinds only when they fit whole.
    if count.chars().count() + kinds.chars().count() + 2 <= w.saturating_sub(ww + 2) as usize {
        head.push(Span::styled(kinds, faint()));
    }
    let head = Line::from(head);
    put(buf, area.x, area.y, head, w.saturating_sub(ww + 2));
    let wr = Rect::new(area.right() - ww, area.y, ww, 1);
    let hot = app.hovered(wr);
    put(
        buf,
        wr.x,
        area.y,
        Line::from(vec![
            Span::styled(cut(&where_, ww as usize - 4), if hot { bold(st(LIVE)) } else { faint() }),
            Span::styled("  ", faint()),
            Span::styled(" o ", if hot { keycap().fg(LIVE) } else { keycap() }),
        ]),
        ww,
    );
    app.hit(wr, Act::Key(KeyCode::Char('o')), false);

    // The detail panel goes when the terminal is short.
    let detail = area.height >= 13;
    let list = Rect::new(area.x, area.y + 3, w, area.height.saturating_sub(if detail { 9 } else { 3 }));
    let visible = list.height as usize;
    let offset = offset_for(app.sel, n, visible);
    let bar_w = u16::from(n > visible) * 2;
    let rw = w - bar_w;
    let (type_w, size_w, target_w, preset_w, est_w) = (6usize, 8usize, 12usize, 20usize, 9usize);
    // Everything on a row but the file name, the remove mark included.
    let fixed = 3 + 1 + type_w + 1 + size_w + 5 + target_w + 1 + preset_w + 1 + est_w + 3;
    let wide = rw as usize >= fixed + 16;
    let preset_w = if wide { preset_w } else { 0 };
    let file_w = (rw as usize).saturating_sub(fixed - if wide { 0 } else { 21 }).max(8);
    let header = if wide {
        format!(
            "   {:<file_w$} {:<type_w$} {:>size_w$}  →  {:<target_w$} {:<preset_w$} {:>est_w$}",
            "FILE", "TYPE", "SIZE", "TARGET", "PRESET", "EST."
        )
    } else {
        format!(
            "   {:<file_w$} {:<type_w$} {:>size_w$}  →  {:<target_w$} {:>est_w$}",
            "FILE", "TYPE", "SIZE", "TARGET", "EST."
        )
    };
    put(buf, area.x, area.y + 2, Line::styled(header, faint()), rw);
    for (row, (i, it)) in app.items.iter().enumerate().skip(offset).take(visible).enumerate() {
        let y = list.y + row as u16;
        let sel = i == app.sel;
        let r = Rect::new(list.x, y, rw, 1);
        let hot = app.popup.is_none() && app.hovered(r);
        if sel && let Some(c) = selection() {
            fill(buf, r, c);
        }
        let ok = route::check(it.kind, &it.recipe, &app.engines).is_ok();
        let (mark, colour) = family(it.kind.family);
        let tx = r.x + (3 + file_w + 1 + type_w + 1 + size_w + 5) as u16;
        let target_r = Rect::new(tx, y, target_w as u16, 1);
        let preset_r = Rect::new(tx + target_w as u16 + 1, y, preset_w as u16, 1);
        let cell = |rr: Rect, base: Style| if app.popup.is_none() && app.hovered(rr) { bold(st(LIVE)) } else { base };
        let mut spans = vec![
            Span::styled(
                if sel {
                    "▌"
                } else if hot {
                    "▏"
                } else {
                    " "
                },
                st(LIVE),
            ),
            Span::styled(format!("{mark} "), st(colour)),
            Span::styled(
                format!("{:<file_w$}", cut(&it.name(), file_w)),
                if sel || hot { bold(st(TEXT)) } else { st(TEXT) },
            ),
            Span::styled(format!(" {:<type_w$}", it.kind.family.word()), st(SECONDARY)),
            Span::styled(
                format!(" {:>size_w$}", if it.info.is_some() { bytes(it.size()) } else { "…".into() }),
                st(SECONDARY),
            ),
            Span::styled("  →  ", faint()),
            Span::styled(
                format!("{:<target_w$}", cut(&target_label(it), target_w)),
                cell(target_r, bold(st(if ok { TEXT } else { ERR }))),
            ),
        ];
        if wide {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(
                format!("{:<preset_w$}", cut(&it.recipe.preset_name, preset_w)),
                cell(preset_r, st(SECONDARY)),
            ));
        }
        let est = if ok { est_label(it) } else { "can't".into() };
        spans.push(Span::styled(format!(" {:>est_w$}", est), if ok { st(SECONDARY) } else { st(ERR) }));
        let x_r = Rect::new(r.right().saturating_sub(2), y, 2, 1);
        put(buf, r.x, y, Line::from(spans), rw.saturating_sub(3));
        if sel || hot {
            let style = if app.hovered(x_r) { bold(st(ERR)) } else { faint() };
            put(buf, x_r.x, y, Line::styled("✕", style), 1);
        }
        app.hit(r, Act::Row(i), false);
        app.hit(target_r, Act::Cell(i, Cell::Target), false);
        if wide {
            app.hit(preset_r, Act::Cell(i, Cell::Preset), false);
        }
        if sel || hot {
            app.hit(x_r, Act::Cell(i, Cell::Remove), false);
        }
    }
    scrollbar(buf, app, Rect::new(list.right() - 1, list.y, 1, list.height), n, offset, visible, List::Plan, false);

    // The selected file, in detail.
    let Some(it) = app.items.get(app.sel).filter(|_| detail) else { return };
    let dy = area.bottom().saturating_sub(5);
    rule(buf, area.x, dy, w, faint());
    let facts = it.info.as_ref().map(|i| i.summary()).unwrap_or_default();
    let mut first = vec![Span::styled(it.name(), bold(st(TEXT)))];
    if !facts.is_empty() {
        first.push(Span::styled(format!("  {facts}"), st(SECONDARY)));
    }
    put(buf, area.x, dy + 1, Line::from(first), w);
    let name = &it.recipe.preset_name;
    let desc = it.recipe.describe(it.kind);
    let pr = Rect::new(area.x, dy + 2, (name.chars().count() + 1) as u16, 1);
    let hot = app.hovered(pr);
    put(
        buf,
        area.x,
        dy + 2,
        Line::from(vec![
            Span::styled(format!("{name}:"), bold(st(if hot { TEXT } else { LIVE }))),
            Span::styled(format!(" {desc}"), st(TEXT)),
        ]),
        w,
    );
    app.hit(pr, Act::Key(KeyCode::Char('p')), false);
    // The settings you can turn, as buttons.
    let r = &it.recipe;
    let mut x = area.x;
    let y = dy + 3;
    let text = |buf: &mut Buffer, x: &mut u16, l: Line<'static>| {
        let lw = l.width() as u16;
        put(buf, *x, y, l, lw);
        *x += lw;
    };
    if r.target.is_audio() && !r.target.is_lossless() {
        let k = r.kbps.unwrap_or(r.target.default_kbps(r.mono));
        text(
            buf,
            &mut x,
            Line::from(vec![Span::styled("bitrate ", faint()), Span::styled(format!("{k} kbps  "), st(TEXT))]),
        );
        put_hints(buf, app, x, y, 30, &[("−", "lower"), ("+", "higher")], false);
        x += 22;
    } else if r.target.has_quality(it.kind.family) {
        let (a, b) = bar(r.quality as f32 / 100.0, 10);
        text(
            buf,
            &mut x,
            Line::from(vec![
                Span::styled("quality ", faint()),
                Span::styled(a, st(OK)),
                Span::styled(b, faint()),
                Span::styled(format!(" {:>3}  ", r.quality), st(TEXT)),
            ]),
        );
        put_hints(buf, app, x, y, 30, &[("−", "lower"), ("+", "higher")], false);
        x += 22;
    }
    let has_place = it.kind.family == Family::Image && r.target != Target::Ico
        || it.kind.family == Family::Video && r.target.is_video();
    if has_place {
        let label = match (it.kind.family, r.keep_metadata) {
            (Family::Image, true) => "metadata kept",
            (Family::Image, false) => "metadata removed",
            (_, true) => "location kept",
            (_, false) => "location removed",
        };
        put_hints(buf, app, x + 2, y, w.saturating_sub(x - area.x + 2), &[("m", label)], false);
    }
    match route::check(it.kind, &it.recipe, &app.engines) {
        Ok(engine) => {
            let to = tilde(&app.planned_path(it));
            put(
                buf,
                area.x,
                dy + 4,
                Line::from(vec![
                    Span::styled("→ ", faint()),
                    Span::styled(to, st(SECONDARY)),
                    Span::styled(format!("  with {engine}"), faint()),
                ]),
                w,
            );
        }
        Err(m) => {
            let mut spans = vec![Span::styled(format!("✗ {}", m.why), bold(st(ERR)))];
            if let Some(i) = m.install {
                spans.push(Span::styled(format!("   $ {i}"), st(WARN)));
            }
            put(buf, area.x, dy + 4, Line::from(spans), w);
        }
    }
}

// -------------------------------------------------------------------- queue

fn status(app: &App, it: &Item) -> (Span<'static>, Vec<Span<'static>>) {
    match &it.state {
        ItemState::Planned | ItemState::Waiting => (Span::styled("◌", faint()), vec![Span::styled("waiting", faint())]),
        ItemState::Running { frac, stage } => {
            let mut v = Vec::new();
            match frac {
                Some(f) => {
                    let (a, b) = bar(*f, 16);
                    v.push(Span::styled(a, st(OK)));
                    v.push(Span::styled(b, faint()));
                    v.push(Span::styled(format!(" {:>3}%", (f * 100.0).round() as u32), st(TEXT)));
                }
                None => v.push(Span::styled("working", meta())),
            }
            if !stage.is_empty() {
                v.push(Span::styled(format!("  {stage}"), meta()));
            }
            (Span::styled(spinner(app), bold(st(LIVE))), v)
        }
        ItemState::Finished(o) => match o {
            Outcome::Done { before, after, note, .. } => {
                let pct = change(it, *before, *after);
                let mut v = vec![Span::styled(format!("{} → {}", bytes(*before), bytes(*after)), st(TEXT))];
                if !pct.is_empty() {
                    v.push(Span::styled(format!("  {pct}"), bold(st(if after < before { OK } else { WARN }))));
                }
                if let Some(n) = note {
                    v.push(Span::styled(format!("  {n}"), st(WARN)));
                }
                (Span::styled("✓", bold(st(OK))), v)
            }
            Outcome::NoGain { .. } => {
                (Span::styled("·", faint()), vec![Span::styled("no gain, so nothing was written", faint())])
            }
            Outcome::Failed { why, .. } => (Span::styled("✗", bold(st(ERR))), vec![Span::styled(why.clone(), st(ERR))]),
            Outcome::Cancelled => (Span::styled("–", faint()), vec![Span::styled("stopped", faint())]),
        },
    }
}

fn draw_queue(buf: &mut Buffer, app: &App, area: Rect) {
    let w = area.width;
    let n = app.items.len();
    let finished = app.items.iter().filter(|i| matches!(i.state, ItemState::Finished(_))).count();
    let running = app.running();
    let elapsed = app
        .run_started
        .map(|s| app.finished_at.map(|f| f.duration_since(s)).unwrap_or_else(|| s.elapsed()).as_secs_f64())
        .unwrap_or(0.0);
    let (done, before, after) = app.totals();
    if running {
        let (a, b) = bar(app.progress(), 24);
        put(
            buf,
            area.x,
            area.y,
            Line::from(vec![
                Span::styled("Converting  ", bold(st(TEXT))),
                Span::styled(a, st(OK)),
                Span::styled(b, faint()),
                Span::styled(format!("  {finished} of {n} done · {}", clock(elapsed)), st(SECONDARY)),
            ]),
            w,
        );
        put(
            buf,
            area.x,
            area.y + 1,
            Line::styled("Your originals are only read. x stops one file, X all.", faint()),
            w,
        );
    } else {
        let failed =
            app.items.iter().filter(|i| matches!(i.state, ItemState::Finished(Outcome::Failed { .. }))).count();
        let mut spans = vec![Span::styled(
            if failed > 0 { format!("Done, {failed} didn't work") } else { "Done".to_string() },
            bold(st(if failed > 0 { WARN } else { OK })),
        )];
        if done > 0 {
            let saved = before.saturating_sub(after);
            spans.push(Span::styled(
                format!(
                    "  ·  {done} file{} · {} → {}{} · {}",
                    if done == 1 { "" } else { "s" },
                    bytes(before),
                    bytes(after),
                    if saved > 0 && app.media_only() {
                        format!(" · {} saved ({:.0}%)", bytes(saved), saved as f64 / before as f64 * 100.0)
                    } else {
                        String::new()
                    },
                    clock(elapsed)
                ),
                st(TEXT),
            ));
        }
        put(buf, area.x, area.y, Line::from(spans), w);
        put(buf, area.x, area.y + 1, Line::styled("Your originals are untouched.", faint()), w);
    }
    let detail = area.height >= 12;
    let list = Rect::new(area.x, area.y + 3, w, area.height.saturating_sub(if detail { 7 } else { 3 }));
    let visible = list.height as usize;
    let offset = offset_for(app.sel, n, visible);
    let rw = w - u16::from(n > visible) * 2;
    let name_w =
        app.items.iter().map(|i| i.name().chars().count()).max().unwrap_or(10).clamp(10, (rw as usize / 3).max(10));
    for (row, (i, it)) in app.items.iter().enumerate().skip(offset).take(visible).enumerate() {
        let y = list.y + row as u16;
        let sel = i == app.sel;
        let r = Rect::new(list.x, y, rw, 1);
        let hot = app.popup.is_none() && app.hovered(r);
        if sel && let Some(c) = selection() {
            fill(buf, r, c);
        }
        let (mark, rest) = status(app, it);
        let mut spans = vec![
            Span::styled(
                if sel {
                    "▌"
                } else if hot {
                    "▏"
                } else {
                    " "
                },
                st(LIVE),
            ),
            mark,
            Span::raw(" "),
            Span::styled(
                format!("{:<name_w$}", cut(&it.name(), name_w)),
                if sel || hot { bold(st(TEXT)) } else { st(TEXT) },
            ),
            Span::styled(format!("  → {:<10}", cut(&target_label(it), 10)), st(SECONDARY)),
            Span::raw("  "),
        ];
        spans.extend(rest);
        let live = running && !matches!(it.state, ItemState::Finished(_));
        put(buf, r.x, y, Line::from(spans), rw.saturating_sub(if live { 3 } else { 0 }));
        app.hit(r, Act::Row(i), false);
        if live && (sel || hot) {
            let x_r = Rect::new(r.right().saturating_sub(2), y, 2, 1);
            put(buf, x_r.x, y, Line::styled("✕", if app.hovered(x_r) { bold(st(ERR)) } else { faint() }), 1);
            app.hit(x_r, Act::Stop(i), false);
        }
    }
    scrollbar(buf, app, Rect::new(list.right() - 1, list.y, 1, list.height), n, offset, visible, List::Queue, false);
    let Some(it) = app.items.get(app.sel).filter(|_| detail) else { return };
    let dy = area.bottom().saturating_sub(3);
    rule(buf, area.x, dy, w, faint());
    let line2 = match &it.state {
        ItemState::Finished(Outcome::Done { output, engine, .. }) => Line::from(vec![
            Span::styled("→ ", faint()),
            Span::styled(tilde(output), bold(st(TEXT))),
            Span::styled(format!("  with {engine}"), faint()),
        ]),
        ItemState::Finished(Outcome::Failed { why, .. }) => Line::styled(cut(why, w as usize), st(ERR)),
        ItemState::Finished(Outcome::NoGain { before, after, .. }) => Line::styled(
            format!(
                "It came out at {} against {} for the original, so remold kept only the original.",
                bytes(*after),
                bytes(*before)
            ),
            st(SECONDARY),
        ),
        _ => Line::from(vec![Span::styled("→ ", faint()), Span::styled(tilde(&app.planned_path(it)), st(SECONDARY))]),
    };
    put(
        buf,
        area.x,
        dy + 1,
        Line::from(vec![
            Span::styled(it.name(), bold(st(TEXT))),
            Span::styled(format!("  {}", it.recipe.describe(it.kind)), st(SECONDARY)),
        ]),
        w,
    );
    put(buf, area.x, dy + 2, line2, w);
}

// ------------------------------------------------------------------- popups

pub(crate) fn card(f: &mut Frame, app: &App, area: Rect, w: u16, h: u16, title: &str) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    let r = Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h);
    Clear.render(r, f.buffer_mut());
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(st(FOCUS_RULE))
        .title(Line::styled(format!(" {title} "), bold(st(TEXT))))
        .render(r, f.buffer_mut());
    app.hit(r, Act::Card, true);
    Rect::new(r.x + 2, r.y + 1, w.saturating_sub(4), h.saturating_sub(2))
}

fn heading(text: &str) -> Line<'static> {
    Line::styled(text.to_string(), bold(st(ACCENT)))
}

fn key_row(k: &str, l: &str) -> Line<'static> {
    Line::from(vec![Span::styled(format!("{k:<14}"), bold(st(LIVE))), Span::styled(l.to_string(), st(TEXT))])
}

fn draw_help(f: &mut Frame, app: &App, area: Rect) {
    let (title, rows): (&str, Vec<(&str, &str)>) = match app.screen {
        Screen::Files => (
            "Files",
            vec![
                ("↑ ↓  enter", "move, open a folder"),
                ("← backspace", "up a folder (or click the path)"),
                ("space", "tick a file"),
                ("a", "tick every file shown"),
                ("/", "find by name, as you type"),
                ("f", "only one kind: images, docs, sheets…"),
                (".  ~", "hidden files, your home folder"),
                ("enter  tab", "next: plan what to make"),
                ("esc", "clear the filter, then the ticks"),
            ],
        ),
        Screen::Plan => (
            "Plan",
            vec![
                ("p", "preset: an outcome, like Web image or Document to PDF"),
                ("t", "format: WebP, MP4, Word, CSV…"),
                ("+ -  ← →", "quality (or bitrate) up and down"),
                ("m", "keep or remove metadata and location"),
                ("o", "results next to the originals, or in a remolded folder"),
                ("x", "drop a file from the plan (the file stays)"),
                ("a  esc", "back to the files, to add more"),
                ("enter", "start"),
            ],
        ),
        Screen::Queue => (
            "Convert",
            vec![
                ("x  X", "stop this one, or all"),
                ("enter", "details, and the engine's own words when it failed"),
                ("o", "open the folder a result is in"),
                ("y", "copy a result's path (works over SSH)"),
                ("r", "put what didn't work back in the plan"),
                ("n", "a new batch"),
            ],
        ),
    };
    let mut lines: Vec<Line<'static>> = vec![heading(title)];
    lines.extend(rows.iter().map(|(k, l)| key_row(k, l)));
    lines.push(Line::default());
    lines.push(heading("Everywhere"));
    for (k, l) in [
        ("?", "this help"),
        (",", "settings"),
        ("d", "doctor: what works on this computer"),
        ("q  ctrl+c", "quit (asks first while converting)"),
        ("paste, drop", "files onto the window add them to the plan"),
    ] {
        lines.push(key_row(k, l));
    }
    lines.push(Line::default());
    lines.push(heading("Mouse"));
    for (k, l) in [
        ("click", "tick a file, pick a row, press any key shown"),
        ("drag", "across files to tick (or untick) many"),
        ("double-click", "open a folder; a plan row's presets"),
        ("click a cell", "a plan row's format or preset"),
        ("right-click", "a plan row's formats"),
        ("scroll", "any list or long box"),
    ] {
        lines.push(key_row(k, l));
    }
    lines.push(Line::default());
    let w = area.width.saturating_sub(6).min(76) as usize;
    for l in wrap(
        "remold never changes or deletes an original. Each result is a new file, checked before it's kept; one that comes out bigger is thrown away.",
        w,
    ) {
        lines.push(Line::styled(l, faint()));
    }
    let h = lines.len() as u16 + 4;
    let inner = card(f, app, area, w as u16 + 5, h, "keys and mouse");
    let buf = f.buffer_mut();
    lines_in(buf, app, inner, lines);
    put_hints(buf, app, inner.x, inner.bottom() - 1, inner.width, &[("esc", "close")], true);
}

/// The settings, as (label, value, what it does).
pub(crate) fn setting_rows(app: &App) -> Vec<(&'static str, String, &'static str)> {
    let jobs = if app.settings.jobs == 0 {
        format!("pick for me ({})", app.settings.jobs())
    } else {
        app.settings.jobs.to_string()
    };
    vec![
        (
            "Results go",
            match app.out {
                Out::Folder => "in a remolded folder".into(),
                Out::Beside => "next to the originals".into(),
                Out::Dir(_) => app.out.words(),
            },
            "where finished files are written",
        ),
        ("Files at once", jobs, "video, PDFs and documents still go one at a time"),
        (
            "Bell when done",
            if app.settings.bell { "on".into() } else { "off".into() },
            "after a batch that took 10 s or more",
        ),
        (
            "Hidden files",
            if app.settings.hidden { "shown".into() } else { "hidden".into() },
            "names that start with a dot",
        ),
        ("First-run setup", "show it again".into(), "the welcome, what works here, and a short tour"),
    ]
}

fn draw_settings(f: &mut Frame, app: &App, area: Rect, sel: usize) {
    let rows = setting_rows(app);
    let h = rows.len() as u16 * 2 + 4;
    let inner = card(f, app, area, 72, h, "settings");
    let buf = f.buffer_mut();
    for (i, (label, value, about)) in rows.iter().enumerate() {
        let y = inner.y + i as u16 * 2;
        if y + 1 >= inner.bottom() {
            break;
        }
        let r = Rect::new(inner.x, y, inner.width, 2);
        let on = i == sel;
        let hot = app.hovered(r);
        if on && let Some(c) = selection() {
            fill(buf, r, c);
        }
        let arrows = if i == 4 { "  ↵" } else { "  ‹ ›" };
        put(
            buf,
            r.x,
            y,
            Line::from(vec![
                Span::styled(
                    if on {
                        "▌ "
                    } else if hot {
                        "▏ "
                    } else {
                        "  "
                    },
                    st(LIVE),
                ),
                Span::styled(format!("{label:<18}"), if on || hot { bold(st(TEXT)) } else { st(TEXT) }),
                Span::styled(value.clone(), bold(st(LIVE))),
                Span::styled(if on { arrows } else { "" }, faint()),
            ]),
            r.width,
        );
        put(
            buf,
            r.x,
            y + 1,
            Line::from(vec![
                Span::styled(if on { "▌ " } else { "  " }, st(LIVE)),
                Span::styled(format!("{:18}{about}", ""), faint()),
            ]),
            r.width,
        );
        app.hit(r, Act::Pick(i), true);
    }
    put_hints(
        buf,
        app,
        inner.x,
        inner.bottom() - 1,
        inner.width,
        &[("enter", "change"), ("↑ ↓", "choose"), ("esc", "close")],
        true,
    );
}

pub(crate) fn doctor_lines(app: &App, w: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let indent = 17;
    let wide = w >= 84;
    for r in app.engines.report() {
        let (mark, style) = if r.ok {
            ("✓", bold(st(OK)))
        } else if r.family == "Extras" {
            ("–", faint())
        } else {
            ("✗", bold(st(ERR)))
        };
        let engine = if r.engine.is_empty() { String::new() } else { format!("{} {}", r.engine, r.version) };
        let mut first = vec![
            Span::styled(format!("{mark} "), style),
            Span::styled(format!("{:<15}", r.family), bold(st(TEXT))),
            Span::styled(format!("{:<22}", cut(&engine, 21)), st(SECONDARY)),
        ];
        if wide {
            first.push(Span::styled(cut(&r.note, w.saturating_sub(39)), faint()));
        }
        lines.push(Line::from(first));
        if !wide {
            for l in wrap(&r.note, w.saturating_sub(indent)) {
                lines.push(Line::from(vec![Span::raw(" ".repeat(indent)), Span::styled(l, faint())]));
            }
        }
        // What it can do, wrapped to the width.
        let mut row = vec![Span::raw(" ".repeat(indent))];
        let mut used = indent;
        for c in &r.caps {
            let text = format!("{} {}  ", if c.ok { "✓" } else { "✗" }, c.what);
            let n = text.chars().count();
            if used + n > w && used > indent {
                lines.push(Line::from(std::mem::replace(&mut row, vec![Span::raw(" ".repeat(indent))])));
                used = indent;
            }
            row.push(Span::styled(text, if c.ok { st(SECONDARY) } else { faint() }));
            used += n;
        }
        lines.push(Line::from(row));
        if let Some(i) = r.install {
            for (k, part) in wrap(&format!("$ {i}"), w.saturating_sub(indent)).into_iter().enumerate() {
                let part = if k == 0 { part } else { format!("  {part}") };
                lines.push(Line::from(vec![Span::raw(" ".repeat(indent)), Span::styled(part, st(WARN))]));
            }
        }
    }
    lines
}

fn draw_doctor(f: &mut Frame, app: &App, area: Rect) {
    let w = area.width.saturating_sub(6).min(86) as usize;
    let mut lines = doctor_lines(app, w);
    lines.push(Line::default());
    let ready = Family::ALL.iter().filter(|f| app.engines.ready(**f)).count();
    lines.push(Line::styled(format!("{ready} of 7 kinds of file convert on this computer."), st(TEXT)));
    for l in wrap(
        if app.engines.install_all().is_some() {
            "i installs what's missing, once you say yes. y copies the line instead; r checks again."
        } else {
            "remold never installs anything without asking. Install in another terminal, then press r."
        },
        w,
    ) {
        lines.push(Line::styled(l, faint()));
    }
    if let Some(p) = &app.preset_warn {
        for l in wrap(&format!("Your presets file has a problem: {p}"), w) {
            lines.push(Line::styled(l, st(WARN)));
        }
    }
    let h = lines.len() as u16 + 4;
    let inner = card(f, app, area, w as u16 + 5, h, "doctor · what works on this computer");
    let buf = f.buffer_mut();
    lines_in(buf, app, inner, lines);
    let mut pairs = vec![("r", "check again")];
    if app.engines.install_all().is_some() {
        pairs.push(("i", "install"));
        pairs.push(("y", "copy line"));
    }
    pairs.push(("esc", "close"));
    put_hints(buf, app, inner.x, inner.bottom() - 1, inner.width, &pairs, true);
}

fn draw_quit(f: &mut Frame, app: &App, area: Rect) {
    let n = app.items.iter().filter(|i| !matches!(i.state, ItemState::Finished(_))).count();
    let inner = card(f, app, area, 64, 7, "quit?");
    let buf = f.buffer_mut();
    put(
        buf,
        inner.x,
        inner.y,
        Line::styled(format!("{n} still converting. Stop them and quit?"), bold(st(TEXT))),
        inner.width,
    );
    put(
        buf,
        inner.x,
        inner.y + 1,
        Line::styled("Unfinished files are removed; originals are untouched.", st(SECONDARY)),
        inner.width,
    );
    put_hints(buf, app, inner.x, inner.bottom() - 1, inner.width, &[("y", "stop and quit"), ("n", "keep going")], true);
}

/// Run the install line for you? The exact command, and what happens next.
fn draw_install(f: &mut Frame, app: &App, area: Rect, cmd: &str) {
    let w = area.width.saturating_sub(8).min(84);
    let text = w.saturating_sub(5) as usize;
    let mut lines: Vec<Line<'static>> =
        vec![Line::styled("remold will run this in your terminal:", bold(st(TEXT))), Line::default()];
    for l in wrap(&format!("$ {cmd}"), text) {
        lines.push(Line::styled(l, bold(st(WARN))));
    }
    lines.push(Line::default());
    for l in wrap(
        "Your package manager may ask for your password or to agree to its terms; that's between you and it. remold comes back when it's done and checks again.",
        text,
    ) {
        lines.push(Line::styled(l, st(SECONDARY)));
    }
    let h = lines.len() as u16 + 4;
    let inner = card(f, app, area, w, h, "install what's missing?");
    let buf = f.buffer_mut();
    for (i, l) in lines.into_iter().enumerate() {
        put(buf, inner.x, inner.y + i as u16, l, inner.width);
    }
    put_hints(buf, app, inner.x, inner.bottom() - 1, inner.width, &[("enter", "install"), ("esc", "not now")], true);
}

fn draw_log(f: &mut Frame, app: &App, area: Rect, i: usize) {
    let Some(it) = app.items.get(i) else { return };
    let w = area.width.saturating_sub(6).min(100) as usize;
    let label = |s: &str| Span::styled(format!("{s:<6}"), faint());
    let mut lines: Vec<Line<'static>> = vec![
        Line::from(vec![label("from"), Span::styled(tilde(&it.path), st(TEXT))]),
        Line::from(vec![label("make"), Span::styled(cut(&it.recipe.describe(it.kind), w.saturating_sub(6)), st(TEXT))]),
    ];
    if let Some(e) = &it.engine {
        lines.push(Line::from(vec![label("with"), Span::styled(e.clone(), st(TEXT))]));
    }
    match &it.state {
        ItemState::Finished(Outcome::Done { output, before, after, note, .. }) => {
            lines.push(Line::from(vec![label("to"), Span::styled(tilde(output), bold(st(OK)))]));
            lines.push(Line::from(vec![
                label("size"),
                Span::styled(
                    format!("{} → {}  {}", bytes(*before), bytes(*after), change(it, *before, *after)),
                    st(TEXT),
                ),
            ]));
            if let Some(n) = note {
                lines.push(Line::from(vec![label("note"), Span::styled(n.clone(), st(WARN))]));
            }
        }
        ItemState::Finished(Outcome::Failed { why, log }) => {
            lines.push(Line::default());
            for l in wrap(why, w) {
                lines.push(Line::styled(l, bold(st(ERR))));
            }
            if !log.is_empty() {
                lines.push(Line::default());
                lines.push(Line::styled("what the engine said:", faint()));
                for l in log {
                    lines.push(Line::styled(cut(l, w), st(SECONDARY)));
                }
            }
        }
        ItemState::Finished(Outcome::NoGain { before, after, .. }) => {
            lines.push(Line::styled(
                format!("It came out at {}, the original is {}: nothing was written.", bytes(*after), bytes(*before)),
                st(SECONDARY),
            ));
        }
        ItemState::Finished(Outcome::Cancelled) => {
            lines.push(Line::styled("Stopped before it finished.", st(SECONDARY)))
        }
        ItemState::Running { stage, .. } => lines.push(Line::styled(format!("Working: {stage}"), meta())),
        _ => lines.push(Line::styled("Waiting its turn.", faint())),
    }
    let h = lines.len() as u16 + 4;
    let inner = card(f, app, area, w as u16 + 5, h, &it.name());
    let buf = f.buffer_mut();
    lines_in(buf, app, inner, lines);
    let done = matches!(it.state, ItemState::Finished(Outcome::Done { .. }));
    let pairs: &[(&str, &str)] =
        if done { &[("y", "copy path"), ("o", "open folder"), ("esc", "close")] } else { &[("esc", "close")] };
    put_hints(buf, app, inner.x, inner.bottom() - 1, inner.width, pairs, true);
}

fn draw_picker(f: &mut Frame, app: &App, area: Rect) {
    let Some(Popup::Picker(pk)) = &app.popup else { return };
    let Some(it) = app.items.get(app.sel) else { return };
    let fam = it.kind.family;
    let same = app.items.iter().filter(|i| i.kind.family == fam && i.state == ItemState::Planned).count();
    let title = match pk.kind {
        PickKind::Preset => format!("preset for {}", cut(&it.name(), 30)),
        PickKind::Format => format!("format for {}", cut(&it.name(), 30)),
    };
    let label_w = pk.items.iter().map(|p| p.label.chars().count()).max().unwrap_or(10) + 2;
    let h = pk.items.len() as u16 + 4;
    let inner = card(f, app, area, 84, h, &title);
    let buf = f.buffer_mut();
    let visible = inner.height.saturating_sub(2) as usize;
    let offset = offset_for(pk.sel, pk.items.len(), visible);
    let rw = inner.width - u16::from(pk.items.len() > visible) * 2;
    for (row, (i, p)) in pk.items.iter().enumerate().skip(offset).take(visible).enumerate() {
        let y = inner.y + row as u16;
        let r = Rect::new(inner.x, y, rw, 1);
        let sel = i == pk.sel;
        let hot = app.hovered(r);
        if sel {
            if let Some(c) = selection() {
                fill(buf, r, c);
            }
        } else if hot {
            put(buf, r.x.saturating_sub(1), y, Line::styled("▏", st(LIVE)), 1);
        }
        let dot = if p.current { "●" } else { "○" };
        let est = match (&p.missing, &p.recipe) {
            (None, Some(r)) => est_text(it, r),
            _ => String::new(),
        };
        let est = if est == "—" { String::new() } else { est };
        let ew = est.chars().count();
        let about_w = (rw as usize).saturating_sub(2 + label_w + ew + 2);
        let about = match &p.missing {
            Some(m) => Span::styled(format!("{:<about_w$}", cut(&format!("can't here: {m}"), about_w)), st(WARN)),
            None => Span::styled(format!("{:<about_w$}", cut(&p.about, about_w)), st(SECONDARY)),
        };
        put(
            buf,
            r.x,
            y,
            Line::from(vec![
                Span::styled(format!("{dot} "), if p.current { bold(st(OK)) } else { faint() }),
                Span::styled(
                    format!("{:<label_w$}", p.label),
                    if p.missing.is_some() { faint() } else { bold(st(if hot && !sel { LIVE } else { TEXT })) },
                ),
                about,
                Span::styled(format!("  {est}"), faint()),
            ]),
            rw,
        );
        app.hit(r, Act::Pick(i), true);
    }
    scrollbar(
        buf,
        app,
        Rect::new(inner.right() - 1, inner.y, 1, visible as u16),
        pk.items.len(),
        offset,
        visible,
        List::Popup,
        true,
    );
    let all = format!("all {same} {}", fam.plural());
    let pairs: Vec<(&str, &str)> = if same > 1 {
        vec![("enter", "this file"), ("a", &all), ("esc", "close")]
    } else {
        vec![("enter", "use it"), ("esc", "close")]
    };
    put_hints(buf, app, inner.x, inner.bottom() - 1, inner.width, &pairs, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{folder, press, screen, test_app};
    use crate::app::{ItemState, Popup};
    use crate::job::Outcome;
    use std::path::PathBuf;

    #[test]
    fn every_screen_draws_at_any_size() {
        let d = folder();
        let mut app = test_app(d.path());
        app.add_files(&[d.path().join("IMG_2041.jpg"), d.path().join("contract.pdf")]);
        for (w, h) in [(50, 12), (64, 22), (80, 24), (140, 45), (30, 8)] {
            for s in [Screen::Files, Screen::Plan, Screen::Queue] {
                app.screen = s;
                for p in [
                    None,
                    Some(Popup::Help),
                    Some(Popup::Doctor),
                    Some(Popup::Quit),
                    Some(Popup::Log(0)),
                    Some(Popup::Settings(2)),
                ] {
                    app.popup = p;
                    screen(&app, w, h);
                }
                app.popup = None;
                if s == Screen::Plan {
                    press(&mut app, crossterm::event::KeyCode::Char('p'));
                    screen(&app, w, h);
                    app.popup = None;
                }
            }
        }
        let s = screen(&app, 30, 8);
        assert!(s.contains("remold needs a bigger window"), "{s}");
    }

    #[test]
    fn a_missing_engine_shows_the_line_that_adds_it() {
        let d = folder();
        let mut app = test_app(d.path());
        let mut e = (*app.engines).clone();
        e.gs = None;
        app.engines = std::sync::Arc::new(e);
        app.add_files(&[d.path().join("contract.pdf")]);
        app.screen = Screen::Plan;
        let s = screen(&app, 110, 26);
        assert!(s.contains("PDFs need Ghostscript"), "{s}");
        assert!(s.contains("apt install ghostscript"), "{s}");
        assert!(s.contains("can't"), "{s}");
    }

    #[test]
    fn results_show_sizes_and_what_was_kept() {
        let d = folder();
        let mut app = test_app(d.path());
        app.add_files(&[d.path().join("IMG_2041.jpg"), d.path().join("IMG_2042.jpg"), d.path().join("contract.pdf")]);
        app.screen = Screen::Queue;
        app.items[0].state = ItemState::Finished(Outcome::Done {
            output: PathBuf::from("/x/IMG_2041.webp"),
            before: 3_100_000,
            after: 612_000,
            engine: "vips".into(),
            note: None,
        });
        app.items[1].state =
            ItemState::Finished(Outcome::NoGain { before: 100_000, after: 120_000, engine: "vips".into() });
        app.items[2].state = ItemState::Finished(Outcome::Failed { why: "gs: broken file".into(), log: vec![] });
        let s = screen(&app, 110, 26);
        assert!(s.contains("3.1 MB → 612 KB") && s.contains("−80%"), "{s}");
        assert!(s.contains("no gain, so nothing was written"), "{s}");
        assert!(s.contains("Done, 1 didn't work"), "{s}");
        assert!(s.contains("2.5 MB saved (80%)"), "{s}");
        assert!(s.contains("/x/IMG_2041.webp"), "{s}");
        assert!(s.contains("Your originals are untouched."), "{s}");
    }
}
