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

/// The average colour of the first picture.
fn middle(p: &Path) -> [u8; 3] {
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(p)
        .args(["-frames:v", "1", "-vf", "scale=1:1:flags=area", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    [o.stdout[0], o.stdout[1], o.stdout[2]]
}

#[test]
fn see_through_images_get_white_and_animations_keep_moving() {
    if !need(&["ffmpeg", "ffprobe"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh("ffmpeg -v error -f lavfi -i color=c=black@0:size=64x64,format=rgba -frames:v 1 clear.png", p);
    let out = done(&one(p, &["clear.png", "--to", "jpg"]));
    assert!(middle(&out).iter().all(|c| *c > 250), "white behind it, not black: {:?}", middle(&out));

    sh("ffmpeg -v error -f lavfi -i testsrc2=size=160x120:rate=10 -t 1 moving.gif", p);
    let out = done(&one(p, &["moving.gif", "--to", "webp"]));
    let bytes = std::fs::read(&out).unwrap();
    let frames = bytes.windows(4).filter(|w| *w == b"ANMF").count();
    assert_eq!(frames, 10, "every frame is kept");
    let v = one(p, &["moving.gif", "--to", "png"]);
    done(&v);
    assert!(v["note"].as_str().unwrap().contains("only the first frame"), "{v:#}");
}

#[test]
fn sound_becomes_lossless_and_can_end_before_the_picture() {
    if !need(&["ffmpeg", "ffprobe"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh("ffmpeg -v error -f lavfi -i sine=duration=2 -c:a pcm_s24le deep.wav", p);
    let flac = done(&one(p, &["deep.wav", "--to", "flac"]));
    assert_eq!(probe(&flac, "stream=bits_per_raw_sample"), "24");
    let wav = done(&one(p, &["deep.flac", "--to", "wav", "-o", "back"]));
    assert_eq!(probe(&wav, "stream=codec_name"), "pcm_s24le");
    let samples = |f: &Path| {
        Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(f).args(["-f", "md5", "-"]).output().unwrap().stdout
    };
    assert_eq!(samples(&p.join("deep.wav")), samples(&wav), "the same sound, sample for sample");

    sh(
        "ffmpeg -v error -f lavfi -i testsrc2=size=320x240:rate=10:duration=6 -f lavfi -i sine=duration=2 \
         -c:v mpeg4 -c:a aac short.mp4",
        p,
    );
    let mp3 = done(&one(p, &["short.mp4", "--to", "mp3"]));
    let secs: f64 = probe(&mp3, "format=duration").parse().unwrap();
    assert!((1.8..2.4).contains(&secs), "{secs}");
}

#[test]
fn videos_lose_their_location_unless_kept() {
    if !need(&["ffmpeg", "ffprobe"]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh(
        "ffmpeg -v error -f lavfi -i testsrc2=size=320x240:rate=10:duration=1 -c:v mpeg4 \
         -metadata location=+12.9716+077.5946/ -metadata title=Beach here.mov",
        p,
    );
    assert!(probe(&p.join("here.mov"), "format_tags=location").contains("12.97"));
    let out = done(&one(p, &["here.mov", "--to", "mp4"]));
    assert_eq!(probe(&out, "format_tags=location"), "");
    assert_eq!(probe(&out, "format_tags=title"), "Beach", "the rest stays");
    let out = done(&one(p, &["here.mov", "--to", "mp4", "--keep-metadata"]));
    assert!(probe(&out, "format_tags=location").contains("12.97"));
}

#[test]
fn sheets_keep_their_codes_and_accents() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    // As Excel saves it in much of Europe: semicolons, and Windows letters.
    std::fs::write(p.join("list.csv"), b"name;code;card\nJos\xe9;007;1234567890123456789\n").unwrap();
    let rows: serde_json::Value = serde_json::from_slice(&sum(&done(&one(p, &["list.csv", "--to", "json"])))).unwrap();
    assert_eq!(rows[0], serde_json::json!({"name": "José", "code": "007", "card": "1234567890123456789"}));
    if !need(&[office()]) {
        return;
    }
    let book = done(&one(p, &["list.csv", "--to", "xlsx"]));
    std::fs::rename(book, p.join("book.xlsx")).unwrap();
    let text = String::from_utf8(sum(&done(&one(p, &["book.xlsx", "--to", "csv"])))).unwrap();
    assert_eq!(text.trim_start_matches('\u{feff}'), "name,code,card\nJosé,007,1234567890123456789\n");
}

#[test]
fn a_folder_that_links_to_itself_is_read_once() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::create_dir(p.join("in")).unwrap();
    std::fs::write(p.join("in/a.csv"), "x\n1\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(".", p.join("in/again")).unwrap();
    let v = remold(p, &["-r", "in", "in/a.csv", "--to", "json"]);
    assert_eq!(v.len(), 1, "{v:?}");
}

#[test]
fn photos_become_upright_pdf_pages_without_their_metadata() {
    if !need(&["ffmpeg", if cfg!(windows) { "gswin64c" } else { "gs" }]) {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    sh("ffmpeg -v error -f lavfi -i testsrc2=size=640x480 -frames:v 1 -q:v 3 plain.jpg", p);
    // The same photo, marked "turn me a quarter to the right" as phones do.
    let plain = sum(&p.join("plain.jpg"));
    let exif: &[u8] = b"\xff\xe1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    std::fs::write(p.join("phone.jpg"), [&plain[..2], exif, &plain[2..]].concat()).unwrap();
    let out = done(&one(p, &["phone.jpg", "--to", "pdf", "--quality", "95"]));
    let pdf = sum(&out);
    let has = |what: &[u8]| pdf.windows(what.len()).any(|w| w == what);
    assert!(!has(b"Exif"), "no metadata inside");
    if need(&["pdftoppm"]) {
        sh("pdftoppm -r 20 -png -singlefile phone.pdf page", p);
        let size = probe(&p.join("page.png"), "stream=width,height");
        let (w, h) = size.split_once('\n').unwrap();
        assert!(w.parse::<u32>().unwrap() < h.parse::<u32>().unwrap(), "stands upright: {size}");
    }
}
