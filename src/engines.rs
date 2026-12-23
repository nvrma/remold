//! The programs remold runs: found on PATH, asked for their version and
//! probed for what they can actually do. remold never links them and never
//! installs them; Doctor says what's missing and the one line that adds it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::kind::Family;

#[derive(Debug, Clone)]
pub struct Tool {
    pub path: PathBuf,
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pm {
    Brew,
    Apt,
    Dnf,
    Pacman,
    Apk,
    Zypper,
    Winget,
    Unknown,
}

#[derive(Debug, Clone, Default)]
pub struct Engines {
    pub ffmpeg: Option<Tool>,
    pub ffprobe: Option<Tool>,
    pub vips: Option<Tool>,
    pub vipsheader: Option<PathBuf>,
    /// ImageMagick: `magick` (7) or `convert` (6).
    pub magick: Option<Tool>,
    /// `identify` for ImageMagick 6; 7 uses `magick identify`.
    pub identify: Option<PathBuf>,
    pub gs: Option<Tool>,
    pub qpdf: Option<Tool>,
    pub oxipng: Option<Tool>,
    pub jpegoptim: Option<Tool>,
    /// LibreOffice's `soffice`, for documents, sheets and slides.
    pub office: Option<Tool>,
    pub pandoc: Option<Tool>,
    /// pandoc's readers and writers: markdown, docx, epub, ...
    pub pandoc_in: BTreeSet<String>,
    pub pandoc_out: BTreeSet<String>,
    /// poppler's `pdftotext`: the text of a PDF in reading order.
    pub pdftotext: Option<Tool>,
    /// ffmpeg's encoders: libx264, libx265, libopus, ...
    pub encoders: BTreeSet<String>,
    /// ffmpeg can turn HDR into ordinary colours (zscale and tonemap).
    pub tonemap: bool,
    /// vips operations: jpegsave, webpsave, heifload, ...
    pub vips_ops: BTreeSet<String>,
    /// vips can really write AVIF (heifsave needs an AV1 encoder plugin).
    pub vips_avif: bool,
    /// Formats ImageMagick reads and writes, upper case: JPEG, HEIC, ICO.
    pub im_read: BTreeSet<String>,
    pub im_write: BTreeSet<String>,
    pub pm: Option<Pm>,
}

/// Every directory on PATH, then the usual Homebrew ones, which a login
/// shell over ssh doesn't always have on PATH.
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let mut extra: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        // Installers that don't add themselves to PATH: LibreOffice,
        // Ghostscript (gs\gs10.04.0\bin), ImageMagick, vips.
        for base in
            [std::env::var_os("ProgramFiles"), std::env::var_os("ProgramFiles(x86)"), std::env::var_os("LOCALAPPDATA")]
                .into_iter()
                .flatten()
                .map(PathBuf::from)
        {
            extra.push(base.join("LibreOffice").join("program"));
            extra.push(base.join("Pandoc"));
            for (parent, sub) in [("gs", Some("bin")), (".", None)] {
                let Ok(rd) = std::fs::read_dir(base.join(parent)) else { continue };
                let mut found: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                        match sub {
                            Some(_) => n.starts_with("gs"),
                            None => n.starts_with("imagemagick") || n.starts_with("vips"),
                        }
                    })
                    .collect();
                // The newest version first.
                found.sort();
                found.reverse();
                for f in found {
                    extra.push(match sub {
                        Some(s) => f.join(s),
                        None if f.join("bin").is_dir() => f.join("bin"),
                        None => f,
                    });
                }
            }
        }
    } else {
        extra.push(PathBuf::from("/opt/homebrew/bin"));
        extra.push(PathBuf::from("/usr/local/bin"));
    }
    for p in extra {
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

#[cfg(unix)]
pub fn which(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    search_dirs()
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// On Windows a program is `name.exe` (or another of PATHEXT's endings).
#[cfg(windows)]
pub fn which(name: &str) -> Option<PathBuf> {
    let exts: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".into())
        .split(';')
        .filter(|e| !e.is_empty())
        .map(|e| e.to_ascii_lowercase())
        .collect();
    for d in search_dirs() {
        for ext in &exts {
            let p = d.join(format!("{name}{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Run a program with no console window of its own on Windows.
pub fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Run a program quietly and return what it printed, stdout then stderr.
pub fn output(path: &Path, args: &[&str]) -> Option<String> {
    let o = quiet(Command::new(path).args(args).stdin(Stdio::null())).output().ok()?;
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    Some(s)
}

/// The first thing in `text` that looks like a version number.
fn version_in(text: &str) -> String {
    for word in text.split(|c: char| c.is_whitespace() || c == ',') {
        let w = word.trim_start_matches("vips-").trim_start_matches(['v', 'V']);
        if w.chars().next().is_some_and(|c| c.is_ascii_digit()) && w.contains('.') {
            // `6.1.1-3ubuntu5` reads as 6.1.1; `7.1.1-29` keeps its patch.
            let w = w.trim_end_matches(['.', ')']);
            return match w.split_once('-') {
                Some((v, rest)) if !rest.chars().all(|c| c.is_ascii_digit()) => v.to_string(),
                _ => w.to_string(),
            };
        }
    }
    String::new()
}

fn tool(name: &str, args: &[&str]) -> Option<Tool> {
    let path = which(name)?;
    let text = output(&path, args).unwrap_or_default();
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    Some(Tool { version: version_in(first), path })
}

/// The names in the first column of `ffmpeg -encoders`.
fn parse_encoders(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let flags = it.next()?;
            let name = it.next()?;
            (flags.len() == 6 && flags.starts_with(['V', 'A', 'S']) && name != "=").then(|| name.to_string())
        })
        .collect()
}

/// `vips -l foreign` lists classes and their operations, such as
/// `VipsForeignLoadNsgifFile (gifload), load GIF …`; keep the operation
/// names: webpsave, heifload, gifload.
fn parse_vips_ops(text: &str) -> BTreeSet<String> {
    let mut ops = BTreeSet::new();
    for word in text.split_whitespace() {
        if let Some(op) = word.strip_prefix('(').and_then(|w| w.trim_end_matches(',').strip_suffix(')'))
            && (op.ends_with("load") || op.ends_with("save"))
        {
            ops.insert(op.to_string());
        }
        for (prefix, verb) in [("VipsForeignSave", "save"), ("VipsForeignLoad", "load")] {
            if let Some(rest) = word.strip_prefix(prefix) {
                let base = rest.trim_end_matches(['.', ',', '(', ')']);
                let base = ["File", "Buffer", "Target", "Source", "Mime", "Fd"]
                    .iter()
                    .find_map(|s| base.strip_suffix(s))
                    .unwrap_or(base);
                if !base.is_empty() {
                    ops.insert(format!("{}{verb}", base.to_ascii_lowercase()));
                }
            }
        }
    }
    ops
}

/// `magick -list format` lines: `     JPEG* JPEG      rw-   Joint Photographic ...`.
fn parse_im_formats(text: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut r, mut w) = (BTreeSet::new(), BTreeSet::new());
    for l in text.lines() {
        let words: Vec<&str> = l.split_whitespace().collect();
        let is_mode = |m: &str| m.len() == 3 && m.chars().all(|c| matches!(c, 'r' | 'w' | '+' | '-'));
        // The module column is empty for some formats.
        let Some(&name) = words.first() else { continue };
        let Some(&mode) = words.iter().skip(1).take(2).find(|w| is_mode(w)) else { continue };
        let name = name.trim_end_matches('*').to_ascii_uppercase();
        if mode.starts_with('r') {
            r.insert(name.clone());
        }
        if mode.chars().nth(1) == Some('w') {
            w.insert(name);
        }
    }
    (r, w)
}

fn package_manager() -> Pm {
    if cfg!(target_os = "macos") {
        return Pm::Brew;
    }
    if cfg!(windows) {
        return Pm::Winget;
    }
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let mut ids = String::new();
    for l in text.lines() {
        if let Some(v) = l.strip_prefix("ID=").or_else(|| l.strip_prefix("ID_LIKE=")) {
            ids.push(' ');
            ids.push_str(&v.trim_matches('"').to_ascii_lowercase());
        }
    }
    let has = |w: &str| ids.split_whitespace().any(|i| i == w);
    if has("debian") || has("ubuntu") {
        Pm::Apt
    } else if has("fedora") || has("rhel") || has("centos") {
        Pm::Dnf
    } else if has("arch") || has("manjaro") {
        Pm::Pacman
    } else if has("alpine") {
        Pm::Apk
    } else if has("suse") || has("opensuse") {
        Pm::Zypper
    } else if which("brew").is_some() {
        Pm::Brew
    } else {
        Pm::Unknown
    }
}

/// The package that gives `tool` with this package manager.
fn package(pm: Pm, tool: &str) -> Option<&'static str> {
    if pm == Pm::Winget {
        return Some(match tool {
            "ffmpeg" => "Gyan.FFmpeg",
            "vips" => "libvips.libvips",
            "imagemagick" => "ImageMagick.ImageMagick",
            "ghostscript" => "ArtifexSoftware.GhostScript",
            "qpdf" => "QPDF.QPDF",
            "libreoffice" => "TheDocumentFoundation.LibreOffice",
            "pandoc" => "JohnMacFarlane.Pandoc",
            "poppler" => "oschwartz10612.Poppler",
            _ => return None,
        });
    }
    Some(match (tool, pm) {
        ("ffmpeg", Pm::Dnf) => "ffmpeg-free",
        ("ffmpeg", _) => "ffmpeg",
        ("vips", Pm::Brew) => "vips",
        ("vips", Pm::Apt) => "libvips-tools",
        ("vips", Pm::Dnf) => "vips-tools",
        ("vips", Pm::Pacman) => "libvips",
        ("vips", Pm::Apk) => "vips-tools",
        ("vips", Pm::Zypper) => "vips-tools",
        ("imagemagick", Pm::Dnf | Pm::Zypper) => "ImageMagick",
        ("imagemagick", _) => "imagemagick",
        ("ghostscript", _) => "ghostscript",
        ("qpdf", _) => "qpdf",
        ("oxipng", Pm::Brew | Pm::Pacman | Pm::Apk) => "oxipng",
        ("jpegoptim", _) => "jpegoptim",
        ("libreoffice", Pm::Brew) => "--cask libreoffice",
        // The build without a desktop: everything remold needs, a third of the size.
        ("libreoffice", Pm::Apt) => "libreoffice-nogui",
        ("libreoffice", Pm::Pacman) => "libreoffice-fresh",
        ("libreoffice", _) => "libreoffice",
        ("pandoc", Pm::Pacman) => "pandoc-cli",
        ("pandoc", _) => "pandoc",
        ("poppler", Pm::Brew | Pm::Pacman) => "poppler",
        ("poppler", Pm::Zypper) => "poppler-tools",
        ("poppler", _) => "poppler-utils",
        _ => return None,
    })
}

/// One command that installs these tools, such as `sudo apt install ffmpeg`.
pub fn install_line(pm: Pm, tools: &[&str]) -> Option<String> {
    let pkgs: Vec<&str> = tools.iter().filter_map(|t| package(pm, t)).collect();
    if pkgs.is_empty() {
        return None;
    }
    if pm == Pm::Winget {
        // One package to an install, as every winget accepts.
        return Some(pkgs.iter().map(|p| format!("winget install -e --id {p}")).collect::<Vec<_>>().join("; "));
    }
    #[cfg(unix)]
    // SAFETY: geteuid has no preconditions.
    let root = unsafe { libc::geteuid() } == 0;
    #[cfg(not(unix))]
    let root = false;
    let sudo = if pm != Pm::Brew && !root { "sudo " } else { "" };
    let cmd = match pm {
        Pm::Brew => "brew install",
        Pm::Apt => "apt install",
        Pm::Dnf => "dnf install",
        Pm::Pacman => "pacman -S",
        Pm::Apk => "apk add",
        Pm::Zypper => "zypper install",
        Pm::Unknown | Pm::Winget => return None,
    };
    // A Homebrew cask can't share a line with formulae.
    let (casks, formulae): (Vec<&str>, Vec<&str>) = pkgs.iter().partition(|p| p.starts_with("--cask"));
    let mut lines = Vec::new();
    if !formulae.is_empty() {
        lines.push(format!("{sudo}{cmd} {}", formulae.join(" ")));
    }
    for c in casks {
        lines.push(format!("{sudo}{cmd} {c}"));
    }
    Some(lines.join(" && "))
}

/// Where LibreOffice lives when it isn't on PATH, as on macOS.
fn find_office() -> Option<PathBuf> {
    which("soffice").or_else(|| which("libreoffice")).or_else(|| {
        [
            "/Applications/LibreOffice.app/Contents/MacOS/soffice",
            "/opt/libreoffice/program/soffice",
            "/usr/lib/libreoffice/program/soffice",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
    })
}

/// A private folder for what remold needs while it runs, made the first
/// time it's asked for and removed when remold ends.
static SCRATCH: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

fn scratch() -> Option<&'static Path> {
    // Tests only look at commands: no folder to leave behind.
    if cfg!(test) {
        return Some(Path::new("/nowhere/remold"));
    }
    SCRATCH
        .get_or_init(|| {
            // Made new, never one that's already there: the temp folder is
            // shared with everyone on the computer.
            (0..100).map(|i| std::env::temp_dir().join(format!("remold-{}-{i}", std::process::id()))).find(|d| {
                #[cfg(unix)]
                let new = std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(d);
                #[cfg(not(unix))]
                let new = std::fs::create_dir(d);
                new.is_ok()
            })
        })
        .as_deref()
}

/// The folder LibreOffice keeps its settings in while remold runs it. One per
/// remold, so it never trips over a LibreOffice you have open.
pub fn office_profile() -> PathBuf {
    scratch().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir).join("office")
}

/// An sRGB colour profile, for ImageMagick, which has none of its own.
pub fn srgb() -> Option<PathBuf> {
    static FILE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FILE.get_or_init(|| {
        let p = scratch()?.join("srgb.icc");
        std::fs::write(&p, include_bytes!("srgb.icc")).ok().map(|_| p)
    })
    .clone()
}

/// The same file under a name every engine reads as a name. vips and
/// ImageMagick take `[1]` for options, and ffmpeg and Ghostscript take `%d`
/// for a number to fill in, so a path with those gets a link without them.
pub fn plain(path: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    if !path.to_string_lossy().contains(['[', ']', '%']) {
        return path.to_path_buf();
    }
    let Some(dir) = scratch() else { return path.to_path_buf() };
    let mut h = std::hash::DefaultHasher::new();
    path.hash(&mut h);
    let ext: String = path
        .extension()
        .map(|e| e.to_string_lossy().chars().filter(char::is_ascii_alphanumeric).collect())
        .unwrap_or_default();
    let link = dir.join(format!("in-{:x}.{ext}", h.finish()));
    if std::fs::symlink_metadata(&link).is_ok() {
        return link;
    }
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(path, &link);
    // Windows wants a right for links that most people don't have.
    #[cfg(windows)]
    let made = std::fs::hard_link(path, &link).or_else(|_| std::fs::copy(path, &link).map(|_| ()));
    match made {
        Ok(()) => link,
        // Two threads asked at once: the other one made it.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => link,
        Err(_) => path.to_path_buf(),
    }
}

/// Remove what remold kept for itself while it ran.
pub fn cleanup() {
    if let Some(Some(d)) = SCRATCH.get() {
        let _ = std::fs::remove_dir_all(d);
    }
}

fn word_list(text: &str) -> BTreeSet<String> {
    text.split_whitespace().map(str::to_string).collect()
}

impl Engines {
    pub fn detect() -> Self {
        // Each tool is asked in its own thread: LibreOffice alone takes a
        // third of a second to say its version.
        let (mut e, office, pandoc) = std::thread::scope(|sc| {
            let office = sc.spawn(|| {
                let path = find_office()?;
                let text = output(&path, &["--version"]).unwrap_or_default();
                let line = text.lines().find(|l| l.contains("LibreOffice")).unwrap_or("");
                Some(Tool { version: version_in(line), path })
            });
            let pandoc = sc.spawn(|| {
                let t = tool("pandoc", &["--version"])?;
                let r = output(&t.path, &["--list-input-formats"]).map(|s| word_list(&s)).unwrap_or_default();
                let w = output(&t.path, &["--list-output-formats"]).map(|s| word_list(&s)).unwrap_or_default();
                Some((t, r, w))
            });
            let ff = sc.spawn(|| tool("ffmpeg", &["-hide_banner", "-version"]));
            let fp = sc.spawn(|| tool("ffprobe", &["-hide_banner", "-version"]));
            let vips = sc.spawn(|| tool("vips", &["--version"]));
            // Ghostscript on Windows is gswin64c.
            let gs = sc.spawn(|| {
                tool("gs", &["--version"])
                    .or_else(|| tool("gswin64c", &["--version"]))
                    .or_else(|| tool("gswin32c", &["--version"]))
            });
            let qpdf = sc.spawn(|| tool("qpdf", &["--version"]));
            let e = Engines {
                vipsheader: which("vipsheader"),
                oxipng: tool("oxipng", &["--version"]),
                jpegoptim: tool("jpegoptim", &["--version"]),
                pdftotext: tool("pdftotext", &["-v"]),
                pm: Some(package_manager()),
                ffmpeg: ff.join().unwrap_or(None),
                ffprobe: fp.join().unwrap_or(None),
                vips: vips.join().unwrap_or(None),
                gs: gs.join().unwrap_or(None),
                qpdf: qpdf.join().unwrap_or(None),
                ..Default::default()
            };
            (e, office.join().unwrap_or(None), pandoc.join().unwrap_or(None))
        });
        e.office = office;
        if let Some((t, r, w)) = pandoc {
            e.pandoc = Some(t);
            e.pandoc_in = r;
            e.pandoc_out = w;
        }
        // `ffmpeg -version` starts "ffmpeg version 6.1.1-3ubuntu5".
        if let Some(t) = e.ffmpeg.as_mut()
            && let Some(text) = output(&t.path, &["-hide_banner", "-encoders"])
        {
            e.encoders = parse_encoders(&text);
        }
        if let Some(t) = &e.ffmpeg
            && let Some(text) = output(&t.path, &["-hide_banner", "-filters"])
        {
            let has = |name: &str| text.lines().any(|l| l.split_whitespace().nth(1) == Some(name));
            e.tonemap = has("zscale") && has("tonemap");
        }
        e.magick = tool("magick", &["-version"]).or_else(|| {
            // On macOS and others, `convert` can be an unrelated tool; check it.
            which("convert").and_then(|p| {
                let text = output(&p, &["-version"])?;
                text.contains("ImageMagick").then(|| Tool {
                    version: version_in(text.lines().next().unwrap_or("").trim_start_matches("Version: ImageMagick")),
                    path: p,
                })
            })
        });
        if let Some(m) = &e.magick {
            if m.path.file_name().is_some_and(|n| n == "magick") {
                // `magick -version` prints "Version: ImageMagick 7.1.1-29 ..."
                let text = output(&m.path, &["-version"]).unwrap_or_default();
                let v = version_in(text.lines().next().unwrap_or("").trim_start_matches("Version: ImageMagick"));
                e.magick.as_mut().unwrap().version = v;
            } else {
                e.identify = which("identify");
            }
            let m = e.magick.as_ref().unwrap();
            if let Some(text) = output(&m.path, &["-list", "format"]) {
                (e.im_read, e.im_write) = parse_im_formats(&text);
            }
        }
        if let Some(v) = &e.vips {
            if let Some(text) = output(&v.path, &["-l", "foreign"]) {
                e.vips_ops = parse_vips_ops(&text);
            }
            if e.vips_ops.contains("heifsave") {
                e.vips_avif = can_vips_avif(&v.path);
            }
        }
        e
    }

    pub fn has_encoder(&self, name: &str) -> bool {
        self.ffmpeg.is_some() && self.encoders.contains(name)
    }

    /// The ffmpeg encoder remold uses for each kind of output, best first.
    pub fn encoder(&self, wants: &[&'static str]) -> Option<&'static str> {
        wants.iter().copied().find(|e| self.has_encoder(e))
    }

    pub fn vips_reads(&self, format: &str) -> bool {
        let op = match format {
            "jpg" => "jpegload",
            "png" => return self.vips_ops.contains("pngload") || self.vips_ops.contains("spngload"),
            "webp" => "webpload",
            "heic" | "avif" => "heifload",
            "gif" => "gifload",
            "tiff" => "tiffload",
            _ => return false,
        };
        self.vips.is_some() && self.vips_ops.contains(op)
    }

    pub fn vips_writes(&self, ext: &str) -> bool {
        self.vips.is_some()
            && match ext {
                "jpg" => self.vips_ops.contains("jpegsave"),
                "png" => self.vips_ops.contains("pngsave") || self.vips_ops.contains("spngsave"),
                "webp" => self.vips_ops.contains("webpsave"),
                "avif" => self.vips_avif,
                _ => false,
            }
    }

    fn im_name(format: &str) -> &str {
        match format {
            "jpg" => "JPEG",
            "png" => "PNG",
            "webp" => "WEBP",
            "avif" => "AVIF",
            "heic" => "HEIC",
            "gif" => "GIF",
            "tiff" => "TIFF",
            "bmp" => "BMP",
            "ico" => "ICO",
            _ => "",
        }
    }

    pub fn im_reads(&self, format: &str) -> bool {
        self.magick.is_some() && self.im_read.contains(Self::im_name(format))
    }

    pub fn im_writes(&self, format: &str) -> bool {
        self.magick.is_some() && self.im_write.contains(Self::im_name(format))
    }

    /// ffmpeg reads and writes the common still formats on its own.
    pub fn ffmpeg_image(&self, input: &str, out: &str) -> bool {
        let reads = matches!(input, "jpg" | "png" | "webp" | "bmp" | "tiff" | "gif");
        let writes = match out {
            "jpg" => self.has_encoder("mjpeg"),
            "png" => self.has_encoder("png"),
            "webp" => self.has_encoder("libwebp"),
            _ => false,
        };
        self.ffmpeg.is_some() && reads && writes
    }

    pub fn install(&self, tools: &[&str]) -> Option<String> {
        install_line(self.pm.unwrap_or(Pm::Unknown), tools)
    }

    /// Doctor: one row per family of files, then the optional extras.
    pub fn report(&self) -> Vec<Report> {
        let v = |t: &Option<Tool>| t.as_ref().map(|t| t.version.clone()).unwrap_or_default();
        let mut rows = Vec::new();

        // Images.
        let (engine, version) = if self.vips.is_some() {
            ("vips", v(&self.vips))
        } else if self.magick.is_some() {
            ("ImageMagick", v(&self.magick))
        } else if self.ffmpeg.is_some() {
            ("ffmpeg", v(&self.ffmpeg))
        } else {
            ("", String::new())
        };
        let mut notes = Vec::new();
        let heic = self.vips_reads("heic") || self.im_reads("heic");
        let avif = self.vips_writes("avif") || self.im_writes("avif");
        let ico = self.im_writes("ico");
        notes.push(Cap { what: "HEIC photos", ok: heic });
        notes.push(Cap { what: "AVIF", ok: avif });
        notes.push(Cap { what: "ICO icons", ok: ico });
        let mut fix = Vec::new();
        if self.vips.is_none() {
            fix.push("vips");
        }
        if !ico && self.magick.is_none() {
            fix.push("imagemagick");
        }
        rows.push(Report {
            family: "Images",
            engine,
            version,
            ok: !engine.is_empty(),
            caps: notes,
            note: match engine {
                "vips" => "fast and light on memory".into(),
                "ImageMagick" => "works; vips is faster on big photos".into(),
                "ffmpeg" => "JPG, PNG and WebP only until vips or ImageMagick is installed".into(),
                _ => "needs vips or ImageMagick".into(),
            },
            install: self.install(&fix),
        });

        // Video and audio.
        let ff = self.ffmpeg.is_some() && self.ffprobe.is_some();
        rows.push(Report {
            family: "Video & audio",
            engine: if ff { "ffmpeg" } else { "" },
            version: v(&self.ffmpeg),
            ok: ff,
            caps: vec![
                Cap { what: "H.264", ok: self.has_encoder("libx264") || self.has_encoder("h264_videotoolbox") },
                Cap { what: "HEVC", ok: self.has_encoder("libx265") || self.has_encoder("hevc_videotoolbox") },
                Cap { what: "AV1", ok: self.has_encoder("libsvtav1") || self.has_encoder("libaom-av1") },
                Cap { what: "WebM", ok: self.has_encoder("libvpx-vp9") },
                Cap { what: "MP3", ok: self.has_encoder("libmp3lame") },
                Cap { what: "Opus", ok: self.has_encoder("libopus") },
                Cap { what: "FLAC", ok: self.has_encoder("flac") },
            ],
            note: if ff { "video, audio and GIFs".into() } else { "needs ffmpeg (with ffprobe)".into() },
            install: if ff { None } else { self.install(&["ffmpeg"]) },
        });

        // PDF.
        rows.push(Report {
            family: "PDF",
            engine: if self.gs.is_some() { "Ghostscript" } else { "" },
            version: v(&self.gs),
            ok: self.gs.is_some(),
            caps: vec![
                Cap { what: "qpdf", ok: self.qpdf.is_some() },
                Cap { what: "text in reading order (pdftotext)", ok: self.pdftotext.is_some() },
            ],
            note: if self.gs.is_some() {
                "smaller PDFs, pages to images, images to PDF".into()
            } else {
                "needs Ghostscript".into()
            },
            install: self.install(&if self.gs.is_some() { vec![] } else { vec!["ghostscript", "qpdf"] }),
        });

        // Documents, sheets and slides.
        let lo = self.office.is_some();
        let md = self.pandoc.is_some();
        let mut want = Vec::new();
        if !lo {
            want.push("libreoffice");
        }
        if !md {
            want.push("pandoc");
        }
        rows.push(Report {
            family: "Docs & sheets",
            engine: if lo {
                "LibreOffice"
            } else if md {
                "pandoc"
            } else {
                ""
            },
            version: if lo { v(&self.office) } else { v(&self.pandoc) },
            ok: lo,
            caps: vec![
                Cap { what: "Word & PDF", ok: lo },
                Cap { what: "Excel & CSV", ok: lo },
                Cap { what: "slides", ok: lo },
                Cap { what: "Markdown & EPUB (pandoc)", ok: md },
            ],
            note: match (lo, md) {
                (true, true) => "Word, Excel, PowerPoint, Markdown and more".into(),
                (true, false) => "Word, Excel and PowerPoint; pandoc adds Markdown".into(),
                (false, true) => "Markdown and HTML only until LibreOffice is installed".into(),
                (false, false) => "needs LibreOffice (and pandoc for Markdown)".into(),
            },
            install: self.install(&want),
        });

        // Extras.
        let extras_ok = self.oxipng.is_some() || self.jpegoptim.is_some();
        let mut want = Vec::new();
        if self.oxipng.is_none() {
            want.push("oxipng");
        }
        if self.jpegoptim.is_none() {
            want.push("jpegoptim");
        }
        rows.push(Report {
            family: "Extras",
            engine: "",
            version: String::new(),
            ok: extras_ok,
            caps: vec![
                Cap { what: "oxipng", ok: self.oxipng.is_some() },
                Cap { what: "jpegoptim", ok: self.jpegoptim.is_some() },
            ],
            note: "optional: a little smaller PNG and JPG, losslessly".into(),
            install: self.install(&want),
        });
        rows
    }

    /// One install line for everything that's missing, if anything is.
    pub fn install_all(&self) -> Option<String> {
        let mut want = Vec::new();
        if self.ffmpeg.is_none() || self.ffprobe.is_none() {
            want.push("ffmpeg");
        }
        if self.vips.is_none() {
            want.push("vips");
        }
        if self.gs.is_none() {
            want.push("ghostscript");
        }
        if self.qpdf.is_none() {
            want.push("qpdf");
        }
        if self.pandoc.is_none() {
            want.push("pandoc");
        }
        if self.office.is_none() {
            want.push("libreoffice");
        }
        self.install(&want)
    }

    /// Every family remold can work with right now.
    pub fn ready(&self, family: Family) -> bool {
        match family {
            Family::Image => self.vips.is_some() || self.magick.is_some() || self.ffmpeg.is_some(),
            Family::Video | Family::Audio => self.ffmpeg.is_some() && self.ffprobe.is_some(),
            Family::Pdf => self.gs.is_some(),
            Family::Doc => self.office.is_some() || self.pandoc.is_some(),
            Family::Sheet | Family::Slides => self.office.is_some(),
        }
    }

    /// pandoc reads this format.
    pub fn pandoc_reads(&self, reader: &str) -> bool {
        self.pandoc.is_some() && self.pandoc_in.contains(reader)
    }

    pub fn pandoc_writes(&self, writer: &str) -> bool {
        self.pandoc.is_some() && self.pandoc_out.contains(writer)
    }
}

/// Encode an 8×8 AVIF: the only sure test that libheif has an AV1 encoder.
fn can_vips_avif(vips: &Path) -> bool {
    let dir = std::env::temp_dir().join(format!("remold-probe-{}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let out = dir.join("t.avif");
    let ok = Command::new(vips)
        .args(["black"])
        .arg(&out)
        .args(["8", "8"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
        && std::fs::metadata(&out).is_ok_and(|m| m.len() > 0);
    let _ = std::fs::remove_dir_all(&dir);
    ok
}

#[derive(Debug, Clone)]
pub struct Cap {
    pub what: &'static str,
    pub ok: bool,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub family: &'static str,
    pub engine: &'static str,
    pub version: String,
    pub ok: bool,
    pub caps: Vec<Cap>,
    pub note: String,
    pub install: Option<String>,
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An engine set with everything, as on a well-stocked machine.
    pub fn full() -> Engines {
        let t = |name: &str| Some(Tool { path: PathBuf::from(format!("/usr/bin/{name}")), version: "1.0".into() });
        Engines {
            ffmpeg: t("ffmpeg"),
            ffprobe: t("ffprobe"),
            vips: t("vips"),
            vipsheader: Some(PathBuf::from("/usr/bin/vipsheader")),
            magick: t("magick"),
            gs: t("gs"),
            qpdf: t("qpdf"),
            oxipng: None,
            jpegoptim: None,
            encoders: [
                "libx264",
                "libx265",
                "libsvtav1",
                "libvpx-vp9",
                "libopus",
                "libmp3lame",
                "aac",
                "png",
                "mjpeg",
                "libwebp",
                "libwebp_anim",
                "flac",
                "pcm_s16le",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            tonemap: true,
            vips_ops: ["jpegload", "jpegsave", "pngload", "pngsave", "webpload", "webpsave", "heifload", "heifsave"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            vips_avif: true,
            im_read: ["JPEG", "PNG", "HEIC", "WEBP", "GIF"].iter().map(|s| s.to_string()).collect(),
            im_write: ["JPEG", "PNG", "WEBP", "ICO"].iter().map(|s| s.to_string()).collect(),
            pm: Some(Pm::Apt),
            identify: None,
            office: t("soffice"),
            pandoc: t("pandoc"),
            pandoc_in: ["markdown", "html", "docx", "odt", "epub", "rtf"].iter().map(|s| s.to_string()).collect(),
            pandoc_out: ["markdown", "gfm", "html", "docx", "odt", "epub", "rtf", "plain"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            pdftotext: t("pdftotext"),
        }
    }

    #[test]
    fn versions_are_read_from_the_first_line() {
        assert_eq!(version_in("ffmpeg version 6.1.1-3ubuntu5 Copyright (c) 2000-2023"), "6.1.1");
        assert_eq!(version_in("7.1.1-29"), "7.1.1-29");
        assert_eq!(version_in("vips-8.15.1"), "8.15.1");
        assert_eq!(version_in("qpdf version 11.9.0"), "11.9.0");
        assert_eq!(version_in("10.02.1"), "10.02.1");
        assert_eq!(version_in("jpegoptim v1.5.5  x86_64-pc-linux-gnu"), "1.5.5");
    }

    #[test]
    fn encoders_come_from_the_list() {
        let text = "Encoders:\n V..... = Video\n ------\n V....D libx264              libx264 H.264\n A....D libopus              libopus Opus\n";
        let e = parse_encoders(text);
        assert!(e.contains("libx264") && e.contains("libopus"));
        assert!(!e.contains("="));
    }

    #[test]
    fn vips_operations_and_imagemagick_formats_are_parsed() {
        let ops = parse_vips_ops(
            "VipsForeignSaveWebpFile (webpsave), VipsForeignLoadHeifFile VipsForeignSaveSpngTarget VipsForeignLoadNsgifFile (gifload), load GIF with libnsgif (.gif),",
        );
        assert!(ops.contains("webpsave") && ops.contains("heifload") && ops.contains("spngsave"), "{ops:?}");
        assert!(ops.contains("gifload"), "the operation, not only the class: {ops:?}");
        let (r, w) = parse_im_formats(
            "   Format  Module    Mode  Description\n------\n     HEIC            r--   Apple\n      ICO* ICON      rw+   Microsoft icon\n",
        );
        assert!(r.contains("HEIC") && !w.contains("HEIC"));
        assert!(r.contains("ICO") && w.contains("ICO"));
    }

    #[test]
    fn install_lines_name_the_right_packages() {
        let l = install_line(Pm::Apt, &["vips", "ghostscript"]).unwrap();
        assert!(l.ends_with("apt install libvips-tools ghostscript"), "{l}");
        assert_eq!(install_line(Pm::Brew, &["vips"]).unwrap(), "brew install vips");
        assert!(install_line(Pm::Dnf, &["ffmpeg"]).unwrap().ends_with("dnf install ffmpeg-free"));
        assert!(install_line(Pm::Unknown, &["ffmpeg"]).is_none());
        assert_eq!(
            install_line(Pm::Brew, &["pandoc", "libreoffice"]).unwrap(),
            "brew install pandoc && brew install --cask libreoffice"
        );
        assert!(install_line(Pm::Apt, &["libreoffice"]).unwrap().ends_with("apt install libreoffice-nogui"));
        assert_eq!(
            install_line(Pm::Winget, &["ffmpeg", "libreoffice"]).unwrap(),
            "winget install -e --id Gyan.FFmpeg; winget install -e --id TheDocumentFoundation.LibreOffice"
        );
    }

    #[test]
    fn doctor_says_what_each_family_needs() {
        let mut e = full();
        assert!(e.report().iter().take(4).all(|r| r.ok));
        e.office = None;
        let docs = e.report().into_iter().find(|r| r.family == "Docs & sheets").unwrap();
        assert!(!docs.ok && docs.install.unwrap().contains("libreoffice"));
        assert!(e.ready(Family::Doc) && !e.ready(Family::Sheet), "pandoc still does Markdown");
        e.gs = None;
        let pdf = e.report().into_iter().find(|r| r.family == "PDF").unwrap();
        assert!(!pdf.ok && pdf.install.unwrap().contains("ghostscript"));
        assert!(!e.ready(Family::Pdf));
    }
}
