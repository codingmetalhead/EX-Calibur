//! Widget de rendimiento: barras de CPU / RAM / GPU y, desplegado, grafica de
//! historial ("montana") y lista de procesos que mas consumen.

use super::*;
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

const W_CLOSED: i32 = 260;
const W_OPEN: i32 = 320;
const HEAD_H: i32 = 36;
const BAR_ROW: i32 = 42; // alto de cada barra en modo contraido
const CHIP_Y: i32 = 40;
const CHIP_H: i32 = 46;
const GRAPH_Y: i32 = 94;
const GRAPH_H: i32 = 84;
const LIST_Y: i32 = 186; // encabezado de la lista
const ROW_H: i32 = 22;
const PROC_ROWS: i32 = 8;
const HIST_LEN: usize = 80; // muestras de historial (500 ms cada una = 40 s)

struct ProcRow {
    name: String,
    cpu: f64, // % del total de la CPU
    mem: u64, // bytes (working set)
    count: u32,
}

#[derive(Clone, Copy)]
pub(super) enum Hit {
    Toggle,
    Chip(usize),
    SortCpu,
    SortRam,
}

thread_local! {
    static OPEN: Cell<bool> = Cell::new(false);
    static SEL: Cell<usize> = Cell::new(0);
    static SORT_RAM: Cell<bool> = Cell::new(false);
    static STATS: RefCell<Vec<(String, i32)>> = RefCell::new(Vec::new());
    static HIST: RefCell<Vec<VecDeque<f32>>> = RefCell::new(Vec::new());
    static PROCS: RefCell<Vec<ProcRow>> = RefCell::new(Vec::new());
    static CPU_PREV: RefCell<HashMap<u32, u64>> = RefCell::new(HashMap::new());
    static LAST_SNAP: Cell<Option<Instant>> = Cell::new(None);
}

fn is_open() -> bool {
    OPEN.with(|o| o.get())
}

// ---------------------------------------------------------------------------
// Muestreo
// ---------------------------------------------------------------------------

/// Lee los porcentajes UNA vez (monitors::stats puede calcular deltas entre
/// llamadas, por eso el resto del widget usa esta copia).
fn refresh_cache() {
    let raw = crate::monitors::stats();
    let v: Vec<(String, i32)> = raw.iter().map(|(n, p)| (n.to_string(), *p)).collect();
    STATS.with(|s| *s.borrow_mut() = v);
}

fn latest() -> Vec<(String, i32)> {
    if STATS.with(|s| s.borrow().is_empty()) {
        refresh_cache();
    }
    STATS.with(|s| s.borrow().clone())
}

/// Cada ~500 ms (desde refresh_live): anade una muestra al historial y, si la
/// lista esta desplegada, actualiza los procesos (cada ~1 s).
pub(super) unsafe fn sample() {
    refresh_cache();
    let st = STATS.with(|s| s.borrow().clone());
    HIST.with(|h| {
        let mut h = h.borrow_mut();
        if h.len() != st.len() {
            h.clear();
            h.resize_with(st.len(), VecDeque::new);
        }
        for (q, (_, pct)) in h.iter_mut().zip(st.iter()) {
            q.push_back((*pct).clamp(0, 100) as f32);
            while q.len() > HIST_LEN {
                q.pop_front();
            }
        }
    });
    if is_open() {
        sample_procs();
    }
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

/// (tiempo de CPU en unidades de 100 ns, working set en bytes) de un proceso.
unsafe fn proc_usage(pid: u32) -> Option<(u64, u64)> {
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let t = if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok() {
        ft(k) + ft(u)
    } else {
        0
    };
    let cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut mc = PROCESS_MEMORY_COUNTERS {
        cb,
        ..Default::default()
    };
    let mem = if GetProcessMemoryInfo(h, &mut mc, cb).is_ok() {
        mc.WorkingSetSize as u64
    } else {
        0
    };
    let _ = CloseHandle(h);
    Some((t, mem))
}

unsafe fn sample_procs() {
    let now = Instant::now();
    if let Some(t) = LAST_SNAP.with(|l| l.get()) {
        if now.duration_since(t) < Duration::from_millis(900) {
            return;
        }
    }
    let dt = LAST_SNAP
        .with(|l| l.replace(Some(now)))
        .map(|t| now.duration_since(t).as_secs_f64())
        .unwrap_or(0.0);
    let ncpu = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1) as f64;

    let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
        return;
    };
    let mut pe = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let prev = CPU_PREV.with(|p| std::mem::take(&mut *p.borrow_mut()));
    let mut next_prev: HashMap<u32, u64> = HashMap::new();
    let mut by_name: HashMap<String, ProcRow> = HashMap::new();

    if Process32FirstW(snap, &mut pe).is_ok() {
        loop {
            let pid = pe.th32ProcessID;
            if pid != 0 {
                let full = from_wide(&pe.szExeFile);
                let shown = if full.to_lowercase().ends_with(".exe") {
                    full[..full.len() - 4].to_string()
                } else {
                    full.clone()
                };
                let (cpu_t, mem) = proc_usage(pid).unwrap_or((0, 0));
                let cpu = match (dt > 0.0, prev.get(&pid)) {
                    (true, Some(p)) => {
                        cpu_t.saturating_sub(*p) as f64 / 1e7 / dt / ncpu * 100.0
                    }
                    _ => 0.0,
                };
                next_prev.insert(pid, cpu_t);
                let row = by_name
                    .entry(shown.to_lowercase())
                    .or_insert_with(|| ProcRow { name: shown, cpu: 0.0, mem: 0, count: 0 });
                row.cpu += cpu;
                row.mem += mem;
                row.count += 1;
            }
            if Process32NextW(snap, &mut pe).is_err() {
                break;
            }
        }
    }
    let _ = CloseHandle(snap);
    CPU_PREV.with(|p| *p.borrow_mut() = next_prev);
    PROCS.with(|p| *p.borrow_mut() = by_name.into_values().collect());
}

// ---------------------------------------------------------------------------
// Geometria y clics
// ---------------------------------------------------------------------------

/// Tamano de la caja segun este contraida o desplegada.
pub(super) fn size() -> (i32, i32) {
    if is_open() {
        (W_OPEN, LIST_Y + 24 + PROC_ROWS * ROW_H + 10)
    } else {
        let n = latest().len().clamp(1, 4) as i32;
        (W_CLOSED, CHIP_Y + n * BAR_ROW)
    }
}

fn toggle_rect(w: i32) -> (i32, i32, i32, i32) {
    (w - 108, 6, 94, 24)
}

fn chip_rect(i: usize, n: usize, w: i32) -> (i32, i32, i32, i32) {
    let gap = 8;
    let cw = (w - 24 - gap * (n as i32 - 1)) / n as i32;
    (12 + i as i32 * (cw + gap), CHIP_Y, cw, CHIP_H)
}

fn graph_rect(w: i32) -> (i32, i32, i32, i32) {
    (12, GRAPH_Y, w - 24, GRAPH_H)
}

fn inside(x: i32, y: i32, r: (i32, i32, i32, i32)) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

/// Control bajo el punto (coordenadas de la caja).
pub(super) fn hit_at(x: i32, y: i32) -> Option<Hit> {
    let (w, _) = size();
    if inside(x, y, toggle_rect(w)) {
        return Some(Hit::Toggle);
    }
    if !is_open() {
        return None;
    }
    let n = latest().len().clamp(1, 4);
    for i in 0..n {
        if inside(x, y, chip_rect(i, n, w)) {
            return Some(Hit::Chip(i));
        }
    }
    if y >= LIST_Y && y < LIST_Y + 20 {
        if x >= w - 140 && x < w - 80 {
            return Some(Hit::SortCpu);
        }
        if x >= w - 80 && x < w - 12 {
            return Some(Hit::SortRam);
        }
    }
    None
}

/// Ejecuta el clic. `true` si cambio el tamano de la caja (hay que recolocarla).
pub(super) unsafe fn apply(hit: Hit) -> bool {
    match hit {
        Hit::Toggle => {
            let open = !is_open();
            OPEN.with(|o| o.set(open));
            LAST_SNAP.with(|l| l.set(None));
            if open {
                sample_procs();
            }
            true
        }
        Hit::Chip(i) => {
            SEL.with(|s| s.set(i));
            false
        }
        Hit::SortCpu => {
            SORT_RAM.with(|s| s.set(false));
            false
        }
        Hit::SortRam => {
            SORT_RAM.with(|s| s.set(true));
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Dibujo
// ---------------------------------------------------------------------------

fn blend(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, c: [u8; 3], a: u32) {
    if x < 0 || y < 0 || x >= w || y >= h {
        return;
    }
    let p = &mut px[((y * w + x) * 4) as usize..][..4];
    let a = a.min(255);
    let ia = 255 - a;
    p[0] = (c[2] as u32 * a / 255 + p[0] as u32 * ia / 255).min(255) as u8;
    p[1] = (c[1] as u32 * a / 255 + p[1] as u32 * ia / 255).min(255) as u8;
    p[2] = (c[0] as u32 * a / 255 + p[2] as u32 * ia / 255).min(255) as u8;
    p[3] = (a + p[3] as u32 * ia / 255).min(255) as u8;
}

fn fill_rgb(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, rw: i32, rh: i32, c: [u8; 3], a: u32) {
    for yy in y..y + rh {
        for xx in x..x + rw {
            blend(px, w, h, xx, yy, c, a);
        }
    }
}

fn rrect_rgb(
    px: &mut [u8],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    rw: i32,
    rh: i32,
    r: f32,
    c: [u8; 3],
    a: u32,
) {
    for yy in y..y + rh {
        for xx in x..x + rw {
            let qx = ((xx - x) as f32 + 0.5 - rw as f32 / 2.0).abs() - (rw as f32 / 2.0 - r);
            let qy = ((yy - y) as f32 + 0.5 - rh as f32 / 2.0).abs() - (rh as f32 / 2.0 - r);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            let cover = (0.5 - d).clamp(0.0, 1.0);
            if cover > 0.0 {
                blend(px, w, h, xx, yy, c, (a as f32 * cover) as u32);
            }
        }
    }
}

/// Flecha del boton: hacia arriba si esta desplegado, hacia abajo si no.
fn chevron(px: &mut [u8], w: i32, h: i32, cx: i32, cy: i32, up: bool, c: [u8; 3], a: u32) {
    for k in 0..5 {
        let half = 4 - k;
        let y = if up { cy + 2 - k } else { cy - 2 + k };
        for x in cx - half..=cx + half {
            blend(px, w, h, x, y, c, a);
        }
    }
}

/// La "montana": historial con relleno degradado y linea arriba. Las muestras
/// nuevas entran por la derecha y la grafica se desplaza hacia la izquierda.
fn mountain(
    px: &mut [u8],
    w: i32,
    h: i32,
    r: (i32, i32, i32, i32),
    q: &VecDeque<f32>,
    c: [u8; 3],
) {
    let n = q.len();
    if n < 2 {
        return;
    }
    let (gx, gy, gw, gh) = r;
    let plot_h = (gh - 6).max(1);
    let base = gy + gh - 3;
    let step = gw as f32 / (HIST_LEN - 1) as f32;
    for xx in 0..gw {
        let fi = (n - 1) as f32 - ((gw - 1) as f32 - xx as f32) / step;
        if fi < 0.0 {
            continue;
        }
        let i0 = (fi.floor() as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        let t = fi - i0 as f32;
        let v = q[i0] * (1.0 - t) + q[i1] * t;
        let top = base - ((v / 100.0) * plot_h as f32) as i32;
        let span = (base - top + 1).max(1) as f32;
        for y in top..=base {
            let k = (y - top) as f32 / span;
            blend(px, w, h, gx + xx, y, c, (150.0 - 125.0 * k) as u32);
        }
        for y in top..(top + 2).min(base + 1) {
            blend(px, w, h, gx + xx, y, c, 255);
        }
    }
}

fn fmt_mem(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{:.0} MB", mb)
    }
}

pub(super) unsafe fn draw(canvas: &Canvas) {
    let (w, h) = (canvas.w as i32, canvas.h as i32);
    let theme = crate::theme::get();
    let (txt, acc) = (theme.colors.text, theme.colors.accent);
    let px = canvas.pixels();
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&glass());
    }
    let Some(mask) = Canvas::new(canvas.w, canvas.h) else {
        return;
    };
    let white = rgb(255, 255, 255);
    let st = latest();
    let open = is_open();
    let dt = DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
    let dt_r = DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;

    // cabecera: titulo + boton contraer / expandir
    let mut r = RECT { left: 16, top: 0, right: w - 120, bottom: HEAD_H };
    text(mask.dc(), "Rendimiento", &mut r, 15, white, dt);
    let (bx, by, bw, bh) = toggle_rect(w);
    rrect_rgb(px, w, h, bx, by, bw, bh, 8.0, txt, 40);
    let mut r = RECT { left: bx + 10, top: by, right: bx + bw - 22, bottom: by + bh };
    text(mask.dc(), "Procesos", &mut r, 13, white, dt);
    chevron(px, w, h, bx + bw - 14, by + bh / 2, open, txt, 230);

    if !open {
        // contraido: una barra por metrica
        for (i, (name, pct)) in st.iter().enumerate() {
            let y = CHIP_Y + i as i32 * BAR_ROW;
            let value = if *pct < 0 { "--".to_string() } else { format!("{pct}%") };
            let mut r = RECT { left: 18, top: y, right: w - 70, bottom: y + 22 };
            text(mask.dc(), name, &mut r, 14, white, dt);
            let mut r = RECT { left: w - 70, top: y, right: w - 18, bottom: y + 22 };
            text(mask.dc(), &value, &mut r, 14, white, dt_r);
            let bw = w - 36;
            rrect_rgb(px, w, h, 18, y + 26, bw, 6, 3.0, txt, 45);
            let fill = bw * (*pct).clamp(0, 100) / 100;
            if fill > 0 {
                rrect_rgb(px, w, h, 18, y + 26, fill, 6, 3.0, acc, 255);
            }
        }
    } else {
        let n = st.len().clamp(1, 4);
        let sel = SEL.with(|s| s.get()).min(st.len().saturating_sub(1));

        // tarjetas: elegir que metrica ver en la grafica
        for (i, (name, pct)) in st.iter().enumerate().take(4) {
            let (cx, cy, cw, ch) = chip_rect(i, n, w);
            let _ = ch;
            let on = i == sel;
            rrect_rgb(px, w, h, cx, cy, cw, CHIP_H, 10.0, txt, if on { 60 } else { 22 });
            let value = if *pct < 0 { "--".to_string() } else { format!("{pct}%") };
            let mut r = RECT { left: cx + 10, top: cy + 3, right: cx + cw - 6, bottom: cy + 19 };
            text(mask.dc(), name, &mut r, 12, white, dt);
            let mut r = RECT { left: cx + 10, top: cy + 16, right: cx + cw - 6, bottom: cy + 36 };
            text(mask.dc(), &value, &mut r, 16, white, dt);
            rrect_rgb(px, w, h, cx + 10, cy + 39, cw - 20, 4, 2.0, txt, 40);
            let fill = (cw - 20) * (*pct).clamp(0, 100) / 100;
            if fill > 0 {
                rrect_rgb(px, w, h, cx + 10, cy + 39, fill, 4, 2.0, acc, if on { 255 } else { 150 });
            }
        }

        // grafica
        let g = graph_rect(w);
        rrect_rgb(px, w, h, g.0, g.1, g.2, g.3, 10.0, txt, 22);
        for k in 1..4 {
            fill_rgb(px, w, h, g.0 + 1, g.1 + g.3 * k / 4, g.2 - 2, 1, txt, 26);
        }
        HIST.with(|hh| {
            if let Some(q) = hh.borrow().get(sel) {
                mountain(px, w, h, g, q, acc);
            }
        });
        if let Some((name, pct)) = st.get(sel) {
            let label = if *pct < 0 { format!("{name}  --") } else { format!("{name}  {pct}%") };
            let mut r = RECT { left: g.0 + 10, top: g.1 + 4, right: g.0 + g.2 - 10, bottom: g.1 + 22 };
            text(mask.dc(), &label, &mut r, 12, white, dt);
            let mut r = RECT { left: g.0 + 10, top: g.1 + g.3 - 20, right: g.0 + g.2 - 10, bottom: g.1 + g.3 - 4 };
            text(mask.dc(), "ultimos 40 s", &mut r, 10, white, dt_r);
        }

        // lista de procesos
        let by_ram = SORT_RAM.with(|s| s.get());
        let col = |x: i32, ww: i32| (x, LIST_Y, ww, 20);
        let (cpu_c, ram_c) = (col(w - 140, 60), col(w - 80, 68));
        let hl = if by_ram { ram_c } else { cpu_c };
        rrect_rgb(px, w, h, hl.0, hl.1, hl.2, hl.3, 6.0, txt, 35);
        let mut r = RECT { left: 16, top: LIST_Y, right: w - 140, bottom: LIST_Y + 20 };
        text(mask.dc(), "Proceso", &mut r, 12, white, dt);
        let (cpu_l, ram_l) = if by_ram { ("CPU", "RAM \u{25BC}") } else { ("CPU \u{25BC}", "RAM") };
        let mut r = RECT { left: cpu_c.0, top: LIST_Y, right: cpu_c.0 + cpu_c.2 - 6, bottom: LIST_Y + 20 };
        text(mask.dc(), cpu_l, &mut r, 12, white, dt_r);
        let mut r = RECT { left: ram_c.0, top: LIST_Y, right: ram_c.0 + ram_c.2 - 6, bottom: LIST_Y + 20 };
        text(mask.dc(), ram_l, &mut r, 12, white, dt_r);

        PROCS.with(|p| {
            let p = p.borrow();
            let mut rows: Vec<&ProcRow> = p.iter().collect();
            if by_ram {
                rows.sort_by(|a, b| b.mem.cmp(&a.mem));
            } else {
                rows.sort_by(|a, b| {
                    b.cpu.partial_cmp(&a.cpu).unwrap_or(Ordering::Equal).then(b.mem.cmp(&a.mem))
                });
            }
            if rows.is_empty() {
                let mut r = RECT { left: 0, top: LIST_Y + 24, right: w, bottom: LIST_Y + 24 + ROW_H * 3 };
                text(mask.dc(), "Leyendo procesos...", &mut r, 13, white, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            }
            for (i, row) in rows.iter().take(PROC_ROWS as usize).enumerate() {
                let y = LIST_Y + 24 + i as i32 * ROW_H;
                if i % 2 == 0 {
                    rrect_rgb(px, w, h, 8, y, w - 16, ROW_H - 2, 6.0, txt, 12);
                }
                let name = if row.count > 1 { format!("{} ({})", row.name, row.count) } else { row.name.clone() };
                let mut r = RECT { left: 16, top: y, right: w - 144, bottom: y + ROW_H - 2 };
                text(mask.dc(), &name, &mut r, 12, white, dt | DT_END_ELLIPSIS);
                let cpu = if row.cpu < 0.05 { "0%".to_string() } else { format!("{:.1}%", row.cpu) };
                let mut r = RECT { left: cpu_c.0, top: y, right: cpu_c.0 + cpu_c.2 - 6, bottom: y + ROW_H - 2 };
                text(mask.dc(), &cpu, &mut r, 12, white, dt_r);
                let mut r = RECT { left: ram_c.0, top: y, right: ram_c.0 + ram_c.2 - 6, bottom: y + ROW_H - 2 };
                text(mask.dc(), &fmt_mem(row.mem), &mut r, 12, white, dt_r);
            }
        });
    }

    set_ink(txt);
    apply_mask(px, w, h, &mask);
    set_ink([255, 255, 255]);
    round_glass(px, w, h);
}