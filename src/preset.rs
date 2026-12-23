//! Targets, presets and recipes. A preset is an outcome ("Web image",
//! "Fit under 25 MB"); a recipe is that preset made concrete for one file;
//! the engines turn a recipe into commands.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::info::Info;
use crate::kind::{Family, Kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Target {
    Webp,
    Jpg,
    Png,
    Avif,
    Ico,
    /// From a PDF: a smaller PDF. From an image: a one-page PDF.
    Pdf,
    /// MP4 with H.264, plays everywhere.
    Mp4,
    /// MP4 with HEVC (H.265).
    Hevc,
    /// MP4 with AV1.
    Av1,
    Webm,
    Gif,
    Mp3,
    M4a,
    Opus,
    Flac,
    Wav,
    /// Word.
    Docx,
    Odt,
    Rtf,
    /// Plain text: from a document, or the text of a PDF.
    Txt,
    Md,
    Html,
    Epub,
    Xlsx,
    Ods,
    /// The first sheet as CSV.
    Csv,
    /// Every sheet as its own CSV, in a folder.
    CsvSheets,
    /// The first sheet as JSON records.
    Json,
    Pptx,
    Odp,
}

impl Target {
    pub fn ext(self) -> &'static str {
        match self {
            Target::Webp => "webp",
            Target::Jpg => "jpg",
            Target::Png => "png",
            Target::Avif => "avif",
            Target::Ico => "ico",
            Target::Pdf => "pdf",
            Target::Mp4 | Target::Hevc | Target::Av1 => "mp4",
            Target::Webm => "webm",
            Target::Gif => "gif",
            Target::Mp3 => "mp3",
            Target::M4a => "m4a",
            Target::Opus => "opus",
            Target::Flac => "flac",
            Target::Wav => "wav",
            Target::Docx => "docx",
            Target::Odt => "odt",
            Target::Rtf => "rtf",
            Target::Txt => "txt",
            Target::Md => "md",
            Target::Html => "html",
            Target::Epub => "epub",
            Target::Xlsx => "xlsx",
            Target::Ods => "ods",
            Target::Csv | Target::CsvSheets => "csv",
            Target::Json => "json",
            Target::Pptx => "pptx",
            Target::Odp => "odp",
        }
    }

    /// What it's called in the plan: `webp`, `mp4 hevc`.
    pub fn short(self) -> &'static str {
        match self {
            Target::Mp4 => "mp4",
            Target::Hevc => "mp4 hevc",
            Target::Av1 => "mp4 av1",
            Target::CsvSheets => "csv sheets",
            t => t.ext(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Target::Webp => "WebP",
            Target::Jpg => "JPG",
            Target::Png => "PNG",
            Target::Avif => "AVIF",
            Target::Ico => "ICO icon",
            Target::Pdf => "PDF",
            Target::Mp4 => "MP4 (H.264)",
            Target::Hevc => "MP4 (HEVC)",
            Target::Av1 => "MP4 (AV1)",
            Target::Webm => "WebM (VP9)",
            Target::Gif => "GIF",
            Target::Mp3 => "MP3",
            Target::M4a => "M4A (AAC)",
            Target::Opus => "Opus",
            Target::Flac => "FLAC",
            Target::Wav => "WAV",
            Target::Docx => "Word (DOCX)",
            Target::Odt => "OpenDocument (ODT)",
            Target::Rtf => "Rich text (RTF)",
            Target::Txt => "Plain text",
            Target::Md => "Markdown",
            Target::Html => "Web page (HTML)",
            Target::Epub => "Ebook (EPUB)",
            Target::Xlsx => "Excel (XLSX)",
            Target::Ods => "OpenDocument (ODS)",
            Target::Csv => "CSV",
            Target::CsvSheets => "CSV, every sheet",
            Target::Json => "JSON",
            Target::Pptx => "PowerPoint (PPTX)",
            Target::Odp => "OpenDocument (ODP)",
        }
    }

    /// A word on when to pick it, for the format picker.
    pub fn about(self, from: Family) -> &'static str {
        match (self, from) {
            (Target::Webp, _) => "small, sharp, works in every browser",
            (Target::Jpg, Family::Pdf) => "each page as a JPG, in a folder",
            (Target::Jpg, Family::Slides) => "each slide as a JPG, in a folder",
            (Target::Png, Family::Slides) => "each slide as a PNG, in a folder",
            (Target::Jpg, _) => "photos that open anywhere",
            (Target::Png, Family::Pdf) => "each page as a PNG, in a folder",
            (Target::Png, _) => "lossless, keeps transparency",
            (Target::Avif, _) => "smallest for photos, newer apps only",
            (Target::Ico, _) => "a favicon, 16 to 256 px in one file",
            (Target::Pdf, Family::Pdf) => "the same PDF, smaller",
            (Target::Pdf, Family::Image) => "a one-page PDF",
            (Target::Pdf, Family::Sheet) => "every sheet, ready to print or send",
            (Target::Pdf, Family::Slides) => "the whole deck, for sharing and printing",
            (Target::Pdf, _) => "opens the same everywhere, ready to send",
            (Target::Mp4, _) => "plays everywhere",
            (Target::Hevc, _) => "about half the size of H.264, newer devices",
            (Target::Av1, _) => "smallest video, slow to make",
            (Target::Webm, _) => "for the web, no patents",
            (Target::Gif, _) => "a short loop for chats and docs",
            (Target::Mp3, Family::Video) => "just the sound, as MP3",
            (Target::Mp3, _) => "plays everywhere",
            (Target::M4a, Family::Video) => "just the sound, as M4A",
            (Target::M4a, _) => "small and plays on every phone",
            (Target::Opus, Family::Video) => "just the sound, as Opus",
            (Target::Opus, _) => "smallest for speech and music",
            (Target::Flac, _) => "lossless, about half the size of WAV",
            (Target::Wav, _) => "uncompressed, for editing software",
            (Target::Docx, _) => "opens in Word, Pages and Google Docs",
            (Target::Odt, _) => "LibreOffice's own format",
            (Target::Rtf, _) => "simple formatting, opens almost anywhere",
            (Target::Txt, Family::Pdf) => "the text of every page",
            (Target::Txt, _) => "just the words",
            (Target::Md, _) => "plain-text writing, for notes and Git",
            (Target::Html, Family::Sheet) => "a web page with a table per sheet",
            (Target::Html, _) => "a web page",
            (Target::Epub, _) => "for ebook readers",
            (Target::Xlsx, _) => "opens in Excel, Numbers and Google Sheets",
            (Target::Ods, _) => "LibreOffice's own format",
            (Target::Csv, _) => "the first sheet, comma-separated",
            (Target::CsvSheets, _) => "one CSV per sheet, in a folder",
            (Target::Json, _) => "the first sheet as records, for code",
            (Target::Pptx, _) => "opens in PowerPoint, Keynote and Slides",
            (Target::Odp, _) => "LibreOffice's own format",
        }
    }

    pub fn for_family(f: Family) -> &'static [Target] {
        match f {
            Family::Image => &[Target::Webp, Target::Jpg, Target::Png, Target::Avif, Target::Ico, Target::Pdf],
            Family::Video => &[
                Target::Mp4,
                Target::Hevc,
                Target::Av1,
                Target::Webm,
                Target::Gif,
                Target::Mp3,
                Target::M4a,
                Target::Opus,
            ],
            Family::Audio => &[Target::Mp3, Target::M4a, Target::Opus, Target::Flac, Target::Wav],
            Family::Pdf => &[Target::Pdf, Target::Png, Target::Jpg, Target::Txt],
            Family::Doc => &[
                Target::Pdf,
                Target::Docx,
                Target::Odt,
                Target::Rtf,
                Target::Txt,
                Target::Md,
                Target::Html,
                Target::Epub,
            ],
            Family::Sheet => {
                &[Target::Pdf, Target::Xlsx, Target::Ods, Target::Csv, Target::CsvSheets, Target::Json, Target::Html]
            }
            Family::Slides => &[Target::Pdf, Target::Pptx, Target::Odp, Target::Png, Target::Jpg],
        }
    }

    /// The targets for one file: a document isn't offered its own format.
    pub fn for_kind(k: Kind) -> Vec<Target> {
        Target::for_family(k.family)
            .iter()
            .copied()
            .filter(|t| !(k.family.is_office() && t.same_as(k.format)))
            .collect()
    }

    /// The same format as `format` (`docx`, `csv`): converting would only copy.
    pub fn same_as(self, format: &str) -> bool {
        match self {
            Target::CsvSheets | Target::Json => false,
            Target::Csv => format == "csv",
            Target::Txt => format == "txt",
            t => t.ext() == format,
        }
    }

    /// Makes a folder of files, not one file.
    pub fn is_folder(self, from: Family) -> bool {
        self == Target::CsvSheets
            || (matches!(from, Family::Pdf | Family::Slides) && matches!(self, Target::Png | Target::Jpg))
    }

    pub fn parse(s: &str) -> Option<Target> {
        Some(match s.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "webp" => Target::Webp,
            "jpg" | "jpeg" => Target::Jpg,
            "png" => Target::Png,
            "avif" => Target::Avif,
            "ico" => Target::Ico,
            "pdf" => Target::Pdf,
            "mp4" | "h264" => Target::Mp4,
            "hevc" | "h265" => Target::Hevc,
            "av1" => Target::Av1,
            "webm" | "vp9" => Target::Webm,
            "gif" => Target::Gif,
            "mp3" => Target::Mp3,
            "m4a" | "aac" => Target::M4a,
            "opus" => Target::Opus,
            "flac" => Target::Flac,
            "wav" | "wave" => Target::Wav,
            "docx" | "word" => Target::Docx,
            "odt" => Target::Odt,
            "rtf" => Target::Rtf,
            "txt" | "text" => Target::Txt,
            "md" | "markdown" => Target::Md,
            "html" | "htm" => Target::Html,
            "epub" => Target::Epub,
            "xlsx" | "excel" => Target::Xlsx,
            "ods" => Target::Ods,
            "csv" => Target::Csv,
            "csv-sheets" | "sheets" => Target::CsvSheets,
            "json" => Target::Json,
            "pptx" | "powerpoint" => Target::Pptx,
            "odp" => Target::Odp,
            _ => return None,
        })
    }

    pub fn is_audio(self) -> bool {
        matches!(self, Target::Mp3 | Target::M4a | Target::Opus | Target::Flac | Target::Wav)
    }

    /// Lossless sound: no bitrate to choose.
    pub fn is_lossless(self) -> bool {
        matches!(self, Target::Flac | Target::Wav)
    }

    pub fn is_video(self) -> bool {
        matches!(self, Target::Mp4 | Target::Hevc | Target::Av1 | Target::Webm)
    }

    /// The quality a format starts at, 0 to 100.
    pub fn default_quality(self, from: Family) -> u8 {
        match (self, from) {
            (Target::Webp, _) => 80,
            (Target::Jpg, _) => 82,
            (Target::Avif, _) => 60,
            (Target::Pdf, Family::Pdf) => 60,
            (Target::Pdf, _) => 90,
            (t, _) if t.is_video() => 75,
            _ => 100,
        }
    }

    /// Whether quality means anything for this output.
    pub fn has_quality(self, from: Family) -> bool {
        match self {
            Target::Png | Target::Ico | Target::Gif => false,
            t if t.is_audio() => false,
            Target::Pdf => from == Family::Pdf || from == Family::Image,
            Target::Jpg => !from.is_office() || from == Family::Slides,
            Target::Webp | Target::Avif => true,
            t if t.is_video() => true,
            _ => false,
        }
    }

    pub fn default_kbps(self, mono: bool) -> u32 {
        match self {
            Target::Mp3 => 192,
            Target::M4a => 160,
            Target::Opus if mono => 64,
            Target::Opus => 128,
            _ => 128,
        }
    }
}

/// Everything needed to convert one file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recipe {
    /// The preset it came from, or `custom`.
    pub preset: String,
    pub preset_name: String,
    pub target: Target,
    /// 0 to 100, mapped onto each engine's own scale.
    pub quality: u8,
    /// Images: the longest side. Video: the shortest side (1080 is 1080p).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_px: Option<u32>,
    /// Fit under this many bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<u64>,
    /// Audio bitrate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kbps: Option<u32>,
    pub mono: bool,
    /// GIF frame rate and width.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    pub keep_metadata: bool,
    /// PDFs: in shades of grey.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gray: bool,
    /// Added to the engine's command just before the output: the escape
    /// hatch for flags remold doesn't know.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra_args: Vec<String>,
}

impl Recipe {
    /// A plain format change at the format's own default quality.
    pub fn custom(target: Target, from: Family) -> Self {
        Recipe {
            preset: "custom".into(),
            preset_name: "Custom".into(),
            target,
            quality: target.default_quality(from),
            max_px: None,
            fit: None,
            kbps: (target.is_audio() && !target.is_lossless()).then(|| target.default_kbps(false)),
            mono: false,
            fps: (target == Target::Gif).then_some(15),
            width: (target == Target::Gif).then_some(480),
            keep_metadata: false,
            gray: false,
            extra_args: vec![],
        }
    }

    /// Turn quality (or the audio bitrate) up or down. False when this
    /// output has no such setting.
    pub fn nudge(&mut self, up: bool, from: Family) -> bool {
        if self.target.is_lossless() {
            return false;
        }
        if self.target.is_audio() {
            let k = self.kbps.unwrap_or(self.target.default_kbps(self.mono)) as i32;
            self.kbps = Some((k + if up { 16 } else { -16 }).clamp(24, 320) as u32);
            self.fit = None;
            return true;
        }
        if !self.target.has_quality(from) {
            return false;
        }
        let q = self.quality as i32 + if up { 5 } else { -5 };
        self.quality = q.clamp(5, 100) as u8;
        // A chosen quality and a size limit fight; the quality wins.
        self.fit = None;
        true
    }

    /// The settings in a sentence, for the plan and the results.
    pub fn describe(&self, kind: Kind) -> String {
        let t = self.target;
        let mut parts: Vec<String> = Vec::new();
        let pages = kind.family == Family::Pdf && matches!(t, Target::Png | Target::Jpg);
        if let Some(words) = office_words(kind, t) {
            parts.push(words);
        } else if let (Some(fit), Target::Pdf, Family::Pdf) = (self.fit, t, kind.family) {
            parts.push(format!(
                "a smaller PDF ({} images), lower if it's still over {}",
                pdf_level(self.quality).1,
                bytes(fit)
            ));
        } else if let Some(fit) = self.fit {
            let what = if pages { "pages" } else { t.name() };
            parts.push(format!("{what}, made to fit under {}", bytes(fit)));
            if t.is_video() {
                parts.push("two passes, so the size lands close to the limit".into());
            }
        } else if pages {
            parts.push(format!("each page as a {} at 150 dpi, in a folder", t.name()));
        } else if t == Target::Pdf && kind.family == Family::Pdf {
            parts.push(format!("a smaller PDF ({} images)", pdf_level(self.quality).1));
        } else if t == Target::Txt && kind.family == Family::Pdf {
            parts.push("the text of every page, as plain text".into());
        } else if t.is_lossless() {
            parts.push(format!("{}, lossless", t.name()));
        } else if t.is_audio() {
            let k = self.kbps.unwrap_or(t.default_kbps(self.mono));
            parts.push(format!("{} at {k} kbps{}", t.name(), if self.mono { " mono" } else { "" }));
        } else if t == Target::Gif {
            parts.push(format!(
                "GIF at {} fps, {} px wide, colours picked from the clip",
                self.fps.unwrap_or(15),
                self.width.unwrap_or(480)
            ));
        } else if t.has_quality(kind.family) {
            parts.push(format!("{} at quality {}", t.name(), self.quality));
        } else {
            parts.push(t.name().to_string());
        }
        if let Some(px) = self.max_px {
            if t.is_video() {
                parts.push(format!("at most {px}p"));
            } else if kind.family == Family::Image {
                parts.push(format!("at most {px} px on the long side"));
            }
        }
        if t.is_video() {
            if t == Target::Webm {
                parts.push("Opus audio".into());
            } else {
                parts.push("AAC audio, starts playing before it's fully downloaded".into());
            }
        }
        if kind.family == Family::Video && t.is_audio() {
            parts.push("just the sound".into());
        }
        if self.gray {
            parts.push("in shades of grey".into());
        }
        if kind.family == Family::Image && t != Target::Ico {
            parts.push(if self.keep_metadata { "metadata kept" } else { "metadata and location removed" }.into());
        }
        if kind.family == Family::Video && t.is_video() {
            parts.push(if self.keep_metadata { "location kept" } else { "location removed" }.into());
        }
        if !self.extra_args.is_empty() {
            parts.push(format!("plus {}", self.extra_args.join(" ")));
        }
        let mut s = parts.join(", ");
        if let Some(c) = s.get(..1) {
            s = c.to_uppercase() + &s[1..];
        }
        s
    }
}

/// What a document, sheet or deck turns into, in words.
fn office_words(kind: Kind, t: Target) -> Option<String> {
    if !kind.family.is_office() {
        return None;
    }
    let from = kind.format;
    Some(
        match (kind.family, t) {
            (Family::Sheet, Target::Pdf) => "a PDF of every sheet, laid out as LibreOffice prints it",
            (Family::Slides, Target::Pdf) => "a PDF with one page per slide",
            (_, Target::Pdf) if from == "md" => "a PDF, set from the Markdown by pandoc and LibreOffice",
            (_, Target::Pdf) => "a PDF, laid out as LibreOffice prints it",
            (Family::Slides, Target::Png | Target::Jpg) => {
                return Some(format!("each slide as a {} at 150 dpi, in a folder", t.name()));
            }
            (_, Target::Docx) => "a Word document (DOCX)",
            (_, Target::Odt) => "an OpenDocument text file (ODT)",
            (_, Target::Rtf) => "rich text (RTF)",
            (_, Target::Txt) => "plain text: just the words, in UTF-8",
            (_, Target::Md) => {
                "Markdown (GitHub style): headings, lists, links and tables; pictures aren't carried over"
            }
            (Family::Sheet, Target::Html) => "a web page with a table for each sheet",
            (_, Target::Html) => "a web page (HTML)",
            (_, Target::Epub) => "an ebook (EPUB)",
            (_, Target::Xlsx) => "an Excel workbook (XLSX)",
            (_, Target::Ods) => "an OpenDocument spreadsheet (ODS)",
            (_, Target::Csv) if from == "tsv" => "CSV: commas in place of tabs, UTF-8",
            (_, Target::Csv) => "the first sheet as CSV (UTF-8, commas)",
            (_, Target::CsvSheets) => "every sheet as its own CSV, in a folder",
            (_, Target::Json) => "the first sheet as JSON: one record per row, named by the header row",
            (_, Target::Pptx) => "a PowerPoint deck (PPTX)",
            (_, Target::Odp) => "OpenDocument slides (ODP)",
            _ => return None,
        }
        .to_string(),
    )
}

/// Ghostscript's setting for a quality: (name, how it reads to people).
pub fn pdf_level(q: u8) -> (&'static str, &'static str) {
    match q {
        0..=39 => ("/screen", "72 dpi"),
        40..=69 => ("/ebook", "150 dpi"),
        70..=89 => ("/printer", "300 dpi"),
        _ => ("/prepress", "300 dpi, colour kept"),
    }
}

/// `3.1 MB`, `612 KB`, `18 B`.
pub fn bytes(n: u64) -> String {
    let f = n as f64;
    if n < 1000 {
        format!("{n} B")
    } else if f < 1e6 {
        format!("{:.0} KB", f / 1e3)
    } else if f < 1e9 {
        let mb = f / 1e6;
        if mb < 10.0 { format!("{mb:.1} MB") } else { format!("{mb:.0} MB") }
    } else {
        format!("{:.1} GB", f / 1e9)
    }
}

/// `25MB`, `10 mb`, `800k`, `1.5G` into bytes (decimal units, like file
/// managers and mail limits).
pub fn parse_bytes(s: &str) -> Option<u64> {
    let s = s.trim().to_ascii_lowercase().replace(' ', "");
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let n: f64 = num.parse().ok()?;
    let mult = match unit.trim_end_matches('b') {
        "" if unit.is_empty() => 1e6,
        "" => 1.0,
        "k" => 1e3,
        "m" => 1e6,
        "g" => 1e9,
        _ => return None,
    };
    (n > 0.0).then_some((n * mult) as u64)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub about: String,
    /// Which kinds of file it's for; empty means whatever the target takes.
    #[serde(default)]
    pub families: Vec<Family>,
    /// None: keep the format where that makes sense (fit presets).
    pub target: Option<Target>,
    pub quality: Option<u8>,
    pub max_px: Option<u32>,
    pub fit_mb: Option<f64>,
    pub kbps: Option<u32>,
    #[serde(default)]
    pub mono: bool,
    pub fps: Option<u32>,
    pub width: Option<u32>,
    #[serde(default)]
    pub keep_metadata: bool,
    /// PDFs in shades of grey.
    #[serde(default)]
    pub gray: bool,
    #[serde(default)]
    pub extra_args: Vec<String>,
    #[serde(skip)]
    pub builtin: bool,
}

impl Preset {
    pub fn applies(&self, f: Family) -> bool {
        if !self.families.is_empty() {
            return self.families.contains(&f);
        }
        match self.target {
            Some(t) => Target::for_family(f).contains(&t),
            None => true,
        }
    }

    pub fn recipe(&self, kind: Kind) -> Recipe {
        let target = self.target.unwrap_or(match kind.family {
            // Keep the format when it's already a good one.
            Family::Image => match kind.format {
                "jpg" => Target::Jpg,
                "png" if self.fit_mb.is_none() => Target::Png,
                "avif" => Target::Avif,
                _ => Target::Webp,
            },
            Family::Video => Target::Mp4,
            Family::Audio => match kind.format {
                "mp3" => Target::Mp3,
                "opus" => Target::Opus,
                _ => Target::M4a,
            },
            Family::Pdf | Family::Doc | Family::Sheet | Family::Slides => Target::Pdf,
        });
        let mut r = Recipe::custom(target, kind.family);
        r.preset = self.id.clone();
        r.preset_name = self.name.clone();
        if let Some(q) = self.quality {
            r.quality = q.min(100);
        }
        r.max_px = self.max_px;
        r.fit = self.fit_mb.map(|mb| (mb * 1e6) as u64);
        if target.is_audio() && !target.is_lossless() {
            r.kbps = Some(self.kbps.unwrap_or(target.default_kbps(self.mono)));
        }
        r.gray = self.gray;
        r.mono = self.mono;
        if self.fps.is_some() {
            r.fps = self.fps;
        }
        if self.width.is_some() {
            r.width = self.width;
        }
        r.keep_metadata = self.keep_metadata;
        r.extra_args = self.extra_args.clone();
        r
    }
}

fn builtin(id: &str, name: &str, about: &str, families: &[Family], target: Option<Target>) -> Preset {
    Preset {
        id: id.into(),
        name: name.into(),
        about: about.into(),
        families: families.to_vec(),
        target,
        quality: None,
        max_px: None,
        fit_mb: None,
        kbps: None,
        mono: false,
        fps: None,
        width: None,
        keep_metadata: false,
        gray: false,
        extra_args: vec![],
        builtin: true,
    }
}

pub fn builtins() -> Vec<Preset> {
    use Family::*;
    vec![
        Preset {
            quality: Some(80),
            max_px: Some(2560),
            ..builtin("web-image", "Web image", "WebP, at most 2560 px, no metadata", &[Image], Some(Target::Webp))
        },
        Preset {
            quality: Some(80),
            ..builtin("smaller-image", "Smaller image", "same format, smaller file", &[Image], None)
        },
        Preset {
            quality: Some(75),
            max_px: Some(1080),
            ..builtin("phone-video", "Phone video", "H.264 up to 1080p, plays everywhere", &[Video], Some(Target::Mp4))
        },
        Preset {
            quality: Some(85),
            ..builtin("archive-video", "Archive video", "AV1, full size, high quality", &[Video], Some(Target::Av1))
        },
        Preset {
            fps: Some(15),
            width: Some(480),
            ..builtin("gif", "GIF from clip", "15 fps, 480 px wide", &[Video], Some(Target::Gif))
        },
        Preset {
            kbps: Some(160),
            ..builtin(
                "smaller-audio",
                "Smaller audio",
                "M4A at 160 kbps, plays on every phone",
                &[Audio, Video],
                Some(Target::M4a),
            )
        },
        Preset {
            kbps: Some(64),
            mono: true,
            ..builtin(
                "podcast-audio",
                "Podcast audio",
                "Opus 64 kbps mono, great for speech",
                &[Audio, Video],
                Some(Target::Opus),
            )
        },
        Preset {
            quality: Some(60),
            fit_mb: Some(10.0),
            ..builtin("email-pdf", "Email PDF", "150 dpi images, aims under 10 MB", &[Pdf], Some(Target::Pdf))
        },
        Preset {
            quality: Some(80),
            ..builtin("pdf-pages", "PDF pages as images", "each page as a PNG, in a folder", &[Pdf], Some(Target::Png))
        },
        Preset {
            quality: Some(60),
            gray: true,
            ..builtin("gray-pdf", "Grayscale PDF", "for printing in black and white", &[Pdf], Some(Target::Pdf))
        },
        builtin("plain-text", "Plain text", "just the words, from a PDF or a document", &[Pdf, Doc], Some(Target::Txt)),
        builtin(
            "lossless-audio",
            "Lossless audio",
            "FLAC: nothing lost, half the size of WAV",
            &[Audio],
            Some(Target::Flac),
        ),
        builtin("doc-pdf", "Document to PDF", "Word, Markdown and more, ready to send", &[Doc], Some(Target::Pdf)),
        builtin("word", "Word document", "DOCX for Word, Pages and Google Docs", &[Doc], Some(Target::Docx)),
        builtin("markdown", "Markdown", "plain-text writing, for notes and Git", &[Doc], Some(Target::Md)),
        builtin("ebook", "Ebook", "EPUB for ebook readers", &[Doc], Some(Target::Epub)),
        builtin("sheet-pdf", "Sheet to PDF", "every sheet, ready to print or send", &[Sheet], Some(Target::Pdf)),
        builtin("excel", "Excel workbook", "XLSX for Excel, Numbers and Google Sheets", &[Sheet], Some(Target::Xlsx)),
        builtin("csv", "CSV", "the first sheet, comma-separated", &[Sheet], Some(Target::Csv)),
        builtin(
            "csv-sheets",
            "Every sheet as CSV",
            "one CSV per sheet, in a folder",
            &[Sheet],
            Some(Target::CsvSheets),
        ),
        builtin(
            "json-rows",
            "JSON records",
            "the first sheet as JSON, one record per row",
            &[Sheet],
            Some(Target::Json),
        ),
        builtin("slides-pdf", "Slides to PDF", "one page per slide, for sharing", &[Slides], Some(Target::Pdf)),
        builtin("slides-images", "Slides as images", "each slide as a PNG, in a folder", &[Slides], Some(Target::Png)),
        builtin("powerpoint", "PowerPoint", "PPTX for PowerPoint, Keynote and Slides", &[Slides], Some(Target::Pptx)),
        Preset {
            fit_mb: Some(10.0),
            ..builtin("fit-10mb", "Fit under 10 MB", "as good as fits in 10 MB", &[Image, Video, Audio, Pdf], None)
        },
        Preset {
            fit_mb: Some(25.0),
            ..builtin("fit-25mb", "Fit under 25 MB", "as good as fits in 25 MB", &[Image, Video, Audio, Pdf], None)
        },
    ]
}

/// The preset a file starts with.
pub fn default_for(k: Kind) -> &'static str {
    match k.family {
        Family::Image => "web-image",
        Family::Video => "phone-video",
        Family::Audio => "smaller-audio",
        Family::Pdf => "email-pdf",
        Family::Doc => "doc-pdf",
        // Text tables usually want to become a workbook.
        Family::Sheet if matches!(k.format, "csv" | "tsv") => "excel",
        Family::Sheet => "sheet-pdf",
        Family::Slides => "slides-pdf",
    }
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    preset: Vec<Preset>,
}

pub fn user_file() -> Option<PathBuf> {
    crate::settings::config_dir().map(|d| d.join("presets.toml"))
}

/// The built-in presets, then yours from presets.toml (one with the same id
/// replaces the built-in). A broken file is reported, never fatal.
pub fn load() -> (Vec<Preset>, Option<String>) {
    let mut all = builtins();
    let Some(path) = user_file() else { return (all, None) };
    let Ok(text) = std::fs::read_to_string(&path) else { return (all, None) };
    match parse_user(&text) {
        Ok(mine) => {
            for p in mine {
                match all.iter_mut().find(|b| b.id == p.id) {
                    Some(b) => *b = p,
                    None => all.push(p),
                }
            }
            (all, None)
        }
        Err(e) => (all, Some(format!("{}: {e}", path.display()))),
    }
}

pub fn parse_user(text: &str) -> Result<Vec<Preset>, String> {
    let f: File = toml::from_str(text).map_err(|e| e.message().to_string())?;
    for p in &f.preset {
        if p.id.is_empty() || p.id.contains(char::is_whitespace) {
            return Err(format!("preset id '{}' needs to be one word", p.id));
        }
        if p.target.is_none() && p.fit_mb.is_none() {
            return Err(format!("preset '{}' needs a target or a fit_mb", p.id));
        }
    }
    Ok(f.preset)
}

pub const EXAMPLE: &str = r#"# remold presets. Each [[preset]] shows up in the preset list next to the
# built-in ones; using the id of a built-in one replaces it.
#
# target:   webp jpg png avif ico pdf · mp4 hevc av1 webm gif · mp3 m4a opus flac wav
#           docx odt rtf txt md html epub · xlsx ods csv csv-sheets json · pptx odp
# families: image video audio pdf doc sheet slides (optional; default: whatever the target takes)
# quality:  0-100      max_px: images = long side, video = short side (1080 = 1080p)
# fit_mb:   aim under this size   kbps / mono: audio   fps / width: gif   gray: PDFs
# extra_args: added to the engine's command just before the output file

[[preset]]
id = "small-jpg"
name = "Small JPG"
about = "for chat apps"
target = "jpg"
quality = 70
max_px = 1600

[[preset]]
id = "720p"
name = "720p video"
target = "mp4"
quality = 70
max_px = 720
"#;

/// About how big the output will be. Real sizes come after; these only
/// help pick a preset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Estimate {
    About(u64),
    AtMost(u64),
    Unknown,
}

pub fn estimate(kind: Kind, info: &Info, r: &Recipe) -> Estimate {
    if let Some(fit) = r.fit {
        return Estimate::AtMost(fit.min(info.size.max(1)));
    }
    let t = r.target;
    let q = r.quality as f64;
    match kind.family {
        Family::Image => {
            let (Some(w), Some(h)) = (info.width, info.height) else { return Estimate::Unknown };
            let (w, h) = fit_box(w, h, r.max_px);
            let px = w as f64 * h as f64;
            // Bytes per pixel for an ordinary photo at this quality.
            let bpp = match t {
                Target::Webp => 0.03 + 0.0018 * q,
                Target::Jpg => 0.05 + 0.0030 * q,
                Target::Avif => 0.02 + 0.0010 * q,
                _ => return Estimate::Unknown,
            };
            Estimate::About((px * bpp) as u64)
        }
        Family::Video | Family::Audio => {
            let Some(d) = info.duration.filter(|d| *d > 0.0) else { return Estimate::Unknown };
            let audio = r.kbps.unwrap_or(128) as f64;
            if t.is_audio() {
                return Estimate::About((audio * 1000.0 / 8.0 * d) as u64);
            }
            if !t.is_video() {
                return Estimate::Unknown;
            }
            let (Some(w), Some(h)) = (info.width, info.height) else { return Estimate::Unknown };
            let (w, h) = video_box(w, h, r.max_px);
            let scale = (w as f64 * h as f64 / (1920.0 * 1080.0)).powf(0.75);
            let codec = match t {
                Target::Hevc => 0.6,
                Target::Av1 => 0.5,
                Target::Webm => 0.6,
                _ => 1.0,
            };
            let kbps = 5000.0 * scale * codec * 2f64.powf((q - 75.0) / 15.0);
            let audio = if info.has_audio { if t == Target::Webm { 96.0 } else { 128.0 } } else { 0.0 };
            Estimate::About(((kbps + audio) * 1000.0 / 8.0 * d) as u64)
        }
        _ => Estimate::Unknown,
    }
}

/// Width and height scaled down so the long side is at most `max`.
pub fn fit_box(w: u32, h: u32, max: Option<u32>) -> (u32, u32) {
    match max {
        Some(m) if w.max(h) > m => {
            let s = m as f64 / w.max(h) as f64;
            (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1))
        }
        _ => (w, h),
    }
}

/// Video size with the short side at most `max` (1080 is 1080p), both
/// sides even, as H.264 needs.
pub fn video_box(w: u32, h: u32, max: Option<u32>) -> (u32, u32) {
    let (w, h) = match max {
        Some(m) if w.min(h) > m => {
            let s = m as f64 / w.min(h) as f64;
            ((w as f64 * s).round() as u32, (h as f64 * s).round() as u32)
        }
        _ => (w, h),
    };
    ((w / 2 * 2).max(2), (h / 2 * 2).max(2))
}

/// Where the output of `input` goes, before any `-1` is added: the name, and
/// whether it's a folder (PDF pages).
pub fn out_name(input: &Path, kind: Kind, r: &Recipe) -> (String, bool) {
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
    if r.target.is_folder(kind.family) {
        let what = match (kind.family, r.target) {
            (_, Target::CsvSheets) => "sheets",
            (Family::Slides, _) => "slides",
            _ => "pages",
        };
        return (format!("{stem}-{what}"), true);
    }
    let ext = r.target.ext();
    // Same format out as in: say it's the small one.
    if kind.format == ext { (format!("{stem}-min.{ext}"), false) } else { (format!("{stem}.{ext}"), false) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(family: Family, format: &'static str) -> Kind {
        Kind { family, format }
    }

    fn preset(id: &str) -> Preset {
        builtins().into_iter().find(|p| p.id == id).unwrap()
    }

    #[test]
    fn sizes_read_and_parse_like_people_write_them() {
        assert_eq!(bytes(18), "18 B");
        assert_eq!(bytes(612_000), "612 KB");
        assert_eq!(bytes(3_140_000), "3.1 MB");
        assert_eq!(bytes(141_000_000), "141 MB");
        assert_eq!(parse_bytes("25MB"), Some(25_000_000));
        assert_eq!(parse_bytes("10 mb"), Some(10_000_000));
        assert_eq!(parse_bytes("800k"), Some(800_000));
        assert_eq!(parse_bytes("1.5G"), Some(1_500_000_000));
        assert_eq!(parse_bytes("25"), Some(25_000_000), "a bare number is megabytes");
        assert_eq!(parse_bytes("lots"), None);
    }

    #[test]
    fn every_family_has_a_default_preset_that_applies_to_it() {
        let all = builtins();
        for (f, fmt) in [
            (Family::Image, "jpg"),
            (Family::Video, "mp4"),
            (Family::Audio, "wav"),
            (Family::Pdf, "pdf"),
            (Family::Doc, "docx"),
            (Family::Doc, "md"),
            (Family::Sheet, "xlsx"),
            (Family::Sheet, "csv"),
            (Family::Slides, "pptx"),
        ] {
            let k = kind(f, fmt);
            let p = all.iter().find(|p| p.id == default_for(k)).unwrap();
            assert!(p.applies(f), "{}", p.id);
            let r = p.recipe(k);
            assert!(Target::for_kind(k).contains(&r.target), "{:?} for {fmt}", r.target);
        }
        assert_eq!(default_for(kind(Family::Sheet, "csv")), "excel");
    }

    #[test]
    fn fit_presets_keep_good_formats() {
        let fit = preset("fit-25mb");
        assert_eq!(fit.recipe(kind(Family::Image, "jpg")).target, Target::Jpg);
        assert_eq!(fit.recipe(kind(Family::Image, "heic")).target, Target::Webp);
        assert_eq!(fit.recipe(kind(Family::Image, "png")).target, Target::Webp);
        assert_eq!(fit.recipe(kind(Family::Video, "mov")).target, Target::Mp4);
        assert_eq!(fit.recipe(kind(Family::Pdf, "pdf")).fit, Some(25_000_000));
        assert!(fit.applies(Family::Audio));
        assert!(!preset("gif").applies(Family::Image));
    }

    #[test]
    fn recipes_describe_themselves() {
        let img = kind(Family::Image, "heic");
        let r = preset("web-image").recipe(img);
        assert_eq!(
            r.describe(img),
            "WebP at quality 80, at most 2560 px on the long side, metadata and location removed"
        );
        let v = kind(Family::Video, "mov");
        let r = preset("phone-video").recipe(v);
        assert!(r.describe(v).starts_with("MP4 (H.264) at quality 75, at most 1080p"), "{}", r.describe(v));
        let pdf = kind(Family::Pdf, "pdf");
        assert_eq!(preset("pdf-pages").recipe(pdf).describe(pdf), "Each page as a PNG at 150 dpi, in a folder");
        let r = preset("podcast-audio").recipe(v);
        assert_eq!(r.describe(v), "Opus at 64 kbps mono, just the sound");
    }

    #[test]
    fn nudging_quality_drops_the_size_limit() {
        let img = kind(Family::Image, "jpg");
        let mut r = preset("fit-10mb").recipe(img);
        assert!(r.fit.is_some());
        assert!(r.nudge(false, Family::Image));
        assert_eq!(r.fit, None);
        let mut png = Recipe::custom(Target::Png, Family::Image);
        assert!(!png.nudge(true, Family::Image), "PNG has no quality");
        let mut a = Recipe::custom(Target::Opus, Family::Audio);
        assert!(a.nudge(true, Family::Audio));
        assert_eq!(a.kbps, Some(144));
    }

    #[test]
    fn boxes_keep_the_shape() {
        assert_eq!(fit_box(4032, 3024, Some(2560)), (2560, 1920));
        assert_eq!(fit_box(800, 600, Some(2560)), (800, 600));
        assert_eq!(video_box(3840, 2160, Some(1080)), (1920, 1080));
        assert_eq!(video_box(1080, 1920, Some(720)), (720, 1280));
        assert_eq!(video_box(1279, 721, None), (1278, 720));
    }

    #[test]
    fn output_names_never_match_the_input() {
        let r = preset("web-image").recipe(kind(Family::Image, "heic"));
        assert_eq!(out_name(Path::new("/p/IMG_1.heic"), kind(Family::Image, "heic"), &r), ("IMG_1.webp".into(), false));
        let r = preset("email-pdf").recipe(kind(Family::Pdf, "pdf"));
        assert_eq!(out_name(Path::new("/p/scan.pdf"), kind(Family::Pdf, "pdf"), &r), ("scan-min.pdf".into(), false));
        let r = preset("pdf-pages").recipe(kind(Family::Pdf, "pdf"));
        assert_eq!(out_name(Path::new("/p/scan.pdf"), kind(Family::Pdf, "pdf"), &r), ("scan-pages".into(), true));
        let deck = kind(Family::Slides, "pptx");
        let r = preset("slides-images").recipe(deck);
        assert_eq!(out_name(Path::new("/p/talk.pptx"), deck, &r), ("talk-slides".into(), true));
        let book = kind(Family::Sheet, "xlsx");
        let r = preset("csv-sheets").recipe(book);
        assert_eq!(out_name(Path::new("/p/q3.xlsx"), book, &r), ("q3-sheets".into(), true));
        let doc = kind(Family::Doc, "docx");
        assert_eq!(out_name(Path::new("/p/cv.docx"), doc, &preset("doc-pdf").recipe(doc)), ("cv.pdf".into(), false));
    }

    #[test]
    fn documents_are_never_offered_their_own_format() {
        let docx = kind(Family::Doc, "docx");
        let ts = Target::for_kind(docx);
        assert!(ts.contains(&Target::Pdf) && ts.contains(&Target::Md) && !ts.contains(&Target::Docx));
        let csv = kind(Family::Sheet, "csv");
        let ts = Target::for_kind(csv);
        assert!(!ts.contains(&Target::Csv) && ts.contains(&Target::Json) && ts.contains(&Target::Xlsx));
        // A PDF can still become a smaller PDF.
        assert!(Target::for_kind(kind(Family::Pdf, "pdf")).contains(&Target::Pdf));
        assert!(!preset("fit-25mb").applies(Family::Doc));
        assert!(preset("plain-text").applies(Family::Pdf) && preset("plain-text").applies(Family::Doc));
    }

    #[test]
    fn office_recipes_describe_themselves() {
        let md = kind(Family::Doc, "md");
        assert!(preset("doc-pdf").recipe(md).describe(md).contains("pandoc"));
        let x = kind(Family::Sheet, "xlsx");
        assert!(preset("json-rows").recipe(x).describe(x).starts_with("The first sheet as JSON"));
        let p = kind(Family::Pdf, "pdf");
        assert!(preset("gray-pdf").recipe(p).describe(p).contains("grey"));
        let a = kind(Family::Audio, "wav");
        let mut r = preset("lossless-audio").recipe(a);
        assert_eq!(r.describe(a), "FLAC, lossless");
        assert!(!r.nudge(true, Family::Audio), "no bitrate to change");
    }

    #[test]
    fn your_presets_are_checked() {
        let mine = parse_user(EXAMPLE).unwrap();
        assert_eq!(mine.len(), 2);
        assert_eq!(mine[0].target, Some(Target::Jpg));
        assert!(parse_user("[[preset]]\nid = \"x\"\nname = \"X\"\n").is_err(), "no target");
        assert!(parse_user("[[preset]]\nid = \"x\"\nname = \"X\"\ntarget = \"bmp\"\n").is_err());
        assert!(parse_user("[[preset]]\nid = \"x\"\nname = \"X\"\ntarget = \"webp\"\ncolour = 1\n").is_err());
    }

    #[test]
    fn estimates_are_rough_but_sane() {
        let img = kind(Family::Image, "heic");
        let info = Info { size: 3_100_000, width: Some(4032), height: Some(3024), ..Default::default() };
        let r = preset("web-image").recipe(img);
        let Estimate::About(n) = estimate(img, &info, &r) else { panic!() };
        assert!((300_000..2_000_000).contains(&n), "{n}");
        let r = preset("fit-10mb").recipe(img);
        assert_eq!(estimate(img, &info, &r), Estimate::AtMost(3_100_000));
        let v = kind(Family::Video, "mov");
        let info = Info {
            size: 141_000_000,
            width: Some(3840),
            height: Some(2160),
            duration: Some(134.0),
            has_audio: true,
            ..Default::default()
        };
        let Estimate::About(n) = estimate(v, &info, &preset("phone-video").recipe(v)) else { panic!() };
        assert!((40_000_000..140_000_000).contains(&n), "{n}");
    }
}
