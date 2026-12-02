//! `/api/intake/*` (creating a project), `/api/quick*` (one sentence) and `/api/pending*`.
//! Everything that needs the model answers a preview first; only the commit routes write.

use crate::api::*;
use crate::Shared;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use lore_chron::index::{ItemKind, Query};
use lore_chron::llm::{self, Draft, QuickAsk, task};
use lore_chron::store::Store;
use lore_chron::types::*;
use serde::Deserialize;
use serde_json::{Value as Json_, json};

/// Existing tags offered to `ch-intake` and `ch-draft` (Top-K, K ≤ 12).
pub const KNOWN_TAGS: usize = 12;
/// Candidate projects, milestones and series offered to `ch-quick` (docs/l-chron.md §12A-7).
pub const QUICK_PROJECTS: usize = 5;
pub const QUICK_MILESTONES: usize = 8;
pub const QUICK_SERIES: usize = 24;

fn known_tags(s: &Shared) -> Vec<String> {
    s.with_index(|ix| ix.tags(KNOWN_TAGS)).map(|v| v.into_iter().map(|(t, _)| t).collect()).unwrap_or_default()
}

pub async fn questions(State(s): State<Shared>, Body(form): Body<IntakeForm>) -> Res<Json<Vec<Question>>> {
    if form.name.trim().is_empty() {
        return Err(ApiError::bad("專案要有名稱"));
    }
    let prompt = llm::intake_prompt(&form, &known_tags(&s));
    let answer = s.models.complete(task::INTAKE, &prompt).await.map_err(model_failed)?;
    Ok(Json(llm::intake_parse(&answer).map_err(answer_unusable)?))
}

pub async fn draft(State(s): State<Shared>, Body(intake): Body<Intake>) -> Res<Json<Draft>> {
    let (tags, today) = (known_tags(&s), today());
    let answer = s.models.complete(task::DRAFT, &llm::draft_prompt(&intake, &tags, today)).await.map_err(model_failed)?;
    Ok(Json(llm::draft_parse(&answer, &tags, today).map_err(answer_unusable)?))
}

#[derive(Deserialize)]
pub struct QuickBody {
    text: String,
    project: Option<Id>,
    from: Option<String>,
}

/// The few candidates the model chooses among: the forced project, else the index's Top-5.
fn quick_ask(s: &Shared, store: &Store, b: &QuickBody) -> Res<QuickAsk> {
    let text = b.text.trim();
    let mut projects: Vec<Project> = Vec::new();
    if let Some(pid) = &b.project {
        if !lore_chron::ids::valid(pid) {
            return Err(ApiError::bad(format!("編號不對：{pid}")));
        }
        projects.push(store.project(pid)?);
    } else {
        let hits = s.with_index(|ix| ix.search(&Query { project: None, kinds: &[ItemKind::Project], required_tags: &[], boost_tags: &[], text, from: None, to: None, limit: QUICK_PROJECTS })).unwrap_or_default();
        for h in hits {
            if let Ok(p) = store.project(&h.id) {
                if !p.archived {
                    projects.push(p);
                }
            }
        }
        if projects.is_empty() {
            let mut all: Vec<Project> = store.projects()?.into_iter().filter(|p| !p.archived).collect();
            all.sort_by(|a, c| (a.order, &a.id).cmp(&(c.order, &c.id)));
            projects = all.into_iter().take(QUICK_PROJECTS).collect();
        }
        if projects.is_empty() {
            return Err(ApiError::bad("還沒有專案，請先建立一個"));
        }
    }
    let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
    let hits = s.with_index(|ix| ix.search(&Query { project: None, kinds: &[ItemKind::Milestone], required_tags: &[], boost_tags: &[], text, from: None, to: None, limit: QUICK_MILESTONES * 3 })).unwrap_or_default();
    let mut milestones: Vec<(Id, Id, String)> = hits.into_iter().filter(|h| ids.contains(&h.project.as_str())).map(|h| (h.project, h.id, h.title)).take(QUICK_MILESTONES).collect();
    if milestones.is_empty() {
        for p in &projects {
            for m in store.milestones(&p.id)? {
                if milestones.len() < QUICK_MILESTONES {
                    milestones.push((p.id.clone(), m.id, m.title));
                }
            }
        }
    }
    let mut series = Vec::new();
    for p in &projects {
        for d in store.series_defs(&p.id)? {
            if series.len() < QUICK_SERIES {
                series.push((p.id.clone(), d.id, d.name, d.kind, d.unit));
            }
        }
    }
    Ok(QuickAsk {
        text: text.to_string(),
        today: today(),
        project: b.project.clone(),
        projects: projects.iter().map(|p| (p.id.clone(), p.name.clone(), p.tags.clone())).collect(),
        milestones,
        series,
    })
}

/// One sentence → a preview card. Nothing is written.
pub async fn quick(State(s): State<Shared>, Body(b): Body<QuickBody>) -> Res<Json<Preview>> {
    if b.text.trim().is_empty() {
        return Err(ApiError::bad("沒有內容"));
    }
    let store = s.store()?;
    let ask = quick_ask(&s, &store, &b)?;
    let answer = s.models.complete(task::QUICK, &llm::quick_prompt(&ask)).await.map_err(model_failed)?;
    let mut preview = llm::quick_parse(&answer, &ask).map_err(answer_unusable)?;
    if let Some(f) = b.from {
        preview.from = f;
    }
    Ok(Json(preview))
}

#[derive(Deserialize)]
pub struct CommitBody {
    preview: Preview,
    project: Option<Id>,
}

/// Write what a preview says. Call with the write lock held. Returns `{entry?, milestone?}`.
pub fn apply(store: &Store, pid: &str, preview: &Preview) -> lore_chron::Result<Json_> {
    store.project(pid)?;
    let mut out = json!({});
    match &preview.action {
        PreviewAction::Entry { entry } => {
            let mut e = entry.clone();
            if e.id.is_empty() || !lore_chron::ids::valid(&e.id) {
                e.id = lore_chron::ids::new(lore_chron::ids::ENTRY);
            }
            if e.origin == Origin::Manual && preview.from == "le" {
                e.origin = Origin::Echo;
            }
            super::entries::save_new(store, pid, &e)?;
            out["entry"] = serde_json::to_value(&e).unwrap_or_default();
        }
        PreviewAction::Values { date, values } => {
            super::entries::add_points(store, pid, *date, values, &preview.text)?;
        }
        PreviewAction::Milestone { milestone } => {
            let mut m = milestone.clone();
            if m.id.is_empty() || !lore_chron::ids::valid(&m.id) {
                m.id = lore_chron::ids::new(lore_chron::ids::MILESTONE);
            }
            let mut all = store.milestones(pid)?;
            m.order = all.iter().filter(|x| x.parent == m.parent).map(|x| x.order).max().map_or(0, |o| o + 1);
            all.push(m.clone());
            store.put_milestones(pid, &all)?;
            out["milestone"] = serde_json::to_value(&m).unwrap_or_default();
        }
    }
    Ok(out)
}

async fn commit_preview(s: &Shared, preview: Preview, project: Option<Id>) -> Res<Json<Json_>> {
    let pid = project.unwrap_or_else(|| preview.project.clone());
    if !lore_chron::ids::valid(&pid) {
        return Err(ApiError::bad(format!("編號不對：{pid}")));
    }
    let s2 = s.clone();
    let out = s
        .write(move |store| {
            let out = apply(store, &pid, &preview)?;
            // a preview that came from the inbox is done
            if lore_chron::ids::valid(&preview.id) {
                match store.drop_pending(&preview.id) {
                    Ok(()) | Err(lore_chron::Error::NotFound(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            super::entries::refresh_done(&s2, store, &pid);
            Ok(out)
        })
        .await?;
    Ok(Json(out))
}

pub async fn commit(State(s): State<Shared>, Body(b): Body<CommitBody>) -> Res<Json<Json_>> {
    commit_preview(&s, b.preview, b.project).await
}

pub async fn pending(State(s): State<Shared>) -> Res<Json<Vec<Preview>>> {
    Ok(Json(s.store()?.pending()?))
}

#[derive(Deserialize, Default)]
pub struct PendingBody {
    preview: Option<Preview>,
}

/// Confirm a waiting preview, as it is or as the author changed it (an empty body = as is).
pub async fn pending_commit(State(s): State<Shared>, p: P, body: axum::body::Bytes) -> Res<Json<Json_>> {
    let b: PendingBody = if body.iter().all(u8::is_ascii_whitespace) { PendingBody::default() } else { serde_json::from_slice(&body).map_err(|e| ApiError::bad(format!("內容格式不對：{e}")))? };
    let id = p.get("id").to_string();
    let found = s.store()?.pending()?.into_iter().find(|x| x.id == id).ok_or_else(|| ApiError::not_found(format!("找不到這張待確認的卡片：{id}")))?;
    let mut preview = b.preview.unwrap_or(found);
    preview.id = id;
    let project = Some(preview.project.clone());
    commit_preview(&s, preview, project).await
}

pub async fn pending_drop(State(s): State<Shared>, p: P) -> Res<StatusCode> {
    let id = p.get("id").to_string();
    s.write_with(false, move |store| store.drop_pending(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}
