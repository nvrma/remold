//! The facts about one input that the plan needs: size, dimensions,
//! duration, page count. Read with the engines themselves (ffprobe,
//! vipsheader or identify, qpdf or Ghostscript).

use std::path::Path;
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::engines::{Engines, output};
use crate::kind::{Family, Kind};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Info {
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    /// Words in a text document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<u64>,
    /// Rows and columns of a CSV or TSV.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cols: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    /// Frames of an animated GIF or WebP, or pages of a TIFF, when there's
    /// more than one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames: Option<u32>,
    /// Those are pages (a scanned TIFF), not an animation.
    #[serde(skip)]
    pub scan: bool,
    #[serde(skip)]
    pub has_video: bool,
    #[serde(skip)]
    pub has_audio: bool,
    /// How long the sound alone is; it can end before the picture does.
    #[serde(skip)]
    pub audio_secs: Option<f64>,
    /// Lossless sound with more than 16 bits, worth keeping in FLAC or WAV.
    #[serde(skip)]
    pub deep_audio: bool,
    /// HDR colours, as new phones record.
    #[serde(skip)]
    pub hdr: bool,
    /// The tags that say where a video was taken.
    #[serde(skip)]
    pub place_tags: Vec<String>,
}

impl Info {
    /// `4032×3024`, `1920×1080 · 2:14`, `12 pages`, `3:05`.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let (Some(w), Some(h)) = (self.width, self.height) {
            parts.push(format!("{w}×{h}"));
        }
        if let Some(d) = self.duration.filter(|d| *d > 0.0) {
            parts.push(clock(d));
        }
        if let Some(p) = self.pages {
            parts.push(format!("{p} page{}", if p == 1 { "" } else { "s" }));
        }
        if let Some(n) = self.frames {
            parts.push(format!("{n} {}", if self.scan { "pages" } else { "frames" }));
        }
        if let Some(w) = self.words {
            parts.push(format!("{} word{}", thousands(w), if w == 1 { "" } else { "s" }));
        }
        if let (Some(r), Some(c)) = (self.rows, self.cols) {
            parts.push(format!(
                "{} row{} × {c} column{}",
                thousands(r),
                if r == 1 { "" } else { "s" },
                if c == 1 { "" } else { "s" }
            ));
        }
        parts.join(" · ")
    }
}

/// `12,480`.
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `2:14`, `1:02:09`, `0:07`.
pub fn clock(secs: f64) -> String {
    let s = secs.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Read what the plan needs about `path`. Never fails: what can't be read
/// stays unknown.
pub fn probe(path: &Path, kind: Kind, e: &Engines) -> Info {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut info = Info { size, ..Default::default() };
    match kind.family {
        Family::Image => {
            if let Some((w, h)) = image_size(path, e) {
                info.width = Some(w);
                info.height = Some(h);
            }
            info.frames = crate::frames::count(path, kind.format).filter(|n| *n > 1);
            info.scan = kind.format == "tiff";
        }
        Family::Video | Family::Audio => {
            if let Some(json) = ffprobe(path, e) {
                fill_media(&mut info, &json);
                // Recordings made in a browser don't say how long they are.
                if info.duration.is_none() {
                    info.duration = measure(path, info.has_video, e);
                }
            }
        }
        Family::Pdf => info.pages = pdf_pages(path, e),
        Family::Doc | Family::Sheet
            if matches!(kind.format, "md" | "txt" | "csv" | "tsv") && info.size < 64_000_000 =>
        {
            if let Ok(bytes) = std::fs::read(path) {
                match kind.format {
                    "md" | "txt" => info.words = Some(crate::table::decode(&bytes).split_whitespace().count() as u64),
                    "csv" | "tsv" => {
                        let (text, sep) = crate::table::read(&bytes, kind.format);
                        let (r, c) = crate::table::shape(&text, sep);
                        info.rows = Some(r);
                        info.cols = Some(c);
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    info
}

pub fn image_size(path: &Path, e: &Engines) -> Option<(u32, u32)> {
    let path = &crate::engines::plain(path);
    let num = |s: Option<String>| s.and_then(|s| s.trim().parse::<u32>().ok());
    if let Some(vh) = &e.vipsheader {
        let w = num(run(vh, &["-f", "width"], path));
        let h = num(run(vh, &["-f", "height"], path));
        if let (Some(w), Some(h)) = (w, h) {
            return Some((w, h));
        }
    }
    if let Some(m) = &e.magick {
        let (prog, mut args) = match &e.identify {
            Some(id) => (id.clone(), vec![]),
            None => (m.path.clone(), vec!["identify".to_string()]),
        };
        args.extend(["-format".into(), "%w %h\n".into(), format!("{}[0]", path.display())]);
        let o = crate::engines::quiet(Command::new(prog).args(&args))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&o.stdout);
        let mut it = text.split_whitespace();
        if let (Some(w), Some(h)) = (it.next().and_then(|w| w.parse().ok()), it.next().and_then(|h| h.parse().ok())) {
            return Some((w, h));
        }
    }
    let json = ffprobe(path, e)?;
    let mut info = Info::default();
    fill_media(&mut info, &json);
    Some((info.width?, info.height?))
}

fn run(prog: &Path, args: &[&str], path: &Path) -> Option<String> {
    let o = crate::engines::quiet(Command::new(prog).args(args).arg(path))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

pub fn ffprobe(path: &Path, e: &Engines) -> Option<serde_json::Value> {
    let fp = e.ffprobe.as_ref()?;
    let o = crate::engines::quiet(&mut Command::new(&fp.path))
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", "-i"])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !o.status.success() {
        return None;
    }
    serde_json::from_slice(&o.stdout).ok()
}

/// How long the sound or picture really is, from its last packet: for files
/// that don't say, or say wrong.
pub fn measure(path: &Path, video: bool, e: &Engines) -> Option<f64> {
    let fp = e.ffprobe.as_ref()?;
    let stream = if video { "v:0" } else { "a:0" };
    let args = ["-v", "error", "-select_streams", stream, "-show_entries", "packet=pts_time,duration_time"];
    let text = run(&fp.path, &[&args[..], &["-of", "csv=p=0", "-i"]].concat(), path)?;
    let end = |l: &str| {
        let mut it = l.split(',').map(|n| n.trim().parse::<f64>().ok());
        Some(it.next()?? + it.next().flatten().unwrap_or(0.0))
    };
    // Packets aren't always in the order they're shown.
    text.lines().filter_map(end).reduce(f64::max).filter(|d| *d > 0.0)
}

/// What ffprobe's JSON says, as an Info (size left at 0).
pub fn from_json(json: &serde_json::Value) -> Info {
    let mut i = Info::default();
    fill_media(&mut i, json);
    i
}

fn fill_media(info: &mut Info, json: &serde_json::Value) {
    let float = |v: &serde_json::Value| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64());
    // `location`, `location-eng`, `com.apple.quicktime.location.ISO6709`.
    let tags = json["format"]["tags"].as_object().into_iter().flatten();
    info.place_tags = tags.map(|(k, _)| k).filter(|k| k.to_lowercase().contains("location")).cloned().collect();
    for s in json["streams"].as_array().into_iter().flatten() {
        let cover = s["disposition"]["attached_pic"].as_i64() == Some(1);
        match s["codec_type"].as_str() {
            Some("video") if !cover && !info.has_video => {
                info.has_video = true;
                info.video_codec = s["codec_name"].as_str().map(str::to_string);
                info.hdr = matches!(s["color_transfer"].as_str(), Some("smpte2084" | "arib-std-b67"));
                let (w, h) = (s["width"].as_u64().map(|v| v as u32), s["height"].as_u64().map(|v| v as u32));
                // Phones store portrait video as landscape plus a rotation.
                let rot = s["side_data_list"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(|d| d["rotation"].as_i64())
                    .or_else(|| s["tags"]["rotate"].as_str().and_then(|r| r.parse().ok()))
                    .unwrap_or(0);
                if rot.abs() % 180 == 90 {
                    (info.width, info.height) = (h, w);
                } else {
                    (info.width, info.height) = (w, h);
                }
                if info.duration.is_none() {
                    info.duration = float(&s["duration"]);
                }
            }
            Some("audio") if !info.has_audio => {
                info.has_audio = true;
                let codec = s["codec_name"].as_str().unwrap_or("");
                info.audio_codec = Some(codec.to_string());
                info.audio_secs = float(&s["duration"]);
                let bits =
                    float(&s["bits_per_raw_sample"]).unwrap_or(0.0).max(float(&s["bits_per_sample"]).unwrap_or(0.0));
                info.deep_audio = bits > 16.0;
            }
            _ => {}
        }
    }
    if let Some(d) = float(&json["format"]["duration"]) {
        info.duration = Some(d);
    }
}

/// Whether a PDF opens only with its password. One that only limits
/// printing or copying opens fine.
pub fn pdf_locked(path: &Path, e: &Engines) -> bool {
    if let Some(q) = &e.qpdf {
        // Exit code 0: a password is needed. 2: not encrypted, 3: not needed.
        let mut c = Command::new(&q.path);
        let c = c.arg("--requires-password").arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Ok(s) = crate::engines::quiet(c).status() {
            return s.success();
        }
    }
    pages_with_gs(path, e).is_some_and(|text| text.contains("requires a password"))
}

pub fn pdf_pages(path: &Path, e: &Engines) -> Option<u32> {
    if let Some(q) = &e.qpdf
        && let Some(n) = run(&q.path, &["--show-npages"], path).and_then(|s| s.trim().parse().ok())
    {
        return Some(n);
    }
    let text = pages_with_gs(path, e)?;
    text.lines().rev().find_map(|l| l.trim().parse().ok()).filter(|n| *n > 0)
}

fn pages_with_gs(path: &Path, e: &Engines) -> Option<String> {
    let gs = e.gs.as_ref()?;
    let file = ps_string(&path.to_string_lossy());
    let permit = format!("--permit-file-read={}", path.display());
    let program = format!("({file}) (r) file runpdfbegin pdfpagecount = quit");
    output(&gs.path, &["-q", "-dNODISPLAY", "-dNOSAFER", &permit, "-c", &program])
}

/// A PostScript string body: backslash, and the parentheses escaped.
pub fn ps_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_read_like_a_player() {
        assert_eq!(clock(7.4), "0:07");
        assert_eq!(clock(134.0), "2:14");
        assert_eq!(clock(3729.0), "1:02:09");
    }

    #[test]
    fn portrait_phone_video_is_tall() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{"streams":[{"codec_type":"video","codec_name":"hevc","width":1920,"height":1080,
                "side_data_list":[{"rotation":-90}]},{"codec_type":"audio","codec_name":"aac"}],
               "format":{"duration":"12.5"}}"#,
        )
        .unwrap();
        let mut i = Info::default();
        fill_media(&mut i, &json);
        assert_eq!((i.width, i.height), (Some(1080), Some(1920)));
        assert_eq!(i.duration, Some(12.5));
        assert!(i.has_video && i.has_audio);
        assert_eq!(i.summary(), "1080×1920 · 0:13");
    }

    #[test]
    fn hdr_places_and_studio_sound_are_noticed() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{"streams":[{"codec_type":"video","codec_name":"hevc","width":10,"height":10,"color_transfer":"arib-std-b67"},
                {"codec_type":"audio","codec_name":"pcm_s24le","duration":"3.5","bits_per_sample":24}],
               "format":{"duration":"8","tags":{"title":"Trip","com.apple.quicktime.location.ISO6709":"+12.9+77.5/"}}}"#,
        )
        .unwrap();
        let i = from_json(&json);
        assert!(i.hdr && i.deep_audio);
        assert_eq!((i.duration, i.audio_secs), (Some(8.0), Some(3.5)));
        assert_eq!(i.place_tags, ["com.apple.quicktime.location.ISO6709"]);
    }

    #[test]
    fn cover_art_is_not_video() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{"streams":[{"codec_type":"audio","codec_name":"mp3"},
                {"codec_type":"video","codec_name":"mjpeg","width":500,"height":500,"disposition":{"attached_pic":1}}],
               "format":{"duration":"200"}}"#,
        )
        .unwrap();
        let mut i = Info::default();
        fill_media(&mut i, &json);
        assert!(!i.has_video && i.has_audio);
        assert_eq!(i.width, None);
    }

    #[test]
    fn postscript_strings_are_escaped() {
        assert_eq!(ps_string("/a (1)/b\\c.pdf"), "/a \\(1\\)/b\\\\c.pdf");
    }
}
