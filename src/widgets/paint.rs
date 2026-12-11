//! Dibujo (GDI con doble buffer) y utilidades de pintado de pixeles.

use super::*;

// ---------------------------------------------------------------------------
// Dibujo (GDI con doble buffer para que no parpadee)
// ---------------------------------------------------------------------------

pub(super) unsafe fn paint(hwnd: HWND, _is_icon: bool) {
    // todas las ventanas son "layered": se pintan con `present`, aqui solo se valida
    let mut ps = PAINTSTRUCT::default();
    let _ = BeginPaint(hwnd, &mut ps);
    let _ = EndPaint(hwnd, &ps);
}

/// Dibuja la caja en un lienzo del tamano actual de la ventana.
pub(super) unsafe fn compose_box(panel: HWND) -> Option<Canvas> {
    let (entries, scroll, selected, kind) =
        with_folder(panel, |f| (f.entries.clone(), f.scroll, f.selected, f.kind))?;
    let mut rc = RECT::default();
    let _ = GetWindowRect(panel, &mut rc);
    let canvas = Canvas::new((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32)?;
    match kind {
        Kind::Folder => draw_box(&canvas, &entries, scroll, selected),
        Kind::Settings => draw_settings(&canvas),
        Kind::Picker => draw_picker(&canvas, selected),
        Kind::Media => draw_media(&canvas, selected),
        Kind::Clock => draw_clock(&canvas),
        Kind::Perf => draw_perf(&canvas),
    }
    Some(canvas)
}

/// Entrega un lienzo a una ventana "layered" (transparencia por pixel).
pub(super) unsafe fn present(win: HWND, canvas: &Canvas, pos: Option<&POINT>, alpha: u8) {
    let size = SIZE {
        cx: canvas.w as i32,
        cy: canvas.h as i32,
    };
    let origin = POINT::default();
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    if let Err(e) = UpdateLayeredWindow(
        win,
        HDC::default(),
        pos.map(|p| p as *const POINT),
        Some(&size),
        canvas.dc(),
        Some(&origin),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    ) {
        config::log(&format!("no pude dibujar el widget: {e}"));
    }
}

pub(super) unsafe fn render_box(panel: HWND) {
    if let Some(canvas) = compose_box(panel) {
        present(panel, &canvas, None, 255);
    }
}

/// Escalado bilineal de BGRA premultiplicado (para animar la caja).
pub(super) fn scale_bilinear(src: &[u8], sw: i32, sh: i32, dst: &mut [u8], dw: i32, dh: i32) {
    for y in 0..dh {
        let fy = ((y as f32 + 0.5) * sh as f32 / dh as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = fy.floor() as i32;
        let y1 = (y0 + 1).min(sh - 1);
        let ty = fy - y0 as f32;
        for x in 0..dw {
            let fx = ((x as f32 + 0.5) * sw as f32 / dw as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = fx.floor() as i32;
            let x1 = (x0 + 1).min(sw - 1);
            let tx = fx - x0 as f32;
            let o = ((y * dw + x) * 4) as usize;
            for c in 0..4usize {
                let p = |xx: i32, yy: i32| src[((yy * sw + xx) * 4) as usize + c] as f32;
                let top = p(x0, y0) * (1.0 - tx) + p(x1, y0) * tx;
                let bot = p(x0, y1) * (1.0 - tx) + p(x1, y1) * tx;
                dst[o + c] = (top * (1.0 - ty) + bot * ty) as u8;
            }
        }
    }
}

// Color con el que se pinta el "blanco" de los widgets (texto/contenido).
thread_local! {
    static INK: Cell<[u8; 3]> = Cell::new([255, 255, 255]);
}

pub(super) fn set_ink(c: [u8; 3]) {
    INK.with(|i| i.set(c));
}

fn ink() -> [u8; 3] {
    INK.with(|i| i.get())
}

/// Recorta a un rectangulo redondeado con borde suavizado y le pone el filo
/// claro del vidrio.
pub(super) fn round_glass(px: &mut [u8], w: i32, h: i32) {
    round_glass_r(px, w, h, RADIUS);
}

pub(super) fn round_glass_r(px: &mut [u8], w: i32, h: i32, radius: f32) {
    let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
    for y in 0..h {
        for x in 0..w {
            // distancia con signo al borde (negativa = dentro)
            let qx = (x as f32 + 0.5 - hw).abs() - (hw - radius);
            let qy = (y as f32 + 0.5 - hh).abs() - (hh - radius);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let p = &mut px[((y * w + x) * 4) as usize..][..4];
            let edge = (1.0 - (d + 1.0).abs()).max(0.0);
            lighten(p, (edge * 110.0) as u32);
            let cover = (0.5 - d).clamp(0.0, 1.0);
            for c in p.iter_mut() {
                *c = (*c as f32 * cover) as u8;
            }
        }
    }
}

/// Mezcla el color de tinta actual con opacidad `a` (0..255) sobre un pixel
/// premultiplicado.
pub(super) fn lighten(px: &mut [u8], a: u32) {
    let c = ink();
    let a = a.min(255);
    let ia = 255 - a;
    let b = c[2] as u32 * a / 255;
    let g = c[1] as u32 * a / 255;
    let r = c[0] as u32 * a / 255;
    px[0] = (b + px[0] as u32 * ia / 255).min(255) as u8;
    px[1] = (g + px[1] as u32 * ia / 255).min(255) as u8;
    px[2] = (r + px[2] as u32 * ia / 255).min(255) as u8;
    px[3] = (a + px[3] as u32 * ia / 255).min(255) as u8;
}

pub(super) fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

#[allow(dead_code)]
pub(super) unsafe fn fill(dc: HDC, w: i32, h: i32, c: COLORREF) {
    let brush = CreateSolidBrush(c);
    let rc = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    FillRect(dc, &rc, brush);
    let _ = DeleteObject(HGDIOBJ(brush.0));
}

/// Mezcla un icono (BGRA premultiplicado, `sz` x `sz`) sobre `px` con alfa correcto.
pub(super) fn blit(px: &mut [u8], w: i32, h: i32, src: &[u8], sz: i32, x: i32, y: i32) {
    for sy in 0..sz {
        let dy = y + sy;
        if dy < 0 || dy >= h {
            continue;
        }
        for sx in 0..sz {
            let dx = x + sx;
            if dx < 0 || dx >= w {
                continue;
            }
            let s = &src[((sy * sz + sx) * 4) as usize..][..4];
            let sa = s[3] as u32;
            if sa == 0 {
                continue;
            }
            let d = &mut px[((dy * w + dx) * 4) as usize..][..4];
            for c in 0..4 {
                d[c] = (s[c] as u32 + d[c] as u32 * (255 - sa) / 255).min(255) as u8;
            }
        }
    }
}

pub(super) fn fill_px(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, rw: i32, rh: i32, a: u32) {
    for yy in y.max(0)..(y + rh).min(h) {
        for xx in x.max(0)..(x + rw).min(w) {
            lighten(&mut px[((yy * w + xx) * 4) as usize..][..4], a);
        }
    }
}

/// Rectangulo redondeado claro (botones).
pub(super) fn rrect_px(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, rw: i32, rh: i32, r: f32, a: u32) {
    for yy in y.max(0)..(y + rh).min(h) {
        for xx in x.max(0)..(x + rw).min(w) {
            let qx = ((xx - x) as f32 + 0.5 - rw as f32 / 2.0).abs() - (rw as f32 / 2.0 - r);
            let qy = ((yy - y) as f32 + 0.5 - rh as f32 / 2.0).abs() - (rh as f32 / 2.0 - r);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            let cover = (0.5 - d).clamp(0.0, 1.0);
            if cover > 0.0 {
                lighten(&mut px[((yy * w + xx) * 4) as usize..][..4], (a as f32 * cover) as u32);
            }
        }
    }
}

/// Triangulo dentro del cuadro (x, y, tw, th); `left` = apunta a la izquierda.
pub(super) fn tri_px(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, tw: i32, th: i32, left: bool, a: u32) {
    for xx in 0..tw {
        let f = xx as f32 / tw as f32;
        let span = th as f32 * if left { f } else { 1.0 - f };
        for yy in 0..th {
            if (yy as f32 + 0.5 - th as f32 / 2.0).abs() <= span / 2.0 {
                let (dx, dy) = (x + xx, y + yy);
                if dx >= 0 && dy >= 0 && dx < w && dy < h {
                    lighten(&mut px[((dy * w + dx) * 4) as usize..][..4], a);
                }
            }
        }
    }
}

pub(super) fn disc_px(px: &mut [u8], w: i32, h: i32, cx: i32, cy: i32, r: f32, a: u32) {
    let ri = r as i32 + 2;
    for yy in (cy - ri).max(0)..(cy + ri).min(h) {
        for xx in (cx - ri).max(0)..(cx + ri).min(w) {
            let d = ((xx - cx) as f32).hypot((yy - cy) as f32);
            let cover = (r + 0.5 - d).clamp(0.0, 1.0);
            if cover > 0.0 {
                lighten(&mut px[((yy * w + xx) * 4) as usize..][..4], (a as f32 * cover) as u32);
            }
        }
    }
}

pub(super) fn plus_px(px: &mut [u8], w: i32, h: i32, len: i32, a: u32) {
    let (c, t) = (w / 2, (w / 16).max(2));
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = ((x - c).abs(), (y - h / 2).abs());
            if (dy * 2 < t && dx * 2 < len) || (dx * 2 < t && dy * 2 < len) {
                lighten(&mut px[((y * w + x) * 4) as usize..][..4], a);
            }
        }
    }
}

/// Icono del widget: vidrio oscuro transparente + contenido segun el tipo.
pub(super) unsafe fn draw_icon_px(px: &mut [u8], w: i32, h: i32, entries: &[Entry], kind: Kind) {
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&glass());
    }
    match kind {
        Kind::Folder => {
            // como en Android: miniaturas de los primeros 4 archivos
            let mini = (w * 3 / 8).max(8);
            let pad = w * 3 / 32;
            let step = w * 7 / 16;
            for (i, e) in entries.iter().take(4).enumerate() {
                let i = i as i32;
                let m = scaled_big(&e.big, mini);
                blit(px, w, h, &m, mini, pad + (i % 2) * step, pad + (i / 2) * step);
            }
            if entries.is_empty() {
                plus_px(px, w, h, w / 4, 110);
            }
        }
        Kind::Picker => plus_px(px, w, h, w / 2, 230),
        Kind::Media => {
            // triangulo de "reproducir"
            tri_px(px, w, h, w * 5 / 16, h / 4, w * 3 / 8, h / 2, false, 235);
        }
        Kind::Clock => {
            // esfera con dos manecillas
            let (cx, cy) = (w / 2, h / 2);
            let t = (w / 20).max(2);
            crate::ui::ring(px, w, h, cx, cy, w as f32 * 0.3, t as f32, 235);
            fill_px(px, w, h, cx - t / 2, cy - w / 5, t, w / 5, 235);
            fill_px(px, w, h, cx, cy - t / 2, w / 7, t, 235);
        }
        Kind::Perf => {
            // tres barras de distinta altura
            let bw = (w / 8).max(3);
            for (i, f) in [0.35f32, 0.55, 0.45].iter().enumerate() {
                let bh = (h as f32 * f) as i32;
                let x = w / 4 + i as i32 * (bw + bw / 2);
                fill_px(px, w, h, x, h * 3 / 4 - bh, bw, bh, 235);
            }
        }
        Kind::Settings => {
            let cur = crate::wallpaper::list().into_iter().next();
            if let Some(p) = cur {
                // el wallpaper actual como miniatura
                let big = tile_thumb(&p.to_string_lossy());
                let m = (w / 10).max(4);
                let d = w - 2 * m;
                let mut t = scaled(&Img { w: THUMB, h: THUMB, px: (*big).clone() }, d);
                round_glass_r(&mut t, d, d, (w as f32 * 0.2).max(6.0));
                blit(px, w, h, &t, d, m, m);
            } else {
                // sin wallpaper: tres controles deslizantes
                for (i, t) in [0.3f32, 0.7, 0.5].iter().enumerate() {
                    let y = h * (i as i32 + 1) / 4;
                    let (x0, len) = (w / 5, w * 3 / 5);
                    fill_px(px, w, h, x0, y - 1, len, (w / 32).max(2), 150);
                    disc_px(px, w, h, x0 + (len as f32 * t) as i32, y, (w as f32 / 12.0).max(3.0), 255);
                }
            }
        }
    }
    round_glass_r(px, w, h, (w as f32 * 0.28).max(8.0));
}

/// Redibuja el icono (ventana layered) en su tamano actual.
pub(super) unsafe fn render_icon(icon: HWND) {
    let mut rc = RECT::default();
    let _ = GetWindowRect(icon, &mut rc);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w < 2 || h < 2 {
        return;
    }
    let Some((entries, kind)) = with_folder(icon, |f| (f.entries.clone(), f.kind)) else {
        return;
    };
    if let Some(c) = Canvas::new(w as u32, h as u32) {
        draw_icon_px(c.pixels(), w, h, &entries, kind);
        present(icon, &c, None, 255);
    }
}

pub(super) fn ease_out_back(t: f32) -> f32 {
    let (c1, u) = (1.70158f32, t - 1.0);
    1.0 + (c1 + 1.0) * u * u * u + c1 * u * u
}

pub(super) unsafe fn pop_frame(icon: HWND, src: &Canvas, rc: &RECT, scale: f32, alpha: f32) {
    let (w, h) = (src.w as i32, src.h as i32);
    let nw = ((w as f32 * scale).round() as i32).max(2);
    let nh = ((h as f32 * scale).round() as i32).max(2);
    let Some(c) = Canvas::new(nw as u32, nh as u32) else {
        return;
    };
    scale_bilinear(src.pixels(), w, h, c.pixels(), nw, nh);
    let pt = POINT { x: rc.left + (w - nw) / 2, y: rc.top + (h - nh) / 2 };
    present(icon, &c, Some(&pt), (255.0 * alpha.clamp(0.0, 1.0)) as u8);
}

/// Pop-in (aparece con un pequeno rebote) o pop-out (se encoge y se desvanece).
pub(super) unsafe fn pop(icon: HWND, opening: bool) {
    let mut rc = RECT::default();
    let _ = GetWindowRect(icon, &mut rc);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    let src = with_folder(icon, |f| (f.entries.clone(), f.kind)).and_then(|(e, k)| {
        let c = Canvas::new(w as u32, h as u32)?;
        draw_icon_px(c.pixels(), w, h, &e, k);
        Some(c)
    });
    let Some(src) = src else {
        if opening {
            render_icon(icon);
            let _ = ShowWindow(icon, SW_SHOWNOACTIVATE);
        }
        return;
    };
    if opening {
        pop_frame(icon, &src, &rc, 0.3, 0.0); // contenido inicial invisible
        let _ = ShowWindow(icon, SW_SHOWNOACTIVATE);
    }
    let t0 = Instant::now();
    loop {
        let t = (t0.elapsed().as_secs_f32() * 1000.0 / POP_MS).min(1.0);
        let (s, a) = if opening {
            (0.3 + 0.7 * ease_out_back(t), (t * 2.5).min(1.0))
        } else {
            (1.0 - 0.7 * t * t, 1.0 - t)
        };
        pop_frame(icon, &src, &rc, s, a);
        if t >= 1.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    if opening {
        render_icon(icon); // tamano y dibujo definitivos
    }
}

pub(super) unsafe fn reveal(icon: HWND, animate: bool) {
    // suelto = a la capa del escritorio (acoplado = en la barra, siempre encima)
    if with_folder(icon, |f| f.dock.is_none()).unwrap_or(false) {
        to_desktop_level(icon);
    }
    if animate {
        pop(icon, true);
    } else {
        render_icon(icon);
        let _ = ShowWindow(icon, SW_SHOWNOACTIVATE);
    }
}

/// Aplica la mascara de texto (blanco sobre negro) como opacidad, con sombra de 1 px.
pub(super) unsafe fn apply_mask(px: &mut [u8], w: i32, h: i32, mask: &Canvas) {
    let _ = GdiFlush();
    let m = mask.pixels();
    for i in (w as usize + 1)..(w * h) as usize {
        let shadow = m[(i - w as usize - 1) * 4 + 1] as u32 * 3 / 4;
        let p = &mut px[i * 4..i * 4 + 4];
        for c in p.iter_mut().take(3) {
            *c = (*c as u32 * (255 - shadow) / 255) as u8;
        }
        p[3] = (shadow + p[3] as u32 * (255 - shadow) / 255) as u8;
        lighten(p, m[i * 4 + 1] as u32);
    }
}

pub(super) unsafe fn text(dc: HDC, s: &str, rc: &mut RECT, px: i32, color: COLORREF, flags: DRAW_TEXT_FORMAT) {
    let face = wide("Segoe UI");
    let font = CreateFontW(
        -px,
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        ANTIALIASED_QUALITY.0 as u32,
        0,
        PCWSTR(face.as_ptr()),
    );
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, color);
    let mut buf: Vec<u16> = s.encode_utf16().collect();
    DrawTextW(dc, &mut buf, rc, flags);
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
}