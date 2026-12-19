//! Real conversions with the engines installed on this machine. Each test
//! makes its own small sample files and skips itself (with a note) when an
//! engine it needs isn't here, so `cargo test` works anywhere; CI installs
//! the engines so these all run there.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The tool runs here: starting it is enough (`--version` keeps LibreOffice
/// from opening a window).
fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").stdin(std::process::Stdio::null()).output().is_ok()
}

fn need(tools: &[&str]) -> bool {
    let missing: Vec<&&str> = tools.iter().filter(|t| !have(t)).collect();
    if !missing.is_empty() {
        eprintln!("skipping: {missing:?} not installed");
    }
    missing.is_empty()
}

/// Run a command made of plain words (no quoting), in `dir`.
fn sh(cmd: &str, dir: &Path) {
    let mut words = cmd.split_whitespace();
    let prog = words.next().unwrap();
    let ok = Command::new(prog).args(words).current_dir(dir).status().unwrap().success();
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

const MD: &str = "# Quarterly report\n\nSales rose **12%**. The table:\n\n| region | sales |\n|---|---|\n| North | 120 |\n| South | 95 |\n\n# Next steps\n\nHire two people.\n";

fn office() -> &'static str {
    if have("soffice") { "soffice" } else { "libreoffice" }
}

#[test]
fn documents_become_pdf_word_and_markdown() {
    if !need(&[office(), "pandoc"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::write(p.join("report.md"), MD).unwrap();
    // Markdown to PDF goes through pandoc and LibreOffice.
    let v = one(p, &["report.md", "--to", "pdf"]);
    let pdf = done(&v);
    assert!(sum(&pdf).starts_with(b"%PDF"));
    assert_eq!(v["engine"], "pandoc + LibreOffice");
    // Markdown to Word, Word back to Markdown: the words survive.
    let docx = done(&one(p, &["report.md", "--to", "docx"]));
    assert!(sum(&docx).starts_with(b"PK"));
    let v = one(p, &["report.docx", "--to", "md", "-o", "back"]);
    let md = std::fs::read_to_string(done(&v)).unwrap();
    assert!(md.contains("Quarterly report") && md.contains("North"), "{md}");
    // Word to PDF, text and an ebook.
    for (to, head) in [("pdf", &b"%PDF"[..]), ("odt", b"PK"), ("epub", b"PK"), ("rtf", b"{\\rtf")] {
        let out = done(&one(p, &["report.docx", "--to", to, "-o", "word"]));
        assert!(sum(&out).starts_with(head), "{to}");
    }
    let txt = std::fs::read_to_string(done(&one(p, &["report.docx", "--to", "txt", "-o", "word"]))).unwrap();
    assert!(txt.contains("Hire two people"), "{txt}");
    // Asking for a document's own format is refused, not copied.
    let v = one(p, &["report.docx", "--to", "docx"]);
    assert_eq!(v["status"], "skipped", "{v}");
    assert!(p.join("report.md").exists() && p.join("report.docx").exists());
}

#[test]
fn sheets_become_workbooks_csv_and_json() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::write(p.join("sales.csv"), "region,sales,code\nNorth,120,007\n\"South, East\",95.5,\n").unwrap();
    std::fs::write(p.join("sales.tsv"), "region\tsales\nNorth\t120\n").unwrap();
    // CSV and TSV need nothing installed.
    let v = one(p, &["sales.csv", "--to", "json"]);
    assert_eq!(v["engine"], "remold");
    let json: serde_json::Value = serde_json::from_slice(&sum(&done(&v))).unwrap();
    assert_eq!(json[1]["region"], "South, East");
    assert_eq!(json[0]["sales"], 120);
    assert_eq!(json[0]["code"], "007");
    assert!(json[1]["code"].is_null());
    let csv = std::fs::read_to_string(done(&one(p, &["sales.tsv", "--to", "csv"]))).unwrap();
    assert_eq!(csv, "region,sales\nNorth,120\n");
    if !need(&[office()]) {
        return;
    }
    let xlsx = done(&one(p, &["sales.csv", "--to", "xlsx"]));
    assert!(sum(&xlsx).starts_with(b"PK"));
    // The workbook back to JSON and CSV, through LibreOffice.
    let json: serde_json::Value =
        serde_json::from_slice(&sum(&done(&one(p, &["sales.xlsx", "--to", "json", "-o", "back"])))).unwrap();
    assert_eq!(json[0]["region"], "North", "{json}");
    let v = one(p, &["sales.xlsx", "--to", "csv-sheets", "-o", "back"]);
    let dir = done(&v);
    assert!(dir.is_dir() && std::fs::read_dir(&dir).unwrap().count() == 1, "{dir:?}");
    let pdf = done(&one(p, &["sales.xlsx", "--to", "pdf"]));
    assert!(sum(&pdf).starts_with(b"%PDF"));
}

#[test]
fn slides_become_pdf_and_images() {
    if !need(&[office(), "pandoc", "gs"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::write(p.join("talk.md"), MD).unwrap();
    sh("pandoc talk.md -o talk.pptx", p);
    let pdf = done(&one(p, &["talk.pptx", "--preset", "slides-pdf"]));
    assert!(sum(&pdf).starts_with(b"%PDF"));
    let v = one(p, &["talk.pptx", "--preset", "slides-images"]);
    let dir = done(&v);
    assert_eq!(dir.file_name().unwrap(), "talk-slides");
    let mut names: Vec<String> =
        std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert!(names.len() >= 2 && names[0] == "slide-001.png", "{names:?}");
}

#[test]
fn pdfs_give_their_text_and_go_grey() {
    if !need(&["gs", "ffmpeg"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh("ffmpeg -v error -f lavfi -i testsrc2=size=1200x900 -frames:v 1 -q:v 2 page.jpg", p);
    let pdf = done(&one(p, &["page.jpg", "--to", "pdf"]));
    let v = one(p, &[pdf.to_str().unwrap(), "--preset", "gray-pdf"]);
    let grey = done(&v);
    assert!(sum(&grey).starts_with(b"%PDF"));
    let v = one(p, &[pdf.to_str().unwrap(), "--to", "txt"]);
    assert_eq!(v["status"], "done", "{v}");
}
