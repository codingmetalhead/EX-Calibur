//! Dibujo base sobre `crate::win::Canvas` + presentacion con transparencia real
//! (UpdateLayeredWindow). Lo usan la ventana de ajustes y la barra propia.

use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win::{wide, Canvas};

// ---------------------------------------------------------------------------
// Presentacion
// ---------------------------------------------------------------------------

pub unsafe fn present(win: HWND, canvas: &Canvas, pos: Option<&POINT>, alpha: u8) {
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
    let _ = UpdateLayeredWindow(
        win,
        HDC::default(),
        pos.map(|p| p as *const POINT),
        Some(&size),
        canvas.dc(),
        Some(&origin),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
}

pub fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

// ---------------------------------------------------------------------------
// Pixeles (BGRA premultiplicado). `a` 0..255 = opacidad de blanco.
// ---------------------------------------------------------------------------

fn lighten(p: &mut [u8], a: u32) {
    for c in p.iter_mut().take(4) {
        *c = (a + *c as u32 * (255 - a) / 255).min(255) as u8;
    }
}

/// Como `lighten` pero con un color concreto (BGRA recto en `color`).
fn lighten_color(p: &mut [u8], a: u32, color: [u8; 3]) {
    let (sr, sg, sb) = (color[0] as u32, color[1] as u32, color[2] as u32);
    let (sb, sg, sr) = (sb * a / 255, sg * a / 255, sr * a / 255);
    p[0] = (sb + p[0] as u32 * (255 - a) / 255).min(255) as u8;
    p[1] = (sg + p[1] as u32 * (255 - a) / 255).min(255) as u8;
    p[2] = (sr + p[2] as u32 * (255 - a) / 255).min(255) as u8;
    p[3] = (a + p[3] as u32 * (255 - a) / 255).min(255) as u8;
}

pub fn clear(px: &mut [u8], color: [u8; 4]) {
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&color);
    }
}

/// Rellena un rectangulo redondeado con un color (RGB) y opacidad.
pub fn rounded_fill(
    px: &mut [u8],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    radius: f32,
    color: [u8; 3],
    alpha: u8,
) {
    for yy in y.max(0)..(y + rh).min(h) {
        for xx in x.max(0)..(x + rw).min(w) {
            let qx = ((xx - x) as f32 + 0.5 - rw as f32 / 2.0).abs() - (rw as f32 / 2.0 - radius);
            let qy = ((yy - y) as f32 + 0.5 - rh as f32 / 2.0).abs() - (rh as f32 / 2.0 - radius);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let cover = (0.5 - d).clamp(0.0, 1.0);
            if cover > 0.0 {
                let sa = (alpha as f32 * cover) as u32;
                lighten_color(&mut px[((yy * w + xx) * 4) as usize..][..4], sa, color);
            }
        }
    }
}

/// Contorno claro de un rectangulo redondeado (por dentro del borde).
pub fn rounded_ring_colored(
    px: &mut [u8],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    radius: f32,
    thick: f32,
    alpha: u32,
    color: [u8; 3],
) {
    for yy in y.max(0)..(y + rh).min(h) {
        for xx in x.max(0)..(x + rw).min(w) {
            let qx = ((xx - x) as f32 + 0.5 - rw as f32 / 2.0).abs() - (rw as f32 / 2.0 - radius);
            let qy = ((yy - y) as f32 + 0.5 - rh as f32 / 2.0).abs() - (rh as f32 / 2.0 - radius);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let cover = ((d + thick).min(-d) + 0.5).clamp(0.0, 1.0);
            if cover > 0.0 {
                lighten_color(
                    &mut px[((yy * w + xx) * 4) as usize..][..4],
                    (alpha as f32 * cover) as u32,
                    color,
                );
            }
        }
    }
}

pub fn rounded_ring(
    px: &mut [u8],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    radius: f32,
    thick: f32,
    alpha: u32,
) {
    rounded_ring_colored(px, w, h, x, y, rw, rh, radius, thick, alpha, [255, 255, 255]);
}

pub fn fill_rect(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, rw: i32, rh: i32, a: u32) {
    for yy in y.max(0)..(y + rh).min(h) {
        for xx in x.max(0)..(x + rw).min(w) {
            lighten(&mut px[((yy * w + xx) * 4) as usize..][..4], a);
        }
    }
}

pub fn fill_rect_color(
    px: &mut [u8],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    a: u32,
    color: [u8; 3],
) {
    for yy in y.max(0)..(y + rh).min(h) {
        for xx in x.max(0)..(x + rw).min(w) {
            lighten_color(&mut px[((yy * w + xx) * 4) as usize..][..4], a, color);
        }
    }
}

pub fn disc(px: &mut [u8], w: i32, h: i32, cx: i32, cy: i32, r: f32, a: u32) {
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

pub fn disc_color(px: &mut [u8], w: i32, h: i32, cx: i32, cy: i32, r: f32, a: u32, color: [u8; 3]) {
    let ri = r as i32 + 2;
    for yy in (cy - ri).max(0)..(cy + ri).min(h) {
        for xx in (cx - ri).max(0)..(cx + ri).min(w) {
            let d = ((xx - cx) as f32).hypot((yy - cy) as f32);
            let cover = (r + 0.5 - d).clamp(0.0, 1.0);
            if cover > 0.0 {
                lighten_color(
                    &mut px[((yy * w + xx) * 4) as usize..][..4],
                    (a as f32 * cover) as u32,
                    color,
                );
            }
        }
    }
}

/// Anillo (contorno de circulo) de grosor `thick` hacia dentro.
pub fn ring(px: &mut [u8], w: i32, h: i32, cx: i32, cy: i32, r: f32, thick: f32, a: u32) {
    let ri = r as i32 + 2;
    for yy in (cy - ri).max(0)..(cy + ri).min(h) {
        for xx in (cx - ri).max(0)..(cx + ri).min(w) {
            let dd = ((xx - cx) as f32).hypot((yy - cy) as f32) - r;
            let cover = ((dd + thick).min(-dd) + 0.5).clamp(0.0, 1.0);
            if cover > 0.0 {
                lighten(&mut px[((yy * w + xx) * 4) as usize..][..4], (a as f32 * cover) as u32);
            }
        }
    }
}

pub fn tri(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, tw: i32, th: i32, left: bool, a: u32) {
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

/// Pega un icono BGRA (recto, no premultiplicado) escalado a `size`x`size` con
/// interpolacion bilineal, para que no se pixele al agrandar o achicar.
pub fn blit(
    dst: &mut [u8],
    dw: i32,
    dh: i32,
    x: i32,
    y: i32,
    src: &[u8],
    sw: i32,
    sh: i32,
    size: i32,
    alpha: u32,
) {
    if size <= 0 || sw <= 0 || sh <= 0 || src.len() < (sw * sh * 4) as usize {
        return;
    }
    let (fw, fh) = (sw as f32, sh as f32);
    let scale = size as f32;
    for yy in 0..size {
        let sy = ((yy as f32 + 0.5) * fh / scale - 0.5).clamp(0.0, fh - 1.0);
        let y0 = sy.floor() as i32;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        for xx in 0..size {
            let sx = ((xx as f32 + 0.5) * fw / scale - 0.5).clamp(0.0, fw - 1.0);
            let x0 = sx.floor() as i32;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;
            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let mut px = [0f32; 4];
            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - fx) + src[i10 + c] as f32 * fx;
                let bot = src[i01 + c] as f32 * (1.0 - fx) + src[i11 + c] as f32 * fx;
                px[c] = top * (1.0 - fy) + bot * fy;
            }
            let a = ((px[3] * alpha as f32 / 255.0) as u32).min(255);
            if a == 0 {
                continue;
            }
            let (dx, dy) = (x + xx, y + yy);
            if dx < 0 || dy < 0 || dx >= dw || dy >= dh {
                continue;
            }
            let di = ((dy * dw + dx) * 4) as usize;
            for c in 0..3 {
                dst[di + c] = (px[c] as u32 * a / 255 + dst[di + c] as u32 * (255 - a) / 255)
                    .min(255) as u8;
            }
            dst[di + 3] = (a + dst[di + 3] as u32 * (255 - a) / 255).min(255) as u8;
        }
    }
}

// ---------------------------------------------------------------------------
// Texto: se dibuja en una mascara (blanco sobre negro) y se aplica al final.
// ---------------------------------------------------------------------------

unsafe fn text_raw(dc: HDC, s: &str, rc: &mut RECT, px: i32, flags: DRAW_TEXT_FORMAT) {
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
    SetTextColor(dc, rgb(255, 255, 255));
    let mut buf: Vec<u16> = s.encode_utf16().collect();
    DrawTextW(dc, &mut buf, rc, flags);
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
}

unsafe fn apply_mask(px: &mut [u8], w: i32, h: i32, mask: &Canvas, color: [u8; 3]) {
    let _ = GdiFlush();
    let m = mask.pixels();
    // Con texto oscuro la sombra negra lo emborrona: se omite.
    let light = color[0] as u32 * 3 + color[1] as u32 * 6 + color[2] as u32 > 1200;
    for i in (w as usize + 1)..(w * h) as usize {
        let shadow = m[(i - w as usize - 1) * 4 + 1] as u32 * if light { 3 } else { 0 } / 4;
        let p = &mut px[i * 4..i * 4 + 4];
        for c in p.iter_mut().take(3) {
            *c = (*c as u32 * (255 - shadow) / 255) as u8;
        }
        p[3] = (shadow + p[3] as u32 * (255 - shadow) / 255) as u8;
        let a = m[i * 4 + 1] as u32;
        if a > 0 {
            lighten_color(p, a, color);
        }
    }
}

// ---------------------------------------------------------------------------
// Superficie: lienzo + mascara de texto
// ---------------------------------------------------------------------------

pub struct Surface {
    pub canvas: Canvas,
    mask: Canvas,
    pub text_color: [u8; 3],
}

impl Surface {
    pub unsafe fn new(w: i32, h: i32) -> Option<Surface> {
        Some(Surface {
            canvas: Canvas::new(w.max(1) as u32, h.max(1) as u32)?,
            mask: Canvas::new(w.max(1) as u32, h.max(1) as u32)?,
            text_color: [255, 255, 255],
        })
    }

    pub fn w(&self) -> i32 {
        self.canvas.w as i32
    }
    pub fn h(&self) -> i32 {
        self.canvas.h as i32
    }
    pub fn px(&self) -> &mut [u8] {
        self.canvas.pixels()
    }

    /// Dibuja texto (se pinta con `text_color`); se compone al llamar a `finish`.
    pub fn text(&self, s: &str, rc: RECT, px: i32, flags: DRAW_TEXT_FORMAT) {
        let mut rc = rc;
        unsafe {
            text_raw(self.mask.dc(), s, &mut rc, px, flags);
        }
    }

    /// Aplica el texto y presenta la superficie en la ventana.
    pub unsafe fn finish(&self, hwnd: HWND, pos: Option<&POINT>, alpha: u8) {
        let w = self.w();
        let h = self.h();
        {
            let px = self.canvas.pixels();
            apply_mask(px, w, h, &self.mask, self.text_color);
        }
        present(hwnd, &self.canvas, pos, alpha);
    }
}
