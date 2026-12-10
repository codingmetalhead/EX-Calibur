#![windows_subsystem = "windows"]

mod config;
mod reg;
mod win;

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.first().map(|s| s.as_str()) {
        Some("--stop") => stop(),
        Some("--register") => register(),
        Some("--unregister") => reg::unregister(),
        Some(path) if !path.starts_with("--") => set(Path::new(path)),
        _ => {
            if let Some(p) = config::read() {
                if p.exists() {
                    play(&p);
                }
            }
        }
    }
}

fn mpv_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.join("mpv.exe")))
        .unwrap_or_else(|| PathBuf::from("mpv.exe"))
}

fn register() {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut icon = exe.parent().unwrap_or(Path::new(".")).join("icon.ico");
    if !icon.exists() {
        icon = exe.clone();
    }
    reg::register(&exe, &icon);
    config::log(&format!("registradas entradas para {}", exe.display()));
}

fn stop() {
    unsafe {
        if let Some(hwnd) = win::our_window() {
            win::close_window(hwnd);
            let t = Instant::now();
            while win::our_window().is_some() && t.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    config::remove();
    config::log("wallpaper detenido");
}

fn set(path: &Path) {
    if !path.exists() {
        config::log(&format!("no existe: {}", path.display()));
        return;
    }
    if unsafe { win::our_window().is_some() } {
        stop();
    }
    config::write(path);
    play(path);
}

/// Mismos flags que la version Python que funcionaba.
const MPV_FLAGS: &[&str] = &[
    "--loop-file=inf",
    "--no-audio",
    "--mute=yes",
    "--panscan=1.0",
    "--profile=fast",
    "--scale=bilinear",
    "--cscale=bilinear",
    "--dscale=bilinear",
    "--framedrop=vo",
    "--video-sync=audio",
    "--ytdl=no",
    "--load-scripts=no",
    "--load-osd-console=no",
    "--load-stats-overlay=no",
    "--sid=no",
    "--sub-auto=no",
    "--osd-level=0",
    "--audio-display=no",
    "--no-osc",
    "--no-osd-bar",
    "--no-input-default-bindings",
    "--input-vo-keyboard=no",
    "--cache=no",
    "--demuxer-max-bytes=2MiB",
    "--demuxer-max-back-bytes=0",
    "--demuxer-readahead-secs=1",
    "--no-terminal",
    "--really-quiet",
    "--no-config",
    "--hwdec=auto-safe",
    "--vd-lavc-threads=2",
    "--no-border",
];

fn play(path: &Path) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
    }

    let parent = match unsafe { win::find_workerw() } {
        Some(p) => p,
        None => {
            config::log("no encontre el escritorio (Progman)");
            return;
        }
    };
    let control = match unsafe { win::create_control_window() } {
        Some(h) => h,
        None => {
            config::log("no pude crear la ventana de control");
            return;
        }
    };

    let mpv = mpv_path();
    if !mpv.exists() {
        config::log(&format!("falta mpv.exe en {}", mpv.display()));
        return;
    }

    let wid = parent.0 as usize;
    config::log(&format!(
        "reproduciendo {} (wid=0x{wid:X})",
        path.display()
    ));

    let mut cmd = Command::new(&mpv);
    cmd.arg(path).arg(format!("--wid={wid}"));
    cmd.args(MPV_FLAGS);
    cmd.arg(format!(
        "--log-file={}",
        config::dir().join("mpv.log").display()
    ));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | DETACHED_PROCESS | BELOW_NORMAL_PRIORITY_CLASS
        cmd.creation_flags(0x0800_0000 | 0x0000_0008 | 0x0000_4000);
    }

    let mut child: Child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            config::log(&format!("no pude lanzar mpv: {e}"));
            return;
        }
    };
    config::log("mpv lanzado");

    // Supervisor: mantiene viva la ventana de control y cierra mpv al salir.
    unsafe {
        while win::pump() {
            std::thread::sleep(Duration::from_millis(50));
            if win::our_window().is_none() || !win::is_window(control) {
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    config::log("mpv cerrado");
}
