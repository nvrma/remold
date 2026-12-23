<div align="center">

# remold

**Convert and shrink any file from one terminal screen: photos, video, audio, PDFs, Word, Excel and slides. Your originals are never touched.**

[![CI](https://github.com/nvrma/remold/actions/workflows/ci.yml/badge.svg)](https://github.com/nvrma/remold/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/nvrma/remold?sort=semver)](https://github.com/nvrma/remold/releases)
[![Platforms](https://img.shields.io/badge/runs_on-Linux%20·%20macOS%20·%20Windows-555)](#install)
[![Downloads](https://img.shields.io/github/downloads/nvrma/remold/total?color=555)](https://github.com/nvrma/remold/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**[Website & docs](https://nakulv.com/remold/)** · [Install](#install) · [What it converts](#what-it-converts) · [Releases](https://github.com/nvrma/remold/releases) · [Changelog](CHANGELOG.md)

<img src="docs/screens/tour.svg" alt="A short loop through remold: ticking files in ~/Pictures/trip, the plan with a format and preset for each of eight files, the format picker for a Word report, the files converting with live progress, and the finished batch with sizes before and after." width="880">

<sub>The app itself, drawn from a made-up folder: tick files, check the plan, convert.</sub>

</div>

<br>

```sh
curl -fsSL https://nakulv.com/remold/install.sh | sh      # macOS and Linux
irm https://nakulv.com/remold/install.ps1 | iex           # Windows, in PowerShell
```

Shrinking a video for a chat app, turning iPhone photos into something a website takes, sending a Word file as a PDF, or getting a spreadsheet into your code as JSON means remembering flags for half a dozen tools, or uploading private files to a website covered in ads.

remold is one screen in your terminal. Tick the files, pick an outcome (*Web image*, *Phone video*, *Document to PDF*, *Fit under 25 MB*), and it runs the right tool for each file, shows the progress, and gives you the before and after. It runs the tools you already trust (ffmpeg, vips or ImageMagick, Ghostscript, LibreOffice and pandoc) and never changes or deletes an original.

<table>
<tr>
<td width="50%"><b>Outcomes, not flags</b><br>Presets say what you want: <i>Web image</i>, <i>Phone video</i>, <i>Email PDF</i>, <i>Excel workbook</i>, <i>JSON records</i>, <i>Fit under 10 MB</i>. Change the format with <kbd>t</kbd> and the quality with <kbd>+</kbd> <kbd>-</kbd> when you want to.</td>
<td width="50%"><b>Every kind of file</b><br>Images, video, audio, PDFs, Word and Markdown documents, Excel and CSV sheets, PowerPoint slides: over 35 formats in and 30 out, each through the engine that does it best.</td>
</tr>
<tr>
<td><b>Safe by default</b><br>Every result is a new file, read back and checked before it's kept. A compressed file that comes out bigger is thrown away. Stopping removes what was started.</td>
<td><b>A real TUI</b><br>A short first-run setup, full mouse support (click, drag to tick, scroll, right-click), a find-as-you-type file browser, settings, and a Doctor that says what's missing.</td>
</tr>
<tr>
<td><b>Works over SSH</b><br>No browser, no Docker, no daemon. It runs wherever your files are, on Linux, macOS and Windows.</td>
<td><b>A screen and a command line</b><br><code>remold report.docx --to pdf</code> does the same from a script, with <code>--json</code> when you want it.</td>
</tr>
</table>

<table>
<tr>
<td width="50%"><img src="docs/screens/setup-welcome.svg" alt="The first-run welcome screen"></td>
<td width="50%"><img src="docs/screens/picker-sheet.svg" alt="The preset picker for an Excel budget"></td>
</tr>
<tr>
<td align="center"><sub>A four-step setup the first time you run it</sub></td>
<td align="center"><sub>Presets that say what you want, for every kind of file</sub></td>
</tr>
<tr>
<td><img src="docs/screens/done.svg" alt="A finished batch with sizes before and after"></td>
<td><img src="docs/screens/doctor.svg" alt="Doctor, listing which engines are installed"></td>
</tr>
<tr>
<td align="center"><sub>Sizes before and after, and every result checked</sub></td>
<td align="center"><sub>Doctor says what's missing, and installs it if you say yes</sub></td>
</tr>
</table>

## Install

**macOS and Linux:**

```sh
curl -fsSL https://nakulv.com/remold/install.sh | sh
```

**Windows** (PowerShell):

```powershell
irm https://nakulv.com/remold/install.ps1 | iex
```

Both download the prebuilt binary for your system (x86_64 or ARM64), check its SHA-256 checksum and install it for you only, with no `sudo` or administrator: to `~/.local/bin`, or `%LOCALAPPDATA%\Programs\remold` (added to your PATH). Set `REMOLD_INSTALL_DIR` to put it somewhere else, or `REMOLD_VERSION=v1.0.0` for a particular release. You can read [install.sh](install.sh) and [install.ps1](install.ps1) first.

<details>
<summary>Other ways to install</summary>

**With Cargo** (Rust 1.88+):

```sh
cargo install --locked --git https://github.com/nvrma/remold
```

**From a release:** download the archive for your system from [Releases](https://github.com/nvrma/remold/releases), check it against its `.sha256`, and put `remold` (or `remold.exe`) on your PATH.

**From source:**

```sh
git clone https://github.com/nvrma/remold && cd remold
cargo build --release
./target/release/remold
```

</details>

### The engines

remold drives these programs. Run `remold doctor` (or press <kbd>d</kbd>) to see what works on your computer and the one line that adds what's missing. Press <kbd>i</kbd> there, or in the first-run setup, and remold runs that line for you in your terminal, once you've seen it and said yes; `remold doctor --install` does the same from the command line. Or install them yourself:

| For | Engine | macOS | Debian / Ubuntu | Windows |
|---|---|---|---|---|
| Video, audio, GIFs | ffmpeg | `brew install ffmpeg` | `sudo apt install ffmpeg` | `winget install Gyan.FFmpeg` |
| Images, HEIC | vips (or ImageMagick) | `brew install vips` | `sudo apt install libvips-tools` | `winget install libvips.libvips` |
| PDFs | Ghostscript (qpdf, pdftotext help) | `brew install ghostscript qpdf poppler` | `sudo apt install ghostscript qpdf poppler-utils` | `winget install ArtifexSoftware.GhostScript` |
| Word, Excel, PowerPoint | LibreOffice | `brew install --cask libreoffice` | `sudo apt install libreoffice-nogui` | `winget install TheDocumentFoundation.LibreOffice` |
| Markdown, EPUB | pandoc | `brew install pandoc` | `sudo apt install pandoc` | `winget install JohnMacFarlane.Pandoc` |

Start with what you need. ffmpeg alone covers video, audio and JPG, PNG and WebP images; CSV to JSON and TSV to CSV need nothing at all.

## Using it

Run `remold` in a folder. The first time, a four-step setup welcomes you, shows what works on this computer, asks where finished files should go (next to the originals, or in a `remolded` folder), and gives a quick tour.

<img src="docs/screens/setup-engines.svg" alt="The second setup step: which engines this computer has, what each one is for, and the one line that installs what is missing, which remold runs when you press i and say yes." width="880">

**① Files.** Tick files with <kbd>space</kbd> or a click, or drag down the list to tick many. <kbd>a</kbd> ticks everything shown, <kbd>/</kbd> finds by name as you type, and the chips at the top (or <kbd>f</kbd>) show one kind at a time. Click a folder in the path to go up. You can also paste paths or drop files onto the terminal.

<img src="docs/screens/files.svg" alt="The file browser in ~/Pictures/trip, with chips for each kind of file, five files ticked, and the selected Word report described at the bottom." width="880">

**② Plan.** Each file gets its kind's usual preset. Click a file's target or preset (or press <kbd>t</kbd> and <kbd>p</kbd>) to change it, <kbd>+</kbd> <kbd>-</kbd> turn the quality, <kbd>m</kbd> keeps or removes a photo's metadata or a video's location, and <kbd>o</kbd> switches where results go. In a picker, <kbd>a</kbd> uses the choice for every file of that kind. The bottom of the screen says exactly what will be made, where, and with which engine.

<img src="docs/screens/picker.svg" alt="The format picker for a Word report: PDF, ODT, rich text, plain text, Markdown, web page and EPUB, each with a line on when to use it." width="880">

**③ Convert.** Every file shows its progress, then its size before and after. <kbd>x</kbd> (or the ✕ on its row) stops one, <kbd>X</kbd> stops all, and <kbd>enter</kbd> shows the details, including the engine's own words when something failed. When it's done, <kbd>o</kbd> opens the folder, <kbd>y</kbd> copies a result's path (it works over SSH too), <kbd>r</kbd> puts what didn't work back in the plan, and <kbd>n</kbd> starts a new batch. The terminal's title shows how far along it is, and a bell rings when a long batch finishes.

<img src="docs/screens/queue.svg" alt="Converting: two photos done, each much smaller, the video encoding at 62 percent, and five files waiting their turn." width="880">

<kbd>?</kbd> shows every key and mouse action, <kbd>,</kbd> opens the settings, and <kbd>d</kbd> opens Doctor, from anywhere. `remold photo.heic clip.mov` opens straight on the plan with those files.

### Keys and mouse

| | Keys | Mouse |
|---|---|---|
| Move, pick | <kbd>↑</kbd> <kbd>↓</kbd>, <kbd>space</kbd>, <kbd>a</kbd> | click, drag, scroll; click the scroll bar to jump |
| Folders | <kbd>enter</kbd>, <kbd>←</kbd>, <kbd>~</kbd>, <kbd>.</kbd> hidden files | double-click a folder; click the path to go up |
| Find | <kbd>/</kbd> type, <kbd>f</kbd> one kind, <kbd>esc</kbd> clears | click a chip |
| Plan | <kbd>p</kbd> preset, <kbd>t</kbd> format, <kbd>+</kbd> <kbd>-</kbd>, <kbd>m</kbd>, <kbd>o</kbd>, <kbd>x</kbd> | click a cell; right-click a row; ✕ drops it |
| Convert | <kbd>x</kbd> <kbd>X</kbd> stop, <kbd>enter</kbd> details, <kbd>o</kbd> <kbd>y</kbd> <kbd>r</kbd> <kbd>n</kbd> | ✕ on a running row |
| Anywhere | <kbd>?</kbd> help, <kbd>,</kbd> settings, <kbd>d</kbd> doctor, <kbd>q</kbd> quit | click any key shown at the bottom; click the steps at the top |

### From scripts

```sh
remold IMG_*.heic --to webp                 # a format, at its usual quality
remold ./clips --preset phone-video         # a folder, with a preset
remold scan.pdf --max-size 10MB             # fit under a size
remold report.docx notes.md --to pdf        # documents to PDF
remold budget.xlsx --to csv-sheets          # every sheet as its own CSV
remold contacts.csv --to json               # rows as JSON records
remold talk.wav --preset podcast-audio -o ~/out
remold *.png --to avif --quality 55 --dry-run
remold *.jpg --to webp --json | jq '.[].after'
```

It prints one line per file and exits with 1 if any file failed, or 130 if you pressed Ctrl+C. `remold --help` lists every option, and `remold presets` every preset.

## What it converts

| From | To |
|---|---|
| **Images:** JPG, PNG, WebP, HEIC, AVIF, GIF, TIFF, BMP | WebP (animated ones keep moving), JPG, PNG, AVIF, ICO, a PDF |
| **Video:** MP4, MOV, MKV, WebM, AVI | MP4 (H.264, HEVC or AV1), WebM, GIF, or just the sound |
| **Audio:** MP3, WAV, FLAC, M4A, AAC, Ogg, Opus | MP3, M4A, Opus, FLAC, WAV |
| **PDFs** | a smaller or grayscale PDF, PNG or JPG pages, plain text |
| **Documents:** DOCX, DOC, ODT, RTF, Markdown, HTML, TXT, EPUB | PDF, DOCX, ODT, RTF, plain text, Markdown, HTML, EPUB |
| **Sheets:** XLSX, XLS, ODS, CSV, TSV | PDF, XLSX, ODS, CSV (first or every sheet), JSON, HTML |
| **Slides:** PPTX, PPT, ODP | PDF, PPTX, ODP, PNG or JPG slides |

remold reads what a file is from its first bytes, not its name, so a `photo.jpg` that's really a PNG is handled as a PNG. Text formats (CSV, Markdown) are read by name, once their bytes show they're text.

## Presets

`remold presets` lists them all. These come built in:

<details>
<summary>All 26 built-in presets</summary>

| Preset | For | What it makes |
|---|---|---|
| `web-image` | images | WebP at quality 80, at most 2560 px, no metadata |
| `smaller-image` | images | the same format when it's JPG, PNG or AVIF (WebP otherwise), smaller |
| `phone-video` | video | H.264 MP4 up to 1080p that plays everywhere and starts before it's fully downloaded |
| `archive-video` | video | AV1 at full size and high quality (HEVC when there's no AV1 encoder) |
| `gif` | video | a GIF at 15 fps, 480 px wide, colours picked from the clip |
| `smaller-audio` | audio, video | M4A at 160 kbps |
| `podcast-audio` | audio, video | Opus at 64 kbps mono |
| `lossless-audio` | audio | FLAC: nothing lost, about half the size of WAV |
| `email-pdf` | PDFs | images at 150 dpi; lower if it's still over 10 MB |
| `gray-pdf` | PDFs | a grayscale PDF for printing in black and white |
| `pdf-pages` | PDFs | every page as a PNG, in a folder |
| `plain-text` | PDFs, documents | just the words |
| `doc-pdf` | documents | a PDF, laid out by LibreOffice (Markdown through pandoc first) |
| `word`, `markdown`, `ebook` | documents | DOCX, Markdown (GitHub style) or EPUB |
| `sheet-pdf`, `excel` | sheets | every sheet as a PDF, or an XLSX workbook (CSV starts here) |
| `csv`, `csv-sheets` | sheets | the first sheet as CSV, or every sheet as its own CSV in a folder |
| `json-rows` | sheets | the first sheet as JSON records, named by the header row |
| `slides-pdf`, `slides-images`, `powerpoint` | slides | a PDF, a folder of PNGs, or a PPTX |
| `fit-10mb`, `fit-25mb` | images, video, audio, PDFs | the best that fits: lower quality first, then a smaller size; video in two passes |

</details>

Your own presets go in `~/.config/remold/presets.toml` (`%APPDATA%\remold\presets.toml` on Windows). `remold presets --init` writes one with two examples. A preset with the id of a built-in one replaces it, and `extra_args` passes flags straight to the engine when you need one remold doesn't know.

```toml
[[preset]]
id = "small-jpg"
name = "Small JPG"
about = "for chat apps"
target = "jpg"
quality = 70
max_px = 1600
```

## What it promises

- **Originals are only ever read.** remold never writes to, renames or deletes a file you gave it.
- **Nothing is overwritten.** A result gets its own name: `photo.webp`, then `photo-1.webp`. The same format out as in gets `-min` (`scan-min.pdf`), and pages, slides or sheets go in a folder (`scan-pages/`, `deck-slides/`, `budget-sheets/`).
- **Results are checked before they're kept.** Each one is written to a hidden temp file next to where it goes, then read back: images must open, videos must have their picture and sound and the same length, PDFs the same page count, Office files must be real Office files and JSON must parse. Only then is it moved into place, so a crash never leaves half a file.
- **No gain, no file.** When you're shrinking and the result isn't smaller, it's thrown away and remold says so.
- **Stopping is clean.** Every engine runs in its own process group (a process tree on Windows), so Ctrl+C, <kbd>x</kbd> or quitting stops all of it and removes what it started.
- **Photos and videos lose their location** (photos the rest of their metadata too) unless you keep it with <kbd>m</kbd> or `--keep-metadata`.
- **LibreOffice runs on its own.** remold gives it a private settings folder, so it never disturbs a LibreOffice you have open, and removes it when it's done.
- **Nothing leaves your machine**, and remold installs nothing unless you press <kbd>i</kbd> and say yes to the exact command.

## Settings

<kbd>,</kbd> opens them, and they're kept in `~/.config/remold/settings.toml`: where results go, how many files convert at once (video, PDFs and documents always go one at a time), the bell when a long batch is done, and whether hidden files are listed. `REMOLD_CONFIG_DIR` moves the folder.

| Variable | Does |
|---|---|
| `REMOLD_NO_MOUSE=1` | leaves the mouse to the terminal |
| `REMOLD_NO_QUERY=1` | doesn't ask the terminal for its background colour (the selected row is then unfilled) |
| `REMOLD_NO_SETUP=1` | never shows the first-run setup (`remold --setup` shows it again) |
| `REMOLD_LOG=1` | prints the engine's output when a file fails on the command line |
| `NO_COLOR=1` | no colours |

## Good to know

- Estimates in the plan (`~7.7 MB`) are rough guides for picking a preset; the sizes after are real. Documents have no estimate.
- Documents are laid out by LibreOffice, so a Word file comes out as LibreOffice prints it: close to Word, not always identical. A document's pictures don't come along to plain text or Markdown.
- HDR video from phones stays HDR in HEVC and AV1, and is tone-mapped to ordinary colours for everything else. That needs an ffmpeg with the zscale filter; without it, the colours look a little flat.
- CSV and TSV files can use commas, semicolons, tabs or `|`, in UTF-8, UTF-16 or Windows' own encoding. Codes that start with a zero, and numbers too long for Excel, are kept as text.
- On Windows, use Windows Terminal for the mouse and full colours.
- Colours come from your terminal theme, so remold matches it, light or dark. The one colour it picks itself is the selected row's, a shade just off your background.

## Roadmap

- Image previews in the plan, a watched folder, a presets screen.
- Combine PDFs and images into one PDF, OCR for scanned PDFs, subtitles.
- Your own converters in TOML, and running on a machine you pick from [drawer](https://github.com/nvrma/drawer).

Ideas and bugs are welcome in [issues](https://github.com/nvrma/remold/issues); see [CONTRIBUTING.md](CONTRIBUTING.md) to build and test it.

## More terminal tools

remold is one of three small, fast terminal apps that work the same way: one screen, mouse and keyboard, your terminal's own colours, on Linux, macOS and Windows.

| | |
|---|---|
| **[drawer](https://github.com/nvrma/drawer)** | Your SSH machines, a live shell and their files on one screen. |
| **[rounds](https://github.com/nvrma/rounds)** | What needs you across all your machines, with the fix one key away. |
| **remold** | Convert and shrink any file, without touching the original. |

## License

MIT. remold runs ffmpeg, vips, ImageMagick, Ghostscript, LibreOffice and pandoc as separate programs and doesn't include or link any of them; each keeps its own license.
