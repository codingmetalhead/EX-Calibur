//! Cajas que no son carpeta: selector de tipo, ajustes de wallpaper y multimedia.

use super::*;

// ---------------------------------------------------------------------------
// Cajas de los widgets que no son carpeta: selector de tipo, ajustes, multimedia
// ---------------------------------------------------------------------------

pub(super) fn folder_box(hwnd: HWND) -> bool {
    with_folder(hwnd, |f| f.kind == Kind::Folder).unwrap_or(true)
}

pub(super) fn lp_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32)
}

/// Casillas de la cuadricula: los wallpapers + una vacia con "+" (si caben mas).
pub(super) fn set_tiles(n: usize) -> usize {
    if n < crate::wallpaper::MAX { n + 1 } else { n }
}

pub(super) fn set_rows(n: usize) -> i32 {
    ((set_tiles(n) as i32 + WP_COLS - 1) / WP_COLS).max(1)
}

pub(super) fn tile_rect(i: usize) -> (i32, i32) {
    let (c, r) = (i as i32 % WP_COLS, i as i32 / WP_COLS);
    (PAD + c * (TILE + TILE_GAP), TILES_TOP + r * (TILE + TILE_GAP))
}

/// Fila `k` de sliders (0 velocidad, 1 opacidad, 2 desenfoque), debajo de la cuadricula.
pub(super) fn slider_y0(n: usize, k: i32) -> i32 {
    TILES_TOP + set_rows(n) * (TILE + TILE_GAP) + 4 + k * SL_H
}

pub(super) fn set_height(n: usize) -> i32 {
    slider_y0(n, 3) + 4
}

pub(super) fn tile_at(x: i32, y: i32, n: usize) -> Option<usize> {
    (0..set_tiles(n)).find(|i| {
        let (tx, ty) = tile_rect(*i);
        x >= tx && x < tx + TILE && y >= ty && y < ty + TILE
    })
}

/// Slider bajo el punto: 0 velocidad, 1 opacidad, 2 desenfoque al cambiar.
pub(super) fn ctl_at(x: i32, y: i32, n: usize) -> Option<u8> {
    if x < PAD || x > SET_W - PAD {
        return None;
    }
    (0..3)
        .find(|k| y >= slider_y0(n, *k) + 14 && y < slider_y0(n, *k) + 46)
        .map(|k| k as u8)
}

pub(super) fn picker_index(x: i32, y: i32) -> Option<usize> {
    if y < PICK_TOP || x < PAD || x >= PICK_W - PAD {
        return None;
    }
    let i = ((y - PICK_TOP) / PICK_ROW) as usize;
    (i < picker_kinds().len()).then_some(i)
}

pub(super) fn media_btn(i: usize) -> (i32, i32, i32, i32) {
    (30 + i as i32 * 68, 144, 56, 40)
}

pub(super) fn seek_hit(x: i32, y: i32) -> bool {
    x >= SEEK_X0 - 6 && x <= SEEK_X0 + SEEK_W + 6 && y >= SEEK_Y - 14 && y <= SEEK_Y + 12
}

pub(super) fn seek_ratio_at(x: i32) -> f32 {
    ((x - SEEK_X0) as f32 / SEEK_W as f32).clamp(0.0, 1.0)
}

pub(super) fn media_index(x: i32, y: i32) -> Option<usize> {
    (0..3).find(|i| {
        let (bx, by, bw, bh) = media_btn(*i);
        x >= bx && x < bx + bw && y >= by && y < by + bh
    })
}

pub(super) fn vol_hit(x: i32, y: i32) -> bool {
    x >= VOL_X0 - 8 && x <= VOL_X0 + VOL_W + 8 && y >= VOL_Y - 12 && y <= VOL_Y + 12
}

pub(super) fn vol_ratio_at(x: i32) -> f32 {
    ((x - VOL_X0) as f32 / VOL_W as f32).clamp(0.0, 1.0)
}

pub(super) unsafe fn set_ctl(idx: u8, x: i32) {
    let t = ((x - TRACK_X0) as f32 / TRACK_W as f32).clamp(0.0, 1.0);
    match idx {
        0 => crate::wallpaper::set_speed(((0.25 + t * 1.75) * 20.0).round() / 20.0),
        1 => crate::wallpaper::set_opacity(((0.1 + t * 0.9) * 100.0).round() / 100.0),
        2 => crate::wallpaper::set_transition((t * 3.0 * 10.0).round() / 10.0),
        _ => {}
    }
}

/// Selector de archivos del sistema (videos y GIF).
pub(super) unsafe fn pick_video(owner: HWND) -> Option<String> {
    let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    let name = wide("Videos y GIF");
    let pat = wide("*.mp4;*.webm;*.gif");
    let spec = [COMDLG_FILTERSPEC {
        pszName: PCWSTR(name.as_ptr()),
        pszSpec: PCWSTR(pat.as_ptr()),
    }];
    dlg.SetFileTypes(&spec).ok()?;
    let title = wide("Añadir wallpaper");
    let _ = dlg.SetTitle(PCWSTR(title.as_ptr()));
    dlg.Show(owner).ok()?;
    let item = dlg.GetResult().ok()?;
    let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

pub(super) unsafe fn add_wallpaper_dialog(panel: HWND) {
    MENU_OPEN.with(|m| m.set(true)); // no cerrar la caja mientras el dialogo esta abierto
    let p = pick_video(panel);
    MENU_OPEN.with(|m| m.set(false));
    if let Some(p) = p {
        crate::wallpaper::add_path(&p);
    }
}

/// Miniatura cuadrada (THUMB x THUMB, BGRA premultiplicado) de un video/GIF, en cache.
pub(super) unsafe fn tile_thumb(path: &str) -> Arc<Vec<u8>> {
    if let Some(t) = THUMBS.with(|t| t.borrow().iter().find(|x| x.0 == path).map(|x| x.1.clone())) {
        return t;
    }
    // fuera del prestamo: la shell puede bombear mensajes
    let img = shell_thumb(path).or_else(|| load_img(path));
    let px = match img {
        Some(i) => scaled(&crop_square(&i), THUMB),
        None => vec![40u8; (THUMB * THUMB * 4) as usize], // gris si no hay miniatura
    };
    let a = Arc::new(px);
    THUMBS.with(|t| t.borrow_mut().push((path.to_string(), a.clone())));
    a
}

pub(super) unsafe fn shell_thumb(path: &str) -> Option<Img> {
    let p = wide(path);
    let f: IShellItemImageFactory =
        SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None::<&IBindCtx>).ok()?;
    let hbm = f.GetImage(SIZE { cx: THUMB, cy: THUMB }, SIIGBF_BIGGERSIZEOK).ok()?;
    let img = read_bitmaps(hbm, HBITMAP::default());
    let _ = DeleteObject(HGDIOBJ(hbm.0));
    img
}

pub(super) fn crop_square(img: &Img) -> Img {
    let s = img.w.min(img.h);
    let (ox, oy) = ((img.w - s) / 2, (img.h - s) / 2);
    let mut px = Vec::with_capacity((s * s * 4) as usize);
    for y in 0..s {
        let o = (((y + oy) * img.w + ox) * 4) as usize;
        px.extend_from_slice(&img.px[o..o + (s * 4) as usize]);
    }
    Img { w: s, h: s, px }
}

/// `true` si (x, y) cae sobre un control de la ventana (boton, slider, miniatura).
unsafe fn on_control(panel: HWND, x: i32, y: i32) -> bool {
    match with_folder(panel, |f| f.kind) {
        Some(Kind::Media) => seek_hit(x, y) || vol_hit(x, y) || media_index(x, y).is_some(),
        Some(Kind::Settings) => {
            let n = crate::wallpaper::list().len();
            tile_at(x, y, n).is_some() || ctl_at(x, y, n).is_some()
        }
        Some(Kind::Perf) => perf::hit_at(x, y).is_some(),
        // sin controles: se arrastran desde cualquier punto
        Some(Kind::Clock) => false,
        _ => true,
    }
}

/// Empieza a arrastrar una ventana suelta desde una zona sin controles.
unsafe fn window_drag_begin(panel: HWND) {
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let mut rc = RECT::default();
    let _ = GetWindowRect(panel, &mut rc);
    let _ = SetCapture(panel);
    DRAG.with(|d| {
        d.set(Some(Drag {
            hwnd: panel,
            cx: pt.x,
            cy: pt.y,
            wx: rc.left,
            wy: rc.top,
            ws: rc.right - rc.left,
            corner: 0,
            moved: false,
        }))
    });
}

/// Mueve la ventana si se esta arrastrando; `true` si habia un arrastre en curso.
unsafe fn window_drag_move(panel: HWND) -> bool {
    let Some(mut d) = DRAG.with(|d| d.get()).filter(|d| d.hwnd == panel) else {
        return false;
    };
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let (dx, dy) = (pt.x - d.cx, pt.y - d.cy);
    if !d.moved && dx.abs() < 4 && dy.abs() < 4 {
        return true; // todavia es un clic
    }
    d.moved = true;
    DRAG.with(|c| c.set(Some(d)));
    let mut cur = RECT::default();
    let _ = GetWindowRect(panel, &mut cur);
    let (w, h) = (cur.right - cur.left, cur.bottom - cur.top);
    let (nx, ny) = clamp(d.wx + dx, d.wy + dy, w, h);
    let _ = SetWindowPos(panel, None, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    // el icono oculto va con la ventana: de ahi sale la posicion que se guarda
    if let Some(icon) = with_folder(panel, |f| f.icon) {
        let _ = SetWindowPos(icon, None, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    true
}

pub(super) unsafe fn panel_down(panel: HWND, lp: LPARAM) {
    let (x, y) = lp_xy(lp);
    if window_mode(panel) && !on_control(panel, x, y) {
        window_drag_begin(panel);
        return;
    }
    match with_folder(panel, |f| f.kind) {
        Some(Kind::Picker) => {
            if let Some(i) = picker_index(x, y) {
                if let Some((id, _)) = picker_kinds().get(i) {
                    if let Some(k) = Kind::parse(id) {
                        convert(panel, k);
                    }
                }
            }
        }
        Some(Kind::Media) => {
            if vol_hit(x, y) {
                SLIDER.with(|s| s.set(Some((panel, 254))));
                let _ = SetCapture(panel);
                crate::mediactl::set_volume(vol_ratio_at(x));
                render_box(panel);
                return;
            }
            if seek_hit(x, y) {
                SLIDER.with(|s| s.set(Some((panel, 255))));
                let _ = SetCapture(panel);
                crate::mediactl::seek_ratio(seek_ratio_at(x));
                render_box(panel);
                return;
            }
            if let Some(i) = media_index(x, y) {
                select(panel, Some(i));
                crate::mediactl::send(crate::mediactl::ALL[i]);
                render_box(panel);
            }
        }
        Some(Kind::Settings) => {
            let n = crate::wallpaper::list().len();
            if let Some(i) = tile_at(x, y, n) {
                let (tx, ty) = tile_rect(i);
                if i >= n {
                    add_wallpaper_dialog(panel); // casilla vacia con "+"
                } else if n > 1 && (x - (tx + TILE - 9)).pow(2) + (y - (ty + 9)).pow(2) <= 11 * 11 {
                    crate::wallpaper::remove(i); // la "x"
                } else if i > 0 {
                    crate::wallpaper::make_current(i);
                }
                layout(panel); // la lista cambio: nuevo tamano y dibujo
            } else if let Some(i) = ctl_at(x, y, n) {
                SLIDER.with(|s| s.set(Some((panel, i))));
                let _ = SetCapture(panel);
                set_ctl(i, x);
                render_box(panel);
            }
        }
        Some(Kind::Perf) => {
            if let Some(hit) = perf::hit_at(x, y) {
                if perf::apply(hit) {
                    layout(panel); // contraer / expandir cambia el tamano
                } else {
                    render_box(panel);
                }
            }
        }
        _ => {}
    }
}

pub(super) unsafe fn panel_move(panel: HWND, lp: LPARAM) {
    if window_drag_move(panel) {
        return;
    }
    let (x, y) = lp_xy(lp);
    if let Some((h, i)) = SLIDER.with(|s| s.get()) {
        if h == panel {
            if i == 255 {
                crate::mediactl::seek_ratio(seek_ratio_at(x));
            } else if i == 254 {
                crate::mediactl::set_volume(vol_ratio_at(x));
            } else {
                set_ctl(i, x);
            }
            render_box(panel);
        }
        return;
    }
    let kind = with_folder(panel, |f| f.kind);
    if kind == Some(Kind::Picker) || kind == Some(Kind::Media) {
        let sel = if kind == Some(Kind::Picker) {
            picker_index(x, y)
        } else {
            media_index(x, y)
        };
        let changed = with_folder(panel, |f| {
            let c = f.selected != sel;
            f.selected = sel;
            c
        })
        .unwrap_or(false);
        if changed {
            render_box(panel);
        }
    }
}

pub(super) unsafe fn panel_up() {
    if let Some((_, idx)) = SLIDER.with(|s| s.take()) {
        let _ = ReleaseCapture();
        if idx == 255 || idx == 254 {
            crate::mediactl::trigger_refresh_if_stale();
        } else {
            crate::wallpaper::save();
        }
    }
    // fin del arrastre de una ventana suelta: cerca de un borde se acopla (pasa a boton)
    let dragged = DRAG
        .with(|c| c.get())
        .filter(|d| with_folder(d.hwnd, |f| f.panel == d.hwnd).unwrap_or(false));
    if let Some(d) = dragged {
        DRAG.with(|c| c.set(None));
        let _ = ReleaseCapture();
        if d.moved {
            let mut rc = RECT::default();
            let _ = GetWindowRect(d.hwnd, &mut rc);
            match free_edge(&rc) {
                Some(edge) => dock_from_window(d.hwnd, edge, &rc),
                None => to_desktop_level(d.hwnd),
            }
            save();
        }
    }
}

/// Convierte el cuadrado "+" en el widget elegido.
pub(super) unsafe fn convert(panel: HWND, kind: Kind) {
    if !can_add(kind) {
        return;
    }
    close_box(panel); // primero: la animacion captura la caja con el contenido viejo
    let Some(icon) = with_folder(panel, |f| {
        f.kind = kind;
        f.selected = None;
        f.icon
    }) else {
        return;
    };
    if window_kind(kind) && with_folder(icon, |f| f.dock.is_none()).unwrap_or(false) {
        // wallpaper / multimedia sueltos: el cuadrado "+" se vuelve ventana
        let mut rc = RECT::default();
        let _ = GetWindowRect(icon, &mut rc);
        enter_window_mode(icon, (rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
    } else {
        render_icon(icon);
    }
    save();
}

/// Menu contextual de una sola opcion; `true` si se eligio.
pub(super) unsafe fn menu(hwnd: HWND, label: &str) -> bool {
    let Ok(menu) = CreatePopupMenu() else {
        return false;
    };
    let label = wide(label);
    let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(label.as_ptr()));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd); // necesario para que el menu se cierre al hacer clic fuera
    MENU_OPEN.with(|m| m.set(true));
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
    MENU_OPEN.with(|m| m.set(false));
    let _ = DestroyMenu(menu);
    cmd.0 == 1
}