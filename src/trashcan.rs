//! Oculta/muestra la Papelera del escritorio (Configuracion de iconos del escritorio).

use std::fs;
use std::path::PathBuf;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win::wide;

const KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\NewStartPanel";
const CLSID: &str = "{645FF040-5081-101B-9F08-00AA002F954E}";

fn backup_path() -> PathBuf {
    crate::config::dir().join("recycle_bin_backup.txt")
}

unsafe fn get() -> Option<u32> {
    let k = wide(KEY);
    let n = wide(CLSID);
    let mut val: u32 = 0;
    let mut size = 4u32;
    let rc = RegGetValueW(
        HKEY_CURRENT_USER,
        PCWSTR(k.as_ptr()),
        PCWSTR(n.as_ptr()),
        RRF_RT_REG_DWORD,
        None,
        Some(&mut val as *mut u32 as *mut _),
        Some(&mut size),
    );
    if rc == ERROR_SUCCESS {
        Some(val)
    } else {
        None
    }
}

unsafe fn set(value: u32) {
    let k = wide(KEY);
    let n = wide(CLSID);
    let mut h = HKEY::default();
    let rc = RegCreateKeyExW(
        HKEY_CURRENT_USER,
        PCWSTR(k.as_ptr()),
        0,
        PCWSTR::null(),
        REG_OPTION_NON_VOLATILE,
        KEY_WRITE,
        None,
        &mut h,
        None,
    );
    if rc != ERROR_SUCCESS {
        return;
    }
    let _ = RegSetValueExW(h, PCWSTR(n.as_ptr()), 0, REG_DWORD, Some(&value.to_le_bytes()));
    let _ = RegCloseKey(h);
}

/// ListView del escritorio (esta en Progman o en un WorkerW segun la version).
unsafe fn find_listview() -> Option<HWND> {
    unsafe extern "system" fn cb(hwnd: HWND, l: LPARAM) -> BOOL {
        if let Ok(dv) = FindWindowExW(hwnd, None, w!("SHELLDLL_DefView"), PCWSTR::null()) {
            if let Ok(lv) = FindWindowExW(dv, None, w!("SysListView32"), PCWSTR::null()) {
                *(l.0 as *mut Option<HWND>) = Some(lv);
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut found: Option<HWND> = None;
    let _ = EnumWindows(Some(cb), LPARAM(&mut found as *mut _ as isize));
    found
}

/// Pide al Explorador que relea los iconos (equivale a pulsar F5 en el escritorio).
unsafe fn refresh() {
    SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    if let Some(lv) = find_listview() {
        let _ = PostMessageW(lv, WM_KEYDOWN, WPARAM(0x74), LPARAM(0)); // VK_F5
        let _ = PostMessageW(lv, WM_KEYUP, WPARAM(0x74), LPARAM(0));
    }
}

/// Aplica el ajuste actual. La primera vez guarda el valor original.
pub fn apply() {
    unsafe {
        let bk = backup_path();
        if !bk.exists() {
            let _ = fs::write(&bk, get().unwrap_or(0).to_string());
        }
        set(if crate::settings::hide_recycle_bin() { 1 } else { 0 });
        refresh();
    }
}

/// Devuelve la papelera al estado que tenia antes de abrir el programa.
pub fn restore() {
    unsafe {
        let bk = backup_path();
        let Ok(txt) = fs::read_to_string(&bk) else {
            return;
        };
        set(txt.trim().parse().unwrap_or(0));
        let _ = fs::remove_file(&bk);
        refresh();
    }
}