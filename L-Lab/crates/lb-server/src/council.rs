//! A new study from what an L-Council meeting settled.
//!
//! | route | what |
//! |---|---|
//! | `POST /api/studies/from-council` | `{ "meeting_id": "…", "name": "…" }` → [`StudyBundle`] |

use crate::{ApiError, AppState, Res, Shared};
use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use lb_core::types::*;
use lore_llm::router::{ApiAccess, LocalAccess, StandardFactory, SubscriptionAccess};
use lore_llm::shared_runtime::Priority;
use lore_llm::{LlmRequest, Route, RouteOptions, TaskTable};
use serde::Deserialize;
use serde_json::json;
use std::path::Path;
use std::sync::Arc;

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/studies/from-council", post(from_council))
}

// ── the meeting ──────────────────────────────

/// As L-Council writes it in front of a closing item.
const CLOSING_MARK: &str = "【整理】";

#[derive(Debug, PartialEq)]
struct Item {
    /// 結論, 決定, 待辦 or 未解; `None` for a closing line without a label.
    label: Option<&'static str>,
    /// The item's own words, one line.
    text: String,
}

#[derive(Debug)]
struct Meeting {
    purpose: String,
    items: Vec<Item>,
}

fn one_line(text: &str) -> String {
    text.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The label of an item and the item without it: L-Council's `Label::split` (its export.rs).
fn split(text: &str) -> (Option<&'static str>, String) {
    let text = text.trim();
    let plain = || (None, text.to_string());
    let words = [("結論", "結論"), ("決定", "決定"), ("待辦", "待辦"), ("未解", "未解"), ("未決", "未解")];
    let Some((word, label)) = words.into_iter().find(|(w, _)| text.starts_with(w)) else { return plain() };
    let mut rest = &text[word.len()..];
    let mut who = "";
    if label == "待辦"
        && let Some(inner) = rest.strip_prefix('（').or_else(|| rest.strip_prefix('('))
        && let Some(end) = inner.find(['）', ')'])
    {
        who = inner[..end].trim();
        rest = &inner[end + inner[end..].chars().next().map_or(0, char::len_utf8)..];
    }
    let rest = rest.trim_start();
    let Some(body) = rest.strip_prefix('：').or_else(|| rest.strip_prefix(':')).map(str::trim).filter(|b| !b.is_empty()) else { return plain() };
    if who.is_empty() || who == "沒說誰" { (Some(label), body.to_string()) } else { (Some(label), format!("{who}：{body}")) }
}

/// What the meeting settled: the last closing (and the labelled items written after it), else every
/// labelled item. Older items would bring back what the closing has since restated.
fn items_of(texts: &[String]) -> Vec<Item> {
    let marked = |t: &String| t.trim_start().starts_with(CLOSING_MARK);
    let parts = |t: &String| split(t.trim_start().trim_start_matches(CLOSING_MARK));
    let end = texts.iter().rposition(marked).map_or(0, |n| n + 1);
    let start = texts[..end].iter().rposition(|t| !marked(t) && parts(t).0.is_some()).map_or(0, |n| n + 1);
    texts
        .iter()
        .enumerate()
        .filter(|(n, t)| if *n >= end { parts(t).0.is_some() } else { *n >= start && marked(t) })
        .map(|(_, t)| {
            let (label, body) = parts(t);
            Item { label, text: one_line(&body) }
        })
        .filter(|i| !i.text.is_empty())
        .collect()
}

#[derive(Deserialize)]
struct RawMeeting {
    #[serde(default)]
    purpose: String,
}

#[derive(Deserialize)]
struct RawMinutes {
    #[serde(default)]
    items: Vec<RawItem>,
}

#[derive(Deserialize)]
struct RawItem {
    #[serde(default)]
    text: String,
}

/// The meeting `id` under L-Council's folder. A file that cannot be read is an error, never an empty
/// meeting, or a study would silently start without what was settled.
fn read_meeting(council: &Path, id: &str) -> Result<Meeting, ApiError> {
    lb_core::store::validate_id(id).map_err(|_| unknown())?;
    let dir = council.join("meetings").join(id);
    let broken = || ApiError::internal("讀不到這場會議的記錄，請開 L-Council 檢查後再試");
    let raw = match std::fs::read_to_string(dir.join("meeting.toml")) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(unknown()),
        Err(_) => return Err(broken()),
    };
    let meeting: RawMeeting = toml::from_str(&raw).map_err(|_| broken())?;
    let texts = match std::fs::read_to_string(dir.join("minutes.json")) {
        Ok(raw) => serde_json::from_str::<RawMinutes>(&raw).map_err(|_| broken())?.items.into_iter().map(|i| i.text).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(_) => return Err(broken()),
    };
    Ok(Meeting { purpose: meeting.purpose.trim().to_string(), items: items_of(&texts) })
}

fn unknown() -> ApiError {
    ApiError::not_found("找不到這場會議，請重新整理清單再選一次")
}

// ── sorting ──────────────────────────────

const TASK: &str = "lb-council-sort";
const NO_MODEL: &str = "沒有模型可以分類，內容全部放在筆記；請到設定確認模型後，再從這場會議建立一次。";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Data,
    Method,
    Test,
    Metrics,
    Experiment,
    Notes,
}

/// One item, one place; the label is the field it fills.
type Spot = (Place, String);

/// 未解 is not settled, so it never reads as a part of the study.
fn to_sort(i: &Item) -> bool {
    matches!(i.label, Some("結論" | "決定" | "待辦"))
}

fn request(purpose: &str, items: &[&Item]) -> LlmRequest {
    let fields: Vec<String> = default_blocks()
        .iter()
        .filter(|b| !b.fields.is_empty())
        .map(|b| format!("{} {}", b.kind, b.fields.iter().map(|f| f.label.as_str()).collect::<Vec<_>>().join("/")))
        .collect();
    let system = format!(
        "You sort the settled points of a research meeting into the parts of an experiment record. You only say where each numbered item goes; never rewrite, merge or add an item.\n\
         place: data (the dataset: what it is, how much, how it is split), method (model, training, loss), test (the test set), metrics (what is measured, the statistics), experiment (one run, comparison or ablation to do), notes (anything else, or unsure).\n\
         label: for data, method, test and metrics a field name in Traditional Chinese of 2 to 4 characters, one of these when it fits: {}. Empty for experiment and notes.\n\
         One entry for every item number.",
        fields.join("; ")
    );
    let list: String = items.iter().enumerate().map(|(n, i)| format!("{}. {}\n", n + 1, i.text)).collect();
    let entry = json!({ "type": "object", "properties": { "n": { "type": "integer" }, "place": { "type": "string" }, "label": { "type": "string" } }, "required": ["n", "place", "label"], "additionalProperties": false });
    let schema = json!({ "type": "object", "properties": { "items": { "type": "array", "items": entry } }, "required": ["items"], "additionalProperties": false });
    LlmRequest::prompt(system, format!("Purpose of the meeting: {purpose}\n\nItems:\n{list}")).temperature(0.2).json(schema)
}

/// A field name, not a sentence: anything longer is the model writing, which is not shown.
fn field_label(raw: &str, tw: bool) -> String {
    let raw = one_line(raw);
    let raw = raw.trim_end_matches(['：', ':']).trim();
    if raw.is_empty() || raw.chars().count() > 8 {
        return "其他".into();
    }
    if tw { lore_llm::zhtw::to_taiwan(raw) } else { raw.to_string() }
}

/// Where each item goes, and the line for the notes when no model could say. The model answers with numbers
/// only, so the text shown stays the minutes' own: a reworded conclusion would put words into the author's mouth.
async fn sort(meeting: &Meeting, model: Option<&Route>, tw: bool) -> (Vec<Spot>, Option<&'static str>) {
    let mut spots: Vec<Spot> = meeting.items.iter().map(|_| (Place::Notes, String::new())).collect();
    let asked: Vec<usize> = (0..meeting.items.len()).filter(|&n| to_sort(&meeting.items[n])).collect();
    if asked.is_empty() {
        return (spots, None);
    }
    let Some(route) = model else { return (spots, Some(NO_MODEL)) };
    let items: Vec<&Item> = asked.iter().map(|&n| &meeting.items[n]).collect();
    let req = route.apply(request(&meeting.purpose, &items));
    let Ok(answer) = lore_llm::complete_json(route.provider.as_ref(), &req).await else { return (spots, Some(NO_MODEL)) };
    let mut taken = vec![false; asked.len()];
    for entry in answer["items"].as_array().into_iter().flatten() {
        let Some(n) = entry["n"].as_u64().and_then(|n| (n as usize).checked_sub(1)).filter(|&n| n < asked.len()) else { continue };
        if std::mem::replace(&mut taken[n], true) {
            continue;
        }
        let place = match entry["place"].as_str().unwrap_or_default() {
            "experiment" => Place::Experiment,
            // a run to do is an experiment; any other errand may not read as a setting of the study
            _ if meeting.items[asked[n]].label == Some("待辦") => Place::Notes,
            "data" => Place::Data,
            "method" => Place::Method,
            "test" => Place::Test,
            "metrics" => Place::Metrics,
            _ => Place::Notes,
        };
        spots[asked[n]] = (place, field_label(entry["label"].as_str().unwrap_or_default(), tw));
    }
    (spots, None)
}

// ── the study ──────────────────────────────

/// The item cut to 60 characters where a clause or a word ends, for an experiment's title.
fn title(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    if c.len() <= 60 {
        return text.to_string();
    }
    let ends = |n: &usize| "，。；、！？）】」』：".contains(c[n - 1]) || c[*n].is_whitespace() || "（【「『(".contains(c[*n]);
    let whole = |n: &usize| !(c[n - 1].is_ascii_alphanumeric() && c[*n].is_ascii_alphanumeric());
    let end = (20..=60).rev().find(ends).or_else(|| (20..=60).rev().find(whole)).unwrap_or(60);
    let cut: String = c[..end].iter().collect();
    cut.trim_end_matches(['，', '。', '；', '、', '：', ',', ';', ':', ' ']).to_string()
}

fn notes(name: &str, meeting: &Meeting, spots: &[Spot], no_model: Option<&str>) -> String {
    let mut md = format!("# {name}\n");
    if let Some(line) = no_model {
        md += &format!("\n{line}\n");
    }
    if !meeting.purpose.is_empty() {
        md += &format!("\n## 目的\n{}\n", meeting.purpose);
    }
    if meeting.items.is_empty() {
        md += "\n這場會議沒有結論、決定、待辦或未解可以帶入。\n";
    }
    let rest: Vec<&Item> = meeting.items.iter().zip(spots).filter(|(_, s)| s.0 == Place::Notes).map(|(i, _)| i).collect();
    for head in ["未解", "待辦", "其他"] {
        let lines: String = rest
            .iter()
            .filter(|i| match i.label {
                Some(l @ ("未解" | "待辦")) => l == head,
                _ => head == "其他",
            })
            .map(|i| match i.label {
                Some(l) if head == "其他" => format!("- {l}：{}\n", i.text),
                _ => format!("- {}\n", i.text),
            })
            .collect();
        if !lines.is_empty() {
            md += &format!("\n## {head}\n{lines}");
        }
    }
    md
}

/// Adds the item to the block's field of that name, making the field when there is none.
fn fill(block: &mut Block, label: &str, text: &str) {
    let mut label = label.to_string();
    // Chinese prose in an equation field would be typeset, and exported to the paper, as LaTeX
    if block.fields.iter().any(|f| f.label == label && f.form == "equation") && text.chars().any(|c| ('\u{3000}'..='\u{9fff}').contains(&c)) {
        label += "說明";
    }
    let at = block.fields.iter().position(|f| f.label == label).unwrap_or_else(|| {
        block.fields.push(BlockField { label, ..Default::default() });
        block.fields.len() - 1
    });
    let value = &mut block.fields[at].value;
    if !value.is_empty() {
        value.push('\n');
    }
    value.push_str(text);
    block.state = "draft".into();
}

/// Only what the meeting said is filled in: a field nobody talked about stays empty.
fn build(id: String, name: &str, meeting: &Meeting, spots: &[Spot], no_model: Option<&str>, now: &str) -> StudyBundle {
    let mut blocks = default_blocks();
    let mut experiments: Vec<Experiment> = Vec::new();
    for (item, (place, label)) in meeting.items.iter().zip(spots) {
        let kind = match place {
            Place::Data => "data",
            Place::Method => "method",
            Place::Test => "test",
            Place::Metrics => "metrics",
            Place::Experiment => {
                experiments.push(Experiment {
                    id: format!("E{}", experiments.len() + 1),
                    title: title(&item.text),
                    change: item.text.clone(),
                    purpose: String::new(),
                    purpose_sure: true,
                    mode: None,
                    parent_id: None,
                    primary_metric: String::new(),
                    primary_unit: String::new(),
                    decimals: 2,
                    higher_is_better: true,
                    status: RunStatus::Planned,
                    runs: vec![],
                    manual_result: None,
                });
                continue;
            }
            Place::Notes => continue,
        };
        if let Some(block) = blocks.iter_mut().find(|b| b.kind == kind) {
            fill(block, label, &item.text);
        }
    }
    let why = one_line(&meeting.purpose);
    StudyBundle {
        study: Study {
            id,
            name: name.to_string(),
            summary: why.clone(),
            created_at: now.to_string(),
            updated_at: now.to_string(),
            chron_project_id: None,
            paper_name: None,
            repo_url: None,
            repo_branch: None,
            default_host_id: None,
            work_dir: None,
            dataset_bindings: Default::default(),
            chron_auto_sync: true,
        },
        plans: vec![PlanVersion {
            version: 1,
            created_at: now.to_string(),
            title: format!("{name} 筆記 v1"),
            hypothesis: why.clone(),
            variables: vec![],
            metrics_plan: vec![],
            markdown: notes(name, meeting, spots, no_model),
            synced_hosts: vec![],
        }],
        experiments,
        timeline: vec![TimelineRecord { step: 1, what: "從 L-Council 會議開始".into(), at: now.to_string(), why, by: "author".into(), ..Default::default() }],
        thoughts: vec![],
        tables: vec![],
        blocks,
    }
}

// ── the route ──────────────────────────────

#[derive(Deserialize)]
struct FromCouncil {
    meeting_id: String,
    name: String,
}

fn meeting_of(s: &AppState, id: &str) -> Result<Meeting, ApiError> {
    if s.mock_mode {
        let all = crate::sources::list_council_meetings(None, true).map_err(ApiError::internal)?;
        let m = all.into_iter().find(|m| m.id == id).ok_or_else(unknown)?;
        let texts: Vec<String> = m.closing_items.iter().map(|t| format!("{CLOSING_MARK}{t}")).collect();
        return Ok(Meeting { purpose: m.purpose, items: items_of(&texts) });
    }
    let council = s.home.as_ref().and_then(|h| h.app_dir("LoreCouncil")).ok_or_else(unknown)?;
    read_meeting(&council, id)
}

/// The engine of the sorting step, as the shared settings choose it; `None` when none can answer.
async fn model(s: &AppState) -> Option<Route> {
    let tasks = TaskTable::bundled().merge(TaskTable::parse(crate::TASKS).ok()?);
    let home = s.home.as_ref();
    let catalog = lore_llm::Catalog::for_local_home(home.and_then(|h| h.local_home()).as_deref());
    let mut f = StandardFactory::new(catalog.clone());
    f.prefer_subscription = true;
    f.selected_claude = Some(catalog.cloud.default.clone());
    // off the async threads: a keychain read can wait on a password prompt
    let keys = lore_llm::secrets::SharedKeys::for_app(crate::SERVICE, None);
    let key = tokio::task::spawn_blocking(move || keys.get(None, &lore_llm::secrets::Account::Single).map(|(k, _)| k)).await.ok().flatten();
    f.api = key.map(|api_key| ApiAccess { base_url: lore_llm::claude_api::DEFAULT_BASE_URL.into(), api_key, fallbacks: true });
    f.subscription = Some(SubscriptionAccess { cli: Default::default(), cache: Arc::default(), allow_web: false, temp_prefix: "lorelab-claude".into() });
    let engine = home.and_then(|h| h.engine()).unwrap_or_default();
    f.local = Some(LocalAccess {
        shared: lore_llm::shared_runtime::SharedRuntime::process(crate::APP_ID),
        default_model: engine.model,
        fallback_home: home.and_then(|h| h.local_home()),
        vision_model: engine.vision_model,
        zh_tw: lore_llm::zhtw::from_home(home),
        ..Default::default()
    });
    let opts = RouteOptions::default().with_priority(Priority::Interactive);
    lore_llm::Router::new(tasks, f).provider_for_with(TASK, &opts).await.ok()
}

async fn create(s: &AppState, name: &str, meeting: Meeting, model: Option<&Route>) -> Result<StudyBundle, ApiError> {
    let (spots, no_model) = sort(&meeting, model, lore_llm::zhtw::from_home(s.home.as_ref())).await;
    // after the model has answered, so that nobody waits for it; the id is taken and saved in one go
    let _lock = crate::research::WRITE.lock().await;
    let bundle = build(crate::new_study_id(s), name, &meeting, &spots, no_model, &chrono::Utc::now().to_rfc3339());
    s.store.save_study(&bundle)?;
    Ok(bundle)
}

async fn from_council(State(s): State<Shared>, Json(req): Json<FromCouncil>) -> Res<StudyBundle> {
    let name = one_line(&req.name);
    if name.is_empty() {
        return Err(ApiError::bad("請輸入研究名稱"));
    }
    let meeting = meeting_of(&s, req.meeting_id.trim())?;
    let route = if !s.isolated && !s.mock_mode && meeting.items.iter().any(to_sort) { model(&s).await } else { None };
    Ok(Json(create(&s, &name, meeting, route.as_ref()).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn read(items: &[&str]) -> Vec<(Option<&'static str>, String)> {
        items_of(&lines(items)).into_iter().map(|i| (i.label, i.text)).collect()
    }

    fn pair(label: &'static str, text: &str) -> (Option<&'static str>, String) {
        (Some(label), text.into())
    }

    #[test]
    fn the_last_closing_and_what_came_after_it() {
        let got = read(&[
            "結論：舊的",
            "【整理】結論：更早的整理",
            "決定：中間的",
            "【整理】結論：甲",
            "想法：閒聊",
            "【整理】 待辦（daidai）：跑基準",
            "【整理】沒有標籤的一句",
            "【整理】未決:丁",
            "決定：後來說的",
            "想法：戊",
        ]);
        assert_eq!(got, vec![pair("結論", "甲"), pair("待辦", "daidai：跑基準"), (None, "沒有標籤的一句".into()), pair("未解", "丁"), pair("決定", "後來說的")]);
    }

    #[test]
    fn without_a_closing_every_labelled_item() {
        let got = read(&["討論參數量", "結論：甲\n乙", "想法：丙", "待辦（沒說誰）：丁", "決定：", "【不是標記】"]);
        assert_eq!(got, vec![pair("結論", "甲 乙"), pair("待辦", "丁")]);
    }

    #[test]
    fn a_meeting_that_cannot_be_read_is_not_an_empty_one() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("meetings/m1");
        std::fs::create_dir_all(&dir).unwrap();
        let status = |id: &str| read_meeting(d.path(), id).unwrap_err().status.as_u16();
        assert_eq!((status("m1"), status("nope"), status("../m1")), (404, 404, 404));
        std::fs::write(dir.join("meeting.toml"), "id = \"m1\"\npurpose = \" 目的 \"\n").unwrap();
        let Ok(m) = read_meeting(d.path(), "m1") else { panic!("a meeting without minutes is readable") };
        assert_eq!((m.purpose.as_str(), m.items.len()), ("目的", 0));
        std::fs::write(dir.join("minutes.json"), "{ broken").unwrap();
        assert_eq!(status("m1"), 500);
    }

    fn meeting(items: &[&str]) -> Meeting {
        Meeting { purpose: "試新的損失函數".into(), items: items_of(&lines(items)) }
    }

    fn fake(answer: &str) -> (std::sync::Arc<lore_llm::MockProvider>, Route) {
        let mock = std::sync::Arc::new(lore_llm::MockProvider::new(vec![answer.into()]));
        let route = Route {
            task: TASK.into(),
            model: lore_llm::ModelRef::parse("local:current").unwrap(),
            provider: mock.clone(),
            fallback_used: false,
            skipped: vec![],
            effort: None,
            max_tokens: None,
            alternative: None,
        };
        (mock, route)
    }

    #[tokio::test]
    async fn the_answer_places_items_and_anything_off_goes_to_notes() {
        let m = meeting(&["結論：甲", "未解：乙", "決定：丙", "決定：丁", "結論：戊"]);
        // 1 data, 2 method, 3 left out, 4 a place that is none; 9 and 0 are no items; a second say on 1
        let (mock, route) = fake(
            r#"{"items":[{"n":1,"place":"data","label":"切分："},{"n":2,"place":"method","label":"模型是一個很長的句子不是欄位"},
               {"n":4,"place":"elsewhere","label":""},{"n":9,"place":"test","label":""},{"n":0,"place":"test","label":""},{"n":1,"place":"test","label":""}]}"#,
        );
        let (spots, note) = sort(&m, Some(&route), false).await;
        let places: Vec<Place> = spots.iter().map(|s| s.0).collect();
        assert_eq!(places, [Place::Data, Place::Notes, Place::Method, Place::Notes, Place::Notes]);
        assert_eq!((spots[0].1.as_str(), spots[2].1.as_str(), note), ("切分", "其他", None));
        let seen = mock.seen.lock().unwrap();
        assert!(seen[0].messages.len() == 1 && seen[0].json_schema.is_some());
        let sent = format!("{:?}", seen[0].messages);
        assert!(sent.contains("甲") && !sent.contains("乙"), "未解 is not asked about");
    }

    #[tokio::test]
    async fn no_answer_leaves_everything_in_the_notes_and_says_so() {
        let m = meeting(&["結論：甲", "決定：乙"]);
        let (_, broken) = fake("{ not json");
        for model in [None, Some(&broken)] {
            let (spots, note) = sort(&m, model, false).await;
            assert!(spots.iter().all(|s| s.0 == Place::Notes));
            assert_eq!(note, Some(NO_MODEL));
        }
        // nothing to sort: no model is missing
        assert_eq!(sort(&meeting(&["未解：丙"]), None, false).await.1, None);
    }

    #[test]
    fn the_task_table_has_the_sorting_step() {
        let t = lore_llm::TaskTable::parse(crate::TASKS).unwrap();
        assert_eq!(t.task[TASK].default, "tier:balanced");
    }

    #[test]
    fn a_long_title_is_cut_where_a_clause_or_word_ends() {
        let clause = format!("{}，{}", "甲".repeat(40), "乙".repeat(40));
        assert_eq!(title(&clause), "甲".repeat(40));
        let words = "compare the baseline against the boundary loss variant with lambda 0.3 on every seed";
        assert!(words.starts_with(&title(words)) && title(words).ends_with(" variant with"), "{}", title(words));
        assert_eq!(title(&"丙".repeat(70)).chars().count(), 60);
        assert_eq!(title("短"), "短");
    }

    fn state(d: &Path) -> Shared {
        crate::mock_state(None, d.join("p"), d.join("l"), d.join("w"), None).unwrap()
    }

    fn write_meeting(root: &Path, items: &[&str]) {
        let dir = root.join("private/LoreCouncil/meetings/m1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("meeting.toml"), "id = \"m1\"\npurpose = \"試新的損失函數\"\n").unwrap();
        let items: Vec<_> = items.iter().map(|t| json!({ "at": "2026-12-21T10:00:00Z", "text": t })).collect();
        std::fs::write(dir.join("minutes.json"), json!({ "items": items }).to_string()).unwrap();
    }

    /// The test state, reading meetings from `root` instead of the mock list; still no engine.
    fn on_disk(d: &Path, root: &Path) -> Shared {
        let mut s = state(d);
        let inner = Arc::get_mut(&mut s).unwrap();
        inner.mock_mode = false;
        inner.home = Some(lore_home::Home::at(root));
        s
    }

    #[tokio::test]
    async fn a_sorted_meeting_becomes_a_study() {
        let d = tempfile::tempdir().unwrap();
        write_meeting(d.path(), &[
            "【整理】結論：影像切成 512 的方塊",
            "【整理】決定：依病人切分",
            "【整理】決定：主幹用 U-Net",
            "【整理】決定：損失加上邊界項",
            "【整理】決定：加邊界項和不加各跑一次",
            "【整理】待辦（daidai）：整理標註",
            "【整理】未解：外部資料夠不夠？",
            "【整理】結論：下週再談",
            "【整理】待辦：在外部資料上再跑一次",
        ]);
        let s = on_disk(&d.path().join("app"), d.path());
        let (_, route) = fake(
            r#"{"items":[{"n":1,"place":"data","label":"內容"},{"n":2,"place":"data","label":"切分"},{"n":3,"place":"method","label":"模型"},
               {"n":4,"place":"method","label":"方程式"},{"n":5,"place":"experiment","label":""},{"n":6,"place":"data","label":"標註"},{"n":8,"place":"experiment","label":""}]}"#,
        );
        let Ok(meeting) = meeting_of(&s, "m1") else { panic!("the meeting reads") };
        let Ok(b) = create(&s, "邊界研究", meeting, Some(&route)).await else { panic!("the study is made") };
        let block = |k: &str| b.blocks.iter().find(|x| x.kind == k).unwrap();
        let value = |k: &str, l: &str| block(k).fields.iter().find(|f| f.label == l).map(|f| f.value.as_str());
        assert_eq!(value("data", "內容"), Some("影像切成 512 的方塊"));
        assert_eq!((value("data", "數量"), value("data", "切分")), (Some(""), Some("依病人切分")));
        assert_eq!((value("method", "方程式"), value("method", "方程式說明")), (Some(""), Some("損失加上邊界項")));
        assert_eq!((block("data").state.as_str(), block("test").state.as_str()), ("draft", ""));
        assert_eq!((b.experiments.len(), b.experiments[0].change.as_str(), b.experiments[1].id.as_str(), b.experiments[1].change.as_str()), (2, "加邊界項和不加各跑一次", "E2", "在外部資料上再跑一次"));
        let md = &b.plans[0].markdown;
        assert!(md.contains("## 目的\n試新的損失函數"), "{md}");
        assert!(md.contains("## 未解\n- 外部資料夠不夠？") && md.contains("## 待辦\n- daidai：整理標註"), "{md}");
        assert!(md.contains("## 其他\n- 結論：下週再談") && !md.contains(NO_MODEL) && !md.contains("主幹"), "{md}");
        let step = &b.timeline[0];
        assert_eq!((step.what.as_str(), step.why.as_str(), step.by.as_str()), ("從 L-Council 會議開始", "試新的損失函數", "author"));
        assert_eq!(s.store.load_study(&b.study.id).unwrap(), b);
    }

    async fn call(s: &Shared, id: &str, name: &str) -> (u16, serde_json::Value) {
        use tower::ServiceExt;
        let req = axum::http::Request::post("/api/studies/from-council")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(json!({ "meeting_id": id, "name": name }).to_string()))
            .unwrap();
        let res = crate::router(s.clone()).oneshot(req).await.unwrap();
        let status = res.status().as_u16();
        let body = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    #[tokio::test]
    async fn the_route_makes_a_study_without_a_model() {
        let d = tempfile::tempdir().unwrap();
        write_meeting(d.path(), &["結論：固定三組種子"]);
        let s = on_disk(&d.path().join("app"), d.path());
        assert_eq!(call(&s, "nope", "研究").await.0, 404);
        assert_eq!(call(&s, "m1", " ").await.0, 400);
        let (status, body) = call(&s, "m1", "種子研究").await;
        assert_eq!(status, 200, "{body}");
        let md = body["plans"][0]["markdown"].as_str().unwrap();
        assert!(md.contains(NO_MODEL) && md.contains("- 結論：固定三組種子") && body["experiments"] == json!([]), "{md}");
        // a second one does not overwrite the first
        assert_ne!(call(&s, "m1", "又一個").await.1["study"]["id"], body["study"]["id"]);

        write_meeting(d.path(), &["想法：也許"]);
        let (status, body) = call(&s, "m1", "空的").await;
        let md = body["plans"][0]["markdown"].as_str().unwrap();
        assert!(status == 200 && md.contains("可以帶入") && !md.contains(NO_MODEL), "{md}");
    }

    #[tokio::test]
    async fn the_mock_meetings_work_without_a_model() {
        let d = tempfile::tempdir().unwrap();
        let s = state(d.path());
        let (status, body) = call(&s, "m-demo-boundary", "示範").await;
        let md = body["plans"][0]["markdown"].as_str().unwrap();
        assert!(status == 200 && md.contains(NO_MODEL) && md.contains("## 待辦\n- 先跑標準 U-Net"), "{md}");
    }
}
