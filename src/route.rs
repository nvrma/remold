//! Recipes into commands: which engine does a conversion, and the exact
//! arguments it gets. Nothing here runs anything, so every command can be
//! tested.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::engines::Engines;
use crate::info::{Info, has_brackets, ps_string};
use crate::kind::{Family, Kind};
use crate::preset::{Recipe, Target, pdf_level, video_box};

/// How to read a step's progress from its output.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Progress {
    None,
    /// ffmpeg `-progress pipe:1`, against the input's length in seconds.
    Ffmpeg(f64),
    /// Ghostscript's `Page N` lines, against the page count.
    Pages(u32),
}

#[derive(Debug, Clone)]
pub struct Step {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub progress: Progress,
}

impl Step {
    fn new(program: &Path, progress: Progress) -> Self {
        Step { program: program.to_path_buf(), args: vec![], progress }
    }

    fn arg(mut self, a: impl Into<OsString>) -> Self {
        self.args.push(a.into());
        self
    }

    fn args<I: IntoIterator<Item = S>, S: Into<OsString>>(mut self, a: I) -> Self {
        self.args.extend(a.into_iter().map(Into::into));
        self
    }

    /// The command as you'd type it, for the log.
    pub fn line(&self) -> String {
        let quote = |s: &str| {
            if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_=./:,+%@".contains(c)) {
                s.to_string()
            } else {
                format!("'{}'", s.replace('\'', "'\\''"))
            }
        };
        let name = self.program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        std::iter::once(name).chain(self.args.iter().map(|a| quote(&a.to_string_lossy()))).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Vips,
    Magick,
    Ffmpeg,
}

impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Engine::Vips => "vips",
            Engine::Magick => "ImageMagick",
            Engine::Ffmpeg => "ffmpeg",
        }
    }
}

/// Why a conversion can't run here, and what would fix it.
#[derive(Debug, Clone, PartialEq)]
pub struct Missing {
    pub why: String,
    pub install: Option<String>,
}

/// The engine for an image conversion, best first: vips, ImageMagick, ffmpeg.
pub fn image_engine(e: &Engines, from: &str, to: &str, input: &Path) -> Option<Engine> {
    if e.vips_reads(from) && e.vips_writes(to) && !has_brackets(input) {
        Some(Engine::Vips)
    } else if e.im_reads(from) && e.im_writes(to) {
        Some(Engine::Magick)
    } else if e.ffmpeg_image(from, to) {
        Some(Engine::Ffmpeg)
    } else {
        None
    }
}

/// Which engine would do this conversion, or what's missing.
pub fn check(kind: Kind, r: &Recipe, e: &Engines, input: &Path) -> Result<&'static str, Missing> {
    let need = |why: &str, tools: &[&str]| Missing { why: why.into(), install: e.install(tools) };
    let t = r.target;
    match kind.family {
        Family::Image => match t {
            Target::Ico => {
                if e.im_reads(kind.format) && e.im_writes("ico") {
                    Ok("ImageMagick")
                } else {
                    Err(need("ICO icons need ImageMagick", &["imagemagick"]))
                }
            }
            Target::Pdf => {
                if e.gs.is_none() {
                    return Err(need("images to PDF need Ghostscript", &["ghostscript"]));
                }
                if kind.format != "jpg" && image_engine(e, kind.format, "jpg", input).is_none() {
                    return Err(need(&format!("can't read {} here", kind.format.to_uppercase()), &["vips"]));
                }
                Ok("Ghostscript")
            }
            _ => match image_engine(e, kind.format, t.ext(), input) {
                Some(en) => Ok(en.name()),
                None if kind.format == "heic" => Err(need("HEIC photos need vips or ImageMagick with HEIC", &["vips"])),
                None if t == Target::Avif => Err(need("AVIF needs vips with an AV1 encoder", &["vips"])),
                None => Err(need(
                    &format!("{} to {} needs vips or ImageMagick", kind.format.to_uppercase(), t.name()),
                    &["vips"],
                )),
            },
        },
        Family::Video | Family::Audio => {
            if e.ffmpeg.is_none() || e.ffprobe.is_none() {
                return Err(need("video and audio need ffmpeg", &["ffmpeg"]));
            }
            if video_encoder(e, t, r.fit.is_some()).is_none() && !matches!(t, Target::Gif) {
                return Err(Missing {
                    why: format!("this ffmpeg can't make {}", t.name()),
                    install: Some("an ffmpeg build with more encoders (Homebrew's or your distro's full one)".into()),
                });
            }
            Ok("ffmpeg")
        }
        Family::Pdf if t == Target::Txt => {
            if e.pdftotext.is_some() {
                Ok("pdftotext")
            } else if e.gs.is_some() {
                Ok("Ghostscript")
            } else {
                Err(need("the text of a PDF needs pdftotext or Ghostscript", &["poppler"]))
            }
        }
        Family::Pdf => {
            if e.gs.is_none() {
                Err(need("PDFs need Ghostscript", &["ghostscript"]))
            } else {
                Ok("Ghostscript")
            }
        }
        Family::Doc | Family::Sheet | Family::Slides => office_plan(kind, t, e).map(|(_, name)| name),
    }
}

// ---------------------------------------------------- documents, sheets, slides

/// One step of turning a document, sheet or deck into something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hop {
    /// LibreOffice's `--convert-to`: the filter, the extension it writes, and
    /// how to read the input when the name alone doesn't say (CSV, TSV).
    Office { filter: &'static str, ext: &'static str, infilter: Option<&'static str> },
    /// pandoc from one format to another.
    Pandoc { from: &'static str, to: &'static str, ext: &'static str },
    /// CSV or TSV rows to JSON records, in remold itself.
    Json { tab: bool },
    /// Tabs to commas, in remold itself.
    TsvToCsv,
    /// The PDF from the step before, as one image per page.
    Pages,
}

/// pandoc's reader for a format, when remold sends that format to pandoc.
fn pandoc_reader(format: &str) -> Option<&'static str> {
    Some(match format {
        "md" => "markdown",
        "html" => "html",
        "docx" => "docx",
        "odt" => "odt",
        "epub" => "epub",
        "rtf" => "rtf",
        _ => return None,
    })
}

/// pandoc's writer for a target, and the extension.
fn pandoc_writer(t: Target) -> Option<(&'static str, &'static str)> {
    Some(match t {
        Target::Md => ("gfm", "md"),
        Target::Html => ("html", "html"),
        Target::Docx => ("docx", "docx"),
        Target::Odt => ("odt", "odt"),
        Target::Rtf => ("rtf", "rtf"),
        Target::Epub => ("epub", "epub"),
        Target::Txt => ("plain", "txt"),
        _ => return None,
    })
}

/// LibreOffice's export filter for a target from this family.
fn office_filter(f: Family, t: Target) -> Option<(&'static str, &'static str)> {
    const CSV: &str = "csv:Text - txt - csv (StarCalc):44,34,UTF8,1,,0,false,true,false,false,false";
    const CSV_ALL: &str = "csv:Text - txt - csv (StarCalc):44,34,UTF8,1,,0,false,true,false,false,false,-1";
    Some(match (f, t) {
        (_, Target::Pdf) => ("pdf", "pdf"),
        (Family::Doc, Target::Docx) => ("docx:MS Word 2007 XML", "docx"),
        (Family::Doc, Target::Odt) => ("odt", "odt"),
        (Family::Doc, Target::Rtf) => ("rtf", "rtf"),
        (Family::Doc, Target::Txt) => ("txt:Text (encoded):UTF8", "txt"),
        (Family::Doc, Target::Html) => ("html:XHTML Writer File:UTF8", "html"),
        (Family::Doc, Target::Epub) => ("epub", "epub"),
        (Family::Sheet, Target::Xlsx) => ("xlsx:Calc MS Excel 2007 XML", "xlsx"),
        (Family::Sheet, Target::Ods) => ("ods", "ods"),
        (Family::Sheet, Target::Csv | Target::Json) => (CSV, "csv"),
        (Family::Sheet, Target::CsvSheets) => (CSV_ALL, "csv"),
        (Family::Sheet, Target::Html) => ("html:HTML (StarCalc)", "html"),
        (Family::Slides, Target::Pptx) => ("pptx:Impress MS PowerPoint 2007 XML", "pptx"),
        (Family::Slides, Target::Odp) => ("odp", "odp"),
        _ => return None,
    })
}

/// How LibreOffice should read a text table.
fn office_infilter(format: &str) -> Option<&'static str> {
    match format {
        "csv" => Some("CSV:44,34,UTF8"),
        "tsv" => Some("CSV:9,34,UTF8"),
        "txt" => Some("Text (encoded):UTF8"),
        _ => None,
    }
}

fn office_reads(format: &str) -> bool {
    matches!(
        format,
        "doc"
            | "docx"
            | "odt"
            | "rtf"
            | "html"
            | "txt"
            | "xlsx"
            | "xls"
            | "ods"
            | "csv"
            | "tsv"
            | "pptx"
            | "ppt"
            | "odp"
    )
}

/// The steps that turn a document, sheet or deck into `t`, and the
/// engines that run them, or what's missing.
pub fn office_plan(kind: Kind, t: Target, e: &Engines) -> Result<(Vec<Hop>, &'static str), Missing> {
    let from = kind.format;
    let need = |why: String, tools: &[&str]| Missing { why, install: e.install(tools) };
    if kind.family.is_office() && t.same_as(from) {
        return Err(Missing { why: format!("it's already {}", from.to_uppercase()), install: None });
    }
    if !Target::for_family(kind.family).contains(&t) {
        return Err(Missing { why: format!("{} can't become {}", kind.family.plural(), t.name()), install: None });
    }
    let lo = e.office.is_some();
    let office = |f: Family, t: Target| {
        office_filter(f, t).map(|(filter, ext)| Hop::Office { filter, ext, infilter: office_infilter(from) })
    };
    let pandoc_direct = || {
        let r = pandoc_reader(from)?;
        let (w, ext) = pandoc_writer(t)?;
        (e.pandoc_reads(r) && e.pandoc_writes(w)).then_some(Hop::Pandoc { from: r, to: w, ext })
    };
    let fam = kind.family.plural();
    match kind.family {
        Family::Doc => {
            // pandoc is best at Markdown, EPUB and web pages, and at writing
            // Markdown and EPUB; LibreOffice at laying out and at Word.
            let pandoc_first = matches!(from, "md" | "epub")
                || (from == "html" && t != Target::Pdf)
                || matches!(t, Target::Md | Target::Epub);
            if pandoc_first && let Some(h) = pandoc_direct() {
                return Ok((vec![h], "pandoc"));
            }
            if t == Target::Pdf && matches!(from, "md" | "epub") {
                // pandoc makes a Word file, LibreOffice prints it.
                return match (pandoc_reader(from).filter(|r| e.pandoc_reads(r)), lo) {
                    (Some(r), true) if e.pandoc_writes("docx") => Ok((
                        vec![Hop::Pandoc { from: r, to: "docx", ext: "docx" }, office(Family::Doc, t).expect("pdf")],
                        "pandoc + LibreOffice",
                    )),
                    _ => Err(need(
                        format!("{} to PDF needs pandoc and LibreOffice", from.to_uppercase()),
                        &[if lo { "pandoc" } else { "libreoffice" }, "pandoc"][..if lo { 1 } else { 2 }],
                    )),
                };
            }
            if lo
                && office_reads(from)
                && let Some(h) = office(Family::Doc, t)
            {
                return Ok((vec![h], "LibreOffice"));
            }
            if let Some(h) = pandoc_direct() {
                return Ok((vec![h], "pandoc"));
            }
            // Old Word files and the like to Markdown: LibreOffice to DOCX first.
            if lo
                && office_reads(from)
                && let Some((w, ext)) = pandoc_writer(t)
                && e.pandoc_reads("docx")
                && e.pandoc_writes(w)
            {
                return Ok((
                    vec![office(Family::Doc, Target::Docx).expect("docx"), Hop::Pandoc { from: "docx", to: w, ext }],
                    "LibreOffice + pandoc",
                ));
            }
            if matches!(t, Target::Md | Target::Epub) && e.pandoc.is_none() {
                return Err(need(format!("{} needs pandoc", t.name()), &["pandoc"]));
            }
            Err(need(format!("{} need LibreOffice", fam_title(from, kind.family)), &["libreoffice"]))
        }
        Family::Sheet => {
            if t == Target::Json && matches!(from, "csv" | "tsv") {
                return Ok((vec![Hop::Json { tab: from == "tsv" }], "remold"));
            }
            if t == Target::Csv && from == "tsv" {
                return Ok((vec![Hop::TsvToCsv], "remold"));
            }
            if !lo {
                return Err(need(format!("{} need LibreOffice", fam_title(from, kind.family)), &["libreoffice"]));
            }
            let first = office(Family::Sheet, t).expect("every sheet target has a filter");
            if t == Target::Json {
                return Ok((vec![first, Hop::Json { tab: false }], "LibreOffice"));
            }
            Ok((vec![first], "LibreOffice"))
        }
        Family::Slides => {
            if !lo {
                return Err(need(format!("{fam} need LibreOffice"), &["libreoffice"]));
            }
            if matches!(t, Target::Png | Target::Jpg) {
                if e.gs.is_none() {
                    return Err(need("slides as images need Ghostscript".into(), &["ghostscript"]));
                }
                return Ok((
                    vec![office(Family::Slides, Target::Pdf).expect("pdf"), Hop::Pages],
                    "LibreOffice + Ghostscript",
                ));
            }
            Ok((vec![office(Family::Slides, t).expect("every slides target has a filter")], "LibreOffice"))
        }
        _ => Err(Missing { why: "not a document".into(), install: None }),
    }
}

/// `Word files`, `Excel files`, `CSV files`: what the person calls them.
fn fam_title(format: &str, f: Family) -> String {
    match format {
        "doc" | "docx" => "Word files".into(),
        "xls" | "xlsx" => "Excel files".into(),
        "ppt" | "pptx" => "PowerPoint files".into(),
        "odt" | "ods" | "odp" => "OpenDocument files".into(),
        "csv" | "tsv" | "txt" | "rtf" | "html" | "md" => format!("{} files", format.to_uppercase()),
        _ => f.plural().into(),
    }
}

/// A path as a `file://` URL, as LibreOffice wants its settings folder.
pub fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        out.push('/');
    }
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~:".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// LibreOffice, with no window and its own settings, converting `input`
/// into `outdir`.
pub fn office(e: &Engines, filter: &str, infilter: Option<&str>, input: &Path, outdir: &Path) -> Step {
    let lo = &e.office.as_ref().expect("LibreOffice").path;
    let mut s = Step::new(lo, Progress::None)
        .arg(format!("-env:UserInstallation={}", file_url(&crate::engines::office_profile())))
        .args(["--headless", "--invisible", "--norestore", "--nolockcheck", "--nodefault", "--nologo"]);
    if let Some(i) = infilter {
        s = s.arg(format!("--infilter={i}"));
    }
    s.arg("--convert-to").arg(filter).arg("--outdir").arg(outdir).arg(input)
}

/// pandoc, kept from reading anything but the input.
pub fn pandoc(e: &Engines, from: &str, to: &str, input: &Path, out: &Path, title: &str) -> Step {
    let p = e.pandoc.as_ref().expect("pandoc");
    let mut s = Step::new(&p.path, Progress::None).args(["-f", from, "-t", to]);
    // Sandboxed, pandoc reads nothing but the input. Writers that need
    // pandoc's own data files (Word, EPUB, a full web page) can't be, in
    // some versions, but they don't read other files either.
    if version_at_least(&p.version, 2, 15) && matches!(to, "gfm" | "plain" | "rtf" | "markdown") {
        s = s.arg("--sandbox");
    }
    match to {
        "html" => s = s.arg("--standalone").arg("--metadata").arg(format!("pagetitle={title}")),
        "epub" => s = s.arg("--metadata").arg(format!("title={title}")),
        "gfm" | "plain" => s = s.arg("--wrap=none"),
        _ => {}
    }
    s.arg("-o").arg(out).arg(input)
}

fn version_at_least(v: &str, major: u32, minor: u32) -> bool {
    let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (a, b) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
    (a, b) >= (major, minor)
}

/// The text of a PDF: pdftotext keeps the reading order; Ghostscript's
/// text device is the fallback.
pub fn pdf_text(e: &Engines, input: &Path, out: &Path) -> Step {
    if let Some(p) = &e.pdftotext {
        return Step::new(&p.path, Progress::None).args(["-enc", "UTF-8", "-q"]).arg(input).arg(out);
    }
    let gs = &e.gs.as_ref().expect("gs").path;
    Step::new(gs, Progress::None)
        .args(["-q", "-dNOPAUSE", "-dBATCH", "-dSAFER", "-sDEVICE=txtwrite"])
        .arg(gs_out(out))
        .arg(input)
}

// ------------------------------------------------------------------ images

/// One still image in, one out, with resize, quality and metadata handled.
#[allow(clippy::too_many_arguments)]
pub fn image(
    e: &Engines,
    engine: Engine,
    input: &Path,
    out: &Path,
    ext: &str,
    q: u8,
    max_px: Option<u32>,
    keep_meta: bool,
    extra: &[String],
) -> Step {
    match engine {
        Engine::Vips => {
            let vips = &e.vips.as_ref().expect("vips").path;
            let mut opts: Vec<String> = Vec::new();
            match ext {
                "webp" => opts.push(format!("Q={q}")),
                "jpg" => opts.extend([format!("Q={q}"), "optimize_coding".into(), "interlace".into()]),
                "png" => opts.push("compression=9".into()),
                "avif" => opts.extend([format!("Q={q}"), "compression=av1".into()]),
                _ => {}
            }
            if !keep_meta {
                opts.push("strip".into());
            }
            let mut target = out.as_os_str().to_owned();
            target.push(format!("[{}]", opts.join(",")));
            // thumbnail turns the image upright from its EXIF orientation and
            // only ever makes it smaller.
            let size = max_px.unwrap_or(1_000_000).to_string();
            Step::new(vips, Progress::None).arg("thumbnail").arg(input).arg(target).args([
                size.as_str(),
                "--height",
                size.as_str(),
                "--size",
                "down",
            ])
        }
        Engine::Magick => {
            let m = &e.magick.as_ref().expect("magick").path;
            let mut src = input.as_os_str().to_owned();
            src.push("[0]");
            let mut s = Step::new(m, Progress::None).arg(src).arg("-auto-orient");
            if let Some(px) = max_px {
                s = s.args(["-resize".to_string(), format!("{px}x{px}>")]);
            }
            if !keep_meta {
                s = s.arg("-strip");
            }
            match ext {
                "png" => s = s.args(["-define", "png:compression-level=9"]),
                "jpg" => s = s.args(["-interlace", "Plane", "-quality"]).arg(q.to_string()),
                _ => s = s.arg("-quality").arg(q.to_string()),
            }
            s.args(extra).arg(out)
        }
        Engine::Ffmpeg => {
            let ff = &e.ffmpeg.as_ref().expect("ffmpeg").path;
            let mut s = Step::new(ff, Progress::None)
                .args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-i"])
                .arg(input)
                .args(["-frames:v", "1"]);
            if let Some(px) = max_px {
                s = s.args([
                    "-vf".to_string(),
                    format!(
                        "scale=w='min(iw,{px})':h='min(ih,{px})':force_original_aspect_ratio=decrease:flags=lanczos"
                    ),
                ]);
            }
            if !keep_meta {
                s = s.args(["-map_metadata", "-1"]);
            }
            match ext {
                "jpg" => {
                    let qv = (2.0 + (100.0 - q as f64) * 0.29).round() as u32;
                    s = s.args(["-c:v", "mjpeg", "-q:v"]).arg(qv.to_string())
                }
                "webp" => s = s.args(["-c:v", "libwebp", "-quality"]).arg(q.to_string()),
                _ => s = s.args(["-c:v", "png"]),
            }
            s.args(extra).args(["-update", "1"]).arg(out)
        }
    }
}

/// A multi-size Windows icon.
pub fn ico(e: &Engines, input: &Path, out: &Path, extra: &[String]) -> Step {
    let m = &e.magick.as_ref().expect("magick").path;
    let mut src = input.as_os_str().to_owned();
    src.push("[0]");
    Step::new(m, Progress::None)
        .arg(src)
        .args(["-auto-orient", "-background", "none", "-define", "icon:auto-resize=256,128,64,48,32,16"])
        .args(extra)
        .arg(out)
}

/// Ghostscript's OutputFile treats `%` as a pattern.
fn gs_out(path: &Path) -> OsString {
    let mut s = OsString::from("-sOutputFile=");
    s.push(path.to_string_lossy().replace('%', "%%"));
    s
}

/// A JPEG as a one-page PDF the size of the image, with Ghostscript's own
/// viewjpeg.ps: the JPEG goes in as it is, so nothing is recompressed.
pub fn jpeg_to_pdf(e: &Engines, jpg: &Path, out: &Path) -> Step {
    let gs = &e.gs.as_ref().expect("gs").path;
    let name = ps_string(&jpg.to_string_lossy());
    Step::new(gs, Progress::None)
        .args(["-q", "-dNOPAUSE", "-dBATCH", "-sDEVICE=pdfwrite"])
        .arg(gs_out(out))
        .arg(format!("--permit-file-read={}", jpg.display()))
        .arg("viewjpeg.ps")
        .arg("-c")
        .arg(format!("({name}) << /PageSize 2 index viewJPEGgetsize 2 array astore >> setpagedevice viewJPEG"))
}

/// Lossless squeeze in place, when oxipng or jpegoptim is there.
pub fn optimize(e: &Engines, ext: &str, file: &Path) -> Option<Step> {
    match ext {
        "png" => e
            .oxipng
            .as_ref()
            .map(|t| Step::new(&t.path, Progress::None).args(["-q", "-o", "2", "--strip", "safe"]).arg(file)),
        "jpg" => {
            e.jpegoptim.as_ref().map(|t| Step::new(&t.path, Progress::None).args(["-q", "--all-progressive"]).arg(file))
        }
        _ => None,
    }
}

// ------------------------------------------------------------- video, audio

/// The ffmpeg encoder for a target, best first. Two-pass sizing needs an
/// encoder that takes a bitrate.
pub fn video_encoder(e: &Engines, t: Target, fit: bool) -> Option<&'static str> {
    match t {
        Target::Mp4 => e.encoder(&["libx264", "h264_videotoolbox"]),
        Target::Hevc => e.encoder(&["libx265", "hevc_videotoolbox"]),
        Target::Av1 if fit => e.encoder(&["libsvtav1", "libaom-av1"]),
        Target::Av1 => e.encoder(&["libsvtav1", "libaom-av1", "libx265"]),
        Target::Webm => e.encoder(&["libvpx-vp9"]),
        Target::Gif => Some("gif"),
        Target::Mp3 => e.encoder(&["libmp3lame"]),
        Target::M4a => e.encoder(&["aac", "aac_at"]),
        Target::Opus => e.encoder(&["libopus"]),
        _ => None,
    }
}

/// x264's CRF for a quality: 75 is CRF 23, the usual default.
pub fn crf(q: u8) -> u32 {
    (51.0 - 0.373 * q as f64).round().clamp(0.0, 51.0) as u32
}

/// The scale filter that brings a video to `max` lines with even sides, or
/// None when it already fits.
pub fn scale_filter(info: &Info, max: Option<u32>) -> Option<String> {
    let (w, h) = (info.width?, info.height?);
    let (nw, nh) = video_box(w, h, max);
    (nw != w || nh != h).then(|| format!("scale={nw}:{nh}:flags=lanczos"))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Rate {
    /// Constant quality.
    Quality,
    /// Two passes at this video bitrate (kbps): pass 1 or 2, with its log.
    Pass(u8, u32, PathBuf),
    /// One pass at this bitrate.
    Bitrate(u32),
}

fn ffmpeg_base(e: &Engines, input: &Path, info: &Info) -> Step {
    let ff = &e.ffmpeg.as_ref().expect("ffmpeg").path;
    Step::new(ff, Progress::Ffmpeg(info.duration.unwrap_or(0.0)))
        .args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-progress", "pipe:1", "-nostats", "-i"])
        .arg(input)
}

/// A video encode to MP4 or WebM.
pub fn video(e: &Engines, info: &Info, r: &Recipe, input: &Path, out: &Path, rate: &Rate, max: Option<u32>) -> Step {
    let enc = video_encoder(e, r.target, matches!(rate, Rate::Pass(..))).unwrap_or("libx264");
    let mut s = ffmpeg_base(e, input, info).args(["-map", "0:v:0", "-map", "0:a:0?", "-sn", "-dn"]);
    if let Some(f) = scale_filter(info, max) {
        s = s.arg("-vf").arg(f);
    }
    s = s.args(["-c:v", enc, "-pix_fmt", "yuv420p"]);
    let c = crf(r.quality);
    let bitrate = |kbps: u32| format!("{kbps}k");
    match (rate, enc) {
        (Rate::Quality, "libx264") => s = s.args(["-preset", "medium", "-crf"]).arg(c.to_string()),
        (Rate::Quality, "libx265") => {
            s = s.args(["-preset", "medium", "-x265-params", "log-level=error", "-crf"]).arg((c + 5).to_string())
        }
        (Rate::Quality, "libsvtav1") => s = s.args(["-preset", "8", "-crf"]).arg(av1_crf(c).to_string()),
        (Rate::Quality, "libaom-av1") => {
            s = s.args(["-cpu-used", "6", "-row-mt", "1", "-b:v", "0", "-crf"]).arg(av1_crf(c).to_string())
        }
        (Rate::Quality, "libvpx-vp9") => {
            s = s
                .args(["-row-mt", "1", "-deadline", "good", "-cpu-used", "2", "-b:v", "0", "-crf"])
                .arg(av1_crf(c).to_string())
        }
        // Hardware encoders and anything else take a bitrate.
        (Rate::Quality, _) => {
            let est = crate::preset::estimate(
                Kind { family: Family::Video, format: "" },
                info,
                &Recipe { fit: None, kbps: Some(0), ..r.clone() },
            );
            let kbps = match est {
                crate::preset::Estimate::About(b) => (b as f64 * 8.0 / 1000.0 / info.duration.unwrap_or(1.0)) as u32,
                _ => 5000,
            };
            s = s.arg("-b:v").arg(bitrate(kbps.max(300)))
        }
        (Rate::Pass(n, kbps, log), _) => {
            s = s.arg("-b:v").arg(bitrate(*kbps));
            if enc == "libx264" {
                s = s.args(["-preset", "medium"]);
            }
            if enc == "libx265" {
                s = s.args(["-x265-params", "log-level=error"]);
            }
            s = s.arg("-pass").arg(n.to_string()).arg("-passlogfile").arg(log);
            if *n == 1 {
                return s.args(["-an", "-f", "null", if cfg!(windows) { "NUL" } else { "/dev/null" }]);
            }
        }
        (Rate::Bitrate(kbps), _) => s = s.arg("-b:v").arg(bitrate(*kbps)),
    }
    if matches!(enc, "libx265" | "hevc_videotoolbox") {
        // Plays in Apple's players.
        s = s.args(["-tag:v", "hvc1"]);
    }
    let audio_k = r.kbps.unwrap_or(if r.target == Target::Webm { 96 } else { 128 });
    if r.target == Target::Webm {
        s = s.args(["-c:a", "libopus", "-b:a"]).arg(bitrate(audio_k));
    } else {
        s = s.args(["-c:a", "aac", "-b:a"]).arg(bitrate(audio_k)).args(["-movflags", "+faststart"]);
    }
    s.args(&r.extra_args).arg(out)
}

fn av1_crf(x264: u32) -> u32 {
    ((x264 as f64) * 1.25 + 3.0).round().clamp(0.0, 63.0) as u32
}

/// A GIF with a palette made from the clip itself, so colours don't band.
pub fn gif(e: &Engines, info: &Info, r: &Recipe, input: &Path, out: &Path) -> Step {
    let fps = r.fps.unwrap_or(15);
    let w = r.width.unwrap_or(480);
    let graph = format!(
        "fps={fps},scale=w='min(iw,{w})':h=-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle"
    );
    ffmpeg_base(e, input, info)
        .args(["-map", "0:v:0", "-an", "-sn", "-dn", "-vf"])
        .arg(graph)
        .args(["-loop", "0"])
        .args(&r.extra_args)
        .arg(out)
}

/// The sound alone, from audio or from a video.
pub fn audio(e: &Engines, info: &Info, r: &Recipe, kbps: u32, input: &Path, out: &Path) -> Step {
    let enc = video_encoder(e, r.target, false).unwrap_or("aac");
    let mut s = ffmpeg_base(e, input, info)
        .args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-c:a", enc, "-b:a"])
        .arg(format!("{kbps}k"));
    if enc == "libopus" {
        s = s.args(["-vbr", "on"]);
    }
    if r.mono {
        s = s.args(["-ac", "1"]);
    }
    if r.target == Target::M4a {
        s = s.args(["-movflags", "+faststart"]);
    }
    s.args(&r.extra_args).arg(out)
}

// --------------------------------------------------------------------- PDF

/// Rewrite a PDF with Ghostscript at one of its quality levels.
pub fn pdf(
    e: &Engines,
    level: &str,
    gray: bool,
    pages: Option<u32>,
    input: &Path,
    out: &Path,
    extra: &[String],
) -> Step {
    let gs = &e.gs.as_ref().expect("gs").path;
    let mut s = Step::new(gs, pages.map(Progress::Pages).unwrap_or(Progress::None))
        .args([
            "-dNOPAUSE",
            "-dBATCH",
            "-dSAFER",
            "-sDEVICE=pdfwrite",
            "-dCompatibilityLevel=1.5",
            "-dDetectDuplicateImages=true",
        ])
        .arg(format!("-dPDFSETTINGS={level}"));
    if gray {
        s = s.args(["-sColorConversionStrategy=Gray", "-dProcessColorModel=/DeviceGray", "-dOverrideICC"]);
    }
    s.args(extra).arg(gs_out(out)).arg(input)
}

/// qpdf's lossless pass: object streams and better compression.
pub fn qpdf(e: &Engines, input: &Path, out: &Path) -> Option<Step> {
    let q = e.qpdf.as_ref()?;
    Some(
        Step::new(&q.path, Progress::None)
            .args(["--object-streams=generate", "--compress-streams=y", "--recompress-flate", "--compression-level=9"])
            .arg(input)
            .arg(out),
    )
}

/// Every page as an image in `dir`: page-001.png (or slide-001.png) and on.
pub fn pages(e: &Engines, ext: &str, q: u8, pages: Option<u32>, input: &Path, dir: &Path, name: &str) -> Step {
    let gs = &e.gs.as_ref().expect("gs").path;
    let device = if ext == "jpg" { "-sDEVICE=jpeg" } else { "-sDEVICE=png16m" };
    let mut s = Step::new(gs, pages.map(Progress::Pages).unwrap_or(Progress::None)).args([
        "-dNOPAUSE",
        "-dBATCH",
        "-dSAFER",
        device,
        "-r150",
        "-dTextAlphaBits=4",
        "-dGraphicsAlphaBits=4",
    ]);
    if ext == "jpg" {
        s = s.arg(format!("-dJPEGQ={}", q.clamp(10, 100)));
    }
    let mut out = OsString::from("-sOutputFile=");
    out.push(dir.to_string_lossy().replace('%', "%%"));
    out.push(format!("/{name}-%03d.{ext}"));
    s.arg(out).arg(input)
}

/// Ghostscript levels to try for a size limit, starting at the recipe's.
pub fn pdf_levels(q: u8, fit: bool) -> Vec<&'static str> {
    let all = ["/printer", "/ebook", "/screen"];
    let start = pdf_level(q).0;
    if !fit {
        return vec![start];
    }
    let from = all.iter().position(|l| *l == start).unwrap_or(0);
    all[from..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::tests::full;
    use crate::preset::{Preset, builtins};

    fn preset(id: &str) -> Preset {
        builtins().into_iter().find(|p| p.id == id).unwrap()
    }

    fn line(s: &Step) -> String {
        s.line()
    }

    #[test]
    fn vips_makes_web_images_upright_and_stripped() {
        let e = full();
        let s = image(
            &e,
            Engine::Vips,
            Path::new("/p/IMG 1.heic"),
            Path::new("/p/.t.webp"),
            "webp",
            80,
            Some(2560),
            false,
            &[],
        );
        assert_eq!(line(&s), "vips thumbnail '/p/IMG 1.heic' '/p/.t.webp[Q=80,strip]' 2560 --height 2560 --size down");
    }

    #[test]
    fn imagemagick_and_ffmpeg_are_fallbacks() {
        let mut e = full();
        assert_eq!(image_engine(&e, "heic", "webp", Path::new("/a.heic")), Some(Engine::Vips));
        assert_eq!(
            image_engine(&e, "heic", "webp", Path::new("/a[1].heic")),
            Some(Engine::Magick),
            "brackets skip vips"
        );
        e.vips = None;
        assert_eq!(image_engine(&e, "heic", "webp", Path::new("/a.heic")), Some(Engine::Magick));
        e.magick = None;
        assert_eq!(image_engine(&e, "png", "jpg", Path::new("/a.png")), Some(Engine::Ffmpeg));
        assert_eq!(image_engine(&e, "heic", "jpg", Path::new("/a.heic")), None);
        let s = image(&e, Engine::Ffmpeg, Path::new("/a.png"), Path::new("/b.jpg"), "jpg", 82, None, false, &[]);
        assert!(line(&s).contains("-q:v 7") && line(&s).ends_with("-update 1 /b.jpg"), "{}", line(&s));
    }

    #[test]
    fn phone_video_is_h264_1080p_with_fast_start() {
        let e = full();
        let info =
            Info { width: Some(3840), height: Some(2160), duration: Some(60.0), has_audio: true, ..Default::default() };
        let r = preset("phone-video").recipe(Kind { family: Family::Video, format: "mov" });
        let s = video(&e, &info, &r, Path::new("/v.mov"), Path::new("/o.mp4"), &Rate::Quality, r.max_px);
        let l = line(&s);
        assert!(l.contains("-vf scale=1920:1080:flags=lanczos"), "{l}");
        assert!(l.contains("-c:v libx264 -pix_fmt yuv420p -preset medium -crf 23"), "{l}");
        assert!(l.contains("-c:a aac -b:a 128k -movflags +faststart"), "{l}");
        assert!(l.contains("-map 0:v:0 -map '0:a:0?'"), "{l}");
        assert_eq!(s.progress, Progress::Ffmpeg(60.0));
    }

    #[test]
    fn first_pass_writes_nothing() {
        let e = full();
        let info = Info { width: Some(1280), height: Some(720), duration: Some(10.0), ..Default::default() };
        let r = preset("fit-10mb").recipe(Kind { family: Family::Video, format: "mp4" });
        let s =
            video(&e, &info, &r, Path::new("/v.mp4"), Path::new("/o.mp4"), &Rate::Pass(1, 2000, "/t/log".into()), None);
        assert!(
            line(&s).ends_with(&format!(
                "-b:v 2000k -preset medium -pass 1 -passlogfile /t/log -an -f null {}",
                if cfg!(windows) { "NUL" } else { "/dev/null" }
            )),
            "{}",
            line(&s)
        );
    }

    #[test]
    fn hevc_plays_on_apple_devices() {
        let e = full();
        let info = Info { width: Some(1920), height: Some(1080), duration: Some(5.0), ..Default::default() };
        let r = Recipe::custom(Target::Hevc, Family::Video);
        let l = line(&video(&e, &info, &r, Path::new("/v"), Path::new("/o.mp4"), &Rate::Quality, None));
        assert!(l.contains("-crf 28") && l.contains("-tag:v hvc1"), "{l}");
        assert!(!l.contains("-vf"), "no resize when it fits: {l}");
    }

    #[test]
    fn gifs_get_their_own_palette() {
        let e = full();
        let r = preset("gif").recipe(Kind { family: Family::Video, format: "mp4" });
        let l = line(&gif(&e, &Info::default(), &r, Path::new("/v.mp4"), Path::new("/o.gif")));
        assert!(l.contains("palettegen") && l.contains("paletteuse") && l.contains("fps=15"), "{l}");
    }

    #[test]
    fn podcast_audio_is_mono_opus() {
        let e = full();
        let r = preset("podcast-audio").recipe(Kind { family: Family::Audio, format: "wav" });
        let l = line(&audio(&e, &Info::default(), &r, 64, Path::new("/a.wav"), Path::new("/o.opus")));
        assert!(l.contains("-c:a libopus -b:a 64k -vbr on -ac 1 /o.opus"), "{l}");
    }

    #[test]
    fn pdf_commands_escape_percent_signs() {
        let e = full();
        let s = pdf(&e, "/ebook", false, Some(3), Path::new("/a.pdf"), Path::new("/100%/o.pdf"), &[]);
        assert!(line(&s).contains(" -sOutputFile=/100%%/o.pdf /a.pdf"), "{}", line(&s));
        assert_eq!(s.progress, Progress::Pages(3));
        let s = pages(&e, "png", 80, None, Path::new("/a.pdf"), Path::new("/t/d"), "page");
        assert!(line(&s).contains("-sOutputFile=/t/d/page-%03d.png"), "{}", line(&s));
    }

    #[test]
    fn size_limits_step_down_through_ghostscript_levels() {
        assert_eq!(pdf_levels(60, true), vec!["/ebook", "/screen"]);
        assert_eq!(pdf_levels(80, true), vec!["/printer", "/ebook", "/screen"]);
        assert_eq!(pdf_levels(80, false), vec!["/printer"]);
    }

    #[test]
    fn what_is_missing_comes_with_an_install_line() {
        let mut e = full();
        let k = Kind { family: Family::Pdf, format: "pdf" };
        let r = preset("email-pdf").recipe(k);
        assert_eq!(check(k, &r, &e, Path::new("/a.pdf")), Ok("Ghostscript"));
        e.gs = None;
        let m = check(k, &r, &e, Path::new("/a.pdf")).unwrap_err();
        assert!(m.install.unwrap().contains("ghostscript"));
        let k = Kind { family: Family::Image, format: "heic" };
        e.vips = None;
        e.magick = None;
        let m = check(k, &preset("web-image").recipe(k), &e, Path::new("/a.heic")).unwrap_err();
        assert!(m.why.contains("HEIC"), "{}", m.why);
    }

    #[test]
    fn documents_go_to_the_engine_that_does_them_best() {
        let e = full();
        let doc = |f: &'static str| Kind { family: Family::Doc, format: f };
        let (hops, name) = office_plan(doc("docx"), Target::Pdf, &e).unwrap();
        assert_eq!(name, "LibreOffice");
        assert!(matches!(hops[..], [Hop::Office { filter: "pdf", .. }]));
        let (hops, name) = office_plan(doc("md"), Target::Pdf, &e).unwrap();
        assert_eq!(name, "pandoc + LibreOffice");
        assert!(matches!(hops[..], [Hop::Pandoc { to: "docx", .. }, Hop::Office { .. }]));
        let (hops, _) = office_plan(doc("docx"), Target::Md, &e).unwrap();
        assert!(matches!(hops[..], [Hop::Pandoc { from: "docx", to: "gfm", .. }]));
        let (hops, name) = office_plan(doc("doc"), Target::Md, &e).unwrap();
        assert_eq!(name, "LibreOffice + pandoc", "{hops:?}");
        assert!(office_plan(doc("docx"), Target::Docx, &e).unwrap_err().why.contains("already DOCX"));
        let mut e2 = full();
        e2.office = None;
        let m = office_plan(doc("docx"), Target::Pdf, &e2).unwrap_err();
        assert!(m.why.contains("Word files need LibreOffice") && m.install.unwrap().contains("libreoffice-nogui"));
        assert!(office_plan(doc("md"), Target::Html, &e2).is_ok(), "pandoc alone does Markdown to HTML");
    }

    #[test]
    fn sheets_and_slides_take_the_right_route() {
        let mut e = full();
        let csv = Kind { family: Family::Sheet, format: "csv" };
        assert_eq!(office_plan(csv, Target::Json, &e).unwrap(), (vec![Hop::Json { tab: false }], "remold"));
        let (hops, _) = office_plan(csv, Target::Xlsx, &e).unwrap();
        assert!(matches!(hops[..], [Hop::Office { infilter: Some("CSV:44,34,UTF8"), ext: "xlsx", .. }]));
        let x = Kind { family: Family::Sheet, format: "xlsx" };
        let (hops, _) = office_plan(x, Target::Json, &e).unwrap();
        assert!(matches!(hops[..], [Hop::Office { ext: "csv", .. }, Hop::Json { .. }]));
        let deck = Kind { family: Family::Slides, format: "pptx" };
        let (hops, _) = office_plan(deck, Target::Png, &e).unwrap();
        assert_eq!(hops.len(), 2);
        e.office = None;
        assert!(office_plan(csv, Target::Json, &e).is_ok(), "CSV to JSON needs nothing");
        assert!(office_plan(x, Target::Pdf, &e).unwrap_err().why.contains("Excel files need LibreOffice"));
    }

    #[test]
    fn libreoffice_runs_with_its_own_settings_folder() {
        let e = full();
        let l = line(&office(&e, "pdf", None, Path::new("/d/My CV.docx"), Path::new("/t/o")));
        assert!(l.contains("-env:UserInstallation=file:///"), "{l}");
        assert!(l.ends_with("--headless --invisible --norestore --nolockcheck --nodefault --nologo --convert-to pdf --outdir /t/o '/d/My CV.docx'"), "{l}");
        assert_eq!(file_url(Path::new("/tmp/a b")), "file:///tmp/a%20b");
        assert_eq!(file_url(Path::new("C:\\Users\\n")), "file:///C:/Users/n");
        let l = line(&pandoc(&e, "markdown", "html", Path::new("/a.md"), Path::new("/o.html"), "a"));
        assert!(l.contains("--standalone --metadata pagetitle=a"), "{l}");
    }

    #[test]
    fn crf_follows_quality() {
        assert_eq!(crf(75), 23);
        assert!(crf(90) < crf(60));
    }
}
