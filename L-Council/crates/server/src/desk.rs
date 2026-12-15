//! Package B5: the desk: everything in a meeting that is not turn taking. Each function does one
//! thing through the seams of [`lc_core::Ctx`], stores what it made and tells the pages
//! (`cx.emit`). The conductor (`crate::conductor`) calls these; nothing here calls it.
//!
//! The main projection is the paper where the author is looking (`Shown::Paper`, from the stored
//! view). The desk never writes the author's place to the log on its own, except the one line a
//! written or taken-back rewrite leaves (the paragraph now reads differently). The signatures are
//! those of the first batch, less `focus` (the author scrolls now: `Room::look`), plus [`tidy`].

use lc_core::buffer::part;
use lc_core::export::closing_tail;
use lc_core::prompt::{Arrived, UNVERIFIED_MARK};
use lc_core::record::{minutes_tokens, tidy_due};
use lc_core::text::{anchor_hash, new_id, norm, now, sentences};
use lc_core::{
    AUTHOR, Anchor, BufferSource, Contradiction, Ctx, Decision, Error, Event, Hand, Meeting, Minutes, PaperDoc, Parked, ParkedAction, ParkedState, Proposal, ProposalState, Query, QueryState, Result,
    Rewrite, RoleKind, Screen, SearchAnswer, Seat, SeatId, Shown, Utterance, UtteranceKind, View, park,
};
use std::collections::{HashMap, HashSet};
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

/// Resolve the dynamic [`lc_core::SearchProfile`] for a query: the requesting seat's own
/// profile when it has one, else the merged profiles of the meeting's experts.
fn profile_for(m: &Meeting, seat_id: Option<&str>) -> Option<lc_core::SearchProfile> {
    if let Some(sid) = seat_id
        && let Some(s) = m.seat(sid)
        && !s.search.is_empty()
    {
        return Some(s.search.clone());
    }
    let mut merged = lc_core::SearchProfile::default();
    for s in m.seats.iter().filter(|s| s.role.kind == RoleKind::Expert) {
        merged.apis.extend(s.search.apis.iter().cloned());
        merged.venues.extend(s.search.venues.iter().cloned());
        merged.anchors.extend(s.search.anchors.iter().cloned());
    }
    let cleaned = merged.clean();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// The search person's answer; one without a page read is an error, never an answer. `cloud`
/// is the search person's model of this meeting unless the quick tier gives its own.
async fn find(cx: &Ctx, m: &Meeting, question: &str, about: &str, seat_id: Option<&str>) -> Result<SearchAnswer> {
    let cloud = seat_of(m, RoleKind::Search).map(|s| s.role.cloud.clone()).unwrap_or_default();
    let profile = profile_for(m, seat_id);
    find_with(cx, &cloud, question, about, profile.as_ref()).await
}

async fn find_with(cx: &Ctx, cloud: &lc_core::Cloud, question: &str, about: &str, profile: Option<&lc_core::SearchProfile>) -> Result<SearchAnswer> {
    let a = cx.search.answer_with(cloud, question, about, profile).await?;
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
    note_with(cx, meeting, &HashMap::new()).await
}

/// [`note`] where some utterances (by `seq`) hold numbers nobody checked: the scribe reads each of them
/// with the mark [`UNVERIFIED_MARK`] and the numbers after it (the stored utterance is not changed), and
/// is told in its rules what to do with such a line.
pub async fn note_with(cx: &Ctx, meeting: &str, unverified: &HashMap<u64, Vec<String>>) -> Result<Option<Hand>> {
    let m = cx.store.meeting(meeting)?;
    let Some(scribe) = seat_of(&m, RoleKind::Scribe).map(|s| s.id.clone()) else {
        return Ok(None);
    };
    let log = cx.store.log(meeting)?;
    let minutes = cx.store.minutes(meeting)?;
    let model_minutes = cx.store.model_minutes(meeting)?;
    let new: Vec<Utterance> = log.iter().filter(|u| matches!(u.kind, UtteranceKind::Say | UtteranceKind::Answer) && u.seq > minutes.upto).cloned().collect();
    let Some(last) = new.last().map(|u| u.seq) else {
        return Ok(None);
    };
    let marked: Vec<Utterance> = new
        .iter()
        .map(|u| match unverified.get(&u.seq) {
            Some(numbers) if !numbers.is_empty() => Utterance { text: format!("{} {UNVERIFIED_MARK}{}〕", u.text.trim_end(), numbers.join("、")), ..u.clone() },
            _ => u.clone(),
        })
        .collect();
    // Feed the rolling-compressed `model_minutes` (20%-80% of budget) so the scribe never stalls
    // or overflows context on 1-2 hour meetings, while still appending new items to full `minutes`.
    let out = cx.scribe.note(&m, &log, &marked, &model_minutes).await?;

    let _held = desk_lock();
    // the minutes as they are now: another call may have written while the scribe was thinking
    let mut minutes = cx.store.minutes(meeting)?;
    let mut model_minutes = cx.store.model_minutes(meeting)?;
    minutes.items.extend(out.items.iter().cloned());
    model_minutes.items.extend(out.items);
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
        minutes.contradictions.push(c.clone());
        model_minutes.contradictions.push(c);
    }
    minutes.upto = minutes.upto.max(last);
    model_minutes.upto = model_minutes.upto.max(last);
    cx.store.put_minutes(meeting, &minutes)?;
    cx.store.put_model_minutes(meeting, &model_minutes)?;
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
    match find(cx, &m, question, &about(&m), None).await {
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
/// At most this many new lookups a 背後靈 may start at one brief (one exchange of one seat).
pub(crate) const GHOST_PER_BRIEF: usize = 1;
/// At most this many lookups started by the 背後靈 in the meeting, in all (the author's own questions
/// and the lookups a seat promised aloud do not count). They are the requests stored by
/// [`offer_queries`], which have an id starting with `g`.
pub(crate) const GHOST_LOOKUPS_MAX: usize = 15;
/// How often a deep lookup looks whether a quick one or the author's own is still being answered.
const PRIORITY_POLL: Duration = Duration::from_millis(20);

/// A question reduced to what it asks: lower case, no space and no punctuation.
fn flat_question(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// The rule for "the same question again", for every lookup: after [`flat_question`] the two are equal, letter for
/// letter. Nothing looser: whether a question that looks like an earlier one must be looked up is the 背後靈's
/// decision (the author's design; it reads the questions already asked), not this code's. A rule on shared
/// characters cannot tell 「甲市行道樹有幾棵」 from 「乙市行道樹有幾棵」 and served the second from the first's answer.
pub(crate) fn same_question(a: &str, b: &str) -> bool {
    let (a, b) = (flat_question(a), flat_question(b));
    !a.is_empty() && a == b
}

/// The units a question is made of for [`similar_question`]: ASCII words of three letters or
/// digits or more (case-folded, without the stop words), and every pair of neighbouring Chinese
/// characters inside a run that the common function characters (的 與 是 為 …) do not cut.
fn question_units(text: &str) -> HashSet<String> {
    const STOP: [&str; 9] = ["api", "the", "and", "for", "with", "from", "into", "that", "this"];
    const CUT: &str = "的與和是為及或在對有哪些麼嗎呢何否如怎等於並用以其該這個了";
    let mut units = HashSet::new();
    let (mut word, mut run): (String, Vec<char>) = (String::new(), Vec::new());
    let flush_word = |word: &mut String, units: &mut HashSet<String>| {
        if word.chars().count() >= 3 && !STOP.contains(&word.as_str()) {
            units.insert(format!("w:{word}"));
        }
        word.clear();
    };
    let flush_run = |run: &mut Vec<char>, units: &mut HashSet<String>| {
        for w in run.windows(2) {
            units.insert(format!("b:{}{}", w[0], w[1]));
        }
        run.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            flush_run(&mut run, &mut units);
            word.extend(c.to_lowercase());
        } else if ('\u{4e00}'..='\u{9fff}').contains(&c) && !CUT.contains(c) {
            flush_word(&mut word, &mut units);
            run.push(c);
        } else {
            flush_word(&mut word, &mut units);
            flush_run(&mut run, &mut units);
        }
    }
    flush_word(&mut word, &mut units);
    flush_run(&mut run, &mut units);
    units
}

/// A question this long (characters, after [`flat_question`]) can be the same as another by what
/// the two share; a short one only by [`same_question`].
const SIMILAR_MIN_LEN: usize = 12;
/// [`similar_question`]: two texts of any length with this pair Dice say the same thing.
const SAME_TEXT: f64 = 0.75;
/// [`similar_question`]: the pair Dice that makes two long questions the same.
const SIMILAR_DICE: f64 = 0.5;
/// [`similar_question`]: at least this many units shared ...
const SIMILAR_SHARED: usize = 7;
/// ... and this share of the smaller question's units (overlap coefficient).
const SIMILAR_OVERLAP: f64 = 0.35;

/// [`similar_question`]: the smaller question has at least this many units ...
const SIMILAR_CONTAINED_MIN: usize = 2;
/// ... and at least this share of them stand in the other: a question that is asked again inside a longer one
/// (「StreetTree 授權」 in 「StreetTree、Auto Arborist、WHU-STree 授權」).
const SIMILAR_CONTAINED: f64 = 0.8;

/// Pair Dice of two flattened questions (see [`same_question`]).
fn pair_dice(a: &[char], b: &[char]) -> f64 {
    let pairs = |t: &[char]| -> Vec<(char, char)> { t.windows(2).map(|w| (w[0], w[1])).collect() };
    let (pa, mut pb) = (pairs(a), pairs(b));
    if pa.is_empty() || pb.is_empty() {
        return 0.0;
    }
    let total = pa.len() + pb.len();
    let mut shared = 0;
    for p in &pa {
        if let Some(at) = pb.iter().position(|x| x == p) {
            pb.swap_remove(at);
            shared += 1;
        }
    }
    (2 * shared) as f64 / total as f64
}

/// Two texts say the same thing in other words. Only the scribe's closing list uses it (one matter once, for items
/// that cite the same sentences); no lookup is decided by it ([`same_question`] says why). The rule:
/// [`same_question`], a pair Dice of [`SAME_TEXT`], or, for two texts of at least [`SIMILAR_MIN_LEN`]
/// characters, a pair Dice of [`SIMILAR_DICE`], or at least [`SIMILAR_SHARED`] shared units
/// ([`question_units`]) making up [`SIMILAR_OVERLAP`] of the smaller question's. Tuned on four
/// paraphrases of one question about a funding call's page limit and three of one about a
/// street-view service's terms (all must match), and the same service's coverage question and a
/// green-view-index question (must not): the pair Dice alone cannot tell those apart (0.44 to 0.56
/// for the same terms question, 0.35 to 0.43 for the coverage question about the same service;
/// 0.18 to 0.64 for the funding call), so the units carry the rule: the same questions share 7 to
/// 15 units (0.41 to 0.80 of the smaller), different ones at most 6 (0.35).
pub(crate) fn similar_question(a: &str, b: &str) -> bool {
    if same_question(a, b) {
        return true;
    }
    let (fa, fb) = (flat_question(a), flat_question(b));
    if !fa.is_empty() && !fb.is_empty() && pair_dice(&fa, &fb) >= SAME_TEXT {
        return true;
    }
    if fa.len() < SIMILAR_MIN_LEN || fb.len() < SIMILAR_MIN_LEN {
        return false;
    }
    if pair_dice(&fa, &fb) >= SIMILAR_DICE {
        return true;
    }
    let (ua, ub) = (question_units(a), question_units(b));
    let shared = ua.intersection(&ub).count();
    let smaller = ua.len().min(ub.len());
    if smaller >= SIMILAR_CONTAINED_MIN && shared as f64 / smaller as f64 >= SIMILAR_CONTAINED {
        return true;
    }
    smaller > 0 && shared >= SIMILAR_SHARED && shared as f64 / smaller as f64 >= SIMILAR_OVERLAP
}

/// A deep lookup: one a 背後靈 asked for (`q`) or the deep tier's follow-up of a quick one (`f`).
fn is_deep(q: &Query) -> bool {
    q.seat != AUTHOR && !is_quick(q) && !is_echo(q)
}

/// A request that only waits for the answer of the same question asked by another ([`offer_queries`]):
/// it is never searched itself.
fn is_echo(q: &Query) -> bool {
    q.id.starts_with('e')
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
    /// Questions this seat asked before (open, running, failed, or answered for it), or that failed for
    /// another seat: not asked again.
    pub again: usize,
    /// Questions another seat or the author has open (the same words): not searched twice; this
    /// seat gets the answer when it is there.
    pub echoed: usize,
    /// Questions left out because the seat or the meeting already has as many open as it may.
    pub over: usize,
    /// The one line for the meeting's warnings when something was left out for the budget.
    pub warning: Option<String>,
}

/// The questions a seat's 背後靈 asks for, as the deep lookups it gets. Each question is compared
/// with every question of the meeting, whoever asked it and in whatever state ([`same_question`]: the same words),
/// and the other offers of this call: one the meeting has answered already is served from that
/// answer (kept in the seat's material as a search answer would be, no search); one asked before
/// and not answered (open, running, failed; this seat's or another's) is not asked again: the
/// answer of one still running reaches the other seat through the list of questions its 背後靈
/// reads ("別席查到的", with the answer) at its next brief. What is new is stored as an open deep
/// lookup, at most [`GHOST_PER_BRIEF`] per call and [`GHOST_LOOKUPS_MAX`] in the meeting, and
/// while the seat has [`SEAT_OPEN`] and the meeting [`MEETING_OPEN`] open: the rest is dropped,
/// and the answer says how many in one line (never queued for later).
pub fn offer_queries(cx: &Ctx, meeting: &str, seat: &Seat, questions: &[String]) -> Result<Offered> {
    let _held = desk_lock();
    let mut known = cx.store.queries(meeting)?;
    let mut out = Offered::default();
    let mut started = 0;
    for question in questions {
        let question = norm(question);
        if flat_question(&question).is_empty() {
            continue;
        }
        let twins: Vec<Query> = known.iter().filter(|q| same_question(&q.question, &question)).cloned().collect();
        // this seat has asked it (in any words) before: open, running, failed or answered for it
        // (a question that could not be answered is not sent to the web again at every brief)
        if twins.iter().any(|q| q.seat == seat.id) {
            out.again += 1;
            continue;
        }
        // answered already for another seat or the author: the answer goes into this seat's material
        if let Some(done) = twins.iter().find(|q| q.state == QueryState::Done && !q.answer.is_empty()).cloned() {
            let a = SearchAnswer { text: done.answer.clone(), sources: done.sources.clone() };
            cx.store.append_part(meeting, &seat.id, part(BufferSource::Search, &search_text(&question, &a)))?;
            let q = Query { id: new_id("s"), seat: seat.id.clone(), question, state: QueryState::Done, answer: done.answer, sources: done.sources, at: now() };
            cx.store.put_query(meeting, &q)?;
            known.push(q);
            out.served += 1;
            continue;
        }
        // another seat or the author has it open: it is not searched twice; this seat gets the
        // answer when that one is done (an `e` request: [`claim`] serves it from the answer, and
        // it is no lookup of its own, so no budget counts it)
        if twins.iter().any(is_open) {
            let q = Query { id: new_id("e"), seat: seat.id.clone(), question, state: QueryState::Open, answer: String::new(), sources: Vec::new(), at: now() };
            cx.store.put_query(meeting, &q)?;
            known.push(q);
            out.echoed += 1;
            continue;
        }
        // asked before and failed: not asked again
        if !twins.is_empty() {
            out.again += 1;
            continue;
        }
        let mine = known.iter().filter(|q| q.seat == seat.id && is_deep(q) && is_open(q)).count();
        let all = known.iter().filter(|q| is_deep(q) && is_open(q)).count();
        let ghosts = known.iter().filter(|q| is_ghost_lookup(q)).count();
        if mine >= SEAT_OPEN || all >= MEETING_OPEN || started >= GHOST_PER_BRIEF || ghosts >= GHOST_LOOKUPS_MAX {
            out.over += 1;
            continue;
        }
        let q = Query { id: new_id("g"), seat: seat.id.clone(), question, state: QueryState::Open, answer: String::new(), sources: Vec::new(), at: now() };
        cx.store.put_query(meeting, &q)?;
        known.push(q);
        out.queued += 1;
        started += 1;
    }
    if out.over > 0 {
        let who = cx.store.meeting(meeting).map(|m| m.name_of(&seat.id)).unwrap_or_else(|_| seat.id.clone());
        out.warning = Some(format!(
            "{who} 的背後靈這次多要了 {} 題，先放下：它每次最多先查 {GHOST_PER_BRIEF} 題、整場最多 {GHOST_LOOKUPS_MAX} 題，每一席最多同時查 {SEAT_OPEN} 題、整場最多 {MEETING_OPEN} 題同時查；需要的話請直接問搜尋人員",
            out.over
        ));
    }
    Ok(out)
}

/// A lookup the 背後靈 started in the meeting ([`offer_queries`] gives it an id starting with `g`).
fn is_ghost_lookup(q: &Query) -> bool {
    q.id.starts_with('g')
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
    if is_echo(&q) {
        // its twin failed (or is gone): it is not searched on its own account
        q.state = QueryState::Failed;
        cx.store.put_query(meeting, &q)?;
        return Ok(Some(Next::Served(q, Err("同樣的問題另一邊沒有查到，這裡不再重複查".into()))));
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
    /// The cloud is paused ([`crate::llm::paused_in`]): the round stopped there and what is left stays
    /// open. The message of the refused call.
    pub paused: Option<String>,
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
    let mut paused = None;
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
            match tokio::time::timeout(within, find(cx, &m, &q.question, &about, Some(&q.seat))).await {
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
            // the cloud is paused: the question is not answered and not failed, it waits for the cloud
            Err(e) if crate::llm::paused_in(&e.to_string()).is_some() => {
                q.state = QueryState::Open;
                cx.store.put_query(meeting, &q)?;
                paused = Some(e.to_string());
                break;
            }
            Err(e) => {
                q.state = QueryState::Failed;
                failed.push((q.seat.clone(), q.question.clone(), e.to_string()));
            }
        }
        cx.store.put_query(meeting, &q)?;
    }
    got.sort_by_key(|id| m.seats.iter().position(|s| &s.id == id));
    Ok(Queried { grown: got, failed, paused })
}

// ── the quick tier: a seat looks something up ───────────

/// A request of the quick tier has an id that starts with `k`, the deep tier's follow-up of one
/// that did not finish with `f`; the 背後靈's own requests with `q` (written by 會前閱讀) or `g` (asked for at a brief: those count
/// for [`GHOST_LOOKUPS_MAX`]), `e` one that waits for another's answer, `s` an answer copied to another seat. The prefixes are all there is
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
    /// Pages were read: the answer is in the seat's material and in the record (also when the search
    /// person says they did not answer the question: that is in the record too; the line says which).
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

/// The search person's text says the pages did not answer the question, in its first sentence only (a long answer may
/// find one part and say another is missing). The search person's own verdict (`answered: false`) is put there by
/// `roles/search.rs`; this is also the test for an answer stored before it had one: 「沒有回答這個問題」,
/// 「沒有直接回答…」, 「沒有明確回答…」, 「沒有完整回答…」, 「沒有正面回答…」.
pub(crate) fn not_answered(text: &str) -> bool {
    let first = sentences(text).first().copied().unwrap_or(text);
    ["回答", "回應"].iter().any(|w| {
        first.match_indices("沒有").any(|(at, no)| {
            let rest = &first[at + no.len()..];
            let rest = ["直接", "明確", "完整", "正面", "充分"].iter().find_map(|a| rest.strip_prefix(a)).unwrap_or(rest);
            rest.starts_with(w)
        })
    })
}

/// The seat's hand line for an answer: 「查到了：…」 only when the answer was found; else 「沒查到：<question>」.
fn answer_line(question: &str, text: &str) -> String {
    if not_answered(text) {
        return format!("沒查到：{}", cut_chars(question, REPORT_CHARS));
    }
    let first = sentences(text).first().map(|s| s.to_string()).unwrap_or_else(|| text.to_string());
    format!("查到了：{}", cut_chars(&first, REPORT_CHARS))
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
    let profile = profile_for(&m, Some(&q.seat));
    let got = tokio::time::timeout(within, find_with(cx, &cloud, &q.question, &about, profile.as_ref())).await;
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
            // the pages were read and kept; whether they answered is what the label says
            let answered = !not_answered(&a.text);
            Quick {
                line: answer_line(&q.question, &a.text),
                arrived: Arrived { question: q.question.clone(), text: a.text.clone(), sources: a.sources.iter().map(|s| (s.title.clone(), s.url.clone())).collect(), found: answered },
                found: true,
                follow_up: false,
                warning: kept.err().map(|e| format!("{who} 查到的「{ask}」存不進它的資料：{e}")),
            }
        }
        // the cloud is paused: it answers at once, in the way of any lookup that found nothing
        Ok(Err(e)) if crate::llm::paused_in(&e.to_string()).is_some() => {
            q.state = QueryState::Failed;
            Quick {
                line: format!("沒查到：{ask}"),
                arrived: Arrived { question: q.question.clone(), text: "雲端現在不能用，這一題沒有查；等它恢復了可以再問一次。".into(), sources: Vec::new(), found: false },
                found: false,
                follow_up: false,
                // the message itself: the meeting says it once (`Inner::cloud_refused`)
                warning: Some(e.to_string()),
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
    Quick {
        line: answer_line(&q.question, &q.answer),
        arrived: Arrived { question: q.question.clone(), text: q.answer.clone(), sources: q.sources.iter().map(|s| (s.title.clone(), s.url.clone())).collect(), found: !not_answered(&q.answer) },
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

/// 整理 (model rolling compression): when the model's rolling minutes reach 80% of
/// [`lc_core::MINUTES_TOKENS`] ([`tidy_due`]), the scribe folds the older items down to 20% and
/// stores them ONLY in `model_minutes.json`. The author's full record (`minutes.json`, shown in
/// the UI and exported to `minutes.md`) is NEVER shrunk or overwritten.
pub async fn tidy(cx: &Ctx, meeting: &str) -> Result<bool> {
    let m = cx.store.meeting(meeting)?;
    let minutes = cx.store.model_minutes(meeting)?;
    if !tidy_due(&minutes) {
        return Ok(false);
    }
    // the closing list at the end (the wrap-up's 【整理】 items) is never given to the model and never changes
    let at = closing_tail(&minutes.items);
    let (old, closing) = minutes.items.split_at(at);
    if old.is_empty() {
        return Ok(false);
    }
    let head = Minutes { items: old.to_vec(), contradictions: minutes.contradictions.clone(), upto: minutes.upto };
    let tidied = cx.scribe.tidy(&m, &head).await?;
    // "shorter" is not "gone": a result with no item at all is not a tidy record
    if tidied.items.is_empty() {
        return Err(Error::Unavailable("整理後的記錄是空的，記錄照舊".into()));
    }
    if minutes_tokens(&tidied) >= minutes_tokens(&head) {
        return Err(Error::Unavailable("整理後沒有變短，記錄照舊".into()));
    }
    let _held = desk_lock();
    if cx.store.model_minutes(meeting)? != minutes {
        return Ok(false);
    }
    let mut items = tidied.items;
    items.extend_from_slice(closing);
    let next = Minutes { items, contradictions: minutes.contradictions, upto: minutes.upto };
    cx.store.put_model_minutes(meeting, &next)?;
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
        let now = cx.store.model_minutes(M).unwrap();
        // everything but the newest two is one line that keeps its sources
        assert_eq!(now.items.len(), 3);
        assert_eq!((now.items[0].text.as_str(), now.items[0].refs.len()), ("先前 58 條的整理。", 58));
        assert_eq!((now.upto, now.contradictions.len()), (1020, 1));
        // the author's full record stays completely intact and is never shrunk
        assert_eq!(cx.store.minutes(M).unwrap().items.len(), 60);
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
        let now = cx.store.model_minutes(M).unwrap();
        assert_eq!((now.items.len(), now.upto, now.contradictions), (2, 1020, long_minutes(0).contradictions));
        assert_eq!(cx.store.minutes(M).unwrap().items.len(), 60);
        assert_eq!(f.emit.kinds(M).len(), 0);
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

    /// Real paraphrases of one question as three 背後靈 and the author asked them (street-tree test meeting).
    const PAGES: [&str; 4] = [
        "國科會（NSTC）一般研究計畫申請書「研究方法」一節的格式、頁數與必備項目規定為何？",
        "國科會（NSTC）專題研究計畫申請書「研究方法」一節的官方撰寫格式與必要內容、頁數規定",
        "國科會（國家科學及技術委員會）專題研究計畫申請書中「研究方法、進行步驟及執行進度」欄位的最新填寫規定與頁數限制是什麼？",
        "國科會計畫書「研究方法」一節的頁數上限是多少？審查大致怎麼給分？",
    ];
    const TERMS: [&str; 3] = [
        "Google Street View 影像（Static API 與全景）的使用條款是否允許批次下載並用於訓練機器學習模型與學術發表？",
        "Google Street View API 服務條款：學術研究批次下載與儲存街景影像、衍生分析的授權限制",
        "Google Street View 影像用於學術研究時，API 的使用條款對下載、儲存與衍生資料有哪些限制？",
    ];
    const COVERAGE: &str = "台灣各縣市 Google Street View 與 Mapillary 街景影像的涵蓋範圍與拍攝年份為何？";
    const GREEN_VIEW: &str = "以街景影像估算行道樹樹冠覆蓋率或綠視率（Green View Index）的常見定義與計算方式，有哪些已發表的研究和評估指標？";

    /// A question and the same one with more data sets listed (the real run asked both).
    const SHORT_DATA: &str = "StreetTree 授權";
    const LONG_DATA: &str = "StreetTree、Auto Arborist、WHU-STree 授權";

    /// The looser rule (the same thing in other words) is the scribe's, for its closing list: these pairs are what it
    /// was tuned on.
    #[test]
    fn the_same_thing_in_other_words_is_told_for_the_closing_list() {
        // a question whose units are in the other (80% of the smaller) is the same, in both directions
        assert!(similar_question(SHORT_DATA, LONG_DATA) && similar_question(LONG_DATA, SHORT_DATA));
        for group in [&PAGES[..], &TERMS[..]] {
            for (i, first) in group.iter().enumerate() {
                for (j, second) in group.iter().enumerate().filter(|(j, _)| *j != i) {
                    assert!(similar_question(first, second), "{i} / {j}");
                }
            }
        }
        // and it cannot tell one city from another: the reason no lookup is decided by it
        assert!(similar_question("甲市公開的行道樹清冊大概有幾棵樹？", "乙市公開的行道樹清冊大概有幾棵樹？"));
    }

    /// For a lookup only the same words are the same question. A 背後靈 reads what the meeting has asked and decides
    /// what must be looked up (the author's design): a question of its own words is a lookup of its own, whatever
    /// became of the one that looks like it. Before, a rule on shared characters dropped it or served it from the
    /// other's answer, and 「乙市有幾棵」 got the answer about 甲市.
    #[test]
    fn a_question_in_other_words_is_a_lookup_of_its_own() {
        const CITY_A: &str = "甲市公開的行道樹清冊大概有幾棵樹？";
        const CITY_B: &str = "乙市公開的行道樹清冊大概有幾棵樹？";
        for (first, second) in [(PAGES[0], PAGES[1]), (TERMS[0], TERMS[2]), (LONG_DATA, SHORT_DATA), (CITY_A, CITY_B)] {
            assert!(!same_question(first, second), "{first} / {second}");
            // asked by another seat or the author, in whatever state: this one is still looked up
            for (state, asker) in [(QueryState::Open, "expert-1"), (QueryState::Running, "expert-1"), (QueryState::Failed, "expert-1"), (QueryState::Running, AUTHOR)] {
                let (_f, cx) = sample_desk();
                let q = Query { id: "g1".into(), seat: asker.into(), question: first.to_string(), state, answer: String::new(), sources: vec![], at: String::new() };
                cx.store.put_query(M, &q).unwrap();
                let o = offer_queries(&cx, M, &seat(&cx, "expert-2"), &qs(&[second])).unwrap();
                assert_eq!((o.queued, o.again, o.echoed, o.served, o.over), (1, 0, 0, 0, 0), "{first} / {second} {state:?} {asker}");
                assert_eq!(cx.store.queries(M).unwrap().len(), 2);
            }
            // answered for another seat or the author: that answer is not this question's
            for asker in ["expert-1", AUTHOR] {
                let (_f, cx) = sample_desk();
                done_query(&cx, "q1", asker, first, "答案的第一句。");
                let before = cx.store.buffer(M, "expert-2").unwrap().len();
                let o = offer_queries(&cx, M, &seat(&cx, "expert-2"), &qs(&[second])).unwrap();
                assert_eq!((o.queued, o.again, o.served), (1, 0, 0), "{first} / {second} answered by {asker}");
                assert_eq!(cx.store.buffer(M, "expert-2").unwrap().len(), before, "nothing of the other answer is in this seat's material");
            }
            // the same words again (spaces and punctuation aside) are the same question: served, not searched
            let (_f, cx) = sample_desk();
            done_query(&cx, "q1", "expert-1", first, "答案的第一句。");
            let o = offer_queries(&cx, M, &seat(&cx, "expert-2"), &qs(&[&format!(" {first} ！")])).unwrap();
            assert_eq!((o.queued, o.served), (0, 1), "{first}");
        }
    }

    #[test]
    fn different_questions_about_the_same_service_are_both_searched() {
        for terms in TERMS {
            assert!(!similar_question(terms, COVERAGE) && !similar_question(COVERAGE, terms), "{terms}");
            assert!(!similar_question(terms, GREEN_VIEW) && !similar_question(GREEN_VIEW, terms));
        }
        for pages in PAGES {
            for other in TERMS.iter().copied().chain([COVERAGE, GREEN_VIEW]) {
                assert!(!similar_question(pages, other) && !similar_question(other, pages), "{pages} / {other}");
            }
        }
        assert!(!similar_question(COVERAGE, GREEN_VIEW));
        // a short question contained in a long one is the same one only when most of its units are in the long one
        for other in ["Mapillary 影像授權", "Mapillary、Auto Arborist 授權"] {
            assert!(!similar_question(SHORT_DATA, other) && !similar_question(other, SHORT_DATA), "{other}");
        }
        let (_f, cx) = sample_desk();
        assert_eq!(offer_queries(&cx, M, &seat(&cx, "expert-1"), &qs(&[TERMS[0]])).unwrap().queued, 1);
        assert_eq!(offer_queries(&cx, M, &seat(&cx, "expert-2"), &qs(&[COVERAGE])).unwrap().queued, 1);
        assert_eq!(offer_queries(&cx, M, &seat(&cx, "expert-3"), &qs(&[GREEN_VIEW])).unwrap().queued, 1);
        assert_eq!(cx.store.queries(M).unwrap().len(), 3);
        // short questions are told apart by the old rule only
        assert!(!similar_question("頁數上限是多少", "頁數要寫幾頁"));
    }

    #[tokio::test]
    async fn the_ghosts_of_one_exchange_do_not_ask_the_same_thing_twice() {
        struct Counting(std::sync::Mutex<Vec<String>>);
        #[async_trait]
        impl Search for Counting {
            async fn answer(&self, _cloud: &lc_core::Cloud, question: &str, _about: &str) -> Result<SearchAnswer> {
                self.0.lock().unwrap().push(question.to_string());
                Ok(SearchAnswer { text: "上限三十頁。第二句。".into(), sources: vec![Source { url: "https://example.org/p".into(), title: "頁面".into() }] })
            }
        }
        let (_f, mut cx) = sample_desk();
        let counting = Arc::new(Counting(Default::default()));
        cx.search = counting.clone();
        // three seats' 背後靈 finish one after another and each asks the same question (the same words; spaces and
        // punctuation may differ)
        let asked = [PAGES[0].to_string(), format!(" {} ", PAGES[0]), PAGES[0].replace('？', "")];
        let offered: Vec<Offered> = ["expert-1", "expert-2", "expert-3"].iter().zip(&asked).map(|(id, q)| offer_queries(&cx, M, &seat(&cx, id), &qs(&[q])).unwrap()).collect();
        assert_eq!(offered.iter().map(|o| (o.queued, o.echoed, o.again)).collect::<Vec<_>>(), [(1, 0, 0), (0, 1, 0), (0, 1, 0)]);
        let round = run_queries(&cx, M).await.unwrap();
        assert_eq!(counting.0.lock().unwrap().len(), 1, "one search for three seats");
        // the other two got the answer for their own material, copied, and nothing failed
        assert_eq!(round.grown, ["expert-1", "expert-2", "expert-3"]);
        assert!(round.failed.is_empty());
        let all = cx.store.queries(M).unwrap();
        assert_eq!(all.iter().map(|q| (q.seat.as_str(), q.state)).collect::<Vec<_>>(), [("expert-1", QueryState::Done), ("expert-2", QueryState::Done), ("expert-3", QueryState::Done)]);
        for seat in ["expert-2", "expert-3"] {
            assert!(cx.store.buffer(M, seat).unwrap().last().unwrap().text.contains("上限三十頁"), "{seat}");
        }
        // asked again once the answer is there: this seat has it, nothing more
        let n = cx.store.buffer(M, "expert-3").unwrap().len();
        let o = offer_queries(&cx, M, &seat(&cx, "expert-3"), &qs(&[PAGES[0]])).unwrap();
        assert_eq!((o.served, o.queued, o.again), (0, 0, 1));
        assert_eq!(cx.store.buffer(M, "expert-3").unwrap().len(), n);
        // an echo whose twin failed is not searched on its own
        let (_f, mut cx) = sample_desk();
        let counting = Arc::new(Counting(Default::default()));
        cx.search = counting.clone();
        done_query(&cx, "g1", "expert-1", PAGES[0], "");
        let mut failed = cx.store.queries(M).unwrap().remove(0);
        failed.state = QueryState::Failed;
        cx.store.put_query(M, &failed).unwrap();
        open_query(&cx, "e1", "expert-2", PAGES[0]);
        let round = run_queries(&cx, M).await.unwrap();
        assert!(counting.0.lock().unwrap().is_empty() && round.failed.len() == 1, "{:?}", round.failed);
    }

    #[test]
    fn ghost_lookups_stop_at_the_meeting_budget() {
        let (_f, cx) = sample_desk();
        let mut queued = 0;
        let mut last = Offered::default();
        for i in 0..GHOST_LOOKUPS_MAX + 2 {
            let topic = format!("行道樹研究第{i}題：{}", ["樹冠覆蓋率", "根系深度", "土壤含水量", "蒸散量校正", "植生指數", "修剪頻率", "影像分割", "街燈影響"][i % 8]);
            last = offer_queries(&cx, M, &seat(&cx, ["expert-1", "expert-2", "expert-3"][i % 3]), &qs(&[&topic])).unwrap();
            queued += last.queued;
            // answered at once, so that only the budget of the meeting can stop the next one
            for mut q in cx.store.queries(M).unwrap() {
                if q.state == QueryState::Open {
                    q.state = QueryState::Done;
                    q.answer = "答。".into();
                    cx.store.put_query(M, &q).unwrap();
                }
            }
            if i == GHOST_LOOKUPS_MAX - 1 {
                assert_eq!(queued, GHOST_LOOKUPS_MAX);
            }
        }
        assert_eq!(queued, GHOST_LOOKUPS_MAX, "queries past the meeting budget were dropped");
        assert_eq!(last.over, 1);
        let w = last.warning.expect("one warning says it");
        assert!(w.contains(&format!("整場最多 {GHOST_LOOKUPS_MAX} 題")) && w.contains("搜尋人員"), "{w}");
        // dropped, not queued for later
        assert!(cx.store.queries(M).unwrap().iter().all(|q| q.state != QueryState::Open));
    }

    #[test]
    fn the_authors_own_question_does_not_use_the_ghost_budget() {
        let (_f, cx) = sample_desk();
        // six of the author's own questions, a promised lookup and its follow-up, an answer copied to a seat
        for i in 0..6 {
            done_query(&cx, &format!("q{i}"), AUTHOR, &format!("作者問的第{i}件事：{}", ["遮蔭", "光照", "土壤", "風速", "樹齡", "路寬"][i]), "答。");
        }
        done_query(&cx, "k1", "expert-1", "快查的那一題 蒸散量的單位", "答。");
        done_query(&cx, "f1", "expert-1", "跟進的那一題 葉面積的量法", "答。");
        done_query(&cx, "s1", "expert-2", "別席查到的 土壤溫度怎麼量", "答。");
        let o = offer_queries(&cx, M, &seat(&cx, "expert-1"), &qs(&["落葉季節的影像分割誤差"])).unwrap();
        assert_eq!((o.queued, o.over), (1, 0));
        assert_eq!(cx.store.queries(M).unwrap().iter().filter(|q| is_ghost_lookup(q)).count(), 1);
    }

    #[test]
    fn the_same_question_is_the_same_words() {
        // the rule: lower case, no space, no punctuation; then equal, letter for letter
        assert!(same_question("行道樹的蒸散量怎麼量？", " 行道樹 的蒸散量 怎麼量 "));
        assert!(!same_question("行道樹的蒸散量怎麼量", "行道樹蒸散量怎麼量？"), "one character less is other words");
        assert!(!same_question("甲市行道樹每年修剪幾次？", "乙市行道樹每年修剪幾次？"), "one city is not another");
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
        assert_eq!((again.served, again.queued, again.again, again.echoed), (0, 0, 1, 1), "a question another seat has open is not searched a second time: this seat gets its answer");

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

    /// Five different questions (none of them near another).
    fn five_questions() -> Vec<String> {
        qs(&["樹冠覆蓋率怎麼從街景量", "根系深度與路面破壞的關係", "土壤含水量感測器怎麼選", "蒸散量用液流計怎麼校正", "光譜植生指數的季節變化"])
    }

    #[test]
    fn a_seat_never_has_more_than_two_deep_lookups_open() {
        let (_f, cx) = sample_desk();
        let five = five_questions();
        let o = offer_queries(&cx, M, &seat(&cx, "expert-1"), &five).unwrap();
        assert_eq!((o.queued, o.over), (GHOST_PER_BRIEF, five.len() - GHOST_PER_BRIEF), "GHOST_PER_BRIEF new lookups per brief");
        let o = offer_queries(&cx, M, &seat(&cx, "expert-1"), &five[GHOST_PER_BRIEF..]).unwrap();
        assert_eq!((o.queued, o.over), (SEAT_OPEN - GHOST_PER_BRIEF, five.len() - SEAT_OPEN));
        assert_eq!(cx.store.queries(M).unwrap().iter().filter(|q| q.seat == "expert-1" && q.state == QueryState::Open).count(), SEAT_OPEN);
        // asked again at the next brief: nothing more gets in while SEAT_OPEN are open
        let o = offer_queries(&cx, M, &seat(&cx, "expert-1"), &five[SEAT_OPEN..]).unwrap();
        assert_eq!(o.queued, 0);
        // the meeting as a whole has at most MEETING_OPEN open
        let o = offer_queries(&cx, M, &seat(&cx, "expert-2"), &qs(&["溫度與午後氣溫的關係 abc", "光照對遮蔭效果的影響 xyz"])).unwrap();
        assert_eq!((o.queued, o.over), (1, 1), "one new lookup per brief");
        assert_eq!(offer_queries(&cx, M, &seat(&cx, "expert-2"), &qs(&["土壤水分的量測方式 def"])).unwrap().queued, 1);
        let o = offer_queries(&cx, M, &seat(&cx, "expert-2"), &qs(&["第四題超過單席上限 ghi"])).unwrap();
        assert_eq!((o.queued, o.over), (0, 1), "this seat has SEAT_OPEN open");
        let o = offer_queries(&cx, M, &seat(&cx, "expert-3"), &qs(&["另外一個沒有關係的問題 qrs"])).unwrap();
        assert_eq!((o.queued, o.over), (0, 1), "the meeting is full: {MEETING_OPEN}");
        let open = cx.store.queries(M).unwrap().iter().filter(|q| q.state == QueryState::Open).count();
        assert_eq!(open, MEETING_OPEN);
    }

    #[test]
    fn dropped_questions_are_said_in_one_line_with_how_many_and_why() {
        let (_f, cx) = sample_desk();
        let five = five_questions();
        let o = offer_queries(&cx, M, &seat(&cx, "expert-1"), &five).unwrap();
        let w = o.warning.expect("something was left out");
        let dropped = five.len() - GHOST_PER_BRIEF;
        assert!(w.contains(&format!("{dropped} 題")) && w.contains(&format!("最多同時查 {SEAT_OPEN} 題")) && w.contains(&format!("整場最多 {MEETING_OPEN} 題")), "{w}");
        // nothing left out, nothing to say
        let (_f, cx) = sample_desk();
        assert!(offer_queries(&cx, M, &seat(&cx, "expert-1"), &five[..1]).unwrap().warning.is_none());
    }

    fn asked(q: &str) -> Query {
        Query { id: "k1".into(), seat: "expert-1".into(), question: q.into(), state: QueryState::Running, answer: String::new(), sources: vec![], at: String::new() }
    }

    struct Says(&'static str);
    #[async_trait]
    impl Search for Says {
        async fn answer(&self, _cloud: &lc_core::Cloud, _question: &str, _about: &str) -> Result<SearchAnswer> {
            Ok(SearchAnswer { text: self.0.into(), sources: vec![Source { url: "https://example.org/a".into(), title: "頁".into() }] })
        }
    }

    #[tokio::test]
    async fn a_lookup_that_found_nothing_reports_as_not_found() {
        let question = "國科會專題計畫的執行期限最長可以幾年";
        // the search person says the pages did not answer: 沒查到, and the hand is not 查到了
        let (_f, mut cx) = sample_desk();
        cx.search = Arc::new(Says("查到的網頁沒有回答這個問題。其他的是別的條文。"));
        let q = asked(question);
        cx.store.put_query(M, &q).unwrap();
        let out = quick_lookup(&cx, M, q.clone(), Duration::from_secs(5)).await.unwrap();
        assert_eq!(out.line, format!("沒查到：{question}"));
        assert!(!out.arrived.found, "the seat is told it was not found");
        // the same report again from the stored record
        let stored = cx.store.queries(M).unwrap().into_iter().find(|x| x.id == "k1").unwrap();
        let again = quick_from(&stored);
        assert_eq!((again.line.as_str(), again.arrived.found), (out.line.as_str(), false));
        // an answer that was found is 查到了; a long answer that found one part and misses another stays 查到了
        for text in ["上限是三年。第二句。", "上限是三年。但網頁沒有回答這個問題的另一半。"] {
            let (_f, mut cx) = sample_desk();
            cx.search = Arc::new(Says(text));
            let q = asked(question);
            cx.store.put_query(M, &q).unwrap();
            let out = quick_lookup(&cx, M, q, Duration::from_secs(5)).await.unwrap();
            assert_eq!(out.line, "查到了：上限是三年。", "{text}");
            assert!(out.arrived.found);
        }
        assert!(not_answered("查到的網頁沒有回答這個問題。") && !not_answered("上限是三年。網頁沒有回答這個問題。"));
        // the words of the real run (「沒有直接回答」) and its kin, in the first sentence only
        for text in ["查到的網頁沒有直接回答這個問題。只有空拍的摘要。", "網頁沒有明確回答樹的總數。", "網頁沒有完整回答，只有一部分。", "查到的網頁沒有正面回答。"] {
            assert!(not_answered(text), "{text}");
            assert!(answer_line("問題", text).starts_with("沒查到："), "{text}");
        }
        assert!(!not_answered("清冊記載約二十萬棵。"));
        assert!(!not_answered("清冊記載約二十萬棵。網頁沒有直接回答年份。"), "only the first sentence counts");
    }

    /// The closing list at the end of the minutes (the wrap-up's 【整理】 items) is never given to the model and never changes;
    /// the old items before it are tidied as always.
    #[tokio::test]
    async fn a_tidy_never_touches_the_closing_list() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen2 = seen.clone();
        let (_f, mut cx) = sample_desk();
        // a scribe that folds everything it gets into one line: what it is not given it cannot lose
        cx.scribe = Arc::new(Tidying(move |m: &Minutes| {
            seen2.lock().unwrap().extend(m.items.iter().map(|i| i.text.clone()));
            Ok(Minutes { items: vec![lc_core::MinuteItem { at: "2026-12-05T09:00:00Z".into(), text: "舊記錄的整理。".into(), refs: vec![1001] }], ..m.clone() })
        }));
        let closing: Vec<lc_core::MinuteItem> = ["【整理】結論：研究方法沒有單獨的頁數上限。", "【整理】待辦（作者）：確認頁數。", "【整理】未解：兩千張還要補多少張。", "想法：用修剪紀錄當對照。"]
            .iter()
            .map(|t| lc_core::MinuteItem { at: "2026-12-06T09:20:00Z".into(), text: t.to_string(), refs: vec![1005] })
            .collect();
        let mut minutes = long_minutes(60);
        minutes.items.extend(closing.clone());
        cx.store.put_minutes(M, &minutes).unwrap();
        assert!(tidy(&cx, M).await.unwrap());
        let now = cx.store.model_minutes(M).unwrap();
        // the old ones were folded in model_minutes, the closing list is as it was, and full minutes stay intact
        assert_eq!(now.items.len(), 1 + closing.len());
        assert_eq!(&now.items[1..], &closing[..]);
        assert_eq!(cx.store.minutes(M).unwrap().items.len(), 60 + closing.len());
        assert!(seen.lock().unwrap().iter().all(|t| !t.contains("【整理】") && !t.contains("用修剪紀錄")), "{:?}", seen.lock().unwrap().iter().filter(|t| t.contains("整理")).collect::<Vec<_>>());
        assert_eq!(seen.lock().unwrap().len(), 60);

        // nothing but the closing is long enough to be due: nothing is asked, nothing changes
        let (_f, mut cx) = sample_desk();
        let called = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c2 = called.clone();
        cx.scribe = Arc::new(Tidying(move |m: &Minutes| {
            c2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(m.clone())
        }));
        let only = Minutes { items: (0..60).map(|i| lc_core::MinuteItem { at: String::new(), text: format!("【整理】結論：{}", "記".repeat(30 + i % 3)), refs: vec![] }).collect(), contradictions: vec![], upto: 1020 };
        cx.store.put_minutes(M, &only).unwrap();
        assert!(!tidy(&cx, M).await.unwrap());
        assert_eq!((called.load(std::sync::atomic::Ordering::SeqCst), cx.store.minutes(M).unwrap()), (0, only));

        // once the meeting went on (an item after the closing that has a label) it is an old closing and is tidied like the rest
        let (_f, cx) = sample_desk();
        let mut later = long_minutes(60);
        later.items.extend(closing[..3].to_vec());
        later.items.push(lc_core::MinuteItem { at: "2026-12-06T09:30:00Z".into(), text: "待辦（作者）：後來才說的。".into(), refs: vec![1006] });
        cx.store.put_minutes(M, &later).unwrap();
        assert!(tidy(&cx, M).await.unwrap(), "an earlier closing is old minutes");
    }

    #[tokio::test]
    async fn the_scribe_reads_a_marked_copy_and_the_stored_utterance_is_not_changed() {
        struct Reading(std::sync::Mutex<Vec<String>>);
        #[async_trait]
        impl lc_core::Scribe for Reading {
            async fn note(&self, _m: &Meeting, _log: &[Utterance], new: &[Utterance], _minutes: &Minutes) -> Result<lc_core::ScribeOut> {
                self.0.lock().unwrap().extend(new.iter().map(|u| u.text.clone()));
                Ok(lc_core::ScribeOut::default())
            }
            async fn tidy(&self, _m: &Meeting, minutes: &Minutes) -> Result<Minutes> {
                Ok(minutes.clone())
            }
        }
        let (_f, mut cx) = empty_desk();
        let reading = Arc::new(Reading(Default::default()));
        cx.scribe = reading.clone();
        let a = talk(&cx, "expert-1", "一年期至多 30 頁。");
        let b = talk(&cx, "expert-2", "我同意。");
        note_with(&cx, M, &HashMap::from([(a.seq, vec!["30 頁".to_string()])])).await.unwrap();
        let read = reading.0.lock().unwrap().clone();
        assert_eq!(read, [format!("一年期至多 30 頁。 {UNVERIFIED_MARK}30 頁〕"), "我同意。".to_string()], "{b:?}");
        assert!(cx.store.log(M).unwrap().iter().all(|u| !u.text.contains(UNVERIFIED_MARK)));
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
