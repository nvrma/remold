//! The file browser's folder listing, and reading paths out of what you
//! paste or drop onto the terminal.

use std::path::{Path, PathBuf};

use crate::kind::{self, Family, Kind};

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    /// From the name only; the bytes are read when it's picked.
    pub kind: Option<Kind>,
    pub size: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Browser {
    pub dir: PathBuf,
    /// What's shown: `..` first (unless at /), folders, then files remold
    /// can convert, narrowed by the filter and the kind.
    pub entries: Vec<Entry>,
    /// Everything read from the folder, before the filter.
    all: Vec<Entry>,
    pub sel: usize,
    /// Files here remold can't convert, which aren't listed.
    pub others: usize,
    pub error: Option<String>,
    /// Typed with `/`: only names containing it, any case.
    pub filter: String,
    /// Only this kind of file.
    pub only: Option<Family>,
    pub hidden: bool,
    /// How many files of each kind are here, for the chips.
    pub counts: Vec<(Family, usize)>,
}

impl Browser {
    #[cfg(test)]
    pub fn open(dir: &Path) -> Self {
        Self::open_with(dir, false)
    }

    pub fn open_with(dir: &Path, hidden: bool) -> Self {
        let mut b = Browser { dir: dir.to_path_buf(), hidden, ..Default::default() };
        b.reload();
        b.first_file();
        b
    }

    /// Start on the first file, not on "..".
    pub fn first_file(&mut self) {
        self.sel = self
            .entries
            .iter()
            .position(|e| !e.is_dir)
            .or(if self.entries.len() > 1 { Some(1) } else { None })
            .unwrap_or(0);
    }

    pub fn reload(&mut self) {
        let keep = self.entries.get(self.sel).map(|e| e.path.clone());
        self.all.clear();
        self.others = 0;
        self.error = None;
        let rd = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) => {
                self.error = Some(format!("can't open this folder: {e}"));
                self.apply();
                return;
            }
        };
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') && !self.hidden {
                continue;
            }
            let path = e.path();
            // Follow links, so a linked folder opens.
            let Ok(md) = std::fs::metadata(&path) else { continue };
            if md.is_dir() {
                dirs.push(Entry { path, name, is_dir: true, kind: None, size: 0 });
            } else if let Some(k) = kind::by_name(&path) {
                files.push(Entry { path, name, is_dir: false, kind: Some(k), size: md.len() });
            } else {
                self.others += 1;
            }
        }
        let by_name = |a: &Entry, b: &Entry| natural(&a.name, &b.name);
        dirs.sort_by(by_name);
        files.sort_by(by_name);
        self.all.extend(dirs);
        self.all.extend(files);
        self.apply();
        self.sel = keep.and_then(|k| self.entries.iter().position(|e| e.path == k)).unwrap_or(0);
    }

    /// Narrow the listing to the filter and the kind.
    pub fn apply(&mut self) {
        let keep = self.entries.get(self.sel).map(|e| e.path.clone());
        let needle = self.filter.to_lowercase();
        self.counts = Family::ALL
            .iter()
            .map(|f| (*f, self.all.iter().filter(|e| e.kind.is_some_and(|k| k.family == *f)).count()))
            .filter(|(_, n)| *n > 0)
            .collect();
        if self.only.is_some_and(|f| !self.counts.iter().any(|(c, _)| *c == f)) {
            self.only = None;
        }
        self.entries.clear();
        if let Some(parent) = self.dir.parent() {
            self.entries.push(Entry {
                path: parent.to_path_buf(),
                name: "..".into(),
                is_dir: true,
                kind: None,
                size: 0,
            });
        }
        for e in &self.all {
            if !needle.is_empty() && !e.name.to_lowercase().contains(&needle) {
                continue;
            }
            if let Some(f) = self.only
                && (e.is_dir || e.kind.is_none_or(|k| k.family != f))
            {
                continue;
            }
            self.entries.push(e.clone());
        }
        self.sel = keep.and_then(|k| self.entries.iter().position(|e| e.path == k)).unwrap_or(self.sel);
        if self.sel >= self.entries.len() {
            self.sel = self.entries.len().saturating_sub(1);
        }
        // A filter lands on the first match.
        if (!needle.is_empty() || self.only.is_some())
            && let Some(i) = self.entries.iter().position(|e| e.name != ".." && (!e.is_dir || needle.is_empty()))
            && self.entries.get(self.sel).is_none_or(|e| e.name == "..")
        {
            self.sel = i;
        }
    }

    /// Files shown now.
    pub fn files(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| !e.is_dir)
    }

    /// Files in the folder, whatever the filter.
    pub fn total_files(&self) -> usize {
        self.all.iter().filter(|e| !e.is_dir).count()
    }

    /// Go into a folder; going up puts the selection on the folder you left.
    pub fn enter(&mut self, dir: &Path) {
        let from = self.dir.clone();
        self.dir = dir.to_path_buf();
        self.sel = 0;
        self.filter.clear();
        self.only = None;
        self.entries.clear();
        self.reload();
        if let Some(i) = self.entries.iter().position(|e| e.path == from) {
            self.sel = i;
        } else {
            self.first_file();
        }
    }
}

/// `IMG_2` before `IMG_10`, and case doesn't matter.
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| {
        let mut parts: Vec<(String, u64)> = Vec::new();
        let mut text = String::new();
        let mut num = String::new();
        for c in s.chars() {
            if c.is_ascii_digit() {
                num.push(c);
            } else {
                if !num.is_empty() {
                    parts.push((std::mem::take(&mut text), num.parse().unwrap_or(u64::MAX)));
                    num.clear();
                }
                text.extend(c.to_lowercase());
            }
        }
        parts.push((text, num.parse().unwrap_or(0)));
        parts
    };
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

/// Paths in pasted or dropped text: one per line, or several separated by
/// spaces, quoted or with escaped spaces, or `file://` URLs.
pub fn parse_paths(text: &str, cwd: &Path) -> Vec<PathBuf> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    let mut started = false;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            // On Windows a backslash is a folder separator, never an escape.
            (Some('"'), '\\') if !cfg!(windows) => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') if !cfg!(windows) => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started || !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            (None, c) => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started || !cur.is_empty() {
        words.push(cur);
    }
    // A single unquoted path with spaces, pasted whole, is still one path.
    let whole = text.trim();
    if words.len() > 1 && !whole.contains(['\n', '\'', '"', '\\']) {
        let p = resolve(whole, cwd);
        if p.exists() {
            return vec![p];
        }
    }
    words.into_iter().filter(|w| !w.is_empty()).map(|w| resolve(&w, cwd)).collect()
}

fn resolve(word: &str, cwd: &Path) -> PathBuf {
    let w = match word.strip_prefix("file://") {
        Some(rest) => {
            let rest = rest.strip_prefix("localhost").unwrap_or(rest);
            percent_decode(rest)
        }
        None => word.to_string(),
    };
    let w = match w.strip_prefix("~/") {
        Some(rest) => crate::settings::home().map(|h| h.join(rest).display().to_string()).unwrap_or(w),
        None => w,
    };
    let p = PathBuf::from(w);
    if p.is_absolute() { p } else { cwd.join(p) }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sort_like_people_count() {
        let mut v = vec!["IMG_10.jpg", "img_2.jpg", "IMG_1.jpg", "b.png"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["b.png", "IMG_1.jpg", "img_2.jpg", "IMG_10.jpg"]);
    }

    #[test]
    fn dropped_paths_are_read_back() {
        let cwd = Path::new("/home/n");
        assert_eq!(
            parse_paths("'/a/my photo.jpg' /b/c.png", cwd),
            vec![PathBuf::from("/a/my photo.jpg"), PathBuf::from("/b/c.png")]
        );
        #[cfg(unix)]
        assert_eq!(parse_paths("/a/my\\ photo.jpg\n", cwd), vec![PathBuf::from("/a/my photo.jpg")]);
        assert_eq!(parse_paths("file:///a/my%20photo.jpg", cwd), vec![PathBuf::from("/a/my photo.jpg")]);
        assert_eq!(
            parse_paths("x.heic\ny.heic", cwd),
            vec![PathBuf::from("/home/n/x.heic"), PathBuf::from("/home/n/y.heic")]
        );
    }

    #[test]
    fn a_folder_lists_what_can_be_converted() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        for f in ["b.jpg", "a.pdf", "notes.log", ".hidden.png"] {
            std::fs::write(p.join(f), b"x").unwrap();
        }
        std::fs::create_dir(p.join("raw")).unwrap();
        let b = Browser::open(p);
        assert_eq!(b.entries[b.sel].name, "a.pdf", "starts on the first file");
        let names: Vec<&str> = b.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["..", "raw", "a.pdf", "b.jpg"]);
        assert_eq!(b.others, 1);
        let mut b = b;
        b.enter(&p.join("raw"));
        b.enter(p);
        assert_eq!(b.entries[b.sel].name, "raw", "going up lands on the folder you left");
    }

    #[test]
    fn the_listing_narrows_to_a_name_or_a_kind() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        for f in ["trip.mov", "IMG_1.jpg", "IMG_2.jpg", "report.docx", ".secret.png"] {
            std::fs::write(p.join(f), b"x").unwrap();
        }
        let mut b = Browser::open(p);
        assert_eq!(b.counts, vec![(Family::Image, 2), (Family::Video, 1), (Family::Doc, 1)]);
        b.filter = "img".into();
        b.apply();
        assert_eq!(b.files().count(), 2);
        assert_eq!(b.entries[b.sel].name, "IMG_1.jpg", "lands on the first match");
        b.filter.clear();
        b.only = Some(Family::Doc);
        b.apply();
        let names: Vec<&str> = b.files().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["report.docx"]);
        assert_eq!(b.total_files(), 4);
        let b = Browser::open_with(p, true);
        assert_eq!(b.total_files(), 5, "hidden files when asked");
    }
}
