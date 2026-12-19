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
        Family::Pdf => {
            if e.gs.is_none() {
                Err(need("PDFs need Ghostscript", &["ghostscript"]))
            } else {
                Ok("Ghostscript")
            }
        }
    }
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
                return s.args(["-an", "-f", "null", "/dev/null"]);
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
pub fn pdf(e: &Engines, level: &str, pages: Option<u32>, input: &Path, out: &Path, extra: &[String]) -> Step {
    let gs = &e.gs.as_ref().expect("gs").path;
    Step::new(gs, pages.map(Progress::Pages).unwrap_or(Progress::None))
        .args([
            "-dNOPAUSE",
            "-dBATCH",
            "-dSAFER",
            "-sDEVICE=pdfwrite",
            "-dCompatibilityLevel=1.5",
            "-dDetectDuplicateImages=true",
        ])
        .arg(format!("-dPDFSETTINGS={level}"))
        .args(extra)
        .arg(gs_out(out))
        .arg(input)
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

/// Every page as an image in `dir`: page-001.png and on.
pub fn pages(e: &Engines, ext: &str, q: u8, pages: Option<u32>, input: &Path, dir: &Path) -> Step {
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
    out.push(format!("/page-%03d.{ext}"));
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
            line(&s).ends_with("-b:v 2000k -preset medium -pass 1 -passlogfile /t/log -an -f null /dev/null"),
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
        let s = pdf(&e, "/ebook", Some(3), Path::new("/a.pdf"), Path::new("/100%/o.pdf"), &[]);
        assert!(line(&s).contains(" -sOutputFile=/100%%/o.pdf /a.pdf"), "{}", line(&s));
        assert_eq!(s.progress, Progress::Pages(3));
        let s = pages(&e, "png", 80, None, Path::new("/a.pdf"), Path::new("/t/d"));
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
    fn crf_follows_quality() {
        assert_eq!(crf(75), 23);
        assert!(crf(90) < crf(60));
    }
}
