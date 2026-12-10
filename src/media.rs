//! Decodificadores: video (Media Foundation) y GIF (crate `gif`).

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use windows::core::{GUID, PCWSTR, PROPVARIANT, VARIANT};
use windows::Win32::Media::MediaFoundation::*;

use crate::win::wide;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PixFmt {
    Bgra,
    Nv12,
}

#[derive(Clone, Copy)]
pub struct FrameInfo {
    pub w: u32,
    pub h: u32,
    pub stride: i32,
    pub delay_ms: u64,
    pub fmt: PixFmt,
}

pub enum Source {
    Mf(MfSource),
    Gif(GifSource),
}

impl Source {
    pub fn open(path: &Path) -> Result<Source, String> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "gif" {
            GifSource::open(path).map(Source::Gif)
        } else {
            MfSource::open(path).map(Source::Mf)
        }
    }

    pub fn native_size(&self) -> (u32, u32) {
        match self {
            Source::Mf(s) => (s.w, s.h),
            Source::Gif(s) => (s.w, s.h),
        }
    }

    /// Prepara la salida del decodificador al tamaño del lienzo.
    pub fn configure(&mut self, out_w: u32, out_h: u32) {
        if let Source::Mf(s) = self {
            s.set_output(out_w, out_h);
        }
    }

    pub fn next(&mut self) -> Option<(&[u8], FrameInfo)> {
        match self {
            Source::Mf(s) => s.next_frame(),
            Source::Gif(s) => s.next_frame(),
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Source::Mf(s) => format!(
                "mf {:?} {}x{}",
                if s.fmt == PixFmt::Nv12 { "nv12" } else { "rgb32" },
                s.w,
                s.h
            ),
            Source::Gif(s) => format!("gif {}x{}", s.w, s.h),
        }
    }
}

// ---------------------------------------------------------------- Media Foundation

const STREAM: u32 = 0xFFFF_FFFC; // MF_SOURCE_READER_FIRST_VIDEO_STREAM

pub struct MfSource {
    reader: IMFSourceReader,
    locked: Option<IMFMediaBuffer>,
    ptr: *const u8,
    len: usize,
    pub w: u32,
    pub h: u32,
    stride: i32,
    fps: f64,
    fmt: PixFmt,
    advanced: bool,
    errs: u32,
}

fn packed_size(v: u64) -> (u32, u32) {
    (((v >> 32) & 0xFFFF_FFFF) as u32, (v & 0xFFFF_FFFF) as u32)
}

const FMT_NV12: u32 = 0; // interno

impl MfSource {
    pub fn open(path: &Path) -> Result<MfSource, String> {
        let s = Self::open_with(path, std::env::var("AW_HW").is_ok())?;
        // 4K+ decodificado por software consume demasiada RAM: ahi conviene el
        // pipeline con Video Processor (escala en GPU y mantiene los fps).
        if s.w > 2560 || s.h > 1440 {
            if s.advanced {
                return Ok(s);
            }
            drop(s);
            crate::config::log("video grande: usando decodificacion por hardware (mas RAM, mas fps)");
            return Self::open_with(path, true);
        }
        Ok(s)
    }

    fn open_with(path: &Path, advanced: bool) -> Result<MfSource, String> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| format!("MFStartup: {e}"))?;

            let hwtrans = advanced || std::env::var("AW_HWTRANS").is_ok();
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 4).map_err(|e| format!("attrs: {e}"))?;
            let attrs = attrs.ok_or("attrs nulos")?;
            let _ = attrs.SetUINT32(
                &MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
                advanced as u32,
            );
            let _ = attrs.SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                hwtrans as u32,
            );
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            if std::env::var("AW_NODXVA").is_ok() {
                let _ = attrs.SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA, 1);
            }

            let url = wide(&path.to_string_lossy());
            let reader = MFCreateSourceReaderFromURL(PCWSTR(url.as_ptr()), &attrs)
                .map_err(|e| format!("abrir video: {e}"))?;

            reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
                .map_err(|e| format!("deseleccionar streams: {e}"))?;
            reader
                .SetStreamSelection(STREAM, true)
                .map_err(|e| format!("seleccionar video: {e}"))?;

            let mt = reader
                .GetCurrentMediaType(STREAM)
                .map_err(|e| format!("tipo nativo: {e}"))?;
            let (w, h) = packed_size(mt.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
            if w == 0 || h == 0 {
                return Err("no se pudo leer el tamaño del video".into());
            }
            let fps = match mt.GetUINT64(&MF_MT_FRAME_RATE) {
                Ok(v) => {
                    let (num, den) = packed_size(v);
                    if den > 0 {
                        (num as f64 / den as f64).clamp(1.0, 240.0)
                    } else {
                        30.0
                    }
                }
                Err(_) => 30.0,
            };

            let mut s = MfSource {
                reader,
                locked: None,
                ptr: std::ptr::null(),
                len: 0,
                w,
                h,
                stride: (w * 4) as i32,
                fps,
                fmt: PixFmt::Bgra,
                advanced,
                errs: 0,
            };
            s.seek_start()?;
            Ok(s)
        }
    }

    fn try_type(&mut self, subtype: &GUID, out_w: u32, out_h: u32) -> bool {
        unsafe {
            let Ok(mt) = MFCreateMediaType() else {
                return false;
            };
            let _ = mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
            let _ = mt.SetGUID(&MF_MT_SUBTYPE, subtype);
            let _ = mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
            let _ = mt.SetUINT64(&MF_MT_FRAME_SIZE, ((out_w as u64) << 32) | out_h as u64);
            if self.reader.SetCurrentMediaType(STREAM, None, &mt).is_err() {
                return false;
            }
            if let Ok(actual) = self.reader.GetCurrentMediaType(STREAM) {
                let (aw, ah) = packed_size(actual.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
                if aw > 0 && ah > 0 {
                    self.w = aw;
                    self.h = ah;
                }
                if let Ok(st) = actual.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                    if st != 0 {
                        self.stride = st as i32;
                    }
                }
            }
            true
        }
    }

    /// Prepara la salida: RGBA/BGRA directo si hay Video Processor (hardware),
    /// o NV12 nativo y conversion propia en Rust (bajo consumo de RAM).
    pub fn set_output(&mut self, out_w: u32, out_h: u32) {
        if self.advanced && self.try_type(&MFVideoFormat_RGB32, out_w, out_h) {
            self.fmt = PixFmt::Bgra;
            return;
        }
        if self.try_type(&MFVideoFormat_NV12, out_w, out_h)
            || self.try_type(&MFVideoFormat_NV12, self.w, self.h)
        {
            self.fmt = PixFmt::Nv12;
            // NV12 se entrega empaquetado (stride = ancho) en el SourceReader.
            self.stride = self.w as i32;
            return;
        }
        if self.try_type(&MFVideoFormat_RGB32, self.w, self.h) {
            self.fmt = PixFmt::Bgra;
        }
    }

    fn note_err(&mut self, msg: &str) {
        if self.errs < 5 {
            self.errs += 1;
            crate::config::log(msg);
        }
    }

    fn release(&mut self) {
        self.ptr = std::ptr::null();
        self.len = 0;
        if let Some(buf) = self.locked.take() {
            unsafe {
                let _ = buf.Unlock();
            }
        }
    }

    fn seek_start(&mut self) -> Result<(), String> {
        unsafe {
            let variant = VARIANT::from(0i64);
            let pv: PROPVARIANT =
                PROPVARIANT::try_from(&variant).map_err(|e| format!("propvariant: {e}"))?;
            self.reader
                .SetCurrentPosition(&GUID::zeroed(), &pv)
                .map_err(|e| format!("reiniciar video: {e}"))?;
        }
        Ok(())
    }

    fn next_frame(&mut self) -> Option<(&[u8], FrameInfo)> {
        self.release();
        unsafe {
            for _ in 0..3 {
                let mut flags = 0u32;
                let mut ts: i64 = 0;
                let mut sample: Option<IMFSample> = None;
                let res = self.reader.ReadSample(
                    STREAM,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                );
                if res.is_err() {
                    self.note_err(&format!("ReadSample: {:?}", res.err()));
                    return None;
                }
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    if let Ok(mt) = self.reader.GetCurrentMediaType(STREAM) {
                        let (aw, ah) = packed_size(mt.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
                        if aw > 0 && ah > 0 {
                            self.w = aw;
                            self.h = ah;
                        }
                        if let Ok(st) = mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                            if st != 0 {
                                self.stride = st as i32;
                            }
                        }
                    }
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    let _ = self.seek_start();
                    continue;
                }
                let Some(sample) = sample else {
                    self.note_err("sample vacio");
                    continue;
                };
                let Ok(buf) = sample.ConvertToContiguousBuffer() else {
                    self.note_err("ConvertToContiguousBuffer fallo");
                    continue;
                };
                let mut p: *mut u8 = std::ptr::null_mut();
                let mut max_len = 0u32;
                let mut cur_len = 0u32;
                if buf
                    .Lock(&mut p as *mut *mut u8, Some(&mut max_len), Some(&mut cur_len))
                    .is_err()
                {
                    self.note_err("Lock fallo");
                    continue;
                }
                self.ptr = p;
                self.len = cur_len as usize;
                self.locked = Some(buf);
                let info = FrameInfo {
                    w: self.w,
                    h: self.h,
                    stride: self.stride,
                    delay_ms: (1000.0 / self.fps).round().max(1.0) as u64,
                    fmt: self.fmt,
                };
                return Some((std::slice::from_raw_parts(self.ptr, self.len), info));
            }
            None
        }
    }
}

impl Drop for MfSource {
    fn drop(&mut self) {
        self.release();
        unsafe {
            let _ = MFShutdown();
        }
    }
}

// ---------------------------------------------------------------- GIF

pub struct GifSource {
    path: std::path::PathBuf,
    decoder: gif::Decoder<BufReader<File>>,
    canvas: Vec<u8>, // BGRA
    saved: Option<Vec<u8>>,
    prev: Option<(usize, usize, usize, usize, gif::DisposalMethod)>,
    pub w: u32,
    pub h: u32,
}

impl GifSource {
    pub fn open(path: &Path) -> Result<GifSource, String> {
        let (decoder, w, h) = open_gif(path)?;
        Ok(GifSource {
            path: path.to_path_buf(),
            decoder,
            canvas: vec![0u8; (w as usize) * (h as usize) * 4],
            saved: None,
            prev: None,
            w: w as u32,
            h: h as u32,
        })
    }

    fn next_frame(&mut self) -> Option<(&[u8], FrameInfo)> {
        let frame = match self.decoder.read_next_frame() {
            Ok(Some(f)) => f,
            _ => {
                if let Ok((dec, _, _)) = open_gif(&self.path) {
                    self.decoder = dec;
                    self.canvas.fill(0);
                    self.prev = None;
                    self.saved = None;
                }
                match self.decoder.read_next_frame() {
                    Ok(Some(f)) => f,
                    _ => return None,
                }
            }
        };

        let left = frame.left as usize;
        let top = frame.top as usize;
        let fw = frame.width as usize;
        let fh = frame.height as usize;
        let cw = self.w as usize;
        let ch = self.h as usize;

        // disposal del frame anterior
        if let Some((pl, pt, pw, ph, disp)) = self.prev.take() {
            match disp {
                gif::DisposalMethod::Background => {
                    for y in pt..(pt + ph).min(ch) {
                        let row = y * cw * 4;
                        for x in pl..(pl + pw).min(cw) {
                            let i = row + x * 4;
                            self.canvas[i..i + 4].fill(0);
                        }
                    }
                }
                gif::DisposalMethod::Previous => {
                    if let Some(saved) = self.saved.take() {
                        self.canvas.copy_from_slice(&saved);
                    }
                }
                _ => {}
            }
        }

        let disposal = frame.dispose;
        if disposal == gif::DisposalMethod::Previous {
            self.saved = Some(self.canvas.clone());
        }

        // pintar el frame sobre el lienzo (RGBA -> BGRA)
        let src = &frame.buffer;
        for y in 0..fh {
            let dy = top + y;
            if dy >= ch {
                break;
            }
            for x in 0..fw {
                let dx = left + x;
                if dx >= cw {
                    break;
                }
                let si = (y * fw + x) * 4;
                let di = (dy * cw + dx) * 4;
                let a = src[si + 3] as u32;
                if a == 255 {
                    self.canvas[di] = src[si + 2];
                    self.canvas[di + 1] = src[si + 1];
                    self.canvas[di + 2] = src[si];
                    self.canvas[di + 3] = 255;
                } else if a > 0 {
                    let px = [src[si + 2], src[si + 1], src[si]];
                    for c in 0..3 {
                        let sc = px[c] as u32;
                        let dc = self.canvas[di + c] as u32;
                        self.canvas[di + c] = ((sc * a + dc * (255 - a)) / 255) as u8;
                    }
                    self.canvas[di + 3] = 255;
                }
            }
        }

        self.prev = Some((left, top, fw, fh, disposal));

        let delay = (frame.delay as u64).max(2) * 10;
        Some((
            &self.canvas,
            FrameInfo {
                w: self.w,
                h: self.h,
                stride: (self.w * 4) as i32,
                delay_ms: delay,
                fmt: PixFmt::Bgra,
            },
        ))
    }
}

fn open_gif(path: &Path) -> Result<(gif::Decoder<BufReader<File>>, u16, u16), String> {
    let file = File::open(path).map_err(|e| format!("abrir gif: {e}"))?;
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let decoder = opts
        .read_info(BufReader::new(file))
        .map_err(|e| format!("leer gif: {e}"))?;
    let (w, h) = (decoder.width(), decoder.height());
    Ok((decoder, w, h))
}

// ---------------------------------------------------------------- helpers

/// Convierte NV12 (BT.601/709, rango limitado) a BGRA top-down.
pub fn nv12_to_bgra(dst: &mut [u8], dw: u32, dh: u32, src: &[u8], stride: i32, sw: u32, sh: u32) {
    let w = sw.min(dw) as usize;
    let h = sh.min(dh) as usize;
    let sh_us = sh as usize;
    // Media Foundation no siempre reporta el stride de NV12; si el valor
    // recibido no encaja con el tamano real del buffer, el buffer viene
    // empaquetado y el stride es el ancho del frame.
    let abs_raw = stride.unsigned_abs() as usize;
    let tight_len = w * sh_us * 3 / 2;
    let abs = if abs_raw * sh_us * 3 / 2 != src.len() && src.len() >= tight_len {
        w
    } else {
        abs_raw
    };
    let flip = stride < 0;
    if abs < w || w == 0 || h == 0 {
        return;
    }
    let u_off = abs * sh as usize;
    let hd = h >= 720;
    let dwb = dw as usize;

    for y in 0..h {
        let sy = if flip { h - 1 - y } else { y };
        let yrow = sy * abs;
        let uvrow = u_off + (sy / 2) * abs;
        let drow = y * dwb * 4;
        if yrow + w > src.len() || drow + w * 4 > dst.len() {
            break;
        }
        for x in 0..w {
            let yy = src[yrow + x] as i32;
            let uvx = uvrow + (x & !1);
            if uvx + 1 >= src.len() {
                break;
            }
            let u = src[uvx] as i32 - 128;
            let v = src[uvx + 1] as i32 - 128;
            let c = yy - 16;
            let (r, g, b) = if hd {
                // BT.709
                (
                    298 * c + 459 * v,
                    298 * c - 55 * u - 136 * v,
                    298 * c + 541 * u,
                )
            } else {
                // BT.601
                (
                    298 * c + 409 * v,
                    298 * c - 100 * u - 208 * v,
                    298 * c + 516 * u,
                )
            };
            let di = drow + x * 4;
            dst[di] = ((b >> 8) + 128).clamp(0, 255) as u8;
            dst[di + 1] = ((g >> 8) + 128).clamp(0, 255) as u8;
            dst[di + 2] = ((r >> 8) + 128).clamp(0, 255) as u8;
            dst[di + 3] = 255;
        }
    }
}

/// Copia un frame BGRA (con stride posiblemente negativo) a un buffer top-down BGRA.
pub fn copy_frame(dst: &mut [u8], dw: u32, dh: u32, src: &[u8], stride: i32, sw: u32, sh: u32) {
    let dwb = dw as usize;
    let swb = sw as usize;
    let rows = (sh as usize).min(dh as usize);
    let abs = stride.unsigned_abs() as usize;
    let row_bytes = (swb * 4).min(dwb * 4);

    for y in 0..rows {
        let sy = if stride < 0 { y } else { rows.saturating_sub(1) - y };
        let s_off = sy * abs;
        let d_off = y * dwb * 4;
        if s_off + row_bytes > src.len() || d_off + row_bytes > dst.len() {
            break;
        }
        dst[d_off..d_off + row_bytes].copy_from_slice(&src[s_off..s_off + row_bytes]);
    }
}
