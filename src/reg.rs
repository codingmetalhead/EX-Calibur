//! Registro de Windows: unica entrada de menu contextual + arranque con Windows.

use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::*;

use crate::win::wide;

const EXT: [&str; 3] = [".mp4", ".webm", ".gif"];
const MENU_KEY: &str = "AnimatedWallpaper";
const OLD_STOP_KEY: &str = "AnimatedWallpaperStop";
const LABEL: &str = "Poner como wallpaper animado";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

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

/// Deja una sola entrada por extension, con el icono indicado.
pub fn register(exe: &Path, icon: &Path) {
    let exe_s = exe.to_string_lossy().to_string();
    let icon_s = icon.to_string_lossy().to_string();
    unsafe {
        for ext in EXT {
            let base = format!(
                r"Software\Classes\SystemFileAssociations\{ext}\shell"
            );
            delete_tree(&format!(r"{base}\{OLD_STOP_KEY}"));
            delete_tree(&format!(r"{base}\{MENU_KEY}"));

            let key = format!(r"{base}\{MENU_KEY}");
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
        if let Some(h) = create_key(RUN_KEY) {
            set_str(h, "AnimatedWallpaper", &format!("\"{exe_s}\""));
            let _ = RegCloseKey(h);
        }
    }
}

/// Elimina las entradas del menu y del arranque automatico.
pub fn unregister() {
    unsafe {
        for ext in EXT {
            let base = format!(r"Software\Classes\SystemFileAssociations\{ext}\shell");
            delete_tree(&format!(r"{base}\{OLD_STOP_KEY}"));
            delete_tree(&format!(r"{base}\{MENU_KEY}"));
        }
        if let Some(h) = create_key(RUN_KEY) {
            let n = wide("AnimatedWallpaper");
            let _ = RegDeleteValueW(h, PCWSTR(n.as_ptr()));
            let _ = RegCloseKey(h);
        }
    }
}

#[allow(dead_code)]
fn _assert_error_type(_e: WIN32_ERROR) {}
