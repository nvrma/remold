//! Your settings, kept in ~/.config/remold/settings.toml: where finished
//! files go, and how many jobs run at once.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Where finished files go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Out {
    /// Next to the original: photo.heic → photo.webp.
    #[default]
    Beside,
    /// In a `remolded` folder next to the original.
    Folder,
    /// In one folder you chose (`--out`).
    #[serde(skip)]
    Dir(PathBuf),
}

pub const FOLDER: &str = "remolded";

impl Out {
    /// The folder an output for `input` goes in.
    pub fn dir_for(&self, input: &Path) -> PathBuf {
        let here = input.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
        match self {
            Out::Beside => here,
            Out::Folder => here.join(FOLDER),
            Out::Dir(d) => d.clone(),
        }
    }

    pub fn words(&self) -> String {
        match self {
            Out::Beside => "next to the originals".into(),
            Out::Folder => format!("in a {FOLDER} folder next to the originals"),
            Out::Dir(d) => format!("in {}", tilde(d)),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub out: Out,
    /// Jobs at once; 0 picks for you (half the cores, at most 4).
    pub jobs: usize,
    /// Ring the terminal's bell when a batch that took a while is done.
    pub bell: bool,
    /// List files whose names start with a dot.
    pub hidden: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { out: Out::Beside, jobs: 0, bell: true, hidden: false }
    }
}

/// Your home folder: HOME, or USERPROFILE on Windows.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("REMOLD_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(d));
    }
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(d).join("remold"));
    }
    if cfg!(windows)
        && let Some(d) = std::env::var_os("APPDATA").filter(|v| !v.is_empty())
    {
        return Some(PathBuf::from(d).join("remold"));
    }
    home().map(|h| h.join(".config").join("remold"))
}

fn file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.toml"))
}

impl Settings {
    pub fn load() -> Self {
        file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(f) = file() else { return Ok(()) };
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut s = self.clone();
        if matches!(s.out, Out::Dir(_)) {
            s.out = Out::Beside;
        }
        let text = toml::to_string(&s).map_err(std::io::Error::other)?;
        std::fs::write(
            f,
            format!(
                "# remold settings. out = \"beside\" or \"folder\"; jobs = 0 picks for you.\n# Change them in remold with , (comma).\n{text}"
            ),
        )
    }

    pub fn jobs(&self) -> usize {
        if self.jobs > 0 {
            return self.jobs.min(32);
        }
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
        (cores / 2).clamp(1, 4)
    }
}

fn marker() -> Option<PathBuf> {
    config_dir().map(|d| d.join("setup-done"))
}

/// Show the first-run setup: it hasn't been done or skipped yet.
pub fn first_run() -> bool {
    if std::env::var_os("REMOLD_NO_SETUP").is_some_and(|v| !v.is_empty()) {
        return false;
    }
    marker().is_some_and(|m| !m.exists())
}

pub fn mark_setup_done() {
    if let Some(m) = marker() {
        if let Some(d) = m.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(m, "done\n");
    }
}

/// `~/Pictures/trip` for a path in your home folder.
pub fn tilde(p: &Path) -> String {
    if let Some(home) = home()
        && let Ok(rest) = p.strip_prefix(&home)
    {
        let sep = std::path::MAIN_SEPARATOR;
        return if rest.as_os_str().is_empty() { "~".into() } else { format!("~{sep}{}", rest.display()) };
    }
    p.display().to_string()
}

/// Tests that point REMOLD_CONFIG_DIR somewhere hold this, so they don't
/// read each other's settings.
#[cfg(test)]
pub static TEST_CONFIG: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outputs_go_beside_or_in_a_folder() {
        let p = Path::new("/home/n/trip/IMG_1.heic");
        assert_eq!(Out::Beside.dir_for(p), Path::new("/home/n/trip"));
        assert_eq!(Out::Folder.dir_for(p), Path::new("/home/n/trip/remolded"));
        assert_eq!(Out::Dir("/tmp/x".into()).dir_for(p), Path::new("/tmp/x"));
    }

    #[test]
    fn settings_read_back_what_was_written() {
        let s = Settings { out: Out::Folder, jobs: 3, bell: false, hidden: true };
        let text = toml::to_string(&s).unwrap();
        assert_eq!(text.trim(), "out = \"folder\"\njobs = 3\nbell = false\nhidden = true");
        // Older files without the newer settings keep their defaults.
        assert!(toml::from_str::<Settings>("out = \"folder\"").unwrap().bell);
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), s);
        assert_eq!(toml::from_str::<Settings>("").unwrap(), Settings::default());
        assert!((1..=4).contains(&Settings::default().jobs()));
    }
}
