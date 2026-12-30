# Flacsmith for Windows

The same app as the GTK/libadwaita version, with a [GPUI Kit](https://gpui-kit.com) UI.
All the logic (CUE sheets and encodings, conversion, tags, MusicBrainz, file names, the
album model) comes from `../crates/flacsmith-core`, which the Linux version also uses.

## Install

GitHub Actions builds the app on every push to `windows-gui` (Actions › Windows build ›
Artifacts); releases have the same files:

- `Flacsmith-<version>-setup` — installer. It installs for the current user without
  administrator rights (or for all users), adds a Start menu entry and an uninstaller,
  and can add Flacsmith to "Open with" for audio files and CUE sheets and "Open with
  Flacsmith" to the context menu of folders.
- `Flacsmith-<version>-portable` — the same files as a folder; run `flacsmith.exe` from it.

Both include FFmpeg (with LAME and Opus) in `bin\`, with its license in `licenses\`.
Nothing else needs to be installed. Settings are kept in `%APPDATA%\flacsmith` and stay
after uninstalling.

## Build

Requirements: Rust (MSVC toolchain) and Visual Studio Build Tools with the C++ workload
and the Windows SDK. The app looks for FFmpeg in `bin\` next to `flacsmith.exe`, then
next to it, then in `Program Files\ffmpeg\bin`, the `winget install Gyan.FFmpeg` folder
and `PATH`.

```powershell
cd windows
cargo run                 # debug, with a console for the log
cargo build --release     # target\release\flacsmith.exe, no console
```

The installer: put `flacsmith.exe`, `bin\` and `licenses\` in one folder and run
[Inno Setup 6](https://jrsoftware.org/isinfo.php)
(`iscc /DAppVersion=0.1.4 /DStageDir=<folder> windows\installer\flacsmith.iss`),
or see `.github/workflows/windows.yml`. The exe is linked with the static C runtime
(`.cargo/config.toml`) and carries the icon and version info (`build.rs`).

This folder is its own Cargo workspace with its own `Cargo.lock`, so the GPUI
stack stays out of the Linux and Flatpak build.

Pass albums or files on the command line (`flacsmith.exe "D:\Music\Album"`), drop them
on the window or open them from the file browser on the left (double-click a folder to
open it, Ctrl+double-click to load it as an album). A second start passes its files to
the running window.

For testing: `FLACSMITH_THEME=dark|light` overrides the theme.

## Status

- [x] File browser and bookmarks (double-click / Enter runs: folder → open, song or CUE →
      add, picture → cover; Ctrl+double-click / Ctrl+Enter loads a folder as an album)
- [x] Album card with the cover (click or drop a picture), action bar, album switcher for
      more albums in the list
- [x] Track list: inline title editing, Disc headers, remove, play / pause / seek
- [x] Locked tagging until conversion (WAV, AIFF, APE, WavPack, CUE images, Hi-Res FLAC)
- [x] Convert… (FLAC 16/44.1, Opus, MP3), originals in `Original/`, Delete Original Files…
- [x] Edit Album…, Tags from Filenames…, MusicBrainz… (by album / disc, release preview),
      Rename Files…; all tag changes stay pending until Save
- [x] Settings (a page of the window with navigation and search), Keyboard Shortcuts, About
- [ ] Search in the file browser (as on Linux)
