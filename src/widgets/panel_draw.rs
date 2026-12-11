//! Dibujo del contenido de cada caja (selector, multimedia, ajustes, carpeta).

use super::*;

pub(super) unsafe fn draw_picker(canvas: &Canvas, selected: Option<usize>) {
    let (w, h) = (canvas.w as i32, canvas.h as i32);
    let px = canvas.pixels();
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&glass());
    }
    let Some(mask) = Canvas::new(canvas.w, canvas.h) else {
        return;
    };
    let white = rgb(255, 255, 255);
    let mut r = RECT { left: PAD + 6, top: 10, right: w - PAD, bottom: PICK_TOP - 4 };
    text(mask.dc(), "Añadir widget", &mut r, 15, white, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    for (i, (_, label)) in picker_kinds().iter().enumerate() {
        let y = PICK_TOP + i as i32 * PICK_ROW;
        if selected == Some(i) {
            fill_px(px, w, h, PAD, y, w - PAD * 2, PICK_ROW - 6, 55);
        }
        let mut r = RECT { left: PAD + 14, top: y, right: w - PAD, bottom: y + PICK_ROW - 6 };
        let f = DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
        text(mask.dc(), label, &mut r, 14, white, f);
    }
    apply_mask(px, w, h, &mask);
    round_glass(px, w, h);
}

thread_local! {
    /// Portada ya escalada y redondeada: (ruta, pixeles). `None` = no se pudo leer.
    static ART: RefCell<Option<(String, Option<Vec<u8>>)>> = RefCell::new(None);
}

/// Portada cuadrada ART_SZ x ART_SZ lista para pintar (en cache por ruta).
unsafe fn art_pixels(path: &str) -> Option<Vec<u8>> {
    let cached = ART.with(|a| {
        a.borrow()
            .as_ref()
            .filter(|(p, _)| p == path)
            .map(|(_, v)| v.clone())
    });
    if let Some(v) = cached {
        return v;
    }
    // fuera del prestamo: la shell puede bombear mensajes
    let px = shell_thumb(path).map(|i| {
        let mut t = scaled(&crop_square(&i), ART_SZ);
        round_glass_r(&mut t, ART_SZ, ART_SZ, 12.0);
        t
    });
    ART.with(|a| *a.borrow_mut() = Some((path.to_string(), px.clone())));
    px
}

/// "zzz" con puntos animados segun el tiempo (la caja se redibuja cada ~200 ms).
fn zzz_text() -> String {
    let phase = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_millis() / 400) as usize % 4)
        .unwrap_or(0);
    format!("zzz{}", ".".repeat(phase))
}

/// Caja del widget multimedia (solo Spotify): portada, cancion y artista,
/// progreso, anterior / pausa-reproducir / siguiente y volumen.
pub(super) unsafe fn draw_media(canvas: &Canvas, selected: Option<usize>) {
    let (w, h) = (canvas.w as i32, canvas.h as i32);
    let px = canvas.pixels();
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&glass());
    }
    let Some(mask) = Canvas::new(canvas.w, canvas.h) else {
        return;
    };
    let white = rgb(255, 255, 255);
    let grey = rgb(200, 200, 200);
    let info = crate::mediactl::track();
    // Track real = sesion de Spotify con una cancion (no el "Spotify" de relleno).
    let has_track = info.active && !info.title.is_empty() && info.title != "Spotify";
    let scrubbing = SLIDER.with(|s| s.get().is_some_and(|(_, k)| k == 255));
    let (pos_ratio, time_txt) = crate::mediactl::timeline_info(scrubbing);

    // portada / textos segun el estado
    let (ax, ay) = (PAD + 6, 14);
    let tx = ax + ART_SZ + 12;
    let one = DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
    if has_track {
        // portada (o un cuadro vacio con una nota)
        let art = info.art.as_deref().and_then(|p| art_pixels(p));
        match art {
            Some(t) => blit(px, w, h, &t, ART_SZ, ax, ay),
            None => {
                rrect_px(px, w, h, ax, ay, ART_SZ, ART_SZ, 12.0, 40);
                let mut r = RECT { left: ax, top: ay, right: ax + ART_SZ, bottom: ay + ART_SZ };
                text(mask.dc(), "♪", &mut r, 36, white, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
            }
        }

        // cancion, artista y tiempo a la derecha de la portada
        let mut r = RECT { left: tx, top: 22, right: w - PAD - 4, bottom: 46 };
        text(mask.dc(), &info.title, &mut r, 15, white, one);
        if !info.artist.is_empty() {
            let mut r = RECT { left: tx, top: 48, right: w - PAD - 4, bottom: 68 };
            text(mask.dc(), &info.artist, &mut r, 12, grey, one);
        }
        if !time_txt.is_empty() {
            let mut r = RECT { left: tx, top: 90, right: w - PAD - 4, bottom: 108 };
            text(mask.dc(), &time_txt, &mut r, 10, grey, one);
        }
    } else {
        // espera: Spotify cerrado o abierto sin musica
        rrect_px(px, w, h, ax, ay, ART_SZ, ART_SZ, 12.0, 40);
        let glyph = if info.active { "♪" } else { "z" };
        let mut r = RECT { left: ax, top: ay, right: ax + ART_SZ, bottom: ay + ART_SZ };
        text(mask.dc(), glyph, &mut r, 40, white, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);

        let wrap = DT_LEFT | DT_WORDBREAK | DT_NOPREFIX;
        let (title, sub) = if info.active {
            ("Reproduce algo en Spotify", "Dale play y vuelve aquí")
        } else {
            ("Spotify está cerrado", "")
        };
        let mut r = RECT { left: tx, top: 20, right: w - PAD - 4, bottom: 58 };
        text(mask.dc(), title, &mut r, 14, white, wrap);
        let mut r = RECT { left: tx, top: 62, right: w - PAD - 4, bottom: 92 };
        if info.active {
            text(mask.dc(), sub, &mut r, 11, grey, wrap);
        } else {
            text(mask.dc(), &zzz_text(), &mut r, 22, grey, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
        }
    }

    // barra de progreso y botones solo cuando hay una cancion real
    if has_track {
        fill_px(px, w, h, SEEK_X0, SEEK_Y - 2, SEEK_W, 4, 60);
        fill_px(px, w, h, SEEK_X0, SEEK_Y - 2, (SEEK_W as f32 * pos_ratio) as i32, 4, 200);
        disc_px(px, w, h, SEEK_X0 + (SEEK_W as f32 * pos_ratio) as i32, SEEK_Y, 7.0, 255);

        // botones: anterior / (pausa | reproducir) / siguiente
        for i in 0..3usize {
            let (x, y, bw, bh) = media_btn(i);
            let a = if selected == Some(i) { 70 } else { 28 };
            rrect_px(px, w, h, x, y, bw, bh, 12.0, a);
            let (cx, cy) = (x + bw / 2, y + bh / 2);
            let s = 20;
            match i {
                0 => {
                    fill_px(px, w, h, cx - 11, cy - s / 2, 3, s, 235);
                    tri_px(px, w, h, cx - 6, cy - s / 2, 17, s, true, 235);
                }
                1 => {
                    if !info.paused {
                        // reproduciendo: icono de pausa
                        fill_px(px, w, h, cx - 8, cy - s / 2, 5, s, 235);
                        fill_px(px, w, h, cx + 3, cy - s / 2, 5, s, 235);
                    } else {
                        // pausado: icono de reproducir
                        tri_px(px, w, h, cx - 7, cy - s / 2, 17, s, false, 235);
                    }
                }
                _ => {
                    tri_px(px, w, h, cx - 11, cy - s / 2, 17, s, false, 235);
                    fill_px(px, w, h, cx + 8, cy - s / 2, 3, s, 235);
                }
            }
        }
    }

    // volumen: altavoz + slider pequeno + porcentaje
    let vol = crate::mediactl::volume();
    fill_px(px, w, h, PAD + 6, VOL_Y - 3, 4, 6, 230);
    tri_px(px, w, h, PAD + 10, VOL_Y - 7, 8, 14, true, 230);
    fill_px(px, w, h, VOL_X0, VOL_Y - 2, VOL_W, 4, 60);
    if let Some(v) = vol {
        let fx = (VOL_W as f32 * v) as i32;
        fill_px(px, w, h, VOL_X0, VOL_Y - 2, fx, 4, 200);
        disc_px(px, w, h, VOL_X0 + fx, VOL_Y, 6.0, 255);
        let mut r = RECT { left: VOL_X0 + VOL_W + 10, top: VOL_Y - 9, right: w - PAD, bottom: VOL_Y + 9 };
        text(
            mask.dc(),
            &format!("{}%", (v * 100.0).round() as i32),
            &mut r,
            10,
            grey,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }

    apply_mask(px, w, h, &mask);
    round_glass(px, w, h);
}

pub(super) fn clock_size() -> (i32, i32) {
    let c = crate::theme::get().monitors;
    let w = if c.clock_seconds || !c.clock_24h { 280 } else { 220 };
    (w, if c.clock_date { 112 } else { 84 })
}

pub(super) unsafe fn draw_clock(canvas: &Canvas) {
    let (w, h) = (canvas.w as i32, canvas.h as i32);
    let theme = crate::theme::get();
    let px = canvas.pixels();
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&glass());
    }
    let Some(mask) = Canvas::new(canvas.w, canvas.h) else {
        return;
    };
    let white = rgb(255, 255, 255);
    let f = DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
    let (time, date) = crate::monitors::clock_text(&theme.monitors);
    let mut r = RECT { left: 0, top: 12, right: w, bottom: 72 };
    text(mask.dc(), &time, &mut r, 48, white, f);
    if let Some(date) = date {
        let mut r = RECT { left: 0, top: 76, right: w, bottom: 100 };
        text(mask.dc(), &date, &mut r, 15, white, f);
    }
    set_ink(theme.colors.text);
    apply_mask(px, w, h, &mask);
    set_ink([255, 255, 255]);
    round_glass(px, w, h);
}

pub(super) unsafe fn draw_perf(canvas: &Canvas) {
    perf::draw(canvas);
}

pub(super) fn disc_dark(px: &mut [u8], w: i32, h: i32, cx: i32, cy: i32, r: f32, a: u32) {
    let ri = r as i32 + 2;
    for yy in (cy - ri).max(0)..(cy + ri).min(h) {
        for xx in (cx - ri).max(0)..(cx + ri).min(w) {
            let d = ((xx - cx) as f32).hypot((yy - cy) as f32);
            let cover = ((r + 0.5 - d).clamp(0.0, 1.0) * a as f32) as u32;
            if cover > 0 {
                let p = &mut px[((yy * w + xx) * 4) as usize..][..4];
                for c in p.iter_mut().take(3) {
                    *c = (*c as u32 * (255 - cover) / 255) as u8;
                }
                p[3] = (cover + p[3] as u32 * (255 - cover) / 255) as u8;
            }
        }
    }
}

pub(super) fn cross_px(px: &mut [u8], w: i32, h: i32, cx: i32, cy: i32, arm: i32) {
    for d in -arm..=arm {
        for (x, y) in [(cx + d, cy + d), (cx + d, cy - d), (cx + d + 1, cy + d), (cx + d + 1, cy - d)] {
            if x >= 0 && y >= 0 && x < w && y < h {
                lighten(&mut px[((y * w + x) * 4) as usize..][..4], 245);
            }
        }
    }
}

/// Caja del widget de wallpaper: lista de miniaturas (la primera es la actual),
/// una casilla vacia con "+" para anadir, "x" para quitar, y velocidad / opacidad /
/// desenfoque al cambiar.
pub(super) unsafe fn draw_settings(canvas: &Canvas) {
    let (w, h) = (canvas.w as i32, canvas.h as i32);
    let wp = crate::wallpaper::get();
    let list = crate::wallpaper::list();
    let n = list.len();
    let px = canvas.pixels();
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&glass());
    }
    let Some(mask) = Canvas::new(canvas.w, canvas.h) else {
        return;
    };
    let white = rgb(255, 255, 255);
    let mut r = RECT { left: PAD + 6, top: 10, right: w - PAD, bottom: 40 };
    text(mask.dc(), "Wallpaper", &mut r, 15, white, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

    for i in 0..set_tiles(n) {
        let (tx, ty) = tile_rect(i);
        let mut t = if i < n {
            let big = tile_thumb(&list[i].to_string_lossy());
            scaled(&Img { w: THUMB, h: THUMB, px: (*big).clone() }, TILE)
        } else {
            let mut e = vec![0u8; (TILE * TILE * 4) as usize];
            fill_px(&mut e, TILE, TILE, 0, 0, TILE, TILE, 30);
            plus_px(&mut e, TILE, TILE, TILE / 2, 200);
            e
        };
        round_glass_r(&mut t, TILE, TILE, 10.0);
        blit(px, w, h, &t, TILE, tx, ty);
        if i < n {
            if i == 0 {
                disc_px(px, w, h, tx + 11, ty + TILE - 11, 4.0, 255); // punto: el actual
            }
            if n > 1 {
                disc_dark(px, w, h, tx + TILE - 9, ty + 9, 9.0, 215);
                cross_px(px, w, h, tx + TILE - 9, ty + 9, 3);
            }
        }
    }

    let tr_label = if wp.transition < 0.05 {
        "Desenfoque al cambiar  no".to_string()
    } else {
        format!("Desenfoque al cambiar  {:.1}s", wp.transition)
    };
    let sliders = [
        (0, format!("Velocidad  {:.2}x", wp.speed), (wp.speed - 0.25) / 1.75),
        (1, format!("Opacidad  {}%", (wp.opacity * 100.0).round() as i32), (wp.opacity - 0.1) / 0.9),
        (2, tr_label, wp.transition / 3.0),
    ];
    for (k, label, t) in &sliders {
        let y0 = slider_y0(n, *k);
        let mut r = RECT { left: PAD + 6, top: y0, right: w - PAD, bottom: y0 + 22 };
        text(mask.dc(), label, &mut r, 13, white, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        let t = t.clamp(0.0, 1.0);
        let cy = y0 + 34;
        fill_px(px, w, h, TRACK_X0, cy - 2, TRACK_W, 4, 60);
        fill_px(px, w, h, TRACK_X0, cy - 2, (TRACK_W as f32 * t) as i32, 4, 200);
        disc_px(px, w, h, TRACK_X0 + (TRACK_W as f32 * t) as i32, cy, 8.0, 255);
    }
    apply_mask(px, w, h, &mask);
    round_glass(px, w, h);
}

pub(super) unsafe fn draw_box(canvas: &Canvas, entries: &[Entry], scroll: i32, selected: Option<usize>) {
    let (w, h) = (canvas.w as i32, canvas.h as i32);
    let px = canvas.pixels();
    // vidrio: color de fondo del tema con su opacidad (BGRA premultiplicado)
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&glass());
    }
    // El texto se dibuja en blanco sobre un lienzo negro aparte y su brillo se
    // usa como opacidad: GDI no escribe el canal alfa.
    let Some(mask) = Canvas::new(canvas.w, canvas.h) else {
        return;
    };
    let white = rgb(255, 255, 255);
    let first = (scroll * COLS) as usize;
    for (i, e) in entries.iter().enumerate().skip(first).take((ROWS * COLS) as usize) {
        let n = (i - first) as i32;
        let x = PAD + (n % COLS) * CELL;
        let y = PAD + (n / COLS) * CELL;
        if selected == Some(i) {
            for sy in y + 2..(y + CELL - 4).min(h) {
                for sx in x + 2..(x + CELL - 2).min(w) {
                    let edge = sy == y + 2 || sy == y + CELL - 5 || sx == x + 2 || sx == x + CELL - 3;
                    let p = &mut px[((sy * w + sx) * 4) as usize..][..4];
                    lighten(p, if edge { 130 } else { 55 });
                }
            }
        }
        blit(px, w, h, &e.big, BIG, x + (CELL - BIG) / 2, y + 10);
        let p = Path::new(&e.path);
        let name = match p.extension().and_then(|x| x.to_str()) {
            Some(x) if x.eq_ignore_ascii_case("exe") || x.eq_ignore_ascii_case("lnk") => {
                p.file_stem()
            }
            _ => p.file_name(),
        }
        .map_or_else(|| e.path.clone(), |n| n.to_string_lossy().into_owned());
        let mut r = RECT { left: x + 4, top: y + 64, right: x + CELL - 4, bottom: y + CELL };
        let flags = DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;
        text(mask.dc(), &name, &mut r, 13, white, flags);
    }
    if entries.is_empty() {
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        let flags = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
        text(mask.dc(), "Arrastra archivos aqui", &mut r, 16, white, flags);
    }
    // sombra desplazada 1 px para leer sobre fondos claros + texto
    apply_mask(px, w, h, &mask);
    round_glass(px, w, h);
}