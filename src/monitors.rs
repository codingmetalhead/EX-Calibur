//! Datos de los widgets de reloj y rendimiento (CPU, RAM, GPU). El dibujo y
//! las ventanas viven en `widgets`.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::sync::OnceLock;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::theme::MonitorsCfg;

/// Porcentajes que publica el hilo de muestreo; -1 = sin dato.
static CPU: AtomicI32 = AtomicI32::new(-1);
static RAM: AtomicI32 = AtomicI32::new(-1);
static GPU: AtomicI32 = AtomicI32::new(-1);
static RAM_USED_MB: AtomicI32 = AtomicI32::new(0);
static RAM_TOTAL_MB: AtomicI32 = AtomicI32::new(0);
static SAMPLING: AtomicBool = AtomicBool::new(false);
/// Ultima vez (ms) que alguien pidio los datos.
static LAST_USE: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// (tiempo ocioso, tiempo total) acumulados de todos los nucleos.
unsafe fn cpu_times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default());
    GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    let v = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    // El tiempo de kernel ya incluye el ocioso.
    Some((v(idle), v(kernel) + v(user)))
}

unsafe fn sample_ram() {
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if GlobalMemoryStatusEx(&mut m).is_ok() {
        RAM.store(m.dwMemoryLoad as i32, Ordering::Relaxed);
        let mb = 1024 * 1024;
        RAM_TOTAL_MB.store((m.ullTotalPhys / mb) as i32, Ordering::Relaxed);
        RAM_USED_MB.store(((m.ullTotalPhys - m.ullAvailPhys) / mb) as i32, Ordering::Relaxed);
    }
}

/// Contador de Windows "GPU Engine" (el mismo origen que usa el Administrador
/// de tareas), valido para cualquier marca de tarjeta.
struct Gpu {
    query: isize,
    counter: isize,
}

impl Gpu {
    unsafe fn new() -> Option<Gpu> {
        let mut query = 0isize;
        if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
            return None;
        }
        let mut counter = 0isize;
        let path = w!("\\GPU Engine(*)\\Utilization Percentage");
        if PdhAddEnglishCounterW(query, path, 0, &mut counter) != 0 {
            PdhCloseQuery(query);
            return None;
        }
        PdhCollectQueryData(query);
        Some(Gpu { query, counter })
    }

    /// Suma el uso de todos los procesos por motor y devuelve el mas ocupado.
    unsafe fn read(&self) -> Option<i32> {
        if PdhCollectQueryData(self.query) != 0 {
            return None;
        }
        let (mut size, mut count) = (0u32, 0u32);
        PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
        if size == 0 {
            return None;
        }
        // u64 para respetar la alineacion de las estructuras.
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let rc = PdhGetFormattedCounterArrayW(
            self.counter,
            PDH_FMT_DOUBLE,
            &mut size,
            &mut count,
            Some(items),
        );
        if rc != 0 {
            return None;
        }
        let mut engines = std::collections::HashMap::<String, f64>::new();
        for it in std::slice::from_raw_parts(items, count as usize) {
            // "pid_123_luid_..._eng_0_engtype_3D": sin el pid queda el motor.
            let name = it.szName.to_string().unwrap_or_default();
            let key = name.find("luid").map_or(name.as_str(), |i| &name[i..]);
            *engines.entry(key.to_string()).or_default() += it.FmtValue.Anonymous.doubleValue;
        }
        let max = engines.values().cloned().fold(0.0, f64::max);
        Some(max.round().clamp(0.0, 100.0) as i32)
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

/// Hilo de muestreo: se apaga solo si el widget deja de pedir datos.
fn start_sampling() {
    if SAMPLING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| unsafe {
        let gpu = Gpu::new();
        let mut last = cpu_times();
        while now_ms().saturating_sub(LAST_USE.load(Ordering::SeqCst)) < 5000 {
            std::thread::sleep(Duration::from_secs(1));
            let now = cpu_times();
            if let (Some((i0, t0)), Some((i1, t1))) = (last, now) {
                let total = t1.saturating_sub(t0);
                if total > 0 {
                    let busy = total.saturating_sub(i1.saturating_sub(i0));
                    CPU.store((busy * 100 / total) as i32, Ordering::Relaxed);
                }
            }
            last = now;
            sample_ram();
            let g = gpu.as_ref().and_then(|g| g.read()).unwrap_or(-1);
            GPU.store(g, Ordering::Relaxed);
        }
        SAMPLING.store(false, Ordering::SeqCst);
    });
}

/// (etiqueta, porcentaje) de CPU, RAM y GPU. Arranca el muestreo si hace falta.
pub fn stats() -> [(String, i32); 3] {
    LAST_USE.store(now_ms(), Ordering::SeqCst);
    if RAM.load(Ordering::Relaxed) < 0 {
        unsafe { sample_ram() };
    }
    start_sampling();
    let gb = |mb: &AtomicI32| mb.load(Ordering::Relaxed) as f32 / 1024.0;
    let ram = format!("RAM  {:.1} / {:.1} GB", gb(&RAM_USED_MB), gb(&RAM_TOTAL_MB));
    [
        ("CPU".to_string(), CPU.load(Ordering::Relaxed)),
        (ram, RAM.load(Ordering::Relaxed)),
        ("GPU".to_string(), GPU.load(Ordering::Relaxed)),
    ]
}

/// Hora y fecha (si esta activada) segun las opciones del reloj.
pub fn clock_text(m: &MonitorsCfg) -> (String, Option<String>) {
    let now = unsafe { GetLocalTime() };
    let hour = if m.clock_24h {
        now.wHour
    } else {
        (now.wHour + 11) % 12 + 1
    };
    let mut time = format!("{:02}:{:02}", hour, now.wMinute);
    if m.clock_seconds {
        time.push_str(&format!(":{:02}", now.wSecond));
    }
    if !m.clock_24h {
        time.push_str(if now.wHour < 12 { " AM" } else { " PM" });
    }
    let date = m.clock_date.then(|| {
        const DAYS: [&str; 7] = [
            "Domingo", "Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado",
        ];
        const MONTHS: [&str; 12] = [
            "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto",
            "septiembre", "octubre", "noviembre", "diciembre",
        ];
        let date = format!(
            "{}, {} de {}",
            DAYS[now.wDayOfWeek as usize % 7],
            now.wDay,
            MONTHS[(now.wMonth.max(1) as usize - 1) % 12]
        );
        date
    });
    (time, date)
}
