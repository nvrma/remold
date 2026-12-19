//! Real conversions with the engines installed on this machine. Each test
//! makes its own small sample files and skips itself (with a note) when an
//! engine it needs isn't here, so `cargo test` works anywhere; CI installs
//! the engines so these all run there.

use std::path::{Path, PathBuf};
use std::process::Command;

fn have(tool: &str) -> bool {
    Command::new("sh").arg("-c").arg(format!("command -v {tool}")).output().is_ok_and(|o| o.status.success())
}

fn need(tools: &[&str]) -> bool {
    let missing: Vec<&&str> = tools.iter().filter(|t| !have(t)).collect();
    if !missing.is_empty() {
        eprintln!("skipping: {missing:?} not installed");
    }
    missing.is_empty()
}

fn sh(cmd: &str, dir: &Path) {
    let ok = Command::new("sh").arg("-c").arg(cmd).current_dir(dir).status().unwrap().success();
    assert!(ok, "{cmd}");
}

/// Run remold with a private config folder and return its JSON results.
fn remold(dir: &Path, args: &[&str]) -> Vec<serde_json::Value> {
    let out = Command::new(env!("CARGO_BIN_EXE_remold"))
        .args(args)
        .arg("--json")
        .current_dir(dir)
        .env("REMOLD_CONFIG_DIR", dir.join(".cfg"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{e}\nstdout: {text}\nstderr: {}", String::from_utf8_lossy(&out.stderr)))
}

fn one(dir: &Path, args: &[&str]) -> serde_json::Value {
    let mut v = remold(dir, args);
    assert_eq!(v.len(), 1, "{v:?}");
    v.remove(0)
}

fn done(v: &serde_json::Value) -> PathBuf {
    assert_eq!(v["status"], "done", "{v:#}");
    let p = PathBuf::from(v["output"].as_str().unwrap());
    assert!(p.exists(), "{p:?}");
    p
}

fn sum(p: &Path) -> Vec<u8> {
    std::fs::read(p).unwrap()
}

fn probe(p: &Path, entries: &str) -> String {
    let o = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", entries, "-of", "default=nw=1:nk=1"])
        .arg(p)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

#[test]
fn images_become_web_images_and_originals_stay() {
    if !need(&["ffmpeg"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh("ffmpeg -v error -f lavfi -i testsrc2=size=3200x2000 -frames:v 1 -q:v 2 photo.jpg", p);
    let before = sum(&p.join("photo.jpg"));
    let v = one(p, &["photo.jpg", "--preset", "web-image"]);
    let out = done(&v);
    assert_eq!(out.file_name().unwrap(), "photo.webp");
    assert!(v["after"].as_u64().unwrap() < v["before"].as_u64().unwrap());
    if have("ffprobe") {
        assert_eq!(probe(&out, "stream=width"), "2560", "resized to 2560 on the long side");
    }
    assert_eq!(sum(&p.join("photo.jpg")), before, "the original is untouched");
    // Again: the name is taken, so it gets -1.
    let out = done(&one(p, &["photo.jpg", "--preset", "web-image"]));
    assert_eq!(out.file_name().unwrap(), "photo-1.webp");
    // No temp files left behind.
    let hidden: Vec<_> = std::fs::read_dir(p)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".remold-"))
        .collect();
    assert!(hidden.is_empty(), "{hidden:?}");
}

#[test]
fn a_bigger_result_is_thrown_away() {
    if !need(&["ffmpeg"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh("ffmpeg -v error -f lavfi -i testsrc2=size=800x600 -frames:v 1 -q:v 20 small.jpg", p);
    let v = one(p, &["small.jpg", "--to", "jpg", "--quality", "100"]);
    assert_eq!(v["status"], "no-gain", "{v:#}");
    assert!(!p.join("small-min.jpg").exists());
}

#[test]
fn images_fit_under_a_size() {
    if !need(&["ffmpeg"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh("ffmpeg -v error -f lavfi -i testsrc2=size=3000x2000 -frames:v 1 -q:v 2 big.jpg", p);
    let v = one(p, &["big.jpg", "--max-size", "80KB"]);
    let out = done(&v);
    assert!(std::fs::metadata(&out).unwrap().len() <= 80_000, "{v:#}");
}

#[test]
fn video_becomes_phone_video_a_gif_and_sound() {
    if !need(&["ffmpeg", "ffprobe"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh(
        "ffmpeg -v error -f lavfi -i testsrc2=size=1920x1080:rate=30 -f lavfi -i sine=frequency=440 -t 3 \
         -c:v libx264 -crf 10 -c:a aac clip.mov",
        p,
    );
    let out = done(&one(p, &["clip.mov", "--preset", "phone-video", "--max-px", "720"]));
    assert_eq!(out.file_name().unwrap(), "clip.mp4");
    assert_eq!(probe(&out, "stream=height").lines().next(), Some("720"));
    let dur: f64 = probe(&out, "format=duration").parse().unwrap();
    assert!((dur - 3.0).abs() < 0.3, "{dur}");
    let gif = done(&one(p, &["clip.mov", "--preset", "gif"]));
    assert_eq!(gif.extension().unwrap(), "gif");
    let opus = done(&one(p, &["clip.mov", "--preset", "podcast-audio"]));
    assert_eq!(probe(&opus, "stream=channels"), "1");
    assert_eq!(probe(&opus, "stream=codec_name"), "opus");
}

#[test]
fn video_fits_under_a_size_in_two_passes() {
    if !need(&["ffmpeg", "ffprobe"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh(
        "ffmpeg -v error -f lavfi -i testsrc2=size=1280x720:rate=30 -f lavfi -i sine -t 8 -c:v libx264 -crf 8 -c:a aac big.mp4",
        p,
    );
    let v = one(p, &["big.mp4", "--max-size", "1MB"]);
    let out = done(&v);
    let size = std::fs::metadata(&out).unwrap().len();
    assert!(size <= 1_000_000 && size > 500_000, "{size}: {v:#}");
    // x264's stats files are cleaned up.
    let left: Vec<_> = std::fs::read_dir(p)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(left.iter().all(|n| !n.contains(".log")), "{left:?}");
}

#[test]
fn pdfs_get_smaller_and_become_pages() {
    if !need(&["ffmpeg", "gs"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh("ffmpeg -v error -f lavfi -i testsrc2=size=2480x3508 -frames:v 1 -q:v 2 page.jpg", p);
    // A one-page PDF from the image, through remold itself.
    let pdf = done(&one(p, &["page.jpg", "--to", "pdf"]));
    assert_eq!(pdf.file_name().unwrap(), "page.pdf");
    let pages = done(&one(p, &["page.pdf", "--preset", "pdf-pages"]));
    assert!(pages.is_dir());
    assert_eq!(std::fs::read_dir(&pages).unwrap().count(), 1);
    // Ghostscript at the email setting: the page is A4-sized at 72 dpi, so
    // squeeze harder with a size limit.
    let v = one(p, &["page.pdf", "--max-size", "200KB"]);
    if v["status"] == "done" {
        assert!(v["after"].as_u64().unwrap() < v["before"].as_u64().unwrap());
    } else {
        assert_eq!(v["status"], "no-gain", "{v:#}");
    }
}

#[test]
fn dry_run_makes_nothing() {
    if !need(&["ffmpeg"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh("ffmpeg -v error -f lavfi -i testsrc2=size=320x240 -frames:v 1 a.png", p);
    let v = remold(p, &["a.png", "--to", "jpg", "--dry-run"]);
    assert_eq!(v[0]["status"], "planned");
    assert_eq!(std::fs::read_dir(p).unwrap().filter(|e| e.as_ref().unwrap().path().is_file()).count(), 1);
}
