//! Control multimedia de Spotify via SMTC (titulo, artista, portada, progreso)
//! y volumen general de Windows. Se ignora cualquier otra app (navegadores, mpv...).
//! Mantiene un unico proceso persistente de PowerShell con -EncodedCommand.

use std::io::{BufRead, BufReader, BufWriter, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum Cmd {
    Prev,
    PlayPause,
    Next,
}

/// En el orden en que se dibujan los botones.
pub const ALL: [Cmd; 3] = [Cmd::Prev, Cmd::PlayPause, Cmd::Next];

/// Lo que suena ahora en Spotify.
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub active: bool,
    pub paused: bool,
    pub title: String,
    pub artist: String,
    /// Ruta de la portada (archivo temporal), si Spotify la ofrece.
    pub art: Option<String>,
}

struct Cache {
    track: Track,
    updated: Instant,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            track: Track::default(),
            updated: Instant::now() - Duration::from_secs(10),
        }
    }
}

/// `false` = reproduciendo, `true` = pausado.
static PAUSED: AtomicBool = AtomicBool::new(false);
static POLLING: AtomicBool = AtomicBool::new(false);
static POS_MS: AtomicU64 = AtomicU64::new(0);
static DUR_MS: AtomicU64 = AtomicU64::new(0);
/// Volumen general en milesimas (0..=1000); -1 = desconocido.
static VOL_PM: AtomicI32 = AtomicI32::new(-1);
static VOL_TARGET: AtomicI32 = AtomicI32::new(-1);
/// Hasta cuando (ms desde el inicio) se respeta el estado pausa/play que puso el
/// clic, ignorando las consultas que todavia traen el estado anterior.
static PAUSE_HOLD_UNTIL: AtomicU64 = AtomicU64::new(0);
/// Cuanto tarda Spotify/SMTC en reflejar el cambio tras pulsar.
const PAUSE_HOLD_MS: u64 = 3000;
static CLOCK_START: OnceLock<Instant> = OnceLock::new();
static VOL_BUSY: AtomicBool = AtomicBool::new(false);
static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
static TIMELINE_STAMP: OnceLock<Mutex<Instant>> = OnceLock::new();
static VOL_LAST_SET: OnceLock<Mutex<Instant>> = OnceLock::new();
static PS_WORKER: OnceLock<Mutex<Option<PsSession>>> = OnceLock::new();

struct PsSession {
    _child: Child,
    writer: BufWriter<ChildStdin>,
    reader: BufReader<ChildStdout>,
}

fn cache_lock() -> &'static Mutex<Cache> {
    CACHE.get_or_init(|| Mutex::new(Cache::default()))
}

fn timeline_stamp() -> &'static Mutex<Instant> {
    TIMELINE_STAMP.get_or_init(|| Mutex::new(Instant::now()))
}

fn vol_last_set() -> &'static Mutex<Instant> {
    VOL_LAST_SET.get_or_init(|| Mutex::new(Instant::now() - Duration::from_secs(10)))
}

fn ps_worker_lock() -> &'static Mutex<Option<PsSession>> {
    PS_WORKER.get_or_init(|| Mutex::new(None))
}

fn set_timeline(pos_ms: u64, dur_ms: u64) {
    POS_MS.store(pos_ms, Ordering::Relaxed);
    DUR_MS.store(dur_ms, Ordering::Relaxed);
    reset_stamp();
}

fn reset_stamp() {
    if let Ok(mut t) = timeline_stamp().lock() {
        *t = Instant::now();
    }
}

fn now_ms() -> u64 {
    CLOCK_START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn is_paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}

/// Fuerza una consulta en segundo plano sin esperar a que caduque el cache.
pub fn force_refresh() {
    if let Ok(mut g) = cache_lock().lock() {
        g.updated = Instant::now() - Duration::from_secs(10);
    }
    trigger_refresh_if_stale();
}

/// Progreso `(0.0..=1.0)` y texto `mm:ss / mm:ss` de la cancion actual.
pub fn timeline_info(scrubbing: bool) -> (f32, String) {
    let base_pos = POS_MS.load(Ordering::Relaxed);
    let dur = DUR_MS.load(Ordering::Relaxed);
    if dur == 0 {
        return (0.0, String::new());
    }
    let pos = if scrubbing || is_paused() {
        base_pos.min(dur)
    } else {
        let elapsed = timeline_stamp()
            .lock()
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0);
        base_pos.saturating_add(elapsed).min(dur)
    };
    let ratio = (pos as f32 / dur as f32).clamp(0.0, 1.0);
    let fmt = |ms: u64| {
        let sec = ms / 1000;
        format!("{:02}:{:02}", sec / 60, sec % 60)
    };
    (ratio, format!("{} / {}", fmt(pos), fmt(dur)))
}

/// Lectura instantanea y sin bloqueos para el dibujo de la caja.
pub fn track() -> Track {
    trigger_refresh_if_stale();
    let mut t = match cache_lock().try_lock() {
        Ok(g) => g.track.clone(),
        Err(_) => Track::default(),
    };
    if t.active {
        t.paused = is_paused();
    }
    t
}

/// Volumen general de Windows (`0.0..=1.0`), si se conoce.
pub fn volume() -> Option<f32> {
    let v = VOL_PM.load(Ordering::Relaxed);
    (v >= 0).then(|| v as f32 / 1000.0)
}

/// Cambia el volumen general. Se llama muchas veces al arrastrar el slider:
/// un solo hilo va enviando siempre el ultimo valor.
pub fn set_volume(ratio: f32) {
    let pm = (ratio.clamp(0.0, 1.0) * 1000.0).round() as i32;
    VOL_PM.store(pm, Ordering::Relaxed);
    if let Ok(mut t) = vol_last_set().lock() {
        *t = Instant::now();
    }
    VOL_TARGET.store(pm, Ordering::SeqCst);
    if VOL_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| loop {
        let t = VOL_TARGET.swap(-1, Ordering::SeqCst);
        if t < 0 {
            VOL_BUSY.store(false, Ordering::SeqCst);
            // por si llego un valor justo antes de soltar la bandera
            if VOL_TARGET.load(Ordering::SeqCst) >= 0 && !VOL_BUSY.swap(true, Ordering::SeqCst) {
                continue;
            }
            break;
        }
        let _ = send_ps_command(&format!("VOLSET|{t}"));
    });
}

/// Dispara una consulta asincrona si los datos tienen mas de `800 ms`.
pub fn trigger_refresh_if_stale() {
    let stale = {
        let g = cache_lock().lock().unwrap_or_else(|e| e.into_inner());
        g.updated.elapsed() > Duration::from_millis(800)
    };
    if stale && !POLLING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(|| {
            let next = query_windows_media();
            if let Ok(mut g) = cache_lock().lock() {
                *g = Cache {
                    track: next,
                    updated: Instant::now(),
                };
            }
            POLLING.store(false, Ordering::SeqCst);
        });
    }
}

const PS_DAEMON_SCRIPT: &str = r#"
$ErrorActionPreference = "SilentlyContinue"
Add-Type -AssemblyName System.Runtime.WindowsRuntime | Out-Null
$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
  $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]
function Await-WinRT($WinRtTask, $ResultType) {
  $asTask = $asTaskGeneric.MakeGenericMethod($ResultType)
  $netTask = $asTask.Invoke($null, @($WinRtTask))
  $netTask.Wait(-1) | Out-Null
  $netTask.Result
}
[Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime] | Out-Null
[Windows.Storage.Streams.IRandomAccessStreamWithContentType, Windows.Storage.Streams, ContentType = WindowsRuntime] | Out-Null

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
[Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioEndpointVolume {
  int f(); int g(); int h(); int i();
  int SetMasterVolumeLevelScalar(float fLevel, Guid pguidEventContext);
  int j();
  int GetMasterVolumeLevelScalar(out float pfLevel);
  int k(); int l(); int m(); int n();
  int SetMute([MarshalAs(UnmanagedType.Bool)] bool bMute, Guid pguidEventContext);
  int GetMute(out bool pbMute);
}
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice {
  int Activate(ref Guid id, int clsCtx, int activationParams, out IAudioEndpointVolume aev);
}
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator {
  int f();
  int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice endpoint);
}
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumeratorComObject { }
public class ExAudio {
  static IAudioEndpointVolume Vol() {
    var enumerator = new MMDeviceEnumeratorComObject() as IMMDeviceEnumerator;
    IMMDevice dev = null;
    Marshal.ThrowExceptionForHR(enumerator.GetDefaultAudioEndpoint(0, 1, out dev));
    IAudioEndpointVolume epv = null;
    var epvid = typeof(IAudioEndpointVolume).GUID;
    Marshal.ThrowExceptionForHR(dev.Activate(ref epvid, 23, 0, out epv));
    return epv;
  }
  public static float Volume {
    get { float v = -1; Marshal.ThrowExceptionForHR(Vol().GetMasterVolumeLevelScalar(out v)); return v; }
    set { Marshal.ThrowExceptionForHR(Vol().SetMasterVolumeLevelScalar(value, Guid.Empty)); }
  }
}
"@

function Get-Vol {
  try { [int]([ExAudio]::Volume * 1000) } catch { -1 }
}

function Get-SpotifySession($mgr) {
  $sessions = $mgr.GetSessions()
  if (-not $sessions) { return $null }
  foreach ($s in $sessions) {
    if (($s.SourceAppUserModelId).ToLower() -like "*spotify*") { return $s }
  }
  return $null
}

$global:artKey = ""
$global:artPath = ""
$global:artN = 0

function Update-Art($s, $p, $key) {
  if ($key -eq $global:artKey) { return }
  $global:artKey = $key
  $old = $global:artPath
  $global:artPath = ""
  try {
    $ref = $p.Thumbnail
    if ($ref) {
      $st = Await-WinRT ($ref.OpenReadAsync()) ([Windows.Storage.Streams.IRandomAccessStreamWithContentType])
      if ($st) {
        $global:artN++
        $tmp = Join-Path $env:TEMP ("excalibur_art_" + $global:artN + ".tmp")
        $net = [System.IO.WindowsRuntimeStreamExtensions]::AsStreamForRead($st)
        $fs = [System.IO.File]::Create($tmp)
        $net.CopyTo($fs)
        $fs.Close()
        $net.Close()
        $first = [System.IO.File]::ReadAllBytes($tmp)[0]
        $ext = if ($first -eq 0x89) { "png" } else { "jpg" }
        $final = Join-Path $env:TEMP ("excalibur_art_" + $global:artN + "." + $ext)
        Move-Item -Force $tmp $final
        $global:artPath = $final
      }
    }
  } catch { }
  if ($old -and (Test-Path $old)) { Remove-Item -Force $old }
}

while ($true) {
  $line = [Console]::In.ReadLine()
  if ($null -eq $line) { break }
  $parts = $line.Split('|')
  $op = $parts[0]
  try {
    if ($op -eq "VOLSET") {
      try { [ExAudio]::Volume = [single]([int]$parts[1] / 1000.0) } catch { }
      [Console]::Out.WriteLine("OK")
      [Console]::Out.WriteLine("END")
      [Console]::Out.Flush()
      continue
    }
    $mgr = Await-WinRT ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]::RequestAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager])
    $s = Get-SpotifySession $mgr

    if ($op -eq "QUERY") {
      if ($s) {
        $p = Await-WinRT ($s.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties])
        $title = if ($p -and $p.Title) { "$($p.Title)" } else { "Spotify" }
        $artist = if ($p -and $p.Artist) { "$($p.Artist)" } else { "" }
        $title = $title.Replace("`r", " ").Replace("`n", " ")
        $artist = $artist.Replace("|", "/").Replace("`r", " ").Replace("`n", " ")
        $pb = $s.GetPlaybackInfo()
        $status = if ($pb) { "$($pb.PlaybackStatus)" } else { "" }
        if ($p) { Update-Art $s $p "$artist|$title" }
        [Console]::Out.WriteLine("TRACK|$status|$artist|$title")
        [Console]::Out.WriteLine("ART|$($global:artPath)")
        $tl = $s.GetTimelineProperties()
        $posMs = if ($tl) { [int64]($tl.Position.TotalMilliseconds) } else { 0 }
        $durMs = if ($tl) { [int64]($tl.EndTime.TotalMilliseconds) } else { 0 }
        [Console]::Out.WriteLine("TIMELINE|$posMs|$durMs")
      } else {
        [Console]::Out.WriteLine("NONE")
      }
      [Console]::Out.WriteLine("VOL|$(Get-Vol)")
      [Console]::Out.WriteLine("END")
      [Console]::Out.Flush()
    } elseif ($op -eq "CMD") {
      $action = if ($parts.Length -ge 3) { $parts[2] } else { "" }
      $ok = $false
      if ($s -and $action) {
        if ($action -eq "PlayPause") { $ok = Await-WinRT ($s.TryTogglePlayPauseAsync()) ([bool]) }
        elseif ($action -eq "Next") { $ok = Await-WinRT ($s.TrySkipNextAsync()) ([bool]) }
        elseif ($action -eq "Prev") { $ok = Await-WinRT ($s.TrySkipPreviousAsync()) ([bool]) }
      }
      [Console]::Out.WriteLine($(if ($ok) { "OK" } else { "NO" }))
      [Console]::Out.WriteLine("END")
      [Console]::Out.Flush()
    } elseif ($op -eq "SEEK") {
      $ticks = if ($parts.Length -ge 3) { [int64]$parts[2] } else { 0 }
      $ok = $false
      if ($s) {
        $ok = Await-WinRT ($s.TryChangePlaybackPositionAsync([int64]$ticks)) ([bool])
      }
      [Console]::Out.WriteLine($(if ($ok) { "OK" } else { "NO" }))
      [Console]::Out.WriteLine("END")
      [Console]::Out.Flush()
    }
  } catch {
    [Console]::Out.WriteLine("ERR")
    [Console]::Out.WriteLine("END")
    [Console]::Out.Flush()
  }
}
"#;

fn encode_ps_command(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn spawn_ps_session() -> Option<PsSession> {
    #[cfg(not(windows))]
    return None;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let encoded = encode_ps_command(PS_DAEMON_SCRIPT);
        let mut cmd = Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-EncodedCommand",
            &encoded,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000);

        let mut child = cmd.spawn().ok()?;
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        Some(PsSession {
            _child: child,
            writer: BufWriter::new(stdin),
            reader: BufReader::new(stdout),
        })
    }
}

fn send_ps_command(payload: &str) -> Option<Vec<String>> {
    let mut guard = ps_worker_lock().lock().unwrap_or_else(|e| e.into_inner());
    for _attempt in 0..2 {
        if guard.is_none() {
            *guard = spawn_ps_session();
        }
        let Some(sess) = guard.as_mut() else {
            return None;
        };
        let write_ok = sess
            .writer
            .write_all(payload.as_bytes())
            .and_then(|_| sess.writer.write_all(b"\r\n"))
            .and_then(|_| sess.writer.flush())
            .is_ok();
        if !write_ok {
            *guard = None;
            continue;
        }

        let mut lines = Vec::new();
        let mut line = String::new();
        let mut got_end = false;
        loop {
            line.clear();
            match sess.reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    let trimmed = line.trim().to_string();
                    if trimmed == "END" {
                        got_end = true;
                        break;
                    }
                    if !trimmed.is_empty() {
                        lines.push(trimmed);
                    }
                }
                Err(_) => break,
            }
        }
        if got_end {
            return Some(lines);
        }
        *guard = None;
    }
    None
}

/// Consulta SMTC (solo Spotify) reutilizando el proceso de PowerShell abierto.
fn query_windows_media() -> Track {
    let Some(lines) = send_ps_command("QUERY|0") else {
        set_timeline(0, 0);
        return Track::default();
    };

    let mut t = Track::default();
    let mut got_timeline = false;
    for line in lines {
        if let Some(rest) = line.strip_prefix("TRACK|") {
            // TRACK|estado|artista|titulo  (el titulo va al final por si lleva '|')
            let mut it = rest.splitn(3, '|');
            let status = it.next().unwrap_or("");
            t.artist = it.next().unwrap_or("").trim().to_string();
            t.title = it.next().unwrap_or("").trim().to_string();
            t.paused = status != "Playing";
            t.active = true;
        } else if let Some(rest) = line.strip_prefix("ART|") {
            let p = rest.trim();
            if !p.is_empty() {
                t.art = Some(p.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("TIMELINE|") {
            if let Some((p_str, d_str)) = rest.split_once('|') {
                if let (Ok(p), Ok(d)) = (p_str.trim().parse::<u64>(), d_str.trim().parse::<u64>()) {
                    set_timeline(p, d);
                    got_timeline = true;
                }
            }
        } else if let Some(rest) = line.strip_prefix("VOL|") {
            if let Ok(v) = rest.trim().parse::<i32>() {
                let recent = vol_last_set()
                    .lock()
                    .map(|t| t.elapsed() < Duration::from_millis(1500))
                    .unwrap_or(false);
                if v >= 0 && !recent {
                    VOL_PM.store(v, Ordering::Relaxed);
                }
            }
        }
    }
    if t.active {
        let hold = PAUSE_HOLD_UNTIL.load(Ordering::Relaxed);
        if now_ms() >= hold {
            PAUSED.store(t.paused, Ordering::Relaxed);
        } else if t.paused == PAUSED.load(Ordering::Relaxed) {
            // Spotify ya refleja el cambio: se acaba la espera
            PAUSE_HOLD_UNTIL.store(0, Ordering::Relaxed);
        }
        // si no coincide, es un estado viejo: se mantiene el del clic
    }
    if !got_timeline {
        set_timeline(0, 0);
    }
    t
}

/// Envia Prev / PlayPause / Next a Spotify por el mismo proceso PowerShell.
fn send_media_smtc_async(cmd: Cmd) {
    let action = match cmd {
        Cmd::PlayPause => "PlayPause",
        Cmd::Next => "Next",
        Cmd::Prev => "Prev",
    };
    std::thread::spawn(move || {
        let _ = send_ps_command(&format!("CMD|0|{action}"));
        force_refresh();
    });
}

/// Mueve la reproduccion a un porcentaje (`0.0..=1.0`).
pub fn seek_ratio(ratio: f32) {
    let dur_ms = DUR_MS.load(Ordering::Relaxed);
    if dur_ms == 0 {
        return;
    }
    let clamped = ratio.clamp(0.0, 1.0);
    let target_ms = (dur_ms as f64 * clamped as f64) as u64;
    set_timeline(target_ms, dur_ms);
    let target_ticks: i64 = (target_ms as i128 * 10_000) as i64;

    std::thread::spawn(move || {
        let _ = send_ps_command(&format!("SEEK|0|{target_ticks}"));
        force_refresh();
    });
}

pub fn send(cmd: Cmd) {
    if cmd == Cmd::PlayPause {
        // cambio optimista del icono; la consulta siguiente lo confirma
        let prev = PAUSED.load(Ordering::Relaxed);
        PAUSED.store(!prev, Ordering::Relaxed);
        PAUSE_HOLD_UNTIL.store(now_ms() + PAUSE_HOLD_MS, Ordering::Relaxed);
        reset_stamp();
    }
    send_media_smtc_async(cmd);
}