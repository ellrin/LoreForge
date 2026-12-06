//! Package B5: the desk: everything in a meeting that is not turn taking. Each function does one
//! thing through the seams of [`lc_core::Ctx`], stores what it made and tells the pages
//! (`cx.emit`). The conductor (`crate::conductor`) calls these; nothing here calls it.
//!
//! The main projection is the paper where the author is looking (`Shown::Paper`, from the stored
//! view). The desk never writes the author's place to the log on its own, except the one line a
//! written or taken-back rewrite leaves (the paragraph now reads differently). The signatures are
//! those of the first batch, less `focus` (the author scrolls now: `Room::look`), plus [`tidy`].

use lc_core::buffer::part;
use lc_core::prompt::Arrived;
use lc_core::record::{minutes_tokens, tidy_due};
use lc_core::text::{anchor_hash, new_id, norm, now, sentences};
use lc_core::{
    AUTHOR, Anchor, BufferSource, Contradiction, Ctx, Decision, Error, Event, Hand, Meeting, Minutes, PaperDoc, Parked, ParkedAction, ParkedState, Proposal, ProposalState, Query, QueryState, Result,
    Rewrite, RoleKind, Screen, SearchAnswer, Seat, SeatId, Shown, Utterance, UtteranceKind, View, park,
};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// What the author sees when a search or a card comes back without a single page read: nothing
/// is made up in its place.
const NO_PAGE: &str = "沒有讀到任何頁面，查不出可靠的內容，請稍後再試一次";

/// How long a read of the paper may take before the meeting goes on without it. L-Paper's own
/// client waits four minutes; a meeting must not.
pub(crate) const PAPER_WAIT: Duration = Duration::from_secs(30);
/// The quick tier of a lookup a seat asked for while it spoke: the search person answers within
/// this many seconds at low effort, with a few searches, and a report is made when the time is up
/// whatever there is. To be tuned after measuring.
pub(crate) const QUICK_SECONDS: u64 = 60;
/// The deep tier (what the 背後靈 asked for, and what the quick tier did not finish): the search
/// person may research for this many seconds at the effort of its own seat, in the background.
pub(crate) const DEEP_SECONDS: u64 = 300;
pub(crate) const QUICK: Duration = Duration::from_secs(QUICK_SECONDS);
pub(crate) const DEEP: Duration = Duration::from_secs(DEEP_SECONDS);
/// The effort of the quick tier.
const QUICK_EFFORT: &str = "low";
/// A line of a report (a raised hand) keeps at most this many characters of what it names.
const REPORT_CHARS: usize = 40;

/// Held for the short stretches that read a list of a meeting (minutes, the 暫存區), change it
/// and write it back, so two calls at the same moment cannot lose each other's change. A seat's
/// buffer and its 文案 grow under it too (here and in the conductor). Never held across an
/// `await`.
static DESK: Mutex<()> = Mutex::new(());

pub(crate) fn desk_lock() -> MutexGuard<'static, ()> {
    DESK.lock().unwrap_or_else(|e| e.into_inner())
}

// ── small helpers ──────────────────────────────────────

/// The first seat of a kind.
fn seat_of(m: &Meeting, kind: RoleKind) -> Option<&Seat> {
    m.seats.iter().find(|s| s.role.kind == kind)
}

/// What the meeting is about, in a line or two, for the search person.
fn about(m: &Meeting) -> String {
    // a meeting without a document: its title is only the first line of the purpose, so the
    // purpose (the 議題) is said once
    if !m.has_document() {
        return match m.purpose.trim() {
            "" if m.topic.title.trim().is_empty() => m.topic.doc.clone(),
            "" => m.topic.title.trim().to_string(),
            purpose => format!("議題：{purpose}"),
        };
    }
    let title = if m.topic.title.trim().is_empty() { m.topic.doc.as_str() } else { m.topic.title.trim() };
    match m.purpose.trim() {
        "" => title.to_string(),
        purpose => format!("{title}。目的：{purpose}"),
    }
}

/// Put an utterance in the log and tell the pages.
fn said(cx: &Ctx, meeting: &str, u: Utterance) -> Result<Utterance> {
    let u = cx.store.append_utterance(meeting, u)?;
    cx.emit.emit(meeting, Event::Said { utterance: u.clone() });
    Ok(u)
}

/// The search person's answer, for whoever asked (`to`): the author (`AUTHOR`) or a seat. The
/// page shows an answer in the speech box only when it is for the author, and the turn taking
/// reads `to` only of the author's own words, so this never means "the author addressed a seat".
fn answer_to(to: &str, search: impl Into<String>, text: &str) -> Utterance {
    Utterance { to: Some(to.to_string()), ..Utterance::new(search, UtteranceKind::Answer, text) }
}

/// A `Focus` utterance of the author: the discussion is on this paragraph now. `text` is the
/// one-line place ([`place_line`]), `anchor` the paragraph.
pub(crate) fn focus_on(anchor: Anchor, text: &str) -> Utterance {
    Utterance { about: Some(anchor), ..Utterance::new(AUTHOR, UtteranceKind::Focus, text) }
}

/// The line a `Focus` utterance carries: the section and the paragraphs in view
/// (「方法 第 3–5 段」). The one form every writer of a `Focus` uses, so that the same place is
/// not logged twice.
pub(crate) fn place_line(title: &str, view: &View) -> String {
    format!("{title} {}", view.label())
}

/// What to tell the author when L-Paper did not answer within `wait`.
pub(crate) fn no_answer(wait: Duration) -> Error {
    Error::Unavailable(format!("L-Paper {} 秒內沒有回答", wait.as_secs_f64()))
}

/// The paper as L-Paper gives it, or why not; never later than `wait` ([`PAPER_WAIT`]).
pub(crate) async fn read_paper(cx: &Ctx, doc: &str, wait: Duration) -> Result<PaperDoc> {
    match tokio::time::timeout(wait, cx.paper.read(doc)).await {
        Ok(read) => read,
        Err(_) => Err(no_answer(wait)),
    }
}

/// What the main projection shows: the paper where the author is looking; before the author has
/// looked anywhere, the paper from its beginning (`paper`; none when it could not be read).
fn main_from(view: Option<View>, paper: Option<&PaperDoc>) -> Option<Shown> {
    match (view, paper) {
        (Some(view), _) => Some(Shown::Paper { view }),
        (None, Some(p)) => Screen::paper_at(None, p),
        (None, None) => None,
    }
}

/// [`main_from`] for a screen the desk sends: the stored view when there is one; the paper is
/// read only when there is none, and a paper that cannot be read leaves the projection empty
/// rather than failing what the desk was doing.
async fn main_shown(cx: &Ctx, meeting: &str) -> Option<Shown> {
    let view = cx.store.view(meeting).ok().flatten();
    if view.is_some() {
        return main_from(view, None);
    }
    let paper = match cx.store.meeting(meeting) {
        Ok(m) => read_paper(cx, &m.topic.doc, PAPER_WAIT).await.ok(),
        Err(_) => None,
    };
    main_from(None, paper.as_ref())
}

/// The search person's answer; one without a page read is an error, never an answer. `cloud`
/// is the search person's model of this meeting unless the quick tier gives its own.
async fn find(cx: &Ctx, m: &Meeting, question: &str, about: &str) -> Result<SearchAnswer> {
    let cloud = seat_of(m, RoleKind::Search).map(|s| s.role.cloud.clone()).unwrap_or_default();
    find_with(cx, &cloud, question, about).await
}

async fn find_with(cx: &Ctx, cloud: &lc_core::Cloud, question: &str, about: &str) -> Result<SearchAnswer> {
    let a = cx.search.answer(cloud, question, about).await?;
    if a.sources.is_empty() {
        return Err(Error::Unavailable(NO_PAGE.into()));
    }
    Ok(a)
}

/// The first dozen characters of an utterance, for a line that names it.
fn snippet(text: &str) -> String {
    let flat = norm(text);
    let head: String = flat.chars().take(12).collect();
    if flat.chars().count() > 12 { format!("{head}…") } else { head }
}

/// The scribe's one line for a contradiction: who said each, how it starts, and the note.
fn hand_line(m: &Meeting, log: &[Utterance], c: &Contradiction) -> String {
    let who = |seq: u64| log.iter().find(|u| u.seq == seq).map(|u| format!("{}說「{}」", m.name_of(&u.seat), snippet(&u.text))).unwrap_or_default();
    let line = format!("{}，{}，前後不一致", who(c.a), who(c.b));
    match c.note.trim() {
        "" => line,
        note => format!("{line}：{note}"),
    }
}

/// The sentence of `text` that holds `term` (the whole text when none does).
fn context_of(text: &str, term: &str) -> String {
    let all = sentences(text);
    let lower = term.to_lowercase();
    all.iter()
        .find(|s| s.contains(term))
        .or_else(|| all.iter().find(|s| s.to_lowercase().contains(&lower)))
        .map(|s| s.to_string())
        .unwrap_or_else(|| text.trim().to_string())
}

/// Read the 暫存區, let `f` change it, and when it changed store it and tell the pages.
fn change_parked<T>(cx: &Ctx, meeting: &str, f: impl FnOnce(&mut Vec<Parked>) -> Result<T>) -> Result<T> {
    let _held = desk_lock();
    let mut list = cx.store.parked(meeting)?;
    let before = list.clone();
    let out = f(&mut list)?;
    if list != before {
        cx.store.put_parked(meeting, &list)?;
        cx.emit.emit(meeting, Event::Parked { parked: list });
    }
    Ok(out)
}

// ── the scribe ─────────────────────────────────────────

/// The scribe reads what is new in the log: the minutes grow (`minute` event). Returns the
/// scribe's hand when it found a contradiction (the line names the two utterances).
pub async fn note(cx: &Ctx, meeting: &str) -> Result<Option<Hand>> {
    let m = cx.store.meeting(meeting)?;
    let Some(scribe) = seat_of(&m, RoleKind::Scribe).map(|s| s.id.clone()) else {
        return Ok(None);
    };
    let log = cx.store.log(meeting)?;
    let minutes = cx.store.minutes(meeting)?;
    let new: Vec<Utterance> = log.iter().filter(|u| matches!(u.kind, UtteranceKind::Say | UtteranceKind::Answer) && u.seq > minutes.upto).cloned().collect();
    let Some(last) = new.last().map(|u| u.seq) else {
        return Ok(None);
    };
    let out = cx.scribe.note(&m, &log, &new, &minutes).await?;

    let _held = desk_lock();
    // the minutes as they are now: another call may have written while the scribe was thinking
    let mut minutes = cx.store.minutes(meeting)?;
    minutes.items.extend(out.items);
    let mut raised = None;
    for c in out.contradictions {
        let real = |seq: u64| log.iter().any(|u| u.seq == seq);
        let known = minutes.contradictions.iter().any(|x| (x.a == c.a && x.b == c.b) || (x.a == c.b && x.b == c.a));
        if c.a == c.b || !real(c.a) || !real(c.b) || known {
            continue;
        }
        if raised.is_none() {
            raised = Some(Hand { seat: scribe.clone(), line: hand_line(&m, &log, &c) });
        }
        minutes.contradictions.push(c);
    }
    minutes.upto = minutes.upto.max(last);
    cx.store.put_minutes(meeting, &minutes)?;
    cx.emit.emit(meeting, Event::Minute { minutes });
    Ok(raised)
}

// ── terms ──────────────────────────────────────────────

/// Terms of utterance `seq` the author does not know yet go to the 暫存區 (at most 8) and the
/// pages are told (`parked` event). Returns the terms that did not fit, for the meeting's warnings.
pub async fn spot(cx: &Ctx, meeting: &str, seq: u64) -> Result<Vec<String>> {
    let log = cx.store.log(meeting)?;
    let Some(u) = log.iter().find(|u| u.seq == seq && matches!(u.kind, UtteranceKind::Say | UtteranceKind::Answer)) else {
        return Ok(Vec::new());
    };
    let mut found: Vec<Parked> = Vec::new();
    for term in cx.terms.spot(&u.text).await? {
        let term = term.trim().to_string();
        if term.is_empty() || found.iter().any(|p| p.term == term) {
            continue;
        }
        found.push(Parked { context: context_of(&u.text, &term), term, seq, state: ParkedState::Waiting, draft: None });
    }
    if found.is_empty() {
        return Ok(Vec::new());
    }
    change_parked(cx, meeting, |list| Ok(park(list, found)))
}

/// A parked term: draft its card from a web search, save the draft as a pending card, or drop it.
pub async fn parked(cx: &Ctx, meeting: &str, term: &str, a: ParkedAction) -> Result<()> {
    let cur = cx.store.parked(meeting)?.into_iter().find(|p| p.term == term).ok_or_else(|| Error::NotFound(format!("名詞 {term}")))?;
    match a {
        ParkedAction::Draft => {
            if cur.state == ParkedState::Saved {
                return Err(Error::Invalid("這個名詞已經存成待審卡了".into()));
            }
            let draft = cx.terms.card(term, &cur.context).await?;
            if draft.sources.is_empty() {
                return Err(Error::Unavailable(NO_PAGE.into()));
            }
            change_parked(cx, meeting, |list| {
                let p = list.iter_mut().find(|p| p.term == term).ok_or_else(|| Error::NotFound(format!("名詞 {term}")))?;
                p.draft = Some(draft);
                p.state = ParkedState::Drafted;
                Ok(())
            })?;
            let main = main_shown(cx, meeting).await;
            cx.emit.emit(meeting, Event::Screen { screen: Screen { main, second: Some(Shown::Card { term: term.to_string() }) } });
        }
        ParkedAction::Save => {
            let draft = match (cur.state, cur.draft) {
                (ParkedState::Drafted, Some(d)) => d,
                (ParkedState::Saved, _) => return Err(Error::Invalid("這個名詞已經存成待審卡了".into())),
                _ => return Err(Error::Invalid("還沒有卡片草稿，先成卡再存".into())),
            };
            cx.cards.save_pending(&draft, &cur.context).await?;
            change_parked(cx, meeting, |list| {
                if let Some(p) = list.iter_mut().find(|p| p.term == term) {
                    p.state = ParkedState::Saved;
                }
                Ok(())
            })?;
        }
        ParkedAction::Drop => change_parked(cx, meeting, |list| {
            let at = list.iter().position(|p| p.term == term).ok_or_else(|| Error::NotFound(format!("名詞 {term}")))?;
            list.remove(at);
            Ok(())
        })?,
    }
    Ok(())
}

// ── the search person ──────────────────────────────────

/// The author asks the search person: the question and the answer go into the log (`Ask`,
/// `Answer`), the answer with its pages onto the second screen.
pub async fn ask_search(cx: &Ctx, meeting: &str, question: &str) -> Result<()> {
    let question = question.trim();
    if question.is_empty() {
        return Err(Error::Invalid("先寫下要問搜尋人員的問題".into()));
    }
    let m = cx.store.meeting(meeting)?;
    let search = seat_of(&m, RoleKind::Search).map(|s| s.id.clone()).ok_or_else(|| Error::Invalid("這場會議沒有搜尋人員，開會時請一位入座".into()))?;
    said(cx, meeting, Utterance::new(AUTHOR, UtteranceKind::Ask, question))?;
    let mut q = Query { id: new_id("q"), seat: AUTHOR.into(), question: question.into(), state: QueryState::Running, answer: String::new(), sources: Vec::new(), at: now() };
    cx.store.put_query(meeting, &q)?;
    match find(cx, &m, question, &about(&m)).await {
        Ok(a) => {
            q.state = QueryState::Done;
            q.answer = a.text.clone();
            q.sources = a.sources.clone();
            cx.store.put_query(meeting, &q)?;
            said(cx, meeting, answer_to(AUTHOR, search, &a.text))?;
            let main = main_shown(cx, meeting).await;
            cx.emit.emit(meeting, Event::Screen { screen: Screen { main, second: Some(Shown::Answer { text: a.text, sources: a.sources }) } });
            Ok(())
        }
        Err(e) => {
            q.state = QueryState::Failed;
            cx.store.put_query(meeting, &q)?;
            cx.emit.emit(meeting, Event::Error { seat: Some(search), message: e.to_string(), action: "確認網路後再問一次".into() });
            Err(e)
        }
    }
}

// ── the budget of the deep lookups ──────────────────────

/// At most this many deep lookups of one seat are open (waiting or running) at a time.
pub(crate) const SEAT_OPEN: usize = 2;
/// At most this many deep lookups of the whole meeting are open at a time.
pub(crate) const MEETING_OPEN: usize = 4;
/// Two questions are the same when this share of their character pairs is shared (Dice).
const SAME_QUESTION: f64 = 0.75;
/// How often a deep lookup looks whether a quick one or the author's own is still being answered.
const PRIORITY_POLL: Duration = Duration::from_millis(20);

/// A question reduced to what it asks: lower case, no space and no punctuation.
fn flat_question(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// The rule for "the same question again": after [`flat_question`], the two are equal, or the
/// share of their character pairs they have in common (Dice: twice the shared pairs over all
/// pairs, repeats counted) is at least [`SAME_QUESTION`]. Pairs of characters work for Chinese, which
/// has no spaces to cut words at: 「根系有多深」 and 「樹冠有多寬」 share one pair of eight (0.25).
pub(crate) fn same_question(a: &str, b: &str) -> bool {
    let (a, b) = (flat_question(a), flat_question(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let pairs = |t: &[char]| -> Vec<(char, char)> { t.windows(2).map(|w| (w[0], w[1])).collect() };
    let (pa, mut pb) = (pairs(&a), pairs(&b));
    if pa.is_empty() || pb.is_empty() {
        return false;
    }
    let total = pa.len() + pb.len();
    let mut shared = 0;
    for p in &pa {
        if let Some(at) = pb.iter().position(|x| x == p) {
            pb.swap_remove(at);
            shared += 1;
        }
    }
    (2 * shared) as f64 / total as f64 >= SAME_QUESTION
}

/// A deep lookup: one a 背後靈 asked for (`q`) or the deep tier's follow-up of a quick one (`f`).
fn is_deep(q: &Query) -> bool {
    q.seat != AUTHOR && !is_quick(q)
}

fn is_open(q: &Query) -> bool {
    matches!(q.state, QueryState::Open | QueryState::Running)
}

/// What came of the questions a seat's 背後靈 asked for in one brief.
#[derive(Debug, Default, PartialEq)]
pub struct Offered {
    /// Questions stored as open deep lookups.
    pub queued: usize,
    /// Questions already answered for the meeting: served from the stored answer, nothing searched.
    pub served: usize,
    /// Questions this seat asked before (open, running, failed, or answered for it): not asked again.
    pub again: usize,
    /// Questions left out because the seat or the meeting already has as many open as it may.
    pub over: usize,
    /// The one line for the meeting's warnings when something was left out for the budget.
    pub warning: Option<String>,
}

/// The questions a seat's 背後靈 asks for, as the deep lookups it gets: each question that is the
/// same as one the meeting has already answered is served from that answer (kept in the seat's
/// material as a search answer would be, no search); one the seat has asked before (open, running
/// or failed) or another seat has open is not asked again by this seat; the rest are stored as open
/// until the seat has [`SEAT_OPEN`] and the meeting [`MEETING_OPEN`] deep lookups open: further
/// ones are dropped, and the answer says how many in one line. Another seat's open one is not a
/// reason to leave the question out (that seat's answer will be served to this one when it is
/// done), but it counts against the meeting's budget.
pub fn offer_queries(cx: &Ctx, meeting: &str, seat: &Seat, questions: &[String]) -> Result<Offered> {
    let _held = desk_lock();
    let mut known = cx.store.queries(meeting)?;
    let mut out = Offered::default();
    for question in questions {
        let question = norm(question);
        if flat_question(&question).is_empty() {
            continue;
        }
        let same = |q: &&Query| same_question(&q.question, &question);
        // answered already, for this seat or another
        if let Some(done) = known.iter().filter(|q| q.state == QueryState::Done && !q.answer.is_empty()).find(same).cloned() {
            if done.seat == seat.id {
                out.again += 1;
                continue;
            }
            let a = SearchAnswer { text: done.answer.clone(), sources: done.sources.clone() };
            cx.store.append_part(meeting, &seat.id, part(BufferSource::Search, &search_text(&question, &a)))?;
            let q = Query { id: new_id("q"), seat: seat.id.clone(), question, state: QueryState::Done, answer: done.answer, sources: done.sources, at: now() };
            cx.store.put_query(meeting, &q)?;
            known.push(q);
            out.served += 1;
            continue;
        }
        // asked by this seat before: open, running, or failed (a question that could not be
        // answered is not sent to the web again at every brief)
        if known.iter().filter(|q| q.seat == seat.id).any(|q| same(&q)) {
            out.again += 1;
            continue;
        }
        let mine = known.iter().filter(|q| q.seat == seat.id && is_deep(q) && is_open(q)).count();
        let all = known.iter().filter(|q| is_deep(q) && is_open(q)).count();
        if mine >= SEAT_OPEN || all >= MEETING_OPEN {
            out.over += 1;
            continue;
        }
        let q = Query { id: new_id("q"), seat: seat.id.clone(), question, state: QueryState::Open, answer: String::new(), sources: Vec::new(), at: now() };
        cx.store.put_query(meeting, &q)?;
        known.push(q);
        out.queued += 1;
    }
    if out.over > 0 {
        let who = cx.store.meeting(meeting).map(|m| m.name_of(&seat.id)).unwrap_or_else(|_| seat.id.clone());
        out.warning = Some(format!("{who} 的背後靈這次多要了 {} 題，先放下：每一席最多同時查 {SEAT_OPEN} 題、整場最多 {MEETING_OPEN} 題，查完空出位置後它會再問", out.over));
    }
    Ok(out)
}

/// The stored answer of `q` is kept in its seat's material, as a search answer is.
pub(crate) fn keep_answer(cx: &Ctx, meeting: &str, q: &Query) -> Result<()> {
    let a = SearchAnswer { text: q.answer.clone(), sources: q.sources.clone() };
    let _held = desk_lock();
    cx.store.append_part(meeting, &q.seat, part(BufferSource::Search, &search_text(&q.question, &a)))?;
    Ok(())
}

/// What the deep round takes next.
enum Next {
    /// A question to search for.
    Search(Query),
    /// A question of a seat that was answered for the meeting already: kept in the seat's
    /// material from that answer (`Ok`), or it could not be kept (`Err` with why).
    Served(Query, std::result::Result<(), String>),
}

fn has_open_deep(cx: &Ctx, meeting: &str) -> bool {
    cx.store.queries(meeting).unwrap_or_default().iter().any(|q| q.state == QueryState::Open && q.seat != AUTHOR)
}

/// Another question of the meeting is being answered that goes before the deep ones: a seat's quick
/// lookup or the author's own.
fn priority_running(cx: &Ctx, meeting: &str) -> bool {
    cx.store.queries(meeting).unwrap_or_default().iter().any(|q| q.state == QueryState::Running && (q.seat == AUTHOR || is_quick(q)))
}

/// The next query of a seat that is open: a follow-up of a quick lookup (`f`) before the
/// 背後靈's own (`q`), each in the order they were stored. One the meeting has answered already is
/// served from that answer. It is `Running` from now on, so no other call takes it.
fn claim(cx: &Ctx, meeting: &str) -> Result<Option<Next>> {
    let _held = desk_lock();
    let all = cx.store.queries(meeting)?;
    let open = |q: &&Query| q.state == QueryState::Open && q.seat != AUTHOR;
    let Some(mut q) = all.iter().filter(open).find(|q| is_follow_up(q)).or_else(|| all.iter().find(open)).cloned() else {
        return Ok(None);
    };
    if let Some(done) = all.iter().find(|d| d.state == QueryState::Done && !d.answer.is_empty() && d.id != q.id && same_question(&d.question, &q.question)) {
        q.state = QueryState::Done;
        q.answer = done.answer.clone();
        q.sources = done.sources.clone();
        let kept = if done.seat == q.seat {
            Ok(())
        } else {
            let a = SearchAnswer { text: q.answer.clone(), sources: q.sources.clone() };
            cx.store.append_part(meeting, &q.seat, part(BufferSource::Search, &search_text(&q.question, &a))).map(|_| ()).map_err(|e| format!("答案存不進這一席的資料：{e}"))
        };
        if kept.is_err() {
            q.state = QueryState::Failed;
        }
        cx.store.put_query(meeting, &q)?;
        return Ok(Some(Next::Served(q, kept)));
    }
    q.state = QueryState::Running;
    cx.store.put_query(meeting, &q)?;
    Ok(Some(Next::Search(q)))
}

/// The text of a `Search` part: the question, the answer, then one line per page read.
fn search_text(question: &str, a: &SearchAnswer) -> String {
    let mut text = format!("{}\n{}", question.trim(), a.text.trim());
    for s in &a.sources {
        let line = format!("{} {}", s.title.trim(), s.url.trim());
        text.push('\n');
        text.push_str(line.trim());
    }
    text
}

/// What a round of the seats' query requests came to.
#[derive(Debug, Default, PartialEq)]
pub struct Queried {
    /// The seats whose knowledge grew, in table order.
    pub grown: Vec<SeatId>,
    /// The requests that were not answered: the seat, its question, why.
    pub failed: Vec<(SeatId, String, String)>,
}

/// Every open query request of a seat is answered by the search person; an answer becomes a
/// `Search` part of the buffer of the seat that asked. Returns the seats whose knowledge grew and
/// the requests that failed (the conductor then updates the seats, sends their status and tells
/// the author; nothing is sent from here).
pub async fn run_queries(cx: &Ctx, meeting: &str) -> Result<Queried> {
    run_queries_within(cx, meeting, Duration::from_secs(DEEP_SECONDS)).await
}

/// [`run_queries`], each request answered within `within` (the deep tier's deadline): one that is
/// not answered by then is a request that failed, and says so.
pub async fn run_queries_within(cx: &Ctx, meeting: &str, within: Duration) -> Result<Queried> {
    let m = cx.store.meeting(meeting)?;
    let about = about(&m);
    let mut got: Vec<SeatId> = Vec::new();
    let mut failed = Vec::new();
    loop {
        // deep lookups go one at a time and after what the author asked for and what a seat
        // looks up while it speaks: while one of those is being answered, no deep one starts
        // (they wait at most `within`; a quick one has its own, shorter deadline)
        if has_open_deep(cx, meeting) {
            let waited = std::time::Instant::now();
            while priority_running(cx, meeting) && waited.elapsed() < within {
                tokio::time::sleep(PRIORITY_POLL).await;
            }
        }
        let mut q = match claim(cx, meeting)? {
            None => break,
            Some(Next::Served(q, kept)) => {
                match kept {
                    Ok(()) => {
                        if q.seat != AUTHOR && !got.contains(&q.seat) && m.seat(&q.seat).is_some() {
                            got.push(q.seat.clone());
                        }
                    }
                    Err(why) => failed.push((q.seat.clone(), q.question.clone(), why)),
                }
                continue;
            }
            Some(Next::Search(q)) => q,
        };
        // a request of a seat that is not at this table has nowhere to be answered to
        let answer = if m.seat(&q.seat).is_some() {
            match tokio::time::timeout(within, find(cx, &m, &q.question, &about)).await {
                Ok(found) => found,
                Err(_) => Err(Error::Unavailable(format!("查了 {} 秒還沒查完，先放下", within.as_secs().max(1)))),
            }
        } else {
            Err(Error::NotFound(format!("座位 {}", q.seat)))
        };
        match answer {
            Ok(a) => {
                let kept = {
                    let _held = desk_lock();
                    cx.store.append_part(meeting, &q.seat, part(BufferSource::Search, &search_text(&q.question, &a)))
                };
                match kept {
                    Ok(_) => {
                        if !got.contains(&q.seat) {
                            got.push(q.seat.clone());
                        }
                        q.state = QueryState::Done;
                        q.answer = a.text;
                        q.sources = a.sources;
                    }
                    // an answer that could not be kept is a request that failed, not one that is
                    // being answered for ever
                    Err(e) => {
                        q.state = QueryState::Failed;
                        failed.push((q.seat.clone(), q.question.clone(), format!("答案存不進這一席的資料：{e}")));
                    }
                }
            }
            Err(e) => {
                q.state = QueryState::Failed;
                failed.push((q.seat.clone(), q.question.clone(), e.to_string()));
            }
        }
        cx.store.put_query(meeting, &q)?;
    }
    got.sort_by_key(|id| m.seats.iter().position(|s| &s.id == id));
    Ok(Queried { grown: got, failed })
}

// ── the quick tier: a seat looks something up ───────────

/// A request of the quick tier has an id that starts with `k`, the deep tier's follow-up of one
/// that did not finish with `f`; the 背後靈's requests start with `q`. The prefixes are all there is
/// to tell them apart, so that the records need no new field.
pub(crate) fn is_quick(q: &Query) -> bool {
    q.id.starts_with('k')
}

/// A request that carries on in the background after a quick one did not finish: it is not what
/// makes the seat `asking`.
pub(crate) fn is_follow_up(q: &Query) -> bool {
    q.id.starts_with('f')
}

/// What a quick lookup came to, for the seat to report.
#[derive(Debug, Clone, PartialEq)]
pub struct Quick {
    /// The line of the seat's raised hand (「查到了：…」, 「沒查到：…」, 「還沒查完：…」).
    pub line: String,
    /// What the seat reads when it is picked.
    pub arrived: Arrived,
    /// Pages were read: the answer is in the seat's material and in the record.
    pub found: bool,
    /// The deadline came first: the deep tier goes on with the question.
    pub follow_up: bool,
    /// For the meeting's warnings: why nothing was found, or that the deadline came.
    pub warning: Option<String>,
}

/// `text` cut to `max` characters, with `…` when it was longer.
fn cut_chars(text: &str, max: usize) -> String {
    let flat = norm(text);
    let head: String = flat.chars().take(max).collect();
    if flat.chars().count() > max { format!("{head}…") } else { head }
}

/// The seat of request `q` (stored as running) looks it up for the seat: the question goes into
/// the log, the search person answers within `within` at low effort with a few searches, and
/// what came of it is stored, kept in the seat's material and, when pages were read, put in the
/// log as the search person's answer. Never silent: a failure or the deadline is a report with
/// its reason too. `Err` only when the store failed.
pub async fn quick_lookup(cx: &Ctx, meeting: &str, q: Query, within: Duration) -> Result<Quick> {
    let m = cx.store.meeting(meeting)?;
    let search = seat_of(&m, RoleKind::Search).map(|s| s.id.clone()).ok_or_else(|| Error::Invalid("這場會議沒有搜尋人員，開會時請一位入座".into()))?;
    let who = m.name_of(&q.seat);
    said(cx, meeting, Utterance::new(&q.seat, UtteranceKind::Ask, q.question.as_str()))?;
    let mut cloud = seat_of(&m, RoleKind::Search).map(|s| s.role.cloud.clone()).unwrap_or_default();
    cloud.effort = QUICK_EFFORT.into();
    let about = about(&m);
    let mut q = q;
    let got = tokio::time::timeout(within, find_with(cx, &cloud, &q.question, &about)).await;
    let ask = cut_chars(&q.question, REPORT_CHARS);
    let out = match got {
        Ok(Ok(a)) => {
            let kept = {
                let _held = desk_lock();
                cx.store.append_part(meeting, &q.seat, part(BufferSource::Search, &search_text(&q.question, &a)))
            };
            q.state = QueryState::Done;
            q.answer = a.text.clone();
            q.sources = a.sources.clone();
            said(cx, meeting, answer_to(&q.seat, search, &a.text))?;
            let first = sentences(&a.text).first().map(|s| s.to_string()).unwrap_or_else(|| a.text.clone());
            Quick {
                line: format!("查到了：{}", cut_chars(&first, REPORT_CHARS)),
                arrived: Arrived { question: q.question.clone(), text: a.text.clone(), sources: a.sources.iter().map(|s| (s.title.clone(), s.url.clone())).collect(), found: true },
                found: true,
                follow_up: false,
                warning: kept.err().map(|e| format!("{who} 查到的「{ask}」存不進它的資料：{e}")),
            }
        }
        Ok(Err(e)) => {
            q.state = QueryState::Failed;
            Quick {
                line: format!("沒查到：{ask}"),
                arrived: Arrived { question: q.question.clone(), text: e.to_string(), sources: Vec::new(), found: false },
                found: false,
                follow_up: false,
                warning: Some(format!("{who} 要查的「{ask}」沒有查到：{e}")),
            }
        }
        Err(_) => {
            let secs = within.as_secs().max(1);
            q.state = QueryState::Failed;
            Quick {
                line: format!("還沒查完：{ask}"),
                arrived: Arrived { question: q.question.clone(), text: format!("{secs} 秒內還沒查完，目前沒有查到可以引用的網頁。搜尋人員在背景繼續查，查到會放進你的參考資料。"), sources: Vec::new(), found: false },
                found: false,
                follow_up: true,
                warning: Some(format!("{who} 要查的「{ask}」{secs} 秒內沒有查完，先回報，背景繼續查")),
            }
        }
    };
    cx.store.put_query(meeting, &q)?;
    Ok(out)
}

/// The same report from a lookup that was already done (the seat asked the same question again).
pub fn quick_from(q: &Query) -> Quick {
    let first = sentences(&q.answer).first().map(|s| s.to_string()).unwrap_or_else(|| q.answer.clone());
    Quick {
        line: format!("查到了：{}", cut_chars(&first, REPORT_CHARS)),
        arrived: Arrived { question: q.question.clone(), text: q.answer.clone(), sources: q.sources.iter().map(|s| (s.title.clone(), s.url.clone())).collect(), found: true },
        found: true,
        follow_up: false,
        warning: None,
    }
}

// ── rewriting the paper ────────────────────────────────

/// `seat` (echo or the user expert) proposes a rewrite of the paragraph under discussion (the
/// current paragraph of the last place the author was logged at); echo follows `instruction`.
/// The proposal is stored and shown on the second screen.
pub async fn propose(cx: &Ctx, meeting: &str, seat: &str, instruction: &str) -> Result<()> {
    let m = cx.store.meeting(meeting)?;
    let log = cx.store.log(meeting)?;
    let anchor = log
        .iter()
        .rev()
        .find(|u| u.kind == UtteranceKind::Focus)
        .and_then(|u| u.about.clone())
        .ok_or_else(|| Error::Invalid("先把論文捲到要改的那一段".into()))?;
    let who = m.seat(seat).ok_or_else(|| Error::NotFound(format!("座位 {seat}")))?;
    let proposals = cx.store.proposals(meeting)?;
    let doc = m.topic.doc.as_str();
    let p = match who.role.kind {
        RoleKind::Echo => cx.editor.propose(&Rewrite { doc: doc.into(), anchor: anchor.clone(), instruction: instruction.into(), preset: lc_core::Preset::Plain, seat: seat.into() }, &proposals).await?,
        RoleKind::User => {
            // the same rule as echo's: one rewrite waits for the author at a time
            if proposals.iter().any(|p| p.state == ProposalState::Open) {
                return Err(Error::Conflict("先決定上一處改寫".into()));
            }
            cx.stylist.another(doc, &anchor, seat).await?
        }
        _ => return Err(Error::Invalid(format!("{}不能改寫論文，請選 echo 或使用者專家", who.role.name))),
    };
    cx.store.put_proposal(meeting, &p)?;
    cx.emit.emit(meeting, Event::Proposal { proposal: p.clone() });
    let main = main_shown(cx, meeting).await;
    cx.emit.emit(meeting, Event::Screen { screen: Screen { main, second: Some(Shown::Proposal { id: p.id }) } });
    Ok(())
}

/// 同意／不要／退回 for one proposal.
pub async fn decide(cx: &Ctx, meeting: &str, proposal: &str, d: Decision) -> Result<()> {
    let m = cx.store.meeting(meeting)?;
    let p = cx.store.proposals(meeting)?.into_iter().find(|p| p.id == proposal).ok_or_else(|| Error::NotFound(format!("提案 {proposal}")))?;
    // judged on the rewrite as it is stored now, before L-Paper is asked anything: a second 同意
    // or 退回 (a double click) changes neither the paper nor what the first one stored
    let fits = match d {
        Decision::Agree | Decision::Reject => p.state == ProposalState::Open,
        Decision::Undo => p.state == ProposalState::Applied,
    };
    if !fits {
        return Err(Error::Invalid(match d {
            Decision::Undo => "這處改寫沒有寫入，或已經退回了".into(),
            _ => "這處改寫已經決定過了".into(),
        }));
    }
    match cx.editor.decide(&m.topic.doc, &p, d).await {
        Ok(now) => {
            cx.store.put_proposal(meeting, &now)?;
            cx.emit.emit(meeting, Event::Proposal { proposal: now.clone() });
            // the paragraph reads differently now: the discussion is on its new text, so its
            // anchor (the next rewrite starts from it) is logged again, as the one-line place.
            // The paper is read for the section's title only; a paper that cannot be read does
            // not fail the decision (the file name stands in for the title).
            let moved = match d {
                Decision::Agree => Some(now.after.as_str()),
                Decision::Undo => Some(now.before.as_str()),
                Decision::Reject => None,
            };
            let view = cx.store.view(meeting).ok().flatten();
            let paper = if moved.is_some() || view.is_none() { read_paper(cx, &m.topic.doc, PAPER_WAIT).await.ok() } else { None };
            if let Some(text) = moved {
                let anchor = Anchor { file: now.anchor.file.clone(), index: now.anchor.index, hash: anchor_hash(text) };
                let title = paper.as_ref().and_then(|p| p.section(&anchor.file)).map(|s| s.title.clone()).unwrap_or_else(|| anchor.file.clone());
                let at = View { file: anchor.file.clone(), first: anchor.index, last: anchor.index, current: anchor.index };
                said(cx, meeting, focus_on(anchor, &place_line(&title, &at)))?;
            }
            let main = main_from(view, paper.as_ref());
            // a rewrite just written stays on the second screen: that is where 復原 is
            let second = (d == Decision::Agree).then(|| Shown::Proposal { id: now.id.clone() });
            cx.emit.emit(meeting, Event::Screen { screen: Screen { main, second } });
            Ok(())
        }
        // the paragraph changed under an open rewrite: it no longer fits. An undo that L-Paper
        // refuses leaves the rewrite as it is (written), so it can be undone there.
        Err(e @ Error::Conflict(_)) if d == Decision::Agree => {
            // only a rewrite that still waits: one that was written meanwhile keeps its 退回
            if cx.store.proposals(meeting)?.iter().any(|x| x.id == p.id && x.state == ProposalState::Open) {
                let stale = Proposal { state: ProposalState::Stale, ..p };
                cx.store.put_proposal(meeting, &stale)?;
                cx.emit.emit(meeting, Event::Proposal { proposal: stale });
            }
            Err(e)
        }
        Err(e) => Err(e),
    }
}

// ── the minutes ────────────────────────────────────────

/// 整理: when the minutes have grown past what a seat reads of them ([`tidy_due`]), the scribe
/// folds the older items into fewer and the pages are told (`minute` event). Returns whether the
/// minutes were replaced. The newest items, the contradictions and `upto` are kept as they were
/// whatever the scribe sent back; a result that is not shorter is an error and changes nothing.
///
/// Call it while the scribe is not reading ([`note`] writes the same file): the conductor holds
/// its scribe lock for both. Minutes that changed while the scribe was thinking are left alone.
pub async fn tidy(cx: &Ctx, meeting: &str) -> Result<bool> {
    let m = cx.store.meeting(meeting)?;
    let minutes = cx.store.minutes(meeting)?;
    if !tidy_due(&minutes) {
        return Ok(false);
    }
    let tidied = cx.scribe.tidy(&m, &minutes).await?;
    // "shorter" is not "gone": a result with no item at all is not a tidy record
    if tidied.items.is_empty() && !minutes.items.is_empty() {
        return Err(Error::Unavailable("整理後的記錄是空的，記錄照舊".into()));
    }
    if minutes_tokens(&tidied) >= minutes_tokens(&minutes) {
        return Err(Error::Unavailable("整理後沒有變短，記錄照舊".into()));
    }
    let _held = desk_lock();
    if cx.store.minutes(meeting)? != minutes {
        return Ok(false);
    }
    let next = Minutes { items: tidied.items, contradictions: minutes.contradictions, upto: minutes.upto };
    cx.store.put_minutes(meeting, &next)?;
    cx.emit.emit(meeting, Event::Minute { minutes: next });
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use lc_core::fake::Fakes;
    use lc_core::{CardDraft, Search, Source, Store, sample};
    use std::sync::Arc;

    const M: &str = "m0sample";

    /// The sample meeting (40 utterances, `seq` 1001 to 1040) with every seam a fake.
    fn sample_desk() -> (Fakes, Ctx) {
        let f = Fakes::sample(40, 3_000);
        let cx = f.ctx();
        (f, cx)
    }

    /// The sample meeting with an empty log.
    fn empty_desk() -> (Fakes, Ctx) {
        let f = Fakes::new();
        f.store.create(&sample::meeting()).unwrap();
        let cx = f.ctx();
        (f, cx)
    }

    fn talk(cx: &Ctx, seat: &str, text: &str) -> Utterance {
        cx.store.append_utterance(M, Utterance::new(seat, UtteranceKind::Say, text)).unwrap()
    }

    fn since(f: &Fakes, from: usize) -> Vec<String> {
        f.emit.kinds(M)[from..].to_vec()
    }

    fn screen_of(e: &Event) -> &Screen {
        match e {
            Event::Screen { screen } => screen,
            other => panic!("not a screen event: {other:?}"),
        }
    }

    fn first12(text: &str) -> String {
        assert!(text.chars().count() > 12);
        format!("{}…", text.chars().take(12).collect::<String>())
    }

    fn open_query(cx: &Ctx, id: &str, seat: &str, question: &str) {
        let q = Query { id: id.into(), seat: seat.into(), question: question.into(), state: QueryState::Open, answer: String::new(), sources: vec![], at: String::new() };
        cx.store.put_query(M, &q).unwrap();
    }

    fn parked_term(term: &str) -> Parked {
        Parked { term: term.into(), context: format!("{term}要先定義。"), seq: 1002, state: ParkedState::Waiting, draft: None }
    }

    /// A paper that cannot be reached.
    struct Gone;

    impl Gone {
        fn why() -> Error {
            Error::Unavailable("L-Paper 沒有開".into())
        }
    }

    #[async_trait]
    impl lc_core::Paper for Gone {
        async fn list(&self) -> Result<Vec<lc_core::Topic>> {
            Err(Gone::why())
        }
        async fn read(&self, _doc: &str) -> Result<PaperDoc> {
            Err(Gone::why())
        }
        async fn propose(&self, _r: &Rewrite) -> Result<Proposal> {
            Err(Gone::why())
        }
        async fn apply(&self, _doc: &str, _p: &Proposal) -> Result<Proposal> {
            Err(Gone::why())
        }
        async fn undo(&self, _doc: &str, _p: &Proposal) -> Result<Proposal> {
            Err(Gone::why())
        }
        async fn figure(&self, _doc: &str, _file: &str) -> Result<lc_core::Picture> {
            Err(Gone::why())
        }
    }

    // ── step 1: note, tidy ──

    /// The author is at one block of the paper: the view as the page sent it, and the one-line
    /// place the conductor logs when he next speaks (what [`place_line`] writes).
    fn at(cx: &Ctx, file: &str, index: usize) -> View {
        let paper = sample::paper();
        let view = View { file: file.into(), first: index, last: index, current: index };
        cx.store.put_view(M, &view).unwrap();
        let title = paper.section(file).unwrap().title.clone();
        cx.store.append_utterance(M, focus_on(paper.anchor(file, index).unwrap(), &place_line(&title, &view))).unwrap();
        view
    }

    fn long_minutes(items: usize) -> Minutes {
        Minutes {
            items: (0..items).map(|i| lc_core::MinuteItem { at: format!("2026-12-05T09:{:02}:00Z", i % 60), text: "記".repeat(30), refs: vec![1001 + i as u64] }).collect(),
            contradictions: vec![Contradiction { a: 1001, b: 1002, note: "前後不一".into() }],
            upto: 1020,
        }
    }

    /// A scribe that reads nothing and tidies as the closure says.
    struct Tidying<F: Fn(&Minutes) -> Result<Minutes> + Send + Sync>(F);

    #[async_trait]
    impl<F: Fn(&Minutes) -> Result<Minutes> + Send + Sync> lc_core::Scribe for Tidying<F> {
        async fn note(&self, _meeting: &Meeting, _log: &[Utterance], _new: &[Utterance], _minutes: &Minutes) -> Result<lc_core::ScribeOut> {
            Ok(lc_core::ScribeOut::default())
        }
        async fn tidy(&self, _meeting: &Meeting, minutes: &Minutes) -> Result<Minutes> {
            (self.0)(minutes)
        }
    }

    #[tokio::test]
    async fn long_minutes_are_tidied_and_short_ones_are_left() {
        let (f, cx) = sample_desk();
        // short: nothing to do, the scribe is not asked, nothing is sent
        assert!(!tidy(&cx, M).await.unwrap());
        assert_eq!((*f.scribe.tidied.lock().unwrap(), f.emit.kinds(M).len()), (0, 0));

        cx.store.put_minutes(M, &long_minutes(60)).unwrap();
        assert!(tidy(&cx, M).await.unwrap());
        let now = cx.store.minutes(M).unwrap();
        // everything but the newest two is one line that keeps its sources
        assert_eq!(now.items.len(), 3);
        assert_eq!((now.items[0].text.as_str(), now.items[0].refs.len()), ("先前 58 條的整理。", 58));
        assert_eq!((now.upto, now.contradictions.len()), (1020, 1));
        assert_eq!(f.emit.events(M), [Event::Minute { minutes: now }]);
        // short now: not due again, no second call
        assert!(!tidy(&cx, M).await.unwrap());
        assert_eq!(*f.scribe.tidied.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn the_scribe_cannot_change_what_it_was_not_asked_to() {
        // whatever the scribe sends back, the contradictions and `upto` stay as they were
        let (f, mut cx) = sample_desk();
        cx.scribe = Arc::new(Tidying(|m: &Minutes| Ok(Minutes { items: m.items[..2].to_vec(), contradictions: vec![], upto: 5 })));
        cx.store.put_minutes(M, &long_minutes(60)).unwrap();
        assert!(tidy(&cx, M).await.unwrap());
        let now = cx.store.minutes(M).unwrap();
        assert_eq!((now.items.len(), now.upto, now.contradictions), (2, 1020, long_minutes(0).contradictions));
        assert_eq!(f.emit.kinds(M), ["minute"]);
    }

    #[tokio::test]
    async fn a_tidy_that_is_not_shorter_changes_nothing() {
        let (f, mut cx) = sample_desk();
        cx.scribe = Arc::new(Tidying(|m: &Minutes| Ok(m.clone())));
        let long = long_minutes(60);
        cx.store.put_minutes(M, &long).unwrap();
        let e = tidy(&cx, M).await.unwrap_err();
        assert!(matches!(e, Error::Unavailable(_)) && e.to_string() == "整理後沒有變短，記錄照舊", "{e}");
        assert_eq!(cx.store.minutes(M).unwrap(), long);
        assert!(f.emit.kinds(M).is_empty());
        // a scribe that fails says why and changes nothing either
        let (f, mut cx) = sample_desk();
        cx.scribe = Arc::new(Tidying(|_: &Minutes| Err(Error::Unavailable("書記連不上".into()))));
        cx.store.put_minutes(M, &long).unwrap();
        assert!(matches!(tidy(&cx, M).await, Err(Error::Unavailable(m)) if m == "書記連不上"));
        assert_eq!(cx.store.minutes(M).unwrap(), long);
        assert!(f.emit.kinds(M).is_empty());
    }

    #[tokio::test]
    async fn minutes_that_changed_while_the_scribe_tidied_are_left_alone() {
        let (f, mut cx) = sample_desk();
        let store: Arc<dyn Store> = f.store.clone();
        // while the scribe thinks, another reading lands in the minutes
        cx.scribe = Arc::new(Tidying(move |m: &Minutes| {
            let mut later = m.clone();
            later.items.push(lc_core::MinuteItem { at: "2026-12-05T10:00:00Z".into(), text: "新來的一條。".into(), refs: vec![1021] });
            later.upto = 1021;
            store.put_minutes(M, &later)?;
            Ok(Minutes { items: m.items[..2].to_vec(), ..m.clone() })
        }));
        cx.store.put_minutes(M, &long_minutes(60)).unwrap();
        assert!(!tidy(&cx, M).await.unwrap());
        let now = cx.store.minutes(M).unwrap();
        assert_eq!((now.items.len(), now.upto), (61, 1021), "what landed meanwhile is kept, nothing is folded over it");
        assert!(f.emit.kinds(M).is_empty());
    }

    #[tokio::test]
    async fn the_scribe_adds_items_and_raises_a_hand_only_for_a_contradiction() {
        let (f, cx) = sample_desk();
        // the first read: the minutes grow, nobody raises a hand
        assert_eq!(note(&cx, M).await.unwrap(), None);
        let log = cx.store.log(M).unwrap();
        let last_say = log.iter().rev().find(|u| u.kind == UtteranceKind::Say).unwrap().seq;
        let minutes = cx.store.minutes(M).unwrap();
        assert_eq!((minutes.items.len(), minutes.upto, minutes.contradictions.len()), (1, last_say, 0));
        assert_eq!(f.emit.kinds(M), ["minute"]);

        // the next read finds two utterances that do not agree
        let more = talk(&cx, "expert-1", "樹冠覆蓋率在窄街更明顯。");
        f.scribe.contradict(1002, 1003, "前面說三條街，後面說五條。");
        let hand = note(&cx, M).await.unwrap().expect("a contradiction raises a hand");
        let (a, b) = (log.iter().find(|u| u.seq == 1002).unwrap(), log.iter().find(|u| u.seq == 1003).unwrap());
        assert_eq!(hand, Hand { seat: "scribe".into(), line: format!("作者說「{}」，設計說「{}」，前後不一致：前面說三條街，後面說五條。", first12(&a.text), first12(&b.text)) });
        let minutes = cx.store.minutes(M).unwrap();
        assert_eq!(minutes.contradictions, [Contradiction { a: 1002, b: 1003, note: "前面說三條街，後面說五條。".into() }]);
        assert_eq!((minutes.items.len(), minutes.upto), (2, more.seq));
        assert_eq!(f.emit.kinds(M), ["minute", "minute"]);
        match &f.emit.events(M)[1] {
            Event::Minute { minutes: sent } => assert_eq!(sent, &minutes),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_contradiction_must_name_two_real_utterances() {
        let (f, cx) = sample_desk();
        let mut hands = Vec::new();
        // the same utterance twice; one that is not in the log; a good pair; the good pair again, turned round
        for (i, (a, b)) in [(1002, 1002), (1002, 9999), (1002, 1003), (1003, 1002)].into_iter().enumerate() {
            talk(&cx, "expert-1", &format!("第 {i} 次的新發言。"));
            f.scribe.contradict(a, b, "兩句不一致");
            hands.push(note(&cx, M).await.unwrap().is_some());
        }
        assert_eq!(hands, [false, false, true, false]);
        let minutes = cx.store.minutes(M).unwrap();
        assert_eq!(minutes.contradictions.len(), 1);
        assert_eq!((minutes.contradictions[0].a, minutes.contradictions[0].b), (1002, 1003));
        // every read still added its item and told the pages
        assert_eq!(minutes.items.len(), 4);
        assert_eq!(f.emit.kinds(M).len(), 4);
    }

    #[tokio::test]
    async fn nothing_new_means_no_call() {
        let (f, cx) = sample_desk();
        note(&cx, M).await.unwrap();
        assert_eq!(*f.scribe.calls.lock().unwrap(), 1);
        // nothing new: no call, no event
        assert_eq!(note(&cx, M).await.unwrap(), None);
        assert_eq!((*f.scribe.calls.lock().unwrap(), f.emit.kinds(M).len()), (1, 1));
        // a move to a paragraph and a question to the search person are not read either
        cx.store.append_utterance(M, Utterance::new(AUTHOR, UtteranceKind::Focus, "一段論文")).unwrap();
        cx.store.append_utterance(M, Utterance::new(AUTHOR, UtteranceKind::Ask, "一個問題")).unwrap();
        assert_eq!(note(&cx, M).await.unwrap(), None);
        assert_eq!(*f.scribe.calls.lock().unwrap(), 1);
        // an answer is
        cx.store.append_utterance(M, Utterance::new("search", UtteranceKind::Answer, "一個答案")).unwrap();
        note(&cx, M).await.unwrap();
        assert_eq!((*f.scribe.calls.lock().unwrap(), f.emit.kinds(M).len()), (2, 2));
    }

    // ── step 2: spot, parked ──

    #[tokio::test]
    async fn terms_are_parked_up_to_eight_and_the_rest_are_returned() {
        let (f, cx) = sample_desk();
        let names = ["術語一", "術語二", "術語三", "術語四", "術語五", "術語六", "術語七", "術語八", "術語九", "術語十"];
        f.terms.unknown(&names);
        let u = talk(&cx, "expert-1", &names.iter().map(|n| format!("{n}要先定義。")).collect::<String>());

        let left = spot(&cx, M, u.seq).await.unwrap();
        assert_eq!(left, ["術語九", "術語十"]);
        let list = cx.store.parked(M).unwrap();
        assert_eq!(list.len(), 8);
        assert_eq!(list[2], Parked { term: "術語三".into(), context: "術語三要先定義。".into(), seq: u.seq, state: ParkedState::Waiting, draft: None });
        assert_eq!(f.emit.kinds(M), ["parked"]);
        match &f.emit.events(M)[0] {
            Event::Parked { parked } => assert_eq!(parked, &list),
            other => panic!("{other:?}"),
        }

        // the same utterance again: the list is as it was, so nothing is sent; the two are still reported
        assert_eq!(spot(&cx, M, u.seq).await.unwrap(), ["術語九", "術語十"]);
        assert_eq!((cx.store.parked(M).unwrap(), f.emit.kinds(M).len()), (list, 1));
    }

    #[tokio::test]
    async fn only_a_speech_or_an_answer_is_searched_for_terms() {
        let (f, cx) = empty_desk();
        f.terms.unknown(&["術語一"]);
        let focus = cx.store.append_utterance(M, Utterance::new(AUTHOR, UtteranceKind::Focus, "術語一在這一段。")).unwrap();
        let ask = cx.store.append_utterance(M, Utterance::new(AUTHOR, UtteranceKind::Ask, "術語一是什麼？")).unwrap();
        for seq in [focus.seq, ask.seq, 99] {
            assert!(spot(&cx, M, seq).await.unwrap().is_empty());
        }
        assert!(cx.store.parked(M).unwrap().is_empty() && f.emit.kinds(M).is_empty());
        let answer = cx.store.append_utterance(M, Utterance::new("search", UtteranceKind::Answer, "術語一指的是這個。另一句。")).unwrap();
        assert!(spot(&cx, M, answer.seq).await.unwrap().is_empty());
        let list = cx.store.parked(M).unwrap();
        assert_eq!((list.len(), list[0].context.as_str()), (1, "術語一指的是這個。"));
    }

    #[tokio::test]
    async fn a_card_is_drafted_then_saved_and_never_saved_without_a_draft() {
        let (f, cx) = sample_desk();
        cx.store.put_parked(M, &[parked_term("葉面積指數"), parked_term("反照率")]).unwrap();

        // not before there is a draft
        let e = parked(&cx, M, "葉面積指數", ParkedAction::Save).await.unwrap_err();
        assert!(matches!(e, Error::Invalid(_)) && e.to_string().contains("成卡"), "{e}");
        assert!(f.cards.saved.lock().unwrap().is_empty() && f.emit.kinds(M).is_empty());
        // an unknown term
        assert!(matches!(parked(&cx, M, "沒有的詞", ParkedAction::Draft).await, Err(Error::NotFound(_))));

        // draft: the card is made from its context, shown on the second screen
        parked(&cx, M, "葉面積指數", ParkedAction::Draft).await.unwrap();
        assert_eq!(*f.terms.drafted.lock().unwrap(), ["葉面積指數"]);
        let list = cx.store.parked(M).unwrap();
        assert_eq!((list[0].state, list[0].draft.clone()), (ParkedState::Drafted, Some(sample::draft("葉面積指數"))));
        assert_eq!((list[1].state, list[1].draft.is_none()), (ParkedState::Waiting, true));
        assert_eq!(f.emit.kinds(M), ["parked", "screen"]);
        let events = f.emit.events(M);
        assert_eq!(screen_of(&events[1]).second, Some(Shown::Card { term: "葉面積指數".into() }));
        // no view was sent yet: the projection is the paper from its beginning
        assert_eq!(screen_of(&events[1]).main, Screen::paper_at(None, &sample::paper()));

        // save: a pending card, with the sentence it came from
        parked(&cx, M, "葉面積指數", ParkedAction::Save).await.unwrap();
        assert_eq!(*f.cards.saved.lock().unwrap(), [(sample::draft("葉面積指數"), "葉面積指數要先定義。".to_string())]);
        assert_eq!(cx.store.parked(M).unwrap()[0].state, ParkedState::Saved);
        assert_eq!(f.emit.kinds(M), ["parked", "screen", "parked"]);

        // once saved it is neither saved again nor drafted again
        for a in [ParkedAction::Save, ParkedAction::Draft] {
            assert!(matches!(parked(&cx, M, "葉面積指數", a).await, Err(Error::Invalid(_))));
        }
        assert_eq!((f.cards.saved.lock().unwrap().len(), f.emit.kinds(M).len()), (1, 3));
    }

    #[tokio::test]
    async fn a_card_without_a_page_read_is_refused() {
        struct Bare;
        #[async_trait]
        impl lc_core::Terms for Bare {
            async fn spot(&self, _text: &str) -> Result<Vec<String>> {
                Ok(vec![])
            }
            async fn card(&self, term: &str, _context: &str) -> Result<CardDraft> {
                Ok(CardDraft { term: term.into(), body: "沒有來源".into(), sources: vec![] })
            }
        }
        let (f, mut cx) = sample_desk();
        cx.terms = Arc::new(Bare);
        cx.store.put_parked(M, &[parked_term("反照率")]).unwrap();
        assert!(matches!(parked(&cx, M, "反照率", ParkedAction::Draft).await, Err(Error::Unavailable(_))));
        assert_eq!(cx.store.parked(M).unwrap()[0].state, ParkedState::Waiting);
        assert!(f.emit.kinds(M).is_empty());
    }

    #[tokio::test]
    async fn dropping_a_term_removes_it() {
        let (f, cx) = sample_desk();
        cx.store.put_parked(M, &[parked_term("葉面積指數"), parked_term("反照率")]).unwrap();
        parked(&cx, M, "葉面積指數", ParkedAction::Drop).await.unwrap();
        let list = cx.store.parked(M).unwrap();
        assert_eq!(list.iter().map(|p| p.term.as_str()).collect::<Vec<_>>(), ["反照率"]);
        assert_eq!(f.emit.kinds(M), ["parked"]);
        match &f.emit.events(M)[0] {
            Event::Parked { parked } => assert_eq!(parked, &list),
            other => panic!("{other:?}"),
        }
        assert!(matches!(parked(&cx, M, "葉面積指數", ParkedAction::Drop).await, Err(Error::NotFound(_))));
        assert_eq!(f.emit.kinds(M).len(), 1);
    }

    // ── step 3: ask_search, run_queries ──

    #[tokio::test]
    async fn a_search_answer_is_logged_and_shown_with_its_pages() {
        let (f, cx) = sample_desk();
        let before = cx.store.log(M).unwrap().len();
        ask_search(&cx, M, "  樹蔭可以降溫多少？ ").await.unwrap();

        let log = cx.store.log(M).unwrap();
        assert_eq!(log.len(), before + 2);
        let (ask, answer) = (&log[before], &log[before + 1]);
        assert_eq!((ask.seat.as_str(), ask.kind, ask.text.as_str()), (AUTHOR, UtteranceKind::Ask, "樹蔭可以降溫多少？"));
        assert_eq!((answer.seat.as_str(), answer.kind, answer.text.as_str()), ("search", UtteranceKind::Answer, "查到的：樹蔭可以降溫多少？"));

        let queries = cx.store.queries(M).unwrap();
        assert_eq!(queries.len(), 1);
        let q = &queries[0];
        assert_eq!((q.seat.as_str(), q.state, q.question.as_str(), q.answer.as_str()), (AUTHOR, QueryState::Done, "樹蔭可以降溫多少？", "查到的：樹蔭可以降溫多少？"));
        assert_eq!(q.sources, [Source { url: "https://example.org/found".into(), title: "查到的頁面".into() }]);

        assert_eq!(f.emit.kinds(M), ["said", "said", "screen"]);
        let events = f.emit.events(M);
        let screen = screen_of(&events[2]);
        // the main projection stays on the paper where the author looks (here: from its beginning)
        assert_eq!(screen.main, Screen::paper_at(None, &sample::paper()));
        assert_eq!(screen.second, Some(Shown::Answer { text: answer.text.clone(), sources: q.sources.clone() }));

        // an empty question is not asked
        assert!(matches!(ask_search(&cx, M, "  ").await, Err(Error::Invalid(_))));
        assert_eq!((cx.store.log(M).unwrap().len(), f.emit.kinds(M).len()), (before + 2, 3));
    }

    #[tokio::test]
    async fn a_failed_search_says_what_to_do() {
        let (f, cx) = sample_desk();
        f.search.fail(true);
        let before = cx.store.log(M).unwrap().len();
        let e = ask_search(&cx, M, "樹蔭可以降溫多少？").await.unwrap_err();
        assert!(matches!(e, Error::Unavailable(_)));

        // the question stays in the log, there is no answer, the query says it failed
        let log = cx.store.log(M).unwrap();
        assert_eq!((log.len(), log[before].kind), (before + 1, UtteranceKind::Ask));
        assert_eq!(cx.store.queries(M).unwrap()[0].state, QueryState::Failed);
        assert_eq!(f.emit.kinds(M), ["said", "error"]);
        assert_eq!(f.emit.events(M)[1], Event::Error { seat: Some("search".into()), message: e.to_string(), action: "確認網路後再問一次".into() });
    }

    #[tokio::test]
    async fn an_answer_without_a_page_is_refused() {
        struct NoPages;
        #[async_trait]
        impl Search for NoPages {
            async fn answer(&self, _cloud: &lc_core::Cloud, _question: &str, _about: &str) -> Result<SearchAnswer> {
                Ok(SearchAnswer { text: "憑空的答案".into(), sources: vec![] })
            }
        }
        let (f, mut cx) = sample_desk();
        cx.search = Arc::new(NoPages);
        assert!(matches!(ask_search(&cx, M, "問題").await, Err(Error::Unavailable(_))));
        assert_eq!(f.emit.kinds(M), ["said", "error"]);
        assert!(cx.store.log(M).unwrap().iter().all(|u| u.kind != UtteranceKind::Answer));
        open_query(&cx, "q1", "expert-1", "另一個問題");
        let round = run_queries(&cx, M).await.unwrap();
        assert!(round.grown.is_empty());
        // the request that got no page is handed back with its reason, to be told to the author
        assert_eq!(round.failed.iter().map(|(seat, q, why)| (seat.as_str(), q.as_str(), why.contains("沒有讀到任何頁面"))).collect::<Vec<_>>(), [("expert-1", "另一個問題", true)]);
        assert!(cx.store.buffer(M, "expert-1").unwrap().iter().all(|p| p.source != BufferSource::Search));
    }

    #[tokio::test]
    async fn the_search_person_is_told_the_topic_once_in_a_meeting_without_a_document() {
        struct Heard(Arc<std::sync::Mutex<Vec<String>>>);
        #[async_trait]
        impl Search for Heard {
            async fn answer(&self, _cloud: &lc_core::Cloud, _question: &str, about: &str) -> Result<SearchAnswer> {
                self.0.lock().unwrap().push(about.to_string());
                Ok(SearchAnswer { text: "答".into(), sources: vec![Source { url: "https://example.org/a".into(), title: String::new() }] })
            }
        }
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let f = Fakes::new();
        let talk = sample::talk();
        f.store.create(&talk).unwrap();
        let mut cx = f.ctx();
        cx.search = Arc::new(Heard(heard.clone()));
        ask_search(&cx, &talk.id, "修剪紀錄有人用過嗎？").await.unwrap();
        let about = heard.lock().unwrap()[0].clone();
        assert_eq!(about, format!("議題：{}", talk.purpose));
        assert_eq!(about.matches(talk.topic.title.trim_end_matches('…')).count(), 1, "{about}");
        // a meeting with a paper is told as before
        assert_eq!(super::about(&sample::meeting()), format!("{}。目的：{}", sample::meeting().topic.title, sample::meeting().purpose));
    }

    #[tokio::test]
    async fn query_answers_reach_the_seat_that_asked() {
        let (f, cx) = sample_desk();
        open_query(&cx, "q1", "expert-2", "蒸散量怎麼量？");
        open_query(&cx, "q2", "expert-1", "葉面積指數是什麼？");
        open_query(&cx, "q3", "expert-2", "土壤水分的影響？");
        open_query(&cx, "q4", AUTHOR, "作者自己問的");
        let mut done = Query { id: "q5".into(), seat: "expert-3".into(), question: "早就查過".into(), state: QueryState::Done, answer: "有了".into(), sources: vec![], at: String::new() };
        cx.store.put_query(M, &done).unwrap();
        done.id = "q6".into();
        done.state = QueryState::Running;
        cx.store.put_query(M, &done).unwrap();
        let buffers_before: Vec<usize> = ["expert-1", "expert-2", "expert-3"].iter().map(|s| cx.store.buffer(M, s).unwrap().len()).collect();

        // in the order of the table, each seat once
        assert_eq!(run_queries(&cx, M).await.unwrap().grown, ["expert-1", "expert-2"]);
        assert_eq!(*f.search.calls.lock().unwrap(), ["蒸散量怎麼量？", "葉面積指數是什麼？", "土壤水分的影響？"]);
        assert!(f.emit.kinds(M).is_empty(), "the desk sends nothing here");

        let grew = |seat: &str, i: usize| cx.store.buffer(M, seat).unwrap().len() - buffers_before[i];
        assert_eq!((grew("expert-1", 0), grew("expert-2", 1), grew("expert-3", 2)), (1, 2, 0));
        let e1 = cx.store.buffer(M, "expert-1").unwrap();
        let part = e1.last().unwrap();
        assert_eq!(part.source, BufferSource::Search);
        assert_eq!(part.text, "葉面積指數是什麼？\n查到的：葉面積指數是什麼？\n查到的頁面 https://example.org/found");
        assert!(part.seq > 1040, "the store placed it after everything so far");
        let e2 = cx.store.buffer(M, "expert-2").unwrap();
        assert!(e2[e2.len() - 2].text.starts_with("蒸散量怎麼量？") && e2[e2.len() - 1].text.starts_with("土壤水分的影響？"));

        let states: Vec<(String, QueryState)> = cx.store.queries(M).unwrap().into_iter().map(|q| (q.id, q.state)).collect();
        assert_eq!(
            states,
            [
                ("q1".into(), QueryState::Done),
                ("q2".into(), QueryState::Done),
                ("q3".into(), QueryState::Done),
                ("q4".into(), QueryState::Open),
                ("q5".into(), QueryState::Done),
                ("q6".into(), QueryState::Running),
            ]
        );
        let q2 = &cx.store.queries(M).unwrap()[1];
        assert_eq!((q2.answer.as_str(), q2.sources.len()), ("查到的：葉面積指數是什麼？", 1));
        // nothing is open any more: no second search
        assert_eq!(run_queries(&cx, M).await.unwrap(), Queried::default());
        assert_eq!(f.search.calls.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn a_failed_query_does_not_stop_the_others() {
        struct BadOnes;
        #[async_trait]
        impl Search for BadOnes {
            async fn answer(&self, _cloud: &lc_core::Cloud, question: &str, _about: &str) -> Result<SearchAnswer> {
                if question.contains("壞") {
                    return Err(Error::Unavailable("斷線了".into()));
                }
                Ok(SearchAnswer { text: format!("答：{question}"), sources: vec![Source { url: "https://example.org/a".into(), title: String::new() }] })
            }
        }
        let (_f, mut cx) = sample_desk();
        cx.search = Arc::new(BadOnes);
        open_query(&cx, "q1", "expert-1", "壞的問題");
        open_query(&cx, "q2", "expert-2", "好的問題");
        open_query(&cx, "q3", "expert-1", "壞的問題二");
        let n = cx.store.buffer(M, "expert-1").unwrap().len();

        assert_eq!(run_queries(&cx, M).await.unwrap().grown, ["expert-2"]);
        let states: Vec<QueryState> = cx.store.queries(M).unwrap().into_iter().map(|q| q.state).collect();
        assert_eq!(states, [QueryState::Failed, QueryState::Done, QueryState::Failed]);
        assert_eq!(cx.store.buffer(M, "expert-1").unwrap().len(), n, "a failed query gives its seat nothing");
        // a source without a title is just its address
        assert_eq!(cx.store.buffer(M, "expert-2").unwrap().last().unwrap().text, "好的問題\n答：好的問題\nhttps://example.org/a");
    }

    // ── the budget of the deep lookups ──

    fn done_query(cx: &Ctx, id: &str, seat: &str, question: &str, answer: &str) {
        let q = Query { id: id.into(), seat: seat.into(), question: question.into(), state: QueryState::Done, answer: answer.into(), sources: vec![Source { url: "https://example.org/old".into(), title: "舊頁面".into() }], at: String::new() };
        cx.store.put_query(M, &q).unwrap();
    }

    fn seat(cx: &Ctx, id: &str) -> Seat {
        cx.store.meeting(M).unwrap().seat(id).cloned().unwrap()
    }

    fn qs(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_same_question_is_told_by_its_character_pairs() {
        // the rule: lower case, no space, no punctuation; then equal, or Dice over character pairs >= 0.75
        assert!(same_question("行道樹的蒸散量怎麼量？", " 行道樹 的蒸散量 怎麼量 "));
        assert!(same_question("行道樹的蒸散量怎麼量", "行道樹蒸散量怎麼量？"));
        assert!(same_question("Canopy Cover, how to measure?", "canopy cover how to measure"));
        assert!(!same_question("行道樹的根系有多深？", "行道樹的樹冠有多寬？"));
        assert!(!same_question("根系有多深", "樹冠有多寬"));
        assert!(!same_question("", "？？"), "nothing to compare is not the same");
        assert!(!same_question("蒸散量", "樹種"));
    }

    #[tokio::test]
    async fn a_question_already_asked_is_not_searched_again() {
        struct Counting(std::sync::Mutex<Vec<String>>);
        #[async_trait]
        impl Search for Counting {
            async fn answer(&self, _cloud: &lc_core::Cloud, question: &str, _about: &str) -> Result<SearchAnswer> {
                self.0.lock().unwrap().push(question.to_string());
                Ok(SearchAnswer { text: format!("新查到的：{question}"), sources: vec![Source { url: "https://example.org/new".into(), title: "新頁面".into() }] })
            }
        }
        let (_f, mut cx) = sample_desk();
        let counting = Arc::new(Counting(Default::default()));
        cx.search = counting.clone();
        done_query(&cx, "q1", "expert-1", "行道樹的蒸散量怎麼量？", "用液流計。第二句。");

        // another seat's 背後靈 asks it again, spaced and punctuated differently: served from the answer
        let n = cx.store.buffer(M, "expert-2").unwrap().len();
        let offered = offer_queries(&cx, M, &seat(&cx, "expert-2"), &qs(&[" 行道樹的蒸散量 怎麼量 ", "行道樹的根系有多深？"])).unwrap();
        assert_eq!((offered.served, offered.queued, offered.again, offered.over), (1, 1, 0, 0));
        let mine = cx.store.buffer(M, "expert-2").unwrap();
        assert_eq!(mine.len(), n + 1, "the stored answer is in the seat's material");
        assert_eq!(mine.last().unwrap().text, "行道樹的蒸散量 怎麼量\n用液流計。第二句。\n舊頁面 https://example.org/old");
        // the same seat asking again, or the seat that already has it: nothing
        let again = offer_queries(&cx, M, &seat(&cx, "expert-1"), &qs(&["行道樹的蒸散量怎麼量", "行道樹的根系有多深"])).unwrap();
        assert_eq!((again.served, again.queued, again.again), (0, 1, 1), "a question another seat has open is still the seat's own to ask");

        // an open one that the meeting has answered meanwhile is served when its turn comes
        open_query(&cx, "q9", "expert-3", "行道樹的蒸散量怎麼量");
        let round = run_queries(&cx, M).await.unwrap();
        let searched = counting.0.lock().unwrap().clone();
        assert!(searched.iter().all(|q| !q.contains("蒸散量")), "searched: {searched:?}");
        assert!(round.grown.contains(&"expert-3".to_string()));
        let q9 = cx.store.queries(M).unwrap().into_iter().find(|q| q.id == "q9").unwrap();
        assert_eq!((q9.state, q9.answer.as_str()), (QueryState::Done, "用液流計。第二句。"));
        assert!(cx.store.buffer(M, "expert-3").unwrap().last().unwrap().text.contains("用液流計"));
    }

    #[test]
    fn a_seat_never_has_more_than_two_deep_lookups_open() {
        let (_f, cx) = sample_desk();
        let five: Vec<String> = (1..=5).map(|i| format!("完全不同的第{}號問題：{}", i, ["樹冠", "根系", "土壤", "蒸散", "光譜"][i - 1])).collect();
        let o = offer_queries(&cx, M, &seat(&cx, "expert-1"), &five).unwrap();
        assert_eq!((o.queued, o.over), (SEAT_OPEN, 3));
        assert_eq!(cx.store.queries(M).unwrap().iter().filter(|q| q.seat == "expert-1" && q.state == QueryState::Open).count(), SEAT_OPEN);
        // asked again at the next brief: nothing more gets in while those two are open
        let o = offer_queries(&cx, M, &seat(&cx, "expert-1"), &five).unwrap();
        assert_eq!(o.queued, 0);
        // the meeting as a whole has at most four open
        let o = offer_queries(&cx, M, &seat(&cx, "expert-2"), &qs(&["第一條溫度的問題 abc", "第二條光照的問題 xyz", "第三條土壤的問題 def"])).unwrap();
        assert_eq!((o.queued, o.over), (2, 1));
        let o = offer_queries(&cx, M, &seat(&cx, "expert-3"), &qs(&["另外一個沒有關係的問題 qrs"])).unwrap();
        assert_eq!((o.queued, o.over), (0, 1), "the meeting is full: {MEETING_OPEN}");
        let open = cx.store.queries(M).unwrap().iter().filter(|q| q.state == QueryState::Open).count();
        assert_eq!(open, MEETING_OPEN);
    }

    #[test]
    fn dropped_questions_are_said_in_one_line_with_how_many_and_why() {
        let (_f, cx) = sample_desk();
        let five: Vec<String> = (1..=5).map(|i| format!("完全不同的第{}號問題：{}", i, ["樹冠", "根系", "土壤", "蒸散", "光譜"][i - 1])).collect();
        let o = offer_queries(&cx, M, &seat(&cx, "expert-1"), &five).unwrap();
        let w = o.warning.expect("something was left out");
        assert!(w.contains("3 題") && w.contains(&format!("最多同時查 {SEAT_OPEN} 題")) && w.contains(&format!("整場最多 {MEETING_OPEN} 題")), "{w}");
        // nothing left out, nothing to say
        let (_f, cx) = sample_desk();
        assert!(offer_queries(&cx, M, &seat(&cx, "expert-1"), &five[..2]).unwrap().warning.is_none());
    }

    #[tokio::test]
    async fn a_quick_lookup_goes_before_the_deep_ones_here() {
        // a question the author asked is being answered: no deep one starts before it is done
        struct Gate(std::sync::Mutex<Vec<String>>);
        #[async_trait]
        impl Search for Gate {
            async fn answer(&self, _cloud: &lc_core::Cloud, question: &str, _about: &str) -> Result<SearchAnswer> {
                self.0.lock().unwrap().push(question.to_string());
                Ok(SearchAnswer { text: "答".into(), sources: vec![Source { url: "https://example.org/a".into(), title: String::new() }] })
            }
        }
        let (_f, mut cx) = sample_desk();
        let gate = Arc::new(Gate(Default::default()));
        cx.search = gate.clone();
        // a quick lookup of expert-2 is running; a follow-up (f) and a 背後靈's (q) wait, the q stored first
        let k = Query { id: "k1".into(), seat: "expert-2".into(), question: "快問".into(), state: QueryState::Running, answer: String::new(), sources: vec![], at: String::new() };
        cx.store.put_query(M, &k).unwrap();
        open_query(&cx, "q1", "expert-1", "背後靈要的問題甲");
        open_query(&cx, "f1", "expert-2", "沒查完的後續問題乙");
        let cx2 = cx.clone();
        let deep = tokio::spawn(async move { run_queries(&cx2, M).await.unwrap() });
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(gate.0.lock().unwrap().is_empty(), "no deep one starts while a quick one is being answered");
        cx.store.put_query(M, &Query { state: QueryState::Done, ..k }).unwrap();
        deep.await.unwrap();
        // then the follow-up first, one at a time
        assert_eq!(*gate.0.lock().unwrap(), ["沒查完的後續問題乙", "背後靈要的問題甲"]);
    }

    #[tokio::test]
    async fn an_empty_tidy_never_replaces_a_record_that_had_items() {
        struct EmptyTidy;
        #[async_trait]
        impl lc_core::Scribe for EmptyTidy {
            async fn note(&self, _m: &Meeting, _log: &[Utterance], _new: &[Utterance], _minutes: &Minutes) -> Result<lc_core::ScribeOut> {
                Ok(lc_core::ScribeOut::default())
            }
            async fn tidy(&self, _m: &Meeting, _minutes: &Minutes) -> Result<Minutes> {
                Ok(Minutes { items: vec![], contradictions: vec![], upto: 0 })
            }
        }
        let (_f, mut cx) = sample_desk();
        cx.scribe = Arc::new(EmptyTidy);
        let long = lc_core::Minutes { items: (0..80).map(|i| lc_core::MinuteItem { at: String::new(), text: format!("第 {i} 條：{}", "記".repeat(60)), refs: vec![] }).collect(), contradictions: vec![], upto: 1040 };
        cx.store.put_minutes(M, &long).unwrap();
        assert!(tidy_due(&long), "the record is long enough to be tidied");
        // the scribe's tidy comes back with nothing in it
        let e = tidy(&cx, M).await.unwrap_err();
        assert!(e.to_string().contains("空的") && e.to_string().contains("照舊"), "{e}");
        assert_eq!(cx.store.minutes(M).unwrap(), long, "the record is as it was");
    }

    #[tokio::test]
    async fn a_request_of_a_seat_that_is_not_at_the_table_fails() {
        let (f, cx) = sample_desk();
        open_query(&cx, "q1", "expert-9", "沒人問的問題");
        let round = run_queries(&cx, M).await.unwrap();
        assert!(round.grown.is_empty() && round.failed.len() == 1 && round.failed[0].0 == "expert-9", "{round:?}");
        assert_eq!(cx.store.queries(M).unwrap()[0].state, QueryState::Failed);
        assert!(f.search.calls.lock().unwrap().is_empty());
    }

    // ── step 4: propose, decide ──

    #[tokio::test]
    async fn echo_needs_a_paragraph_and_shows_the_rewrite_on_the_second_screen() {
        // the author has not been logged anywhere yet
        let (f, cx) = empty_desk();
        let e = propose(&cx, M, "echo", "短一點").await.unwrap_err();
        assert!(matches!(e, Error::Invalid(_)) && e.to_string() == "先把論文捲到要改的那一段", "{e}");
        assert!(cx.store.proposals(M).unwrap().is_empty() && f.emit.kinds(M).is_empty());

        let view = at(&cx, "intro.tex", 1);
        let n = f.emit.kinds(M).len();
        propose(&cx, M, "echo", "短一點").await.unwrap();

        let paper = sample::paper();
        let before = paper.sections[0].paragraphs[1].clone();
        let stored = cx.store.proposals(M).unwrap();
        assert_eq!(stored.len(), 1);
        let p = &stored[0];
        assert_eq!((p.seat.as_str(), p.state, p.before.as_str(), p.after.as_str()), ("echo", ProposalState::Open, before.as_str(), format!("{before}（改寫）").as_str()));
        assert_eq!(p.anchor, paper.anchor("intro.tex", 1).unwrap());
        assert_eq!(since(&f, n), ["proposal", "screen"]);
        let events = f.emit.events(M);
        assert_eq!(events[n], Event::Proposal { proposal: p.clone() });
        let screen = screen_of(&events[n + 1]);
        // the projection stays on the paper where he looks; the rewrite waits on the second screen
        assert_eq!(screen.main, Some(Shown::Paper { view }));
        assert_eq!(screen.second, Some(Shown::Proposal { id: p.id.clone() }));

        // one rewrite at a time, whoever proposes it
        assert!(matches!(propose(&cx, M, "echo", "再短一點").await, Err(Error::Conflict(_))));
        assert!(matches!(propose(&cx, M, "user", "").await, Err(Error::Conflict(_))));
        assert_eq!(cx.store.proposals(M).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_user_expert_proposes_another_way_and_other_seats_cannot() {
        let (f, cx) = sample_desk();
        at(&cx, "intro.tex", 3);
        for seat in ["scribe", "search", "expert-1"] {
            assert!(matches!(propose(&cx, M, seat, "改").await, Err(Error::Invalid(_))), "{seat}");
        }
        assert!(matches!(propose(&cx, M, "nobody", "改").await, Err(Error::NotFound(_))));
        assert!(cx.store.proposals(M).unwrap().is_empty());

        propose(&cx, M, "user", "").await.unwrap();
        let p = cx.store.proposals(M).unwrap().remove(0);
        assert_eq!((p.seat.as_str(), p.state), ("user", ProposalState::Open));
        assert_eq!(p.anchor, sample::paper().anchor("intro.tex", 3).unwrap());
        assert_eq!(*f.paper.writes.lock().unwrap(), 0);
        // while it waits, echo cannot propose either
        assert!(matches!(propose(&cx, M, "echo", "短一點").await, Err(Error::Conflict(_))));
    }

    #[tokio::test]
    async fn nothing_is_written_before_the_author_agrees() {
        let (f, cx) = sample_desk();
        at(&cx, "intro.tex", 1);
        propose(&cx, M, "echo", "短一點").await.unwrap();
        let id = cx.store.proposals(M).unwrap()[0].id.clone();
        assert_eq!((*f.paper.writes.lock().unwrap(), f.paper.doc.lock().unwrap().clone()), (0, sample::paper()));

        let (n, logged) = (f.emit.kinds(M).len(), cx.store.log(M).unwrap().len());
        decide(&cx, M, &id, Decision::Reject).await.unwrap();
        assert_eq!((*f.paper.writes.lock().unwrap(), f.paper.doc.lock().unwrap().clone()), (0, sample::paper()));
        assert_eq!(cx.store.proposals(M).unwrap()[0].state, ProposalState::Rejected);
        // the paragraph is the same: nothing new in the log, the second screen is cleared
        assert_eq!(cx.store.log(M).unwrap().len(), logged);
        assert_eq!(since(&f, n), ["proposal", "screen"]);
        assert_eq!(screen_of(&f.emit.events(M)[n + 1]).second, None);
        assert!(matches!(decide(&cx, M, "p-none", Decision::Agree).await, Err(Error::NotFound(_))));
    }

    #[tokio::test]
    async fn agreeing_moves_the_discussion_to_the_new_text() {
        let (f, cx) = sample_desk();
        let view = at(&cx, "intro.tex", 1);
        propose(&cx, M, "echo", "短一點").await.unwrap();
        let p = cx.store.proposals(M).unwrap().remove(0);
        let n = f.emit.kinds(M).len();

        decide(&cx, M, &p.id, Decision::Agree).await.unwrap();
        assert_eq!(*f.paper.writes.lock().unwrap(), 1);
        let now = cx.store.proposals(M).unwrap().remove(0);
        assert_eq!((now.state, now.change.is_some()), (ProposalState::Applied, true));

        // the log moves to the paragraph as it reads now: one line of place, with the new anchor
        let new_anchor = f.paper.doc.lock().unwrap().anchor("intro.tex", 1).unwrap();
        let log = cx.store.log(M).unwrap();
        let moved = log.last().unwrap();
        assert_eq!((moved.kind, moved.seat.as_str(), moved.text.as_str()), (UtteranceKind::Focus, AUTHOR, "緒論 第 2 段"));
        assert_eq!(moved.about, Some(new_anchor.clone()));
        assert_ne!(new_anchor.hash, p.anchor.hash);
        assert_eq!(since(&f, n), ["proposal", "said", "screen"]);
        let screen = screen_of(&f.emit.events(M)[n + 2]).clone();
        // the projection stays where he looks; the written rewrite stays on the second screen, where it can be undone
        assert_eq!(screen, Screen { main: Some(Shown::Paper { view }), second: Some(Shown::Proposal { id: p.id.clone() }) });

        // the next rewrite is of the new text
        propose(&cx, M, "echo", "再短一點").await.unwrap();
        assert_eq!(cx.store.proposals(M).unwrap()[1].before, p.after);
    }

    #[tokio::test]
    async fn undo_puts_the_paragraph_back() {
        let (f, cx) = sample_desk();
        let view = at(&cx, "intro.tex", 1);
        propose(&cx, M, "echo", "短一點").await.unwrap();
        let p = cx.store.proposals(M).unwrap().remove(0);
        decide(&cx, M, &p.id, Decision::Agree).await.unwrap();
        let n = f.emit.kinds(M).len();

        decide(&cx, M, &p.id, Decision::Undo).await.unwrap();
        assert_eq!(f.paper.doc.lock().unwrap().clone(), sample::paper());
        assert_eq!(cx.store.proposals(M).unwrap()[0].state, ProposalState::Undone);
        let log = cx.store.log(M).unwrap();
        let moved = log.last().unwrap();
        assert_eq!((moved.kind, moved.text.as_str()), (UtteranceKind::Focus, "緒論 第 2 段"));
        // an undone rewrite leaves the second screen
        assert_eq!(screen_of(f.emit.events(M).last().unwrap()).second, None);
        assert_eq!(moved.about, Some(p.anchor.clone()), "the old text has its old hash again");
        assert_eq!(since(&f, n), ["proposal", "said", "screen"]);
        let screen = screen_of(&f.emit.events(M)[n + 2]).clone();
        assert_eq!(screen, Screen { main: Some(Shown::Paper { view }), second: None });
    }

    #[tokio::test]
    async fn a_decision_does_not_wait_on_a_paper_that_cannot_be_read() {
        let (f, mut cx) = sample_desk();
        at(&cx, "intro.tex", 1);
        propose(&cx, M, "echo", "短一點").await.unwrap();
        let p = cx.store.proposals(M).unwrap().remove(0);
        // the paper is read for the section's title only: without it the file name stands in
        cx.paper = Arc::new(Gone);
        decide(&cx, M, &p.id, Decision::Agree).await.unwrap();
        assert_eq!(*f.paper.writes.lock().unwrap(), 1);
        assert_eq!(cx.store.log(M).unwrap().last().map(|u| u.text.clone()).as_deref(), Some("intro.tex 第 2 段"));
    }

    #[tokio::test]
    async fn the_main_projection_is_the_paper_where_the_author_looks() {
        // a view was sent: it is what is shown, and the paper is not needed for it
        let (f, mut cx) = sample_desk();
        cx.paper = Arc::new(Gone);
        let view = at(&cx, "results.tex", 2);
        ask_search(&cx, M, "問題").await.unwrap();
        assert_eq!(screen_of(f.emit.events(M).last().unwrap()).main, Some(Shown::Paper { view }));
        // no view and a paper that cannot be read: an empty projection, and the search goes on
        let (f, mut cx) = sample_desk();
        cx.paper = Arc::new(Gone);
        ask_search(&cx, M, "問題").await.unwrap();
        assert_eq!(f.emit.kinds(M), ["said", "said", "screen"]);
        assert_eq!(screen_of(f.emit.events(M).last().unwrap()).main, None);
    }

    #[tokio::test]
    async fn a_paragraph_changed_elsewhere_makes_the_proposal_stale() {
        let (f, cx) = sample_desk();
        at(&cx, "intro.tex", 1);
        propose(&cx, M, "echo", "短一點").await.unwrap();
        let p = cx.store.proposals(M).unwrap().remove(0);
        f.paper.edit_outside("intro.tex", 1, "在別處改過的內容。");
        let (n, logged) = (f.emit.kinds(M).len(), cx.store.log(M).unwrap().len());

        let e = decide(&cx, M, &p.id, Decision::Agree).await.unwrap_err();
        assert!(matches!(e, Error::Conflict(_)), "{e}");
        let stale = cx.store.proposals(M).unwrap().remove(0);
        assert_eq!(stale, Proposal { state: ProposalState::Stale, ..p });
        assert_eq!(f.emit.events(M)[n..], [Event::Proposal { proposal: stale }]);
        assert_eq!((*f.paper.writes.lock().unwrap(), cx.store.log(M).unwrap().len()), (0, logged));
    }

    #[tokio::test]
    async fn a_second_agree_or_undo_changes_nothing() {
        let (f, cx) = sample_desk();
        at(&cx, "intro.tex", 1);
        propose(&cx, M, "echo", "短一點").await.unwrap();
        let p = cx.store.proposals(M).unwrap().remove(0);
        decide(&cx, M, &p.id, Decision::Agree).await.unwrap();
        let applied = cx.store.proposals(M).unwrap().remove(0);
        assert!(applied.change.is_some());
        let (n, logged) = (f.emit.kinds(M).len(), cx.store.log(M).unwrap().len());

        // 同意 twice (a double click), then 不要 on what is written: the rewrite stays written, with its 退回
        for d in [Decision::Agree, Decision::Reject] {
            let e = decide(&cx, M, &p.id, d).await.unwrap_err();
            assert!(matches!(e, Error::Invalid(_)), "{e}");
        }
        assert_eq!(cx.store.proposals(M).unwrap().remove(0), applied);
        assert_eq!((*f.paper.writes.lock().unwrap(), f.emit.kinds(M).len(), cx.store.log(M).unwrap().len()), (1, n, logged));

        // 退回 twice: taken back once
        decide(&cx, M, &p.id, Decision::Undo).await.unwrap();
        let (n, writes) = (f.emit.kinds(M).len(), *f.paper.writes.lock().unwrap());
        let e = decide(&cx, M, &p.id, Decision::Undo).await.unwrap_err();
        assert!(matches!(e, Error::Invalid(_)), "{e}");
        assert_eq!(cx.store.proposals(M).unwrap()[0].state, ProposalState::Undone);
        assert_eq!((*f.paper.writes.lock().unwrap(), f.emit.kinds(M).len()), (writes, n));
        assert_eq!(f.paper.doc.lock().unwrap().clone(), sample::paper());
    }

    /// An editor that finds the rewrite written by another 同意 while it was asking L-Paper.
    struct WrittenMeanwhile(Arc<dyn lc_core::Store>);

    #[async_trait]
    impl lc_core::Editor for WrittenMeanwhile {
        async fn propose(&self, _r: &lc_core::Rewrite, _open: &[Proposal]) -> Result<Proposal> {
            Err(Error::Invalid("不在這個測試裡".into()))
        }
        async fn decide(&self, _doc: &str, p: &Proposal, _d: Decision) -> Result<Proposal> {
            self.0.put_proposal(M, &Proposal { state: ProposalState::Applied, change: Some("c1".into()), ..p.clone() })?;
            Err(Error::Conflict("這一段在別處改過了，請重新讀取".into()))
        }
    }

    #[tokio::test]
    async fn a_rewrite_written_meanwhile_is_not_marked_as_no_longer_fitting() {
        let (f, mut cx) = sample_desk();
        at(&cx, "intro.tex", 1);
        propose(&cx, M, "echo", "短一點").await.unwrap();
        let p = cx.store.proposals(M).unwrap().remove(0);
        cx.editor = Arc::new(WrittenMeanwhile(cx.store.clone()));
        let n = f.emit.kinds(M).len();

        let e = decide(&cx, M, &p.id, Decision::Agree).await.unwrap_err();
        assert!(matches!(e, Error::Conflict(_)), "{e}");
        let now = cx.store.proposals(M).unwrap().remove(0);
        assert_eq!((now.state, now.change.as_deref()), (ProposalState::Applied, Some("c1")));
        assert_eq!(f.emit.kinds(M).len(), n);
    }

    #[tokio::test]
    async fn an_undo_that_does_not_fit_leaves_the_rewrite_written() {
        let (f, cx) = sample_desk();
        at(&cx, "intro.tex", 1);
        propose(&cx, M, "echo", "短一點").await.unwrap();
        let p = cx.store.proposals(M).unwrap().remove(0);
        decide(&cx, M, &p.id, Decision::Agree).await.unwrap();
        let applied = cx.store.proposals(M).unwrap().remove(0);
        f.paper.edit_outside("intro.tex", 1, "寫入之後又在別處改過。");
        let n = f.emit.kinds(M).len();

        let e = decide(&cx, M, &p.id, Decision::Undo).await.unwrap_err();
        assert!(matches!(e, Error::Conflict(_)), "{e}");
        // still written, not marked as no longer fitting: nothing was sent, nothing changed
        assert_eq!(cx.store.proposals(M).unwrap().remove(0), applied);
        assert_eq!(f.emit.kinds(M).len(), n);
    }

    #[tokio::test]
    async fn a_refusal_is_returned_and_nothing_is_stored() {
        let (f, cx) = sample_desk();
        at(&cx, "intro.tex", 1);
        propose(&cx, M, "echo", "短一點").await.unwrap();
        let p = cx.store.proposals(M).unwrap().remove(0);
        f.paper.refuse(true);
        let (n, logged) = (f.emit.kinds(M).len(), cx.store.log(M).unwrap().len());

        let e = decide(&cx, M, &p.id, Decision::Agree).await.unwrap_err();
        assert!(matches!(e, Error::Refused(_)), "{e}");
        assert_eq!(cx.store.proposals(M).unwrap(), [p]);
        assert_eq!((f.emit.kinds(M).len(), cx.store.log(M).unwrap().len(), *f.paper.writes.lock().unwrap()), (n, logged, 0));
    }
}
