//! The first run: a welcome, what works on this computer, and where
//! finished files go. Three full-screen steps. Esc skips it at any point;
//! `remold --setup` brings it back.

use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use crate::app::{Act, App};
use crate::engines::Engines;
use crate::settings::{self, FOLDER, Out};
use crate::theme::*;
use crate::ui::{brand, centre, centre_hints, doctor_lines, put, rule, wrap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Engines,
    Output,
}

#[derive(Debug, Clone)]
pub struct Setup {
    pub step: Step,
    /// 0: next to the originals, 1: in a remolded folder.
    pub choice: usize,
}

impl Setup {
    pub fn new(out: &Out) -> Self {
        Setup { step: Step::Welcome, choice: usize::from(*out == Out::Folder) }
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

pub fn wordmark() -> [Line<'static>; 3] {
    let row = |r: usize| {
        let mut spans = Vec::new();
        for (i, g) in GLYPHS.iter().enumerate() {
            if i > 0 {
                spans.push(Span::raw(" "));
            }
            let w = g[0].len();
            let s: String = (0..w)
                .map(|x| {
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
    match (s.step, code) {
        (_, KeyCode::Esc) => skip(app),
        (Step::Welcome, KeyCode::Char('q')) => app.quit = true,
        (Step::Welcome, KeyCode::Enter | KeyCode::Right) => s.step = Step::Engines,
        (Step::Engines, KeyCode::Enter | KeyCode::Right) => s.step = Step::Output,
        (Step::Engines, KeyCode::Left | KeyCode::Backspace) => s.step = Step::Welcome,
        (Step::Engines, KeyCode::Char('r')) => {
            app.engines = std::sync::Arc::new(Engines::detect());
            app.say("Checked again.");
        }
        (Step::Output, KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('1')) => s.choice = 0,
        (Step::Output, KeyCode::Down | KeyCode::Char('j') | KeyCode::Char('2')) => s.choice = 1,
        (Step::Output, KeyCode::Char(' ') | KeyCode::Tab) => s.choice = 1 - s.choice,
        (Step::Output, KeyCode::Left | KeyCode::Backspace) => s.step = Step::Engines,
        (Step::Output, KeyCode::Enter) => finish(app),
        _ => {}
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
        app.say(format!("Couldn't save the setting: {e}"));
    }
    settings::mark_setup_done();
    app.setup = None;
    let words = app.out.words();
    app.say(format!("All set. Results go {words}; o changes it in the plan."));
    app.look();
}

fn skip(app: &mut App) {
    settings::mark_setup_done();
    app.setup = None;
    app.look();
}

// ------------------------------------------------------------------- draw

fn stepper(step: Step) -> Line<'static> {
    let steps = [(Step::Welcome, "welcome"), (Step::Engines, "on this computer"), (Step::Output, "where files go")];
    let at = steps.iter().position(|(s, _)| *s == step).unwrap_or(0);
    let mut spans = Vec::new();
    for (i, (_, name)) in steps.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ── ", faint()));
        }
        let (mark, style) = if i < at {
            ("✓".to_string(), st(OK))
        } else {
            (["①", "②", "③"][i].to_string(), if i == at { bold(st(LIVE)) } else { faint() })
        };
        spans.push(Span::styled(format!("{mark} {name}"), style));
    }
    Line::from(spans)
}

pub fn draw(f: &mut Frame, app: &App, setup: &Setup) {
    let area = f.area();
    let buf = f.buffer_mut();
    put(buf, area.x, area.y, brand(), 12);
    let s = stepper(setup.step);
    let sw = s.width() as u16;
    if sw + 14 <= area.width {
        put(buf, area.right() - sw - 1, area.y, s, sw);
    }
    rule(buf, area.x, area.y + 1, area.width, faint());
    let body = Rect::new(area.x + 2, area.y + 3, area.width.saturating_sub(4), area.height.saturating_sub(5));
    let footer = area.bottom() - 1;
    if let Some((note, _)) = &app.note {
        centre(buf, body, footer.saturating_sub(1), Line::styled(note.clone(), bold(st(LIVE))));
    }
    match setup.step {
        Step::Welcome => welcome(buf, app, body, footer),
        Step::Engines => engines(buf, app, body, footer),
        Step::Output => output(buf, app, setup, body, footer),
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

fn welcome(buf: &mut Buffer, app: &App, body: Rect, footer: u16) {
    let mut lines: Vec<Line<'static>> = wordmark().to_vec();
    lines.push(Line::default());
    lines.push(Line::styled("Convert and shrink files, right here in the terminal.", bold(st(TEXT))));
    lines.push(Line::styled("Pick the files, pick an outcome, and remold runs the right tool.", st(SECONDARY)));
    lines.push(Line::default());
    let fams = Line::from(vec![
        Span::styled("◩ ", st(family(crate::kind::Family::Image).1)),
        Span::styled("images   ", st(TEXT)),
        Span::styled("▶ ", st(family(crate::kind::Family::Video).1)),
        Span::styled("video   ", st(TEXT)),
        Span::styled("♪ ", st(family(crate::kind::Family::Audio).1)),
        Span::styled("audio   ", st(TEXT)),
        Span::styled("▤ ", st(family(crate::kind::Family::Pdf).1)),
        Span::styled("PDFs", st(TEXT)),
    ]);
    lines.push(fams);
    lines.push(Line::default());
    let examples = [
        ("Web image", "HEIC and PNG photos as small WebP"),
        ("Phone video", "a 4K clip as a 1080p MP4 that plays anywhere"),
        ("Fit under 25 MB", "for mail and chat limits, any kind of file"),
        ("Email PDF", "a scanned PDF at a tenth of the size"),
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
    let tall = body.height as usize >= lines.len() + ex.len() + promise_lines.len() + 3;
    if !tall {
        ex.clear();
    }
    let total = lines.len() + ex.len() + usize::from(!ex.is_empty()) + promise_lines.len();
    let top = body.y + body.height.saturating_sub(total as u16) / 2;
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
    let w = body.width.min(90);
    let lines = doctor_lines(app, w as usize);
    let need = lines.len() as u16 + 7;
    let top = body.y + body.height.saturating_sub(need) / 2;
    let area = Rect::new(body.x + (body.width - w) / 2, top, w, body.height - (top - body.y));
    let ready = [crate::kind::Family::Image, crate::kind::Family::Video, crate::kind::Family::Pdf]
        .iter()
        .filter(|f| app.engines.ready(**f))
        .count();
    let head = match ready {
        3 => "Everything's ready on this computer.",
        0 => "remold needs a tool or two first.",
        _ => "Most things work here already.",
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
    for (i, l) in lines.into_iter().enumerate() {
        let y = area.y + 3 + i as u16;
        if y + 3 >= area.bottom() {
            break;
        }
        put(buf, area.x, y, l, w);
    }
    let mut y = (area.y + 4 + n).min(area.bottom().saturating_sub(3));
    if let Some(all) = app.engines.install_all() {
        put(
            buf,
            area.x,
            y,
            Line::from(vec![
                Span::styled("All at once: ", st(SECONDARY)),
                Span::styled(format!("$ {all}"), bold(st(WARN))),
            ]),
            w,
        );
        y += 1;
    }
    put(
        buf,
        area.x,
        y,
        Line::styled("remold never installs anything itself. Install in another terminal, then press r.", faint()),
        w,
    );
    centre_hints(buf, app, body, footer, &[("enter", "next"), ("r", "check again"), ("←", "back"), ("esc", "skip")]);
}

fn output(buf: &mut Buffer, app: &App, setup: &Setup, body: Rect, footer: u16) {
    let w = body.width.min(76);
    let area = Rect::new(body.x + (body.width - w) / 2, body.y + body.height.saturating_sub(12) / 2, w, body.height);
    put(buf, area.x, area.y, Line::styled("Where should finished files go?", bold(st(TEXT))), w);
    put(buf, area.x, area.y + 1, Line::styled("You can change it any time with o in the plan.", st(SECONDARY)), w);
    let options = [
        ("Next to the original", "trip/IMG_2041.heic  →  trip/IMG_2041.webp".to_string()),
        ("In a remolded folder", format!("trip/IMG_2041.heic  →  trip/{FOLDER}/IMG_2041.webp")),
    ];
    for (i, (name, example)) in options.iter().enumerate() {
        let y = area.y + 3 + i as u16 * 3;
        let on = setup.choice == i;
        let r = Rect::new(area.x, y, w, 2);
        if on {
            for yy in y..y + 2 {
                for x in r.x..r.right() {
                    buf[(x, yy)].set_bg(ROW_SEL);
                }
            }
        }
        put(
            buf,
            r.x,
            y,
            Line::from(vec![
                Span::styled(if on { "▌" } else { " " }, st(LIVE)),
                Span::styled(if on { " ● " } else { " ○ " }, if on { bold(st(OK)) } else { faint() }),
                Span::styled(*name, if on { bold(st(TEXT)) } else { st(TEXT) }),
            ]),
            w,
        );
        put(
            buf,
            r.x,
            y + 1,
            Line::from(vec![
                Span::styled(if on { "▌" } else { " " }, st(LIVE)),
                Span::styled(format!("    {example}"), st(SECONDARY)),
            ]),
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
    centre_hints(buf, app, body, footer, &[("↑ ↓", "choose"), ("enter", "start"), ("←", "back"), ("esc", "skip")]);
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
    fn setup_walks_through_three_steps_and_saves_the_choice() {
        let d = folder();
        let cfg = tempfile::tempdir().unwrap();
        // SAFETY: only this test reads REMOLD_CONFIG_DIR.
        unsafe { std::env::set_var("REMOLD_CONFIG_DIR", cfg.path()) };
        let mut app = test_app(d.path());
        app.setup = Some(Setup::new(&app.out));
        let s = screen(&app, 100, 32);
        assert!(s.contains("① welcome") && s.contains("Convert and shrink files"), "{s}");
        assert!(s.contains("Web image") && s.contains("never changed"), "{s}");
        press(&mut app, KeyCode::Enter);
        let s = screen(&app, 100, 32);
        assert!(s.contains("Everything's ready") && s.contains("Ghostscript"), "{s}");
        press(&mut app, KeyCode::Enter);
        let s = screen(&app, 100, 32);
        assert!(s.contains("Where should finished files go?"), "{s}");
        let (x, y) = find(&s, "In a remolded folder");
        click(&mut app, x, y);
        assert_eq!(app.setup.as_ref().unwrap().choice, 1);
        press(&mut app, KeyCode::Enter);
        assert!(app.setup.is_none());
        assert_eq!(app.out, Out::Folder);
        assert_eq!(Settings::load().out, Out::Folder);
        assert!(!settings::first_run());
    }
}
