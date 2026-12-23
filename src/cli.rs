//! remold without the screen: `remold IMG_*.heic --to webp`, for scripts,
//! with the same presets and the same safety rules as the app.

use std::collections::HashSet;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::engines::Engines;
use crate::info;
use crate::job::{Event, Job, Outcome, Runner, planned};
use crate::kind::{self, Family, Kind};
use crate::preset::{self, Preset, Recipe, Target, bytes, out_name};
use crate::route;
use crate::settings::{Out, Settings};

#[derive(Debug, Default)]
pub struct Args {
    pub files: Vec<PathBuf>,
    pub to: Option<Target>,
    pub preset: Option<String>,
    pub quality: Option<u8>,
    pub max_size: Option<u64>,
    pub max_px: Option<u32>,
    pub out: Option<PathBuf>,
    pub jobs: Option<usize>,
    pub json: bool,
    pub dry_run: bool,
    pub recursive: bool,
    pub keep_metadata: bool,
    pub setup: bool,
}

impl Args {
    pub fn wants_conversion(&self) -> bool {
        self.to.is_some() || self.preset.is_some() || self.max_size.is_some()
    }
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args.iter();
    let mut rest_are_files = false;
    while let Some(arg) = it.next() {
        if rest_are_files || !arg.starts_with('-') || arg == "-" {
            a.files.push(PathBuf::from(arg));
            continue;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            inline.clone().or_else(|| it.next().cloned()).ok_or(format!("{name} needs a value"))
        };
        match flag {
            "--" => rest_are_files = true,
            "-t" | "--to" => {
                let v = value("--to")?;
                a.to = Some(Target::parse(&v).ok_or(format!("unknown format '{v}' (try webp, jpg, mp4, mp3, pdf…)"))?);
            }
            "-p" | "--preset" => a.preset = Some(value("--preset")?),
            "-q" | "--quality" => {
                let v = value("--quality")?;
                a.quality = Some(v.parse::<u8>().ok().filter(|q| *q <= 100).ok_or("--quality takes 0 to 100")?);
            }
            "-s" | "--max-size" => {
                let v = value("--max-size")?;
                a.max_size = Some(preset::parse_bytes(&v).ok_or(format!("can't read the size '{v}' (try 25MB)"))?);
            }
            "--max-px" => {
                let v = value("--max-px")?;
                a.max_px = Some(v.parse().ok().filter(|n| *n >= 16).ok_or("--max-px takes a number of pixels")?);
            }
            "-o" | "--out" => a.out = Some(PathBuf::from(value("--out")?)),
            "-j" | "--jobs" => {
                let v = value("--jobs")?;
                a.jobs = Some(v.parse().ok().filter(|n| *n >= 1).ok_or("--jobs takes a number")?);
            }
            "--json" => a.json = true,
            "-n" | "--dry-run" => a.dry_run = true,
            "-r" | "--recursive" => a.recursive = true,
            "--keep-metadata" => a.keep_metadata = true,
            "--setup" => a.setup = true,
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    Ok(a)
}

/// The convertible files named, with folders opened (one level, or all
/// with `-r`), in a stable order.
pub fn expand(files: &[PathBuf], recursive: bool) -> (Vec<(PathBuf, Kind)>, Vec<String>) {
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    /// `seen` holds the folders opened, so a link back up doesn't go round
    /// and round.
    fn walk(dir: &Path, recursive: bool, seen: &mut HashSet<PathBuf>, out: &mut Vec<PathBuf>) {
        if !seen.insert(std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())) {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            let hidden = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if hidden {
                continue;
            }
            if p.is_dir() {
                // Never back into what remold made.
                if recursive && p.file_name().is_none_or(|n| n != crate::settings::FOLDER) {
                    walk(&p, recursive, seen, out);
                }
            } else if kind::by_name(&p).is_some() {
                out.push(p);
            }
        }
    }
    for f in files {
        let abs = absolute(f);
        if abs.is_dir() {
            let mut found = Vec::new();
            walk(&abs, recursive, &mut HashSet::new(), &mut found);
            for p in found {
                if let Some(k) = kind::detect(&p) {
                    out.push((p, k));
                }
            }
        } else if !abs.exists() {
            skipped.push(format!("{}: no such file", f.display()));
        } else {
            match kind::detect(&abs) {
                Some(k) => out.push((abs, k)),
                None => skipped.push(format!("{}: not something remold can convert", f.display())),
            }
        }
    }
    // The same file named twice is converted once.
    let mut had = HashSet::new();
    out.retain(|(p, _)| had.insert(p.clone()));
    (out, skipped)
}

pub fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The recipe for one file from the command line's choices.
pub fn recipe_for(kind: Kind, a: &Args, presets: &[Preset]) -> Result<Recipe, String> {
    let mut r = if let Some(id) = &a.preset {
        let p = presets
            .iter()
            .find(|p| p.id == *id || p.name.eq_ignore_ascii_case(id))
            .ok_or(format!("no preset called '{id}' (see `remold presets`)"))?;
        if !p.applies(kind.family) {
            return Err(format!("the {} preset isn't for {}", p.name, kind.family.plural()));
        }
        p.recipe(kind)
    } else if let Some(t) = a.to {
        if kind.family.is_office() && t.same_as(kind.format) {
            return Err(format!("it's already {}", kind.format.to_uppercase()));
        }
        if !Target::for_kind(kind).contains(&t) {
            return Err(format!("{} can't become {}", kind.family.plural(), t.name()));
        }
        Recipe::custom(t, kind.family)
    } else if a.max_size.is_some() {
        if kind.family.is_office() {
            return Err(format!("{} can't be fit under a size; try --to pdf", kind.family.plural()));
        }
        presets.iter().find(|p| p.id == "fit-25mb").expect("built in").recipe(kind)
    } else {
        let id = preset::default_for(kind);
        presets.iter().find(|p| p.id == id).expect("built in").recipe(kind)
    };
    if let Some(q) = a.quality {
        r.quality = q;
        r.fit = None;
    }
    if let Some(s) = a.max_size {
        if r.target.is_lossless() {
            return Err(format!("{} is lossless, so its size can't be chosen; try --to m4a", r.target.name()));
        }
        r.fit = Some(s);
    }
    if a.max_px.is_some() {
        r.max_px = a.max_px;
    }
    if a.keep_metadata {
        r.keep_metadata = true;
    }
    if a.quality.is_some() || a.max_size.is_some() || a.max_px.is_some() {
        r.preset_name = format!("{} (changed)", r.preset_name);
    }
    Ok(r)
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// Someone asked remold to stop: Ctrl+C, a closed window, a shutdown.
pub fn stopped() -> bool {
    STOP.load(Ordering::SeqCst)
}

pub fn catch_signals() {
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        let h = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::signal(libc::SIGINT, h);
        libc::signal(libc::SIGTERM, h);
        #[cfg(unix)]
        libc::signal(libc::SIGHUP, h);
    }
}

pub fn run(a: Args) -> i32 {
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let paint = |code: &str, s: &str| if color { format!("\x1b[{code}m{s}\x1b[0m") } else { s.to_string() };
    let (files, skipped) = expand(&a.files, a.recursive);
    for s in &skipped {
        eprintln!("remold: skipping {s}");
    }
    if files.is_empty() {
        eprintln!("remold: nothing to convert");
        return 1;
    }
    let engines = Arc::new(Engines::detect());
    let (presets, warn) = preset::load();
    if let Some(w) = warn {
        eprintln!("remold: your presets file has a problem, so only the built-in ones are used\n  {w}");
    }
    let settings = Settings::load();
    let out = match &a.out {
        Some(d) => Out::Dir(absolute(d)),
        None => settings.out.clone(),
    };
    let mut jobs = Vec::new();
    let mut failed = 0;
    let mut results: Vec<serde_json::Value> = Vec::new();
    for (i, (path, kind)) in files.into_iter().enumerate() {
        let shown = crate::settings::tilde(&path);
        let mut info = info::probe(&path, kind, &engines);
        let kind = if kind.family == Family::Video && !info.has_video && info.has_audio {
            Kind { family: Family::Audio, ..kind }
        } else {
            kind
        };
        info.size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(info.size);
        let recipe = match recipe_for(kind, &a, &presets) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("remold: skipping {shown}: {e}");
                failed += 1;
                results.push(serde_json::json!({"input": path, "status": "skipped", "why": e}));
                continue;
            }
        };
        if let Err(m) = route::check(kind, &recipe, &engines) {
            let fix = m.install.map(|i| format!(" ({i})")).unwrap_or_default();
            eprintln!("remold: skipping {shown}: {}{fix}", m.why);
            failed += 1;
            results.push(serde_json::json!({"input": path, "status": "skipped", "why": m.why}));
            continue;
        }
        jobs.push(Job { id: i, input: path, kind, info, recipe, out: out.clone() });
    }
    if a.dry_run {
        for j in &jobs {
            let (name, _) = out_name(&j.input, j.kind, &j.recipe);
            let to = planned(&j.out.dir_for(&j.input), &name, &j.input);
            let engine = route::check(j.kind, &j.recipe, &engines).unwrap_or("");
            if a.json {
                results.push(serde_json::json!({
                    "input": j.input, "output": to, "status": "planned", "engine": engine, "recipe": j.recipe,
                    "info": j.info,
                }));
            } else {
                println!(
                    "{} → {}\n  {} · {}",
                    crate::settings::tilde(&j.input),
                    crate::settings::tilde(&to),
                    j.recipe.describe(j.kind),
                    engine
                );
            }
        }
        if a.json {
            println!("{}", serde_json::to_string_pretty(&results).unwrap_or_default());
        }
        return if failed > 0 { 1 } else { 0 };
    }
    if jobs.is_empty() {
        if a.json {
            println!("{}", serde_json::to_string_pretty(&results).unwrap_or_default());
        }
        return 1;
    }
    catch_signals();
    let total = jobs.len();
    let names: Vec<(usize, PathBuf, Recipe, Kind)> =
        jobs.iter().map(|j| (j.id, j.input.clone(), j.recipe.clone(), j.kind)).collect();
    let workers = a.jobs.unwrap_or_else(|| settings.jobs());
    let runner = Runner::start(jobs, engines, workers);
    let live = std::io::stderr().is_terminal() && !a.json;
    let w = names.iter().map(|(_, p, _, _)| name_of(p).chars().count()).max().unwrap_or(0).min(40);
    let (mut saved_before, mut saved_after, mut done, mut cancelled) = (0u64, 0u64, 0usize, false);
    let mut progress: std::collections::BTreeMap<usize, (f32, String)> = Default::default();
    loop {
        if stopped() && !cancelled {
            cancelled = true;
            runner.cancel_all();
            if live {
                eprint!("\r\x1b[2K");
            }
            eprintln!("remold: stopping; unfinished files are removed, originals are untouched");
        }
        let ev = match runner.rx.recv_timeout(Duration::from_millis(100)) {
            Ok(ev) => ev,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        match ev {
            Event::Started { .. } => {}
            Event::Progress { id, frac, stage } => {
                progress.insert(id, (frac.unwrap_or(0.0), stage));
            }
            Event::Finished { id, outcome } => {
                progress.remove(&id);
                done += 1;
                let (_, path, recipe, kind) = names.iter().find(|n| n.0 == id).expect("known job");
                if live {
                    eprint!("\r\x1b[2K");
                }
                let name = format!("{:<w$}", name_of(path));
                match &outcome {
                    Outcome::Done { output, before, after, engine, note } => {
                        saved_before += before;
                        saved_after += after;
                        if !a.json {
                            let pct = change(*before, *after);
                            let note = note.as_ref().map(|n| format!("  ({n})")).unwrap_or_default();
                            println!(
                                "{} {name}  {} → {}  {}  {}{}",
                                paint("32", "✓"),
                                bytes(*before),
                                bytes(*after),
                                paint(if after < before { "32" } else { "33" }, &pct),
                                paint("2", &format!("{} · {engine}", crate::settings::tilde(output))),
                                paint("33", &note)
                            );
                        }
                    }
                    Outcome::NoGain { before, after, .. } => {
                        if !a.json {
                            println!(
                                "{} {name}  {}",
                                paint("2", "·"),
                                paint(
                                    "2",
                                    &format!(
                                        "no gain ({} would be {}), so nothing was written",
                                        bytes(*before),
                                        bytes(*after)
                                    )
                                )
                            );
                        }
                    }
                    Outcome::Failed { why, log } => {
                        failed += 1;
                        if !a.json {
                            println!("{} {name}  {}", paint("31", "✗"), paint("31", why));
                            if std::env::var_os("REMOLD_LOG").is_some() {
                                for l in log {
                                    println!("    {}", paint("2", l));
                                }
                            }
                        }
                    }
                    Outcome::Cancelled => {
                        if !a.json {
                            println!("{} {name}  {}", paint("2", "–"), paint("2", "stopped"));
                        }
                    }
                }
                if a.json {
                    let mut v = serde_json::to_value(&outcome).unwrap_or_default();
                    v["input"] = serde_json::json!(path);
                    v["recipe"] = serde_json::json!(recipe);
                    v["kind"] = serde_json::json!(kind.family);
                    if let Outcome::Failed { log, .. } = &outcome {
                        v["log"] = serde_json::json!(log);
                    }
                    results.push(v);
                }
                if done == total {
                    break;
                }
            }
        }
        if live && let Some((id, (frac, stage))) = progress.iter().next() {
            let (_, path, _, _) = names.iter().find(|n| n.0 == *id).expect("known job");
            let filled = (frac * 20.0).round() as usize;
            eprint!(
                "\r\x1b[2K{} {}  {}{} {:>3}%  {}",
                paint("2", &format!("[{}/{total}]", done + 1)),
                name_of(path),
                paint("32", &"▰".repeat(filled.min(20))),
                paint("2", &"▱".repeat(20 - filled.min(20))),
                (frac * 100.0).round() as u32,
                paint("2", stage),
            );
            let _ = std::io::stderr().flush();
        }
    }
    if a.json {
        println!("{}", serde_json::to_string_pretty(&results).unwrap_or_default());
    } else if saved_before > 0 && total > 1 {
        let line =
            format!("{} → {} in all ({})", bytes(saved_before), bytes(saved_after), change(saved_before, saved_after));
        println!("{}", paint("1", &line));
    }
    if cancelled {
        130
    } else if failed > 0 {
        1
    } else {
        0
    }
}

pub fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `−73%` or `+4%`.
pub fn change(before: u64, after: u64) -> String {
    if before == 0 {
        return String::new();
    }
    let pct = (after as f64 / before as f64 - 1.0) * 100.0;
    if pct < 0.0 { format!("−{:.0}%", -pct) } else { format!("+{pct:.0}%") }
}

/// `remold doctor`.
pub fn doctor(json: bool, install: bool) -> i32 {
    let e = Engines::detect();
    let rows = e.report();
    if json {
        let v: Vec<serde_json::Value> = rows
            .iter()
            .map(|r| {
                serde_json::json!({
                    "family": r.family, "ok": r.ok, "engine": r.engine, "version": r.version,
                    "has": r.caps.iter().filter(|c| c.ok).map(|c| c.what).collect::<Vec<_>>(),
                    "missing": r.caps.iter().filter(|c| !c.ok).map(|c| c.what).collect::<Vec<_>>(),
                    "install": r.install,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        return 0;
    }
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let paint = |code: &str, s: &str| if color { format!("\x1b[{code}m{s}\x1b[0m") } else { s.to_string() };
    println!("{} · what works on this computer\n", paint("1", "remold doctor"));
    for r in &rows {
        let mark = if r.ok {
            paint("32", "✓")
        } else if r.family == "Extras" {
            paint("2", "–")
        } else {
            paint("31", "✗")
        };
        let engine = if r.engine.is_empty() { String::new() } else { format!("{} {}", r.engine, r.version) };
        println!("{mark} {:<14} {:<22} {}", r.family, engine, paint("2", &r.note));
        let caps: Vec<String> = r
            .caps
            .iter()
            .map(|c| if c.ok { format!("✓ {}", c.what) } else { paint("2", &format!("✗ {}", c.what)) })
            .collect();
        println!("  {:<14} {}", "", caps.join("  "));
        if let Some(i) = &r.install {
            println!("  {:<14} {}", "", paint("33", &format!("$ {i}")));
        }
    }
    let Some(all) = e.install_all() else {
        if install {
            println!("\nNothing to install.");
        }
        return 0;
    };
    println!("\nEverything at once:\n  {}", paint("33", &format!("$ {all}")));
    if !install {
        println!("\n`remold doctor --install` runs it for you, after asking.");
        return 0;
    }
    if !std::io::stdin().is_terminal() {
        eprintln!("\nremold: --install asks first, so it needs a terminal. Run the line above yourself.");
        return 1;
    }
    print!("\nRun it now? Your package manager may ask for your password. [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    let _ = std::io::stdin().read_line(&mut answer);
    if !matches!(answer.trim(), "y" | "Y" | "yes" | "Yes") {
        println!("Nothing was installed.");
        return 0;
    }
    let status = if cfg!(windows) {
        std::process::Command::new("powershell").args(["-NoProfile", "-Command", &all]).status()
    } else {
        std::process::Command::new("sh").args(["-c", &all]).status()
    };
    match status {
        Ok(s) if s.success() => {
            let e = Engines::detect();
            let n = Family::ALL.iter().filter(|f| e.ready(**f)).count();
            println!("\n✓ Installed. {n} of 7 kinds of file convert on this computer now.");
            0
        }
        Ok(s) => {
            eprintln!("\nremold: the install stopped with exit code {}", s.code().unwrap_or(-1));
            1
        }
        Err(err) => {
            eprintln!("\nremold: couldn't start the install: {err}");
            1
        }
    }
}

/// `remold presets`.
pub fn presets(init: bool) -> i32 {
    let path = preset::user_file();
    if init {
        let Some(p) = path else {
            eprintln!("remold: no home folder to keep presets in");
            return 1;
        };
        if p.exists() {
            println!("{} already exists; open it to add presets.", p.display());
            return 0;
        }
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        return match std::fs::write(&p, preset::EXAMPLE) {
            Ok(()) => {
                println!("Wrote {} with two examples. Edit it, then they show up in remold.", p.display());
                0
            }
            Err(e) => {
                eprintln!("remold: couldn't write {}: {e}", p.display());
                1
            }
        };
    }
    let (all, warn) = preset::load();
    let w = all.iter().map(|p| p.id.len()).max().unwrap_or(0);
    let nw = all.iter().map(|p| p.name.chars().count()).max().unwrap_or(0);
    let aw = all.iter().map(|p| p.about.chars().count()).max().unwrap_or(0);
    for p in &all {
        let fams: Vec<&str> = Family::ALL.iter().filter(|f| p.applies(**f)).map(|f| f.word()).collect();
        let mine = if p.builtin { "" } else { "  (yours)" };
        println!("{:<w$}  {:<nw$}  {:<aw$}  {}{mine}", p.id, p.name, p.about, fams.join(", "));
    }
    match (path, warn) {
        (_, Some(w)) => eprintln!("\nremold: your presets file has a problem: {w}"),
        (Some(p), None) if p.exists() => println!("\nYour presets: {}", p.display()),
        (Some(p), None) => println!("\nAdd your own in {} (`remold presets --init` writes an example).", p.display()),
        _ => {}
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn options_and_files_are_read() {
        let a =
            parse(&s(&["a.heic", "--to", "webp", "-q", "70", "--max-size=10MB", "b.heic", "--", "-odd.png"])).unwrap();
        assert_eq!(a.files.len(), 3);
        assert_eq!(a.to, Some(Target::Webp));
        assert_eq!(a.quality, Some(70));
        assert_eq!(a.max_size, Some(10_000_000));
        assert!(parse(&s(&["--to", "zip"])).is_err());
        assert!(parse(&s(&["--quality", "101"])).is_err());
        assert!(parse(&s(&["--frobnicate"])).is_err());
    }

    #[test]
    fn recipes_follow_the_options() {
        let presets = preset::builtins();
        let img = Kind { family: Family::Image, format: "heic" };
        let a = parse(&s(&["--to", "jpg", "--quality", "60"])).unwrap();
        let r = recipe_for(img, &a, &presets).unwrap();
        assert_eq!((r.target, r.quality), (Target::Jpg, 60));
        let a = parse(&s(&["--to", "mp4"])).unwrap();
        assert!(recipe_for(img, &a, &presets).unwrap_err().contains("images can't become"));
        let a = parse(&s(&["--preset", "gif"])).unwrap();
        assert!(recipe_for(img, &a, &presets).is_err());
        let a = parse(&s(&["--max-size", "5MB"])).unwrap();
        let r = recipe_for(img, &a, &presets).unwrap();
        assert_eq!(r.fit, Some(5_000_000));
        let a = parse(&s(&["--preset", "Web image"])).unwrap();
        assert_eq!(recipe_for(img, &a, &presets).unwrap().preset, "web-image");
    }

    #[test]
    fn folders_open_to_their_files_and_skip_remolded() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::write(p.join("a.pdf"), b"%PDF-1.4\n").unwrap();
        std::fs::write(p.join("notes.log"), b"hi").unwrap();
        std::fs::create_dir_all(p.join("remolded")).unwrap();
        std::fs::write(p.join("remolded/a-min.pdf"), b"%PDF-1.4\n").unwrap();
        std::fs::create_dir_all(p.join("sub")).unwrap();
        std::fs::write(p.join("sub/b.pdf"), b"%PDF-1.4\n").unwrap();
        let (got, _) = expand(&[p.to_path_buf()], false);
        assert_eq!(got.len(), 1);
        let (got, _) = expand(&[p.to_path_buf()], true);
        assert_eq!(got.len(), 2, "{got:?}");
        let (_, skipped) = expand(&[p.join("notes.log"), p.join("gone.png")], false);
        assert_eq!(skipped.len(), 2);
    }

    #[test]
    fn changes_read_as_percentages() {
        assert_eq!(change(100, 27), "−73%");
        assert_eq!(change(100, 104), "+4%");
    }
}
