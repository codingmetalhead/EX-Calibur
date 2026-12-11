//! Lista de wallpapers + ajustes (velocidad, opacidad, desenfoque al cambiar, carrusel).
//! Se guardan en wallpaper.json y se aplican a mpv en vivo por su IPC (pipe con nombre).
//!
//! mpv reproduce siempre UN solo archivo en bucle. Con varios wallpapers, un hilo
//! propio rota la lista cada `interval` segundos. El cambio se suaviza con un
//! desenfoque (shader GLSL) que sube, carga el nuevo video y baja.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::config;

const PIPE: &str = r"\\.\pipe\excalibur-mpv";
/// Maximo de wallpapers en la lista.
pub const MAX: usize = 11;
/// Desenfoque maximo de la transicion (en pixeles de un video de 1920 de ancho).
const BLUR_MAX: f32 = 48.0;

/// Shader de desenfoque en disco (parametro `blur_amount`, cambia en vivo).
const SHADER: &str = r#"//!PARAM blur_amount
//!DESC desenfoque de transicion
//!TYPE float
//!MINIMUM 0
//!MAXIMUM 200
0.0

//!HOOK MAIN
//!BIND HOOKED
//!DESC desenfoque de transicion
vec4 hook() {
    float r = blur_amount * (HOOKED_size.x / 1920.0);
    if (r < 0.5)
        return HOOKED_texOff(vec2(0.0));
    vec4 acc = vec4(0.0);
    const int N = 32;
    for (int i = 0; i < N; i++) {
        float a = float(i) * 2.399963;
        float d = sqrt((float(i) + 0.5) / float(N));
        vec2 o = vec2(cos(a), sin(a)) * d * r;
        acc += HOOKED_tex(HOOKED_pos + o * HOOKED_pt);
    }
    return acc / float(N);
}
"#;

#[derive(Clone, Copy)]
pub struct Wp {
    pub speed: f32,      // 0.25 ..= 2.0
    pub opacity: f32,    // 0.1 ..= 1.0 (oscurece el video)
    pub transition: f32, // 0.0 ..= 3.0 (segundos del desenfoque al cambiar)
    pub interval: f32,   // 5 ..= 3600 (segundos entre wallpapers del carrusel)
}

struct State {
    wp: Wp,
    list: Vec<PathBuf>, // el primero es el actual
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static SHADER_PATH: OnceLock<Option<String>> = OnceLock::new();
/// Token para cancelar/superar una transicion en curso si llega otro cambio.
static TRANSITION_SEQ: AtomicU64 = AtomicU64::new(0);
/// Sube cada vez que cambia el wallpaper actual (reinicia el reloj del carrusel).
static GEN: AtomicU64 = AtomicU64::new(0);

fn path() -> PathBuf {
    config::dir().join("wallpaper.json")
}

fn load() -> State {
    let mut wp = Wp {
        speed: 1.0,
        opacity: 1.0,
        transition: 0.0,
        interval: 30.0,
    };
    let mut list: Vec<PathBuf> = Vec::new();
    if let Some(v) = std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    {
        if let Some(x) = v.get("speed").and_then(|x| x.as_f64()) {
            wp.speed = (x as f32).clamp(0.25, 2.0);
        }
        if let Some(x) = v.get("opacity").and_then(|x| x.as_f64()) {
            wp.opacity = (x as f32).clamp(0.1, 1.0);
        }
        if let Some(x) = v.get("transition").and_then(|x| x.as_f64()) {
            wp.transition = (x as f32).clamp(0.0, 3.0);
        }
        if let Some(x) = v.get("interval").and_then(|x| x.as_f64()) {
            wp.interval = (x as f32).clamp(5.0, 3600.0);
        }
        if let Some(a) = v.get("list").and_then(|l| l.as_array()) {
            list = a
                .iter()
                .filter_map(|s| s.as_str().map(PathBuf::from))
                .filter(|p| p.exists())
                .collect();
        }
    }
    // el wallpaper actual (config.json) va primero; si es otro, la lista empieza de cero
    if let Some(cur) = config::read() {
        match list.iter().position(|p| *p == cur) {
            Some(i) => {
                let p = list.remove(i);
                list.insert(0, p);
            }
            None => list = vec![cur],
        }
    }
    State { wp, list }
}

fn st() -> MutexGuard<'static, State> {
    STATE
        .get_or_init(|| Mutex::new(load()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub fn get() -> Wp {
    st().wp
}

pub fn list() -> Vec<PathBuf> {
    st().list.clone()
}

/// Guarda en disco (al soltar un control o cambiar la lista).
pub fn save() {
    let (wp, list) = {
        let s = st();
        (s.wp, s.list.clone())
    };
    let _ = std::fs::create_dir_all(config::dir());
    let v = serde_json::json!({
        "speed": (wp.speed as f64 * 100.0).round() / 100.0,
        "opacity": (wp.opacity as f64 * 100.0).round() / 100.0,
        "transition": (wp.transition as f64 * 100.0).round() / 100.0,
        "interval": wp.interval.round() as i64,
        "list": list.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
    });
    let _ = std::fs::write(path(), v.to_string());
}

// ---------- mpv ----------

/// Manda un comando a mpv por el pipe, con `tries` intentos (mpv tarda un
/// instante en recrear la instancia del pipe entre una conexion y otra).
fn send_n(command: serde_json::Value, tries: u32) -> bool {
    let line = serde_json::json!({ "command": command }).to_string() + "\n";
    for i in 0..tries {
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(PIPE) {
            if f.write_all(line.as_bytes()).is_ok() {
                return true;
            }
        }
        if i + 1 < tries {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    false
}

/// Un solo intento (sliders: no debe bloquear la interfaz).
fn send(command: serde_json::Value) -> bool {
    send_n(command, 1)
}

/// Con reintentos (para lo que no puede perderse).
fn send_retry(command: serde_json::Value) -> bool {
    send_n(command, 12)
}

fn apply_speed(v: f32) {
    let v = (v as f64 * 100.0).round() / 100.0;
    send(serde_json::json!(["set_property", "speed", v]));
}

fn brightness_for(opacity: f32) -> i64 {
    -(((1.0 - opacity.clamp(0.0, 1.0) as f64) * 100.0).round() as i64)
}

/// mpv no puede ser translucido dentro del WorkerW: la "opacidad" oscurece el video.
fn apply_opacity(v: f32) {
    send(serde_json::json!(["set_property", "brightness", brightness_for(v)]));
}

fn apply_opacity_retry(v: f32) {
    send_retry(serde_json::json!(["set_property", "brightness", brightness_for(v)]));
}


/// Reemplaza lo que suena por `target`, siempre en bucle y sin playlist.
fn load_target(target: &Path) {
    send_retry(serde_json::json!(["set_property", "loop-playlist", "no"]));
    send_retry(serde_json::json!(["set_property", "loop-file", "inf"]));
    send_retry(serde_json::json!(["loadfile", target.to_string_lossy(), "replace"]));
}

// ---------- desenfoque ----------

/// Escribe el shader una sola vez y devuelve su ruta (con "/" para mpv).
fn shader_path() -> Option<String> {
    SHADER_PATH
        .get_or_init(|| {
            let dir = config::dir();
            let _ = std::fs::create_dir_all(&dir);
            let p = dir.join("blur.glsl");
            std::fs::write(&p, SHADER).ok()?;
            Some(p.to_string_lossy().replace('\\', "/"))
        })
        .clone()
}

fn shader_on(path: &str) {
    send_retry(serde_json::json!(["change-list", "glsl-shaders", "set", path]));
    set_blur(0.0, 3);
}

fn shader_off() {
    send_retry(serde_json::json!(["change-list", "glsl-shaders", "clr", ""]));
}

fn set_blur(v: f32, tries: u32) {
    send_n(
        serde_json::json!(["set_property", "glsl-shader-opts", format!("blur_amount={:.1}", v)]),
        tries,
    );
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Cambio directo, sin efecto.
fn plain_switch(target: PathBuf, seq: u64) {
    load_target(&target);
    apply_opacity_retry(get().opacity);
    // mpv puede reiniciar el ecualizador al abrir el archivo
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        if TRANSITION_SEQ.load(Ordering::SeqCst) == seq {
            apply_opacity_retry(get().opacity);
        }
    });
}

/// Cambia al archivo indicado: el video se desenfoca, se carga el nuevo y se
/// vuelve a enfocar. Dura `transition` segundos (0 = cambio directo).
fn replace_with_transition(target: PathBuf) {
    GEN.fetch_add(1, Ordering::SeqCst);
    let total = get().transition.clamp(0.0, 3.0);
    let seq = TRANSITION_SEQ.fetch_add(1, Ordering::SeqCst) + 1;

    let shader = if total > 0.05 { shader_path() } else { None };
    let Some(shader) = shader else {
        plain_switch(target, seq);
        return;
    };

    std::thread::spawn(move || {
        let superseded = move || TRANSITION_SEQ.load(Ordering::SeqCst) != seq;
        let half = Duration::from_secs_f32(total * 0.5);
        let step = Duration::from_millis(33);

        shader_on(&shader);

        // 1. desenfocar
        let start = Instant::now();
        loop {
            if superseded() {
                return; // la transicion nueva se encarga de todo
            }
            let t = (start.elapsed().as_secs_f32() / half.as_secs_f32()).clamp(0.0, 1.0);
            set_blur(BLUR_MAX * smooth(t), 2);
            if t >= 1.0 {
                break;
            }
            std::thread::sleep(step);
        }
        if superseded() {
            return;
        }

        // 2. cargar el nuevo y dar margen a que muestre el primer frame
        load_target(&target);
        std::thread::sleep(Duration::from_millis(150));

        // 3. enfocar
        let start = Instant::now();
        loop {
            if superseded() {
                return;
            }
            let t = (start.elapsed().as_secs_f32() / half.as_secs_f32()).clamp(0.0, 1.0);
            set_blur(BLUR_MAX * (1.0 - smooth(t)), 2);
            if t >= 1.0 {
                break;
            }
            std::thread::sleep(step);
        }
        if superseded() {
            return;
        }

        // 4. dejar todo limpio: sin desenfoque, sin shader y con la opacidad guardada
        set_blur(0.0, 12);
        shader_off();
        apply_opacity_retry(get().opacity);
        std::thread::sleep(Duration::from_millis(300));
        if !superseded() {
            apply_opacity_retry(get().opacity);
        }
    });
}

pub fn set_speed(v: f32) {
    st().wp.speed = v.clamp(0.25, 2.0);
    apply_speed(get().speed);
}

pub fn set_opacity(v: f32) {
    st().wp.opacity = v.clamp(0.1, 1.0);
    apply_opacity(get().opacity);
}

pub fn set_transition(v: f32) {
    st().wp.transition = v.clamp(0.0, 3.0);
}

#[allow(dead_code)]
pub fn set_interval(v: f32) {
    st().wp.interval = v.clamp(5.0, 3600.0);
}

/// Anade un wallpaper al final de la lista. mpv no se toca: el carrusel lo
/// alcanzara cuando le toque.
pub fn add(p: PathBuf) {
    {
        let mut s = st();
        if s.list.len() >= MAX || s.list.contains(&p) || !p.exists() {
            return;
        }
        s.list.push(p);
    }
    save();
}

pub fn add_path(s: &str) {
    let p = Path::new(s);
    let ok = p
        .extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| ["mp4", "webm", "gif"].iter().any(|k| x.eq_ignore_ascii_case(k)));
    if ok {
        add(p.to_path_buf());
    }
}

/// Quita uno de la lista; siempre queda al menos uno.
pub fn remove(i: usize) {
    let new_first = {
        let mut s = st();
        if s.list.len() <= 1 || i >= s.list.len() {
            return;
        }
        s.list.remove(i);
        if i == 0 {
            config::write(&s.list[0]); // el nuevo actual
            Some(s.list[0].clone())
        } else {
            None
        }
    };
    if let Some(p) = new_first {
        replace_with_transition(p);
    }
    save();
}

/// Pasa el wallpaper `i` a ser el actual.
pub fn make_current(i: usize) {
    let new_first = {
        let mut s = st();
        if i == 0 || i >= s.list.len() {
            return;
        }
        let p = s.list.remove(i);
        s.list.insert(0, p);
        config::write(&s.list[0]);
        s.list[0].clone()
    };
    replace_with_transition(new_first);
    save();
}

/// Carrusel: el actual pasa al final de la lista y suena el siguiente.
fn advance() {
    let new_first = {
        let mut s = st();
        if s.list.len() <= 1 {
            return;
        }
        s.list.rotate_left(1);
        config::write(&s.list[0]);
        s.list[0].clone()
    };
    replace_with_transition(new_first);
    save();
}

fn carousel() {
    let mut seen = GEN.load(Ordering::SeqCst);
    let mut since = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let g = GEN.load(Ordering::SeqCst);
        if g != seen {
            // cambio manual (o del propio carrusel): reinicia el reloj
            seen = g;
            since = Instant::now();
        }
        let (n, interval) = {
            let s = st();
            (s.list.len(), s.wp.interval)
        };
        if n <= 1 {
            since = Instant::now();
            continue;
        }
        if since.elapsed().as_secs_f32() >= interval {
            advance();
            seen = GEN.load(Ordering::SeqCst);
            since = Instant::now();
        }
    }
}

/// Espera a mpv, aplica lo guardado y arranca el carrusel.
pub fn start() {
    std::thread::spawn(|| {
        for _ in 0..50 {
            if std::fs::OpenOptions::new().write(true).open(PIPE).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let wp = get();
        apply_speed(wp.speed);
        apply_opacity(wp.opacity);
        send_retry(serde_json::json!(["set_property", "loop-playlist", "no"]));
        send_retry(serde_json::json!(["set_property", "loop-file", "inf"]));
        carousel();
    });
}