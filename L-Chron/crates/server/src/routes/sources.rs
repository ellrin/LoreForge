//! `/api/projects/{pid}/sources*`, `/api/sources/extract`, `/api/cache*`.

use crate::api::*;
use crate::work::StoreSinks;
use crate::Shared;
use axum::Json;
use axum::extract::State;
use ch_crawl::RunReport;
use chrono::Local;
use lore_chron::types::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json_, json};

#[derive(Serialize)]
pub struct SourceRow {
    source: SourceDef,
    last: Option<RunReport>,
    next: Option<String>,
}

pub async fn list(State(s): State<Shared>, p: P) -> Res<Json<Vec<SourceRow>>> {
    let now = Local::now();
    let rows = s
        .store()?
        .sources(p.pid())?
        .into_iter()
        .map(|source| {
            let next = ch_crawl::next_due(&source, s.crawler.last_started(&source.id), now).map(|t| t.to_rfc3339());
            SourceRow { last: s.crawler.last_run(&source.id), next, source }
        })
        .collect();
    Ok(Json(rows))
}

pub async fn put(State(s): State<Shared>, p: P, Body(mut list): Body<Vec<SourceDef>>) -> Res<Json<Vec<SourceDef>>> {
    for src in &mut list {
        if src.id.is_empty() {
            src.id = lore_chron::ids::new(lore_chron::ids::SOURCE);
        } else if !lore_chron::ids::valid(&src.id) {
            return Err(ApiError::bad(format!("編號不對：{}", src.id)));
        }
        if !plain_name(&src.folder) {
            return Err(ApiError::bad(format!("資料夾名稱不能用：{}", src.folder)));
        }
    }
    let pid = p.pid().to_string();
    let out = s
        .write(move |store| {
            store.project(&pid)?;
            store.put_sources(&pid, &list)?;
            Ok(list)
        })
        .await?;
    Ok(Json(out))
}

/// 立刻抓: one source now. The same run, last-run record and per-source lock as `lorechron-cli
/// due`; 409 when the other one is running it right now.
pub async fn run(State(s): State<Shared>, p: P) -> Res<Json<RunReport>> {
    let store = s.store()?;
    let (pid, sid) = (p.pid(), p.get("sid"));
    let src = store.sources(pid)?.into_iter().find(|x| x.id == sid).ok_or_else(|| ApiError::not_found(format!("找不到這個來源：{sid}")))?;
    let report = s.crawler.run(pid, &src, &StoreSinks::new(&s.data, pid), s.models.as_ref(), Local::now()).await;
    if report.busy {
        return Err(ApiError::conflict("這個來源正在抓取，請稍後再試"));
    }
    let s2 = s.clone();
    let _ = tokio::task::spawn_blocking(move || s2.sync_index()).await;
    Ok(Json(report))
}

pub async fn forget(State(s): State<Shared>, p: P) -> Json<Json_> {
    Json(json!({ "freed": s.crawler.forget(p.pid(), p.get("sid")) }))
}

#[derive(Deserialize)]
pub struct ExtractBody {
    url: String,
    want: String,
}

/// Page text read for the model.
const PAGE_CHARS: usize = 24_000;

/// Propose a rule for one value on a page; the author confirms before it is saved. The page is
/// fetched through the crawler: robots.txt and the per-host spacing apply.
pub async fn extract(State(s): State<Shared>, Body(b): Body<ExtractBody>) -> Res<Json<Json_>> {
    if !(b.url.starts_with("https://") || b.url.starts_with("http://")) {
        return Err(ApiError::bad("網址要以 http:// 或 https:// 開頭"));
    }
    if b.want.trim().is_empty() {
        return Err(ApiError::bad("要說明想擷取什麼"));
    }
    let body = s.crawler.fetch_text(&b.url).await.map_err(|e| ApiError::unavailable(format!("讀不到網頁：{e}")))?;
    let text = ch_crawl::page_text(&body, PAGE_CHARS);
    let (rule, value) = ch_crawl::Summarize::extract(s.models.as_ref(), &text, &b.want).await.map_err(model_failed)?;
    Ok(Json(json!({ "rule": rule, "value": value })))
}

pub async fn cache(State(s): State<Shared>) -> Json<Json_> {
    Json(json!({ "bytes": s.crawler.cache_size() }))
}

pub async fn purge(State(s): State<Shared>) -> Json<Json_> {
    Json(json!({ "freed": s.crawler.purge(Local::now()) }))
}
