//! A fake for every seam of [`crate::traits`], for tests and for the page on mock data. Each one
//! keeps what it was asked in memory so a test can look; none touches a file, a model or the
//! network. [`Fakes`] holds one of each and makes a [`Ctx`] from them.

use crate::prompt::StreamItem;
use crate::traits::*;
use crate::types::*;
use crate::{Error, Result};
use async_trait::async_trait;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ── Store ──────────────────────────────────────────────

#[derive(Default)]
struct Mem {
    meeting: Option<Meeting>,
    seq: u64,
    log: Vec<Utterance>,
    buffers: BTreeMap<String, Vec<BufferPart>>,
    queries: Vec<Query>,
    minutes: Minutes,
    parked: Vec<Parked>,
    proposals: Vec<Proposal>,
    briefs: BTreeMap<String, Vec<Brief>>,
    view: Option<View>,
}

/// [`Store`] in memory.
#[derive(Default)]
pub struct MemStore {
    m: Mutex<BTreeMap<String, Mem>>,
    order: Mutex<Vec<String>>,
}

impl MemStore {
    pub fn new() -> MemStore {
        MemStore::default()
    }
    /// A store that already holds the sample meeting: its log and a buffer per expert.
    pub fn with_sample(utterances: usize, tokens_per_seat: usize) -> MemStore {
        let s = MemStore::new();
        let m = crate::sample::meeting();
        s.create(&m).expect("empty store");
        {
            let mut g = lock(&s.m);
            let mem = g.get_mut(&m.id).expect("just created");
            for seat in m.seats.iter().filter(|x| matches!(x.role.kind, RoleKind::Expert | RoleKind::User)) {
                mem.buffers.insert(seat.id.clone(), crate::sample::buffer(&seat.id, tokens_per_seat));
            }
            mem.log = crate::sample::log(&m, utterances);
            mem.seq = mem.log.last().map(|u| u.seq).unwrap_or(1000);
        }
        s
    }
    fn with<T>(&self, id: &str, f: impl FnOnce(&mut Mem) -> T) -> Result<T> {
        lock(&self.m).get_mut(id).map(f).ok_or_else(|| Error::NotFound(format!("會議 {id}")))
    }
}

/// The latest version of every key, in the order the keys first appeared ([`Store::briefs`]).
pub fn latest_briefs(all: &[Brief]) -> Vec<Brief> {
    let mut out: Vec<Brief> = Vec::new();
    for b in all {
        match out.iter_mut().find(|x| x.key == b.key) {
            Some(x) => {
                if b.version >= x.version {
                    *x = b.clone();
                }
            }
            None => out.push(b.clone()),
        }
    }
    out
}

impl Store for MemStore {
    fn create(&self, m: &Meeting) -> Result<()> {
        if !crate::text::valid_id(&m.id) {
            return Err(Error::Invalid(format!("會議的 id 不能用：{}", m.id)));
        }
        let mut g = lock(&self.m);
        if g.contains_key(&m.id) {
            return Err(Error::Conflict(format!("已經有這場會議：{}", m.id)));
        }
        g.insert(m.id.clone(), Mem { meeting: Some(m.clone()), ..Default::default() });
        lock(&self.order).push(m.id.clone());
        Ok(())
    }
    fn meetings(&self) -> Result<Vec<Meeting>> {
        let g = lock(&self.m);
        Ok(lock(&self.order).iter().rev().filter_map(|id| g.get(id).and_then(|m| m.meeting.clone())).collect())
    }
    fn meeting(&self, id: &str) -> Result<Meeting> {
        self.with(id, |m| m.meeting.clone())?.ok_or_else(|| Error::NotFound(format!("會議 {id}")))
    }
    fn append_utterance(&self, id: &str, mut u: Utterance) -> Result<Utterance> {
        self.with(id, |m| {
            m.seq += 1;
            u.seq = m.seq;
            if u.at.is_empty() {
                u.at = crate::text::now();
            }
            m.log.push(u.clone());
            u
        })
    }
    fn log(&self, id: &str) -> Result<Vec<Utterance>> {
        self.with(id, |m| m.log.clone())
    }
    fn append_part(&self, id: &str, seat: &str, mut part: BufferPart) -> Result<BufferPart> {
        self.with(id, |m| {
            m.seq += 1;
            part.seq = m.seq;
            if part.at.is_empty() {
                part.at = crate::text::now();
            }
            m.buffers.entry(seat.to_string()).or_default().push(part.clone());
            part
        })
    }
    fn buffer(&self, id: &str, seat: &str) -> Result<Vec<BufferPart>> {
        self.with(id, |m| m.buffers.get(seat).cloned().unwrap_or_default())
    }
    fn replace_buffer(&self, id: &str, seat: &str, parts: &[BufferPart]) -> Result<()> {
        self.with(id, |m| {
            m.buffers.insert(seat.to_string(), parts.to_vec());
        })
    }
    fn put_brief(&self, id: &str, seat: &str, mut b: Brief) -> Result<Brief> {
        self.with(id, |m| {
            let all = m.briefs.entry(seat.to_string()).or_default();
            b.version = all.iter().filter(|x| x.key == b.key).map(|x| x.version).max().unwrap_or(0) + 1;
            if b.at.is_empty() {
                b.at = crate::text::now();
            }
            all.push(b.clone());
            b
        })
    }
    fn briefs(&self, id: &str, seat: &str) -> Result<Vec<Brief>> {
        self.with(id, |m| latest_briefs(m.briefs.get(seat).map(Vec::as_slice).unwrap_or(&[])))
    }
    fn view(&self, id: &str) -> Result<Option<View>> {
        self.with(id, |m| m.view.clone())
    }
    fn put_view(&self, id: &str, v: &View) -> Result<()> {
        self.with(id, |m| m.view = Some(v.clone()))
    }
    fn put_query(&self, id: &str, q: &Query) -> Result<()> {
        self.with(id, |m| match m.queries.iter_mut().find(|x| x.id == q.id) {
            Some(x) => *x = q.clone(),
            None => m.queries.push(q.clone()),
        })
    }
    fn queries(&self, id: &str) -> Result<Vec<Query>> {
        self.with(id, |m| m.queries.clone())
    }
    fn minutes(&self, id: &str) -> Result<Minutes> {
        self.with(id, |m| m.minutes.clone())
    }
    fn put_minutes(&self, id: &str, v: &Minutes) -> Result<()> {
        self.with(id, |m| m.minutes = v.clone())
    }
    fn parked(&self, id: &str) -> Result<Vec<Parked>> {
        self.with(id, |m| m.parked.clone())
    }
    fn put_parked(&self, id: &str, p: &[Parked]) -> Result<()> {
        self.with(id, |m| m.parked = p.to_vec())
    }
    fn proposals(&self, id: &str) -> Result<Vec<Proposal>> {
        self.with(id, |m| m.proposals.clone())
    }
    fn put_proposal(&self, id: &str, p: &Proposal) -> Result<()> {
        self.with(id, |m| match m.proposals.iter_mut().find(|x| x.id == p.id) {
            Some(x) => *x = p.clone(),
            None => m.proposals.push(p.clone()),
        })
    }
    fn warnings(&self, _id: &str) -> Vec<String> {
        Vec::new()
    }
}

// ── Turns ──────────────────────────────────────────────

/// [`Turns`] that answers each event with the next scripted list of commands (nothing once the
/// script is used up) and keeps the events it was fed.
#[derive(Default)]
pub struct ScriptedTurns {
    pub script: Arc<Mutex<VecDeque<Vec<Command>>>>,
    pub fed: Arc<Mutex<Vec<TurnEvent>>>,
}

impl Turns for ScriptedTurns {
    fn step(&mut self, ev: TurnEvent) -> Vec<Command> {
        lock(&self.fed).push(ev);
        lock(&self.script).pop_front().unwrap_or_default()
    }
    fn state(&self) -> TurnState {
        TurnState::default()
    }
}

// ── Speaker ────────────────────────────────────────────

/// [`Speaker`]: a seat raises its hand with the line set for it ([`TalkingSpeaker::line`]), else
/// passes; a speech is four generated sentences, handed over sentence by sentence.
#[derive(Default)]
pub struct TalkingSpeaker {
    lines: Mutex<BTreeMap<String, String>>,
    failing: Mutex<Vec<String>>,
    /// `("hand" | "speak", seat, the line given)`.
    pub calls: Mutex<Vec<(String, String, Option<String>)>>,
    /// The request text of every call ([`crate::prompt::Context::user`] of the situation).
    pub streams: Mutex<Vec<String>>,
}

impl TalkingSpeaker {
    pub fn line(&self, seat: &str, line: &str) {
        lock(&self.lines).insert(seat.into(), line.into());
    }
    /// This seat's calls fail from now on.
    pub fn fail(&self, seat: &str) {
        lock(&self.failing).push(seat.into());
    }
    fn seen(&self, kind: &str, s: &Situation) -> Result<()> {
        lock(&self.calls).push((kind.into(), s.seat.id.clone(), s.line.clone()));
        lock(&self.streams).push(crate::prompt::stream(&s.items, &s.meeting));
        if lock(&self.failing).contains(&s.seat.id) {
            return Err(Error::Unavailable(format!("{} 現在不能發言", s.seat.role.name)));
        }
        Ok(())
    }
}

#[async_trait]
impl Speaker for TalkingSpeaker {
    async fn hand(&self, s: &Situation) -> Result<Option<String>> {
        self.seen("hand", s)?;
        Ok(lock(&self.lines).get(&s.seat.id).cloned())
    }
    async fn read(&self, s: &Situation) -> Result<bool> {
        self.seen("read", s)?;
        Ok(true)
    }
    async fn speak(&self, s: &Situation, on: OnPiece<'_>) -> Result<String> {
        self.seen("speak", s)?;
        let text = crate::sample::text(&format!("{}{}", s.seat.id, s.items.len() + s.scene.recent.len()), 4);
        for piece in crate::text::sentences(&text) {
            on(piece);
        }
        Ok(text)
    }
}

// ── Ghost ──────────────────────────────────────────────

/// [`Ghost`]: appends one line about the exchange and asks the questions queued for the seat.
#[derive(Default)]
pub struct QuietGhost {
    questions: Mutex<BTreeMap<String, VecDeque<String>>>,
    link: Mutex<BTreeMap<String, Link>>,
    /// The seats updated, in order.
    pub calls: Mutex<Vec<String>>,
    /// What every [`Ghost::brief`] call was given, in order.
    pub briefs: Mutex<Vec<BriefIn>>,
}

impl QuietGhost {
    /// The seat's next update asks this.
    pub fn ask(&self, seat: &str, question: &str) {
        lock(&self.questions).entry(seat.into()).or_default().push_back(question.into());
    }
    /// The seat's updates end like this from now on (`Slow`, `Off`: nothing is appended).
    pub fn link(&self, seat: &str, link: Link) {
        lock(&self.link).insert(seat.into(), link);
    }
}

#[async_trait]
impl Ghost for QuietGhost {
    async fn update(&self, input: GhostIn) -> GhostOut {
        lock(&self.calls).push(input.seat.id.clone());
        let link = lock(&self.link).get(&input.seat.id).copied().unwrap_or(Link::Ok);
        if link != Link::Ok {
            return GhostOut { status: SeatStatus { link, ..input.before }, append: vec![], queries: vec![], why: None };
        }
        let queries: Vec<String> = lock(&self.questions).get_mut(&input.seat.id).and_then(|q| q.pop_front()).into_iter().collect();
        GhostOut {
            status: SeatStatus { seat: input.seat.id.clone(), link, updated: Some(crate::text::now()), asking: !queries.is_empty() },
            append: vec![format!("{} 補充：這次談了 {} 則。", input.seat.role.name, input.exchange.len())],
            queries,
            why: None,
        }
    }
    async fn fold(&self, _meeting: &Meeting, _seat: &Seat, parts: &[BufferPart]) -> Result<String> {
        Ok(format!("先前 {} 段資料的整理。", parts.len()))
    }
    async fn brief(&self, input: BriefIn) -> BriefOut {
        lock(&self.calls).push(input.seat.id.clone());
        lock(&self.briefs).push(input.clone());
        let link = lock(&self.link).get(&input.seat.id).copied().unwrap_or(Link::Ok);
        if link != Link::Ok {
            return BriefOut { status: SeatStatus { link, ..input.before }, brief: None, overall: None, queries: vec![], why: Some("假的背後靈現在連不上".into()), notes: vec![] };
        }
        let queries: Vec<String> = lock(&self.questions).get_mut(&input.seat.id).and_then(|q| q.pop_front()).into_iter().collect();
        let title = input.paper.section(&input.part).map(|s| s.title.clone()).unwrap_or_else(|| input.part.clone());
        BriefOut {
            status: SeatStatus { seat: input.seat.id.clone(), link, updated: Some(crate::text::now()), asking: !queries.is_empty() },
            brief: Some(format!("{} 對「{title}」的資料：讀了 {} 份材料、{} 則發言，這次談了 {} 則。", input.seat.role.name, input.library.len(), input.log.len(), input.exchange.len())),
            overall: input.overall.is_none().then(|| format!("{} 對全篇的資料。", input.seat.role.name)),
            queries,
            why: None,
            notes: vec![],
        }
    }
}

// ── Search, Terms, Cards ───────────────────────────────

/// [`Search`]: an answer naming the question, with one page; fails after [`WebSearch::fail`].
#[derive(Default)]
pub struct WebSearch {
    failing: Mutex<bool>,
    pub calls: Mutex<Vec<String>>,
    /// The model every call was asked to use, in order.
    pub clouds: Mutex<Vec<Cloud>>,
}

impl WebSearch {
    pub fn fail(&self, on: bool) {
        *lock(&self.failing) = on;
    }
}

#[async_trait]
impl Search for WebSearch {
    async fn answer(&self, cloud: &Cloud, question: &str, _about: &str) -> Result<SearchAnswer> {
        lock(&self.calls).push(question.to_string());
        lock(&self.clouds).push(cloud.clone());
        if *lock(&self.failing) {
            return Err(Error::Unavailable("現在不能上網查".into()));
        }
        Ok(SearchAnswer { text: format!("查到的：{question}"), sources: vec![Source { url: "https://example.org/found".into(), title: "查到的頁面".into() }] })
    }
}

/// [`Terms`]: spots the terms it was told to know as "not known yet" ([`KnownTerms::unknown`]).
#[derive(Default)]
pub struct KnownTerms {
    unknown: Mutex<Vec<String>>,
    pub drafted: Mutex<Vec<String>>,
}

impl KnownTerms {
    pub fn unknown(&self, terms: &[&str]) {
        *lock(&self.unknown) = terms.iter().map(|t| t.to_string()).collect();
    }
}

#[async_trait]
impl Terms for KnownTerms {
    async fn spot(&self, text: &str) -> Result<Vec<String>> {
        Ok(lock(&self.unknown).iter().filter(|t| text.contains(t.as_str())).cloned().collect())
    }
    async fn card(&self, term: &str, _context: &str) -> Result<CardDraft> {
        lock(&self.drafted).push(term.to_string());
        Ok(crate::sample::draft(term))
    }
}

/// [`Cards`]: keeps what was saved.
#[derive(Default)]
pub struct SavedCards {
    pub saved: Mutex<Vec<(CardDraft, String)>>,
}

#[async_trait]
impl Cards for SavedCards {
    async fn save_pending(&self, draft: &CardDraft, from: &str) -> Result<String> {
        lock(&self.saved).push((draft.clone(), from.to_string()));
        Ok("待審卡".into())
    }
}

// ── Scribe ─────────────────────────────────────────────

/// [`Scribe`]: one item per call; the contradictions queued with [`ShortScribe::contradict`].
#[derive(Default)]
pub struct ShortScribe {
    next: Mutex<VecDeque<Contradiction>>,
    pub calls: Mutex<usize>,
    /// How often the minutes were tidied.
    pub tidied: Mutex<usize>,
}

impl ShortScribe {
    pub fn contradict(&self, a: u64, b: u64, note: &str) {
        lock(&self.next).push_back(Contradiction { a, b, note: note.into() });
    }
}

#[async_trait]
impl Scribe for ShortScribe {
    async fn note(&self, _meeting: &Meeting, _log: &[Utterance], new: &[Utterance], _minutes: &Minutes) -> Result<ScribeOut> {
        *lock(&self.calls) += 1;
        if new.is_empty() {
            return Ok(ScribeOut::default());
        }
        Ok(ScribeOut {
            items: vec![MinuteItem { at: new[0].at.clone(), text: format!("談了 {} 則。", new.len()), refs: new.iter().map(|u| u.seq).collect() }],
            contradictions: lock(&self.next).pop_front().into_iter().collect(),
        })
    }
    async fn tidy(&self, _meeting: &Meeting, minutes: &Minutes) -> Result<Minutes> {
        *lock(&self.tidied) += 1;
        // everything but the newest two items becomes one line that keeps their refs
        let keep = minutes.items.len().saturating_sub(2);
        let (old, new) = minutes.items.split_at(keep);
        let mut items = Vec::new();
        if let Some(first) = old.first() {
            items.push(MinuteItem { at: first.at.clone(), text: format!("先前 {} 條的整理。", old.len()), refs: old.iter().flat_map(|i| i.refs.clone()).collect() });
        }
        items.extend(new.iter().cloned());
        Ok(Minutes { items, ..minutes.clone() })
    }
}

// ── Paper, Editor, Stylist ─────────────────────────────

/// [`Paper`]: the sample paper in memory, with L-Paper's rules that matter here (a changed
/// paragraph is a conflict; an undo puts the old text back).
pub struct DeskPaper {
    pub doc: Mutex<PaperDoc>,
    /// How many times the paper was written.
    pub writes: Mutex<usize>,
    refuse: Mutex<bool>,
    n: Mutex<u64>,
}

impl Default for DeskPaper {
    fn default() -> Self {
        DeskPaper { doc: Mutex::new(crate::sample::paper()), writes: Mutex::new(0), refuse: Mutex::new(false), n: Mutex::new(0) }
    }
}

impl DeskPaper {
    /// L-Paper refuses every write from now on.
    pub fn refuse(&self, on: bool) {
        *lock(&self.refuse) = on;
    }
    /// Somebody edits a paragraph outside the meeting.
    pub fn edit_outside(&self, file: &str, index: usize, text: &str) {
        let mut d = lock(&self.doc);
        if let Some(p) = d.sections.iter_mut().find(|s| s.file == file).and_then(|s| s.paragraphs.get_mut(index)) {
            *p = text.to_string();
        }
    }
    fn set(&self, a: &Anchor, expect: &str, text: &str) -> Result<()> {
        if *lock(&self.refuse) {
            return Err(Error::Refused("L-Paper 拒絕了這次寫入".into()));
        }
        let mut d = lock(&self.doc);
        let p = d.sections.iter_mut().find(|s| s.file == a.file).and_then(|s| s.paragraphs.get_mut(a.index)).ok_or_else(|| Error::NotFound(format!("{} 第 {} 段", a.file, a.index + 1)))?;
        if crate::text::norm(p) != crate::text::norm(expect) {
            return Err(Error::Conflict("這一段在別處改過了，請重新讀取".into()));
        }
        *p = text.to_string();
        *lock(&self.writes) += 1;
        Ok(())
    }
}

#[async_trait]
impl Paper for DeskPaper {
    async fn list(&self) -> Result<Vec<Topic>> {
        let d = lock(&self.doc);
        Ok(vec![Topic { app: "pc".into(), doc: d.name.clone(), title: d.title.clone() }])
    }
    async fn read(&self, doc: &str) -> Result<PaperDoc> {
        let d = lock(&self.doc);
        if d.name != doc {
            return Err(Error::NotFound(format!("論文 {doc}")));
        }
        Ok(d.clone())
    }
    async fn propose(&self, r: &Rewrite) -> Result<Proposal> {
        let before = lock(&self.doc).paragraph(&r.anchor).map(String::from).ok_or_else(|| Error::Conflict("這一段在別處改過了，請重新讀取".into()))?;
        let mut n = lock(&self.n);
        *n += 1;
        Ok(Proposal {
            id: format!("p{}", *n),
            seat: r.seat.clone(),
            anchor: r.anchor.clone(),
            after: format!("{before}（改寫）"),
            before,
            ok: true,
            problems: vec![],
            state: ProposalState::Open,
            change: None,
        })
    }
    async fn apply(&self, _doc: &str, p: &Proposal) -> Result<Proposal> {
        if p.state != ProposalState::Open || !p.ok {
            return Err(Error::Invalid("這個提案不能套用".into()));
        }
        self.set(&p.anchor, &p.before, &p.after)?;
        Ok(Proposal { state: ProposalState::Applied, change: Some(format!("c{}", p.id)), ..p.clone() })
    }
    async fn undo(&self, _doc: &str, p: &Proposal) -> Result<Proposal> {
        if p.state != ProposalState::Applied {
            return Err(Error::Invalid("這個提案還沒套用".into()));
        }
        self.set(&p.anchor, &p.after, &p.before)?;
        Ok(Proposal { state: ProposalState::Undone, ..p.clone() })
    }
    async fn figure(&self, _doc: &str, file: &str) -> Result<Picture> {
        if file.contains("..") || !file.starts_with("figures/") {
            return Err(Error::NotFound(format!("圖 {file}")));
        }
        Ok(Picture { mime: "image/png".into(), bytes: ONE_PIXEL.to_vec() })
    }
}

/// A 1×1 PNG: what the fake paper gives for every figure.
pub const ONE_PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41,
    0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x56, 0xc7, 0x2f, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// [`Editor`] over a [`Paper`]: one open proposal at a time, written only on 同意.
pub struct OneAtATime(pub Arc<dyn Paper>);

#[async_trait]
impl Editor for OneAtATime {
    async fn propose(&self, r: &Rewrite, open: &[Proposal]) -> Result<Proposal> {
        if open.iter().any(|p| p.state == ProposalState::Open) {
            return Err(Error::Conflict("先決定上一處改寫".into()));
        }
        self.0.propose(r).await
    }
    async fn decide(&self, doc: &str, p: &Proposal, d: Decision) -> Result<Proposal> {
        match d {
            Decision::Agree => self.0.apply(doc, p).await,
            Decision::Reject if p.state == ProposalState::Open => Ok(Proposal { state: ProposalState::Rejected, ..p.clone() }),
            Decision::Reject => Err(Error::Invalid("這個提案已經決定過了".into())),
            Decision::Undo => self.0.undo(doc, p).await,
        }
    }
}

/// [`Stylist`] over a [`Paper`]: its 我的風格 rewrite.
pub struct MyStyle(pub Arc<dyn Paper>);

#[async_trait]
impl Stylist for MyStyle {
    async fn another(&self, doc: &str, anchor: &Anchor, seat: &str) -> Result<Proposal> {
        self.0.propose(&Rewrite { doc: doc.into(), anchor: anchor.clone(), instruction: String::new(), preset: Preset::MyStyle, seat: seat.into() }).await
    }
}

// ── Mouth, Emit, Room ──────────────────────────────────

/// [`Mouth`]: writes down what it was told (`begin expert-1`, `push …`, `finish`, `stop`).
pub struct SilentMouth {
    pub said: Mutex<Vec<String>>,
    on: Mutex<bool>,
}

impl Default for SilentMouth {
    fn default() -> Self {
        SilentMouth { said: Mutex::new(Vec::new()), on: Mutex::new(true) }
    }
}

impl Mouth for SilentMouth {
    fn begin(&self, seat: &Seat) {
        lock(&self.said).push(format!("begin {}", seat.id));
    }
    fn push(&self, piece: &str) {
        lock(&self.said).push(format!("push {piece}"));
    }
    fn finish(&self) {
        lock(&self.said).push("finish".into());
    }
    fn stop(&self) {
        lock(&self.said).push("stop".into());
    }
    fn set_on(&self, on: bool) {
        *lock(&self.on) = on;
    }
    fn on(&self) -> bool {
        *lock(&self.on)
    }
}

/// [`Emit`]: keeps every envelope, numbered per meeting from 1.
#[derive(Default)]
pub struct Collected {
    pub sent: Mutex<Vec<(String, Envelope)>>,
}

impl Collected {
    /// The events of a meeting so far, in order.
    pub fn events(&self, meeting: &str) -> Vec<Event> {
        lock(&self.sent).iter().filter(|(m, _)| m == meeting).map(|(_, e)| e.event.clone()).collect()
    }
    /// Their `type` names (`turn`, `delta`…), for tests about order.
    pub fn kinds(&self, meeting: &str) -> Vec<String> {
        self.events(meeting).iter().map(|e| serde_json::to_value(e).ok().and_then(|v| v["type"].as_str().map(String::from)).unwrap_or_default()).collect()
    }
}

impl Emit for Collected {
    fn emit(&self, meeting: &str, event: Event) -> Envelope {
        let mut g = lock(&self.sent);
        let seq = 1 + g.iter().filter(|(m, _)| m == meeting).count() as u64;
        let e = Envelope { seq, at: crate::text::now(), event };
        g.push((meeting.to_string(), e.clone()));
        e
    }
    fn last(&self, meeting: &str) -> u64 {
        lock(&self.sent).iter().filter(|(m, _)| m == meeting).count() as u64
    }
}

/// [`Room`]: knows the sample meeting only and writes down every call (`say m0sample …`).
#[derive(Default)]
pub struct RecordedRoom {
    pub calls: Mutex<Vec<String>>,
}

impl RecordedRoom {
    fn seen(&self, id: &str, what: String) -> Result<()> {
        if id != crate::sample::meeting().id {
            return Err(Error::NotFound(format!("會議 {id}")));
        }
        lock(&self.calls).push(what);
        Ok(())
    }
}

#[async_trait]
impl Room for RecordedRoom {
    async fn view(&self, id: &str) -> Result<MeetingView> {
        self.seen(id, format!("view {id}"))?;
        Ok(crate::sample::view())
    }
    async fn say(&self, id: &str, text: &str, to: Option<&str>) -> Result<()> {
        self.seen(id, format!("say {id} {text} {}", to.unwrap_or("-")))
    }
    async fn pick(&self, id: &str, seat: &str) -> Result<()> {
        self.seen(id, format!("pick {id} {seat}"))
    }
    async fn interrupt(&self, id: &str) -> Result<()> {
        self.seen(id, format!("interrupt {id}"))
    }
    async fn focus(&self, id: &str, file: &str, index: usize) -> Result<()> {
        self.seen(id, format!("focus {id} {file} {index}"))
    }
    async fn look(&self, id: &str, v: View) -> Result<()> {
        self.seen(id, format!("look {id} {} {} {} {}", v.file, v.first, v.last, v.current))
    }
    async fn search(&self, id: &str, question: &str) -> Result<()> {
        self.seen(id, format!("search {id} {question}"))
    }
    async fn proposal(&self, id: &str, proposal: &str, d: Decision) -> Result<()> {
        self.seen(id, format!("proposal {id} {proposal} {d:?}"))
    }
    async fn parked(&self, id: &str, term: &str, a: ParkedAction) -> Result<()> {
        self.seen(id, format!("parked {id} {term} {a:?}"))
    }
}

// ── all of them ────────────────────────────────────────

/// One fake of each, shared: a test keeps this to look inside, and hands [`Fakes::ctx`] to the
/// code under test.
pub struct Fakes {
    pub store: Arc<MemStore>,
    pub emit: Arc<Collected>,
    /// What the scripted turn machine answers next, and what it was fed.
    pub turn_script: Arc<Mutex<VecDeque<Vec<Command>>>>,
    pub turn_fed: Arc<Mutex<Vec<TurnEvent>>>,
    pub speaker: Arc<TalkingSpeaker>,
    pub ghost: Arc<QuietGhost>,
    pub search: Arc<WebSearch>,
    pub terms: Arc<KnownTerms>,
    pub cards: Arc<SavedCards>,
    pub scribe: Arc<ShortScribe>,
    pub paper: Arc<DeskPaper>,
    pub mouth: Arc<SilentMouth>,
    pub room: Arc<RecordedRoom>,
}

impl Default for Fakes {
    fn default() -> Self {
        Fakes::new()
    }
}

impl Fakes {
    /// An empty store.
    pub fn new() -> Fakes {
        Fakes::over(MemStore::new())
    }
    /// The sample meeting in the store: `utterances` of its log and buffers of `tokens_per_seat`.
    pub fn sample(utterances: usize, tokens_per_seat: usize) -> Fakes {
        Fakes::over(MemStore::with_sample(utterances, tokens_per_seat))
    }
    fn over(store: MemStore) -> Fakes {
        Fakes {
            store: Arc::new(store),
            emit: Arc::default(),
            turn_script: Arc::default(),
            turn_fed: Arc::default(),
            speaker: Arc::default(),
            ghost: Arc::default(),
            search: Arc::default(),
            terms: Arc::default(),
            cards: Arc::default(),
            scribe: Arc::default(),
            paper: Arc::default(),
            mouth: Arc::default(),
            room: Arc::default(),
        }
    }
    /// The turn machine answers the next event with these commands.
    pub fn script(&self, commands: Vec<Command>) {
        lock(&self.turn_script).push_back(commands);
    }
    pub fn ctx(&self) -> Ctx {
        let (script, fed) = (self.turn_script.clone(), self.turn_fed.clone());
        let paper: Arc<dyn Paper> = self.paper.clone();
        Ctx {
            store: self.store.clone(),
            emit: self.emit.clone(),
            turns: Arc::new(move |_seats: &[Seat]| Box::new(ScriptedTurns { script: script.clone(), fed: fed.clone() }) as Box<dyn Turns>),
            speaker: self.speaker.clone(),
            ghost: self.ghost.clone(),
            search: self.search.clone(),
            terms: self.terms.clone(),
            cards: self.cards.clone(),
            scribe: self.scribe.clone(),
            editor: Arc::new(OneAtATime(paper.clone())),
            stylist: Arc::new(MyStyle(paper.clone())),
            paper,
            mouth: self.mouth.clone(),
        }
    }
}

/// The stream a seat of the sample meeting reads right now (its buffer and the log).
pub fn sample_items(store: &dyn Store, seat: &str) -> Vec<StreamItem> {
    let id = crate::sample::meeting().id;
    crate::prompt::items(&store.buffer(&id, seat).unwrap_or_default(), &store.log(&id).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_fakes_work_together_for_one_round() {
        let f = Fakes::sample(10, 3_000);
        let cx = f.ctx();
        let m = cx.store.meeting("m0sample").unwrap();
        let seat = m.seat("expert-1").unwrap().clone();
        // a hand, then a speech in pieces
        f.speaker.line("expert-1", "樹冠密度比樹種重要");
        let s = Situation { meeting: m.clone(), seat: seat.clone(), items: sample_items(&*cx.store, "expert-1"), scene: Default::default(), line: None };
        assert_eq!(cx.speaker.hand(&s).await.unwrap().as_deref(), Some("樹冠密度比樹種重要"));
        let pieces = Mutex::new(Vec::new());
        let whole = cx.speaker.speak(&s, &|p| pieces.lock().unwrap().push(p.to_string())).await.unwrap();
        assert_eq!(pieces.lock().unwrap().concat(), whole);
        // the store places it after everything else
        let u = cx.store.append_utterance(&m.id, Utterance::new("expert-1", UtteranceKind::Say, whole)).unwrap();
        assert_eq!(u.seq, 1011);
        let part = cx.store.append_part(&m.id, "expert-1", crate::sample::part(BufferSource::Ghost, "補充")).unwrap();
        assert_eq!(part.seq, 1012);
        // events are numbered per meeting
        assert_eq!(cx.emit.emit(&m.id, Event::Said { utterance: u }).seq, 1);
        assert_eq!(cx.emit.emit(&m.id, Event::Turn { seat: None }).seq, 2);
        assert_eq!(f.emit.kinds(&m.id), ["said", "turn"]);
        // a rewrite: nothing is written before the author agrees; a refusal writes nothing
        let anchor = f.paper.read("street-trees").await.unwrap().anchor("intro.tex", 0).unwrap();
        let r = Rewrite { doc: "street-trees".into(), anchor, instruction: "短一點".into(), preset: Preset::Plain, seat: "echo".into() };
        let p = cx.editor.propose(&r, &[]).await.unwrap();
        assert_eq!(*f.paper.writes.lock().unwrap(), 0);
        assert!(cx.editor.propose(&r, std::slice::from_ref(&p)).await.is_err(), "one open proposal at a time");
        let applied = cx.editor.decide("street-trees", &p, Decision::Agree).await.unwrap();
        assert_eq!((applied.state, *f.paper.writes.lock().unwrap()), (ProposalState::Applied, 1));
        let undone = cx.editor.decide("street-trees", &applied, Decision::Undo).await.unwrap();
        assert_eq!(undone.state, ProposalState::Undone);
        assert_eq!(*f.paper.doc.lock().unwrap(), crate::sample::paper());
        // the turn machine is scripted
        f.script(vec![Command::Turn { seat: None }]);
        let mut t = (cx.turns)(&m.seats);
        assert_eq!(t.step(TurnEvent::Interrupted), vec![Command::Turn { seat: None }]);
        assert!(t.step(TurnEvent::Interrupted).is_empty());
    }

    #[test]
    fn the_parked_list_never_grows_past_eight() {
        let mut list = Vec::new();
        let new = |t: &str| Parked { term: t.into(), context: String::new(), seq: 1, state: ParkedState::Waiting, draft: None };
        let left = park(&mut list, (0..10).map(|i| new(&format!("t{i}"))).collect());
        assert_eq!((list.len(), left), (PARKED_MAX, vec!["t8".to_string(), "t9".to_string()]));
        assert!(park(&mut list, vec![new("t0")]).is_empty(), "a term already there is not counted twice");
    }
}
