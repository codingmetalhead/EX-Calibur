//! Registro de Windows: unica entrada de menu contextual + arranque con Windows.

use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::*;

use crate::win::wide;

const EXT: [&str; 3] = [".mp4", ".webm", ".gif"];
const APP_NAME: &str = "EX-Calibur";
const MENU_KEY: &str = "EX-Calibur";
const LABEL: &str = "Poner como wallpaper animado";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const WIDGET_KEY: &str = r"Software\Classes\DesktopBackground\Shell\EX-CaliburWidgets";

// Nombres de versiones anteriores: solo se usan para limpiarlos.
const LEGACY_MENU_KEYS: [&str; 2] = ["AnimatedWallpaper", "AnimatedWallpaperStop"];
const LEGACY_WIDGET_KEY: &str =
    r"Software\Classes\DesktopBackground\Shell\AnimatedWallpaperWidgets";
const LEGACY_RUN_NAME: &str = "AnimatedWallpaper";

unsafe fn create_key(path: &str) -> Option<HKEY> {
    let p = wide(path);
    let mut h = HKEY::default();
    let rc = RegCreateKeyExW(
        HKEY_CURRENT_USER,
        PCWSTR(p.as_ptr()),
        0,
        PCWSTR::null(),
        REG_OPTION_NON_VOLATILE,
        KEY_WRITE,
        None,
        &mut h,
        None,
    );
    if rc == ERROR_SUCCESS {
        Some(h)
    } else {
        None
    }
}

unsafe fn set_str(h: HKEY, name: &str, value: &str) {
    let n = wide(name);
    let v = wide(value);
    let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
    let _ = RegSetValueExW(h, PCWSTR(n.as_ptr()), 0, REG_SZ, Some(bytes));
}

unsafe fn delete_tree(path: &str) {
    let p = wide(path);
    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(p.as_ptr()));
}

unsafe fn delete_run_value(name: &str) {
    if let Some(h) = create_key(RUN_KEY) {
        let n = wide(name);
        let _ = RegDeleteValueW(h, PCWSTR(n.as_ptr()));
        let _ = RegCloseKey(h);
    }
}

/// Borra todo lo que dejaron versiones anteriores (nombre antiguo).
unsafe fn remove_legacy() {
    for ext in EXT {
        let base = format!(r"Software\Classes\SystemFileAssociations\{ext}\shell");
        for key in LEGACY_MENU_KEYS {
            delete_tree(&format!(r"{base}\{key}"));
        }
    }
    delete_tree(LEGACY_WIDGET_KEY);
    delete_run_value(LEGACY_RUN_NAME);
}

/// Entrada unica "Añadir widget" en el clic derecho del fondo del escritorio:
/// crea un cuadrado con "+" desde el que se elige el tipo de widget.
unsafe fn register_widgets(exe_s: &str, icon_s: &str) {
    delete_tree(WIDGET_KEY);
    if let Some(h) = create_key(WIDGET_KEY) {
        set_str(h, "MUIVerb", "Añadir widget");
        set_str(h, "Icon", &format!("\"{icon_s}\",0"));
        let _ = RegCloseKey(h);
    }
    if let Some(h) = create_key(&format!(r"{WIDGET_KEY}\command")) {
        set_str(h, "", &format!("\"{exe_s}\" --add-widget picker"));
        let _ = RegCloseKey(h);
    }
}

/// Si queda el submenu de versiones anteriores (\shell), lo reemplaza por la entrada unica.
pub fn fix_old_widget_menu() {
    let old = wide(&format!(r"{WIDGET_KEY}\shell"));
    let existed =
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(old.as_ptr())) } == ERROR_SUCCESS;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if existed {
        let icon = exe.with_file_name("icon.ico");
        let icon = if icon.exists() { &icon } else { &exe };
        unsafe { register_widgets(&exe.to_string_lossy(), &icon.to_string_lossy()) };
    }
}

/// Deja una sola entrada por extension, con el icono indicado.
pub fn register(exe: &Path, icon: &Path) {
    let exe_s = exe.to_string_lossy().to_string();
    let icon_s = icon.to_string_lossy().to_string();
    unsafe {
        remove_legacy();
        for ext in EXT {
            let base = format!(r"Software\Classes\SystemFileAssociations\{ext}\shell");
            let key = format!(r"{base}\{MENU_KEY}");
            delete_tree(&key);
            if let Some(h) = create_key(&key) {
                set_str(h, "", LABEL);
                set_str(h, "Icon", &format!("\"{icon_s}\",0"));
                let _ = RegCloseKey(h);
            }
            if let Some(h) = create_key(&format!(r"{key}\command")) {
                set_str(h, "", &format!("\"{exe_s}\" \"%1\""));
                let _ = RegCloseKey(h);
            }
        }
        register_widgets(&exe_s, &icon_s);
    }
    set_autostart(true);
}

/// Argumento con el que Windows lanza la app al iniciar sesion.
pub const STARTUP_ARG: &str = "--startup";

/// ¿Esta EX-Calibur en el arranque de Windows (HKCU\...\Run)?
pub fn autostart_enabled() -> bool {
    unsafe {
        let p = wide(RUN_KEY);
        let mut h = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(p.as_ptr()), 0, KEY_READ, &mut h)
            != ERROR_SUCCESS
        {
            return false;
        }
        let n = wide(APP_NAME);
        let rc = RegQueryValueExW(h, PCWSTR(n.as_ptr()), None, None, None, None);
        let _ = RegCloseKey(h);
        rc == ERROR_SUCCESS
    }
}

/// Activa o desactiva el inicio con Windows. Aparece en
/// Configuracion > Aplicaciones > Inicio (la lista lee esta misma clave).
pub fn set_autostart(on: bool) {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            if let Some(h) = create_key(RUN_KEY) {
                set_str(
                    h,
                    APP_NAME,
                    &format!("\"{}\" {STARTUP_ARG}", exe.to_string_lossy()),
                );
                let _ = RegCloseKey(h);
            }
        } else {
            delete_run_value(APP_NAME);
        }
    }
}

/// Elimina las entradas del menu y del arranque automatico.
pub fn unregister() {
    unsafe {
        remove_legacy();
        for ext in EXT {
            let base = format!(r"Software\Classes\SystemFileAssociations\{ext}\shell");
            delete_tree(&format!(r"{base}\{MENU_KEY}"));
        }
        delete_tree(WIDGET_KEY);
        delete_run_value(APP_NAME);
    }
}

#[allow(dead_code)]
fn _assert_error_type(_e: WIN32_ERROR) {}