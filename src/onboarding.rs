//! The first run: a welcome, what works on this computer, where finished
//! files go, and a short tour of the three screens. Four full-screen steps;
//! every button is clickable, the step names go back, and esc skips it at
//! any point. `remold --setup` (or the settings) brings it back.

use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use crate::app::{Act, App, Tone};
use crate::engines::Engines;
use crate::kind::Family;
use crate::settings::{self, FOLDER, Out};
use crate::theme::*;
use crate::ui::{brand, centre, centre_hints, doctor_lines, put, put_hints, rule, wrap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Engines,
    Output,
    Tour,
}

const STEPS: [(Step, &str); 4] = [
    (Step::Welcome, "welcome"),
    (Step::Engines, "on this computer"),
    (Step::Output, "where files go"),
    (Step::Tour, "how it works"),
];

#[derive(Debug, Clone)]
pub struct Setup {
    pub step: Step,
    /// 0: next to the originals, 1: in a remolded folder.
    pub choice: usize,
    /// When this step was shown, for its entrance.
    pub at: std::time::Instant,
}

impl Setup {
    pub fn new(out: &Out) -> Self {
        Setup { step: Step::Welcome, choice: usize::from(*out == Out::Folder), at: std::time::Instant::now() }
    }

    fn index(&self) -> usize {
        STEPS.iter().position(|(s, _)| *s == self.step).unwrap_or(0)
    }

    fn set(&mut self, i: usize) {
        self.step = STEPS[i.min(STEPS.len() - 1)].0;
        self.at = std::time::Instant::now();
    }
}

// -------------------------------------------------------------- wordmark

/// `remold` in block letters, 6 pixels tall, drawn with half blocks in 3
/// rows. "re" is in the accent colour: the file, made again.
const GLYPHS: [&[&str; 6]; 6] = [
    &["....", "....", "#.##", "##..", "#...", "#..."],
    &["....", "....", ".##.", "####", "#...", ".###"],
    &[".....", ".....", "##.#.", "#.#.#", "#.#.#", "#.#.#"],
    &["....", "....", ".##.", "#..#", "#..#", ".##."],
    &["#.", "#.", "#.", "#.", "#.", ".#"],
    &["...#", "...#", ".###", "#..#", "#..#", ".###"],
];

#[cfg(test)]
pub fn wordmark() -> [Line<'static>; 3] {
    wordmark_upto(GLYPHS.len())
}

/// The wordmark with only its first `n` letters drawn, for the welcome's
/// entrance; the rest keep their room so nothing shifts.
pub fn wordmark_upto(n: usize) -> [Line<'static>; 3] {
    let row = |r: usize| {
        let mut spans = Vec::new();
        for (i, g) in GLYPHS.iter().enumerate() {
            if i > 0 {
                spans.push(Span::raw(" "));
            }
            let w = g[0].len();
            let s: String = (0..w)
                .map(|x| {
                    if i >= n {
                        return ' ';
                    }
                    let top = g[r * 2].as_bytes()[x] == b'#';
                    let low = g[r * 2 + 1].as_bytes()[x] == b'#';
                    match (top, low) {
                        (true, true) => '█',
                        (true, false) => '▀',
                        (false, true) => '▄',
                        _ => ' ',
                    }
                })
                .collect();
            let style = if i < 2 { bold(st(ACCENT)) } else { bold(st(TEXT)) };
            spans.push(Span::styled(s, style));
        }
        Line::from(spans)
    };
    [row(0), row(1), row(2)]
}

// ------------------------------------------------------------------- keys

pub fn key(app: &mut App, code: KeyCode) {
    let Some(s) = app.setup.as_mut() else { return };
    let i = s.index();
    match (s.step, code) {
        (_, KeyCode::Esc) => skip(app),
        (Step::Welcome, KeyCode::Char('q')) => app.quit = true,
        (Step::Engines, KeyCode::Char('r')) => {
            app.engines = std::sync::Arc::new(Engines::detect());
            app.tell(Tone::Good, "Checked again.");
        }
        (Step::Engines, KeyCode::Char('i')) => app.offer_install(),
        (Step::Engines, KeyCode::Char('y')) => {
            if let Some(all) = app.engines.install_all() {
                crate::app::copy(&all);
                app.tell(Tone::Good, "Copied the install line: paste it in another terminal.");
            }
        }
        (Step::Output, KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('1')) => s.choice = 0,
        (Step::Output, KeyCode::Down | KeyCode::Char('j') | KeyCode::Char('2')) => s.choice = 1,
        (Step::Output, KeyCode::Char(' ') | KeyCode::Tab) => s.choice = 1 - s.choice,
        (Step::Tour, KeyCode::Enter) => finish(app),
        (_, KeyCode::Enter | KeyCode::Right) => s.set(i + 1),
        (_, KeyCode::Left | KeyCode::Backspace) if i > 0 => s.set(i - 1),
        _ => {}
    }
}

/// A click on a step's name goes to it.
pub fn go(app: &mut App, i: usize) {
    if let Some(s) = app.setup.as_mut() {
        s.set(i);
    }
}

pub fn pick(app: &mut App, i: usize) {
    if let Some(s) = app.setup.as_mut()
        && s.step == Step::Output
    {
        s.choice = i.min(1);
    }
}

fn finish(app: &mut App) {
    let choice = app.setup.as_ref().map(|s| s.choice).unwrap_or(0);
    let out = if choice == 1 { Out::Folder } else { Out::Beside };
    app.settings.out = out.clone();
    if !matches!(app.out, Out::Dir(_)) {
        app.out = out;
    }
    if let Err(e) = app.settings.save() {
        app.tell(Tone::Bad, format!("Couldn't save the setting: {e}"));
    }
    settings::mark_setup_done();
    app.setup = None;
    let words = app.out.words();
    app.tell(Tone::Good, format!("All set. Results go {words}. Tick some files to begin."));
    app.look();
}

fn skip(app: &mut App) {
    settings::mark_setup_done();
    app.setup = None;
    app.say("Setup skipped. , opens the settings, ? the keys.");
    app.look();
}

// ------------------------------------------------------------------- draw

/// The four steps, each a button: done ones get a tick.
fn stepper(buf: &mut Buffer, app: &App, setup: &Setup, right: u16, y: u16, room: u16) {
    let at = setup.index();
    let labels: Vec<String> = STEPS
        .iter()
        .enumerate()
        .map(|(i, (_, name))| {
            let mark = if i < at { "✓".to_string() } else { ["①", "②", "③", "④"][i].to_string() };
            format!("{mark} {name}")
        })
        .collect();
    let full: u16 = labels.iter().map(|l| l.chars().count() as u16).sum::<u16>() + 4 * 3;
    // Narrow: only the numbers.
    let short = full > room;
    let labels: Vec<String> =
        if short { labels.iter().map(|l| l.split(' ').next().unwrap_or("").to_string()).collect() } else { labels };
    let sep = if short { " " } else { " ── " };
    let total: u16 = labels.iter().map(|l| l.chars().count() as u16).sum::<u16>() + sep.chars().count() as u16 * 3;
    if total > room {
        return;
    }
    let mut x = right - total;
    for (i, l) in labels.iter().enumerate() {
        if i > 0 {
            put(buf, x, y, Line::styled(sep, faint()), sep.chars().count() as u16);
            x += sep.chars().count() as u16;
        }
        let w = l.chars().count() as u16;
        let r = Rect::new(x, y, w, 1);
        let style = if i == at {
            bold(st(LIVE))
        } else if app.hovered(r) {
            bold(st(TEXT))
        } else if i < at {
            st(OK)
        } else {
            faint()
        };
        put(buf, x, y, Line::styled(l.clone(), style), w);
        if i != at {
            app.hit(r, Act::SetupStep(i), false);
        }
        x += w;
    }
}

/// Dots at the foot: where you are of four.
fn dots(buf: &mut Buffer, body: Rect, y: u16, at: usize) {
    let spans: Vec<Span<'static>> = (0..STEPS.len())
        .map(|i| Span::styled(if i == at { "● " } else { "○ " }, if i == at { st(LIVE) } else { faint() }))
        .collect();
    centre(buf, body, y, Line::from(spans));
}

pub fn draw(f: &mut Frame, app: &App, setup: &Setup) {
    let area = f.area();
    let buf = f.buffer_mut();
    put(buf, area.x, area.y, brand(), 12);
    stepper(buf, app, setup, area.right() - 1, area.y, area.width.saturating_sub(14));
    rule(buf, area.x, area.y + 1, area.width, faint());
    let body = Rect::new(area.x + 2, area.y + 3, area.width.saturating_sub(4), area.height.saturating_sub(5));
    let footer = area.bottom() - 1;
    if let Some((note, _)) = &app.note {
        let colour = match app.tone {
            Tone::Good => OK,
            Tone::Warn => WARN,
            Tone::Bad => ERR,
            Tone::Info => LIVE,
        };
        centre(buf, body, footer.saturating_sub(1), Line::styled(note.clone(), bold(st(colour))));
    } else if body.height >= 14 {
        dots(buf, body, footer.saturating_sub(1), setup.index());
    }
    match setup.step {
        Step::Welcome => welcome(buf, app, setup, body, footer),
        Step::Engines => engines(buf, app, body, footer),
        Step::Output => output(buf, app, setup, body, footer),
        Step::Tour => tour(buf, app, body, footer),
    }
}

/// Lines centred as a block: each starts at the same column.
fn block(buf: &mut Buffer, area: Rect, top: u16, lines: &[Line<'static>]) {
    let w = lines.iter().map(|l| l.width() as u16).max().unwrap_or(0).min(area.width);
    let x = area.x + (area.width - w) / 2;
    for (i, l) in lines.iter().enumerate() {
        let y = top + i as u16;
        if y >= area.bottom() {
            break;
        }
        put(buf, x, y, l.clone(), w);
    }
}

/// `◩ images  ▶ video  …`: every kind of file, in its colour.
fn kinds(fams: &[Family]) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, f) in fams.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("   "));
        }
        let (mark, colour) = family(*f);
        spans.push(Span::styled(format!("{mark} "), st(colour)));
        let word = if *f == Family::Pdf { "PDFs".to_string() } else { f.title().to_lowercase() };
        spans.push(Span::styled(word, st(TEXT)));
    }
    Line::from(spans)
}

fn welcome(buf: &mut Buffer, app: &App, setup: &Setup, body: Rect, footer: u16) {
    // The letters arrive one by one.
    let shown = (setup.at.elapsed().as_millis() / 70) as usize + 1;
    let mut lines: Vec<Line<'static>> = wordmark_upto(shown).to_vec();
    lines.push(Line::default());
    lines.push(Line::styled("Convert and shrink files, right here in the terminal.", bold(st(TEXT))));
    lines.push(Line::styled("Pick the files, pick an outcome, and remold runs the right tool.", st(SECONDARY)));
    lines.push(Line::default());
    let all = Family::ALL;
    if body.width >= 80 {
        lines.push(kinds(&all));
    } else {
        lines.push(kinds(&all[..4]));
        lines.push(kinds(&all[4..]));
    }
    lines.push(Line::default());
    let examples = [
        ("Web image", "iPhone photos as small WebP for a website"),
        ("Phone video", "a 4K clip as a 1080p MP4 that plays anywhere"),
        ("Document to PDF", "Word, Markdown and more, ready to send"),
        ("JSON records", "a spreadsheet as data for your code"),
        ("Fit under 25 MB", "for mail and chat limits"),
    ];
    let mut ex: Vec<Line<'static>> = examples
        .iter()
        .map(|(a, b)| {
            Line::from(vec![Span::styled(format!("{a:<17}"), bold(st(LIVE))), Span::styled(*b, st(SECONDARY))])
        })
        .collect();
    let promise = "Your originals are never changed: every result is a new file, checked before it's kept.";
    let promise_lines: Vec<Line<'static>> =
        wrap(promise, 64.min(body.width as usize)).into_iter().map(|l| Line::styled(l, faint())).collect();
    let tall = body.height as usize >= lines.len() + ex.len() + promise_lines.len() + 4;
    if !tall {
        ex.clear();
    }
    let total = lines.len() + ex.len() + usize::from(!ex.is_empty()) + promise_lines.len();
    let top = body.y + body.height.saturating_sub(total as u16 + 2) / 2;
    for (i, l) in lines.iter().enumerate() {
        centre(buf, body, top + i as u16, l.clone());
    }
    let mut y = top + lines.len() as u16;
    if !ex.is_empty() {
        block(buf, body, y, &ex);
        y += ex.len() as u16 + 1;
    }
    for (i, l) in promise_lines.iter().enumerate() {
        centre(buf, body, y + i as u16, l.clone());
    }
    centre_hints(buf, app, body, footer, &[("enter", "let's go"), ("esc", "skip setup"), ("q", "quit")]);
}

fn engines(buf: &mut Buffer, app: &App, body: Rect, footer: u16) {
    let w = body.width.min(92);
    let lines = doctor_lines(app, w as usize);
    let need = lines.len() as u16 + 8;
    let top = body.y + body.height.saturating_sub(need) / 2;
    let area = Rect::new(body.x + (body.width - w) / 2, top, w, body.height - (top - body.y));
    let ready = Family::ALL.iter().filter(|f| app.engines.ready(**f)).count();
    let head = match ready {
        7 => "Everything's ready on this computer.".to_string(),
        0 => "remold needs a tool or two first.".to_string(),
        n => format!("{n} of 7 kinds of file work here already."),
    };
    put(buf, area.x, area.y, Line::styled(head, bold(st(TEXT))), w);
    put(
        buf,
        area.x,
        area.y + 1,
        Line::styled(
            "remold runs the tools you already trust, and shows the one line that adds a missing one.",
            st(SECONDARY),
        ),
        w,
    );
    let n = lines.len() as u16;
    let room = area.height.saturating_sub(6);
    for (i, l) in lines.into_iter().take(room as usize).enumerate() {
        put(buf, area.x, area.y + 3 + i as u16, l, w);
    }
    let mut y = (area.y + 4 + n.min(room)).min(area.bottom().saturating_sub(3));
    if let Some(all) = app.engines.install_all() {
        let lead = "All at once: ";
        put(
            buf,
            area.x,
            y,
            Line::from(vec![Span::styled(lead, st(SECONDARY)), Span::styled(format!("$ {all}"), bold(st(WARN)))]),
            w,
        );
        y += 1;
    }
    put(
        buf,
        area.x,
        y,
        Line::styled(
            if app.engines.install_all().is_some() {
                "Press i and remold runs that line here, once you say yes. Or run it yourself, then press r."
            } else {
                "remold never installs anything without asking. Install in another terminal, then press r."
            },
            faint(),
        ),
        w,
    );
    let mut pairs = vec![("enter", "next"), ("r", "check again")];
    if app.engines.install_all().is_some() {
        pairs.push(("i", "install"));
        pairs.push(("y", "copy line"));
    }
    pairs.extend([("←", "back"), ("esc", "skip")]);
    centre_hints(buf, app, body, footer, &pairs);
}

fn output(buf: &mut Buffer, app: &App, setup: &Setup, body: Rect, footer: u16) {
    let w = body.width.min(76);
    let area = Rect::new(body.x + (body.width - w) / 2, body.y + body.height.saturating_sub(13) / 2, w, body.height);
    put(buf, area.x, area.y, Line::styled("Where should finished files go?", bold(st(TEXT))), w);
    put(
        buf,
        area.x,
        area.y + 1,
        Line::styled("You can change it any time: o in the plan, or , for settings.", st(SECONDARY)),
        w,
    );
    let options = [
        ("Next to the original", "trip/IMG_2041.heic  →  trip/IMG_2041.webp".to_string()),
        ("In a remolded folder", format!("trip/IMG_2041.heic  →  trip/{FOLDER}/IMG_2041.webp")),
    ];
    for (i, (name, example)) in options.iter().enumerate() {
        let y = area.y + 3 + i as u16 * 3;
        let on = setup.choice == i;
        let r = Rect::new(area.x, y, w, 2);
        let hot = app.hovered(r);
        if let Some(c) = selection().filter(|_| on) {
            for yy in y..y + 2 {
                for x in r.x..r.right() {
                    buf[(x, yy)].set_bg(c);
                }
            }
        }
        let edge = if on {
            "▌"
        } else if hot {
            "▏"
        } else {
            " "
        };
        put(
            buf,
            r.x,
            y,
            Line::from(vec![
                Span::styled(edge, st(LIVE)),
                Span::styled(if on { " ● " } else { " ○ " }, if on { bold(st(OK)) } else { faint() }),
                Span::styled(*name, if on || hot { bold(st(TEXT)) } else { st(TEXT) }),
            ]),
            w,
        );
        put(
            buf,
            r.x,
            y + 1,
            Line::from(vec![Span::styled(edge, st(LIVE)), Span::styled(format!("    {example}"), st(SECONDARY))]),
            w,
        );
        app.hit(r, Act::Pick(i), false);
    }
    let y = area.y + 10;
    for (i, l) in wrap(
        "Either way, a name that's taken gets -1, -2 and so on, and the same format out as in gets -min (scan-min.pdf).",
        w as usize,
    )
    .into_iter()
    .enumerate()
    {
        put(buf, area.x, y + i as u16, Line::styled(l, faint()), w);
    }
    centre_hints(buf, app, body, footer, &[("↑ ↓", "choose"), ("enter", "next"), ("←", "back"), ("esc", "skip")]);
}

/// A tour card: its name, its first line, what it says, and its keys.
type Card<'a> = (&'a str, &'a str, &'a [&'a str], &'a [(&'a str, &'a str)]);

/// The three screens, side by side when there's room.
fn tour(buf: &mut Buffer, app: &App, body: Rect, footer: u16) {
    let cards: [Card; 3] = [
        (
            "① Files",
            "Tick what to convert.",
            &[
                "Click a file, or space. Drag down the list to tick many.",
                "Type / to find a name; the chips show one kind.",
                "Or paste or drop files from anywhere.",
            ],
            &[("space", "tick"), ("a", "all")],
        ),
        (
            "② Plan",
            "Each file gets an outcome.",
            &[
                "Click a file's target or preset to change it, or press p and t.",
                "+ and − turn the quality; o says where results go.",
                "The bottom line shows exactly what will be made.",
            ],
            &[("p", "preset"), ("t", "format")],
        ),
        (
            "③ Convert",
            "Watch it happen.",
            &[
                "Every file shows its progress, then its size before and after.",
                "x stops one, enter shows the details.",
                "Originals are only ever read.",
            ],
            &[("x", "stop"), ("y", "copy path")],
        ),
    ];
    let title = "Three screens, left to right.";
    let sub = "The mouse works everywhere: click, drag, scroll, right-click a plan row.";
    let side = body.width >= 96 && body.height >= 14;
    let card_w = if side { (body.width.min(120) - 4) / 3 } else { body.width.min(80) };
    // Tall enough for the longest card's words.
    let text_lines =
        |rest: &[&str]| rest.iter().map(|t| wrap(t, card_w.saturating_sub(4) as usize).len()).sum::<usize>();
    let card_h: u16 = cards.iter().map(|c| text_lines(c.2)).max().unwrap_or(3) as u16 + 4;
    let need = if side { card_h + 5 } else { card_h * 3 + 4 };
    let compact = !side && body.height < need + 2;
    let top = body.y + body.height.saturating_sub(if compact { 14 } else { need + 2 }) / 2;
    centre(buf, body, top, Line::styled(title, bold(st(TEXT))));
    centre(buf, body, top + 1, Line::styled(sub, st(SECONDARY)));
    let y0 = top + 3;
    if compact {
        // One line each.
        for (i, (name, lead, rest, _)) in cards.iter().enumerate() {
            let y = y0 + i as u16 * 2;
            let l = Line::from(vec![
                Span::styled(format!("{name:<11}"), bold(st(LIVE))),
                Span::styled(*lead, bold(st(TEXT))),
            ]);
            put(buf, body.x + (body.width - card_w) / 2, y, l, card_w);
            put(buf, body.x + (body.width - card_w) / 2 + 11, y + 1, Line::styled(rest[0], st(SECONDARY)), card_w - 11);
        }
    } else {
        let total_w = if side { card_w * 3 + 4 } else { card_w };
        let x0 = body.x + (body.width - total_w) / 2;
        for (i, (name, lead, rest, keys)) in cards.iter().enumerate() {
            let (x, y) = if side { (x0 + i as u16 * (card_w + 2), y0) } else { (x0, y0 + i as u16 * (card_h + 1)) };
            let r = Rect::new(x, y, card_w, card_h);
            let hot = app.hovered(r);
            ratatui::widgets::Widget::render(
                ratatui::widgets::Block::bordered()
                    .border_type(ratatui::widgets::BorderType::Rounded)
                    .border_style(if hot { st(LIVE) } else { faint() })
                    .title(Line::styled(format!(" {name} "), bold(st(LIVE)))),
                r,
                buf,
            );
            let inner = Rect::new(x + 2, y + 1, card_w.saturating_sub(4), card_h - 2);
            put(buf, inner.x, inner.y, Line::styled(*lead, bold(st(TEXT))), inner.width);
            let mut lines: Vec<String> = Vec::new();
            for t in rest.iter() {
                lines.extend(wrap(t, inner.width as usize));
            }
            for (k, l) in lines.into_iter().take(inner.height.saturating_sub(2) as usize).enumerate() {
                put(buf, inner.x, inner.y + 1 + k as u16, Line::styled(l, st(SECONDARY)), inner.width);
            }
            put(buf, inner.x, inner.bottom() - 1, crate::ui::hints(keys), inner.width);
        }
    }
    let ny = if compact {
        y0 + 7
    } else if side {
        y0 + card_h + 1
    } else {
        y0 + 3 * (card_h + 1)
    };
    if ny + 1 < footer {
        centre(
            buf,
            body,
            ny,
            Line::from(vec![
                Span::styled("Any time: ", faint()),
                Span::styled("?", bold(st(LIVE))),
                Span::styled(" keys  ", faint()),
                Span::styled(",", bold(st(LIVE))),
                Span::styled(" settings  ", faint()),
                Span::styled("d", bold(st(LIVE))),
                Span::styled(" doctor", faint()),
            ]),
        );
    }
    let _ = put_hints;
    centre_hints(buf, app, body, footer, &[("enter", "start converting"), ("←", "back"), ("esc", "skip")]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{click, find, folder, press, screen, test_app};
    use crate::settings::Settings;

    #[test]
    fn the_wordmark_is_three_rows_of_half_blocks() {
        let rows = wordmark();
        let w = rows[0].width();
        assert!(rows.iter().all(|r| r.width() == w));
        assert_eq!(w, 4 + 4 + 5 + 4 + 2 + 4 + 5);
        let text: String = rows.iter().map(|r| r.to_string()).collect();
        assert!(text.contains('█') && text.contains('▀') && text.contains('▄'));
    }

    #[test]
    fn setup_walks_through_four_steps_and_saves_the_choice() {
        let d = folder();
        let _lock = crate::settings::TEST_CONFIG.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = tempfile::tempdir().unwrap();
        // SAFETY: only this test reads REMOLD_CONFIG_DIR.
        unsafe { std::env::set_var("REMOLD_CONFIG_DIR", cfg.path()) };
        let mut app = test_app(d.path());
        app.setup = Some(Setup::new(&app.out));
        let s = screen(&app, 110, 34);
        assert!(s.contains("① welcome") && s.contains("Convert and shrink files"), "{s}");
        assert!(s.contains("Document to PDF") && s.contains("never changed") && s.contains("▦ sheets"), "{s}");
        press(&mut app, KeyCode::Enter);
        let s = screen(&app, 110, 34);
        assert!(s.contains("Everything's ready") && s.contains("LibreOffice"), "{s}");
        // The step names go back.
        let (x, y) = find(&s, "✓ welcome");
        click(&mut app, x, y);
        assert_eq!(app.setup.as_ref().unwrap().step, Step::Welcome);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Enter);
        let s = screen(&app, 110, 34);
        assert!(s.contains("Where should finished files go?"), "{s}");
        let (x, y) = find(&s, "In a remolded folder");
        click(&mut app, x, y);
        assert_eq!(app.setup.as_ref().unwrap().choice, 1);
        press(&mut app, KeyCode::Enter);
        let s = screen(&app, 110, 34);
        assert!(s.contains("Three screens") && s.contains("① Files") && s.contains("③ Convert"), "{s}");
        // Narrow and short, the tour still fits.
        screen(&app, 60, 16);
        let s = screen(&app, 110, 34);
        let (x, y) = find(&s, "start converting");
        click(&mut app, x, y);
        assert!(app.setup.is_none());
        assert_eq!(app.out, Out::Folder);
        assert_eq!(Settings::load().out, Out::Folder);
        assert!(!settings::first_run());
    }
}
