//! `/api/projects*` and `/api/starters`.

use crate::api::*;
use crate::env::{self, ProgressRow};
use crate::{Shared, starters};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use lore_chron::llm::Draft;
use lore_chron::types::*;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What a project shows for today: its entries, deadlines near, rows behind.
#[derive(Serialize, Default)]
pub struct TodayPart {
    pub entries: usize,
    pub due: Vec<ProgressRow>,
    pub behind: Vec<ProgressRow>,
}

#[derive(Serialize)]
pub struct ProjectCard {
    pub project: Project,
    pub top: Vec<ProgressRow>,
    pub today: TodayPart,
}

/// Rows and today's part of one project (an unreadable project gives empty ones).
pub fn today_part(s: &Shared, store: &lore_chron::store::Store, pid: &str, today: NaiveDate) -> (Vec<ProgressRow>, TodayPart) {
    let rows = match env::rows(store, pid, s.lore(), today) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ch-server: progress of {pid}: {e}");
            vec![]
        }
    };
    let entries = store.entries(pid, today, today).map(|v| v.len()).unwrap_or(0);
    let due = rows.iter().filter(|r| env::is_due(r, today)).cloned().collect();
    let behind = rows.iter().filter(|r| env::is_behind(r)).cloned().collect();
    (rows, TodayPart { entries, due, behind })
}

#[derive(Deserialize)]
pub struct ListQ {
    #[serde(default)]
    archived: u8,
}

pub async fn list(State(s): State<Shared>, Q(q): Q<ListQ>) -> Res<Json<Vec<ProjectCard>>> {
    let store = s.store()?;
    let today = today();
    let mut ps: Vec<Project> = store.projects()?.into_iter().filter(|p| p.archived == (q.archived != 0)).collect();
    ps.sort_by(|a, b| (a.order, a.created, &a.id).cmp(&(b.order, b.created, &b.id)));
    let cards = ps
        .into_iter()
        .map(|project| {
            let (rows, part) = today_part(&s, &store, &project.id, today);
            ProjectCard { top: env::top(&rows, 3), today: part, project }
        })
        .collect();
    Ok(Json(cards))
}

#[derive(Deserialize)]
pub struct CreateBody {
    project: Value,
    #[serde(default)]
    draft: Option<Draft>,
}

/// A `Project` (has `created`) or an `IntakeForm` becomes a new project.
fn project_from(v: Value, today: NaiveDate) -> Res<Project> {
    if v.get("created").is_some() {
        let mut v = v;
        if v.get("id").is_none() {
            v["id"] = json!("");
        }
        return serde_json::from_value(v).map_err(|e| ApiError::bad(format!("專案內容不對：{e}")));
    }
    let form: IntakeForm = serde_json::from_value(v).map_err(|e| ApiError::bad(format!("表單內容不對：{e}")))?;
    let description = if form.summary.trim().is_empty() { form.description.clone() } else { form.summary.clone() };
    Ok(Project {
        id: String::new(),
        name: form.name.clone(),
        description,
        tags: vec![],
        created: today,
        archived: false,
        order: 0,
        anchors: form.anchors.clone(),
        layout: None,
        starter: None,
        intake: Some(Intake { form, questions: vec![], answers: vec![] }),
    })
}

pub async fn create(State(s): State<Shared>, Body(b): Body<CreateBody>) -> Res<Json<Project>> {
    let mut p = project_from(b.project, today())?;
    if p.name.trim().is_empty() {
        return Err(ApiError::bad("專案要有名稱"));
    }
    p.id = lore_chron::ids::new(lore_chron::ids::PROJECT);
    p.archived = false;
    let draft = b.draft;
    let out = s
        .write(move |store| {
            p.order = store.projects()?.iter().map(|x| x.order).max().map_or(0, |m| m + 1);
            if let Some(d) = &draft {
                for t in &d.tags {
                    if !p.tags.contains(t) {
                        p.tags.push(t.clone());
                    }
                }
                for a in &d.anchors {
                    match p.anchors.iter_mut().find(|x| x.name == a.name) {
                        Some(x) => x.date = a.date,
                        None => p.anchors.push(a.clone()),
                    }
                }
            }
            store.put_project(&p)?;
            if let Some(d) = draft {
                store.put_series_defs(&p.id, &d.series)?;
                store.put_milestones(&p.id, &d.milestones)?;
                store.put_sources(&p.id, &d.sources)?;
                store.put_reminders(&p.id, &d.reminders)?;
            }
            Ok(p)
        })
        .await?;
    Ok(Json(out))
}

pub async fn get_one(State(s): State<Shared>, p: P) -> Res<Json<Value>> {
    let store = s.store()?;
    let pid = p.pid();
    Ok(Json(json!({
        "project": store.project(pid)?,
        "series": store.series_defs(pid)?,
        "milestones": store.milestones(pid)?,
        "sources": store.sources(pid)?,
        "reminders": store.reminders(pid)?,
    })))
}

pub async fn put(State(s): State<Shared>, p: P, Body(mut b): Body<Project>) -> Res<Json<Project>> {
    let pid = p.pid().to_string();
    b.id = pid.clone();
    let out = s
        .write(move |store| {
            store.project(&pid)?;
            store.put_project(&b)?;
            Ok(b)
        })
        .await?;
    Ok(Json(out))
}

pub async fn delete(State(s): State<Shared>, p: P) -> Res<StatusCode> {
    let pid = p.pid().to_string();
    s.write(move |store| store.trash_project(&pid)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ArchiveBody {
    archived: bool,
}

pub async fn archive(State(s): State<Shared>, p: P, Body(b): Body<ArchiveBody>) -> Res<Json<Project>> {
    let pid = p.pid().to_string();
    let out = s
        .write(move |store| {
            let mut x = store.project(&pid)?;
            x.archived = b.archived;
            store.put_project(&x)?;
            Ok(x)
        })
        .await?;
    Ok(Json(out))
}

pub async fn order(State(s): State<Shared>, Body(ids): Body<Vec<String>>) -> Res<StatusCode> {
    if let Some(bad) = ids.iter().find(|i| !lore_chron::ids::valid(i)) {
        return Err(ApiError::bad(format!("編號不對：{bad}")));
    }
    s.write(move |store| {
        for (i, id) in ids.iter().enumerate() {
            let mut x = store.project(id)?;
            if x.order != i as i64 {
                x.order = i as i64;
                store.put_project(&x)?;
            }
        }
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct StarterBody {
    save_as: String,
}

pub async fn save_starter(State(s): State<Shared>, p: P, Body(b): Body<StarterBody>) -> Res<Json<Value>> {
    let (pid, data) = (p.pid().to_string(), s.data.clone());
    let id = s.write_with(false, move |store| starters::save(store, &data, &pid, &b.save_as).map_err(|e| lore_chron::Error::Invalid(e.body["error"].as_str().unwrap_or("存不了範例").to_string()))).await?;
    Ok(Json(json!({ "starter": id })))
}

pub async fn starters(State(s): State<Shared>) -> Res<Json<Vec<starters::StarterCard>>> {
    let dirs = starters::dirs(&s.data, s.home.as_ref());
    let all = lore_chron::store::Store::starters(&dirs)?;
    Ok(Json(all.iter().map(starters::card).collect()))
}
