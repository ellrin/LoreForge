//! What L-Reader offers through L-Echo (`lore_shell::focus`, `docs/echo-focus.md`): the small
//! model work on an open paper goes through L-Echo (翻譯, 解釋, 摘要, 問這篇); L-Reader supplies
//! the context and keeps the record (`chat.json`, the same file 問這篇 shows). The large jobs
//! (做成簡報, 寫 review) stay in the app.
//!
//! The page reports `{doc: sha, title, state: {page, paragraph?}}` (`LoreShell.focus`).

use std::sync::Arc;

use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, MAX_HISTORY, Needs, Picked, Refusal, Turn, TurnDone};
use lr_core::papers::{Annotation, Attachment, ChatMessage, TextQuote};
use serde_json::{Value, json};

use crate::{AppState, Shared, reading, with_attachments};

/// Longest paragraph around a selection in the brief (characters).
const CONTEXT_CUT: usize = 1500;
/// Longest page material of a summary (characters).
const PAGE_CUT: usize = 6000;

const ASK_EXTRA: &str = "用完整的句子回答，不要 Markdown 標題或列點；長度以把問題講清楚為準。\
作者要你把東西留在論文上（不管怎麼說：做註記、記下來、加上幾個字、寫在這段旁邊、幫我標一下…）時，你的回答就是那則註記本身：第一行以「〔註記〕」開頭，後面直接是註記的文字，不要任何其他的話。他指定了內容就只寫他指定的（他說加四個字就只寫那四個字），沒指定就把剛才針對這段的討論整理成 2 到 5 行短句。\
你自己不會存檔：以「〔註記〕」開頭的回答會先給作者確認，再存到這段文字上。所以不要說你已經存了、記下了什麼，也不要叫他去按按鈕。";

/// A reply of 問問題 that begins with this is a note the author asked for: L-Echo shows it as a
/// draft and hands it back with the note's record.
const NOTE_MARK: &str = "〔註記〕";

/// He asked in words for a note to be kept (「幫我做個註記」「把這段記下來」): a typed or spoken
/// sentence goes to 問問題, where a model can only talk; such a sentence is 做註記 instead (a draft
/// he confirms, kept on the passage).
fn wants_note(question: &str) -> bool {
    let q = question.to_lowercase();
    ["做註記", "做筆記", "做個註記", "做個筆記", "寫註記", "寫筆記", "加註記", "加個註記", "存成註記", "存註記", "寫成註記", "整理成註記", "做成註記", "記下來", "記一下", "幫我記", "筆記一下", "註記一下", "take a note", "make a note", "note this"]
        .iter()
        .any(|w| q.contains(w))
}
const TRANSLATE_DIRECTED: &str = "依照要求的語言翻譯選取的文字，保持原意，術語保留原文；只輸出譯文，不要加前言。";
const EXPLAIN_RULES: &str = "解釋附上的詞或段落在這裡的意思，用作者已掌握的詞來說，3 到 6 句，不要 Markdown。";
const NOTE_RULES: &str = "把附上的討論整理成作者自己看的一則註記，貼在這段文字上。用台灣繁體中文，術語保留英文。2 到 5 行短句：這段的重點、我原本卡住或懷疑的地方、討論後的結論；還沒解決的寫成一行「待查：…」。只根據附上的內容，不要加前言，不要 Markdown。";
/// Longest answer of an earlier exchange in a note's context (characters).
const NOTE_ANSWER_CUT: usize = 600;
/// Most earlier exchanges in a note's context.
const NOTE_EXCHANGES: usize = 6;
/// Most rects of an anchor kept.
const ANCHOR_RECTS: usize = 12;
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

/// Whitespace folded to single spaces.
fn fold(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The page's anchor `{page, quote: {exact, prefix, suffix}, rects}` of the last selection,
/// when its quote is the selected text; at most 12 valid rects.
fn anchor_for(state: &Value, selected: &str) -> Option<Value> {
    let a = state.get("anchor")?;
    let quote = a.get("quote")?;
    let exact = quote.get("exact")?.as_str()?;
    // the page sends the start of a long selection (its state has a size limit): the anchor is
    // for this selection when the selection begins with it
    let (exact, selected) = (fold(exact), fold(selected));
    if exact.is_empty() || !selected.starts_with(&exact) {
        return None;
    }
    let rects: Vec<Value> = a
        .get("rects")
        .and_then(Value::as_array)
        .map(|rs| {
            rs.iter()
                .filter(|r| r.as_array().is_some_and(|r| r.len() == 4 && r.iter().all(|x| x.as_f64().is_some())))
                .take(ANCHOR_RECTS)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Some(json!({
        "page": a.get("page").and_then(Value::as_u64),
        "quote": { "exact": exact, "prefix": quote.get("prefix").and_then(Value::as_str).unwrap_or(""), "suffix": quote.get("suffix").and_then(Value::as_str).unwrap_or("") },
        "rects": rects,
    }))
}

/// The `〔針對這段問過的〕` block: the last exchanges of the chat about this passage (a selection's
/// text equals an attachment's, or the paragraph's id equals the exchange's); translations left out.
fn discussion(messages: &[ChatMessage], selected: Option<&str>, pid: Option<&str>) -> String {
    let want = selected.map(fold);
    let mut found: Vec<String> = Vec::new();
    for pair in messages.windows(2) {
        let (q, a) = (&pair[0], &pair[1]);
        if q.role != "user" || a.role != "assistant" || q.kind.as_deref() == Some("translate") {
            continue;
        }
        let about = match &want {
            Some(w) => q.attachments.iter().any(|t| fold(&t.text) == *w),
            None => pid.is_some() && q.paragraph.as_deref() == pid,
        };
        if about {
            found.push(format!("問：{}\n答：{}\n", q.text.trim(), a.text.trim().chars().take(NOTE_ANSWER_CUT).collect::<String>()));
        }
    }
    if found.is_empty() {
        return String::new();
    }
    let from = found.len().saturating_sub(NOTE_EXCHANGES);
    format!("〔針對這段問過的〕\n{}", found[from..].join("\n"))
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
    let function = if req.function == "ask" && wants_note(&req.question) { "note" } else { req.function.as_str() };
    match function {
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
            // should his words turn out to ask for a note (the model says so by its mark): where it goes
            let mut note_rec = record("note", &atts, para.as_deref().or(pid), None);
            note_rec["page"] = json!(page);
            note_rec["anchor"] = picked.and_then(|p| anchor_for(&req.state, &p.text)).unwrap_or(Value::Null);
            note_rec["quote"] = json!(match picked {
                Some(p) => fold(&p.text).chars().take(160).collect::<String>(),
                None => format!("第 {page} 頁"),
            });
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
                draft: false, draft_mark: NOTE_MARK.into(), draft_record: note_rec, record: record("ask", &atts, para.as_deref(), ctx_string.as_deref()),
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
            Ok(Brief { rules, context: format!("{header}{material}"), message, history: vec![], persona: false, draft: false, draft_mark: String::new(), draft_record: serde_json::Value::Null, record: record("translate", &atts, para.as_deref(), None) })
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
                draft: false, draft_mark: String::new(), draft_record: serde_json::Value::Null, record: record("explain", &atts, para.as_deref(), None),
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
                draft: false, draft_mark: String::new(), draft_record: serde_json::Value::Null, record: record("summary", &atts, para.as_deref(), None),
            })
        }
        "note" => {
            let refuse = || (400u16, "先選一段文字或一個段落".to_string());
            let (block, para, passage) = match picked {
                Some(p) => (selection_block(p, page), None, p.text.clone()),
                None => {
                    let pid = pid.ok_or_else(refuse)?;
                    let ps = match reading::paras_of(s, sha) {
                        Some(ps) => ps,
                        None => reading::build_paragraphs(s, sha).await.map_err(|_| refuse())?,
                    };
                    let p = ps.iter().find(|p| p.id == pid).ok_or_else(refuse)?;
                    (format!("〔段落，p.{}〕{}\n", p.page(), p.text), Some(p.id.clone()), p.text.clone())
                }
            };
            let messages = s.papers.chat(sha).map_err(|e| (500, e.to_string()))?;
            let talk = discussion(&messages, picked.map(|p| p.text.as_str()), para.as_deref());
            let anchor = picked.and_then(|p| anchor_for(&req.state, &p.text));
            let quote: String = fold(&passage).chars().take(160).collect();
            let mut rec = record("note", &atts, para.as_deref(), None);
            rec["page"] = json!(page);
            // no place for the selected text (the page had not said it yet): the paragraph he is at
            // gives the note its box, so it is still drawn on the page
            if anchor.is_none() && para.is_none() && let Some(id) = pid {
                rec["paragraph"] = json!(id);
            }
            rec["anchor"] = anchor.unwrap_or(Value::Null);
            rec["quote"] = json!(quote);
            Ok(Brief {
                rules: NOTE_RULES.into(),
                context: format!("{header}{block}{talk}"),
                message: question_or(&req.question, "整理成註記"),
                history: vec![],
                persona: false,
                draft: true,
                draft_mark: String::new(),
                draft_record: serde_json::Value::Null,
                record: rec,
            })
        }
        _ => Err((404, "沒有這個功能".into())),
    }
}

/// The annotation a confirmed note becomes: on the anchor's text and rects when there is an
/// anchor, else on the quote with the paragraph's box (page fractions, top-left origin, the
/// same form as an annotation's rects; the union of its ranges on the note's page).
fn note_annotation(s: &AppState, sha: &str, rec: &serde_json::Map<String, Value>, text: &str) -> Annotation {
    let anchor = rec.get("anchor").filter(|a| a.is_object());
    let page = rec.get("page").and_then(Value::as_u64).map(|n| n as u32).filter(|n| *n >= 1).unwrap_or(1);
    let paragraph = rec.get("paragraph").and_then(Value::as_str).map(String::from);
    let mut rects: Vec<[f64; 4]> = Vec::new();
    let quote = match anchor {
        Some(a) => {
            let q = &a["quote"];
            for r in a["rects"].as_array().into_iter().flatten().take(ANCHOR_RECTS) {
                let v: Vec<f64> = r.as_array().map(|r| r.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                if v.len() == 4 {
                    rects.push([v[0], v[1], v[2], v[3]]);
                }
            }
            TextQuote { exact: q["exact"].as_str().unwrap_or("").into(), prefix: q["prefix"].as_str().unwrap_or("").into(), suffix: q["suffix"].as_str().unwrap_or("").into() }
        }
        None => {
            if let Some(p) = paragraph.as_deref().and_then(|id| reading::paras_of(s, sha).and_then(|ps| ps.iter().find(|p| p.id == id).cloned())) {
                let mut u: Option<[f64; 4]> = None;
                for r in p.ranges.iter().filter(|r| r.page == page && r.bbox.iter().any(|x| *x > 0.0)) {
                    let b = r.bbox.map(f64::from);
                    u = Some(match u {
                        Some(u) => [u[0].min(b[0]), u[1].min(b[1]), u[2].max(b[2]), u[3].max(b[3])],
                        None => b,
                    });
                }
                rects.extend(u);
            }
            TextQuote { exact: rec.get("quote").and_then(Value::as_str).unwrap_or("").into(), prefix: String::new(), suffix: String::new() }
        }
    };
    let mut extra = serde_json::Map::new();
    if let Some(p) = paragraph {
        extra.insert("paragraph".into(), json!(p));
    }
    extra.insert("via".into(), json!("loreecho"));
    Annotation { id: String::new(), page, kind: "note".into(), color: "blue".into(), quote, rects, note: text.trim().into(), created_at: String::new(), updated_at: String::new(), extra }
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
    let note = (kind.as_deref() == Some("note")).then(|| note_annotation(s, &done.doc, &rec, &done.answer));
    let reply = ChatMessage { kind, role: "assistant".into(), text: done.answer, attachments: vec![], at: lr_core::now(), engine: Some(done.engine), paragraph, chip: None, context: None };
    let _g = s.write.lock().unwrap();
    if let Some(note) = note {
        s.papers.add_annotation(&done.doc, note).map_err(|e| (400, e.to_string()))?;
    }
    s.papers.push_chat(&done.doc, &[user, reply]).map_err(|e| (500, e.to_string()))
}

impl Host for ReaderHost {
    fn functions(&self, doc: &str, state: &Value) -> Vec<Function> {
        if title_of(&self.shared, doc).is_none() {
            return Vec::new();
        }
        // a note hangs on a passage: offered with none chosen it only answered with an error
        let at = state["paragraph"].as_str().is_some_and(|p| !p.is_empty());
        vec![
            function("ask", "問問題", "chat", Needs::Doc, true),
            function("translate", "翻譯", "languages", Needs::Doc, false),
            function("explain", "解釋", "spark", Needs::Doc, false),
            function("summary", "摘要", "listUl", Needs::Doc, false),
            function("note", "做註記", "pen", if at { Needs::Doc } else { Needs::Selection }, false),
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
