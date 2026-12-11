//! Widgets de escritorio: carpetas estilo Android, ajustes de wallpaper y control
//! multimedia. Cada widget es un icono; al pulsarlo se despliega una caja de vidrio
//! transparente. Viven en el mismo proceso que el wallpaper pero en su propio hilo,
//! con su propio bucle de mensajes, para que arrastrarlos vaya fluido.
//!
//! - Anadir archivos a una carpeta: arrastrarlos al icono o a la caja.
//! - Lo que viene del escritorio se oculta alli y reaparece al quitarlo.
//! - Seleccionar: clic. Abrir: doble clic. Quitar: clic derecho. Muchos archivos: rueda del raton.
//! - Las cajas solo se abren con clic; se cierran con un clic fuera o si el mouse
//!   lleva mucho tiempo lejos.
//! - Al soltar un widget cerca de un borde de pantalla se acopla a una barra fija,
//!   centrada en ese borde.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Once, OnceLock};
use std::time::{Duration, Instant};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::{
    GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_SYSTEM, FILE_FLAGS_AND_ATTRIBUTES, INVALID_FILE_ATTRIBUTES,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, FOLDERID_Desktop, FOLDERID_PublicDesktop,
    IShellLinkW, SHChangeNotify, SHGetFileInfoW, SHGetImageList, SHGetKnownFolderPath,
    ShellExecuteW, ShellLink, HDROP, KF_FLAG_DEFAULT, SHCNE_ATTRIBUTES, SHCNE_UPDATEDIR,
    SHCNF_FLUSHNOWAIT, SHCNF_PATHW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGFI_SYSICONINDEX,
};
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItemImageFactory, SHCreateItemFromParsingName,
    SIGDN_FILESYSPATH, SIIGBF_BIGGERSIZEOK,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config;
use crate::win::{screen_size, wide, Canvas};

mod window;
mod dock;
mod files;
mod events;
mod panels;
mod paint;
mod panel_draw;
mod store;
mod perf;

use self::{window::*, dock::*, files::*, events::*, panels::*, paint::*, panel_draw::*, store::*};


const CLASS: &str = "ExCaliburWidget";
const COPYDATA_TAG: usize = 0x4157; // 'AW'
const ROLE_ICON: isize = 1;
const ROLE_BOX: isize = 2;
const TIMER_HIDE: usize = 1;
const RADIUS: f32 = 18.0; // esquinas de la caja
const WM_ADD_FOLDER: u32 = WM_APP + 1;
const WM_RESTORE: u32 = WM_APP + 3;

static CONTROLLER: OnceLock<Option<isize>> = OnceLock::new();

/// Posicion pedida para el proximo widget (x en los 32 bits bajos, y en los altos).
/// i64::MIN = sin posicion.
static ADD_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MIN);

/// Rects de las barras de widgets acopladas (compartido entre hilos).
static WIDGET_BARS: std::sync::Mutex<Vec<(i32, i32, i32, i32)>> = std::sync::Mutex::new(Vec::new());

pub fn set_occupied(list: Vec<(i32, i32, i32, i32)>) {
    if let Ok(mut g) = WIDGET_BARS.lock() {
        *g = list;
    }
}

/// Zonas ocupadas por barras de widgets (para que la config no se solape).
pub fn occupied() -> Vec<RECT> {
    WIDGET_BARS
        .lock()
        .map(|g| {
            g.iter()
                .map(|&(x, y, w, h)| RECT {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                })
                .collect()
        })
        .unwrap_or_default()
}

const ICON: i32 = 64; // tamano del icono de la carpeta
const COLS: i32 = 4;
const ROWS: i32 = 4; // filas visibles como maximo
const CELL: i32 = 92;
const PAD: i32 = 12;
const BIG: i32 = 48; // icono dentro de la caja
const SHIL_EXTRALARGE: i32 = 2; // 48 px
const SHIL_JUMBO: i32 = 4; // 256 px

const TIMER_ANIM: usize = 2;
const TIMER_DOCK: usize = 3;
const ROLE_BAR: isize = 3;
const ANIM_MS: f32 = 170.0; // despliegue / repliegue
const AWAY_MS: u64 = 6000; // tiempo con el mouse lejos antes de cerrar la caja
const DOCK_MIN: i32 = 44; // widget en reposo dentro de la barra
const DOCK_MAX: i32 = 64; // widget bajo el mouse
const DOCK_GAP: i32 = 6;
const DOCK_PAD: i32 = 12;
const DOCK_MARGIN: i32 = 4; // separacion con el borde de la pantalla
const DOCK_SNAP: i32 = 32; // distancia al borde para acoplar al soltar
const ICON_MIN: i32 = 44; // tamano minimo/maximo de un widget suelto
const ICON_MAX: i32 = 160;
const GRIP: i32 = 14; // esquina que redimensiona
const POP_MS: f32 = 180.0; // animacion pop-in / pop-out
const PICK_W: i32 = 220;
const PICK_ROW: i32 = 48;
const PICK_TOP: i32 = 46;
const SET_W: i32 = 300;
const TILE: i32 = 60; // miniatura de wallpaper en la caja de ajustes
const TILE_GAP: i32 = 12;
const WP_COLS: i32 = 4;
const TILES_TOP: i32 = 46;
const SL_H: i32 = 52; // alto de cada fila de slider
const THUMB: i32 = 128; // miniatura en cache (cuadrada)
const TRACK_X0: i32 = 24;
const TRACK_W: i32 = 252;
const MEDIA_W: i32 = 252;
const MEDIA_H: i32 = 224;
const SEEK_X0: i32 = 18;
const SEEK_W: i32 = 216;
const SEEK_Y: i32 = 126;
const VOL_X0: i32 = 44; // slider de volumen (pequeno)
const VOL_W: i32 = 110;
const VOL_Y: i32 = 202;
const ART_SZ: i32 = 96; // portada
/// Vidrio del tema: color de fondo de widgets con su opacidad (BGRA premultiplicado).
pub(super) fn glass() -> [u8; 4] {
    let t = crate::theme::get();
    let a = t.widgets.glass_opacity as u32;
    let c = t.colors.widget;
    [
        (c[2] as u32 * a / 255) as u8,
        (c[1] as u32 * a / 255) as u8,
        (c[0] as u32 * a / 255) as u8,
        a as u8,
    ]
}

/// Tipos que se pueden elegir al pulsar el "+" (id, etiqueta).
pub const KINDS: &[(&str, &str)] = &[
    ("folder", "Carpeta"),
    ("settings", "Wallpaper"),
    ("media", "Multimedia"),
    ("clock", "Reloj"),
    ("perf", "Rendimiento"),
];

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Folder,
    Settings,
    Picker, // cuadrado con "+": al pulsarlo se elige el tipo
    Media,  // control de musica / video
    Clock,
    Perf,   // uso de CPU, RAM y GPU
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Folder => "folder",
            Kind::Settings => "settings",
            Kind::Picker => "picker",
            Kind::Media => "media",
            Kind::Clock => "clock",
            Kind::Perf => "perf",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "folder" => Some(Kind::Folder),
            "clock" => Some(Kind::Clock),
            "perf" => Some(Kind::Perf),
            "settings" | "wallpaper" => Some(Kind::Settings),
            "picker" | "add" => Some(Kind::Picker),
            "media" | "music" => Some(Kind::Media),
            _ => None,
        }
    }

    fn code(self) -> usize {
        match self {
            Kind::Folder => 0,
            Kind::Settings => 1,
            Kind::Picker => 2,
            Kind::Media => 3,
            Kind::Clock => 4,
            Kind::Perf => 5,
        }
    }

    fn from_code(c: usize) -> Kind {
        match c {
            1 => Kind::Settings,
            2 => Kind::Picker,
            3 => Kind::Media,
            4 => Kind::Clock,
            5 => Kind::Perf,
            _ => Kind::Folder,
        }
    }

    fn remove_label(self) -> &'static str {
        match self {
            Kind::Folder => "Quitar carpeta",
            _ => "Quitar widget",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    fn as_str(self) -> &'static str {
        match self {
            Edge::Left => "left",
            Edge::Right => "right",
            Edge::Top => "top",
            Edge::Bottom => "bottom",
        }
    }
    fn parse(s: &str) -> Option<Edge> {
        match s {
            "left" => Some(Edge::Left),
            "right" => Some(Edge::Right),
            "top" => Some(Edge::Top),
            "bottom" => Some(Edge::Bottom),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Anim {
    start: Instant,
    opening: bool,
    e0: f32, // progreso (0..1) con el que empezo
}

/// Imagen de la caja ya dibujada, para animarla sin volver a dibujarla.
struct Frame {
    px: Vec<u8>,
    w: i32,
    h: i32,
    x: i32,
    y: i32,
}

#[derive(Clone)]
struct Entry {
    path: String,
    big: Arc<Vec<u8>>, // BGRA premultiplicado, BIG x BIG
    hidden: bool,      // lo ocultamos nosotros del escritorio
}

struct Folder {
    icon: HWND,
    panel: HWND,
    entries: Vec<Entry>,
    scroll: i32, // en filas
    selected: Option<usize>,
    pressed: bool, // habia un boton del raton pulsado en la ultima comprobacion
    dock: Option<Edge>, // acoplada a un borde de la pantalla
    order: i32,         // posicion dentro de la barra
    size: i32,          // lado actual del icono (cambia en la barra)
    free: i32,          // lado cuando esta suelto en el escritorio (redimensionable)
    kind: Kind,
    anim: Option<Anim>,
    frame: Option<Arc<Frame>>,
    pe: f32, // progreso actual del despliegue (0 cerrada, 1 abierta)
    leave: Option<Instant>, // desde cuando el mouse esta fuera
}

#[derive(Clone, Copy)]
struct Drag {
    hwnd: HWND,
    cx: i32,
    cy: i32,
    wx: i32,
    wy: i32,
    ws: i32,     // lado original (para redimensionar)
    corner: i32, // 0 ninguna, 1 sup-izq, 2 sup-der, 3 inf-izq, 4 inf-der
    moved: bool,
}

thread_local! {
    static FOLDERS: RefCell<Vec<Folder>> = RefCell::new(Vec::new());
    static DRAG: Cell<Option<Drag>> = Cell::new(None);
    static MENU_OPEN: Cell<bool> = Cell::new(false);
    static BARS: RefCell<Vec<((Edge, isize), HWND)>> = RefCell::new(Vec::new());
    static CTL: Cell<isize> = Cell::new(0);
    static SLIDER: Cell<Option<(HWND, u8)>> = Cell::new(None);
    static THUMBS: RefCell<Vec<(String, Arc<Vec<u8>>)>> = RefCell::new(Vec::new());
}

// Ojo: ShowWindow, SetWindowPos, DestroyWindow, etc. reentran en `wndproc`, asi
// que nunca se llaman con FOLDERS prestado.

/// Ejecuta `f` sobre la carpeta duena de `hwnd` (icono o caja).
fn with_folder<R>(hwnd: HWND, f: impl FnOnce(&mut Folder) -> R) -> Option<R> {
    FOLDERS.with(|s| {
        s.borrow_mut()
            .iter_mut()
            .find(|x| x.icon == hwnd || x.panel == hwnd)
            .map(f)
    })
}

// ---------------------------------------------------------------------------
// Limites por tipo de widget
// ---------------------------------------------------------------------------

/// Maximo de widgets de cada tipo (None = sin limite).
fn limit(kind: Kind) -> Option<usize> {
    match kind {
        Kind::Settings | Kind::Media | Kind::Clock | Kind::Perf => Some(1),
        _ => None,
    }
}

fn count_kind(kind: Kind) -> usize {
    FOLDERS.with(|s| s.borrow().iter().filter(|f| f.kind == kind).count())
}

fn can_add(kind: Kind) -> bool {
    limit(kind).map_or(true, |m| count_kind(kind) < m)
}

/// Tipos que el "+" todavia puede ofrecer.
fn picker_kinds() -> Vec<(&'static str, &'static str)> {
    KINDS
        .iter()
        .copied()
        .filter(|(id, _)| Kind::parse(id).map_or(false, can_add))
        .collect()
}

// ---------------------------------------------------------------------------
// API publica
// ---------------------------------------------------------------------------

/// Arranca el hilo de los widgets (solo la primera vez) y restaura las carpetas.
pub fn init() {
    controller();
}

/// Al salir: devuelve al escritorio todo lo oculto. `widgets.json` no cambia, asi
/// que al volver a abrir la app se oculta otra vez.
pub fn shutdown() {
    let (_, hidden) = load();
    unsafe { show_all(&hidden) };
}

unsafe fn restore_all() {
    let paths: Vec<String> = FOLDERS.with(|s| {
        s.borrow()
            .iter()
            .flat_map(|f| f.entries.iter().filter(|e| e.hidden).map(|e| e.path.clone()))
            .collect()
    });
    show_all(&paths);
}

/// Anade un widget vacio en la posicion por defecto.
pub fn add(kind: Kind) {
    add_at(kind, None);
}

/// Anade un widget; con `at` queda centrado en ese punto de la pantalla.
pub fn add_at(kind: Kind, at: Option<(i32, i32)>) {
    if let Some(c) = controller() {
        let packed = match at {
            Some((x, y)) => ((y as i64) << 32) | (x as u32 as i64),
            None => i64::MIN,
        };
        ADD_AT.store(packed, std::sync::atomic::Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(HWND(c as *mut _), WM_ADD_FOLDER, WPARAM(kind.code()), LPARAM(0));
        }
    }
}

/// Ventana oculta del hilo de widgets, para mandarle ordenes desde otros hilos.
fn controller() -> Option<isize> {
    *CONTROLLER.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || unsafe { run(tx) });
        rx.recv().ok()
    })
}

unsafe fn run(ready: mpsc::Sender<isize>) {
    // SHGetFileInfoW necesita COM para algunos iconos (accesos directos, etc.)
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let Some(ctl) = create_win(0, WS_EX_TOOLWINDOW, 0, 0, 0, 0) else {
        config::log("no pude arrancar los widgets");
        return;
    };
    let _ = ready.send(ctl.0 as isize);

    CTL.with(|c| c.set(ctl.0 as isize));
    let (folders, hidden) = load();
    let mut any_dock = false;
    for s in folders {
        // ignora duplicados guardados de widgets con limite
        if !can_add(s.kind) {
            continue;
        }
        if let Some(hwnd) = create_folder(s.x, s.y, s.size, s.kind) {
            if s.dock.is_some() {
                let (dock, order) = (s.dock, s.order);
                with_folder(hwnd, |f| {
                    f.dock = dock;
                    f.order = order;
                    f.size = DOCK_MIN;
                });
                let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                any_dock = true;
            }
            let animate = s.dock.is_none();
            add_files(hwnd, s.files, &hidden);
            if window_kind(s.kind) && s.dock.is_none() {
                enter_window_mode_xy(hwnd, s.x, s.y); // ventana suelta: sin boton
            } else {
                reveal(hwnd, animate);
            }
        }
    }
    if any_dock {
        start_dock_timer();
    }
    save();

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

unsafe fn add_folder(kind: Kind) {
    if !can_add(kind) {
        config::log("limite de ese widget alcanzado");
        return;
    }
    let packed = ADD_AT.swap(i64::MIN, std::sync::atomic::Ordering::Relaxed);
    let at = (packed != i64::MIN).then(|| (packed as i32, (packed >> 32) as i32));

    let (sw, _) = screen_size();
    let n = FOLDERS.with(|s| s.borrow().len()) as i32;
    // tamano del widget: la ventana entera si es de tipo ventana, el cuadrado si no
    let (bw, bh) = if window_kind(kind) { box_size(kind, 0) } else { (ICON, ICON) };
    let (x, y) = match at {
        Some((px, py)) => clamp(px - bw / 2, py - bh / 2, bw, bh),
        None => (sw - bw - 40, 60 + n * (ICON + 16)),
    };
    if let Some(h) = create_folder(x, y, ICON, kind) {
        if window_kind(kind) {
            enter_window_mode_xy(h, x, y);
        } else {
            reveal(h, true);
        }
        save();
    } else {
        config::log("no pude crear el widget");
    }
}

/// Lado del proceso lanzado desde el menu del escritorio: le pide a la instancia
/// en ejecucion que anada el widget. Si no hay ninguna, arranca una (restaura el
/// wallpaper guardado) y espera a que tenga su ventana de control.
pub fn request_add(kind: &str) {
    if Kind::parse(kind).is_none() {
        config::log(&format!("widget desconocido: {kind}"));
        return;
    }
    unsafe {
        let mut target = crate::win::our_window();
        if target.is_none() {
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).spawn();
            }
            let t = Instant::now();
            while target.is_none() && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(100));
                target = crate::win::our_window();
            }
        }
        let Some(hwnd) = target else {
            config::log("no hay instancia en ejecucion (hace falta un wallpaper activo)");
            return;
        };
        let data = kind.as_bytes();
        let cds = COPYDATASTRUCT {
            dwData: COPYDATA_TAG,
            cbData: data.len() as u32,
            lpData: data.as_ptr() as *mut _,
        };
        let _ = SendMessageW(hwnd, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize));
    }
}

/// Llamada desde el wndproc de la ventana de control (win.rs) al recibir WM_COPYDATA.
pub unsafe fn on_copydata(lp: LPARAM) {
    let cds = lp.0 as *const COPYDATASTRUCT;
    if cds.is_null() {
        return;
    }
    let cds = &*cds;
    if cds.dwData != COPYDATA_TAG || cds.lpData.is_null() {
        return;
    }
    let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
    if let Ok(s) = std::str::from_utf8(bytes) {
        if let Some(kind) = Kind::parse(s.trim()) {
            // viene del menu del escritorio: el widget aparece donde esta el mouse
            let mut pt = POINT::default();
            let at = GetCursorPos(&mut pt).ok().map(|_| (pt.x, pt.y));
            add_at(kind, at);
        }
    }
}