//! Running conversions. Each job writes to a hidden temp file next to where
//! the output goes, checks it, and only then moves it to a name nothing
//! else has. Originals are opened for reading and never written. Every
//! engine runs in its own process group, so cancelling stops all of it.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::engines::Engines;
use crate::info::{self, Info};
use crate::kind::{Family, Kind};
use crate::preset::{Recipe, Target, bytes, fit_box, out_name};
use crate::route::{self, Progress, Rate, Step};
use crate::settings::Out;
use crate::table;

#[derive(Debug, Clone)]
pub struct Job {
    pub id: usize,
    pub input: PathBuf,
    pub kind: Kind,
    pub info: Info,
    pub recipe: Recipe,
    pub out: Out,
}

impl Job {
    /// Video and PDF work uses every core, so only one runs at a time.
    /// LibreOffice runs one at a time too: two at once share its settings.
    fn heavy(&self) -> bool {
        self.recipe.target.is_video()
            || self.recipe.target == Target::Gif
            || self.kind.family == Family::Pdf
            || self.kind.family.is_office()
    }

    /// Shrinking, not converting: a bigger result is thrown away.
    pub fn is_compress(&self) -> bool {
        if self.kind.family.is_office() || self.recipe.gray || self.recipe.target == Target::Txt {
            return false;
        }
        self.recipe.target.ext() == self.kind.format
            || self.recipe.fit.is_some()
            || (self.kind.family == Family::Pdf && self.recipe.target == Target::Pdf)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum Outcome {
    Done {
        output: PathBuf,
        before: u64,
        after: u64,
        engine: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// The result was bigger than the original, so it was thrown away.
    NoGain {
        before: u64,
        after: u64,
        engine: String,
    },
    Failed {
        why: String,
        #[serde(skip)]
        log: Vec<String>,
    },
    Cancelled,
}

#[derive(Debug)]
pub enum Event {
    Started { id: usize, engine: String },
    Progress { id: usize, frac: Option<f32>, stage: String },
    Finished { id: usize, outcome: Outcome },
}

/// One job's stop button.
#[derive(Debug, Default)]
pub struct Control {
    cancel: AtomicBool,
    /// The process group running now, or 0.
    pgid: AtomicI32,
}

impl Control {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        let pg = self.pgid.load(Ordering::SeqCst);
        if pg > 0 {
            kill_tree(pg);
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// Stop a step and everything it started.
#[cfg(unix)]
fn kill_tree(pg: i32) {
    // SAFETY: signalling a process group we started.
    unsafe {
        libc::killpg(pg, libc::SIGTERM);
    }
}

/// Windows has no process groups to signal; taskkill ends the process and
/// its children (LibreOffice's soffice.bin, for one).
#[cfg(windows)]
fn kill_tree(pid: i32) {
    let _ = crate::engines::quiet(&mut Command::new("taskkill"))
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// A counting semaphore, for "one heavy job at a time".
struct Gate {
    free: Mutex<usize>,
    cv: Condvar,
}

impl Gate {
    fn new(n: usize) -> Self {
        Gate { free: Mutex::new(n), cv: Condvar::new() }
    }
    fn take(&self) {
        let mut f = self.free.lock().unwrap();
        while *f == 0 {
            f = self.cv.wait(f).unwrap();
        }
        *f -= 1;
    }
    fn give(&self) {
        *self.free.lock().unwrap() += 1;
        self.cv.notify_one();
    }
}

pub struct Runner {
    pub rx: Receiver<Event>,
    controls: Vec<(usize, Arc<Control>)>,
    left: Arc<AtomicUsize>,
}

impl Runner {
    /// Start `jobs` on `workers` threads; events come on `rx`.
    pub fn start(jobs: Vec<Job>, engines: Arc<Engines>, workers: usize) -> Runner {
        let (tx, rx) = channel();
        let controls: Vec<(usize, Arc<Control>)> = jobs.iter().map(|j| (j.id, Arc::new(Control::default()))).collect();
        let left = Arc::new(AtomicUsize::new(jobs.len()));
        type Queue = Mutex<VecDeque<(Job, Arc<Control>)>>;
        let queue: Arc<Queue> =
            Arc::new(Mutex::new(jobs.into_iter().zip(controls.iter().map(|(_, c)| c.clone())).collect()));
        let heavy = Arc::new(Gate::new(1));
        for _ in 0..workers.max(1) {
            let (queue, heavy, engines, tx, left) =
                (queue.clone(), heavy.clone(), engines.clone(), tx.clone(), left.clone());
            std::thread::spawn(move || {
                loop {
                    let Some((job, ctl)) = queue.lock().unwrap().pop_front() else { break };
                    let id = job.id;
                    let outcome = if ctl.cancelled() {
                        Outcome::Cancelled
                    } else if job.heavy() {
                        heavy.take();
                        let o = run(&job, &engines, &tx, &ctl);
                        heavy.give();
                        o
                    } else {
                        run(&job, &engines, &tx, &ctl)
                    };
                    left.fetch_sub(1, Ordering::SeqCst);
                    let _ = tx.send(Event::Finished { id, outcome });
                }
            });
        }
        Runner { rx, controls, left }
    }

    pub fn cancel(&self, id: usize) {
        if let Some((_, c)) = self.controls.iter().find(|(i, _)| *i == id) {
            c.cancel();
        }
    }

    pub fn cancel_all(&self) {
        for (_, c) in &self.controls {
            c.cancel();
        }
    }

    pub fn running(&self) -> bool {
        self.left.load(Ordering::SeqCst) > 0
    }
}

// -------------------------------------------------------------------- run

pub(crate) enum Fail {
    Cancelled,
    Error(String),
}

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self {
        Fail::Error(e.to_string())
    }
}

/// What an engine prints, line by line. Names inside files (a font, a title)
/// can be in any encoding, and must not end the reading: an engine whose
/// output nobody reads is stopped by the system.
fn lines(from: impl std::io::Read) -> impl Iterator<Item = String> {
    BufReader::new(from).split(b'\n').map_while(Result::ok).map(|mut l| {
        if l.last() == Some(&b'\r') {
            l.pop();
        }
        String::from_utf8_lossy(&l).into_owned()
    })
}

/// One job's working state.
struct Ctx<'a> {
    job: &'a Job,
    e: &'a Engines,
    tx: &'a Sender<Event>,
    ctl: &'a Control,
    log: Vec<String>,
    /// Temp files and folders, removed at the end whatever happens.
    temps: Vec<PathBuf>,
    dir: PathBuf,
    /// Progress so far, and the share of the job the current step is.
    base: f32,
    share: f32,
    stage: String,
    sent: Instant,
    counter: usize,
    /// Pages a folder of page images should hold, once known.
    expect_pages: Option<u32>,
}

fn run(job: &Job, e: &Engines, tx: &Sender<Event>, ctl: &Control) -> Outcome {
    let dir = job.out.dir_for(&job.input);
    let mut cx = Ctx {
        job,
        e,
        tx,
        ctl,
        log: vec![],
        temps: vec![],
        dir,
        base: 0.0,
        share: 1.0,
        stage: String::new(),
        sent: Instant::now() - Duration::from_secs(1),
        counter: 0,
        expect_pages: job.info.pages,
    };
    let result = cx.convert();
    for t in cx.temps.iter().rev() {
        if t.is_dir() {
            let _ = std::fs::remove_dir_all(t);
        } else {
            let _ = std::fs::remove_file(t);
        }
    }
    match result {
        Ok(o) => o,
        Err(Fail::Cancelled) => Outcome::Cancelled,
        Err(Fail::Error(why)) => Outcome::Failed { why, log: std::mem::take(&mut cx.log) },
    }
}

impl Ctx<'_> {
    /// A temp path in the output folder: hidden, named for this job, with
    /// the extension the engine needs to see.
    fn temp(&mut self, ext: &str) -> PathBuf {
        self.counter += 1;
        let stem: String = self
            .job
            .input
            .file_stem()
            .map(|s| {
                s.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(40).collect()
            })
            .unwrap_or_default();
        let name = format!(".{stem}.remold-{}-{}-{}.{ext}", std::process::id(), self.job.id, self.counter);
        let p = self.dir.join(name.trim_end_matches('.'));
        self.temps.push(p.clone());
        p
    }

    /// A temp path as the engines get it: from inside the output folder, whose
    /// own name can hold signs they'd read as options.
    fn rel(&self, p: &Path) -> PathBuf {
        p.strip_prefix(&self.dir).map(Path::to_path_buf).unwrap_or_else(|_| p.to_path_buf())
    }

    fn progress(&mut self, frac: Option<f32>) {
        if self.sent.elapsed() < Duration::from_millis(150) && frac.is_some() {
            return;
        }
        self.sent = Instant::now();
        let f = frac.map(|f| (self.base + f.clamp(0.0, 1.0) * self.share).min(1.0));
        let _ = self.tx.send(Event::Progress { id: self.job.id, frac: f, stage: self.stage.clone() });
    }

    fn stage(&mut self, stage: impl Into<String>, share: f32) {
        self.stage = stage.into();
        self.share = share;
        self.progress(Some(0.0));
    }

    fn next(&mut self) {
        self.base = (self.base + self.share).min(1.0);
    }

    /// Run one step, reading its progress; its errors go to the log.
    fn exec(&mut self, step: &Step) -> Result<(), Fail> {
        if self.ctl.cancelled() {
            return Err(Fail::Cancelled);
        }
        self.log.push(format!("$ {}", step.line()));
        let mut cmd = Command::new(&step.program);
        cmd.args(&step.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Next to the output, so results can go by their plain temp names.
        cmd.current_dir(step.cwd.as_deref().unwrap_or(&self.dir));
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = crate::engines::quiet(&mut cmd)
            .spawn()
            .map_err(|err| Fail::Error(format!("couldn't start {}: {err}", step.program.display())))?;
        self.ctl.pgid.store(child.id() as i32, Ordering::SeqCst);
        // A cancel that came between the check and the spawn.
        if self.ctl.cancelled() {
            self.ctl.cancel();
        }
        let err_lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let stderr = child.stderr.take().expect("piped");
        let reader = {
            let err_lines = err_lines.clone();
            std::thread::spawn(move || {
                for line in lines(stderr) {
                    let mut l = err_lines.lock().unwrap();
                    l.push(line);
                    if l.len() > 60 {
                        l.remove(0);
                    }
                }
            })
        };
        let stdout = child.stdout.take().expect("piped");
        let mut said: Vec<String> = Vec::new();
        for line in lines(stdout) {
            if step.progress == Progress::None && !line.trim().is_empty() {
                // LibreOffice says what went wrong here, not on stderr.
                said.push(line.clone());
                if said.len() > 40 {
                    said.remove(0);
                }
            }
            match step.progress {
                Progress::Ffmpeg(total) if total > 0.0 => {
                    // out_time_us in new ffmpeg; out_time_ms is microseconds too.
                    if let Some(v) = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms="))
                        && let Ok(us) = v.trim().parse::<f64>()
                    {
                        self.progress(Some((us / 1e6 / total) as f32));
                    }
                }
                Progress::Pages(n) if n > 0 => {
                    if let Some(p) = line.strip_prefix("Page ").and_then(|p| p.trim().parse::<u32>().ok()) {
                        self.progress(Some(p.saturating_sub(1) as f32 / n as f32));
                    }
                }
                _ => {}
            }
        }
        let status = child.wait()?;
        self.ctl.pgid.store(0, Ordering::SeqCst);
        let _ = reader.join();
        let errs = std::mem::take(&mut *err_lines.lock().unwrap());
        let errs: Vec<String> = errs.into_iter().filter(|l| !noise(l)).collect();
        self.log.extend(said.into_iter().filter(|l| !noise(l)));
        self.log.extend(errs.iter().cloned());
        if self.ctl.cancelled() {
            return Err(Fail::Cancelled);
        }
        if !status.success() {
            let last = errs.iter().rev().find(|l| !l.trim().is_empty()).cloned().unwrap_or_default();
            let name = step.program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return Err(Fail::Error(match (last.trim(), status.code()) {
                ("", Some(code)) => format!("{name} stopped with exit code {code}"),
                // Killed from outside, most often for using all the memory.
                (_, None) => format!("{name} was stopped by the system; the computer may have run out of memory"),
                (last, _) => format!("{name}: {last}"),
            }));
        }
        self.progress(Some(1.0));
        Ok(())
    }

    fn started(&self, engine: &str) {
        let _ = self.tx.send(Event::Started { id: self.job.id, engine: engine.into() });
    }

    fn convert(&mut self) -> Result<Outcome, Fail> {
        let job = self.job;
        let engine = route::check(job.kind, &job.recipe, self.e).map_err(|m| {
            Fail::Error(match &m.install {
                Some(i) => format!("{}: {i}", m.why),
                None => m.why,
            })
        })?;
        self.started(engine);
        std::fs::create_dir_all(&self.dir)
            .map_err(|err| Fail::Error(format!("can't make {}: {err}", self.dir.display())))?;
        let before = std::fs::metadata(&job.input).map(|m| m.len()).unwrap_or(job.info.size);
        let t = job.recipe.target;
        if job.kind.family == Family::Pdf && info::pdf_locked(&job.input, self.e) {
            return Err(Fail::Error("it's locked with a password: save a copy without one, then try that".into()));
        }
        let (made, mut note) = match job.kind.family {
            Family::Image => self.image()?,
            Family::Video | Family::Audio if t.is_audio() => self.audio()?,
            Family::Video | Family::Audio if t == Target::Gif => {
                self.stage("picking the colours", 0.4);
                let colours = self.temp("png");
                self.exec(&route::gif_colours(self.e, &job.info, &job.recipe, &job.input, &self.rel(&colours)))?;
                self.next();
                self.stage("making the GIF", 0.6);
                let out = self.temp("gif");
                let (c, o) = (self.rel(&colours), self.rel(&out));
                self.exec(&route::gif(self.e, &job.info, &job.recipe, &job.input, &c, &o))?;
                (out, None)
            }
            Family::Video | Family::Audio => self.video()?,
            Family::Pdf if t == Target::Pdf => self.pdf()?,
            Family::Pdf if t == Target::Txt => {
                self.stage("reading the text", 1.0);
                let out = self.temp("txt");
                self.exec(&route::pdf_text(self.e, &job.input, &self.rel(&out)))?;
                (out, None)
            }
            Family::Pdf => self.pages(&job.input.clone())?,
            Family::Doc | Family::Sheet | Family::Slides => self.office()?,
        };
        if self.ctl.cancelled() {
            return Err(Fail::Cancelled);
        }
        self.stage("checking the result", 0.0);
        let is_dir = made.is_dir();
        let after = if is_dir { dir_size(&made) } else { std::fs::metadata(&made).map(|m| m.len()).unwrap_or(0) };
        self.verify(&made)?;
        // Under 1% saved isn't worth a second copy.
        if job.is_compress() && !is_dir && after as f64 > before as f64 * 0.99 {
            return Ok(Outcome::NoGain { before, after, engine: engine.into() });
        }
        if let Some(fit) = job.recipe.fit
            && after > fit
        {
            note = Some(format!("couldn't get under {}; this is the smallest it got", bytes(fit)));
        }
        let (name, _) = out_name(&job.input, job.kind, &job.recipe);
        let output = place(&made, &self.dir, &name, &job.input)?;
        self.temps.retain(|p| p != &made);
        Ok(Outcome::Done { output, before, after, engine: engine.into(), note })
    }

    // --------------------------------------------------------------- images

    fn image(&mut self) -> Result<(PathBuf, Option<String>), Fail> {
        let (job, e) = (self.job, self.e);
        let r = &job.recipe;
        let from = job.kind.format;
        let input = crate::engines::plain(&job.input);
        let frames = job.info.frames.unwrap_or(1);
        // What's left behind when only the first picture fits the format.
        let first_only = (frames > 1).then(|| match from {
            "tiff" => format!("only page 1 of {frames}; as a PDF it keeps them all"),
            _ => "only the first frame; WebP keeps it moving".into(),
        });
        match r.target {
            Target::Ico => {
                self.stage("making the icon", 1.0);
                let out = self.temp("ico");
                self.exec(&route::ico(e, &input, &self.rel(&out), &r.extra_args))?;
                return Ok((out, first_only));
            }
            Target::Pdf => {
                let pages = if from == "tiff" { frames } else { 1 };
                let out = self.image_pdf(&input, pages)?;
                return Ok((out, first_only.filter(|_| pages == 1)));
            }
            _ => {}
        }
        let ext = r.target.ext();
        let moves = frames > 1 && !job.info.scan && r.target == Target::Webp;
        let moving = if moves { route::animation_engine(e, from) } else { None };
        let en =
            moving.or_else(|| route::image_engine(e, from, ext)).ok_or(Fail::Error("no engine for this".into()))?;
        let pic = route::Pic {
            ext,
            q: r.quality,
            max_px: r.max_px,
            keep_meta: r.keep_metadata,
            page: 0,
            moving: moving.is_some(),
            extra: &r.extra_args,
        };
        let (out, note) = match r.fit {
            Some(fit) => self.fit_image(en, &input, &pic, fit, 1.0)?,
            None => {
                self.stage(format!("converting with {}", en.name()), 1.0);
                (self.picture(en, &input, &pic)?, None)
            }
        };
        if pic.moving && crate::frames::count(&out, "webp") != Some(frames) {
            return Err(Fail::Error(format!("{} couldn't keep all {frames} frames of the animation", en.name())));
        }
        Ok((out, first_only.filter(|_| !pic.moving).or(note)))
    }

    /// One image, converted and squeezed.
    fn picture(&mut self, en: route::Engine, input: &Path, pic: &route::Pic) -> Result<PathBuf, Fail> {
        let out = self.temp(pic.ext);
        self.exec(&route::image(self.e, en, input, &self.rel(&out), pic))?;
        self.squeeze(pic.ext, &out)?;
        Ok(out)
    }

    /// Fit under a size: lower the quality first, then the size.
    fn fit_image(
        &mut self,
        en: route::Engine,
        input: &Path,
        pic: &route::Pic,
        fit: u64,
        share: f32,
    ) -> Result<(PathBuf, Option<String>), Fail> {
        let info = &self.job.info;
        let (w, h) = fit_box(info.width.unwrap_or(4000), info.height.unwrap_or(4000), pic.max_px);
        let mut long = w.max(h);
        let start = if pic.q >= 100 { 85 } else { pic.q };
        let mut tries: Vec<(u8, Option<u32>)> = vec![(start, pic.max_px)];
        // PNG loses nothing, so it has no quality to lower.
        let mut q = start.saturating_sub(10);
        while q >= 45 && pic.ext != "png" {
            tries.push((q, pic.max_px));
            q -= 10;
        }
        while long > 480 {
            long = (long as f32 * 0.75) as u32;
            tries.push((start.min(70), Some(long)));
        }
        let base = self.base;
        let mut best: Option<(PathBuf, u64)> = None;
        let n = tries.len() as f32;
        for (i, (q, px)) in tries.into_iter().enumerate() {
            let smaller = px.filter(|_| px != pic.max_px);
            let quality = if pic.ext == "png" { String::new() } else { format!("quality {q}") };
            let what = match smaller {
                Some(px) if quality.is_empty() => format!("{px} px"),
                Some(px) => format!("{quality} at {px} px"),
                None if quality.is_empty() => "the full size".into(),
                None => quality.clone(),
            };
            self.base = base + share * i as f32 / n;
            self.stage(format!("trying {what}"), share / n);
            let out = self.picture(en, input, &route::Pic { q, max_px: px, ..pic.clone() })?;
            let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(u64::MAX);
            if best.as_ref().is_none_or(|(_, b)| size < *b) {
                best = Some((out, size));
            }
            if size <= fit {
                let (out, _) = best.unwrap();
                let note = (i > 0).then(|| match smaller {
                    Some(px) if quality.is_empty() => format!("resized to {px} px to fit"),
                    Some(px) => format!("{quality}, resized to {px} px to fit"),
                    None => format!("{quality} to fit"),
                });
                return Ok((out, note));
            }
        }
        let (out, _) = best.ok_or(Fail::Error("nothing came out".into()))?;
        Ok((out, None))
    }

    /// An image as a PDF page, or a scanned TIFF as all its pages.
    fn image_pdf(&mut self, input: &Path, pages: u32) -> Result<PathBuf, Fail> {
        let (job, e) = (self.job, self.e);
        let r = &job.recipe;
        let mut jpgs: Vec<(PathBuf, u32)> = Vec::new();
        let long = job.info.width.unwrap_or(0).max(job.info.height.unwrap_or(0));
        let resize = r.max_px.is_some_and(|m| long > m);
        let engine = route::image_engine(e, job.kind.format, "jpg");
        if job.kind.format == "jpg" && !resize && r.fit.is_none() && (r.quality >= 90 || engine.is_none()) {
            // A photo goes in as it is, without its metadata, and its page is
            // turned the way the photo was taken.
            let bytes = std::fs::read(&job.input)?;
            let turn = |o: u16| [(1, 0), (3, 180), (6, 90), (8, 270)].iter().find(|(n, _)| *n == o).map(|(_, t)| *t);
            if let Some(h) = crate::jpeg::head(&bytes)
                && let Some(turn) = turn(h.orientation).or(engine.is_none().then_some(0))
                && (!h.wide || engine.is_none())
                && let Some(clean) = if r.keep_metadata { Some(bytes.clone()) } else { crate::jpeg::strip(&bytes) }
            {
                let tmp = self.temp("jpg");
                std::fs::write(&tmp, clean)?;
                jpgs.push((self.rel(&tmp), turn));
            }
        }
        if jpgs.is_empty() {
            let en = engine.ok_or(Fail::Error("can't read it".into()))?;
            let each = 0.7 / pages as f32;
            for page in 0..pages {
                self.base = each * page as f32;
                self.stage(
                    if pages > 1 { format!("preparing page {}", page + 1) } else { "preparing the image".into() },
                    each,
                );
                let pic = route::Pic {
                    ext: "jpg",
                    q: r.quality,
                    max_px: r.max_px,
                    keep_meta: r.keep_metadata,
                    page,
                    moving: false,
                    extra: &r.extra_args,
                };
                let jpg = match r.fit {
                    // What the PDF around the pictures needs, set aside.
                    Some(fit) => {
                        let room = fit.saturating_sub(4_000).max(fit / 2) / pages as u64;
                        self.fit_image(en, input, &pic, room, each)?.0
                    }
                    None => self.picture(en, input, &pic)?,
                };
                jpgs.push((self.rel(&jpg), 0));
            }
            self.base = 0.7;
        }
        self.stage("making the PDF", 0.3);
        let out = self.temp("pdf");
        self.exec(&route::jpegs_to_pdf(e, &jpgs, &self.rel(&out)))?;
        Ok(out)
    }

    /// The lossless extra pass, when the tool is there.
    fn squeeze(&mut self, ext: &str, file: &Path) -> Result<(), Fail> {
        if let Some(step) = route::optimize(self.e, ext, &self.rel(file)) {
            // It's only a bonus: a failure keeps the file as it was.
            match self.exec(&step) {
                Err(Fail::Cancelled) => return Err(Fail::Cancelled),
                Err(Fail::Error(e)) => self.log.push(format!("(skipped the extra squeeze: {e})")),
                Ok(()) => {}
            }
        }
        Ok(())
    }

    // ----------------------------------------------------------- video, audio

    fn audio(&mut self) -> Result<(PathBuf, Option<String>), Fail> {
        let job = self.job;
        let r = &job.recipe;
        if !job.info.has_audio && job.info.duration.is_some() && job.kind.family == Family::Video {
            return Err(Fail::Error("this video has no sound".into()));
        }
        let mut kbps = r.kbps.unwrap_or(r.target.default_kbps(r.mono));
        if let (Some(fit), Some(d)) = (r.fit, job.info.duration.filter(|d| *d > 0.0)) {
            // Containers add a little; aim 10% under.
            let room = (fit as f64 * 8.0 * 0.9 / d / 1000.0) as u32;
            if room < 24 {
                return Err(Fail::Error(format!("too long to fit under {} even at the lowest quality", bytes(fit))));
            }
            kbps = kbps.min(room).max(24);
        }
        self.stage("converting the sound", 1.0);
        let out = self.temp(r.target.ext());
        self.exec(&route::audio(self.e, &job.info, r, kbps, &job.input, &self.rel(&out)))?;
        Ok((out, None))
    }

    fn video(&mut self) -> Result<(PathBuf, Option<String>), Fail> {
        let (job, e) = (self.job, self.e);
        let r = &job.recipe;
        let ext = r.target.ext();
        let Some(fit) = r.fit else {
            self.stage("encoding", 1.0);
            let out = self.temp(ext);
            self.exec(&route::video(e, &job.info, r, &job.input, &self.rel(&out), &Rate::Quality, r.max_px))?;
            return Ok((out, None));
        };
        let d =
            job.info.duration.filter(|d| *d > 0.0).ok_or(Fail::Error("can't read how long this video is".into()))?;
        let audio = if job.info.has_audio { r.kbps.unwrap_or(128) } else { 0 };
        let mut total = fit as f64 * 8.0 * 0.95 / d / 1000.0;
        // More than the original has only makes a bigger file.
        total = total.min((job.info.size as f64 * 8.0 / d / 1000.0).max(400.0));
        let mut note = None;
        for attempt in 0..2 {
            let mut audio = audio;
            if total < 600.0 && audio > 0 {
                audio = 64;
            }
            let v = (total - audio as f64) as u32;
            if v < 100 {
                return Err(Fail::Error(format!(
                    "too long to fit under {}: that leaves under 100 kbps for the picture",
                    bytes(fit)
                )));
            }
            // A low bitrate looks better at a smaller size.
            let lines = match v {
                0..800 => Some(480),
                800..1800 => Some(720),
                1800..4000 => Some(1080),
                _ => None,
            };
            let max = match (lines, r.max_px) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let mut rr = r.clone();
            rr.kbps = Some(audio.max(32));
            let out = self.temp(ext);
            let two_pass = route::video_encoder(e, r.target, true).is_some_and(|en| en.starts_with("lib"));
            if two_pass {
                let log = self.temp("log");
                // The encoder leaves its notes next to that name.
                for suffix in ["-0.log", "-0.log.mbtree", "-0.log.temp", "-0.log.mbtree.temp"] {
                    let mut p = log.as_os_str().to_owned();
                    p.push(suffix);
                    self.temps.push(PathBuf::from(p));
                }
                self.base = 0.0;
                self.stage(if attempt == 0 { "pass 1 of 2" } else { "pass 1 of 2, a bit smaller" }, 0.35);
                self.exec(&route::video(
                    e,
                    &job.info,
                    &rr,
                    &job.input,
                    &self.rel(&out),
                    &Rate::Pass(1, v, self.rel(&log)),
                    max,
                ))?;
                self.next();
                self.stage("pass 2 of 2", 0.65);
                self.exec(&route::video(
                    e,
                    &job.info,
                    &rr,
                    &job.input,
                    &self.rel(&out),
                    &Rate::Pass(2, v, self.rel(&log)),
                    max,
                ))?;
            } else {
                self.base = 0.0;
                self.stage("encoding", 1.0);
                self.exec(&route::video(e, &job.info, &rr, &job.input, &self.rel(&out), &Rate::Bitrate(v), max))?;
            }
            let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            if size <= fit || attempt == 1 {
                if let Some(m) = max.filter(|m| job.info.width.unwrap_or(0).min(job.info.height.unwrap_or(0)) > *m) {
                    note = Some(format!("{v} kbps at {m}p to fit"));
                }
                return Ok((out, note));
            }
            total *= fit as f64 / size as f64 * 0.97;
        }
        unreachable!()
    }

    // --------------------------------------------------------------------- PDF

    fn pdf(&mut self) -> Result<(PathBuf, Option<String>), Fail> {
        let (job, e) = (self.job, self.e);
        let r = &job.recipe;
        let levels = route::pdf_levels(r.quality, r.fit.is_some());
        let n = levels.len() as f32;
        let mut best: Option<(PathBuf, u64, &str)> = None;
        for (i, level) in levels.iter().enumerate() {
            self.base = i as f32 / n;
            let words = level_words(level);
            self.stage(format!("rewriting at {words}"), 1.0 / n);
            let out = self.temp("pdf");
            self.exec(&route::pdf(e, level, r.gray, job.info.pages, &job.input, &self.rel(&out), &r.extra_args))?;
            // qpdf's lossless pass, kept only when it helps.
            let mut out = out;
            if let Some(q) = e.qpdf.as_ref().map(|_| self.temp("pdf")) {
                let step = route::qpdf(e, &self.rel(&out), &self.rel(&q)).expect("qpdf");
                if self.exec(&step).is_ok()
                    && std::fs::metadata(&q).map(|m| m.len()).unwrap_or(u64::MAX)
                        < std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0)
                {
                    out = q;
                }
            }
            let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(u64::MAX);
            if best.as_ref().is_none_or(|(_, b, _)| size < *b) {
                best = Some((out, size, words));
            }
            if r.fit.is_none_or(|f| size <= f) {
                break;
            }
        }
        let (out, size, words) = best.ok_or(Fail::Error("nothing came out".into()))?;
        let note = match r.fit {
            Some(f) if size > f => Some(format!("couldn't get under {}; smallest was {}", bytes(f), bytes(size))),
            Some(_) if words != level_words(levels[0]) => Some(format!("images at {words} to fit")),
            _ => None,
        };
        Ok((out, note))
    }

    fn pages(&mut self, pdf: &Path) -> Result<(PathBuf, Option<String>), Fail> {
        let job = self.job;
        let dir = self.temp("d");
        std::fs::create_dir_all(&dir)?;
        let what = if job.kind.family == Family::Slides { "drawing the slides" } else { "drawing the pages" };
        self.stage(what, self.share);
        let ext = job.recipe.target.ext();
        let name = if job.kind.family == Family::Slides { "slide" } else { "page" };
        self.exec(&route::pages(self.e, ext, job.recipe.quality, self.expect_pages, pdf, &self.rel(&dir), name))?;
        Ok((dir, None))
    }

    // ------------------------------------------------- documents, sheets, slides

    fn office(&mut self) -> Result<(PathBuf, Option<String>), Fail> {
        let (job, e) = (self.job, self.e);
        let (hops, _) = route::office_plan(job.kind, job.recipe.target, e).map_err(|m| Fail::Error(m.why))?;
        let title = job.input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let (mut cur, infilter) = self.text_input(&hops)?;
        let home = job.input.parent();
        let n = hops.len() as f32;
        for (i, hop) in hops.iter().enumerate() {
            self.base = i as f32 / n;
            self.share = 1.0 / n;
            cur = match *hop {
                route::Hop::Office { filter, ext } => {
                    let word = if filter.starts_with("pdf") { "laying it out" } else { "converting" };
                    self.stage(format!("{word} with LibreOffice"), 1.0 / n);
                    let dir = self.temp("d");
                    std::fs::create_dir_all(&dir)?;
                    self.exec(&route::office(e, filter, infilter.as_deref().filter(|_| i == 0), &cur, &dir))?;
                    let made: Vec<PathBuf> = std::fs::read_dir(&dir)?
                        .filter_map(|d| d.ok().map(|d| d.path()))
                        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)))
                        .collect();
                    if made.is_empty() {
                        let said = self.log.iter().rev().find(|l| l.contains("rror")).cloned();
                        return Err(Fail::Error(match said {
                            Some(s) => format!("LibreOffice: {}", s.trim().trim_start_matches("Error: ")),
                            None => "LibreOffice made nothing from it".into(),
                        }));
                    }
                    if job.recipe.target == Target::CsvSheets {
                        sheet_names(&dir, &made, &cur);
                        dir
                    } else {
                        let one = made.into_iter().next().expect("one file");
                        if ext == "txt" {
                            // LibreOffice starts text with a mark that other
                            // programs show or trip over.
                            let bytes = std::fs::read(&one)?;
                            if let Some(rest) = bytes.strip_prefix(b"\xef\xbb\xbf") {
                                std::fs::write(&one, rest)?;
                            }
                        }
                        one
                    }
                }
                route::Hop::Pandoc { from, to, ext } => {
                    self.stage("converting with pandoc", 1.0 / n);
                    let out = self.temp(ext);
                    self.exec(&route::pandoc(e, from, to, &cur, &out, &title, home))?;
                    out
                }
                route::Hop::Json { own } => {
                    self.stage("writing JSON", 1.0 / n);
                    let bytes = std::fs::read(&cur)?;
                    let (text, sep) =
                        if own { table::read(&bytes, job.kind.format) } else { (table::decode(&bytes), ',') };
                    let rows = table::parse(&text, sep);
                    let out = self.temp("json");
                    let json =
                        serde_json::to_string_pretty(&table::to_json(&rows)).map_err(|e| Fail::Error(e.to_string()))?;
                    std::fs::write(&out, json + "\n")?;
                    self.progress(Some(1.0));
                    out
                }
                route::Hop::TsvToCsv => {
                    self.stage("writing CSV", 1.0 / n);
                    let (text, sep) = table::read(&std::fs::read(&cur)?, job.kind.format);
                    let out = self.temp("csv");
                    std::fs::write(&out, table::to_csv(&table::parse(&text, sep)))?;
                    out
                }
                route::Hop::Pages => {
                    self.expect_pages = info::pdf_pages(&cur, e);
                    self.share = 1.0 / n;
                    self.pages(&cur.clone())?.0
                }
            };
            if self.ctl.cancelled() {
                return Err(Fail::Cancelled);
            }
        }
        Ok((cur, None))
    }

    /// The document as LibreOffice and pandoc can read it, and what to tell
    /// LibreOffice about it. Text in another encoding goes in as a UTF-8
    /// copy, under the same name, as LibreOffice names a sheet after its file.
    fn text_input(&mut self, hops: &[route::Hop]) -> Result<(PathBuf, Option<String>), Fail> {
        const MOST_ROWS: usize = 1_048_576;
        let input = self.job.input.clone();
        let format = self.job.kind.format;
        let office = matches!(hops.first(), Some(route::Hop::Office { .. }));
        let pandoc = matches!(hops.first(), Some(route::Hop::Pandoc { .. }));
        let is_table = matches!(format, "csv" | "tsv");
        // A web page names its own encoding, which LibreOffice follows.
        if !(office && (is_table || format == "txt") || pandoc && matches!(format, "md" | "html")) {
            return Ok((input, None));
        }
        let bytes = std::fs::read(&input)?;
        let (text, infilter) = if is_table {
            let (text, sep) = table::read(&bytes, format);
            let rows = table::parse(&text, sep);
            if rows.len() > MOST_ROWS {
                let (n, most) = (info::thousands(rows.len() as u64), info::thousands(MOST_ROWS as u64));
                return Err(Fail::Error(format!(
                    "it has {n} rows and a spreadsheet holds {most}; JSON keeps them all"
                )));
            }
            let codes = table::code_columns(&rows);
            (text, Some(route::table_infilter(sep, &codes)))
        } else {
            (table::decode(&bytes), office.then(|| "Text (encoded):UTF8".to_string()))
        };
        if text.as_bytes() == bytes {
            return Ok((input, infilter));
        }
        let dir = self.temp("d");
        std::fs::create_dir_all(&dir)?;
        let copy = dir.join(input.file_name().unwrap_or_default());
        std::fs::write(&copy, text)?;
        Ok((copy, infilter))
    }

    // ------------------------------------------------------------------ check

    /// Read the result back before it's kept: it must open, and have what
    /// the original had.
    fn verify(&mut self, made: &Path) -> Result<(), Fail> {
        let (job, e) = (self.job, self.e);
        let bad = |why: &str| Err(Fail::Error(format!("the result didn't check out: {why}")));
        if made.is_dir() {
            let n = std::fs::read_dir(made)?.count() as u32;
            return match self.expect_pages {
                _ if n == 0 => bad("no pages came out"),
                Some(p) if p != n => bad(&format!("{n} pages came out of {p}")),
                _ => Ok(()),
            };
        }
        let size = std::fs::metadata(made).map(|m| m.len()).unwrap_or(0);
        if size == 0 {
            return bad("the file is empty");
        }
        let t = job.recipe.target;
        match t {
            Target::Pdf => {
                let head = std::fs::read(made).map(|b| b.starts_with(b"%PDF")).unwrap_or(false);
                if !head {
                    return bad("it isn't a PDF");
                }
                let pages = info::pdf_pages(made, e);
                let want = match job.kind.family {
                    Family::Pdf => job.info.pages,
                    Family::Image if job.info.scan => Some(job.info.frames.unwrap_or(1)),
                    Family::Image => Some(1),
                    _ => None,
                };
                match (pages, want) {
                    (None, _) if e.qpdf.is_some() || e.gs.is_some() => bad("it doesn't open as a PDF"),
                    (Some(0), _) => bad("it has no pages"),
                    (Some(p), Some(w)) if p != w => bad(&format!("it has {p} pages, not {w}")),
                    _ => Ok(()),
                }
            }
            Target::Docx | Target::Odt | Target::Epub | Target::Xlsx | Target::Ods | Target::Pptx | Target::Odp => {
                let head = std::fs::read(made).map(|b| b.starts_with(b"PK\x03\x04")).unwrap_or(false);
                if head { Ok(()) } else { bad(&format!("it isn't a {} file", t.ext().to_uppercase())) }
            }
            Target::Rtf => {
                let head = std::fs::read(made).map(|b| b.starts_with(b"{\\rtf")).unwrap_or(false);
                if head { Ok(()) } else { bad("it isn't an RTF file") }
            }
            Target::Json => {
                let text = std::fs::read(made)?;
                match serde_json::from_slice::<serde_json::Value>(&text) {
                    Ok(_) => Ok(()),
                    Err(_) => bad("it isn't valid JSON"),
                }
            }
            Target::Txt | Target::Md | Target::Html | Target::Csv | Target::CsvSheets => Ok(()),
            Target::Ico => {
                let head = std::fs::read(made).unwrap_or_default();
                if head.starts_with(&[0, 0, 1, 0]) { Ok(()) } else { bad("it isn't an icon") }
            }
            Target::Webp | Target::Jpg | Target::Png | Target::Avif if job.kind.family == Family::Image => {
                match info::image_size(made, e) {
                    Some(_) => Ok(()),
                    None => bad("it doesn't open as an image"),
                }
            }
            _ => {
                let Some(json) = info::ffprobe(made, e) else { return bad("ffprobe can't read it") };
                let mut got = Info::default();
                fill(&mut got, &json);
                if (t.is_video() || t == Target::Gif) && !got.has_video {
                    return bad("it has no picture");
                }
                if t.is_audio() && !got.has_audio {
                    return bad("it has no sound");
                }
                if t.is_video() && job.info.has_audio && !got.has_audio {
                    return bad("the sound went missing");
                }
                // The sound of a video can end before the picture does.
                let sound_only = t.is_audio() && job.info.has_video;
                let want = if sound_only { job.info.audio_secs.or(job.info.duration) } else { job.info.duration };
                let off = |a: f64, b: f64| (a - b).abs() > 1.0_f64.max(a * 0.02);
                if let (Some(a), Some(b)) = (want, got.duration)
                    && t != Target::Gif
                    && off(a, b)
                {
                    // Some files only guess their length: measure before
                    // calling a good result bad.
                    match info::measure(&job.input, !t.is_audio(), e) {
                        Some(real) if off(real, b) => {
                            return bad(&format!("it's {} long, the original {}", info::clock(b), info::clock(real)));
                        }
                        Some(_) => {}
                        None => return bad(&format!("it's {} long, the original {}", info::clock(b), info::clock(a))),
                    }
                }
                Ok(())
            }
        }
    }
}

/// LibreOffice names each sheet's CSV `<file>-<sheet>.csv`; inside its own
/// folder the sheet's name is enough.
fn sheet_names(dir: &Path, made: &[PathBuf], input: &Path) {
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let prefix = format!("{stem}-");
    for p in made {
        let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        if let Some(rest) = name.strip_prefix(&prefix).filter(|r| r.len() > 4) {
            let to = dir.join(rest);
            if !to.exists() {
                let _ = std::fs::rename(p, to);
            }
        }
    }
}

fn level_words(level: &str) -> &'static str {
    match level {
        "/screen" => "72 dpi",
        "/ebook" => "150 dpi",
        "/printer" => "300 dpi",
        _ => "full quality",
    }
}

fn fill(info: &mut Info, json: &serde_json::Value) {
    *info = crate::info::from_json(json);
}

/// Lines engines print that aren't problems.
fn noise(l: &str) -> bool {
    l.contains("VIPS-WARNING") && l.contains("ignoring nclx")
        || l.trim().is_empty()
        || l.starts_with("x265 [info]")
        || l.contains("failed to launch javaldx")
}

fn dir_size(d: &Path) -> u64 {
    std::fs::read_dir(d).map(|it| it.filter_map(|e| e.ok()?.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0)
}

/// `name`, then `name-1`, `name-2`: a free name in `dir` that isn't the
/// original.
pub fn candidate(dir: &Path, name: &str, i: usize) -> PathBuf {
    if i == 0 {
        return dir.join(name);
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => dir.join(format!("{stem}-{i}.{ext}")),
        _ => dir.join(format!("{name}-{i}")),
    }
}

/// The name an output would get now, for the plan.
pub fn planned(dir: &Path, name: &str, original: &Path) -> PathBuf {
    (0..)
        .map(|i| candidate(dir, name, i))
        .find(|p| p != original && std::fs::symlink_metadata(p).is_err())
        .expect("a free name")
}

/// Move a finished temp file or folder to a free name, never over anything:
/// a hard link fails if the name is taken, so two jobs can't race onto one.
pub fn place(made: &Path, dir: &Path, name: &str, original: &Path) -> Result<PathBuf, Fail> {
    for i in 0..10_000 {
        let cand = candidate(dir, name, i);
        if cand == original {
            continue;
        }
        if made.is_dir() {
            if std::fs::symlink_metadata(&cand).is_ok() {
                continue;
            }
            std::fs::rename(made, &cand)?;
            return Ok(cand);
        }
        match std::fs::hard_link(made, &cand) {
            Ok(()) => {
                let _ = std::fs::remove_file(made);
                return Ok(cand);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            // Some filesystems (exFAT, some network mounts) have no hard links.
            Err(_) => {
                if std::fs::symlink_metadata(&cand).is_ok() {
                    continue;
                }
                std::fs::rename(made, &cand)?;
                return Ok(cand);
            }
        }
    }
    Err(Fail::Error("no free name for the output".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_count_up_and_skip_the_original() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        assert_eq!(candidate(p, "a.webp", 0), p.join("a.webp"));
        assert_eq!(candidate(p, "a.webp", 2), p.join("a-2.webp"));
        assert_eq!(candidate(p, "scan-pages", 1), p.join("scan-pages-1"));
        std::fs::write(p.join("a.webp"), b"x").unwrap();
        assert_eq!(planned(p, "a.webp", &p.join("z")), p.join("a-1.webp"));
    }

    #[test]
    fn placing_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::write(p.join("a.webp"), b"old").unwrap();
        std::fs::write(p.join(".t1"), b"new").unwrap();
        let out = place(&p.join(".t1"), p, "a.webp", &p.join("a.heic")).ok().unwrap();
        assert_eq!(out, p.join("a-1.webp"));
        assert_eq!(std::fs::read(p.join("a.webp")).unwrap(), b"old");
        assert_eq!(std::fs::read(&out).unwrap(), b"new");
        assert!(!p.join(".t1").exists());
        // A folder of pages too.
        std::fs::create_dir(p.join(".d")).unwrap();
        std::fs::create_dir(p.join("scan-pages")).unwrap();
        let out = place(&p.join(".d"), p, "scan-pages", &p.join("scan.pdf")).ok().unwrap();
        assert_eq!(out, p.join("scan-pages-1"));
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_stops_the_engine_and_the_queue() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        // A stand-in ffmpeg that just waits.
        let fake = d.path().join("ffmpeg");
        std::fs::write(&fake, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tool = crate::engines::Tool { path: fake, version: "0".into() };
        let e = Engines {
            ffmpeg: Some(tool.clone()),
            ffprobe: Some(tool),
            encoders: ["libx264".to_string()].into_iter().collect(),
            ..Default::default()
        };
        let input = d.path().join("clip.mp4");
        std::fs::write(&input, b"x").unwrap();
        let job = |id| Job {
            id,
            input: input.clone(),
            kind: Kind { family: Family::Video, format: "mp4" },
            info: Info { duration: Some(10.0), ..Default::default() },
            recipe: Recipe::custom(Target::Webm, Family::Video),
            out: Out::Beside,
        };
        let mut e2 = e.clone();
        e2.encoders.insert("libvpx-vp9".into());
        let r = Runner::start(vec![job(1), job(2)], Arc::new(e2), 2);
        // Wait until the first one is really running.
        let t0 = Instant::now();
        loop {
            match r.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Progress { .. } => break,
                Event::Finished { outcome, .. } => panic!("finished early: {outcome:?}"),
                _ => {}
            }
        }
        r.cancel_all();
        let mut got = Vec::new();
        while got.len() < 2 {
            if let Event::Finished { id, outcome } = r.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                got.push((id, outcome));
            }
        }
        assert!(got.iter().all(|(_, o)| *o == Outcome::Cancelled), "{got:?}");
        assert!(t0.elapsed() < Duration::from_secs(10), "the sleep was killed, not waited out");
        assert!(!r.running());
        let left: Vec<_> = std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left.len(), 2, "only ffmpeg and the clip: {left:?}");
    }
}
