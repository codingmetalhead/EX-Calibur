//! Icono en la bandeja del sistema: clic derecho -> Salir cierra toda la app.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win::wide;

const WM_TRAY: u32 = WM_APP + 2;

static CONTROL: AtomicIsize = AtomicIsize::new(0);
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
        Ok(hwnd) => add(hwnd),
        Err(e) => crate::config::log(&format!("no pude crear el icono de bandeja: {e}")),
    }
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
    let _ = AppendMenuW(menu, MF_STRING, 1, w!("Salir"));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
    if cmd.0 == 2 {
        crate::settings::open();
    } else if cmd.0 == 1 {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
        let control = HWND(CONTROL.load(Ordering::Relaxed) as *mut _);
        let _ = PostMessageW(control, WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_TRAY {
        if lp.0 as u32 == WM_RBUTTONUP {
            menu(hwnd);
        }
        return LRESULT(0);
    }
    if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Relaxed) {
        add(hwnd);
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}