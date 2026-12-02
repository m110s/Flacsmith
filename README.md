<p align="center">
  <img src="Flacsmith.svg" width="128" alt="Flacsmith icon">
</p>

<h1 align="center">Flacsmith</h1>

<p align="center">Convert and tag music albums on the GNOME desktop — Rust, GTK4 and libadwaita.</p>

Flacsmith tidies up an album in one place: convert Hi-Res FLAC and other formats to CD-quality FLAC,
Opus or MP3, fix the tags by hand, from the file names or from MusicBrainz, add the cover and rename the files.

## Features

- **The album is the document** — open a folder and see the cover, the album details and the track list;
  edit titles right in the list. Every change waits for **Save** (Ctrl+S) or **Revert**.
- **Conversion** — Hi-Res FLAC to CD quality (16-bit / 44.1 kHz), Opus or MP3, in parallel.
  The originals are moved to `Original/` and deleted only when you ask.
  WAV, AIFF, APE, WavPack and Hi-Res FLAC are converted before tagging.
- **CUE images** — a whole album in one file (FLAC, WavPack, APE, WAV) is split into tracks;
  CUE sheets in Windows-1250 / 1251 / 1252 and UTF-16 are read correctly; two CUE images become CD1 / CD2.
- **Tags** — *Edit Album*, *Tags from Filenames* and *MusicBrainz* lookup with a preview
  (multi-disc releases are matched by disc and track number); cover art by drag and drop.
- **Rename Files** with a preview.
- **Files sidebar** with bookmarks, and track playback right in the list.

## Install (Flatpak)

The easiest way: a Flatpak bundle from the [Releases](https://github.com/m110s/Flacsmith/releases) page.
It includes ffmpeg (with LAME and Opus); the GNOME 51 runtime comes from [Flathub](https://flathub.org).

1. Flatpak with the Flathub repository — already there on most distributions; if not, see
   [flathub.org/setup](https://flathub.org/setup) or add Flathub with:
   `flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo`
2. Download `flacsmith.flatpak` from the [latest release](https://github.com/m110s/Flacsmith/releases/latest).
3. Install it (the GNOME runtime is downloaded from Flathub the first time, a few hundred MB):
   `flatpak install --user flacsmith.flatpak`
4. Start *Flacsmith* from the app menu, or with `flatpak run org.flacsmith.Flacsmith`.

A newer version is installed the same way, over the old one. Remove: `flatpak uninstall --user org.flacsmith.Flacsmith`

Settings are kept in `~/.var/app/org.flacsmith.Flacsmith/`.

## Building from source

Requirements: GTK 4.22+, libadwaita 1.9+, Rust, and `ffmpeg` with libmp3lame and libopus.

On Arch Linux:

```
sudo pacman -S --needed rust gtk4 libadwaita ffmpeg
```

Run without installing: `cargo run --release` · tests: `cargo test`

Install for the current user into `~/.local`: `./install-user.sh` (remove: `./uninstall-user.sh`)

Install system-wide into `/usr/local`: `./install-native.sh` (remove: `./uninstall-native.sh`)

## Status

A personal project, **vibe-coded with [Claude](https://claude.ai)**.

Developed and tested on Arch Linux. It works for the author's everyday use; expect rough edges elsewhere.

## License

GPL-3.0-or-later — see [LICENSE](LICENSE).
