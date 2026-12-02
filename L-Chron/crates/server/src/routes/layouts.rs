//! `/api/projects/{pid}/layouts*` and `/api/blocks`.

use crate::api::*;
use crate::{Shared, rounds};
use axum::Json;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use lore_chron::layout;
use lore_chron::llm::task;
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

pub async fn hero(State(s): State<Shared>, p: P) -> Res<Response> {
    let store = s.store()?;
    let path = store.layout_hero(p.pid(), p.get("lid"))?.ok_or_else(|| ApiError::not_found("這個版面沒有主視覺"))?;
    let bytes = std::fs::read(&path).map_err(lore_chron::Error::from)?;
    let svg = path.extension().is_some_and(|e| e == "svg");
    let mime = if svg { "image/svg+xml" } else { "image/png" };
    // an SVG is drawn as a picture only: no script, nothing loaded
    let csp = if svg { "default-src 'none'; style-src 'unsafe-inline'; sandbox" } else { "default-src 'none'" };
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache"), (header::CONTENT_SECURITY_POLICY, csp)], bytes).into_response())
}

/// The layout in use, or (none chosen yet) the fallback: the closest starter layout rewritten
/// onto this project, else a plain list (`layout::fallback`). `fallback: true` marks the latter.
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
    let starters: Vec<(Spec, layout::Ctx)> = lore_chron::store::Store::starters(&crate::starters::dirs(&s.data, s.home.as_ref()))
        .unwrap_or_default()
        .iter()
        .flat_map(|st| starter_specs(&st.dir))
        .collect();
    let spec = layout::fallback(&starters, &ctx);
    Ok(Json(json!({ "meta": null, "spec": spec, "anchors": [], "hero_url": null, "fallback": true })))
}

/// Every layout spec of a starter folder with the ids and names that starter defines.
fn starter_specs(dir: &std::path::Path) -> Vec<(Spec, layout::Ctx)> {
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
    let ms: Vec<Json_> = serde_json::from_str(&read("milestones.json")).unwrap_or_default();
    let toml_ids = |text: &str, key: &str, field: &str| -> Vec<String> {
        text.parse::<toml::Table>().ok().and_then(|t| t.get(key).and_then(|v| v.as_array()).cloned()).unwrap_or_default().iter().filter_map(|x| x.get(field).and_then(|v| v.as_str()).map(String::from)).collect()
    };
    let ctx = layout::Ctx {
        milestones: ms.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect(),
        series: toml_ids(&read("series.toml"), "series", "id"),
        folders: toml_ids(&read("sources.toml"), "source", "folder"),
        anchors: toml_ids(&read("starter.toml"), "anchor", "name"),
        has_hero: false,
    };
    std::fs::read_dir(dir.join("layouts"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| serde_json::from_slice::<Spec>(&std::fs::read(e.path().join("spec.json")).ok()?).ok())
        .map(|spec| (spec, ctx.clone()))
        .collect()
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
    if !s.models.available(task::LAYOUT).await {
        return Err(ApiError::unavailable("版面生成需要模型，目前沒有可用的模型（可以先從起手範例挑一個）"));
    }
    let title = format!("{} 版面第 {} 輪", store.project(pid)?.name, plan.round);
    let job = s.jobs.create(json!({ "pid": pid, "plan": plan, "prompt": b.prompt }), true, &title).map_err(|e| ApiError::internal(format!("開不了工作：{e}")))?;
    Ok(Json(json!({ "job": job.id, "plan": plan })))
}

/// The author dragged anchors: moved or new ones are marked `manual`, so a later detection
/// never replaces them.
pub async fn anchors(State(s): State<Shared>, p: P, Body(mut new): Body<Vec<HeroAnchor>>) -> Res<Json<Vec<HeroAnchor>>> {
    if new.iter().any(|a| a.x > 1000 || a.y > 1000) {
        return Err(ApiError::bad("座標要在 0 到 1000 之間"));
    }
    let (pid, lid) = (p.pid().to_string(), p.get("lid").to_string());
    let out = s
        .write_with(false, move |store| {
            let old = store.layout_anchors(&pid, &lid)?;
            for a in &mut new {
                // Unmoved: keep what the stored anchor knew (its manual mark, milestone, box).
                // Moved or new: the author placed it.
                match old.iter().find(|o| o.part == a.part && o.x == a.x && o.y == a.y) {
                    Some(o) => {
                        a.manual |= o.manual;
                        if a.milestone.is_none() {
                            a.milestone = o.milestone.clone();
                        }
                        if a.bbox.is_none() {
                            a.bbox = o.bbox;
                        }
                    }
                    None => a.manual = true,
                }
            }
            store.put_layout_anchors(&pid, &lid, &new)?;
            Ok(new)
        })
        .await?;
    Ok(Json(out))
}

pub async fn blocks() -> Json<Vec<Json_>> {
    Json(layout::BLOCKS.iter().map(|b| json!({ "kind": b.kind, "doc": b.doc })).collect())
}
