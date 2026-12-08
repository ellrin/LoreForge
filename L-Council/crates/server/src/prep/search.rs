//! Stages 1 to 3 of 會前閱讀: `queries` (a model writes the search strings of each expert),
//! `find` (lore-research looks for papers with them) and `rank` (a model picks what each expert
//! reads). Each is a plain async fn over typed input and output; `mod.rs` only adapts them to
//! the job.

use super::types::*;
use super::{Env, Progress, about, experts, field_of, load_meeting, load_paper, model_error, topic_text};
use crate::llm::{Ask, task};
use lc_core::{Meeting, PaperDoc};
use lore_jobs::StageError;
use lore_research::{Client, Error as ResearchError, Record, dedupe};
use serde_json::{Value, json};

/// 3 to 5 search strings for each expert.
pub const QUERIES_MIN: usize = 3;
pub const QUERIES_MAX: usize = 5;
/// Results asked of each source for each search string.
const PER_SOURCE: usize = 8;
/// What the ranking model is shown for one expert, at most.
pub const RANK_CANDIDATES: usize = 40;
pub const REVIEWS_MAX: usize = 10;
pub const CLASSICS_MAX: usize = 10;
/// Reviews and classics together, for one expert.
pub const PER_SEAT_MAX: usize = 15;
/// How much of the paper under discussion goes into the request for search strings.
const CONTEXT_PARAGRAPHS: usize = 3;
const CONTEXT_CHARS: usize = 1_500;
/// How much of an abstract the ranking model reads.
const ABSTRACT_CHARS: usize = 320;

// ── stage 1: queries ───────────────────────────────────

const QUERIES_SYSTEM: &str = "You help a domain expert prepare for a meeting about a paper. \
You write search strings for scholarly databases (OpenAlex, arXiv, Semantic Scholar) that find what the expert's field has published on the paper's topic. \
Reply with JSON only: {\"queries\": [{\"q\": \"...\", \"aim\": \"review\"}]} with 3 to 5 entries. \
Each q is a short English keyword string of 3 to 8 words (translate the field and the topic into English when they are not), no boolean operators, no quotes. \
aim is \"review\" for a string that should find review or survey papers (use words such as review, survey, overview), or \"classic\" for a string that should find the foundational, much cited papers of the field (theory, methods). \
Use both aims, and make the strings different from each other.";

/// The same for a meeting without a document: the topic is the author's own words.
const QUERIES_SYSTEM_TALK: &str = "You help a domain expert prepare for a meeting about a topic. \
You write search strings for scholarly databases (OpenAlex, arXiv, Semantic Scholar) that find what the expert's field has published on the topic of the meeting. \
Reply with JSON only: {\"queries\": [{\"q\": \"...\", \"aim\": \"review\"}]} with 3 to 5 entries. \
Each q is a short English keyword string of 3 to 8 words (translate the field and the topic into English when they are not), no boolean operators, no quotes. \
aim is \"review\" for a string that should find review or survey papers (use words such as review, survey, overview), or \"classic\" for a string that should find the foundational, much cited papers of the field (theory, methods). \
Use both aims, and make the strings different from each other.";

fn queries_schema() -> Value {
    json!({
        "type": "object",
        "properties": {"queries": {"type": "array", "items": {
            "type": "object",
            "properties": {"q": {"type": "string"}, "aim": {"type": "string", "enum": ["review", "classic"]}},
            "required": ["q", "aim"]
        }}},
        "required": ["queries"]
    })
}

/// The title, the section titles and the first paragraphs of the paper, as the model reads them.
fn paper_context(meeting: &Meeting, paper: &PaperDoc) -> String {
    let title = if !paper.title.is_empty() {
        paper.title.clone()
    } else if !meeting.topic.title.is_empty() {
        meeting.topic.title.clone()
    } else {
        paper.name.clone()
    };
    let mut s = format!("Paper under discussion: {title}\n");
    if !meeting.purpose.trim().is_empty() {
        s.push_str(&format!("Purpose of the meeting: {}\n", meeting.purpose.trim()));
    }
    let heads: Vec<&str> = paper.sections.iter().map(|x| x.title.as_str()).filter(|t| !t.trim().is_empty()).collect();
    if !heads.is_empty() {
        s.push_str(&format!("Sections: {}\n", heads.join(" / ")));
    }
    s.push_str("First paragraphs:\n");
    let mut used = 0;
    for p in paper.sections.iter().flat_map(|x| x.paragraphs.iter()).filter(|p| !p.trim().is_empty()).take(CONTEXT_PARAGRAPHS) {
        let room = CONTEXT_CHARS.saturating_sub(used);
        if room == 0 {
            break;
        }
        let t: String = p.trim().chars().take(room).collect();
        used += t.chars().count();
        s.push_str(&t);
        s.push('\n');
    }
    s
}

/// How many titles of the author's files the request names, and how much of each.
const FILE_TITLES: usize = 20;
const TITLE_CHARS: usize = 120;

/// What the model reads of a meeting without a document: the 議題 in the author's words and the
/// titles of the files he gave (all of them, whether or not they have text: a title says what the
/// file is about).
fn topic_context(meeting: &Meeting) -> String {
    let mut s = format!("Topic of the meeting (the author's own words):\n{}\n", topic_text(meeting, CONTEXT_CHARS));
    let titles: Vec<String> = meeting.contents.iter().map(|c| c.title.trim()).filter(|t| !t.is_empty()).take(FILE_TITLES).map(|t| t.chars().take(TITLE_CHARS).collect()).collect();
    if !titles.is_empty() {
        s.push_str("Files the author gave:\n");
        for t in &titles {
            s.push_str(&format!("- {t}\n"));
        }
        let more = meeting.contents.len().saturating_sub(titles.len());
        if more > 0 {
            s.push_str(&format!("(and {more} more)\n"));
        }
    }
    s
}

fn aim_of(s: &str) -> Aim {
    let s = s.to_lowercase();
    if s.contains("review") || s.contains("survey") {
        Aim::Review
    } else if s.contains("classic") || s.contains("seminal") {
        Aim::Classic
    } else {
        Aim::Any
    }
}

/// The strings of a reply: trimmed, no empty one, no repeat, at most [`QUERIES_MAX`]. The second
/// value is what to tell the author when the reply did not fit what was asked.
fn parse_queries(v: &Value, field: &str) -> (Vec<Phrase>, Vec<String>) {
    let mut out: Vec<Phrase> = Vec::new();
    let mut over = 0usize;
    for item in v["queries"].as_array().into_iter().flatten() {
        let (q, aim) = match item {
            Value::String(s) => (s.as_str(), Aim::Any),
            o => (o["q"].as_str().unwrap_or(""), aim_of(o["aim"].as_str().unwrap_or(""))),
        };
        let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
        if q.is_empty() || out.iter().any(|p| p.q.to_lowercase() == q.to_lowercase()) {
            continue;
        }
        if out.len() >= QUERIES_MAX {
            over += 1;
            continue;
        }
        out.push(Phrase { q, aim });
    }
    let mut warnings = Vec::new();
    if over > 0 {
        warnings.push(format!("「{field}」的搜尋用語多了 {over} 條，只用前 {QUERIES_MAX} 條。"));
    }
    if !out.is_empty() && out.len() < QUERIES_MIN {
        warnings.push(format!("「{field}」只有 {} 條搜尋用語（要 {QUERIES_MIN} 到 {QUERIES_MAX} 條），找到的文獻可能比較少。", out.len()));
    }
    (out, warnings)
}

/// Stage `queries`: one model call for each expert seat. A meeting about a paper is told the
/// paper; one without a document is told the 議題 and the titles of the author's files.
pub async fn queries(env: &Env<'_>, meeting_id: &str, progress: Progress<'_>) -> Result<QueriesOut, StageError> {
    let meeting = load_meeting(env, meeting_id)?;
    let (system, context) = if meeting.has_document() {
        let paper = load_paper(env, &meeting).await?;
        (QUERIES_SYSTEM, paper_context(&meeting, &paper))
    } else {
        (QUERIES_SYSTEM_TALK, topic_context(&meeting))
    };
    let mut out = QueriesOut::default();
    let mut chars = 0u64;
    for seat in experts(&meeting) {
        // Pure non-academic practical seats (`apis = ["web"]` only) skip academic pre-search.
        if !seat.search.apis.is_empty() && seat.search.apis.iter().all(|a| a == "web") {
            continue;
        }
        let field = field_of(seat);
        let mut user = format!("{context}\nThe expert's field: {field}\n");
        if !seat.search.venues.is_empty() {
            user.push_str(&format!("Preferred venues/journals: {}\n", seat.search.venues.join(", ")));
        }
        if !seat.search.anchors.is_empty() {
            user.push_str(&format!("Domain anchor keywords: {}\n", seat.search.anchors.join(", ")));
        }
        let ask = Ask::new(system, user).json(queries_schema());
        let v = env.deps.models.json(task::PREP_QUERIES, &ask).await.map_err(|e| model_error(&format!("「{field}」專家的搜尋用語"), &e))?;
        chars += v.to_string().chars().count() as u64;
        progress(json!({ "chars": chars }));
        let (queries, warnings) = parse_queries(&v, &field);
        if queries.is_empty() {
            return Err(StageError::new(502, format!("模型沒有給「{field}」專家任何搜尋用語：請到 設定 → 模型 看一下，再按繼續。")));
        }
        out.warnings.extend(warnings);
        out.seats.push(SeatQueries { seat: seat.id.clone(), field, queries });
    }
    if out.seats.is_empty() {
        out.warnings.push("這場會議沒有領域專家，沒有會前文獻要找。".into());
    }
    Ok(out)
}

// ── stage 2: find ──────────────────────────────────────

/// Do these two records name one paper? The rule is lore-research's own (`dedupe`).
fn same_paper(a: &Record, b: &Record) -> bool {
    dedupe(vec![a.clone(), b.clone()]).len() == 1
}

fn merged(a: &Record, b: &Record) -> Record {
    dedupe(vec![a.clone(), b.clone()]).into_iter().next().unwrap_or_else(|| a.clone())
}

/// The table of every paper found in this job: the same paper found by several strings or for
/// several experts is one entry, whose record keeps the best of what the sources said.
#[derive(Default)]
struct Table {
    records: Vec<(String, Record)>,
    next: usize,
}

impl Table {
    /// The key of this paper; a new one when nobody has found it yet.
    fn key_of(&mut self, rec: Record) -> String {
        if let Some((key, old)) = self.records.iter_mut().find(|(_, old)| same_paper(old, &rec)) {
            *old = merged(old, &rec);
            return key.clone();
        }
        self.next += 1;
        let key = format!("p{}", self.next);
        self.records.push((key.clone(), rec));
        key
    }
}

fn is_rate_limit(e: &ResearchError) -> bool {
    matches!(e, ResearchError::RateLimited(_) | ResearchError::Quota(..))
}

/// Stage `find`. Without a network nothing fails: `offline` is set and what was found so far
/// (usually nothing) is the result.
pub async fn find(env: &Env<'_>, q: &QueriesOut, progress: Progress<'_>) -> Result<FindOut, StageError> {
    let mut cfg = env.cfg.clone();
    let mut client = Client::with_http(cfg.clone(), env.deps.http.clone());
    let mut table = Table::default();
    let mut per_seat: Vec<(String, Vec<Found>)> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut offline = false;
    let mut searched = 0usize;
    'seats: for sq in &q.seats {
        let mut found: Vec<Found> = Vec::new();
        for ph in &sq.queries {
            let f = client.search(&ph.q, PER_SOURCE).await;
            searched += 1;
            if f.offline() {
                offline = true;
                per_seat.push((sq.seat.clone(), found));
                break 'seats;
            }
            let mut dropped = false;
            for (src, e) in &f.errors {
                if e.is_offline() {
                    continue;
                }
                let line = format!("{}：{e}", src.label());
                if !warnings.contains(&line) {
                    warnings.push(line);
                }
                if is_rate_limit(e) {
                    cfg.sources.retain(|s| s != src);
                    dropped = true;
                }
            }
            for rec in f.records {
                let key = table.key_of(rec);
                match found.iter_mut().find(|x| x.key == key) {
                    Some(x) => {
                        if !x.via.contains(ph) {
                            x.via.push(ph.clone());
                        }
                    }
                    None => found.push(Found { key, via: vec![ph.clone()] }),
                }
            }
            progress(json!({ "found": table.records.len(), "searched": searched }));
            if dropped {
                if cfg.sources.is_empty() {
                    warnings.push("每個搜尋來源都要求放慢，後面的搜尋用語沒有再找。".into());
                    per_seat.push((sq.seat.clone(), found));
                    break 'seats;
                }
                client = Client::with_http(cfg.clone(), env.deps.http.clone());
            }
        }
        per_seat.push((sq.seat.clone(), found));
    }
    // a seat that was not reached still has its (empty) entry, so later stages see every seat
    for sq in &q.seats {
        if !per_seat.iter().any(|(s, _)| *s == sq.seat) {
            per_seat.push((sq.seat.clone(), Vec::new()));
        }
    }
    if offline && !table.records.is_empty() {
        warnings.push("搜尋到一半沒有網路，只找到一部分文獻。".into());
    }
    // only a paper with an abstract can be read now (the notes come from it)
    let mut no_abstract: Vec<String> = Vec::new();
    let usable = |rec: &Record| rec.abstract_text.as_deref().is_some_and(|a| !a.trim().is_empty());
    let mut papers: Vec<Paper> = Vec::new();
    for (key, rec) in &table.records {
        if usable(rec) {
            papers.push(Paper { key: key.clone(), record: rec.clone() });
        } else {
            no_abstract.push(rec.title.clone());
        }
    }
    if !no_abstract.is_empty() {
        let shown: Vec<String> = no_abstract.iter().take(5).map(|t| format!("「{t}」")).collect();
        let more = if no_abstract.len() > 5 { format!(" 等 {} 篇", no_abstract.len()) } else { String::new() };
        warnings.push(format!("沒有摘要，讀不了，沒有列入：{}{more}。", shown.join("")));
    }
    let seats = per_seat
        .into_iter()
        .map(|(seat, found)| SeatFound { seat, found: found.into_iter().filter(|f| papers.iter().any(|p| p.key == f.key)).collect() })
        .collect();
    progress(json!({ "found": papers.len(), "searched": searched }));
    Ok(FindOut { offline, papers, seats, warnings })
}

// ── stage 3: rank ──────────────────────────────────────

const RANK_SYSTEM: &str = "You choose what a domain expert reads before a meeting about a paper. \
Choose only from the numbered candidates; never add, rename or invent a paper. \
Pick review or survey papers of the expert's field (\"reviews\", at most 10) and the foundational, much cited papers of the field (\"classics\", at most 10), best first; \
a candidate is in one list only, and in all at most 15. Prefer papers that bear on the paper under discussion. \
Reply with JSON only: {\"reviews\": [{\"id\": 0, \"reason\": \"...\"}], \"classics\": [{\"id\": 1, \"reason\": \"...\"}]}. \
reason is one short sentence in Traditional Chinese (繁體中文) on why the expert should read it.";

/// The same for a meeting without a document.
const RANK_SYSTEM_TALK: &str = "You choose what a domain expert reads before a meeting about a topic. \
Choose only from the numbered candidates; never add, rename or invent a paper. \
Pick review or survey papers of the expert's field (\"reviews\", at most 10) and the foundational, much cited papers of the field (\"classics\", at most 10), best first; \
a candidate is in one list only, and in all at most 15. Prefer papers that bear on the topic of the meeting. \
Reply with JSON only: {\"reviews\": [{\"id\": 0, \"reason\": \"...\"}], \"classics\": [{\"id\": 1, \"reason\": \"...\"}]}. \
reason is one short sentence in Traditional Chinese (繁體中文) on why the expert should read it.";

fn rank_schema() -> Value {
    let list = json!({"type": "array", "items": {
        "type": "object",
        "properties": {"id": {"type": "integer"}, "reason": {"type": "string"}},
        "required": ["id"]
    }});
    json!({"type": "object", "properties": {"reviews": list, "classics": list}, "required": ["reviews", "classics"]})
}

fn names(authors: &[String]) -> String {
    let first: Vec<&str> = authors.iter().take(3).map(String::as_str).collect();
    let mut s = first.join(", ");
    if authors.len() > 3 {
        s.push_str(" et al.");
    }
    s
}

fn aims_of(via: &[Phrase]) -> &'static str {
    let (r, c) = (via.iter().any(|p| p.aim == Aim::Review), via.iter().any(|p| p.aim == Aim::Classic));
    match (r, c) {
        (true, true) => "review and classic searches",
        (true, false) => "a review search",
        (false, true) => "a classic search",
        (false, false) => "a search",
    }
}

/// An id of a reply as a number (a model sometimes writes it as a string).
fn id_of(v: &Value) -> Option<usize> {
    v.as_u64().map(|n| n as usize).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// What one list of a reply names, in its order: `(index in the candidates, reason)`. Ids outside
/// the list and repeats are left out and counted.
fn picks_of(v: &Value, n: usize, taken: &mut Vec<usize>, ignored: &mut usize) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for item in v.as_array().into_iter().flatten() {
        let (id, reason) = match item {
            Value::Object(o) => (o.get("id").and_then(id_of), o.get("reason").and_then(Value::as_str).unwrap_or("").trim().to_string()),
            other => (id_of(other), String::new()),
        };
        match id {
            Some(i) if i < n && !taken.contains(&i) => {
                taken.push(i);
                out.push((i, reason));
            }
            _ => *ignored += 1,
        }
    }
    out
}

/// Stage `rank`: for each expert with something found, one model call; at most 10 reviews, 10
/// classics and 15 in all (reviews first, the classics take what is left up to 10).
pub async fn rank(env: &Env<'_>, meeting_id: &str, f: &FindOut, progress: Progress<'_>) -> Result<RankOut, StageError> {
    let meeting = load_meeting(env, meeting_id)?;
    let mut out = RankOut::default();
    let mut chars = 0u64;
    for seat in experts(&meeting) {
        let field = field_of(seat);
        let found = f.seats.iter().find(|s| s.seat == seat.id).map(|s| s.found.as_slice()).unwrap_or(&[]);
        let mut picks: Vec<Pick> = Vec::new();
        if !found.is_empty() {
            // the best supported first: found by more strings, then cited more
            let cite = |k: &str| f.papers.iter().find(|p| p.key == k).and_then(|p| p.record.citations).unwrap_or(0);
            let mut order: Vec<&Found> = found.iter().collect();
            order.sort_by(|a, b| b.via.len().cmp(&a.via.len()).then(cite(&b.key).cmp(&cite(&a.key))));
            if order.len() > RANK_CANDIDATES {
                out.warnings.push(format!("「{field}」找到 {} 篇，只把最相關的 {RANK_CANDIDATES} 篇交給排序。", order.len()));
                order.truncate(RANK_CANDIDATES);
            }
            let cands: Vec<(&Found, &Paper)> = order.into_iter().filter_map(|x| f.papers.iter().find(|p| p.key == x.key).map(|p| (x, p))).collect();
            let subject = about(&meeting, "Paper under discussion");
            let mut user = format!("The expert's field: {field}\n{subject}\n\nCandidates:\n");
            for (i, (x, p)) in cands.iter().enumerate() {
                let r = &p.record;
                let abs: String = r.abstract_text.as_deref().unwrap_or("").chars().take(ABSTRACT_CHARS).collect();
                let year = r.year.map(|y| y.to_string()).unwrap_or_default();
                user.push_str(&format!(
                    "[{i}] {} ({}; {}; {}; cited {}; found by {})\n    {abs}\n",
                    r.title,
                    names(&r.authors),
                    year,
                    r.venue.as_deref().unwrap_or(""),
                    r.citations.unwrap_or(0),
                    aims_of(&x.via)
                ));
            }
            let system = if meeting.has_document() { RANK_SYSTEM } else { RANK_SYSTEM_TALK };
            let ask = Ask::new(system, user).json(rank_schema());
            let v = env.deps.models.json(task::PREP_RANK, &ask).await.map_err(|e| model_error(&format!("「{field}」專家要讀哪些文獻的排序"), &e))?;
            chars += v.to_string().chars().count() as u64;
            progress(json!({ "chars": chars }));
            let (mut taken, mut ignored) = (Vec::new(), 0usize);
            let mut reviews = picks_of(&v["reviews"], cands.len(), &mut taken, &mut ignored);
            let mut classics = picks_of(&v["classics"], cands.len(), &mut taken, &mut ignored);
            let too_many = reviews.len().saturating_sub(REVIEWS_MAX);
            reviews.truncate(REVIEWS_MAX);
            let room = CLASSICS_MAX.min(PER_SEAT_MAX.saturating_sub(reviews.len()));
            let too_many = too_many + classics.len().saturating_sub(room);
            classics.truncate(room);
            if ignored > 0 {
                out.warnings.push(format!("「{field}」的排序有 {ignored} 個編號不在候選裡或重複，沒有採用。"));
            }
            if too_many > 0 {
                out.warnings.push(format!("「{field}」選了 {too_many} 篇超過上限（review {REVIEWS_MAX} 篇、經典 {CLASSICS_MAX} 篇、共 {PER_SEAT_MAX} 篇），後面的沒有採用。"));
            }
            for (list, kind) in [(reviews, Kind::Review), (classics, Kind::Classic)] {
                for (i, reason) in list {
                    picks.push(Pick { key: cands[i].1.key.clone(), kind, reason });
                }
            }
            if picks.is_empty() {
                out.warnings.push(format!("「{field}」的排序沒有選出任何一篇。"));
            }
        }
        out.seats.push(SeatPicks { seat: seat.id.clone(), picks });
    }
    for p in &f.papers {
        if out.seats.iter().any(|s| s.picks.iter().any(|k| k.key == p.key)) {
            out.papers.push(p.clone());
        }
    }
    Ok(out)
}
