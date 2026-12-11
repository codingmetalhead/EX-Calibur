![EX-Calibur](sources/excalibur.png)

<p align="center">
  <b>English</b> · <a href="README.es.md">Español</a> · <a href="README.pt.md">Português</a>
</p>

**EX-Calibur** is a lightweight desktop companion for Windows, written in **Rust**: an animated
wallpaper, a customizable taskbar and a fast launcher in a single small app. No Electron, no
WebView, no external players. It uses native Windows APIs only (Media Foundation for video, plain
Win32 for the interface).

- **Tiny**: ~1 MB installer and a single `.exe`.
- **Low RAM**: 20 MB with a GIF wallpaper, ~49 MB with 720p video.
- **No administrator rights** needed.
- **Runs from the system tray** and can start with Windows.

## Features

### Animated wallpaper

Use an **MP4, WebM or GIF** as your wallpaper. The animation is drawn *behind the desktop icons*,
so your desktop keeps working as usual.

- Shift + right click on a video or GIF → **Set as animated wallpaper**.
- The wallpaper is restored automatically when Windows starts.
- Videos above 1440p use hardware decoding to keep the frame rate smooth.

### Taskbar

A clean, modern bar that replaces the usual way of switching between windows.

- Start/menu buttons and the icons of your **open windows**, with the focused one highlighted.
- **Apps button**: opens a grid with every open window, right next to the button. Click one to
  jump to it.
- **Process button (⌄)**: opens the process list so you can close apps that are stuck or you no
  longer need.
- **Clock** right beside it, always visible.
- Fully **themeable**: colors, sizes, spacing, rounded corners and bar position, either
  attached to an edge of the screen or floating.

### Launcher

A search box to open anything quickly.

- Type to find and launch your installed apps.
- Switch to the **process view** to see what is running and close it with one click or the
  `Del` key.
- Closes itself when you click away or press `Esc`.

### Desktop widgets

Small glass widgets that live on your desktop. Click the **+** square to choose a type:

- **Folders**: collect files and shortcuts in a folder widget (drag them in). While they are
  inside, they disappear from the desktop, and they come back when you remove them from the folder
  or close EX-Calibur.
- **Wallpaper settings**: thumbnails of your wallpapers, add or remove them, pick the current one
  and adjust speed, opacity and transition with sliders.
- **Media**: previous / play-pause / next, a seek bar and volume for whatever is playing.
- **Clock**.
- **Performance**: CPU, RAM and GPU bars; expand it for a history graph and the processes that
  use the most resources.

Move them anywhere, resize the folder widgets from their corners, or drop them near a screen edge
to **dock** them into a glass bar that magnifies the widget under the cursor. Positions are saved
and restored on the next start.

### System tray

EX-Calibur lives in the tray. Right click the icon to open **Settings** or to **Exit** the app
completely.

## Install

1. Download `EX-Calibur-Setup-x.y.z.exe` from [Releases](../../releases).
2. Run it. It installs to `%LOCALAPPDATA%\Programs\EX-Calibur` and needs no administrator
   permissions.
3. Launch EX-Calibur and use the tray icon to open **Settings**.

## Close and uninstall

- **Close it completely**: open the hidden icons of the Windows taskbar (the **˄** button next to
  the clock), right click the EX-Calibur icon and choose **Exit**. This closes the whole app and
  gives back any desktop icons that were hidden inside folder widgets.
- **Uninstall**: Windows **Settings → Apps → Installed apps → EX-Calibur → Uninstall**. It also
  removes the context menu entry and the autostart.
- Optional: run `EX-Calibur.exe --stop` first to stop the animation and forget the wallpaper.

## Usage

```
EX-Calibur.exe "C:\path\video.mp4"   # applies that wallpaper
EX-Calibur.exe                       # starts the app / restores the last wallpaper
EX-Calibur.exe --stop                # stops and forgets the wallpaper
EX-Calibur.exe --register            # re-registers the context menu entry
EX-Calibur.exe --unregister          # removes the menu entry and autostart
```

Configuration and log: `%APPDATA%\EX-Calibur\config.json` and `log.txt`.

## Customization

- **Theme and bar**: from **Settings** in the tray menu.
- **Icon**: replace `assets\icon.ico` and run `EX-Calibur.exe --register`. The context menu
  points directly to that file, so nothing needs to be recompiled.

## Performance

Wallpaper memory usage, measured on a 1080p screen:

| Content | RAM (Working Set) | FPS |
| --- | --- | --- |
| GIF | 20.6 MB | 15 |
| MP4 720p | 48.8 MB | 27 |
| MP4 1080p | 70 MB | 24 |
| WebM 1080p | 59 MB | 25 |
| MP4 4K60 | ~253 MB | 27 |

For machines with very little memory, 720p content or GIFs are recommended.

## License

[MIT](LICENSE.md) © 2026 Metal