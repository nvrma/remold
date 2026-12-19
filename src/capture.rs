//! Real captures of remold's screens, for the README and the website: each
//! screen drawn into a buffer, then written as an SVG picture and as the
//! website's JSON of coloured runs. Run with
//!
//!     REMOLD_CAPTURE=docs/screens cargo test capture -- --ignored
//!
//! It sets up a made-up folder of files and draws every screen from it, so
//! the captures are the app itself, not drawings of it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

use crate::app::{App, Item, ItemState, PickKind, Popup, Screen};
use crate::engines::Tool;
use crate::info::Info;
use crate::job::Outcome;
use crate::onboarding::{Setup, Step};
use crate::settings::{Out, Settings};

const W: u16 = 100;
const H: u16 = 28;

/// The dark palette of the website, ANSI slots 0 to 15.
fn rgb(i: u8) -> &'static str {
    match i {
        0 => "#101621",
        1 | 9 => "#f7768e",
        2 | 10 => "#9ece6a",
        3 | 11 => "#e0af68",
        4 | 12 => "#7aa2f7",
        5 | 13 => "#bb9af7",
        6 | 14 => "#7dcfff",
        7 => "#cdd0d6",
        8 => "#979ba3",
        _ => "#f8f8f8",
    }
}

const BG: &str = "#101621";
const FG: &str = "#f8f8f8";
const SEL: &str = "#2a303b";

/// One cell's look: foreground, background, bold, italic, keycap.
#[derive(Clone, PartialEq)]
struct Look {
    fg: Option<u8>,
    bg: Option<u8>,
    bold: bool,
    italic: bool,
    key: bool,
}

fn look(c: &ratatui::buffer::Cell) -> Look {
    let m = c.modifier;
    let idx = |col: Color| match col {
        Color::Indexed(i) => Some(i),
        _ => None,
    };
    let mut fg = idx(c.fg);
    // Dimmed text is the faint grey.
    if m.contains(Modifier::DIM) && fg.is_none() {
        fg = Some(8);
    }
    Look {
        fg,
        bg: idx(c.bg),
        bold: m.contains(Modifier::BOLD),
        italic: m.contains(Modifier::ITALIC),
        key: m.contains(Modifier::REVERSED),
    }
}

impl Look {
    /// The website's classes: f3 b, g8, k.
    fn classes(&self) -> String {
        let mut v = Vec::new();
        if let Some(f) = self.fg {
            v.push(format!("f{f}"));
        }
        if let Some(g) = self.bg {
            v.push(format!("g{g}"));
        }
        if self.bold {
            v.push("b".into());
        }
        if self.italic {
            v.push("i".into());
        }
        if self.key {
            v.push("k".into());
        }
        v.join(" ")
    }
}

/// Rows of (text, look) runs.
fn runs(buf: &Buffer) -> Vec<Vec<(String, Look)>> {
    let a = buf.area;
    (0..a.height)
        .map(|y| {
            let mut row: Vec<(String, Look)> = Vec::new();
            for x in 0..a.width {
                let c = &buf[(x, y)];
                let l = look(c);
                match row.last_mut() {
                    Some((t, last)) if *last == l => t.push_str(c.symbol()),
                    _ => row.push((c.symbol().to_string(), l)),
                }
            }
            row
        })
        .collect()
}

fn json(buf: &Buffer) -> String {
    let rows: Vec<serde_json::Value> = runs(buf)
        .into_iter()
        .map(|row| {
            serde_json::Value::Array(row.into_iter().map(|(t, l)| serde_json::json!([t, l.classes()])).collect())
        })
        .collect();
    serde_json::to_string(&rows).unwrap()
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

const CW: f32 = 8.4;
const CH: f32 = 18.0;
const PAD: f32 = 18.0;
const BAR: f32 = 30.0;

fn size(buf: &Buffer) -> (f32, f32) {
    let a = buf.area;
    (a.width as f32 * CW + PAD * 2.0, a.height as f32 * CH + PAD * 2.0 + BAR)
}

/// The window around the screen: a dark card with the three dots.
fn chrome(w: f32, h: f32, label: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" aria-label="{}">
<rect width="{w}" height="{h}" rx="10" fill="{BG}"/>
<rect x="0.5" y="0.5" width="{}" height="{}" rx="10" fill="none" stroke="#2a303b"/>
{DOTS}"##,
        esc(label),
        w - 1.0,
        h - 1.0,
    )
}

const DOTS: &str = r##"<circle cx="20" cy="16" r="5.5" fill="#f7768e"/><circle cx="38" cy="16" r="5.5" fill="#e0af68"/><circle cx="56" cy="16" r="5.5" fill="#9ece6a"/>
"##;

/// The window's title and every character of the screen, each placed on its
/// own column so the picture lines up whatever monospace font draws it.
fn screen(buf: &Buffer, title: &str) -> String {
    let (w, _) = size(buf);
    let mut out = format!(
        r##"<text x="{}" y="20" fill="#979ba3" font-family="ui-monospace, SFMono-Regular, Menlo, Consolas, monospace" font-size="12" text-anchor="middle">{}</text>
<g font-family="'JetBrains Mono', ui-monospace, SFMono-Regular, Menlo, Consolas, 'DejaVu Sans Mono', monospace" font-size="14">
"##,
        w / 2.0,
        esc(title)
    );
    for (y, row) in runs(buf).into_iter().enumerate() {
        let top = BAR + PAD + y as f32 * CH;
        let mut x = 0usize;
        for (text, l) in row {
            let n = text.chars().count();
            let (fg, bg) = if l.key {
                (l.bg.map(rgb).unwrap_or(BG), l.fg.map(rgb).unwrap_or(rgb(7)))
            } else {
                (l.fg.map(rgb).unwrap_or(FG), l.bg.map(|b| if b == 8 { SEL } else { rgb(b) }).unwrap_or(""))
            };
            if !bg.is_empty() {
                out.push_str(&format!(
                    r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{CH}" fill="{bg}"/>"#,
                    PAD + x as f32 * CW,
                    top,
                    n as f32 * CW
                ));
            }
            if !text.trim().is_empty() {
                let weight = if l.bold { r#" font-weight="700""# } else { "" };
                let style = if l.italic { r#" font-style="italic""# } else { "" };
                out.push_str(&format!(
                    r#"<text y="{:.1}" fill="{fg}"{weight}{style} xml:space="preserve">"#,
                    top + 13.5
                ));
                for (i, c) in text.chars().enumerate() {
                    if c != ' ' {
                        out.push_str(&format!(
                            r#"<tspan x="{:.1}">{}</tspan>"#,
                            PAD + (x + i) as f32 * CW,
                            esc(&c.to_string())
                        ));
                    }
                }
                out.push_str("</text>");
            }
            x += n;
        }
        out.push('\n');
    }
    out.push_str("</g>\n");
    out
}

/// A terminal window as an SVG.
fn svg(buf: &Buffer, title: &str) -> String {
    let (w, h) = size(buf);
    format!("{}{}</svg>\n", chrome(w, h, title), screen(buf, title))
}

/// Several screens in one window, shown one after another and looping, for
/// the top of the README. Each stays `hold` seconds and fades into the next.
fn tour(frames: &[(Buffer, String)], label: &str, hold: f32) -> String {
    let (w, h) = size(&frames[0].0);
    let n = frames.len() as f32;
    let total = hold * n;
    let fade = 0.4 / total * 100.0;
    let on = 100.0 / n;
    let mut out = chrome(w, h, label);
    // Without animation (a reader that has none), the first screen shows.
    out.push_str(&format!(
        "<style>.s{{opacity:0;animation:show {total}s infinite both}}.s0{{opacity:1}}\
         @keyframes show{{0%{{opacity:0}}{fade:.2}%{{opacity:1}}{on:.2}%{{opacity:1}}{:.2}%{{opacity:0}}100%{{opacity:0}}}}\
         @media (prefers-reduced-motion: reduce){{.s{{animation:none;opacity:0}}.s0{{opacity:1}}}}</style>\n",
        on + fade
    ));
    for (i, (buf, title)) in frames.iter().enumerate() {
        out.push_str(&format!(
            "<g class=\"s s{i}\" style=\"animation-delay:{:.1}s\"><rect x=\"1\" y=\"1\" width=\"{}\" height=\"{}\" rx=\"9\" fill=\"{BG}\"/>\n",
            i as f32 * hold,
            w - 2.0,
            h - 2.0
        ));
        // The title bar's dots stay; each screen brings its own title.
        out.push_str(&screen(buf, title));
        out.push_str("</g>\n");
    }
    out.push_str(DOTS);
    out.push_str("</svg>\n");
    out
}

fn draw(app: &App) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    app.hits.borrow_mut().clear();
    t.draw(|f| crate::ui::draw(f, app)).unwrap();
    t.backend().buffer().clone()
}

fn save(dir: &Path, name: &str, title: &str, app: &App) -> (Buffer, String) {
    let buf = draw(app);
    std::fs::write(dir.join(format!("{name}.svg")), svg(&buf, title)).unwrap();
    std::fs::write(dir.join(format!("{name}.json")), json(&buf)).unwrap();
    (buf, title.to_string())
}

/// An engine set like a well-stocked Mac's.
fn engines() -> crate::engines::Engines {
    let mut e = crate::engines::tests::full();
    let v = |t: &mut Option<Tool>, ver: &str| {
        if let Some(t) = t {
            t.version = ver.into();
        }
    };
    v(&mut e.ffmpeg, "7.1.1");
    v(&mut e.vips, "8.16.1");
    v(&mut e.gs, "10.05.0");
    v(&mut e.office, "25.2.3.2");
    v(&mut e.pandoc, "3.6.4");
    e.jpegoptim = Some(Tool { path: "/opt/homebrew/bin/jpegoptim".into(), version: "1.5.5".into() });
    e.encoders.insert("flac".into());
    e.pm = Some(crate::engines::Pm::Brew);
    e
}

/// A made-up trip folder: real files of the right kind and size.
fn folder(home: &Path) -> PathBuf {
    let dir = home.join("Pictures/trip");
    std::fs::create_dir_all(dir.join("raw")).unwrap();
    let files: [(&str, &[u8], u64); 9] = [
        ("IMG_2041.heic", b"\0\0\0\x18ftypheic\0\0\0\0mif1heic", 3_480_112),
        ("IMG_2042.heic", b"\0\0\0\x18ftypheic\0\0\0\0mif1heic", 3_812_554),
        ("trip.mov", b"\0\0\0\x14ftypqt  \0\0\0\0qt  ", 141_220_440),
        ("contract-scan.pdf", b"%PDF-1.7\n", 18_402_331),
        ("Quarterly report.docx", b"PK\x03\x04\x14\0\0\0", 284_120),
        ("budget-2026.xlsx", b"PK\x03\x04\x14\0\0\0", 96_400),
        ("pitch.pptx", b"PK\x03\x04\x14\0\0\0", 6_210_993),
        ("notes.md", b"# Trip notes\n\nDay one.\n", 0),
        ("voice-memo.wav", b"RIFF\x24\0\0\0WAVEfmt ", 31_752_044),
    ];
    for (name, head, size) in files {
        let p = dir.join(name);
        std::fs::write(&p, head).unwrap();
        if size > 0 {
            std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_len(size).unwrap();
        }
    }
    dir
}

fn facts(app: &mut App) {
    let set = |app: &mut App, name: &str, i: Info| {
        let p = app.browser.dir.join(name);
        let mut i = i;
        i.size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        app.infos.insert(p, i);
    };
    set(app, "IMG_2041.heic", Info { width: Some(4032), height: Some(3024), ..Default::default() });
    set(app, "IMG_2042.heic", Info { width: Some(4032), height: Some(3024), ..Default::default() });
    set(
        app,
        "trip.mov",
        Info {
            width: Some(3840),
            height: Some(2160),
            duration: Some(134.0),
            has_video: true,
            has_audio: true,
            ..Default::default()
        },
    );
    set(app, "contract-scan.pdf", Info { pages: Some(12), ..Default::default() });
    set(app, "Quarterly report.docx", Info::default());
    set(app, "budget-2026.xlsx", Info::default());
    set(app, "pitch.pptx", Info::default());
    set(app, "notes.md", Info { words: Some(1_204), ..Default::default() });
    set(app, "voice-memo.wav", Info { duration: Some(180.0), has_audio: true, ..Default::default() });
}

fn done(it: &Item, after: u64, engine: &str, dir: &Path, name: &str) -> ItemState {
    ItemState::Finished(Outcome::Done {
        output: dir.join(name),
        before: it.size(),
        after,
        engine: engine.into(),
        note: None,
    })
}

#[test]
#[ignore]
fn capture() {
    let Some(out) = std::env::var_os("REMOLD_CAPTURE").map(PathBuf::from) else { return };
    // The pictures draw slot 8 as a soft grey of the page's own.
    crate::theme::set_selection(Some(ratatui::style::Color::Indexed(8)));
    let _lock = crate::settings::TEST_CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(&out).unwrap();
    let home = tempfile::tempdir().unwrap();
    // SAFETY: this test holds the settings lock; the paths only shape `~`.
    unsafe {
        std::env::set_var("HOME", home.path());
        std::env::set_var("REMOLD_CONFIG_DIR", home.path().join(".config/remold"));
    }
    let dir = folder(home.path());
    let mut app = App::new(&dir, engines(), Settings::default(), Out::Beside);
    facts(&mut app);
    app.started = Instant::now() - Duration::from_secs(3);

    // The first-run setup.
    let mut s = Setup::new(&app.out);
    s.at = Instant::now() - Duration::from_secs(5);
    app.setup = Some(s.clone());
    save(&out, "setup-welcome", "remold — welcome", &app);
    s.step = Step::Engines;
    app.setup = Some(s.clone());
    save(&out, "setup-engines", "remold — on this computer", &app);
    s.step = Step::Output;
    app.setup = Some(s.clone());
    save(&out, "setup-output", "remold — where files go", &app);
    s.step = Step::Tour;
    app.setup = Some(s);
    save(&out, "setup-tour", "remold — how it works", &app);
    app.setup = None;

    // Files, with some ticked.
    let names = ["IMG_2041.heic", "IMG_2042.heic", "trip.mov", "Quarterly report.docx", "budget-2026.xlsx"];
    for n in names {
        app.picked.push(dir.join(n));
    }
    app.browser.sel = app.browser.entries.iter().position(|e| e.name == "Quarterly report.docx").unwrap();
    let files = save(&out, "files", "remold — ~/Pictures/trip", &app);

    // The plan.
    app.picked.clear();
    let all = [
        "IMG_2041.heic",
        "IMG_2042.heic",
        "trip.mov",
        "contract-scan.pdf",
        "Quarterly report.docx",
        "budget-2026.xlsx",
        "pitch.pptx",
        "voice-memo.wav",
    ];
    app.add_files(&all.iter().map(|n| dir.join(n)).collect::<Vec<_>>());
    app.note = None;
    app.screen = Screen::Plan;
    app.sel = 0;
    let plan = save(&out, "plan", "remold — plan", &app);
    app.sel = 4;
    app.open_picker(PickKind::Format);
    let picker = save(&out, "picker", "remold — format", &app);
    app.popup = None;
    app.sel = 5;
    app.open_picker(PickKind::Preset);
    save(&out, "picker-sheet", "remold — preset", &app);
    app.popup = None;

    // Converting.
    app.screen = Screen::Queue;
    app.fake_running = true;
    app.run_started = Some(Instant::now() - Duration::from_secs(41));
    let afters = [
        (612_400, "vips", "IMG_2041.webp"),
        (688_900, "vips", "IMG_2042.webp"),
        (24_880_112, "ffmpeg", "trip.mp4"),
        (1_912_500, "Ghostscript", "contract-scan-min.pdf"),
        (198_330, "LibreOffice", "Quarterly report.pdf"),
        (61_200, "LibreOffice", "budget-2026.pdf"),
        (2_380_400, "LibreOffice", "pitch.pdf"),
        (3_600_220, "ffmpeg", "voice-memo.m4a"),
    ];
    let snapshot = |app: &mut App, finished: usize| {
        let items = app.items.clone();
        for (i, it) in items.iter().enumerate() {
            app.items[i].engine = Some(afters[i].1.into());
            app.items[i].state = if i < finished {
                done(it, afters[i].0, afters[i].1, &dir, afters[i].2)
            } else if i == finished {
                ItemState::Running { frac: Some(0.62), stage: "encoding".into() }
            } else {
                ItemState::Waiting
            };
        }
    };
    snapshot(&mut app, 2);
    app.sel = 2;
    let queue = save(&out, "queue", "remold — converting", &app);
    snapshot(&mut app, 8);
    app.fake_running = false;
    app.finished_at = Some(Instant::now());
    app.sel = 2;
    let done_ = save(&out, "done", "remold — done", &app);

    // Settings and keys.
    app.popup = Some(Popup::Settings(0));
    save(&out, "settings", "remold — settings", &app);
    app.screen = Screen::Plan;
    app.popup = Some(Popup::Help);
    save(&out, "help", "remold — keys and mouse", &app);
    app.popup = Some(Popup::Doctor);
    save(&out, "doctor", "remold — doctor", &app);

    // The tour at the top of the README: pick, plan, convert, done.
    let frames = [files, plan, picker, queue, done_];
    std::fs::write(out.join("tour.svg"), tour(&frames, "remold: pick files, plan, convert", 3.2)).unwrap();
}
