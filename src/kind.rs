//! What a file is: read from its first bytes, with the name only as a
//! fallback, so a mislabelled `photo.jpg` that is really a PNG is handled as
//! a PNG.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Image,
    Video,
    Audio,
    Pdf,
    /// Word, OpenDocument, RTF, Markdown, HTML, plain text and EPUB.
    Doc,
    /// Excel, OpenDocument, CSV and TSV.
    Sheet,
    /// PowerPoint and OpenDocument slides.
    Slides,
}

impl Family {
    pub const ALL: [Family; 7] =
        [Family::Image, Family::Video, Family::Audio, Family::Pdf, Family::Doc, Family::Sheet, Family::Slides];

    /// Documents, sheets and slides: converted by LibreOffice and pandoc.
    pub fn is_office(self) -> bool {
        matches!(self, Family::Doc | Family::Sheet | Family::Slides)
    }

    pub fn word(self) -> &'static str {
        match self {
            Family::Image => "image",
            Family::Video => "video",
            Family::Audio => "audio",
            Family::Pdf => "pdf",
            Family::Doc => "doc",
            Family::Sheet => "sheet",
            Family::Slides => "slides",
        }
    }

    /// For headings and chips: `Images`, `Docs`.
    pub fn title(self) -> &'static str {
        match self {
            Family::Image => "Images",
            Family::Video => "Video",
            Family::Audio => "Audio",
            Family::Pdf => "PDFs",
            Family::Doc => "Docs",
            Family::Sheet => "Sheets",
            Family::Slides => "Slides",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            Family::Image => "images",
            Family::Video => "videos",
            Family::Audio => "audio files",
            Family::Pdf => "PDFs",
            Family::Doc => "documents",
            Family::Sheet => "spreadsheets",
            Family::Slides => "slide decks",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    pub family: Family,
    /// Short lowercase name of the format: `jpg`, `heic`, `mov`, `pdf`.
    pub format: &'static str,
}

const FORMATS: &[(&str, Family, &str)] = &[
    ("jpg", Family::Image, "jpg"),
    ("jpeg", Family::Image, "jpg"),
    ("jpe", Family::Image, "jpg"),
    ("png", Family::Image, "png"),
    ("webp", Family::Image, "webp"),
    ("avif", Family::Image, "avif"),
    ("heic", Family::Image, "heic"),
    ("heif", Family::Image, "heic"),
    ("gif", Family::Image, "gif"),
    ("tif", Family::Image, "tiff"),
    ("tiff", Family::Image, "tiff"),
    ("bmp", Family::Image, "bmp"),
    ("mp4", Family::Video, "mp4"),
    ("m4v", Family::Video, "mp4"),
    ("mov", Family::Video, "mov"),
    ("mkv", Family::Video, "mkv"),
    ("webm", Family::Video, "webm"),
    ("avi", Family::Video, "avi"),
    ("mp3", Family::Audio, "mp3"),
    ("wav", Family::Audio, "wav"),
    ("flac", Family::Audio, "flac"),
    ("m4a", Family::Audio, "m4a"),
    ("aac", Family::Audio, "aac"),
    ("ogg", Family::Audio, "ogg"),
    ("oga", Family::Audio, "ogg"),
    ("opus", Family::Audio, "opus"),
    ("pdf", Family::Pdf, "pdf"),
    ("docx", Family::Doc, "docx"),
    ("doc", Family::Doc, "doc"),
    ("odt", Family::Doc, "odt"),
    ("rtf", Family::Doc, "rtf"),
    ("md", Family::Doc, "md"),
    ("markdown", Family::Doc, "md"),
    ("html", Family::Doc, "html"),
    ("htm", Family::Doc, "html"),
    ("txt", Family::Doc, "txt"),
    ("epub", Family::Doc, "epub"),
    ("xlsx", Family::Sheet, "xlsx"),
    ("xls", Family::Sheet, "xls"),
    ("ods", Family::Sheet, "ods"),
    ("csv", Family::Sheet, "csv"),
    ("tsv", Family::Sheet, "tsv"),
    ("pptx", Family::Slides, "pptx"),
    ("ppt", Family::Slides, "ppt"),
    ("odp", Family::Slides, "odp"),
];

/// Formats whose bytes are plain text, so only the name tells them apart.
const TEXT: &[&str] = &["md", "html", "txt", "csv", "tsv", "rtf"];

/// Office formats that are zip or OLE containers, which `infer` may call
/// only "zip" or "an Office file".
const CONTAINERS: &[&str] = &["docx", "odt", "epub", "xlsx", "ods", "pptx", "odp", "doc", "xls", "ppt"];

fn by_ext(ext: &str) -> Option<Kind> {
    let ext = ext.to_ascii_lowercase();
    FORMATS.iter().find(|(e, _, _)| *e == ext).map(|&(_, family, format)| Kind { family, format })
}

/// The kind of the file at `path`, or None if remold can't convert it.
pub fn detect(path: &Path) -> Option<Kind> {
    let ext = path.extension().and_then(|e| e.to_str()).and_then(by_ext);
    let sniffed = infer::get_from_path(path).ok().flatten().and_then(|t| from_mime(t.mime_type(), t.extension()));
    if let Some(e) = ext {
        if TEXT.contains(&e.format) {
            // Text has no magic number: trust the name when it reads as text.
            return looks_like_text(path).then_some(e);
        }
        if CONTAINERS.contains(&e.format)
            && let Some(t) = infer::get_from_path(path).ok().flatten()
            && matches!(
                t.mime_type(),
                "application/zip"
                    | "application/x-ole-storage"
                    | "application/x-cfb"
                    | "application/msword"
                    | "application/vnd.ms-excel"
                    | "application/vnd.ms-powerpoint"
            )
        {
            // A zip or an Office container named like one of its kind: the
            // name says which.
            return Some(e);
        }
    }
    match (sniffed, ext) {
        // An .m4a or .opus holds only audio, though its bytes say mp4 or ogg.
        (Some(s), Some(e)) if s.family != e.family && e.family == Family::Audio => Some(e),
        // Bytes say what the file really is.
        (Some(s), _) => Some(s),
        (None, Some(e)) => {
            // A name that promises a format the bytes don't show: trust it only
            // for formats `infer` can't recognise (plain .aac, some .avi).
            matches!(e.format, "aac" | "mp3" | "avi").then_some(e)
        }
        (None, None) => None,
    }
}

fn from_mime(mime: &str, ext: &str) -> Option<Kind> {
    if mime == "application/pdf" {
        return by_ext("pdf");
    }
    if mime == "image/heif" || mime == "image/heic" || ext == "heif" || ext == "heic" {
        return by_ext("heic");
    }
    let kind = by_ext(ext)?;
    let family_ok = match kind.family {
        Family::Image => mime.starts_with("image/"),
        Family::Video => mime.starts_with("video/") || mime == "application/x-matroska",
        Family::Audio => mime.starts_with("audio/") || mime == "video/mp4",
        Family::Pdf => true,
        Family::Doc | Family::Sheet | Family::Slides => mime.starts_with("application/") || mime.starts_with("text/"),
    };
    family_ok.then_some(kind)
}

/// No NUL bytes and valid UTF-8 (or Latin-1-ish) in the first 8 KB.
fn looks_like_text(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut buf = vec![0u8; 8192];
    let Ok(n) = f.read(&mut buf) else { return false };
    let head = &buf[..n];
    // UTF-16, as Excel's "Unicode text", is half zeros but starts with a mark.
    if head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]) {
        return true;
    }
    if head.contains(&0) {
        return false;
    }
    // A cut multi-byte character at the end is fine.
    match std::str::from_utf8(head) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none() || head.iter().filter(|b| **b < 0x09).count() == 0,
    }
}

/// Convertible by name alone, for listing a folder quickly.
pub fn by_name(path: &Path) -> Option<Kind> {
    path.extension().and_then(|e| e.to_str()).and_then(by_ext)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn file(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let p = dir.join(name);
        std::fs::File::create(&p).unwrap().write_all(bytes).unwrap();
        p
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0";
    const PDF: &[u8] = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n";

    #[test]
    fn the_bytes_win_over_the_name() {
        let d = tempfile::tempdir().unwrap();
        let k = detect(&file(d.path(), "photo.jpg", PNG)).unwrap();
        assert_eq!((k.family, k.format), (Family::Image, "png"));
        let k = detect(&file(d.path(), "scan", PDF)).unwrap();
        assert_eq!((k.family, k.format), (Family::Pdf, "pdf"));
    }

    #[test]
    fn text_files_are_documents_by_name() {
        let d = tempfile::tempdir().unwrap();
        let k = detect(&file(d.path(), "notes.txt", b"hello there\n")).unwrap();
        assert_eq!((k.family, k.format), (Family::Doc, "txt"));
        let k = detect(&file(d.path(), "data.csv", b"a,b\n1,2\n")).unwrap();
        assert_eq!((k.family, k.format), (Family::Sheet, "csv"));
        // A name alone doesn't make a text file an image, or bytes a sheet.
        assert!(detect(&file(d.path(), "fake.png", b"hello there\n")).is_none());
        assert!(detect(&file(d.path(), "blob.csv", b"\0\x01\x02binary")).is_none());
        assert!(detect(&file(d.path(), "notes.log", b"hello\n")).is_none());
    }

    #[test]
    fn office_files_are_read_from_their_container() {
        let d = tempfile::tempdir().unwrap();
        // A zip that only its name calls a workbook.
        let zip = b"PK\x03\x04\x14\0\0\0\0\0";
        let k = detect(&file(d.path(), "q3.xlsx", zip)).unwrap();
        assert_eq!((k.family, k.format), (Family::Sheet, "xlsx"));
        let k = detect(&file(d.path(), "deck.pptx", zip)).unwrap();
        assert_eq!((k.family, k.format), (Family::Slides, "pptx"));
        assert!(detect(&file(d.path(), "archive.zip", zip)).is_none());
    }

    #[test]
    fn audio_in_an_mp4_box_stays_audio() {
        let d = tempfile::tempdir().unwrap();
        let m4a = b"\0\0\0\x20ftypM4A \0\0\0\0M4A mp42isom\0\0\0\0";
        let k = detect(&file(d.path(), "song.m4a", m4a)).unwrap();
        assert_eq!(k.family, Family::Audio);
    }

    #[test]
    fn names_are_matched_without_case() {
        assert_eq!(by_name(Path::new("IMG_2041.HEIC")).unwrap().format, "heic");
        assert_eq!(by_name(Path::new("a.JPEG")).unwrap().format, "jpg");
        assert_eq!(by_name(Path::new("Report.DOCX")).unwrap().family, Family::Doc);
        assert!(by_name(Path::new("a.zip")).is_none());
    }
}
