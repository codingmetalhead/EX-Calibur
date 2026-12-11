//! Persistencia: %APPDATA%\EX-Calibur\widgets.json.

use super::*;

// ---------------------------------------------------------------------------
// Persistencia: %APPDATA%\AnimatedWallpaper\widgets.json
// ---------------------------------------------------------------------------

pub(super) fn widgets_path() -> PathBuf {
    config::dir().join("widgets.json")
}

pub(super) struct Saved {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) files: Vec<String>,
    pub(super) dock: Option<Edge>,
    pub(super) order: i32,
    pub(super) size: i32,
    pub(super) kind: Kind,
}

/// Los widgets guardados y las rutas que ocultamos. (Un "bars" de versiones
/// anteriores se ignora: las barras ya van siempre centradas.)
pub(super) fn load() -> (Vec<Saved>, Vec<String>) {
    let Ok(txt) = fs::read_to_string(widgets_path()) else {
        return Default::default();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else {
        return Default::default();
    };
    // "items" es el formato anterior: cada reloj pasa a ser una carpeta vacia
    let Some(list) = v.get("folders").or_else(|| v.get("items")).and_then(|l| l.as_array()) else {
        return Default::default();
    };
    let strings = |a: Option<&serde_json::Value>| -> Vec<String> {
        a.and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
            .unwrap_or_default()
    };
    let folders = list
        .iter()
        .filter_map(|it| {
            let x = it.get("x")?.as_i64()? as i32;
            let y = it.get("y")?.as_i64()? as i32;
            let dock = it.get("dock").and_then(|d| d.as_str()).and_then(Edge::parse);
            let order = it.get("order").and_then(|o| o.as_i64()).unwrap_or(0) as i32;
            let size = it.get("size").and_then(|o| o.as_i64()).unwrap_or(ICON as i64) as i32;
            let kind = it
                .get("kind")
                .and_then(|k| k.as_str())
                .and_then(Kind::parse)
                .unwrap_or(Kind::Folder);
            Some(Saved {
                x,
                y,
                files: strings(it.get("files")),
                dock,
                order,
                size: size.clamp(ICON_MIN, ICON_MAX),
                kind,
            })
        })
        .collect();
    (folders, strings(v.get("hidden")))
}

pub(super) unsafe fn save() {
    let folders = FOLDERS.with(|s| {
        s.borrow()
            .iter()
            .map(|f| {
                let files: Vec<String> = f.entries.iter().map(|e| e.path.clone()).collect();
                (f.icon, files, f.dock, f.order, f.free, f.kind)
            })
            .collect::<Vec<_>>()
    });
    let list: Vec<_> = folders
        .iter()
        .map(|(h, files, dock, order, free, kind)| {
            let mut rc = RECT::default();
            let _ = GetWindowRect(*h, &mut rc);
            let mut v = serde_json::json!({ "x": rc.left, "y": rc.top, "files": files, "size": free, "kind": kind.id() });
            if let Some(e) = dock {
                v["dock"] = serde_json::json!(e.as_str());
                v["order"] = serde_json::json!(order);
            }
            v
        })
        .collect();
    let hidden: Vec<String> = FOLDERS.with(|s| {
        s.borrow()
            .iter()
            .flat_map(|f| f.entries.iter().filter(|e| e.hidden).map(|e| e.path.clone()))
            .collect()
    });
    let _ = fs::create_dir_all(config::dir());
    let v = serde_json::json!({ "folders": list, "hidden": hidden });
    let _ = fs::write(widgets_path(), v.to_string());
}