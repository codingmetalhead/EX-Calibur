//! Barra propia (sustituye a la de Windows). Se coloca en el mismo borde que la
//! nativa (o el elegido), puede ser continua o flotante, horizontal o vertical,
//! y muestra los botones del menu + las ventanas abiertas con su icono real.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, TrackMouseEvent, KEYEVENTF_KEYUP, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ShellExecuteW, ABM_NEW, ABM_REMOVE, ABM_SETPOS, ABM_SETSTATE,
    ABS_ALWAYSONTOP, ABS_AUTOHIDE, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::theme::{self, ItemCfg, Theme};
use crate::ui::{self, Surface};
use crate::win::{screen_size, wide};

const BAR_CLASS: &str = "ExCaliburTaskbar";
/// `windows` 0.58 no exporta WM_MOUSELEAVE; sin esto el brazo del `match` se
/// vuelve un binding y se come todos los mensajes siguientes (clics incluidos).
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_ANIM: usize = 1;
const TIMER_REFRESH: usize = 2;
const TIMER_HOVER: usize = 3;
const ANIM_MS: f32 = 220.0;
/// Iconos guardados a este lado; se reducen con bilineal al dibujar.
pub const ICON_SIZE: i32 = 128;
const PAD: i32 = 8;
/// Boton ">" (procesos) y reloj, anclados al final de la barra.
const PROCS_SIZE: i32 = 28;
const CLOCK_LEN_H: i32 = 42;
const CLOCK_LEN_V: i32 = 32;
/// Separacion minima entre el boton y la hora (pegados).
const TAIL_GAP: i32 = 2;

static BAR: AtomicIsize = AtomicIsize::new(0);
static SHOWN: AtomicBool = AtomicBool::new(false);
static EDGE: AtomicU8 = AtomicU8::new(255);
static BAND: AtomicI32 = AtomicI32::new(0);
static RX: AtomicI32 = AtomicI32::new(0);
static RY: AtomicI32 = AtomicI32::new(0);
static RW: AtomicI32 = AtomicI32::new(0);
static RH: AtomicI32 = AtomicI32::new(0);
/// Si la taskbar nativa esta oculta por nosotros ahora mismo.
static NATIVE_HIDDEN: AtomicBool = AtomicBool::new(false);
/// Ultima reserva de area de trabajo aplicada (solo en estilo "bar").
static APPBAR: AtomicBool = AtomicBool::new(false);
static AP_EDGE: AtomicU8 = AtomicU8::new(255);
static AP_BAND: AtomicI32 = AtomicI32::new(-1);

thread_local! {
    static ANIM_T0: Cell<Option<Instant>> = Cell::new(None);
    static APPS: RefCell<AppCache> = RefCell::new(AppCache::default());
    /// Iconos cacheados por ruta del ejecutable.
    static ICONS: RefCell<HashMap<String, Vec<u8>>> = RefCell::new(HashMap::new());
    /// Rectangulos del ultimo layout (para saber sobre que icono esta el mouse).
    static LAST_ITEMS: RefCell<Vec<(String, RECT)>> = RefCell::new(Vec::new());
    static HOVER: Cell<Option<isize>> = Cell::new(None);
    /// Escala actual de cada app para la animacion de hover.
    static SCALES: RefCell<HashMap<isize, f32>> = RefCell::new(HashMap::new());
}

#[derive(Default)]
struct AppCache {
    at: Option<Instant>,
    /// Ventanas sueltas (orden estable).
    list: Vec<AppData>,
    /// Lo que se dibuja: una entrada por programa (ventanas agrupadas).
    grouped: Vec<AppData>,
}

#[derive(Clone)]
pub struct OpenApp {
    pub hwnd: isize,
    pub title: String,
    pub icon: Vec<u8>,
    pub focused: bool,
}

#[derive(Clone)]
struct AppData {
    hwnd: isize,
    title: String,
    icon: Vec<u8>,
    focused: bool,
    /// Ruta del ejecutable (vacia = no agrupable).
    exe: String,
    /// Ventanas del grupo (la propia incluida). Sin icono: se usa el del grupo.
    members: Vec<OpenApp>,
}

struct Layout {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    cross: i32,
    edge: u8,
    items: Vec<(String, RECT)>,
    /// Sub-contenedores ("menu" / "apps") para el estilo por grupos.
    groups: Vec<(String, RECT)>,
}

// ---------------------------------------------------------------------------
// Ventanas abiertas
// ---------------------------------------------------------------------------

unsafe fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = GetClassNameW(hwnd, &mut buf);
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

/// Ruta completa del ejecutable que posee la ventana.
unsafe fn process_path(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return None;
    }
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
        .is_ok();
    let _ = CloseHandle(h);
    if !ok || len == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

unsafe fn window_title(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(hwnd, &mut buf);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Ventanas "fantasma" de UWP: DWM las marca como cloaked aunque sean visibles.
unsafe fn cloaked(hwnd: HWND) -> bool {
    let mut v = 0u32;
    windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
        hwnd,
        windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
        &mut v as *mut _ as *mut _,
        std::mem::size_of::<u32>() as u32,
    )
    .is_ok()
        && v != 0
}

unsafe extern "system" fn enum_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
    let out = &mut *(lp.0 as *mut Vec<HWND>);
    if !IsWindowVisible(hwnd).as_bool() {
        return TRUE;
    }
    if GetWindowTextLengthW(hwnd) == 0 {
        return TRUE;
    }
    if matches!(GetWindow(hwnd, GW_OWNER), Ok(w) if !w.0.is_null()) {
        return TRUE;
    }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if ex & WS_EX_TOOLWINDOW.0 != 0 {
        return TRUE;
    }
    // Ventanas sin activacion (proxies, overlays, procesos sin GUI real).
    if ex & WS_EX_NOACTIVATE.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
        return TRUE;
    }
    if cloaked(hwnd) {
        return TRUE;
    }
    let cls = class_name(hwnd);
    if cls.starts_with("ExCalibur")
        || cls == "Progman"
        || cls == "WorkerW"
        || cls == "Shell_TrayWnd"
        || cls == "Shell_SecondaryTrayWnd"
        || cls == "Windows.UI.Core.CoreWindow"
    {
        return TRUE;
    }
    out.push(hwnd);
    TRUE
}

/// Icono real de la ventana como BGRA (recto) a ICON_SIZE x ICON_SIZE.
unsafe fn window_icon(hwnd: HWND) -> Option<Vec<u8>> {
    let path = process_path(hwnd);
    let key = path
        .clone()
        .unwrap_or_else(|| format!("class:{}", class_name(hwnd)));
    if let Some(px) = ICONS.with(|c| c.borrow().get(&key).cloned()) {
        return Some(px);
    }

    let mut hicon = HICON::default();
    let mut extracted = false;
    if let Some(p) = &path {
        let mut buf = [0u16; 260];
        let w = wide(p);
        let n = w.len().min(259);
        buf[..n].copy_from_slice(&w[..n]);
        let mut icons = [HICON::default()];
        let got =
            PrivateExtractIconsW(&buf, 0, ICON_SIZE, ICON_SIZE, Some(&mut icons[..]), None, 0);
        if got > 0 && !icons[0].0.is_null() {
            hicon = icons[0];
            extracted = true;
        }
    }
    if hicon.0.is_null() {
        hicon = HICON(
            SendMessageW(hwnd, WM_GETICON, WPARAM(ICON_BIG as usize), LPARAM(0)).0 as *mut _,
        );
    }
    if hicon.0.is_null() {
        hicon = HICON(
            SendMessageW(hwnd, WM_GETICON, WPARAM(ICON_SMALL as usize), LPARAM(0)).0 as *mut _,
        );
    }
    if hicon.0.is_null() {
        hicon = HICON(GetClassLongPtrW(hwnd, GCLP_HICON) as *mut _);
    }
    if hicon.0.is_null() {
        hicon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
    }
    if hicon.0.is_null() {
        return None;
    }

    let px = hicon_to_bgra(hicon, ICON_SIZE);
    if extracted {
        let _ = DestroyIcon(hicon);
    }
    let px = px?;
    ICONS.with(|c| {
        c.borrow_mut().insert(key, px.clone());
    });
    Some(px)
}

/// Dibuja un HICON a pixeles BGRA de `size` x `size`. No destruye el icono.
pub unsafe fn hicon_to_bgra(hicon: HICON, size: i32) -> Option<Vec<u8>> {
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;

    let screen = GetDC(None);
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let dib = CreateDIBSection(screen, &bmi, DIB_RGB_COLORS, &mut bits, HANDLE::default(), 0).ok()?;
    let mem = CreateCompatibleDC(screen);
    let old = SelectObject(mem, dib);
    let _ = DrawIconEx(mem, 0, 0, hicon, size, size, 0, None, DI_NORMAL);
    let _ = GdiFlush();
    let mut px =
        std::slice::from_raw_parts(bits as *const u8, (size * size * 4) as usize)
            .to_vec();
    SelectObject(mem, old);
    let _ = DeleteObject(dib);
    let _ = DeleteDC(mem);
    let _ = ReleaseDC(None, screen);

    // Iconos viejos sin canal alfa: opacar lo que no sea negro puro.
    if px.chunks_exact(4).all(|p| p[3] == 0) {
        for p in px.chunks_exact_mut(4) {
            if p[0] > 8 || p[1] > 8 || p[2] > 8 {
                p[3] = 255;
            }
        }
    }
    Some(px)
}

/// Raiz de la ventana en primer plano (para saber que app esta enfocada).
unsafe fn foreground_root() -> HWND {
    let fg = GetForegroundWindow();
    if fg.0.is_null() {
        return fg;
    }
    let owner = GetAncestor(fg, GA_ROOTOWNER);
    if !owner.0.is_null() {
        return owner;
    }
    let root = GetAncestor(fg, GA_ROOT);
    if !root.0.is_null() {
        root
    } else {
        fg
    }
}

unsafe fn collect_apps() -> Vec<AppData> {
    let mut raw: Vec<HWND> = Vec::new();
    let _ = EnumWindows(Some(enum_cb), LPARAM(&mut raw as *mut Vec<HWND> as isize));
    let fg = foreground_root();
    let mut apps: Vec<AppData> = Vec::new();
    for hwnd in raw {
        let title = window_title(hwnd);
        if title.is_empty() {
            continue;
        }
        let icon = window_icon(hwnd).unwrap_or_default();
        // Las apps UWP viven todas bajo ApplicationFrameHost.exe: agruparlas
        // por ejecutable mezclaria programas distintos.
        let exe = process_path(hwnd)
            .filter(|p| !p.to_ascii_lowercase().ends_with("applicationframehost.exe"))
            .unwrap_or_default();
        apps.push(AppData {
            hwnd: hwnd.0 as isize,
            title,
            icon,
            focused: hwnd == fg,
            exe,
            members: Vec::new(),
        });
    }
    apps
}

/// Ventanas abiertas para el panel de apps (grid).
pub fn open_apps() -> Vec<OpenApp> {
    unsafe {
        collect_apps()
            .into_iter()
            .map(|a| OpenApp {
                hwnd: a.hwnd,
                title: a.title,
                icon: a.icon,
                focused: a.focused,
            })
            .collect()
    }
}

/// Enfoca una ventana desde otro modulo (panel de apps, lista de grupo).
pub fn focus_window(h: isize) {
    unsafe { focus(HWND(h as *mut _)) };
    invalidate_apps();
}

/// Junta las ventanas del mismo programa en una sola entrada. La entrada
/// toma la primera ventana del grupo (orden estable) como representante.
fn group_apps(list: &[AppData]) -> Vec<AppData> {
    let mut out: Vec<AppData> = Vec::new();
    for a in list {
        let member = OpenApp {
            hwnd: a.hwnd,
            title: a.title.clone(),
            icon: Vec::new(),
            focused: a.focused,
        };
        if !a.exe.is_empty() {
            if let Some(g) = out.iter_mut().find(|g| g.exe.eq_ignore_ascii_case(&a.exe)) {
                g.focused |= a.focused;
                g.members.push(member);
                continue;
            }
        }
        let mut g = a.clone();
        g.members = vec![member];
        out.push(g);
    }
    out
}

fn apps_list(t: &Theme) -> Vec<AppData> {
    if !t.taskbar.show_apps {
        return Vec::new();
    }
    APPS.with(|c| {
        let mut c = c.borrow_mut();
        let fresh = c
            .at
            .map_or(false, |at| at.elapsed() < Duration::from_millis(700));
        if !fresh {
            let fresh_list = unsafe { collect_apps() };
            // Orden estable: conserva el orden anterior y agrega las nuevas al final.
            let mut ordered: Vec<AppData> = Vec::with_capacity(fresh_list.len());
            for prev in &c.list {
                if let Some(a) = fresh_list.iter().find(|a| a.hwnd == prev.hwnd) {
                    ordered.push(a.clone());
                }
            }
            for a in fresh_list {
                if !ordered.iter().any(|o| o.hwnd == a.hwnd) {
                    ordered.push(a);
                }
            }
            c.grouped = group_apps(&ordered);
            c.list = ordered;
            c.at = Some(Instant::now());
        }
        c.grouped.clone()
    })
}

fn invalidate_apps() {
    APPS.with(|c| c.borrow_mut().at = None);
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

fn layout(t: &Theme, apps: &[AppData]) -> Layout {
    let edge = t.taskbar.edge.clone();
    let vertical = edge == "left" || edge == "right";
    let floating = t.taskbar.style == "floating";
    let icons = t.taskbar.style == "icons";
    let groups = t.taskbar.style == "groups";
    let (sw, sh) = screen_size();
    let m = t.taskbar.margin.max(0);
    let available = if vertical { sh } else { sw };

    let mut ids: Vec<ItemCfg> = t
        .taskbar
        .items
        .iter()
        .filter(|i| i.visible)
        .cloned()
        .collect();
    ids.sort_by_key(|i| i.order);
    let base = ids.iter().map(|i| i.size.max(20)).max().unwrap_or(40);
    let app_size = t.taskbar.app_size.max(16);
    let gap = t.taskbar.gap.max(0);
    let agap = t.taskbar.app_gap.max(0);
    let pad = if floating || icons || groups { PAD } else { 6 };

    let menu_len: i32 = ids.iter().map(|i| i.size.max(20)).sum::<i32>()
        + gap * (ids.len().saturating_sub(1) as i32);
    let apps_len = apps.len() as i32 * app_size
        + agap * (apps.len().saturating_sub(1) as i32);
    let max_item = ids
        .iter()
        .map(|i| i.size.max(20))
        .max()
        .unwrap_or(base)
        .max(if apps.is_empty() { 0 } else { app_size })
        .max(PROCS_SIZE);

    let cross = if floating || icons || groups {
        max_item + 2 * pad
    } else {
        t.taskbar.thickness.max(max_item + 2 * pad)
    };
    let sep = if ids.is_empty() || apps.is_empty() {
        0
    } else {
        gap + t.taskbar.group_gap.max(0)
    };
    let tail_gap = TAIL_GAP;
    let clock_len = if vertical { CLOCK_LEN_V } else { CLOCK_LEN_H };
    let tail_len = PROCS_SIZE + tail_gap + clock_len;
    let tail_sep = if ids.is_empty() && apps.is_empty() {
        0
    } else {
        gap + t.taskbar.group_gap.max(0)
    };
    let content = menu_len + sep + apps_len + tail_sep + tail_len;
    let bar_len = if t.taskbar.length > 0 {
        (available as i64 * (t.taskbar.length.min(100) as i64) / 100)
            .max((content + 2 * pad) as i64) as i32
    } else {
        content + 2 * pad
    }
    .min(available)
    .max(1);

    let free = (bar_len - content - 2 * pad).max(0);
    let menu_off = pad
        + match t.taskbar.menu_align.as_str() {
            "start" => 0,
            "end" => free,
            _ => free / 2,
        };
    let menu_end = menu_off + menu_len;

    // Las apps se colocan en su propio sector (inicio / centro / fin), sin
    // mover los botones, y se evita que se pisen.
    let mut apps_off = pad
        + match t.taskbar.apps_align.as_str() {
            "start" => 0,
            "end" => free,
            _ => free / 2,
        };
    let tail_off = bar_len - pad - tail_len;
    if !apps.is_empty() {
        let min_start = if ids.is_empty() { pad } else { menu_end + sep };
        if apps_off < min_start {
            apps_off = min_start;
        }
        let max_start = tail_off - tail_sep - apps_len;
        if apps_off > max_start {
            apps_off = max_start.max(min_start);
        }
    }

    let (w, h) = if vertical {
        (cross, bar_len)
    } else {
        (bar_len, cross)
    };
    let along_start = match t.taskbar.align.as_str() {
        "start" => m,
        "end" => available - m - bar_len,
        _ => (available - bar_len) / 2,
    }
    .max(0);
    let (x, y) = match edge.as_str() {
        "top" => (along_start, m),
        "left" => (m, along_start),
        "right" => (sw - m - w, along_start),
        _ => (along_start, sh - m - h),
    };

    let span = |start: i32, len: i32| -> RECT {
        let a = start.clamp(0, bar_len);
        let b = (start + len).clamp(0, bar_len);
        if vertical {
            RECT {
                left: 0,
                top: a,
                right: cross,
                bottom: b,
            }
        } else {
            RECT {
                left: a,
                top: 0,
                right: b,
                bottom: cross,
            }
        }
    };

    let mut rects = Vec::new();
    let mut pos = menu_off;
    for it in &ids {
        let size = it.size.max(20);
        let cross_pos = (cross - size) / 2;
        let rect = if vertical {
            RECT {
                left: cross_pos,
                top: pos,
                right: cross_pos + size,
                bottom: pos + size,
            }
        } else {
            RECT {
                left: pos,
                top: cross_pos,
                right: pos + size,
                bottom: cross_pos + size,
            }
        };
        rects.push((format!("item:{}", it.id), rect));
        pos += size + gap;
    }
    pos = apps_off;
    for a in apps {
        let cross_pos = (cross - app_size) / 2;
        let rect = if vertical {
            RECT {
                left: cross_pos,
                top: pos,
                right: cross_pos + app_size,
                bottom: pos + app_size,
            }
        } else {
            RECT {
                left: pos,
                top: cross_pos,
                right: pos + app_size,
                bottom: cross_pos + app_size,
            }
        };
        rects.push((format!("app:{}", a.hwnd), rect));
        pos += app_size + agap;
    }
    // Cola de la barra: boton ">" de procesos + reloj.
    let mk = |pos: i32, along: i32, across: i32| -> RECT {
        let cp = (cross - across) / 2;
        if vertical {
            RECT { left: cp, top: pos, right: cp + across, bottom: pos + along }
        } else {
            RECT { left: pos, top: cp, right: pos + along, bottom: cp + across }
        }
    };
    rects.push(("tail:procs".to_string(), mk(tail_off, PROCS_SIZE, PROCS_SIZE)));
    rects.push((
        "tail:clock".to_string(),
        mk(tail_off + PROCS_SIZE + tail_gap, clock_len, cross.min(40)),
    ));

    // Sub-contenedores: uno por tipo (menu / apps), o uno solo si es flotante.
    let mut containers: Vec<(String, RECT)> = Vec::new();
    if groups {
        if !ids.is_empty() {
            containers.push(("menu".into(), span(menu_off - 4, menu_len + 8)));
        }
        if !apps.is_empty() {
            containers.push(("apps".into(), span(apps_off - 4, apps_len + 8)));
        }
        containers.push(("tail".into(), span(tail_off - 4, tail_len + 8)));
    } else if floating {
        let start = if ids.is_empty() {
            apps_off
        } else if apps.is_empty() {
            menu_off
        } else {
            menu_off.min(apps_off)
        };
        let end = if ids.is_empty() {
            apps_off + apps_len
        } else if apps.is_empty() {
            menu_end
        } else {
            menu_end.max(apps_off + apps_len)
        }
        .max(tail_off + tail_len);
        containers.push(("all".into(), span(start - 4, end - start + 8)));
    }

    Layout {
        x,
        y,
        w,
        h,
        cross,
        edge: match edge.as_str() {
            "left" => 0,
            "top" => 1,
            "right" => 2,
            _ => 3,
        },
        items: rects,
        groups: containers,
    }
}

fn pt_in(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn draw_icon(px: &mut [u8], w: i32, h: i32, id: &str, cx: i32, cy: i32, size: i32) {
    let u = size as f32;
    match id {
        "start" => {
            let sq = (u / 5.0) as i32;
            let g = (u / 14.0) as i32;
            for (dx, dy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                ui::fill_rect(
                    px,
                    w,
                    h,
                    cx + dx * (sq + g) / 2 - sq / 2,
                    cy + dy * (sq + g) / 2 - sq / 2,
                    sq,
                    sq,
                    235,
                );
            }
        }
        "apps" => {
            // Cuadricula 3x3: abre el panel con las ventanas abiertas.
            let cell = (u * 0.18) as i32;
            let g = (u * 0.12) as i32;
            let total = cell * 3 + g * 2;
            let x0 = cx - total / 2;
            let y0 = cy - total / 2;
            for r in 0..3 {
                for c in 0..3 {
                    ui::fill_rect(
                        px,
                        w,
                        h,
                        x0 + c * (cell + g),
                        y0 + r * (cell + g),
                        cell,
                        cell,
                        220,
                    );
                }
            }
        }
        "gear" => {
            let r = u * 0.26;
            ui::ring(px, w, h, cx, cy, r, u * 0.1, 230);
            let teeth = 8;
            let rr = u * 0.33;
            for k in 0..teeth {
                let a = k as f32 / teeth as f32 * std::f32::consts::TAU;
                let tx = cx + (rr * a.cos()) as i32;
                let ty = cy + (rr * a.sin()) as i32;
                ui::disc(px, w, h, tx, ty, (u * 0.06).max(1.5), 230);
            }
            ui::disc(px, w, h, cx, cy, (u * 0.07).max(1.5), 230);
        }
        _ => {
            ui::disc(px, w, h, cx, cy, u * 0.3, 230);
        }
    }
}

// ---------------------------------------------------------------------------
// Dibujo
// ---------------------------------------------------------------------------

unsafe fn redraw() {
    let hwnd = HWND(BAR.load(Ordering::Relaxed) as *mut _);
    if hwnd.0.is_null() {
        return;
    }
    let t = theme::get();
    let apps = apps_list(&t);
    let l = layout(&t, &apps);
    if l.w <= 0 || l.h <= 0 {
        crate::config::log(&format!("taskbar: layout vacio {}x{}", l.w, l.h));
        return;
    }
    EDGE.store(l.edge, Ordering::Relaxed);
    BAND.store(t.taskbar.margin.max(0) + l.cross, Ordering::Relaxed);
    if t.taskbar.style == "bar" {
        sync_appbar(hwnd, l.edge, t.taskbar.margin.max(0) + l.cross);
    } else {
        remove_appbar();
    }
    RX.store(l.x, Ordering::Relaxed);
    RY.store(l.y, Ordering::Relaxed);
    RW.store(l.w, Ordering::Relaxed);
    RH.store(l.h, Ordering::Relaxed);
    LAST_ITEMS.with(|x| *x.borrow_mut() = l.items.clone());
    let Some(mut s) = Surface::new(l.w, l.h) else {
        crate::config::log(&format!("taskbar: Surface::new fallo {}x{}", l.w, l.h));
        return;
    };
    s.text_color = t.colors.text;
    ui::clear(s.px(), [0, 0, 0, 0]);

    let style = t.taskbar.style.as_str();
    let radius = t.taskbar.radius.max(0) as f32;
    let ring_a = t.taskbar.opacity as u32 * 100 / 255 + 60;
    let draw_bg = |s: &Surface, r: &RECT, ring: bool| {
        let (rw, rh) = (r.right - r.left, r.bottom - r.top);
        if rw <= 0 || rh <= 0 {
            return;
        }
        let rad = radius.min(rw as f32 / 2.0).min(rh as f32 / 2.0);
        ui::rounded_fill(
            s.px(),
            l.w,
            l.h,
            r.left,
            r.top,
            rw,
            rh,
            rad,
            t.colors.bar,
            t.taskbar.opacity,
        );
        if ring {
            ui::rounded_ring_colored(
                s.px(),
                l.w,
                l.h,
                r.left,
                r.top,
                rw,
                rh,
                rad,
                1.5,
                ring_a,
                t.colors.outline,
            );
        }
    };
    if style == "bar" {
        draw_bg(
            &s,
            &RECT {
                left: 0,
                top: 0,
                right: l.w,
                bottom: l.h,
            },
            t.taskbar.outline,
        );
    } else if style == "floating" || style == "groups" {
        // Un sub-contenedor por tipo (menu / apps), o uno solo si es flotante.
        for (kind, r) in &l.groups {
            let apps = kind == "apps";
            // La caja de apps puede ocultar su fondo y su outline por separado.
            if apps && !t.taskbar.apps_bg {
                continue;
            }
            let ring = if apps {
                t.taskbar.apps_outline
            } else {
                t.taskbar.outline
            };
            draw_bg(&s, r, ring);
        }
    }

    let hover = HOVER.with(|c| c.get());
    let mut animating = false;
    for (id, r) in &l.items {
        let (rw, rh) = (r.right - r.left, r.bottom - r.top);
        if style == "icons" {
            draw_bg(
                &s,
                &RECT {
                    left: r.left - 3,
                    top: r.top - 3,
                    right: r.right + 3,
                    bottom: r.bottom + 3,
                },
                t.taskbar.outline,
            );
        }
        let (cx, cy) = (r.left + rw / 2, r.top + rh / 2);
        if id == "tail:procs" {
            ui::rounded_fill(s.px(), l.w, l.h, r.left, r.top, rw, rh, 8.0, t.colors.accent, 90);
            // Chevron apuntando hacia abajo (flecha ">" girada 90 grados).
            let a = rh as f32 * 0.22;
            let half = a * 0.55;
            let dr = (rh as f32 * 0.065).max(1.5);
            let steps = 8;
            for i in 0..=steps {
                let f = i as f32 / steps as f32;
                let y = cy as f32 - half + f * 2.0 * half;
                ui::disc(s.px(), l.w, l.h, cx - (a * (1.0 - f)) as i32, y as i32, dr, 235);
                ui::disc(s.px(), l.w, l.h, cx + (a * (1.0 - f)) as i32, y as i32, dr, 235);
            }
        } else if id == "tail:clock" {
            let now = GetLocalTime();
            let vertical_bar = l.edge == 0 || l.edge == 2;
            let (txt, flags) = if vertical_bar {
                (
                    format!("{:02}\n{:02}", now.wHour, now.wMinute),
                    DT_CENTER.0 | DT_VCENTER.0 | DT_NOPREFIX.0,
                )
            } else {
                (
                    format!("{:02}:{:02}", now.wHour, now.wMinute),
                    DT_CENTER.0 | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0,
                )
            };
            s.text(
                &txt,
                *r,
                ((l.cross as f32 * 0.26) as i32).clamp(10, 16),
                DRAW_TEXT_FORMAT(flags),
            );
        } else if let Some(rest) = id.strip_prefix("app:") {
            if let Ok(v) = rest.parse::<isize>() {
                if let Some(a) = apps.iter().find(|a| a.hwnd == v) {
                    let target = if a.focused { 1.0 } else { 0.86 };
                    let target = if t.taskbar.hover_anim && hover == Some(v) {
                        1.15
                    } else {
                        target
                    };
                    let mut cur = SCALES.with(|m| *m.borrow().get(&v).unwrap_or(&target));
                    if (target - cur).abs() > 0.004 {
                        cur += (target - cur) * 0.32;
                        animating = true;
                    } else {
                        cur = target;
                    }
                    SCALES.with(|m| {
                        m.borrow_mut().insert(v, cur);
                    });
                    if !a.icon.is_empty() {
                        let ds = ((rh as f32) * cur) as i32;
                        let ds = ds.max(8).min((l.cross - 6).max(8));
                        ui::blit(
                            s.px(),
                            l.w,
                            l.h,
                            cx - ds / 2,
                            cy - ds / 2,
                            &a.icon,
                            ICON_SIZE,
                            ICON_SIZE,
                            ds,
                            255,
                        );
                    } else {
                        draw_icon(s.px(), l.w, l.h, "default", cx, cy, (rh as f32 * cur) as i32);
                    }
                    // Insignia con el numero de ventanas si hay mas de una.
                    if a.members.len() > 1 {
                        let br = ((rh as f32 * 0.20).max(7.0)) as i32;
                        let (bx, by) = (r.right - br - 1, r.top + br + 1);
                        ui::disc_color(
                            s.px(),
                            l.w,
                            l.h,
                            bx,
                            by,
                            br as f32,
                            255,
                            t.colors.accent,
                        );
                        s.text(
                            &a.members.len().to_string(),
                            RECT {
                                left: bx - br,
                                top: by - br,
                                right: bx + br,
                                bottom: by + br,
                            },
                            ((br as f32 * 1.4) as i32).max(9),
                            DRAW_TEXT_FORMAT(
                                DT_CENTER.0 | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0,
                            ),
                        );
                    }
                    // Linea inferior SOLO en la app con el foco.
                    if a.focused {
                        let lw = (rw as f32 * 0.46) as i32;
                        let lh = ((rh as f32 * 0.07) as i32).max(3);
                        let ly = r.bottom - lh - 1;
                        ui::rounded_fill(
                            s.px(),
                            l.w,
                            l.h,
                            cx - lw / 2,
                            ly,
                            lw,
                            lh,
                            lh as f32 / 2.0,
                            t.colors.accent,
                            255,
                        );
                    }
                }
            }
        } else if let Some(name) = id.strip_prefix("item:") {
            draw_icon(s.px(), l.w, l.h, name, cx, cy, rh);
        }
    }
    SCALES.with(|m| {
        m.borrow_mut()
            .retain(|k, _| apps.iter().any(|a| a.hwnd == *k));
    });

    let p = ANIM_T0.with(|c| c.get()).map_or(1.0, |t0| {
        (t0.elapsed().as_secs_f32() * 1000.0 / (ANIM_MS / t.taskbar.anim_speed.max(0.1))).min(1.0)
    });
    let alpha = 60 + (p * 195.0) as u8;
    let (dy, alpha) = match t.taskbar.anim.as_str() {
        "pop" => (((1.0 - p) * 14.0) as i32, alpha),
        "fade" => (0, alpha),
        _ => (0, 255),
    };
    let pos = POINT {
        x: l.x,
        y: l.y + dy,
    };
    s.finish(hwnd, Some(&pos), alpha);
    if p >= 1.0 {
        ANIM_T0.with(|c| c.set(None));
        let _ = KillTimer(hwnd, TIMER_ANIM);
    }
    if !animating {
        let _ = KillTimer(hwnd, TIMER_HOVER);
    }
}

// ---------------------------------------------------------------------------
// Acciones
// ---------------------------------------------------------------------------

unsafe fn focus(h: HWND) {
    // Solo restaurar si esta minimizada (SW_RESTORE des-maximiza las maximizadas).
    if IsIconic(h).as_bool() {
        let _ = ShowWindow(h, SW_RESTORE);
    }
    // Truco para poder robar el primer plano desde una ventana no activable.
    keybd_event(0x12, 0, Default::default(), 0); // VK_MENU
    let _ = SetForegroundWindow(h);
    keybd_event(0x12, 0, KEYEVENTF_KEYUP, 0);
}

unsafe fn hit(hwnd: HWND) {
    let t = theme::get();
    let apps = apps_list(&t);
    let l = layout(&t, &apps);
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = ScreenToClient(hwnd, &mut pt);
    for (id, r) in &l.items {
        if pt_in(r, pt.x, pt.y) {
            // Rect del icono en coordenadas de pantalla (ancla de la lista).
            let anchor = RECT {
                left: l.x + r.left,
                top: l.y + r.top,
                right: l.x + r.right,
                bottom: l.y + r.bottom,
            };
            act(hwnd, id, anchor);
            return;
        }
    }
}

unsafe fn act(hwnd: HWND, id: &str, anchor: RECT) {
    if let Some(rest) = id.strip_prefix("app:") {
        if let Ok(v) = rest.parse::<isize>() {
            let h = HWND(v as *mut _);
            let t = theme::get();
            let group = apps_list(&t).into_iter().find(|a| a.hwnd == v);
            // Varias ventanas del mismo programa: abrir la lista.
            if let Some(g) = &group {
                if g.members.len() > 1 {
                    crate::group_list::toggle(v, anchor, g.members.clone(), g.icon.clone());
                    return;
                }
            }
            let focused = group.as_ref().map_or(false, |a| a.focused);
            if t.taskbar.minimize_click && focused {
                // Clic en la app que ya esta al frente: se oculta.
                let _ = ShowWindow(h, SW_MINIMIZE);
            } else {
                focus(h);
            }
            invalidate_apps();
        }
        return;
    }
    if id == "tail:procs" {
        crate::launcher::toggle_procs();
        return;
    }
    if id == "tail:clock" {
        return;
    }
    let name = id.strip_prefix("item:").unwrap_or(id);
    match name {
        "start" => {
            keybd_event(0x5B, 0, Default::default(), 0); // VK_LWIN
            keybd_event(0x5B, 0, KEYEVENTF_KEYUP, 0);
        }
        "apps" => crate::apps_panel::toggle(),
        "gear" => crate::settings::toggle(),
        _ => {}
    }
    let _ = hwnd;
}

#[allow(dead_code)]
unsafe fn launch(target: &str) {
    let op = wide("open");
    let file = wide(target);
    ShellExecuteW(
        None,
        PCWSTR(op.as_ptr()),
        PCWSTR(file.as_ptr()),
        PCWSTR::null(),
        PCWSTR::null(),
        SW_SHOWNORMAL,
    );
}

/// Oculta/muestra la taskbar de Windows. La nuestra NO reserva franja del area
/// de trabajo: las ventanas maximizadas quedan detras de la barra.
unsafe fn set_native_visible(v: bool) {
    // Solo actuar en el cambio de estado: cada llamada extra al shell provoca
    // reflujos de todas las ventanas.
    if NATIVE_HIDDEN.load(Ordering::Relaxed) == !v {
        return;
    }
    let mut found = 0;
    for cls in ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
        let c = wide(cls);
        if let Ok(h) = FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()) {
            if !h.0.is_null() {
                found += 1;
                // Auto-ocultar libera la franja del area de trabajo que la
                // taskbar nativa reserva aunque no se vea. Ocultarla con
                // SW_HIDE sola deja ese hueco.
                let mut d = APPBARDATA {
                    cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                    hWnd: h,
                    uCallbackMessage: 0,
                    uEdge: 0,
                    rc: RECT::default(),
                    lParam: LPARAM(if v {
                        ABS_ALWAYSONTOP
                    } else {
                        ABS_AUTOHIDE
                    } as isize),
                };
                let r = SHAppBarMessage(ABM_SETSTATE, &mut d);
                if v {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                } else {
                    // Auto-ocultar solo la deja asomando al borde. Hay que
                    // ocultarla de verdad y sacarla de la pantalla para que el
                    // mouse no la revele.
                    hide_native_now(h);
                }
                crate::config::log(&format!(
                    "taskbar: {cls} setstate={} ret={}",
                    v, r
                ));
            }
        }
    }
    if !v {
        // Garantiza el area de trabajo completa (la barra propia no reserva).
        reset_work_area();
    }
    NATIVE_HIDDEN.store(!v, Ordering::Relaxed);
    crate::config::log(&format!("taskbar: barra nativa visible={v} (ventanas={found})"));
}

/// Oculta la ventana nativa y la manda fuera de pantalla (sin tocar su estado
/// de AppBar), para que el borde del monitor no la haga reaparecer.
unsafe fn hide_native_now(h: HWND) {
    let (_, sh) = screen_size();
    let _ = ShowWindow(h, SW_HIDE);
    let _ = SetWindowPos(
        h,
        None,
        0,
        sh + 400,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW,
    );
}

/// En estilo "bar" registra la barra como AppBar para que las ventanas
/// maximizadas no la toquen. En los demas estilos la quita: las ventanas van
/// detras de la barra y el area de trabajo es completa.
unsafe fn sync_appbar(hwnd: HWND, edge: u8, band: i32) {
    if APPBAR.load(Ordering::Relaxed)
        && AP_EDGE.load(Ordering::Relaxed) == edge
        && AP_BAND.load(Ordering::Relaxed) == band
    {
        return;
    }
    let (sw, sh) = screen_size();
    let mut d = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: 0,
        uEdge: edge as u32,
        rc: RECT::default(),
        lParam: LPARAM(0),
    };
    if !APPBAR.swap(true, Ordering::Relaxed) {
        SHAppBarMessage(ABM_NEW, &mut d);
    }
    d.uEdge = edge as u32;
    d.rc = match edge {
        0 => RECT {
            left: 0,
            top: 0,
            right: band,
            bottom: sh,
        },
        1 => RECT {
            left: 0,
            top: 0,
            right: sw,
            bottom: band,
        },
        2 => RECT {
            left: sw - band,
            top: 0,
            right: sw,
            bottom: sh,
        },
        _ => RECT {
            left: 0,
            top: sh - band,
            right: sw,
            bottom: sh,
        },
    };
    SHAppBarMessage(ABM_SETPOS, &mut d);
    AP_EDGE.store(edge, Ordering::Relaxed);
    AP_BAND.store(band, Ordering::Relaxed);
}

unsafe fn remove_appbar() {
    let hwnd = HWND(BAR.load(Ordering::Relaxed) as *mut _);
    if hwnd.0.is_null() || !APPBAR.swap(false, Ordering::Relaxed) {
        return;
    }
    let mut d = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: 0,
        uEdge: 0,
        rc: RECT::default(),
        lParam: LPARAM(0),
    };
    SHAppBarMessage(ABM_REMOVE, &mut d);
    AP_EDGE.store(255, Ordering::Relaxed);
    AP_BAND.store(-1, Ordering::Relaxed);
}

/// Devuelve el area de trabajo al monitor completo (sin la franja de la taskbar
/// nativa oculta).
unsafe fn reset_work_area() {
    let (sw, sh) = screen_size();
    let mut r = RECT {
        left: 0,
        top: 0,
        right: sw,
        bottom: sh,
    };
    let _ = SystemParametersInfoW(
        SPI_SETWORKAREA,
        0,
        Some(&mut r as *mut _ as *mut core::ffi::c_void),
        SPIF_SENDCHANGE,
    );
}

// ---------------------------------------------------------------------------
// Ventana
// ---------------------------------------------------------------------------

unsafe fn ensure_bar() -> Option<HWND> {
    let stored = BAR.load(Ordering::Relaxed);
    if stored != 0 {
        let h = HWND(stored as *mut _);
        if IsWindow(h).as_bool() {
            return Some(h);
        }
        // La ventana desaparecio (p. ej. el shell se reinicio): recrear.
        crate::config::log("taskbar: ventana de barra invalida, recreando");
        BAR.store(0, Ordering::Relaxed);
    }
    let hinst = match GetModuleHandleW(PCWSTR::null()) {
        Ok(h) => h,
        Err(e) => {
            crate::config::log(&format!("taskbar: GetModuleHandleW fallo {e}"));
            return None;
        }
    };
    let cls = wide(BAR_CLASS);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(cls.as_ptr()),
        ..Default::default()
    };
    let reg = RegisterClassW(&wc);
    if reg == 0 {
        let e = GetLastError();
        if e.0 != 1410 {
            crate::config::log(&format!("taskbar: RegisterClassW fallo {e:?}"));
        }
    }
    let _ = SetLastError(ERROR_SUCCESS);
    let hwnd = match CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        PCWSTR(cls.as_ptr()),
        PCWSTR(cls.as_ptr()),
        WS_POPUP,
        0, 0, 10, 10,
        None,
        None,
        hinst,
        None,
    ) {
        Ok(h) => h,
        Err(e) => {
            crate::config::log(&format!(
                "taskbar: CreateWindowExW fallo {e:?} last={:?}",
                GetLastError()
            ));
            return None;
        }
    };
    BAR.store(hwnd.0 as isize, Ordering::Relaxed);
    let _ = SetTimer(hwnd, TIMER_REFRESH, 1000, None);
    Some(hwnd)
}

unsafe fn hide_bar() {
    remove_appbar();
    reset_work_area();
    let hwnd = HWND(BAR.load(Ordering::Relaxed) as *mut _);
    if !hwnd.0.is_null() {
        let _ = KillTimer(hwnd, TIMER_ANIM);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    ANIM_T0.with(|c| c.set(None));
}

/// Aplica el tema: si la barra propia esta activa, oculta la de Windows y
/// muestra la nuestra. Si esta apagada, devuelve la nativa.
pub unsafe fn apply() {
    let t = theme::get();
    let want = t.taskbar.enabled;
    crate::config::log(&format!("taskbar: apply enabled={want}"));
    if !want {
        SHOWN.store(false, Ordering::Relaxed);
        hide_bar();
        set_native_visible(true);
        return;
    }
    let was = SHOWN.load(Ordering::Relaxed);
    if !was {
        ANIM_T0.with(|c| c.set(Some(Instant::now())));
    }
    SHOWN.store(true, Ordering::Relaxed);
    match ensure_bar() {
        Some(h) => {
            crate::config::log(&format!("taskbar: barra hwnd=0x{:X}", h.0 as isize));
            // La nativa se oculta SOLO cuando la propia ya existe de verdad.
            set_native_visible(false);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            invalidate_apps();
            redraw();
            if !was {
                let _ = SetTimer(h, TIMER_ANIM, 16, None);
            }
        }
        None => {
            // Sin barra propia no se puede dejar al usuario sin ninguna.
            crate::config::log("taskbar: ensure_bar devolvio None, dejo la nativa");
            SHOWN.store(false, Ordering::Relaxed);
            hide_bar();
            set_native_visible(true);
        }
    }
}

/// Redibuja sin recrear la ventana ni reiniciar la animacion (sin parpadeo).
pub unsafe fn refresh() {
    let t = theme::get();
    if !t.taskbar.enabled {
        return;
    }
    if BAR.load(Ordering::Relaxed) == 0 {
        apply();
        return;
    }
    // Reinicia la animacion para que cualquier cambio (animacion, estilo,
    // opacidad...) se vea de inmediato.
    if t.taskbar.anim != "none" {
        ANIM_T0.with(|c| c.set(Some(Instant::now())));
        let h = HWND(BAR.load(Ordering::Relaxed) as *mut _);
        if !h.0.is_null() {
            let _ = SetTimer(h, TIMER_ANIM, 16, None);
        }
    }
    redraw();
}

/// Rect actual de la barra propia (si esta visible).
pub fn rect() -> Option<RECT> {
    if !SHOWN.load(Ordering::Relaxed) || RW.load(Ordering::Relaxed) <= 0 {
        return None;
    }
    let (x, y, w, h) = (
        RX.load(Ordering::Relaxed),
        RY.load(Ordering::Relaxed),
        RW.load(Ordering::Relaxed),
        RH.load(Ordering::Relaxed),
    );
    Some(RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    })
}

/// Borde (0 izq, 1 arriba, 2 der, 3 abajo) y grosor que ocupa la barra desde
/// ese borde, para que otros elementos no se solapen con ella.
pub fn occupied() -> Option<(u8, i32)> {
    if !SHOWN.load(Ordering::Relaxed) {
        return None;
    }
    let e = EDGE.load(Ordering::Relaxed);
    if e > 3 {
        return None;
    }
    Some((e, BAND.load(Ordering::Relaxed)))
}

/// Al cerrar el programa: devuelve la barra nativa.
pub unsafe fn restore() {
    SHOWN.store(false, Ordering::Relaxed);
    hide_bar();
    set_native_visible(true);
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
        WM_TIMER if wp.0 == TIMER_ANIM => {
            redraw();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_HOVER => {
            redraw();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_REFRESH => {
            invalidate_apps();
            // El shell puede volver a mostrar su taskbar; mantenerla oculta.
            if NATIVE_HIDDEN.load(Ordering::Relaxed) {
                let c = wide("Shell_TrayWnd");
                if let Ok(n) = FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()) {
                    if !n.0.is_null() && IsWindowVisible(n).as_bool() {
                        hide_native_now(n);
                    }
                }
            }
            if SHOWN.load(Ordering::Relaxed) {
                let alive = BAR.load(Ordering::Relaxed) != 0
                    && IsWindow(HWND(BAR.load(Ordering::Relaxed) as *mut _)).as_bool();
                if alive {
                    redraw();
                } else {
                    apply();
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = ScreenToClient(hwnd, &mut pt);
            let mut hover = None;
            LAST_ITEMS.with(|items| {
                for (id, r) in items.borrow().iter() {
                    if pt_in(r, pt.x, pt.y) {
                        if let Some(rest) = id.strip_prefix("app:") {
                            hover = rest.parse::<isize>().ok();
                        }
                        break;
                    }
                }
            });
            if HOVER.with(|c| c.get()) != hover {
                HOVER.with(|c| c.set(hover));
                let _ = SetTimer(hwnd, TIMER_HOVER, 16, None);
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            HOVER.with(|c| c.set(None));
            let _ = SetTimer(hwnd, TIMER_HOVER, 16, None);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            hit(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            BAR.store(0, Ordering::Relaxed);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}