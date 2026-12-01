//! 功能列表 (design §4, contract §4a): 整理成筆記, 做成知識卡, 記下靈感. Every button drafts a
//! preview first; nothing is written until the author confirms it (the `…/save` calls).
//!
//! | method | path | what |
//! |---|---|---|
//! | POST | /api/actions/note/draft | `{ messages, character?, engine? }` → `{ title, body, tags, kb, findings, engine, label }` (task `le-note`) |
//! | POST | /api/actions/note/check | `{ body }` → `{ findings, blocking }` (lore-notation, while the author edits) |
//! | POST | /api/actions/note/save | `{ title, body, kind: note\|idea, tags, kb }` → `{ via: pc\|file, id, path, findings }`; 422 `{ error, findings }` when a finding blocks |
//! | POST | /api/actions/cards/draft | `{ messages, character?, engine? }` → `{ cards: [{ title, summary, body (ends with 來源: the pages the web search read), tags, links: [{ to, rel, title }] }], engine, label }` (task `le-cards`, web search required) |
//! | POST | /api/actions/cards/save | `{ cards, topic? }` → `{ via: kb\|file, ids, space? }` (L-Brain's 待審 only, never its cards) |
//! | POST | /api/actions/export/save | `{ format: txt\|md\|word, title?, body, tags? }` → `{ via: pc\|vault, format, id, path, rel_path, l1, l2, l3, tags }` |
//!
//! Where it goes: L-Paper's `POST /api/notes` while it runs (its port in ports.json, else
//! 7878; it counts as running when `GET /api/notes` answers), else the note file in
//! `private/PaperComposer/notes/` ([`write_note_file`]); L-Brain's `POST /api/pending`
//! while it runs, else kb-core's `pending::add` in the member's personal space ([`write_pending`]). Once the other
//! app answered, its refusal is shown and nothing is written here (no second copy).
//! The conversation itself is never written: a pending card keeps only a one-line topic.

use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use kb_core::{Clock, SystemClock};
use lore_llm::{LlmRequest, Message};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;
use crate::chat::{Turn, clip};

pub const TASK_NOTE: &str = "le-note";
pub const TASK_CARDS: &str = "le-cards";
/// L-Paper's folder under `private/`, and its port in browser mode.
const PC_APP: &str = "PaperComposer";
const PC_DEFAULT_PORT: u16 = 7878;
/// The conversation given to the model (characters, the newest kept). Chinese runs about one
/// token a character: this leaves room for the rules and the reply in a 16k local model.
pub const MAX_CONVERSATION: usize = 10_000;
/// Existing cards offered to the model as links / related cards.
const CANDIDATES: usize = 8;
/// Cards per draft.
pub const MAX_CARDS: usize = 6;
/// A title (characters).
const TITLE_CHARS: usize = 80;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/actions/note/draft", post(note_draft))
        .route("/api/actions/note/check", post(note_check))
        .route("/api/actions/note/save", post(note_save))
        .route("/api/actions/cards/draft", post(cards_draft))
        .route("/api/actions/cards/save", post(cards_save))
        .route("/api/actions/export/save", post(export_save))
}

// ── L-Paper (like kbctx's L-Brain: pinned in tests, the machine's in `system()`) ──

#[derive(Debug, Default)]
pub struct Pc {
    system: AtomicBool,
    /// `Some(url)` = exactly this server (`None` inside = not running).
    pin: RwLock<Option<Option<String>>>,
}

impl Pc {
    pub fn use_system(&self) {
        self.system.store(true, Ordering::Relaxed);
    }

    /// Tests: L-Paper at `url` (`None` = not running).
    pub fn pin(&self, url: Option<String>) {
        *self.pin.write().unwrap_or_else(|e| e.into_inner()) = Some(url);
    }

    /// L-Paper's server when it runs and has notes (`GET /api/notes` answers).
    pub async fn server(&self) -> Option<String> {
        if let Some(p) = self.pin.read().unwrap_or_else(|e| e.into_inner()).clone() {
            return p;
        }
        if !self.system.load(Ordering::Relaxed) {
            return None;
        }
        let mut ports = vec![];
        if let Some(p) = lore_home::ports::live().get("pc") {
            ports.push(*p);
        }
        ports.push(PC_DEFAULT_PORT);
        for port in ports {
            let url = format!("http://127.0.0.1:{port}");
            if let Ok(r) = client().get(format!("{url}/api/notes")).timeout(Duration::from_millis(800)).send().await
                && r.status().is_success()
            {
                return Some(url);
            }
        }
        None
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(10)).no_proxy().build().unwrap_or_default()
}

fn bad(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

// ── the conversation for the model ──

#[derive(Debug, Clone, Deserialize)]
pub struct DraftBody {
    #[serde(default)]
    pub messages: Vec<Turn>,
    pub character: Option<String>,
    pub engine: Option<String>,
}

/// The page's turns as one labelled text (「我：…」「<name>：…」), the newest
/// [`MAX_CONVERSATION`] characters. `Err` when nobody has said anything yet.
pub fn conversation(turns: &[Turn], name: &str) -> Result<String, String> {
    let mut lines: Vec<String> = vec![];
    for t in turns {
        let text = t.text.trim();
        if text.is_empty() {
            continue;
        }
        let who = match t.role.as_str() {
            "user" => "我",
            "assistant" => name,
            _ => continue,
        };
        lines.push(format!("{who}：{text}"));
    }
    if !turns.iter().any(|t| t.role == "user" && !t.text.trim().is_empty()) {
        return Err("還沒有對話可以整理".into());
    }
    let mut out: Vec<String> = vec![];
    let mut n = 0;
    for l in lines.into_iter().rev() {
        let c = l.chars().count();
        if n + c > MAX_CONVERSATION && !out.is_empty() {
            break;
        }
        n += c;
        out.push(if c > MAX_CONVERSATION { clip(&l, MAX_CONVERSATION) } else { l });
    }
    out.reverse();
    Ok(out.join("\n\n"))
}

/// The author's cards this conversation touches (titles, aliases, key words), read from disk.
async fn candidates(s: &Shared, turns: &[Turn]) -> Vec<crate::kbctx::Card> {
    let (spaces, member) = s.kb.locate(&s.home);
    if spaces.is_empty() {
        return vec![];
    }
    let all: String = turns.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join("\n");
    let one = vec![Turn { role: "user".into(), text: all }];
    tokio::task::spawn_blocking(move || {
        let cards = crate::kbctx::load(&spaces, &member, &SystemClock);
        crate::kbctx::retrieve(&cards, &one, CANDIDATES)
    })
    .await
    .unwrap_or_default()
}

fn candidate_lines(cards: &[crate::kbctx::Card]) -> String {
    cards.iter().map(|c| format!("- {}：{}（{}）", c.id, c.title, clip(&c.summary, 80))).collect::<Vec<_>>().join("\n")
}

/// Run `task` for one JSON value. `Err` = the response for the page (503 with the
/// alternative engine when none can answer, 502 when the call failed).
async fn ask_json(s: &Shared, task: &str, engine: Option<&str>, system: String, user: String, schema: Value) -> Result<(Value, String), Response> {
    let route = match s.llm.route(task, engine).await {
        Ok(r) => r,
        Err(payload) => return Err((StatusCode::SERVICE_UNAVAILABLE, Json(payload)).into_response()),
    };
    let id = route.provider.id();
    let req = route.apply(LlmRequest::chat(system, vec![Message::user(user)]).json(schema).temperature(0.3));
    match lore_llm::complete_json(route.provider.as_ref(), &req).await {
        Ok(v) => Ok((v, id)),
        Err(e) => {
            let msg = format!("模型沒有整理好：{e}");
            Err(bad(StatusCode::BAD_GATEWAY, msg.lines().next().unwrap_or("").trim()))
        }
    }
}

/// [`ask_json`] with web search on: also the pages the search read; an answer from a call
/// that did not search is refused (知識建立一定要上網查).
async fn ask_json_web(s: &Shared, task: &str, engine: Option<&str>, system: String, user: String, schema: Value) -> Result<(Value, String, Vec<lore_llm::WebSource>), Response> {
    let route = match s.llm.route(task, engine).await {
        Ok(r) => r,
        Err(payload) => return Err((StatusCode::SERVICE_UNAVAILABLE, Json(payload)).into_response()),
    };
    let id = route.provider.id();
    let req = route.apply(LlmRequest::chat(system, vec![Message::user(user)]).json(schema).temperature(0.3));
    match lore_llm::complete_json_web(route.provider.as_ref(), &req).await {
        Ok((v, found)) => Ok((v, id, found)),
        Err(e) => {
            let msg = format!("模型沒有整理好：{e}");
            Err(bad(StatusCode::BAD_GATEWAY, msg.lines().next().unwrap_or("").trim()))
        }
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

// ── lore-notation ──

/// One finding for the preview.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Finding {
    pub code: String,
    /// error | warning | info; `error` blocks the save.
    pub severity: String,
    pub message: String,
}

/// The note's LaTeX through lore-notation's checks (an empty registry: a note has no paper of
/// its own). Errors (a `\ref` to a missing label, a label twice) block the save.
pub fn check(body: &str) -> Vec<Finding> {
    use lore_notation::{CheckOptions, Document, Notation, check_document};
    let r = check_document(Document::from_str("note.tex", body), &Notation::default(), &CheckOptions::default());
    r.issues
        .into_iter()
        // a short note uses words and symbols without the paper's definitions: those are not
        // worth the author's attention here
        .filter(|i| !matches!(i.category.as_str(), "registry") && i.code != "unused_definition")
        .map(|i| Finding { code: i.code, severity: format!("{:?}", i.severity).to_lowercase(), message: i.message })
        .collect()
}

pub fn blocking(f: &[Finding]) -> bool {
    f.iter().any(|x| x.severity == "error")
}

// ── 整理成筆記 ──

const NOTE_RULES: &str = "你把一段對話整理成一篇 LaTeX 筆記，給使用者之後放進論文或自己複習。
內文用台灣繁體中文，結構固定四節，依序：
\\section*{問題}（這段對話想弄清楚什麼）
\\section*{討論過程}（重點、推理、例子，條列可以用 itemize）
\\section*{結論}（目前的答案）
\\section*{待查}（還沒解決或要查證的事，itemize；沒有就寫「無」）
規則：只寫內文，不要 \\documentclass、\\begin{document} 或前言；數學用 $…$ 或 \\[…\\]；
要提到筆記裡的方程式時先 \\label{eq:…} 再用 \\ref{eq:…}，絕不打「式 1」「Table 1」「圖 2」這種字；
不要 \\label 用不到的東西；不要 Markdown。
回一個 JSON：{\"title\": 簡短標題, \"body\": LaTeX 內文, \"tags\": [幾個標籤], \"kb\": [用到的知識卡 id]}。";

fn note_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "title": { "type": "string" },
            "body": { "type": "string" },
            "tags": { "type": "array", "items": { "type": "string" } },
            "kb": { "type": "array", "items": { "type": "string" } }
        },
        "required": ["title", "body"]
    })
}

/// The shared wording rule as a wording-only guard (None: no rule, nothing changes).
fn wording_guard(home: &lore_home::Home) -> Option<lore_notation::punct::Guard> {
    let raw = std::fs::read_to_string(home.shared_file("style/wording.toml")?).ok()?;
    let rule = lore_notation::punct::Rule::from_toml(&raw)?.wording_only();
    rule.enabled().then(|| lore_notation::punct::Guard { rule, exempt: vec![] })
}

/// The note's English lines through the wording guard, line by line: a line with Chinese and
/// the lines of a display formula or verbatim block are left alone (the guard masks inline
/// maths, `\cite`, `\ref`, `\label` and macros itself). Returns what it could not fix.
fn fix_wording(body: &str, guard: &lore_notation::punct::Guard) -> (String, Vec<Finding>) {
    let has_han = |s: &str| s.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c));
    let (mut out, mut left, mut raw) = (Vec::new(), Vec::new(), false);
    for line in body.split('\n') {
        let t = line.trim();
        let opens = t.starts_with("\\[") || t.starts_with("$$") || t.starts_with("\\begin{equation") || t.starts_with("\\begin{align") || t.starts_with("\\begin{verbatim") || t.starts_with("\\begin{eqnarray");
        let closes = t.ends_with("\\]") || t.ends_with("$$") || t.starts_with("\\end{equation") || t.starts_with("\\end{align") || t.starts_with("\\end{verbatim") || t.starts_with("\\end{eqnarray");
        let single = opens && closes && t.len() > 2;
        if raw || opens || t.is_empty() || has_han(line) {
            if (opens && !single) || (opens && !closes) { raw = true } else if closes { raw = false }
            out.push(line.to_string());
            continue;
        }
        let (fixed, v) = guard.finish(line);
        left.extend(v.iter().map(|v| Finding { code: "wording".into(), severity: "warning".into(), message: format!("用字規則還有一處沒有改掉（{}）", v.describe()) }));
        out.push(fixed);
    }
    (out.join("\n"), left)
}

async fn note_draft(State(s): State<Shared>, body: Option<Json<DraftBody>>) -> Response {
    let Some(Json(b)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { messages }") };
    let ch = s.character(b.character.as_deref());
    let text = match conversation(&b.messages, &ch.name) {
        Ok(t) => t,
        Err(e) => return bad(StatusCode::BAD_REQUEST, e),
    };
    let cands = candidates(&s, &b.messages).await;
    let mut system = NOTE_RULES.to_string();
    let guard = wording_guard(&s.home);
    if let Some(g) = &guard {
        system.push_str(&format!("\n\n英文的部分（術語、英文句子）請遵守：{}", g.rule.prompt_line().trim()));
    }
    if !cands.is_empty() {
        system.push_str(&format!("\n\n使用者自己的知識卡裡和這段對話有關的（kb 只能填這些 id）：\n{}", candidate_lines(&cands)));
    }
    let (v, engine) = match ask_json(&s, TASK_NOTE, b.engine.as_deref(), system, format!("對話：\n\n{text}"), note_schema()).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let body = v["body"].as_str().unwrap_or_default().trim().to_string();
    let kb: Vec<String> = strings(&v["kb"]).into_iter().filter(|id| cands.iter().any(|c| &c.id == id)).collect();
    let (body, left) = match &guard {
        Some(g) => fix_wording(&body, g),
        None => (body, vec![]),
    };
    let mut findings = check(&body);
    findings.extend(left);
    Json(json!({
        "title": clip(v["title"].as_str().unwrap_or_default(), TITLE_CHARS),
        "body": body,
        "tags": strings(&v["tags"]),
        "kb": kb,
        "kb_titles": kb.iter().filter_map(|id| cands.iter().find(|c| &c.id == id).map(|c| c.title.clone())).collect::<Vec<_>>(),
        "blocking": blocking(&findings),
        "findings": findings,
        "label": crate::llm::engine_label(&engine),
        "engine": engine,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct CheckBody {
    #[serde(default)]
    body: String,
}

async fn note_check(Json(b): Json<CheckBody>) -> Json<Value> {
    let f = check(&b.body);
    Json(json!({ "blocking": blocking(&f), "findings": f }))
}

/// A note or an idea as the author confirmed it (contract §4a).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Note {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// note | idea
    #[serde(default = "note_kind")]
    pub kind: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub kb: Vec<String>,
    #[serde(default = "loreecho")]
    pub source: String,
}

fn note_kind() -> String {
    "note".into()
}
fn loreecho() -> String {
    "loreecho".into()
}

impl Note {
    /// Trimmed, one-line title (an idea without one: its first words), known kind,
    /// tags without commas.
    pub fn clean(mut self) -> Result<Note, String> {
        self.kind = if self.kind == "idea" { "idea".into() } else { "note".into() };
        self.body = self.body.trim().to_string();
        if self.body.is_empty() {
            return Err("內容是空的".into());
        }
        let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        self.title = clip(&one_line(&self.title), TITLE_CHARS);
        if self.title.is_empty() {
            self.title = clip(&one_line(&self.body), 30);
        }
        self.tags = self.tags.iter().map(|t| one_line(&t.replace(',', " "))).filter(|t| !t.is_empty()).collect();
        self.kb.retain(|id| kb_core::id::valid_node_id(id));
        self.source = "loreecho".into();
        Ok(self)
    }
}

/// 記下靈感 is typed as plain text: the characters that would break LaTeX are escaped
/// (`$…$` math stays as typed).
pub fn idea_tex(line: &str) -> String {
    let mut out = String::new();
    let mut prev = '\0';
    for c in line.trim().chars() {
        if matches!(c, '%' | '&' | '#') && prev != '\\' {
            out.push('\\');
        }
        out.push(c);
        prev = c;
    }
    out
}

/// `% ---` … `% ---` (contract §4a: source, created, kind, kb, tags, title).
pub fn front_matter(n: &Note, created: &str) -> String {
    format!(
        "% ---\n% source: {}\n% created: {created}\n% kind: {}\n% kb: {}\n% tags: {}\n% title: {}\n% ---\n",
        n.source,
        n.kind,
        n.kb.join(", "),
        n.tags.join(", "),
        n.title
    )
}

/// The file name's slug: letters and digits of the title (any script), the rest as `-`.
pub fn slug(title: &str, kind: &str) -> String {
    let mut s = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s: String = s.trim_matches('-').chars().take(40).collect();
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() { kind.to_string() } else { s }
}

/// The note as a file in L-Paper's notes folder, through `lore-notes` (the format
/// L-Paper reads: `<notes>/<YYYY-MM-DD>-<slug>.tex`, never over another file: `-2`, `-3`, …),
/// checked against the author's registry first. Returns `(id, path)`.
pub fn write_note_file(notes: &Path, n: &Note, now: &kb_core::clock::Time, notation: &lore_notation::Notation) -> Result<(String, PathBuf), String> {
    let new = lore_notes::NewNote {
        title: n.title.clone(),
        body: n.body.clone(),
        kind: if n.kind == "idea" { lore_notes::Kind::Idea } else { lore_notes::Kind::Note },
        tags: n.tags.clone(),
        kb: n.kb.clone(),
        source: Some(n.source.clone()),
    };
    match lore_notes::Notes::new(notes).create_at(new, notation, *now) {
        Ok(saved) => Ok((saved.id, saved.path)),
        Err(lore_notes::Error::Blocked(f)) => {
            let why: Vec<&str> = f.iter().filter(|x| x.blocking).map(|x| x.message.as_str()).collect();
            Err(format!("記號檢查沒過，沒有存：{}", why.join("；")))
        }
        Err(e) => Err(format!("筆記沒有寫好：{e}")),
    }
}

async fn note_save(State(s): State<Shared>, body: Option<Json<Note>>) -> Response {
    let Some(Json(n)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { title, body, kind }") };
    let mut n = match n.clean() {
        Ok(n) => n,
        Err(e) => return bad(StatusCode::BAD_REQUEST, e),
    };
    if n.kind == "idea" {
        n.body = idea_tex(&n.body);
    }
    if let Some(url) = s.pc.server().await {
        return match client().post(format!("{url}/api/notes")).json(&n).send().await {
            Ok(r) => {
                let status = r.status();
                let v: Value = r.json().await.unwrap_or(Value::Null);
                if status.is_success() {
                    Json(json!({ "via": "pc", "id": v["id"], "path": v["path"], "findings": v.get("findings").cloned().unwrap_or(json!([])) })).into_response()
                } else if status == StatusCode::UNPROCESSABLE_ENTITY {
                    let findings = v.get("findings").or(v.get("issues")).cloned().unwrap_or(json!([]));
                    (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "error": "L-Paper 的記號檢查沒過，沒有存", "findings": findings }))).into_response()
                } else {
                    bad(StatusCode::BAD_GATEWAY, format!("L-Paper 沒有存：{}", v["error"].as_str().unwrap_or(status.as_str())))
                }
            }
            Err(e) => bad(StatusCode::BAD_GATEWAY, format!("L-Paper 沒有回應：{e}")),
        };
    }
    let findings = check(&n.body);
    if blocking(&findings) {
        return (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "error": "記號檢查沒過，沒有存", "findings": findings }))).into_response();
    }
    let Some(notes) = s.home.app_dir(PC_APP).map(|d| d.join("notes")) else { return bad(StatusCode::SERVICE_UNAVAILABLE, "沒有 LoreForge 的 private 資料夾，無法存筆記") };
    let now = SystemClock.now();
    let notation = s.home.shared_file("notation.json").and_then(|p| lore_notation::Notation::load(&p).ok()).unwrap_or_default();
    match tokio::task::spawn_blocking(move || write_note_file(&notes, &n, &now, &notation)).await {
        Ok(Ok((id, path))) => Json(json!({ "via": "file", "id": id, "path": path, "findings": findings })).into_response(),
        Ok(Err(e)) => bad(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ── 做成知識卡 ──

const CARDS_RULES: &str = "你從一段對話裡挑出值得記成知識卡的概念，給使用者審過再收進他的知識庫。
每張卡一個概念，1 到 5 張，只挑對話裡真的講清楚的；使用者已經有的卡（下面列出）不要重做，可以連過去。
每個概念都一定要先用網路搜尋查過（教科書、論文、官方文件、可靠的百科），summary 和 body 只根據查到的內容寫，不要憑記憶補；查不到可靠說明的概念就不要做。
欄位：title（概念名稱，短）、summary（一句話）、body（幾句說明，可以用 $…$ 寫數學，不要 Markdown 標題）、
tags（幾個標籤）、links（相關的既有卡 id，只能用下面列出的）、sources（這張卡根據的網址）。用台灣繁體中文（術語可以保留英文）。
回一個 JSON：{\"cards\": [ … ]}。";

fn cards_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "cards": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "summary": { "type": "string" },
                        "body": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "links": { "type": "array", "items": { "type": "string" } },
                        "sources": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["title"]
                }
            }
        },
        "required": ["cards"]
    })
}

/// A link to an existing card (kb-core's `{to, rel}`; `title` only for the preview).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CardLink {
    pub to: String,
    #[serde(default = "related")]
    pub rel: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
}

fn related() -> String {
    "related".into()
}

/// A candidate card (contract §4a: `{title, summary, body, tags, links, kind, source}`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CardDraft {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub links: Vec<CardLink>,
    #[serde(default = "concept")]
    pub kind: String,
    #[serde(default = "loreecho")]
    pub source: String,
}

fn concept() -> String {
    "concept".into()
}

async fn cards_draft(State(s): State<Shared>, body: Option<Json<DraftBody>>) -> Response {
    let Some(Json(b)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { messages }") };
    let ch = s.character(b.character.as_deref());
    let text = match conversation(&b.messages, &ch.name) {
        Ok(t) => t,
        Err(e) => return bad(StatusCode::BAD_REQUEST, e),
    };
    let cands = candidates(&s, &b.messages).await;
    let mut system = CARDS_RULES.to_string();
    system.push_str(&if cands.is_empty() { "\n\n使用者的知識庫裡沒有相關的卡（links 留空）。".to_string() } else { format!("\n\n使用者已有的相關卡：\n{}", candidate_lines(&cands)) });
    let (v, engine, found) = match ask_json_web(&s, TASK_CARDS, b.engine.as_deref(), system, format!("對話：\n\n{text}"), cards_schema()).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let cards: Vec<CardDraft> = v["cards"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let title = clip(c["title"].as_str().unwrap_or_default(), TITLE_CHARS);
            if title.is_empty() || cands.iter().any(|k| std::iter::once(&k.title).chain(k.aliases.iter()).any(|n| n.trim().eq_ignore_ascii_case(&title))) {
                return None; // nameless, or a card he already has
            }
            let mut links: Vec<CardLink> = vec![];
            for id in strings(&c["links"]) {
                if let Some(k) = cands.iter().find(|k| k.id == id)
                    && !links.iter().any(|l| l.to == id)
                {
                    links.push(CardLink { to: id, rel: related(), title: k.title.clone() });
                }
            }
            // the pages this card rests on: the ones it names that the search read, else the search's first
            let named = strings(&c["sources"]);
            let norm = |u: &str| u.trim().trim_end_matches('/').to_string();
            let mut urls: Vec<String> = found.iter().filter(|w| named.iter().any(|n| norm(n) == norm(&w.url))).map(|w| w.url.clone()).take(3).collect();
            if urls.is_empty() {
                urls = found.iter().take(3).map(|w| w.url.clone()).collect();
            }
            let mut body = c["body"].as_str().unwrap_or_default().trim().to_string();
            body.push_str(&format!("\n\n來源：\n{}", urls.iter().map(|u| format!("- {u}")).collect::<Vec<_>>().join("\n")));
            Some(CardDraft {
                title,
                summary: c["summary"].as_str().unwrap_or_default().trim().to_string(),
                body: body.trim().to_string(),
                tags: strings(&c["tags"]),
                links,
                kind: concept(),
                source: loreecho(),
            })
        })
        .take(MAX_CARDS)
        .collect();
    Json(json!({ "cards": cards, "label": crate::llm::engine_label(&engine), "engine": engine })).into_response()
}

#[derive(Deserialize)]
struct CardsSave {
    #[serde(default)]
    cards: Vec<CardDraft>,
    /// One line about the conversation (its first question), kept as `from_conversation`.
    #[serde(default)]
    topic: String,
}

/// The confirmed cards into `space`'s 待審 (kb-core `pending::add`: only `<space>/pending/` is
/// written; L-Brain lists them under 待審 when it next opens). Returns the ids.
pub fn write_pending(space: &Path, cards: &[CardDraft], topic: &str, now: kb_core::clock::Time) -> Result<Vec<String>, String> {
    let space = lore_store::Space::open(space).map_err(|e| format!("打不開 L-Brain 的空間：{e}"))?;
    let new: Vec<kb_core::pending::NewPending> = cards
        .iter()
        .map(|c| kb_core::pending::NewPending {
            title: c.title.clone(),
            kind: c.kind.clone(),
            tags: c.tags.clone(),
            summary: c.summary.clone(),
            body: c.body.clone(),
            links: c.links.iter().map(|l| kb_core::node::Link { to: l.to.clone(), rel: l.rel.clone(), extra: Default::default() }).collect(),
            source: c.source.clone(),
            from_conversation: (!topic.is_empty()).then(|| topic.to_string()),
            ..Default::default()
        })
        .collect();
    let added = kb_core::pending::add(&space, now, new).map_err(|e| format!("待審卡沒有寫好：{e}"))?;
    Ok(added.into_iter().map(|c| c.id).collect())
}

/// The member's personal space (else the first), as L-Brain picks it for a write.
fn personal_space(s: &Shared) -> Option<PathBuf> {
    let (roots, member) = s.kb.locate(&s.home);
    let personal = roots.iter().find(|r| lore_store::Space::open(r.as_path()).is_ok_and(|sp| sp.kind() == lore_store::SpaceKind::Personal && sp.is_member(&member)));
    personal.or(roots.first()).cloned()
}

async fn cards_save(State(s): State<Shared>, body: Option<Json<CardsSave>>) -> Response {
    let Some(Json(b)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { cards }") };
    let cards: Vec<CardDraft> = b
        .cards
        .into_iter()
        .map(|mut c| {
            c.title = clip(&c.title.split_whitespace().collect::<Vec<_>>().join(" "), TITLE_CHARS);
            c.summary = c.summary.trim().to_string();
            c.body = c.body.trim().to_string();
            c.kind = if c.kind.trim().is_empty() { concept() } else { c.kind.trim().to_string() };
            c.source = loreecho();
            c.links.retain(|l| kb_core::id::valid_node_id(&l.to));
            c
        })
        .filter(|c| !c.title.is_empty())
        .collect();
    if cards.is_empty() {
        return bad(StatusCode::BAD_REQUEST, "沒有勾選的卡");
    }
    let topic = clip(&b.topic.split_whitespace().collect::<Vec<_>>().join(" "), 80);
    // what L-Brain shows as where a pending card came from
    let source = if topic.is_empty() { "LoreEcho".to_string() } else { format!("LoreEcho：{topic}") };
    let cards: Vec<CardDraft> = cards.into_iter().map(|c| CardDraft { source: source.clone(), ..c }).collect();
    if let Some(url) = s.kb.server().await {
        let send: Vec<Value> = cards.iter().map(|c| json!({ "title": c.title, "summary": c.summary, "body": c.body, "tags": c.tags, "links": c.links.iter().map(|l| json!({ "to": l.to, "rel": l.rel })).collect::<Vec<_>>(), "kind": c.kind, "source": c.source, "from_conversation": topic })).collect();
        return match client().post(format!("{url}/api/pending")).json(&json!({ "cards": send })).send().await {
            Ok(r) => {
                let status = r.status();
                let v: Value = r.json().await.unwrap_or(Value::Null);
                if status.is_success() {
                    Json(json!({ "via": "kb", "ids": v["ids"] })).into_response()
                } else {
                    bad(StatusCode::BAD_GATEWAY, format!("L-Brain 沒有收下：{}", v["error"].as_str().unwrap_or(status.as_str())))
                }
            }
            Err(e) => bad(StatusCode::BAD_GATEWAY, format!("L-Brain 沒有回應：{e}")),
        };
    }
    let Some(space) = personal_space(&s) else { return bad(StatusCode::SERVICE_UNAVAILABLE, "找不到 L-Brain") };
    let now = SystemClock.now();
    let sp = space.clone();
    match tokio::task::spawn_blocking(move || write_pending(&sp, &cards, &topic, now)).await {
        Ok(Ok(ids)) => Json(json!({ "via": "file", "ids": ids, "space": space })).into_response(),
        Ok(Err(e)) => bad(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ── 匯出到文件庫（TXT / Markdown / Word） ──

/// Serializes direct local `lore-vault` writes so concurrent saves never collide.
static VAULT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Debug, Deserialize)]
pub struct ExportSaveBody {
    /// "txt" | "md" | "word"
    pub format: String,
    #[serde(default)]
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn clean_export_tags(tags: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for t in tags {
        let cleaned = t.trim().trim_start_matches('#').trim();
        let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if !cleaned.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&cleaned)) {
            out.push(cleaned);
        }
    }
    out
}

fn merge_export_tags(primary: &[String], secondary: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for t in primary.iter().chain(secondary.iter()) {
        let cleaned = t.trim().trim_start_matches('#').trim();
        if !cleaned.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(cleaned)) {
            out.push(cleaned.to_string());
        }
    }
    out
}

/// Format plain-text or Markdown export content, prepending the title when non-empty
/// and not already present at the start of `body`.
fn format_text_export(format: &str, title: &str, body: &str) -> String {
    let body = body.trim();
    let title = title.trim();
    if title.is_empty() {
        return body.to_string();
    }
    let first_line = body.lines().next().unwrap_or("").trim();
    let stripped_first = first_line.trim_start_matches('#').trim();
    if stripped_first == title || body.starts_with(title) {
        return body.to_string();
    }
    if format == "md" {
        format!("# {title}\n\n{body}")
    } else {
        format!("{title}\n\n{body}")
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

fn docx_paragraph(style: Option<&str>, text: &str) -> String {
    let ppr = style.map(|s| format!(r#"<w:pPr><w:pStyle w:val="{s}"/></w:pPr>"#)).unwrap_or_default();
    let escaped = xml_escape(text);
    format!(r#"<w:p>{ppr}<w:r><w:t xml:space="preserve">{escaped}</w:t></w:r></w:p>"#)
}

/// Build a clean minimal valid `.docx` using `lore_ooxml::package::Package`
/// (Normal, Title, Heading1–3, ListParagraph styles + escaped paragraphs from `title` & `body`).
fn build_minimal_docx(title: &str, body: &str) -> Result<Vec<u8>, String> {
    const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const REL_CORE: &str = "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
    const CT_MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    const CT_CORE: &str = "application/vnd.openxmlformats-package.core-properties+xml";

    let types = format!(
        r#"{DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="{CT_MAIN}.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="{CT_MAIN}.styles+xml"/><Override PartName="/word/settings.xml" ContentType="{CT_MAIN}.settings+xml"/><Override PartName="/docProps/core.xml" ContentType="{CT_CORE}"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#
    );
    let root_rels = format!(
        r#"{DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL_BASE}/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="{REL_CORE}" Target="docProps/core.xml"/><Relationship Id="rId3" Type="{REL_BASE}/extended-properties" Target="docProps/app.xml"/></Relationships>"#
    );
    let doc_rels = format!(
        r#"{DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL_BASE}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{REL_BASE}/settings" Target="settings.xml"/></Relationships>"#
    );

    let mut styles = format!(r#"{DECL}<w:styles xmlns:w="{NS_W}">"#);
    styles.push_str(r#"<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#);
    styles.push_str(r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#);
    styles.push_str(r#"<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="240"/></w:pPr><w:rPr><w:sz w:val="56"/><w:szCs w:val="56"/></w:rPr></w:style>"#);
    for (n, sz) in [(1, 32), (2, 26), (3, 24)] {
        styles.push_str(&format!(
            r#"<w:style w:type="paragraph" w:styleId="Heading{n}"><w:name w:val="heading {n}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="240" w:after="80"/><w:outlineLvl w:val="{}"/></w:pPr><w:rPr><w:b/><w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/></w:rPr></w:style>"#,
            n - 1
        ));
    }
    styles.push_str(r#"<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style>"#);
    styles.push_str("</w:styles>");

    let title_trimmed = title.trim();
    let mut paragraphs = String::new();
    let mut skip_first_matching_title = false;
    if !title_trimmed.is_empty() {
        paragraphs.push_str(&docx_paragraph(Some("Title"), title_trimmed));
        skip_first_matching_title = true;
    }

    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if skip_first_matching_title {
            skip_first_matching_title = false;
            if trimmed == title_trimmed || trimmed.trim_start_matches('#').trim() == title_trimmed {
                continue;
            }
        }
        if let Some(rest) = trimmed.strip_prefix("### ").map(str::trim).filter(|s| !s.is_empty()) {
            paragraphs.push_str(&docx_paragraph(Some("Heading3"), rest));
        } else if let Some(rest) = trimmed.strip_prefix("## ").map(str::trim).filter(|s| !s.is_empty()) {
            paragraphs.push_str(&docx_paragraph(Some("Heading2"), rest));
        } else if let Some(rest) = trimmed.strip_prefix("# ").map(str::trim).filter(|s| !s.is_empty()) {
            paragraphs.push_str(&docx_paragraph(Some("Heading1"), rest));
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            paragraphs.push_str(&docx_paragraph(Some("ListParagraph"), &format!("• {rest}")));
        } else {
            paragraphs.push_str(&docx_paragraph(None, trimmed));
        }
    }
    if paragraphs.is_empty() {
        paragraphs.push_str("<w:p/>");
    }

    let document = format!(
        r#"{DECL}<w:document xmlns:w="{NS_W}" xmlns:r="{NS_R}"><w:body>{paragraphs}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>"#
    );
    let settings = format!(
        r#"{DECL}<w:settings xmlns:w="{NS_W}"><w:defaultTabStop w:val="720"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#
    );
    let core = format!(
        r#"{DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title><dc:creator>L-Echo</dc:creator></cp:coreProperties>"#,
        xml_escape(title_trimmed)
    );
    let app = format!(
        r#"{DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>L-Echo</Application></Properties>"#
    );

    let mut pkg = lore_ooxml::package::Package::default();
    pkg.set("[Content_Types].xml", types.into_bytes());
    pkg.set("_rels/.rels", root_rels.into_bytes());
    pkg.set("word/_rels/document.xml.rels", doc_rels.into_bytes());
    pkg.set("word/document.xml", document.into_bytes());
    pkg.set("word/styles.xml", styles.into_bytes());
    pkg.set("word/settings.xml", settings.into_bytes());
    pkg.set("docProps/core.xml", core.into_bytes());
    pkg.set("docProps/app.xml", app.into_bytes());
    pkg.to_bytes().map_err(|e| format!("建立 Word 檔失敗：{e}"))
}

fn export_to_vault(
    home: &lore_home::Home,
    format: &str,
    clean_title: &str,
    resolved_title: &str,
    body: &str,
    user_tags: &[String],
) -> Result<lore_vault::ops::ApplyResult, String> {
    let _guard = VAULT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = lore_vault::config::load_config(Some(home));
    let root = lore_vault::config::resolve_root(Some(home));
    lore_vault::ops::ensure_vault(&root, home.root.as_deref()).map_err(|e| format!("無法準備 Lore 文件庫：{e}"))?;

    let (vault_fmt, ext_override) = match format {
        "txt" => (lore_vault::Format::Txt, Some("txt")),
        "md" => (lore_vault::Format::Txt, Some("md")),
        "word" => (lore_vault::Format::Word, None),
        _ => return Err("格式只能是 txt、md 或 word".into()),
    };

    let draft = lore_vault::ops::draft_path(&root, vault_fmt, ext_override).map_err(|e| format!("無法建立暫存草稿路徑：{e}"))?;
    if format == "word" {
        let bytes = build_minimal_docx(clean_title, body)?;
        std::fs::write(&draft, &bytes).map_err(|e| format!("寫入 Word 檔失敗：{e}"))?;
    } else {
        let content = format_text_export(format, clean_title, body);
        std::fs::write(&draft, content.as_bytes()).map_err(|e| format!("寫入文字檔失敗：{e}"))?;
    }

    let taxonomy = lore_vault::taxonomy::Taxonomy::load(&root);
    let idx = lore_vault::index::VaultIndex::load(&root);
    let tree = lore_vault::taxonomy::scan_tree(&root, Some(&idx));
    let snippet = lore_vault::organize::DocSnippet {
        format: vault_fmt,
        title: resolved_title.to_string(),
        body: body.to_string(),
        hint: None,
        existing_tags: user_tags.to_vec(),
        current_name: draft.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string(),
    };

    let mut raw_plan = lore_vault::organize::fallback_plan(&snippet, &tree, &taxonomy);
    if !user_tags.is_empty() {
        raw_plan.tags = merge_export_tags(user_tags, &raw_plan.tags);
    }
    let plan = lore_vault::organize::converge_plan(raw_plan, vault_fmt, &tree, &taxonomy);
    lore_vault::ops::apply_plan(&root, &draft, vault_fmt, resolved_title, &plan, cfg.date_prefix)
        .map_err(|e| format!("歸檔到 Lore 文件庫失敗：{e}"))
}

async fn export_save(State(s): State<Shared>, body: Option<Json<ExportSaveBody>>) -> Response {
    let Some(Json(b)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { format, body }") };
    let fmt = b.format.trim().to_ascii_lowercase();
    if !matches!(fmt.as_str(), "txt" | "md" | "word") {
        return bad(StatusCode::BAD_REQUEST, "格式只能是 txt、md 或 word");
    }
    let body_trimmed = b.body.trim();
    if body_trimmed.is_empty() {
        return bad(StatusCode::BAD_REQUEST, "內容是空的");
    }

    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean_title = clip(&one_line(&b.title), TITLE_CHARS);
    let resolved_title = if !clean_title.is_empty() {
        clean_title.clone()
    } else {
        let first_line = body_trimmed
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .trim_start_matches('#')
            .trim();
        let derived = clip(&one_line(first_line), 30);
        if derived.is_empty() { "對話匯出".to_string() } else { derived }
    };
    let user_tags = clean_export_tags(&b.tags);

    if let Some(url) = s.pc.server().await {
        let pc_vault_fmt = if fmt == "word" { "word" } else { "txt" };
        let http = client();

        // 1. Create document in L-Paper
        let created_res = if fmt == "word" {
            http.post(format!("{url}/api/docs/new"))
                .json(&json!({ "title": resolved_title, "content": body_trimmed, "template": "blank-a4" }))
                .send()
                .await
        } else {
            let content = format_text_export(&fmt, &clean_title, body_trimmed);
            http.post(format!("{url}/api/texts/new"))
                .json(&json!({ "title": resolved_title, "content": content, "ext": fmt }))
                .send()
                .await
        };

        let (mut final_id, mut final_path) = match created_res {
            Ok(r) => {
                let status = r.status();
                let v: Value = r.json().await.unwrap_or(Value::Null);
                if status.is_success() {
                    (
                        v["id"].as_str().unwrap_or_default().to_string(),
                        v["path"].as_str().unwrap_or_default().to_string(),
                    )
                } else {
                    return bad(
                        StatusCode::BAD_GATEWAY,
                        format!("L-Paper 沒有存：{}", v["error"].as_str().unwrap_or(status.as_str())),
                    );
                }
            }
            Err(e) => return bad(StatusCode::BAD_GATEWAY, format!("L-Paper 沒有回應：{e}")),
        };

        let mut rel_path = String::new();
        let mut l1 = String::new();
        let mut l2 = String::new();
        let mut l3 = String::new();
        let mut tags: Vec<String> = Vec::new();

        // 2. Auto-organize in L-Paper (best-effort: if organize fails, still return the created draft cleanly)
        if let Ok(r) = http
            .post(format!("{url}/api/vault/organize"))
            .json(&json!({ "format": pc_vault_fmt, "id": final_id, "force_move": true }))
            .send()
            .await
            && r.status().is_success()
            && let Ok(org) = r.json::<Value>().await
        {
            if let Some(new_id) = org["id"].as_str().filter(|x| !x.is_empty()) {
                final_id = new_id.to_string();
            }
            if let Some(new_path) = org["path"].as_str().filter(|x| !x.is_empty()) {
                final_path = new_path.to_string();
            }
            if let Some(entry) = org.get("entry").filter(|e| e.is_object()) {
                rel_path = entry["rel_path"].as_str().unwrap_or_default().to_string();
                l1 = entry["l1"].as_str().unwrap_or_default().to_string();
                l2 = entry["l2"].as_str().unwrap_or_default().to_string();
                l3 = entry["l3"].as_str().unwrap_or_default().to_string();
                tags = strings(&entry["tags"]);
            }
        }

        // 3. Merge user tags via PUT /api/vault/tags when provided
        if !user_tags.is_empty() {
            let merged = merge_export_tags(&user_tags, &tags);
            if let Ok(r) = http
                .put(format!("{url}/api/vault/tags"))
                .json(&json!({ "format": pc_vault_fmt, "id": final_id, "tags": merged }))
                .send()
                .await
                && r.status().is_success()
                && let Ok(v) = r.json::<Value>().await
                && let Some(entry) = v.get("entry").filter(|e| e.is_object())
            {
                tags = strings(&entry["tags"]);
                if rel_path.is_empty() {
                    rel_path = entry["rel_path"].as_str().unwrap_or_default().to_string();
                }
                if l1.is_empty() {
                    l1 = entry["l1"].as_str().unwrap_or_default().to_string();
                }
                if l2.is_empty() {
                    l2 = entry["l2"].as_str().unwrap_or_default().to_string();
                }
                if l3.is_empty() {
                    l3 = entry["l3"].as_str().unwrap_or_default().to_string();
                }
            } else {
                tags = merged;
            }
        }

        return Json(json!({
            "via": "pc",
            "format": fmt,
            "id": final_id,
            "path": final_path,
            "rel_path": rel_path,
            "l1": l1,
            "l2": l2,
            "l3": l3,
            "tags": tags,
        }))
        .into_response();
    }

    // Path B: Direct local write into lore-vault
    let home = s.home.clone();
    let fmt_owned = fmt.clone();
    let body_owned = body_trimmed.to_string();
    match tokio::task::spawn_blocking(move || {
        export_to_vault(&home, &fmt_owned, &clean_title, &resolved_title, &body_owned, &user_tags)
    })
    .await
    {
        Ok(Ok(applied)) => Json(json!({
            "via": "vault",
            "format": fmt,
            "id": applied.entry.id,
            "path": applied.abs_path,
            "rel_path": applied.entry.rel_path,
            "l1": applied.entry.l1,
            "l2": applied.entry.l2,
            "l3": applied.entry.l3,
            "tags": applied.entry.tags,
        }))
        .into_response(),
        Ok(Err(e)) => bad(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    static VAULT_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    struct EnvGuard {
        key: &'static str,
        prev: Option<std::ffi::OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, val: &Path) -> Self {
            let prev = std::env::var_os(key);
            // SAFETY: serialized via VAULT_ENV_LOCK across tests in this module.
            unsafe {
                std::env::set_var(key, val);
            }
            Self { key, prev }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // SAFETY: serialized via VAULT_ENV_LOCK across tests in this module.
            unsafe {
                match &self.prev {
                    Some(v) => std::env::set_var(self.key, v),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }

    fn test_state(home_root: &Path, pc_url: Option<String>) -> Shared {
        let llm = crate::llm::Llm::with_factory(lore_llm::router::MockFactory::default());
        let shared = crate::AppState::new(lore_home::Home::at(home_root), home_root.join("web"), llm, None);
        shared.pc.pin(pc_url);
        shared
    }

    async fn post_export(shared: &Shared, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method("POST")
            .uri("/api/actions/export/save")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = crate::router_isolated(shared.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    fn t(role: &str, text: &str) -> Turn {
        Turn { role: role.into(), text: text.into() }
    }

    #[test]
    fn the_conversation_is_labelled_and_keeps_the_newest() {
        let c = conversation(&[t("user", "什麼是梯度？"), t("assistant", "增加最快的方向。"), t("user", " ")], "Echo").unwrap();
        assert_eq!(c, "我：什麼是梯度？\n\nEcho：增加最快的方向。");
        assert!(conversation(&[t("assistant", "嗨")], "Echo").is_err());
        let long: Vec<Turn> = (0..40).map(|i| t("user", &format!("{i}{}", "字".repeat(1000)))).collect();
        let c = conversation(&long, "Echo").unwrap();
        assert!(c.chars().count() <= MAX_CONVERSATION + 100 && c.ends_with(&"字".repeat(10)) && c.contains("我：39"));
        assert!(!c.contains("我：0字"));
    }

    #[test]
    fn notation_checks_are_wired() {
        let f = check("如 Table 1 所示，$x$ 很大。");
        assert!(f.iter().any(|x| x.code == "hardcoded_reference"), "{f:?}");
        assert!(!blocking(&f));
        let f = check("見式 \\ref{eq:none}。");
        assert!(f.iter().any(|x| x.code == "ref_undefined" && x.severity == "error"), "{f:?}");
        assert!(blocking(&f));
        assert!(!blocking(&check("\\begin{equation}a=b\\label{eq:a}\\end{equation}\n由 \\ref{eq:a} 可知。")));
    }

    #[test]
    fn slugs_and_front_matter() {
        assert_eq!(slug("傅立葉轉換 與 Nyquist!", "note"), "傅立葉轉換-與-nyquist");
        assert_eq!(slug("??", "idea"), "idea");
        assert_eq!(slug("../etc/passwd", "note"), "etc-passwd");
        let n = Note { title: "標題".into(), body: "x".into(), kind: "idea".into(), tags: vec!["a".into(), "b".into()], kb: vec![], source: "loreecho".into() };
        assert_eq!(front_matter(&n, "T"), "% ---\n% source: loreecho\n% created: T\n% kind: idea\n% kb: \n% tags: a, b\n% title: 標題\n% ---\n");
    }

    #[test]
    fn clean_and_idea_escapes() {
        let n = Note { title: " ".into(), body: " 一句\n靈感 ".into(), kind: "weird".into(), tags: vec!["a,b".into(), " ".into()], kb: vec!["../x".into()], source: "x".into() }.clean().unwrap();
        assert_eq!((n.title.as_str(), n.kind.as_str(), n.tags.clone(), n.kb.len(), n.source.as_str()), ("一句 靈感", "note", vec!["a b".to_string()], 0, "loreecho"));
        assert_eq!(idea_tex("50% & #1 但 \\% 不變，$x^2$"), "50\\% \\& \\#1 但 \\% 不變，$x^2$");
        assert!(Note { title: "t".into(), body: "".into(), kind: "note".into(), tags: vec![], kb: vec![], source: String::new() }.clean().is_err());
    }

    #[test]
    fn note_files_never_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let now = SystemClock.now();
        let n = Note { title: "梯度".into(), body: "\\section*{問題}".into(), kind: "note".into(), tags: vec![], kb: vec![], source: "loreecho".into() };
        let reg = lore_notation::Notation::default();
        let (a, pa) = write_note_file(tmp.path(), &n, &now, &reg).unwrap();
        let (b, _) = write_note_file(tmp.path(), &n, &now, &reg).unwrap();
        assert_eq!(b, format!("{a}-2"));
        assert!(a.ends_with("-梯度") && a.starts_with(&now.format("%Y-%m-%d").to_string()));
        let text = std::fs::read_to_string(pa).unwrap();
        assert!(text.starts_with("% ---\n% source: loreecho\n% created: ") && text.ends_with("% ---\n\\section*{問題}\n"), "{text}");
    }

    #[tokio::test]
    async fn export_save_validation_errors() {
        let home_tmp = tempfile::tempdir().unwrap();
        let shared = test_state(home_tmp.path(), None);

        let (status, v) = post_export(&shared, json!({ "format": "txt", "title": "測試", "body": "   \n  " })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert_eq!(v["error"], "內容是空的");

        let (status, v) = post_export(&shared, json!({ "format": "pdf", "title": "測試", "body": "有內容" })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert_eq!(v["error"], "格式只能是 txt、md 或 word");
    }

    #[tokio::test]
    async fn export_save_direct_vault_txt_md_and_word() {
        let _env_lock = VAULT_ENV_LOCK.lock().await;
        let home_tmp = tempfile::tempdir().unwrap();
        let vault_tmp = tempfile::tempdir().unwrap();
        let vault_root = vault_tmp.path().join("Lore");
        let _env = EnvGuard::set("LORE_VAULT_HOME", &vault_root);

        let shared = test_state(home_tmp.path(), None);

        // 1. TXT export
        let (status, v) = post_export(
            &shared,
            json!({
                "format": "txt",
                "title": "視網膜分割閱讀筆記",
                "body": "這是一段深度學習閱讀筆記摘要，討論 UNet 在視網膜分割的效果。",
                "tags": ["OCT", "閱讀筆記"]
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["via"], "vault");
        assert_eq!(v["format"], "txt");
        let txt_path = PathBuf::from(v["path"].as_str().unwrap());
        assert!(txt_path.is_file(), "expected file at {}", txt_path.display());
        assert_eq!(txt_path.extension().and_then(|e| e.to_str()), Some("txt"));
        assert!(!v["l1"].as_str().unwrap().is_empty());
        assert!(!v["l2"].as_str().unwrap().is_empty());
        assert!(!v["l3"].as_str().unwrap().is_empty());
        let rel = v["rel_path"].as_str().unwrap();
        assert_eq!(rel.split('/').count(), 4, "expected L1/L2/L3/file, got {rel}");
        assert!(vault_root.join(lore_vault::LOCAL_ONLY_MARKER).is_file());
        assert!(vault_root.join(lore_vault::META_DIR).join("index.json").is_file());
        let txt_body = std::fs::read_to_string(&txt_path).unwrap();
        assert!(txt_body.starts_with("視網膜分割閱讀筆記\n\n"), "{txt_body}");
        assert!(txt_body.contains("UNet 在視網膜分割的效果"));
        let idx = lore_vault::index::VaultIndex::load(&vault_root);
        let entry = idx.find_by_id(v["id"].as_str().unwrap()).expect("entry in index.json");
        assert_eq!(entry.rel_path, rel);
        assert!(entry.tags.iter().any(|t| t == "OCT"));

        // 2. Markdown export
        let (status, v) = post_export(
            &shared,
            json!({
                "format": "md",
                "title": "擴散模型重點",
                "body": "## 核心概念\n- 去噪分數匹配\n- 反向擴散過程",
                "tags": ["擴散模型"]
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["via"], "vault");
        assert_eq!(v["format"], "md");
        let md_path = PathBuf::from(v["path"].as_str().unwrap());
        assert!(md_path.is_file(), "expected file at {}", md_path.display());
        assert_eq!(md_path.extension().and_then(|e| e.to_str()), Some("md"));
        let md_rel = v["rel_path"].as_str().unwrap();
        assert_eq!(md_rel.split('/').count(), 4, "expected L1/L2/L3/file, got {md_rel}");
        let md_body = std::fs::read_to_string(&md_path).unwrap();
        assert!(md_body.starts_with("# 擴散模型重點\n\n## 核心概念"), "{md_body}");

        // 3. Word (.docx) export with XML special characters
        let (status, v) = post_export(
            &shared,
            json!({
                "format": "word",
                "title": "A & B <實驗紀錄>",
                "body": "## 步驟\n- 確認 x < 10 & y > 2\n一般段落內容 \"引號\"",
                "tags": ["實驗"]
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["via"], "vault");
        assert_eq!(v["format"], "word");
        let docx_path = PathBuf::from(v["path"].as_str().unwrap());
        assert!(docx_path.is_file(), "expected file at {}", docx_path.display());
        assert_eq!(docx_path.extension().and_then(|e| e.to_str()), Some("docx"));
        let docx_rel = v["rel_path"].as_str().unwrap();
        assert_eq!(docx_rel.split('/').count(), 4, "expected L1/L2/L3/file, got {docx_rel}");

        let pkg = lore_ooxml::package::Package::open(&docx_path).expect("valid docx zip");
        let doc_xml_bytes = pkg.get("word/document.xml").expect("word/document.xml present");
        let doc_xml = std::str::from_utf8(doc_xml_bytes).unwrap();
        // Ensure well-formed XML
        lore_ooxml::xml::Document::parse(doc_xml_bytes).expect("well-formed word/document.xml");
        assert!(doc_xml.contains("A &amp; B &lt;實驗紀錄&gt;"), "{doc_xml}");
        assert!(doc_xml.contains("確認 x &lt; 10 &amp; y &gt; 2"), "{doc_xml}");
        assert!(doc_xml.contains("&quot;引號&quot;"), "{doc_xml}");
        assert!(doc_xml.contains(r#"w:pStyle w:val="Title""#), "{doc_xml}");
        assert!(doc_xml.contains(r#"w:pStyle w:val="Heading2""#), "{doc_xml}");
        assert!(doc_xml.contains(r#"w:pStyle w:val="ListParagraph""#), "{doc_xml}");
        let styles_xml = std::str::from_utf8(pkg.get("word/styles.xml").unwrap()).unwrap();
        for style_id in ["Normal", "Title", "Heading1", "Heading2", "Heading3", "ListParagraph"] {
            assert!(styles_xml.contains(&format!(r#"w:styleId="{style_id}""#)), "missing {style_id}");
        }
    }

    #[test]
    fn export_helpers_format_title_and_merge_tags() {
        assert_eq!(format_text_export("md", "標題", "內文"), "# 標題\n\n內文");
        assert_eq!(format_text_export("md", "標題", "# 標題\n\n內文"), "# 標題\n\n內文");
        assert_eq!(format_text_export("txt", "標題", "內文"), "標題\n\n內文");
        assert_eq!(format_text_export("txt", "標題", "標題\n內文"), "標題\n內文");
        assert_eq!(format_text_export("md", "", "內文"), "內文");
        assert_eq!(
            clean_export_tags(&[" #Rust ".into(), "rust".into(), "  深度 學習 ".into(), "".into()]),
            vec!["Rust", "深度 學習"]
        );
        assert_eq!(
            merge_export_tags(&["自訂".into(), "OCT".into()], &["oct".into(), "自動標籤".into()]),
            vec!["自訂", "OCT", "自動標籤"]
        );
    }
}
