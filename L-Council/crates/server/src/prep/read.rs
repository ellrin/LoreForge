//! Stages 6 and 7 of 會前閱讀: `notes` (a model reads the full text of each downloaded paper and
//! writes what a seat's 背後靈 needs from it; a paper without a readable file gets notes from its
//! abstract, and the job says so) and `buffer` (each expert seat's material: the notes of the
//! papers it picked, one `Prep` part each, for its 背後靈 to read).

use super::types::*;
use super::{Env, Progress, experts, load_meeting, model_error};
use crate::PrepDeps;
use crate::llm::{Ask, task};
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use lc_core::buffer::part;
use lc_core::text::estimate_tokens;
use lc_core::{BufferSource, LIBRARY_TOKENS};
use lore_jobs::StageError;
use lore_research::Record;
use serde_json::{Value, json};
use std::path::PathBuf;

/// One paper's notes, in estimated tokens, at most.
pub const NOTES_TOKENS: usize = 3_000;
/// The full text of one paper given to the model, in estimated tokens, at most. Cut at a page
/// break. The task's context is 180,000 and the estimate runs low for English and LaTeX.
pub const FULLTEXT_TOKENS: usize = 120_000;
/// Notes written at the same time.
const NOTES_PARALLEL: usize = 4;

// ── stage 6: notes ─────────────────────────────────────

/// What the notes of a paper hold: the field of the model's reply and its label in the notes.
type Fields = [(&'static str, &'static str)];

/// From an abstract.
const ABSTRACT_FIELDS: &Fields = &[("claims", "主張"), ("numbers", "數字"), ("methods", "方法"), ("limits", "限制")];
/// From the full text: the same four lists, and what a discussion needs from a whole paper. In
/// the order they are kept when the notes are cut to [`NOTES_TOKENS`].
const FULL_FIELDS: &Fields = &[("claims", "主張"), ("results", "結果"), ("numbers", "數字"), ("methods", "方法"), ("limits", "限制"), ("definitions", "定義"), ("figures", "圖表")];

const ABSTRACT_SYSTEM: &str = "You write notes for a domain expert who will speak about a paper in a meeting. \
Use only the title, authors, venue, year and abstract given; do not add facts, numbers or claims that are not there. \
Reply with JSON only: {\"claims\": [...], \"numbers\": [...], \"methods\": [...], \"limits\": [...]}. \
claims: what the paper claims or finds. numbers: the figures, sizes and quantities it states. methods: how it was done. limits: what it says it cannot do, or what the abstract leaves open. \
Each item is one short sentence in Traditional Chinese (繁體中文); keep names, terms and numbers as the abstract writes them. \
Leave a list empty when the abstract says nothing about it. In all about 150 words.";

const FULL_SYSTEM: &str = "You write notes of a paper for the cloud-side assistant of a domain expert who will discuss it in a meeting. \
The notes are all that assistant will know of this paper. Use only the full text given; do not add facts, numbers, definitions or claims that are not in it. \
Reply with JSON only: {\"claims\": [...], \"results\": [...], \"numbers\": [...], \"methods\": [...], \"limits\": [...], \"definitions\": [...], \"figures\": [...]}. \
claims: what the paper claims or finds. results: the key results, each with its numbers and the conditions they hold under. numbers: other figures, sizes and quantities it states. methods: how it was done. limits: what it says it cannot do, or leaves open. \
definitions: the terms and symbols it defines, with its own definition. figures: the figures and tables worth citing, by their number in this paper (as 「圖 3」 or 「表 2」), and what each shows. \
Each item is one short sentence in Traditional Chinese (繁體中文); keep names, terms, symbols and numbers exactly as the paper writes them. \
Leave a list empty when the paper says nothing about it. In all at most about 2,000 Chinese characters.";

fn notes_schema(fields: &Fields) -> Value {
    let list = json!({"type": "array", "items": {"type": "string"}});
    let props: serde_json::Map<String, Value> = fields.iter().map(|(f, _)| (f.to_string(), list.clone())).collect();
    json!({"type": "object", "properties": props, "required": fields.iter().map(|(f, _)| *f).collect::<Vec<_>>()})
}

/// The notes of a reply as the text of a buffer part, and whether it had to be cut to
/// [`NOTES_TOKENS`]. Empty when the reply says nothing in any of its lists. A list the reply
/// leaves empty says `none` after its label.
fn render_notes(v: &Value, fields: &Fields, none: &str) -> (String, bool) {
    let has = |field: &str| v[field].as_array().into_iter().flatten().filter_map(Value::as_str).any(|s| !s.trim().is_empty());
    if !fields.iter().any(|(f, _)| has(f)) {
        return (String::new(), false);
    }
    let mut out = String::new();
    let mut cut = false;
    for (field, label) in fields {
        let items: Vec<&str> = v[*field].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).collect();
        let head = format!("{label}：");
        if items.is_empty() {
            let line = format!("{head}{none}\n");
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

/// The text at most `limit` estimated tokens long, ending at a page break (`\n\n`), and whether
/// something was cut. When even the first page is longer than `limit` it is cut at a character,
/// so that the limit always holds.
pub(super) fn cut_at_page(text: &str, limit: usize) -> (String, bool) {
    if estimate_tokens(text) <= limit {
        return (text.to_string(), false);
    }
    // the same count as `estimate_tokens`, kept running: four ASCII characters a token, any other one
    let cost = |c: char, ascii: &mut usize, other: &mut usize| {
        if c.is_ascii() {
            *ascii += 1;
        } else {
            *other += 1;
        }
    };
    let tokens = |ascii: usize, other: usize| ascii.div_ceil(4) + other;
    let (mut ascii, mut other) = (0usize, 0usize);
    let mut end = 0usize;
    for (i, page) in text.split("\n\n").enumerate() {
        let (mut a, mut o) = (ascii, other);
        if i > 0 {
            "\n\n".chars().for_each(|c| cost(c, &mut a, &mut o));
        }
        page.chars().for_each(|c| cost(c, &mut a, &mut o));
        if tokens(a, o) > limit {
            break;
        }
        (ascii, other) = (a, o);
        end += (if i > 0 { 2 } else { 0 }) + page.len();
    }
    if end > 0 {
        return (text[..end].to_string(), true);
    }
    // not even the first page fits
    let (mut ascii, mut other) = (0usize, 0usize);
    let mut end = 0usize;
    for (i, c) in text.char_indices() {
        cost(c, &mut ascii, &mut other);
        if tokens(ascii, other) > limit {
            break;
        }
        end = i + c.len_utf8();
    }
    (text[..end].to_string(), true)
}

fn authors_line(r: &Record) -> String {
    format!("Title: {}\nAuthors: {}\nYear: {}\nVenue: {}\n", r.title, r.authors.join(", "), r.year.map(|y| y.to_string()).unwrap_or_default(), r.venue.as_deref().unwrap_or(""))
}

fn abstract_user(topic: &str, r: &Record) -> String {
    let abs = r.abstract_text.as_deref().unwrap_or("").trim();
    format!("Paper under discussion in the meeting: {topic}\n\n{}\nAbstract:\n{abs}\n", authors_line(r))
}

fn full_user(topic: &str, r: &Record, text: &str) -> String {
    format!("Paper under discussion in the meeting: {topic}\n\n{}\nFull text:\n{text}\n", authors_line(r))
}

/// The whole text of a downloaded PDF, read off the async threads. `Err` = why there is none.
async fn read_full(deps: &PrepDeps, path: PathBuf) -> Result<String, String> {
    if !path.is_file() {
        return Err("檔案不見了，請重新下載".into());
    }
    let read = deps.fulltext.clone();
    match tokio::task::spawn_blocking(move || read(&path)).await {
        Ok(Ok(t)) if t.trim().is_empty() => Err("沒有文字（可能是掃描檔）".into()),
        Ok(r) => r,
        Err(_) => Err("讀取被中斷了".into()),
    }
}

/// What a paper's notes were written from.
enum Basis {
    /// The full text; `cut` = it was longer than [`FULLTEXT_TOKENS`].
    Full { cut: bool },
    /// The abstract, because the full text could not be had (`why`).
    Abstract { why: String },
    /// Neither an abstract nor a text: no call was made.
    Nothing { why: String },
}

/// One paper after its call: what it was based on and the model's reply (as it came).
struct Written<'a> {
    paper: &'a Paper,
    basis: Basis,
    reply: Option<lc_core::Result<Value>>,
}

/// The model's notes of one paper. `file` = its downloaded PDF, or why there is none.
async fn write_notes<'a>(deps: &PrepDeps, topic: &str, p: &'a Paper, file: Result<PathBuf, String>) -> Written<'a> {
    let full = match file {
        Ok(path) => read_full(deps, path).await,
        Err(why) => Err(why),
    };
    match full {
        Ok(text) => {
            let (body, cut) = cut_at_page(&text, FULLTEXT_TOKENS);
            let ask = Ask::new(FULL_SYSTEM, full_user(topic, &p.record, &body)).json(notes_schema(FULL_FIELDS));
            Written { paper: p, basis: Basis::Full { cut }, reply: Some(deps.models.json(task::PREP_NOTES, &ask).await) }
        }
        Err(why) if p.record.abstract_text.as_deref().is_none_or(|a| a.trim().is_empty()) => Written { paper: p, basis: Basis::Nothing { why }, reply: None },
        Err(why) => {
            let ask = Ask::new(ABSTRACT_SYSTEM, abstract_user(topic, &p.record)).json(notes_schema(ABSTRACT_FIELDS));
            Written { paper: p, basis: Basis::Abstract { why }, reply: Some(deps.models.json(task::PREP_NOTES, &ask).await) }
        }
    }
}

/// Stage `notes`. One model call for each picked paper, however many experts read it; from its
/// full text when it was downloaded and can be read, else from its abstract (and the job says
/// why). A paper whose call failed gets its abstract as the notes (and a warning); when every
/// call failed the stage fails, because then the model itself is the problem.
pub async fn notes(env: &Env<'_>, meeting_id: &str, r: &RankOut, d: &DownloadOut, progress: Progress<'_>) -> Result<NotesOut, StageError> {
    let meeting = load_meeting(env, meeting_id)?;
    let topic = if meeting.topic.title.is_empty() { meeting.topic.doc.clone() } else { meeting.topic.title.clone() };
    let mut out = NotesOut::default();
    let file_of = |p: &Paper| -> Result<PathBuf, String> {
        match d.files.get(&p.key) {
            Some(path) => Ok(PathBuf::from(path)),
            None => Err(d.missing.iter().find(|m| m.key == p.key).map(|m| m.reason.clone()).unwrap_or_else(|| "沒有下載".into())),
        }
    };
    let mut calls: Vec<BoxFuture<'_, Written<'_>>> = Vec::new();
    for p in &r.papers {
        calls.push(Box::pin(write_notes(env.deps, &topic, p, file_of(p))));
    }
    let mut stream = futures_util::stream::iter(calls).buffered(NOTES_PARALLEL);
    let (mut done, mut calls, mut failed, mut chars) = (0usize, 0usize, 0usize, 0u64);
    let mut last_error = None;
    while let Some(w) = stream.next().await {
        done += 1;
        let (p, title) = (w.paper, w.paper.record.title.as_str());
        let abs = p.record.abstract_text.as_deref().unwrap_or("").trim();
        let full = matches!(w.basis, Basis::Full { .. });
        match &w.basis {
            Basis::Nothing { why } => out.warnings.push(format!("「{title}」沒有摘要，也讀不到全文（{why}），寫不了筆記。")),
            Basis::Abstract { why } => out.warnings.push(format!("「{title}」讀不到全文（{why}），筆記只依摘要。")),
            Basis::Full { cut: true } => out.warnings.push(format!("「{title}」的全文太長，只給模型前面的部分（上限 {FULLTEXT_TOKENS}）。")),
            Basis::Full { cut: false } => {}
        }
        if let Some(reply) = w.reply {
            calls += 1;
            // what this paper gets when the model's notes cannot be used: its abstract, if it has one
            let instead = |out: &mut NotesOut, said: String| match abs.is_empty() {
                false => {
                    out.notes.insert(p.key.clone(), abstract_notes(abs));
                    out.warnings.push(format!("{said}，改放摘要原文。"));
                }
                true => out.warnings.push(format!("{said}，也沒有摘要可放。")),
            };
            match reply {
                Ok(v) => {
                    chars += v.to_string().chars().count() as u64;
                    let (fields, none) = if full { (FULL_FIELDS, "全文沒有提到") } else { (ABSTRACT_FIELDS, "摘要沒有提到") };
                    let (text, cut) = render_notes(&v, fields, none);
                    if text.is_empty() {
                        instead(&mut out, format!("模型沒有給「{title}」任何筆記"));
                    } else {
                        if cut {
                            out.warnings.push(format!("「{title}」的筆記太長，只留前面 {NOTES_TOKENS} 以內。"));
                        }
                        out.notes.insert(p.key.clone(), text);
                        if full {
                            out.from_full.push(p.key.clone());
                        }
                    }
                }
                Err(e) => {
                    failed += 1;
                    instead(&mut out, format!("「{title}」的筆記沒有寫成（{e}）"));
                    last_error = Some(e);
                }
            }
        }
        progress(json!({ "notes": done, "chars": chars }));
    }
    if let (true, Some(e)) = (calls > 0 && failed == calls, last_error) {
        return Err(model_error("論文的筆記", &e));
    }
    if failed > 0 {
        progress(json!({ "failed": failed }));
    }
    out.full_text = !out.from_full.is_empty();
    Ok(out)
}

// ── stage 7: buffer ────────────────────────────────────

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

/// Appends a seat's parts, unless it already holds a `Prep` part (an earlier run did this): a
/// resumed job never doubles them. Read and written under the one lock every writer of a seat's
/// material takes; `true` = written.
fn hand_over(env: &Env<'_>, meeting_id: &str, seat: &str, parts: &[lc_core::BufferPart]) -> lc_core::Result<bool> {
    let _held = crate::desk::desk_lock();
    if env.deps.store.buffer(meeting_id, seat)?.iter().any(|p| p.source == BufferSource::Prep) {
        return Ok(false);
    }
    for p in parts {
        env.deps.store.append_part(meeting_id, seat, p.clone())?;
    }
    Ok(true)
}

/// Stage `buffer`: what each expert seat's 背後靈 reads of its literature. For every expert seat,
/// one `Prep` part for each paper it picked (the citation and the notes), in the order picked,
/// while the seat holds at most [`LIBRARY_TOKENS`]; what does not fit is left out and listed. A
/// seat that already has a `Prep` part is left alone. The paper itself is not a part: the 背後靈
/// is given the paper. The user expert's seat gets nothing here.
pub async fn buffer(env: &Env<'_>, meeting_id: &str, r: &RankOut, n: &NotesOut, progress: Progress<'_>) -> Result<BufferOut, StageError> {
    let meeting = load_meeting(env, meeting_id)?;
    let store_error = |e: lc_core::Error| StageError::new(500, format!("寫不進專家手上的資料（{e}）：請確認資料夾還在，再按繼續。"));
    let mut out = BufferOut::default();
    for seat in experts(&meeting) {
        let name = &seat.role.name;
        let picks = r.seats.iter().find(|s| s.seat == seat.id).map(|s| s.picks.as_slice()).unwrap_or(&[]);
        let mut parts: Vec<lc_core::BufferPart> = Vec::new();
        let mut left_out: Vec<Left> = Vec::new();
        let (mut total, mut full) = (0usize, false);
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
            if total + prep.tokens > LIBRARY_TOKENS {
                full = true;
                left_out.push(Left { title, reason: "放不下".into() });
                continue;
            }
            total += prep.tokens;
            parts.push(prep);
        }
        if !hand_over(env, meeting_id, &seat.id, &parts).map_err(store_error)? {
            out.seats.push(SeatBuffer { seat: seat.id.clone(), state: "kept".into(), parts: 0, tokens: 0, left_out: vec![] });
            out.warnings.push(format!("「{name}」手上已經有文獻的筆記，沒有重做。"));
            continue;
        }
        let dropped = left_out.iter().filter(|l| l.reason == "放不下").count();
        if dropped > 0 {
            out.warnings.push(format!("「{name}」的背後靈放不下 {dropped} 篇（上限 {LIBRARY_TOKENS}），沒有交給它。"));
        }
        let missing = left_out.len() - dropped;
        if missing > 0 {
            out.warnings.push(format!("「{name}」有 {missing} 篇沒有筆記，沒有交給它。"));
        }
        out.seats.push(SeatBuffer { seat: seat.id.clone(), state: "filled".into(), parts: parts.len(), tokens: total, left_out });
    }
    let written: usize = out.seats.iter().map(|s| s.parts).sum();
    let experts_filled = out.seats.iter().filter(|s| s.state == "filled").count();
    progress(json!({ "seats": experts_filled, "parts": written }));
    Ok(out)
}
