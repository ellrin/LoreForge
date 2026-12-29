//! L-Echo focus host (`lore_shell::focus::Host`) for L-Chron.
//!
//! Lets independent L-Echo discuss the active L-Chron project (or the overview),
//! inspect current milestones and recent timeline entries, and draft milestone/plan
//! updates or progress entries (`Brief { draft: true }`) that are written back via
//! `AppState::write` (`Store::lock`) once the user confirms them in L-Echo.

use std::sync::Arc;

use chrono::{Duration, NaiveDate};
use lore_chron::rows::rows_of;
use lore_chron::store::Store;
use lore_chron::types::{
    CheckItem, Deadline, DeadlineState, Entry, Milestone, Origin, Progress, Project,
};
use lore_shell::focus::{
    Brief, BriefRequest, Function, Fut, Host, Kind, Needs, Refusal, TurnDone,
};
use serde_json::{Value, json};

use crate::Shared;
use crate::api::{ApiError, today};
use crate::routes::projects::top;

const DRAFT_MILESTONE_MARK: &str = "〔里程碑草案〕";
const RECENT_DAYS: i64 = 14;
const MAX_RECENT_ENTRIES: usize = 12;

pub struct ChronEchoHost {
    shared: Shared,
}

impl ChronEchoHost {
    pub fn new(shared: Shared) -> Arc<Self> {
        Arc::new(Self { shared })
    }
}

fn fn_talk(id: &str, label: &str, icon: &str, typed: bool) -> Function {
    Function {
        id: id.into(),
        label: label.into(),
        icon: icon.into(),
        kind: Kind::Talk,
        needs: Needs::Doc,
        typed,
    }
}

fn api_refusal(e: ApiError) -> Refusal {
    let msg = e
        .body
        .get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("操作失敗")
        .to_string();
    (e.status.as_u16(), msg)
}

fn state_selected_pid(state: &Value) -> Option<&str> {
    state
        .get("selected")
        .or_else(|| state.get("project"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && lore_chron::ids::valid(s))
}

fn existing_pid(store: &Store, doc: &str, state: &Value) -> Option<String> {
    let d = doc.trim();
    if !d.is_empty() && lore_chron::ids::valid(d) && store.project(d).is_ok() {
        return Some(d.to_string());
    }
    if let Some(sel) = state_selected_pid(state) {
        if store.project(sel).is_ok() {
            return Some(sel.to_string());
        }
    }
    None
}

fn state_label(st: Option<DeadlineState>) -> &'static str {
    match st {
        Some(DeadlineState::Done) => "已完成",
        Some(DeadlineState::Overdue) => "已逾期",
        Some(DeadlineState::Behind) => "落後",
        Some(DeadlineState::OnTrack) => "進度正常",
        None => "無期限",
    }
}

fn view_label(state: &Value) -> &'static str {
    match state.get("view").and_then(|v| v.as_str()).unwrap_or("") {
        "overview" => "進度總覽",
        "dashboard" => "儀表板",
        "timeline" => "時間軸",
        "milestones" => "里程碑",
        "feed" => "動態",
        "sources" => "來源",
        "settings" => "設定",
        _ => "",
    }
}

fn project_context(s: &Shared, store: &Store, project: &Project, state: &Value, today: NaiveDate) -> String {
    let milestones = store.milestones(&project.id).unwrap_or_default();
    let rows = rows_of(store, &project.id, s.lore(), today, &milestones, &project.anchors);
    let series = store.series_defs(&project.id).unwrap_or_default();
    let from = today - Duration::days(RECENT_DAYS);
    let mut entries = store.entries(&project.id, from, today).unwrap_or_default();
    if entries.len() > MAX_RECENT_ENTRIES {
        entries.drain(..entries.len() - MAX_RECENT_ENTRIES);
    }

    let mut ctx = format!("〔L-Chron 專案：{}（{}）〕\n今天日期：{today}\n", project.name, project.id);
    let view = view_label(state);
    if !view.is_empty() {
        ctx.push_str(&format!("目前畫面：{view}\n"));
    }
    if !project.description.trim().is_empty() {
        ctx.push_str(&format!("專案說明：{}\n", project.description.trim()));
    }
    if !project.tags.is_empty() {
        ctx.push_str(&format!("標籤：{}\n", project.tags.join("、")));
    }
    if !project.anchors.is_empty() {
        let anchors: Vec<String> = project
            .anchors
            .iter()
            .map(|a| format!("{} {}", a.name, a.date))
            .collect();
        ctx.push_str(&format!("關鍵日期：{}\n", anchors.join("、")));
    }

    ctx.push_str("\n目前里程碑：\n");
    if milestones.is_empty() {
        ctx.push_str("（尚無里程碑）\n");
    } else {
        for m in &milestones {
            let row = rows.iter().find(|r| r.milestone == m.id);
            let pct = row.map(|r| r.value.pct.round() as i64).unwrap_or(0);
            let st = row.map(|r| state_label(r.value.state)).unwrap_or("無期限");
            let due = row
                .and_then(|r| r.value.due)
                .map(|d| format!("，期限 {d}"))
                .unwrap_or_default();
            ctx.push_str(&format!("- {}（{}%，{}{due}）\n", m.title, pct, st));
            if let Progress::Checklist { items } = &m.progress {
                for it in items.iter().take(8) {
                    let mark = if it.done { "x" } else { " " };
                    ctx.push_str(&format!("  - [{mark}] {}\n", it.text));
                }
            }
        }
    }

    if !series.is_empty() {
        let names: Vec<String> = series
            .iter()
            .map(|d| {
                if d.unit.is_empty() {
                    d.name.clone()
                } else {
                    format!("{}（{}）", d.name, d.unit)
                }
            })
            .collect();
        ctx.push_str(&format!("\n追蹤數值：{}\n", names.join("、")));
    }

    ctx.push_str(&format!("\n近 {RECENT_DAYS} 日時間軸紀錄：\n"));
    if entries.is_empty() {
        ctx.push_str("（近兩週尚無紀錄）\n");
    } else {
        for e in entries.iter().rev() {
            ctx.push_str(&format!("- {}：{}\n", e.date, e.text.trim()));
        }
    }
    ctx
}

fn overview_context(s: &Shared, store: &Store, today: NaiveDate) -> String {
    let mut ps: Vec<Project> = store
        .projects()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p.archived)
        .collect();
    ps.sort_by(|a, b| (a.created, &a.id).cmp(&(b.created, &b.id)));

    let mut ctx = format!("〔L-Chron 進度總覽〕\n今天日期：{today}\n目前共 {} 個進行中專案：\n", ps.len());
    if ps.is_empty() {
        ctx.push_str("（目前尚未建立專案）\n");
        return ctx;
    }
    for p in ps.iter().take(16) {
        let ms = store.milestones(&p.id).unwrap_or_default();
        let rows = rows_of(store, &p.id, s.lore(), today, &ms, &p.anchors);
        let highlights: Vec<String> = top(&rows, 2)
            .into_iter()
            .map(|r| {
                let due = r.value.due.map(|d| format!(" 期限 {d}")).unwrap_or_default();
                format!("{} {}%（{}{due}）", r.title, r.value.pct.round() as i64, state_label(r.value.state))
            })
            .collect();
        if highlights.is_empty() {
            ctx.push_str(&format!("- {}：尚無里程碑\n", p.name));
        } else {
            ctx.push_str(&format!("- {}：{}\n", p.name, highlights.join("；")));
        }
    }
    ctx
}

impl Host for ChronEchoHost {
    fn functions(&self, doc: &str, state: &Value) -> Vec<Function> {
        let has_project = self
            .shared
            .store()
            .ok()
            .and_then(|st| existing_pid(&st, doc, state))
            .is_some();
        if has_project {
            vec![
                fn_talk("discuss", "討論進度", "spark", true),
                fn_talk("draft-milestone", "草擬里程碑", "target", false),
                fn_talk("log-entry", "記一筆進度", "pen", false),
            ]
        } else {
            vec![fn_talk("discuss", "討論總覽", "spark", true)]
        }
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let s = self.shared.clone();
        Box::pin(async move {
            if !matches!(req.function.as_str(), "discuss" | "draft-milestone" | "log-entry") {
                return Err((404u16, format!("不支援的功能：{}", req.function)));
            }
            let store = s.store().map_err(api_refusal)?;
            let now_day = today();

            // Explicit non-empty doc must exist; otherwise fall back to state.selected on overview.
            let target_project = if !req.doc.trim().is_empty() {
                let pid = req.doc.trim();
                if !lore_chron::ids::valid(pid) {
                    return Err((404u16, "找不到這個專案".to_string()));
                }
                let proj = store
                    .project(pid)
                    .map_err(|_| (404u16, "找不到這個專案".to_string()))?;
                Some(proj)
            } else if let Some(sel) = state_selected_pid(&req.state) {
                store.project(sel).ok()
            } else {
                None
            };

            match req.function.as_str() {
                "draft-milestone" => {
                    let Some(project) = target_project else {
                        return Err((400u16, "請先選擇一個專案再草擬里程碑".to_string()));
                    };
                    let ctx = project_context(&s, &store, &project, &req.state, now_day);
                    let msg = if req.question.trim().is_empty() {
                        "請依據這個專案目前的進度與時間軸，草擬下一個具體可執行的里程碑與檢核項目。".into()
                    } else {
                        req.question.clone()
                    };
                    Ok(Brief {
                        rules: "使用台灣繁體中文，術語保留英文。直接輸出可直接寫入 L-Chron 的里程碑草案，不要前言或結語：\n\
                                第一行以 `# 里程碑名稱（YYYY-MM-DD）` 格式寫標題（若無明確期限則省略日期括號）；\n\
                                接著用 `- 具體子項目` 條列 2 到 5 個可勾選的檢核步驟。\n\
                                若需一次建立多個里程碑，重複 `# 標題` 與 `- 子項目` 區塊即可。"
                            .into(),
                        context: ctx,
                        message: msg,
                        history: vec![],
                        persona: false,
                        draft: true,
                        draft_mark: String::new(),
                        draft_record: Value::Null,
                        record: json!({ "kind": "milestone_draft", "project": project.id }),
                    })
                }
                "log-entry" => {
                    let Some(project) = target_project else {
                        return Err((400u16, "請先選擇一個專案再記錄進度".to_string()));
                    };
                    let ctx = project_context(&s, &store, &project, &req.state, now_day);
                    let msg = if req.question.trim().is_empty() {
                        "請幫我整理一筆精簡的今日進度紀錄。".into()
                    } else {
                        req.question.clone()
                    };
                    Ok(Brief {
                        rules: "使用台灣繁體中文，直接輸出 1 到 3 句精簡具體的進度紀錄文字，不要前言、不要 Markdown 標題或編號。"
                            .into(),
                        context: ctx,
                        message: msg,
                        history: vec![],
                        persona: false,
                        draft: true,
                        draft_mark: String::new(),
                        draft_record: Value::Null,
                        record: json!({ "kind": "entry_draft", "project": project.id }),
                    })
                }
                _ => {
                    // "discuss"
                    if let Some(project) = target_project {
                        let ctx = project_context(&s, &store, &project, &req.state, now_day);
                        let msg = if req.question.trim().is_empty() {
                            "幫我檢視這個專案目前的里程碑進度、風險與下一步建議。".into()
                        } else {
                            req.question.clone()
                        };
                        Ok(Brief {
                            rules: format!(
                                "使用台灣繁體中文與作者討論這個專案的里程碑、時間軸與優先順序（3 到 6 句，重點明確）。\
                                 只有當作者明確要求新增或草擬里程碑時，才以「{DRAFT_MILESTONE_MARK}」開頭並以 `# 里程碑名稱（YYYY-MM-DD）` 與 `- 子項目` 直接輸出草案，不要假稱已存檔。"
                            ),
                            context: ctx,
                            message: msg,
                            history: vec![],
                            persona: true,
                            draft: false,
                            draft_mark: DRAFT_MILESTONE_MARK.into(),
                            draft_record: json!({ "kind": "milestone_draft", "project": project.id }),
                            record: json!({ "kind": "chat", "project": project.id }),
                        })
                    } else {
                        let ctx = overview_context(&s, &store, now_day);
                        let msg = if req.question.trim().is_empty() {
                            "幫我看看目前所有專案的整體進度、迫近期限與今天該優先推進哪一項。".into()
                        } else {
                            req.question.clone()
                        };
                        Ok(Brief {
                            rules: "使用台灣繁體中文與作者討論 L-Chron 所有專案的進度總覽、期限風險與本週安排（3 到 6 句，精簡務實）。"
                                .into(),
                            context: ctx,
                            message: msg,
                            history: vec![],
                            persona: true,
                            draft: false,
                            draft_mark: String::new(),
                            draft_record: Value::Null,
                            record: json!({ "kind": "overview_chat" }),
                        })
                    }
                }
            }
        })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let s = self.shared.clone();
        Box::pin(async move {
            let answer = done.answer.trim();
            if answer.is_empty() {
                return Err((502u16, "模型沒有回任何內容，沒有儲存；請再試一次".to_string()));
            }
            let kind = done
                .record
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("chat");

            let resolve_pid = || -> Result<String, Refusal> {
                let pid = done
                    .record
                    .get("project")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .unwrap_or(done.doc.trim());
                if pid.is_empty() || !lore_chron::ids::valid(pid) {
                    return Err((400u16, "缺少有效的專案編號".to_string()));
                }
                Ok(pid.to_string())
            };

            match kind {
                "milestone_draft" => {
                    let pid = resolve_pid()?;
                    let drafts = parse_milestone_draft(answer);
                    if drafts.is_empty() {
                        return Err((400u16, "草案裡沒有可建立的里程碑".to_string()));
                    }
                    let now_day = today();
                    let s2 = s.clone();
                    s.write(move |store| {
                        store.project(&pid)?;
                        let mut all = store.milestones(&pid)?;
                        let mut next_order = all
                            .iter()
                            .filter(|m| m.parent.is_none())
                            .map(|m| m.order)
                            .max()
                            .map_or(0, |o| o + 1);
                        for dm in drafts {
                            let key = dm.title.trim().to_lowercase();
                            if let Some(existing) = all
                                .iter_mut()
                                .find(|m| m.title.trim().to_lowercase() == key)
                            {
                                if let Some(d) = dm.deadline {
                                    existing.deadline = Some(Deadline::Date { date: d });
                                }
                                if !dm.items.is_empty() {
                                    match &mut existing.progress {
                                        Progress::Checklist { items } => {
                                            for item in dm.items {
                                                if !items.iter().any(|x| x.text.trim() == item.text.trim()) {
                                                    items.push(item);
                                                }
                                            }
                                        }
                                        _ => {
                                            existing.progress = Progress::Checklist { items: dm.items };
                                        }
                                    }
                                }
                            } else {
                                let progress = if dm.items.is_empty() {
                                    Progress::Manual { pct: 0.0 }
                                } else {
                                    Progress::Checklist { items: dm.items }
                                };
                                all.push(Milestone {
                                    id: lore_chron::ids::new(lore_chron::ids::MILESTONE),
                                    parent: None,
                                    title: dm.title,
                                    tags: vec![],
                                    start: None,
                                    created: now_day,
                                    deadline: dm.deadline.map(|date| Deadline::Date { date }),
                                    weight: 1.0,
                                    order: next_order,
                                    done_at: None,
                                    progress,
                                });
                                next_order += 1;
                            }
                        }
                        store.put_milestones(&pid, &all)?;
                        crate::routes::entries::refresh_done(&s2, store, &pid);
                        Ok(())
                    })
                    .await
                    .map_err(api_refusal)?;
                    Ok(())
                }
                "entry_draft" => {
                    let pid = resolve_pid()?;
                    let entry = Entry {
                        id: lore_chron::ids::new(lore_chron::ids::ENTRY),
                        date: today(),
                        time: Some(chrono::Local::now().time()),
                        text: answer.to_string(),
                        tags: vec![],
                        refs: vec![],
                        milestone: None,
                        values: Default::default(),
                        origin: Origin::Echo,
                    };
                    let s2 = s.clone();
                    s.write(move |store| {
                        store.project(&pid)?;
                        lore_chron::ops::save_new_entry(store, &pid, &entry)?;
                        crate::routes::entries::refresh_done(&s2, store, &pid);
                        Ok(())
                    })
                    .await
                    .map_err(api_refusal)?;
                    Ok(())
                }
                _ => Ok(()),
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DraftMilestone {
    title: String,
    deadline: Option<NaiveDate>,
    items: Vec<CheckItem>,
}

/// Extract a `YYYY-MM-DD` date token (and clean surrounding deadline wrappers) from a title.
fn extract_title_and_date(raw: &str) -> (String, Option<NaiveDate>) {
    let bytes = raw.as_bytes();
    let mut found: Option<(usize, usize, NaiveDate)> = None;
    if bytes.len() >= 10 {
        for i in 0..=bytes.len() - 10 {
            if bytes[i + 4] == b'-'
                && bytes[i + 7] == b'-'
                && bytes[i..i + 4].iter().all(|b| b.is_ascii_digit())
                && bytes[i + 5..i + 7].iter().all(|b| b.is_ascii_digit())
                && bytes[i + 8..i + 10].iter().all(|b| b.is_ascii_digit())
            {
                if let Ok(seg) = std::str::from_utf8(&bytes[i..i + 10]) {
                    if let Ok(d) = NaiveDate::parse_from_str(seg, "%Y-%m-%d") {
                        found = Some((i, i + 10, d));
                        break;
                    }
                }
            }
        }
    }
    let Some((start, end, date)) = found else {
        return (raw.trim().to_string(), None);
    };
    let mut before = raw[..start].trim_end();
    let mut after = raw[end..].trim_start();
    // Strip optional labels like `期限：`, `截止：`, `due:` before the date.
    for prefix in ["期限：", "期限:", "截止：", "截止:", "到期：", "到期:", "due:", "Due:"] {
        if let Some(stripped) = before.strip_suffix(prefix) {
            before = stripped.trim_end();
            break;
        }
    }
    // Strip matched wrappers `（…）`, `(…)`, `[…]`, or separator dashes around the date.
    for (open, close) in [('（', '）'), ('(', ')'), ('[', ']')] {
        if before.ends_with(open) && after.starts_with(close) {
            before = before[..before.len() - open.len_utf8()].trim_end();
            after = after[close.len_utf8()..].trim_start();
            break;
        }
    }
    before = before.trim_end_matches(|c: char| matches!(c, '—' | '-' | '·' | '|' | '｜' | '，' | ','));
    let combined = format!("{} {}", before.trim(), after.trim()).trim().to_string();
    let title = if combined.is_empty() { raw.trim().to_string() } else { combined };
    (title, Some(date))
}

fn parse_bullet(line: &str) -> Option<CheckItem> {
    let t = line.trim();
    let rest = if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("• ")) {
        r.trim()
    } else {
        // Numbered list item like `1. foo` or `1) foo`.
        let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && digits < t.len() {
            let after = &t[digits..];
            if let Some(r) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") ")).or_else(|| after.strip_prefix("、")) {
                r.trim()
            } else {
                return None;
            }
        } else {
            return None;
        }
    };
    if rest.is_empty() {
        return None;
    }
    if let Some(body) = rest.strip_prefix("[x] ").or_else(|| rest.strip_prefix("[X] ")) {
        let text = body.trim();
        return (!text.is_empty()).then(|| CheckItem { text: text.to_string(), done: true });
    }
    if let Some(body) = rest.strip_prefix("[ ] ") {
        let text = body.trim();
        return (!text.is_empty()).then(|| CheckItem { text: text.to_string(), done: false });
    }
    Some(CheckItem { text: rest.to_string(), done: false })
}

fn parse_milestone_draft(raw: &str) -> Vec<DraftMilestone> {
    let mut out: Vec<DraftMilestone> = Vec::new();
    let mut in_heading = false;

    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("```") || t.chars().all(|c| c == '-' || c == '=' || c == '—') {
            continue;
        }
        let cleaned = t.strip_prefix(DRAFT_MILESTONE_MARK).map(str::trim).unwrap_or(t);
        if cleaned.is_empty() {
            continue;
        }
        if cleaned.starts_with('#') {
            let heading = cleaned.trim_start_matches('#').trim();
            if !heading.is_empty() {
                let (title, deadline) = extract_title_and_date(heading);
                if !title.is_empty() {
                    out.push(DraftMilestone { title, deadline, items: vec![] });
                    in_heading = true;
                }
            }
            continue;
        }
        if let Some(item) = parse_bullet(cleaned) {
            if in_heading {
                if let Some(cur) = out.last_mut() {
                    cur.items.push(item);
                    continue;
                }
            }
            let (title, deadline) = extract_title_and_date(&item.text);
            if !title.is_empty() {
                out.push(DraftMilestone { title, deadline, items: vec![] });
            }
            continue;
        }
        // Plain line: starts a new milestone heading so subsequent bullets attach to it.
        let stripped = cleaned
            .strip_prefix("里程碑：")
            .or_else(|| cleaned.strip_prefix("里程碑:"))
            .map(str::trim)
            .unwrap_or(cleaned);
        let (title, deadline) = extract_title_and_date(stripped);
        if !title.is_empty() {
            out.push(DraftMilestone { title, deadline, items: vec![] });
            in_heading = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_heading_with_checklist_and_deadline() {
        let raw = "# 完成外部資料驗證（2027-01-20）\n- [ ] 整理測試集切分\n- [x] 跑完基準對照\n- 撰寫誤差分析表格\n";
        let got = parse_milestone_draft(raw);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "完成外部資料驗證");
        assert_eq!(got[0].deadline, NaiveDate::from_ymd_opt(2027, 1, 20));
        assert_eq!(got[0].items.len(), 3);
        assert!(!got[0].items[0].done);
        assert!(got[0].items[1].done);
        assert_eq!(got[0].items[2].text, "撰寫誤差分析表格");
    }

    #[test]
    fn parses_multiple_headings_and_bullet_only_lists() {
        let multi = "# 階段一（期限：2027-02-01）\n- 步驟 A\n## 階段二\n- 步驟 B\n";
        let got = parse_milestone_draft(multi);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].title, "階段一");
        assert_eq!(got[0].deadline, NaiveDate::from_ymd_opt(2027, 2, 1));
        assert_eq!(got[1].title, "階段二");
        assert_eq!(got[1].deadline, None);

        let bullets = "- 建立資料前處理腳本 (2027-03-10)\n- 完成消融實驗\n";
        let got2 = parse_milestone_draft(bullets);
        assert_eq!(got2.len(), 2);
        assert_eq!(got2[0].title, "建立資料前處理腳本");
        assert_eq!(got2[0].deadline, NaiveDate::from_ymd_opt(2027, 3, 10));
        assert!(got2[0].items.is_empty());
        assert_eq!(got2[1].title, "完成消融實驗");
    }

    #[test]
    fn parses_single_plain_line_and_rejects_empty() {
        let got = parse_milestone_draft("完成實驗報告 2027-02-15");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "完成實驗報告");
        assert_eq!(got[0].deadline, NaiveDate::from_ymd_opt(2027, 2, 15));
        assert!(parse_milestone_draft("   \n---\n```\n```").is_empty());
    }
}
