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
    #[serde(skip)]
    pub has_video: bool,
    #[serde(skip)]
    pub has_audio: bool,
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
        }
        Family::Video | Family::Audio => {
            if let Some(json) = ffprobe(path, e) {
                fill_media(&mut info, &json);
            }
        }
        Family::Pdf => info.pages = pdf_pages(path, e),
        Family::Doc | Family::Sheet
            if matches!(kind.format, "md" | "txt" | "csv" | "tsv") && info.size < 64_000_000 =>
        {
            if let Some(text) = std::fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned()) {
                match kind.format {
                    "md" | "txt" => info.words = Some(text.split_whitespace().count() as u64),
                    "csv" | "tsv" => {
                        let (r, c) = crate::table::shape(&text, if kind.format == "tsv" { '\t' } else { ',' });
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
    let num = |s: Option<String>| s.and_then(|s| s.trim().parse::<u32>().ok());
    if let Some(vh) = &e.vipsheader
        && !has_brackets(path)
    {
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

/// vips reads `name[options]` as options, so a name with brackets goes to
/// another engine.
pub fn has_brackets(path: &Path) -> bool {
    path.to_string_lossy().contains(['[', ']'])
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

/// What ffprobe's JSON says, as an Info (size left at 0).
pub fn from_json(json: &serde_json::Value) -> Info {
    let mut i = Info::default();
    fill_media(&mut i, json);
    i
}

fn fill_media(info: &mut Info, json: &serde_json::Value) {
    let float = |v: &serde_json::Value| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64());
    for s in json["streams"].as_array().into_iter().flatten() {
        let cover = s["disposition"]["attached_pic"].as_i64() == Some(1);
        match s["codec_type"].as_str() {
            Some("video") if !cover && !info.has_video => {
                info.has_video = true;
                info.video_codec = s["codec_name"].as_str().map(str::to_string);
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
                info.audio_codec = s["codec_name"].as_str().map(str::to_string);
            }
            _ => {}
        }
    }
    if let Some(d) = float(&json["format"]["duration"]) {
        info.duration = Some(d);
    }
}

pub fn pdf_pages(path: &Path, e: &Engines) -> Option<u32> {
    if let Some(q) = &e.qpdf
        && let Some(n) = run(&q.path, &["--show-npages"], path).and_then(|s| s.trim().parse().ok())
    {
        return Some(n);
    }
    let gs = e.gs.as_ref()?;
    let file = ps_string(&path.to_string_lossy());
    let permit = format!("--permit-file-read={}", path.display());
    let program = format!("({file}) (r) file runpdfbegin pdfpagecount = quit");
    let text = output(&gs.path, &["-q", "-dNODISPLAY", "-dNOSAFER", &permit, "-c", &program])?;
    text.lines().rev().find_map(|l| l.trim().parse().ok())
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
