#![windows_subsystem = "windows"]

mod config;
mod mediactl;
mod reg;
mod theme;
mod ui;
mod widgets;
mod taskbar;
mod apps_panel;
mod group_list;
mod launcher;
mod win;
mod tray;
mod trashcan;
mod settings;
mod wallpaper;
mod monitors;
mod updater;

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use std::os::windows::io::AsRawHandle;
use windows::core::Owned;
use windows::Win32::Foundation::{
    GetLastError, SetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE,
};
use windows::Win32::System::JobObjects::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.first().map(|s| s.as_str()) {
        // Estos comandos hablan con la instancia en ejecucion: no toman el mutex.
        Some("--stop") => stop(),
        Some("--register") => register(),
        Some("--unregister") => reg::unregister(),
        Some("--add-widget") => {
            if let Some(kind) = args.get(1) {
                widgets::request_add(kind);
            }
        }
        // Reproducir un video nuevo: set() detiene la instancia anterior y
        // luego toma el mutex.
        Some(path) if !path.starts_with("--") => set(Path::new(path)),
        // Arranque normal (o `--startup`, lanzado por Windows al iniciar sesion):
        // solo una instancia. Siempre queda viva, haya o no un video guardado:
        // barra, widgets, lanzador y bandeja funcionan sin wallpaper.
        _ => {
            let Some(_instance) = (unsafe { single_instance(Duration::ZERO) }) else {
                return;
            };
            // Al iniciar sesion el escritorio puede tardar en estar listo.
            if args.first().map(|s| s.as_str()) == Some(reg::STARTUP_ARG) {
                wait_for_shell(Duration::from_secs(60));
            }
            reg::fix_old_widget_menu();
            let saved = config::read().filter(|p| p.exists());
            play(saved.as_deref());
        }
    }
}

/// Espera (hasta `max`) a que el shell de Windows (Progman / WorkerW) exista.
fn wait_for_shell(max: Duration) {
    let t = Instant::now();
    while t.elapsed() < max {
        if unsafe { win::find_workerw() }.is_some() {
            // margen para que el explorador termine de pintar el escritorio
            std::thread::sleep(Duration::from_secs(2));
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    config::log("el escritorio no estuvo listo a tiempo (sigo igualmente)");
}

/// Crea el mutex global; None si ya hay otra instancia corriendo.
/// `wait`: tiempo maximo reintentando (por si la instancia anterior se esta cerrando).
unsafe fn single_instance(wait: Duration) -> Option<HANDLE> {
    use windows::Win32::System::Threading::CreateMutexW;
    let name = windows::core::w!("EX-Calibur-SingleInstance");
    let t = Instant::now();
    loop {
        let _ = SetLastError(ERROR_SUCCESS);
        match CreateMutexW(None, true, name) {
            Ok(h) => {
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    return Some(h);
                }
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
            Err(_) => return Some(HANDLE::default()),
        }
        if t.elapsed() >= wait {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn mpv_path() -> PathBuf {    std::env::current_exe()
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
    // la instancia anterior puede tardar un instante en soltar el mutex
    let Some(_instance) = (unsafe { single_instance(Duration::from_secs(3)) }) else {
        config::log("no pude tomar la instancia unica");
        return;
    };
    reg::fix_old_widget_menu();
    config::write(path);
    play(Some(path));
}

/// Mete el proceso hijo en un Job que Windows destruye al cerrarse el ultimo
/// handle, es decir, cuando este proceso termina. Solo mpv: los programas que se
/// abren desde las carpetas no deben cerrarse con la app.
unsafe fn kill_with_us(child: &Child) -> Option<Owned<HANDLE>> {
    let job = Owned::new(CreateJobObjectW(None, None).ok()?);
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    SetInformationJobObject(
        *job,
        JobObjectExtendedLimitInformation,
        &info as *const _ as *const _,
        std::mem::size_of_val(&info) as u32,
    )
    .ok()?;
    AssignProcessToJobObject(*job, HANDLE(child.as_raw_handle() as _)).ok()?;
    Some(job)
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
    "--input-ipc-server=\\\\.\\pipe\\excalibur-mpv", // ajustes en vivo (velocidad, brillo, carrusel)
];

fn play(path: Option<&Path>) {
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

    // Sin mpv.exe la app debe seguir viva (widgets y barra); solo se queda sin video.
    let mpv = mpv_path();
    let wid = parent.0 as usize;
    let mut child: Option<Child> = None;
    let mut _job: Option<Owned<HANDLE>> = None;
    if let Some(path) = path.filter(|_| mpv.exists()) {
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

        match cmd.spawn() {
            Ok(c) => {
                // si este proceso muere (incluso desde el Administrador de tareas), mpv tambien
                _job = unsafe { kill_with_us(&c) };
                config::log("mpv lanzado");
                child = Some(c);
            }
            Err(e) => config::log(&format!("no pude lanzar mpv: {e}")),
        }
    } else if path.is_none() {
        config::log("sin wallpaper guardado (sigo con barra y widgets)");
    } else {
        config::log(&format!(
            "falta mpv.exe en {} (sigo sin video)",
            mpv.display()
        ));
    }
    wallpaper::start(); // aplica velocidad / brillo y arranca el carrusel
    theme::init(); // antes de los widgets: se dibujan ya con tus colores
    widgets::init(); // restaura las carpetas guardadas
    unsafe { tray::init(control) };
    updater::start_background(); // avisa si hay una version nueva en GitHub
    unsafe { launcher::init(control) }; // atajo global del lanzador
    theme::apply_general(); // papelera / hover segun el tema
    unsafe { taskbar::apply() };

    // Supervisor: mantiene viva la ventana de control y cierra mpv al salir.
    unsafe {
        while win::pump() {
            std::thread::sleep(Duration::from_millis(50));
            if win::our_window().is_none() || !win::is_window(control) {
                break;
            }
        }
    }
    widgets::shutdown(); // restaura los originales antes de cerrar
    unsafe { taskbar::restore() }; // devuelve la barra de tareas nativa
    trashcan::restore(); // <-- devuelve el estado original
    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
        config::log("mpv cerrado");
    }
}