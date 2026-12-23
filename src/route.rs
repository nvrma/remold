//! Recipes into commands: which engine does a conversion, and the exact
//! arguments it gets. Nothing here runs anything, so every command can be
//! tested.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::engines::Engines;
use crate::info::{Info, ps_string};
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
    /// The folder to run it in; the output's when there's none.
    pub cwd: Option<PathBuf>,
}

impl Step {
    fn new(program: &Path, progress: Progress) -> Self {
        Step { program: program.to_path_buf(), args: vec![], progress, cwd: None }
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
pub fn image_engine(e: &Engines, from: &str, to: &str) -> Option<Engine> {
    if e.vips_reads(from) && e.vips_writes(to) {
        Some(Engine::Vips)
    } else if e.im_reads(from) && e.im_writes(to) {
        Some(Engine::Magick)
    } else if e.ffmpeg_image(from, to) {
        Some(Engine::Ffmpeg)
    } else {
        None
    }
}

/// The engine that keeps an animation moving: ffmpeg writes every frame but
/// can't read an animated WebP, so it only helps with GIFs.
pub fn animation_engine(e: &Engines, from: &str) -> Option<Engine> {
    match image_engine(e, from, "webp")? {
        Engine::Vips => Some(Engine::Vips),
        _ if from == "gif" && e.has_encoder("libwebp_anim") => Some(Engine::Ffmpeg),
        Engine::Magick => Some(Engine::Magick),
        Engine::Ffmpeg => None,
    }
}

/// Which engine would do this conversion, or what's missing.
pub fn check(kind: Kind, r: &Recipe, e: &Engines) -> Result<&'static str, Missing> {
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
                if kind.format != "jpg" && image_engine(e, kind.format, "jpg").is_none() {
                    return Err(need(&format!("can't read {} here", kind.format.to_uppercase()), &["vips"]));
                }
                Ok("Ghostscript")
            }
            _ => match image_engine(e, kind.format, t.ext()) {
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
    /// LibreOffice's `--convert-to`: the filter, and the extension it writes.
    Office { filter: &'static str, ext: &'static str },
    /// pandoc from one format to another.
    Pandoc { from: &'static str, to: &'static str, ext: &'static str },
    /// Rows to JSON records, in remold itself: from the person's own CSV or
    /// TSV, or from the CSV LibreOffice just wrote.
    Json { own: bool },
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

/// How LibreOffice should read a text table: what separates the fields, and
/// the columns (from 0) that are codes, not numbers, so `007` stays `007`.
pub fn table_infilter(sep: char, codes: &[usize]) -> String {
    let columns: Vec<String> = codes.iter().map(|i| format!("{}/2", i + 1)).collect();
    format!("CSV:{},34,UTF8,1,{}", sep as u32, columns.join("/"))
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
    let office = |f: Family, t: Target| office_filter(f, t).map(|(filter, ext)| Hop::Office { filter, ext });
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
                return Ok((vec![Hop::Json { own: true }], "remold"));
            }
            if t == Target::Csv && from == "tsv" {
                return Ok((vec![Hop::TsvToCsv], "remold"));
            }
            if !lo {
                return Err(need(format!("{} need LibreOffice", fam_title(from, kind.family)), &["libreoffice"]));
            }
            let first = office(Family::Sheet, t).expect("every sheet target has a filter");
            if t == Target::Json {
                return Ok((vec![first, Hop::Json { own: false }], "LibreOffice"));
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

/// pandoc, run in the document's own folder, where the pictures it names are.
pub fn pandoc(e: &Engines, from: &str, to: &str, input: &Path, out: &Path, title: &str, home: Option<&Path>) -> Step {
    let p = e.pandoc.as_ref().expect("pandoc");
    let mut s = Step::new(&p.path, Progress::None).args(["-f", from, "-t", to]);
    s.cwd = home.map(Path::to_path_buf);
    // Sandboxed, pandoc reads nothing but the input. Writers that put the
    // pictures in the file (Word, EPUB) have to read those too.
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

/// What to make from one image.
#[derive(Debug, Clone)]
pub struct Pic<'a> {
    pub ext: &'a str,
    pub q: u8,
    pub max_px: Option<u32>,
    pub keep_meta: bool,
    /// The page of a TIFF, from 0.
    pub page: u32,
    /// Every frame of an animation, not only the first.
    pub moving: bool,
    pub extra: &'a [String],
}

/// One image in, one out, upright, with resize, quality and metadata handled.
/// Photos from phones are in wider colours than the web's sRGB: the colours
/// are converted before the profile that explains them is removed.
pub fn image(e: &Engines, engine: Engine, input: &Path, out: &Path, p: &Pic) -> Step {
    let q = p.q;
    match engine {
        Engine::Vips => {
            let vips = &e.vips.as_ref().expect("vips").path;
            let mut opts: Vec<String> = Vec::new();
            match p.ext {
                "webp" => opts.push(format!("Q={q}")),
                // JPG has no transparency: white shows through, not black.
                "jpg" => opts.extend([
                    format!("Q={q}"),
                    "optimize_coding".into(),
                    "interlace".into(),
                    "background=255".into(),
                ]),
                "png" => opts.push("compression=9".into()),
                "avif" => opts.extend([format!("Q={q}"), "compression=av1".into()]),
                _ => {}
            }
            if !p.keep_meta {
                opts.push("strip".into());
            }
            let mut target = out.as_os_str().to_owned();
            target.push(format!("[{}]", opts.join(",")));
            let mut source = input.as_os_str().to_owned();
            if p.moving {
                source.push("[n=-1]");
            } else if p.page > 0 {
                source.push(format!("[page={}]", p.page));
            }
            // thumbnail turns the image upright from its EXIF orientation and
            // only ever makes it smaller.
            let size = p.max_px.unwrap_or(1_000_000).to_string();
            let mut s = Step::new(vips, Progress::None).arg("thumbnail").arg(source).arg(target).args([
                size.as_str(),
                "--height",
                size.as_str(),
                "--size",
                "down",
            ]);
            if !p.keep_meta {
                s = s.args(["--export-profile", "srgb"]);
            }
            s.args(p.extra)
        }
        Engine::Magick => {
            let m = &e.magick.as_ref().expect("magick").path;
            let mut src = input.as_os_str().to_owned();
            if !p.moving {
                src.push(format!("[{}]", p.page));
            }
            let mut s = Step::new(m, Progress::None).arg(src);
            if p.moving {
                // Frames that only hold what changed become whole ones.
                s = s.arg("-coalesce");
            }
            s = s.arg("-auto-orient");
            if let Some(px) = p.max_px {
                s = s.args(["-resize".to_string(), format!("{px}x{px}>")]);
            }
            if p.ext == "jpg" {
                s = s.args(["-background", "white", "-alpha", "remove"]);
            }
            if !p.keep_meta {
                s = to_srgb(s).arg("-strip");
            }
            match p.ext {
                "png" => s = s.args(["-define", "png:compression-level=9"]),
                "jpg" => s = s.args(["-interlace", "Plane", "-quality"]).arg(q.to_string()),
                _ => s = s.arg("-quality").arg(q.to_string()),
            }
            s.args(p.extra).arg(out)
        }
        Engine::Ffmpeg => {
            let ff = &e.ffmpeg.as_ref().expect("ffmpeg").path;
            let mut s =
                Step::new(ff, Progress::None).args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-i"]).arg(input);
            if !p.moving {
                s = s.args(["-frames:v", "1"]);
            }
            let mut filters: Vec<String> = Vec::new();
            if let Some(px) = p.max_px {
                filters.push(format!(
                    "scale=w='min(iw,{px})':h='min(ih,{px})':force_original_aspect_ratio=decrease:flags=lanczos"
                ));
            }
            if p.ext == "jpg" {
                // White under what's transparent.
                filters.push(
                    "format=rgba,split[a][b];[a]drawbox=c=white:t=fill:replace=1[w];[w][b]overlay=format=rgb".into(),
                );
            }
            if !filters.is_empty() {
                s = s.arg("-vf").arg(filters.join(","));
            }
            if !p.keep_meta {
                s = s.args(["-map_metadata", "-1"]);
            }
            match p.ext {
                "jpg" => {
                    let qv = (2.0 + (100.0 - q as f64) * 0.29).round() as u32;
                    s = s.args(["-c:v", "mjpeg", "-q:v"]).arg(qv.to_string())
                }
                "webp" if p.moving => s = s.args(["-c:v", "libwebp_anim", "-loop", "0", "-quality"]).arg(q.to_string()),
                "webp" => s = s.args(["-c:v", "libwebp", "-quality"]).arg(q.to_string()),
                _ => s = s.args(["-c:v", "png"]),
            }
            s = s.args(p.extra);
            if !p.moving {
                s = s.args(["-update", "1"]);
            }
            s.arg(out)
        }
    }
}

/// From whatever colours the image says it's in to sRGB.
fn to_srgb(s: Step) -> Step {
    match crate::engines::srgb() {
        Some(icc) => s.arg("-profile").arg(icc),
        None => s,
    }
}

/// A multi-size Windows icon: square, with see-through edges when the image
/// isn't.
pub fn ico(e: &Engines, input: &Path, out: &Path, extra: &[String]) -> Step {
    let m = &e.magick.as_ref().expect("magick").path;
    let mut src = input.as_os_str().to_owned();
    src.push("[0]");
    let s = Step::new(m, Progress::None).arg(src).args([
        "-auto-orient",
        "-background",
        "none",
        "-resize",
        "256x256",
        "-gravity",
        "center",
        "-extent",
        "256x256",
    ]);
    to_srgb(s).arg("-strip").args(["-define", "icon:auto-resize=256,128,64,48,32,16"]).args(extra).arg(out)
}

/// Ghostscript's OutputFile treats `%` as a pattern.
fn gs_out(path: &Path) -> OsString {
    let mut s = OsString::from("-sOutputFile=");
    s.push(path.to_string_lossy().replace('%', "%%"));
    s
}

/// JPEGs as the pages of a PDF, each the size of its image, with
/// Ghostscript's own viewjpeg.ps: they go in as they are, so nothing is
/// recompressed. Each comes with how far to turn its page, in degrees.
pub fn jpegs_to_pdf(e: &Engines, jpgs: &[(PathBuf, u32)], out: &Path) -> Step {
    let gs = &e.gs.as_ref().expect("gs").path;
    let mut s = Step::new(gs, Progress::None)
        .args(["-q", "-dNOPAUSE", "-dBATCH", "-sDEVICE=pdfwrite", "-dAutoRotatePages=/None"])
        .arg(gs_out(out));
    let mut program = Vec::new();
    for (jpg, turn) in jpgs {
        let name = ps_string(&jpg.to_string_lossy());
        s = s.arg(format!("--permit-file-read={}", jpg.display()));
        program.push(format!("({name}) << /PageSize 2 index viewJPEGgetsize 2 array astore >> setpagedevice"));
        if *turn > 0 {
            program.push(format!("[ {{ThisPage}} << /Rotate {turn} >> /PUT pdfmark"));
        }
        program.push("viewJPEG showpage".into());
    }
    s.arg("viewjpeg.ps").arg("-c").arg(program.join(" "))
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
        Target::Flac => e.encoder(&["flac"]),
        Target::Wav => e.encoder(&["pcm_s16le"]),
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

/// Leave out where it was filmed, unless the person keeps it.
fn no_places(mut s: Step, info: &Info, r: &Recipe) -> Step {
    if !r.keep_metadata {
        for tag in &info.place_tags {
            s = s.arg("-metadata").arg(format!("{tag}="));
        }
    }
    s
}

/// HDR into the colours every screen shows. Without this it plays grey and flat.
const TONEMAP: &str = "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,\
                       zscale=t=bt709:m=bt709:r=tv,format=yuv420p";

/// A video encode to MP4 or WebM.
pub fn video(e: &Engines, info: &Info, r: &Recipe, input: &Path, out: &Path, rate: &Rate, max: Option<u32>) -> Step {
    let enc = video_encoder(e, r.target, matches!(rate, Rate::Pass(..))).unwrap_or("libx264");
    let mut s = ffmpeg_base(e, input, info).args(["-map", "0:v:0", "-map", "0:a:0?", "-sn", "-dn"]);
    let mut filters: Vec<String> = scale_filter(info, max).into_iter().collect();
    // HEVC and AV1 play HDR as HDR; the others get ordinary colours.
    let keeps_hdr = info.hdr && matches!(enc, "libx265" | "libsvtav1");
    if info.hdr && !keeps_hdr && e.tonemap {
        filters.push(TONEMAP.into());
    }
    if !filters.is_empty() {
        s = s.arg("-vf").arg(filters.join(","));
    }
    s = no_places(s, info, r);
    s = s.args(["-c:v", enc, "-pix_fmt", if keeps_hdr { "yuv420p10le" } else { "yuv420p" }]);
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

fn gif_filters(e: &Engines, info: &Info, r: &Recipe) -> String {
    let fps = r.fps.unwrap_or(15);
    let w = r.width.unwrap_or(480);
    let hdr = if info.hdr && e.tonemap { format!(",{TONEMAP}") } else { String::new() };
    format!("fps={fps},scale=w='min(iw,{w})':h=-1:flags=lanczos{hdr}")
}

/// The colours for a GIF, picked from the clip itself so they don't band.
/// Done first and on its own: in one go, ffmpeg holds the whole clip in memory.
pub fn gif_colours(e: &Engines, info: &Info, r: &Recipe, input: &Path, out: &Path) -> Step {
    ffmpeg_base(e, input, info)
        .args(["-map", "0:v:0", "-an", "-sn", "-dn", "-vf"])
        .arg(format!("{},palettegen=stats_mode=diff", gif_filters(e, info, r)))
        .args(["-update", "1"])
        .arg(out)
}

/// The GIF, in the colours from `gif_colours`.
pub fn gif(e: &Engines, info: &Info, r: &Recipe, input: &Path, colours: &Path, out: &Path) -> Step {
    let graph = format!(
        "[0:v:0]{}[v];[v][1:v:0]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle",
        gif_filters(e, info, r)
    );
    ffmpeg_base(e, input, info)
        .arg("-i")
        .arg(colours)
        .arg("-lavfi")
        .arg(graph)
        .args(["-an", "-sn", "-dn", "-loop", "0"])
        .args(&r.extra_args)
        .arg(out)
}

/// The sound alone, from audio or from a video.
pub fn audio(e: &Engines, info: &Info, r: &Recipe, kbps: u32, input: &Path, out: &Path) -> Step {
    let mut enc = video_encoder(e, r.target, false).unwrap_or("aac");
    if enc == "pcm_s16le" && info.deep_audio {
        enc = "pcm_s24le";
    }
    let mut s = ffmpeg_base(e, input, info).args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-c:a", enc]);
    match enc {
        // Left alone, ffmpeg makes 24-bit FLAC from any MP3, twice the size.
        "flac" => s = s.args(["-sample_fmt", if info.deep_audio { "s32" } else { "s16" }]),
        // WAV stops at 4 GB unless it says it's the bigger kind.
        "pcm_s16le" | "pcm_s24le" => s = s.args(["-rf64", "auto"]),
        _ => s = s.arg("-b:a").arg(format!("{kbps}k")),
    }
    if enc == "libopus" {
        s = s.args(["-vbr", "on"]);
    }
    if r.mono {
        s = s.args(["-ac", "1"]);
    }
    if r.target == Target::M4a {
        s = s.args(["-movflags", "+faststart"]);
    }
    no_places(s, info, r).args(&r.extra_args).arg(out)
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
    // Three digits, or more for a book, so the pages sort in order.
    let digits = pages.unwrap_or(0).to_string().len().max(3);
    out.push(format!("/{name}-%0{digits}d.{ext}"));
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
            &Pic { max_px: Some(2560), ..pic("webp", 80) },
        );
        assert_eq!(
            line(&s),
            "vips thumbnail '/p/IMG 1.heic' '/p/.t.webp[Q=80,strip]' 2560 --height 2560 --size down --export-profile srgb"
        );
        // Kept metadata includes the colour profile, so the colours stay as they are.
        let kept = Pic { keep_meta: true, moving: true, ..pic("webp", 80) };
        let l = line(&image(&e, Engine::Vips, Path::new("/a.gif"), Path::new("/o.webp"), &kept));
        assert!(l.contains("'/a.gif[n=-1]' '/o.webp[Q=80]'") && !l.contains("srgb"), "{l}");
    }

    fn pic(ext: &str, q: u8) -> Pic<'_> {
        Pic { ext, q, max_px: None, keep_meta: false, page: 0, moving: false, extra: &[] }
    }

    #[test]
    fn see_through_images_get_a_white_background_as_jpg() {
        let e = full();
        let l = |en| line(&image(&e, en, Path::new("/a.png"), Path::new("/o.jpg"), &pic("jpg", 80)));
        assert!(l(Engine::Vips).contains("background=255"));
        assert!(l(Engine::Magick).contains("-background white -alpha remove"));
        assert!(l(Engine::Ffmpeg).contains("drawbox=c=white"));
        let png = line(&image(&e, Engine::Magick, Path::new("/a.png"), Path::new("/o.png"), &pic("png", 80)));
        assert!(!png.contains("white"), "{png}");
    }

    #[test]
    fn animations_keep_moving_where_an_engine_can() {
        let mut e = full();
        e.vips_ops.insert("gifload".into());
        assert_eq!(animation_engine(&e, "gif"), Some(Engine::Vips));
        e.vips = None;
        assert_eq!(animation_engine(&e, "gif"), Some(Engine::Ffmpeg));
        assert_eq!(animation_engine(&e, "webp"), Some(Engine::Magick));
        e.magick = None;
        assert_eq!(animation_engine(&e, "webp"), None, "ffmpeg can't read an animated WebP");
    }

    #[test]
    fn imagemagick_and_ffmpeg_are_fallbacks() {
        let mut e = full();
        assert_eq!(image_engine(&e, "heic", "webp"), Some(Engine::Vips));
        e.vips = None;
        assert_eq!(image_engine(&e, "heic", "webp"), Some(Engine::Magick));
        e.magick = None;
        assert_eq!(image_engine(&e, "png", "jpg"), Some(Engine::Ffmpeg));
        assert_eq!(image_engine(&e, "heic", "jpg"), None);
        let s = image(&e, Engine::Ffmpeg, Path::new("/a.png"), Path::new("/b.jpg"), &pic("jpg", 82));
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
        let (v, c, o) = (Path::new("/v.mp4"), Path::new("/c.png"), Path::new("/o.gif"));
        let l = line(&gif_colours(&e, &Info::default(), &r, v, c));
        assert!(l.contains("palettegen") && l.contains("fps=15") && l.ends_with("-update 1 /c.png"), "{l}");
        let l = line(&gif(&e, &Info::default(), &r, v, c, o));
        assert!(l.contains("-i /v.mp4 -i /c.png") && l.contains("paletteuse") && !l.contains("palettegen"), "{l}");
    }

    #[test]
    fn hdr_video_gets_ordinary_colours_or_stays_hdr() {
        let mut e = full();
        let info = Info { width: Some(1920), height: Some(1080), hdr: true, ..Default::default() };
        let l = |e: &Engines, t| {
            let r = Recipe::custom(t, Family::Video);
            line(&video(e, &info, &r, Path::new("/v"), Path::new("/o"), &Rate::Quality, None))
        };
        assert!(
            l(&e, Target::Mp4).contains("tonemap=tonemap=hable") && l(&e, Target::Mp4).contains("-pix_fmt yuv420p ")
        );
        let hevc = l(&e, Target::Hevc);
        assert!(!hevc.contains("tonemap") && hevc.contains("yuv420p10le"), "{hevc}");
        e.tonemap = false;
        assert!(!l(&e, Target::Mp4).contains("-vf"), "an ffmpeg without the filters still converts");
    }

    #[test]
    fn videos_lose_their_place_unless_it_is_kept() {
        let e = full();
        let info = Info { place_tags: vec!["location".into(), "location-eng".into()], ..Default::default() };
        let mut r = Recipe::custom(Target::Mp4, Family::Video);
        let l = |r: &Recipe| line(&video(&e, &info, r, Path::new("/v"), Path::new("/o"), &Rate::Quality, None));
        assert!(l(&r).contains("-metadata location= -metadata location-eng="), "{}", l(&r));
        r.keep_metadata = true;
        assert!(!l(&r).contains("-metadata"));
    }

    #[test]
    fn flac_and_wav_are_lossless_and_no_deeper_than_the_original() {
        let e = full();
        let k = Kind { family: Family::Audio, format: "mp3" };
        let l = |t, deep| {
            let r = Recipe::custom(t, Family::Audio);
            assert_eq!(check(k, &r, &e), Ok("ffmpeg"), "{t:?}");
            let info = Info { deep_audio: deep, ..Default::default() };
            line(&audio(&e, &info, &r, 128, Path::new("/a"), Path::new("/o")))
        };
        assert!(l(Target::Flac, false).contains("-c:a flac -sample_fmt s16"));
        assert!(l(Target::Flac, true).contains("-c:a flac -sample_fmt s32"));
        assert!(l(Target::Wav, false).contains("-c:a pcm_s16le") && !l(Target::Wav, false).contains("-b:a"));
        assert!(l(Target::Wav, true).contains("-c:a pcm_s24le"));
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
        let s = pages(&e, "png", 80, Some(1005), Path::new("/a.pdf"), Path::new("/t/d"), "page");
        assert!(line(&s).contains("page-%04d.png"), "a book's pages still sort in order");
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
        assert_eq!(check(k, &r, &e), Ok("Ghostscript"));
        e.gs = None;
        let m = check(k, &r, &e).unwrap_err();
        assert!(m.install.unwrap().contains("ghostscript"));
        let k = Kind { family: Family::Image, format: "heic" };
        e.vips = None;
        e.magick = None;
        let m = check(k, &preset("web-image").recipe(k), &e).unwrap_err();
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
        assert_eq!(office_plan(csv, Target::Json, &e).unwrap(), (vec![Hop::Json { own: true }], "remold"));
        let (hops, _) = office_plan(csv, Target::Xlsx, &e).unwrap();
        assert!(matches!(hops[..], [Hop::Office { ext: "xlsx", .. }]));
        assert_eq!(table_infilter(';', &[1, 3]), "CSV:59,34,UTF8,1,2/2/4/2");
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
        let l = line(&pandoc(&e, "markdown", "html", Path::new("/a.md"), Path::new("/o.html"), "a", None));
        assert!(l.contains("--standalone --metadata pagetitle=a"), "{l}");
    }

    #[test]
    fn crf_follows_quality() {
        assert_eq!(crf(75), 23);
        assert!(crf(90) < crf(60));
    }
}
