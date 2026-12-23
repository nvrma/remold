# Changelog

## 1.2.0

### Added

- **Animations keep moving.** An animated GIF or WebP becomes an animated WebP with every frame. Before, only the first frame came through, without a word. Where a format can only hold one picture (JPG, PNG), remold now says so.
- **HDR video from phones keeps its colours.** It's tone-mapped to ordinary colours for H.264, WebM and GIF, where it used to look washed out, and stays HDR in HEVC and AV1. This needs an ffmpeg with the zscale filter, which most have.
- **Videos lose their location too**, as photos already did, unless you keep it with <kbd>m</kbd> or `--keep-metadata`. The title and the rest stay.
- **Every page of a scanned TIFF** goes into its PDF, not just the first.

### Fixed

- **FLAC and WAV work.** remold said the ffmpeg on your computer couldn't make them. 24-bit sound stays 24-bit.
- **Colours stay right.** Photos from recent phones and cameras (Display P3, Adobe RGB) came out duller, because their colour profile was dropped without converting the colours.
- **See-through PNGs become JPGs on white**, not black.
- **Phone photos stand upright in a PDF**, and their location and other metadata stay out of it.
- **CSV files keep what's in them.** Codes such as `007`, long card or order numbers and phone numbers stay as written in Excel workbooks and JSON. Files with semicolons or tabs are split into columns, and accents from Excel's older encodings and UTF-16 are read properly, in text and Markdown files too.
- **Markdown keeps its pictures**, whichever folder you run remold in.
- **Sound from a video that ends before the picture** no longer fails its check, nor do files that only guess their own length. Recordings that don't know their length at all can be fitted under a size.
- **PDFs with Chinese, Japanese or Korean font names** no longer stop Ghostscript, and a password-protected PDF gets a clear message.
- **Closing the terminal window stops the conversion** and removes the half-made file. The engine used to carry on in the background.
- **Long clips as GIFs use about a tenth of the memory.** Four minutes took 2 GB.
- Files and folders with `%` or `[ ]` in their names work with every engine.
- A folder that links back to itself is read once with `-r`, and a file named twice is converted once.
- Pages of PDFs with 1,000 pages or more sort in order.
- Icons from pictures that aren't square keep their shape.
- `extra_args` in your presets now reach vips too.
- Clicking the steps at the top during a conversion no longer loses sight of it.
- When a file can't be made small enough for the size you asked for, remold always says so.

## 1.1.0

### Added

- **remold installs what's missing for you, when you say so.** Press <kbd>i</kbd> in the first-run setup or in Doctor: remold shows the exact install line for your system (Homebrew, apt, dnf, pacman, apk, zypper or winget), and only after you say yes runs it in your terminal, where your package manager can ask for your password. Then it checks again. `remold doctor --install` does the same from the command line.

### Changed

- **The selected row reads well in every theme.** It was your theme's "bright black", which is a dark grey on many light themes, so dimmed text on it was hard to read. remold now asks the terminal for its background and uses a shade just off it: a little darker on a light theme, a little lighter on a dark one. Terminals that don't say leave the row unfilled, with the marker and bold name still showing it. Text colours are still your theme's own.

## 1.0.0

remold becomes a converter for every kind of file you have, with a screen built to be used with the keyboard or the mouse, and it runs on Windows.

### Added

- **Documents, spreadsheets and slides.** Word (DOCX, DOC), OpenDocument, RTF, Markdown, HTML, plain text and EPUB to PDF, Word, ODT, RTF, text, Markdown, HTML or EPUB; Excel (XLSX, XLS), ODS, CSV and TSV to PDF, XLSX, ODS, CSV (the first sheet, or every sheet in a folder), JSON records or HTML; PowerPoint (PPTX, PPT) and ODP to PDF, PPTX, ODP or a folder of slide images. LibreOffice and pandoc do the work, each where it's best, and CSV to JSON needs nothing installed.
- **More for PDFs and audio:** a PDF's text (with pdftotext, or Ghostscript), grayscale PDFs for printing, and FLAC and WAV.
- **New presets:** Document to PDF, Word document, Markdown, Ebook, Sheet to PDF, Excel workbook, CSV, Every sheet as CSV, JSON records, Slides to PDF, Slides as images, PowerPoint, Grayscale PDF, Plain text and Lossless audio. A CSV starts as an Excel workbook, anything else as a PDF.
- **Windows.** Builds for x86_64 and ARM64, a PowerShell installer (`irm https://nakulv.com/remold/install.ps1 | iex`), winget lines in Doctor, and Ghostscript and LibreOffice found where their installers put them.
- **A four-step first-run setup:** a welcome, what works on this computer (with the install line to copy), where finished files go, and a tour of the three screens. Every step name is a button back.
- **The mouse, everywhere.** Things light up under the pointer; drag down the file list to tick many; click the path to go up, a chip to show one kind, a plan cell to change its format or preset, ✕ to drop a file or stop one, the steps at the top to move between screens, any key hint to press it; right-click a plan row for its formats; scroll any list or long box; click or drag the scroll bars.
- **Find as you type** with `/`, one kind of file with `f` or the chips, hidden files with `.`, and `~` for home.
- **Settings** with `,`: where results go, files at once, the bell, hidden files, and the setup again.
- **When it's done:** `o` opens the folder, `y` copies a result's path (through the terminal, so it works over SSH), the terminal's title shows progress, and a bell rings after a long batch.
- The plan shows a quality bar with buttons, the format and preset pickers show each choice's size estimate, notes at the bottom say whether something went well or needs you, and Doctor scrolls.

### Changed

- The done line reads "81 MB saved (94%)", and the size change is left out for documents, where it means nothing.
- Fit under 10 MB and Fit under 25 MB are for images, video, audio and PDFs, not documents.
- Releases are published only once all twelve downloads (Linux, macOS and Windows, x86_64 and ARM64, with checksums) are attached.


## 0.1.0

The first release.

- **One screen for files, plan and convert.** Pick files in a browser (or paste and drop them), see each one's target, preset, size estimate and the exact output path, then watch every file convert with its own progress and its size before and after.
- **Images, video, audio and PDFs.** Images to WebP, JPG, PNG, AVIF, ICO or a one-page PDF; video to MP4 (H.264, HEVC, AV1), WebM, GIF or just the sound; audio to MP3, M4A or Opus; PDFs to a smaller PDF or to PNG and JPG pages. HEIC photos come in through vips or ImageMagick.
- **Presets for outcomes:** Web image, Smaller image, Phone video, Archive video, GIF from clip, Smaller audio, Podcast audio, Email PDF, PDF pages, Fit under 10 MB and Fit under 25 MB. Add your own in `~/.config/remold/presets.toml`.
- **Fit under a size** for images (quality, then size), video (two passes), audio (bitrate) and PDFs (Ghostscript levels).
- **Safe writes.** Originals are only read. Results go to a hidden temp file, are checked (they open, same length or page count), and get a name nothing else has. A compressed file that isn't smaller is thrown away. Ctrl+C stops every engine and removes what it started.
- **Doctor** (`d`, or `remold doctor`) shows what works on this computer and the one install line for what's missing.
- **A first-run setup**: a welcome, what works here, and where finished files go.
- **A command line** with the same core: `--to`, `--preset`, `--max-size`, `--quality`, `--out`, `--dry-run`, `--json`.
- The mouse works: click to pick, click a key hint to press it.
