//! Archivos: iconos, miniaturas, ocultar/mostrar del escritorio, soltar y abrir.

use super::*;

// ---------------------------------------------------------------------------
// Archivos
// ---------------------------------------------------------------------------

/// Icono clasico (32 px). Solo se usa si falla el camino de alta resolucion.
pub(super) unsafe fn file_icon(path: &str) -> HICON {
    let p = wide(path);
    let mut info = SHFILEINFOW::default();
    SHGetFileInfoW(
        PCWSTR(p.as_ptr()),
        FILE_FLAGS_AND_ATTRIBUTES(0),
        Some(&mut info),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_LARGEICON,
    );
    info.hIcon
}

/// Imagen BGRA premultiplicada.
pub(super) struct Img {
    pub(super) w: i32,
    pub(super) h: i32,
    pub(super) px: Vec<u8>,
}

pub(super) fn from_wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Para un acceso directo (.lnk) devuelve su icono propio (.ico) o el programa al
/// que apunta. Asi se usa el icono real, sin la flechita de acceso directo.
pub(super) unsafe fn resolve_lnk(path: &str) -> Option<String> {
    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
    let file: IPersistFile = link.cast().ok()?;
    let p = wide(path);
    file.Load(PCWSTR(p.as_ptr()), STGM(0)).ok()?;

    let mut ico = [0u16; 260];
    let mut idx = 0i32;
    if link.GetIconLocation(&mut ico, &mut idx).is_ok() {
        let s = from_wide(&ico);
        if s.to_lowercase().ends_with(".ico") && Path::new(&s).exists() {
            return Some(s);
        }
    }
    let mut tgt = [0u16; 260];
    link.GetPath(&mut tgt, std::ptr::null_mut(), 0).ok()?;
    let s = from_wide(&tgt);
    (!s.is_empty() && Path::new(&s).exists()).then_some(s)
}

pub(super) unsafe fn read_bitmaps(color: HBITMAP, mask: HBITMAP) -> Option<Img> {
    if color.is_invalid() {
        return None;
    }
    let mut bm = BITMAP::default();
    let got = GetObjectW(
        HGDIOBJ(color.0),
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut _ as *mut _),
    );
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return None;
    }
    let (w, h) = (bm.bmWidth, bm.bmHeight);
    let info = || BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let dc = GetDC(HWND::default());
    let mut px = vec![0u8; (w * h * 4) as usize];
    let mut bi = info();
    GetDIBits(dc, color, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
    // iconos sin canal alfa: la transparencia viene de la mascara
    if !px.chunks_exact(4).any(|p| p[3] != 0) {
        if !mask.is_invalid() {
            let mut mk = vec![0u8; (w * h * 4) as usize];
            let mut bi = info();
            GetDIBits(dc, mask, 0, h as u32, Some(mk.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            for (p, m) in px.chunks_exact_mut(4).zip(mk.chunks_exact(4)) {
                p[3] = if m[0] == 0 { 255 } else { 0 };
            }
        } else {
            for p in px.chunks_exact_mut(4) {
                p[3] = 255;
            }
        }
    }
    let _ = ReleaseDC(HWND::default(), dc);
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        for c in p.iter_mut().take(3) {
            *c = (*c as u32 * a / 255) as u8;
        }
    }
    Some(Img { w, h, px })
}

pub(super) unsafe fn icon_pixels(icon: HICON) -> Option<Img> {
    if icon.is_invalid() {
        return None;
    }
    let mut ii = ICONINFO::default();
    GetIconInfo(icon, &mut ii).ok()?;
    let img = read_bitmaps(ii.hbmColor, ii.hbmMask);
    if !ii.hbmColor.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
    }
    if !ii.hbmMask.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
    }
    img
}

/// Esquina inferior derecha del contenido visible.
pub(super) fn extent(img: &Img) -> (i32, i32) {
    let (mut mx, mut my) = (0, 0);
    for y in 0..img.h {
        for x in 0..img.w {
            if img.px[((y * img.w + x) * 4 + 3) as usize] != 0 {
                mx = mx.max(x);
                my = my.max(y);
            }
        }
    }
    (mx, my)
}

/// Icono en alta resolucion (256 px; si el archivo no tiene, 48 px).
pub(super) unsafe fn load_img(path: &str) -> Option<Img> {
    let src = if path.to_lowercase().ends_with(".lnk") {
        resolve_lnk(path).unwrap_or_else(|| path.to_string())
    } else {
        path.to_string()
    };
    let p = wide(&src);
    let mut info = SHFILEINFOW::default();
    let r = SHGetFileInfoW(
        PCWSTR(p.as_ptr()),
        FILE_FLAGS_AND_ATTRIBUTES(0),
        Some(&mut info),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_SYSICONINDEX,
    );
    if r == 0 {
        return None;
    }
    for list in [SHIL_JUMBO, SHIL_EXTRALARGE] {
        let Ok(il) = SHGetImageList::<IImageList>(list) else {
            continue;
        };
        let Ok(h) = il.GetIcon(info.iIcon, ILD_TRANSPARENT.0) else {
            continue;
        };
        let img = icon_pixels(h);
        let _ = DestroyIcon(h);
        let Some(img) = img else {
            continue;
        };
        if list == SHIL_JUMBO {
            // algunos iconos vienen pequenos en una esquina del lienzo de 256
            let (mx, my) = extent(&img);
            if mx < img.w * 3 / 5 && my < img.h * 3 / 5 {
                continue;
            }
        }
        return Some(img);
    }
    None
}

/// Reduce con promedio de area (nitido, sin dientes de sierra).
pub(super) fn scaled(img: &Img, d: i32) -> Vec<u8> {
    let mut out = vec![0u8; (d * d * 4) as usize];
    let (sw, sh) = (img.w as f32, img.h as f32);
    for y in 0..d {
        let y0 = y as f32 * sh / d as f32;
        let y1 = (y + 1) as f32 * sh / d as f32;
        for x in 0..d {
            let x0 = x as f32 * sw / d as f32;
            let x1 = (x + 1) as f32 * sw / d as f32;
            let mut acc = [0f32; 4];
            let mut tot = 0f32;
            for sy in (y0.floor() as i32)..(y1.ceil() as i32).min(img.h) {
                let wy = ((sy + 1) as f32).min(y1) - (sy as f32).max(y0);
                for sx in (x0.floor() as i32)..(x1.ceil() as i32).min(img.w) {
                    let wx = ((sx + 1) as f32).min(x1) - (sx as f32).max(x0);
                    let wgt = wx * wy;
                    let i = ((sy * img.w + sx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += img.px[i + c] as f32 * wgt;
                    }
                    tot += wgt;
                }
            }
            if tot > 0.0 {
                let o = ((y * d + x) * 4) as usize;
                for c in 0..4 {
                    out[o + c] = (acc[c] / tot).round().min(255.0) as u8;
                }
            }
        }
    }
    out
}

pub(super) unsafe fn load_icons(path: &str) -> Arc<Vec<u8>> {
    let img = load_img(path).or_else(|| {
        let h = file_icon(path);
        let r = icon_pixels(h);
        if !h.is_invalid() {
            let _ = DestroyIcon(h);
        }
        r
    });
    match img {
        Some(i) => Arc::new(scaled(&i, BIG)),
        None => Arc::new(vec![0; (BIG * BIG * 4) as usize]),
    }
}

/// Reduce el icono de BIG x BIG a d x d.
pub(super) fn scaled_big(px: &[u8], d: i32) -> Vec<u8> {
    let img = Img { w: BIG, h: BIG, px: px.to_vec() };
    scaled(&img, d)
}

/// `true` si el archivo esta directamente en el escritorio (propio o publico).
pub(super) unsafe fn on_desktop(path: &str) -> bool {
    let Some(parent) = Path::new(path).parent() else {
        return false;
    };
    let parent = parent.to_string_lossy().to_lowercase();
    [FOLDERID_Desktop, FOLDERID_PublicDesktop].iter().any(|id| {
        let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, HANDLE::default()) else {
            return false;
        };
        let same = p.to_string().is_ok_and(|d| d.to_lowercase() == parent);
        CoTaskMemFree(Some(p.0 as *const _));
        same
    })
}

/// Pone o quita "oculto" + "sistema" sin avisar al Explorador. `true` solo si lo
/// cambio.
pub(super) unsafe fn set_attrs(path: &str, hide: bool) -> bool {
    let p = wide(path);
    let attrs = GetFileAttributesW(PCWSTR(p.as_ptr()));
    if attrs == INVALID_FILE_ATTRIBUTES {
        return false;
    }
    let mask = FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
    let mut new = if hide { attrs | mask } else { attrs & !mask };
    if new == attrs {
        return false;
    }
    if new == 0 {
        new = FILE_ATTRIBUTE_NORMAL.0;
    }
    if SetFileAttributesW(PCWSTR(p.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(new)).is_err() {
        config::log(&format!("sin permiso para ocultar/mostrar: {path}"));
        return false;
    }
    true
}

/// Avisa al Explorador una sola vez para todo el lote (sin esperar su respuesta)
/// y le pide que relea el escritorio: asi los iconos desaparecen/aparecen ya.
pub(super) unsafe fn refresh_paths(paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    for path in paths {
        let p = wide(path);
        SHChangeNotify(
            SHCNE_ATTRIBUTES,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            Some(p.as_ptr() as *const _),
            None,
        );
    }
    for id in [FOLDERID_Desktop, FOLDERID_PublicDesktop] {
        if let Ok(d) = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, HANDLE::default()) {
            SHChangeNotify(
                SHCNE_UPDATEDIR,
                SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
                Some(d.0 as *const _),
                None,
            );
            CoTaskMemFree(Some(d.0 as *const _));
        }
    }
}

pub(super) unsafe fn set_hidden(path: &str, hide: bool) -> bool {
    let changed = set_attrs(path, hide);
    if changed {
        refresh_paths(&[path.to_string()]);
    }
    changed
}

/// Devuelve varias rutas al escritorio con un solo aviso al Explorador.
pub(super) unsafe fn show_all(paths: &[String]) {
    let changed: Vec<String> = paths
        .iter()
        .filter(|p| set_attrs(p, false))
        .cloned()
        .collect();
    refresh_paths(&changed);
}

/// Libera una entrada ya sacada de su carpeta; la devuelve al escritorio si
/// ninguna otra carpeta la tiene.
pub(super) unsafe fn release(e: Entry) {
    let used = FOLDERS.with(|s| {
        s.borrow()
            .iter()
            .any(|f| f.entries.iter().any(|o| o.path == e.path))
    });
    if e.hidden && !used {
        set_hidden(&e.path, false);
    }
}

/// `ours`: rutas que ya habiamos ocultado antes.
/// Primero se ocultan todos los archivos (y se avisa una vez al Explorador) y
/// despues se cargan los iconos, que es lo lento.
pub(super) unsafe fn add_files(hwnd: HWND, files: Vec<String>, ours: &[String]) {
    let mut todo: Vec<(String, bool)> = Vec::new();
    let mut touched: Vec<String> = Vec::new();
    for path in files {
        let exists = with_folder(hwnd, |f| f.entries.iter().any(|e| e.path == path));
        if exists != Some(false) || todo.iter().any(|(p, _)| *p == path) {
            continue;
        }
        let in_other = FOLDERS.with(|s| {
            s.borrow()
                .iter()
                .any(|f| f.entries.iter().any(|e| e.path == path && e.hidden))
        });
        let mine = in_other || ours.contains(&path);
        // se vuelve a aplicar a lo nuestro: versiones anteriores solo ponian "oculto"
        let changed = (mine || on_desktop(&path)) && set_attrs(&path, true);
        if changed {
            touched.push(path.clone());
        }
        todo.push((path, mine || changed));
    }
    refresh_paths(&touched);
    for (path, hidden) in todo {
        // el icono se carga fuera del prestamo: la shell puede bombear mensajes
        let big = load_icons(&path);
        with_folder(hwnd, |f| {
            f.entries.push(Entry { path, big, hidden })
        });
    }
    layout(hwnd);
}

pub(super) unsafe fn on_drop(hwnd: HWND, drop: HDROP) {
    let count = DragQueryFileW(drop, u32::MAX, None);
    let mut files = Vec::new();
    for i in 0..count {
        let len = DragQueryFileW(drop, i, None) as usize;
        let mut buf = vec![0u16; len + 1];
        let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
        files.push(String::from_utf16_lossy(&buf[..got]));
    }
    DragFinish(drop);
    match with_folder(hwnd, |f| f.kind) {
        Some(Kind::Settings) => {
            for f in &files {
                crate::wallpaper::add_path(f);
            }
            layout(hwnd);
        }
        Some(Kind::Folder) => {
            add_files(hwnd, files, &[]);
            save();
        }
        _ => {}
    }
}

pub(super) unsafe fn launch(path: &str) {
    let verb = wide("open");
    let file = wide(path);
    let dir = Path::new(path)
        .parent()
        .map(|d| wide(&d.to_string_lossy()));
    let dir_ptr = dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr()));
    let r = ShellExecuteW(
        HWND::default(),
        PCWSTR(verb.as_ptr()),
        PCWSTR(file.as_ptr()),
        PCWSTR::null(),
        dir_ptr,
        SW_SHOWNORMAL,
    );
    if r.0 as usize <= 32 {
        config::log(&format!("no pude abrir: {path}"));
    }
}

/// Indice del archivo bajo el punto (coordenadas de la caja).
pub(super) fn hit(panel: HWND, lp: LPARAM) -> Option<usize> {
    let x = (lp.0 & 0xffff) as i16 as i32 - PAD;
    let y = ((lp.0 >> 16) & 0xffff) as i16 as i32 - PAD;
    if x < 0 || y < 0 || x >= COLS * CELL || y >= ROWS * CELL {
        return None;
    }
    with_folder(panel, |f| {
        let i = ((y / CELL + f.scroll) * COLS + x / CELL) as usize;
        (i < f.entries.len()).then_some(i)
    })
    .flatten()
}