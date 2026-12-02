//! `/api/intake/*` (creating a project) and `/api/quick*` (one sentence).
//! Everything that needs the model answers a preview first; only the commit routes write.

use crate::api::*;
use crate::Shared;
use axum::Json;
use axum::extract::State;
use lore_chron::llm::{self, Draft, task};
use lore_chron::types::*;
use serde::Deserialize;
use serde_json::{Value as Json_, json};

/// Existing tags offered to `ch-intake` and `ch-draft` (Top-K, K ≤ 12).
pub const KNOWN_TAGS: usize = 12;
fn known_tags(s: &Shared) -> Vec<String> {
    s.with_synced_index(|ix| ix.tags(KNOWN_TAGS)).map(|v| v.into_iter().map(|(t, _)| t).collect()).unwrap_or_default()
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

/// One sentence → a preview card. Nothing is written.
pub async fn quick(State(s): State<Shared>, Body(b): Body<QuickBody>) -> Res<Json<Preview>> {
    if b.text.trim().is_empty() {
        return Err(ApiError::bad("沒有內容"));
    }
    let store = s.store()?;
    // the index is brought up to date inside `ops::quick_ask`
    let ask = s.with_index(|ix| lore_chron::ops::quick_ask(&store, Some(ix), &b.text, b.project.as_deref(), today()))?;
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

pub async fn commit(State(s): State<Shared>, Body(b): Body<CommitBody>) -> Res<Json<Json_>> {
    let pid = b.project.unwrap_or_else(|| b.preview.project.clone());
    if !lore_chron::ids::valid(&pid) {
        return Err(ApiError::bad(format!("編號不對：{pid}")));
    }
    let s2 = s.clone();
    let out = s.write(move |store| lore_chron::ops::apply_preview(store, Some(&pid), &b.preview, s2.lore(), today())).await?;
    // `{entry?, milestone?}`
    let mut json = json!({});
    if let Some(e) = &out.entry {
        json["entry"] = serde_json::to_value(e).unwrap_or_default();
    }
    if let Some(m) = &out.milestone {
        json["milestone"] = serde_json::to_value(m).unwrap_or_default();
    }
    Ok(Json(json))
}
