![Animated Wallpaper](sources/excalibur.png)

# Animated Wallpaper

<p align="center">
  <b>English</b> · <a href="README.es.md">Español</a> · <a href="README.pt.md">Português</a>
</p>

Animated wallpaper for Windows with **MP4, WebM and GIF** support, written in **Rust**. No Electron,
no WebView, no external players: it uses **Media Foundation** (the codecs Windows already ships
with) and draws the animation on the `WorkerW`, that is, *behind the desktop icons*.

- **~1 MB installer** and a single ~275 KB `.exe`.
- **Low RAM**: 20 MB with GIF, ~49 MB with 720p video, ~70 MB with 1080p (the previous Python +
  mpv version used 150–170 MB).
- **A single entry** in the context menu (Shift + right click) for `.mp4`, `.webm` and `.gif`.
- Custom, replaceable icon.
- Optional start with Windows: the wallpaper is restored on startup.

## Install

1. Download `AnimatedWallpaper-Setup-x.y.z.exe` from [Releases](../../releases).
2. Run it (no administrator permissions required, installs to `%LOCALAPPDATA%\Programs\AnimatedWallpaper`).
3. Shift + right click on a video or GIF → **Set as animated wallpaper**.

To remove it, run `AnimatedWallpaper.exe --stop` (stops the animation and forgets the wallpaper).

## Usage

```
AnimatedWallpaper.exe "C:\path\video.mp4"   # applies that wallpaper
AnimatedWallpaper.exe                       # restores the last saved wallpaper
AnimatedWallpaper.exe --stop                # stops and forgets the wallpaper
AnimatedWallpaper.exe --register            # re-registers the context menu entry
AnimatedWallpaper.exe --unregister          # removes the menu entry and autostart
```

Configuration and log: `%APPDATA%\AnimatedWallpaper\config.json` and `log.txt`.

## Changing the icon

Replace `assets\icon.ico` (or regenerate the `.ico` from your logo with `tools\build-icon.ps1`) and
reinstall, or run `AnimatedWallpaper.exe --register`. The context menu points directly to that
file, so there is no need to recompile.

## Memory usage

Measured with the installed executable on a 1080p screen:

| Content | RAM (Working Set) | FPS |
| --- | --- | --- |
| GIF | 20.6 MB | 15 |
| MP4 720p | 48.8 MB | 27 |
| MP4 1080p | 70 MB | 24 |
| WebM 1080p | 59 MB | 25 |
| MP4 4K60 | ~253 MB | 27 |

Videos above 1440p automatically use hardware decoding (GPU scaling that keeps the frame rate, at
the cost of more RAM). For machines with very little memory, 720p content or GIFs are recommended.

## Build

Requirements:

- [Rust](https://rustup.rs/) (MSVC toolchain)
- [Inno Setup 6/7](https://jrsoftware.org/isinfo.php) (only for the installer)

```powershell
.\build.ps1
```

Produces `target\release\AnimatedWallpaper.exe` and `dist\AnimatedWallpaper-Setup-<version>.exe`.

## Project structure

```
src\main.rs    CLI, playback loop and frame pacing
src\win.rs     WorkerW, child window and GDI canvas (DIB/BitBlt)
src\media.rs   decoders (Media Foundation + GIF) and NV12 -> BGRA conversion
src\config.rs  config.json and log in %APPDATA%
src\reg.rs     single context menu entry and start with Windows
assets\         icon.ico
installer.iss   Inno Setup script
build.ps1       builds exe + installer
tools\          build-icon.ps1 (regenerates the .ico from the logo)
sources\        original logos
```

## License

[MIT](LICENSE.md) © 2026 Metal