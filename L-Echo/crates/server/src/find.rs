//! 搜尋檔案 (find mode): another Lore app asks L-Echo to find a file for something
//! (`lore_shell::findfile`: `{request, app, purpose, exts, port}`). The window opens in find mode;
//! the author describes the file by voice or typing, L-Echo lists 3–5 candidates from L-Shelf
//! (filtered by the accepted extensions, never chosen for him), and each file he chooses is sent
//! back to the asking app (`POST /api/lore/picked`), which decides what to do with it. No file is
//! opened here; when L-Shelf is not running, L-Echo reads the local `lore-catalog` directly
//! (read-only) instead of launching the L-Shelf desktop window. Generic: nothing in this file knows which app asks or why.
//!
//! | method | path | what |
//! |---|---|---|
//! | POST | /api/find | a request from an app → find mode (the window opens) |
//! | GET | /api/find | `{seq, find}`: the open request (the page polls) |
//! | GET | /api/find/search?q= | `{items: [{id, name, folder, date, ext, thumb}]}` (≤ 5) |
//! | GET | /api/find/thumb/{id} | L-Shelf's thumbnail |
//! | POST | /api/find/pick `{id}` | the path from L-Shelf (or local catalog) → the asking app → `{ok, name, message}` |
//! | POST | /api/find/end | find mode ends (the app is told) |

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use lore_catalog::record::{FileRecord, axis};
use lore_shell::findfile::{FindRequest, accepts, send_back};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{DesktopEvent, Shared};

/// Candidates shown at once.
pub const MAX: usize = 5;
/// Asked from L-Shelf before the extension filter.
const ASK: &str = "30";

#[derive(Clone)]
struct LocalEntry {
    id: String,
    name: String,
    name_lc: String,
    ext: String,
    kind: String,
    date: String,
    paths: Vec<String>,
    folders_lc: Vec<String>,
    tags_lc: Vec<String>,
}

#[derive(Default)]
struct LocalCache {
    dir: PathBuf,
    stamp: u64,
    entries: Arc<Vec<LocalEntry>>,
}

#[derive(Default)]
pub struct Finder {
    current: Mutex<(u64, Option<FindRequest>)>,
    /// L-Shelf's address, pinned (tests, the isolated server); else ports.json while the real app runs.
    pinned: Mutex<Option<String>>,
    /// Local lore-catalog folder, pinned for tests; else `lore_catalog::store::default_catalog_dir()` when `shelf` is enabled.
    pinned_catalog: Mutex<Option<PathBuf>>,
    local_cache: Mutex<Option<LocalCache>>,
}

impl Finder {
    pub fn pin_shelf(&self, base: &str) {
        *self.pinned.lock().unwrap() = Some(base.trim_end_matches('/').to_string());
    }

    pub fn pin_catalog(&self, dir: impl Into<PathBuf>) {
        *self.pinned_catalog.lock().unwrap() = Some(dir.into());
        *self.local_cache.lock().unwrap() = None;
    }

    fn current(&self) -> Option<FindRequest> {
        self.current.lock().unwrap().1.clone()
    }
}

fn shelf(s: &Shared) -> Option<String> {
    if let Some(b) = s.find.pinned.lock().unwrap().clone() {
        return Some(b);
    }
    if s.shelf.load(std::sync::atomic::Ordering::Relaxed) { crate::shelfctx::shelf_url() } else { None }
}

fn catalog_dir(s: &Shared) -> Option<PathBuf> {
    if let Some(d) = s.find.pinned_catalog.lock().unwrap().clone() {
        return Some(d);
    }
    if !s.shelf.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    lore_catalog::store::default_catalog_dir().filter(|d| d.join("files").is_dir())
}

fn dir_stamp(dir: &Path) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for sub in ["files", "edits"] {
        let p = dir.join(sub);
        if let Ok(md) = std::fs::metadata(&p) {
            if let Ok(t) = md.modified().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).map_err(std::io::Error::other)) {
                hash ^= t.as_nanos() as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
        }
        if let Ok(rd) = std::fs::read_dir(&p) {
            let count = rd.count() as u64;
            hash ^= count;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    hash
}

fn pick_date(rec: &FileRecord) -> String {
    let best = |ax: &str, latest: bool| {
        let it = rec.times.iter().filter(|t| t.axis == ax).map(|t| t.value.as_str());
        if latest { it.max() } else { it.min() }
    };
    best(axis::DOWNLOADED, false)
        .or_else(|| best(axis::FS_MODIFIED, true))
        .or_else(|| best(axis::FS_CREATED, false))
        .or_else(|| best(axis::DOC_CREATED, false))
        .map(|s| s.chars().take(10).collect())
        .unwrap_or_default()
}

fn load_local_entries(dir: &Path) -> Vec<LocalEntry> {
    let files_dir = dir.join("files");
    let Ok(rd) = std::fs::read_dir(&files_dir) else { return vec![] };
    let edits_dir = dir.join("edits");
    let mut out = Vec::new();
    for ent in rd.flatten() {
        let p = ent.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else { continue };
        let Ok(rec) = serde_json::from_slice::<FileRecord>(&bytes) else { continue };
        if matches!(rec.kind.as_str(), "project" | "package" | "dataset") {
            continue;
        }
        let paths: Vec<String> = rec.seen_at.iter().map(|s| s.path.clone()).collect();
        let name = rec
            .names
            .first()
            .cloned()
            .or_else(|| paths.first().and_then(|x| Path::new(x).file_name().and_then(|n| n.to_str()).map(str::to_string)))
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let ext = Path::new(&name).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let folders_lc: Vec<String> = paths
            .iter()
            .filter_map(|x| Path::new(x).parent().map(|d| d.to_string_lossy().to_lowercase()))
            .collect();
        let mut tags_lc = vec![rec.kind.to_lowercase(), ext.clone()];
        if let Ok(eb) = std::fs::read(edits_dir.join(format!("{}.json", rec.sha256)))
            && let Ok(ev) = serde_json::from_slice::<Value>(&eb)
        {
            for key in ["categories", "tags", "labels"] {
                if let Some(arr) = ev.get(key).and_then(|v| v.as_array()) {
                    for item in arr.iter().filter_map(|v| v.as_str()) {
                        tags_lc.push(item.to_lowercase());
                    }
                }
            }
        }
        let date = pick_date(&rec);
        out.push(LocalEntry {
            id: rec.sha256.clone(),
            name_lc: name.to_lowercase(),
            name,
            ext,
            kind: rec.kind,
            date,
            paths,
            folders_lc,
            tags_lc,
        });
    }
    out
}

fn cached_local_entries(s: &Shared, dir: &Path) -> Arc<Vec<LocalEntry>> {
    let stamp = dir_stamp(dir);
    {
        let g = s.find.local_cache.lock().unwrap();
        if let Some(c) = g.as_ref()
            && c.dir == dir
            && c.stamp == stamp
        {
            return c.entries.clone();
        }
    }
    let entries = Arc::new(load_local_entries(dir));
    *s.find.local_cache.lock().unwrap() = Some(LocalCache { dir: dir.to_path_buf(), stamp, entries: entries.clone() });
    entries
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x3040..=0x30FF)
}

fn query_terms(q: &str, loose: bool) -> Vec<String> {
    let basic: Vec<String> = q.split_whitespace().map(str::to_lowercase).filter(|t| !t.is_empty()).collect();
    if !loose {
        return basic;
    }
    let mut out = Vec::new();
    let mut word = String::new();
    let mut cjk = Vec::new();
    let flush_word = |w: &mut String, out: &mut Vec<String>| {
        if w.chars().count() >= 2 {
            out.push(w.to_lowercase());
        }
        w.clear();
    };
    let flush_cjk = |cjk: &mut Vec<char>, out: &mut Vec<String>| {
        if cjk.len() == 1 {
            out.push(cjk[0].to_string());
        } else {
            for win in cjk.windows(2) {
                out.push(win.iter().collect());
            }
        }
        cjk.clear();
    };
    for c in q.chars() {
        if is_cjk(c) {
            flush_word(&mut word, &mut out);
            cjk.push(c);
        } else if c.is_alphanumeric() {
            flush_cjk(&mut cjk, &mut out);
            word.push(c);
        } else {
            flush_word(&mut word, &mut out);
            flush_cjk(&mut cjk, &mut out);
        }
    }
    flush_word(&mut word, &mut out);
    flush_cjk(&mut cjk, &mut out);
    if out.is_empty() { basic } else { out }
}

fn score_local(e: &LocalEntry, terms: &[String], loose: bool) -> f64 {
    if terms.is_empty() {
        return 0.0;
    }
    let mut total = 0.0;
    let mut hits = 0usize;
    for t in terms {
        let mut s = 0.0;
        if e.name_lc.contains(t.as_str()) {
            s = 3.0;
        } else if e.tags_lc.iter().any(|x| !x.is_empty() && x.contains(t.as_str())) {
            s = 2.0;
        } else if e.folders_lc.iter().any(|f| f.contains(t.as_str())) {
            s = 1.5;
        } else if !e.date.is_empty() && e.date.starts_with(t.as_str()) {
            s = 1.2;
        }
        if s > 0.0 {
            total += s;
            hits += 1;
        } else if !loose {
            return 0.0;
        }
    }
    if hits == 0 { 0.0 } else { total + (hits as f64) * 0.25 }
}

fn local_candidates(s: &Shared, dir: &Path, q: &str, exts: &[String]) -> Vec<Candidate> {
    let entries = cached_local_entries(s, dir);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    for loose in [false, true] {
        let terms = query_terms(q, loose);
        let mut scored: Vec<(f64, &LocalEntry, String)> = entries
            .iter()
            .filter(|e| !matches!(e.kind.as_str(), "project" | "package" | "dataset") && accepts(exts, &e.name))
            .filter_map(|e| {
                let sc = score_local(e, &terms, loose);
                if sc <= 0.0 {
                    return None;
                }
                let path = e.paths.iter().find(|p| Path::new(p).exists())?.clone();
                Some((sc, e, path))
            })
            .collect();
        if scored.is_empty() {
            continue;
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.date.cmp(&a.1.date)).then_with(|| a.1.name.cmp(&b.1.name)));
        return scored
            .into_iter()
            .take(MAX)
            .map(|(_, e, path)| Candidate {
                id: e.id.clone(),
                name: e.name.clone(),
                folder: folder_of(&path, home.as_deref()),
                date: e.date.clone(),
                ext: e.ext.clone(),
                thumb: false,
            })
            .collect();
    }
    vec![]
}

fn local_path_of(s: &Shared, dir: &Path, id: &str) -> Option<String> {
    let entries = cached_local_entries(s, dir);
    entries
        .iter()
        .find(|e| e.id == id)
        .and_then(|e| e.paths.iter().find(|p| Path::new(p).exists()).cloned())
        .or_else(|| {
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return None;
            }
            let bytes = std::fs::read(dir.join("files").join(format!("{id}.json"))).ok()?;
            let rec: FileRecord = serde_json::from_slice(&bytes).ok()?;
            rec.seen_at.into_iter().map(|x| x.path).find(|p| Path::new(p).exists())
        })
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/find", get(find_get).post(find_post))
        .route("/api/find/search", get(search))
        .route("/api/find/thumb/{id}", get(thumb))
        .route("/api/find/pick", post(pick))
        .route("/api/find/end", post(end))
}

fn err(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({ "error": msg }))).into_response()
}

async fn find_post(State(s): State<Shared>, Json(r): Json<FindRequest>) -> Response {
    if r.request.trim().is_empty() || r.purpose.trim().is_empty() {
        return err(StatusCode::BAD_REQUEST, "需要 request 和 purpose");
    }
    let old = {
        let mut c = s.find.current.lock().unwrap();
        c.0 += 1;
        c.1.replace(r)
    };
    if let Some(old) = old {
        tokio::task::spawn_blocking(move || send_back(&old, None, true));
    }
    s.tell(DesktopEvent::Expanded(true));
    let seq = s.find.current.lock().unwrap().0;
    Json(json!({ "ok": true, "seq": seq })).into_response()
}

async fn find_get(State(s): State<Shared>) -> Json<Value> {
    let c = s.find.current.lock().unwrap();
    Json(json!({ "seq": c.0, "find": c.1.as_ref().map(|r| json!({ "request": r.request, "purpose": r.purpose, "exts": r.exts })) }))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    /// The folder it is in (`~/…`).
    pub folder: String,
    /// `YYYY-MM-DD` (downloaded, else modified, else created).
    pub date: String,
    pub ext: String,
    /// A thumbnail may be shown (not for sensitive items).
    pub thumb: bool,
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().timeout(std::time::Duration::from_secs(8)).no_proxy().build().unwrap_or_default()
}

/// L-Shelf's search rows that may be offered: files (no projects, packages or datasets) with an accepted extension.
pub fn rows(v: &Value, exts: &[String]) -> Vec<Candidate> {
    v["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let it = &x["item"];
                    let name = it["name"].as_str()?;
                    if matches!(it["kind"].as_str(), Some("project" | "package" | "dataset")) || !accepts(exts, name) {
                        return None;
                    }
                    let t = &it["times"];
                    let date = ["downloaded", "modified", "created"].iter().find_map(|k| t[*k].as_str()).map(|s| s.chars().take(10).collect()).unwrap_or_default();
                    let ext = std::path::Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                    Some(Candidate { id: it["id"].as_str()?.to_string(), name: name.to_string(), folder: String::new(), date, ext, thumb: !it["sensitive"].as_bool().unwrap_or(false) })
                })
                .take(MAX)
                .collect()
        })
        .unwrap_or_default()
}

/// The first recorded path of an L-Shelf item that still exists.
async fn path_of(base: &str, id: &str) -> Option<String> {
    let v: Value = client().get(format!("{base}/api/files/{}", enc(id))).send().await.ok()?.json().await.ok()?;
    v["paths"].as_array()?.iter().filter_map(|p| p.as_str()).find(|p| std::path::Path::new(p).exists()).map(str::to_string)
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// `path`'s folder, the home folder as `~`; a deep one as `…/<last two>`.
pub fn folder_of(path: &str, home: Option<&std::path::Path>) -> String {
    let dir = std::path::Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let full = match home.and_then(|h| dir.strip_prefix(h).ok()) {
        Some(r) if r.as_os_str().is_empty() => return "~".into(),
        Some(r) => format!("~/{}", r.display()),
        None => dir.display().to_string(),
    };
    // a deep folder: its last two names (the row has one line for it)
    let parts: Vec<&str> = full.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() > 3 { format!("…/{}", parts[parts.len() - 2..].join("/")) } else { full }
}

/// Candidates for `q`: L-Shelf's guided search, then its sentence search when nothing fits.
pub async fn candidates(base: &str, q: &str, exts: &[String]) -> Result<Vec<Candidate>, String> {
    let mut found = vec![];
    for loose in [false, true] {
        let mut req = client().get(format!("{base}/api/search")).query(&[("q", q), ("limit", ASK)]);
        if loose {
            req = req.query(&[("loose", "1")]);
        }
        let v: Value = req.send().await.map_err(|e| format!("L-Shelf：{e}"))?.json().await.unwrap_or(Value::Null);
        found = rows(&v, exts);
        if !found.is_empty() {
            break;
        }
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    for c in &mut found {
        if let Some(p) = path_of(base, &c.id).await {
            c.folder = folder_of(&p, home.as_deref());
        }
    }
    Ok(found)
}

/// The author's files that fit `q`, for any caller: L-Shelf while it runs, else its catalog on this
/// machine (read-only; L-Shelf is not started). Empty when there is neither.
pub async fn lookup(s: &Shared, q: &str, exts: &[String]) -> Vec<Candidate> {
    if let Some(base) = shelf(s) {
        return candidates(&base, q.trim(), exts).await.unwrap_or_default();
    }
    let Some(dir) = catalog_dir(s) else { return vec![] };
    let (s2, q, exts) = (s.clone(), q.trim().to_string(), exts.to_vec());
    tokio::task::spawn_blocking(move || local_candidates(&s2, &dir, &q, &exts)).await.unwrap_or_default()
}

/// Where the file `id` of [`lookup`] is now (`None`: no longer there).
pub async fn located(s: &Shared, id: &str) -> Option<String> {
    if let Some(base) = shelf(s) {
        return path_of(&base, id).await;
    }
    let dir = catalog_dir(s)?;
    let (s2, id) = (s.clone(), id.to_string());
    tokio::task::spawn_blocking(move || local_path_of(&s2, &dir, &id)).await.ok().flatten()
}

#[derive(serde::Deserialize)]
struct SearchQ {
    q: Option<String>,
}

async fn search(State(s): State<Shared>, Query(q): Query<SearchQ>) -> Response {
    let Some(r) = s.find.current() else { return err(StatusCode::GONE, "沒有在找檔案") };
    let q = q.q.unwrap_or_default();
    if q.trim().is_empty() {
        return Json(json!({ "items": [] })).into_response();
    }
    if let Some(base) = shelf(&s) {
        return match candidates(&base, q.trim(), &r.exts).await {
            Ok(items) => Json(json!({ "items": items })).into_response(),
            Err(e) => err(StatusCode::BAD_GATEWAY, &e),
        };
    }
    let Some(dir) = catalog_dir(&s) else {
        return err(StatusCode::SERVICE_UNAVAILABLE, "找不到本機檔案目錄（請先用 L-Shelf 掃描資料夾）");
    };
    let q = q.trim().to_string();
    let exts = r.exts.clone();
    let s2 = s.clone();
    match tokio::task::spawn_blocking(move || local_candidates(&s2, &dir, &q, &exts)).await {
        Ok(items) => Json(json!({ "items": items })).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

async fn thumb(State(s): State<Shared>, UrlPath(id): UrlPath<String>) -> Response {
    let Some(base) = shelf(&s) else { return StatusCode::NOT_FOUND.into_response() };
    match client().get(format!("{base}/api/thumb/{}", enc(&id))).query(&[("s", "160")]).send().await {
        Ok(r) if r.status().is_success() => {
            let ct = r.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("image/png").to_string();
            match r.bytes().await {
                Ok(b) => ([(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "max-age=600".to_string())], b).into_response(),
                Err(_) => StatusCode::BAD_GATEWAY.into_response(),
            }
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn pick(State(s): State<Shared>, Json(b): Json<Value>) -> Response {
    let Some(r) = s.find.current() else { return err(StatusCode::GONE, "沒有在找檔案") };
    let Some(id) = b["id"].as_str() else { return err(StatusCode::BAD_REQUEST, "需要 id") };
    let path = if let Some(base) = shelf(&s) {
        path_of(&base, id).await
    } else {
        let Some(dir) = catalog_dir(&s) else {
            return err(StatusCode::SERVICE_UNAVAILABLE, "找不到本機檔案目錄（請先用 L-Shelf 掃描資料夾）");
        };
        let s2 = s.clone();
        let id_s = id.to_string();
        tokio::task::spawn_blocking(move || local_path_of(&s2, &dir, &id_s)).await.ok().flatten()
    };
    let Some(path) = path else { return err(StatusCode::GONE, "這個檔案已經不在原處") };
    let name = std::path::Path::new(&path).file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    if !r.accepts(&name) {
        return err(StatusCode::UNPROCESSABLE_ENTITY, "這種檔案不能用");
    }
    match tokio::task::spawn_blocking(move || send_back(&r, Some(&path), false)).await {
        Ok(Ok(message)) => Json(json!({ "ok": true, "name": name, "message": message })).into_response(),
        Ok(Err(e)) => err(StatusCode::UNPROCESSABLE_ENTITY, &e),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

async fn end(State(s): State<Shared>) -> Json<Value> {
    let old = s.find.current.lock().unwrap().1.take();
    if let Some(r) = old {
        let _ = tokio::task::spawn_blocking(move || send_back(&r, None, true)).await;
    }
    Json(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_filter_kinds_and_extensions() {
        let v = json!({ "items": [
            { "item": { "id": "a", "name": "run-1.CSV", "kind": "table", "times": { "modified": "2026-11-01T10:00:00+08:00" } } },
            { "item": { "id": "b", "name": "photo.png", "kind": "image", "times": {} } },
            { "item": { "id": "c", "name": "repo", "kind": "project", "times": {} } },
            { "item": { "id": "d", "name": "id-card.pdf", "kind": "pdf", "sensitive": true, "times": { "downloaded": "2026-10-02T00:00:00Z", "modified": "2026-11-02" } } },
        ] });
        let exts = vec!["csv".to_string(), "pdf".into()];
        let r = rows(&v, &exts);
        assert_eq!(r.iter().map(|c| (c.id.as_str(), c.date.as_str(), c.ext.as_str(), c.thumb)).collect::<Vec<_>>(), vec![("a", "2026-11-01", "csv", true), ("d", "2026-10-02", "pdf", false)]);
        assert_eq!(rows(&v, &[]).len(), 3, "any extension; never a project");
        let many = json!({ "items": (0..9).map(|i| json!({ "item": { "id": format!("f{i}"), "name": format!("r{i}.md"), "kind": "text", "times": {} } })).collect::<Vec<_>>() });
        assert_eq!(rows(&many, &["md".into()]).len(), MAX);
    }

    #[test]
    fn folders_are_shown_from_home() {
        let h = std::path::Path::new("/home/ellrin");
        assert_eq!(folder_of("/home/ellrin/Documents/exp/run.csv", Some(h)), "~/Documents/exp");
        assert_eq!(folder_of("/home/ellrin/run.csv", Some(h)), "~");
        assert_eq!(folder_of("/data/run.csv", Some(h)), "/data");
        assert_eq!(folder_of("/home/ellrin/Documents/lab/2026/exp/run.csv", Some(h)), "…/2026/exp");
    }

    #[test]
    fn local_catalog_fallback_searches_and_picks_without_launching_shelf() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("exp");
        let cat = tmp.path().join("catalog");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(cat.join("files")).unwrap();
        std::fs::create_dir_all(cat.join("edits")).unwrap();

        let csv_path = data.join("ablation-results.csv");
        let png_path = data.join("ablation-plot.png");
        let missing_path = data.join("gone-ablation.csv");
        std::fs::write(&csv_path, "k,score\n1,0.91\n").unwrap();
        std::fs::write(&png_path, "png").unwrap();

        let write_rec = |id: &str, name: &str, kind: &str, path: &Path| {
            let rec = json!({
                "sha256": id,
                "size": 12,
                "kind": kind,
                "names": [name],
                "seen_at": [{ "path": path.to_string_lossy(), "first_seen": "2026-11-01T00:00:00Z", "last_seen": "2026-11-02T00:00:00Z" }],
                "times": [{ "axis": "fs_modified", "value": "2026-11-02T10:00:00Z", "source": "fs" }]
            });
            std::fs::write(cat.join("files").join(format!("{id}.json")), rec.to_string()).unwrap();
        };
        write_rec("aaaa1111", "ablation-results.csv", "table", &csv_path);
        write_rec("bbbb2222", "ablation-plot.png", "image", &png_path);
        write_rec("cccc3333", "gone-ablation.csv", "table", &missing_path);
        std::fs::write(cat.join("edits/aaaa1111.json"), json!({ "id": "aaaa1111", "categories": ["u:實驗紀錄"] }).to_string()).unwrap();

        let home_dir = tmp.path().join("lore");
        let ex = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreEcho");
        fn copy_all(a: &Path, b: &Path) {
            std::fs::create_dir_all(b).unwrap();
            for e in std::fs::read_dir(a).unwrap().flatten() {
                if e.path().is_dir() { copy_all(&e.path(), &b.join(e.file_name())) } else { std::fs::copy(e.path(), b.join(e.file_name())).unwrap(); }
            }
        }
        copy_all(&ex, &home_dir.join("private-example/LoreEcho"));
        std::fs::create_dir_all(home_dir.join("private")).unwrap();

        let s = crate::AppState::new(lore_home::Home::at(&home_dir), home_dir.join("web"), crate::llm::Llm::none(), None);
        s.find.pin_catalog(&cat);

        // Bilingual query (Chinese tag + English filename) finds only existing accepted-ext file
        let exts = vec!["csv".to_string(), "md".to_string()];
        let found = local_candidates(&s, &cat, "實驗紀錄 ablation", &exts);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "aaaa1111");
        assert_eq!(found[0].name, "ablation-results.csv");
        assert_eq!(found[0].date, "2026-11-02");
        assert!(!found[0].thumb);

        // Spoken loose sentence matches too
        let loose = local_candidates(&s, &cat, "幫我找剛才那個實驗紀錄檔", &exts);
        assert_eq!(loose.len(), 1);
        assert_eq!(loose[0].id, "aaaa1111");

        // Path resolution returns existing file and skips deleted one
        assert_eq!(local_path_of(&s, &cat, "aaaa1111").as_deref(), Some(csv_path.to_string_lossy().as_ref()));
        assert_eq!(local_path_of(&s, &cat, "cccc3333"), None);
    }
}
