//! Package F: 會前閱讀, a `lore-jobs` job (docs/l-council.md §0d, §1, §2 rows 7–8): search words
//! per expert → find papers → rank → download → hand to L-Reader → notes from the full text →
//! each expert's material → each seat's 文案 for every section, written ahead by its 背後靈.
//! The cloud reads everything and writes; the seat's local model reads only the 文案 (the author's
//! 「給雲端模型讀當然讀全文，只是他給地端的rag檔案要整理過」). Every stage can be resumed; what
//! could not be found, downloaded, read or written is listed in the job, never dropped silently.
//!
//! The stages, in order: `queries` (search strings per expert), `find`, `rank`, `download`,
//! `reader` (L-Reader's library), `notes` (one model call for each picked paper, from its PDF's
//! full text through [`crate::PrepDeps::fulltext`], else from its abstract; and one for each file
//! the author gave, from its text through [`crate::PrepDeps::content_text`]), `buffer` (for each
//! expert seat one `Prep` part for each file and each paper it picked: what its 背後靈 reads
//! besides the paper itself), `briefs` (for each expert and the user expert, a 文案 for every
//! section and one for the whole paper, by [`lc_core::Ghost::brief`]; a section already written
//! from the paper as it reads now is not written again).
//!
//! A meeting may have no document ([`lc_core::Meeting::has_document`]): the room then reads the
//! 議題 as a paper of one section, the stages work as they do, and nothing they say or ask a model
//! calls it a paper (論文): the search strings come from the 議題 and the titles of the files, and
//! the job's lines say 議題. The files the author gave ([`lc_core::Content`]) join the table at
//! `notes` and `buffer` and not before: each one with text gets notes from its whole text and goes
//! first in every expert seat's buffer, exactly like the literature; `reader` never sees them.
//!
//! Frozen: [`pipeline`]. The job's params are `{"meeting": "<id>"}`.
//!
//! Layout: `types.rs` (what each stage's checkpoint holds), `search.rs` (queries, find, rank),
//! `fetch.rs` (download, reader), `read.rs` (notes, buffer), `briefs.rs` (briefs). Each stage is
//! a plain async fn over typed input and output; this file adapts them to the job, and shows the
//! job's result.
//!
//! What the page gets besides the stage list ([`Pipeline::decorate`], so it is in `GET
//! /api/jobs/{id}` while the job runs and after it):
//!
//! ```text
//! counts: {found, downloaded, missing, given, briefs}
//!                                                   given = files the author gave whose notes were written
//!                                                   briefs = 文案 written for sections
//! result: {missing: [{title, reason}], waiting: [{title, path}], offline,
//!          full_text (some notes come from a full text),
//!          lines: [one Traditional Chinese line each]}
//! stage `briefs` progress: {briefs: done, of: total}
//! ```

mod briefs;
mod fetch;
mod read;
mod search;
mod types;

#[cfg(test)]
mod tests;

use crate::PrepDeps;
use lc_core::{Meeting, PaperDoc, RoleKind, Seat};
use lore_jobs::{Job, Pipeline, StageCx, StageError, StageFuture, StageSpec};
use lore_research::Config;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;
use types::*;

pub const QUERIES: &str = "queries";
pub const FIND: &str = "find";
pub const RANK: &str = "rank";
pub const DOWNLOAD: &str = "download";
pub const READER: &str = "reader";
pub const NOTES: &str = "notes";
pub const BUFFER: &str = "buffer";
pub const BRIEFS: &str = "briefs";

const STAGES: &[StageSpec] = &[
    StageSpec { id: QUERIES, label: "擬搜尋用語", model: true, wait: false },
    StageSpec { id: FIND, label: "找論文", model: false, wait: false },
    StageSpec { id: RANK, label: "挑要讀的", model: true, wait: false },
    StageSpec { id: DOWNLOAD, label: "下載", model: false, wait: false },
    StageSpec { id: READER, label: "放進 L-Reader", model: false, wait: false },
    StageSpec { id: NOTES, label: "寫筆記", model: true, wait: false },
    StageSpec { id: BUFFER, label: "交給背後靈", model: false, wait: false },
    StageSpec { id: BRIEFS, label: "寫每一節的資料", model: true, wait: false },
];

struct Prep {
    deps: PrepDeps,
    /// How lore-research talks to the sources (pauses, retries); tests give no pauses.
    cfg: Config,
}

/// lore-research as 會前閱讀 uses it: the shared pauses of each source, but a rate limit is not
/// waited out for long (one retry, short waits): the meeting should not sit behind it.
fn research_config() -> Config {
    let mut cfg = Config::default();
    cfg.retries = cfg.retries.min(1);
    cfg.pace.max_wait = cfg.pace.max_wait.min(Duration::from_secs(8));
    cfg
}

/// What a stage works with.
pub(crate) struct Env<'a> {
    pub deps: &'a PrepDeps,
    pub cfg: &'a Config,
}

/// A stage tells the job how far it is: `{"chars": n}` for a model stage, anything else is a count.
pub(crate) type Progress<'a> = &'a (dyn Fn(Value) + Send + Sync);

/// The expert seats of a meeting, in its order.
pub(crate) fn experts(m: &Meeting) -> impl Iterator<Item = &Seat> {
    m.seats.iter().filter(|s| s.role.kind == RoleKind::Expert)
}

/// What an expert is an expert of: its field, else its name.
pub(crate) fn field_of(s: &Seat) -> String {
    if s.field.trim().is_empty() { s.role.name.clone() } else { s.field.trim().to_string() }
}

pub(crate) fn load_meeting(env: &Env<'_>, id: &str) -> Result<Meeting, StageError> {
    env.deps.store.meeting(id).map_err(|e| StageError::new(404, format!("讀不到這場會議（{e}）：請回到首頁重新開會。")))
}

/// What the room reads as the paper: L-Paper's paper, or in a meeting without a document the
/// 議題 as a paper of one section. The error of a paper that cannot be read says to open
/// L-Paper; a meeting without a document has no L-Paper to open.
pub(crate) async fn load_paper(env: &Env<'_>, m: &Meeting) -> Result<PaperDoc, StageError> {
    env.deps.paper.read(&m.topic.doc).await.map_err(|e| {
        if m.has_document() {
            StageError::new(503, format!("讀不到論文「{}」（{e}）：請先打開 L-Paper，再按繼續。", m.topic.doc))
        } else {
            StageError::new(503, format!("讀不到這場會議的議題（{e}）：請回到首頁重新開會。"))
        }
    })
}

/// How much of the 議題 of a meeting without a document goes into one line of a prompt.
pub(crate) const TOPIC_CHARS: usize = 600;

/// The 議題 in the author's own words (the title when there are none), cut to `limit` characters.
pub(crate) fn topic_text(m: &Meeting, limit: usize) -> String {
    let purpose = m.purpose.trim();
    let text = if purpose.is_empty() { m.topic.title.trim() } else { purpose };
    text.chars().take(limit).collect()
}

/// The line of a prompt that says what the meeting is about: the paper under discussion
/// (`paper_label` is what that line starts with), or in a meeting without a document the 議題.
pub(crate) fn about(m: &Meeting, paper_label: &str) -> String {
    if m.has_document() {
        let topic = if m.topic.title.is_empty() { &m.topic.doc } else { &m.topic.title };
        format!("{paper_label}: {topic}")
    } else {
        format!("Topic of the meeting: {}", topic_text(m, TOPIC_CHARS))
    }
}

pub(crate) fn model_error(what: &str, e: &lc_core::Error) -> StageError {
    StageError::new(503, format!("{what}沒有成功（{e}）：請到 設定 → 模型 看一下，再按繼續。"))
}

fn meeting_id(cx: &StageCx) -> Result<String, StageError> {
    cx.params()["meeting"].as_str().filter(|s| !s.is_empty()).map(String::from).ok_or_else(|| StageError::new(400, "這個工作沒有指定是哪場會議：請重新開會。"))
}

fn input<T: DeserializeOwned>(cx: &StageCx, stage: &str) -> Result<T, StageError> {
    serde_json::from_value(cx.output(stage)?).map_err(|e| StageError::new(500, format!("「{stage}」的結果讀不懂（{e}）：請從這一步重做。")))
}

fn output<T: Serialize>(v: &T) -> Result<Value, StageError> {
    serde_json::to_value(v).map_err(|e| StageError::new(500, e.to_string()))
}

impl Prep {
    async fn stage(&self, cx: &StageCx, stage: &'static str) -> Result<Value, StageError> {
        let env = Env { deps: &self.deps, cfg: &self.cfg };
        let meeting = meeting_id(cx)?;
        let progress = |v: Value| {
            let mut v = v;
            if let Value::Object(m) = &mut v
                && let Some(n) = m.remove("chars").and_then(|n| n.as_u64())
            {
                cx.chars(n);
            }
            if v.as_object().is_some_and(|m| !m.is_empty()) {
                cx.counts(v);
            }
        };
        match stage {
            QUERIES => output(&search::queries(&env, &meeting, &progress).await?),
            FIND => output(&search::find(&env, &input::<QueriesOut>(cx, QUERIES)?, &progress).await?),
            RANK => output(&search::rank(&env, &meeting, &input::<FindOut>(cx, FIND)?, &progress).await?),
            DOWNLOAD => output(&fetch::download(&env, &input::<RankOut>(cx, RANK)?, &progress).await),
            READER => output(&fetch::reader(&env, &input::<DownloadOut>(cx, DOWNLOAD)?, &input::<RankOut>(cx, RANK)?, &progress).await),
            NOTES => output(&read::notes(&env, &meeting, &input::<RankOut>(cx, RANK)?, &input::<DownloadOut>(cx, DOWNLOAD)?, &progress).await?),
            BUFFER => output(&read::buffer(&env, &meeting, &input::<RankOut>(cx, RANK)?, &input::<NotesOut>(cx, NOTES)?, &progress).await?),
            BRIEFS => output(&briefs::briefs(&env, &meeting, &progress).await?),
            other => Err(StageError::new(500, format!("會前閱讀沒有這個階段：{other}"))),
        }
    }
}

impl Pipeline for Prep {
    fn stages(&self) -> &'static [StageSpec] {
        STAGES
    }
    fn run<'a>(&'a self, cx: &'a StageCx, stage: &'static str) -> StageFuture<'a> {
        Box::pin(self.stage(cx, stage))
    }
    fn decorate(&self, job: &Job, snap: &mut Map<String, Value>) {
        let (counts, result) = result_of(job);
        snap.insert("counts".into(), counts);
        snap.insert("result".into(), result);
    }
}

/// The job as the author reads it, from the checkpoints there are (a job that is still running
/// or failed shows what its finished stages know).
fn result_of(job: &Job) -> (Value, Value) {
    fn get<T: DeserializeOwned>(job: &Job, stage: &str) -> Option<T> {
        serde_json::from_value(job.output(stage)?).ok()
    }
    let queries: Option<QueriesOut> = get(job, QUERIES);
    let find: Option<FindOut> = get(job, FIND);
    let rank: Option<RankOut> = get(job, RANK);
    let download: Option<DownloadOut> = get(job, DOWNLOAD);
    let reader: Option<ReaderOut> = get(job, READER);
    let notes: Option<NotesOut> = get(job, NOTES);
    let buffer: Option<BufferOut> = get(job, BUFFER);
    let briefs: Option<BriefsOut> = get(job, BRIEFS);

    let mut lines: Vec<String> = Vec::new();
    lines.extend(queries.iter().flat_map(|o| o.warnings.clone()));
    lines.extend(find.iter().flat_map(|o| o.warnings.clone()));
    lines.extend(rank.iter().flat_map(|o| o.warnings.clone()));
    if let Some(d) = &download {
        if !d.missing.is_empty() {
            lines.push(format!("有 {} 篇沒有下載，只讀得到它們的摘要。", d.missing.len()));
        }
        lines.extend(d.warnings.clone());
    }
    lines.extend(reader.iter().flat_map(|o| o.warnings.clone()));
    if let Some(n) = &notes {
        let full = n.from_full.len();
        // the author's files are neither: they are always read whole, and counted apart (`given`)
        let abstract_only = n.notes.keys().filter(|k| !n.from_full.contains(k) && !n.given.contains(k)).count();
        if full + abstract_only > 0 {
            lines.push(format!("{full} 篇依全文寫了筆記，{abstract_only} 篇只有摘要。"));
        }
        lines.extend(n.warnings.clone());
    }
    lines.extend(buffer.iter().flat_map(|o| o.warnings.clone()));
    lines.extend(briefs.iter().flat_map(|o| o.warnings.clone()));
    let offline = find.as_ref().is_some_and(|f| f.offline) || download.as_ref().is_some_and(|d| d.offline);
    // no literature reached any seat that was filled now: their 背後靈 read the paper (or, in a
    // meeting without a document, the 議題) and the author's files only. In a meeting about a
    // paper the files are not counted here: there it is said only when nothing at all was handed over.
    if let Some(b) = &buffer {
        let skipped_search = b.no_document && b.files > 0 && queries.as_ref().is_some_and(|q| q.seats.is_empty());
        let filled: Vec<&SeatBuffer> = b.seats.iter().filter(|s| s.state == "filled").collect();
        let bare = |s: &&SeatBuffer| if b.no_document { s.parts == s.given } else { s.parts == 0 };
        if !skipped_search && !filled.is_empty() && filled.iter().all(bare) {
            let read = match (b.no_document, b.files > 0) {
                (false, _) => "論文本身",
                (true, true) => "議題與你給的檔案",
                (true, false) => "議題",
            };
            lines.push(format!("{}背後靈只讀了{read}。", if offline { "沒有網路：" } else { "沒有可讀的文獻：" }));
        }
    }

    let counts = json!({
        "found": find.as_ref().map_or(0, |f| f.papers.len()),
        "downloaded": download.as_ref().map_or(0, |d| d.files.len()),
        "missing": download.as_ref().map_or(0, |d| d.missing.len()),
        "given": notes.as_ref().map_or(0, |n| n.given.len()),
        "briefs": briefs.as_ref().map_or(0, |b| b.seats.iter().map(|s| s.written).sum::<usize>()),
    });
    let result = json!({
        "missing": download.iter().flat_map(|d| d.missing.iter().map(|m| json!({ "title": m.title, "reason": m.reason }))).collect::<Vec<_>>(),
        "waiting": reader.iter().flat_map(|r| r.waiting.iter().map(|w| json!({ "title": w.title, "path": w.path }))).collect::<Vec<_>>(),
        "offline": offline,
        "full_text": notes.as_ref().is_some_and(|n| !n.from_full.is_empty()),
        "lines": lines,
    });
    (counts, result)
}

/// The job of a meeting: its params are `{"meeting": "<id>"}` (frozen).
pub fn pipeline(deps: PrepDeps) -> Arc<dyn Pipeline> {
    Arc::new(Prep { deps, cfg: research_config() })
}
