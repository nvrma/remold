# Security policy

remold runs other programs on your files, so security reports matter here.

## Reporting a problem

Please don't open a public issue for a security problem. Email **n@nakulv.com** instead, with:

- what you found and how to reproduce it;
- the remold version (`remold --version`) and your system;
- what an attacker could do with it.

Once there's a fix, it ships in a new release, with credit to you if you'd like that.

## Supported versions

Only the latest release gets security fixes. To update, run the install command again:

```sh
curl -fsSL https://nakulv.com/remold/install.sh | sh     # macOS, Linux
irm https://nakulv.com/remold/install.ps1 | iex          # Windows (PowerShell)
```

## What remold is designed to guarantee

- Files you give it are only read. remold never writes to, renames or deletes them.
- An output never replaces an existing file: names are taken with a hard link, which fails if the name exists.
- Engines are run directly, never through a shell, with file names passed as single arguments.
- LibreOffice gets a settings folder of its own for each run, so it never uses (or changes) yours, and pandoc runs sandboxed where it can, reading nothing but its input.
- Nothing is uploaded and nothing is installed.

The engines themselves (ffmpeg, vips, ImageMagick, Ghostscript, LibreOffice, pandoc) parse untrusted files; keep them updated. A way around any of the points above is a security problem worth reporting.
