# Contributing to remold

Thanks for helping. Bugs, ideas and pull requests are all welcome.

## Getting going

```sh
git clone https://github.com/nvrma/remold && cd remold
cargo run                 # the screen, in this folder
cargo run -- doctor       # what works on this computer
cargo test                # unit tests, then real conversions with the engines you have
```

The real-conversion tests in `tests/real.rs` make their own small files and skip themselves when an engine isn't installed, so `cargo test` works anywhere. CI installs every engine on Linux and macOS (and ffmpeg on Windows) so they all run there.

Before a pull request: `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test`.

## How it's built

| File | What it does |
|---|---|
| `kind.rs` | what a file is, from its bytes |
| `preset.rs` | targets, presets and recipes (a preset made concrete for one file) |
| `route.rs` | which engine does a conversion, and its exact command; nothing here runs anything, so every command is tested |
| `job.rs` | running conversions: temp files, checks, safe names, stopping |
| `engines.rs`, `info.rs` | finding the engines, what they can do, and reading facts about files |
| `table.rs`, `jpeg.rs`, `frames.rs` | CSV and TSV, a JPEG's metadata, and how many frames an image has, read by remold itself |
| `app.rs`, `ui.rs`, `onboarding.rs` | the screen: state and input, drawing, the first-run setup |
| `cli.rs` | the command line |
| `capture.rs` | the README's and website's screen pictures, drawn by the app itself |

To update the pictures in `docs/screens`: `REMOLD_CAPTURE=$PWD/docs/screens cargo test capture -- --ignored`.

## Releases

A release is a version bump in `Cargo.toml` with a matching section in `CHANGELOG.md`, merged to `main`. Once CI passes, the release workflow tags it, builds Linux, macOS and Windows binaries, attaches them with their checksums, and only then publishes the release, with the changelog section as its notes. Nothing releases until the version changes.
