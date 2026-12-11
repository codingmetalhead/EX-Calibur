//! Mensajes de ventana: pintar, arrastrar, clic y menu contextual.

use super::*;

// ---------------------------------------------------------------------------
// Mensajes: pintar, arrastrar, clic, menu contextual
// ---------------------------------------------------------------------------

pub(super) unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let role = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    let is_icon = role == ROLE_ICON;
    let is_bar = role == ROLE_BAR;
    let is_box = role == ROLE_BOX;
    match msg {
        WM_ADD_FOLDER => {
            add_folder(Kind::from_code(wp.0));
            LRESULT(0)
        }
        WM_RESTORE => {
            restore_all();
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE if is_icon || (is_box && window_mode(hwnd)) => LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            paint(hwnd, is_icon);
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 {
                TIMER_HIDE => on_hide_timer(hwnd),
                TIMER_ANIM => anim_tick(hwnd),
                TIMER_DOCK => dock_tick(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            on_drop(hwnd, HDROP(wp.0 as _));
            LRESULT(0)
        }
        // barra acoplada: solo es el fondo, el mouse la atraviesa (HTTRANSPARENT)
        WM_NCHITTEST if is_bar => LRESULT(-1),
        // iconos: cursor de redimensionar en las esquinas (solo sueltos)
        WM_SETCURSOR if is_icon => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);
            let free = with_folder(hwnd, |f| f.dock.is_none()).unwrap_or(false);
            let corner = if free { corner_at(&rc, pt) } else { 0 };
            let id = match corner {
                1 | 4 => IDC_SIZENWSE,
                2 | 3 => IDC_SIZENESW,
                _ => IDC_ARROW,
            };
            if let Ok(c) = LoadCursorW(None, id) {
                SetCursor(c);
            }
            LRESULT(1)
        }
        // cajas de ajustes / selector de tipo / multimedia
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if is_box && !folder_box(hwnd) => {
            panel_down(hwnd, lp);
            LRESULT(0)
        }
        WM_MOUSEMOVE if is_box && !folder_box(hwnd) => {
            panel_move(hwnd, lp);
            LRESULT(0)
        }
        WM_LBUTTONUP if is_box && !folder_box(hwnd) => {
            panel_up();
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if is_icon => {
            on_down(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE if is_icon => {
            on_move(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            select(hwnd, hit(hwnd, lp));
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let i = hit(hwnd, lp);
            select(hwnd, i);
            let path = i.and_then(|i| with_folder(hwnd, |f| f.entries[i].path.clone()));
            if let Some(path) = path {
                launch(&path);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if is_icon => {
            on_up(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL if !is_icon => {
            let delta = ((wp.0 >> 16) & 0xffff) as i16;
            with_folder(hwnd, |f| f.scroll -= delta.signum() as i32);
            layout(hwnd);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if is_icon {
                let lbl = with_folder(hwnd, |f| f.kind.remove_label()).unwrap_or("Quitar widget");
                if menu(hwnd, lbl) {
                    remove_folder(hwnd);
                } else if with_folder(hwnd, |f| f.dock.is_none()).unwrap_or(false) {
                    to_desktop_level(hwnd);
                }
            } else if is_box && window_mode(hwnd) {
                // ventana suelta (wallpaper / multimedia): no tiene icono donde pulsar
                if menu(hwnd, "Quitar widget") {
                    remove_folder(hwnd);
                } else {
                    to_desktop_level(hwnd); // el menu la activo: volver a la capa del escritorio
                }
            } else if let Some(i) = hit(hwnd, lp) {
                select(hwnd, Some(i));
                if menu(hwnd, "Quitar de la carpeta") {
                    if let Some(e) = with_folder(hwnd, |f| f.entries.remove(i)) {
                        release(e);
                    }
                    select(hwnd, None);
                    layout(hwnd);
                    save();
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub(super) unsafe fn select(panel: HWND, i: Option<usize>) {
    with_folder(panel, |f| f.selected = i);
    render_box(panel);
}

pub(super) fn corner_at(rc: &RECT, pt: POINT) -> i32 {
    let l = pt.x - rc.left < GRIP;
    let r = rc.right - pt.x <= GRIP;
    let t = pt.y - rc.top < GRIP;
    let b = rc.bottom - pt.y <= GRIP;
    match (l, r, t, b) {
        (true, _, true, _) => 1,
        (_, true, true, _) => 2,
        (true, _, _, true) => 3,
        (_, true, _, true) => 4,
        _ => 0,
    }
}

pub(super) unsafe fn on_down(hwnd: HWND) {
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let mut rc = RECT::default();
    let _ = GetWindowRect(hwnd, &mut rc);
    let _ = SetCapture(hwnd);
    // las esquinas redimensionan, pero solo si el widget esta suelto
    let free = with_folder(hwnd, |f| f.dock.is_none()).unwrap_or(false);
    let corner = if free { corner_at(&rc, pt) } else { 0 };
    DRAG.with(|d| {
        d.set(Some(Drag {
            hwnd,
            cx: pt.x,
            cy: pt.y,
            wx: rc.left,
            wy: rc.top,
            ws: rc.right - rc.left,
            corner,
            moved: false,
        }))
    });
}

pub(super) unsafe fn on_move(hwnd: HWND) {
    // sin arrastre no pasa nada: las cajas solo se abren con clic
    let Some(mut d) = DRAG.with(|d| d.get()) else {
        return;
    };
    if d.hwnd != hwnd {
        return;
    }
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let (dx, dy) = (pt.x - d.cx, pt.y - d.cy);
    if !d.moved && dx.abs() < 4 && dy.abs() < 4 {
        return; // todavia es un clic, no un arrastre
    }
    let panel = with_folder(hwnd, |f| f.panel).filter(|p| IsWindowVisible(*p).as_bool());
    d.moved = true;
    DRAG.with(|c| c.set(Some(d)));
    if d.corner != 0 {
        // redimensionar desde una esquina, con minimo y maximo
        if panel.is_some() {
            close_box(hwnd);
        }
        let delta = match d.corner {
            1 => -(dx + dy) / 2,
            2 => (dx - dy) / 2,
            3 => (dy - dx) / 2,
            _ => (dx + dy) / 2,
        };
        let s = (d.ws + delta).clamp(ICON_MIN, ICON_MAX);
        let (l, t) = match d.corner {
            1 => (d.wx + d.ws - s, d.wy + d.ws - s),
            2 => (d.wx, d.wy + d.ws - s),
            3 => (d.wx + d.ws - s, d.wy),
            _ => (d.wx, d.wy),
        };
        let (x, y) = clamp(l, t, s, s);
        let _ = SetWindowPos(hwnd, None, x, y, s, s, SWP_NOZORDER | SWP_NOACTIVATE);
        with_folder(hwnd, |f| {
            f.free = s;
            f.size = s;
        });
        render_icon(hwnd);
        return;
    }
    let mut cur = RECT::default();
    let _ = GetWindowRect(hwnd, &mut cur);
    let (nx, ny) = clamp(d.wx + dx, d.wy + dy, cur.right - cur.left, cur.bottom - cur.top);
    let _ = SetWindowPos(
        hwnd,
        None,
        nx,
        ny,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    );
    if panel.is_some() {
        close_box(hwnd); // al arrastrar, la caja se repliega
    }
}

pub(super) unsafe fn on_up(hwnd: HWND) {
    let _ = ReleaseCapture();
    let Some(d) = DRAG.with(|c| c.take()) else {
        return;
    };
    if d.moved {
        if d.corner != 0 {
            save(); // solo se redimensiono
            return;
        }
        // al soltar cerca de un borde sin barra de tareas se acopla; si no, queda libre
        let mut rc = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rc);
        match free_edge(&rc) {
            Some(edge) => dock_folder(hwnd, edge, &rc),
            None => undock_folder(hwnd, &rc),
        }
        save();
    } else if is_open(hwnd) {
        close_box(hwnd);
    } else {
        open_box(hwnd);
    }
}