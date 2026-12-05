//! Stage 8 of 會前閱讀: `briefs`. Every seat that speaks from the paper (an expert, the user
//! expert) gets a 文案 for every section of the paper, written ahead by its 背後靈 from everything
//! the seat has: the paper, the full-text notes of its literature, the figures. So when the
//! author scrolls to a section the seat already has what it speaks from, and a slow cloud model
//! never holds the meeting up. The author's 「如果RAG能有buffer，那也不用擔心雲端腦袋動太慢」.
//!
//! Seats run at the same time, a seat's sections one after another (each call reads the 文案 the
//! one before wrote). The stage goes on where it stopped: a section whose latest 文案 was written
//! from the section as it reads now is not written again, and one that changed is.

use super::types::*;
use super::{Env, Progress, load_meeting, load_paper};
use crate::desk::desk_lock;
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use lc_core::text::{self, part_stamp};
use lc_core::{Brief, BriefIn, Minutes, PaperSection, Picture, QueryState, RoleKind, Seat, SeatStatus};
use lore_jobs::StageError;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Seats whose 背後靈 write at the same time.
const SEATS_PARALLEL: usize = 4;

/// The seats that get a 文案 ahead: the experts and the user expert, in the meeting's order.
fn seats_of(m: &lc_core::Meeting) -> impl Iterator<Item = &Seat> {
    m.seats.iter().filter(|s| matches!(s.role.kind, RoleKind::Expert | RoleKind::User))
}

/// One seat's sections that still need a 文案, and how many it already has.
struct Plan<'a> {
    seat: &'a Seat,
    todo: Vec<&'a PaperSection>,
    kept: usize,
}

/// What one seat's run came to.
#[derive(Default)]
struct Run {
    written: usize,
    failed: usize,
    /// Calls of the 背後靈 that gave no 文案.
    refused: usize,
    /// Calls of the 背後靈 made.
    calls: usize,
    last_why: Option<String>,
    warnings: Vec<String>,
}

/// Everything the seats' runs share.
struct Shared<'a> {
    env: &'a Env<'a>,
    meeting: &'a lc_core::Meeting,
    paper: &'a lc_core::PaperDoc,
    /// The figures that could be had, by the path the paper names them with.
    figures: &'a BTreeMap<String, Picture>,
    total: usize,
    done: &'a AtomicUsize,
    progress: Progress<'a>,
}

fn store_failed(e: lc_core::Error) -> StageError {
    StageError::new(500, format!("讀不到專家手上的資料（{e}）：請確認資料夾還在，再按繼續。"))
}

/// The files of a section's figures, in the order the section has them, each once.
fn figures_of(s: &PaperSection) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for image in s.paragraphs.iter().filter_map(|p| text::block(p).image) {
        if !out.contains(&image) {
            out.push(image);
        }
    }
    out
}

/// Stage `briefs`. A call of the 背後靈 that gives no 文案 is a warning that names the seat, the
/// section and why; when every call gave none the stage fails, because then the model is the
/// problem; when some did, the job ends and the warnings say which.
pub async fn briefs(env: &Env<'_>, meeting_id: &str, progress: Progress<'_>) -> Result<BriefsOut, StageError> {
    let meeting = load_meeting(env, meeting_id)?;
    let paper = load_paper(env, &meeting).await?;
    let store = &env.deps.store;
    let sections: Vec<&PaperSection> = paper.sections.iter().filter(|s| !s.paragraphs.is_empty()).collect();
    let mut out = BriefsOut::default();

    let mut plans: Vec<Plan<'_>> = Vec::new();
    for seat in seats_of(&meeting) {
        let have = store.briefs(meeting_id, &seat.id).map_err(store_failed)?;
        // a 文案 stands when the section reads as it did and it was written with the seat's
        // material in hand: one the open meeting wrote before the literature arrived (the author
        // looked at the paper while the reading was still going) is written again
        let material = store.buffer(meeting_id, &seat.id).map_err(store_failed)?.into_iter().map(|p| p.at).max();
        let current = |s: &PaperSection| have.iter().any(|b| b.key == s.file && b.stamp == part_stamp(s) && material.as_ref().is_none_or(|at| b.at >= *at));
        let (kept, todo): (Vec<&PaperSection>, Vec<&PaperSection>) = sections.iter().copied().partition(|s| current(s));
        plans.push(Plan { seat, todo, kept: kept.len() });
    }
    let total: usize = plans.iter().map(|p| p.todo.len()).sum();
    progress(json!({ "briefs": 0, "of": total }));

    // the figures of the sections that will be written, each fetched once
    let mut figures: BTreeMap<String, Picture> = BTreeMap::new();
    let mut tried: Vec<String> = Vec::new();
    for section in sections.iter().filter(|s| plans.iter().any(|p| p.todo.iter().any(|t| t.file == s.file))) {
        for image in figures_of(section) {
            if tried.contains(&image) {
                continue;
            }
            tried.push(image.clone());
            match env.deps.paper.figure(&meeting.topic.doc, &image).await {
                Ok(pic) => {
                    figures.insert(image, pic);
                }
                Err(e) => out.warnings.push(format!("「{}」的圖 {image} 讀不到（{e}），這一節的資料沒有看到它。", section.title)),
            }
        }
    }

    let done = AtomicUsize::new(0);
    let shared = Shared { env, meeting: &meeting, paper: &paper, figures: &figures, total, done: &done, progress };
    let sh = &shared;
    let seats: Vec<BoxFuture<'_, Run>> = plans.iter().map(|plan| Box::pin(run_seat(sh, plan)) as BoxFuture<'_, Run>).collect();
    // the seats at the same time, their results in the meeting's order
    let runs: Vec<Run> = futures_util::stream::iter(seats).buffered(SEATS_PARALLEL).collect().await;

    let (mut refused, mut calls) = (0usize, 0usize);
    let mut last_why = None;
    for (plan, run) in plans.iter().zip(runs) {
        refused += run.refused;
        calls += run.calls;
        if run.last_why.is_some() {
            last_why = run.last_why.clone();
        }
        out.seats.push(SeatBriefs { seat: plan.seat.id.clone(), written: run.written, kept: plan.kept, failed: run.failed });
        out.warnings.extend(run.warnings);
    }
    if calls > 0 && refused == calls {
        let why = last_why.unwrap_or_else(|| "沒有說原因".into());
        return Err(StageError::new(503, format!("背後靈沒有寫成任何一節的資料（{why}）：請到 設定 → 模型 看一下，再按繼續。")));
    }
    Ok(out)
}

/// One seat: its sections one after another.
async fn run_seat(sh: &Shared<'_>, plan: &Plan<'_>) -> Run {
    let (env, seat) = (sh.env, plan.seat);
    let (id, store) = (sh.meeting.id.as_str(), &sh.env.deps.store);
    let name = &seat.role.name;
    let mut run = Run::default();
    for section in &plan.todo {
        let title = &section.title;
        let tick = || {
            let n = sh.done.fetch_add(1, Ordering::Relaxed) + 1;
            (sh.progress)(json!({ "briefs": n, "of": sh.total }));
        };
        // what the seat has now (an earlier section of this run may have written the overall one)
        let (have, library, queries) = match (store.briefs(id, &seat.id), store.buffer(id, &seat.id), store.queries(id)) {
            (Ok(h), Ok(l), Ok(q)) => (h, l, q),
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
                run.failed += 1;
                run.warnings.push(format!("「{name}」讀不到自己手上的資料，沒有寫「{title}」（{e}）。"));
                tick();
                continue;
            }
        };
        // the versions this call starts from: a newer one written meanwhile (the meeting is open
        // and a seat just spoke) is the one that stays
        let seen = Seen { part: version_of(&have, &section.file), overall: version_of(&have, Brief::OVERALL) };
        let pictures: Vec<(String, Picture)> = figures_of(section).into_iter().filter_map(|image| sh.figures.get(&image).map(|p| (image, p.clone()))).collect();
        let input = BriefIn {
            meeting: sh.meeting.clone(),
            seat: seat.clone(),
            paper: sh.paper.clone(),
            part: section.file.clone(),
            view: None,
            library,
            pictures,
            brief: have.iter().find(|b| b.key == section.file).cloned(),
            overall: have.iter().find(|b| b.key == Brief::OVERALL).cloned(),
            minutes: Minutes::default(),
            log: Vec::new(),
            exchange: Vec::new(),
            queries: queries.into_iter().filter(|q| q.seat == seat.id && q.state != QueryState::Failed).collect(),
            before: SeatStatus::new(&seat.id),
        };
        let out = env.deps.ghost.brief(input).await;
        run.calls += 1;
        for note in &out.notes {
            run.warnings.push(format!("「{name}」的背後靈寫「{title}」時：{note}"));
        }
        let brief = out.brief.as_deref().map(str::trim).filter(|t| !t.is_empty());
        match brief {
            Some(text) => match keep(env, id, &seat.id, section, sh.paper, text, &out, seen) {
                Ok(()) => run.written += 1,
                Err(e) => {
                    run.failed += 1;
                    run.warnings.push(format!("「{name}」的「{title}」資料寫好了，但寫不進去（{e}）。"));
                }
            },
            None => {
                let why = out.why.clone().unwrap_or_else(|| "沒有回答".into());
                run.failed += 1;
                run.refused += 1;
                run.warnings.push(format!("「{name}」的背後靈沒有寫成「{title}」的資料：{why}"));
                run.last_why = Some(why);
                // what came with it besides the 文案 is kept all the same
                if let Err(e) = keep_rest(env, id, &seat.id, sh.paper, &out, seen) {
                    run.warnings.push(format!("「{name}」的背後靈留下的問題寫不進去（{e}）。"));
                }
            }
        }
        tick();
    }
    run
}

/// The versions of a seat's 文案 (a section's, the whole paper's) a call started from.
#[derive(Clone, Copy)]
struct Seen {
    part: Option<u32>,
    overall: Option<u32>,
}

fn version_of(briefs: &[Brief], key: &str) -> Option<u32> {
    briefs.iter().filter(|b| b.key == key).map(|b| b.version).max()
}

/// Whether the 文案 `key` got a newer version than the one a call started from. The reading
/// writes ahead with no exchange in hand; the meeting, when it is already open, writes after one.
/// The meeting's is the better one, so the reading's does not go on top of it.
fn overtaken(env: &Env<'_>, id: &str, seat: &str, key: &str, from: Option<u32>) -> lc_core::Result<bool> {
    Ok(version_of(&env.deps.store.briefs(id, seat)?, key) > from)
}

/// A 文案 of a section, and what came with it.
#[allow(clippy::too_many_arguments)]
fn keep(env: &Env<'_>, id: &str, seat: &str, section: &PaperSection, paper: &lc_core::PaperDoc, text: &str, out: &lc_core::BriefOut, seen: Seen) -> lc_core::Result<()> {
    {
        // judged and written under the one lock: a version the meeting writes is either seen
        // here or comes after this one
        let _held = desk_lock();
        if !overtaken(env, id, seat, &section.file, seen.part)? {
            env.deps.store.put_brief(id, seat, Brief::new(section.file.clone(), text, part_stamp(section), 0))?;
        }
    }
    keep_rest(env, id, seat, paper, out, seen)
}

/// The whole-paper 文案 and the questions for the search person that came with a call.
fn keep_rest(env: &Env<'_>, id: &str, seat: &str, paper: &lc_core::PaperDoc, out: &lc_core::BriefOut, seen: Seen) -> lc_core::Result<()> {
    let store = &env.deps.store;
    // each part judged and written under the one lock
    let _held = desk_lock();
    if let Some(overall) = out.overall.as_deref().map(str::trim).filter(|t| !t.is_empty())
        && !overtaken(env, id, seat, Brief::OVERALL, seen.overall)?
    {
        store.put_brief(id, seat, Brief::new(Brief::OVERALL, overall, text::paper_stamp(paper), 0))?;
    }
    if out.queries.is_empty() {
        return Ok(());
    }
    let mut known: Vec<String> = store.queries(id)?.into_iter().filter(|q| q.seat == seat && q.state != QueryState::Failed).map(|q| text::norm(&q.question)).collect();
    for question in &out.queries {
        let key = text::norm(question);
        if key.is_empty() || known.contains(&key) {
            continue;
        }
        known.push(key.clone());
        store.put_query(id, &lc_core::Query { id: text::new_id("q"), seat: seat.to_string(), question: key, state: QueryState::Open, answer: String::new(), sources: Vec::new(), at: text::now() })?;
    }
    Ok(())
}
