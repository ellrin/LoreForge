//! `/api/projects*` and `/api/starters`.

use crate::api::*;
use crate::{Shared, starters};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use lore_chron::llm::Draft;
use lore_chron::types::*;
use lore_chron::rows::{ProgressRow, rows_of};
use super::overview;
use lore_chron::starter::FromStarter;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize)]
pub struct ProjectCard {
    pub project: Project,
    pub top: Vec<ProgressRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overview: Option<overview::Overview>,
}

/// The three rows a project card shows: urgent first (overdue, behind, on track, none), then
/// the nearest deadline; finished ones only when nothing else is left.
pub fn top(rows: &[ProgressRow], n: usize) -> Vec<ProgressRow> {
    let urgency = |r: &ProgressRow| match r.value.state {
        Some(DeadlineState::Overdue) => 0,
        Some(DeadlineState::Behind) => 1,
        Some(DeadlineState::OnTrack) => 2,
        None => 3,
        Some(DeadlineState::Done) => 4,
    };
    let mut open: Vec<&ProgressRow> = rows.iter().filter(|r| r.value.pct < 100.0 && r.value.state != Some(DeadlineState::Done)).collect();
    open.sort_by_key(|r| (urgency(r), r.value.due.is_none(), r.value.due));
    let mut out: Vec<ProgressRow> = open.into_iter().take(n).cloned().collect();
    if out.len() < n {
        out.extend(rows.iter().filter(|r| r.value.pct >= 100.0 || r.value.state == Some(DeadlineState::Done)).take(n - out.len()).cloned());
    }
    out
}

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    overview: bool,
}

pub async fn list(State(s): State<Shared>, Q(query): Q<ListQuery>) -> Res<Json<Vec<ProjectCard>>> {
    let store = s.store()?;
    let today = today();
    let mut ps: Vec<Project> = store.projects()?.into_iter().filter(|p| !p.archived).collect();
    ps.sort_by(|a, b| (a.created, &a.id).cmp(&(b.created, &b.id)));
    let cards = ps
        .into_iter()
        .map(|project| {
            let milestones = store.milestones(&project.id).map_err(|e| {
                eprintln!("ch-server: progress of {}: {e}", project.id);
            }).ok();
            let ms = milestones.as_deref();
            let found = rows_of(&store, &project.id, s.lore(), today, ms.unwrap_or_default(), &project.anchors);
            let overview = query.overview.then(|| overview::summary(&store, &project.id, today, ms, &found));
            ProjectCard { top: top(&found, 3), project, overview }
        })
        .collect();
    Ok(Json(cards))
}

#[derive(Deserialize)]
pub struct CreateBody {
    /// Blank project: the intake form, with `draft` the model's proposal when there is one.
    #[serde(default)]
    project: Option<IntakeForm>,
    #[serde(default)]
    draft: Option<Draft>,
    /// From a starter: its id and the form the author filled in.
    #[serde(default)]
    starter: Option<String>,
    #[serde(default)]
    form: Option<FromStarter>,
    /// Optional local folders chosen during creation; bound to empty folder/reader milestones.
    #[serde(default)]
    folders: Vec<String>,
}

/// The new project, plus `ids`: starter ids -> the new ids (empty for a blank project).
fn created_json(p: &Project, ids: Value) -> Value {
    let mut v = serde_json::to_value(p).unwrap_or_default();
    v["ids"] = ids;
    v
}

pub async fn create(State(s): State<Shared>, Body(b): Body<CreateBody>) -> Res<Json<Value>> {
    let today = today();
    if let Some(id) = b.starter {
        let form = b.form.ok_or_else(|| ApiError::bad("缺少 form"))?;
        if form.name.trim().is_empty() {
            return Err(ApiError::bad("專案要有名稱"));
        }
        let dir = starters::find(&s.data, s.home.as_ref(), &id)?;
        let first_folder = b.folders.into_iter().find(|f| !f.trim().is_empty());
        let out = s
            .write(move |store| {
                let c = lore_chron::starter::create_from(store, &dir, &form, today)?;
                if let Some(folder) = first_folder {
                    let mut ms = store.milestones(&c.project.id)?;
                    let mut changed = false;
                    for m in &mut ms {
                        match &mut m.progress {
                            Progress::Folder { path, .. } if path.trim().is_empty() => {
                                *path = folder.clone();
                                changed = true;
                            }
                            Progress::Reader { folder: rf, papers } if papers.is_empty() && rf.as_deref().map(str::trim).unwrap_or("").is_empty() => {
                                *rf = Some(folder.clone());
                                changed = true;
                            }
                            _ => {}
                        }
                    }
                    if changed {
                        store.put_milestones(&c.project.id, &ms)?;
                    }
                }
                Ok(c)
            })
            .await?;
        return Ok(Json(created_json(&out.project, serde_json::to_value(&out.ids).unwrap_or_default())));
    }
    let form = b.project.ok_or_else(|| ApiError::bad("缺少 project"))?;
    if form.name.trim().is_empty() {
        return Err(ApiError::bad("專案要有名稱"));
    }
    let description = if form.summary.trim().is_empty() { form.description.clone() } else { form.summary.clone() };
    let mut p = Project {
        id: lore_chron::ids::new(lore_chron::ids::PROJECT),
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
    };
    let draft = b.draft;
    let out = s
        .write(move |store| {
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
    Ok(Json(created_json(&out, json!({}))))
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



#[derive(Serialize)]
pub struct StarterCard {
    id: String,
    title: String,
    blurb: String,
    anchors: Vec<Value>,
}

pub async fn starters(State(s): State<Shared>) -> Res<Json<Vec<StarterCard>>> {
    let all = lore_chron::store::Store::starters(&starters::dirs(&s.data, s.home.as_ref()))?;
    Ok(Json(
        all.into_iter()
            .map(|st| StarterCard {
                anchors: lore_chron::starter::anchors_of(&st.dir).unwrap_or_default().into_iter().map(|(name, required)| json!({ "name": name, "required": required })).collect(),
                id: st.id,
                title: st.title,
                blurb: st.blurb,
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_chron::types::ProgressValue;

    #[test]
    fn top_prefers_urgent_rows() {
        let row = |id: &str, pct: f64, st: Option<DeadlineState>| ProgressRow {
            milestone: id.into(),
            title: id.into(),
            parent: None,
            value: ProgressValue { pct, detail: String::new(), state: st, due: None, known: true },
        };
        let rows = vec![row("a", 100.0, Some(DeadlineState::Done)), row("b", 10.0, None), row("c", 5.0, Some(DeadlineState::Overdue)), row("d", 5.0, Some(DeadlineState::Behind))];
        let ids: Vec<String> = top(&rows, 3).into_iter().map(|r| r.milestone).collect();
        assert_eq!(ids, ["c", "d", "b"]);
    }
}
