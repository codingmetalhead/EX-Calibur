//! Tema global: un unico JSON con TODO lo personalizable (barra, apps,
//! widgets y colores). Importar/exportar un tema = leer/escribir este JSON.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

pub const ITEM_LABELS: &[(&str, &str)] = &[
    ("start", "Inicio"),
    ("apps", "Apps"),
    ("gear", "Ajustes"),
];

pub const COLOR_LABELS: &[&str] = &[
    "Barra",
    "Widgets",
    "Outline",
    "Texto",
    "Acento",
    "Ventana",
    "Lanz. fondo",
    "Lanz. texto",
    "Lanz. selec.",
    "Lanz. borde",
];

/// Temas predefinidos: solo cambian colores, en el orden de `COLOR_LABELS`.
/// Todos son oscuros porque la ventana de ajustes usa resaltes blancos.
pub const PRESETS: &[(&str, [u32; 10])] = &[
    ("Clásico", [0x18181C, 0x18181C, 0xFFFFFF, 0xFFFFFF, 0x5A8CFF, 0x121216, 0x121216, 0xFFFFFF, 0x5A8CFF, 0xFFFFFF]),
    ("Nord", [0x2E3440, 0x3B4252, 0x88C0D0, 0xECEFF4, 0x5E81AC, 0x2E3440, 0x2E3440, 0xECEFF4, 0x5E81AC, 0x88C0D0]),
    ("Dracula", [0x282A36, 0x282A36, 0xBD93F9, 0xF8F8F2, 0xFF79C6, 0x21222C, 0x282A36, 0xF8F8F2, 0x6272A4, 0xBD93F9]),
    ("Catppuccin", [0x1E1E2E, 0x181825, 0xCBA6F7, 0xCDD6F4, 0x89B4FA, 0x1E1E2E, 0x1E1E2E, 0xCDD6F4, 0x585B70, 0xCBA6F7]),
    ("Gruvbox", [0x282828, 0x3C3836, 0xD79921, 0xEBDBB2, 0xD65D0E, 0x1D2021, 0x282828, 0xEBDBB2, 0xD65D0E, 0xD79921]),
    ("Carmesí", [0x1A0F12, 0x1A0F12, 0xE0455E, 0xFFECEF, 0xE0455E, 0x140B0E, 0x140B0E, 0xFFECEF, 0x9E2A3F, 0xE0455E]),
];

pub fn apply_preset(i: usize) {
    let Some((_, cols)) = PRESETS.get(i) else {
        return;
    };
    update(|t| {
        for (k, c) in cols.iter().enumerate() {
            *t.colors.get_mut(k) = [(c >> 16) as u8, (c >> 8) as u8, *c as u8];
        }
    });
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemCfg {
    pub id: String,
    pub visible: bool,
    pub order: i32,
    pub size: i32,
}

impl Default for ItemCfg {
    fn default() -> Self {
        ItemCfg {
            id: String::new(),
            visible: true,
            order: 0,
            size: 44,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub show_bin: bool,
    pub hover_open: bool,
}

impl Default for General {
    fn default() -> Self {
        General {
            show_bin: false,
            hover_open: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Colors {
    pub bar: [u8; 3],
    pub widget: [u8; 3],
    pub outline: [u8; 3],
    pub text: [u8; 3],
    pub accent: [u8; 3],
    pub window: [u8; 3],
    pub launcher_bg: [u8; 3],
    pub launcher_text: [u8; 3],
    pub launcher_sel: [u8; 3],
    pub launcher_border: [u8; 3],
}

impl Default for Colors {
    fn default() -> Self {
        Colors {
            bar: [24, 24, 28],
            widget: [24, 24, 28],
            outline: [255, 255, 255],
            text: [255, 255, 255],
            accent: [90, 140, 255],
            window: [18, 18, 22],
            launcher_bg: [18, 18, 22],
            launcher_text: [255, 255, 255],
            launcher_sel: [90, 140, 255],
            launcher_border: [255, 255, 255],
        }
    }
}

impl Colors {
    pub fn get(&self, idx: usize) -> [u8; 3] {
        match idx {
            0 => self.bar,
            1 => self.widget,
            2 => self.outline,
            3 => self.text,
            4 => self.accent,
            5 => self.window,
            6 => self.launcher_bg,
            7 => self.launcher_text,
            8 => self.launcher_sel,
            9 => self.launcher_border,
            _ => self.bar,
        }
    }

    pub fn get_mut(&mut self, idx: usize) -> &mut [u8; 3] {
        match idx {
            0 => &mut self.bar,
            1 => &mut self.widget,
            2 => &mut self.outline,
            3 => &mut self.text,
            4 => &mut self.accent,
            5 => &mut self.window,
            6 => &mut self.launcher_bg,
            7 => &mut self.launcher_text,
            8 => &mut self.launcher_sel,
            9 => &mut self.launcher_border,
            _ => &mut self.bar,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Taskbar {
    pub enabled: bool,
    /// "bar" (continua) | "floating" (una pastilla) | "icons" (fondo por
    /// icono) | "groups" (sub-contenedores por tipo).
    pub style: String,
    pub edge: String,  // "bottom" | "top" | "left" | "right"
    pub length: i32, // 0 = solo iconos, 1..100 = % del borde
    pub align: String, // "start" | "center" | "end"
    pub margin: i32,
    pub thickness: i32,
    pub radius: i32,
    pub outline: bool,
    pub opacity: u8,
    /// Separacion entre botones del sistema (Inicio / Apps / Ajustes).
    pub gap: i32,
    /// Separacion entre el grupo de botones y el grupo de apps.
    pub group_gap: i32,
    pub anim: String, // "pop" | "fade" | "none"
    pub anim_speed: f32,
    pub show_apps: bool,
    pub app_size: i32,
    /// Separacion entre iconos de apps (independiente de `gap`).
    pub app_gap: i32,
    /// Fondo propio de la caja de apps.
    pub apps_bg: bool,
    /// Outline propio de la caja de apps.
    pub apps_outline: bool,
    /// Sector de las apps: "start" | "center" | "end".
    pub apps_align: String,
    /// Sector del grupo de botones del sistema (inicio/apps/ajustes).
    pub menu_align: String,
    /// Escala animada al pasar el mouse por un icono de app.
    pub hover_anim: bool,
    /// Clic en la app que ya tiene el foco = minimizarla.
    pub minimize_click: bool,
    pub items: Vec<ItemCfg>,
    /// Compatibilidad con temas viejos que guardaban el color en la barra.
    #[serde(rename = "color", default, skip_serializing)]
    pub legacy_color: Option<[u8; 3]>,
}

impl Default for Taskbar {
    fn default() -> Self {
        let ids = ["start", "apps", "gear"];
        Taskbar {
            enabled: true,
            style: "groups".into(),
            edge: "bottom".into(),
            length: 0,
            align: "center".into(),
            margin: 8,
            thickness: 48,
            radius: 14,
            outline: true,
            opacity: 190,
            gap: 8,
            group_gap: 10,
            anim: "pop".into(),
            anim_speed: 1.0,
            show_apps: true,
            app_size: 44,
            app_gap: 10,
            apps_bg: true,
            apps_outline: true,
            apps_align: "center".into(),
            menu_align: "start".into(),
            hover_anim: true,
            minimize_click: true,
            items: ids
                .iter()
                .enumerate()
                .map(|(i, id)| ItemCfg {
                    id: (*id).to_string(),
                    visible: true,
                    order: i as i32,
                    size: 44,
                })
                .collect(),
            legacy_color: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetsCfg {
    pub glass_opacity: u8,
    pub radius: i32,
    pub outline: bool,
    pub anim: String,
    pub size: i32,
}

impl Default for WidgetsCfg {
    fn default() -> Self {
        WidgetsCfg {
            glass_opacity: 64,
            radius: 18,
            outline: true,
            anim: "pop".into(),
            size: 64,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherCfg {
    pub width: i32,
    pub rows: i32,
    pub row_h: i32,
    pub font: i32,
    pub radius: i32,
    pub opacity: u8,
    /// Posicion vertical en % de la pantalla.
    pub top: i32,
    pub icons: bool,
    pub outline: bool,
}

impl Default for LauncherCfg {
    fn default() -> Self {
        LauncherCfg {
            width: 640,
            rows: 8,
            row_h: 38,
            font: 15,
            radius: 16,
            opacity: 240,
            top: 22,
            icons: true,
            outline: true,
        }
    }
}

/// Opciones del widget de reloj.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorsCfg {
    pub clock_24h: bool,
    pub clock_seconds: bool,
    pub clock_date: bool,
}

impl Default for MonitorsCfg {
    fn default() -> Self {
        MonitorsCfg {
            clock_24h: true,
            clock_seconds: false,
            clock_date: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Theme {
    pub general: General,
    pub colors: Colors,
    pub taskbar: Taskbar,
    pub widgets: WidgetsCfg,
    pub launcher: LauncherCfg,
    pub monitors: MonitorsCfg,
}

static CELL: OnceLock<Mutex<Theme>> = OnceLock::new();

fn cell() -> &'static Mutex<Theme> {
    CELL.get_or_init(|| Mutex::new(Theme::default()))
}

fn path() -> PathBuf {
    crate::config::dir().join("theme.json")
}

/// Carga el tema guardado (si existe).
pub fn init() {
    if let Ok(txt) = fs::read_to_string(path()) {
        if let Ok(mut t) = serde_json::from_str::<Theme>(&txt) {
            migrate(&mut t);
            inherit_launcher_colors(&mut t, &txt);
            *cell().lock().unwrap() = t;
        }
    }
}

/// Adapta temas viejos: fuera Busqueda/Procesos/Mover, rescata color.
fn migrate(t: &mut Theme) {
    t.taskbar
        .items
        .retain(|i| i.id != "search" && i.id != "processes" && i.id != "move");
    // El boton "Apps" (grid de ventanas abiertas) falta en temas viejos.
    if !t.taskbar.items.iter().any(|i| i.id == "apps") {
        let order = t
            .taskbar
            .items
            .iter()
            .find(|i| i.id == "gear")
            .map_or(1, |i| i.order);
        t.taskbar.items.push(ItemCfg {
            id: "apps".into(),
            visible: true,
            order,
            size: 44,
        });
        for it in t.taskbar.items.iter_mut().filter(|i| i.id == "gear") {
            it.order = order + 1;
        }
    }
    if t.taskbar.style != "bar"
        && t.taskbar.style != "floating"
        && t.taskbar.style != "icons"
        && t.taskbar.style != "groups"
    {
        t.taskbar.style = "groups".into();
    }
    if let Some(c) = t.taskbar.legacy_color.take() {
        t.colors.bar = c;
    }
}

/// Temas anteriores no tenian colores de lanzador: heredan los que usaba.
fn inherit_launcher_colors(t: &mut Theme, txt: &str) {
    if !txt.contains("\"launcher_bg\"") {
        t.colors.launcher_bg = t.colors.window;
        t.colors.launcher_text = t.colors.text;
        t.colors.launcher_sel = t.colors.accent;
        t.colors.launcher_border = t.colors.outline;
    }
}

pub fn get() -> Theme {
    cell().lock().unwrap().clone()
}

pub fn update(f: impl FnOnce(&mut Theme)) {
    if let Ok(mut t) = cell().lock() {
        f(&mut t);
    }
}

pub fn save() {
    let d = crate::config::dir();
    let _ = fs::create_dir_all(&d);
    if let Ok(mut t) = cell().lock() {
        if let Ok(txt) = serde_json::to_string_pretty(&*t) {
            let _ = fs::write(path(), txt);
        }
    }
}

/// Vuelca el estado (papelera / hover) a los ajustes clasicos y lo aplica.
pub fn apply_general() {
    let t = get();
    crate::settings::set_hide_recycle_bin(!t.general.show_bin);
    crate::settings::set_hover_open(t.general.hover_open);
    crate::trashcan::apply();
}

pub fn export(p: &Path) -> bool {
    let t = get();
    match serde_json::to_string_pretty(&t) {
        Ok(txt) => fs::write(p, txt).is_ok(),
        Err(_) => false,
    }
}

pub fn import(p: &Path) -> bool {
    let Ok(txt) = fs::read_to_string(p) else {
        return false;
    };
    let Ok(mut t) = serde_json::from_str::<Theme>(&txt) else {
        return false;
    };
    migrate(&mut t);
    inherit_launcher_colors(&mut t, &txt);
    *cell().lock().unwrap() = t;
    apply_general();
    save();
    true
}
