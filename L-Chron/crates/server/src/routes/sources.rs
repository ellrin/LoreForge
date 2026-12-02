//! `/api/projects/{pid}/sources*`, `/api/sources/extract`, `/api/cache*`.

use crate::api::*;
use crate::sinks::{LoreItems, StoreSinks};
use crate::Shared;
use lore_chron::types::*;
use ch_crawl::{Crawler, Policy, RunReport};
use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, TimeZone};
use lore_research::http::{Http, ReqwestHttp, Request};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json_, json};
use std::path::Path;

fn crawler(s: &Shared) -> Crawler {
    let policy = Policy::default();
    Crawler::new(Box::new(ReqwestHttp::new(&policy.user_agent, policy.timeout)), &s.cache, policy)
}

fn last_dir(cache: &Path) -> std::path::PathBuf {
    cache.join("last-runs")
}

fn read_last(cache: &Path, sid: &str) -> Option<RunReport> {
    serde_json::from_slice(&std::fs::read(last_dir(cache).join(format!("{sid}.json"))).ok()?).ok()
}

fn save_last(cache: &Path, r: &RunReport) {
    if !lore_chron::ids::valid(&r.source) {
        return;
    }
    let dir = last_dir(cache);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(format!("{}.json", r.source)), serde_json::to_vec(r).unwrap_or_default());
}

/// The first time at `at` after `after`.
fn daily_after(after: DateTime<Local>, at: NaiveTime) -> Option<DateTime<Local>> {
    (0..=2).find_map(|i| {
        let d = after.date_naive() + Duration::days(i);
        let t = Local.from_local_datetime(&d.and_time(at)).earliest()?;
        (t > after).then_some(t)
    })
}

/// When a source runs next: `None` for manual ones. A time in the past means it is due now.
/// Weekly `weekday`: 0 = Monday … 6 = Sunday (as `types.rs` and ch-crawl's `due`).
pub fn next_run(schedule: &Schedule, last: Option<DateTime<Local>>, now: DateTime<Local>) -> Option<DateTime<Local>> {
    match schedule {
        Schedule::Manual => None,
        Schedule::Hours { hours } => Some(last.map_or(now, |l| l + Duration::hours(*hours as i64))),
        Schedule::Daily { at } => daily_after(last.unwrap_or(now - Duration::days(1)), *at),
        Schedule::Weekly { weekday, at } => {
            let after = last.unwrap_or(now - Duration::days(1));
            (0..=8).find_map(|i| {
                let d = after.date_naive() + Duration::days(i);
                if d.weekday().num_days_from_monday() != u32::from(*weekday) {
                    return None;
                }
                let t = Local.from_local_datetime(&d.and_time(*at)).earliest()?;
                (t > after).then_some(t)
            })
        }
    }
}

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
            let last = read_last(&s.cache, &source.id);
            let at = last.as_ref().and_then(|r| DateTime::parse_from_rfc3339(&r.started).ok()).map(|t| t.with_timezone(&Local));
            let next = if source.paused { None } else { next_run(&source.schedule, at, now).map(|t| t.to_rfc3339()) };
            SourceRow { source, last, next }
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

pub async fn run(State(s): State<Shared>, p: P) -> Res<Json<RunReport>> {
    let store = s.store()?;
    let (pid, sid) = (p.pid(), p.get("sid"));
    let src = store.sources(pid)?.into_iter().find(|x| x.id == sid).ok_or_else(|| ApiError::not_found(format!("找不到這個來源：{sid}")))?;
    let sinks = StoreSinks { data: s.data.clone(), project: pid.to_string() };
    let report = crawler(&s).run(pid, &src, &sinks, s.models.as_ref(), &LoreItems(s.lore()), Local::now()).await;
    save_last(&s.cache, &report);
    let s2 = s.clone();
    let _ = tokio::task::spawn_blocking(move || s2.sync_index()).await;
    Ok(Json(report))
}

pub async fn forget(State(s): State<Shared>, p: P) -> Res<Json<Json_>> {
    let freed = crawler(&s).forget(p.pid(), p.get("sid"));
    let _ = std::fs::remove_file(last_dir(&s.cache).join(format!("{}.json", p.get("sid"))));
    Ok(Json(json!({ "freed": freed })))
}

#[derive(Deserialize)]
pub struct ExtractBody {
    url: String,
    want: String,
}

/// Page text read for the model.
const PAGE_CHARS: usize = 24_000;

/// Propose a rule for one value on a page; the author confirms before it is saved.
pub async fn extract(State(s): State<Shared>, Body(b): Body<ExtractBody>) -> Res<Json<Json_>> {
    if !(b.url.starts_with("https://") || b.url.starts_with("http://")) {
        return Err(ApiError::bad("網址要以 http:// 或 https:// 開頭"));
    }
    if b.want.trim().is_empty() {
        return Err(ApiError::bad("要說明想擷取什麼"));
    }
    let policy = Policy::default();
    let http = ReqwestHttp::new(&policy.user_agent, policy.timeout);
    let mut req = Request::get(&b.url);
    req.max_body = Some(policy.max_body);
    let resp = http.send(req).await.map_err(|e| ApiError::unavailable(format!("讀不到網頁：{e}")))?;
    if !(200..300).contains(&resp.status) {
        return Err(ApiError::unavailable(format!("網頁回應 {}", resp.status)));
    }
    let text = ch_crawl::page_text(&resp.text(), PAGE_CHARS);
    let (rule, value) = ch_crawl::Summarize::extract(s.models.as_ref(), &text, &b.want).await.map_err(model_failed)?;
    Ok(Json(json!({ "rule": rule, "value": value })))
}

pub async fn cache(State(s): State<Shared>) -> Json<Json_> {
    Json(json!({ "bytes": crawler(&s).cache_size() }))
}

pub async fn purge(State(s): State<Shared>) -> Json<Json_> {
    Json(json!({ "freed": crawler(&s).purge(Local::now()) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }
    fn local(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).earliest().unwrap()
    }

    #[test]
    fn next_run_by_schedule() {
        let now = local(2026, 12, 2, 10, 0);
        assert_eq!(next_run(&Schedule::Manual, None, now), None);
        assert_eq!(next_run(&Schedule::Hours { hours: 6 }, Some(local(2026, 12, 2, 8, 0)), now), Some(local(2026, 12, 2, 14, 0)));
        assert_eq!(next_run(&Schedule::Hours { hours: 6 }, None, now), Some(now));
        // daily 07:00, ran today 07:05 → tomorrow 07:00
        assert_eq!(next_run(&Schedule::Daily { at: at(7, 0) }, Some(local(2026, 12, 2, 7, 5)), now), Some(local(2026, 12, 3, 7, 0)));
        // never ran: today's 07:00 has passed, so it is due now (a past time)
        assert!(next_run(&Schedule::Daily { at: at(7, 0) }, None, now).unwrap() <= now);
        // weekly on Monday (0) 09:00 after a run on Wed 2026-12-02 → Mon 2026-12-07
        assert_eq!(next_run(&Schedule::Weekly { weekday: 0, at: at(9, 0) }, Some(now), now), Some(local(2026, 12, 7, 9, 0)));
        // 6 is Sunday
        assert_eq!(next_run(&Schedule::Weekly { weekday: 6, at: at(9, 0) }, Some(now), now), Some(local(2026, 12, 6, 9, 0)));
    }

    #[test]
    fn last_run_reports_roundtrip_in_the_cache() {
        let d = tempfile::tempdir().unwrap();
        let r = RunReport { source: "src_abc".into(), started: "2026-12-02T08:00:00+08:00".into(), new_items: 3, ..Default::default() };
        save_last(d.path(), &r);
        assert_eq!(read_last(d.path(), "src_abc"), Some(r));
        assert_eq!(read_last(d.path(), "src_none"), None);
    }
}
