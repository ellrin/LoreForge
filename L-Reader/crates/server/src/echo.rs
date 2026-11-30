//! What L-Reader offers through L-Echo (`lore_shell::focus`, `docs/echo-focus.md`): the small
//! model work on an open paper goes through L-Echo (翻譯, 解釋, 摘要, 問這篇); L-Reader supplies
//! the context and keeps the record (`chat.json`, the same file 問這篇 shows). The large jobs
//! (做成簡報, 寫 review) stay in the app.
//!
//! The page reports `{doc: sha, title, state: {page, paragraph?}}` (`LoreShell.focus`).

use std::sync::Arc;

use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, MAX_HISTORY, Needs, Picked, Refusal, Turn, TurnDone};
use lr_core::papers::{Attachment, ChatMessage};
use serde_json::{Value, json};

use crate::{AppState, Shared, reading, with_attachments};

/// Longest paragraph around a selection in the brief (characters).
const CONTEXT_CUT: usize = 1500;
/// Longest page material of a summary (characters).
const PAGE_CUT: usize = 6000;

const ASK_EXTRA: &str = "用完整的句子回答，不要 Markdown 標題或列點；長度以把問題講清楚為準。";
const TRANSLATE_DIRECTED: &str = "依照要求的語言翻譯選取的文字，保持原意，術語保留原文；只輸出譯文，不要加前言。";
const EXPLAIN_RULES: &str = "解釋附上的詞或段落在這裡的意思，用作者已掌握的詞來說，3 到 6 句，不要 Markdown。";
const SUMMARY_RULES: &str = "用台灣繁體中文摘要附上的內容，術語保留英文。先用一句話說它的主張，再用 2 到 4 句說它怎麼支持這個主張。只根據附上的內容，不要加前言，不要 Markdown。";

/// L-Reader as a [`Host`].
pub struct ReaderHost {
    pub(crate) shared: Shared,
}

impl ReaderHost {
    pub fn new(shared: Shared) -> Arc<ReaderHost> {
        Arc::new(ReaderHost { shared })
    }
}

fn function(id: &str, label: &str, icon: &str, needs: Needs, typed: bool) -> Function {
    Function { id: id.into(), label: label.into(), icon: icon.into(), kind: Kind::Talk, needs, typed }
}

/// The paper's title, or `None` when it is unknown (or not a valid sha).
fn title_of(s: &AppState, sha: &str) -> Option<String> {
    if !lr_core::library::valid_sha(sha) {
        return None;
    }
    s.papers.meta(sha).ok().flatten().map(|m| m.title)
}

/// `〔選取的文字，p. n〕「…」` and the paragraph it sits in, when that adds something.
fn selection_block(p: &Picked, page: u32) -> String {
    let mut out = format!("〔選取的文字，p. {page}〕「{}」\n", p.text.trim());
    let ctx = p.context.trim();
    if !ctx.is_empty() && ctx != p.text.trim() {
        out += &format!("所在段落：{}\n", ctx.chars().take(CONTEXT_CUT).collect::<String>());
    }
    out
}

fn question_or(q: &str, default: impl Into<String>) -> String {
    if q.trim().is_empty() { default.into() } else { q.to_string() }
}

/// The record handed back with the finished turn.
fn record(kind: &str, attachments: &[Attachment], paragraph: Option<&str>, context: Option<&str>) -> Value {
    json!({ "kind": kind, "attachments": attachments, "paragraph": paragraph, "context": context })
}

/// What a function reads: the selection, else the paragraph he is at, else the page in view
/// (`(labelled text, the paragraph's id when one was used)`). The paragraphs come from the text
/// the page posted when the paper was opened; no model is called.
async fn material(s: &AppState, sha: &str, picked: Option<&Picked>, pid: Option<&str>, page: u32) -> Result<(String, Option<String>), Refusal> {
    if let Some(p) = picked {
        return Ok((selection_block(p, page), None));
    }
    let unread = || (400u16, "這一頁的文字還沒讀到".to_string());
    let ps = match reading::paras_of(s, sha) {
        Some(ps) => ps,
        None => reading::build_paragraphs(s, sha).await.map_err(|_| unread())?,
    };
    if let Some(p) = pid.and_then(|id| ps.iter().find(|p| p.id == id)) {
        return Ok((format!("〔段落，p.{}〕{}\n", p.page(), p.text), Some(p.id.clone())));
    }
    let text = ps.iter().filter(|p| p.page() == page).map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n\n");
    if text.trim().is_empty() {
        return Err(unread());
    }
    Ok((format!("〔第 {page} 頁〕{}\n", text.chars().take(PAGE_CUT).collect::<String>()), None))
}

async fn brief_of(s: &AppState, req: BriefRequest) -> Result<Brief, Refusal> {
    let Some(title) = title_of(s, &req.doc) else { return Err((404, "沒有這份論文的資料".into())) };
    let sha = req.doc.as_str();
    let picked = req.selection.as_ref().filter(|p| !p.text.trim().is_empty());
    let page = picked
        .and_then(|p| reading::scope_page(&p.scope))
        .or_else(|| req.state["page"].as_u64().map(|n| n as u32).filter(|n| *n >= 1))
        .unwrap_or(1);
    let pid = req.state["paragraph"].as_str().filter(|p| !p.is_empty());
    let header = format!("〔論文〕{title}\n");
    let atts: Vec<Attachment> = picked.map(|p| vec![Attachment { text: p.text.clone(), page, context: p.context.clone() }]).unwrap_or_default();
    match req.function.as_str() {
        "ask" => {
            let (context, para, ctx_string) = match (picked, pid) {
                (Some(p), _) => (format!("{header}{}", selection_block(p, page)), None, None),
                (None, Some(pid)) => match reading::chat_context(s, sha, &title, pid, None).await {
                    Ok((c, _)) => (c.clone(), Some(pid.to_string()), Some(c)),
                    // an unknown paragraph is treated as no paragraph
                    Err(_) => (format!("{header}〔位置〕第 {page} 頁\n"), None, None),
                },
                (None, None) => (format!("{header}〔位置〕第 {page} 頁\n"), None, None),
            };
            let message = if !req.question.trim().is_empty() {
                req.question.clone()
            } else if para.is_some() {
                reading::DEFAULT_QUESTION.to_string()
            } else if picked.is_some() {
                "這段在說什麼？".to_string()
            } else {
                return Err((400, "想問什麼？".into()));
            };
            let messages = s.papers.chat(sha).map_err(|e| (500, e.to_string()))?;
            // a kept user turn as the model reads it again: its quotations or its paragraph context in front
            let compose = |text: &str, att: &[Attachment], ctx: Option<&str>| -> String {
                match ctx {
                    Some(c) => format!("{c}\n〔問題〕{}", if text.trim().is_empty() { reading::DEFAULT_QUESTION } else { text }),
                    None => with_attachments(text, att),
                }
            };
            let history: Vec<Turn> = messages
                .iter()
                .rev()
                .take(MAX_HISTORY)
                .rev()
                .map(|m| {
                    if m.role == "assistant" {
                        Turn { role: "assistant".into(), text: m.text.clone() }
                    } else {
                        Turn { role: "user".into(), text: compose(&m.text, &m.attachments, m.context.as_deref()) }
                    }
                })
                .collect();
            Ok(Brief {
                rules: format!("{}{ASK_EXTRA}", crate::llm::chat_system(&title)),
                context,
                message,
                history,
                persona: true,
                draft: false, record: record("ask", &atts, para.as_deref(), ctx_string.as_deref()),
            })
        }
        // 翻譯, 解釋 and 摘要 read where he is: the selection when there is one, else the paragraph
        // he is at, else the page in view. Nothing has to be selected first.
        "translate" => {
            let (material, para) = material(s, sha, picked, pid, page).await?;
            let (rules, message) = if req.question.trim().is_empty() {
                (crate::llm::TRANSLATE_SYSTEM.to_string(), "翻譯成繁體中文".to_string())
            } else {
                (TRANSLATE_DIRECTED.to_string(), req.question.clone())
            };
            Ok(Brief { rules, context: format!("{header}{material}"), message, history: vec![], persona: false, draft: false, record: record("translate", &atts, para.as_deref(), None) })
        }
        "explain" => {
            let (material, para) = material(s, sha, picked, pid, page).await?;
            let default = match picked {
                Some(p) => format!("解釋「{}」", p.text.trim()),
                None => "解釋這段在說什麼".to_string(),
            };
            Ok(Brief {
                rules: format!("{}{EXPLAIN_RULES}", crate::llm::chat_system(&title)),
                context: format!("{header}{material}"),
                message: question_or(&req.question, default),
                history: vec![],
                persona: true,
                draft: false, record: record("explain", &atts, para.as_deref(), None),
            })
        }
        "summary" => {
            let (material, para) = material(s, sha, picked, pid, page).await?;
            Ok(Brief {
                rules: SUMMARY_RULES.into(),
                context: format!("{header}{material}"),
                message: question_or(&req.question, "摘要這段"),
                history: vec![],
                persona: false,
                draft: false, record: record("summary", &atts, para.as_deref(), None),
            })
        }
        _ => Err((404, "沒有這個功能".into())),
    }
}

/// Keep the user's turn and the reply in the paper's `chat.json`; no model is called.
async fn turn_of(s: &AppState, done: TurnDone) -> Result<(), Refusal> {
    if title_of(s, &done.doc).is_none() {
        return Err((404, "沒有這份論文的資料".into()));
    }
    if done.answer.trim().is_empty() {
        return Err((400, "沒有回答".into()));
    }
    let rec = done.record.as_object().cloned().unwrap_or_default();
    let attachments: Vec<Attachment> = rec.get("attachments").and_then(|a| serde_json::from_value(a.clone()).ok()).unwrap_or_default();
    let paragraph = rec.get("paragraph").and_then(Value::as_str).map(String::from);
    let context = rec.get("context").and_then(Value::as_str).map(String::from);
    let kind = rec.get("kind").and_then(Value::as_str).map(String::from);
    let user = ChatMessage { kind: kind.clone(), role: "user".into(), text: done.question, attachments, at: lr_core::now(), engine: None, paragraph: paragraph.clone(), chip: None, context };
    let reply = ChatMessage { kind, role: "assistant".into(), text: done.answer, attachments: vec![], at: lr_core::now(), engine: Some(done.engine), paragraph, chip: None, context: None };
    let _g = s.write.lock().unwrap();
    s.papers.push_chat(&done.doc, &[user, reply]).map_err(|e| (500, e.to_string()))
}

impl Host for ReaderHost {
    fn functions(&self, doc: &str, _state: &Value) -> Vec<Function> {
        if title_of(&self.shared, doc).is_none() {
            return Vec::new();
        }
        vec![
            function("ask", "問問題", "chat", Needs::Doc, true),
            function("translate", "翻譯", "languages", Needs::Doc, false),
            function("explain", "解釋", "spark", Needs::Doc, false),
            function("summary", "摘要", "listUl", Needs::Doc, false),
        ]
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let s = self.shared.clone();
        Box::pin(async move { brief_of(&s, req).await })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let s = self.shared.clone();
        Box::pin(async move { turn_of(&s, done).await })
    }
}
