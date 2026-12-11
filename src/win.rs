//! Win32: ventana del wallpaper dentro de WorkerW (detras de los iconos) + lienzo GDI.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_NAME: &str = "ExCaliburCanvas";
pub const CONTROL_CLASS: &str = "ExCaliburPlayer";

pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Localiza la ventana WorkerW situada detras de los iconos del escritorio.
pub unsafe fn find_workerw() -> Option<HWND> {
    let progman = FindWindowW(w!("Progman"), PCWSTR::null()).unwrap_or_default();
    if !progman.0.is_null() {
        let mut out = 0usize;
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0xD),
            LPARAM(0x1),
            SMTO_NORMAL,
            1000,
            Some(&mut out),
        );
    }

    unsafe extern "system" fn cb(hwnd: HWND, l: LPARAM) -> BOOL {
        if let Ok(defview) = FindWindowExW(hwnd, None, w!("SHELLDLL_DefView"), PCWSTR::null()) {
            if !defview.0.is_null() {
                if let Ok(ww) = FindWindowExW(None, hwnd, w!("WorkerW"), PCWSTR::null()) {
                    if !ww.0.is_null() {
                        *(l.0 as *mut Option<HWND>) = Some(ww);
                        return BOOL(0);
                    }
                }
            }
        }
        BOOL(1)
    }

    let mut found: Option<HWND> = None;
    let _ = EnumWindows(Some(cb), LPARAM(&mut found as *mut _ as isize));
    if found.is_some() {
        return found;
    }

    if !progman.0.is_null() {
        // Windows 11: el wallpaper lo pinta un WorkerW a pantalla completa
        // hijo de Progman; ese es el handle que usaba mpv --wid.
        if let Ok(ww) = FindWindowExW(progman, None, w!("WorkerW"), PCWSTR::null()) {
            if !ww.0.is_null() {
                return Some(ww);
            }
        }
        Some(progman)
    } else {
        None
    }
}

/// Ventana de control (top-level, invisible): sirve para detectar si ya hay
/// una instancia en ejecucion y para pedirle que se cierre con WM_CLOSE.
pub unsafe fn create_control_window() -> Option<HWND> {
    let cls = wide(CONTROL_CLASS);
    let hinst = GetModuleHandleW(PCWSTR::null()).ok()?;
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(cls.as_ptr()),
        ..Default::default()
    };
    RegisterClassW(&wc);
    CreateWindowExW(
        WS_EX_TOOLWINDOW,
        PCWSTR(cls.as_ptr()),
        PCWSTR(cls.as_ptr()),
        WS_POPUP,
        0,
        0,
        1,
        1,
        None,
        None,
        hinst,
        None,
    )
    .ok()
}

/// Ventana de este reproductor, si esta en ejecucion.
pub unsafe fn our_window() -> Option<HWND> {
    let cls = wide(CONTROL_CLASS);
    match FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
        Ok(h) if !h.0.is_null() => Some(h),
        _ => None,
    }
}

/// Crea la ventana hija del WorkerW y la muestra.
pub unsafe fn create_window(parent: HWND, x: i32, y: i32, w: i32, h: i32) -> Option<HWND> {
    let cls = wide(CLASS_NAME);
    let hinst = GetModuleHandleW(PCWSTR::null()).ok()?;

    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(cls.as_ptr()),
        hbrBackground: HBRUSH(null_mut()),
        ..Default::default()
    };
    RegisterClassW(&wc);

    let hwnd = CreateWindowExW(
        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        PCWSTR(cls.as_ptr()),
        PCWSTR(cls.as_ptr()),
        WS_POPUP,
        x,
        y,
        w,
        h,
        None,
        None,
        hinst,
        None,
    )
    .ok()?;
    if hwnd.0.is_null() {
        return None;
    }
    // Incrustar en el WorkerW (mismo metodo que usaba mpv --wid).
    let _ = SetParent(hwnd, parent);
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
    let new_style = (style & !WS_POPUP.0) | WS_CHILD.0 | WS_VISIBLE.0;
    SetWindowLongPtrW(hwnd, GWL_STYLE, new_style as isize);
    let _ = SetWindowPos(
        hwnd,
        None,
        x,
        y,
        w,
        h,
        SWP_SHOWWINDOW | SWP_FRAMECHANGED,
    );
    let _ = ShowWindow(hwnd, SW_SHOW);
    Some(hwnd)
}

/// Asocia un lienzo a la ventana para que WM_PAINT lo repinte.
pub unsafe fn attach_canvas(hwnd: HWND, canvas: *const Canvas) {
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, canvas as isize);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let canvas = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Canvas;
            if !canvas.is_null() {
                (*canvas).blit_to(dc);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_COPYDATA => {
            crate::widgets::on_copydata(lp);
            LRESULT(1)
        }
        WM_HOTKEY => {
            crate::launcher::on_hotkey(wp.0 as i32);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
/// DIB section reutilizable: se escribe el frame (BGRA, top-down) y se hace BitBlt.
pub struct Canvas {
    mem_dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub w: u32,
    pub h: u32,
}

impl Canvas {
    pub unsafe fn new(w: u32, h: u32) -> Option<Canvas> {
        let mem_dc = CreateCompatibleDC(HDC(null_mut()));
        if mem_dc.0.is_null() {
            return None;
        }
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = null_mut();
        let bmp = match CreateDIBSection(mem_dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(_) => {
                let _ = DeleteDC(mem_dc);
                return None;
            }
        };
        if bmp.is_invalid() || bits.is_null() {
            let _ = DeleteDC(mem_dc);
            return None;
        }
        let old = SelectObject(mem_dc, bmp);
        let canvas = Canvas {
            mem_dc,
            bmp,
            old,
            bits: bits as *mut u8,
            w,
            h,
        };
        canvas.clear();
        Some(canvas)
    }

    pub fn pixels(&self) -> &mut [u8] {
        unsafe {
            std::slice::from_raw_parts_mut(self.bits, (self.w as usize) * (self.h as usize) * 4)
        }
    }

    pub fn dc(&self) -> HDC {
        self.mem_dc
    }

    /// Escala el lienzo al destino con suavizado.
    pub unsafe fn stretch_to(&self, dst: HDC, dw: u32, dh: u32) -> bool {
        let _ = SetStretchBltMode(dst, HALFTONE);
        let _ = SetBrushOrgEx(dst, 0, 0, None);
        StretchBlt(
            dst,
            0,
            0,
            dw as i32,
            dh as i32,
            self.mem_dc,
            0,
            0,
            self.w as i32,
            self.h as i32,
            SRCCOPY,
        )
        .as_bool()
    }

    pub fn clear(&self) {
        self.pixels().fill(0);
    }

    pub unsafe fn blit_to(&self, dst: HDC) -> bool {
        BitBlt(
            dst,
            0,
            0,
            self.w as i32,
            self.h as i32,
            self.mem_dc,
            0,
            0,
            SRCCOPY,
        )
        .is_ok()
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.mem_dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

/// Bombea mensajes sin bloquear. Devuelve false cuando llega WM_QUIT.
pub unsafe fn pump() -> bool {
    let mut msg = MSG::default();
    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
        if msg.message == WM_QUIT {
            return false;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    true
}

pub fn screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

/// Borde en el que esta la taskbar de Windows ("left"/"top"/"right"/"bottom").
pub unsafe fn native_edge() -> Option<&'static str> {
    let cls = wide("Shell_TrayWnd");
    let h = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()).ok()?;
    if h.0.is_null() {
        return None;
    }
    let mut r = RECT::default();
    GetWindowRect(h, &mut r).ok()?;
    let (sw, sh) = screen_size();
    if r.right - r.left <= 0 || r.bottom - r.top <= 0 {
        return None;
    }
    if r.right - r.left >= r.bottom - r.top {
        Some(if (r.top + r.bottom) / 2 < sh / 2 {
            "top"
        } else {
            "bottom"
        })
    } else {
        Some(if (r.left + r.right) / 2 < sw / 2 {
            "left"
        } else {
            "right"
        })
    }
}

/// Si la taskbar de Windows esta visible ahora mismo.
pub unsafe fn native_visible() -> bool {
    let cls = wide("Shell_TrayWnd");
    match FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
        Ok(h) if !h.0.is_null() => IsWindowVisible(h).as_bool(),
        _ => false,
    }
}

pub unsafe fn window_dc(hwnd: HWND) -> HDC {
    GetDC(hwnd)
}

pub unsafe fn release_dc(hwnd: HWND, dc: HDC) {
    let _ = ReleaseDC(hwnd, dc);
}

pub unsafe fn is_window(hwnd: HWND) -> bool {
    IsWindow(hwnd).as_bool()
}

pub unsafe fn close_window(hwnd: HWND) -> bool {
    let _ = SendMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
    true
}