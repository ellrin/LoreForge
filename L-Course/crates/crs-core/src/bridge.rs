//! Tier-1 Cross-App Bridges (`M08`) — Direct frozen-contract integration with
//! `lore-chron`, `kb-core` (L-Brain), `lore-know`, `L-Paper` (book handoff), and `L-Reader`.
//!
//! Strict Frozen-Contract Rules:
//! - `lore-chron`: never modify `types.rs` / `Progress` enum; always take `Store::lock(2000)` and
//!   write standard `Entry { origin: Origin::App, refs: ["lore-crs://..."] }`.
//! - `kb-core`: never alter its `Intervals` state machine; map due/stale cards into alert bounties
//!   and write recalls with `via: Some("lorecourse")`, linking via `Node.external`.
//! - `L-Paper`: bidirectional handoff payload targeting `POST /api/book/setup` without merging apps.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{Duration as ChronoDuration, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use kb_core::{KnowledgeBase, KbOptions, Outcome, State as KbState};
use lore_chron::ids;
use lore_chron::store::Store as ChronStore;
use lore_chron::types::{
    Aggregate as ChronAggregate, Anchor as ChronAnchor, CheckItem as ChronCheckItem,
    Deadline as ChronDeadline, Entry as ChronEntry, Intake as ChronIntake,
    IntakeForm as ChronIntakeForm, LoreQuery as ChronLoreQuery, Milestone as ChronMilestone,
    Origin as ChronOrigin, Period as ChronPeriod, Progress as ChronProgress,
    Project as ChronProject, SeriesDef as ChronSeriesDef, SeriesKind as ChronSeriesKind,
    Value as ChronValue,
};

use crate::schema::AlertBuildingSummary;

/// The course's own L-Chron project (made by 排進 L-Chron), when there is one.
pub fn course_project(store: &ChronStore, district_id: &str) -> Option<ChronProject> {
    let domain = format!("domain:{district_id}");
    store.projects().ok()?.into_iter().find(|p| !p.archived && p.tags.iter().any(|t| t == "l-course") && p.tags.contains(&domain))
}

/// What was really done today, into the course's plan in L-Chron: one record with the minutes it
/// took, and the step ticked. `Ok(None)` = this course has no plan there, nothing is written.
pub fn note_chron_progress(chron_root: &Path, district_id: &str, step_id: &str, text: &str, minutes: Option<f64>) -> Result<Option<String>, String> {
    if !chron_root.is_dir() {
        return Ok(None);
    }
    let store = ChronStore::open(chron_root).map_err(|e| format!("開啟 L-Chron 失敗: {e}"))?;
    let Some(project) = course_project(&store, district_id) else { return Ok(None) };
    let _lock = store.lock(2000).map_err(|e| format!("L-Chron 寫入鎖逾時: {e}"))?;
    let now = Local::now();
    let mut milestones = store.milestones(&project.id).map_err(|e| format!("讀取 L-Chron 里程碑失敗: {e}"))?;
    let tag = format!("stage:{step_id}");
    let mut ticked = None;
    if let Some(m) = milestones.iter_mut().find(|m| m.tags.contains(&tag)) {
        if let ChronProgress::Checklist { items } = &mut m.progress {
            items.iter_mut().for_each(|i| i.done = true);
        }
        ticked = Some(m.id.clone());
    }
    if ticked.is_some() {
        store.put_milestones(&project.id, &milestones).map_err(|e| format!("寫入 L-Chron 里程碑失敗: {e}"))?;
    }
    let mut values = BTreeMap::new();
    if let Some(mins) = minutes.filter(|m| m.is_finite() && *m >= 0.5)
        && let Some(def) = store.series_defs(&project.id).ok().and_then(|d| d.into_iter().find(|d| d.unit == "分鐘"))
    {
        values.insert(def.id, ChronValue::Number(mins.round().min(600.0)));
    }
    let entry = ChronEntry {
        id: ids::new(ids::ENTRY),
        date: now.date_naive(),
        time: Some(now.time()),
        text: text.to_string(),
        tags: vec!["l-course".into(), format!("district:{district_id}")],
        refs: vec![format!("lore-crs://district/{district_id}/stage/{step_id}")],
        milestone: ticked,
        values,
        origin: ChronOrigin::App,
    };
    store.put_entry(&project.id, &entry).map_err(|e| format!("寫入 L-Chron 紀錄失敗: {e}"))?;
    Ok(Some(entry.id))
}

/// Ensures an L-Chron project exists for a learning district and appends one `Origin::App` entry
/// under `Store::lock(2000)`. Works even when L-Chron desktop app is closed!
pub fn record_chron_learning_entry(
    chron_root: &Path,
    project_id: &str,
    project_name: &str,
    district_id: &str,
    stage_id: &str,
    summary_text: &str,
    minutes_spent: Option<f64>,
) -> Result<String, String> {
    let store = ChronStore::open(chron_root).map_err(|e| format!("開啟 L-Chron 失敗: {e}"))?;
    let _lock = store.lock(2000).map_err(|e| format!("L-Chron 寫入鎖逾時: {e}"))?;

    let today: NaiveDate = Local::now().date_naive();
    if store.project(project_id).is_err() {
        let proj = ChronProject {
            id: project_id.to_string(),
            name: project_name.to_string(),
            description: format!("由 L-Course 數位學院自動串接（特區：{district_id}）"),
            tags: vec!["l-course".into(), format!("domain:{district_id}")],
            created: today,
            archived: false,
            order: 0,
            anchors: vec![],
            layout: None,
            starter: None,
            intake: None,
        };
        store.put_project(&proj).map_err(|e| format!("建立 L-Chron 專案失敗: {e}"))?;
    }

    let eid = ids::new(ids::ENTRY);
    let mut values = BTreeMap::new();
    if let Some(mins) = minutes_spent
        && mins.is_finite()
        && mins > 0.0
    {
        values.insert("s_course_minutes".into(), ChronValue::Number(mins));
    }
    let entry = ChronEntry {
        id: eid.clone(),
        date: today,
        time: Some(Local::now().time()),
        text: summary_text.to_string(),
        tags: vec!["l-course".into(), format!("district:{district_id}")],
        refs: vec![format!("lore-crs://district/{district_id}/stage/{stage_id}")],
        milestone: None,
        values,
        origin: ChronOrigin::App,
    };
    store.put_entry(project_id, &entry).map_err(|e| format!("寫入 L-Chron 紀錄失敗: {e}"))?;
    Ok(eid)
}

/// Reads due or stale cards from a mounted `KnowledgeBase` and turns them into
/// L-Course Alert Bounty buildings (zero writes, read-only scan).
pub fn due_brain_cards_to_alerts(kb: &KnowledgeBase, default_district: &str, limit: u32) -> Result<Vec<AlertBuildingSummary>, String> {
    let due = kb.due(limit).map_err(|e| format!("讀取 L-Brain 到期卡片失敗: {e}"))?;
    let mut alerts = Vec::with_capacity(due.len());
    for card in due {
        let district = card.domains.first().cloned().unwrap_or_else(|| default_district.to_string());
        alerts.push(AlertBuildingSummary {
            district_id: district.clone(),
            building_id: format!("bldg-kb-{}", card.id),
            title: format!("記憶警報：{}", card.title),
            deep_link: format!("lore-crs://district/{district}/alert/{}", card.id),
        });
    }
    Ok(alerts)
}

/// Records a completed Alert Bounty back into `kb-core` using standard `Outcome` (`via: "lorecourse"`).
/// Respects L-Brain's native `Intervals` state machine without mutating internal schedules directly.
pub fn record_brain_recall(kb: &mut KnowledgeBase, node_id: &str, remembered: bool) -> Result<(KbState, u32), String> {
    let outcome = if remembered { Outcome::Remembered } else { Outcome::Forgot };
    let res = kb
        .recall(node_id, outcome, Some("lorecourse"))
        .map_err(|e| format!("回寫 L-Brain 複習失敗: {e}"))?;
    Ok((res.progress.state, res.progress.streak))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperBookHandoff {
    pub title: String,
    pub district_id: String,
    pub keywords: Vec<String>,
    pub reader_paper_shas: Vec<String>,
    /// L-Brain cards of this course.
    #[serde(default)]
    pub card_ids: Vec<String>,
    #[serde(default)]
    pub manual_markdown_outline: String,
}

/// Builds a `L-Paper` `/api/book/setup` compatible JSON payload for one-click Field Manual -> Book export.
pub fn build_paper_book_payload(handoff: &PaperBookHandoff) -> Value {
    let sources: Vec<Value> = handoff
        .reader_paper_shas
        .iter()
        .map(|sha| json!({ "kind": "lr", "sha": sha }))
        .collect();
    json!({
        "title": handoff.title,
        "sources": sources,
        "keywords": handoff.keywords,
        "cards": handoff.card_ids,
        // the cards are the learner's already
        "make_cards": false
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChronStudyPlanStage {
    pub stage_id: String,
    pub title: String,
    #[serde(default)]
    pub concepts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChronStudyPlanRequest {
    pub district_id: String,
    pub title: String,
    pub stages: Vec<ChronStudyPlanStage>,
    /// Optional target deadline (`YYYY-MM-DD`). When `None`, creates a zero-pressure self-paced project.
    #[serde(default)]
    pub target_deadline: Option<NaiveDate>,
    #[serde(default)]
    pub brain_domain: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChronScheduleItem {
    pub milestone_id: String,
    pub title: String,
    pub suggested_date: Option<NaiveDate>,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChronStudyPlanSummary {
    pub project_id: String,
    pub project_name: String,
    pub has_deadline: bool,
    pub target_deadline: Option<NaiveDate>,
    pub milestone_count: usize,
    pub schedule: Vec<ChronScheduleItem>,
    pub chron_deep_link: String,
}

/// One-click Course -> L-Chron Project & Study Schedule generator.
/// Respects L-Chron's frozen `Project`, `SeriesDef`, and `Milestone` contracts without modifying `types.rs`.
/// - When `target_deadline` is `Some(date)`, adds a `課程目標日` Anchor and spaces stage milestones evenly
///   across `[today, date - review_buffer]`, appending a final review milestone right at `date`.
/// - When `target_deadline` is `None`, creates a self-paced milestone tree with `deadline: None`.
///
/// A course has one plan: asked again, the plan that is there comes back unchanged.
pub fn create_chron_study_plan(
    chron_root: &Path,
    req: &ChronStudyPlanRequest,
) -> Result<ChronStudyPlanSummary, String> {
    if req.stages.is_empty() {
        return Err("課程至少需要一個階段才能建立 L-Chron 計畫".into());
    }
    let store = ChronStore::open(chron_root).map_err(|e| format!("開啟 L-Chron 失敗: {e}"))?;
    let _lock = store.lock(2000).map_err(|e| format!("L-Chron 寫入鎖逾時: {e}"))?;

    if let Some(p) = course_project(&store, &req.district_id) {
        let ms = store.milestones(&p.id).unwrap_or_default();
        let schedule: Vec<ChronScheduleItem> = ms
            .iter()
            .filter(|m| m.parent.is_some())
            .map(|m| ChronScheduleItem {
                milestone_id: m.id.clone(),
                title: m.title.clone(),
                suggested_date: match &m.deadline {
                    Some(ChronDeadline::Date { date }) => Some(*date),
                    _ => None,
                },
                kind: if m.tags.iter().any(|t| t == "review") { "review" } else if m.tags.iter().any(|t| t == "l-brain") { "brain" } else { "stage" }.into(),
            })
            .collect();
        let deadline = p.anchors.first().map(|a| a.date);
        return Ok(ChronStudyPlanSummary {
            chron_deep_link: format!("lore-ch://project/{}", p.id),
            project_id: p.id,
            project_name: p.name,
            has_deadline: deadline.is_some(),
            target_deadline: deadline,
            milestone_count: ms.len(),
            schedule,
        });
    }

    let today: NaiveDate = Local::now().date_naive();
    let pid = ids::new(ids::PROJECT);
    let anchors = req
        .target_deadline
        .map(|d| vec![ChronAnchor { name: "課程目標日".into(), date: d }])
        .unwrap_or_default();

    let project = ChronProject {
        id: pid.clone(),
        name: format!("{} 學習計畫", req.title),
        description: format!(
            "由 L-Course 特區「{}」一鍵產生的學習排程（{} 關）",
            req.title,
            req.stages.len()
        ),
        tags: vec!["l-course".into(), format!("domain:{}", req.district_id)],
        created: today,
        archived: false,
        order: 0,
        anchors: anchors.clone(),
        layout: None,
        starter: Some("l-course-syllabus".into()),
        intake: Some(ChronIntake {
            form: ChronIntakeForm {
                name: format!("{} 學習計畫", req.title),
                summary: format!("從 L-Course 自動轉入 {} 個學習階段", req.stages.len()),
                has_deadline: req.target_deadline.is_some(),
                deadline: req.target_deadline,
                anchors,
                description: format!("來源特區：lore-crs://district/{}", req.district_id),
            },
            questions: vec![],
            answers: vec![],
        }),
    };
    store
        .put_project(&project)
        .map_err(|e| format!("建立 L-Chron 專案失敗: {e}"))?;

    // Register a weekly study-minutes tracking series.
    let sid_minutes = ids::new(ids::SERIES);
    let series_defs = vec![ChronSeriesDef {
        id: sid_minutes,
        name: "每週學習分鐘數".into(),
        unit: "分鐘".into(),
        kind: ChronSeriesKind::Count,
        period: ChronPeriod::Week,
        aggregate: ChronAggregate::Sum,
        tags: vec!["l-course".into(), format!("district:{}", req.district_id)],
    }];
    store
        .put_series_defs(&pid, &series_defs)
        .map_err(|e| format!("建立 L-Chron 序列失敗: {e}"))?;

    // Compute optional evenly spaced target dates when a deadline is given.
    let total_stages = req.stages.len();
    let total_days = req
        .target_deadline
        .map(|d| (d - today).num_days().max(total_stages as i64))
        .unwrap_or(0);
    // Reserve ~15% (at least 1 day when deadline >= stages + 2) for final FSRS consolidation.
    let review_buffer = if req.target_deadline.is_some() && total_days >= (total_stages as i64 + 2) {
        ((total_days as f64) * 0.15).round().max(1.0) as i64
    } else {
        0
    };
    let usable_days = (total_days - review_buffer).max(1);

    let root_mid = ids::new(ids::MILESTONE);
    let mut milestones = Vec::new();
    let mut schedule = Vec::new();

    milestones.push(ChronMilestone {
        id: root_mid.clone(),
        parent: None,
        title: format!("{} 完整通關", req.title),
        tags: vec!["l-course".into(), format!("district:{}", req.district_id)],
        start: Some(today),
        created: today,
        deadline: req.target_deadline.map(|date| ChronDeadline::Date { date }),
        weight: 1.0,
        order: 0,
        done_at: None,
        progress: ChronProgress::Children,
    });

    for (idx, st) in req.stages.iter().enumerate() {
        let mid = ids::new(ids::MILESTONE);
        let suggested_date = req.target_deadline.map(|_| {
            let step_days = (((idx + 1) as f64 / (total_stages as f64)) * (usable_days as f64)).round() as i64;
            today + ChronoDuration::days(step_days.max(1))
        });

        let checklist_items: Vec<ChronCheckItem> = if st.concepts.is_empty() {
            vec![ChronCheckItem {
                text: format!("完成「{}」實作檢核", st.title),
                done: false,
            }]
        } else {
            st.concepts
                .iter()
                .map(|c| ChronCheckItem {
                    text: format!("掌握概念：{c}"),
                    done: false,
                })
                .collect()
        };

        milestones.push(ChronMilestone {
            id: mid.clone(),
            parent: Some(root_mid.clone()),
            title: format!("{:02}. {}", idx + 1, st.title),
            tags: vec![
                "l-course".into(),
                format!("stage:{}", st.stage_id),
            ],
            start: Some(today),
            created: today,
            deadline: suggested_date.map(|date| ChronDeadline::Date { date }),
            weight: 1.0,
            order: (idx + 1) as i64,
            done_at: None,
            progress: ChronProgress::Checklist {
                items: checklist_items,
            },
        });

        schedule.push(ChronScheduleItem {
            milestone_id: mid,
            title: format!("{:02}. {}", idx + 1, st.title),
            suggested_date,
            kind: "stage".into(),
        });
    }

    if let Some(deadline) = req.target_deadline {
        let rev_mid = ids::new(ids::MILESTONE);
        milestones.push(ChronMilestone {
            id: rev_mid.clone(),
            parent: Some(root_mid.clone()),
            title: "總複習與裸考實戰檢核".into(),
            tags: vec!["l-course".into(), "review".into()],
            start: Some(today),
            created: today,
            deadline: Some(ChronDeadline::Date { date: deadline }),
            weight: 1.0,
            order: (total_stages + 1) as i64,
            done_at: None,
            progress: ChronProgress::Checklist {
                items: vec![
                    ChronCheckItem { text: "完成全部紅警概念複習（FSRS 記憶穩定）".into(), done: false },
                    ChronCheckItem { text: "零認知義體裸考通關".into(), done: false },
                ],
            },
        });
        schedule.push(ChronScheduleItem {
            milestone_id: rev_mid,
            title: "總複習與裸考實戰檢核".into(),
            suggested_date: Some(deadline),
            kind: "review".into(),
        });
    }

    if let Some(domain) = &req.brain_domain {
        let brain_mid = ids::new(ids::MILESTONE);
        milestones.push(ChronMilestone {
            id: brain_mid.clone(),
            parent: Some(root_mid),
            title: format!("L-Brain 記憶卡掌握度（{domain}）"),
            tags: vec!["l-course".into(), "l-brain".into()],
            start: Some(today),
            created: today,
            deadline: req.target_deadline.map(|date| ChronDeadline::Date { date }),
            weight: 1.0,
            order: (total_stages + 2) as i64,
            done_at: None,
            progress: ChronProgress::Brain {
                query: ChronLoreQuery {
                    tags: vec![domain.clone()],
                },
            },
        });
        schedule.push(ChronScheduleItem {
            milestone_id: brain_mid,
            title: format!("L-Brain 記憶卡掌握度（{domain}）"),
            suggested_date: req.target_deadline,
            kind: "brain".into(),
        });
    }

    store
        .put_milestones(&pid, &milestones)
        .map_err(|e| format!("寫入 L-Chron 里程碑失敗: {e}"))?;

    Ok(ChronStudyPlanSummary {
        chron_deep_link: format!("lore-ch://project/{pid}"),
        project_id: pid,
        project_name: project.name,
        has_deadline: req.target_deadline.is_some(),
        target_deadline: req.target_deadline,
        milestone_count: milestones.len(),
        schedule,
    })
}

/// Helper to open an isolated personal `KnowledgeBase` directory (used by server & tests).
pub fn open_kb_space(kb_dir: &Path, member: &str) -> Result<KnowledgeBase, String> {
    let mut spaces = kb_core::lore_store::Spaces::new();
    spaces.mount(kb_dir).map_err(|e| format!("掛載 Space 失敗: {e}"))?;
    KnowledgeBase::open(spaces, member, KbOptions::default()).map_err(|e| format!("開啟 KnowledgeBase 失敗: {e}"))
}

// ── M3-A Anti-Spam Fixed-Key Writebacks (L-Brain Program+Concept & L-Chron Program+Date) ──

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrainWritebackReport {
    pub created_or_pending: Vec<String>,
    pub updated_familiarity: Vec<String>,
    pub deferred_to_chapter: Vec<String>,
    pub skipped_unchecked: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptWritebackInput {
    pub term: String,
    pub summary: String,
    pub check_passed: bool,
    pub remembered: bool,
}

/// Idempotent L-Brain writeback with fixed key `Program+Concept`:
/// - Unchecked concepts (`check_passed == false`) are NEVER written.
/// - Existing cards matching `external { app: "lorecourse", key: program_concept_key }` or same title
///   ONLY update familiarity via `kb.recall(..., via: "lorecourse")` (zero duplicates!).
/// - New concepts are capped at `max_new_per_lesson` (default 3); excess go to `deferred_to_chapter`.
pub fn sync_program_concepts_to_brain(
    kb: &mut KnowledgeBase,
    space_id: &str,
    program_id: &str,
    domain: &str,
    inputs: &[ConceptWritebackInput],
    max_new_per_lesson: usize,
) -> Result<BrainWritebackReport, String> {
    use kb_core::{NodeFields, node::External};

    let mut report = BrainWritebackReport {
        created_or_pending: vec![],
        updated_familiarity: vec![],
        deferred_to_chapter: vec![],
        skipped_unchecked: vec![],
    };

    let existing_summaries = kb
        .list(&kb_core::Filter::default())
        .map_err(|e| format!("讀取 L-Brain 卡片失敗: {e}"))?;
    let mut existing_nodes: Vec<kb_core::Node> = existing_summaries
        .iter()
        .filter_map(|s| kb.node(&s.id).ok().map(|(_, n)| n))
        .collect();

    for item in inputs {
        if item.term.trim().is_empty() {
            continue;
        }
        if !item.check_passed {
            report.skipped_unchecked.push(item.term.clone());
            continue;
        }
        let fixed_key = crate::learning::program_concept_key(program_id, &item.term);
        let found = existing_nodes.iter().find(|n| {
            n.external
                .iter()
                .any(|e| e.app == "lorecourse" && e.key == fixed_key)
                || crate::learning::same_term(&n.title, &item.term)
        });

        if let Some(node) = found {
            let _ = record_brain_recall(kb, &node.id, item.remembered)?;
            report.updated_familiarity.push(item.term.clone());
            continue;
        }

        if report.created_or_pending.len() >= max_new_per_lesson {
            report.deferred_to_chapter.push(item.term.clone());
            continue;
        }

        let created = kb
            .create(
                space_id,
                NodeFields {
                    kind: Some("concept".into()),
                    title: Some(item.term.clone()),
                    summary: Some(item.summary.clone()),
                    domains: Some(vec![domain.to_string()]),
                    external: Some(vec![External {
                        app: "lorecourse".into(),
                        key: fixed_key,
                    }]),
                    ..Default::default()
                },
                Some("lorecourse"),
            )
            .map_err(|e| format!("建立 L-Brain 概念卡失敗: {e}"))?;
        let _ = record_brain_recall(kb, &created.id, item.remembered)?;
        existing_nodes.push(created);
        report.created_or_pending.push(item.term.clone());
    }

    Ok(report)
}

/// Canonical fixed tag for L-Chron daily anti-spam aggregation synced with M0 contract:
/// `lorecourse:chron:<program_id>::<YYYY-MM-DD>`.
pub fn chron_program_day_tag(program_id: &str, date: NaiveDate) -> String {
    crate::schema::format_chron_writeback_key(program_id, &date.to_string())
}

/// Idempotent L-Chron daily writeback with fixed key `Program+Date`:
/// At most ONE entry per `(program_id, date)` — repeated lessons on the same day update
/// and accumulate minutes & bullet details into that day's single entry instead of spamming!
pub fn record_chron_daily_program_entry(
    chron_root: &Path,
    program_id: &str,
    program_title: &str,
    date: NaiveDate,
    lesson_id: &str,
    detail_line: &str,
    minutes_spent: Option<f64>,
) -> Result<(String, bool), String> {
    let store = ChronStore::open(chron_root).map_err(|e| format!("開啟 L-Chron 失敗: {e}"))?;
    let _lock = store.lock(2000).map_err(|e| format!("L-Chron 寫入鎖逾時: {e}"))?;

    let project_id = match course_project(&store, program_id) {
        Some(p) => p.id,
        None => {
            let pid = ids::new(ids::PROJECT);
            let proj = ChronProject {
                id: pid.clone(),
                name: program_title.to_string(),
                description: format!("L-Course 學程學習紀錄（{program_id}）"),
                tags: vec!["l-course".into(), format!("domain:{program_id}")],
                created: date,
                archived: false,
                order: 0,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            };
            store
                .put_project(&proj)
                .map_err(|e| format!("建立 L-Chron 專案失敗: {e}"))?;
            pid
        }
    };

    let day_tag = chron_program_day_tag(program_id, date);
    let ref_link = format!("lore-crs://program/{program_id}/lesson/{lesson_id}");
    let existing = store
        .entries(&project_id, date, date)
        .unwrap_or_default()
        .into_iter()
        .find(|e| e.date == date && e.tags.contains(&day_tag));

    let added_mins = minutes_spent
        .filter(|m| m.is_finite() && *m > 0.0)
        .map(|m| m.round().min(600.0))
        .unwrap_or(0.0);

    let (mut entry, updated_existing) = if let Some(mut prev) = existing {
        if !prev.text.contains(detail_line) {
            if !prev.text.is_empty() {
                prev.text.push('\n');
            }
            prev.text.push_str(detail_line);
        }
        if !prev.refs.contains(&ref_link) {
            prev.refs.push(ref_link);
        }
        if added_mins > 0.0 {
            let cur = match prev.values.get("s_course_minutes") {
                Some(ChronValue::Number(n)) => *n,
                _ => 0.0,
            };
            prev.values.insert(
                "s_course_minutes".into(),
                ChronValue::Number((cur + added_mins).min(1440.0)),
            );
        }
        (prev, true)
    } else {
        let mut values = BTreeMap::new();
        if added_mins > 0.0 {
            values.insert("s_course_minutes".into(), ChronValue::Number(added_mins));
        }
        (
            ChronEntry {
                id: ids::new(ids::ENTRY),
                date,
                time: Some(Local::now().time()),
                text: detail_line.to_string(),
                tags: vec!["l-course".into(), format!("program:{program_id}"), day_tag],
                refs: vec![ref_link],
                milestone: None,
                values,
                origin: ChronOrigin::App,
            },
            false,
        )
    };

    entry.origin = ChronOrigin::App;
    store
        .put_entry(&project_id, &entry)
        .map_err(|e| format!("寫入 L-Chron 每日彙整紀錄失敗: {e}"))?;
    Ok((entry.id, updated_existing))
}

/// Record a milestone in L-Chron ONLY when a sub-course or whole Program finishes (idempotent by tag).
pub fn record_chron_completion_milestone(
    chron_root: &Path,
    program_id: &str,
    program_title: &str,
    completion_key: &str,
    milestone_title: &str,
    date: NaiveDate,
) -> Result<(String, bool), String> {
    let store = ChronStore::open(chron_root).map_err(|e| format!("開啟 L-Chron 失敗: {e}"))?;
    let _lock = store.lock(2000).map_err(|e| format!("L-Chron 寫入鎖逾時: {e}"))?;

    let project_id = match course_project(&store, program_id) {
        Some(p) => p.id,
        None => {
            let pid = ids::new(ids::PROJECT);
            let proj = ChronProject {
                id: pid.clone(),
                name: program_title.to_string(),
                description: format!("L-Course 學程學習紀錄（{program_id}）"),
                tags: vec!["l-course".into(), format!("domain:{program_id}")],
                created: date,
                archived: false,
                order: 0,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            };
            store
                .put_project(&proj)
                .map_err(|e| format!("建立 L-Chron 專案失敗: {e}"))?;
            pid
        }
    };

    let tag = format!("complete:{completion_key}");
    let mut milestones = store.milestones(&project_id).unwrap_or_default();
    if let Some(existing) = milestones.iter().find(|m| m.tags.contains(&tag)) {
        return Ok((existing.id.clone(), false));
    }

    let mid = ids::new(ids::MILESTONE);
    let order = (milestones.len() as i64) + 1;
    milestones.push(ChronMilestone {
        id: mid.clone(),
        parent: None,
        title: milestone_title.to_string(),
        tags: vec!["l-course".into(), format!("program:{program_id}"), tag],
        start: Some(date),
        created: date,
        deadline: None,
        weight: 1.0,
        order,
        done_at: Some(date),
        progress: ChronProgress::Checklist {
            items: vec![ChronCheckItem {
                text: format!("完成 {milestone_title}"),
                done: true,
            }],
        },
    });
    store
        .put_milestones(&project_id, &milestones)
        .map_err(|e| format!("寫入 L-Chron 完成里程碑失敗: {e}"))?;
    Ok((mid, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_core::{NodeFields, node::External};
    use tempfile::TempDir;

    #[test]
    fn tier1_chron_bridge_writes_valid_frozen_entry_without_running_lchron() {
        let dir = TempDir::new().unwrap();
        let pid = ids::new(ids::PROJECT);
        let eid = record_chron_learning_entry(
            dir.path(),
            &pid,
            "K8s 數位學院專訓",
            "k8s-campaign",
            "k8s-07",
            "完成 ReplicaSet 自癒關卡",
            Some(25.0),
        )
        .unwrap();
        assert!(ids::valid(&eid));

        let store = ChronStore::open(dir.path()).unwrap();
        let loaded = store.entry(&pid, &eid).unwrap();
        assert_eq!(loaded.origin, ChronOrigin::App);
        assert_eq!(loaded.refs, vec!["lore-crs://district/k8s-campaign/stage/k8s-07"]);
    }

    #[test]
    fn tier1_kb_bridge_binds_external_key_and_recalls_via_lorecourse() {
        let dir = TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("space.toml"),
            "id = \"personal\"\nname = \"Personal\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n",
        )
        .unwrap();
        let mut kb = open_kb_space(dir.path(), "ellrin").unwrap();
        let node = kb
            .create(
                "personal",
                NodeFields {
                    kind: Some("concept".into()),
                    title: Some("Endpoints".into()),
                    domains: Some(vec!["kubernetes".into()]),
                    external: Some(vec![External { app: "lorecourse".into(), key: "k8s-campaign|endpoints".into() }]),
                    ..Default::default()
                },
                Some("lorecourse"),
            )
            .unwrap();
        let (state, _streak) = record_brain_recall(&mut kb, &node.id, true).unwrap();
        assert_eq!(state, KbState::Learning);
        let progress = kb.progress(&node.id).unwrap().unwrap();
        assert!(progress.log.iter().any(|e| e.via.as_deref() == Some("lorecourse")));
    }

    #[test]
    fn course_creates_chron_study_plan_with_and_without_deadline() {
        let dir = TempDir::new().unwrap();
        let today = Local::now().date_naive();
        let deadline = today + ChronoDuration::days(21);

        // 1. With optional deadline: evenly spaced stage dates + final review milestone + L-Brain tracker
        let with_dl = create_chron_study_plan(
            dir.path(),
            &ChronStudyPlanRequest {
                district_id: "robotics-control".into(),
                title: "機器人控制特區".into(),
                stages: vec![
                    ChronStudyPlanStage {
                        stage_id: "rob-01".into(),
                        title: "關節與自由度站".into(),
                        concepts: vec!["DoF".into(), "Forward Kinematics".into()],
                    },
                    ChronStudyPlanStage {
                        stage_id: "rob-02".into(),
                        title: "回饋阻尼實驗室".into(),
                        concepts: vec!["PID".into()],
                    },
                    ChronStudyPlanStage {
                        stage_id: "rob-03".into(),
                        title: "動力學組裝工坊".into(),
                        concepts: vec!["Gravity Compensation".into()],
                    },
                ],
                target_deadline: Some(deadline),
                brain_domain: Some("robotics-control".into()),
            },
        )
        .unwrap();

        assert!(with_dl.has_deadline);
        assert_eq!(with_dl.target_deadline, Some(deadline));
        assert_eq!(with_dl.milestone_count, 6); // root + 3 stages + 1 final review + 1 brain tracker
        let store = ChronStore::open(dir.path()).unwrap();
        let saved_ms = store.milestones(&with_dl.project_id).unwrap();
        assert_eq!(saved_ms.len(), 6);
        // Verify suggested dates are strictly non-decreasing and never exceed deadline
        let stage_dates: Vec<NaiveDate> = with_dl
            .schedule
            .iter()
            .filter_map(|s| s.suggested_date)
            .collect();
        assert!(stage_dates.windows(2).all(|w| w[0] <= w[1]));
        assert!(stage_dates.iter().all(|&d| d <= deadline));

        // 2. Without deadline: self-paced zero-pressure track (all deadlines None)
        let no_dl = create_chron_study_plan(
            dir.path(),
            &ChronStudyPlanRequest {
                district_id: "k8s-campaign".into(),
                title: "容器調度特區".into(),
                stages: vec![ChronStudyPlanStage {
                    stage_id: "k8s-01".into(),
                    title: "調度塔".into(),
                    concepts: vec!["Control Plane".into()],
                }],
                target_deadline: None,
                brain_domain: None,
            },
        )
        .unwrap();
        assert!(!no_dl.has_deadline);
        assert!(no_dl.schedule.iter().all(|s| s.suggested_date.is_none()));
    }

    #[test]
    fn brain_program_concept_writeback_is_idempotent_checked_only_and_capped_at_3() {
        let dir = TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("space.toml"),
            "id = \"personal\"\nname = \"Personal\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n",
        )
        .unwrap();
        let mut kb = open_kb_space(dir.path(), "ellrin").unwrap();

        let batch = vec![
            ConceptWritebackInput { term: "RayCluster".into(), summary: "叢集".into(), check_passed: true, remembered: true },
            ConceptWritebackInput { term: "UncheckedTerm".into(), summary: "未測".into(), check_passed: false, remembered: true },
            ConceptWritebackInput { term: "RayJob".into(), summary: "批次".into(), check_passed: true, remembered: true },
            ConceptWritebackInput { term: "RayService".into(), summary: "推論".into(), check_passed: true, remembered: true },
            ConceptWritebackInput { term: "FourthCard".into(), summary: "第四張".into(), check_passed: true, remembered: true },
        ];
        let r1 = sync_program_concepts_to_brain(&mut kb, "personal", "prog-kuberay", "kuberay", &batch, 3).unwrap();
        assert_eq!(r1.created_or_pending, vec!["RayCluster", "RayJob", "RayService"]);
        assert_eq!(r1.deferred_to_chapter, vec!["FourthCard"]);
        assert_eq!(r1.skipped_unchecked, vec!["UncheckedTerm"]);

        // Re-running with the same concepts MUST NOT create duplicates — only updates familiarity!
        let r2 = sync_program_concepts_to_brain(&mut kb, "personal", "prog-kuberay", "kuberay", &batch[..3], 3).unwrap();
        assert!(r2.created_or_pending.is_empty());
        assert_eq!(r2.updated_familiarity, vec!["RayCluster", "RayJob"]);
        assert_eq!(kb.list(&kb_core::Filter::default()).unwrap().len(), 3, "zero duplicate cards created");
    }

    #[test]
    fn chron_daily_program_entry_aggregates_per_day_and_milestones_only_on_completion() {
        let dir = TempDir::new().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();

        let (id1, updated1) = record_chron_daily_program_entry(
            dir.path(),
            "prog-physical-ai",
            "Physical AI 具身智慧",
            day,
            "pai-c1-l1",
            "完成 SE(3) 正運動學",
            Some(20.0),
        )
        .unwrap();
        assert!(!updated1);

        let (id2, updated2) = record_chron_daily_program_entry(
            dir.path(),
            "prog-physical-ai",
            "Physical AI 具身智慧",
            day,
            "pai-c1-l2",
            "完成 PID 阻尼調參",
            Some(25.0),
        )
        .unwrap();
        assert!(updated2);
        assert_eq!(id1, id2, "same Program+Date must reuse the single daily entry");

        let store = ChronStore::open(dir.path()).unwrap();
        let proj = course_project(&store, "prog-physical-ai").unwrap();
        let entries = store.entries(&proj.id, day, day).unwrap();
        assert_eq!(entries.len(), 1, "anti-spam: strictly 1 entry per Program per Date");
        assert!(entries[0].text.contains("完成 SE(3) 正運動學"));
        assert!(entries[0].text.contains("完成 PID 阻尼調參"));
        assert_eq!(entries[0].values.get("s_course_minutes"), Some(&ChronValue::Number(45.0)));
        assert!(store.milestones(&proj.id).unwrap().is_empty(), "lesson completion does not spam milestones");

        // Sub-course completion creates exactly 1 idempotent milestone
        let (m1, created1) = record_chron_completion_milestone(
            dir.path(),
            "prog-physical-ai",
            "Physical AI 具身智慧",
            "course:pai-c1-kinematics-control",
            "完成子課一：機器人運動學、動力學與閉迴路控制",
            day,
        )
        .unwrap();
        let (m2, created2) = record_chron_completion_milestone(
            dir.path(),
            "prog-physical-ai",
            "Physical AI 具身智慧",
            "course:pai-c1-kinematics-control",
            "完成子課一：機器人運動學、動力學與閉迴路控制",
            day,
        )
        .unwrap();
        assert!(created1 && !created2 && m1 == m2);
        assert_eq!(store.milestones(&proj.id).unwrap().len(), 1);
    }
}
