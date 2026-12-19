<div align="center">

# remold

**Convert and shrink images, video, audio and PDFs from one terminal screen, without ever touching the originals.**

[![CI](https://github.com/nvrma/remold/actions/workflows/ci.yml/badge.svg)](https://github.com/nvrma/remold/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/nvrma/remold?sort=semver)](https://github.com/nvrma/remold/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Website & docs](https://nakulv.com/remold/) · [Releases](https://github.com/nvrma/remold/releases) · [Changelog](CHANGELOG.md)

</div>

```
 ◆ remold                                                         ① files ── ② plan ── ③ convert
────────────────────────────────────────────────────────────────────────────────────────────────

  5 files · 34 MB                                             results go next to the originals

     FILE                     TYPE       SIZE  →  TARGET       PRESET                  EST.
  ▌◩ IMG_2041.heic            image    768 KB  →  webp         Web image            ~855 KB
   ◩ photo.jpg                image    638 KB  →  webp         Web image            ~855 KB
   ▶ trip.mp4                 video     21 MB  →  mp4 1080p    Phone video          ~7.7 MB
   ▤ scan.pdf                 pdf      6.3 MB  →  pdf          Email PDF           ≤ 6.3 MB
   ♪ talk.wav                 audio    5.3 MB  →  m4a          Smaller audio        ~600 KB

  ──────────────────────────────────────────────────────────────────────────────────────────────
  IMG_2041.heic  4032×3024
  Web image: WebP at quality 80, at most 2560 px on the long side, metadata and location removed
  → ~/trip/IMG_2041.webp  with vips

  enter  start   p  preset   t  format   + -  quality   o  where   x  drop   a  add files
```

Shrinking a video for a chat app, turning iPhone photos into something a website takes, or getting a scanned PDF under a mail limit means remembering flags for five different tools, or uploading private files to a website covered in ads. Self-hosted converters fix the privacy part, but they need Docker and a browser, and they can't run on a server you only reach over SSH.

remold is one screen in your terminal. Pick the files, pick an outcome (*Web image*, *Phone video*, *Fit under 25 MB*), and it runs the right tool for each file, shows the progress, and gives you the before and after sizes. It runs the tools you already trust (ffmpeg, vips or ImageMagick, and Ghostscript) and never changes or deletes an original.

- **Outcomes, not flags.** Presets say what you want: *Web image*, *Phone video*, *Email PDF*, *GIF from clip*, *Podcast audio*, *Fit under 10 MB*. Change the format with `t` and the quality with `+` and `-` when you want to.
- **Safe by default.** Every result is a new file, checked before it's kept. A compressed file that comes out bigger is thrown away.
- **Works over SSH.** No browser, no Docker, no daemon. It runs wherever your files are.
- **A screen and a command line.** `remold IMG_*.heic --to webp` does the same thing from a script, with `--json` if you want it.

## Install

```sh
curl -fsSL https://nakulv.com/remold/install.sh | sh
```

The script downloads the prebuilt binary for your system (Linux or macOS, x86_64 or ARM64), checks its SHA-256 checksum and installs it to `~/.local/bin`, with no `sudo`. Set `REMOLD_INSTALL_DIR` to put it somewhere else. You can [read the script first](install.sh).

<details>
<summary>Other ways to install</summary>

**With Cargo** (Rust 1.88+):

```sh
cargo install --locked --git https://github.com/nvrma/remold
```

**From source:**

```sh
git clone https://github.com/nvrma/remold && cd remold
cargo build --release
./target/release/remold
```

</details>

remold runs these, which you install yourself. `remold doctor` shows what's there and gives the one line that adds what's missing on your system:

| For | Tool | macOS | Debian / Ubuntu |
|---|---|---|---|
| Video, audio, GIFs | ffmpeg (with ffprobe) | `brew install ffmpeg` | `sudo apt install ffmpeg` |
| Images | vips, or ImageMagick | `brew install vips` | `sudo apt install libvips-tools` |
| PDFs | Ghostscript (qpdf helps) | `brew install ghostscript qpdf` | `sudo apt install ghostscript qpdf` |
| A little smaller PNG and JPG | oxipng, jpegoptim (optional) | `brew install oxipng jpegoptim` | `sudo apt install jpegoptim` |

Images work with ffmpeg alone too (JPG, PNG and WebP), so ffmpeg is the one to start with. HEIC photos need vips or an ImageMagick with HEIC, and icons need ImageMagick.

## Using it

Run `remold` in a folder. The first time, a short setup shows what works on this computer and asks where finished files should go: next to the originals, or in a `remolded` folder beside them.

1. **Files:** tick files with `space` (or click them), or `a` for everything in the folder. You can also paste paths or drop files onto the terminal. `enter` goes on.
2. **Plan:** each file gets its kind's usual preset. `p` picks another preset, `t` another format, `+` `-` change the quality, `m` keeps or removes a photo's metadata, and `o` switches where results go. In a picker, `a` uses the choice for every file of that kind. The bottom of the screen says exactly what will be made, where, and with which tool.
3. **Convert:** every file shows its progress, then its size before and after. `x` stops one, `X` stops all. `enter` shows the details, including the engine's own words when something failed. `r` puts what didn't work back in the plan, and `n` starts a new batch.

`remold photo.heic clip.mov` opens straight on the plan with those files. `d` opens Doctor and `?` the keys from anywhere.

### From scripts

```sh
remold IMG_*.heic --to webp                 # a format, at its usual quality
remold ./clips --preset phone-video         # a folder, with a preset
remold scan.pdf --max-size 10MB             # fit under a size, any kind of file
remold talk.wav --preset podcast-audio -o ~/out
remold *.png --to avif --quality 55 --dry-run
remold *.jpg --to webp --json | jq '.[].after'
```

It prints one line per file and exits with 1 if any file failed, or 130 if you pressed Ctrl+C. `remold --help` lists every option.

## Presets

| Preset | For | What it makes |
|---|---|---|
| `web-image` | images | WebP at quality 80, at most 2560 px, no metadata |
| `smaller-image` | images | the same format when it's JPG, PNG or AVIF (WebP otherwise), smaller |
| `phone-video` | video | H.264 MP4 up to 1080p that plays everywhere, starts before it's fully downloaded |
| `archive-video` | video | AV1 at full size and high quality (HEVC when there's no AV1 encoder) |
| `gif` | video | a GIF at 15 fps, 480 px wide, colours picked from the clip |
| `smaller-audio` | audio, video | M4A at 160 kbps |
| `podcast-audio` | audio, video | Opus at 64 kbps mono |
| `email-pdf` | PDFs | images at 150 dpi; lower if it's still over 10 MB |
| `pdf-pages` | PDFs | every page as a PNG, in a folder |
| `fit-10mb`, `fit-25mb` | everything | the best that fits: lower quality first, then a smaller size; video in two passes |

Formats: images to WebP, JPG, PNG, AVIF, ICO or a one-page PDF; video to MP4 (H.264, HEVC or AV1), WebM, GIF, or just the sound; audio to MP3, M4A or Opus; PDFs to a smaller PDF or to PNG or JPG pages.

Your own presets go in `~/.config/remold/presets.toml`. `remold presets --init` writes one with two examples, and `remold presets` lists them all. A preset with the id of a built-in one replaces it, and `extra_args` passes flags straight to the engine when you need one remold doesn't know.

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
- **Nothing is overwritten.** A result gets its own name: `photo.webp`, then `photo-1.webp`. The same format out as in gets `-min` (`scan-min.pdf`), and PDF pages go in a folder (`scan-pages/`).
- **Results are checked before they're kept.** Each one is written to a hidden temp file next to where it goes, then read back: images must open, videos must have their picture and sound and the same length, PDFs the same page count. Only then is it moved into place, so a crash never leaves half a file.
- **No gain, no file.** When you're shrinking and the result isn't smaller, it's thrown away and remold says so.
- **Stopping is clean.** Every engine runs in its own process group, so Ctrl+C, `x` or quitting stops all of it and removes what it started.
- **Photos lose their location** (and the rest of their metadata) unless you keep it with `m` or `--keep-metadata`.
- **Nothing leaves your machine**, and remold never installs anything.

## Settings

`~/.config/remold/settings.toml` keeps where results go (`out = "beside"` or `"folder"`) and how many files convert at once (`jobs`; 0 picks half your cores, at most 4, and video always runs one at a time). `REMOLD_CONFIG_DIR` moves the folder.

| Variable | Does |
|---|---|
| `REMOLD_NO_MOUSE=1` | leaves the mouse to the terminal |
| `REMOLD_NO_SETUP=1` | never shows the first-run setup (`remold --setup` shows it again) |
| `REMOLD_LOG=1` | prints the engine's output when a file fails on the command line |
| `NO_COLOR=1` | no colours |

## Good to know

- remold runs on Linux and macOS. Windows isn't supported yet.
- Estimates in the plan (`~7.7 MB`) are rough guides for picking a preset; the sizes after are real.
- HDR video from phones becomes ordinary (SDR) video and can look a little flat; tone mapping is on the list.
- ImageMagick isn't used for PDFs, so its security policy on many Linux systems doesn't get in the way.

## Roadmap

- **0.2:** image previews, watch a folder, a presets screen, size limits for GIFs, HDR tone mapping.
- **0.3:** documents through pandoc and LibreOffice (DOCX, Markdown, HTML, ODT to PDF), and data files (CSV, JSON, XLSX).
- **Later:** OCR for scanned PDFs, subtitles, ebooks, your own converters in TOML, running on a machine you pick from [drawer](https://github.com/nvrma/drawer), Windows.

remold fits with [drawer](https://github.com/nvrma/drawer), which gets you onto a machine, and [rounds](https://github.com/nvrma/rounds), which shows what needs you there.

## License

MIT. remold runs ffmpeg, vips, ImageMagick and Ghostscript as separate programs and doesn't include or link any of them; each keeps its own license.
