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
    Doctor,
    /// Stop what's running and quit?
    Quit,
    /// The details of one item, by its place in the list.
    Log(usize),
    Picker(Picker),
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
    pub quit: bool,
    pub hits: RefCell<Vec<Hit>>,
    pub started: Instant,
    last_click: Option<(Instant, Act)>,
    /// When the queue finished, to say how long it took.
    pub finished_at: Option<Instant>,
    pub run_started: Option<Instant>,
}

impl App {
    pub fn new(dir: &Path, engines: Engines, settings: Settings, out: Out) -> Self {
        let (presets, preset_warn) = preset::load();
        App {
            screen: Screen::Files,
            popup: None,
            setup: None,
            engines: Arc::new(engines),
            presets,
            preset_warn,
            settings,
            out,
            browser: Browser::open(dir),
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
            quit: false,
            hits: RefCell::new(vec![]),
            started: Instant::now(),
            last_click: None,
            finished_at: None,
            run_started: None,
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
    }

    pub fn hit(&self, area: Rect, act: Act, popup: bool) {
        self.hits.borrow_mut().push(Hit { area, act, popup });
    }

    pub fn running(&self) -> bool {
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
        let id = preset::default_for(kind.family);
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
                "{skipped} file{} skipped: not an image, video, audio file or PDF",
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
        if self.finished_at.is_none() && self.screen == Screen::Queue && !self.running() {
            self.finished_at = Some(Instant::now());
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
            match route::check(it.kind, &it.recipe, &engines, &it.path) {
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
                        missing: route::check(it.kind, &r, &self.engines, &it.path).err().map(|m| m.why),
                        current: it.recipe.preset == p.id,
                    }
                })
                .collect(),
            PickKind::Format => Target::for_family(fam)
                .iter()
                .map(|t| {
                    let r = Recipe::custom(*t, fam);
                    let label = if fam == Family::Pdf && matches!(t, Target::Png | Target::Jpg) {
                        format!("{} pages", t.name())
                    } else {
                        t.name().to_string()
                    };
                    Pick {
                        label,
                        about: t.about(fam).into(),
                        value: PickValue::Format(*t),
                        missing: route::check(it.kind, &r, &self.engines, &it.path).err().map(|m| m.why),
                        current: it.recipe.target == *t,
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
        if self.setup.is_some() {
            crate::onboarding::key(self, k.code);
            return;
        }
        if let Some(p) = self.popup.clone() {
            self.popup_key(p, k.code);
            return;
        }
        match k.code {
            KeyCode::Char('?') => {
                self.popup = Some(Popup::Help);
                return;
            }
            KeyCode::Char('d') if self.screen != Screen::Queue || !self.running() => {
                self.popup = Some(Popup::Doctor);
                return;
            }
            KeyCode::Char('q') => {
                if self.running() {
                    self.popup = Some(Popup::Quit);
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

    fn files_key(&mut self, code: KeyCode) {
        let len = self.browser.entries.len();
        if Self::move_sel(&mut self.browser.sel, len, code) {
            self.look();
            return;
        }
        let cur = self.browser.entries.get(self.browser.sel).cloned();
        match code {
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Backspace => {
                if let Some(up) = self.browser.dir.parent().map(Path::to_path_buf) {
                    self.browser.enter(&up);
                    self.look();
                }
            }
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
                    self.say("Pick a file first: space ticks it, a ticks all here.");
                }
            }
            KeyCode::Char('r') => {
                self.browser.reload();
                self.say("Read the folder again.");
            }
            KeyCode::Esc if !self.picked.is_empty() => self.picked.clear(),
            _ => {}
        }
    }

    pub fn toggle_pick(&mut self, p: &Path) {
        if let Some(i) = self.picked.iter().position(|x| x == p) {
            self.picked.remove(i);
        } else {
            self.picked.push(p.to_path_buf());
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
            KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Char('-') | KeyCode::Char('_') => {
                let up = matches!(code, KeyCode::Char('+') | KeyCode::Char('='));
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
                        self.say(format!("{t} has no quality setting."));
                    }
                }
            }
            KeyCode::Char('m') => {
                if let Some(it) = self.items.get_mut(self.sel).filter(|i| i.kind.family == Family::Image) {
                    it.recipe.keep_metadata = !it.recipe.keep_metadata;
                    let words = if it.recipe.keep_metadata {
                        "Keeping the photo's metadata, location included."
                    } else {
                        "Removing metadata and location."
                    };
                    self.say(words);
                }
            }
            KeyCode::Char('o') => self.toggle_out(),
            KeyCode::Char('x') | KeyCode::Delete => {
                if self.sel < self.items.len() {
                    self.items.remove(self.sel);
                    self.sel = self.sel.min(self.items.len().saturating_sub(1));
                    if self.items.is_empty() {
                        self.screen = Screen::Files;
                    }
                }
            }
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('a') | KeyCode::Tab => {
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
                    self.popup = Some(Popup::Log(self.sel));
                }
            }
            KeyCode::Char('x') if running => {
                if let (Some(r), Some(it)) = (&self.runner, self.items.get(self.sel)) {
                    if matches!(it.state, ItemState::Finished(_)) {
                        self.say("That one's finished.");
                    } else {
                        r.cancel(it.id);
                    }
                }
            }
            KeyCode::Char('X') if running => {
                if let Some(r) = &self.runner {
                    r.cancel_all();
                }
                self.say("Stopping everything. Unfinished files are removed.");
            }
            KeyCode::Char('n') | KeyCode::Esc if !running => self.new_batch(),
            KeyCode::Char('r') if !running => self.try_again(),
            _ => {}
        }
    }

    fn popup_key(&mut self, p: Popup, code: KeyCode) {
        match p {
            Popup::Help | Popup::Log(_) => {
                if matches!(code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('?')) {
                    self.popup = None;
                }
            }
            Popup::Doctor => match code {
                KeyCode::Char('r') => {
                    self.engines = Arc::new(Engines::detect());
                    self.say("Checked again.");
                }
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('d') => self.popup = None,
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
                    KeyCode::Enter | KeyCode::Char('a') => {
                        let Some(choice) = pk.items.get(pk.sel) else { return };
                        if let Some(m) = &choice.missing {
                            self.say(format!("Can't here: {m}. d shows how to add it."));
                            return;
                        }
                        let v = choice.value.clone();
                        self.apply_pick(&v, code == KeyCode::Char('a'));
                    }
                    KeyCode::Esc | KeyCode::Char('q') => self.popup = None,
                    _ => {}
                }
            }
        }
    }

    fn mouse(&mut self, m: crossterm::event::MouseEvent) {
        let at =
            |h: &Hit| m.column >= h.area.x && m.column < h.area.right() && m.row >= h.area.y && m.row < h.area.bottom();
        let popup = self.popup.is_some();
        let hit = self.hits.borrow().iter().rev().find(|h| at(h) && (h.popup || !popup)).copied();
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let code = if matches!(m.kind, MouseEventKind::ScrollDown) { KeyCode::Down } else { KeyCode::Up };
                self.key(KeyEvent::new(code, KeyModifiers::NONE));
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
                self.click(h.act, double);
            }
            _ => {}
        }
    }

    fn click(&mut self, act: Act, double: bool) {
        match act {
            Act::Key(code) => self.key(KeyEvent::new(code, KeyModifiers::NONE)),
            Act::Card => {}
            Act::Pick(i) => {
                if self.setup.is_some() {
                    crate::onboarding::pick(self, i);
                } else if let Some(Popup::Picker(mut pk)) = self.popup.clone() {
                    pk.sel = i;
                    if pk.items.get(i).is_some_and(|c| c.missing.is_none()) {
                        let v = pk.items[i].value.clone();
                        self.apply_pick(&v, false);
                    } else {
                        self.popup = Some(Popup::Picker(pk));
                    }
                }
            }
            Act::Row(i) => match self.screen {
                Screen::Files => {
                    let again = self.browser.sel == i;
                    self.browser.sel = i;
                    self.look();
                    if let Some(e) = self.browser.entries.get(i).cloned() {
                        if e.is_dir && (again || double) {
                            self.browser.enter(&e.path);
                            self.look();
                        } else if !e.is_dir {
                            self.toggle_pick(&e.path);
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
                        self.popup = Some(Popup::Log(i));
                    }
                }
            },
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

fn spawn_input(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        loop {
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
    let mut last_tick = Instant::now();
    loop {
        app.hits.borrow_mut().clear();
        terminal.draw(|f| crate::ui::draw(f, &app))?;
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
        if app.quit {
            break;
        }
    }
    // Let cancelled jobs clean up their temp files before leaving.
    if let Some(r) = &app.runner {
        r.cancel_all();
        let until = Instant::now() + Duration::from_secs(5);
        while r.running() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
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

    const JPG: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0";
    const PDF: &[u8] = b"%PDF-1.7\n";

    pub fn folder() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("IMG_2041.jpg"), JPG).unwrap();
        std::fs::write(d.path().join("IMG_2042.jpg"), JPG).unwrap();
        std::fs::write(d.path().join("contract.pdf"), PDF).unwrap();
        std::fs::write(d.path().join("notes.txt"), b"hi").unwrap();
        std::fs::create_dir(d.path().join("raw")).unwrap();
        d
    }

    #[test]
    fn pick_files_and_plan_them() {
        let d = folder();
        let mut app = test_app(d.path());
        let s = screen(&app, 100, 24);
        assert!(s.contains("IMG_2041.jpg") && s.contains("contract.pdf"), "{s}");
        assert!(!s.contains("notes.txt"), "only what converts is listed");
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
        let text = format!("'{}' '{}'", d.path().join("IMG_2041.jpg").display(), d.path().join("notes.txt").display());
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
}
