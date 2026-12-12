//! Actualizaciones desde GitHub Releases.
//!
//! Flujo: consulta la API de releases del repo, compara con la version del
//! exe (`CARGO_PKG_VERSION`) y, si hay una mas nueva, avisa desde la bandeja y
//! en Ajustes > General. Al pulsar "Actualizar ahora" descarga el instalador
//! (`EX-Calibur-Setup-X.Y.Z.exe`) a %TEMP%, lo verifica (tamano y SHA-256 si
//! GitHub lo publica), lo lanza en modo silencioso sobre la instalacion
//! existente y cierra la app; el instalador la vuelve a abrir al terminar.
//!
//! No usa dependencias nuevas: las peticiones las hace `curl.exe`, que viene
//! con Windows 10 (1803+) y 11.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Repositorio de GitHub (dueño/nombre) donde se publican las releases.
pub const REPO: &str = "codingmetalhead/EX-Calibur";
/// Version del exe en ejecucion (viene de Cargo.toml).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;
/// Cada cuanto vuelve a mirar mientras la app sigue abierta.
const CHECK_EVERY: Duration = Duration::from_secs(12 * 3600);

#[derive(Clone)]
pub struct Release {
    /// Sin la "v" inicial (p. ej. `2.1.0` o `2.1.0-pre-alpha`).
    pub version: String,
    /// URL de descarga del instalador (siempre dentro de este repo).
    pub url: String,
    pub size: u64,
    pub sha256: Option<String>,
}

#[derive(Clone)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading,
    Installing,
    Error(String),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);
static PROGRESS: AtomicU8 = AtomicU8::new(0);
/// Ultima version de la que ya se aviso con un globo (no repetir cada 12 h).
static LAST_NOTIFIED: Mutex<String> = Mutex::new(String::new());

pub fn state() -> State {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Porcentaje de descarga (0-100).
pub fn progress() -> u8 {
    PROGRESS.load(Ordering::Relaxed)
}

fn set(s: State) {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = s;
    crate::settings::refresh();
}

/// "v2.1.0-pre-alpha" -> (2, 1, 0). El sufijo se ignora.
fn parse(v: &str) -> Option<(u32, u32, u32)> {
    let core = v.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u32>().ok());
    let major = it.next()??;
    let minor = it.next().flatten().unwrap_or(0);
    let patch = it.next().flatten().unwrap_or(0);
    Some((major, minor, patch))
}

fn system_exe(name: &str) -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(root).join("System32").join(name)
}

fn curl() -> Command {
    let mut c = Command::new(system_exe("curl.exe"));
    c.args([
        "-fsSL",
        "--connect-timeout",
        "15",
        "-A",
        "EX-Calibur-Updater",
        "-H",
        "Accept: application/vnd.github+json",
    ]);
    c.stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
    c
}

/// Mejor release publicada (incluye pre-releases) con instalador adjunto, si
/// es mas nueva que la instalada.
fn fetch_latest() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=10");
    let out = curl()
        .args(["--max-time", "30"])
        .arg(&url)
        .output()
        .map_err(|e| format!("no pude ejecutar curl: {e}"))?;
    if !out.status.success() {
        return Err("sin conexión o GitHub no responde".to_string());
    }
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("respuesta inválida: {e}"))?;
    let list = json.as_array().ok_or("respuesta inesperada de GitHub")?;

    let prefix = format!("https://github.com/{REPO}/releases/download/");
    let mut best: Option<((u32, u32, u32), Release)> = None;
    for r in list {
        if r["draft"].as_bool() == Some(true) {
            continue;
        }
        let tag = r["tag_name"].as_str().unwrap_or("");
        let Some(ver) = parse(tag) else { continue };
        let Some(asset) = r["assets"].as_array().and_then(|a| {
            a.iter().find(|x| {
                let n = x["name"].as_str().unwrap_or("");
                n.starts_with("EX-Calibur-Setup") && n.ends_with(".exe")
            })
        }) else {
            continue;
        };
        let url = asset["browser_download_url"].as_str().unwrap_or("");
        // Solo se descarga de este repo, nunca de una URL arbitraria.
        if !url.starts_with(&prefix) {
            continue;
        }
        let rel = Release {
            version: tag.trim_start_matches(['v', 'V']).to_string(),
            url: url.to_string(),
            size: asset["size"].as_u64().unwrap_or(0),
            sha256: asset["digest"]
                .as_str()
                .and_then(|d| d.strip_prefix("sha256:"))
                .map(|s| s.to_lowercase()),
        };
        if best.as_ref().map_or(true, |(b, _)| ver > *b) {
            best = Some((ver, rel));
        }
    }

    let current = parse(VERSION).unwrap_or((0, 0, 0));
    Ok(best.filter(|(v, _)| *v > current).map(|(_, r)| r))
}

/// Busca una version nueva en segundo plano. `manual`: lo pidio el usuario
/// (no hace falta globo, ya esta mirando Ajustes).
pub fn check(manual: bool) {
    {
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(
            *g,
            State::Checking | State::Downloading | State::Installing
        ) {
            return;
        }
        *g = State::Checking;
    }
    crate::settings::refresh();
    std::thread::spawn(move || match fetch_latest() {
        Ok(Some(rel)) => {
            let v = rel.version.clone();
            crate::config::log(&format!("actualizacion disponible: {v}"));
            set(State::Available(rel));
            let first = {
                let mut last = LAST_NOTIFIED.lock().unwrap_or_else(|e| e.into_inner());
                let is_new = *last != v;
                *last = v;
                is_new
            };
            if first && !manual {
                crate::tray::notify_update();
            }
        }
        Ok(None) => set(State::UpToDate),
        Err(e) => {
            crate::config::log(&format!("buscar actualizacion: {e}"));
            set(State::Error(e));
        }
    });
}

/// Descarga e instala la version disponible. La app se cierra y el
/// instalador la reabre.
pub fn install() {
    let State::Available(rel) = state() else {
        return;
    };
    PROGRESS.store(0, Ordering::Relaxed);
    set(State::Downloading);
    std::thread::spawn(move || {
        if let Err(e) = download_and_launch(&rel) {
            crate::config::log(&format!("actualizar: {e}"));
            set(State::Error(e));
        }
    });
}

fn download_and_launch(rel: &Release) -> Result<(), String> {
    let dest = std::env::temp_dir().join(format!("EX-Calibur-Setup-{}.exe", rel.version));
    let _ = std::fs::remove_file(&dest);

    let mut child = curl()
        .args(["--max-time", "1800", "-o"])
        .arg(&dest)
        .arg(&rel.url)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("no pude ejecutar curl: {e}"))?;

    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if rel.size > 0 {
                    let got = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
                    let pct = ((got * 100) / rel.size).min(99) as u8;
                    if PROGRESS.swap(pct, Ordering::Relaxed) != pct {
                        crate::settings::refresh();
                    }
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            Err(e) => return Err(format!("descarga: {e}")),
        }
    };
    if !status.success() {
        let _ = std::fs::remove_file(&dest);
        return Err("la descarga falló".to_string());
    }

    let len = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
    if len == 0 || (rel.size > 0 && len != rel.size) {
        let _ = std::fs::remove_file(&dest);
        return Err("el archivo descargado está incompleto".to_string());
    }
    if let Some(expected) = &rel.sha256 {
        let got = sha256_file(&dest)?;
        if got != *expected {
            let _ = std::fs::remove_file(&dest);
            return Err("la huella SHA-256 no coincide, descarga descartada".to_string());
        }
    }

    set(State::Installing);
    // Conserva la eleccion actual de "iniciar con Windows".
    let tasks = if crate::reg::autostart_enabled() {
        "/MERGETASKS=autostart"
    } else {
        "/MERGETASKS=!autostart"
    };
    Command::new(&dest)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", tasks])
        .stdin(Stdio::null())
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map_err(|e| format!("no pude lanzar el instalador: {e}"))?;

    // Cierre ordenado: restaura barra de tareas, papelera y widgets.
    // El instalador reabre EX-Calibur al terminar.
    unsafe {
        if let Some(h) = crate::win::our_window() {
            crate::win::close_window(h);
        }
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let out = Command::new(system_exe("certutil.exe"))
        .arg("-hashfile")
        .arg(path)
        .arg("SHA256")
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("no pude verificar la descarga: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.replace(' ', "").to_lowercase())
        .find(|l| l.len() == 64 && l.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| "no pude calcular el SHA-256".to_string())
}

/// Hilo que mira al arrancar (con un margen) y luego cada 12 h, salvo que el
/// usuario haya desactivado la comprobacion automatica.
pub fn start_background() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(20));
        loop {
            if crate::settings::auto_update() {
                check(false);
            }
            std::thread::sleep(CHECK_EVERY);
        }
    });
}
