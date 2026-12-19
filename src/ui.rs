//! Drawing. Nothing here changes state.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Widget};

use crossterm::event::KeyCode;

use crate::app::{Act, App, Item, ItemState, PickKind, Popup, Screen};
use crate::info::clock;
use crate::job::Outcome;
use crate::kind::Family;
use crate::preset::{Estimate, Target, bytes, estimate};
use crate::route;
use crate::settings::tilde;
use crate::theme::*;

const MIN_W: u16 = 50;
const MIN_H: u16 = 12;

pub(crate) const SPIN: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Draw `line` at (x, y), cut to `w` columns.
pub(crate) fn put(buf: &mut Buffer, x: u16, y: u16, line: Line, w: u16) {
    let a = buf.area;
    if w > 0 && y >= a.y && y < a.bottom() && x >= a.x && x < a.right() {
        buf.set_line(x, y, &line, w.min(a.right() - x));
    }
}

/// A popup's lines, stopping above its hint row.
fn lines_in(buf: &mut Buffer, inner: Rect, lines: Vec<Line<'static>>) {
    let room = inner.height.saturating_sub(2);
    for (i, l) in lines.into_iter().take(room as usize).enumerate() {
        put(buf, inner.x, inner.y + i as u16, l, inner.width);
    }
}

/// Draw `line` centred in `area` on row `y`.
pub(crate) fn centre(buf: &mut Buffer, area: Rect, y: u16, line: Line) {
    let w = (line.width() as u16).min(area.width);
    put(buf, area.x + (area.width - w) / 2, y, line, w);
}

/// A rule across `w` columns.
pub(crate) fn rule(buf: &mut Buffer, x: u16, y: u16, w: u16, style: ratatui::style::Style) {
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

/// Key hints drawn as keycaps: ` p ` preset.
pub(crate) fn hints(pairs: &[(&str, &str)]) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, (k, l)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::styled(format!(" {k} "), keycap()));
        spans.push(Span::styled(format!(" {l}"), st(SECONDARY)));
    }
    Line::from(spans)
}

fn fitting(pairs: &[(&str, &str)], w: u16) -> usize {
    let mut n = pairs.len();
    while n > 0 && hints(&pairs[..n]).width() as u16 > w {
        n -= 1;
    }
    n
}

/// The key a hint stands for, so clicking the hint presses it.
fn key_of(label: &str) -> Option<KeyCode> {
    match label {
        "enter" => Some(KeyCode::Enter),
        "esc" => Some(KeyCode::Esc),
        "tab" => Some(KeyCode::Tab),
        "space" => Some(KeyCode::Char(' ')),
        "←" => Some(KeyCode::Left),
        "+ -" => Some(KeyCode::Char('+')),
        k if k.chars().count() == 1 => k.chars().next().map(KeyCode::Char),
        _ => None,
    }
}

/// Draw the hints that fit, each one a button for the mouse.
pub(crate) fn put_hints(buf: &mut Buffer, app: &App, x: u16, y: u16, w: u16, pairs: &[(&str, &str)], popup: bool) {
    let n = fitting(pairs, w);
    put(buf, x, y, hints(&pairs[..n]), w);
    let mut at = x;
    for (i, (k, l)) in pairs[..n].iter().enumerate() {
        if i > 0 {
            at += 2;
        }
        let width = (k.chars().count() + 3 + l.chars().count()) as u16;
        if let Some(code) = key_of(k) {
            app.hit(Rect::new(at, y, width, 1), Act::Key(code), popup);
        }
        at += width;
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

/// Keep the end of a long name, where the extension is: `…_2041.heic`.
fn cut_left(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n <= w || w == 0 { cut(s, w) } else { "…".to_string() + &s.chars().skip(n - w + 1).collect::<String>() }
}

/// A bar of `w` cells, `frac` filled.
pub(crate) fn bar(frac: f32, w: usize) -> (String, String) {
    let filled = ((frac.clamp(0.0, 1.0) * w as f32).round() as usize).min(w);
    ("▰".repeat(filled), "▱".repeat(w - filled))
}

/// `−73%` / `+4%`.
fn change(before: u64, after: u64) -> String {
    crate::cli::change(before, after)
}

fn spinner(app: &App) -> &'static str {
    SPIN[app.frame() % SPIN.len()]
}

// --------------------------------------------------------------------- draw

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    if area.width < MIN_W || area.height < MIN_H {
        let buf = f.buffer_mut();
        let msg = format!("remold needs at least {MIN_W}×{MIN_H}");
        centre(buf, area, area.y + area.height / 2, Line::styled(msg, st(SECONDARY)));
        return;
    }
    if let Some(s) = &app.setup {
        crate::onboarding::draw(f, app, s);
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
        Some(Popup::Doctor) => draw_doctor(f, app, area),
        Some(Popup::Quit) => draw_quit(f, app, area),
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

fn draw_header(buf: &mut Buffer, app: &App, area: Rect) {
    put(buf, area.x, area.y, brand(), 12);
    let steps = [(Screen::Files, "files"), (Screen::Plan, "plan"), (Screen::Queue, "convert")];
    let at = steps.iter().position(|(s, _)| *s == app.screen).unwrap_or(0);
    let mut spans = Vec::new();
    for (i, (_, name)) in steps.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ── ", faint()));
        }
        let mark = ["①", "②", "③"][i];
        let style = if i == at {
            bold(st(LIVE))
        } else if i < at {
            st(SECONDARY)
        } else {
            faint()
        };
        spans.push(Span::styled(format!("{mark} {name}"), style));
    }
    let s = Line::from(spans);
    let sw = s.width() as u16;
    if sw + 14 <= area.width {
        put(buf, area.right() - sw - 1, area.y, s, sw);
    }
    rule(buf, area.x, area.y + 1, area.width, faint());
}

fn draw_footer(buf: &mut Buffer, app: &App, area: Rect) {
    let y = area.bottom() - 1;
    let x = area.x + 1;
    let w = area.width - 2;
    if let Some((note, _)) = &app.note {
        put(buf, x, y, Line::styled(cut(note, w as usize), bold(st(LIVE))), w);
        return;
    }
    let running = app.running();
    let pairs: Vec<(&str, &str)> = match app.screen {
        Screen::Files => vec![
            ("space", "pick"),
            ("a", "all here"),
            ("enter", "next"),
            ("←", "up"),
            ("d", "doctor"),
            ("?", "help"),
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
        Screen::Queue => {
            vec![("n", "new batch"), ("r", "try again"), ("enter", "details"), ("d", "doctor"), ("q", "quit")]
        }
    };
    put_hints(buf, app, x, y, w, &pairs, false);
}

// -------------------------------------------------------------------- files

fn kind_word(f: Family) -> &'static str {
    f.word()
}

fn draw_files(buf: &mut Buffer, app: &App, area: Rect) {
    let b = &app.browser;
    let w = area.width;
    let path = tilde(&b.dir);
    let picked_size: u64 = app
        .picked
        .iter()
        .map(|p| app.infos.get(p).map(|i| i.size).unwrap_or_else(|| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)))
        .sum();
    let right = match app.picked.len() {
        0 if app.items.is_empty() => Span::styled("pick files to convert", faint()),
        0 => Span::styled(format!("{} in the plan · tab to see it", app.items.len()), st(SECONDARY)),
        n => Span::styled(format!("{n} picked · {}", bytes(picked_size)), bold(st(LIVE))),
    };
    let rw = right.width() as u16;
    put(buf, area.x, area.y, Line::styled(cut_left(&path, (w.saturating_sub(rw + 2)) as usize), bold(st(TEXT))), w);
    put(buf, area.right() - rw, area.y, Line::from(right), rw);

    let list = Rect::new(area.x, area.y + 2, w, area.height.saturating_sub(5));
    if let Some(e) = &b.error {
        put(buf, list.x, list.y, Line::styled(e.clone(), st(ERR)), w);
    }
    let visible = list.height as usize;
    let offset = b.sel.saturating_sub(visible.saturating_sub(1));
    let size_w = 9;
    let kind_w = 7;
    let name_w = (w as usize).saturating_sub(4 + 4 + 2 + kind_w + size_w + 2);
    for (row, (i, e)) in b.entries.iter().enumerate().skip(offset).take(visible).enumerate() {
        let y = list.y + row as u16;
        let sel = i == b.sel;
        let r = Rect::new(list.x, y, w, 1);
        if sel {
            for x in r.x..r.right() {
                buf[(x, y)].set_bg(ROW_SEL);
            }
        }
        let picked = app.picked.contains(&e.path);
        let bar_span = Span::styled(if sel { "▌" } else { " " }, st(LIVE));
        let line = if e.is_dir {
            let (mark, name) =
                if e.name == ".." { ("↰", "..  up a folder".to_string()) } else { ("▸", format!("{}/", e.name)) };
            Line::from(vec![
                bar_span,
                Span::raw("    "),
                Span::styled(format!("{mark} "), st(SECONDARY)),
                Span::styled(format!("{:<name_w$}", cut(&name, name_w)), if sel { bold(st(TEXT)) } else { st(TEXT) }),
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
                Span::styled(
                    format!("{:<name_w$}", cut(&e.name, name_w)),
                    if picked || sel { bold(st(TEXT)) } else { st(TEXT) },
                ),
                Span::styled(format!("  {:<kind_w$}", kind_word(fam)), st(SECONDARY)),
                Span::styled(format!("{:>size_w$}", bytes(e.size)), st(SECONDARY)),
            ])
        };
        put(buf, r.x, y, line, w);
        app.hit(r, Act::Row(i), false);
    }
    let files = b.files().count();
    if files == 0 && b.error.is_none() {
        let y = list.y + b.entries.len().min(visible) as u16 + 1;
        if y < list.bottom() {
            let msg = if b.others > 0 {
                format!("No images, video, audio or PDFs here ({} other files). ← goes up a folder.", b.others)
            } else {
                "No images, video, audio or PDFs here. ← goes up a folder.".into()
            };
            put(buf, list.x + 2, y, Line::styled(msg, faint()), w.saturating_sub(2));
        }
    }
    // The highlighted file, in detail.
    let dy = area.bottom().saturating_sub(2);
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
            spans.push(Span::styled("  can't convert here yet: d", st(WARN)));
        }
        put(buf, area.x, dy, Line::from(spans), w);
    } else if b.others > 0 {
        let s = format!(
            "{} other file{} here aren't images, video, audio or PDFs",
            b.others,
            if b.others == 1 { "" } else { "s" }
        );
        put(buf, area.x, dy, Line::styled(s, faint()), w);
    }
}

// --------------------------------------------------------------------- plan

fn target_label(it: &Item) -> String {
    let r = &it.recipe;
    if it.kind.family == Family::Pdf && matches!(r.target, Target::Png | Target::Jpg) {
        return format!("{} pages", r.target.ext());
    }
    match (r.target.is_video(), r.max_px) {
        (true, Some(px)) => format!("{} {px}p", r.target.short()),
        _ => r.target.short().into(),
    }
}

fn est_label(it: &Item) -> String {
    let Some(info) = &it.info else { return "…".into() };
    match estimate(it.kind, info, &it.recipe) {
        Estimate::About(n) => format!("~{}", bytes(n)),
        Estimate::AtMost(n) => format!("≤ {}", bytes(n)),
        Estimate::Unknown => "—".into(),
    }
}

fn draw_plan(buf: &mut Buffer, app: &App, area: Rect) {
    let w = area.width;
    let n = app.items.len();
    let total: u64 = app.items.iter().map(Item::size).sum();
    let head = format!("{n} file{} · {}", if n == 1 { "" } else { "s" }, bytes(total));
    put(buf, area.x, area.y, Line::styled(head, bold(st(TEXT))), w);
    let where_ = format!("results go {}", app.out.words());
    let ww = (where_.chars().count() as u16).min(w / 2);
    put(buf, area.right() - ww, area.y, Line::styled(cut(&where_, ww as usize), faint()), ww);

    let (type_w, size_w, target_w, preset_w, est_w) = (6usize, 8usize, 12usize, 20usize, 9usize);
    // Everything on a row but the file name.
    let fixed = 3 + 1 + type_w + 1 + size_w + 5 + target_w + 1 + preset_w + 1 + est_w;
    let wide = w as usize >= fixed + 16;
    let preset_w = if wide { preset_w } else { 0 };
    let file_w = (w as usize).saturating_sub(fixed - if wide { 0 } else { 21 }).max(8);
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
    put(buf, area.x, area.y + 2, Line::styled(header, faint()), w);
    // The detail panel goes when the terminal is short.
    let detail = area.height >= 12;
    let list = Rect::new(area.x, area.y + 3, w, area.height.saturating_sub(if detail { 9 } else { 3 }));
    let visible = list.height as usize;
    let offset = app.sel.saturating_sub(visible.saturating_sub(1));
    for (row, (i, it)) in app.items.iter().enumerate().skip(offset).take(visible).enumerate() {
        let y = list.y + row as u16;
        let sel = i == app.sel;
        let r = Rect::new(list.x, y, w, 1);
        if sel {
            for x in r.x..r.right() {
                buf[(x, y)].set_bg(ROW_SEL);
            }
        }
        let ok = route::check(it.kind, &it.recipe, &app.engines, &it.path).is_ok();
        let (mark, colour) = family(it.kind.family);
        let mut spans = vec![
            Span::styled(if sel { "▌" } else { " " }, st(LIVE)),
            Span::styled(format!("{mark} "), st(colour)),
            Span::styled(format!("{:<file_w$}", cut(&it.name(), file_w)), if sel { bold(st(TEXT)) } else { st(TEXT) }),
            Span::styled(format!(" {:<type_w$}", it.kind.family.word()), st(SECONDARY)),
            Span::styled(
                format!(" {:>size_w$}", if it.info.is_some() { bytes(it.size()) } else { "…".into() }),
                st(SECONDARY),
            ),
            Span::styled("  →  ", faint()),
            Span::styled(
                format!("{:<target_w$}", cut(&target_label(it), target_w)),
                bold(st(if ok { TEXT } else { ERR })),
            ),
        ];
        if wide {
            spans.push(Span::styled(format!(" {:<preset_w$}", cut(&it.recipe.preset_name, preset_w)), st(SECONDARY)));
        }
        let est = if ok { est_label(it) } else { "can't".into() };
        spans.push(Span::styled(format!(" {:>est_w$}", est), if ok { st(SECONDARY) } else { st(ERR) }));
        put(buf, r.x, y, Line::from(spans), w);
        app.hit(r, Act::Row(i), false);
    }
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
    put(
        buf,
        area.x,
        dy + 2,
        Line::from(vec![Span::styled(format!("{name}: "), bold(st(LIVE))), Span::styled(desc, st(TEXT))]),
        w,
    );
    match route::check(it.kind, &it.recipe, &app.engines, &it.path) {
        Ok(engine) => {
            let to = tilde(&app.planned_path(it));
            put(
                buf,
                area.x,
                dy + 3,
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
            put(buf, area.x, dy + 3, Line::from(spans), w);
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
                let pct = change(*before, *after);
                let mut v = vec![
                    Span::styled(format!("{} → {}", bytes(*before), bytes(*after)), st(TEXT)),
                    Span::styled(format!("  {pct}"), bold(st(if after < before { OK } else { WARN }))),
                ];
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
        // Each running job counts for what it's done so far.
        let part: f32 = app
            .items
            .iter()
            .map(|i| match &i.state {
                ItemState::Finished(_) => 1.0,
                ItemState::Running { frac: Some(f), .. } => *f,
                _ => 0.0,
            })
            .sum();
        let (a, b) = bar(part / n.max(1) as f32, 24);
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
                    if saved > 0 {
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
    let list = Rect::new(area.x, area.y + 3, w, area.height.saturating_sub(if detail { 8 } else { 3 }));
    let name_w =
        app.items.iter().map(|i| i.name().chars().count()).max().unwrap_or(10).clamp(10, (w as usize / 3).max(10));
    let visible = list.height as usize;
    let offset = app.sel.saturating_sub(visible.saturating_sub(1));
    for (row, (i, it)) in app.items.iter().enumerate().skip(offset).take(visible).enumerate() {
        let y = list.y + row as u16;
        let sel = i == app.sel;
        let r = Rect::new(list.x, y, w, 1);
        if sel {
            for x in r.x..r.right() {
                buf[(x, y)].set_bg(ROW_SEL);
            }
        }
        let (mark, rest) = status(app, it);
        let mut spans = vec![
            Span::styled(if sel { "▌" } else { " " }, st(LIVE)),
            mark,
            Span::raw(" "),
            Span::styled(format!("{:<name_w$}", cut(&it.name(), name_w)), if sel { bold(st(TEXT)) } else { st(TEXT) }),
            Span::styled(format!("  → {:<10}", cut(&target_label(it), 10)), st(SECONDARY)),
            Span::raw("  "),
        ];
        spans.extend(rest);
        put(buf, r.x, y, Line::from(spans), w);
        app.hit(r, Act::Row(i), false);
    }
    let Some(it) = app.items.get(app.sel).filter(|_| detail) else { return };
    let dy = area.bottom().saturating_sub(4);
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

fn draw_help(f: &mut Frame, app: &App, area: Rect) {
    let rows: Vec<(&str, &str)> = match app.screen {
        Screen::Files => vec![
            ("↑ ↓  enter", "move, open a folder"),
            ("← backspace", "up a folder"),
            ("space", "pick a file (click works too)"),
            ("a", "pick every file in this folder"),
            ("enter  tab", "next: plan what to make"),
            ("paste", "drop files onto the terminal to add them"),
        ],
        Screen::Plan => vec![
            ("p", "preset: an outcome, like Web image or Fit under 25 MB"),
            ("t", "format: WebP, MP4, Opus…"),
            ("+ -", "quality (or bitrate) up and down"),
            ("m", "keep or remove a photo's metadata"),
            ("o", "results next to the originals, or in a remolded folder"),
            ("x", "drop a file from the plan"),
            ("enter", "start"),
        ],
        Screen::Queue => vec![
            ("x  X", "stop this one, or all"),
            ("enter", "details, and the engine's own words when it failed"),
            ("r", "put what didn't work back in the plan"),
            ("n", "a new batch"),
        ],
    };
    let mut lines: Vec<Line<'static>> = rows
        .iter()
        .map(|(k, l)| {
            Line::from(vec![Span::styled(format!("{k:<13}"), bold(st(LIVE))), Span::styled(l.to_string(), st(TEXT))])
        })
        .collect();
    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::styled(format!("{:<13}", "d  ?  q"), bold(st(LIVE))),
        Span::styled("doctor, this help, quit", st(TEXT)),
    ]));
    lines.push(Line::default());
    let w = area.width.saturating_sub(6).min(74) as usize;
    for l in wrap(
        "remold never changes or deletes an original. Each result is a new file, checked before it's kept; one that comes out bigger is thrown away.",
        w,
    ) {
        lines.push(Line::styled(l, faint()));
    }
    let h = lines.len() as u16 + 4;
    let inner = card(f, app, area, w as u16 + 4, h, "keys");
    let buf = f.buffer_mut();
    lines_in(buf, inner, lines);
    put_hints(buf, app, inner.x, inner.bottom() - 1, inner.width, &[("esc", "close")], true);
}

pub(crate) fn doctor_lines(app: &App, w: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let indent = 16;
    let wide = w >= 82;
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
            Span::styled(format!("{:<14}", r.family), bold(st(TEXT))),
            Span::styled(format!("{:<21}", cut(&engine, 20)), st(SECONDARY)),
        ];
        if wide {
            first.push(Span::styled(cut(&r.note, w.saturating_sub(37)), faint()));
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
            lines.push(Line::from(vec![Span::raw(" ".repeat(indent)), Span::styled(format!("$ {i}"), st(WARN))]));
        }
    }
    lines
}

fn draw_doctor(f: &mut Frame, app: &App, area: Rect) {
    let w = area.width.saturating_sub(6).min(84) as usize;
    let mut lines = doctor_lines(app, w);
    lines.push(Line::default());
    for l in wrap("remold never installs anything. Install in another terminal, then press r.", w) {
        lines.push(Line::styled(l, faint()));
    }
    if let Some(p) = &app.preset_warn {
        for l in wrap(&format!("Your presets file has a problem: {p}"), w) {
            lines.push(Line::styled(l, st(WARN)));
        }
    }
    let h = lines.len() as u16 + 4;
    let inner = card(f, app, area, w as u16 + 4, h, "doctor · what works on this computer");
    let buf = f.buffer_mut();
    lines_in(buf, inner, lines);
    put_hints(buf, app, inner.x, inner.bottom() - 1, inner.width, &[("r", "check again"), ("esc", "close")], true);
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

fn draw_log(f: &mut Frame, app: &App, area: Rect, i: usize) {
    let Some(it) = app.items.get(i) else { return };
    let w = area.width.saturating_sub(6).min(100) as usize;
    let mut lines: Vec<Line<'static>> = vec![
        Line::from(vec![Span::styled("from  ", faint()), Span::styled(tilde(&it.path), st(TEXT))]),
        Line::from(vec![
            Span::styled("make  ", faint()),
            Span::styled(cut(&it.recipe.describe(it.kind), w.saturating_sub(6)), st(TEXT)),
        ]),
    ];
    if let Some(e) = &it.engine {
        lines.push(Line::from(vec![Span::styled("with  ", faint()), Span::styled(e.clone(), st(TEXT))]));
    }
    match &it.state {
        ItemState::Finished(Outcome::Done { output, before, after, note, .. }) => {
            lines.push(Line::from(vec![Span::styled("to    ", faint()), Span::styled(tilde(output), bold(st(OK)))]));
            lines.push(Line::from(vec![
                Span::styled("size  ", faint()),
                Span::styled(format!("{} → {}  {}", bytes(*before), bytes(*after), change(*before, *after)), st(TEXT)),
            ]));
            if let Some(n) = note {
                lines.push(Line::from(vec![Span::styled("note  ", faint()), Span::styled(n.clone(), st(WARN))]));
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
                let room = (area.height as usize).saturating_sub(lines.len() + 8);
                for l in log.iter().rev().take(room).rev() {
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
    let inner = card(f, app, area, w as u16 + 4, h, &it.name());
    let buf = f.buffer_mut();
    lines_in(buf, inner, lines);
    put_hints(buf, app, inner.x, inner.bottom() - 1, inner.width, &[("esc", "close")], true);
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
    let inner = card(f, app, area, 76, h, &title);
    let buf = f.buffer_mut();
    let visible = inner.height.saturating_sub(2) as usize;
    let offset = pk.sel.saturating_sub(visible.saturating_sub(1));
    for (row, (i, p)) in pk.items.iter().enumerate().skip(offset).take(visible).enumerate() {
        let y = inner.y + row as u16;
        let r = Rect::new(inner.x, y, inner.width, 1);
        let sel = i == pk.sel;
        if sel {
            for x in r.x..r.right() {
                buf[(x, y)].set_bg(ROW_SEL);
            }
        }
        let dot = if p.current { "●" } else { "○" };
        let about = match &p.missing {
            Some(m) => Span::styled(format!("can't here: {m}"), st(WARN)),
            None => Span::styled(p.about.clone(), st(SECONDARY)),
        };
        put(
            buf,
            r.x,
            y,
            Line::from(vec![
                Span::styled(format!("{dot} "), if p.current { bold(st(OK)) } else { faint() }),
                Span::styled(
                    format!("{:<label_w$}", p.label),
                    if p.missing.is_some() { faint() } else { bold(st(TEXT)) },
                ),
                about,
            ]),
            inner.width,
        );
        app.hit(r, Act::Pick(i), true);
    }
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
                for p in [None, Some(Popup::Help), Some(Popup::Doctor), Some(Popup::Quit), Some(Popup::Log(0))] {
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
        assert!(s.contains("remold needs at least"), "{s}");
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
