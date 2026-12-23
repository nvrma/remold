mod app;
#[cfg(test)]
mod capture;
mod cli;
mod engines;
mod files;
mod frames;
mod info;
mod job;
mod jpeg;
mod kind;
mod onboarding;
mod preset;
mod route;
mod settings;
mod table;
mod theme;
mod ui;

use std::io::IsTerminal;

const HELP: &str = "\
remold — convert and shrink files without leaving the terminal

USAGE:
    remold                        open in this folder
    remold <files or folders>     open with these files, ready to convert
    remold <files> --to webp      convert without the screen
    remold <files> --preset <id>  convert with a preset
    remold doctor                 what works on this computer, and how to add the rest
    remold doctor --install       install what's missing, after asking
    remold presets                list the presets (--init writes an example of your own)
    remold --setup                show the first-run setup again
    remold --version | --help

OPTIONS (with files):
    -t, --to <format>      webp jpg png avif ico pdf · mp4 hevc av1 webm gif · mp3 m4a opus flac wav
                           docx odt rtf txt md html epub · xlsx ods csv csv-sheets json · pptx odp
    -p, --preset <id>      web-image, phone-video, doc-pdf, json-rows, fit-25mb, … (see remold presets)
    -s, --max-size <size>  make each file fit under a size: 25MB, 800KB
    -q, --quality <0-100>  quality instead of the preset's
        --max-px <n>       images: longest side; video: lines (1080 = 1080p)
    -o, --out <folder>     put the results here, not next to the originals
    -j, --jobs <n>         how many to convert at once
    -r, --recursive        go into folders inside folders
    -n, --dry-run          show what would be made, make nothing
        --keep-metadata    keep EXIF in photos, location in photos and videos
        --json             print the results as JSON

remold never changes or deletes an original. Each result is written to a
hidden temp file, checked (it opens, it's as long or has as many pages as
the original), and only then given a name nothing else has: photo.webp,
then photo-1.webp. A compressed file that comes out bigger is thrown away.
Ctrl+C stops the engines and removes what they started.

PDF pages, slides and sheets become a folder (scan-pages/, deck-slides/,
budget-sheets/). A smaller file in the same format gets -min: scan-min.pdf.

remold runs ffmpeg, vips or ImageMagick, Ghostscript, LibreOffice and pandoc,
which you install yourself; `remold doctor` gives the one line for your system.

ENVIRONMENT:
    REMOLD_CONFIG_DIR=<dir>   settings and presets (default ~/.config/remold,
                              %APPDATA%\\remold on Windows)
    REMOLD_NO_MOUSE=1         leave the mouse to the terminal
    REMOLD_NO_SETUP=1         never show the first-run setup
    REMOLD_LOG=1              print the engines' output when a file fails
    NO_COLOR=1                no colours
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-h" | "--help" | "help") => {
            print!("{HELP}");
            return;
        }
        Some("-V" | "--version") => {
            println!("remold {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("doctor") => {
            std::process::exit(cli::doctor(args.iter().any(|a| a == "--json"), args.iter().any(|a| a == "--install")))
        }
        Some("presets") => std::process::exit(cli::presets(args.iter().any(|a| a == "--init"))),
        _ => {}
    }
    let a = match cli::parse(&args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("remold: {e}\n\nSee `remold --help`.");
            std::process::exit(2);
        }
    };
    let script = a.wants_conversion() || a.dry_run || a.json;
    if script || !std::io::stdout().is_terminal() {
        if !script {
            eprintln!("remold: say what to make with --to or --preset (see `remold --help`)");
            std::process::exit(2);
        }
        if a.files.is_empty() {
            eprintln!("remold: name the files to convert");
            std::process::exit(2);
        }
        let code = cli::run(a);
        engines::cleanup();
        std::process::exit(code);
    }
    let result = tui(a);
    engines::cleanup();
    if let Err(e) = result {
        eprintln!("remold: {e}");
        std::process::exit(1);
    }
}

fn tui(a: cli::Args) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()?;
    let (dirs, files): (Vec<_>, Vec<_>) = a.files.iter().map(|f| cli::absolute(f)).partition(|p| p.is_dir());
    let dir = dirs.first().cloned().unwrap_or(cwd);
    let settings = settings::Settings::load();
    let out = match &a.out {
        Some(d) => settings::Out::Dir(cli::absolute(d)),
        None => settings.out.clone(),
    };
    let mut app = app::App::new(&dir, engines::Engines::detect(), settings, out);
    if !files.is_empty() {
        let missing: Vec<_> = files.iter().filter(|f| !f.exists()).collect();
        if let Some(m) = missing.first() {
            anyhow::bail!("no such file: {}", m.display());
        }
        app.add_files(&files);
        if !app.items.is_empty() {
            app.screen = app::Screen::Plan;
        }
    }
    if a.setup || settings::first_run() {
        app.setup = Some(onboarding::Setup::new(&app.out));
    }
    // ratatui::init sets a panic hook that restores the screen; this one
    // also gives the mouse back first.
    let mut terminal = ratatui::init();
    theme::detect();
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        app::mouse_off();
        hook(info);
    }));
    app::mouse_on();
    app::push_title();
    let result = app::run(&mut terminal, app);
    app::pop_title();
    app::mouse_off();
    let _ = ratatui::try_restore();
    // Terminal's own clean-up prints when it can't, which aborts if the window
    // is gone: put the cursor back here, and leave the rest.
    let _ = terminal.show_cursor();
    std::mem::forget(terminal);
    result
}
