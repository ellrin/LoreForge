//! `/api/projects/{pid}/layouts*`.

use crate::api::*;
use crate::{Shared, rounds};
use axum::Json;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use lore_chron::layout;
use lore_chron::types::*;
use serde::Deserialize;
use serde_json::{Value as Json_, json};

pub async fn list(State(s): State<Shared>, p: P) -> Res<Json<Vec<LayoutMeta>>> {
    let mut v = s.store()?.layouts(p.pid())?;
    v.sort_by(|a, b| (a.round, &a.created, &a.id).cmp(&(b.round, &b.created, &b.id)));
    Ok(Json(v))
}

pub async fn get_one(State(s): State<Shared>, p: P) -> Res<Json<Json_>> {
    let (pid, lid) = (p.pid(), p.get("lid"));
    let store = s.store()?;
    let meta = store.layouts(pid)?.into_iter().find(|m| m.id == lid).ok_or_else(|| ApiError::not_found(format!("找不到這個版面：{lid}")))?;
    let spec = store.layout_spec(pid, lid)?;
    let anchors = store.layout_anchors(pid, lid)?;
    let hero_url = store.layout_hero(pid, lid)?.map(|_| format!("/api/projects/{pid}/layouts/{lid}/hero"));
    Ok(Json(json!({ "meta": meta, "spec": spec, "anchors": anchors, "hero_url": hero_url })))
}

/// The media type a hero file is served as (the inverse of `rounds::hero_ext`).
pub fn hero_mime(ext: &str) -> &'static str {
    match ext {
        "svg" => "image/svg+xml",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "image/png",
    }
}

pub async fn hero(State(s): State<Shared>, p: P) -> Res<Response> {
    let store = s.store()?;
    let path = store.layout_hero(p.pid(), p.get("lid"))?.ok_or_else(|| ApiError::not_found("這個版面沒有主視覺"))?;
    let bytes = std::fs::read(&path).map_err(lore_chron::Error::from)?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let svg = ext == "svg";
    let mime = hero_mime(ext);
    // an SVG is drawn as a picture only: no script, nothing loaded
    let csp = if svg { "default-src 'none'; style-src 'unsafe-inline'; sandbox" } else { "default-src 'none'" };
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache"), (header::CONTENT_SECURITY_POLICY, csp)], bytes).into_response())
}

/// The layout in use, or (none chosen yet) the fallback: a plain list of this project
/// (`layout::fallback`). `fallback: true` marks it.
pub async fn get_current(State(s): State<Shared>, p: P) -> Res<Json<Json_>> {
    let pid = p.pid();
    let store = s.store()?;
    let project = store.project(pid)?;
    if let Some(lid) = project.layout.as_deref()
        && store.layouts(pid)?.iter().any(|m| m.id == lid)
    {
        let meta = store.layouts(pid)?.into_iter().find(|m| m.id == lid);
        let hero_url = store.layout_hero(pid, lid)?.map(|_| format!("/api/projects/{pid}/layouts/{lid}/hero"));
        return Ok(Json(json!({ "meta": meta, "spec": store.layout_spec(pid, lid)?, "anchors": store.layout_anchors(pid, lid)?, "hero_url": hero_url, "fallback": false })));
    }
    let ctx = layout::Ctx {
        milestones: store.milestones(pid)?.into_iter().map(|m| m.id).collect(),
        series: store.series_defs(pid)?.into_iter().map(|x| x.id).collect(),
        folders: store.feed_folders(pid)?.into_iter().map(|(f, _)| f).collect(),
        anchors: project.anchors.iter().map(|a| a.name.clone()).collect(),
        has_hero: false,
    };
    let spec = layout::fallback(&ctx);
    Ok(Json(json!({ "meta": null, "spec": spec, "anchors": [], "hero_url": null, "fallback": true })))
}

#[derive(Deserialize)]
pub struct CurrentBody {
    lid: String,
}

pub async fn current(State(s): State<Shared>, p: P, Body(b): Body<CurrentBody>) -> Res<Json<Project>> {
    if !lore_chron::ids::valid(&b.lid) {
        return Err(ApiError::bad(format!("編號不對：{}", b.lid)));
    }
    let pid = p.pid().to_string();
    let out = s
        .write_with(false, move |store| {
            if !store.layouts(&pid)?.iter().any(|m| m.id == b.lid) {
                return Err(lore_chron::Error::NotFound(format!("版面：{}", b.lid)));
            }
            let mut x = store.project(&pid)?;
            x.layout = Some(b.lid);
            store.put_project(&x)?;
            Ok(x)
        })
        .await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct RoundBody {
    #[serde(default)]
    keep: Vec<Id>,
    #[serde(default)]
    prompt: String,
}

/// Start a round: `{job, plan}`. The work runs in the background (`GET /api/jobs/{job}`).
pub async fn round(State(s): State<Shared>, p: P, Body(b): Body<RoundBody>) -> Res<Json<Json_>> {
    if let Some(bad) = b.keep.iter().find(|k| !lore_chron::ids::valid(k)) {
        return Err(ApiError::bad(format!("編號不對：{bad}")));
    }
    let pid = p.pid();
    let store = s.store()?;
    store.project(pid)?;
    let all = store.layouts(pid)?;
    let last = all.iter().map(|m| m.round).max().unwrap_or(0);
    let shown: Vec<Id> = all.iter().filter(|m| m.round == last).map(|m| m.id.clone()).collect();
    let plan = layout::next_round(&all, &shown, &b.keep)?;
    if rounds::running_for(&s.jobs, pid) {
        return Err(ApiError::conflict("這個專案正在生版面，請等它做完"));
    }
    let title = format!("{} 版面第 {} 輪", store.project(pid)?.name, plan.round);
    let job = s.jobs.create(json!({ "pid": pid, "plan": plan, "prompt": b.prompt }), true, &title).map_err(|e| ApiError::internal(format!("開不了工作：{e}")))?;
    Ok(Json(json!({ "job": job.id, "plan": plan })))
}
