//! Icono en la bandeja del sistema: clic derecho -> Salir cierra toda la app.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win::wide;

const WM_TRAY: u32 = WM_APP + 2;
/// Pide mostrar el globo "hay una actualizacion" (se publica desde otro hilo).
const WM_UPDATE: u32 = WM_APP + 3;
/// Clic en el globo de notificacion (NIN_BALLOONUSERCLICK).
const BALLOON_CLICK: u32 = 0x0405;

static CONTROL: AtomicIsize = AtomicIsize::new(0);
/// Ventana oculta del icono de bandeja (destino de WM_UPDATE).
static TRAY: AtomicIsize = AtomicIsize::new(0);
/// Mensaje que manda Windows cuando el Explorador se reinicia.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// Llamar en el hilo que bombea mensajes. `control` es la ventana que se cierra
/// al elegir "Salir".
pub unsafe fn init(control: HWND) {
    CONTROL.store(control.0 as isize, Ordering::Relaxed);
    TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);

    let cls = w!("ExCaliburTray");
    let Ok(hinst) = GetModuleHandleW(PCWSTR::null()) else {
        return;
    };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: cls,
        ..Default::default()
    };
    RegisterClassW(&wc);
    let created = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        cls,
        cls,
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        hinst,
        None,
    );
    match created {
        Ok(hwnd) => {
            TRAY.store(hwnd.0 as isize, Ordering::Relaxed);
            add(hwnd);
        }
        Err(e) => crate::config::log(&format!("no pude crear el icono de bandeja: {e}")),
    }
}

/// Avisa (desde cualquier hilo) de que hay una version nueva: muestra un globo
/// en la bandeja. Al hacer clic se abre Ajustes.
pub fn notify_update() {
    let h = HWND(TRAY.load(Ordering::Relaxed) as *mut _);
    if !h.0.is_null() {
        unsafe {
            let _ = PostMessageW(h, WM_UPDATE, WPARAM(0), LPARAM(0));
        }
    }
}

fn copy_wide(dst: &mut [u16], s: &str) {
    for (to, from) in dst.iter_mut().zip(wide(s)) {
        *to = from;
    }
}

unsafe fn balloon(hwnd: HWND) {
    let crate::updater::State::Available(rel) = crate::updater::state() else {
        return;
    };
    let mut d = data(hwnd);
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_INFO;
    copy_wide(&mut d.szInfoTitle, "EX-Calibur: actualización disponible");
    copy_wide(
        &mut d.szInfo,
        &format!("Versión {} lista. Haz clic para abrir Ajustes y actualizar.", rel.version),
    );
    let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
}

unsafe fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

/// icon.ico junto al exe; si no esta, el icono generico de Windows.
unsafe fn load_icon() -> HICON {
    let path = std::env::current_exe()
        .map(|e| e.with_file_name("icon.ico"))
        .unwrap_or_default();
    let path = wide(&path.to_string_lossy());
    match LoadImageW(None, PCWSTR(path.as_ptr()), IMAGE_ICON, 16, 16, LR_LOADFROMFILE) {
        Ok(h) => HICON(h.0),
        Err(_) => LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
    }
}

unsafe fn add(hwnd: HWND) {
    let mut d = data(hwnd);
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    d.hIcon = load_icon();
    for (to, from) in d.szTip.iter_mut().zip(wide("EX-Calibur")) {
        *to = from;
    }
    let _ = Shell_NotifyIconW(NIM_ADD, &d);
}

unsafe fn menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let _ = AppendMenuW(menu, MF_STRING, 2, w!("Configuración"));
    // Si hay una version nueva, entrada directa para instalarla.
    let update_label = match crate::updater::state() {
        crate::updater::State::Available(rel) => Some(wide(&format!("Actualizar a {}", rel.version))),
        _ => None,
    };
    if let Some(l) = &update_label {
        let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(l.as_ptr()));
    }
    let _ = AppendMenuW(menu, MF_STRING, 1, w!("Salir"));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
    if cmd.0 == 2 {
        crate::settings::open();
    } else if cmd.0 == 3 {
        crate::updater::install();
    } else if cmd.0 == 1 {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
        let control = HWND(CONTROL.load(Ordering::Relaxed) as *mut _);
        let _ = PostMessageW(control, WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_UPDATE {
        balloon(hwnd);
        return LRESULT(0);
    }
    if msg == WM_TRAY {
        match lp.0 as u32 {
            WM_RBUTTONUP => menu(hwnd),
            BALLOON_CLICK => crate::settings::open(),
            _ => {}
        }
        return LRESULT(0);
    }
    if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Relaxed) {
        add(hwnd);
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}