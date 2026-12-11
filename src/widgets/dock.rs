//! Barras acopladas a los bordes de la pantalla.

use super::*;

// ---------------------------------------------------------------------------
// Barras acopladas a los bordes de la pantalla (fijas, centradas en el borde)
// ---------------------------------------------------------------------------

pub(super) unsafe fn start_dock_timer() {
    let ctl = HWND(CTL.with(|c| c.get()) as *mut _);
    if !ctl.0.is_null() {
        let _ = SetTimer(ctl, TIMER_DOCK, 16, None);
    }
}

pub(super) unsafe fn dock_folder(hwnd: HWND, edge: Edge, rc: &RECT) {
    let horiz = matches!(edge, Edge::Top | Edge::Bottom);
    let order = if horiz { (rc.left + rc.right) / 2 } else { (rc.top + rc.bottom) / 2 };
    with_folder(hwnd, |f| {
        f.dock = Some(edge);
        f.order = order;
        f.size = rc.right - rc.left;
    });
    let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    start_dock_timer();
}

/// Una ventana (wallpaper / multimedia) se suelta en una barra: deja de ser
/// ventana y pasa a ser un boton dentro de ella.
pub(super) unsafe fn dock_from_window(panel: HWND, edge: Edge, rc: &RECT) {
    let horiz = matches!(edge, Edge::Top | Edge::Bottom);
    let order = if horiz { (rc.left + rc.right) / 2 } else { (rc.top + rc.bottom) / 2 };
    let Some(icon) = with_folder(panel, |f| {
        f.dock = Some(edge);
        f.order = order;
        f.size = DOCK_MIN;
        f.pe = 0.0;
        f.anim = None;
        f.frame = None;
        f.icon
    }) else {
        return;
    };
    let _ = KillTimer(panel, TIMER_HIDE);
    let _ = ShowWindow(panel, SW_HIDE);
    let (cx, cy) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
    let s = DOCK_MIN;
    let _ = SetWindowPos(icon, HWND_TOPMOST, cx - s / 2, cy - s / 2, s, s, SWP_NOACTIVATE);
    render_icon(icon);
    let _ = ShowWindow(icon, SW_SHOWNOACTIVATE);
    start_dock_timer();
}

pub(super) unsafe fn undock_folder(hwnd: HWND, rc: &RECT) {
    // wallpaper / multimedia: al sacarlos de la barra vuelven a ser ventana
    let to_window = with_folder(hwnd, |f| f.dock.is_some() && window_kind(f.kind)).unwrap_or(false);
    if to_window {
        enter_window_mode(hwnd, (rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
        return;
    }
    let free = with_folder(hwnd, |f| {
        if f.dock.is_none() {
            return None;
        }
        f.dock = None;
        f.size = f.free;
        Some(f.free)
    })
    .flatten();
    let Some(s) = free else {
        // ya estaba suelto: solo se vuelve a bajar a la capa del escritorio
        to_desktop_level(hwnd);
        return;
    };
    let (cx, cy) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
    let (x, y) = clamp(cx - s / 2, cy - s / 2, s, s);
    let _ = SetWindowPos(hwnd, None, x, y, s, s, SWP_NOZORDER | SWP_NOACTIVATE);
    to_desktop_level(hwnd);
    render_icon(hwnd);
}

/// Mueve/redimensiona un icono acoplado solo si cambio algo.
pub(super) unsafe fn apply_icon(icon: HWND, x: i32, y: i32, s: i32) {
    let mut rc = RECT::default();
    let _ = GetWindowRect(icon, &mut rc);
    let (cw, ch) = (rc.right - rc.left, rc.bottom - rc.top);
    if rc.left == x && rc.top == y && cw == s && ch == s {
        return;
    }
    let _ = SetWindowPos(icon, None, x, y, s, s, SWP_NOZORDER | SWP_NOACTIVATE);
    if cw != s || ch != s {
        render_icon(icon);
    }
}

/// Deja la caja pegada a su icono mientras este crece o se mueve en la barra.
pub(super) unsafe fn reposition_panel(icon: HWND) {
    let Some((panel, dock, anim)) = with_folder(icon, |f| (f.panel, f.dock, f.anim)) else {
        return;
    };
    if anim.is_some() || !IsWindowVisible(panel).as_bool() {
        return;
    }
    let mut pr = RECT::default();
    let _ = GetWindowRect(panel, &mut pr);
    let mut rc = RECT::default();
    let _ = GetWindowRect(icon, &mut rc);
    let (x, y) = panel_pos(&rc, dock, pr.right - pr.left, pr.bottom - pr.top);
    if x != pr.left || y != pr.top {
        let _ = SetWindowPos(panel, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub(super) unsafe fn ensure_bar(key: (Edge, isize)) -> Option<(HWND, bool)> {
    if let Some(h) = BARS.with(|b| b.borrow().iter().find(|x| x.0 == key).map(|x| x.1)) {
        return Some((h, false));
    }
    // la barra solo es el fondo de vidrio: no recibe el mouse
    let ex = WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
    let h = create_win(ROLE_BAR, ex, 0, 0, 1, 1)?;
    let _ = SetWindowRgn(h, HRGN::default(), false);
    BARS.with(|b| b.borrow_mut().push((key, h)));
    Some((h, true))
}

pub(super) unsafe fn set_bar(bar: HWND, x: i32, y: i32, w: i32, h: i32) {
    let mut rc = RECT::default();
    let _ = GetWindowRect(bar, &mut rc);
    let visible = IsWindowVisible(bar).as_bool();
    if visible && rc.left == x && rc.top == y && rc.right - rc.left == w && rc.bottom - rc.top == h {
        return;
    }
    let Some(c) = Canvas::new(w as u32, h as u32) else {
        return;
    };
    for p in c.pixels().chunks_exact_mut(4) {
        p.copy_from_slice(&glass());
    }
    round_glass(c.pixels(), w, h);
    let pt = POINT { x, y };
    present(bar, &c, Some(&pt), 255);
    if !visible {
        let _ = ShowWindow(bar, SW_SHOWNOACTIVATE);
    }
}

pub(super) unsafe fn prune_bars(live: &[(Edge, isize)]) {
    let dead: Vec<HWND> = BARS.with(|b| {
        let mut dead = Vec::new();
        b.borrow_mut().retain(|x| {
            if live.contains(&x.0) {
                true
            } else {
                dead.push(x.1);
                false
            }
        });
        dead
    });
    for h in dead {
        let _ = DestroyWindow(h);
    }
}

#[derive(Clone, Copy)]
pub(super) struct DockItem {
    icon: HWND,
    panel: HWND,
    edge: Edge,
    order: i32,
    size: i32,
    closing: bool,
}

/// Cada ~16 ms: reparte los widgets acoplados dentro de su barra. La barra queda
/// pegada al borde de la pantalla y centrada; crece desde el centro segun cuantos
/// widgets tenga. Un widget solo se agranda si el mouse esta completamente sobre
/// el (o si su caja esta abierta).
pub(super) unsafe fn dock_tick() {
    let dragging = DRAG.with(|d| d.get()).filter(|d| d.moved).map(|d| d.hwnd);
    let items: Vec<DockItem> = FOLDERS.with(|s| {
        s.borrow()
            .iter()
            .filter_map(|f| {
                Some(DockItem {
                    icon: f.icon,
                    panel: f.panel,
                    edge: f.dock?,
                    order: f.order,
                    size: f.size,
                    closing: f.anim.is_some_and(|a| !a.opening),
                })
            })
            .collect()
    });
    if items.is_empty() {
        prune_bars(&[]);
        super::set_occupied(Vec::new());
        let ctl = HWND(CTL.with(|c| c.get()) as *mut _);
        let _ = KillTimer(ctl, TIMER_DOCK);
        return;
    }
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);

    let mut groups: Vec<((Edge, isize), Vec<DockItem>)> = Vec::new();
    for it in items {
        if Some(it.icon) == dragging {
            continue; // el que se esta arrastrando sale de la barra
        }
        let mon = MonitorFromWindow(it.icon, MONITOR_DEFAULTTONEAREST);
        let key = (it.edge, mon.0 as isize);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(it),
            None => groups.push((key, vec![it])),
        }
    }
    let live: Vec<(Edge, isize)> = groups.iter().map(|g| g.0).collect();
    prune_bars(&live);

    let mut bars: Vec<(i32, i32, i32, i32)> = Vec::new();
    for (key, mut v) in groups {
        v.sort_by_key(|i| i.order);
        let mon = MonitorFromWindow(v[0].icon, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            continue;
        }
        let m = mi.rcMonitor;
        let Some((bar, created)) = ensure_bar(key) else {
            continue;
        };
        // Si la taskbar de Windows esta visible y comparte este borde, los
        // widgets se anclan al borde opuesto para no quedar debajo de ella.
        let mut edge = key.0;
        if crate::win::native_visible() {
            let native = match crate::win::native_edge() {
                Some("left") => Some(Edge::Left),
                Some("right") => Some(Edge::Right),
                Some("top") => Some(Edge::Top),
                Some("bottom") => Some(Edge::Bottom),
                _ => None,
            };
            if native == Some(edge) {
                edge = match edge {
                    Edge::Left => Edge::Right,
                    Edge::Right => Edge::Left,
                    Edge::Top => Edge::Bottom,
                    Edge::Bottom => Edge::Top,
                };
            }
        }
        let horiz = matches!(edge, Edge::Top | Edge::Bottom);

        let mut sizes: Vec<i32> = Vec::new();
        for it in &v {
            let mut r = RECT::default();
            let _ = GetWindowRect(it.icon, &mut r);
            // solo crece si el mouse esta exactamente sobre este icono
            let over = PtInRect(&r, pt).as_bool();
            let mut target = if over { DOCK_MAX as f32 } else { DOCK_MIN as f32 };
            let open = IsWindowVisible(it.panel).as_bool() && !it.closing;
            if open {
                target = DOCK_MAX as f32;
            }
            let cur = it.size as f32;
            let mut n = cur + (target - cur) * 0.4;
            if (target - n).abs() < 1.0 {
                n = target;
            }
            sizes.push((n.round() as i32).clamp(DOCK_MIN, DOCK_MAX));
        }

        let n = sizes.len() as i32;
        let total = sizes.iter().sum::<i32>() + (n - 1) * DOCK_GAP + 2 * DOCK_PAD;
        let thick = sizes.iter().copied().max().unwrap_or(DOCK_MIN) + 2 * DOCK_PAD;
        // centrada a lo largo del borde real del monitor (sin descontar areas
        // de trabajo: la franja de una taskbar oculta no debe correr la barra)
        let (lo, hi) = if horiz { (m.left, m.right) } else { (m.top, m.bottom) };
        let c = ((lo + hi) / 2).clamp(lo + total / 2, (hi - total / 2).max(lo + total / 2));
        // Esquiva la barra propia si comparte monitor y ese mismo borde.
        let bar_here = crate::taskbar::rect().map_or(false, |r| {
            r.left < m.right && r.right > m.left && r.top < m.bottom && r.bottom > m.top
        });
        let occ = crate::taskbar::occupied();
        let mgn = |code: u8| match occ {
            Some((e, t)) if bar_here && e == code => t + DOCK_MARGIN + 6,
            _ => DOCK_MARGIN,
        };
        let (bx, by, bw, bh) = match edge {
            Edge::Left => (m.left + mgn(0), c - total / 2, thick, total),
            Edge::Right => (m.right - mgn(2) - thick, c - total / 2, thick, total),
            Edge::Top => (c - total / 2, m.top + mgn(1), total, thick),
            Edge::Bottom => (c - total / 2, m.bottom - mgn(3) - thick, total, thick),
        };
        bars.push((bx, by, bw, bh));
        set_bar(bar, bx, by, bw, bh);
        if created {
            // la barra recien creada quedo por encima: subir los iconos
            for it in &v {
                let _ = SetWindowPos(it.icon, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }

        let mut pos = DOCK_PAD;
        for (it, &s) in v.iter().zip(&sizes) {
            let (ix, iy) = if horiz {
                (bx + pos, by + (thick - s) / 2)
            } else {
                (bx + (thick - s) / 2, by + pos)
            };
            pos += s + DOCK_GAP;
            apply_icon(it.icon, ix, iy, s);
            with_folder(it.icon, |f| f.size = s);
            reposition_panel(it.icon);
        }
    }
    super::set_occupied(bars);
}

pub(super) unsafe fn remove_folder(hwnd: HWND) {
    // pop-out antes de destruir las ventanas
    let win = window_mode(hwnd);
    if let Some((icon, panel)) = with_folder(hwnd, |f| (f.icon, f.panel)) {
        if IsWindowVisible(panel).as_bool() {
            let _ = ShowWindow(panel, SW_HIDE);
        }
        if !win {
            pop(icon, false);
        }
    }
    let folder = FOLDERS.with(|s| {
        let mut s = s.borrow_mut();
        let i = s.iter().position(|f| f.icon == hwnd || f.panel == hwnd)?;
        Some(s.remove(i))
    });
    let Some(f) = folder else {
        return;
    };
    for e in f.entries {
        release(e);
    }
    let _ = DestroyWindow(f.panel);
    let _ = DestroyWindow(f.icon);
    save();
}