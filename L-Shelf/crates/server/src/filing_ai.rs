//! 歸位 phase D: where a file the rules cannot place goes, guessed by models with 4–8 bilingual
//! labels (English + Traditional Chinese) for L-Shelf's search and optional Finder tag sync.
//!
//! Strict local-first 2-stage pipeline:
//! 1. Local model (`shelf-filing-files`) inspects EVERY file first — judging `personal` (privacy
//!    gate), target folder, and bilingual search labels.
//! 2. Optional cloud refinement (`shelf-filing-papers`, Claude Haiku) runs ONLY for papers / slide
//!    decks (`Ask::cloud && !Ask::forced_personal`) that local already reviewed and cleared
//!    (`reviewed_local && !personal`), sending first-pages text only — never file name or path.
//!
//! A local answer must name one of [`TARGETS`] word for word (or legacy aliases via
//! [`normalize_target`]); even when target is unknown, local `personal` verdicts and bilingual
//! search labels are kept. Answers are stored by content id in `<catalog>/filing-ai.json` (local
//! only), and a model-placed row never moves automatically (`filing::certain` is false).

use crate::filing::{OPEN, Plan, Row};
use lore_llm::{LlmProvider, LlmRequest, Message, complete_json};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const FILE: &str = "filing-ai.json";
const PAPER_BATCH: usize = 10;
const FILE_BATCH: usize = 8;
const PAPER_TEXT: usize = 1200;
const FILE_TEXT: usize = 600;

/// The hours of the local day in which the off-hours job (`loreshelf-cli auto`) may run: from
/// `start` (in) to `end` (out), in seconds since local midnight. A window may cross midnight
/// (`23:00-05:00`). There is no "any time" value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    start: u32,
    end: u32,
}

/// The author's word (2026-12-06): the off-hours job runs only from 03:00 to 06:00.
pub const AUTO_HOURS: Window = Window { start: 3 * 3600, end: 6 * 3600 };

const DAY: u32 = 24 * 3600;

impl Window {
    /// `HH:MM-HH:MM` (24 hours); an empty window (same start and end) is refused.
    pub fn parse(s: &str) -> Result<Window, String> {
        let bad = || format!("時段要寫成 HH:MM-HH:MM（例如 03:00-06:00）：{s}");
        let (a, b) = s.trim().split_once(['-', '–']).ok_or_else(bad)?;
        let time = |t: &str| -> Option<u32> {
            let (h, m) = t.trim().split_once(':')?;
            if h.is_empty() || h.len() > 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|c| c.is_ascii_digit()) {
                return None;
            }
            let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
            (h < 24 && m < 60).then_some(h * 3600 + m * 60)
        };
        let (start, end) = (time(a).ok_or_else(bad)?, time(b).ok_or_else(bad)?);
        if start == end {
            return Err(bad());
        }
        Ok(Window { start, end })
    }

    /// Is the local time `t` (seconds since midnight) inside the window? The start is in, the end is out.
    pub fn contains(&self, t: u32) -> bool {
        if self.start < self.end { (self.start..self.end).contains(&t) } else { t >= self.start || t < self.end }
    }

    /// How long until the window ends, from `t` inside it; `None` when `t` is outside.
    pub fn left(&self, t: u32) -> Option<Duration> {
        if !self.contains(t) {
            return None;
        }
        let secs = if self.end > t { self.end - t } else { DAY - t + self.end };
        Some(Duration::from_secs(u64::from(secs)))
    }

    /// `03:00–06:00`
    pub fn label(&self) -> String {
        format!("{}–{}", clock_label(self.start), self.end_label())
    }

    /// `06:00`
    pub fn end_label(&self) -> String {
        clock_label(self.end)
    }
}

fn clock_label(secs: u32) -> String {
    format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// Seconds since local midnight, now.
pub fn local_secs_of_day() -> u32 {
    use chrono::Timelike;
    chrono::Local::now().time().num_seconds_from_midnight()
}

/// How long a job may still run: `None` = no limit; `Some(ZERO)` = the time is up.
pub type TimeLeft<'a> = &'a dyn Fn() -> Option<Duration>;

fn time_is_up(left: TimeLeft<'_>) -> bool {
    left().is_some_and(|d| d.is_zero())
}

/// `f`, unless the time left runs out first: then `None` and `f` is dropped (its answer is lost).
pub async fn within<T>(left: TimeLeft<'_>, f: impl Future<Output = T>) -> Option<T> {
    match left() {
        None => Some(f.await),
        Some(d) if d.is_zero() => None,
        Some(d) => tokio::time::timeout(d, f).await.ok(),
    }
}

/// What a [`run_until`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Unique files asked / answered.
    pub asked: usize,
    pub answered: usize,
    /// Files whose batch is finished (answered or not) of `total`.
    pub done: usize,
    pub total: usize,
    /// The time ran out before every batch was asked.
    pub stopped: bool,
}

/// The places a local answer may name (a research one also names a topic).
pub const TARGETS: [&str; 25] = [
    "Research/Papers",
    "Research/Manuscripts",
    "Research/Slides",
    "Research/Datasets",
    "Research/Code",
    "Grants/NSTC",
    "Grants/Proposals",
    "Projects",
    "Courses",
    "School/Travel",
    "School/Funding",
    "School/Forms",
    "School/IRB",
    "Career",
    "Mentoring",
    "Library/Books",
    "Library/Languages",
    "Library/Templates",
    "Software/Manuals",
    "Personal/IDs",
    "Personal/Finance",
    "Personal/Medical",
    "Personal/Contracts",
    "Media/Photos",
    "Archive",
];

/// Map legacy target names from earlier plans/guesses onto the current target tree.
pub fn normalize_target(t: &str) -> &str {
    match t.trim() {
        "Templates" => "Library/Templates",
        "Learning/Languages" => "Library/Languages",
        other => other,
    }
}

/// Normalize a model-returned `(target, topic)` pair so common valid subpaths emitted by small
/// local models (`Courses/Biomechanics`, `Archive/2025`, `Research/Biomechanics/Papers`) are
/// rescued cleanly instead of being discarded.
fn normalize_target_and_topic(raw_target: &str, raw_topic: &str) -> (String, String) {
    let t = normalize_target(raw_target);
    let mut topic = clean_topic(raw_topic);
    if t.starts_with("Courses/") {
        return ("Courses".into(), String::new());
    }
    if t.starts_with("Archive/") {
        return ("Archive".into(), String::new());
    }
    if let Some(rest) = t.strip_prefix("Research/") {
        let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() == 2 && matches!(parts[1], "Papers" | "Manuscripts" | "Slides" | "Datasets" | "Code") {
            if topic.is_empty() {
                topic = clean_topic(parts[0]);
            }
            return (format!("Research/{}", parts[1]), topic);
        }
    }
    (t.to_string(), topic)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Guess {
    /// One of [`TARGETS`].
    pub target: String,
    /// The research topic, in English (research targets only).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub topic: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// `cloud` or `local`.
    pub by: String,
    /// Local model flagged this file as containing personal data (blocks cloud forever).
    #[serde(default)]
    pub personal: bool,
    /// True once the local model has inspected this file (required before any cloud route).
    #[serde(default)]
    pub reviewed_local: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Guesses {
    pub version: u32,
    /// content id → guess
    pub guesses: BTreeMap<String, Guess>,
}

impl Guesses {
    pub fn file(catalog_dir: &Path) -> PathBuf {
        catalog_dir.join(FILE)
    }
    pub fn load(catalog_dir: &Path) -> Guesses {
        std::fs::read(Guesses::file(catalog_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Guesses { version: 1, ..Guesses::default() })
    }
    pub fn save(&self, catalog_dir: &Path) -> Result<(), String> {
        let b = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        lore_catalog::store::write_atomic(&Guesses::file(catalog_dir), &b).map_err(|e| e.to_string())
    }
}

/// One file to ask about.
#[derive(Debug, Clone)]
pub struct Ask {
    pub id: String,
    pub name: String,
    pub text: String,
    /// A paper or slide deck with text: may go to the cloud AFTER passing local privacy check.
    pub cloud: bool,
    /// Already known to be personal data (folder policy / xattr / author): local only, force personal=true.
    pub forced_personal: bool,
}

fn clip(s: &str, n: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect()
}

const PAPER_SYSTEM: &str = "You sort a researcher's papers and slide decks into research topics. Each item is the first text of one document (PDF extraction, may be broken). For each, give:\n- topic: the research area it belongs to, 1–3 English words joined with underscores `_` and NO spaces (e.g. \"Medical_Image_Segmentation\", \"Fuzzy_Systems\", \"Trauma_CXR\"). Reuse a topic from the list given when one fits.\n- labels: 4–8 bilingual search keywords combining English and Traditional Chinese terms (e.g. \"Trauma\", \"CXR\", \"外傷\", \"胸部X光\", \"內科\", method names, datasets, venue).\nAnswer every item; copy its k.";

const FILE_SYSTEM: &str = "你幫一位研究者把散落的檔案歸到他的新資料夾，並先做隱私判斷。每個檔案有檔名和開頭的文字（可能沒有）。\n特別注意：國科會／科技部專題研究計畫書（如表 CM03、計畫申請、審查意見回覆、結案報告）不是論文，請歸到 Grants/NSTC（其他研究計畫書歸 Grants/Proposals），不要放進 Research/.../Papers。\n對每個檔案回答：\n- target：只能從下面清單照抄一個；真的判斷不了就寫 unknown。\n- topic：target 是 Research/ 開頭時，給研究主題，1–3 個英文詞以底線 `_` 連接、不可包含空白（例如 Medical_Imaging、Trauma_CXR）；其他留空。\n- personal：布林值。只要檔案包含個人資料（個人證件、醫療／健檢紀錄、財務／報稅／銀行帳戶／收據發票、合約、個人隱私資訊）就填 true；學術論文、程式碼、一般公開文件填 false。\n- labels：4–8 個雙語關鍵字（同時包含英文與繁體中文搜尋詞，例如 Trauma、CXR、外傷、胸部X光、內科、國科會計畫）。\n清單：\n";

pub fn paper_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "items": { "type": "array", "items": {
            "type": "object",
            "properties": { "k": { "type": "string" }, "topic": { "type": "string" }, "labels": { "type": "array", "items": { "type": "string" } } },
            "required": ["k", "topic", "labels"],
            "additionalProperties": false
        } } },
        "required": ["items"],
        "additionalProperties": false
    })
}

pub fn file_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "items": { "type": "array", "items": {
            "type": "object",
            "properties": {
                "k": { "type": "string" },
                "target": { "type": "string" },
                "topic": { "type": "string" },
                "personal": { "type": "boolean" },
                "labels": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["k", "target", "personal", "labels"],
            "additionalProperties": false
        } } },
        "required": ["items"],
        "additionalProperties": false
    })
}

/// A cloud request: the text only, keyed `d1`, `d2`, … — no name, no path, no folder.
pub fn paper_request(batch: &[&Ask], topics: &[String]) -> LlmRequest {
    let list = batch.iter().enumerate().map(|(i, a)| format!("- k: d{}\n  text: {}", i + 1, clip(&a.text, PAPER_TEXT))).collect::<Vec<_>>().join("\n");
    let known = if topics.is_empty() { String::new() } else { format!("Topics so far: {}\n\n", topics.join("; ")) };
    let mut req = LlmRequest::chat(PAPER_SYSTEM, vec![Message::user(format!("{known}Documents ({}):\n{list}", batch.len()))]);
    req.json_schema = Some(paper_schema());
    req.max_tokens = 4000;
    req
}

/// A local request: name and first text.
pub fn file_request(batch: &[&Ask], topics: &[String]) -> LlmRequest {
    let list = batch.iter().enumerate().map(|(i, a)| format!("- k: f{}\n  檔名: {}\n  開頭: {}", i + 1, a.name, clip(&a.text, FILE_TEXT))).collect::<Vec<_>>().join("\n");
    let known = if topics.is_empty() { String::new() } else { format!("已有的研究主題（合適就沿用）：{}\n\n", topics.join("; ")) };
    let mut req = LlmRequest::chat(format!("{FILE_SYSTEM}{}", TARGETS.join("\n")), vec![Message::user(format!("{known}檔案（{} 個）：\n{list}", batch.len()))]);
    req.json_schema = Some(file_schema());
    req.max_tokens = 3000;
    req
}

fn labels_of(x: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in x["labels"].as_array().into_iter().flatten().filter_map(|l| l.as_str()) {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if !l.is_empty()
            && l.chars().count() <= 40
            && !l.chars().any(|c| c.is_control())
            && !out.iter().any(|o| o.to_lowercase() == l.to_lowercase())
        {
            out.push(l);
        }
    }
    out.truncate(8);
    out
}

/// A topic usable as a folder name: ASCII words joined by `_` (no spaces), at most 4 words, at most 40 chars.
pub fn clean_topic(t: &str) -> String {
    let t: String = t.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { ' ' }).collect();
    let words: Vec<&str> = t.split_whitespace().take(4).collect();
    let t = words.join("_").chars().take(40).collect::<String>().trim_matches('_').to_string();
    if matches!(t.to_lowercase().as_str(), "unknown" | "none" | "misc" | "other" | "general" | "n_a" | "na") { String::new() } else { t }
}

/// The answers to one batch, by the asked file's id. For local answers, even when target is
/// unknown or invalid, `personal` verdicts and bilingual labels are retained so the privacy gate
/// and search labels are never lost.
pub fn read_answer(v: &Value, batch: &[&Ask], cloud: bool) -> BTreeMap<String, Guess> {
    let prefix = if cloud { "d" } else { "f" };
    let mut out = BTreeMap::new();
    for x in v["items"].as_array().into_iter().flatten() {
        let Some(i) = x["k"].as_str().and_then(|k| k.trim().strip_prefix(prefix)).and_then(|n| n.parse::<usize>().ok()) else { continue };
        let Some(a) = i.checked_sub(1).and_then(|i| batch.get(i)) else { continue };
        let (target, topic) = if cloud {
            ("Research/Papers".to_string(), clean_topic(x["topic"].as_str().unwrap_or("")))
        } else {
            normalize_target_and_topic(x["target"].as_str().unwrap_or(""), x["topic"].as_str().unwrap_or(""))
        };
        let labels = labels_of(x);
        let personal = x["personal"].as_bool().unwrap_or(false) || a.forced_personal || (!cloud && target.starts_with("Personal/"));
        let valid_target = TARGETS.contains(&target.as_str()) && !(target.starts_with("Research/") && topic.is_empty());
        if !valid_target {
            // A local answer is always kept, even an empty one: it is the local review, and a file the
            // model could not place must not be asked again every run.
            if !cloud {
                out.insert(
                    a.id.clone(),
                    Guess {
                        target: String::new(),
                        topic: String::new(),
                        labels,
                        by: "local".into(),
                        personal,
                        reviewed_local: true,
                    },
                );
            }
            continue;
        }
        let topic = if target.starts_with("Research/") { topic } else { String::new() };
        out.insert(
            a.id.clone(),
            Guess {
                target,
                topic,
                labels,
                by: if cloud { "cloud" } else { "local" }.into(),
                personal,
                reviewed_local: !cloud,
            },
        );
    }
    out
}

fn known_topics(g: &Guesses) -> Vec<String> {
    let mut topics: Vec<String> = g.guesses.values().filter(|x| !x.topic.is_empty()).map(|x| x.topic.clone()).collect();
    topics.sort();
    topics.dedup();
    topics
}

/// Strict local-first 2-stage pipeline:
/// 1. Every file not yet reviewed locally goes to `local` first (saved per batch).
/// 2. Only if `cloud` is `Some`, papers/decks (`a.cloud && !a.forced_personal`) that local cleared
///    (`reviewed_local && !personal && by != "cloud"`) are refined by `cloud` (text only).
/// Returns (unique asked, unique answered).
pub async fn run(catalog_dir: &Path, asks: &[Ask], cloud: Option<&dyn LlmProvider>, local: &dyn LlmProvider, progress: impl FnMut(usize, usize)) -> Result<(usize, usize), String> {
    let o = run_until(catalog_dir, asks, cloud, local, progress, &|| None).await?;
    Ok((o.asked, o.answered))
}

/// [`run`] with a time limit (`left`): no batch is started once the time is up, and a request
/// still running at that moment is dropped with its answers (nothing is sent to a model after
/// the limit). Every batch is saved to `<catalog>/filing-ai.json` as soon as it is through, also
/// on the way out at the limit, so the next run asks only what has no answer yet.
pub async fn run_until(catalog_dir: &Path, asks: &[Ask], cloud: Option<&dyn LlmProvider>, local: &dyn LlmProvider, mut progress: impl FnMut(usize, usize), left: TimeLeft<'_>) -> Result<Outcome, String> {
    let mut g = Guesses::load(catalog_dir);
    let mut asked_ids: HashSet<String> = HashSet::new();
    let mut answered_ids: HashSet<String> = HashSet::new();
    let mut stopped = false;

    // Stage 1: Local privacy gate + initial classification & bilingual labels
    let local_todo: Vec<&Ask> = asks
        .iter()
        .filter(|a| g.guesses.get(&a.id).is_none_or(|x| !x.reviewed_local))
        .collect();
    for a in &local_todo {
        asked_ids.insert(a.id.clone());
    }
    let s1_total = local_todo.len();
    let mut total = s1_total;
    let mut done = 0usize;
    let mut failed = 0usize;
    for chunk in local_todo.chunks(FILE_BATCH) {
        if time_is_up(left) {
            stopped = true;
            break;
        }
        let mut ask: Vec<&Ask> = chunk.to_vec();
        for _ in 0..2 {
            if ask.is_empty() {
                break;
            }
            let topics = known_topics(&g);
            let req = file_request(&ask, &topics);
            let Some(res) = within(left, complete_json(local, &req)).await else {
                stopped = true;
                break;
            };
            match res {
                Ok(v) => {
                    let got = read_answer(&v, &ask, false);
                    for id in got.keys() {
                        answered_ids.insert(id.clone());
                    }
                    ask.retain(|a| !got.contains_key(&a.id));
                    for (id, mut ng) in got {
                        let prev = g.guesses.get(&id);
                        if prev.is_some_and(|p| p.personal) {
                            ng.personal = true;
                        }
                        // An earlier cloud answer keeps its target, topic, labels and `by`; the local
                        // review adds only its verdict. A local "personal" verdict takes the entry over
                        // as before (a personal file is never filed by a cloud answer).
                        if let Some(p) = prev.filter(|p| p.by == "cloud" && !ng.personal) {
                            ng = Guess { personal: false, reviewed_local: true, ..p.clone() };
                        }
                        g.guesses.insert(id, ng);
                    }
                }
                Err(e) => {
                    failed += 1;
                    eprintln!("一批沒有結果：{e}");
                    if answered_ids.is_empty() && failed >= 2 {
                        return Err(format!("模型沒有回答：{e}"));
                    }
                    break;
                }
            }
        }
        g.save(catalog_dir)?;
        if stopped {
            break;
        }
        done += chunk.len();
        progress(done, s1_total);
    }

    // Stage 2: Optional cloud refinement — strictly after local clearance (`reviewed_local && !personal`)
    if let Some(cp) = cloud.filter(|_| !stopped) {
        let cloud_todo: Vec<&Ask> = asks
            .iter()
            .filter(|a| {
                a.cloud
                    && !a.forced_personal
                    && g.guesses
                        .get(&a.id)
                        .is_some_and(|x| x.reviewed_local && !x.personal && x.by != "cloud" && (x.target.is_empty() || x.target.starts_with("Research/")))
            })
            .collect();
        for a in &cloud_todo {
            asked_ids.insert(a.id.clone());
        }
        let grand_total = s1_total + cloud_todo.len();
        total = grand_total;
        let mut cloud_failed = 0usize;
        for chunk in cloud_todo.chunks(PAPER_BATCH) {
            if time_is_up(left) {
                stopped = true;
                break;
            }
            let mut ask: Vec<&Ask> = chunk.to_vec();
            for _ in 0..2 {
                if ask.is_empty() {
                    break;
                }
                let topics = known_topics(&g);
                let req = paper_request(&ask, &topics);
                let Some(res) = within(left, complete_json(cp, &req)).await else {
                    stopped = true;
                    break;
                };
                match res {
                    Ok(v) => {
                        let got = read_answer(&v, &ask, true);
                        for (id, cg) in got {
                            answered_ids.insert(id.clone());
                            let prev = g.guesses.get(&id);
                            let target = match prev {
                                Some(p) if p.target.starts_with("Research/") => p.target.clone(),
                                _ => "Research/Papers".to_string(),
                            };
                            let topic = if !cg.topic.is_empty() {
                                cg.topic
                            } else {
                                prev.map(|p| p.topic.clone()).unwrap_or_default()
                            };
                            let mut labels = cg.labels;
                            if let Some(p) = prev {
                                for l in &p.labels {
                                    if !labels.iter().any(|o| o.to_lowercase() == l.to_lowercase()) {
                                        labels.push(l.clone());
                                    }
                                }
                            }
                            labels.truncate(8);
                            g.guesses.insert(
                                id,
                                Guess {
                                    target,
                                    topic,
                                    labels,
                                    by: "cloud".into(),
                                    personal: false,
                                    reviewed_local: true,
                                },
                            );
                        }
                        ask.retain(|a| g.guesses.get(&a.id).is_none_or(|x| x.by != "cloud"));
                    }
                    Err(e) => {
                        cloud_failed += 1;
                        eprintln!("一批沒有結果：{e}");
                        if answered_ids.is_empty() && cloud_failed >= 2 {
                            return Err(format!("模型沒有回答：{e}"));
                        }
                        break;
                    }
                }
            }
            g.save(catalog_dir)?;
            if stopped {
                break;
            }
            done += chunk.len();
            progress(done, grand_total);
        }
    }
    Ok(Outcome { asked: asked_ids.len(), answered: answered_ids.len(), done, total, stopped })
}

/// Words that say nothing about what a file is about (its format, "a document", a bare year).
const EMPTY_LABELS: [&str; 49] = [
    "null", "none", "na", "untitled", "pdf", "document", "documents", "file", "files", "doc", "docx", "csv", "xlsx", "pptx", "text", "data", "code", "script", "programming", "research", "paper", "papers", "report", "notes", "note", "misc", "other", "unknown", "general", "metadata", "sample", "test", "draft", "version", "final", "academic", "study", "slides",
    "無", "未命名", "檔案", "文件", "資料", "筆記", "報告", "其他", "未知", "草稿", "測試",
];

/// What the page shows and the neighbours are weighed by: id → the research topic (after the
/// author's merges) then the bilingual labels, without the empty ones and bare numbers; at most 8.
pub fn shown_labels(catalog_dir: &Path) -> std::collections::HashMap<String, Vec<String>> {
    let merges = crate::filing::Settings::load(catalog_dir).map(|s| s.topics).unwrap_or_default();
    let merged: BTreeMap<String, &String> = merges.iter().map(|(k, v)| (norm(k), v)).collect();
    let mut out = std::collections::HashMap::new();
    for (id, g) in Guesses::load(catalog_dir).guesses {
        let topic = clean_topic(&g.topic);
        let topic = merged.get(&norm(&topic)).map(|t| (*t).clone()).unwrap_or(topic);
        let mut labels: Vec<String> = Vec::new();
        for l in std::iter::once(topic).chain(g.labels) {
            let k = label_norm(&l);
            if k.is_empty() || k.chars().all(|c| c.is_ascii_digit()) || EMPTY_LABELS.contains(&k.as_str()) || labels.iter().any(|x| label_norm(x) == k) {
                continue;
            }
            labels.push(l);
        }
        labels.truncate(8);
        if !labels.is_empty() {
            out.insert(id, labels);
        }
    }
    out
}

/// ASCII normalization for English folder / topic matching (`clean_topic`, `match_topic`).
fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()
}

/// Unicode normalization for bilingual labels (preserves CJK and non-ASCII alphanumerics).
fn label_norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// An existing topic folder with the same name (ignoring case, spaces, `_` and `-`), or one whose
/// name contains the other's (three letters at least); else `None` (a new topic).
pub fn match_topic<'a>(topic: &str, existing: &'a [String]) -> Option<&'a String> {
    let t = norm(topic);
    if t.is_empty() {
        return None;
    }
    existing.iter().find(|e| norm(e) == t).or_else(|| {
        existing.iter().filter(|e| {
            let n = norm(e);
            n.len() >= 3 && (t.contains(&n) || n.contains(&t) && t.len() >= 3)
        })
        .min_by_key(|e| e.len())
    })
}

/// The research topic folders already in the plan or in the new tree.
pub fn topics(plan: &Plan) -> Vec<String> {
    let mut out: Vec<String> = plan.rows.iter().filter_map(|r| r.target.as_deref()).filter_map(|t| t.strip_prefix("Research/")).map(|t| t.split('/').next().unwrap_or("").to_string()).filter(|t| !t.is_empty() && t != OPEN).collect();
    if let Ok(rd) = std::fs::read_dir(plan.root.join("Research")) {
        out.extend(rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()));
    }
    out.sort();
    out.dedup();
    out
}

/// Existing course folders (`Courses/<Term>` or `Courses/<Term>/<Course>`) in the plan or on disk.
pub fn courses(plan: &Plan) -> Vec<String> {
    let mut out: Vec<String> = plan
        .rows
        .iter()
        .filter_map(|r| r.target.as_deref())
        .filter(|t| t.starts_with("Courses/") && !t.contains(OPEN))
        .map(String::from)
        .collect();
    let base = plan.root.join("Courses");
    if let Ok(rd) = std::fs::read_dir(&base) {
        for e in rd.flatten().filter(|e| e.path().is_dir()) {
            let term = e.file_name().to_string_lossy().to_string();
            if term.is_empty() || term.starts_with('.') || term.chars().any(char::is_whitespace) {
                continue;
            }
            let mut has_child = false;
            if let Ok(sub) = std::fs::read_dir(e.path()) {
                for ce in sub.flatten().filter(|ce| ce.path().is_dir()) {
                    let course = ce.file_name().to_string_lossy().to_string();
                    if course.is_empty() || course.starts_with('.') || course.chars().any(char::is_whitespace) {
                        continue;
                    }
                    has_child = true;
                    out.push(format!("Courses/{term}/{course}"));
                }
            }
            if !has_child {
                out.push(format!("Courses/{term}"));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn labels_indicate_course(labels: &[String]) -> bool {
    labels.iter().any(|l| {
        matches!(
            label_norm(l).as_str(),
            "homework" | "coursework" | "lecturenotes" | "assignment" | "hw" | "homeworksolution" | "作業" | "講義" | "課程作業" | "期中考" | "期末考"
        )
    })
}

/// Fills the rows the rules left open (no place, or `Research/?/…`) from the answers: flags
/// `by-model` (and `new-topic`), the reason says which model. Also marks `personal` / `sensitive`
/// flags whenever the local model flagged the item as personal data.
pub fn apply(plan: &mut Plan, g: &Guesses, merges: &BTreeMap<String, String>) {
    let existing = topics(plan);
    let merged: BTreeMap<String, &String> = merges.iter().map(|(k, v)| (norm(k), v)).collect();
    for r in plan.rows.iter_mut() {
        if r.id.is_empty() {
            continue;
        }
        let Some(x) = g.guesses.get(&r.id) else { continue };
        if x.personal {
            for flag in ["personal", "sensitive"] {
                if !r.flags.iter().any(|f| f == flag) {
                    r.flags.push(flag.into());
                }
            }
        }
        let open = r.target.as_deref().is_none_or(|t| t.contains(OPEN));
        if !open {
            continue;
        }
        let (target, raw_topic) = normalize_target_and_topic(&x.target, &x.topic);
        if target.is_empty() {
            if x.reviewed_local && r.target.is_none() {
                if labels_indicate_course(&x.labels) {
                    let inferred = Guess { target: "Courses".into(), topic: String::new(), ..x.clone() };
                    place_row(r, &inferred, &existing);
                } else if r.reason == "規則判斷不了" {
                    r.reason = "規則與本機模型皆未決定去向".into();
                }
            }
            continue;
        }
        if let Some(leaf) = target.strip_prefix("Research/") {
            if raw_topic.is_empty() {
                // Model identified the research leaf (e.g. Papers / Datasets) but left topic open:
                // expose `Research/?/<leaf>` so the UI offers the 1-click topic picker instead of
                // misleadingly reporting "規則判斷不了".
                if r.target.is_none() {
                    r.target = Some(format!("Research/{OPEN}/{leaf}"));
                    if !r.flags.iter().any(|f| f == "need-topic") {
                        r.flags.push("need-topic".into());
                    }
                    let who = if x.by == "cloud" { "Claude 看內容" } else { "本機模型" };
                    r.reason = format!("{who}建議 {target}（請選研究主題）");
                }
                continue;
            }
        }
        let topic = merged.get(&norm(&raw_topic)).map(|to| crate::filing::sanitize_folder_segment(to)).unwrap_or(raw_topic);
        let x = Guess { target, topic, ..x.clone() };
        place_row(r, &x, &existing);
    }
}

fn place_row(r: &mut Row, x: &Guess, existing: &[String]) {
    let target = if let Some(leaf) = x.target.strip_prefix("Research/") {
        // a rule's own leaf wins (`Research/?/Manuscripts` stays a manuscript)
        let leaf = r.target.as_deref().and_then(|t| t.strip_prefix(&format!("Research/{OPEN}/"))).unwrap_or(leaf).to_string();
        let topic = match match_topic(&x.topic, existing) {
            Some(e) => crate::filing::sanitize_folder_segment(e),
            None => {
                r.flags.push("new-topic".into());
                crate::filing::sanitize_folder_segment(&x.topic)
            }
        };
        format!("Research/{topic}/{leaf}")
    } else {
        x.target.clone()
    };
    r.target = Some(target);
    r.flags.retain(|f| f != "need-topic");
    r.flags.push("by-model".into());
    let who = if x.by == "cloud" { "Claude 看內容" } else { "本機模型" };
    r.reason = if x.labels.is_empty() { who.to_string() } else { format!("{who}：{}", x.labels.join(", ")) };
}

/// Curated Finder tags to write for an entry: up to 5 curated labels + `個人資料` when sensitive
/// or personal. Always empty for units (`project`, `dataset`, `package`) and `secret` items.
pub fn tags_for_entry(e: &crate::index::Entry, shown: &std::collections::HashMap<String, Vec<String>>) -> Vec<String> {
    if matches!(e.item.kind.as_str(), "project" | "dataset" | "package") {
        return Vec::new();
    }
    if e.item.categories.iter().any(|c| c == "secret") || lore_catalog::category::secret_name(&e.item.kind, &e.item.name) {
        return Vec::new();
    }
    let mut tags: Vec<String> = shown.get(&e.item.id).map(|v| v.iter().take(5).cloned().collect()).unwrap_or_default();
    if e.item.sensitive || e.item.categories.iter().any(|c| c == "personal") {
        let pt = lore_catalog::category::PERSONAL_TAG;
        if !tags.iter().any(|t| lore_catalog::tags::is_personal_tag(t)) {
            tags.push(pt.to_string());
        }
    }
    tags
}

/// Whether `p` is eligible for Finder tag syncing: a regular file inside `settings.root` or one
/// of `settings.sources`, NOT inside `settings.keep`, and with no `.git` ancestor up to its base.
pub fn is_sync_eligible_path(p: &Path, settings: &crate::filing::Settings) -> bool {
    if !std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file()) {
        return false;
    }
    let base = std::iter::once(&settings.root)
        .chain(settings.sources.iter())
        .filter(|b| !b.as_os_str().is_empty() && p.starts_with(b))
        .max_by_key(|b| b.components().count());
    let Some(base) = base else { return false };
    if settings.keep.iter().any(|k| !k.as_os_str().is_empty() && p.starts_with(k)) {
        return false;
    }
    let mut cur = p.parent();
    while let Some(dir) = cur {
        if !dir.starts_with(base) {
            break;
        }
        if dir.join(".git").exists() {
            return false;
        }
        if dir == base {
            break;
        }
        cur = dir.parent();
    }
    true
}

/// Sync curated labels and `個人資料` tag to macOS Finder xattr for managed files (skipping
/// `settings.keep`, git repositories, units, and `secret` files). Returns how many files updated.
pub fn sync_tags_to_disk(entries: &[crate::index::Entry], catalog_dir: &Path, settings: &crate::filing::Settings) -> usize {
    if !settings.sync_finder_tags {
        return 0;
    }
    let shown = shown_labels(catalog_dir);
    let mut updated = 0;
    for e in entries {
        let tags = tags_for_entry(e, &shown);
        if tags.is_empty() {
            continue;
        }
        for raw in &e.paths {
            let p = Path::new(raw);
            if !is_sync_eligible_path(p, settings) {
                continue;
            }
            if matches!(lore_catalog::tags::sync_finder_tags(p, &tags), Ok(true)) {
                updated += 1;
            }
        }
    }
    updated
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_llm::types::{Capabilities, LlmResponse};
    use std::sync::{Arc, Mutex};

    /// Answers every item; records what it was sent and the provider call order.
    struct Mock {
        sent: Mutex<Vec<String>>,
        order: Arc<Mutex<Vec<&'static str>>>,
        role: &'static str,
    }

    impl Mock {
        fn new(role: &'static str, order: Arc<Mutex<Vec<&'static str>>>) -> Self {
            Self { sent: Mutex::new(Vec::new()), order, role }
        }
    }

    #[async_trait::async_trait]
    impl LlmProvider for Mock {
        fn id(&self) -> String {
            self.role.into()
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities { json: true, vision: false, web: false, streaming: false, context: 100_000, needs_network: false }
        }
        async fn send(&self, req: &LlmRequest) -> Result<LlmResponse, lore_llm::LlmError> {
            let u = req.messages[0].text();
            self.order.lock().unwrap().push(self.role);
            self.sent.lock().unwrap().push(u.clone());
            // (k, the item's lines)
            let mut ks: Vec<(String, String)> = Vec::new();
            for l in u.lines() {
                match l.trim().strip_prefix("- k: ") {
                    Some(k) => ks.push((k.to_string(), String::new())),
                    None => {
                        if let Some(last) = ks.last_mut() {
                            last.1.push_str(l);
                        }
                    }
                }
            }
            let items: Vec<Value> = ks
                .iter()
                .map(|(k, body)| match self.role {
                    "cloud" => {
                        if body.contains("trauma cxr") {
                            json!({ "k": k, "topic": "Trauma Imaging", "labels": ["Trauma", "CXR", "內科", "外傷", "pdf"] })
                        } else {
                            json!({ "k": k, "topic": "fuzzy systems!", "labels": ["fuzzy", "loss", "2025"] })
                        }
                    }
                    _ => {
                        if body.contains("odd") {
                            json!({ "k": k, "target": "School/Misc", "personal": false, "labels": [] })
                        } else if body.contains("medical_doi") {
                            json!({ "k": k, "target": "unknown", "personal": true, "labels": ["健檢", "Medical Record", "檔案"] })
                        } else if body.contains("forced_paper") {
                            json!({ "k": k, "target": "Research/Papers", "topic": "Trauma", "personal": false, "labels": ["強制個資"] })
                        } else if body.contains("trauma_cxr") {
                            json!({ "k": k, "target": "Research/Papers", "topic": "Trauma", "personal": false, "labels": ["Trauma", "外傷", "胸部X光"] })
                        } else if body.contains("fuzzy_draft") {
                            json!({ "k": k, "target": "Research/Papers", "topic": "Fuzzy", "personal": false, "labels": ["模糊系統"] })
                        } else {
                            json!({ "k": k, "target": "School/Travel", "personal": false, "labels": ["travel", "出差"] })
                        }
                    }
                })
                .collect();
            Ok(LlmResponse { text: json!({ "items": items }).to_string(), provider: self.role.into(), sources: vec![], usage: None })
        }
    }

    fn ask(id: &str, name: &str, cloud: bool) -> Ask {
        Ask { id: id.into(), name: name.into(), text: format!("text of {id}"), cloud, forced_personal: false }
    }

    fn hm(h: u32, m: u32) -> u32 {
        h * 3600 + m * 60
    }

    #[test]
    fn the_window_is_parsed() {
        assert_eq!(Window::parse("03:00-06:00").unwrap(), Window { start: hm(3, 0), end: hm(6, 0) });
        assert_eq!(Window::parse(" 3:30–06:15 ").unwrap(), Window { start: hm(3, 30), end: hm(6, 15) });
        let across = Window::parse("23:00-05:00").unwrap();
        assert_eq!((across.start, across.end), (hm(23, 0), hm(5, 0)));
        assert_eq!(across.label(), "23:00–05:00");
        for bad in ["", "03:00", "3-6", "03:00-", "-06:00", "24:00-06:00", "03:60-06:00", "03:00-06:0", "aa:00-06:00", "03:00-03:00", "03:00-06:00-07:00", "003:00-06:00"] {
            assert!(Window::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_default_window_is_three_to_six() {
        assert_eq!(AUTO_HOURS, Window::parse("03:00-06:00").unwrap());
        assert_eq!((AUTO_HOURS.label(), AUTO_HOURS.end_label()), ("03:00–06:00".to_string(), "06:00".to_string()));
    }

    #[test]
    fn a_time_is_inside_or_outside_the_window() {
        let w = AUTO_HOURS;
        assert!(w.contains(hm(3, 0)) && w.contains(hm(5, 59)) && w.contains(hm(5, 59) + 59));
        assert!(!w.contains(hm(6, 0)) && !w.contains(hm(2, 59)) && !w.contains(hm(10, 0)) && !w.contains(0));
        let across = Window::parse("23:00-05:00").unwrap();
        assert!(across.contains(hm(23, 0)) && across.contains(0) && across.contains(hm(4, 59)));
        assert!(!across.contains(hm(5, 0)) && !across.contains(hm(22, 59)) && !across.contains(hm(12, 0)));
    }

    #[test]
    fn the_end_of_the_window_from_a_time_inside_it() {
        let w = AUTO_HOURS;
        assert_eq!(w.left(hm(3, 0)), Some(Duration::from_secs(3 * 3600)));
        assert_eq!(w.left(hm(5, 59) + 30), Some(Duration::from_secs(30)));
        assert_eq!(w.left(hm(6, 0)), None);
        assert_eq!(w.left(hm(2, 59)), None);
        let across = Window::parse("23:00-05:00").unwrap();
        assert_eq!(across.left(hm(23, 30)), Some(Duration::from_secs(5 * 3600 + 1800)));
        assert_eq!(across.left(hm(1, 0)), Some(Duration::from_secs(4 * 3600)));
        assert_eq!(across.left(0), Some(Duration::from_secs(5 * 3600)));
        assert_eq!(across.left(hm(5, 0)), None);
    }

    /// Time left for a job: plenty while `ok()`, none after.
    fn plenty_until(ok: impl Fn() -> bool) -> impl Fn() -> Option<Duration> {
        move || Some(if ok() { Duration::from_secs(3600) } else { Duration::ZERO })
    }

    #[tokio::test]
    async fn the_model_step_stops_at_the_end_of_the_window_and_keeps_what_it_answered() {
        let t = tempfile::tempdir().unwrap();
        let order = Arc::new(Mutex::new(Vec::new()));
        let l = Mock::new("local", order);
        let asks: Vec<Ask> = (0..3 * FILE_BATCH).map(|i| ask(&format!("f{i:02}"), &format!("doc{i}.docx"), false)).collect();
        // the window ends after the second batch was asked
        let left = plenty_until(|| l.sent.lock().unwrap().len() < 2);
        let mut seen = Vec::new();
        let o = run_until(t.path(), &asks, None, &l, |d, n| seen.push((d, n)), &left).await.unwrap();
        assert_eq!(l.sent.lock().unwrap().len(), 2, "the third batch is never asked");
        assert!(o.stopped);
        assert_eq!((o.asked, o.answered, o.done, o.total), (24, 16, 16, 24));
        assert_eq!(seen, vec![(8, 24), (16, 24)]);
        // saved on disk, not only in memory
        let g = Guesses::load(t.path());
        assert_eq!(g.guesses.len(), 16);
        assert!(g.guesses["f00"].reviewed_local && g.guesses["f15"].reviewed_local && !g.guesses.contains_key("f16"));
        // a second run (no limit) asks only the rest
        let o2 = run_until(t.path(), &asks, None, &l, |_, _| {}, &|| None).await.unwrap();
        assert!(!o2.stopped);
        assert_eq!((o2.asked, o2.answered, o2.done, o2.total), (8, 8, 8, 8));
        assert_eq!(l.sent.lock().unwrap().len(), 3);
        assert_eq!(Guesses::load(t.path()).guesses.len(), 24);
    }

    #[tokio::test]
    async fn no_batch_is_asked_when_the_time_is_already_up() {
        let t = tempfile::tempdir().unwrap();
        let l = Mock::new("local", Arc::new(Mutex::new(Vec::new())));
        let asks = vec![ask("a", "a.docx", false)];
        let o = run_until(t.path(), &asks, None, &l, |_, _| {}, &|| Some(Duration::ZERO)).await.unwrap();
        assert!(o.stopped && o.answered == 0 && l.sent.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_file_the_local_model_could_not_place_is_not_asked_again() {
        let t = tempfile::tempdir().unwrap();
        let l = Mock::new("local", Arc::new(Mutex::new(Vec::new())));
        // the mock answers "School/Misc" (off the list) with no labels for a name with "odd"
        let asks = vec![ask("b", "odd.docx", false)];
        let (asked, answered) = run(t.path(), &asks, None, &l, |_, _| {}).await.unwrap();
        assert_eq!((asked, answered), (1, 1));
        let g = Guesses::load(t.path());
        let b = &g.guesses["b"];
        assert_eq!((b.target.as_str(), b.by.as_str(), b.personal, b.reviewed_local), ("", "local", false, true));
        assert!(b.labels.is_empty());
        let (asked, _) = run(t.path(), &asks, None, &l, |_, _| {}).await.unwrap();
        assert_eq!(asked, 0);
        assert_eq!(l.sent.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_local_review_keeps_the_cloud_answer_and_adds_its_verdict() {
        let t = tempfile::tempdir().unwrap();
        let l = Mock::new("local", Arc::new(Mutex::new(Vec::new())));
        let cloud = Guess { target: "Research/Papers".into(), topic: "Fuzzy_Systems".into(), labels: vec!["fuzzy".into()], by: "cloud".into(), personal: false, reviewed_local: false };
        let mut g = Guesses::default();
        g.guesses.insert("p_old".into(), cloud.clone());
        g.guesses.insert("medical_doi".into(), Guess { labels: vec!["x".into()], ..cloud.clone() });
        g.save(t.path()).unwrap();
        let asks = vec![ask("p_old", "ellrin_trauma_cxr.pdf", false), ask("medical_doi", "daidai_medical_doi.pdf", false)];
        let (asked, answered) = run(t.path(), &asks, None, &l, |_, _| {}).await.unwrap();
        assert_eq!((asked, answered), (2, 2));
        let g = Guesses::load(t.path());
        // the local model said Research/Papers/Trauma for p_old: the cloud answer stays, only the verdict is added
        assert_eq!(g.guesses["p_old"], Guess { reviewed_local: true, ..cloud });
        // a local "personal" verdict takes the entry over: never filed by the cloud answer, blocks cloud for good
        let m = &g.guesses["medical_doi"];
        assert!(m.personal && m.reviewed_local);
        assert_eq!((m.by.as_str(), m.target.as_str()), ("local", ""));
        // not asked again
        let (asked, _) = run(t.path(), &asks, None, &l, |_, _| {}).await.unwrap();
        assert_eq!(asked, 0);
    }

    /// Never answers.
    struct Silent;

    #[async_trait::async_trait]
    impl LlmProvider for Silent {
        fn id(&self) -> String {
            "silent".into()
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities { json: true, vision: false, web: false, streaming: false, context: 100_000, needs_network: false }
        }
        async fn send(&self, _req: &LlmRequest) -> Result<LlmResponse, lore_llm::LlmError> {
            std::future::pending().await
        }
    }

    #[tokio::test]
    async fn a_batch_still_running_at_the_deadline_is_abandoned() {
        let t = tempfile::tempdir().unwrap();
        let asks = vec![ask("a", "a.docx", false), ask("b", "b.docx", false)];
        let t0 = std::time::Instant::now();
        let o = run_until(t.path(), &asks, None, &Silent, |_, _| {}, &|| Some(Duration::from_millis(50))).await.unwrap();
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
        assert!(o.stopped);
        assert_eq!((o.answered, o.done), (0, 0));
        assert!(Guesses::load(t.path()).guesses.is_empty(), "nothing the dropped batch said is kept");
    }

    #[tokio::test]
    async fn papers_go_without_their_names_and_local_answers_must_name_a_listed_place() {
        let t = tempfile::tempdir().unwrap();
        let order = Arc::new(Mutex::new(Vec::new()));
        let (c, l) = (Mock::new("cloud", order.clone()), Mock::new("local", order.clone()));
        let asks = vec![ask("p1", "ellrin_fuzzy_draft.pdf", true), ask("a", "travel form daidai.docx", false), ask("b", "odd.docx", false)];
        let (asked, answered) = run(t.path(), &asks, Some(&c), &l, |_, _| {}).await.unwrap();
        assert_eq!((asked, answered), (3, 3));
        let sent = c.sent.lock().unwrap().join("\n");
        assert!(sent.contains("text of p1") && !sent.contains("ellrin") && !sent.contains("daidai") && !sent.contains(".pdf"), "{sent}");
        assert!(l.sent.lock().unwrap().join("\n").contains("travel form daidai.docx"));
        let g = Guesses::load(t.path());
        assert_eq!(
            g.guesses["p1"],
            Guess {
                target: "Research/Papers".into(),
                topic: "fuzzy_systems".into(),
                labels: vec!["fuzzy".into(), "loss".into(), "2025".into(), "模糊系統".into()],
                by: "cloud".into(),
                personal: false,
                reviewed_local: true,
            }
        );
        assert_eq!(g.guesses["a"].target, "School/Travel");
        assert!(g.guesses["a"].reviewed_local);
        assert_eq!((g.guesses["b"].target.as_str(), g.guesses["b"].by.as_str(), g.guesses["b"].reviewed_local), ("", "local", true), "a place off the list is kept as reviewed");
        // asked again only for what has no answer: nothing
        let (asked, _) = run(t.path(), &asks, Some(&c), &l, |_, _| {}).await.unwrap();
        assert_eq!(asked, 0);
    }

    #[tokio::test]
    async fn local_first_gate_blocks_personal_files_from_cloud_and_keeps_bilingual_labels() {
        let t = tempfile::tempdir().unwrap();
        let order = Arc::new(Mutex::new(Vec::new()));
        let (c, l) = (Mock::new("cloud", order.clone()), Mock::new("local", order.clone()));
        let asks = vec![
            Ask { id: "p_ok".into(), name: "ellrin_trauma_cxr.pdf".into(), text: "text of trauma cxr paper".into(), cloud: true, forced_personal: false },
            Ask { id: "p_local_pers".into(), name: "daidai_medical_doi.pdf".into(), text: "text of personal medical scan".into(), cloud: true, forced_personal: false },
            Ask { id: "p_forced_pers".into(), name: "daidai_forced_paper.pdf".into(), text: "text of forced personal doc".into(), cloud: true, forced_personal: true },
        ];
        let (asked, answered) = run(t.path(), &asks, Some(&c), &l, |_, _| {}).await.unwrap();
        assert_eq!((asked, answered), (3, 3));

        // (a) local MUST run strictly before cloud
        let calls = order.lock().unwrap().clone();
        let first_cloud = calls.iter().position(|&r| r == "cloud").expect("cloud should refine cleared paper");
        let last_local = calls.iter().rposition(|&r| r == "local").expect("local should run first");
        assert!(last_local < first_cloud, "local must finish before cloud: {calls:?}");

        // (b) personal & forced_personal files are NEVER sent to cloud; (c) cleared paper goes text-only
        let cloud_sent = c.sent.lock().unwrap().join("\n");
        assert!(cloud_sent.contains("text of trauma cxr paper"), "{cloud_sent}");
        assert!(!cloud_sent.contains("ellrin") && !cloud_sent.contains("daidai") && !cloud_sent.contains(".pdf"), "{cloud_sent}");
        assert!(!cloud_sent.contains("personal medical scan"), "local-flagged personal file leaked to cloud: {cloud_sent}");
        assert!(!cloud_sent.contains("forced personal doc"), "forced_personal file leaked to cloud: {cloud_sent}");

        let g = Guesses::load(t.path());
        assert_eq!(g.guesses["p_local_pers"].target, "");
        assert!(g.guesses["p_local_pers"].personal && g.guesses["p_local_pers"].reviewed_local);
        assert_eq!(g.guesses["p_local_pers"].by, "local");
        assert!(g.guesses["p_forced_pers"].personal && g.guesses["p_forced_pers"].reviewed_local);
        assert_eq!(g.guesses["p_forced_pers"].by, "local");
        assert_eq!(g.guesses["p_ok"].by, "cloud");
        assert!(g.guesses["p_ok"].reviewed_local && !g.guesses["p_ok"].personal);

        // (d) Chinese + English labels both survive read_answer and shown_labels (empty labels filtered)
        let shown = shown_labels(t.path());
        let ok_labels = &shown["p_ok"];
        for want in ["Trauma_Imaging", "Trauma", "CXR", "內科", "外傷", "胸部X光"] {
            assert!(ok_labels.iter().any(|x| x == want), "missing {want} in {ok_labels:?}");
        }
        assert!(!ok_labels.iter().any(|x| x.eq_ignore_ascii_case("pdf")), "empty label should be stripped: {ok_labels:?}");
        let pers_labels = &shown["p_local_pers"];
        assert!(pers_labels.contains(&"健檢".to_string()) && pers_labels.contains(&"Medical Record".to_string()), "{pers_labels:?}");
        assert!(!pers_labels.contains(&"檔案".to_string()), "empty Chinese label should be stripped: {pers_labels:?}");
    }

    #[test]
    fn sync_tags_skips_keep_git_and_secret_files() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Shelf");
        let downloads = t.path().join("Downloads");
        let keep_dir = downloads.join("KeepApp");
        let git_repo = downloads.join("myrepo");
        let outside = t.path().join("Outside");

        let ok_src = downloads.join("paper.pdf");
        let ok_root = root.join("Personal/id.pdf");
        let in_keep = keep_dir.join("state.pdf");
        let in_git = git_repo.join("docs/notes.pdf");
        let out_file = outside.join("stray.pdf");
        let dir_only = downloads.join("folder_only");

        for p in [&ok_src, &ok_root, &in_keep, &in_git, &out_file] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "data").unwrap();
        }
        std::fs::create_dir_all(git_repo.join(".git")).unwrap();
        std::fs::create_dir_all(&dir_only).unwrap();

        let settings = crate::filing::Settings {
            root: root.clone(),
            sources: vec![downloads.clone()],
            keep: vec![keep_dir],
            sync_finder_tags: true,
            ..crate::filing::Settings::default()
        };

        assert!(is_sync_eligible_path(&ok_src, &settings));
        assert!(is_sync_eligible_path(&ok_root, &settings));
        assert!(!is_sync_eligible_path(&in_keep, &settings), "must skip settings.keep");
        assert!(!is_sync_eligible_path(&in_git, &settings), "must skip files inside .git repos");
        assert!(!is_sync_eligible_path(&out_file, &settings), "must skip files outside root/sources");
        assert!(!is_sync_eligible_path(&dir_only, &settings), "must skip directories");

        let mut shown = std::collections::HashMap::new();
        shown.insert("normal".into(), vec!["Trauma".into(), "CXR".into(), "外傷".into(), "胸部X光".into(), "內科".into(), "Extra".into()]);
        shown.insert("pers".into(), vec!["醫療".into()]);
        shown.insert("sec".into(), vec!["Credentials".into()]);
        shown.insert("unit".into(), vec!["Code".into()]);

        let mut normal = crate::index::Entry::synthetic("normal", None, None, "2026-01-01T00:00:00Z");
        normal.paths = vec![ok_src.display().to_string()];
        assert_eq!(tags_for_entry(&normal, &shown), vec!["Trauma", "CXR", "外傷", "胸部X光", "內科"]);

        let mut pers = crate::index::Entry::synthetic("pers", None, None, "2026-01-01T00:00:00Z");
        pers.item.sensitive = true;
        pers.item.categories.push("personal".into());
        pers.paths = vec![ok_root.display().to_string()];
        assert_eq!(tags_for_entry(&pers, &shown), vec!["醫療", lore_catalog::category::PERSONAL_TAG]);

        let mut sec = crate::index::Entry::synthetic("sec", None, None, "2026-01-01T00:00:00Z");
        sec.item.sensitive = true;
        sec.item.categories.push("secret".into());
        assert!(tags_for_entry(&sec, &shown).is_empty(), "secret category must never sync tags");

        let mut sec_name = crate::index::Entry::synthetic("sec2", None, None, "2026-01-01T00:00:00Z");
        sec_name.item.kind = "text".into();
        sec_name.item.name = "api_token.txt".into();
        assert!(tags_for_entry(&sec_name, &shown).is_empty(), "secret-named file must never sync tags");

        let mut unit = crate::index::Entry::synthetic("unit", None, None, "2026-01-01T00:00:00Z");
        unit.item.kind = "project".into();
        assert!(tags_for_entry(&unit, &shown).is_empty(), "units must never sync tags");

        let entries = vec![normal, pers, sec, unit];
        let mut disabled = settings.clone();
        disabled.sync_finder_tags = false;
        assert_eq!(sync_tags_to_disk(&entries, t.path(), &disabled), 0);
        // Runs cleanly against stub implementation in HEAD
        let _ = sync_tags_to_disk(&entries, t.path(), &settings);
    }

    #[test]
    fn topics_join_an_existing_folder_when_the_names_agree() {
        let ex = vec!["Fuzzy_Systems".to_string(), "seg".to_string(), "cv".to_string()];
        assert_eq!(match_topic("Fuzzy Systems", &ex).map(String::as_str), Some("Fuzzy_Systems"));
        assert_eq!(match_topic("Medical Image Segmentation", &ex).map(String::as_str), Some("seg"));
        assert_eq!(match_topic("Generative Models", &ex), None);
        assert_eq!(normalize_target("Templates"), "Library/Templates");
        assert_eq!(normalize_target("Learning/Languages"), "Library/Languages");
        let mut plan = Plan { made: "x".into(), root: "/nowhere".into(), rows: vec![] };
        plan.rows.push(Row { from: "/h/Downloads/a.pdf".into(), kind: "file".into(), files: 1, id: "a".into(), target: Some(format!("Research/{OPEN}/Manuscripts")), flags: vec!["need-topic".into()], ..Row::default() });
        plan.rows.push(Row { from: "/h/Downloads/b.pdf".into(), kind: "file".into(), files: 1, id: "b".into(), target: None, ..Row::default() });
        plan.rows.push(Row { from: "/h/Downloads/rib".into(), kind: "folder".into(), files: 3, target: Some("Research/rib".into()), ..Row::default() });
        let mut g = Guesses::default();
        g.guesses.insert("a".into(), Guess { target: "Research/Papers".into(), topic: "Rib".into(), labels: vec![], by: "cloud".into(), ..Guess::default() });
        g.guesses.insert("b".into(), Guess { target: "Research/Papers".into(), topic: "Generative Models".into(), labels: vec![], by: "local".into(), ..Guess::default() });
        let mut merges = BTreeMap::new();
        merges.insert("generative  models".to_string(), "GAN".to_string());
        g.guesses.insert("c".into(), Guess { target: "Research/Papers".into(), topic: "Unknown".into(), labels: vec![], by: "local".into(), ..Guess::default() });
        plan.rows.push(Row { from: "/h/Downloads/c.pdf".into(), kind: "file".into(), files: 1, id: "c".into(), target: None, reason: "規則判斷不了".into(), ..Row::default() });
        g.guesses.insert("d".into(), Guess { target: "Templates".into(), topic: String::new(), labels: vec!["範本".into()], by: "local".into(), ..Guess::default() });
        plan.rows.push(Row { from: "/h/Downloads/d.docx".into(), kind: "file".into(), files: 1, id: "d".into(), target: None, ..Row::default() });
        g.guesses.insert("e".into(), Guess { target: String::new(), topic: String::new(), labels: vec!["健檢".into()], by: "local".into(), personal: true, reviewed_local: true });
        plan.rows.push(Row { from: "/h/Downloads/e.pdf".into(), kind: "file".into(), files: 1, id: "e".into(), target: None, reason: "規則判斷不了".into(), ..Row::default() });
        g.guesses.insert("f".into(), Guess { target: "Courses".into(), topic: String::new(), labels: vec!["Biomechanics".into(), "Homework".into()], by: "local".into(), reviewed_local: true, ..Guess::default() });
        plan.rows.push(Row { from: "/h/Downloads/f.pdf".into(), kind: "file".into(), files: 1, id: "f".into(), target: None, reason: "規則判斷不了".into(), ..Row::default() });
        g.guesses.insert("g".into(), Guess { target: "Archive".into(), topic: String::new(), labels: vec!["Source List".into()], by: "local".into(), reviewed_local: true, ..Guess::default() });
        plan.rows.push(Row { from: "/h/Downloads/g.xlsx".into(), kind: "file".into(), files: 1, id: "g".into(), target: None, reason: "規則判斷不了".into(), ..Row::default() });
        g.guesses.insert("h".into(), Guess { target: String::new(), topic: String::new(), labels: vec!["Lecture Notes".into()], by: "local".into(), reviewed_local: true, ..Guess::default() });
        plan.rows.push(Row { from: "/h/Downloads/h.pdf".into(), kind: "file".into(), files: 1, id: "h".into(), target: None, reason: "規則判斷不了".into(), ..Row::default() });
        apply(&mut plan, &g, &merges);
        assert_eq!(plan.rows[3].target.as_deref(), Some("Research/?/Papers"), "research guess without topic opens topic picker");
        assert!(plan.rows[3].flags.contains(&"need-topic".to_string()) && !plan.rows[3].flags.contains(&"by-model".to_string()));
        assert_eq!(plan.rows[0].target.as_deref(), Some("Research/rib/Manuscripts"));
        assert_eq!(plan.rows[0].flags, vec!["by-model"]);
        assert_eq!(plan.rows[1].target.as_deref(), Some("Research/GAN/Papers"), "the author's merge");
        assert!(plan.rows[1].flags.contains(&"new-topic".to_string()));
        assert!(!crate::filing::certain(&plan.rows[1]));
        assert_eq!(plan.rows[4].target.as_deref(), Some("Library/Templates"), "legacy target normalized");
        assert_eq!(plan.rows[5].target, None, "empty non-course target stays unplaced");
        assert_eq!(plan.rows[5].reason, "規則與本機模型皆未決定去向");
        assert!(plan.rows[5].flags.contains(&"personal".to_string()) && plan.rows[5].flags.contains(&"sensitive".to_string()));
        assert_eq!(plan.rows[6].target.as_deref(), Some("Courses"), "AI Courses suggestion is surfaced");
        assert!(plan.rows[6].flags.contains(&"by-model".to_string()));
        assert_eq!(plan.rows[7].target.as_deref(), Some("Archive"), "AI Archive suggestion is surfaced");
        assert!(plan.rows[7].flags.contains(&"by-model".to_string()));
        assert_eq!(plan.rows[8].target.as_deref(), Some("Courses"), "reviewed course labels infer Courses");
        assert_eq!(normalize_target_and_topic("Courses/Biomechanics", ""), ("Courses".into(), String::new()));
        assert_eq!(normalize_target_and_topic("Research/Deep_Learning/Papers", ""), ("Research/Papers".into(), "Deep_Learning".into()));
    }
}
