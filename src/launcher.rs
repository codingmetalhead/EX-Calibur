//! Lanzador de apps tipo rofi: atajo global (por defecto Alt + Enter), cuadro
//! de busqueda con filtro difuso sobre los accesos directos del menu Inicio y
//! el escritorio. Si lo escrito no coincide con nada, Enter lo ejecuta como
//! comando / ruta / URL.
//!
//! Ademas de los accesos directos, lista las apps de la tienda de Windows
//! (Recortes, Calculadora...) que no tienen .lnk, y el boton ">" del cuadro de
//! busqueda cambia a la lista de procesos abiertos con un boton para terminarlos.
//!
//! El atajo se guarda en keys.json y se cambia desde Ajustes > Atajos.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
    MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHParseDisplayName, ShellExecuteW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGFI_PIDL,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::theme;
use crate::ui::{self, Surface};
use crate::win::wide;

// ---------------------------------------------------------------------------
// Atajo (keys.json)
// ---------------------------------------------------------------------------

const HOTKEY_ID: i32 = 0xE1C0;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keybind {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Codigo de tecla virtual (VK_*).
    pub vk: u32,
}

impl Default for Keybind {
    fn default() -> Self {
        Keybind {
            ctrl: false,
            alt: true,
            shift: false,
            win: false,
            vk: 0x0D, // Enter
        }
    }
}

impl Keybind {
    /// Texto para mostrar, p. ej. "Alt + Enter".
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".into());
        }
        if self.alt {
            parts.push("Alt".into());
        }
        if self.shift {
            parts.push("Shift".into());
        }
        if self.win {
            parts.push("Win".into());
        }
        parts.push(key_name(self.vk));
        parts.join(" + ")
    }
}

fn key_name(vk: u32) -> String {
    match vk {
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x21 => "PgUp".into(),
        0x22 => "PgDn".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x30..=0x39 | 0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDB => "[".into(),
        0xDC => "\\".into(),
        0xDD => "]".into(),
        0xDE => "'".into(),
        _ => format!("0x{vk:02X}"),
    }
}

static BIND: OnceLock<Mutex<Keybind>> = OnceLock::new();
/// Ventana que recibe WM_HOTKEY (la de control, en el hilo principal).
static CONTROL: AtomicIsize = AtomicIsize::new(0);

fn bind_path() -> PathBuf {
    crate::config::dir().join("keys.json")
}

fn load_bind() -> Keybind {
    fs::read_to_string(bind_path())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| serde_json::from_value::<Keybind>(v.get("launcher")?.clone()).ok())
        .unwrap_or_default()
}

fn bind_cell() -> &'static Mutex<Keybind> {
    BIND.get_or_init(|| Mutex::new(load_bind()))
}

pub fn keybind() -> Keybind {
    *bind_cell().lock().unwrap_or_else(|e| e.into_inner())
}

/// Guarda el nuevo atajo (hay que llamar a `apply_hotkey` para activarlo).
pub fn set_keybind(k: Keybind) {
    *bind_cell().lock().unwrap_or_else(|e| e.into_inner()) = k;
    let _ = fs::create_dir_all(crate::config::dir());
    let json = serde_json::json!({ "launcher": k });
    let _ = fs::write(bind_path(), json.to_string());
}

/// Quita el atajo global (mientras se captura uno nuevo en Ajustes, para que
/// la combinacion actual llegue a la ventana en vez de abrir el lanzador).
pub unsafe fn suspend_hotkey() {
    let h = HWND(CONTROL.load(Ordering::Relaxed) as *mut _);
    if !h.0.is_null() {
        let _ = UnregisterHotKey(h, HOTKEY_ID);
    }
}

/// (Re)registra el atajo global con la configuracion actual.
pub unsafe fn apply_hotkey() {
    let h = HWND(CONTROL.load(Ordering::Relaxed) as *mut _);
    if h.0.is_null() {
        return;
    }
    let _ = UnregisterHotKey(h, HOTKEY_ID);
    let k = keybind();
    let mut m = MOD_NOREPEAT.0;
    if k.ctrl {
        m |= MOD_CONTROL.0;
    }
    if k.alt {
        m |= MOD_ALT.0;
    }
    if k.shift {
        m |= MOD_SHIFT.0;
    }
    if k.win {
        m |= MOD_WIN.0;
    }
    if RegisterHotKey(h, HOTKEY_ID, HOT_KEY_MODIFIERS(m), k.vk).is_err() {
        crate::config::log(&format!(
            "launcher: no pude registrar el atajo {} (ocupado por otra app?)",
            k.label()
        ));
    }
}

/// Llamar una vez, en el hilo que bombea mensajes. `control` recibe WM_HOTKEY.
pub unsafe fn init(control: HWND) {
    CONTROL.store(control.0 as isize, Ordering::Relaxed);
    apply_hotkey();
    refresh_uwp();
}

/// La ventana de control recibio WM_HOTKEY.
pub fn on_hotkey(id: i32) {
    if id == HOTKEY_ID {
        unsafe { toggle() }
    }
}

// ---------------------------------------------------------------------------
// Programas disponibles
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Entry {
    name: String,
    lower: String,
    path: PathBuf,
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<Entry>) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, depth + 1, out);
            continue;
        }
        let ext = p
            .extension()
            .and_then(|x| x.to_str())
            .map(|x| x.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "lnk" | "url" | "appref-ms") {
            continue;
        }
        let Some(name) = p.file_stem().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_lowercase();
        // Desinstaladores: ruido en un lanzador.
        if lower.contains("uninstall") || lower.contains("desinstal") {
            continue;
        }
        out.push(Entry {
            name: name.to_string(),
            lower,
            path: p.clone(),
        });
    }
}

/// Apps de la tienda / empaquetadas (Recortes, Calculadora, Fotos...): no tienen
/// .lnk en el menu Inicio, viven en `shell:AppsFolder`. (nombre, AppUserModelID)
static UWP: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static UWP_BUSY: AtomicBool = AtomicBool::new(false);

fn fetch_uwp() -> Vec<(String, String)> {
    use std::os::windows::process::CommandExt;
    let script = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; \
                  Get-StartApps | ForEach-Object { $_.Name + '|' + $_.AppID }";
    let Ok(out) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let l = l.trim_start_matches('\u{feff}').trim();
            let (name, id) = l.rsplit_once('|')?;
            // los AppID con "!" son apps empaquetadas; el resto ya sale por su .lnk
            (id.contains('!') && !name.trim().is_empty())
                .then(|| (name.trim().to_string(), id.trim().to_string()))
        })
        .collect()
}

/// Recarga la lista de apps de la tienda sin bloquear (tarda ~1-2 s).
fn refresh_uwp() {
    if UWP_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let list = fetch_uwp();
        if !list.is_empty() {
            if let Ok(mut g) = UWP.lock() {
                *g = list;
            }
        }
        UWP_BUSY.store(false, Ordering::SeqCst);
    });
}

fn scan() -> Vec<Entry> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let start = r"Microsoft\Windows\Start Menu\Programs";
    if let Ok(p) = std::env::var("ProgramData") {
        dirs.push(PathBuf::from(p).join(start));
    }
    if let Ok(p) = std::env::var("APPDATA") {
        dirs.push(PathBuf::from(p).join(start));
    }
    if let Ok(p) = std::env::var("USERPROFILE") {
        dirs.push(PathBuf::from(p).join("Desktop"));
    }
    if let Ok(p) = std::env::var("PUBLIC") {
        dirs.push(PathBuf::from(p).join("Desktop"));
    }
    let mut out = Vec::new();
    for d in dirs {
        walk(&d, 0, &mut out);
    }
    out.sort_by(|a, b| a.lower.cmp(&b.lower));
    let mut seen = HashSet::new();
    out.retain(|e| seen.insert(e.lower.clone()));
    // apps de la tienda que no tengan ya un acceso directo con ese nombre
    if let Ok(g) = UWP.lock() {
        for (name, id) in g.iter() {
            let lower = name.to_lowercase();
            if lower.contains("uninstall") || lower.contains("desinstal") {
                continue;
            }
            if seen.insert(lower.clone()) {
                out.push(Entry {
                    name: name.clone(),
                    lower,
                    path: PathBuf::from(format!("shell:AppsFolder\\{id}")),
                });
            }
        }
    }
    out.sort_by(|a, b| a.lower.cmp(&b.lower));
    out
}

/// Puntaje de coincidencia (mayor = mejor). None = no coincide.
fn score(name: &str, q: &str) -> Option<i32> {
    if q.is_empty() {
        return Some(0);
    }
    if name == q {
        return Some(1000);
    }
    if name.starts_with(q) {
        return Some(800 - (name.len() as i32 - q.len() as i32).min(200));
    }
    if let Some(i) = name.find(q) {
        let word_start = name[..i].ends_with(|c: char| !c.is_alphanumeric());
        let base = if word_start { 600 } else { 400 };
        return Some(base - (i as i32).min(150));
    }
    // Subsecuencia: "ffx" -> "Firefox".
    let mut it = name.chars();
    let mut gaps = 0;
    for qc in q.chars() {
        loop {
            match it.next() {
                Some(c) if c == qc => break,
                Some(_) => gaps += 1,
                None => return None,
            }
        }
    }
    Some(200 - gaps.min(150))
}

// ---------------------------------------------------------------------------
// Estado de la ventana
// ---------------------------------------------------------------------------

const CLASS: &str = "ExCaliburLauncher";
const PAD: i32 = 12;
const INPUT_H: i32 = 52;
const LIST_GAP: i32 = 8;
const MAX_RESULTS: usize = 60;
/// Tamano al que se pide el icono (el "grande" del shell).
const ICON_SRC: i32 = 32;

const FLAGS_L: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(
    DT_LEFT.0 | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0,
);
const FLAGS_R: DRAW_TEXT_FORMAT =
    DRAW_TEXT_FORMAT(DT_RIGHT.0 | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0);
const FLAGS_C: DRAW_TEXT_FORMAT =
    DRAW_TEXT_FORMAT(DT_CENTER.0 | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0);

static WINDOW: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static ENTRIES: RefCell<Vec<Entry>> = RefCell::new(Vec::new());
    static LOADED: Cell<Option<Instant>> = Cell::new(None);
    static QUERY: RefCell<String> = RefCell::new(String::new());
    /// (texto mostrado, ruta a abrir; None = ejecutar lo escrito como comando)
    static RESULTS: RefCell<Vec<(String, Option<PathBuf>)>> = RefCell::new(Vec::new());
    static SEL: Cell<usize> = Cell::new(0);
    static TOP: Cell<usize> = Cell::new(0);
    static LAST_PT: Cell<(i32, i32)> = Cell::new((-1, -1));
    /// Iconos ya extraidos por ruta (None = no tiene).
    static ICONS: RefCell<HashMap<PathBuf, Option<Vec<u8>>>> = RefCell::new(HashMap::new());
    /// `true` = el cuadro lista procesos abiertos en vez de apps.
    static PROC_MODE: Cell<bool> = Cell::new(false);
    static PROCS: RefCell<Vec<ProcItem>> = RefCell::new(Vec::new());
    /// Indices de PROCS que se ven ahora (tras filtrar), en el orden de RESULTS.
    static PVIEW: RefCell<Vec<usize>> = RefCell::new(Vec::new());
}

/// Icono del acceso directo, igual al que muestra el Explorador (sin la flecha).
/// Las apps de la tienda (`shell:AppsFolder\...`) se piden por PIDL.
unsafe fn load_icon(path: &Path) -> Option<Vec<u8>> {
    let text = path.to_string_lossy().to_string();
    let w = wide(&text);
    let mut info = SHFILEINFOW::default();
    let size = std::mem::size_of::<SHFILEINFOW>() as u32;
    let ok = if text.starts_with("shell:AppsFolder") {
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        SHParseDisplayName(PCWSTR(w.as_ptr()), None::<&IBindCtx>, &mut pidl, 0, None).ok()?;
        let r = SHGetFileInfoW(
            PCWSTR(pidl as *const u16),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size,
            SHGFI_ICON | SHGFI_LARGEICON | SHGFI_PIDL,
        );
        CoTaskMemFree(Some(pidl as *const _));
        r
    } else {
        SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if ok == 0 || info.hIcon.0.is_null() {
        return None;
    }
    let px = crate::taskbar::hicon_to_bgra(info.hIcon, ICON_SRC);
    let _ = DestroyIcon(info.hIcon);
    px
}

fn refilter() {
    if PROC_MODE.with(|c| c.get()) {
        refilter_procs();
        return;
    }
    let raw = QUERY.with(|c| c.borrow().clone());
    let q = raw.trim().to_lowercase();
    let mut scored: Vec<(i32, String, String, PathBuf)> = ENTRIES.with(|e| {
        e.borrow()
            .iter()
            .filter_map(|en| {
                score(&en.lower, &q)
                    .map(|s| (s, en.lower.clone(), en.name.clone(), en.path.clone()))
            })
            .collect()
    });
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.truncate(MAX_RESULTS);
    let mut results: Vec<(String, Option<PathBuf>)> = scored
        .into_iter()
        .map(|(_, _, name, path)| (name, Some(path)))
        .collect();
    if results.is_empty() && !q.is_empty() {
        results.push((format!("Ejecutar:  {}", raw.trim()), None));
    }
    RESULTS.with(|r| *r.borrow_mut() = results);
    SEL.with(|c| c.set(0));
    TOP.with(|c| c.set(0));
}

/// Medidas configurables, ya acotadas a valores usables.
fn cfg() -> theme::LauncherCfg {
    let mut c = theme::get().launcher;
    c.width = c.width.clamp(400, 1000);
    c.rows = c.rows.clamp(3, 14);
    c.row_h = c.row_h.clamp(28, 56);
    c.font = c.font.clamp(12, 22);
    c.radius = c.radius.clamp(0, 30);
    c.top = c.top.clamp(0, 60);
    c
}

fn list_top() -> i32 {
    PAD + INPUT_H + LIST_GAP
}

/// Boton de terminar de una fila de procesos.
fn kill_btn(width: i32, ry: i32, row_h: i32) -> (i32, i32, i32, i32) {
    (width - PAD - 12 - 32, ry + (row_h - 26) / 2, 32, 26)
}

fn in_rect(pt: POINT, r: (i32, i32, i32, i32)) -> bool {
    pt.x >= r.0 && pt.x < r.0 + r.2 && pt.y >= r.1 && pt.y < r.1 + r.3
}

fn proc_mem(idx: usize) -> Option<u64> {
    let pi = PVIEW.with(|v| v.borrow().get(idx).copied())?;
    PROCS.with(|p| p.borrow().get(pi).map(|x| x.mem))
}

fn fmt_mem(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{:.0} MB", mb)
    }
}

unsafe fn redraw() {
    let hwnd = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if hwnd.0.is_null() {
        return;
    }
    let t = theme::get();
    let c = cfg();
    let (width, row_h, vis_max) = (c.width, c.row_h, c.rows as usize);
    let icon_px = (row_h - 14).clamp(16, 32);
    let pm = PROC_MODE.with(|c| c.get());
    let q = QUERY.with(|c| c.borrow().clone());
    let results = RESULTS.with(|c| c.borrow().clone());
    let (sel, top) = (SEL.with(|c| c.get()), TOP.with(|c| c.get()));
    let n = results.len();
    let vis = n.saturating_sub(top).min(vis_max);
    let h = 2 * PAD + INPUT_H + if vis > 0 { LIST_GAP + vis as i32 * row_h } else { 0 };

    let Some(mut s) = Surface::new(width, h) else {
        return;
    };
    s.text_color = t.colors.launcher_text;
    ui::clear(s.px(), [0, 0, 0, 0]);
    let rad = c.radius as f32;
    let inner = (rad - 4.0).max(0.0);
    ui::rounded_fill(s.px(), width, h, 0, 0, width, h, rad, t.colors.launcher_bg, c.opacity);
    if c.outline {
        let col = t.colors.launcher_border;
        ui::rounded_ring_colored(s.px(), width, h, 0, 0, width, h, rad, 1.5, 130, col);
    }

    // Cuadro de busqueda
    let (ix, iy, iw) = (PAD, PAD, width - 2 * PAD);
    let tc = t.colors.launcher_text;
    ui::rounded_fill(s.px(), width, h, ix, iy, iw, INPUT_H, inner, tc, 22);
    let sc = t.colors.launcher_sel;
    ui::rounded_ring_colored(s.px(), width, h, ix, iy, iw, INPUT_H, inner, 1.5, 150, sc);
    let prompt = if pm { "Procesos:  " } else { ">  " };
    s.text(
        &format!("{prompt}{q}|"),
        RECT {
            left: ix + 16,
            top: iy,
            right: ix + iw - 120,
            bottom: iy + INPUT_H,
        },
        c.font + 4,
        FLAGS_L,
    );
    s.text(
        &format!("{n}"),
        RECT {
            left: ix + iw - 66,
            top: iy,
            right: ix + iw - 14,
            bottom: iy + INPUT_H,
        },
        13,
        FLAGS_R,
    );

    // Resultados
    for i in 0..vis {
        let idx = top + i;
        let ry = list_top() + i as i32 * row_h;
        if idx == sel {
            let sc = t.colors.launcher_sel;
            ui::rounded_fill(s.px(), width, h, PAD, ry, width - 2 * PAD, row_h, inner, sc, 130);
        }
        // Solo se extraen los iconos de las filas visibles.
        if let Some(path) = results[idx].1.as_ref().filter(|_| c.icons) {
            ICONS.with(|cache| {
                let mut cache = cache.borrow_mut();
                let icon = cache.entry(path.clone()).or_insert_with(|| load_icon(path));
                if let Some(px) = icon {
                    ui::blit(
                        s.px(),
                        width,
                        h,
                        PAD + 12,
                        ry + (row_h - icon_px) / 2,
                        px,
                        ICON_SRC,
                        ICON_SRC,
                        icon_px,
                        255,
                    );
                }
            });
        }
        let mut right = width - PAD - 16;
        if pm {
            // memoria + boton para terminar el proceso
            let (kx, ky, kw, kh) = kill_btn(width, ry, row_h);
            ui::rounded_fill(s.px(), width, h, kx, ky, kw, kh, 6.0, [220, 70, 70], 170);
            s.text(
                "\u{00D7}",
                RECT { left: kx, top: ky, right: kx + kw, bottom: ky + kh },
                c.font + 2,
                FLAGS_C,
            );
            if let Some(mem) = proc_mem(idx) {
                s.text(
                    &fmt_mem(mem),
                    RECT { left: kx - 100, top: ry, right: kx - 10, bottom: ry + row_h },
                    c.font - 1,
                    FLAGS_R,
                );
            }
            right = kx - 110;
        }
        s.text(
            &results[idx].0,
            RECT {
                left: PAD + 12 + if c.icons && !pm { icon_px + 12 } else { 4 },
                top: ry,
                right,
                bottom: ry + row_h,
            },
            c.font,
            FLAGS_L,
        );
    }
    s.finish(hwnd, None, 255);
}

// ---------------------------------------------------------------------------
// Procesos abiertos (boton ">")
// ---------------------------------------------------------------------------

/// Un programa en ejecucion: todos los procesos con el mismo .exe van juntos.
struct ProcItem {
    label: String,
    lower: String,
    pids: Vec<u32>,
    mem: u64,
    exe: String,
    title: Option<String>,
}

/// Procesos que no se listan: el shell y los componentes que Windows necesita.
const PROC_SKIP: &[&str] = &[
    "explorer", "dwm", "csrss", "winlogon", "wininit", "services", "lsass", "smss", "system",
    "registry", "fontdrvhost", "sihost", "ctfmon", "taskhostw", "searchhost", "runtimebroker",
    "startmenuexperiencehost", "shellexperiencehost", "textinputhost", "conhost", "audiodg",
    "svchost", "spoolsv", "securityhealthsystray",
];

/// Titulos de las ventanas visibles (pid, titulo): son las "apps" abiertas.
unsafe fn visible_windows() -> Vec<(u32, String)> {
    unsafe extern "system" fn cb(hwnd: HWND, l: LPARAM) -> BOOL {
        let v = &mut *(l.0 as *mut Vec<(u32, String)>);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.0.is_null()) {
            return BOOL(1);
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
            return BOOL(1);
        }
        // apps de la tienda suspendidas: tienen ventana pero estan "ocultas"
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
        if cloaked != 0 {
            return BOOL(1);
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len <= 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        v.push((pid, String::from_utf16_lossy(&buf[..len as usize])));
        BOOL(1)
    }
    let mut v: Vec<(u32, String)> = Vec::new();
    let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize));
    v
}

/// Lee los procesos que se pueden terminar (los tuyos): primero los que tienen
/// ventana, luego los de segundo plano, cada grupo por memoria.
unsafe fn load_procs() {
    let wins = visible_windows();
    let own = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
        return;
    };
    let mut pe = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut groups: HashMap<String, ProcItem> = HashMap::new();

    if Process32FirstW(snap, &mut pe).is_ok() {
        loop {
            let pid = pe.th32ProcessID;
            let len = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
            let file = String::from_utf16_lossy(&pe.szExeFile[..len]);
            let stem = match file.to_lowercase().strip_suffix(".exe") {
                Some(_) => file[..file.len() - 4].to_string(),
                None => file.clone(),
            };
            let key = stem.to_lowercase();
            if pid != 0 && key != own && !PROC_SKIP.contains(&key.as_str()) {
                // si se puede abrir para terminarlo, es nuestro y se lista
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    let mut mc = PROCESS_MEMORY_COUNTERS { cb, ..Default::default() };
                    let mem = if GetProcessMemoryInfo(h, &mut mc, cb).is_ok() {
                        mc.WorkingSetSize as u64
                    } else {
                        0
                    };
                    let _ = CloseHandle(h);
                    let title = wins.iter().find(|(p, _)| *p == pid).map(|(_, t)| t.clone());
                    let g = groups.entry(key).or_insert_with(|| ProcItem {
                        label: String::new(),
                        lower: String::new(),
                        pids: Vec::new(),
                        mem: 0,
                        exe: stem.clone(),
                        title: None,
                    });
                    g.pids.push(pid);
                    g.mem += mem;
                    if g.title.is_none() {
                        g.title = title;
                    }
                }
            }
            if Process32NextW(snap, &mut pe).is_err() {
                break;
            }
        }
    }
    let _ = CloseHandle(snap);

    let mut items: Vec<ProcItem> = groups.into_values().collect();
    for it in items.iter_mut() {
        it.label = match &it.title {
            Some(t) => t.clone(),
            None => format!("{}  \u{00B7}  segundo plano", it.exe),
        };
        it.lower = format!("{} {}", it.label, it.exe).to_lowercase();
    }
    items.sort_by(|a, b| {
        b.title
            .is_some()
            .cmp(&a.title.is_some())
            .then(b.mem.cmp(&a.mem))
    });
    PROCS.with(|p| *p.borrow_mut() = items);
}

/// Filtra la lista de procesos con lo escrito y la deja en RESULTS.
fn refilter_procs() {
    let q = QUERY.with(|c| c.borrow().trim().to_lowercase());
    let view: Vec<usize> = PROCS.with(|p| {
        p.borrow()
            .iter()
            .enumerate()
            .filter(|(_, it)| q.is_empty() || it.lower.contains(&q))
            .map(|(i, _)| i)
            .collect()
    });
    let results: Vec<(String, Option<PathBuf>)> = PROCS.with(|p| {
        let p = p.borrow();
        view.iter().map(|&i| (p[i].label.clone(), None)).collect()
    });
    PVIEW.with(|v| *v.borrow_mut() = view);
    RESULTS.with(|r| *r.borrow_mut() = results);
    SEL.with(|c| c.set(0));
    TOP.with(|c| c.set(0));
}

/// Cambia entre la lista de apps y la de procesos abiertos.
unsafe fn toggle_proc_mode() {
    let on = !PROC_MODE.with(|c| c.get());
    PROC_MODE.with(|c| c.set(on));
    QUERY.with(|c| c.borrow_mut().clear());
    if on {
        load_procs();
    }
    refilter();
    redraw();
}

/// Termina todos los procesos del programa seleccionado y refresca la lista.
unsafe fn kill_selected() {
    if !PROC_MODE.with(|c| c.get()) {
        return;
    }
    let sel = SEL.with(|c| c.get());
    let Some(pi) = PVIEW.with(|v| v.borrow().get(sel).copied()) else {
        return;
    };
    let pids = PROCS.with(|p| p.borrow().get(pi).map(|x| x.pids.clone())).unwrap_or_default();
    for pid in pids {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
            let _ = TerminateProcess(h, 1);
            let _ = WaitForSingleObject(h, 300);
            let _ = CloseHandle(h);
        }
    }
    load_procs();
    refilter_procs();
    let n = RESULTS.with(|r| r.borrow().len());
    SEL.with(|c| c.set(sel.min(n.saturating_sub(1))));
    redraw();
}

fn move_sel(delta: i32) {
    let n = RESULTS.with(|r| r.borrow().len());
    if n == 0 {
        return;
    }
    let cur = SEL.with(|c| c.get()) as i32;
    let new = (cur + delta).clamp(0, n as i32 - 1) as usize;
    SEL.with(|c| c.set(new));
    let rows = cfg().rows as usize;
    let mut top = TOP.with(|c| c.get());
    if new < top {
        top = new;
    } else if new >= top + rows {
        top = new + 1 - rows;
    }
    TOP.with(|c| c.set(top));
    unsafe { redraw() };
}

unsafe fn shell_open(file: &str, params: &str) {
    let op = wide("open");
    let f = wide(file);
    let p = wide(params);
    let pp = if params.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(p.as_ptr())
    };
    ShellExecuteW(
        None,
        PCWSTR(op.as_ptr()),
        PCWSTR(f.as_ptr()),
        pp,
        PCWSTR::null(),
        SW_SHOWNORMAL,
    );
}

/// Ejecuta texto libre: URL / ruta tal cual; si no, "programa argumentos".
unsafe fn run_text(text: &str) {
    let q = text.trim();
    if q.is_empty() {
        return;
    }
    if q.contains("://") || q.starts_with("www.") || Path::new(q).exists() {
        shell_open(q, "");
    } else if let Some((cmd, args)) = q.split_once(' ') {
        shell_open(cmd, args.trim());
    } else {
        shell_open(q, "");
    }
}

unsafe fn launch(hwnd: HWND) {
    if PROC_MODE.with(|c| c.get()) {
        return; // en la lista de procesos Enter no hace nada: se termina con el boton o Supr
    }
    let sel = SEL.with(|c| c.get());
    let item = RESULTS.with(|r| r.borrow().get(sel).cloned());
    let query = QUERY.with(|c| c.borrow().clone());
    // Cerrar primero: el foco vuelve a la ventana anterior y el programa
    // lanzado puede tomarlo.
    let _ = DestroyWindow(hwnd);
    match item {
        Some((_, Some(path))) => shell_open(&path.to_string_lossy(), ""),
        Some((_, None)) => run_text(&query),
        None => {}
    }
}

fn down(vk: i32) -> bool {
    unsafe { (GetKeyState(vk) as u16 & 0x8000) != 0 }
}

unsafe fn on_key(hwnd: HWND, vk: u32) {
    let ctrl = down(0x11);
    let shift = down(0x10);
    match vk {
        0x1B => {
            let _ = DestroyWindow(hwnd);
        }
        0x0D => launch(hwnd),
        0x08 => {
            QUERY.with(|c| {
                let mut q = c.borrow_mut();
                if ctrl {
                    q.clear();
                } else {
                    q.pop();
                }
            });
            refilter();
            redraw();
        }
        0x2E => kill_selected(), // Supr: terminar el proceso seleccionado
        0x26 => move_sel(-1),
        0x28 => move_sel(1),
        0x09 => move_sel(if shift { -1 } else { 1 }),
        0x21 => move_sel(-cfg().rows),
        0x22 => move_sel(cfg().rows),
        0x4A | 0x4E if ctrl => move_sel(1),  // Ctrl+J / Ctrl+N
        0x4B | 0x50 if ctrl => move_sel(-1), // Ctrl+K / Ctrl+P
        _ => {}
    }
}

fn row_at(pt: POINT) -> Option<usize> {
    let top = TOP.with(|c| c.get());
    let n = RESULTS.with(|r| r.borrow().len());
    let c = cfg();
    let vis = n.saturating_sub(top).min(c.rows as usize) as i32;
    let y0 = list_top();
    if pt.x < PAD || pt.x >= c.width - PAD || pt.y < y0 || pt.y >= y0 + vis * c.row_h {
        return None;
    }
    Some(top + ((pt.y - y0) / c.row_h) as usize)
}

fn point(hwnd: HWND) -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = ScreenToClient(hwnd, &mut pt);
    }
    pt
}

// ---------------------------------------------------------------------------
// Abrir / cerrar
// ---------------------------------------------------------------------------

/// Abre si esta cerrado; cierra si esta abierto.
pub unsafe fn toggle() {
    let h = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if !h.0.is_null() && IsWindow(h).as_bool() {
        let _ = DestroyWindow(h);
        return;
    }
    open(false);
}

/// Boton ">" de la barra: abre el cuadro directamente en la lista de procesos.
/// Si ya esta abierto con apps pasa a procesos; si ya esta en procesos, lo cierra.
pub unsafe fn toggle_procs() {
    let h = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if !h.0.is_null() && IsWindow(h).as_bool() {
        if PROC_MODE.with(|c| c.get()) {
            let _ = DestroyWindow(h);
        } else {
            toggle_proc_mode();
        }
        return;
    }
    open(true);
}

unsafe fn open(procs: bool) {
    let stale = LOADED.with(|c| c.get().map_or(true, |t| t.elapsed() > Duration::from_secs(30)));
    if stale {
        refresh_uwp(); // en segundo plano: se ve en la proxima apertura
        let list = scan();
        ENTRIES.with(|e| *e.borrow_mut() = list);
        ICONS.with(|c| c.borrow_mut().clear());
        LOADED.with(|c| c.set(Some(Instant::now())));
    }
    PROC_MODE.with(|c| c.set(procs));
    if procs {
        load_procs();
    }
    QUERY.with(|c| c.borrow_mut().clear());
    LAST_PT.with(|c| c.set((-1, -1)));
    refilter();

    let Ok(hinst) = GetModuleHandleW(PCWSTR::null()) else {
        return;
    };
    let cls = wide(CLASS);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(cls.as_ptr()),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    };
    RegisterClassW(&wc);

    let (sw, sh) = crate::win::screen_size();
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        PCWSTR(cls.as_ptr()),
        PCWSTR(cls.as_ptr()),
        WS_POPUP | WS_VISIBLE,
        (sw - cfg().width) / 2,
        sh * cfg().top / 100,
        cfg().width,
        2 * PAD + INPUT_H,
        None,
        None,
        hinst,
        None,
    ) else {
        return;
    };
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
    redraw();
    // Mismo truco que la barra para poder tomar el primer plano.
    crate::taskbar::focus_window(hwnd.0 as isize);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_CHAR => {
            let c = wp.0 as u32;
            if c >= 32 && c != 127 {
                if let Some(ch) = char::from_u32(c) {
                    QUERY.with(|q| q.borrow_mut().push(ch));
                    refilter();
                    redraw();
                }
            }
            LRESULT(0)
        }
        // Con Alt aun pulsado (justo tras el atajo) las teclas llegan como SYS*.
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            on_key(hwnd, wp.0 as u32);
            LRESULT(0)
        }
        WM_SYSCHAR | WM_SYSKEYUP => LRESULT(0),
        WM_MOUSEMOVE => {
            let pt = point(hwnd);
            if LAST_PT.with(|c| c.get()) != (pt.x, pt.y) {
                LAST_PT.with(|c| c.set((pt.x, pt.y)));
                if let Some(i) = row_at(pt) {
                    if SEL.with(|c| c.get()) != i {
                        SEL.with(|c| c.set(i));
                        redraw();
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16;
            move_sel(if delta > 0 { -1 } else { 1 });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let pt = point(hwnd);
            if let Some(i) = row_at(pt) {
                SEL.with(|c| c.set(i));
                if PROC_MODE.with(|c| c.get()) {
                    let c = cfg();
                    let ry = list_top() + (i - TOP.with(|t| t.get())) as i32 * c.row_h;
                    if in_rect(pt, kill_btn(c.width, ry, c.row_h)) {
                        kill_selected();
                    } else {
                        redraw();
                    }
                } else {
                    launch(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) == 0 => {
            let _ = SetTimer(hwnd, 77, 200, None);
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) != 0 => {
            let _ = KillTimer(hwnd, 77);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == 77 => {
            let _ = KillTimer(hwnd, 77);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            WINDOW.store(0, Ordering::Relaxed);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}