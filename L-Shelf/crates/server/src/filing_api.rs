//! Filing HTTP API (`/api/filing/*`) for L-Shelf's in-app filing confirmation drawer.

use crate::Shared;
use crate::filing::{self, Row, Settings};
use crate::filing_ai::{self, Guesses};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};

fn err(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({ "error": msg }))).into_response()
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
}

/// Loads `<catalog>/filing.json`, falling back to `Settings::default_for($HOME)` (or empty
/// defaults when `HOME` is unset) without failing.
fn load_or_default_settings(catalog_dir: &Path) -> Settings {
    Settings::load(catalog_dir).unwrap_or_else(|| {
        std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .map(|h| Settings::default_for(&h))
            .unwrap_or_default()
    })
}

fn match_source_idx(path: &Path, sources: &[PathBuf]) -> Option<usize> {
    sources
        .iter()
        .enumerate()
        .filter(|(_, src)| !src.as_os_str().is_empty() && path.starts_with(src))
        .max_by_key(|(_, src)| src.components().count())
        .map(|(i, _)| i)
}

fn row_bucket(r: &Row) -> &'static str {
    if filing::certain(r) {
        "certain"
    } else if r.flags.iter().any(|f| f == "by-model") && r.target.as_deref().is_some_and(|t| !t.is_empty() && !t.contains(filing::OPEN)) {
        "model"
    } else {
        "open"
    }
}

/// Computes the live filing plan from the current index and settings, applying saved model
/// guesses (excluding unreviewed personal-only stubs) and personal flags.
fn compute_plan(s: &Shared, settings: &Settings, now: &str) -> (std::sync::Arc<crate::index::Index>, filing::Plan, Guesses) {
    let idx = s.index();
    let mut entries = idx.entries.clone();
    for e in &mut entries {
        e.paths.retain(|p| std::fs::symlink_metadata(p).is_ok());
    }
    let mut plan = filing::plan(&entries, settings, now);
    let guesses = Guesses::load(&s.catalog);
    // Filter out unreviewed stub guesses (e.g. stamped with `personal: true` before classification)
    // while keeping reviewed local answers so `filing_ai::apply` can update reasons / infer courses.
    let placed_guesses = Guesses {
        version: guesses.version,
        guesses: guesses
            .guesses
            .iter()
            .filter(|(_, g)| !g.target.is_empty() || g.reviewed_local)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    };
    filing_ai::apply(&mut plan, &placed_guesses, &settings.topics);
    for r in &mut plan.rows {
        let is_personal_policy = settings.is_personal(Path::new(&r.from)) || (!r.id.is_empty() && guesses.guesses.get(&r.id).is_some_and(|g| g.personal));
        if is_personal_policy && !r.flags.iter().any(|f| f == "personal") {
            r.flags.push("personal".into());
        }
    }
    (idx, plan, guesses)
}

/// Builds the full JSON response returned by `/api/filing/plan` and after mutating actions.
fn build_plan_response(s: &Shared) -> Value {
    let settings = load_or_default_settings(&s.catalog);
    let now = now_rfc3339();
    let (idx, plan, _guesses) = compute_plan(s, &settings, &now);
    let _ = filing::save_plan(&s.catalog, &plan);

    let mut stats: Vec<[usize; 5]> = vec![[0; 5]; settings.sources.len()];
    let mut rows_json = Vec::with_capacity(plan.rows.len());

    for r in &plan.rows {
        let bucket = row_bucket(r);
        let from_path = Path::new(&r.from);
        let src_idx = match_source_idx(from_path, &settings.sources);
        let (source, rel) = match src_idx {
            Some(i) => {
                let st = &mut stats[i];
                st[0] += 1;
                match bucket {
                    "certain" => st[1] += 1,
                    "model" => st[2] += 1,
                    _ => st[3] += 1,
                }
                st[4] += r.files;
                let src = &settings.sources[i];
                let rel = from_path.strip_prefix(src).map(|p| p.display().to_string()).unwrap_or_else(|_| r.from.clone());
                (src.display().to_string(), rel)
            }
            None => (String::new(), r.from.clone()),
        };

        let entry = if r.id.is_empty() { None } else { idx.get(&r.id) };
        let labels = entry.map(|e| e.item.labels.clone()).unwrap_or_default();
        let personal = r.flags.iter().any(|f| f == "personal" || f == "sensitive") || entry.is_some_and(|e| e.item.sensitive);
        let need_topic_leaf = r.target.as_deref().and_then(|t| t.strip_prefix("Research/?/"));

        rows_json.push(json!({
            "from": r.from,
            "kind": r.kind,
            "files": r.files,
            "id": r.id,
            "target": r.target,
            "need_topic_leaf": need_topic_leaf,
            "rename": r.rename,
            "reason": r.reason,
            "flags": r.flags,
            "bucket": bucket,
            "labels": labels,
            "personal": personal,
            "source": source,
            "rel": rel,
        }));
    }

    let sources: Vec<Value> = settings
        .sources
        .iter()
        .zip(stats)
        .map(|(src, st)| {
            let label = src
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| src.display().to_string());
            json!({
                "path": src.display().to_string(),
                "label": label,
                "total": st[0],
                "certain": st[1],
                "model": st[2],
                "open": st[3],
                "files": st[4],
            })
        })
        .collect();

    let mut targets: Vec<&str> = Vec::with_capacity(filing_ai::TARGETS.len() + 2);
    for &t in filing_ai::TARGETS.iter().chain(["Projects", "Personal"].iter()) {
        if !targets.contains(&t) {
            targets.push(t);
        }
    }

    let mut topics = filing_ai::topics(&plan);
    for t in settings.topics.values() {
        let clean = filing::sanitize_folder_segment(t);
        if !clean.is_empty() && clean != filing::OPEN {
            topics.push(clean);
        }
    }
    topics.sort();
    topics.dedup();

    let courses = filing_ai::courses(&plan);

    json!({
        "made": plan.made,
        "root": plan.root,
        "last_auto": filing::last_auto_run(&s.catalog),
        "can_undo": filing::has_undo(&s.catalog),
        "settings": settings,
        "sources": sources,
        "targets": targets,
        "topics": topics,
        "courses": courses,
        "rows": rows_json,
    })
}

pub fn router(shared: Shared) -> Router {
    Router::new()
        .route("/api/filing/plan", get(get_plan))
        .route("/api/filing/refresh", post(refresh_plan))
        .route("/api/filing/move", post(move_rows))
        .route("/api/filing/trash", post(trash_rows))
        .route("/api/filing/undo", post(undo_last))
        .route("/api/filing/policy", put(update_policy))
        .with_state(shared)
}

async fn get_plan(State(s): State<Shared>) -> Response {
    match tokio::task::spawn_blocking(move || build_plan_response(&s)).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

async fn refresh_plan(State(s): State<Shared>) -> Response {
    match tokio::task::spawn_blocking(move || {
        s.invalidate();
        build_plan_response(&s)
    })
    .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct MoveReq {
    rows: Vec<MoveRowReq>,
}

#[derive(Debug, Deserialize)]
struct MoveRowReq {
    from: String,
    target: String,
    #[serde(default)]
    rename: Option<String>,
}

fn validate_target(raw: &str) -> Result<String, &'static str> {
    if raw.contains('\0') || raw.contains('\\') {
        return Err("目標路徑包含不合法字元");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("目標路徑不可為空");
    }
    if trimmed.starts_with('/') {
        return Err("目標路徑必須是相對路徑");
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err("目標路徑必須是相對路徑");
    }
    let mut parts: Vec<&str> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str().ok_or("目標路徑包含不合法字元")?;
                if s.is_empty() || s == "." || s == ".." {
                    return Err("目標路徑不可包含相對跳層");
                }
                if s.contains('?') {
                    return Err("目標路徑尚未指定研究主題（不可包含 ?）");
                }
                if s.chars().any(char::is_whitespace) {
                    return Err("資料夾名稱不可包含空白，請改用底線 _ 或連字號 -");
                }
                parts.push(s);
            }
            Component::ParentDir => return Err("目標路徑不可包含 .."),
            Component::RootDir | Component::Prefix(_) => return Err("目標路徑必須是相對路徑"),
            Component::CurDir => return Err("目標路徑不可包含 ."),
        }
    }
    if parts.is_empty() {
        return Err("目標路徑不可為空");
    }
    Ok(parts.join("/"))
}

fn validate_rename(rename: Option<&str>, is_folder: bool) -> Result<Option<String>, &'static str> {
    let Some(raw) = rename else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Ok(None);
    }
    if raw.trim().is_empty() {
        return Err("新名稱不可只含空白");
    }
    if raw.contains('/') || raw.contains('\\') || raw.contains('\0') || raw == "." || raw == ".." || raw.contains("..") {
        return Err("新名稱必須是單一檔名，不可包含路徑分隔或 ..");
    }
    if is_folder && raw.chars().any(char::is_whitespace) {
        return Err("資料夾名稱不可包含空白，請改用底線 _ 或連字號 -");
    }
    let mut comps = Path::new(raw).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(Some(raw.to_string())),
        _ => Err("新名稱必須是單一檔名"),
    }
}

fn validate_from(from: &str, settings: &Settings, unit_roots: &[PathBuf]) -> Result<(), &'static str> {
    if from.trim().is_empty() {
        return Err("來源路徑不可為空");
    }
    if from.contains('\0') {
        return Err("來源路徑包含不合法字元");
    }
    let path = Path::new(from);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("來源路徑不可包含 ..");
    }
    let Some(src_idx) = match_source_idx(path, &settings.sources) else {
        return Err("來源路徑不在允許的來源資料夾內");
    };
    if path == settings.sources[src_idx].as_path() {
        return Err("不可直接搬移來源根資料夾");
    }
    if !settings.root.as_os_str().is_empty() && (path.starts_with(&settings.root) || settings.root.starts_with(path)) {
        return Err("來源路徑與歸位根資料夾重疊，不可搬移");
    }
    if settings.is_kept(path) || settings.keep.iter().any(|k| !k.as_os_str().is_empty() && k.starts_with(path)) {
        return Err("來源路徑包含或位於保留（keep）資料夾內，不可搬移");
    }
    if settings.bundle.iter().any(|b| !b.as_os_str().is_empty() && path != b.as_path() && path.starts_with(b)) {
        return Err("不可拆開整包（bundle）資料夾內的個別檔案或子資料夾");
    }
    if settings.bundle.iter().any(|b| !b.as_os_str().is_empty() && b.as_path() != path && b.starts_with(path)) {
        return Err("來源資料夾內含整包（bundle）資料夾，請分別處理");
    }
    if unit_roots.iter().any(|u| path != u.as_path() && path.starts_with(u)) {
        return Err("不可拆開專案／資料集／套件內的個別檔案");
    }
    Ok(())
}

async fn move_rows(State(s): State<Shared>, Json(req): Json<MoveReq>) -> Response {
    if req.rows.is_empty() {
        return err(StatusCode::BAD_REQUEST, "沒有要搬移的項目");
    }
    let r = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        let settings = load_or_default_settings(&s.catalog);
        if settings.root.as_os_str().is_empty() {
            return Err((StatusCode::BAD_REQUEST, "尚未設定歸位根資料夾".into()));
        }

        let now = now_rfc3339();
        let (idx, current_plan, _) = compute_plan(&s, &settings, &now);
        let unit_roots: Vec<PathBuf> = idx
            .entries
            .iter()
            .filter(|e| matches!(e.item.kind.as_str(), "project" | "dataset" | "package"))
            .flat_map(|e| e.paths.iter().map(PathBuf::from))
            .collect();

        // Validate every requested row up-front before touching the filesystem.
        let mut validated = Vec::with_capacity(req.rows.len());
        for item in &req.rows {
            let target = validate_target(&item.target).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
            let is_folder = Path::new(&item.from).is_dir() || settings.is_bundle(Path::new(&item.from));
            let rename = validate_rename(item.rename.as_deref(), is_folder).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
            validate_from(&item.from, &settings, &unit_roots).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
            validated.push((item.from.clone(), target, rename));
        }

        let mut rows_to_apply = Vec::with_capacity(validated.len());

        for (from, target, rename) in validated {
            let from_path = Path::new(&from);
            let mut row = current_plan
                .rows
                .iter()
                .find(|r| Path::new(&r.from) == from_path)
                .cloned()
                .unwrap_or_else(|| {
                    let kind = if from_path.is_dir() {
                        if settings.is_bundle(from_path) { "bundle" } else { "folder" }
                    } else {
                        "file"
                    };
                    Row {
                        from: from.clone(),
                        kind: kind.into(),
                        files: 1,
                        ..Row::default()
                    }
                });
            row.target = Some(target);
            row.rename = rename;
            rows_to_apply.push(row);
        }

        let (batch, skipped) = filing::apply(&rows_to_apply, &settings.root, &s.catalog.join(filing::JOURNAL), &now);
        if !batch.moves.is_empty() {
            filing::record_moves_in_catalog(&s.catalog, &batch.moves, &now);
        }
        s.invalidate();
        let plan = build_plan_response(&s);
        Ok(json!({
            "moved": batch.moves,
            "skipped": skipped,
            "plan": plan,
        }))
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct TrashReq {
    rows: Vec<TrashRowReq>,
}

#[derive(Debug, Deserialize)]
struct TrashRowReq {
    from: String,
}

fn trash_dir() -> Result<PathBuf, &'static str> {
    if let Some(custom) = std::env::var_os("LORESHELF_TRASH_DIR").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(custom));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".Trash")).ok_or("找不到垃圾桶路徑")
}

async fn trash_rows(State(s): State<Shared>, Json(req): Json<TrashReq>) -> Response {
    if req.rows.is_empty() {
        return err(StatusCode::BAD_REQUEST, "沒有要刪除的項目");
    }
    let r = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        let settings = load_or_default_settings(&s.catalog);
        let tdir = trash_dir().map_err(|m| (StatusCode::INTERNAL_SERVER_ERROR, m.into()))?;
        let now = now_rfc3339();
        let (idx, _, _) = compute_plan(&s, &settings, &now);
        let unit_roots: Vec<PathBuf> = idx
            .entries
            .iter()
            .filter(|e| matches!(e.item.kind.as_str(), "project" | "dataset" | "package"))
            .flat_map(|e| e.paths.iter().map(PathBuf::from))
            .collect();

        let mut rows_to_trash = Vec::with_capacity(req.rows.len());
        for item in &req.rows {
            validate_from(&item.from, &settings, &unit_roots).map_err(|m| (StatusCode::BAD_REQUEST, m.into()))?;
            let p = Path::new(&item.from);
            if settings.is_bundle(p) {
                return Err((StatusCode::BAD_REQUEST, "整包保密（bundle）資料夾不可由此直接刪除，請先於策略解除".into()));
            }
            rows_to_trash.push(Row { from: item.from.clone(), ..Row::default() });
        }

        let (batch, skipped) = filing::trash(&rows_to_trash, &tdir, &s.catalog.join(filing::JOURNAL), &now);
        s.invalidate();
        let plan = build_plan_response(&s);
        Ok(json!({
            "trashed": batch.moves,
            "skipped": skipped,
            "plan": plan,
        }))
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

async fn undo_last(State(s): State<Shared>) -> Response {
    let r = tokio::task::spawn_blocking(move || match filing::undo_batch(&s.catalog.join(filing::JOURNAL)) {
        Ok((restored, left)) => {
            if !restored.is_empty() {
                filing::record_moves_in_catalog(&s.catalog, &restored, &now_rfc3339());
            }
            s.invalidate();
            let plan = build_plan_response(&s);
            Ok(json!({
                "restored": restored.len(),
                "left": left,
                "plan": plan,
            }))
        }
        Err(msg) => Err((StatusCode::BAD_REQUEST, msg)),
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct PolicyReq {
    kind: String,
    #[serde(default)]
    path: String,
    enabled: bool,
}

async fn update_policy(State(s): State<Shared>, Json(req): Json<PolicyReq>) -> Response {
    if !matches!(req.kind.as_str(), "keep" | "bundle" | "personal" | "auto_move") {
        return err(StatusCode::BAD_REQUEST, "未知的規則種類，請使用 keep、bundle、personal 或 auto_move");
    }
    if req.kind != "auto_move" && (req.path.trim().is_empty() || req.path.contains('\0')) {
        return err(StatusCode::BAD_REQUEST, "路徑不可為空或包含不合法字元");
    }

    let r = tokio::task::spawn_blocking(move || -> Result<Value, (StatusCode, String)> {
        let mut settings = load_or_default_settings(&s.catalog);
        if req.kind == "auto_move" {
            settings.auto_move = req.enabled;
            settings.save(&s.catalog).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("無法儲存設定：{e}")))?;
            s.invalidate();
            let plan = build_plan_response(&s);
            return Ok(json!({
                "ok": true,
                "plan": plan,
            }));
        }
        let target_path = PathBuf::from(req.path.trim());
        if req.enabled {
            if settings.sources.iter().any(|sr| sr == &target_path) {
                return Err((StatusCode::BAD_REQUEST, "不可對整個來源根資料夾套用此策略".into()));
            }
            if !settings.root.as_os_str().is_empty() && (target_path == settings.root || settings.root.starts_with(&target_path)) {
                return Err((StatusCode::BAD_REQUEST, "不可對歸位根資料夾或其上層套用此策略".into()));
            }
        }
        let list = match req.kind.as_str() {
            "keep" => &mut settings.keep,
            "bundle" => &mut settings.bundle,
            "personal" => &mut settings.personal,
            _ => unreachable!(),
        };

        if req.enabled {
            if !list.iter().any(|p| p == &target_path) {
                list.push(target_path.clone());
            }
            list.sort();
            list.dedup();
        } else {
            list.retain(|p| p != &target_path);
        }

        settings.save(&s.catalog).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("無法儲存設定：{e}")))?;

        if req.kind == "personal" && req.enabled {
            let idx = s.index();
            let mut guesses = Guesses::load(&s.catalog);
            let personal_tags = [lore_catalog::category::PERSONAL_TAG.to_string()];
            let mut any_matched = false;

            for entry in &idx.entries {
                let matched_paths: Vec<&str> = entry.paths.iter().filter(|p| Path::new(p).starts_with(&target_path)).map(String::as_str).collect();
                if matched_paths.is_empty() {
                    continue;
                }
                any_matched = true;
                let guess = guesses.guesses.entry(entry.item.id.clone()).or_default();
                guess.personal = true;

                let is_unit = matches!(entry.item.kind.as_str(), "project" | "dataset" | "package");
                let is_secret = entry.item.categories.iter().any(|c| c == "secret") || lore_catalog::category::secret_name(&entry.item.kind, &entry.item.name);
                if settings.sync_finder_tags && !is_unit && !is_secret {
                    for p in matched_paths {
                        let pb = Path::new(p);
                        if filing_ai::is_sync_eligible_path(pb, &settings) {
                            let _ = lore_catalog::tags::sync_finder_tags(pb, &personal_tags);
                        }
                    }
                }
            }

            if any_matched {
                guesses.save(&s.catalog).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("無法儲存分類資料：{e}")))?;
            }
        }

        s.invalidate();
        let plan = build_plan_response(&s);
        Ok(json!({
            "ok": true,
            "plan": plan,
        }))
    })
    .await;

    match r {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err((code, msg))) => err(code, &msg),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use std::sync::Arc;
    use tower::ServiceExt;

    struct NoopRunner;

    impl crate::Runner for NoopRunner {
        fn run(&self, _program: &str, _args: &[String]) -> Result<(), String> {
            Ok(())
        }

        fn run_wait(&self, _program: &str, _args: &[String], _t: std::time::Duration) -> Result<(), String> {
            Ok(())
        }
    }

    fn write_file(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    struct FilingFx {
        _tmp: tempfile::TempDir,
        base: PathBuf,
        downloads: PathBuf,
        root: PathBuf,
        catalog: PathBuf,
        app: Router,
    }

    impl FilingFx {
        fn new(files: &[(&str, &[u8])], extra_keep: &[&str]) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let base = tmp.path().canonicalize().unwrap();
            let downloads = base.join("Downloads");
            let root = base.join("Documents/Shelf");
            let catalog = base.join("catalog");
            let cache = base.join("cache");
            let web = base.join("web");
            std::fs::create_dir_all(&downloads).unwrap();
            std::fs::create_dir_all(&web).unwrap();

            for (rel, content) in files {
                write_file(&downloads.join(rel), content);
            }

            let cfg = lore_catalog::ScanConfig {
                roots: vec![downloads.clone()],
                catalog_dir: catalog.clone(),
                cache_dir: cache.clone(),
                guard: lore_catalog::Guard { cloud: vec![], forbidden: vec![] },
            };
            lore_catalog::scan(&cfg).unwrap();

            let settings = Settings {
                root: root.clone(),
                sources: vec![downloads.clone()],
                keep: extra_keep.iter().map(|k| downloads.join(k)).collect(),
                ..Settings::default()
            };
            settings.save(&catalog).unwrap();

            let shared = crate::AppState::new(lore_home::Home::at(base.join("lf")), web, catalog.clone(), cache, Arc::new(NoopRunner));
            let app = crate::router(shared);
            FilingFx { _tmp: tmp, base, downloads, root, catalog, app }
        }
    }

    async fn call_json(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req_builder = Request::builder().method(method).uri(uri);
        if body.is_some() {
            req_builder = req_builder.header(header::CONTENT_TYPE, "application/json");
        }
        let req = req_builder
            .body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes) }));
        (status, val)
    }

    #[tokio::test]
    async fn plan_move_and_undo_endpoints_work_end_to_end() {
        let fx = FilingFx::new(&[("receipt.pdf", b"%PDF-1.4 ellrin receipt")], &[]);
        let src_file = fx.downloads.join("receipt.pdf");
        let src_str = src_file.display().to_string();

        // GET /api/filing/plan returns the catalogued receipt in the certain bucket.
        let (st, plan) = call_json(&fx.app, "GET", "/api/filing/plan", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(plan["can_undo"], false);
        assert_eq!(plan["root"], fx.root.display().to_string());
        let targets: Vec<&str> = plan["targets"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(targets.contains(&"Projects"), "targets dropdown should always include Projects: {targets:?}");
        assert!(targets.contains(&"Personal/Finance"));
        let sources = plan["sources"].as_array().unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0]["label"], "Downloads");
        assert_eq!(sources[0]["total"], 1);
        assert_eq!(sources[0]["certain"], 1);
        assert_eq!(sources[0]["files"], 1);

        let rows = plan["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["from"], src_str);
        assert_eq!(rows[0]["target"], "Personal/Finance");
        assert_eq!(rows[0]["bucket"], "certain");
        assert_eq!(rows[0]["source"], fx.downloads.display().to_string());
        assert_eq!(rows[0]["rel"], "receipt.pdf");
        assert_eq!(rows[0]["labels"], json!([]));

        // POST /api/filing/refresh invalidates cache and recomputes the plan.
        let (st, refreshed) = call_json(&fx.app, "POST", "/api/filing/refresh", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(refreshed["rows"].as_array().unwrap().len(), 1);

        // Undo before any move returns 400 Bad Request.
        let (st, err_body) = call_json(&fx.app, "POST", "/api/filing/undo", None).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(err_body["error"].is_string());

        // POST /api/filing/move with a custom target moves the file on disk.
        let file_id = rows[0]["id"].as_str().unwrap().to_string();
        let (st, moved) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({
                "rows": [{
                    "from": src_str,
                    "target": "Projects/EllrinTax",
                    "rename": null
                }]
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{moved}");
        let expected_dest = fx.root.join("Projects/EllrinTax/receipt.pdf");
        assert!(expected_dest.exists(), "moved file should exist at custom target");
        assert!(!src_file.exists(), "source file should no longer exist after move");
        assert_eq!(moved["moved"].as_array().unwrap().len(), 1);
        assert_eq!(moved["skipped"].as_array().unwrap().len(), 0);
        assert_eq!(moved["plan"]["can_undo"], true);
        assert!(moved["plan"]["rows"].as_array().unwrap().is_empty());

        // Catalog paths are synced immediately so /api/files/{id} and /api/open/{id} find the new path (no 410 GONE).
        let (st, detail) = call_json(&fx.app, "GET", &format!("/api/files/{file_id}"), None).await;
        assert_eq!(st, StatusCode::OK, "{detail}");
        assert_eq!(detail["paths"], json!([expected_dest.display().to_string()]));
        let (st, opened) = call_json(&fx.app, "POST", &format!("/api/open/{file_id}"), None).await;
        assert_eq!(st, StatusCode::OK, "moved file must open immediately: {opened}");

        // POST /api/filing/undo restores the file to its original path and syncs catalog back.
        let (st, undone) = call_json(&fx.app, "POST", "/api/filing/undo", None).await;
        assert_eq!(st, StatusCode::OK, "{undone}");
        assert_eq!(undone["restored"], 1);
        assert_eq!(undone["left"], json!([]));
        assert!(src_file.exists(), "file should be restored to original path");
        assert!(!expected_dest.exists(), "destination file should be moved back");
        assert_eq!(std::fs::read(&src_file).unwrap(), b"%PDF-1.4 ellrin receipt");
        assert_eq!(undone["plan"]["can_undo"], false);
        assert_eq!(undone["plan"]["rows"].as_array().unwrap().len(), 1);

        let (st, detail_back) = call_json(&fx.app, "GET", &format!("/api/files/{file_id}"), None).await;
        assert_eq!(st, StatusCode::OK, "{detail_back}");
        assert_eq!(detail_back["paths"], json!([src_str]));
        let (st, opened_back) = call_json(&fx.app, "POST", &format!("/api/open/{file_id}"), None).await;
        assert_eq!(st, StatusCode::OK, "restored file must open immediately: {opened_back}");
    }

    #[tokio::test]
    async fn move_rejects_path_traversal_and_kept_paths() {
        let fx = FilingFx::new(
            &[
                ("ellrin_doc.pdf", b"%PDF-1.4 ellrin"),
                ("workspace/kept_app/daidai_state.txt", b"app data"),
            ],
            &["workspace/kept_app"],
        );
        let doc = fx.downloads.join("ellrin_doc.pdf");
        let kept = fx.downloads.join("workspace/kept_app/daidai_state.txt");
        let kept_parent = fx.downloads.join("workspace");
        let in_root = fx.root.join("Personal/Finance/already.pdf");
        let outside = fx.base.join("Outside/stranger.txt");
        write_file(&in_root, b"already filed");
        write_file(&outside, b"outside source");

        let bad_payloads = [
            json!({ "rows": [] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "../escape" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "/abs/escape" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal/../escape" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal\0Finance" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal/Finance", "rename": "a/b" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal/Finance", "rename": "a\\b" }] }),
            json!({ "rows": [{ "from": doc.display().to_string(), "target": "Personal/Finance", "rename": ".." }] }),
            json!({ "rows": [{ "from": kept.display().to_string(), "target": "Archive" }] }),
            json!({ "rows": [{ "from": kept_parent.display().to_string(), "target": "Archive" }] }),
            json!({ "rows": [{ "from": in_root.display().to_string(), "target": "Archive" }] }),
            json!({ "rows": [{ "from": outside.display().to_string(), "target": "Archive" }] }),
            json!({ "rows": [{ "from": format!("{}/../Outside/stranger.txt", fx.downloads.display()), "target": "Archive" }] }),
            // Mixed batch: one valid row + one invalid row must fail atomically and move nothing.
            json!({ "rows": [
                { "from": doc.display().to_string(), "target": "Personal/Finance" },
                { "from": doc.display().to_string(), "target": "../escape" }
            ] }),
        ];

        for payload in bad_payloads {
            let (st, body) = call_json(&fx.app, "POST", "/api/filing/move", Some(payload.clone())).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "expected 400 for {payload}, got {body}");
        }

        // Also verify splitting a bundle folder or moving a container holding a bundle is rejected.
        let bundle_dir = fx.downloads.join("legacy/info_box");
        let bundle_inner = bundle_dir.join("id_scan.pdf");
        write_file(&bundle_inner, b"%PDF-1.4 id");
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "bundle", "path": bundle_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": bundle_inner.display().to_string(), "target": "Personal/IDs" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject moving a file inside a bundle");
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": fx.downloads.join("legacy").display().to_string(), "target": "Archive" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject moving a parent container holding a bundle");

        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": doc.display().to_string(), "target": "Research/Has Space/Papers" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject spaces in target folder path");
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": doc.display().to_string(), "target": "Research/?/Papers" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject unresolved ? topic in target folder path");
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/move", Some(json!({ "rows": [{ "from": bundle_dir.display().to_string(), "target": "Personal", "rename": "My Vault" }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject spaces in folder rename");

        // Reject applying folder policy to a source root itself.
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "personal", "path": fx.downloads.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "must reject policy on entire source root");

        // Verify nothing moved and no journal was created.
        assert!(doc.exists());
        assert!(bundle_inner.exists());
        assert!(kept.exists());
        assert!(in_root.exists());
        assert!(outside.exists());
        assert!(!filing::has_undo(&fx.catalog));
    }

    #[tokio::test]
    async fn policy_endpoint_updates_keep_bundle_and_personal() {
        let fx = FilingFx::new(
            &[
                ("ellrin_keep/state.txt", b"ellrin app state"),
                ("daidai_bundle/part1.dat", b"bundle payload"),
                ("ellrin_private/tool.dmg", b"installer bytes"),
                ("ellrin_private/book.epub", b"ebook bytes"),
                ("ellrin_private/diary.xyz", b"personal draft"),
                ("ellrin_private/existing.pdf", b"%PDF-1.4 daidai form"),
            ],
            &[],
        );

        let keep_dir = fx.downloads.join("ellrin_keep");
        let bundle_dir = fx.downloads.join("daidai_bundle");
        let personal_dir = fx.downloads.join("ellrin_private");

        // Pre-seed filing-ai.json for `existing.pdf` to verify enabling personal preserves fields.
        let existing_id = lore_catalog::hash::sha256_bytes(b"%PDF-1.4 daidai form");
        let diary_id = lore_catalog::hash::sha256_bytes(b"personal draft");
        let mut seed = Guesses { version: 1, ..Guesses::default() };
        seed.guesses.insert(
            existing_id.clone(),
            filing_ai::Guess {
                target: "School/Forms".into(),
                topic: String::new(),
                labels: vec!["form".into(), "admin".into()],
                by: "local".into(),
                personal: false,
                reviewed_local: true,
            },
        );
        seed.save(&fx.catalog).unwrap();

        // Validation rejects unknown kind and empty path.
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "other", "path": keep_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "keep", "path": "", "enabled": true }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        // Toggle keep ON then OFF.
        let (st, res) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "keep", "path": keep_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert_eq!(res["ok"], true);
        assert!(Settings::load(&fx.catalog).unwrap().keep.contains(&keep_dir));

        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "keep", "path": keep_dir.display().to_string(), "enabled": false }))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!Settings::load(&fx.catalog).unwrap().keep.contains(&keep_dir));

        // Toggle bundle ON then OFF.
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "bundle", "path": bundle_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(Settings::load(&fx.catalog).unwrap().bundle.contains(&bundle_dir));

        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "bundle", "path": bundle_dir.display().to_string(), "enabled": false }))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!Settings::load(&fx.catalog).unwrap().bundle.contains(&bundle_dir));

        // Toggle personal ON: updates filing.json and stamps personal: true in filing-ai.json.
        let (st, res) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "personal", "path": personal_dir.display().to_string(), "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert!(Settings::load(&fx.catalog).unwrap().personal.contains(&personal_dir));

        let guesses = Guesses::load(&fx.catalog);
        let g_diary = guesses.guesses.get(&diary_id).expect("diary should be stamped in filing-ai.json");
        assert!(g_diary.personal);
        let g_existing = guesses.guesses.get(&existing_id).expect("existing guess should remain in filing-ai.json");
        assert!(g_existing.personal);
        assert_eq!(g_existing.target, "School/Forms");
        assert_eq!(g_existing.labels, vec!["form", "admin"]);
        assert_eq!(g_existing.by, "local");
        assert!(g_existing.reviewed_local);

        // Verify the returned plan marks individual rows under personal_dir as personal, preserves
        // model bucket + labels for `existing.pdf`, and keeps unplaced `diary.xyz` in `open`.
        let rows = res["plan"]["rows"].as_array().unwrap();
        let diary_row = rows.iter().find(|r| r["id"] == diary_id).expect("diary row should be present");
        assert_eq!(diary_row["personal"], true);
        assert_eq!(diary_row["bucket"], "open");
        assert!(diary_row["target"].is_null());

        let existing_row = rows.iter().find(|r| r["id"] == existing_id).expect("existing row should be present");
        assert_eq!(existing_row["personal"], true);
        assert_eq!(existing_row["bucket"], "model");
        assert_eq!(existing_row["target"], "School/Forms");
        assert_eq!(existing_row["labels"], json!(["form", "admin"]));

        // Toggle personal OFF removes path from filing.json.
        let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "personal", "path": personal_dir.display().to_string(), "enabled": false }))).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!Settings::load(&fx.catalog).unwrap().personal.contains(&personal_dir));

        // Toggle auto_move ON then OFF without needing a folder path.
        let (st, res) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "auto_move", "enabled": true }))).await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert!(Settings::load(&fx.catalog).unwrap().auto_move);
        assert_eq!(res["plan"]["settings"]["auto_move"], true);

        let (st, res) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": "auto_move", "enabled": false }))).await;
        assert_eq!(st, StatusCode::OK, "{res}");
        assert!(!Settings::load(&fx.catalog).unwrap().auto_move);
        assert_eq!(res["plan"]["settings"]["auto_move"], false);
    }

    #[tokio::test]
    async fn plan_exposes_need_topic_leaf_and_configured_topics() {
        let fx = FilingFx::new(&[("revised_manuscript_v2.pdf", b"%PDF-1.4 ellrin manuscript")], &[]);
        let mut s = Settings::load(&fx.catalog).unwrap();
        s.topics.insert("medical image".into(), "Medical_Imaging".into());
        s.topics.insert("fuzzy".into(), "Fuzzy Systems".into());
        s.save(&fx.catalog).unwrap();

        let (st, plan) = call_json(&fx.app, "POST", "/api/filing/refresh", None).await;
        assert_eq!(st, StatusCode::OK, "{plan}");
        let topics: Vec<&str> = plan["topics"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(topics.contains(&"Medical_Imaging"), "topics should include settings.topics values: {topics:?}");
        assert!(topics.contains(&"Fuzzy_Systems"), "topics should sanitize spaces to underscores: {topics:?}");
        let row = &plan["rows"].as_array().unwrap()[0];
        assert_eq!(row["target"], "Research/?/Manuscripts");
        assert_eq!(row["need_topic_leaf"], "Manuscripts");
    }

    #[tokio::test]
    async fn bundle_rename_move_undo_and_bilingual_label_search_end_to_end() {
        let fx = FilingFx::new(
            &[
                ("trauma_cxr_board.pdf", b"%PDF-1.4 Trauma CXR research board"),
                ("legacy/info/ellrin_passport.pdf", b"%PDF-1.4 passport scan"),
                ("legacy/info/portrait.jpg", b"portrait image"),
                ("legacy/clinical_draft.pdf", b"%PDF-1.4 clinical draft"),
            ],
            &[],
        );
        let info_dir = fx.downloads.join("legacy/info");
        let cxr_id = lore_catalog::hash::sha256_bytes(b"%PDF-1.4 Trauma CXR research board");
        let mut g = Guesses { version: 1, ..Guesses::default() };
        g.guesses.insert(
            cxr_id,
            filing_ai::Guess {
                target: "Research/Papers".into(),
                topic: "Trauma_CXR".into(),
                labels: vec!["Trauma".into(), "CXR".into(), "外傷".into(), "胸部X光".into(), "內科".into()],
                by: "local".into(),
                personal: false,
                reviewed_local: true,
            },
        );
        g.save(&fx.catalog).unwrap();

        // Mark legacy/info as both bundle and personal.
        for kind in ["bundle", "personal"] {
            let (st, _) = call_json(&fx.app, "PUT", "/api/filing/policy", Some(json!({ "kind": kind, "path": info_dir.display().to_string(), "enabled": true }))).await;
            assert_eq!(st, StatusCode::OK);
        }

        // Bilingual search via /api/search hits Chinese labels on English-named PDF.
        for q in ["%E5%A4%96%E5%82%B7", "%E5%85%A7%E7%A7%91"] {
            let (st, sr) = call_json(&fx.app, "GET", &format!("/api/search?q={q}"), None).await;
            assert_eq!(st, StatusCode::OK, "{sr}");
            assert_eq!(sr["total"], 1, "{sr}");
            assert_eq!(sr["items"][0]["item"]["name"], "trauma_cxr_board.pdf");
            assert!(sr["items"][0]["via"].as_array().unwrap().iter().any(|v| v == "label"));
        }

        // Bundle moves whole with outer folder rename to Personal/MyVault, preserving inner files, then Undoes cleanly.
        let (st, plan) = call_json(&fx.app, "GET", "/api/filing/plan", None).await;
        assert_eq!(st, StatusCode::OK);
        let bundle_row = plan["rows"].as_array().unwrap().iter().find(|r| r["kind"] == "bundle").expect("bundle row");
        assert_eq!(bundle_row["files"], 2);
        assert_eq!(bundle_row["target"], "Personal");
        assert_eq!(bundle_row["personal"], true);

        let (st, mv) = call_json(
            &fx.app,
            "POST",
            "/api/filing/move",
            Some(json!({ "rows": [{ "from": info_dir.display().to_string(), "target": "Personal", "rename": "MyVault" }] })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{mv}");
        let vault = fx.root.join("Personal/MyVault");
        assert!(vault.join("ellrin_passport.pdf").exists());
        assert!(vault.join("portrait.jpg").exists());
        assert!(!info_dir.exists());

        let (st, un) = call_json(&fx.app, "POST", "/api/filing/undo", None).await;
        assert_eq!(st, StatusCode::OK, "{un}");
        assert_eq!(un["restored"], 1);
        assert!(info_dir.join("ellrin_passport.pdf").exists());
        assert!(info_dir.join("portrait.jpg").exists());
        assert!(!vault.exists());

        // Trash endpoint moves a regular file to trash (not bundle) and supports undo.
        let trash_tmp = tempfile::tempdir().unwrap();
        let draft = fx.downloads.join("legacy/clinical_draft.pdf");
        // Safety: reject trashing the bundle itself.
        let (st, _) = call_json(&fx.app, "POST", "/api/filing/trash", Some(json!({ "rows": [{ "from": info_dir.display().to_string() }] }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "bundle cannot be trashed directly");

        // Exercise filing::trash directly via trash_tmp (avoids mutating process env in parallel tests).
        let (tb, sk) = filing::trash(&[Row { from: draft.display().to_string(), ..Row::default() }], trash_tmp.path(), &fx.catalog.join(filing::JOURNAL), "trash-test");
        assert_eq!((tb.moves.len(), sk.len()), (1, 0));
        assert!(!draft.exists() && trash_tmp.path().join("clinical_draft.pdf").exists());
        let (st, un2) = call_json(&fx.app, "POST", "/api/filing/undo", None).await;
        assert_eq!(st, StatusCode::OK, "{un2}");
        assert_eq!(un2["restored"], 1);
        assert!(draft.exists());
    }
}
