//! Panel con un grid de todas las ventanas abiertas. Se abre desde el boton
//! "Apps" de la barra; clic en una ventana = foco y se cierra.

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::taskbar::{self, OpenApp, ICON_SIZE};
use crate::theme;
use crate::ui::{self, Surface};
use crate::win::wide;

const CLASS: &str = "ExCaliburAppsPanel";
const PAD: i32 = 14;
const GAP: i32 = 10;

static WINDOW: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static CELLS: RefCell<Vec<(isize, RECT)>> = RefCell::new(Vec::new());
}

fn hit(pt: POINT) -> Option<isize> {
    CELLS.with(|c| {
        c.borrow()
            .iter()
            .find(|(_, r)| {
                pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
            })
            .map(|(h, _)| *h)
    })
}

unsafe fn redraw(hwnd: HWND, apps: &[OpenApp], cols: i32, rows: i32, cell: i32) {
    let t = theme::get();
    let w = cols * cell + GAP * (cols - 1).max(0) + 2 * PAD;
    let h = rows * cell + GAP * (rows - 1).max(0) + 2 * PAD;
    let Some(mut s) = Surface::new(w, h) else {
        return;
    };
    s.text_color = t.colors.text;
    ui::clear(s.px(), [0, 0, 0, 0]);
    let rad = 18.0;
    ui::rounded_fill(s.px(), w, h, 0, 0, w, h, rad, t.colors.window, 235);
    ui::rounded_ring_colored(
        s.px(),
        w,
        h,
        0,
        0,
        w,
        h,
        rad,
        1.5,
        120,
        t.colors.outline,
    );

    let mut cells = Vec::new();
    for (i, a) in apps.iter().enumerate() {
        let col = i as i32 % cols;
        let row = i as i32 / cols;
        let x = PAD + col * (cell + GAP);
        let y = PAD + row * (cell + GAP);
        let r = RECT {
            left: x,
            top: y,
            right: x + cell,
            bottom: y + cell,
        };
        cells.push((a.hwnd, r));

        if a.focused {
            ui::rounded_fill(
                s.px(),
                w,
                h,
                x,
                y,
                cell,
                cell,
                12.0,
                t.colors.accent,
                60,
            );
        }
        let ds = cell - 18;
        if !a.icon.is_empty() {
            ui::blit(
                s.px(),
                w,
                h,
                x + (cell - ds) / 2,
                y + (cell - ds) / 2,
                &a.icon,
                ICON_SIZE,
                ICON_SIZE,
                ds,
                255,
            );
        }
        // Punto de acento si la ventana tiene el foco.
        if a.focused {
            ui::disc(
                s.px(),
                w,
                h,
                x + cell / 2,
                y + cell - 4,
                2.5,
                255,
            );
        }
    }
    CELLS.with(|c| *c.borrow_mut() = cells);
    s.finish(hwnd, None, 255);
}

/// Con `anchor` (el boton "Apps" en pantalla) el panel se abre pegado al boton:
/// arriba, abajo o a un lado, lo primero que quepa sin tapar la barra.
unsafe fn place(sw: i32, sh: i32, w: i32, h: i32, anchor: Option<RECT>) -> (i32, i32) {
    let margin = 12;
    if let Some(a) = anchor {
        let bar = taskbar::rect();
        let cx = ((a.left + a.right) / 2 - w / 2).clamp(0, (sw - w).max(0));
        let cy = ((a.top + a.bottom) / 2 - h / 2).clamp(0, (sh - h).max(0));
        let cands = [
            (cx, a.top - h - margin),
            (cx, a.bottom + margin),
            (a.right + margin, cy),
            (a.left - w - margin, cy),
        ];
        for (x, y) in cands {
            let fits = x >= 0 && y >= 0 && x + w <= sw && y + h <= sh;
            let hits_bar = bar.map_or(false, |b| {
                x < b.right && x + w > b.left && y < b.bottom && y + h > b.top
            });
            if fits && !hits_bar {
                return (x, y);
            }
        }
    }
    let mut best = ((sw - w) / 2, (sh - h) / 2);
    if let Some(b) = taskbar::rect() {
        let cx = b.left + (b.right - b.left - w) / 2;
        let cy = b.top + (b.bottom - b.top - h) / 2;
        let cands = [
            (cx, b.top - h - margin),
            (cx, b.bottom + margin),
            (b.right + margin, cy),
            (b.left - w - margin, cy),
        ];
        for (x, y) in cands {
            if x >= 0 && y >= 0 && x + w <= sw && y + h <= sh {
                best = (x, y);
                break;
            }
        }
    }
    best
}

pub unsafe fn toggle() {
    toggle_at(None);
}

/// Igual que `toggle`, pero colocando el panel junto a `anchor` si se indica.
pub unsafe fn toggle_at(anchor: Option<RECT>) {
    let existing = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if !existing.0.is_null() && IsWindow(existing).as_bool() {
        let _ = DestroyWindow(existing);
        return;
    }
    open(anchor);
}

unsafe fn open(anchor: Option<RECT>) {
    let apps = taskbar::open_apps();
    if apps.is_empty() {
        return;
    }
    let cell = theme::get().taskbar.app_size.clamp(56, 96);
    let n = apps.len() as i32;
    let (sw, sh) = crate::win::screen_size();
    let max_cols = ((sw - 40 - 2 * PAD + GAP) / (cell + GAP)).max(1);
    let cols = ((n as f32).sqrt().ceil() as i32).clamp(1, max_cols);
    let rows = (n + cols - 1) / cols;
    let w = cols * cell + GAP * (cols - 1).max(0) + 2 * PAD;
    let h = rows * cell + GAP * (rows - 1).max(0) + 2 * PAD;
    let (px, py) = place(sw, sh, w, h, anchor);

    let Ok(hinst) = GetModuleHandleW(PCWSTR::null()) else {
        return;
    };
    let cls = wide(CLASS);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(cls.as_ptr()),
        ..Default::default()
    };
    RegisterClassW(&wc);
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW,
        PCWSTR(cls.as_ptr()),
        PCWSTR(cls.as_ptr()),
        WS_POPUP | WS_VISIBLE,
        px,
        py,
        w,
        h,
        None,
        None,
        hinst,
        None,
    ) else {
        return;
    };
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
    redraw(hwnd, &apps, cols, rows, cell);
    let _ = SetForegroundWindow(hwnd);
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
        WM_LBUTTONUP => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = ScreenToClient(hwnd, &mut pt);
            if let Some(h) = hit(pt) {
                taskbar::focus_window(h);
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) == 0 => {
            let _ = SetTimer(hwnd, 77, 200, None);
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) != 0 => {
            let _ = KillTimer(hwnd, 77);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == 77 => {
            let _ = KillTimer(hwnd, 77);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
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
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}