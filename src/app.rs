//! The app's state and what each key and click does. Drawing is in ui.rs.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::DefaultTerminal;
use ratatui::layout::Rect;

use crate::engines::Engines;
use crate::files::{self, Browser};
use crate::info::{self, Info};
use crate::job::{self, Job, Outcome, Runner};
use crate::kind::{self, Family, Kind};
use crate::onboarding::Setup;
use crate::preset::{self, Preset, Recipe, Target, out_name};
use crate::route;
use crate::settings::{Out, Settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Files,
    Plan,
    Queue,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemState {
    Planned,
    Waiting,
    Running { frac: Option<f32>, stage: String },
    Finished(Outcome),
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: usize,
    pub path: PathBuf,
    pub kind: Kind,
    pub info: Option<Info>,
    pub recipe: Recipe,
    pub state: ItemState,
    pub engine: Option<String>,
}

impl Item {
    pub fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn size(&self) -> u64 {
        self.info.as_ref().map(|i| i.size).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickKind {
    Preset,
    Format,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PickValue {
    Preset(String),
    Format(Target),
}

#[derive(Debug, Clone)]
pub struct Pick {
    pub label: String,
    pub about: String,
    pub value: PickValue,
    /// Why it can't run here, if it can't.
    pub missing: Option<String>,
    pub current: bool,
    /// What choosing it would make, for its size estimate.
    pub recipe: Option<Recipe>,
}

#[derive(Debug, Clone)]
pub struct Picker {
    pub kind: PickKind,
    pub sel: usize,
    pub items: Vec<Pick>,
}

#[derive(Debug, Clone)]
pub enum Popup {
    Help,
    /// Your settings, with the row that's selected.
    Settings(usize),
    Doctor,
    /// Run this install line for you?
    Install(String),
    /// Stop what's running and quit?
    Quit,
    /// The details of one item, by its place in the list.
    Log(usize),
    Picker(Picker),
}

/// A part of a plan row that does something of its own when clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Target,
    Preset,
    Remove,
}

/// A list with a scroll bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Files,
    Plan,
    Queue,
    Popup,
}

/// What a click on part of the screen does. The drawing code marks these
/// areas as it draws, so a click always matches what's on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// A row in the current list.
    Row(usize),
    /// The same as pressing this key.
    Key(KeyCode),
    /// A choice in a popup or the setup.
    Pick(usize),
    /// Inside a popup, where a click does nothing.
    Card,
    /// A step in the header: go to that screen.
    Go(Screen),
    /// A folder in the path: go up this many folders.
    Up(usize),
    /// A kind of file to list, or all of them.
    Only(Option<Family>),
    /// Part of a plan row.
    Cell(usize, Cell),
    /// Stop this file in the queue.
    Stop(usize),
    /// A scroll bar: a click jumps to that place in the list.
    Track(List),
    /// A step of the first-run setup.
    SetupStep(usize),
}

/// How a note at the bottom of the screen reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Good,
    Warn,
    Bad,
}

#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub area: Rect,
    pub act: Act,
    pub popup: bool,
}

pub enum Msg {
    Input(Event),
    Probed { path: PathBuf, info: Info },
}

pub struct App {
    pub screen: Screen,
    pub popup: Option<Popup>,
    pub setup: Option<Setup>,
    pub engines: Arc<Engines>,
    pub presets: Vec<Preset>,
    pub preset_warn: Option<String>,
    pub settings: Settings,
    /// Where results go this time (`--out` wins over the setting).
    pub out: Out,
    pub browser: Browser,
    /// Files ticked in the browser, in the order you ticked them.
    pub picked: Vec<PathBuf>,
    pub items: Vec<Item>,
    pub sel: usize,
    next_id: usize,
    pub runner: Option<Runner>,
    probe_tx: Option<Sender<(PathBuf, Kind)>>,
    /// What's been read about files, by path.
    pub infos: HashMap<PathBuf, Info>,
    asked: std::collections::HashSet<PathBuf>,
    /// The last recipe you chose for each kind of file, for the next ones.
    chosen: HashMap<Family, Recipe>,
    pub note: Option<(String, Instant)>,
    pub tone: Tone,
    pub quit: bool,
    /// An install line you said yes to, run by the loop outside the screen.
    pub install: Option<String>,
    /// Where the mouse is, so what's under it can light up.
    pub hover: Option<(u16, u16)>,
    /// A drag across the file list ticks (or unticks) every row it passes.
    drag: Option<bool>,
    /// Typing a filter for the file list (after `/`).
    pub typing: bool,
    /// How far a long popup has scrolled, and how far it can (set as it's drawn).
    pub scroll: std::cell::Cell<usize>,
    pub scroll_max: std::cell::Cell<usize>,
    /// The terminal's title, as last set.
    pub title: String,
    pub hits: RefCell<Vec<Hit>>,
    pub started: Instant,
    last_click: Option<(Instant, Act)>,
    /// When the queue finished, to say how long it took.
    pub finished_at: Option<Instant>,
    pub run_started: Option<Instant>,
    /// Screens drawn in tests can look like they're converting.
    #[cfg(test)]
    pub fake_running: bool,
}

impl App {
    pub fn new(dir: &Path, engines: Engines, settings: Settings, out: Out) -> Self {
        let (presets, preset_warn) = preset::load();
        let browser = Browser::open_with(dir, settings.hidden);
        App {
            screen: Screen::Files,
            popup: None,
            setup: None,
            engines: Arc::new(engines),
            presets,
            preset_warn,
            settings,
            out,
            browser,
            picked: vec![],
            items: vec![],
            sel: 0,
            next_id: 0,
            runner: None,
            probe_tx: None,
            infos: HashMap::new(),
            asked: Default::default(),
            chosen: HashMap::new(),
            note: None,
            tone: Tone::Info,
            quit: false,
            install: None,
            hover: None,
            drag: None,
            typing: false,
            scroll: Default::default(),
            scroll_max: Default::default(),
            title: String::new(),
            hits: RefCell::new(vec![]),
            started: Instant::now(),
            last_click: None,
            finished_at: None,
            run_started: None,
            #[cfg(test)]
            fake_running: false,
        }
    }

    /// A background thread that reads file facts, one at a time.
    pub fn start_prober(&mut self, tx: Sender<Msg>) {
        type Req = (PathBuf, Kind);
        let (req_tx, req_rx): (Sender<Req>, Receiver<Req>) = channel();
        let engines = self.engines.clone();
        std::thread::spawn(move || {
            for (path, kind) in req_rx {
                let info = info::probe(&path, kind, &engines);
                if tx.send(Msg::Probed { path, info }).is_err() {
                    break;
                }
            }
        });
        self.probe_tx = Some(req_tx);
    }

    pub fn frame(&self) -> usize {
        (self.started.elapsed().as_millis() / 90) as usize
    }

    pub fn say(&mut self, s: impl Into<String>) {
        self.note = Some((s.into(), Instant::now()));
        self.tone = Tone::Info;
    }

    pub fn tell(&mut self, tone: Tone, s: impl Into<String>) {
        self.say(s);
        self.tone = tone;
    }

    /// Is the mouse over this area?
    pub fn hovered(&self, r: Rect) -> bool {
        self.hover.is_some_and(|(x, y)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
    }

    pub fn hit(&self, area: Rect, act: Act, popup: bool) {
        self.hits.borrow_mut().push(Hit { area, act, popup });
    }

    /// Ask before running the install line for what's missing.
    pub fn offer_install(&mut self) {
        if self.running() {
            self.tell(Tone::Warn, "Wait until the conversions finish, then install.");
            return;
        }
        match self.engines.install_all() {
            Some(cmd) => self.popup = Some(Popup::Install(cmd)),
            None if self.engines.pm.is_none_or(|p| p == crate::engines::Pm::Unknown) => {
                self.tell(Tone::Warn, "remold can't tell how to install tools on this computer.")
            }
            None => self.tell(Tone::Good, "Nothing to install: every engine is here."),
        }
    }

    pub fn running(&self) -> bool {
        #[cfg(test)]
        if self.fake_running {
            return true;
        }
        self.runner.as_ref().is_some_and(|r| r.running())
    }

    fn ask(&mut self, path: &Path, kind: Kind) {
        if self.infos.contains_key(path) || self.asked.contains(path) {
            return;
        }
        if let Some(tx) = &self.probe_tx {
            self.asked.insert(path.to_path_buf());
            let _ = tx.send((path.to_path_buf(), kind));
        }
    }

    /// Ask for the facts of the highlighted file, for the detail line.
    pub fn look(&mut self) {
        if self.screen == Screen::Files
            && let Some(e) = self.browser.entries.get(self.browser.sel)
            && let Some(k) = e.kind
        {
            let p = e.path.clone();
            self.ask(&p, k);
        }
    }

    pub fn recipe_for(&self, kind: Kind) -> Recipe {
        if let Some(r) = self.chosen.get(&kind.family)
            && Target::for_family(kind.family).contains(&r.target)
        {
            let mut r = r.clone();
            // A preset that keeps the format follows each file's own.
            if let Some(p) = self.presets.iter().find(|p| p.id == r.preset)
                && p.target.is_none()
            {
                r = p.recipe(kind);
            }
            return r;
        }
        let id = preset::default_for(kind);
        self.presets
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.recipe(kind))
            .unwrap_or_else(|| Recipe::custom(Target::for_family(kind.family)[0], kind.family))
    }

    /// Put files in the plan. Returns how many were added and skipped.
    pub fn add_files(&mut self, paths: &[PathBuf]) -> (usize, usize) {
        let mut added = 0;
        let mut skipped = 0;
        for p in paths {
            let p = crate::cli::absolute(p);
            if self.items.iter().any(|i| i.path == p) {
                continue;
            }
            let Some(kind) = kind::detect(&p) else {
                skipped += 1;
                continue;
            };
            let recipe = self.recipe_for(kind);
            let info = self.infos.get(&p).cloned();
            let id = self.next_id;
            self.next_id += 1;
            let mut item =
                Item { id, path: p.clone(), kind, info: None, recipe, state: ItemState::Planned, engine: None };
            if let Some(i) = info {
                self.set_info(&mut item, i);
            } else {
                self.ask(&p, kind);
            }
            self.items.push(item);
            added += 1;
        }
        if skipped > 0 {
            self.say(format!(
                "{skipped} file{} skipped: not something remold can convert",
                if skipped == 1 { "" } else { "s" }
            ));
        }
        (added, skipped)
    }

    fn set_info(&self, item: &mut Item, info: Info) {
        // A "video" with no picture is audio.
        if item.kind.family == Family::Video && !info.has_video && info.has_audio {
            item.kind = Kind { family: Family::Audio, ..item.kind };
            if !Target::for_family(Family::Audio).contains(&item.recipe.target) {
                item.recipe = self.recipe_for(item.kind);
            }
        }
        item.info = Some(info);
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Input(ev) => self.input(ev),
            Msg::Probed { path, info } => {
                self.asked.remove(&path);
                let mut items = std::mem::take(&mut self.items);
                for it in items.iter_mut().filter(|i| i.path == path && i.info.is_none()) {
                    self.set_info(it, info.clone());
                }
                self.items = items;
                self.infos.insert(path, info);
            }
        }
    }

    /// Take the runner's news.
    pub fn pump(&mut self) {
        let Some(r) = &self.runner else { return };
        let mut events = Vec::new();
        while let Ok(ev) = r.rx.try_recv() {
            events.push(ev);
        }
        for ev in events {
            match ev {
                job::Event::Started { id, engine } => {
                    if let Some(it) = self.items.iter_mut().find(|i| i.id == id) {
                        it.engine = Some(engine);
                        it.state = ItemState::Running { frac: None, stage: String::new() };
                    }
                }
                job::Event::Progress { id, frac, stage } => {
                    if let Some(it) = self.items.iter_mut().find(|i| i.id == id)
                        && !matches!(it.state, ItemState::Finished(_))
                    {
                        it.state = ItemState::Running { frac, stage };
                    }
                }
                job::Event::Finished { id, outcome } => {
                    if let Some(it) = self.items.iter_mut().find(|i| i.id == id) {
                        it.state = ItemState::Finished(outcome);
                    }
                }
            }
        }
        if self.finished_at.is_none() && self.runner.is_some() && !self.running() {
            let now = Instant::now();
            self.finished_at = Some(now);
            let long = self.run_started.is_some_and(|s| now.duration_since(s) >= Duration::from_secs(10));
            if long && self.settings.bell {
                ring();
            }
            let failed =
                self.items.iter().filter(|i| matches!(i.state, ItemState::Finished(Outcome::Failed { .. }))).count();
            if failed > 0 {
                self.tell(Tone::Warn, format!("Finished; {failed} didn't work. enter shows why, r tries again."));
            } else if self.items.iter().any(|i| matches!(i.state, ItemState::Finished(Outcome::Done { .. }))) {
                self.tell(Tone::Good, "All done. o opens the folder, y copies a path, n starts a new batch.");
            }
        }
    }

    pub fn tick(&mut self) {
        self.pump();
        if let Some((_, at)) = &self.note
            && at.elapsed() > Duration::from_secs(6)
        {
            self.note = None;
        }
    }

    // --------------------------------------------------------------- moves

    pub fn go_plan(&mut self) {
        let picked = std::mem::take(&mut self.picked);
        self.add_files(&picked);
        if self.items.is_empty() {
            self.say("Pick a file first: space ticks it.");
            return;
        }
        if self.items.iter().all(|i| !matches!(i.state, ItemState::Planned)) {
            // Everything here already ran: this is a new batch.
            self.items.retain(|i| matches!(i.state, ItemState::Planned));
        }
        self.screen = Screen::Plan;
        self.sel = self.sel.min(self.items.len().saturating_sub(1));
    }

    pub fn start(&mut self) {
        let mut jobs = Vec::new();
        let engines = self.engines.clone();
        for it in self.items.iter_mut().filter(|i| i.state == ItemState::Planned) {
            if it.info.is_none() {
                it.info = Some(info::probe(&it.path, it.kind, &engines));
            }
            match route::check(it.kind, &it.recipe, &engines) {
                Ok(_) => {
                    it.state = ItemState::Waiting;
                    jobs.push(Job {
                        id: it.id,
                        input: it.path.clone(),
                        kind: it.kind,
                        info: it.info.clone().unwrap_or_default(),
                        recipe: it.recipe.clone(),
                        out: self.out.clone(),
                    });
                }
                Err(m) => {
                    let why = match m.install {
                        Some(i) => format!("{}: {i}", m.why),
                        None => m.why,
                    };
                    it.state = ItemState::Finished(Outcome::Failed { why, log: vec![] });
                }
            }
        }
        self.screen = Screen::Queue;
        self.sel = 0;
        self.finished_at = None;
        self.run_started = Some(Instant::now());
        if jobs.is_empty() {
            self.say("Nothing can run here yet: d shows what to install.");
            return;
        }
        self.runner = Some(Runner::start(jobs, self.engines.clone(), self.settings.jobs()));
    }

    /// After a batch: back to the files for the next one.
    pub fn new_batch(&mut self) {
        self.items.clear();
        self.runner = None;
        self.sel = 0;
        self.screen = Screen::Files;
        self.browser.reload();
    }

    /// Put what didn't work back in the plan, to change and run again.
    pub fn try_again(&mut self) {
        let again: Vec<Item> = self
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i.state,
                    ItemState::Finished(Outcome::Failed { .. } | Outcome::Cancelled | Outcome::NoGain { .. })
                )
            })
            .cloned()
            .collect();
        if again.is_empty() {
            self.say("Everything worked: n starts a new batch.");
            return;
        }
        self.items = again
            .into_iter()
            .map(|mut i| {
                i.state = ItemState::Planned;
                i.engine = None;
                i
            })
            .collect();
        self.runner = None;
        self.sel = 0;
        self.screen = Screen::Plan;
    }

    pub fn open_picker(&mut self, kind: PickKind) {
        let Some(it) = self.items.get(self.sel) else { return };
        let fam = it.kind.family;
        let items: Vec<Pick> = match kind {
            PickKind::Preset => self
                .presets
                .iter()
                .filter(|p| p.applies(fam))
                .map(|p| {
                    let r = p.recipe(it.kind);
                    Pick {
                        label: p.name.clone(),
                        about: p.about.clone(),
                        value: PickValue::Preset(p.id.clone()),
                        missing: route::check(it.kind, &r, &self.engines).err().map(|m| m.why),
                        current: it.recipe.preset == p.id,
                        recipe: Some(r),
                    }
                })
                .collect(),
            PickKind::Format => Target::for_kind(it.kind)
                .into_iter()
                .map(|t| {
                    let r = Recipe::custom(t, fam);
                    let label = match (fam, t) {
                        (Family::Pdf, Target::Png | Target::Jpg) => format!("{} pages", t.name()),
                        (Family::Slides, Target::Png | Target::Jpg) => format!("{} slides", t.name()),
                        _ => t.name().to_string(),
                    };
                    Pick {
                        label,
                        about: t.about(fam).into(),
                        value: PickValue::Format(t),
                        missing: route::check(it.kind, &r, &self.engines).err().map(|m| m.why),
                        current: it.recipe.target == t,
                        recipe: Some(r),
                    }
                })
                .collect(),
        };
        let sel = items.iter().position(|p| p.current).unwrap_or(0);
        self.popup = Some(Popup::Picker(Picker { kind, sel, items }));
    }

    /// Use a choice for the selected file, or for every file of its kind.
    pub fn apply_pick(&mut self, value: &PickValue, all: bool) {
        let Some(fam) = self.items.get(self.sel).map(|i| i.kind.family) else { return };
        let mut count = 0;
        let mut last = None;
        for (i, it) in self.items.iter_mut().enumerate() {
            if it.state != ItemState::Planned || !(i == self.sel || (all && it.kind.family == fam)) {
                continue;
            }
            it.recipe = match value {
                PickValue::Preset(id) => match self.presets.iter().find(|p| &p.id == id) {
                    Some(p) => p.recipe(it.kind),
                    None => continue,
                },
                PickValue::Format(t) => {
                    let mut r = Recipe::custom(*t, it.kind.family);
                    // Keep a size you chose for images when only the format changes.
                    r.keep_metadata = it.recipe.keep_metadata;
                    r
                }
            };
            last = Some(it.recipe.clone());
            count += 1;
        }
        if let Some(r) = last {
            self.chosen.insert(fam, r.clone());
            let what = match value {
                PickValue::Preset(_) => r.preset_name.clone(),
                PickValue::Format(t) => t.name().into(),
            };
            if all && count > 1 {
                self.say(format!("{what} for all {count} {}.", fam.plural()));
            }
        }
        self.popup = None;
    }

    fn toggle_out(&mut self) {
        self.out = match &self.out {
            Out::Beside => Out::Folder,
            Out::Folder => Out::Beside,
            Out::Dir(_) => Out::Beside,
        };
        self.settings.out = self.out.clone();
        let _ = self.settings.save();
        let w = self.out.words();
        self.say(format!("Results go {w}."));
    }

    /// Where an item's result would go now.
    pub fn planned_path(&self, it: &Item) -> PathBuf {
        let (name, _) = out_name(&it.path, it.kind, &it.recipe);
        job::planned(&self.out.dir_for(&it.path), &name, &it.path)
    }

    fn quit_now(&mut self) {
        if let Some(r) = &self.runner {
            r.cancel_all();
        }
        self.quit = true;
    }

    // --------------------------------------------------------------- input

    pub fn input(&mut self, ev: Event) {
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.key(k),
            Event::Mouse(m) => self.mouse(m),
            Event::Paste(text) => self.paste(&text),
            _ => {}
        }
    }

    fn paste(&mut self, text: &str) {
        let paths: Vec<PathBuf> =
            files::parse_paths(text, &self.browser.dir).into_iter().filter(|p| p.exists()).collect();
        if paths.is_empty() || self.screen == Screen::Queue || self.setup.is_some() {
            self.say("Paste or drop files here to add them.");
            return;
        }
        let (dirs, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| p.is_dir());
        if files.is_empty()
            && let Some(d) = dirs.first()
        {
            self.browser.enter(d);
            self.screen = Screen::Files;
            return;
        }
        let (n, skipped) = self.add_files(&files);
        if n > 0 {
            self.screen = Screen::Plan;
            if skipped == 0 {
                self.say(format!("Added {n} file{}.", if n == 1 { "" } else { "s" }));
            }
        }
    }

    fn key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && matches!(k.code, KeyCode::Char('c')) {
            self.quit_now();
            return;
        }
        if let Some(p @ Popup::Install(_)) = self.popup.clone() {
            self.popup_key(p, k.code);
            return;
        }
        if self.setup.is_some() {
            crate::onboarding::key(self, k.code);
            return;
        }
        if let Some(p) = self.popup.clone() {
            self.popup_key(p, k.code);
            return;
        }
        if self.typing && self.screen == Screen::Files {
            self.filter_key(k.code);
            return;
        }
        match k.code {
            KeyCode::Char('?') => {
                self.open(Popup::Help);
                return;
            }
            KeyCode::Char(',') => {
                self.open(Popup::Settings(0));
                return;
            }
            KeyCode::Char('d') if self.screen != Screen::Queue || !self.running() => {
                self.open(Popup::Doctor);
                return;
            }
            KeyCode::Char('q') => {
                if self.running() {
                    self.open(Popup::Quit);
                } else {
                    self.quit = true;
                }
                return;
            }
            _ => {}
        }
        match self.screen {
            Screen::Files => self.files_key(k.code),
            Screen::Plan => self.plan_key(k.code),
            Screen::Queue => self.queue_key(k.code),
        }
    }

    fn open(&mut self, p: Popup) {
        self.scroll.set(0);
        self.popup = Some(p);
    }

    fn move_sel(sel: &mut usize, len: usize, code: KeyCode) -> bool {
        if len == 0 {
            return false;
        }
        let page = 10;
        *sel = match code {
            KeyCode::Up | KeyCode::Char('k') => sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => (*sel + 1).min(len - 1),
            KeyCode::PageUp => sel.saturating_sub(page),
            KeyCode::PageDown => (*sel + page).min(len - 1),
            KeyCode::Home | KeyCode::Char('g') => 0,
            KeyCode::End | KeyCode::Char('G') => len - 1,
            _ => return false,
        };
        true
    }

    /// Keys while typing a filter: letters narrow the list, enter or an
    /// arrow goes back to the list, esc clears it.
    fn filter_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char(c) => {
                self.browser.filter.push(c);
                self.browser.apply();
            }
            KeyCode::Backspace => {
                if self.browser.filter.pop().is_none() {
                    self.typing = false;
                }
                self.browser.apply();
            }
            KeyCode::Esc => {
                self.typing = false;
                self.browser.filter.clear();
                self.browser.apply();
            }
            KeyCode::Enter | KeyCode::Tab => self.typing = false,
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                self.typing = false;
                self.files_key(code);
            }
            _ => {}
        }
        self.look();
    }

    /// The next kind of file to list on its own, then all of them again.
    fn cycle_only(&mut self) {
        let kinds: Vec<Family> = self.browser.counts.iter().map(|(f, _)| *f).collect();
        self.browser.only = match self.browser.only {
            None => kinds.first().copied(),
            Some(f) => kinds.iter().position(|k| *k == f).and_then(|i| kinds.get(i + 1)).copied(),
        };
        self.browser.apply();
        self.look();
    }

    fn files_key(&mut self, code: KeyCode) {
        let len = self.browser.entries.len();
        if Self::move_sel(&mut self.browser.sel, len, code) {
            self.look();
            return;
        }
        let cur = self.browser.entries.get(self.browser.sel).cloned();
        match code {
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Backspace => self.up(1),
            KeyCode::Right | KeyCode::Char('l') if cur.as_ref().is_some_and(|e| e.is_dir) => {
                self.browser.enter(&cur.unwrap().path);
                self.look();
            }
            KeyCode::Enter => match cur {
                Some(e) if e.is_dir => {
                    self.browser.enter(&e.path);
                    self.look();
                }
                Some(e) => {
                    if !self.picked.contains(&e.path) {
                        self.picked.push(e.path);
                    }
                    self.go_plan();
                }
                None => {}
            },
            KeyCode::Char(' ') => {
                if let Some(e) = cur.filter(|e| !e.is_dir) {
                    self.toggle_pick(&e.path);
                    Self::move_sel(&mut self.browser.sel, len, KeyCode::Down);
                    self.look();
                }
            }
            KeyCode::Char('a') => {
                let here: Vec<PathBuf> = self.browser.files().map(|e| e.path.clone()).collect();
                if here.is_empty() {
                    return;
                }
                if here.iter().all(|p| self.picked.contains(p)) {
                    self.picked.retain(|p| !here.contains(p));
                } else {
                    for p in here {
                        if !self.picked.contains(&p) {
                            self.picked.push(p);
                        }
                    }
                }
            }
            KeyCode::Tab | KeyCode::Char('n') => {
                if !self.picked.is_empty() || !self.items.is_empty() {
                    self.go_plan();
                } else {
                    self.say("Pick a file first: space or a click ticks it, a ticks all here.");
                }
            }
            KeyCode::Char('/') => {
                self.typing = true;
            }
            KeyCode::Char('f') => self.cycle_only(),
            KeyCode::Char('.') => {
                self.settings.hidden = !self.settings.hidden;
                self.browser.hidden = self.settings.hidden;
                self.browser.reload();
                let _ = self.settings.save();
                self.say(if self.settings.hidden { "Showing hidden files." } else { "Hiding hidden files." });
            }
            KeyCode::Char('~') => {
                if let Some(h) = crate::settings::home() {
                    self.browser.enter(&h);
                    self.look();
                }
            }
            KeyCode::Char('r') => {
                self.browser.reload();
                self.say("Read the folder again.");
            }
            KeyCode::Esc if !self.browser.filter.is_empty() || self.browser.only.is_some() => {
                self.browser.filter.clear();
                self.browser.only = None;
                self.browser.apply();
            }
            KeyCode::Esc if !self.picked.is_empty() => {
                self.picked.clear();
                self.say("Unticked everything.");
            }
            _ => {}
        }
    }

    /// Go up `n` folders.
    fn up(&mut self, n: usize) {
        let mut d = self.browser.dir.clone();
        for _ in 0..n {
            match d.parent() {
                Some(p) => d = p.to_path_buf(),
                None => break,
            }
        }
        if d != self.browser.dir {
            self.browser.enter(&d);
            self.look();
        }
    }

    pub fn toggle_pick(&mut self, p: &Path) {
        if let Some(i) = self.picked.iter().position(|x| x == p) {
            self.picked.remove(i);
        } else {
            self.picked.push(p.to_path_buf());
        }
    }

    fn set_pick(&mut self, p: &Path, on: bool) {
        let has = self.picked.iter().any(|x| x == p);
        if on && !has {
            self.picked.push(p.to_path_buf());
        } else if !on && has {
            self.picked.retain(|x| x != p);
        }
    }

    fn nudge(&mut self, up: bool) {
        if let Some(it) = self.items.get_mut(self.sel) {
            let fam = it.kind.family;
            if it.recipe.nudge(up, fam) {
                if it.recipe.preset != "custom" && !it.recipe.preset_name.ends_with("(changed)") {
                    it.recipe.preset_name = format!("{} (changed)", it.recipe.preset_name);
                }
                let r = it.recipe.clone();
                self.chosen.insert(fam, r);
            } else {
                let t = it.recipe.target.name();
                self.say(format!("{t} has no quality to change."));
            }
        }
    }

    fn drop_item(&mut self, i: usize) {
        if i < self.items.len() {
            let name = self.items[i].name();
            self.items.remove(i);
            self.sel = self.sel.min(self.items.len().saturating_sub(1));
            if self.items.is_empty() {
                self.screen = Screen::Files;
                self.say("The plan is empty: pick some files.");
            } else {
                self.say(format!("Dropped {name} from the plan; the file itself is untouched."));
            }
        }
    }

    fn plan_key(&mut self, code: KeyCode) {
        if Self::move_sel(&mut self.sel, self.items.len(), code) {
            return;
        }
        match code {
            KeyCode::Enter | KeyCode::Char('s') => self.start(),
            KeyCode::Char('p') => self.open_picker(PickKind::Preset),
            KeyCode::Char('t') | KeyCode::Char('f') => self.open_picker(PickKind::Format),
            KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Right => self.nudge(true),
            KeyCode::Char('-') | KeyCode::Char('_') | KeyCode::Left => self.nudge(false),
            KeyCode::Char('m') => {
                let has = |i: &&mut Item| matches!(i.kind.family, Family::Image | Family::Video);
                if let Some(it) = self.items.get_mut(self.sel).filter(has) {
                    it.recipe.keep_metadata = !it.recipe.keep_metadata;
                    let words = match (it.kind.family, it.recipe.keep_metadata) {
                        (Family::Image, true) => "Keeping the photo's metadata, location included.",
                        (Family::Image, false) => "Removing metadata and location.",
                        (_, true) => "Keeping where it was filmed.",
                        (_, false) => "Removing where it was filmed.",
                    };
                    self.say(words);
                } else {
                    self.say("Only photos and videos have a location to keep or remove.");
                }
            }
            KeyCode::Char('o') => self.toggle_out(),
            KeyCode::Char('x') | KeyCode::Delete | KeyCode::Backspace => self.drop_item(self.sel),
            KeyCode::Esc | KeyCode::Char('a') | KeyCode::Tab => {
                self.screen = Screen::Files;
                self.look();
            }
            _ => {}
        }
    }

    fn queue_key(&mut self, code: KeyCode) {
        if Self::move_sel(&mut self.sel, self.items.len(), code) {
            return;
        }
        let running = self.running();
        match code {
            KeyCode::Enter => {
                if self.sel < self.items.len() {
                    self.open(Popup::Log(self.sel));
                }
            }
            KeyCode::Char('x') if running => self.stop(self.sel),
            KeyCode::Char('X') if running => {
                if let Some(r) = &self.runner {
                    r.cancel_all();
                }
                self.tell(Tone::Warn, "Stopping everything. Unfinished files are removed.");
            }
            KeyCode::Char('y') => self.copy_output(),
            KeyCode::Char('o') => self.show_output(),
            KeyCode::Char('n') | KeyCode::Esc if !running => self.new_batch(),
            KeyCode::Char('r') if !running => self.try_again(),
            _ => {}
        }
    }

    fn stop(&mut self, i: usize) {
        if let (Some(r), Some(it)) = (&self.runner, self.items.get(i)) {
            if matches!(it.state, ItemState::Finished(_)) {
                self.say("That one's finished.");
            } else {
                r.cancel(it.id);
                let n = it.name();
                self.tell(Tone::Warn, format!("Stopping {n}."));
            }
        }
    }

    /// The selected result's path, or why there isn't one.
    fn output(&self) -> Option<PathBuf> {
        match self.items.get(self.sel).map(|i| &i.state) {
            Some(ItemState::Finished(Outcome::Done { output, .. })) => Some(output.clone()),
            _ => None,
        }
    }

    /// Put the result's path on the clipboard, through the terminal (OSC
    /// 52), which works over SSH too.
    fn copy_output(&mut self) {
        match self.output() {
            Some(p) => {
                copy(&p.to_string_lossy());
                self.tell(Tone::Good, format!("Copied {}", crate::settings::tilde(&p)));
            }
            None => self.say("Pick a finished file to copy its path."),
        }
    }

    /// Open the folder that holds the result, in the file manager.
    fn show_output(&mut self) {
        let Some(p) = self.output() else {
            self.say("Pick a finished file to show it in its folder.");
            return;
        };
        let dir = if p.is_dir() { p.clone() } else { p.parent().map(Path::to_path_buf).unwrap_or_default() };
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        let ok = std::process::Command::new(opener)
            .arg(&dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok();
        if ok {
            self.tell(Tone::Good, format!("Opened {}", crate::settings::tilde(&dir)));
        } else {
            self.tell(Tone::Warn, "There's no file manager here: y copies the path instead.");
        }
    }

    /// How many lines a popup has, to stop scrolling past its end.
    fn popup_scroll(&mut self, down: bool) {
        let s = self.scroll.get();
        self.scroll.set(if down { (s + 1).min(self.scroll_max.get()) } else { s.saturating_sub(1) });
    }

    fn popup_key(&mut self, p: Popup, code: KeyCode) {
        match p {
            Popup::Help | Popup::Log(_) => match code {
                KeyCode::Down | KeyCode::Char('j') => self.popup_scroll(true),
                KeyCode::Up | KeyCode::Char('k') => self.popup_scroll(false),
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('?') => self.popup = None,
                _ => {}
            },
            Popup::Settings(sel) => self.settings_key(sel, code),
            Popup::Doctor => match code {
                KeyCode::Char('r') => {
                    self.engines = Arc::new(Engines::detect());
                    self.tell(Tone::Good, "Checked again.");
                }
                KeyCode::Char('y') => {
                    if let Some(all) = self.engines.install_all() {
                        copy(&all);
                        self.tell(Tone::Good, "Copied the install line.");
                    }
                }
                KeyCode::Char('i') => self.offer_install(),
                KeyCode::Down | KeyCode::Char('j') => self.popup_scroll(true),
                KeyCode::Up | KeyCode::Char('k') => self.popup_scroll(false),
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('d') => self.popup = None,
                _ => {}
            },
            Popup::Install(cmd) => match code {
                KeyCode::Enter | KeyCode::Char('y') => {
                    self.popup = None;
                    self.install = Some(cmd);
                }
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('q') => {
                    self.popup = if self.setup.is_some() { None } else { Some(Popup::Doctor) };
                }
                _ => {}
            },
            Popup::Quit => match code {
                KeyCode::Char('y') => self.quit_now(),
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('q') => self.popup = None,
                _ => {}
            },
            Popup::Picker(mut pk) => {
                if Self::move_sel(&mut pk.sel, pk.items.len(), code) {
                    self.popup = Some(Popup::Picker(pk));
                    return;
                }
                match code {
                    KeyCode::Enter | KeyCode::Char('a') => self.choose(&pk, pk.sel, code == KeyCode::Char('a')),
                    KeyCode::Esc | KeyCode::Char('q') => self.popup = None,
                    _ => {}
                }
            }
        }
    }

    fn choose(&mut self, pk: &Picker, i: usize, all: bool) {
        let Some(choice) = pk.items.get(i) else { return };
        if let Some(m) = &choice.missing {
            self.tell(Tone::Warn, format!("Can't here: {m}. d shows how to add it."));
            self.popup = Some(Popup::Picker(Picker { sel: i, ..pk.clone() }));
            return;
        }
        let v = choice.value.clone();
        self.apply_pick(&v, all);
    }

    pub const SETTINGS: usize = 5;

    fn settings_key(&mut self, sel: usize, code: KeyCode) {
        let mut sel = sel;
        if Self::move_sel(&mut sel, Self::SETTINGS, code) {
            self.popup = Some(Popup::Settings(sel));
            return;
        }
        match code {
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right | KeyCode::Char('l') => self.change_setting(sel, true),
            KeyCode::Left | KeyCode::Char('h') => self.change_setting(sel, false),
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char(',') => self.popup = None,
            _ => {}
        }
    }

    /// Change setting `i`, forward or back, and keep it.
    pub fn change_setting(&mut self, i: usize, fwd: bool) {
        match i {
            0 => {
                self.toggle_out();
                return;
            }
            1 => {
                // 0 is "pick for me".
                let n = self.settings.jobs as i32 + if fwd { 1 } else { -1 };
                self.settings.jobs = n.rem_euclid(9) as usize;
            }
            2 => self.settings.bell = !self.settings.bell,
            3 => {
                self.settings.hidden = !self.settings.hidden;
                self.browser.hidden = self.settings.hidden;
                self.browser.reload();
            }
            _ => {
                self.popup = None;
                self.setup = Some(Setup::new(&self.out));
                return;
            }
        }
        match self.settings.save() {
            Ok(()) => self.tell(Tone::Good, "Saved."),
            Err(e) => self.tell(Tone::Bad, format!("Couldn't save the settings: {e}")),
        }
    }

    fn mouse(&mut self, m: crossterm::event::MouseEvent) {
        let at =
            |h: &Hit| m.column >= h.area.x && m.column < h.area.right() && m.row >= h.area.y && m.row < h.area.bottom();
        let popup = self.popup.is_some();
        let hit = self.hits.borrow().iter().rev().find(|h| at(h) && (h.popup || !popup)).copied();
        self.hover = Some((m.column, m.row));
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = matches!(m.kind, MouseEventKind::ScrollDown);
                match &self.popup {
                    Some(Popup::Help | Popup::Doctor | Popup::Log(_)) => self.popup_scroll(down),
                    _ => {
                        let code = if down { KeyCode::Down } else { KeyCode::Up };
                        let typing = std::mem::replace(&mut self.typing, false);
                        self.key(KeyEvent::new(code, KeyModifiers::NONE));
                        self.typing = typing && self.popup.is_none();
                    }
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let Some(h) = hit else {
                    // A click outside a popup closes it.
                    if popup && !matches!(self.popup, Some(Popup::Quit)) {
                        self.popup = None;
                    }
                    return;
                };
                let double =
                    self.last_click.is_some_and(|(t, a)| a == h.act && t.elapsed() < Duration::from_millis(400));
                self.last_click = Some((Instant::now(), h.act));
                if let Act::Track(list) = h.act {
                    self.track(list, h.area, m.row);
                    return;
                }
                self.click(h.act, double);
            }
            MouseEventKind::Down(MouseButton::Right) => {
                // A right click on a plan row opens its formats; elsewhere it
                // closes a popup.
                if popup {
                    if !matches!(self.popup, Some(Popup::Quit)) {
                        self.popup = None;
                    }
                    return;
                }
                if let Some(Hit { act: Act::Row(i) | Act::Cell(i, _), .. }) = hit
                    && self.screen == Screen::Plan
                    && self.setup.is_none()
                {
                    self.sel = i;
                    self.open_picker(PickKind::Format);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => match hit.map(|h| h.act) {
                Some(Act::Track(list)) => {
                    if let Some(h) = hit {
                        self.track(list, h.area, m.row);
                    }
                }
                Some(Act::Row(i)) if self.screen == Screen::Files && !popup && self.setup.is_none() => {
                    if let (Some(on), Some(e)) = (self.drag, self.browser.entries.get(i).cloned())
                        && !e.is_dir
                    {
                        self.set_pick(&e.path, on);
                        self.browser.sel = i;
                    }
                }
                _ => {}
            },
            MouseEventKind::Up(_) => self.drag = None,
            _ => {}
        }
    }

    /// A click or drag on a scroll bar: jump to that place in the list.
    fn track(&mut self, list: List, area: Rect, row: u16) {
        let frac = (row.saturating_sub(area.y)) as f32 / (area.height.max(2) - 1) as f32;
        let to = |len: usize| ((frac.clamp(0.0, 1.0) * len.saturating_sub(1) as f32).round()) as usize;
        match list {
            List::Files => {
                self.browser.sel = to(self.browser.entries.len());
                self.look();
            }
            List::Plan | List::Queue => self.sel = to(self.items.len()),
            List::Popup => match &mut self.popup {
                Some(Popup::Picker(pk)) => pk.sel = to(pk.items.len()),
                Some(_) => self.scroll.set(to(self.scroll_max.get() + 1)),
                None => {}
            },
        }
    }

    fn click(&mut self, act: Act, double: bool) {
        match act {
            Act::Key(code) => self.key(KeyEvent::new(code, KeyModifiers::NONE)),
            Act::Card | Act::Track(_) => {}
            // Leaving a batch that's running would lose sight of it.
            Act::Go(_) if self.running() => {
                self.tell(Tone::Warn, "Still converting: wait, or stop everything with X first.")
            }
            Act::Go(s) => match s {
                Screen::Files => {
                    self.popup = None;
                    self.screen = Screen::Files;
                    self.look();
                }
                Screen::Plan if !self.items.is_empty() || !self.picked.is_empty() => {
                    if self.screen == Screen::Queue && !self.running() {
                        self.try_again();
                        if self.screen != Screen::Plan {
                            self.screen = Screen::Plan;
                        }
                    } else if self.screen != Screen::Queue {
                        self.go_plan();
                    }
                }
                Screen::Queue if self.runner.is_some() => self.screen = Screen::Queue,
                _ => {}
            },
            Act::Up(n) => self.up(n),
            Act::Only(f) => {
                self.browser.only = if self.browser.only == f { None } else { f };
                self.browser.apply();
                self.look();
            }
            Act::Cell(i, cell) => {
                self.sel = i;
                match cell {
                    Cell::Target => self.open_picker(PickKind::Format),
                    Cell::Preset => self.open_picker(PickKind::Preset),
                    Cell::Remove => self.drop_item(i),
                }
            }
            Act::Stop(i) => {
                self.sel = i;
                self.stop(i);
            }
            Act::SetupStep(n) => crate::onboarding::go(self, n),
            Act::Pick(i) => {
                if self.setup.is_some() {
                    crate::onboarding::pick(self, i);
                } else if let Some(Popup::Settings(_)) = self.popup {
                    self.popup = Some(Popup::Settings(i));
                    self.change_setting(i, true);
                    if self.setup.is_none() && self.popup.is_some() {
                        self.popup = Some(Popup::Settings(i));
                    }
                } else if let Some(Popup::Picker(pk)) = self.popup.clone() {
                    self.choose(&pk, i, false);
                }
            }
            Act::Row(i) => match self.screen {
                Screen::Files => {
                    let again = self.browser.sel == i;
                    self.browser.sel = i;
                    self.typing = false;
                    self.look();
                    if let Some(e) = self.browser.entries.get(i).cloned() {
                        if e.is_dir && (again || double) {
                            self.browser.enter(&e.path);
                            self.look();
                        } else if !e.is_dir {
                            self.toggle_pick(&e.path);
                            self.drag = Some(self.picked.contains(&e.path));
                        }
                    }
                }
                Screen::Plan => {
                    let again = self.sel == i;
                    self.sel = i;
                    if again || double {
                        self.open_picker(PickKind::Preset);
                    }
                }
                Screen::Queue => {
                    let again = self.sel == i;
                    self.sel = i;
                    if again || double {
                        self.open(Popup::Log(i));
                    }
                }
            },
        }
    }

    /// How far the whole batch is, 0 to 1: each running file counts for
    /// what it's done so far.
    pub fn progress(&self) -> f32 {
        let part: f32 = self
            .items
            .iter()
            .map(|i| match &i.state {
                ItemState::Finished(_) => 1.0,
                ItemState::Running { frac: Some(f), .. } => *f,
                _ => 0.0,
            })
            .sum();
        part / self.items.len().max(1) as f32
    }

    /// Every finished file was media being made smaller, so "saved" means
    /// something.
    pub fn media_only(&self) -> bool {
        self.items.iter().all(|i| !i.kind.family.is_office() && i.recipe.target != Target::Txt)
    }

    /// The terminal's title: how the batch is going, so it shows in a tab.
    pub fn title_now(&self) -> String {
        if self.running() {
            let done = self.items.iter().filter(|i| matches!(i.state, ItemState::Finished(_))).count();
            format!("remold · {:.0}% · {done} of {}", self.progress() * 100.0, self.items.len())
        } else if self.screen == Screen::Queue && self.runner.is_some() {
            "remold · done".into()
        } else {
            "remold".into()
        }
    }

    /// Totals of what's done: (files, before, after).
    pub fn totals(&self) -> (usize, u64, u64) {
        self.items.iter().fold((0, 0, 0), |(n, b, a), it| match &it.state {
            ItemState::Finished(Outcome::Done { before, after, .. }) => (n + 1, b + before, a + after),
            _ => (n, b, a),
        })
    }
}

// ------------------------------------------------------------------ loop

/// While an install runs in the terminal, the input thread stops reading, so
/// every key goes to the package manager.
static INPUT_PAUSED: AtomicBool = AtomicBool::new(false);
static INPUT_IDLE: AtomicBool = AtomicBool::new(false);

fn spawn_input(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        loop {
            if INPUT_PAUSED.load(Ordering::SeqCst) {
                INPUT_IDLE.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            match crossterm::event::poll(Duration::from_millis(50)) {
                Ok(true) => {
                    let Ok(ev) = crossterm::event::read() else { continue };
                    if tx.send(Msg::Input(ev)).is_err() {
                        break;
                    }
                }
                Ok(false) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    });
}

fn ring() {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = out.write_all(b"\x07");
    let _ = out.flush();
}

/// Set the terminal's title (and remember the one it had: push and pop are
/// xterm's, and terminals without them ignore them).
pub fn title(t: &str) {
    let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::SetTitle(t));
}

pub fn push_title() {
    use std::io::Write;
    let _ = std::io::stdout().write_all(b"\x1b[22;0t");
}

pub fn pop_title() {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = out.write_all(b"\x1b[23;0t");
    let _ = out.flush();
}

/// Put text on the clipboard through the terminal (OSC 52): it works over
/// SSH, and terminals that don't allow it ignore it.
pub fn copy(text: &str) {
    use std::io::Write;
    let b64 = base64(text.as_bytes());
    let mut out = std::io::stdout();
    let _ = write!(out, "\x1b]52;c;{b64}\x07");
    let _ = out.flush();
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

static MOUSE: AtomicBool = AtomicBool::new(false);

pub fn mouse_on() {
    let mouse = std::env::var_os("REMOLD_NO_MOUSE").is_none_or(|v| v.is_empty());
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);
    if mouse && crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture).is_ok() {
        MOUSE.store(true, Ordering::SeqCst);
    }
}

pub fn mouse_off() {
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
    if MOUSE.swap(false, Ordering::SeqCst) {
        let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture);
    }
}

/// Leave the screen, run the install line you said yes to in this terminal
/// (so sudo, Homebrew and winget can ask what they need), then come back and
/// look for the engines again.
fn run_install(terminal: &mut DefaultTerminal, app: &mut App, cmd: &str) -> anyhow::Result<()> {
    use std::io::Write;
    INPUT_IDLE.store(false, Ordering::SeqCst);
    INPUT_PAUSED.store(true, Ordering::SeqCst);
    let until = Instant::now() + Duration::from_millis(500);
    while !INPUT_IDLE.load(Ordering::SeqCst) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    mouse_off();
    ratatui::restore();
    let before = Family::ALL.iter().filter(|f| app.engines.ready(**f)).count();
    let mut out = std::io::stdout();
    writeln!(
        out,
        "\n\x1b[1mremold\x1b[0m is installing what's missing. Your package manager may ask for your password."
    )?;
    writeln!(out, "\x1b[33m$ {cmd}\x1b[0m\n")?;
    out.flush()?;
    let mut shell = if cfg!(windows) {
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-Command", cmd]);
        c
    } else {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", cmd]);
        c
    };
    let status = shell.status();
    match &status {
        Ok(s) if s.success() => writeln!(out, "\n\x1b[32m✓\x1b[0m done")?,
        Ok(s) => writeln!(out, "\n\x1b[31m✗\x1b[0m stopped with exit code {}", s.code().unwrap_or(-1))?,
        Err(e) => writeln!(out, "\n\x1b[31m✗\x1b[0m couldn't start it: {e}")?,
    }
    write!(out, "Press Enter to go back to remold. ")?;
    out.flush()?;
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    crossterm::terminal::enable_raw_mode()?;
    crossterm::execute!(out, crossterm::terminal::EnterAlternateScreen)?;
    mouse_on();
    terminal.clear()?;
    INPUT_PAUSED.store(false, Ordering::SeqCst);
    app.engines = Arc::new(Engines::detect());
    let after = Family::ALL.iter().filter(|f| app.engines.ready(**f)).count();
    match (status.is_ok_and(|s| s.success()), after) {
        (_, 7) => app.tell(Tone::Good, "Installed. Everything works on this computer now."),
        (true, n) if n > before => app.tell(Tone::Good, format!("Installed. {n} of 7 kinds of file work now.")),
        (true, n) => {
            app.tell(Tone::Warn, format!("The install finished, but still {n} of 7 work. Open a new terminal, then r."))
        }
        (false, _) => app.tell(Tone::Bad, "The install didn't finish. Its output is in your terminal's scrollback."),
    }
    Ok(())
}

pub fn run(terminal: &mut DefaultTerminal, mut app: App) -> anyhow::Result<()> {
    let (tx, rx) = channel();
    spawn_input(tx.clone());
    app.start_prober(tx);
    app.look();
    // Read the facts of files already in the plan.
    let pending: Vec<(PathBuf, Kind)> =
        app.items.iter().filter(|i| i.info.is_none()).map(|i| (i.path.clone(), i.kind)).collect();
    for (p, k) in pending {
        app.ask(&p, k);
    }
    crate::cli::catch_signals();
    let result = watch(terminal, &mut app, &rx);
    // Let cancelled jobs clean up their temp files before leaving, also when
    // the window was closed.
    if let Some(r) = &app.runner {
        r.cancel_all();
        let until = Instant::now() + Duration::from_secs(5);
        while r.running() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    if crate::cli::stopped() { Ok(()) } else { result }
}

/// Draw, and take what comes, until it's time to go.
fn watch(terminal: &mut DefaultTerminal, app: &mut App, rx: &Receiver<Msg>) -> anyhow::Result<()> {
    let mut last_tick = Instant::now();
    loop {
        let t = app.title_now();
        if t != app.title {
            title(&t);
            app.title = t;
        }
        app.hits.borrow_mut().clear();
        terminal.draw(|f| crate::ui::draw(f, app))?;
        match rx.recv_timeout(Duration::from_millis(90)) {
            Ok(msg) => {
                app.handle(msg);
                while let Ok(msg) = rx.try_recv() {
                    app.handle(msg);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
        if last_tick.elapsed() >= Duration::from_millis(90) {
            app.tick();
            last_tick = Instant::now();
        }
        if let Some(cmd) = app.install.take() {
            run_install(terminal, app, &cmd)?;
        }
        if app.quit || crate::cli::stopped() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engines::tests::full;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    pub fn test_app(dir: &Path) -> App {
        App::new(dir, full(), Settings::default(), Out::Beside)
    }

    pub fn screen(app: &App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        app.hits.borrow_mut().clear();
        t.draw(|f| crate::ui::draw(f, app)).unwrap();
        let buf = t.backend().buffer();
        (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }

    pub fn press(app: &mut App, code: KeyCode) {
        app.input(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    /// Where `text` is on the screen, as (column, row).
    pub fn find(s: &str, text: &str) -> (u16, u16) {
        for (y, line) in s.lines().enumerate() {
            if let Some(b) = line.find(text) {
                return (line[..b].chars().count() as u16, y as u16);
            }
        }
        panic!("{text:?} not on screen:\n{s}");
    }

    pub fn click(app: &mut App, x: u16, y: u16) {
        app.input(Event::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    pub fn mouse(app: &mut App, kind: MouseEventKind, x: u16, y: u16) {
        app.input(Event::Mouse(crossterm::event::MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    const JPG: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0";
    const PDF: &[u8] = b"%PDF-1.7\n";

    pub fn folder() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("IMG_2041.jpg"), JPG).unwrap();
        std::fs::write(d.path().join("IMG_2042.jpg"), JPG).unwrap();
        std::fs::write(d.path().join("contract.pdf"), PDF).unwrap();
        std::fs::write(d.path().join("notes.log"), b"hi").unwrap();
        std::fs::create_dir(d.path().join("raw")).unwrap();
        d
    }

    #[test]
    fn pick_files_and_plan_them() {
        let d = folder();
        let mut app = test_app(d.path());
        let s = screen(&app, 100, 24);
        assert!(s.contains("IMG_2041.jpg") && s.contains("contract.pdf"), "{s}");
        assert!(!s.contains("notes.log"), "only what converts is listed");
        // "..", raw/, contract.pdf, then the photos.
        assert_eq!(app.browser.sel, 2, "starts on the first file");
        app.browser.sel = 3;
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.picked.len(), 2);
        press(&mut app, KeyCode::Tab);
        assert_eq!(app.screen, Screen::Plan);
        assert_eq!(app.items.len(), 2);
        assert_eq!(app.items[0].recipe.preset, "web-image");
        let s = screen(&app, 100, 24);
        assert!(s.contains("Web image") && s.contains("webp"), "{s}");
    }

    #[test]
    fn a_preset_can_go_to_every_file_of_its_kind() {
        let d = folder();
        let mut app = test_app(d.path());
        app.add_files(&[d.path().join("IMG_2041.jpg"), d.path().join("IMG_2042.jpg"), d.path().join("contract.pdf")]);
        app.screen = Screen::Plan;
        press(&mut app, KeyCode::Char('p'));
        let Some(Popup::Picker(pk)) = &app.popup else { panic!() };
        let i = pk.items.iter().position(|p| p.value == PickValue::Preset("fit-10mb".into())).unwrap();
        app.popup = Some(Popup::Picker(Picker { sel: i, ..pk.clone() }));
        press(&mut app, KeyCode::Char('a'));
        assert_eq!(app.items[0].recipe.preset, "fit-10mb");
        assert_eq!(app.items[1].recipe.preset, "fit-10mb");
        assert_eq!(app.items[2].recipe.preset, "email-pdf", "only images changed");
        // The next image added gets the same.
        std::fs::write(d.path().join("IMG_3.jpg"), JPG).unwrap();
        app.add_files(&[d.path().join("IMG_3.jpg")]);
        assert_eq!(app.items[3].recipe.preset, "fit-10mb");
    }

    #[test]
    fn quality_and_format_change_in_the_plan() {
        let d = folder();
        let mut app = test_app(d.path());
        app.add_files(&[d.path().join("IMG_2041.jpg")]);
        app.screen = Screen::Plan;
        press(&mut app, KeyCode::Char('-'));
        assert_eq!(app.items[0].recipe.quality, 75);
        assert!(app.items[0].recipe.preset_name.ends_with("(changed)"));
        press(&mut app, KeyCode::Char('t'));
        let Some(Popup::Picker(pk)) = &app.popup else { panic!() };
        let i = pk.items.iter().position(|p| p.value == PickValue::Format(Target::Avif)).unwrap();
        app.popup = Some(Popup::Picker(Picker { sel: i, ..pk.clone() }));
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.items[0].recipe.target, Target::Avif);
        assert_eq!(app.items[0].recipe.preset, "custom");
    }

    #[test]
    fn pasted_paths_go_in_the_plan() {
        let d = folder();
        let mut app = test_app(d.path());
        let text = format!("'{}' '{}'", d.path().join("IMG_2041.jpg").display(), d.path().join("notes.log").display());
        app.input(Event::Paste(text));
        assert_eq!(app.screen, Screen::Plan);
        assert_eq!(app.items.len(), 1);
        assert!(app.note.as_ref().unwrap().0.contains("1 file skipped"));
    }

    #[test]
    fn clicking_a_row_picks_it() {
        let d = folder();
        let mut app = test_app(d.path());
        let s = screen(&app, 100, 24);
        let (x, y) = find(&s, "IMG_2042.jpg");
        click(&mut app, x, y);
        assert_eq!(app.picked, vec![d.path().join("IMG_2042.jpg")]);
    }

    #[test]
    fn quitting_while_converting_asks_first() {
        let d = folder();
        let mut app = test_app(d.path());
        app.add_files(&[d.path().join("IMG_2041.jpg")]);
        // A runner that never finishes: a job waiting on nothing.
        app.runner = Some(Runner::start(vec![], app.engines.clone(), 1));
        press(&mut app, KeyCode::Char('q'));
        assert!(app.quit, "nothing running: quits");
    }

    #[test]
    fn dragging_down_the_list_ticks_every_file_it_passes() {
        let d = folder();
        std::fs::write(d.path().join("report.docx"), b"PK\x03\x04").unwrap();
        let mut app = test_app(d.path());
        let s = screen(&app, 100, 24);
        let (x, y0) = find(&s, "IMG_2041.jpg");
        let (_, y1) = find(&s, "report.docx");
        click(&mut app, x, y0);
        for y in y0..=y1 {
            mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), x, y);
        }
        mouse(&mut app, MouseEventKind::Up(MouseButton::Left), x, y1);
        assert_eq!(app.picked.len(), 3, "{:?}", app.picked);
        // A drag that starts on a ticked file unticks.
        screen(&app, 100, 24);
        click(&mut app, x, y0);
        mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), x, y0 + 1);
        assert_eq!(app.picked.len(), 1);
    }

    #[test]
    fn the_path_chips_and_steps_are_buttons() {
        let d = folder();
        std::fs::create_dir(d.path().join("raw/day1")).unwrap();
        let mut app = test_app(&d.path().join("raw/day1"));
        let s = screen(&app, 110, 24);
        // `…/raw/day1`: clicking "raw" goes up one folder.
        let (x, y) = find(&s, &format!("{}raw", std::path::MAIN_SEPARATOR));
        click(&mut app, x + 1, y);
        assert_eq!(app.browser.dir, d.path().join("raw"));
        app.browser.enter(d.path());
        let s = screen(&app, 110, 24);
        let (x, y) = find(&s, "PDFs 1");
        click(&mut app, x, y);
        assert_eq!(app.browser.only, Some(Family::Pdf));
        assert_eq!(app.browser.files().count(), 1);
        let s = screen(&app, 110, 24);
        let (x, y) = find(&s, "All 3");
        click(&mut app, x, y);
        assert_eq!(app.browser.only, None);
        // The plan step is a button once there's something to plan.
        app.picked.push(d.path().join("contract.pdf"));
        let s = screen(&app, 110, 24);
        let (x, y) = find(&s, "② plan");
        click(&mut app, x, y);
        assert_eq!(app.screen, Screen::Plan);
        let s = screen(&app, 110, 24);
        let (x, y) = find(&s, "① files");
        click(&mut app, x, y);
        assert_eq!(app.screen, Screen::Files);
    }

    #[test]
    fn typing_a_filter_narrows_the_list() {
        let d = folder();
        let mut app = test_app(d.path());
        press(&mut app, KeyCode::Char('/'));
        assert!(app.typing);
        for c in "2042".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        // Letters went to the filter, not to the keys they'd otherwise be.
        assert_eq!(app.screen, Screen::Files);
        assert_eq!(app.browser.files().count(), 1);
        let s = screen(&app, 100, 24);
        assert!(s.contains("find 2042") && s.contains("1 of 3"), "{s}");
        press(&mut app, KeyCode::Enter);
        assert!(!app.typing && app.browser.entries[app.browser.sel].name == "IMG_2042.jpg");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.browser.files().count(), 3);
    }

    #[test]
    fn plan_cells_open_their_pickers_and_the_cross_drops_a_file() {
        let d = folder();
        let mut app = test_app(d.path());
        app.add_files(&[d.path().join("IMG_2041.jpg"), d.path().join("contract.pdf")]);
        app.screen = Screen::Plan;
        let s = screen(&app, 120, 30);
        let (x, y) = find(&s, "Email PDF");
        click(&mut app, x, y);
        assert_eq!(app.sel, 1);
        assert!(matches!(&app.popup, Some(Popup::Picker(p)) if p.kind == PickKind::Preset));
        // A click in the picker uses that choice.
        let s = screen(&app, 120, 30);
        let (x, y) = find(&s, "Grayscale PDF");
        click(&mut app, x, y);
        assert_eq!(app.items[1].recipe.preset, "gray-pdf");
        let s = screen(&app, 120, 30);
        let (x, y) = find(&s, "webp ");
        click(&mut app, x, y);
        assert!(matches!(&app.popup, Some(Popup::Picker(p)) if p.kind == PickKind::Format));
        app.popup = None;
        // Right-click: formats too.
        mouse(&mut app, MouseEventKind::Down(MouseButton::Right), 5, y);
        assert!(matches!(&app.popup, Some(Popup::Picker(p)) if p.kind == PickKind::Format));
        app.popup = None;
        let s = screen(&app, 120, 30);
        let (x, y) = find(&s, "✕");
        click(&mut app, x, y);
        assert_eq!(app.items.len(), 1);
        assert!(d.path().join("IMG_2041.jpg").exists(), "dropping from the plan leaves the file");
    }

    #[test]
    fn install_asks_first_and_only_runs_on_yes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        let mut e = full();
        e.gs = None;
        e.pm = Some(crate::engines::Pm::Brew);
        app.engines = Arc::new(e);
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('i'));
        let s = screen(&app, 100, 30);
        assert!(s.contains("install what's missing?") && s.contains("$ brew install ghostscript"), "{s}");
        assert!(app.install.is_none());
        // Not now: back to Doctor, nothing to run.
        press(&mut app, KeyCode::Esc);
        assert!(matches!(app.popup, Some(Popup::Doctor)) && app.install.is_none());
        press(&mut app, KeyCode::Char('i'));
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.install.as_deref(), Some("brew install ghostscript"));
        assert!(app.popup.is_none());
    }

    #[test]
    fn settings_change_with_a_click_and_are_kept() {
        let d = folder();
        let _lock = crate::settings::TEST_CONFIG.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = tempfile::tempdir().unwrap();
        // SAFETY: tests that read REMOLD_CONFIG_DIR set their own.
        unsafe { std::env::set_var("REMOLD_CONFIG_DIR", cfg.path()) };
        let mut app = test_app(d.path());
        press(&mut app, KeyCode::Char(','));
        let s = screen(&app, 100, 30);
        assert!(s.contains("Bell when done") && s.contains("pick for me"), "{s}");
        let (x, y) = find(&s, "Bell when done");
        click(&mut app, x, y);
        assert!(!app.settings.bell);
        assert!(matches!(app.popup, Some(Popup::Settings(2))));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert!(app.settings.hidden);
        let saved = Settings::load();
        assert!(!saved.bell && saved.hidden);
        press(&mut app, KeyCode::Esc);
        assert!(app.popup.is_none());
    }

    #[test]
    fn the_mouse_lights_what_it_is_over_and_scrolls_long_lists() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..60 {
            std::fs::write(d.path().join(format!("IMG_{i}.jpg")), JPG).unwrap();
        }
        let mut app = test_app(d.path());
        let s = screen(&app, 90, 20);
        assert!(s.contains('┃'), "a scroll bar: {s}");
        // A click near the bottom of the bar jumps near the end.
        let (x, y) = (0..90u16)
            .flat_map(|x| (0..20u16).map(move |y| (x, y)))
            .find(|&(x, y)| s.lines().nth(y as usize).and_then(|l| l.chars().nth(x as usize)) == Some('│'))
            .map(|(x, _)| (x, 15))
            .unwrap();
        click(&mut app, x, y);
        assert!(app.browser.sel > 40, "{}", app.browser.sel);
        mouse(&mut app, MouseEventKind::ScrollUp, 10, 8);
        assert!(app.browser.sel > 30);
        mouse(&mut app, MouseEventKind::Moved, 3, 19);
        assert_eq!(app.hover, Some((3, 19)));
        screen(&app, 90, 20);
    }
}
