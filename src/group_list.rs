//! Lista flotante con las ventanas de una app agrupada en la barra (varias
//! ventanas del mismo programa comparten un solo icono). Clic en una fila =
//! foco; la "x" cierra esa ventana.

use std::cell::{Cell, RefCell};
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

const CLASS: &str = "ExCaliburGroupList";
const W: i32 = 320;
const ROW_H: i32 = 38;
const PAD: i32 = 8;
const ICON: i32 = 24;
const MAX_ROWS: usize = 12;
const TIMER_PRUNE: usize = 78;

const FLAGS_TITLE: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(
    DT_LEFT.0 | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0,
);

static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Ventana representante del grupo que tiene la lista abierta.
static KEY: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static MEMBERS: RefCell<Vec<OpenApp>> = RefCell::new(Vec::new());
    static ICON_PX: RefCell<Vec<u8>> = RefCell::new(Vec::new());
    static HOVER: Cell<i32> = Cell::new(-1);
    /// Icono de la barra junto al que se coloca la lista.
    static ANCHOR: Cell<RECT> = Cell::new(RECT::default());
}

fn height(n: usize) -> i32 {
    2 * PAD + n as i32 * ROW_H
}

fn row_rect(i: usize) -> RECT {
    let top = PAD + i as i32 * ROW_H;
    RECT {
        left: PAD,
        top,
        right: W - PAD,
        bottom: top + ROW_H,
    }
}

fn close_rect(r: &RECT) -> RECT {
    RECT {
        left: r.right - 34,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

fn inside(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

/// (fila, si el clic cae sobre la "x").
fn hit(pt: POINT) -> Option<(usize, bool)> {
    let n = MEMBERS.with(|m| m.borrow().len());
    for i in 0..n {
        let r = row_rect(i);
        if inside(&r, pt) {
            return Some((i, inside(&close_rect(&r), pt)));
        }
    }
    None
}

unsafe fn redraw(hwnd: HWND) {
    let t = theme::get();
    let members = MEMBERS.with(|m| m.borrow().clone());
    let n = members.len();
    if n == 0 {
        return;
    }
    let h = height(n);
    let Some(mut s) = Surface::new(W, h) else {
        return;
    };
    s.text_color = t.colors.text;
    ui::clear(s.px(), [0, 0, 0, 0]);
    ui::rounded_fill(s.px(), W, h, 0, 0, W, h, 16.0, t.colors.window, 235);
    ui::rounded_ring_colored(s.px(), W, h, 0, 0, W, h, 16.0, 1.5, 120, t.colors.outline);

    let hover = HOVER.with(|c| c.get());
    ICON_PX.with(|ic| {
        let icon = ic.borrow();
        for (i, m) in members.iter().enumerate() {
            let r = row_rect(i);
            let (rw, rh) = (r.right - r.left, r.bottom - r.top);
            if m.focused {
                ui::rounded_fill(s.px(), W, h, r.left, r.top, rw, rh, 10.0, t.colors.accent, 60);
            }
            if hover == i as i32 {
                ui::rounded_fill(s.px(), W, h, r.left, r.top, rw, rh, 10.0, [255, 255, 255], 28);
            }
            if !icon.is_empty() {
                ui::blit(
                    s.px(),
                    W,
                    h,
                    r.left + 8,
                    r.top + (rh - ICON) / 2,
                    &icon,
                    ICON_SIZE,
                    ICON_SIZE,
                    ICON,
                    255,
                );
            }
            s.text(
                &m.title,
                RECT {
                    left: r.left + 8 + ICON + 10,
                    top: r.top,
                    right: r.right - 38,
                    bottom: r.bottom,
                },
                13,
                FLAGS_TITLE,
            );
            // "x" para cerrar esa ventana
            let (cx, cy) = (r.right - 18, r.top + rh / 2);
            let a = if hover == i as i32 { 230 } else { 110 };
            for d in -5..=5 {
                ui::fill_rect_color(s.px(), W, h, cx + d, cy + d, 2, 2, a, t.colors.text);
                ui::fill_rect_color(s.px(), W, h, cx + d, cy - d, 2, 2, a, t.colors.text);
            }
        }
    });
    // Al cambiar el numero de filas se recoloca para seguir pegada al icono.
    let (x, y) = place(&ANCHOR.with(|a| a.get()), W, h);
    s.finish(hwnd, Some(&POINT { x, y }), 255);
}

/// Quita las ventanas que ya se cerraron; con 1 o ninguna, cierra la lista.
unsafe fn prune(hwnd: HWND) {
    let (before, after) = MEMBERS.with(|m| {
        let mut m = m.borrow_mut();
        let before = m.len();
        m.retain(|a| {
            let h = HWND(a.hwnd as *mut _);
            IsWindow(h).as_bool() && IsWindowVisible(h).as_bool()
        });
        (before, m.len())
    });
    if after == before {
        return;
    }
    if after <= 1 {
        let _ = DestroyWindow(hwnd);
        return;
    }
    HOVER.with(|c| c.set(-1));
    redraw(hwnd);
}

/// Primera posicion junto al icono que quepa en pantalla y no tape la barra.
unsafe fn place(anchor: &RECT, w: i32, h: i32) -> (i32, i32) {
    let (sw, sh) = crate::win::screen_size();
    let margin = 10;
    let bar = taskbar::rect();
    let cx = (anchor.left + anchor.right) / 2 - w / 2;
    let cy = (anchor.top + anchor.bottom) / 2 - h / 2;
    let cands = [
        (cx, anchor.top - h - margin),
        (cx, anchor.bottom + margin),
        (anchor.right + margin, cy),
        (anchor.left - w - margin, cy),
    ];
    let mut fallback = (cx.clamp(0, (sw - w).max(0)), (anchor.top - h - margin).max(0));
    for (i, (x, y)) in cands.iter().enumerate() {
        let x = (*x).clamp(0, (sw - w).max(0));
        let y = *y;
        let fits = y >= 0 && y + h <= sh;
        let hits_bar = bar.map_or(false, |b| {
            x < b.right && x + w > b.left && y < b.bottom && y + h > b.top
        });
        if i == 0 {
            fallback = (x, y.clamp(0, (sh - h).max(0)));
        }
        if fits && !hits_bar {
            return (x, y);
        }
    }
    fallback
}

/// Abre la lista del grupo `key`; si ya estaba abierta para ese grupo, la cierra.
pub unsafe fn toggle(key: isize, anchor: RECT, members: Vec<OpenApp>, icon: Vec<u8>) {
    let existing = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if !existing.0.is_null() && IsWindow(existing).as_bool() {
        let same = KEY.load(Ordering::Relaxed) == key;
        let _ = DestroyWindow(existing);
        if same {
            return;
        }
    }
    open(key, anchor, members, icon);
}

unsafe fn open(key: isize, anchor: RECT, mut members: Vec<OpenApp>, icon: Vec<u8>) {
    members.truncate(MAX_ROWS);
    if members.is_empty() {
        return;
    }
    let h = height(members.len());
    let (px, py) = place(&anchor, W, h);
    MEMBERS.with(|m| *m.borrow_mut() = members);
    ICON_PX.with(|i| *i.borrow_mut() = icon);
    HOVER.with(|c| c.set(-1));
    ANCHOR.with(|a| a.set(anchor));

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
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        PCWSTR(cls.as_ptr()),
        PCWSTR(cls.as_ptr()),
        WS_POPUP | WS_VISIBLE,
        px,
        py,
        W,
        h,
        None,
        None,
        hinst,
        None,
    ) else {
        return;
    };
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
    KEY.store(key, Ordering::Relaxed);
    redraw(hwnd);
    // La barra no toma el foco: sin este truco la lista podria no activarse y
    // entonces nunca se enteraria de que lo perdio.
    taskbar::focus_window(hwnd.0 as isize);
    let _ = SetTimer(hwnd, TIMER_PRUNE, 150, None);
}

fn point(hwnd: HWND) -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = ScreenToClient(hwnd, &mut pt);
    }
    pt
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
        WM_MOUSEMOVE => {
            let row = hit(point(hwnd)).map_or(-1, |(i, _)| i as i32);
            if HOVER.with(|c| c.get()) != row {
                HOVER.with(|c| c.set(row));
                redraw(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some((i, close)) = hit(point(hwnd)) {
                if let Some(target) = MEMBERS.with(|m| m.borrow().get(i).map(|a| a.hwnd)) {
                    if close {
                        let _ = PostMessageW(
                            HWND(target as *mut _),
                            WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                        // La lista sigue abierta; `prune` quita la fila
                        // cuando la ventana se cierre de verdad.
                    } else {
                        taskbar::focus_window(target);
                        let _ = DestroyWindow(hwnd);
                    }
                }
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
        WM_TIMER if wp.0 == TIMER_PRUNE => {
            prune(hwnd);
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