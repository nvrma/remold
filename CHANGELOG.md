# Changelog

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
