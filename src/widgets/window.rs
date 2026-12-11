//! Ventanas de los widgets: crear, posicionar, abrir/cerrar la caja y animarla.

use super::*;

// ---------------------------------------------------------------------------
// Ventanas
// ---------------------------------------------------------------------------

pub(super) unsafe fn ensure_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let cls = wide(CLASS);
        if let Ok(hinst) = GetModuleHandleW(PCWSTR::null()) {
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
        }
    });
}

/// Crea una ventana oculta que acepta archivos arrastrados.
pub(super) unsafe fn create_win(role: isize, ex: WINDOW_EX_STYLE, x: i32, y: i32, w: i32, h: i32) -> Option<HWND> {
    ensure_class();
    let cls = wide(CLASS);
    let hinst = GetModuleHandleW(PCWSTR::null()).ok()?;
    let hwnd = CreateWindowExW(
        ex,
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
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, role);
    round(hwnd, w, h);
    DragAcceptFiles(hwnd, true);
    Some(hwnd)
}

/// Baja la ventana a la capa del escritorio: justo encima del fondo (Progman /
/// WorkerW) y por debajo de cualquier ventana normal. Las ventanas "siempre
/// encima" (barra de tareas...) siguen por encima de ella.
pub(super) unsafe fn to_desktop_level(hwnd: HWND) {
    struct Ctx {
        me: HWND,
        prev: Option<HWND>,
        above: Option<HWND>,
        found: bool,
    }
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let c = &mut *(l.0 as *mut Ctx);
        if h == c.me {
            return BOOL(1);
        }
        let mut buf = [0u16; 32];
        let n = GetClassNameW(h, &mut buf).max(0) as usize;
        let cls = String::from_utf16_lossy(&buf[..n]);
        if cls == "Progman" || cls == "WorkerW" {
            c.above = c.prev; // la ventana normal mas baja
            c.found = true;
            return BOOL(0);
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOPMOST.0 == 0 {
            c.prev = Some(h);
        }
        BOOL(1)
    }
    // fuera del grupo "siempre encima" (si estaba) y luego justo debajo de la
    // ventana normal mas baja
    let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    let mut ctx = Ctx { me: hwnd, prev: None, above: None, found: false };
    let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut _ as isize));
    if let (true, Some(after)) = (ctx.found, ctx.above) {
        let _ = SetWindowPos(hwnd, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Widgets que son una ventana mientras estan sueltos y solo se vuelven boton
/// (icono) cuando se acoplan a una barra.
pub(super) fn window_kind(k: Kind) -> bool {
    matches!(k, Kind::Settings | Kind::Media | Kind::Clock | Kind::Perf)
}

/// `true` si el widget es de los que son ventana y ahora mismo esta suelto.
pub(super) unsafe fn window_mode(hwnd: HWND) -> bool {
    with_folder(hwnd, |f| window_kind(f.kind) && f.dock.is_none()).unwrap_or(false)
}

/// Convierte el widget en ventana fija con su esquina superior izquierda en (x, y).
/// El icono queda oculto y solo sirve de ancla para guardar la posicion.
pub(super) unsafe fn enter_window_mode_xy(icon: HWND, x: i32, y: i32) {
    let Some((panel, kind, free)) = with_folder(icon, |f| {
        f.dock = None;
        f.size = f.free;
        f.selected = None;
        f.anim = None;
        f.frame = None;
        f.leave = None;
        f.pe = 1.0;
        (f.panel, f.kind, f.free)
    }) else {
        return;
    };
    let (w, h) = box_size(kind, 0);
    let (x, y) = clamp(x, y, w, h);
    let _ = ShowWindow(icon, SW_HIDE);
    let _ = SetWindowPos(icon, HWND_NOTOPMOST, x, y, free, free, SWP_NOACTIVATE);
    let _ = SetWindowPos(panel, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    to_desktop_level(panel);
    render_box(panel);
    let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
    // el temporizador tambien refresca el reproductor
    let _ = SetTimer(panel, TIMER_HIDE, 15, None);
}

/// Igual que `enter_window_mode_xy`, pero centrando la ventana en (cx, cy).
pub(super) unsafe fn enter_window_mode(icon: HWND, cx: i32, cy: i32) {
    let Some(kind) = with_folder(icon, |f| f.kind) else {
        return;
    };
    let (w, h) = box_size(kind, 0);
    enter_window_mode_xy(icon, cx - w / 2, cy - h / 2);
}

pub(super) unsafe fn round(hwnd: HWND, w: i32, h: i32) {
    let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, 24, 24);
    let _ = SetWindowRgn(hwnd, rgn, true);
}

pub(super) unsafe fn create_folder(x: i32, y: i32, size: i32, kind: Kind) -> Option<HWND> {
    let size = size.clamp(ICON_MIN, ICON_MAX);
    let (x, y) = clamp(x, y, size, size);
    // El icono es "layered" (vidrio oscuro transparente) y nunca roba el foco;
    // la caja si, para saber cuando lo pierde.
    let icon = create_win(
        ROLE_ICON,
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
        x,
        y,
        size,
        size,
    )?;
    let _ = SetWindowRgn(icon, HRGN::default(), false);
    let Some(panel) = create_win(ROLE_BOX, WS_EX_TOOLWINDOW | WS_EX_LAYERED, x, y, ICON, ICON) else {
        let _ = DestroyWindow(icon);
        return None;
    };
    // sin region: las esquinas salen de la transparencia por pixel
    let _ = SetWindowRgn(panel, HRGN::default(), false);
    FOLDERS.with(|s| {
        s.borrow_mut().push(Folder {
            icon,
            panel,
            entries: Vec::new(),
            scroll: 0,
            selected: None,
            pressed: false,
            dock: None,
            order: 0,
            size,
            free: size,
            kind,
            anim: None,
            frame: None,
            pe: 0.0,
            leave: None,
        })
    });
    // la ventana se muestra con `reveal` (con o sin pop-in)
    Some(icon)
}

/// Area util del monitor mas cercano al punto (sin la barra de tareas).
pub(super) fn work_area(x: i32, y: i32) -> RECT {
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(m, &mut mi).as_bool() {
            return mi.rcWork;
        }
    }
    let (sw, sh) = screen_size();
    RECT { left: 0, top: 0, right: sw, bottom: sh }
}

/// Mantiene un rectangulo w x h dentro del area util (sin salirse ni pisar la
/// barra de tareas).
pub(super) fn clamp(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let r = work_area(x + w / 2, y + h / 2);
    (
        x.clamp(r.left, (r.right - w).max(r.left)),
        y.clamp(r.top, (r.bottom - h).max(r.top)),
    )
}

/// Borde de pantalla (sin barra de tareas) al que `rc` esta lo bastante cerca
/// como para acoplarse.
pub(super) fn free_edge(rc: &RECT) -> Option<Edge> {
    let (cx, cy) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
    unsafe {
        let m = MonitorFromPoint(POINT { x: cx, y: cy }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(m, &mut mi).as_bool() {
            return None;
        }
        let (mo, wk) = (mi.rcMonitor, mi.rcWork);
        let mut best: Option<(i32, Edge)> = None;
        let mut consider = |free: bool, dist: i32, e: Edge| {
            if free && dist <= DOCK_SNAP && best.map_or(true, |b| dist < b.0) {
                best = Some((dist, e));
            }
        };
        // un borde es "libre" si la barra de tareas no le quita espacio
        consider(wk.left == mo.left, rc.left - mo.left, Edge::Left);
        consider(wk.right == mo.right, mo.right - rc.right, Edge::Right);
        consider(wk.top == mo.top, rc.top - mo.top, Edge::Top);
        consider(wk.bottom == mo.bottom, mo.bottom - rc.bottom, Edge::Bottom);
        best.map(|b| b.1)
    }
}

/// Donde va la caja respecto a su icono (hacia dentro de la pantalla si esta
/// acoplado).
pub(super) fn panel_pos(rc: &RECT, dock: Option<Edge>, w: i32, h: i32) -> (i32, i32) {
    let (cx, cy) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
    let wa = work_area(cx, cy);
    let (x, y) = match dock {
        Some(Edge::Left) => (rc.right + 8, cy - h / 2),
        Some(Edge::Right) => (rc.left - 8 - w, cy - h / 2),
        Some(Edge::Top) => (cx - w / 2, rc.bottom + 8),
        Some(Edge::Bottom) => (cx - w / 2, rc.top - 8 - h),
        None => {
            // debajo del icono si cabe; si no, encima
            let y = if rc.bottom + 8 + h <= wa.bottom { rc.bottom + 8 } else { rc.top - 8 - h };
            (cx - w / 2, y)
        }
    };
    clamp(x, y, w, h)
}

pub(super) fn rows_for(n: usize) -> i32 {
    ((n as i32 + COLS - 1) / COLS).max(1)
}

/// Ajusta tamano y posicion de la caja junto a su icono.
pub(super) unsafe fn layout(hwnd: HWND) {
    let Some((icon, panel, n, dock, kind)) = with_folder(hwnd, |f| {
        f.scroll = f.scroll.clamp(0, (rows_for(f.entries.len()) - ROWS).max(0));
        (f.icon, f.panel, f.entries.len(), f.dock, f.kind)
    }) else {
        return;
    };
    let (w, h) = box_size(kind, n);
    let mut rc = RECT::default();
    let _ = GetWindowRect(icon, &mut rc);
    if window_kind(kind) && dock.is_none() {
        // ventana suelta: la caja ocupa el lugar del icono (que esta oculto)
        let (x, y) = clamp(rc.left, rc.top, w, h);
        if x != rc.left || y != rc.top {
            let _ = SetWindowPos(icon, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let _ = SetWindowPos(panel, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        render_box(panel);
        return;
    }
    let (x, y) = panel_pos(&rc, dock, w, h);
    let _ = SetWindowPos(panel, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    render_box(panel);
    render_icon(icon);
}

/// Tamano de la caja segun el tipo de widget.
pub(super) fn box_size(kind: Kind, n: usize) -> (i32, i32) {
    match kind {
        Kind::Folder => (COLS * CELL + PAD * 2, rows_for(n).min(ROWS) * CELL + PAD * 2),
        Kind::Settings => (SET_W, set_height(crate::wallpaper::list().len())),
        Kind::Picker => (PICK_W, PICK_TOP + picker_kinds().len() as i32 * PICK_ROW + PAD),
        Kind::Media => (MEDIA_W, MEDIA_H),
        Kind::Clock => clock_size(),
        Kind::Perf => perf::size(),
    }
}

pub(super) unsafe fn mouse_down() -> bool {
    GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0
}

/// Caja visible y no en proceso de cerrarse.
pub(super) unsafe fn is_open(hwnd: HWND) -> bool {
    let Some((panel, anim)) = with_folder(hwnd, |f| (f.panel, f.anim)) else {
        return false;
    };
    IsWindowVisible(panel).as_bool() && anim.map_or(true, |a| a.opening)
}

pub(super) unsafe fn open_box(hwnd: HWND) {
    let down = mouse_down();
    let Some(panel) = with_folder(hwnd, |f| {
        f.selected = None;
        f.pressed = down;
        f.leave = None;
        f.panel
    }) else {
        return;
    };
    let visible = IsWindowVisible(panel).as_bool();
    if !visible {
        with_folder(panel, |f| {
            f.pe = 0.0;
            f.anim = None;
            f.frame = None;
        });
        layout(panel);
    }
    begin_anim(panel, true);
    if !visible {
        // sin activar: no le quita el foco a lo que se este escribiendo
        let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
    }
    let _ = SetTimer(panel, TIMER_HIDE, 15, None);
}

pub(super) unsafe fn close_box(hwnd: HWND) {
    let Some(panel) = with_folder(hwnd, |f| f.panel) else {
        return;
    };
    let closing = with_folder(panel, |f| f.anim.is_some_and(|a| !a.opening)).unwrap_or(false);
    if closing || !IsWindowVisible(panel).as_bool() {
        return;
    }
    let _ = KillTimer(panel, TIMER_HIDE);
    with_folder(panel, |f| {
        if f.anim.is_none() {
            f.pe = 1.0;
        }
    });
    begin_anim(panel, false);
}

/// Empieza (o invierte) la animacion de despliegue/repliegue.
pub(super) unsafe fn begin_anim(panel: HWND, opening: bool) {
    let animating = with_folder(panel, |f| f.anim.is_some() && f.frame.is_some()).unwrap_or(false);
    if !animating {
        let mut rc = RECT::default();
        let _ = GetWindowRect(panel, &mut rc);
        if let Some(c) = compose_box(panel) {
            let frame = Frame {
                px: c.pixels().to_vec(),
                w: c.w as i32,
                h: c.h as i32,
                x: rc.left,
                y: rc.top,
            };
            with_folder(panel, |f| f.frame = Some(Arc::new(frame)));
        }
    }
    let pe = with_folder(panel, |f| {
        let e0 = f.pe;
        f.anim = Some(Anim { start: Instant::now(), opening, e0 });
        e0
    })
    .unwrap_or(0.0);
    let _ = SetTimer(panel, TIMER_ANIM, 10, None);
    anim_frame(panel, 1.0 - (1.0 - pe).powi(3));
}

/// Un cuadro: la caja crece desde el icono (o se encoge hacia el) mientras se
/// vuelve opaca (o transparente).
pub(super) unsafe fn anim_frame(panel: HWND, e: f32) {
    let Some((Some(fr), icon)) = with_folder(panel, |f| (f.frame.clone(), f.icon)) else {
        return;
    };
    let mut ir = RECT::default();
    let _ = GetWindowRect(icon, &mut ir);
    let lerp = |a: i32, b: i32| a + ((b - a) as f32 * e) as i32;
    let (l, t) = (lerp(ir.left, fr.x), lerp(ir.top, fr.y));
    let (r, b) = (lerp(ir.right, fr.x + fr.w), lerp(ir.bottom, fr.y + fr.h));
    let (w, h) = ((r - l).max(2), (b - t).max(2));
    let Some(c) = Canvas::new(w as u32, h as u32) else {
        return;
    };
    scale_bilinear(&fr.px, fr.w, fr.h, c.pixels(), w, h);
    let pt = POINT { x: l, y: t };
    present(panel, &c, Some(&pt), (255.0 * e.clamp(0.0, 1.0)) as u8);
}

pub(super) unsafe fn anim_tick(panel: HWND) {
    let Some(a) = with_folder(panel, |f| f.anim).flatten() else {
        let _ = KillTimer(panel, TIMER_ANIM);
        return;
    };
    let t = (a.start.elapsed().as_secs_f32() * 1000.0 / ANIM_MS).min(1.0);
    let p = if a.opening { a.e0 + (1.0 - a.e0) * t } else { a.e0 * (1.0 - t) };
    with_folder(panel, |f| f.pe = p);
    anim_frame(panel, 1.0 - (1.0 - p).powi(3));
    if t >= 1.0 {
        let _ = KillTimer(panel, TIMER_ANIM);
        with_folder(panel, |f| {
            f.anim = None;
            f.frame = None;
        });
        if a.opening {
            layout(panel); // tamano y dibujo definitivos
        } else {
            let _ = ShowWindow(panel, SW_HIDE);
        }
    }
}

/// Redibuja el reloj y el rendimiento dos veces por segundo.
unsafe fn refresh_live(panel: HWND) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
    let Some((kind, anim)) = with_folder(panel, |f| (f.kind, f.anim.is_some())) else {
        return;
    };
    let slot = match kind {
        Kind::Clock => 0,
        Kind::Perf => 1,
        _ => return,
    };
    if anim || !IsWindowVisible(panel).as_bool() {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if now.saturating_sub(LAST[slot].load(Ordering::Relaxed)) < 500 {
        return;
    }
    LAST[slot].store(now, Ordering::Relaxed);
    if kind == Kind::Perf {
        perf::sample(); // historial y procesos
    }
    // Si se cambio el formato en Ajustes, la caja cambia de tamano.
    let (w, h) = box_size(kind, 0);
    let mut rc = RECT::default();
    let _ = GetWindowRect(panel, &mut rc);
    if rc.right - rc.left != w || rc.bottom - rc.top != h {
        layout(panel);
    } else {
        render_box(panel);
    }
}

/// Cierra la caja cuando se suelta un clic fuera de ella (al mirar el soltar y
/// no el pulsar se puede arrastrar un archivo desde el escritorio hasta la caja)
/// o cuando el mouse lleva mucho tiempo lejos del icono y de la caja.
pub(super) unsafe fn on_hide_timer(panel: HWND) {
    if with_folder(panel, |f| f.kind == Kind::Media).unwrap_or(false)
        && IsWindowVisible(panel).as_bool()
    {
        static LAST_MEDIA_REDRAW: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let prev = LAST_MEDIA_REDRAW.load(std::sync::atomic::Ordering::Relaxed);
        if now_ms.saturating_sub(prev) >= 200 {
            LAST_MEDIA_REDRAW.store(now_ms, std::sync::atomic::Ordering::Relaxed);
            render_box(panel);
        }
    }

    refresh_live(panel);

    // las ventanas sueltas no se cierran nunca: solo se refrescan
    if window_mode(panel) {
        return;
    }
    if MENU_OPEN.with(|m| m.get()) {
        return;
    }
    let down = mouse_down();
    let Some((icon, released)) = with_folder(panel, |f| {
        let released = f.pressed && !down;
        f.pressed = down;
        (f.icon, released)
    }) else {
        return;
    };
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let rect_of = |h: HWND, grow: i32| {
        let mut rc = RECT::default();
        let _ = GetWindowRect(h, &mut rc);
        RECT {
            left: rc.left - grow,
            top: rc.top - grow,
            right: rc.right + grow,
            bottom: rc.bottom + grow,
        }
    };

    // mucho tiempo con el mouse lejos
    let near = PtInRect(&rect_of(panel, 10), pt).as_bool()
        || PtInRect(&rect_of(icon, 10), pt).as_bool();
    let gone = with_folder(panel, |f| {
        if near || down {
            f.leave = None;
            false
        } else {
            f.leave.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(AWAY_MS)
        }
    })
    .unwrap_or(false);
    if gone {
        close_box(panel);
        return;
    }

    // clic fuera
    if !released {
        return;
    }
    let inside = |h: HWND| PtInRect(&rect_of(h, 0), pt).as_bool();
    // el icono ya abre/cierra por su cuenta
    if !inside(panel) && !inside(icon) {
        close_box(panel);
    }
}