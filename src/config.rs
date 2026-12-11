//! Configuracion y log en %APPDATA%\AnimatedWallpaper (compatible con la v1 en Python).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn dir() -> PathBuf {
    let base = PathBuf::from(std::env::var("APPDATA").unwrap_or_default());
    let new = base.join("EX-Calibur");
    let old = base.join("AnimatedWallpaper");
    if !new.exists() && old.exists() {
        let _ = fs::rename(&old, &new);
    }
    new
}

fn config_path() -> PathBuf {
    dir().join("config.json")
}

pub fn log(msg: &str) {
    let d = dir();
    let _ = fs::create_dir_all(&d);
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(d.join("log.txt"))
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

pub fn read() -> Option<PathBuf> {
    let txt = fs::read_to_string(config_path()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&txt).ok()?;
    v.get("video")?.as_str().map(PathBuf::from)
}

pub fn write(video: &Path) {
    let d = dir();
    let _ = fs::create_dir_all(&d);
    let json = serde_json::json!({ "video": video.to_string_lossy() });
    let _ = fs::write(config_path(), json.to_string());
}

pub fn remove() {
    let _ = fs::remove_file(config_path());
}
