//! Ajustes del programa (settings.json clasicos) y ventana de configuracion
//! custom: transparente, con pestañas General / Barra / Widgets / Tema.
//!
//! La pestaña Barra muestra todo a la vez en tres columnas (Barra / Medidas /
//! Botones y apps), sin selecciones ni sub-menus.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Once;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::theme::{self, Theme};
use crate::ui::{self, Surface};
use crate::win::wide;

// ---------------------------------------------------------------------------
// Almacenamiento clasico (settings.json)
// ---------------------------------------------------------------------------

fn path() -> PathBuf {
    crate::config::dir().join("settings.json")
}

fn load() -> serde_json::Value {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

fn save_key(key: &str, v: bool) {
    let mut s = load();
    s[key] = serde_json::json!(v);
    let _ = std::fs::create_dir_all(crate::config::dir());
    let _ = std::fs::write(path(), s.to_string());
}

fn get_bool(key: &str, default: bool) -> bool {
    load().get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

/// Por defecto la papelera se oculta.
pub fn hide_recycle_bin() -> bool {
    get_bool("hide_recycle_bin", true)
}

pub fn set_hide_recycle_bin(v: bool) {
    save_key("hide_recycle_bin", v);
}

/// Buscar actualizaciones automaticamente (al arrancar y cada 12 h).
pub fn auto_update() -> bool {
    get_bool("auto_update", true)
}

pub fn set_auto_update(v: bool) {
    save_key("auto_update", v);
}

/// Pide (desde cualquier hilo) que la ventana de Ajustes se redibuje.
pub fn refresh() {
    let h = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if !h.0.is_null() {
        unsafe {
            let _ = PostMessageW(h, WM_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

static HOVER: AtomicBool = AtomicBool::new(true);
static HOVER_INIT: Once = Once::new();

pub fn hover_open() -> bool {
    HOVER_INIT.call_once(|| HOVER.store(get_bool("hover_open", true), Ordering::Relaxed));
    HOVER.load(Ordering::Relaxed)
}

pub fn set_hover_open(v: bool) {
    HOVER_INIT.call_once(|| {});
    HOVER.store(v, Ordering::Relaxed);
    save_key("hover_open", v);
}

// ---------------------------------------------------------------------------
// Ventana custom
// ---------------------------------------------------------------------------

const W: i32 = 900;
const H: i32 = 640;
const CLASS: &str = "ExCaliburSettingsCfg";
/// Redibujar (lo publica `refresh()` desde otros hilos, p. ej. el updater).
const WM_REFRESH: u32 = WM_APP + 10;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Hay un dialogo de archivo abierto: no cerrar por perder el foco.
static MODAL: AtomicBool = AtomicBool::new(false);

const TABS: &[&str] = &["General", "Barra", "Lanzador", "Widgets", "Atajos", "Tema"];

#[derive(Clone, Copy, PartialEq)]
enum Slider {
    Margin,
    Thickness,
    Radius,
    Opacity,
    Gap,
    GroupGap,
    Length,
    AppSize,
    AppGap,
    WOpacity,
    WRadius,
    WSize,
    LWidth,
    LRows,
    LRowH,
    LFont,
    LRadius,
    LOpacity,
    LTop,
    R,
    G,
    B,
}

#[derive(Clone)]
enum Action {
    Tab(usize),
    Close,
    ToggleBin,
    ToggleHover,
    ToggleStartup,
    ToggleAutoUpdate,
    UpdateCheck,
    UpdateInstall,
    ToggleBar,
    ToggleApps,
    ToggleHoverAnim,
    ToggleMinimize,
    ToggleOutline,
    ToggleAppsBg,
    ToggleAppsOutline,
    ToggleWOutline,
    ToggleLIcons,
    ToggleLOutline,
    Monitor(usize),
    Preset(usize),
    Style(usize),
    Edge(usize),
    Align(usize),
    MenuAlign(usize),
    AppsAlign(usize),
    ItemToggle(usize),
    ColorSel(usize),
    Slider(Slider),
    OpenApps,
    CaptureKey,
    ResetKey,
    Import,
    Export,
    Reset,
    None,
}

#[derive(Clone)]
struct Region {
    rect: RECT,
    action: Action,
}

thread_local! {
    static TAB: Cell<usize> = Cell::new(0);
    static REGIONS: RefCell<Vec<Region>> = RefCell::new(Vec::new());
    static DRAG: Cell<Option<Slider>> = Cell::new(None);
    static COLOR_SEL: Cell<usize> = Cell::new(0);
    /// Esperando una combinacion de teclas para el atajo del lanzador.
    static CAPTURE: Cell<bool> = Cell::new(false);
}

// ---------------------------------------------------------------------------
// Helpers de dibujo
// ---------------------------------------------------------------------------

const FLAGS_L: DRAW_TEXT_FORMAT =
    DRAW_TEXT_FORMAT(DT_LEFT.0 | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0);
const FLAGS_C: DRAW_TEXT_FORMAT =
    DRAW_TEXT_FORMAT(DT_CENTER.0 | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0);

fn rf(s: &Surface, x: i32, y: i32, rw: i32, rh: i32, rad: f32, color: [u8; 3], a: u8) {
    ui::rounded_fill(s.px(), s.w(), s.h(), x, y, rw, rh, rad, color, a);
}
fn rr(s: &Surface, x: i32, y: i32, rw: i32, rh: i32, rad: f32, a: u32) {
    ui::rounded_ring(s.px(), s.w(), s.h(), x, y, rw, rh, rad, 1.5, a);
}
#[allow(dead_code)]
fn rr_color(s: &Surface, x: i32, y: i32, rw: i32, rh: i32, rad: f32, thick: f32, a: u32, c: [u8; 3]) {
    ui::rounded_ring_colored(s.px(), s.w(), s.h(), x, y, rw, rh, rad, thick, a, c);
}
fn fr(s: &Surface, x: i32, y: i32, rw: i32, rh: i32, a: u32) {
    ui::fill_rect(s.px(), s.w(), s.h(), x, y, rw, rh, a);
}

fn label(s: &Surface, x: i32, y: i32, text: &str, px: i32) {
    s.text(
        text,
        RECT {
            left: x,
            top: y - 12,
            right: W - 24,
            bottom: y + 12,
        },
        px,
        FLAGS_L,
    );
}

fn item_name(id: &str) -> &str {
    theme::ITEM_LABELS
        .iter()
        .find(|(i, _)| *i == id)
        .map_or(id, |(_, l)| *l)
}

fn button(
    s: &Surface,
    reg: &mut Vec<Region>,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    text: &str,
    action: Action,
) {
    rf(s, x, y, rw, rh, 10.0, [255, 255, 255], 44);
    rr(s, x, y, rw, rh, 10.0, 60);
    s.text(
        text,
        RECT {
            left: x,
            top: y,
            right: x + rw,
            bottom: y + rh,
        },
        14,
        FLAGS_C,
    );
    reg.push(Region {
        rect: RECT {
            left: x,
            top: y,
            right: x + rw,
            bottom: y + rh,
        },
        action,
    });
}

fn pill(s: &Surface, on: bool, x: i32, y: i32) {
    let (w, h) = (46, 24);
    rf(
        s,
        x,
        y,
        w,
        h,
        12.0,
        [255, 255, 255],
        if on { 190 } else { 60 },
    );
    ui::disc(
        s.px(),
        s.w(),
        s.h(),
        if on { x + 34 } else { x + 12 },
        y + h / 2,
        9.0,
        240,
    );
}

fn row_toggle(
    s: &Surface,
    reg: &mut Vec<Region>,
    x: i32,
    right: i32,
    y: i32,
    text: &str,
    on: bool,
    action: Action,
) {
    let bx = right - 46;
    s.text(
        text,
        RECT {
            left: x,
            top: y - 12,
            right: bx - 8,
            bottom: y + 12,
        },
        13,
        FLAGS_L,
    );
    pill(s, on, bx, y - 12);
    reg.push(Region {
        rect: RECT {
            left: x,
            top: y - 16,
            right,
            bottom: y + 16,
        },
        action,
    });
}

fn seg(
    s: &Surface,
    reg: &mut Vec<Region>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    labels: &[&str],
    actions: Vec<Action>,
    sel: usize,
) {
    let n = labels.len().max(1) as i32;
    let cw = w / n;
    for (i, lab) in labels.iter().enumerate() {
        let sx = x + i as i32 * cw;
        let sw = if i as i32 == n - 1 { x + w - sx } else { cw };
        rf(
            s,
            sx + 1,
            y,
            sw - 2,
            h,
            8.0,
            [255, 255, 255],
            if i == sel { 120 } else { 30 },
        );
        s.text(
            lab,
            RECT {
                left: sx,
                top: y,
                right: sx + sw,
                bottom: y + h,
            },
            12,
            FLAGS_C,
        );
        if let Some(a) = actions.get(i) {
            reg.push(Region {
                rect: RECT {
                    left: sx,
                    top: y,
                    right: sx + sw,
                    bottom: y + h,
                },
                action: a.clone(),
            });
        }
    }
}

/// Selector con titulo encima (ahorra repetir label + seg en cada sitio).
fn seg_row(
    s: &Surface,
    reg: &mut Vec<Region>,
    x: i32,
    y: i32,
    w: i32,
    title: &str,
    labels: &[&str],
    actions: Vec<Action>,
    sel: usize,
) {
    label(s, x, y, title, 12);
    seg(s, reg, x, y + 12, w, 28, labels, actions, sel);
}

fn slider_row(
    s: &Surface,
    reg: &mut Vec<Region>,
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    val: f32,
    action: Action,
) {
    s.text(
        text,
        RECT {
            left: x,
            top: y - 20,
            right: x + w,
            bottom: y - 2,
        },
        12,
        FLAGS_L,
    );
    let ty = y + 8;
    fr(s, x, ty - 2, w, 4, 60);
    let fw = (w as f32 * val.clamp(0.0, 1.0)) as i32;
    fr(s, x, ty - 2, fw, 4, 200);
    ui::disc(s.px(), s.w(), s.h(), x + fw, ty, 8.0, 255);
    reg.push(Region {
        rect: RECT {
            left: x,
            top: ty - 12,
            right: x + w,
            bottom: ty + 12,
        },
        action,
    });
}

fn chip(
    s: &Surface,
    reg: &mut Vec<Region>,
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    on: bool,
    action: Action,
) {
    rf(
        s,
        x,
        y,
        w,
        26,
        8.0,
        [255, 255, 255],
        if on { 120 } else { 26 },
    );
    s.text(
        text,
        RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 26,
        },
        12,
        FLAGS_C,
    );
    reg.push(Region {
        rect: RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 26,
        },
        action,
    });
}

/// Panel redondeado que agrupa opciones, con titulo.
fn card(s: &Surface, x: i32, y: i32, w: i32, h: i32, title: &str) {
    rf(s, x, y, w, h, 16.0, [255, 255, 255], 12);
    rr(s, x, y, w, h, 16.0, 28);
    if !title.is_empty() {
        label(s, x + 18, y + 24, title, 15);
    }
}

fn header(s: &Surface, reg: &mut Vec<Region>) {
    let gx = 34;
    let gy = 30;
    ui::ring(s.px(), s.w(), s.h(), gx, gy, 7.0, 3.0, 220);
    for k in 0..8 {
        let a = k as f32 / 8.0 * std::f32::consts::TAU;
        ui::disc(
            s.px(),
            s.w(),
            s.h(),
            gx + (10.0 * a.cos()) as i32,
            gy + (10.0 * a.sin()) as i32,
            2.0,
            220,
        );
    }
    s.text(
        "EX-Calibur",
        RECT {
            left: 52,
            top: 16,
            right: 300,
            bottom: 44,
        },
        17,
        FLAGS_L,
    );
    let (cx, cy) = (W - 30, 30);
    for d in -7..=7 {
        fr(s, cx + d, cy + d, 2, 2, 230);
        fr(s, cx + d, cy - d, 2, 2, 230);
    }
    reg.push(Region {
        rect: RECT {
            left: W - 46,
            top: 12,
            right: W - 12,
            bottom: 46,
        },
        action: Action::Close,
    });
}

fn tabs(s: &Surface, reg: &mut Vec<Region>, cur: usize) {
    rf(s, 12, 8, 140, H - 16, 18.0, [255, 255, 255], 14);
    for (i, t) in TABS.iter().enumerate() {
        let y = 62 + i as i32 * 46;
        if i == cur {
            rf(s, 20, y, 124, 38, 12.0, [255, 255, 255], 40);
            rr(s, 20, y, 124, 38, 12.0, 70);
        }
        s.text(
            t,
            RECT {
                left: 34,
                top: y,
                right: 144,
                bottom: y + 38,
            },
            14,
            FLAGS_L,
        );
        reg.push(Region {
            rect: RECT {
                left: 16,
                top: y,
                right: 146,
                bottom: y + 38,
            },
            action: Action::Tab(i),
        });
    }
}

// ---------------------------------------------------------------------------
// Redraw
// ---------------------------------------------------------------------------

unsafe fn redraw() {
    let hwnd = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if hwnd.0.is_null() {
        return;
    }
    let t = theme::get();
    let cur = TAB.with(|c| c.get());
    let Some(mut s) = Surface::new(W, H) else {
        return;
    };
    s.text_color = t.colors.text;
    ui::clear(s.px(), [0, 0, 0, 0]);
    rf(&s, 0, 0, W, H, 22.0, t.colors.window, 235);
    rr(&s, 0, 0, W, H, 22.0, 80);

    let mut reg: Vec<Region> = Vec::new();
    header(&s, &mut reg);
    tabs(&s, &mut reg, cur);
    draw_content(&s, &mut reg, &t, cur);

    REGIONS.with(|r| *r.borrow_mut() = reg);
    s.finish(hwnd, None, 255);
}

fn draw_content(s: &Surface, reg: &mut Vec<Region>, t: &Theme, cur: usize) {
    match cur {
        0 => tab_general(s, reg, t),
        1 => tab_bar(s, reg, t),
        2 => tab_launcher(s, reg, t),
        3 => tab_widgets(s, reg, t),
        4 => tab_keys(s, reg),
        _ => tab_theme(s, reg, t),
    }
}

// ------------------------------------------------------------------ General

fn tab_general(s: &Surface, reg: &mut Vec<Region>, t: &Theme) {
    let x = 180;
    let right = W - 20;
    card(s, x, 62, right - x, 214, "Escritorio");
    row_toggle(
        s,
        reg,
        x + 18,
        right - 18,
        120,
        "Mostrar la papelera de reciclaje",
        t.general.show_bin,
        Action::ToggleBin,
    );
    row_toggle(
        s,
        reg,
        x + 18,
        right - 18,
        164,
        "Abrir paneles al pasar el mouse",
        t.general.hover_open,
        Action::ToggleHover,
    );
    row_toggle(
        s,
        reg,
        x + 18,
        right - 18,
        208,
        "Iniciar EX-Calibur con Windows",
        crate::reg::autostart_enabled(),
        Action::ToggleStartup,
    );
    label(
        s,
        x + 18,
        250,
        "Al activar la barra propia se oculta la de Windows.",
        12,
    );
    update_card(s, reg, x, right, 296);
    label(s, x, 520, "Los cambios se guardan al instante.", 12);
}

/// Version instalada, estado de la busqueda y boton de actualizar.
fn update_card(s: &Surface, reg: &mut Vec<Region>, x: i32, right: i32, y: i32) {
    use crate::updater::{self, State};
    card(s, x, y, right - x, 190, "Actualizaciones");
    label(
        s,
        x + 18,
        y + 54,
        &format!("Versión instalada: {}", updater::VERSION),
        13,
    );
    let (msg, btn, action) = match updater::state() {
        State::Idle => (
            "Aún no se ha comprobado.".to_string(),
            "Buscar actualizaciones",
            Action::UpdateCheck,
        ),
        State::Checking => ("Buscando…".to_string(), "Buscando…", Action::None),
        State::UpToDate => (
            "Tienes la última versión.".to_string(),
            "Buscar actualizaciones",
            Action::UpdateCheck,
        ),
        State::Available(r) => (
            format!("Hay una versión nueva: {}", r.version),
            "Actualizar ahora",
            Action::UpdateInstall,
        ),
        State::Downloading => (
            format!("Descargando… {}%", updater::progress()),
            "Descargando…",
            Action::None,
        ),
        State::Installing => (
            "Instalando: EX-Calibur se reiniciará solo…".to_string(),
            "Instalando…",
            Action::None,
        ),
        State::Error(e) => (
            format!("No se pudo actualizar: {e}"),
            "Reintentar",
            Action::UpdateCheck,
        ),
    };
    label(s, x + 18, y + 80, &msg, 12);
    button(s, reg, x + 18, y + 100, 210, 34, btn, action);
    row_toggle(
        s,
        reg,
        x + 18,
        right - 18,
        y + 160,
        "Buscar actualizaciones automáticamente",
        auto_update(),
        Action::ToggleAutoUpdate,
    );
}

// -------------------------------------------------------------------- Barra

fn tab_bar(s: &Surface, reg: &mut Vec<Region>, t: &Theme) {
    let top = 62;
    let ch = H - top - 16;
    let gap = 16;
    let cw = (W - 20 - 180 - 2 * gap) / 3;
    let (c1, c2, c3) = (180, 180 + cw + gap, 180 + 2 * (cw + gap));
    let iw = cw - 32; // ancho interior de cada tarjeta
    let tb = &t.taskbar;

    // ---------------------------------------------------------- columna 1
    card(s, c1, top, cw, ch, "Barra");
    let x = c1 + 16;
    row_toggle(
        s,
        reg,
        x,
        x + iw,
        top + 58,
        "Barra propia",
        tb.enabled,
        Action::ToggleBar,
    );
    let styles = ["bar", "floating", "icons", "groups"];
    let st = styles.iter().position(|v| *v == tb.style).unwrap_or(3);
    seg_row(
        s,
        reg,
        x,
        top + 96,
        iw,
        "Estilo",
        &["Barra", "Flot.", "Iconos", "Grupos"],
        (0..4).map(Action::Style).collect(),
        st,
    );
    let edges = ["bottom", "top", "left", "right"];
    let e = edges.iter().position(|v| *v == tb.edge).unwrap_or(0);
    seg_row(
        s,
        reg,
        x,
        top + 156,
        iw,
        "Borde de la pantalla",
        &["Abajo", "Arriba", "Izq", "Der"],
        (0..4).map(Action::Edge).collect(),
        e,
    );
    let al = ["start", "center", "end"]
        .iter()
        .position(|v| *v == tb.align)
        .unwrap_or(1);
    seg_row(
        s,
        reg,
        x,
        top + 216,
        iw,
        "Posición en el borde",
        &["Inicio", "Centro", "Fin"],
        (0..3).map(Action::Align).collect(),
        al,
    );
    row_toggle(
        s,
        reg,
        x,
        x + iw,
        top + 286,
        "Outline",
        tb.outline,
        Action::ToggleOutline,
    );

    // ---------------------------------------------------------- columna 2
    card(s, c2, top, cw, ch, "Medidas");
    let x = c2 + 16;
    let rows: [(Slider, String); 9] = [
        (Slider::Length, format!("Longitud  {}%", tb.length)),
        (Slider::Thickness, format!("Alto  {}px", tb.thickness)),
        (Slider::Radius, format!("Radio  {}px", tb.radius)),
        (Slider::Margin, format!("Margen  {}px", tb.margin)),
        (Slider::Opacity, format!("Opacidad  {}", tb.opacity)),
        (Slider::Gap, format!("Separación de botones  {}px", tb.gap)),
        (Slider::GroupGap, format!("Separación de grupos  {}px", tb.group_gap)),
        (Slider::AppSize, format!("Tamaño de apps  {}px", tb.app_size)),
        (Slider::AppGap, format!("Separación de apps  {}px", tb.app_gap)),
    ];
    for (i, (k, text)) in rows.iter().enumerate() {
        slider_row(
            s,
            reg,
            x,
            top + 66 + i as i32 * 54,
            iw,
            text,
            ratio(t, *k),
            Action::Slider(*k),
        );
    }

    // ---------------------------------------------------------- columna 3
    card(s, c3, top, cw, ch, "Botones y apps");
    let x = c3 + 16;
    label(s, x, top + 56, "Botones visibles", 12);
    let chip_w = (iw - 12) / 3;
    for (i, it) in tb.items.iter().enumerate() {
        chip(
            s,
            reg,
            x + i as i32 * (chip_w + 6),
            top + 68,
            chip_w,
            item_name(&it.id),
            it.visible,
            Action::ItemToggle(i),
        );
    }
    let ma = ["start", "center", "end"]
        .iter()
        .position(|v| *v == tb.menu_align)
        .unwrap_or(0);
    seg_row(
        s,
        reg,
        x,
        top + 120,
        iw,
        "Alineación de los botones",
        &["Inicio", "Centro", "Fin"],
        (0..3).map(Action::MenuAlign).collect(),
        ma,
    );

    label(s, x, top + 196, "Apps abiertas", 12);
    fr(s, x, top + 208, iw, 1, 40);
    let toggles: [(&str, bool, Action); 5] = [
        ("Mostrar apps", tb.show_apps, Action::ToggleApps),
        ("Fondo de la caja", tb.apps_bg, Action::ToggleAppsBg),
        ("Outline de la caja", tb.apps_outline, Action::ToggleAppsOutline),
        ("Zoom al hover", tb.hover_anim, Action::ToggleHoverAnim),
        ("Minimizar al clic", tb.minimize_click, Action::ToggleMinimize),
    ];
    for (i, (text, on, action)) in toggles.iter().enumerate() {
        row_toggle(
            s,
            reg,
            x,
            x + iw,
            top + 234 + i as i32 * 32,
            text,
            *on,
            action.clone(),
        );
    }
    let aa = ["start", "center", "end"]
        .iter()
        .position(|v| *v == tb.apps_align)
        .unwrap_or(1);
    seg_row(
        s,
        reg,
        x,
        top + 410,
        iw,
        "Alineación de las apps",
        &["Inicio", "Centro", "Fin"],
        (0..3).map(Action::AppsAlign).collect(),
        aa,
    );
    button(
        s,
        reg,
        x,
        top + 480,
        iw,
        36,
        "Abrir panel de apps",
        Action::OpenApps,
    );
}

// ----------------------------------------------------------------- Lanzador

fn tab_launcher(s: &Surface, reg: &mut Vec<Region>, t: &Theme) {
    let x = 180;
    let right = W - 20;
    let l = &t.launcher;
    card(s, x, 62, right - x, 420, "Medidas del lanzador");
    let rows = [
        (Slider::LWidth, format!("Ancho  {}px", l.width)),
        (Slider::LRows, format!("Resultados visibles  {}", l.rows)),
        (Slider::LRowH, format!("Alto de fila  {}px", l.row_h)),
        (Slider::LFont, format!("Tamaño de texto  {}px", l.font)),
        (Slider::LRadius, format!("Radio  {}px", l.radius)),
        (Slider::LOpacity, format!("Opacidad  {}", l.opacity)),
        (Slider::LTop, format!("Posición vertical  {}%", l.top)),
    ];
    for (i, (k, text)) in rows.iter().enumerate() {
        let y = 124 + i as i32 * 52;
        slider_row(s, reg, x + 18, y, right - x - 36, text, ratio(t, *k), Action::Slider(*k));
    }
    card(s, x, 496, right - x, 128, "");
    let (ix, ir) = (x + 18, right - 18);
    row_toggle(s, reg, ix, ir, 524, "Mostrar iconos", l.icons, Action::ToggleLIcons);
    row_toggle(s, reg, ix, ir, 560, "Borde", l.outline, Action::ToggleLOutline);
    label(s, ix, 600, "Sus colores se eligen en Tema.", 12);
}

// ------------------------------------------------------------------ Widgets

fn tab_widgets(s: &Surface, reg: &mut Vec<Region>, t: &Theme) {
    let x = 180;
    let right = W - 20;
    card(s, x, 62, right - x, 330, "Widgets");
    let ix = x + 18;
    let iw = right - 18 - ix;
    slider_row(
        s,
        reg,
        ix,
        124,
        iw,
        &format!("Opacidad del vidrio  {}", t.widgets.glass_opacity),
        ratio(t, Slider::WOpacity),
        Action::Slider(Slider::WOpacity),
    );
    slider_row(
        s,
        reg,
        ix,
        190,
        iw,
        &format!("Radio  {}px", t.widgets.radius),
        ratio(t, Slider::WRadius),
        Action::Slider(Slider::WRadius),
    );
    slider_row(
        s,
        reg,
        ix,
        256,
        iw,
        &format!("Tamaño  {}px", t.widgets.size),
        ratio(t, Slider::WSize),
        Action::Slider(Slider::WSize),
    );
    row_toggle(
        s,
        reg,
        ix,
        right - 18,
        322,
        "Outline",
        t.widgets.outline,
        Action::ToggleWOutline,
    );
    label(
        s,
        ix,
        364,
        "Fondo, borde y texto de los widgets se eligen en Tema.",
        12,
    );

    card(s, x, 404, right - x, 190, "Reloj");
    let m = &t.monitors;
    let toggles = [
        ("Reloj de 24 horas", m.clock_24h),
        ("Mostrar segundos", m.clock_seconds),
        ("Mostrar fecha", m.clock_date),
    ];
    for (i, (text, on)) in toggles.iter().enumerate() {
        let y = 448 + i as i32 * 32;
        row_toggle(s, reg, ix, right - 18, y, text, *on, Action::Monitor(i));
    }
    let hint = "Reloj y rendimiento: clic derecho en el escritorio > Añadir widget.";
    label(s, ix, 564, hint, 12);
}

// ------------------------------------------------------------------- Atajos

fn tab_keys(s: &Surface, reg: &mut Vec<Region>) {
    let x = 180;
    let right = W - 20;
    let capturing = CAPTURE.with(|c| c.get());
    card(s, x, 62, right - x, 210, "Atajos de teclado");

    let ix = x + 18;
    label(s, ix, 122, "Lanzador de apps", 14);

    let (by, bh) = (140, 40);
    rf(s, ix, by, 260, bh, 10.0, [255, 255, 255], if capturing { 60 } else { 26 });
    rr(s, ix, by, 260, bh, 10.0, if capturing { 220 } else { 70 });
    let shown = if capturing {
        "Presiona la combinación...".to_string()
    } else {
        crate::launcher::keybind().label()
    };
    s.text(
        &shown,
        RECT {
            left: ix,
            top: by,
            right: ix + 260,
            bottom: by + bh,
        },
        14,
        FLAGS_C,
    );
    button(
        s,
        reg,
        ix + 276,
        by,
        100,
        bh,
        if capturing { "Cancelar" } else { "Cambiar" },
        Action::CaptureKey,
    );
    button(s, reg, ix + 388, by, 130, bh, "Restablecer", Action::ResetKey);

    label(s, ix, 212, "Debe incluir Ctrl, Alt o Win. Esc cancela la captura.", 12);
    label(s, ix, 236, "Por defecto: Alt + Enter.", 12);
}

// --------------------------------------------------------------------- Tema

fn tab_theme(s: &Surface, reg: &mut Vec<Region>, t: &Theme) {
    let x = 180;
    let right = W - 20;
    let sel = COLOR_SEL.with(|c| c.get());

    card(s, x, 62, right - x, 170, "Colores");
    for (i, name) in theme::COLOR_LABELS.iter().enumerate() {
        let cw = 124;
        let cx = x + 18 + (i as i32 % 5) * 134;
        let cy = 98 + (i as i32 / 5) * 62;
        rf(s, cx, cy, cw, 32, 8.0, t.colors.get(i), 255);
        rr(s, cx, cy, cw, 32, 8.0, if i == sel { 230 } else { 60 });
        s.text(
            name,
            RECT {
                left: cx,
                top: cy + 34,
                right: cx + cw,
                bottom: cy + 52,
            },
            11,
            FLAGS_C,
        );
        reg.push(Region {
            rect: RECT {
                left: cx,
                top: cy,
                right: cx + cw,
                bottom: cy + 52,
            },
            action: Action::ColorSel(i),
        });
    }

    let c = t.colors.get(sel);
    card(s, x, 242, right - x, 170, "");
    let ix = x + 18;
    let iw = right - 18 - ix;
    rf(s, ix, 252, 90, 28, 8.0, c, 255);
    rr(s, ix, 252, 90, 28, 8.0, 120);
    label(
        s,
        ix + 106,
        266,
        &format!(
            "{}   ·   #{:02X}{:02X}{:02X}",
            theme::COLOR_LABELS.get(sel).copied().unwrap_or(""),
            c[0],
            c[1],
            c[2]
        ),
        13,
    );
    slider_row(
        s,
        reg,
        ix,
        310,
        iw,
        &format!("Rojo  {}", c[0]),
        c[0] as f32 / 255.0,
        Action::Slider(Slider::R),
    );
    slider_row(
        s,
        reg,
        ix,
        350,
        iw,
        &format!("Verde  {}", c[1]),
        c[1] as f32 / 255.0,
        Action::Slider(Slider::G),
    );
    slider_row(
        s,
        reg,
        ix,
        390,
        iw,
        &format!("Azul  {}", c[2]),
        c[2] as f32 / 255.0,
        Action::Slider(Slider::B),
    );

    card(s, x, 420, right - x, 90, "Temas predefinidos");
    for (i, (name, _)) in theme::PRESETS.iter().enumerate() {
        let bx = x + 18 + i as i32 * 111;
        button(s, reg, bx, 458, 103, 36, name, Action::Preset(i));
    }

    card(s, x, 518, right - x, 108, "Tema completo");
    button(s, reg, x + 18, 554, 140, 36, "Importar", Action::Import);
    button(s, reg, x + 172, 554, 140, 36, "Exportar", Action::Export);
    button(s, reg, x + 326, 554, 140, 36, "Restablecer", Action::Reset);
    label(
        s,
        x + 18,
        608,
        "Incluye barra, apps, lanzador, widgets y colores (.json).",
        12,
    );
}

// ---------------------------------------------------------------------------
// Sliders
// ---------------------------------------------------------------------------

fn ratio(t: &Theme, k: Slider) -> f32 {
    match k {
        Slider::Margin => t.taskbar.margin as f32 / 40.0,
        Slider::Thickness => (t.taskbar.thickness - 32) as f32 / 48.0,
        Slider::Radius => t.taskbar.radius as f32 / 30.0,
        Slider::Opacity => t.taskbar.opacity as f32 / 255.0,
        Slider::Gap => t.taskbar.gap as f32 / 24.0,
        Slider::GroupGap => t.taskbar.group_gap as f32 / 40.0,
        Slider::Length => t.taskbar.length as f32 / 100.0,
        Slider::AppSize => (t.taskbar.app_size - 24) as f32 / 48.0,
        Slider::AppGap => t.taskbar.app_gap as f32 / 30.0,
        Slider::WOpacity => t.widgets.glass_opacity as f32 / 255.0,
        Slider::WRadius => t.widgets.radius as f32 / 30.0,
        Slider::WSize => (t.widgets.size - 40) as f32 / 80.0,
        Slider::LWidth => (t.launcher.width - 400) as f32 / 600.0,
        Slider::LRows => (t.launcher.rows - 3) as f32 / 11.0,
        Slider::LRowH => (t.launcher.row_h - 28) as f32 / 28.0,
        Slider::LFont => (t.launcher.font - 12) as f32 / 10.0,
        Slider::LRadius => t.launcher.radius as f32 / 30.0,
        Slider::LOpacity => t.launcher.opacity as f32 / 255.0,
        Slider::LTop => t.launcher.top as f32 / 60.0,
        Slider::R | Slider::G | Slider::B => {
            let sel = COLOR_SEL.with(|c| c.get());
            t.colors.get(sel)[channel(k)] as f32 / 255.0
        }
    }
    .clamp(0.0, 1.0)
}

fn channel(k: Slider) -> usize {
    match k {
        Slider::R => 0,
        Slider::G => 1,
        _ => 2,
    }
}

fn apply_ratio(k: Slider, v: f32) {
    let v = v.clamp(0.0, 1.0);
    theme::update(|t| match k {
        Slider::Margin => t.taskbar.margin = (v * 40.0) as i32,
        Slider::Thickness => t.taskbar.thickness = 32 + (v * 48.0) as i32,
        Slider::Radius => t.taskbar.radius = (v * 30.0) as i32,
        Slider::Opacity => t.taskbar.opacity = (v * 255.0) as u8,
        Slider::Gap => t.taskbar.gap = (v * 24.0) as i32,
        Slider::GroupGap => t.taskbar.group_gap = (v * 40.0) as i32,
        Slider::Length => t.taskbar.length = (v * 100.0) as i32,
        Slider::AppSize => t.taskbar.app_size = 24 + (v * 48.0) as i32,
        Slider::AppGap => t.taskbar.app_gap = (v * 30.0) as i32,
        Slider::WOpacity => t.widgets.glass_opacity = (v * 255.0) as u8,
        Slider::WRadius => t.widgets.radius = (v * 30.0) as i32,
        Slider::WSize => t.widgets.size = 40 + (v * 80.0) as i32,
        Slider::LWidth => t.launcher.width = 400 + (v * 600.0).round() as i32,
        Slider::LRows => t.launcher.rows = 3 + (v * 11.0).round() as i32,
        Slider::LRowH => t.launcher.row_h = 28 + (v * 28.0).round() as i32,
        Slider::LFont => t.launcher.font = 12 + (v * 10.0).round() as i32,
        Slider::LRadius => t.launcher.radius = (v * 30.0).round() as i32,
        Slider::LOpacity => t.launcher.opacity = (v * 255.0) as u8,
        Slider::LTop => t.launcher.top = (v * 60.0).round() as i32,
        Slider::R | Slider::G | Slider::B => {
            let sel = COLOR_SEL.with(|c| c.get());
            t.colors.get_mut(sel)[channel(k)] = (v * 255.0) as u8;
        }
    });
}

// ---------------------------------------------------------------------------
// Interaccion
// ---------------------------------------------------------------------------

fn point(hwnd: HWND) -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = ScreenToClient(hwnd, &mut pt);
    }
    pt
}

fn hit(pt: POINT) -> Option<Action> {
    REGIONS.with(|r| {
        r.borrow()
            .iter()
            .find(|reg| {
                pt.x >= reg.rect.left
                    && pt.x < reg.rect.right
                    && pt.y >= reg.rect.top
                    && pt.y < reg.rect.bottom
            })
            .map(|reg| reg.action.clone())
    })
}

fn set_slider(k: Slider, pt: POINT) {
    let track = REGIONS.with(|r| {
        r.borrow()
            .iter()
            .find(|reg| matches!(reg.action, Action::Slider(s) if s == k))
            .map(|reg| reg.rect)
    });
    let Some(rc) = track else { return };
    let w = (rc.right - rc.left).max(1);
    let v = (pt.x - rc.left) as f32 / w as f32;
    apply_ratio(k, v);
    theme::save();
    unsafe { crate::taskbar::refresh() };
    unsafe { redraw() }
}

/// Aplica un cambio de la barra: guarda y refresca la barra real.
unsafe fn bar_changed() {
    theme::save();
    crate::taskbar::refresh();
}

unsafe fn act(hwnd: HWND, a: Action) {
    match a {
        Action::Close => {
            let _ = DestroyWindow(hwnd);
            return;
        }
        Action::Tab(i) => {
            TAB.with(|c| c.set(i));
        }
        Action::ToggleBin => {
            theme::update(|t| t.general.show_bin = !t.general.show_bin);
            theme::apply_general();
            theme::save();
        }
        Action::ToggleHover => {
            theme::update(|t| t.general.hover_open = !t.general.hover_open);
            theme::apply_general();
            theme::save();
        }
        Action::ToggleStartup => {
            crate::reg::set_autostart(!crate::reg::autostart_enabled());
        }
        Action::ToggleAutoUpdate => {
            set_auto_update(!auto_update());
        }
        Action::UpdateCheck => crate::updater::check(true),
        Action::UpdateInstall => crate::updater::install(),
        Action::ToggleBar => {
            theme::update(|t| t.taskbar.enabled = !t.taskbar.enabled);
            theme::save();
            crate::taskbar::apply();
        }
        Action::ToggleApps => {
            theme::update(|t| t.taskbar.show_apps = !t.taskbar.show_apps);
            bar_changed();
        }
        Action::ToggleHoverAnim => {
            theme::update(|t| t.taskbar.hover_anim = !t.taskbar.hover_anim);
            bar_changed();
        }
        Action::ToggleMinimize => {
            theme::update(|t| t.taskbar.minimize_click = !t.taskbar.minimize_click);
            bar_changed();
        }
        Action::ToggleOutline => {
            theme::update(|t| t.taskbar.outline = !t.taskbar.outline);
            bar_changed();
        }
        Action::ToggleAppsBg => {
            theme::update(|t| t.taskbar.apps_bg = !t.taskbar.apps_bg);
            bar_changed();
        }
        Action::ToggleAppsOutline => {
            theme::update(|t| t.taskbar.apps_outline = !t.taskbar.apps_outline);
            bar_changed();
        }
        Action::ToggleWOutline => {
            theme::update(|t| t.widgets.outline = !t.widgets.outline);
            theme::save();
        }
        Action::ToggleLIcons => {
            theme::update(|t| t.launcher.icons = !t.launcher.icons);
            theme::save();
        }
        Action::ToggleLOutline => {
            theme::update(|t| t.launcher.outline = !t.launcher.outline);
            theme::save();
        }
        Action::Monitor(i) => {
            theme::update(|t| {
                let m = &mut t.monitors;
                let flag = match i {
                    0 => &mut m.clock_24h,
                    1 => &mut m.clock_seconds,
                    _ => &mut m.clock_date,
                };
                *flag = !*flag;
            });
            theme::save();
        }
        Action::Preset(i) => {
            theme::apply_preset(i);
            theme::save();
            crate::taskbar::refresh();
        }
        Action::Style(i) => {
            let v = ["bar", "floating", "icons", "groups"][i.min(3)];
            theme::update(|t| {
                t.taskbar.style = v.into();
                // Al elegir "Grupos" las dos cajas arrancan con fondo.
                if v == "groups" {
                    t.taskbar.apps_bg = true;
                }
            });
            bar_changed();
        }
        Action::Edge(i) => {
            let v = ["bottom", "top", "left", "right"][i.min(3)];
            theme::update(|t| t.taskbar.edge = v.into());
            bar_changed();
        }
        Action::MenuAlign(i) => {
            let v = ["start", "center", "end"][i.min(2)];
            theme::update(|t| t.taskbar.menu_align = v.into());
            bar_changed();
        }
        Action::Align(i) => {
            let v = ["start", "center", "end"][i.min(2)];
            theme::update(|t| t.taskbar.align = v.into());
            bar_changed();
        }
        Action::AppsAlign(i) => {
            let v = ["start", "center", "end"][i.min(2)];
            theme::update(|t| t.taskbar.apps_align = v.into());
            bar_changed();
        }
        Action::ItemToggle(i) => {
            theme::update(|t| {
                if let Some(it) = t.taskbar.items.get_mut(i) {
                    it.visible = !it.visible;
                }
            });
            bar_changed();
        }
        Action::ColorSel(i) => {
            COLOR_SEL.with(|c| c.set(i));
        }
        Action::Slider(_) => {}
        Action::OpenApps => {
            crate::apps_panel::toggle();
        }
        Action::CaptureKey => {
            let now = !CAPTURE.with(|c| c.get());
            CAPTURE.with(|c| c.set(now));
            if now {
                // Sin el atajo global activo, la combinacion llega a esta ventana.
                crate::launcher::suspend_hotkey();
            } else {
                crate::launcher::apply_hotkey();
            }
        }
        Action::ResetKey => {
            CAPTURE.with(|c| c.set(false));
            crate::launcher::set_keybind(crate::launcher::Keybind::default());
            crate::launcher::apply_hotkey();
        }
        Action::Import => {
            if let Some(p) = pick(hwnd, true) {
                if theme::import(&p) {
                    crate::taskbar::apply();
                }
            }
        }
        Action::Export => {
            if let Some(p) = pick(hwnd, false) {
                theme::export(&p);
            }
        }
        Action::Reset => {
            theme::update(|t| *t = Theme::default());
            theme::apply_general();
            theme::save();
            crate::taskbar::apply();
        }
        Action::None => {}
    }
    redraw();
}

/// Una tecla llego mientras se captura el atajo del lanzador.
unsafe fn capture_key(vk: u32) {
    // Solo un modificador: seguir esperando la tecla principal.
    if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5) {
        return;
    }
    if vk == 0x1B {
        CAPTURE.with(|c| c.set(false));
        crate::launcher::apply_hotkey();
        redraw();
        return;
    }
    let down = |k: i32| (GetKeyState(k) as u16 & 0x8000) != 0;
    let kb = crate::launcher::Keybind {
        ctrl: down(0x11),
        alt: down(0x12),
        shift: down(0x10),
        win: down(0x5B) || down(0x5C),
        vk,
    };
    // Sin Ctrl/Alt/Win se secuestraria una tecla normal en todo el sistema.
    if !(kb.ctrl || kb.alt || kb.win) {
        return;
    }
    crate::launcher::set_keybind(kb);
    CAPTURE.with(|c| c.set(false));
    crate::launcher::apply_hotkey();
    redraw();
}

unsafe fn pick(hwnd: HWND, open: bool) -> Option<PathBuf> {
    let mut file = [0u16; 1024];
    let mut filter: Vec<u16> = "Temas EX-Calibur (*.json)\0*.json\0Todos (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut def_ext = wide("json");
    let title = wide(if open {
        "Importar tema"
    } else {
        "Exportar tema"
    });
    let mut ofn = OPENFILENAMEW::default();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = PCWSTR(filter.as_mut_ptr());
    ofn.lpstrFile = PWSTR(file.as_mut_ptr());
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrTitle = PCWSTR(title.as_ptr());
    ofn.lpstrDefExt = PCWSTR(def_ext.as_mut_ptr());
    ofn.Flags = if open {
        OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
    } else {
        OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST
    };
    MODAL.store(true, Ordering::Relaxed);
    let ok = if open {
        GetOpenFileNameW(&mut ofn).as_bool()
    } else {
        GetSaveFileNameW(&mut ofn).as_bool()
    };
    MODAL.store(false, Ordering::Relaxed);
    if !ok {
        return None;
    }
    let end = file.iter().position(|&c| c == 0).unwrap_or(0);
    Some(PathBuf::from(String::from_utf16_lossy(&file[..end])))
}

// ---------------------------------------------------------------------------
// API / wndproc
// ---------------------------------------------------------------------------

fn overlaps(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

/// Busca la primera posicion junto a la barra que no se solape con ella ni con
/// las barras de widgets; si no hay hueco, la de menor solape.
fn place(sw: i32, sh: i32) -> (i32, i32) {
    let margin = 12;
    let bar = crate::taskbar::rect();
    let mut blockers: Vec<RECT> = Vec::new();
    if let Some(r) = bar {
        blockers.push(r);
    }
    blockers.extend(crate::widgets::occupied());

    let mut cands: Vec<(i32, i32)> = Vec::new();
    if let Some(b) = bar {
        let cx = b.left + (b.right - b.left - W) / 2;
        let cy = b.top + (b.bottom - b.top - H) / 2;
        cands.push((cx, b.top - H - margin));
        cands.push((cx, b.bottom + margin));
        cands.push((b.right + margin, cy));
        cands.push((b.left - W - margin, cy));
    }
    cands.push(((sw - W) / 2, (sh - H) / 2));
    cands.push((margin, margin));
    cands.push((sw - W - margin, margin));
    cands.push((margin, sh - H - margin));
    cands.push((sw - W - margin, sh - H - margin));

    let mut best: Option<(i64, i32, i32)> = None;
    for (x, y) in cands {
        let x = x.clamp(0, (sw - W).max(0));
        let y = y.clamp(0, (sh - H).max(0));
        let r = RECT {
            left: x,
            top: y,
            right: x + W,
            bottom: y + H,
        };
        let area: i64 = blockers
            .iter()
            .filter(|b| overlaps(&r, b))
            .map(|b| {
                let ow = (r.right.min(b.right) - r.left.max(b.left)).max(0) as i64;
                let oh = (r.bottom.min(b.bottom) - r.top.max(b.top)).max(0) as i64;
                ow * oh
            })
            .sum();
        if area == 0 {
            return (x, y);
        }
        if best.map_or(true, |(a, _, _)| area < a) {
            best = Some((area, x, y));
        }
    }
    best.map_or(((sw - W) / 2, (sh - H) / 2), |(_, x, y)| (x, y))
}

/// Cierra la ventana si esta abierta.
#[allow(dead_code)]
pub unsafe fn close() {
    let h = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if !h.0.is_null() && IsWindow(h).as_bool() {
        let _ = DestroyWindow(h);
    }
}

/// Abre si esta cerrada; cierra si esta abierta.
pub unsafe fn toggle() {
    let h = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if !h.0.is_null() && IsWindow(h).as_bool() {
        let _ = DestroyWindow(h);
        return;
    }
    open();
}

/// Abre la ventana (o la trae al frente si ya esta abierta).
pub unsafe fn open() {
    let existing = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if !existing.0.is_null() && IsWindow(existing).as_bool() {
        let _ = ShowWindow(existing, SW_RESTORE);
        let _ = SetForegroundWindow(existing);
        return;
    }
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
    let (px, py) = place(sw, sh);
    let title = wide("EX-Calibur - Configuración");
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW,
        PCWSTR(cls.as_ptr()),
        PCWSTR(title.as_ptr()),
        WS_POPUP | WS_VISIBLE,
        px,
        py,
        W,
        H,
        None,
        None,
        hinst,
        None,
    ) else {
        return;
    };
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
    TAB.with(|c| c.set(0));
    CAPTURE.with(|c| c.set(false));
    redraw();
    let _ = SetForegroundWindow(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_REFRESH => {
            redraw();
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let pt = point(hwnd);
            if let Some(a) = hit(pt) {
                match a {
                    Action::Slider(k) => {
                        DRAG.with(|d| d.set(Some(k)));
                        set_slider(k, pt);
                    }
                    other => act(hwnd, other),
                }
            } else if pt.y < 52 {
                let _ = ReleaseCapture();
                let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if wp.0 & 0x0001 != 0 {
                if let Some(k) = DRAG.with(|d| d.get()) {
                    set_slider(k, point(hwnd));
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            DRAG.with(|d| d.set(None));
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) == 0 => {
            if !MODAL.load(Ordering::Relaxed) {
                // Cierre diferido: si el clic viene de la barra, su boton
                // alcanza a alternar la ventana antes de que se cierre.
                let _ = SetTimer(hwnd, 77, 200, None);
            }
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) != 0 => {
            let _ = KillTimer(hwnd, 77);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == 77 => {
            let _ = KillTimer(hwnd, 77);
            if !MODAL.load(Ordering::Relaxed) {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if CAPTURE.with(|c| c.get()) => {
            capture_key(wp.0 as u32);
            LRESULT(0)
        }
        WM_SYSCHAR | WM_SYSKEYUP if CAPTURE.with(|c| c.get()) => LRESULT(0),
        WM_KEYDOWN if wp.0 == 0x1B => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            WINDOW.store(0, Ordering::Relaxed);
            // Si se cerro a medio capturar, devolver el atajo global.
            if CAPTURE.with(|c| c.replace(false)) {
                crate::launcher::apply_hotkey();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}