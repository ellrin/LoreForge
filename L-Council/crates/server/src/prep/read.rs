//! Stages 6 and 7 of 會前閱讀: `notes` (a model writes, for each picked paper, what an expert
//! speaks from) and `buffer` (the paper under discussion and the notes become the first parts of
//! each seat's buffer).

use super::types::*;
use super::{Env, Progress, load_meeting, load_paper, model_error};
use crate::llm::{Ask, Models, task};
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use lc_core::buffer::part;
use lc_core::text::estimate_tokens;
use lc_core::{BufferSource, PaperDoc, RoleKind};
use lore_jobs::StageError;
use lore_research::Record;
use serde_json::{Value, json};

/// One paper's notes, in estimated tokens, at most.
pub const NOTES_TOKENS: usize = 1_000;
/// What a seat holds from this job (the paper and the notes), in estimated tokens, at most: two
/// thirds of what a seat can hold today. The rest is for the meeting itself.
pub const SEAT_PREP_TOKENS: usize = lc_core::SEAT_ROOM * 2 / 3;
/// The paper itself takes at most half of what a seat can hold. A longer paper keeps the opening
/// sentences of every paragraph (the paragraph under discussion reaches the seat whole, in the
/// meeting's log).
pub const PAPER_TOKENS: usize = lc_core::SEAT_ROOM / 2;
/// A shortened paper keeps at most this many sentences of a paragraph.
const OPENING_SENTENCES: usize = 8;
/// Notes written at the same time.
const NOTES_PARALLEL: usize = 4;

// ── stage 6: notes ─────────────────────────────────────

const NOTES_SYSTEM: &str = "You write notes for a domain expert who will speak about a paper in a meeting. \
Use only the title, authors, venue, year and abstract given; do not add facts, numbers or claims that are not there. \
Reply with JSON only: {\"claims\": [...], \"numbers\": [...], \"methods\": [...], \"limits\": [...]}. \
claims: what the paper claims or finds. numbers: the figures, sizes and quantities it states. methods: how it was done. limits: what it says it cannot do, or what the abstract leaves open. \
Each item is one short sentence in Traditional Chinese (繁體中文); keep names, terms and numbers as the abstract writes them. \
Leave a list empty when the abstract says nothing about it. In all about 150 words.";

fn notes_schema() -> Value {
    let list = json!({"type": "array", "items": {"type": "string"}});
    json!({"type": "object", "properties": {"claims": list, "numbers": list, "methods": list, "limits": list}, "required": ["claims", "numbers", "methods", "limits"]})
}

/// The notes of a reply as the text of a buffer part, and whether it had to be cut to
/// [`NOTES_TOKENS`]. Empty when the reply says nothing in any of its four lists.
fn render_notes(v: &Value) -> (String, bool) {
    let has = |field: &str| v[field].as_array().into_iter().flatten().filter_map(Value::as_str).any(|s| !s.trim().is_empty());
    if !["claims", "numbers", "methods", "limits"].iter().any(|f| has(f)) {
        return (String::new(), false);
    }
    let mut out = String::new();
    let mut cut = false;
    for (field, label) in [("claims", "主張"), ("numbers", "數字"), ("methods", "方法"), ("limits", "限制")] {
        let items: Vec<&str> = v[field].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).collect();
        let head = format!("{label}：");
        if items.is_empty() {
            let line = format!("{head}摘要沒有提到\n");
            if estimate_tokens(&out) + estimate_tokens(&line) > NOTES_TOKENS {
                cut = true;
                break;
            }
            out.push_str(&line);
            continue;
        }
        let mut line = head;
        for (i, it) in items.iter().enumerate() {
            let next = format!("{}{it}", if i == 0 { "" } else { " " });
            if estimate_tokens(&out) + estimate_tokens(&line) + estimate_tokens(&next) > NOTES_TOKENS {
                cut = true;
                break;
            }
            line.push_str(&next);
        }
        if line.chars().count() > label.chars().count() + 1 {
            out.push_str(&line);
            out.push('\n');
        }
        if cut {
            break;
        }
    }
    (out.trim_end().to_string(), cut)
}

/// The abstract itself, cut at a sentence to [`NOTES_TOKENS`]: what a paper gets when the model
/// could not write its notes.
fn abstract_notes(abs: &str) -> String {
    let mut out = String::from("摘要（原文）：");
    for s in lc_core::text::sentences(abs) {
        if estimate_tokens(&out) + estimate_tokens(s) > NOTES_TOKENS {
            break;
        }
        out.push_str(s);
        out.push(' ');
    }
    out.trim_end().to_string()
}

fn notes_user(topic: &str, r: &Record) -> String {
    let abs = r.abstract_text.as_deref().unwrap_or("").trim();
    format!(
        "Paper under discussion in the meeting: {topic}\n\nTitle: {}\nAuthors: {}\nYear: {}\nVenue: {}\n\nAbstract:\n{abs}\n",
        r.title,
        r.authors.join(", "),
        r.year.map(|y| y.to_string()).unwrap_or_default(),
        r.venue.as_deref().unwrap_or("")
    )
}

/// The model's notes of one paper (as it replied).
async fn write_notes<'a>(models: &Models, topic: &str, p: &'a Paper) -> (&'a Paper, lc_core::Result<Value>) {
    let ask = Ask::new(NOTES_SYSTEM, notes_user(topic, &p.record)).json(notes_schema());
    (p, models.json(task::PREP_NOTES, &ask).await)
}

/// Stage `notes`. One model call for each picked paper, however many experts read it. A paper
/// whose call failed gets its abstract as the notes (and a warning); when every call failed the
/// stage fails, because then the model itself is the problem.
pub async fn notes(env: &Env<'_>, meeting_id: &str, r: &RankOut, progress: Progress<'_>) -> Result<NotesOut, StageError> {
    let meeting = load_meeting(env, meeting_id)?;
    let topic = if meeting.topic.title.is_empty() { meeting.topic.doc.clone() } else { meeting.topic.title.clone() };
    let mut out = NotesOut { full_text: false, ..Default::default() };
    let mut todo: Vec<&Paper> = Vec::new();
    for p in &r.papers {
        if p.record.abstract_text.as_deref().is_none_or(|a| a.trim().is_empty()) {
            out.warnings.push(format!("「{}」沒有摘要，寫不了筆記。", p.record.title));
        } else {
            todo.push(p);
        }
    }
    if !todo.is_empty() {
        out.warnings.push("筆記只依摘要寫成：PDF 的全文現在還讀不了。".into());
    }
    let mut calls: Vec<BoxFuture<'_, (&Paper, lc_core::Result<Value>)>> = Vec::new();
    for p in todo.iter().copied() {
        calls.push(Box::pin(write_notes(&env.deps.models, &topic, p)));
    }
    let mut stream = futures_util::stream::iter(calls).buffered(NOTES_PARALLEL);
    let (mut done, mut failed, mut chars) = (0usize, 0usize, 0u64);
    let mut last_error = None;
    while let Some((p, reply)) = stream.next().await {
        done += 1;
        let title = &p.record.title;
        match reply {
            Ok(v) => {
                chars += v.to_string().chars().count() as u64;
                let (text, cut) = render_notes(&v);
                if text.is_empty() {
                    out.notes.insert(p.key.clone(), abstract_notes(p.record.abstract_text.as_deref().unwrap_or("")));
                    out.warnings.push(format!("模型沒有給「{title}」任何筆記，改放摘要原文。"));
                } else {
                    if cut {
                        out.warnings.push(format!("「{title}」的筆記太長，只留前面 {NOTES_TOKENS} 以內。"));
                    }
                    out.notes.insert(p.key.clone(), text);
                }
            }
            Err(e) => {
                failed += 1;
                out.notes.insert(p.key.clone(), abstract_notes(p.record.abstract_text.as_deref().unwrap_or("")));
                out.warnings.push(format!("「{title}」的筆記沒有寫成（{e}），改放摘要原文。"));
                last_error = Some(e);
            }
        }
        progress(json!({ "notes": done, "chars": chars }));
    }
    if let (true, Some(e)) = (failed == todo.len() && !todo.is_empty(), last_error) {
        return Err(model_error("論文的筆記", &e));
    }
    if failed > 0 {
        progress(json!({ "failed": failed }));
    }
    Ok(out)
}

// ── stage 7: buffer ────────────────────────────────────

/// The paper as one text: its title, then every section title and paragraph, each paragraph
/// through `cut`.
fn paper_as(p: &PaperDoc, cut: impl Fn(&str) -> String) -> String {
    let mut s = String::new();
    let title = if p.title.is_empty() { &p.name } else { &p.title };
    s.push_str(&format!("# {title}\n"));
    for sec in &p.sections {
        s.push_str(&format!("\n## {}\n", sec.title));
        for para in &sec.paragraphs {
            s.push_str(&format!("\n{}\n", cut(para)));
        }
    }
    s
}

/// The first `k` sentences of a paragraph, with `…` when something was left out.
fn opening(para: &str, k: usize) -> String {
    let all = lc_core::text::sentences(para);
    if all.len() <= k { para.to_string() } else { format!("{} …", all[..k].join(" ")) }
}

/// The paper under discussion as a seat holds it, and how it was shortened to fit `limit`
/// estimated tokens: `None` = whole; `Some(k)` = the first `k` sentences of every paragraph, the
/// most that fits; `Some(0)` = even one sentence a paragraph does not fit, and that is what the
/// seat gets (its requests will be over the local model's size).
pub(super) fn paper_text(p: &PaperDoc, limit: usize) -> (String, Option<usize>) {
    let whole = paper_as(p, |para| para.to_string());
    if estimate_tokens(&whole) <= limit {
        return (whole, None);
    }
    for k in (1..=OPENING_SENTENCES).rev() {
        let cut = paper_as(p, |para| opening(para, k));
        if estimate_tokens(&cut) <= limit {
            return (cut, Some(k));
        }
    }
    (paper_as(p, |para| opening(para, 1)), Some(0))
}

/// `Authors (year). Title`, whichever of them is known.
fn cite_line(r: &Record) -> String {
    let mut who = r.authors.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    if r.authors.len() > 3 {
        who.push_str(" et al.");
    }
    match (who.is_empty(), r.year) {
        (false, Some(y)) => format!("{who} ({y}). {}", r.title),
        (false, None) => format!("{who}. {}", r.title),
        (true, Some(y)) => format!("({y}). {}", r.title),
        (true, None) => r.title.clone(),
    }
}

/// What one seat gets: its parts in order.
struct Plan {
    seat: String,
    parts: Vec<lc_core::BufferPart>,
}

/// Stage `buffer`: for every expert seat and the user-expert seat, the paper first, then one
/// `Prep` part for each paper of the seat while the seat holds at most [`SEAT_PREP_TOKENS`]. A
/// seat that already has a `Paper` part is left alone. The paper is read first; after that
/// nothing waits, so a stopped job never leaves a seat with half of its parts.
pub async fn buffer(env: &Env<'_>, meeting_id: &str, r: &RankOut, n: &NotesOut, progress: Progress<'_>) -> Result<BufferOut, StageError> {
    let meeting = load_meeting(env, meeting_id)?;
    let paper = load_paper(env, &meeting).await?;
    let (text, shortened) = paper_text(&paper, PAPER_TOKENS);
    let store_error = |e: lc_core::Error| StageError::new(500, format!("寫不進專家手上的資料（{e}）：請確認資料夾還在，再按繼續。"));
    let mut out = BufferOut::default();
    match shortened {
        None => {}
        Some(0) => out.warnings.push(format!("論文比專家一次能讀的長很多（上限 {PAPER_TOKENS}）：每段只留第一句還是放不下，專家的回答可能改由備用模型產生，會比較慢。")),
        Some(k) => out.warnings.push(format!("論文比專家一次能讀的長（上限 {PAPER_TOKENS}）：每段只留開頭 {k} 句。討論到的那一段，專家會讀到全文。")),
    }
    let mut plans: Vec<Plan> = Vec::new();
    for seat in meeting.seats.iter().filter(|s| matches!(s.role.kind, RoleKind::Expert | RoleKind::User)) {
        let held = env.deps.store.buffer(meeting_id, &seat.id).map_err(store_error)?;
        if held.iter().any(|p| p.source == BufferSource::Paper) {
            out.seats.push(SeatBuffer { seat: seat.id.clone(), state: "kept".into(), parts: 0, tokens: 0, left_out: vec![] });
            out.warnings.push(format!("「{}」手上已經有論文，沒有重做。", seat.role.name));
            continue;
        }
        let first = part(BufferSource::Paper, &text);
        let mut total = first.tokens;
        let mut parts = vec![first];
        let mut left_out: Vec<Left> = Vec::new();
        let picks = r.seats.iter().find(|s| s.seat == seat.id).map(|s| s.picks.as_slice()).unwrap_or(&[]);
        let mut full = total > SEAT_PREP_TOKENS && !picks.is_empty();
        if full {
            out.warnings.push(format!("「{}」光是論文就超過 {SEAT_PREP_TOKENS}，沒有放文獻的筆記。", seat.role.name));
        }
        for pick in picks {
            let Some(p) = r.paper(&pick.key) else { continue };
            let title = p.record.title.clone();
            if full {
                left_out.push(Left { title, reason: "放不下".into() });
                continue;
            }
            let Some(note) = n.notes.get(&pick.key) else {
                left_out.push(Left { title, reason: "沒有筆記".into() });
                continue;
            };
            let prep = part(BufferSource::Prep, &format!("{}\n{note}", cite_line(&p.record)));
            if total + prep.tokens > SEAT_PREP_TOKENS {
                full = true;
                left_out.push(Left { title, reason: "放不下".into() });
                continue;
            }
            total += prep.tokens;
            parts.push(prep);
        }
        let dropped = left_out.iter().filter(|l| l.reason == "放不下").count();
        if dropped > 0 {
            out.warnings.push(format!("「{}」手上放不下 {dropped} 篇（上限 {SEAT_PREP_TOKENS}），沒有交給它。", seat.role.name));
        }
        let missing = left_out.len() - dropped;
        if missing > 0 {
            out.warnings.push(format!("「{}」有 {missing} 篇沒有筆記，沒有交給它。", seat.role.name));
        }
        out.seats.push(SeatBuffer { seat: seat.id.clone(), state: "filled".into(), parts: parts.len() - 1, tokens: total, left_out });
        plans.push(Plan { seat: seat.id.clone(), parts });
    }
    for plan in &plans {
        for p in &plan.parts {
            env.deps.store.append_part(meeting_id, &plan.seat, p.clone()).map_err(store_error)?;
        }
    }
    let written: usize = out.seats.iter().map(|s| s.parts).sum();
    let experts_filled = out.seats.iter().filter(|s| s.state == "filled").count();
    progress(json!({ "seats": experts_filled, "parts": written }));
    Ok(out)
}
