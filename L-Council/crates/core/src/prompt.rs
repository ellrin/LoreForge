//! What a seat reads before it writes (owned by the main line): the one place that turns what a
//! seat is given into text.
//!
//! A seat's local model reads a [`Scene`]: its own 文案 about the whole paper, its 文案 for the
//! part of the paper the author is looking at, the blocks in view, the record as the scribe
//! tidied it, and the latest words. Nothing else: the paper as a whole, the literature and the
//! long record are read by the seat's 背後靈 (a cloud model), which writes the 文案 from them.
//!
//! The order is fixed, slowest-changing first, so a local model keeps what it has read: while the
//! author stays on one part, the 文案 and the blocks in view stay as they are and only the record
//! at the end is new (a few thousand tokens at most, when the scribe has just tidied it).
//! Moving to another part is one short read ([`crate::SCENE_TOKENS`] at most), by design.

use crate::types::{BlockKind, Brief, Meeting, MinuteItem, Minutes, PaperDoc, RoleKind, Seat, Utterance, UtteranceKind, View, BRIEF_TOKENS, OVERALL_TOKENS, VISIBLE_TOKENS};

// ── the scene ──────────────────────────────────────────

/// One block of the paper in view.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// 0-based place in its section.
    pub index: usize,
    pub text: String,
    /// 當前段落.
    pub current: bool,
}

/// Everything a seat reads before it answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    /// The seat's 文案 about the whole paper.
    pub overall: Option<Brief>,
    /// The seat's 文案 for the section in view.
    pub brief: Option<Brief>,
    /// Title of the section in view (empty = the author has not looked anywhere yet).
    pub section: String,
    pub view: Option<View>,
    pub visible: Vec<Seen>,
    /// Dynamically retrieved verbatim RAG passages from this seat's knowledge base (`buffer.jsonl`)
    /// matching the author's latest question (< 5 ms local BM25, fresh literature prioritized).
    pub retrieved: Vec<String>,
    /// The record: the scribe's items, then the latest utterances ([`crate::record::read`]).
    pub minutes: Vec<MinuteItem>,
    pub recent: Vec<Utterance>,
    /// What the seat went to look up and the search person brought back, until the seat has
    /// reported it. Read last, after the latest words ([`scene_text`]).
    pub arrived: Vec<Arrived>,
    /// The two things said just before the author's latest sentence, whole, taken from the log (the
    /// scribe may have noted them already, and then `recent` no longer holds them): what a short
    /// sentence of his refers to ([`speech_ask_with`]).
    pub before: Vec<Utterance>,
    /// What the seats said after the author's latest sentence, from the log: a seat that speaks
    /// next is told what was just said.
    pub answered: Vec<Utterance>,
}

/// A looked-up answer that has just arrived for a seat: what it asked, the search person's
/// tidied text and the pages it was read from (title, address). `found` = false: nothing could
/// be cited, and `text` says why.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrived {
    pub question: String,
    pub text: String,
    pub sources: Vec<(String, String)>,
    pub found: bool,
}

/// The most of a looked-up answer a seat reads (estimated tokens), and the most pages it is told.
const ARRIVED_TOKENS: usize = 500;
const ARRIVED_PAGES: usize = 5;

/// The heading of the seat's 文案 in its scene: background to check against, not a text to say.
pub const REFERENCE: &str = "參考資料，不要照念";

/// What did not go into a scene as it was; each is one line for the meeting's warnings.
pub type Notes = Vec<String>;

/// `text` cut at a sentence so that it takes at most `limit` estimated tokens.
fn cut_to(text: &str, limit: usize) -> (String, bool) {
    if crate::text::estimate_tokens(text) <= limit {
        return (text.to_string(), false);
    }
    let mut out = String::new();
    for s in crate::text::sentences(text) {
        if crate::text::estimate_tokens(&out) + crate::text::estimate_tokens(s) + 1 > limit {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(s);
    }
    (out, true)
}

impl Scene {
    /// The scene of one seat. `briefs` = the seat's 文案, the latest version of each key
    /// ([`crate::Store::briefs`]); `paper` = the paper as it reads now (`None` = it could not be
    /// read: the seat then has its 文案 and the record only).
    ///
    /// In view: the blocks `view.first..=view.last` of the section, the current one first and
    /// then its neighbours on both sides until [`VISIBLE_TOKENS`] is full; the current block is
    /// always there. A 文案 longer than its share is cut at a sentence. Both are said in the notes.
    pub fn of(paper: Option<&PaperDoc>, view: Option<&View>, briefs: &[Brief], minutes: &Minutes, log: &[Utterance]) -> (Scene, Notes) {
        let mut notes = Notes::new();
        let read = crate::record::read(minutes, log);
        if read.unread > 0 {
            notes.push(format!("書記還沒記到的發言有 {} 則放不下，這次沒有讀到。", read.unread));
        }
        if read.minutes_left > 0 {
            // only while the scribe's tidying has not caught up (or failed): said once, in the same words
            notes.push("會議記錄太長，較舊的幾條這次沒有讀到；書記整理之後會再讀到。".to_string());
        }
        let fit = |b: &Brief, limit: usize, what: &str, notes: &mut Notes| {
            let (text, cut) = cut_to(&b.text, limit);
            if cut {
                notes.push(format!("{what}的資料超過 {limit}，只讀了前面。"));
            }
            Brief { tokens: crate::text::estimate_tokens(&text), text, ..b.clone() }
        };
        let overall = briefs.iter().find(|b| b.key == Brief::OVERALL).map(|b| fit(b, OVERALL_TOKENS, "全篇", &mut notes));
        let (before, answered) = around_author(log);
        let mut scene = Scene { overall, minutes: read.minutes, recent: read.recent, view: view.cloned(), before, answered, ..Scene::default() };
        let Some(v) = view else { return (scene, notes) };
        scene.brief = briefs.iter().find(|b| b.key == v.file).map(|b| fit(b, BRIEF_TOKENS, "這一節", &mut notes));
        let Some(sec) = paper.and_then(|p| p.section(&v.file)) else { return (scene, notes) };
        scene.section = sec.title.clone();
        let last = v.last.min(sec.paragraphs.len().saturating_sub(1));
        let current = v.current.min(last);
        let first = v.first.min(current);
        let mut chosen: Vec<usize> = Vec::new();
        let mut used = 0usize;
        // the current block, then one further out on each side in turn
        let order = std::iter::once(current).chain((1..=last - first).flat_map(|d| [current.checked_sub(d), current.checked_add(d)]).flatten().filter(|i| (first..=last).contains(i)));
        for i in order {
            let Some(text) = sec.paragraphs.get(i) else { continue };
            let t = crate::text::estimate_tokens(&seen_text(text));
            if chosen.is_empty() || used + t <= VISIBLE_TOKENS {
                used += t;
                chosen.push(i);
            }
        }
        chosen.sort_unstable();
        if !sec.paragraphs.is_empty() && chosen.len() < last - first + 1 {
            notes.push(format!("畫面上有 {} 段，專家一次讀不完，只讀了當前段落附近的 {} 段。", last - first + 1, chosen.len()));
        }
        scene.visible = chosen.into_iter().map(|i| Seen { index: i, text: sec.paragraphs[i].clone(), current: i == current }).collect();
        (scene, notes)
    }
}

/// A block as a seat reads it: prose as it is; a figure as its label and caption (the seat's
/// 文案 says what the picture shows); a table and an equation with their source.
fn seen_text(text: &str) -> String {
    let b = crate::text::block(text);
    let label = if b.label.is_empty() { String::new() } else { format!(" {}", b.label) };
    match b.kind {
        BlockKind::Text => text.trim().to_string(),
        BlockKind::Figure => format!("〔圖{label}〕{}", if b.caption.is_empty() { "（沒有圖說）" } else { &b.caption }),
        BlockKind::Table => format!("〔表{label}〕{}\n{}", b.caption, text.trim()),
        BlockKind::Equation => format!("〔式{label}〕\n{}", text.trim()),
    }
}

/// One utterance of the record as text. Always ends with a blank line.
pub fn render_said(u: &Utterance, meeting: &Meeting) -> String {
    let who = meeting.name_of(&u.seat);
    match u.kind {
        UtteranceKind::Say => match &u.to {
            Some(to) => format!("【{who} 對 {}】{}\n\n", meeting.name_of(to), u.text.trim()),
            None => format!("【{who}】{}\n\n", u.text.trim()),
        },
        // where the author was looking when the next words were said (one line, never the text)
        UtteranceKind::Focus => format!("〔作者看到：{}〕\n\n", u.text.trim().lines().next().unwrap_or("").trim()),
        UtteranceKind::Ask => format!("【{who} 問搜尋人員】{}\n\n", u.text.trim()),
        UtteranceKind::Answer => format!("【{who} 查到】{}\n\n", u.text.trim()),
    }
}

/// How much of a seat's earlier speech its scene keeps: the first sentences, at most this many
/// characters. A small model goes on in the manner of what it just read, so a speech of three
/// hundred characters right before the ask is recited again; its gist says what was said, which is
/// all that is needed not to say it twice. The author's words and the cloud's reading
/// ([`render_said`]) stay whole.
const GIST_CHARS: usize = 90;

/// The first sentences of `text`, at most [`GIST_CHARS`] characters, cut at a sentence end.
pub fn gist(text: &str) -> String {
    let text = text.trim();
    let mut out = String::new();
    for s in crate::text::sentences(text) {
        if !out.is_empty() && out.chars().count() + s.chars().count() > GIST_CHARS {
            break;
        }
        out.push_str(s.trim());
        if out.chars().count() >= GIST_CHARS / 2 {
            break;
        }
    }
    if out.chars().count() > GIST_CHARS {
        out = out.chars().take(GIST_CHARS).collect();
        out.push('…');
    } else if out.chars().count() < text.chars().count() {
        out.push_str("（後略）");
    }
    out
}

/// One utterance as the scene shows it: a seat's speech as its gist, everything else as [`render_said`].
pub fn render_seen(u: &Utterance, meeting: &Meeting) -> String {
    if u.kind == UtteranceKind::Say && u.seat != crate::AUTHOR {
        let who = meeting.name_of(&u.seat);
        return format!("【{who}】{}\n\n", gist(&u.text));
    }
    render_said(u, meeting)
}

/// The scene as text, slowest-changing first: the seat's 文案 (whole paper, then this section),
/// what is in view, the tidied record, the latest words.
pub fn scene_text(scene: &Scene, meeting: &Meeting) -> String {
    let mut s = String::new();
    // a meeting without a document: the whole is what the author added, the part in view is the 議題
    let talk = !meeting.has_document();
    if let Some(b) = scene.overall.as_ref().filter(|b| !b.text.trim().is_empty()) {
        s.push_str(&format!("〔{REFERENCE}・{}〕\n{}\n\n", if talk { "全部內容" } else { "全篇" }, b.text.trim()));
    }
    if let Some(b) = scene.brief.as_ref().filter(|b| !b.text.trim().is_empty()) {
        s.push_str(&format!("〔{REFERENCE}・{}〕\n{}\n\n", scene.section, b.text.trim()));
    }
    if talk {
        // the 議題 is short and already in the instructions: it is not repeated as paragraphs on a screen
    } else if let Some(v) = scene.view.as_ref().filter(|_| !scene.visible.is_empty()) {
        s.push_str(&format!("〔畫面上：{} {}〕\n", scene.section, v.label()));
        for seen in &scene.visible {
            let mark = if seen.current { "・當前段落" } else { "" };
            s.push_str(&format!("（第 {} 段{mark}）{}\n", seen.index + 1, seen_text(&seen.text)));
        }
        s.push('\n');
    }
    if !scene.retrieved.is_empty() {
        s.push_str("〔與本題最相關的專屬文獻檢索結果（請優先依據這裡的具體文獻與數據回答；標註舊稿參考者僅供對照）〕\n");
        for chunk in &scene.retrieved {
            s.push_str(&format!("- {}\n", chunk.trim()));
        }
        s.push('\n');
    }
    if !scene.minutes.is_empty() {
        s.push_str("〔會議記錄・書記整理〕\n");
        for i in &scene.minutes {
            s.push_str(&format!("- {}\n", i.text.trim()));
        }
        s.push('\n');
    }
    for u in &scene.recent {
        s.push_str(&render_seen(u, meeting));
    }
    // last: it changes at every report, so nothing before it is read again
    for a in &scene.arrived {
        let (text, _) = cut_to(a.text.trim(), ARRIVED_TOKENS);
        if a.found {
            s.push_str(&format!("〔剛查到的〕你說要查「{}」，搜尋人員查到的（已整理）：\n{}\n", a.question.trim(), text));
            let pages: Vec<String> = a.sources.iter().take(ARRIVED_PAGES).map(|(title, url)| format!("{}（{}）", title.trim(), url.trim())).collect();
            if !pages.is_empty() {
                s.push_str(&format!("來源：{}\n", pages.join("；")));
            }
        } else {
            s.push_str(&format!("〔剛查的結果〕你說要查「{}」，沒有查到：{}\n", a.question.trim(), text));
        }
        s.push('\n');
    }
    s
}

/// Estimated tokens of a scene's text.
pub fn scene_tokens(scene: &Scene, meeting: &Meeting) -> usize {
    crate::text::estimate_tokens(&scene_text(scene, meeting))
}

/// A seat's request from its scene: `system`, then the scene and the ask as the one user message.
/// The ask ends with the language to answer in ([`tongue_line`]): the last line a small model
/// reads is the one it follows, and the paper on the screen may be in another language than the talk.
pub fn scene_context(seat: &Seat, meeting: &Meeting, scene: &Scene, ask: String) -> Context {
    Context { system: system(seat, meeting), stream: scene_text(scene, meeting), ask: format!("{ask}{}", tongue_line_of(meeting, &scene.recent)) }
}

/// The language a seat answers in: the one the author last spoke. The language of the paper does
/// not decide it (a paper in English is discussed in Chinese, or the other way round).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tongue {
    /// Traditional Chinese: the author's last words have Chinese in them, or he has not spoken yet.
    Chinese,
    /// The author's last words have no Chinese: the seat answers in the language of those words.
    AsAuthor,
}

/// Which language the author last spoke, from the latest of his own words that say enough to tell
/// (a Chinese character, or at least three letters); none of them → Chinese.
pub fn tongue(recent: &[Utterance]) -> Tongue {
    for u in recent.iter().rev().filter(|u| u.seat == crate::AUTHOR && matches!(u.kind, UtteranceKind::Say | UtteranceKind::Ask)) {
        if u.text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{3400}'..='\u{4dbf}').contains(&c)) {
            return Tongue::Chinese;
        }
        if u.text.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
            return Tongue::AsAuthor;
        }
    }
    Tongue::Chinese
}

/// The last line of every ask of a seat: the language of the answer, and that the paper's own
/// terms stay as the paper writes them.
pub fn tongue_line(recent: &[Utterance]) -> &'static str {
    match tongue(recent) {
        Tongue::Chinese => "用繁體中文回答；論文裡的術語、專有名詞照論文的寫法，不要翻譯。\n",
        Tongue::AsAuthor => "作者剛才不是用中文說的：用作者剛才說話的語言回答；論文裡的術語、專有名詞照論文的寫法。\n",
    }
}

/// [`tongue_line`] for this meeting: without a document there is no paper whose terms to keep,
/// the terms of what the author added stay as they are written there.
pub fn tongue_line_of(meeting: &Meeting, recent: &[Utterance]) -> &'static str {
    if meeting.has_document() {
        return tongue_line(recent);
    }
    match tongue(recent) {
        Tongue::Chinese => "用繁體中文回答；資料裡的術語、專有名詞照原文的寫法，不要翻譯。\n",
        Tongue::AsAuthor => "作者剛才不是用中文說的：用作者剛才說話的語言回答；資料裡的術語、專有名詞照原文的寫法。\n",
    }
}

/// The files the author added, as one line of a seat's instructions (at most twelve names, each
/// cut to 60 characters; the rest is counted).
fn contents_line(meeting: &Meeting) -> String {
    const SHOWN: usize = 12;
    let cut = |t: &str| {
        let mut s: String = t.chars().take(60).collect();
        if t.chars().count() > 60 {
            s.push('…');
        }
        s
    };
    let mut names: Vec<String> = meeting.contents.iter().take(SHOWN).map(|c| cut(&c.title)).collect();
    if meeting.contents.len() > SHOWN {
        names.push(format!("另外 {} 份", meeting.contents.len() - SHOWN));
    }
    format!("作者給的內容（{} 份，重點在參考資料裡）：{}\n", meeting.contents.len(), names.join("；"))
}

/// What a seat is told once, the same for the whole meeting.
pub fn system(seat: &Seat, meeting: &Meeting) -> String {
    let others: Vec<String> = meeting.seats.iter().filter(|s| s.id != seat.id).map(|s| s.role.name.clone()).collect();
    let part = match seat.role.kind {
        RoleKind::Expert if seat.field.is_empty() => "你是一位領域專家。".to_string(),
        RoleKind::Expert => format!("你是「{}」這個領域的專家，只從這個領域的觀點說話。", seat.field),
        RoleKind::User => "你最熟悉作者自己的說法與句型，專門提出作者會怎麼寫。".to_string(),
        RoleKind::Scribe => "你是書記。".to_string(),
        RoleKind::Search => "你是搜尋人員。".to_string(),
        RoleKind::Echo => "你是 echo。".to_string(),
    };
    let talk = !meeting.has_document();
    let part = match seat.role.kind {
        // nothing is being written here: the user expert speaks from what the author knows and how he says it
        RoleKind::User if talk => "你最熟悉作者自己的說法與已經懂的知識，從作者的角度提出看法。".to_string(),
        _ => part,
    };
    let mut s = format!("你是「{}」，正在一場圍著圓桌的會議裡。{part}\n", seat.role.name);
    if talk {
        // the 議題 is the author's own words, whole; there is no paper
        s.push_str(&format!("議題：{}\n這場會議沒有要改的文件：大家討論議題，書記把結論記下來。\n", meeting.purpose.trim()));
    } else {
        let title = if meeting.topic.title.is_empty() { &meeting.topic.doc } else { &meeting.topic.title };
        s.push_str(&format!("議題：{title}\n"));
        if !meeting.purpose.trim().is_empty() {
            s.push_str(&format!("目的：{}\n", meeting.purpose.trim()));
        }
    }
    if !meeting.contents.is_empty() {
        s.push_str(&contents_line(meeting));
    }
    if !seat.role.traits.trim().is_empty() {
        s.push_str(&format!("你的特點：{}\n", seat.role.traits.trim()));
    }
    s.push_str(&format!("同桌的還有：作者、{}。\n", others.join("、")));
    if talk {
        s.push_str("規則：跟著作者說話的語言回答，平常是繁體中文，資料是別的語言也一樣；資料裡的術語、專有名詞照原文的寫法，不要翻譯。只根據下面的資料與大家的發言；資料裡沒有的就直說不知道、請搜尋人員查，不要編。你不能自己上網查。不要只用邏輯否定想法或只說做不到：指出限制或風險時，必須接著提出具體可行的替代做法、折衷方案或驗證步驟。\n");
        return s;
    }
    s.push_str("規則：跟著作者說話的語言回答，平常是繁體中文，論文是別的語言也一樣；論文裡的術語、專有名詞照論文的寫法，不要翻譯。只根據下面的資料、畫面上的段落與大家的發言；資料裡沒有的就直說不知道、請搜尋人員查，不要編。你不能自己上網查。不要只用邏輯否定想法或只說做不到：指出限制或風險時，必須接著提出具體可行的替代做法、折衷方案或驗證步驟。\n");
    s
}

/// The last lines of a request for one line (舉手), when the author has said nothing yet.
pub fn hand_ask() -> String {
    "〔現在〕如果你有要講的重點，只寫一行（三十個字以內）；沒有就只寫「略過」。\n".to_string()
}

/// What the author said last (words to the room or to a seat), the one thing a seat answers.
pub fn author_latest(recent: &[Utterance]) -> Option<&Utterance> {
    recent.iter().rev().find(|u| u.seat == crate::AUTHOR && matches!(u.kind, UtteranceKind::Say | UtteranceKind::Ask) && !u.text.trim().is_empty())
}

/// A sentence of at most this many characters can be a request about the length of the answer.
const SHORT_SENTENCE: usize = 20;

/// How long the answer is: what the author asked for, else the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Length {
    /// 「太長了」「重點」: one or two sentences.
    Brief,
    /// Two to five sentences.
    Normal,
    /// 「詳細一點」: as long as a speech may be.
    Detail,
}

impl Length {
    /// The most sentences a speech of this length lets through (the ask says fewer: a model that
    /// is told five sometimes writes six).
    pub fn cap(self) -> usize {
        match self {
            Length::Brief => 3,
            Length::Normal => 6,
            Length::Detail => crate::SENTENCES_MAX,
        }
    }
    /// Only a short sentence asks for a length: 「審查會看的重點我都丟進來了」 in a long question is not
    /// 「重點？」, and 「細節」 is one of the review items.
    pub fn of(question: &str) -> Length {
        let has = |ws: &[&str]| ws.iter().any(|w| question.contains(w));
        if question.chars().count() > SHORT_SENTENCE {
            return Length::Normal;
        }
        if has(&["太長", "重點", "簡短", "短一點", "簡單說", "一句話", "長話短說", "精簡"]) {
            Length::Brief
        } else if has(&["詳細", "細節", "展開", "多講", "多說", "完整說", "具體怎麼", "一步一步"]) {
            Length::Detail
        } else {
            Length::Normal
        }
    }
}

/// What kind of sentence the author said, as far as it changes how a seat answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 「不是這個意思，我是問…」
    Correction,
    /// 「X 是什麼」
    Define,
    /// 「為什麼」「根據是什麼」
    Why,
    Plain,
}

impl Kind {
    pub fn of(question: &str) -> Kind {
        let q = question.trim();
        let has = |ws: &[&str]| ws.iter().any(|w| q.contains(w));
        if ["不是這個", "不是這樣", "不是這意思", "我不是問", "我是問", "不對", "你誤會"].iter().any(|w| q.starts_with(w)) || has(&["不是這個意思", "我是問", "我不是問"]) {
            Kind::Correction
        } else if has(&["什麼是", "什麼意思", "是啥", "指什麼", "指的是什麼"]) || (has(&["是什麼"]) && q.chars().count() <= 24 && !has(&["為什麼", "根據是什麼", "依據是什麼", "問題", "覺得", "最"])) {
            Kind::Define
        } else if has(&["為什麼", "為何", "根據", "依據", "憑什麼", "怎麼知道", "哪裡看", "出處", "來源"]) {
            Kind::Why
        } else {
            Kind::Plain
        }
    }
}

/// The first clause of a speech, to say what was just said in few words.
fn first_clause(text: &str) -> String {
    let t = text.trim();
    let end = t.char_indices().find(|(i, c)| matches!(c, '。' | '！' | '？' | '\n' | '；') || (*i > 0 && *c == '，' && t[..*i].chars().count() >= 12)).map_or(t.len(), |(i, _)| i);
    let c: String = t[..end].chars().take(30).collect();
    c.trim().to_string()
}

/// What this seat and the other seats said last, each in a clause: 「你說過：…；影像說過：…」.
fn said_before(meeting: &Meeting, seat: &str, recent: &[Utterance], with_others: bool) -> Option<String> {
    let last = |mine: bool| recent.iter().rev().find(|u| u.kind == UtteranceKind::Say && u.seat != crate::AUTHOR && (u.seat == seat) == mine && !u.text.trim().is_empty());
    let mut parts: Vec<String> = Vec::new();
    if let Some(u) = last(true) {
        parts.push(format!("你剛說過「{}」", first_clause(&u.text)));
    }
    if let Some(u) = last(false).filter(|_| with_others) {
        parts.push(format!("{}剛說過「{}」", meeting.name_of(&u.seat), first_clause(&u.text)));
    }
    if parts.is_empty() { None } else { Some(parts.join("，")) }
}

/// What the seats said after the author's latest sentence (`answered`) and the two things said
/// just before it (`before`), whole, from a log or from what a seat reads of it.
pub fn around_author(log: &[Utterance]) -> (Vec<Utterance>, Vec<Utterance>) {
    let asked = |u: &Utterance| u.seat == crate::AUTHOR && matches!(u.kind, UtteranceKind::Say | UtteranceKind::Ask) && !u.text.trim().is_empty();
    let Some(at) = log.iter().rposition(asked) else { return (Vec::new(), Vec::new()) };
    let said = |u: &&Utterance| u.kind == UtteranceKind::Say && !u.text.trim().is_empty();
    let mut before: Vec<Utterance> = log[..at].iter().filter(said).rev().take(2).cloned().collect();
    before.reverse();
    let answered = log[at + 1..].iter().filter(said).filter(|u| u.seat != crate::AUTHOR).cloned().collect();
    (before, answered)
}

/// Words a short follow-up starts with (it leans on what was said before) ...
const FOLLOW_STARTS: [&str; 6] = ["那", "還有", "所以", "然後", "另外", "接著"];
/// ... and ends with (a question that only asks yes or no to what was said before).
const FOLLOW_ENDS: [&str; 7] = ["嗎", "呢", "吧", "對不對", "行不行", "好不好", "可不可以"];
/// A short sentence is at most this many characters.
const TERSE_CHARS: usize = 12;
/// After a leading 那 (not 這 or 它: 「這一段要不要改？」 points at the screen, not at what was said), the longest run of words (the characters between punctuation and the
/// function characters of [`PHRASE_CUT`]) is at most this many characters: nothing there names a thing (a run of four, like 「一節最大」, may).
const TERSE_PHRASE: usize = 3;
const PHRASE_CUT: &str = "的了嗎呢吧要會能可是有在跟和與及或就都也還再又才怎麼什麼";

/// A terse sentence: the author asks, in few words, something that only makes sense with what was
/// said before (「分兩階段可以嗎？」 = training in two stages, or the project in two years; 「那第二年呢？」).
/// It asks (a ？ or a closing 嗎／呢), it is a plain question (no correction, no definition, no
/// 「為什麼」, no request for a length, no wrap-up), and either it is at most [`TERSE_CHARS`] characters
/// and leans on the sentence before (it starts with a word of [`FOLLOW_STARTS`] or ends with one
/// of [`FOLLOW_ENDS`]), or it starts with 那 and has no run of more than [`TERSE_PHRASE`]
/// characters that could name a thing. A clear short question (「樹蔭到底降幾度？」) is not terse.
pub fn is_terse(q: &str) -> bool {
    let q = q.trim();
    let core = q.trim_end_matches(['？', '?', '。', '！', '!', ' ']);
    if core.is_empty() || !(q.contains('？') || q.contains('?') || core.ends_with('嗎') || core.ends_with('呢')) {
        return false;
    }
    if Kind::of(q) != Kind::Plain || Length::of(q) != Length::Normal || is_wrap_up(q) {
        return false;
    }
    let n = core.chars().count();
    let leans = FOLLOW_STARTS.iter().any(|w| core.starts_with(w)) || FOLLOW_ENDS.iter().any(|w| core.ends_with(w));
    if n <= TERSE_CHARS && leans {
        return true;
    }
    let rest = core.strip_prefix('那');
    rest.is_some_and(|rest| n <= 20 && rest.split(|c: char| !c.is_alphanumeric() || PHRASE_CUT.contains(c)).map(|run| run.chars().count()).max().unwrap_or(0) <= TERSE_PHRASE)
}

/// The first instruction of the ask of a terse sentence. A seat never only asks back at a terse sentence (the author
/// dislikes being questioned as much as being misread): it says how it read him, then answers, in a few sentences.
pub const TERSE_ASK: &str = "作者這句話很短。第一句先說你把它當成什麼：『如果你是問＿＿，』然後直接回答，一到三句。不要把問題丟回給作者，也不要只問一句；有兩種讀法時，挑最可能的那一種回答，另一種用半句帶過。\n";

/// What a seat is told when its speech only asked a question back at a terse sentence: the same ask once more,
/// with this line added (the conductor does it once, `Inner::model_speech`).
pub const NO_ASK_BACK: &str = "不要反問，直接照你認為最可能的意思回答。";

/// `line` (the seat's own hand line, if any) with [`NO_ASK_BACK`] added: the `line` of the situation of a second
/// try ([`speech_ask_with`] takes the added line out again and says it as an instruction).
pub fn with_no_ask_back(line: Option<&str>) -> String {
    match line.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => format!("{l}\n{NO_ASK_BACK}"),
        None => NO_ASK_BACK.to_string(),
    }
}

/// The text has a sentence that states something: one that ends with 。 or ！ (a text of questions only has none).
pub fn has_statement(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '。' | '！' | '!'))
}

/// A speech that only asks: it ends with a question mark and has no statement sentence ([`has_statement`]).
pub fn only_asks(text: &str) -> bool {
    let t = text.trim();
    (t.ends_with('？') || t.ends_with('?')) && !has_statement(t)
}

/// Words that ask to close: 「好，先到這裡，把結論和待辦整理出來」. The one place that decides it
/// ([`is_wrap_up`]): the conductor asks no seat for a hand then, and the scribe is told it is a wrap-up.
const WRAP_UP_WORDS: [&str; 8] = ["收尾", "總結", "先到這裡", "先到這邊", "先停在這", "今天就到這", "做個結論", "做結論"];
/// A request to write down what the meeting came to: one of these with one of [`WRAP_UP_KEEP`].
const WRAP_UP_WRITE: [&str; 3] = ["整理", "列出", "寫出"];
const WRAP_UP_KEEP: [&str; 4] = ["結論", "待辦", "會議記錄", "會議紀錄"];

/// The author asks to wrap up: a short statement (not a question) that asks to close
/// (收尾, 總結, 先到這裡 …) or to write down the conclusions and to-dos (整理／列出 with 結論／待辦／會議記錄).
pub fn is_wrap_up(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 60 || t.ends_with('？') || t.ends_with('?') || t.ends_with('嗎') {
        return false;
    }
    WRAP_UP_WORDS.iter().any(|w| t.contains(w)) || (WRAP_UP_WRITE.iter().any(|w| t.contains(w)) && WRAP_UP_KEEP.iter().any(|w| t.contains(w)))
}

/// A seat's speech in answer to what the author said last: the lines that tell it how, then the
/// author's own sentence as the last thing it reads — the task. `line` = the line it raised its
/// hand with. Without an author sentence in `recent` (or when it reports a lookup) the older ask
/// ([`speak_ask`]) is used. What was said before and after his sentence is taken from `recent`
/// ([`speech_ask_with`] takes it from the log).
pub fn speech_ask(meeting: &Meeting, seat: &Seat, recent: &[Utterance], line: Option<&str>) -> String {
    let (before, answered) = around_author(recent);
    speech_ask_with(meeting, seat, recent, &before, &answered, line)
}

/// [`speech_ask`] with `before` (the two things said before the author's sentence) and `answered`
/// (what the seats said after it) given.
///
/// - A terse sentence ([`is_terse`]): the first instruction is [`TERSE_ASK`] (what the seat takes it
///   for, or which of two readings), and `before` stands whole right above the sentence.
/// - A seat that speaks after another seat already answered the sentence is told what was just said,
///   as an early line.
pub fn speech_ask_with(meeting: &Meeting, seat: &Seat, recent: &[Utterance], before: &[Utterance], answered: &[Utterance], line: Option<&str>) -> String {
    let again = line.is_some_and(|l| l.trim_end().ends_with(NO_ASK_BACK));
    let line = line.map(|l| l.trim_end().trim_end_matches(NO_ASK_BACK)).map(str::trim).filter(|l| !l.is_empty());
    let Some(q) = author_latest(recent).map(|u| u.text.trim()).filter(|_| !line.is_some_and(is_report)) else {
        return format!("{}{}", speak_ask(line), tongue_line_of(meeting, recent));
    };
    let kind = Kind::of(q);
    let terse = kind == Kind::Plain && is_terse(q);
    let mut s = String::from("〔現在〕輪到你發言。\n");
    if terse {
        s.push_str(TERSE_ASK);
    }
    s.push_str(match kind {
        Kind::Correction => "作者在更正你：不要道歉，不要解釋剛才，直接回答他這次真正問的事。\n",
        Kind::Define => "第一句用日常的話說這個詞是什麼意思，再用一句說它在這件事裡有什麼用。\n",
        Kind::Why => "第一句說結論，再說根據：資料裡哪一份、哪一個數字或哪一段話；資料裡沒有，就說資料裡沒有。\n",
        Kind::Plain if terse => "",
        Kind::Plain => "第一句就把答案說出來；再用一句說根據是資料裡哪一份、哪一點。\n",
    });
    s.push_str(match Length::of(q) {
        Length::Brief => "只用一到兩句話。不要條列。\n",
        Length::Normal if terse => "共一到三句話。不要條列，不要標題。\n",
        Length::Normal => "共兩到五句話。不要條列，不要標題。\n",
        Length::Detail => "作者要細節：可以多講幾句，最多十句。不要條列，不要標題。\n",
    });
    s.push_str("只用參考資料裡有的；資料裡沒有的節號、數字、文獻不要用。\n");
    // a meeting is a discussion: a seat gives its view; one question only when his meaning is open. A terse sentence
    // is never only asked back (TERSE_ASK), and a second try after a bare question says so again
    if again {
        s.push_str(NO_ASK_BACK);
        s.push('\n');
    } else if !terse {
        s.push_str(VIEWS_NOT_QUESTIONS);
    }
    if let Some(l) = line {
        s.push_str(&format!("你剛才舉手想補充：{l}（回答完以後和答案有關，才補這一點）\n"));
    }
    // what a seat said after his sentence is not said again: the latest of the others, in its gist
    let first = answered.iter().rev().find(|u| u.seat != seat.id);
    if let Some(u) = first {
        s.push_str(&format!("{} 剛說了：『{}』。不要重複他；只說不同的、補充的或不同意的，沒有就說『我沒有要補充的』。\n", meeting.name_of(&u.seat), gist(&u.text)));
    }
    if let Some(said) = said_before(meeting, &seat.id, recent, first.is_none()) {
        s.push_str(&format!("{said}：不要再說一次；補一個新的點、或不同意，或只說「我沒有要補充的」。\n"));
    }
    s.push_str(LOOKUP_ASK);
    let tongue = tongue_line_of(meeting, recent);
    if self::tongue(recent) == Tongue::Chinese {
        s.push_str(tongue);
    }
    if terse && !before.is_empty() {
        s.push_str("〔前面剛說的〕\n");
        for u in before {
            s.push_str(&render_said(u, meeting));
        }
    }
    s.push_str(&format!("〔你要回答的就是作者的這句話〕「{q}」\n"));
    if self::tongue(recent) == Tongue::AsAuthor {
        s.push_str(tongue);
    }
    s
}

/// The author asks and the seats give their views: no stream of questions back at him. Guessing his
/// meaning wrong is as bad, so the one question a seat may ask is which of two readings he meant,
/// naming both, and only when an answer to the wrong one would be wasted.
pub const VIEWS_NOT_QUESTIONS: &str = "說你自己的看法，不要為了確認而反問作者。只有他的話真的有兩種讀法、答錯就白講的時候，才只問一句，並把兩種讀法都說出來：「你是問甲，還是乙？」\n";

/// A seat's request for a speech: the scene, then [`speech_ask`].
pub fn speech_context(seat: &Seat, meeting: &Meeting, scene: &Scene, line: Option<&str>) -> Context {
    let (before, answered) = if scene.before.is_empty() && scene.answered.is_empty() { around_author(&scene.recent) } else { (scene.before.clone(), scene.answered.clone()) };
    Context { system: system(seat, meeting), stream: scene_text(scene, meeting), ask: speech_ask_with(meeting, seat, &scene.recent, &before, &answered, line) }
}

/// What a question that looks factual (a number, a limit, a date, whether something exists, a rule of
/// an outside organisation) has in it: any digit, or one of these words. The hand step puts the
/// choice 「要查」 first for such a question ([`hand_ask_for`]); any other question has it last.
pub const FACT_WORDS: [&str; 11] = ["幾", "多少", "多大", "多長", "多久", "上限", "期限", "哪一年", "有沒有", "是否有", "規定"];

/// The question looks like one whose answer is a fact ([`FACT_WORDS`], or a digit in it).
pub fn looks_factual(q: &str) -> bool {
    q.chars().any(|c| c.is_ascii_digit()) || FACT_WORDS.iter().any(|w| q.contains(w) && !(*w == "幾" && q.contains("幾乎")))
}

/// What a seat writes as its hand to say it must look the answer up: this, then the whole question.
pub const LOOKUP_HAND: &str = "要查：";

/// The question of a hand line that is a lookup (「要查：<問題>」, also with an ASCII colon); `Some("")`
/// when the seat wrote the words and no question.
pub fn lookup_hand(line: &str) -> Option<String> {
    let l = line.trim();
    let rest = l.strip_prefix("要查：").or_else(|| l.strip_prefix("要查:"))?;
    Some(rest.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(QUESTION_MAX).collect())
}

/// What a seat says when its material has no answer or when something must be looked up (the lines the
/// 4B model wrote instead of 「要查：…」 in the real runs: 「資料裡沒有。」, 「資料裡沒有台北市公開行道樹清冊的總樹數，請搜尋人員查。」,
/// 「資料裡沒有答案，請搜尋人員查。」, 「目前沒有足夠依據回答…」). One list; [`says_it_lacks`] is the one test of it.
/// A phrase that is negated just before (「不要查」, 「不需要查」, 「不用查」) is not a match.
pub const LACKS: [&str; 24] = [
    "資料裡沒有",
    "資料裡面沒有",
    "資料中沒有",
    "資料內沒有",
    "參考資料沒有",
    "沒有答案",
    "沒有這個答案",
    "沒有相關答案",
    "沒有這個資料",
    "沒有相關資料",
    "沒有資料",
    "沒有這個數字",
    "沒有相關數字",
    "沒有數字",
    "沒有足夠依據",
    "沒有足夠的依據",
    "查不到",
    "需要查",
    "要查",
    "要搜尋人員",
    "請搜尋人員",
    "需要搜尋人員",
    "請搜尋",
    "找不到答案",
];

/// A seat that has not got the answer says so in these words, or says it is not sure and must look it up
/// (「我不確定，要查一下」: 不確定 and 查 both).
fn lack_spans(text: &str) -> Vec<(usize, usize)> {
    const NEGATED: [char; 3] = ['不', '別', '免'];
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for p in LACKS {
        let mut from = 0;
        while let Some(at) = text[from..].find(p) {
            let at = from + at;
            let end = at + p.len();
            let mut before = text[..at].chars().rev();
            let (c1, c2) = (before.next(), before.next());
            let negated = (p.starts_with('要') || p.starts_with('需')) && (c1.is_some_and(|c| NEGATED.contains(&c)) || (c1 == Some('需') && c2.is_some_and(|c| NEGATED.contains(&c))));
            if !negated && !spans.iter().any(|(a, b)| at >= *a && end <= *b) {
                spans.push((at, end));
            }
            from = end;
        }
    }
    if spans.is_empty()
        && let (Some(a), Some(b)) = (text.find("不確定"), text.find('查'))
        && b > a
    {
        spans.push((a, a + "不確定".len()));
    }
    spans.sort_unstable();
    spans
}

/// The text says the seat's material has no answer, or that it must be looked up ([`LACKS`]).
pub fn says_it_lacks(text: &str) -> bool {
    !lack_spans(text).is_empty()
}

/// How many characters of `text` are not the lacking phrases and not punctuation or space: what is left to be
/// an answer of its own.
pub fn lacks_rest(text: &str) -> usize {
    let spans = lack_spans(text);
    let mut rest = String::new();
    let mut at = 0;
    for (a, b) in spans {
        if a >= at {
            rest.push_str(&text[at..a]);
            at = b;
        } else if b > at {
            at = b;
        }
    }
    rest.push_str(&text[at..]);
    rest.chars().filter(|c| c.is_alphanumeric()).count()
}

/// A line that says it lacks the answer and has more than this many characters besides the phrase is an answer
/// as well: the seat speaks (and a lookup is still started if its speech says it lacks something).
pub const LACK_ANSWER_CHARS: usize = 25;

/// A question text after 「要查：」 shorter than this is not a question (the author's own sentence is looked up).
const TRIVIAL_QUESTION: usize = 4;

/// The author's sentence is a question: a ？ in it, a correction, or one of the usual question words in its last
/// sentence (嗎 呢 幾 多少 怎麼 為什麼 是不是 …).
pub fn asks(text: &str) -> bool {
    let text = text.trim();
    if Kind::of(text) == Kind::Correction || text.contains('？') || text.contains('?') {
        return true;
    }
    const WORDS: [&str; 17] = ["嗎", "呢", "多少", "怎麼", "怎樣", "為什麼", "為何", "是不是", "要不要", "能不能", "可不可以", "有沒有", "會不會", "哪", "什麼", "誰", "還是"];
    let last = text.split(['。', '！', '!', '\n']).map(str::trim).rfind(|s| !s.is_empty()).unwrap_or("");
    WORDS.iter().any(|w| last.contains(w)) || (last.contains('幾') && !last.contains("幾乎"))
}

/// What a seat's hand line asks to look up, for the author's `sentence`. (i) 「要查：<問題>」: the question after it,
/// or, when that is no question (nothing or fewer than a few characters) and the sentence asks, the sentence.
/// (ii) A line that says it lacks the answer ([`says_it_lacks`]) with no answer of its own (at most
/// [`LACK_ANSWER_CHARS`] characters besides the phrase), when the sentence is a question: the sentence. The model's
/// format is not relied on: what it wrote decides. `None` = an ordinary hand.
pub fn lookup_of_hand(line: &str, sentence: &str) -> Option<String> {
    let sentence = sentence.trim();
    let own = || sentence.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(QUESTION_MAX).collect::<String>();
    if let Some(q) = lookup_hand(line) {
        return Some(if q.chars().count() < TRIVIAL_QUESTION && asks(sentence) && !sentence.is_empty() { own() } else { q });
    }
    (!sentence.is_empty() && asks(sentence) && says_it_lacks(line) && lacks_rest(line) <= LACK_ANSWER_CHARS).then(own)
}

/// The third form of a hand, said in the ask: for a fact that is not in the seat's 參考資料.
const LOOKUP_HAND_RULE: &str = "答案是一個事實（數字、上限、日期、有沒有某個東西、外部機構的規定），而你的參考資料裡沒有寫：只寫「要查：<完整的問題>」，不要憑印象答。";

/// The request for one line (舉手): the author's sentence last, and what was just said so that it
/// is not said again. For a question there is a third way besides the one line and 「略過」: 「要查：<問題>」
/// (the answer is a fact the seat's 參考資料 does not hold); for a question that looks factual
/// ([`looks_factual`]) that choice is the first thing the seat reads.
pub fn hand_ask_for(meeting: &Meeting, seat: &Seat, recent: &[Utterance]) -> String {
    let Some(q) = author_latest(recent).map(|u| u.text.trim()) else {
        return format!("{}{}", hand_ask(), tongue_line_of(meeting, recent));
    };
    let asks = q.ends_with('？') || q.ends_with('?');
    let mut s = String::new();
    if asks && looks_factual(q) {
        s.push_str(&format!("〔現在〕作者在問你們問題，答案像是一個事實。先看你的參考資料。\n{LOOKUP_HAND_RULE}\n資料裡有答案，就只寫一行（三十個字以內）：答案的要點，直接寫內容。都不行，只寫「略過」。\n"));
    } else if asks {
        s.push_str("〔現在〕作者在問你們問題。你能回答，就只寫一行（三十個字以內）：你的答案或具體方案要點，直接寫內容。還沒想出好主意或需要查資料時，只寫「略過」讓背後靈去查，不要為了搶答只否定別人。\n");
        s.push_str(LOOKUP_HAND_RULE);
        s.push('\n');
    } else {
        s.push_str("〔現在〕作者剛說的話，你的資料裡有答案或可以補充嗎？有具體做法、數據或新點子，就只寫一行（三十個字以內）：你的具體主張或解法，直接寫內容。還沒想出好主意或還得先查資料時，只寫「略過」讓背後靈去查，不要為了搶話只挑毛病或否定。\n");
    }
    if let Some(said) = said_before(meeting, &seat.id, recent, true) {
        s.push_str(&format!("{said}：這些不要再寫。\n"));
    }
    let tongue = tongue_line_of(meeting, recent);
    if self::tongue(recent) == Tongue::Chinese {
        s.push_str(tongue);
    }
    s.push_str(&format!("〔作者的這句話〕「{q}」\n"));
    if self::tongue(recent) == Tongue::AsAuthor {
        s.push_str(tongue);
    }
    s
}

/// A seat's request for one line: the scene, then [`hand_ask_for`].
pub fn hand_context(seat: &Seat, meeting: &Meeting, scene: &Scene) -> Context {
    Context { system: system(seat, meeting), stream: scene_text(scene, meeting), ask: hand_ask_for(meeting, seat, &scene.recent) }
}

/// The last lines of a request for a speech without the author's sentence (nobody spoke yet) and
/// for a report of a lookup; `line` = the line the seat raised its hand with.
pub fn speak_ask(line: Option<&str>) -> String {
    match line.map(str::trim).filter(|l| !l.is_empty()) {
        // a seat that raised its hand to report what it looked up reports it, from 〔剛查到的〕
        Some(l) if is_report(l) => format!("〔現在〕輪到你發言。你剛才舉手說：{l}\n用〔剛查到的〕的內容回報，先講結論，3 到 6 句，不要條列，不要再說要查。\n"),
        Some(l) => format!("〔現在〕輪到你發言。你剛才舉手說：{l}\n用 3 到 5 句講完，不要條列。\n{LOOKUP_ASK}"),
        None => format!("〔現在〕輪到你發言。用 3 到 5 句講完，不要條列。\n{LOOKUP_ASK}"),
    }
}

/// What a seat is told about looking something up: at the end of a speech's ask. The marker line
/// is taken out of the speech by [`LookupGuard`] and never shown or read aloud.
pub const LOOKUP_ASK: &str = "只有資料裡完全沒有答案、要上網才查得到時：先說「這個我要查一下。」，再另起一行寫〔要查：要查的問題〕（這一行不會被念出來）。\n";

/// A hand line that reports a lookup (the seat raised it itself when the answer came, or at the
/// deadline).
pub fn is_report(line: &str) -> bool {
    let l = line.trim();
    ["查到了：", "沒查到：", "還沒查完："].iter().any(|p| l.starts_with(p))
}

// ── the marker of a lookup ─────────────────────────────

const OPENERS: [char; 3] = ['〔', '[', '【'];
const CLOSERS: [char; 3] = ['〕', ']', '】'];
/// The words after the opening bracket, then a colon.
const TAG: [char; 2] = ['要', '查'];
/// A marker body longer than this (characters) is not one: it is dropped as it stands.
const MARK_MAX: usize = 300;
/// The longest question a lookup carries (characters).
const QUESTION_MAX: usize = 200;

/// The marker line as a speech carries it from the model's side to the conductor.
pub fn lookup_line(question: &str) -> String {
    format!("〔要查：{}〕", question.trim())
}

/// What a speech held besides its words.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lookup {
    /// The speech without the marker, trimmed.
    pub speech: String,
    /// What the seat marked to look up (the first marker; one line, at most 200 characters).
    pub question: Option<String>,
    /// A marker was there but could not be used (no closing mark, or no question in it): it is
    /// not in the speech, and no lookup was marked.
    pub malformed: bool,
}

/// [`LookupGuard`] over a whole text.
pub fn split_lookup(text: &str) -> Lookup {
    let mut g = LookupGuard::new();
    let mut speech = g.push(text);
    speech.push_str(&g.finish());
    Lookup { speech: speech.trim().to_string(), question: g.question(), malformed: g.malformed }
}

/// Takes the marker 〔要查：…〕 out of a speech as it streams, wherever it stands: what could still
/// become a marker is held back until it is known, and a marker never gets out (not whole, not
/// a piece of it, not one that was cut short). `[要查:…]` and `【要查：…】` count too.
#[derive(Debug, Default)]
pub struct LookupGuard {
    held: String,
    question: Option<String>,
    /// A marker was seen that could not be used.
    pub malformed: bool,
}

impl LookupGuard {
    pub fn new() -> LookupGuard {
        LookupGuard::default()
    }

    /// The question marked so far.
    pub fn question(&self) -> Option<String> {
        self.question.clone()
    }

    /// The next piece of the speech; what may be shown now (maybe nothing).
    pub fn push(&mut self, piece: &str) -> String {
        let mut out = String::new();
        for c in piece.chars() {
            self.feed(c, &mut out);
        }
        out
    }

    /// The speech is over: a marker that was cut short is dropped, a bracket that never became
    /// one is let go.
    pub fn finish(&mut self) -> String {
        let held = std::mem::take(&mut self.held);
        if held.chars().count() <= 1 {
            return held;
        }
        // 〔要 and 〔要查： cut short: nothing of it is shown
        self.malformed = true;
        String::new()
    }

    fn feed(&mut self, c: char, out: &mut String) {
        if self.held.is_empty() {
            if OPENERS.contains(&c) {
                self.held.push(c);
            } else {
                out.push(c);
            }
            return;
        }
        self.held.push(c);
        let body: Vec<char> = self.held.chars().skip(1).collect();
        let n = body.len();
        // the tag, then a colon
        let fits = match n {
            1 | 2 => body[n - 1] == TAG[n - 1],
            3 => matches!(body[2], '：' | ':'),
            _ => true,
        };
        if !fits {
            // not a marker: let it go, and look at the character that broke it again
            let mut held = std::mem::take(&mut self.held);
            held.pop();
            out.push_str(&held);
            self.feed(c, out);
            return;
        }
        if n >= 4 && (c == '\n' || n > MARK_MAX) {
            // a marker that never closed: dropped as far as it went; a line break is kept
            self.held.clear();
            self.malformed = true;
            if c == '\n' {
                out.push(c);
            }
            return;
        }
        if n >= 4 && CLOSERS.contains(&c) {
            let q: String = body[3..n - 1].iter().collect();
            let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
            let q: String = q.chars().take(QUESTION_MAX).collect();
            self.held.clear();
            if q.is_empty() {
                self.malformed = true;
            } else if self.question.is_none() {
                self.question = Some(q);
            }
        }
    }
}

// ── numbers a seat has no source for ───────────────────

/// A number in a speech that its seat has nothing for.
#[derive(Debug, Clone, PartialEq)]
pub struct Unsupported {
    /// The number as it was said, with its unit (「30 頁」, 「三年」, 「45%」).
    pub said: String,
    /// The same with a few characters of what stands around it, for the warning.
    pub context: String,
}

/// What follows a Chinese numeral for it to count as a number to check (and a digit string, to be
/// checked at any length): years, pages, pictures, amounts, trees, factors, length, area, time, percent.
const NUMBER_UNITS: [&str; 16] = ["年", "頁", "張", "萬", "億", "棵", "筆", "倍", "公尺", "公里", "公頃", "天", "週", "個月", "%", "％"];
/// Digit strings shorter than this, without a unit or a decimal point, are not checked: 「第 3 段」, 「2 種」.
const CHECK_DIGITS: usize = 2;

fn plain_digit(c: char) -> Option<char> {
    match c {
        '0'..='9' => Some(c),
        '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32),
        _ => None,
    }
}

/// The value of a simple Chinese numeral (一 二 兩 三 … 九 〇 零, 十 百 千: 「三十」, 「一百二十」,
/// 「十二」, 「兩千」); `None` for anything else.
fn chinese_value(t: &[char]) -> Option<f64> {
    let digit = |c: char| match c {
        '〇' | '零' => Some(0.0),
        '一' => Some(1.0),
        '二' | '兩' => Some(2.0),
        '三' => Some(3.0),
        '四' => Some(4.0),
        '五' => Some(5.0),
        '六' => Some(6.0),
        '七' => Some(7.0),
        '八' => Some(8.0),
        '九' => Some(9.0),
        _ => None,
    };
    let (mut total, mut current, mut seen) = (0.0, None::<f64>, false);
    for &c in t {
        if let Some(d) = digit(c) {
            current = Some(d);
            seen = true;
        } else if let Some(mult) = match c {
            '十' => Some(10.0),
            '百' => Some(100.0),
            '千' => Some(1000.0),
            _ => None,
        } {
            total += current.take().unwrap_or(1.0) * mult;
            seen = true;
        } else {
            return None;
        }
    }
    seen.then_some(total + current.unwrap_or(0.0))
}

fn is_numeral_char(c: char) -> bool {
    "〇零一二兩三四五六七八九十百千".contains(c)
}

/// One number found in a text: its value (「3,365,485」 = 3365485; 「12 萬」 = 120000), where it stands
/// (character range, the unit included), and whether it is worth checking in a speech.
struct Found {
    value: f64,
    from: usize,
    to: usize,
    checked: bool,
}

/// The unit that starts at `at` (after at most one space).
fn unit_after(cs: &[char], at: usize) -> Option<(&'static str, usize)> {
    let start = if cs.get(at) == Some(&' ') { at + 1 } else { at };
    NUMBER_UNITS.iter().find(|u| cs.get(start..start + u.chars().count()).is_some_and(|x| x.iter().copied().eq(u.chars()))).map(|u| (*u, start + u.chars().count()))
}

fn scaled(value: f64, unit: &str) -> f64 {
    match unit {
        "萬" => value * 1e4,
        "億" => value * 1e8,
        _ => value,
    }
}

/// The numbers of a text: digit strings (commas between digits and full-width digits normalised, a
/// decimal point kept, a following 萬／億 multiplied in) and simple Chinese numerals. `checked` =
/// a digit string of [`CHECK_DIGITS`] or more, or with a decimal point or a unit; a Chinese numeral
/// only with a unit of [`NUMBER_UNITS`] directly after it.
fn numbers_in(text: &str) -> Vec<Found> {
    let cs: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if plain_digit(cs[i]).is_some() {
            let from = i;
            let (mut digits, mut decimal) = (String::new(), false);
            while i < cs.len() {
                if let Some(d) = plain_digit(cs[i]) {
                    digits.push(d);
                    i += 1;
                } else if cs[i] == ',' && cs.get(i + 1..i + 4).is_some_and(|g| g.iter().all(|c| plain_digit(*c).is_some())) {
                    i += 1; // 3,365,485
                } else if cs[i] == '.' && !decimal && cs.get(i + 1).and_then(|c| plain_digit(*c)).is_some() {
                    digits.push('.');
                    decimal = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let Ok(value) = digits.parse::<f64>() else { continue };
            let (value, to, unit) = match unit_after(&cs, i) {
                Some((u, end)) => (scaled(value, u), end, true),
                None => (value, i, false),
            };
            let checked = digits.chars().filter(|c| *c != '.').count() >= CHECK_DIGITS || decimal || unit;
            out.push(Found { value, from, to, checked });
        } else if is_numeral_char(cs[i]) {
            let from = i;
            while i < cs.len() && is_numeral_char(cs[i]) {
                i += 1;
            }
            let (Some(value), Some((u, end))) = (chinese_value(&cs[from..i]), unit_after(&cs, i).filter(|_| cs.get(i) != Some(&' '))) else { continue };
            out.push(Found { value: scaled(value, u), from, to: end, checked: true });
        } else {
            i += 1;
        }
    }
    out
}

/// The numbers of `speech` (digit strings with their unit, years, percentages, Chinese numerals
/// directly followed by 年／頁／張／萬／億／% …) that stand in none of `support` (the seat's scene text, what
/// the author said, what was looked up). A number is found in the support when the same value stands
/// there in any form: 「3,365,485」 = 「3365485」, 「三十頁」 = 「30 頁」, 「12 萬」 = 「120,000」; a number in
/// 萬 or 億 also when one in the support is within 2% of it.
///
/// Not covered (so not flagged): fractions and ratios in words (「三分之一」), numbers in English words,
/// a rounding that is not to the 萬 or 億 (「約一千萬張」 for 12,235,152 is more than 2% off and is flagged; 
/// so is 「三百萬」 for 3,365,485), a Chinese numeral with a unit that is not in [`NUMBER_UNITS`]
/// (「三個」, 「兩階段」), a single digit without a unit.
pub fn unsupported_numbers(speech: &str, support: &[&str]) -> Vec<Unsupported> {
    let known: Vec<f64> = support.iter().flat_map(|t| numbers_in(t)).map(|f| f.value).collect();
    let cs: Vec<char> = speech.chars().collect();
    let mut out: Vec<Unsupported> = Vec::new();
    for f in numbers_in(speech).into_iter().filter(|f| f.checked) {
        let rounded = f.value >= 1e4 && f.value % 1e4 == 0.0;
        if known.iter().any(|v| *v == f.value || (rounded && ((v - f.value).abs() / f.value) <= 0.02)) {
            continue;
        }
        let said: String = cs[f.from..f.to.min(cs.len())].iter().collect::<String>().trim().to_string();
        let context: String = cs[f.from.saturating_sub(4)..(f.to + 2).min(cs.len())].iter().collect::<String>().replace('\n', " ").trim().to_string();
        if !out.iter().any(|u| u.said == said) {
            out.push(Unsupported { said, context });
        }
    }
    out
}

/// The mark that tells the scribe a statement holds numbers nobody checked (the conductor adds it to
/// the utterance in what the scribe reads; the stored utterance is never changed).
pub const UNVERIFIED_MARK: &str = "〔未查證的數字：";

/// A seat's request in three pieces. A model gets `system`, then `stream` + `ask` as the one
/// user message ([`Context::user`]); `stream` is the part that stays the same from turn to turn.
#[derive(Debug, Clone, PartialEq)]
pub struct Context {
    pub system: String,
    pub stream: String,
    pub ask: String,
}

impl Context {
    pub fn user(&self) -> String {
        format!("{}{}", self.stream, self.ask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;
    use crate::{Content, Topic};

    fn said(seat: &str, kind: UtteranceKind, text: &str) -> Utterance {
        Utterance { seq: 1, seat: seat.into(), at: String::new(), kind, text: text.into(), to: None, about: None }
    }

    #[test]
    fn a_seat_of_a_meeting_without_a_document_is_told_the_topic_and_the_files_not_a_paper() {
        let m = sample::talk();
        let seat = m.seat("expert-1").unwrap().clone();
        let sys = system(&seat, &m);
        assert!(sys.contains(&format!("議題：{}", m.purpose)) && sys.contains("沒有要改的文件"), "{sys}");
        assert!(sys.contains("作者給的內容（10 份") && sys.contains("volunteer-survey-notes.md"), "{sys}");
        // a long name is cut, nothing speaks of a paper or of paragraphs on a screen
        assert!(sys.contains("canopy cover and its r…；") && !sys.contains("論文") && !sys.contains("畫面上"), "{sys}");
        // more than twelve files: the rest is counted
        let many = Meeting { contents: (0..15).map(|i| Content { title: format!("f{i}.pdf"), ..m.contents[0].clone() }).collect(), ..m.clone() };
        assert!(system(&seat, &many).contains("f11.pdf；另外 3 份") && !system(&seat, &many).contains("f12.pdf"));
        // the user expert has nothing to rewrite here
        assert!(system(m.seat("user").unwrap(), &m).contains("從作者的角度提出看法"));

        // the scene: the 文案 about everything, the 文案 for the 議題, the record; the 議題 is not repeated
        let doc = crate::table::talk_doc(&m);
        let view = View { file: Topic::TALK_FILE.into(), first: 0, last: 0, current: 0 };
        let briefs = vec![Brief::new(Brief::OVERALL, "十份內容各講什麼。", "s", 0), Brief::new(Topic::TALK_FILE, "議題的重點。", "s", 0)];
        let (scene, notes) = Scene::of(Some(&doc), Some(&view), &briefs, &Minutes::default(), &[said(crate::AUTHOR, UtteranceKind::Say, "先從量法談起")]);
        assert!(notes.is_empty(), "{notes:?}");
        let text = scene_text(&scene, &m);
        assert!(text.starts_with("〔參考資料，不要照念・全部內容〕\n十份內容各講什麼。\n\n〔參考資料，不要照念・議題〕\n議題的重點。\n\n"), "{text}");
        assert!(!text.contains("畫面上") && !text.contains("當前段落") && text.ends_with("【作者】先從量法談起\n\n"), "{text}");
        let c = scene_context(&seat, &m, &scene, hand_ask());
        assert!(c.ask.ends_with("資料裡的術語、專有名詞照原文的寫法，不要翻譯。\n"), "{}", c.ask);
        // a meeting about a paper reads as before
        let p = sample::meeting();
        assert!(system(p.seat("expert-1").unwrap(), &p).contains("論文是別的語言也一樣") && scene_context(p.seat("expert-1").unwrap(), &p, &scene, hand_ask()).ask.contains("照論文的寫法"));
    }

    #[test]
    fn minutes_too_long_for_a_seat_are_said() {
        let items: Vec<MinuteItem> = (0..300).map(|n| MinuteItem { at: String::new(), text: "記".repeat(40), refs: vec![n] }).collect();
        let long = Minutes { items, contradictions: vec![], upto: 0 };
        let (scene, notes) = Scene::of(None, None, &[], &long, &[]);
        assert!(scene.minutes.len() < 300);
        assert_eq!(notes.iter().filter(|n| n.contains("較舊的幾條這次沒有讀到")).count(), 1, "{notes:?}");
        let (_, notes) = Scene::of(None, None, &[], &Minutes::default(), &[]);
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn a_seat_answers_in_the_language_the_author_last_spoke() {
        let zh = said(crate::AUTHOR, UtteranceKind::Say, "這一段的 sky view factor 定義清楚嗎");
        let en = said(crate::AUTHOR, UtteranceKind::Say, "Is the sky view factor defined before it is used?");
        let seat_en = said("expert-1", UtteranceKind::Say, "The definition comes two paragraphs later.");
        let short = said(crate::AUTHOR, UtteranceKind::Say, "ok");
        let looked = said(crate::AUTHOR, UtteranceKind::Focus, "Methods 第 2–4 段");
        // nobody spoke yet; the paper's language is not asked: Chinese
        assert_eq!(tongue(&[]), Tongue::Chinese);
        assert_eq!(tongue(&[looked.clone(), seat_en.clone()]), Tongue::Chinese);
        // Chinese with the paper's English terms in it is Chinese
        assert_eq!(tongue(&[en.clone(), zh.clone(), seat_en.clone()]), Tongue::Chinese);
        // his last words decide, not a seat's and not where he looked; a word too short to tell is passed over
        assert_eq!(tongue(&[zh.clone(), en.clone(), seat_en.clone(), looked.clone(), short.clone()]), Tongue::AsAuthor);
        assert_eq!(tongue(&[short]), Tongue::Chinese);
        // the line is the end of the request of a seat
        let m = sample::meeting();
        let seat = m.seats.iter().find(|s| s.role.kind == RoleKind::Expert).expect("an expert").clone();
        for (recent, want) in [(vec![zh], "用繁體中文回答"), (vec![en], "用作者剛才說話的語言回答")] {
            let scene = Scene { recent, ..Scene::default() };
            let cx = scene_context(&seat, &m, &scene, speak_ask(None));
            let last = cx.user();
            let last = last.trim_end().lines().last().expect("a last line");
            assert!(last.contains(want) && last.contains("照論文的寫法"), "{last}");
            assert!(cx.ask.starts_with(&speak_ask(None)));
        }
        assert!(system(&seat, &m).contains("論文是別的語言也一樣"));
    }

    fn paper() -> PaperDoc {
        let sec = |file: &str, title: &str, n: usize| crate::PaperSection { file: file.into(), title: title.into(), paragraphs: (0..n).map(|i| format!("{title}的第 {} 段，講樹冠與氣溫。", i + 1)).collect() };
        PaperDoc { name: "street-trees".into(), title: "行道樹與街道氣溫".into(), sections: vec![sec("intro.tex", "前言", 6), sec("method.tex", "方法", 8)], stamp: String::new() }
    }

    fn brief(key: &str, text: &str) -> Brief {
        Brief { version: 1, at: "2026-12-05T09:00:00Z".into(), ..Brief::new(key, text, "s", 0) }
    }

    #[test]
    fn a_seat_reads_its_notes_what_is_in_view_and_the_tidied_record() {
        let m = sample::meeting();
        let log = sample::log(&m, 12);
        let minutes = Minutes { items: vec![MinuteItem { at: String::new(), text: "樹冠密度比樹種重要。".into(), refs: vec![1] }], contradictions: vec![], upto: log[7].seq };
        let briefs = vec![brief(Brief::OVERALL, "全篇的重點：樹蔭降溫。"), brief("method.tex", "方法這一節要注意量測高度。"), brief("intro.tex", "前言的資料。")];
        let view = View { file: "method.tex".into(), first: 2, last: 4, current: 3 };
        let (scene, notes) = Scene::of(Some(&paper()), Some(&view), &briefs, &minutes, &log);
        assert!(notes.is_empty(), "{notes:?}");
        let text = scene_text(&scene, &m);
        // its own notes for this part, not another part's; the three blocks in view, the current one marked
        assert!(text.contains("〔參考資料，不要照念・全篇〕\n全篇的重點") && text.contains("〔參考資料，不要照念・方法〕\n方法這一節") && !text.contains("前言的資料"));
        assert!(text.contains("〔畫面上：方法 第 3–5 段〕") && text.contains("（第 4 段・當前段落）方法的第 4 段") && text.contains("（第 3 段）") && !text.contains("方法的第 6 段"));
        // the record: the scribe's line, then only what the scribe has not read yet
        assert!(text.contains("〔會議記錄・書記整理〕\n- 樹冠密度比樹種重要。"));
        assert_eq!(scene.recent.iter().map(|u| u.seq).collect::<Vec<_>>(), log[8..].iter().map(|u| u.seq).collect::<Vec<_>>());
        let order: Vec<usize> = ["・全篇〕", "・方法〕", "〔畫面上", "書記整理〕", "【"].iter().map(|k| text.find(k).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
        assert!(scene_tokens(&scene, &m) <= crate::SCENE_TOKENS);
        let seat = m.seat("expert-1").unwrap();
        let c = scene_context(seat, &m, &scene, hand_ask());
        assert!(c.user().starts_with(&text) && c.ask.starts_with(&hand_ask()) && c.user().ends_with(tongue_line(&scene.recent)));
    }

    #[test]
    fn while_the_author_stays_only_the_end_of_a_request_changes() {
        let m = sample::meeting();
        let log = sample::log(&m, 12);
        let briefs = vec![brief("method.tex", "方法這一節的資料。")];
        let view = View { file: "method.tex".into(), first: 0, last: 2, current: 1 };
        let before = scene_text(&Scene::of(Some(&paper()), Some(&view), &briefs, &Minutes::default(), &log[..3]).0, &m);
        let after = scene_text(&Scene::of(Some(&paper()), Some(&view), &briefs, &Minutes::default(), &log[..5]).0, &m);
        assert!(after.starts_with(&before) && after.len() > before.len());
        // and when the scribe has tidied the record, everything before the record is still the same
        let minutes = Minutes { items: vec![MinuteItem { at: String::new(), text: "記了一行。".into(), refs: vec![] }], contradictions: vec![], upto: log[3].seq };
        let tidied = scene_text(&Scene::of(Some(&paper()), Some(&view), &briefs, &minutes, &log).0, &m);
        let fixed = &before[..before.find("〔作者看到").unwrap()];
        assert!(fixed.contains("〔畫面上") && tidied.starts_with(fixed));
    }

    #[test]
    fn a_scene_never_outgrows_the_seat() {
        let m = sample::meeting();
        let log = sample::log(&m, 40);
        let long = |file: &str, title: &str| crate::PaperSection { file: file.into(), title: title.into(), paragraphs: (0..30).map(|_| "樹".repeat(600)).collect() };
        let p = PaperDoc { name: "n".into(), title: String::new(), sections: vec![long("a.tex", "甲")], stamp: String::new() };
        let briefs = vec![brief(Brief::OVERALL, &"全篇的一句話。".repeat(400)), brief("a.tex", &"這一節的一句話。".repeat(900))];
        let minutes = Minutes { items: (0..200).map(|_| MinuteItem { at: String::new(), text: "記".repeat(30), refs: vec![] }).collect(), contradictions: vec![], upto: 0 };
        let view = View { file: "a.tex".into(), first: 0, last: 29, current: 12 };
        let (scene, notes) = Scene::of(Some(&p), Some(&view), &briefs, &minutes, &log);
        assert!(scene_tokens(&scene, &m) <= crate::SCENE_TOKENS + 200, "{}", scene_tokens(&scene, &m));
        // the current block is read, with its neighbours; what was cut is said
        let read: Vec<usize> = scene.visible.iter().map(|s| s.index).collect();
        assert!(read.contains(&12) && read.len() == 4 && read.windows(2).all(|w| w[1] == w[0] + 1), "{read:?}");
        assert!(notes.iter().any(|n| n.contains("畫面上有 30 段")) && notes.iter().any(|n| n.contains("全篇")) && notes.iter().any(|n| n.contains("這一節")), "{notes:?}");
        assert!(crate::SCENE_TOKENS * 5 / 4 < crate::SEAT_ROOM);
    }

    #[test]
    fn nothing_in_view_and_no_paper_still_make_a_scene() {
        let m = sample::meeting();
        let log = sample::log(&m, 4);
        let (none, _) = Scene::of(Some(&paper()), None, &[], &Minutes::default(), &log);
        let text = scene_text(&none, &m);
        assert!(none.visible.is_empty() && none.section.is_empty() && !text.contains("〔畫面上") && !text.contains("你的資料") && text.contains("【作者】"));
        let view = View { file: "method.tex".into(), first: 0, last: 1, current: 0 };
        let (blind, _) = Scene::of(None, Some(&view), &[brief("method.tex", "只有資料。")], &Minutes::default(), &log);
        assert!(blind.visible.is_empty() && blind.brief.is_some());
        // a view past the end of a section reads its last block
        let far = View { file: "intro.tex".into(), first: 9, last: 12, current: 10 };
        let (end, _) = Scene::of(Some(&paper()), Some(&far), &[], &Minutes::default(), &log);
        assert_eq!(end.visible.iter().map(|s| (s.index, s.current)).collect::<Vec<_>>(), vec![(5, true)]);
    }

    #[test]
    fn a_figure_is_read_as_its_caption_and_a_table_with_its_source() {
        let fig = "\\begin{figure}\n\\includegraphics{figures/trees.pdf}\n\\caption{樹冠密度與氣溫}\n\\label{fig:canopy}\n\\end{figure}";
        assert_eq!(seen_text(fig), "〔圖 fig:canopy〕樹冠密度與氣溫");
        let tab = "\\begin{table}\\caption{三條街}\\label{tab:s}\\begin{tabular}{ll}a&b\\end{tabular}\\end{table}";
        assert!(seen_text(tab).starts_with("〔表 tab:s〕三條街\n\\begin{table}"));
        let m = sample::meeting();
        let focus = Utterance { about: None, ..Utterance::new("author", UtteranceKind::Focus, "方法 第 3–5 段") };
        assert_eq!(render_said(&focus, &m), "〔作者看到：方法 第 3–5 段〕\n\n");
    }

    #[test]
    fn a_request_is_system_then_scene_then_ask() {
        let m = sample::meeting();
        let log = sample::log(&m, 4);
        let seat = m.seat("expert-1").unwrap();
        let scene = Scene { recent: log, ..Scene::default() };
        let c = scene_context(seat, &m, &scene, speak_ask(Some("樹冠密度比樹種重要")));
        assert!(c.system.contains(&seat.role.name) && c.system.contains("不能自己上網查"));
        assert!(c.user().starts_with(&c.stream) && c.user().ends_with(&c.ask));
        assert!(c.ask.contains("樹冠密度比樹種重要") && hand_ask().contains("略過"));
        assert!(c.stream.contains("【作者】") && c.stream.contains("〔作者看到：緒論 第 1–4 段〕"));
    }

    // ── answering the author's last sentence ──

    fn author(seq: u64, text: &str) -> Utterance {
        Utterance { seq, ..said(crate::AUTHOR, UtteranceKind::Say, text) }
    }

    fn seat_said(seq: u64, seat: &str, text: &str) -> Utterance {
        Utterance { seq, ..said(seat, UtteranceKind::Say, text) }
    }

    #[test]
    fn the_ask_ends_with_the_authors_latest_sentence_as_the_task() {
        let m = sample::meeting();
        let seat = m.seat("expert-1").unwrap();
        let log = vec![
            author(1, "樹冠要怎麼量？"),
            seat_said(2, "expert-1", "用空拍影像量。"),
            author(3, "那第二年呢？"),
            seat_said(4, "expert-2", "第二年補冬季。"),
        ];
        for line in [None, Some("樹冠密度比樹種重要")] {
            let ask = speech_ask(&m, seat, &log, line);
            // the task is the author's LATEST sentence (not the first, not a seat's), and it is the last line
            assert_eq!(ask.trim_end().lines().last().unwrap(), "〔你要回答的就是作者的這句話〕「那第二年呢？」", "{ask}");
            // (a terse sentence like this one shows the two things said before it, whole, right above it)
            assert!(!ask.split("〔前面剛說的〕").next().unwrap().contains("樹冠要怎麼量") && ask.contains("〔前面剛說的〕\n【作者】樹冠要怎麼量？"), "{ask}");
            // before it: the language line (the request still ends with what the author said)
            assert!(ask.contains(tongue_line_of(&m, &log)) && ask.starts_with("〔現在〕輪到你發言。\n"), "{ask}");
            // the seat's own hand line is background to the answer, never the task
            assert_eq!(line.is_some_and(|l| ask.contains(&format!("你剛才舉手想補充：{l}"))), line.is_some());
        }
        // the hand's ask ends with it too
        let hand = hand_ask_for(&m, seat, &log);
        assert_eq!(hand.trim_end().lines().last().unwrap(), "〔作者的這句話〕「那第二年呢？」", "{hand}");
        // what the author asked decides how it is answered: a correction, a brief answer, a definition, a reason
        let ask = |q: &str| speech_ask(&m, seat, &[author(1, q)], None);
        assert!(ask("不是這個意思，我是問第一年要不要先只做分割。").contains("作者在更正你：不要道歉"));
        assert!(ask("太長了，重點？").contains("只用一到兩句話"));
        assert!(ask("你剛剛說的空間交叉驗證是什麼？").contains("用日常的話說這個詞是什麼意思"));
        assert!(ask("為什麼？根據是什麼？").contains("再說根據：資料裡哪一份"));
        assert!(ask("這一節最大的問題會是什麼？").contains("第一句就把答案說出來"), "an open question is not a definition");
        assert!(ask("這一節最大的問題會是什麼？").contains(VIEWS_NOT_QUESTIONS), "a seat gives its view; it asks only which of two readings he meant");
        assert!(ask("詳細說一下怎麼量").contains("最多十句") && ask("那第二年呢？").contains("共一到三句話"));
        // the cap of a speech follows: a brief one three, the usual six, a detailed one ten
        assert_eq!([Length::of("重點？").cap(), Length::of("那第二年呢？").cap(), Length::of("細節呢？").cap()], [3, 6, crate::SENTENCES_MAX]);
        // a long sentence that merely has 重點 or 細節 in it (the opening question of a real meeting) asks for no length
        let opening = "我要把一個影像處理的案子寫成國科會的研究計畫，今天只想弄研究方法那一節。專案筆記跟審查會看的重點我都丟進來了，你們先看一下，覺得這一節最大的問題會是什麼？";
        assert_eq!([Length::of(opening), Length::of("審查七項裡的細節與比較基準，我們這一節要怎麼分配篇幅，你覺得呢？")], [Length::Normal, Length::Normal]);
        assert!(speech_ask(&m, seat, &[author(1, opening)], None).contains("共兩到五句話"));
        // without a sentence of the author's (nobody spoke yet), or when it reports a lookup: as before
        assert_eq!(speech_ask(&m, seat, &[], None), format!("{}{}", speak_ask(None), tongue_line_of(&m, &[])));
        let report = speech_ask(&m, seat, &[author(1, "樹冠要怎麼量？")], Some("查到了：用植被指數"));
        assert!(report.contains("用〔剛查到的〕的內容回報") && !report.contains("〔你要回答的"), "{report}");
        // an author who writes in another language is answered in it: that line is the last one then
        let en = speech_ask(&m, seat, &[author(1, "What is the biggest problem of this section?")], None);
        assert!(en.trim_end().lines().last().unwrap().starts_with("作者剛才不是用中文說的"), "{en}");
        assert!(en.contains("〔你要回答的就是作者的這句話〕「What is the biggest problem of this section?」"), "{en}");
        // a question to the room is answered if it can be: the hand is asked for the answer, a statement for an addition
        let asks = hand_ask_for(&m, seat, &[author(1, "那第二年呢？")]);
        let says = hand_ask_for(&m, seat, &[author(1, "我想把評估分開看。")]);
        assert!(asks.contains("作者在問你們問題") && !says.contains("作者在問你們問題") && says.contains("可以補充嗎"), "{asks}{says}");
        // a long sentence is quoted whole: it is the task
        let long = "我要把一個影像處理的案子寫成研究計畫，今天只想弄研究方法那一節，你們覺得這一節最大的問題會是什麼？".repeat(2);
        assert!(speech_ask(&m, seat, &[author(1, &long)], None).contains(&format!("「{long}」")));
    }

    #[test]
    fn a_seat_is_told_what_was_already_said_so_it_does_not_repeat() {
        let m = sample::meeting();
        let seat = m.seat("expert-1").unwrap();
        let other = m.seat("expert-2").unwrap();
        let mine = "冬天逆光讓樹冠分割破碎，誤差會帶進覆蓋率與健康判讀，所以要先定義失敗。後面還有很多話。";
        let theirs = "小節要對應研究目標，每節回答四件事，不要把技術流程列成清單。";
        let log = vec![author(1, "最大的問題是什麼？"), seat_said(2, "expert-1", mine), seat_said(3, "expert-2", theirs), author(4, "那第二年呢？")];
        let ask = speech_ask(&m, seat, &log, None);
        // each seat's last speech in one clause, this seat as 「你」, and what to do instead of saying it again
        assert!(ask.contains("你剛說過「冬天逆光讓樹冠分割破碎，誤差會帶進覆蓋率與健康判讀」"), "{ask}");
        assert!(ask.contains(&format!("{}剛說過「小節要對應研究目標，每節回答四件事」", other.role.name)), "{ask}");
        assert!(ask.contains("不要再說一次；補一個新的點、或不同意，或只說「我沒有要補充的」"), "{ask}");
        // seen from the other seat the same two speeches swap places
        let ask2 = speech_ask(&m, other, &log, None);
        assert!(ask2.contains("你剛說過「小節要對應研究目標") && ask2.contains(&format!("{}剛說過「冬天逆光讓樹冠分割破碎", seat.role.name)), "{ask2}");
        // the hand is told the same
        assert!(hand_ask_for(&m, seat, &log).contains("你剛說過「冬天逆光讓樹冠分割破碎") && hand_ask_for(&m, seat, &log).contains("這些不要再寫"));
        // nobody spoke yet: nothing to say about it
        assert!(!speech_ask(&m, seat, &[author(1, "最大的問題是什麼？")], None).contains("剛說過"));
        // and the scene shows an earlier speech as its gist, never whole: a small model goes on in the manner
        // of what it read last, so a long speech right before the ask is recited again
        let long = "樹冠分割在冬天逆光時不穩。".repeat(30);
        let scene = Scene { recent: vec![author(1, "問題？"), seat_said(2, "expert-1", &long)], ..Scene::default() };
        let text = scene_text(&scene, &m);
        assert!(text.contains("【問題？") || text.contains("【作者】問題？"));
        assert!(text.contains(&format!("【{}】樹冠分割在冬天逆光時不穩。", seat.role.name)) && text.contains("（後略）") && text.chars().count() < 200, "{text}");
        // the author's words stay whole, and a short speech stays as it is
        let q = "我要把一個影像處理的案子寫成研究計畫，".repeat(20);
        let scene = Scene { recent: vec![author(1, &q), seat_said(2, "expert-2", "好。")], ..Scene::default() };
        let text = scene_text(&scene, &m);
        assert!(text.contains(&q) && text.contains("】好。\n\n") && !text.contains("後略"));
        // the cloud reads the whole speech (render_said is what the 背後靈 reads)
        assert!(render_said(&seat_said(2, "expert-1", &long), &m).contains(&long));
    }

    // ── looking something up ──

    /// The guard over a speech given in pieces of `n` characters.
    fn guarded(text: &str, n: usize) -> (String, Option<String>, bool) {
        let mut g = LookupGuard::new();
        let chars: Vec<char> = text.chars().collect();
        let mut shown = String::new();
        for piece in chars.chunks(n) {
            shown.push_str(&g.push(&piece.iter().collect::<String>()));
        }
        shown.push_str(&g.finish());
        (shown, g.question(), g.malformed)
    }

    #[test]
    fn the_marker_is_taken_out_wherever_the_pieces_are_cut() {
        let text = "這個我要查一下。\n〔要查：樹冠覆蓋率用空拍影像怎麼量〕";
        for n in [1, 2, 3, 5, 100] {
            let (shown, q, bad) = guarded(text, n);
            assert_eq!(shown.trim(), "這個我要查一下。", "pieces of {n}");
            assert_eq!(q.as_deref(), Some("樹冠覆蓋率用空拍影像怎麼量"), "pieces of {n}");
            assert!(!bad);
        }
        let l = split_lookup(text);
        assert_eq!((l.speech.as_str(), l.question.as_deref(), l.malformed), ("這個我要查一下。", Some("樹冠覆蓋率用空拍影像怎麼量"), false));
        // other brackets, an ascii colon, a marker in the middle of the speech
        assert_eq!(split_lookup("先講。[要查:a b]\n後講。").question.as_deref(), Some("a b"));
        assert_eq!(split_lookup("先講。【要查：問題】後講。").speech, "先講。後講。");
        assert_eq!(lookup_line("  問題 "), "〔要查：問題〕");
        assert_eq!(split_lookup(&lookup_line("問題")).question.as_deref(), Some("問題"));
    }

    #[test]
    fn a_bracket_that_is_not_a_marker_stays_in_the_speech() {
        for text in ["見圖〔1〕與表[2]。", "他說【重點】在這裡", "〔要點〕有三個", "結尾是[", "[查：不是]"] {
            for n in [1, 4] {
                let (shown, q, bad) = guarded(text, n);
                assert_eq!((shown.as_str(), q, bad), (text, None, false), "{text} in pieces of {n}");
            }
        }
    }

    #[test]
    fn a_marker_that_is_malformed_never_gets_into_the_speech() {
        // no closing mark before the line ends, cut short at the end, empty, too long
        for (text, speech) in [("好。\n〔要查：沒有結尾\n接著講", "好。\n\n接著講"), ("好。〔要查：沒有結尾", "好。"), ("好。〔要", "好。"), ("好。〔要查：", "好。"), ("好。〔要查：〕後面", "好。後面")] {
            let l = split_lookup(text);
            assert_eq!((l.speech.as_str(), l.question.clone(), l.malformed), (speech, None, true), "{text}");
            let (shown, q, bad) = guarded(text, 1);
            assert_eq!((shown.trim(), q, bad), (speech.trim(), None, true), "{text} one character at a time");
        }
        let long = format!("好。〔要查：{}〕", "字".repeat(MARK_MAX + 10));
        let l = split_lookup(&long);
        assert!(l.malformed && l.question.is_none() && !l.speech.contains('〔') && !l.speech.contains("要查"), "{l:?}");
        // a lone opening bracket at the very end is only a bracket
        assert_eq!(split_lookup("講完了〔").speech, "講完了〔");
        // the first marker counts; a second does not make a second lookup
        assert_eq!(split_lookup("〔要查：甲〕〔要查：乙〕").question.as_deref(), Some("甲"));
        // a question is one line of at most 200 characters
        let q = split_lookup(&format!("〔要查：{}〕", "問 ".repeat(110))).question.unwrap();
        assert!(q.chars().count() <= 200 && !q.contains('\n'));
    }

    #[test]
    fn a_seat_is_told_how_to_look_something_up_at_the_end_of_its_ask() {
        let m = sample::meeting();
        let seat = m.seat("expert-1").unwrap();
        for ask in [speak_ask(None), speak_ask(Some("樹冠密度比樹種重要")), speech_ask(&m, seat, &[author(1, "樹冠要怎麼量？")], None), speech_ask(&m, seat, &[author(1, "樹冠要怎麼量？")], Some("樹冠密度比樹種重要"))] {
            assert!(ask.contains(LOOKUP_ASK) && ask.contains("〔要查：") && ask.contains("這個我要查一下。") && ask.lines().count() <= 10, "{ask}");
        }
        assert!(speak_ask(None).ends_with(LOOKUP_ASK) && speak_ask(Some("樹冠密度比樹種重要")).ends_with(LOOKUP_ASK));
        // a seat that reports what it looked up is not told to look things up again
        let report = speak_ask(Some("查到了：空拍影像用植被指數分出樹冠"));
        assert!(!report.contains("〔要查：") && report.contains("〔剛查到的〕") && report.lines().count() <= 4, "{report}");
        assert!(is_report("查到了：甲") && is_report("沒查到：乙") && is_report("還沒查完：丙") && !is_report("查一下"));
    }

    #[test]
    fn what_a_seat_looked_up_is_the_last_block_of_its_scene() {
        let m = sample::talk();
        let log = sample::log(&m, 4);
        let found = Arrived { question: "修剪對遮蔭的影響怎麼量".into(), text: "查到兩篇，都是單一樹種。".into(), sources: vec![("甲論文".into(), "https://example.org/a".into())], found: true };
        let scene = Scene { recent: log, arrived: vec![found.clone()], ..Scene::default() };
        let text = scene_text(&scene, &m);
        let at = text.find("〔剛查到的〕").expect("the block");
        assert!(text[at..].contains("修剪對遮蔭的影響怎麼量") && text[at..].contains("查到兩篇，都是單一樹種。") && text[at..].contains("來源：甲論文（https://example.org/a）"), "{text}");
        assert!(text[..at].contains("【作者】"), "after the latest words");
        assert!(text[at..].ends_with("\n\n") && !text[at..].contains("【"), "nothing after it");
        // without it the scene is what it was
        assert_eq!(scene_text(&Scene { arrived: vec![], ..scene.clone() }, &m), text[..at]);
        // nothing found: it says so and cites nothing
        let none = Arrived { text: "查到的網頁沒有回答這個問題".into(), sources: vec![], found: false, ..found };
        let text = scene_text(&Scene { arrived: vec![none], ..Scene::default() }, &m);
        assert!(text.starts_with("〔剛查的結果〕") && text.contains("沒有查到：查到的網頁沒有回答這個問題") && !text.contains("來源"), "{text}");
    }

    // ── a terse sentence, a lookup hand, numbers, a wrap-up ──

    #[test]
    fn a_terse_sentence_is_asked_with_its_reading_first() {
        let m = sample::meeting();
        let seat = m.seat("expert-1").unwrap();
        // the real cases of the 2026-12-06 meeting, and what is not terse
        for q in ["分兩階段可以嗎？", "那第二年呢？", "那評估呢？", "這樣可以嗎", "還有嗎？", "那評估要怎麼寫？", "它的授權呢？"] {
            assert!(is_terse(q), "{q}");
        }
        for q in [
            "樹蔭到底降幾度？",
            "這一段要不要改？",
            "樹冠要怎麼量？",
            "太長了，重點？",
            "不是這個意思，我是問第一年要不要先只做分割。",
            "為什麼？根據是什麼？",
            "好，先到這裡，把結論和待辦整理出來。",
            "那空間交叉驗證和隨機切分比起來，哪一個比較容易被審查委員接受？",
            "我想把評估分開看。",
            "好",
        ] {
            assert!(!is_terse(q), "{q}");
        }
        let log = vec![
            author(1, "評估那一節要放哪幾個指標？"),
            seat_said(2, "expert-1", "放分割 IoU、健康分類準確率，以及空間交叉驗證。"),
            seat_said(3, "expert-2", "我建議把專案分成兩年做，第一年先做資料與分割，第二年做健康判讀與季節變化，這樣審查會比較好對應。"),
            author(4, "分兩階段可以嗎？"),
        ];
        let (before, answered) = around_author(&log);
        assert_eq!((before.iter().map(|u| u.seq).collect::<Vec<_>>(), answered.len()), (vec![2, 3], 0));
        let ask = speech_ask_with(&m, seat, &log, &before, &answered, None);
        let lines: Vec<&str> = ask.lines().collect();
        // the first instruction line is the reading line; the answer-first line of a plain question is gone
        assert_eq!((lines[0], lines[1]), ("〔現在〕輪到你發言。", TERSE_ASK.trim_end()), "{ask}");
        assert!(!ask.contains("第一句就把答案說出來") && !ask.contains("你是問＿＿，還是＿＿？"), "a terse sentence is never only asked back: {ask}");
        assert!(ask.contains("如果你是問＿＿，") && ask.contains("共一到三句話") && !ask.contains(VIEWS_NOT_QUESTIONS), "{ask}");
        // right above his sentence: the two things said before it, whole (not their gists)
        let above = ask.find("〔前面剛說的〕").unwrap();
        let task = ask.find("〔你要回答的就是作者的這句話〕「分兩階段可以嗎？」").unwrap();
        assert!(above < task && ask[above..task].contains("放分割 IoU、健康分類準確率，以及空間交叉驗證。") && ask[above..task].contains("這樣審查會比較好對應。"), "{ask}");
        assert_eq!(ask.trim_end().lines().last().unwrap(), "〔你要回答的就是作者的這句話〕「分兩階段可以嗎？」");
        // the scene carries the two from the log, also when the scribe has already read them (the scene's `recent` no longer has them)
        let scene = Scene { recent: log[3..].to_vec(), before: before.clone(), answered: answered.clone(), ..Scene::default() };
        let c = speech_context(seat, &m, &scene, None);
        assert!(c.ask.contains("這樣審查會比較好對應。") && c.ask.starts_with("〔現在〕輪到你發言。\n作者這句話很短。"), "{}", c.ask);
        // a terse sentence that is not a plain one keeps the instruction of its kind
        assert!(!speech_ask(&m, seat, &[author(1, "不對，我是問那第二年呢？")], None).contains("作者這句話很短"));
    }

    #[test]
    fn a_normal_question_is_asked_as_before() {
        let m = sample::meeting();
        let seat = m.seat("expert-1").unwrap();
        let q = "樹蔭到底降幾度？";
        let ask = speech_ask(&m, seat, &[author(1, q)], None);
        let want = format!("〔現在〕輪到你發言。\n第一句就把答案說出來；再用一句說根據是資料裡哪一份、哪一點。\n共兩到五句話。不要條列，不要標題。\n只用參考資料裡有的；資料裡沒有的節號、數字、文獻不要用。\n{VIEWS_NOT_QUESTIONS}{LOOKUP_ASK}用繁體中文回答；論文裡的術語、專有名詞照論文的寫法，不要翻譯。\n〔你要回答的就是作者的這句話〕「{q}」\n");
        assert_eq!(ask, want);
        // with a hand line and an earlier speech of its own: the same lines as before, nothing of the terse kind
        let log = vec![author(1, "最大的問題是什麼？"), seat_said(2, "expert-1", "冬天逆光讓樹冠分割破碎。"), author(3, q)];
        let ask = speech_ask(&m, seat, &log, Some("樹冠密度比樹種重要"));
        assert!(ask.contains("你剛才舉手想補充：樹冠密度比樹種重要") && ask.contains("你剛說過「冬天逆光讓樹冠分割破碎」") && !ask.contains("作者這句話很短") && !ask.contains("〔前面剛說的〕"), "{ask}");
    }

    #[test]
    fn the_second_seat_is_shown_what_the_first_just_said() {
        let m = sample::meeting();
        let (one, two) = (m.seat("expert-1").unwrap(), m.seat("expert-2").unwrap());
        let long = "先交代街景影像來源、標註來源與授權，再講數量與品質。".repeat(6);
        let log = vec![author(1, "資料那一小節第一段要先講什麼？"), seat_said(2, "expert-1", &long)];
        let (before, answered) = around_author(&log);
        let ask = speech_ask_with(&m, two, &log, &before, &answered, None);
        let one_name = m.name_of("expert-1");
        let said = format!("{one_name} 剛說了：『{}』。不要重複他；只說不同的、補充的或不同意的，沒有就說『我沒有要補充的』。", gist(&long));
        assert!(ask.contains(&said) && gist(&long).chars().count() <= 91, "{ask}");
        // an early line: before the lookup rule and the language line, after the lines about how to answer
        assert!(ask.find(&said).unwrap() < ask.find(LOOKUP_ASK).unwrap() && ask.find("共兩到五句話").unwrap() < ask.find(&said).unwrap(), "{ask}");
        // the seat that spoke is not told about itself, and a seat is told nothing when nobody answered
        assert!(!speech_ask_with(&m, one, &log, &before, &answered, None).contains("剛說了：『"));
        assert!(!speech_ask(&m, two, &[author(1, "資料那一小節第一段要先講什麼？")], None).contains("剛說了：『"));
        // the scene takes it from the log: the scribe may have noted the speech already
        let scene = Scene { recent: vec![log[0].clone()], answered, ..Scene::default() };
        assert!(speech_context(two, &m, &scene, None).ask.contains(&said));
    }

    #[test]
    fn a_factual_question_can_be_answered_with_a_lookup_hand() {
        let m = sample::meeting();
        let seat = m.seat("expert-1").unwrap();
        for q in ["國科會專題計畫的執行期限最長可以幾年？", "Cityscapes 以外，有沒有專門標行道樹的公開街景資料集？多大？", "這個資料集有 3 萬張嗎？"] {
            assert!(looks_factual(q), "{q}");
            let ask = hand_ask_for(&m, seat, &[author(1, q)]);
            // the choice is the first thing it reads, with the sort of answer that needs it
            let first: Vec<&str> = ask.lines().take(3).collect();
            assert!(first[0].starts_with("〔現在〕") && first[1].contains("要查：<完整的問題>") && first[1].contains("參考資料裡沒有寫") && first[1].contains("不要憑印象答"), "{ask}");
            assert!(ask.contains("略過") && ask.trim_end().lines().last().unwrap() == format!("〔作者的這句話〕「{q}」"), "{ask}");
        }
        // any other question: as before, with the choice after it; a statement has none
        let plain = hand_ask_for(&m, seat, &[author(1, "這一節最大的問題會是什麼？")]);
        assert!(plain.starts_with("〔現在〕作者在問你們問題。你能回答，就只寫一行") && plain.contains("要查：<完整的問題>"), "{plain}");
        assert!(plain.find("略過").unwrap() < plain.find("要查：").unwrap());
        assert!(!hand_ask_for(&m, seat, &[author(1, "我想把評估分開看。")]).contains("要查"));
        assert!(!looks_factual("這一節最大的問題會是什麼？") && !looks_factual("結果幾乎沒有差別嗎？"));
        // the line it writes
        assert_eq!(lookup_hand("要查：國科會專題計畫最長幾年"), Some("國科會專題計畫最長幾年".to_string()));
        assert_eq!(lookup_hand(" 要查: 甲  乙 "), Some("甲 乙".to_string()));
        assert_eq!((lookup_hand("要查："), lookup_hand("三年"), lookup_hand("略過")), (Some(String::new()), None, None));
    }

    #[test]
    fn a_wrap_up_is_told_in_one_place() {
        for q in ["好，先到這裡，把結論和待辦整理出來。", "我們收尾吧", "做個總結", "把會議記錄整理一下", "先停在這裡，列出待辦"] {
            assert!(is_wrap_up(q), "{q}");
        }
        for q in ["結論可以怎麼寫？", "待辦要整理成表嗎？", "評估那一節要放哪幾個指標？", "這一節的結論是什麼？", "整理一下前面的方法"] {
            assert!(!is_wrap_up(q), "{q}");
        }
    }

    fn unsupported(speech: &str, support: &[&str]) -> Vec<String> {
        unsupported_numbers(speech, support).into_iter().map(|u| u.said).collect()
    }

    #[test]
    fn a_number_that_is_not_in_the_seats_scene_is_flagged() {
        let scene = ["參考資料：專案約四萬張街景影像，兩千張有標記，總共三年。"];
        // the two numbers of the real meeting that had no source, and a year, a percent, a decimal
        assert_eq!(unsupported("最長可以三年，一年期至多 30 頁、多年期至多 45 頁。", &["專案要做兩年。"]), ["三年", "一年", "30 頁", "45 頁"]);
        assert_eq!(unsupported("審查在 2024 年改版，通過率約 45%，門檻 0.75。", &scene), ["2024 年", "45%", "0.75"]);
        // the context is a few characters around it
        let u = unsupported_numbers("最長可以三年，因為方法一節要自己分配篇幅。", &[]);
        assert_eq!((u[0].said.as_str(), u[0].context.as_str()), ("三年", "最長可以三年，因"));
        // a number said twice is one entry
        assert_eq!(unsupported("30 頁，也就是 30 頁。", &[]), ["30 頁"]);
        // 萬: a rounding more than 2% off is not the same
        let streets = ["StreetTree 有 12,235,152 張影像與 3,365,485 棵樹。"];
        assert_eq!(unsupported("大約三百萬張。", &streets), ["三百萬"]);
        assert!(unsupported("大約三百三十六萬棵，一千二百二十三萬張。", &streets).is_empty(), "rounded to the 萬");
        assert_eq!(unsupported("大約 300 萬張。", &["3,365,485 棵"]), ["300 萬"]);
    }

    #[test]
    fn a_number_from_the_references_or_from_the_author_is_not_flagged() {
        let support = ["全篇：StreetTree 有 12,235,152 張街景影像，涵蓋 3,365,485 棵行道樹；WHU-STree 約兩萬實例。專案約四萬張影像，兩千張有標記。Lu 2023 的回顧。", "【作者】我要寫三年的計畫，一年期 30 頁。"];
        // the same value in another form: commas, full-width digits, a Chinese numeral, 萬, a year
        for speech in ["約 12235152 張影像。", "3,365,485 棵行道樹。", "資料有４萬張，標記 2000 張。", "兩千張有標記。", "WHU-STree 約 2 萬實例。", "Lu 2023 說過。", "計畫是三年，一年期 30 頁。", "約 336 萬棵樹。", "第 3 段、2 種、八個人"] {
            assert_eq!(unsupported(speech, &support), Vec::<String>::new(), "{speech}");
        }
        // what the author said counts too, and nothing is flagged when there is no number at all
        assert!(unsupported("你說三年，那就先照三年。", &["【作者】三年"]).is_empty() && unsupported("可以分兩階段，先做分割。", &[]).is_empty());
    }

    /// Every hand and speech answer of the real runs (the traces of 2026-12-06) that said the seat's material has
    /// no answer or that someone must look: true; every other hand and speech line of those runs: false.
    #[test]
    fn a_table_of_the_real_lines_says_which_lack_the_answer() {
        let lacks = [
            // trace4: the hand step and the speech after 「台北市公開的行道樹清冊大概有幾棵樹？」
            "資料裡沒有。",
            "資料裡沒有台北市公開行道樹清冊的總樹數，請搜尋人員查。",
            // trace4: the hand step after the number question
            "資料裡沒有答案，請搜尋人員查。",
            // trace4: the speech that did mark it (the marker is taken out before the test: this is its words)
            "目前沒有足夠依據回答需要補多少張標註才夠，因為 project-notes.md 只提到約兩千張標記且未列出分割指標或健康判讀的準確率門檻。",
            // other words of the same kind
            "我不確定，要查一下。",
            "這個數字需要查。",
            "查不到這個數字。",
            "資料中沒有這個數字。",
            "請搜尋人員確認。",
            "目前沒有相關資料。",
        ];
        for l in lacks {
            assert!(says_it_lacks(l), "{l}");
        }
        let has = [
            "略過",
            "資料量不足與評估指標缺失是最大問題。",
            "小樣本與季節變化是最大風險，需誠實寫成缺口與備案。",
            "最大問題是街景季節不全與冬季落葉，導致健康判讀準確率僅三成且無法跨季節驗證。",
            "建議放：樹冠分割指標、健康分類準確率、空間交叉驗證結果。",
            "第三年聚焦跨城市推廣與部署效能驗證。",
            "建議將健康判讀與季節、無標記影像合併，避免年度對不上。",
            "第一年做分割、第二年做健康判讀，這樣分可以嗎？",
            "缺乏季節變異與無標記影像，導致覆蓋率與健康評估不穩。",
            "資料僅三個街區，跨城泛化風險大，季節變異不足影響評估。",
            "評估分層報：分割 IoU、健康分類、覆蓋率誤差與端到端。",
            "先交代資料來源、規模、標記方式與授權條款。",
            "資料小節需補充：街景影像授權、標註來源與品質，目前授權未確認。",
            "但搜尋剛查到的幾個資料集尚未查證授權條款，計畫書中需要寫明。",
            "notes 未寫演算法與比較基準，計畫書中尚未包含此策略。",
            "這一點不需要查，資料裡寫得很清楚。",
            "不要查了，先照資料寫。",
        ];
        for l in has {
            assert!(!says_it_lacks(l), "{l}");
        }
        // the one line of the runs that states the lack in other words (「目前沒有專門標行道樹的公開街景資料集」) had the marker
        // with it, which is the path that was always there
        assert_eq!(split_lookup("目前沒有專門標行道樹的公開街景資料集。\n〔要查：專門標行道樹的公開街景資料集名稱與大小〕").question.as_deref(), Some("專門標行道樹的公開街景資料集名稱與大小"));
    }

    #[test]
    fn a_hand_that_says_the_material_has_no_answer_is_a_lookup() {
        let fact = "台北市公開的行道樹清冊大概有幾棵樹？";
        // the author's sentence is the question, with or without the prefix
        for line in ["資料裡沒有。", "資料裡沒有台北市公開行道樹清冊的總樹數，請搜尋人員查。", "資料裡沒有答案，請搜尋人員查。", "要查"] {
            assert_eq!(lookup_of_hand(line, fact).as_deref(), Some(fact), "{line}");
        }
        // a question after 「要查：」 wins when it is one
        assert_eq!(lookup_of_hand("要查：台北市行道樹清冊的總樹數", fact).as_deref(), Some("台北市行道樹清冊的總樹數"));
        // and when it is trivial the sentence is used
        assert_eq!(lookup_of_hand("要查：", fact).as_deref(), Some(fact));
        assert_eq!(lookup_of_hand("要查：樹", fact).as_deref(), Some(fact));
        // a line that says it lacks the answer and gives one of its own (more than 25 characters besides) is a hand
        let both = "資料裡沒有清冊的總樹數，但專案的標記資料約兩千張，來自三個街區，健康判讀準確率約八成";
        assert!(says_it_lacks(both) && lacks_rest(both) > LACK_ANSWER_CHARS);
        assert_eq!(lookup_of_hand(both, fact), None);
        // an ordinary hand
        assert_eq!(lookup_of_hand("第三年聚焦跨城市推廣與部署效能驗證。", fact), None);
        assert_eq!(lookup_of_hand("略過", fact), None);
        // the phrase is cut out of what is counted
        assert_eq!(lacks_rest("資料裡沒有。"), 0);
        assert!(lacks_rest("資料裡沒有台北市公開行道樹清冊的總樹數，請搜尋人員查。") <= LACK_ANSWER_CHARS);
    }

    #[test]
    fn a_lacking_phrase_on_a_statement_starts_nothing() {
        // not a question: nothing is looked up for a line of this kind (the marker path stays as it was)
        for s in ["我想把評估分開看。", "好，先到這裡。", "第二年做健康判讀。"] {
            assert_eq!(lookup_of_hand("資料裡沒有，請搜尋人員查。", s), None, "{s}");
        }
        assert_eq!(lookup_of_hand("資料裡沒有。", ""), None);
        // the prefix path is as it was for a statement: the seat's own words
        assert_eq!(lookup_of_hand("要查：台北市行道樹清冊的總樹數", "我想把評估分開看。").as_deref(), Some("台北市行道樹清冊的總樹數"));
        assert_eq!(lookup_of_hand("要查：", "我想把評估分開看。").as_deref(), Some(""));
        assert!(asks("台北市公開的行道樹清冊大概有幾棵樹？") && asks("那第三年呢？") && asks("評估要分開嗎") && !asks("我想把評估分開看。"));
    }

    #[test]
    fn a_terse_sentence_is_answered_with_its_reading_never_only_a_question() {
        let m = sample::meeting();
        let seat = m.seat("expert-1").unwrap();
        let log = vec![author(1, "評估那一節要放哪幾個指標？"), seat_said(2, "expert-1", "放分割 IoU、健康分類準確率。"), author(3, "那第三年呢？")];
        let ask = speech_ask(&m, seat, &log, None);
        assert!(is_terse("那第三年呢？"));
        // the reading first, then the answer, a few sentences; the permission to ask back is gone
        assert!(ask.contains("如果你是問＿＿，") && ask.contains("然後直接回答，一到三句") && ask.contains("不要把問題丟回給作者"), "{ask}");
        assert!(!ask.contains(VIEWS_NOT_QUESTIONS) && !ask.contains("還是＿＿？") && !ask.contains("共兩到五句話"), "{ask}");
        // a sentence that is not terse keeps the general rule
        let plain = speech_ask(&m, seat, &[author(1, "樹蔭到底降幾度？")], None);
        assert!(plain.contains(VIEWS_NOT_QUESTIONS) && !plain.contains(TERSE_ASK), "{plain}");
    }

    #[test]
    fn a_speech_that_only_asks_back_is_asked_once_more() {
        // what a speech that only asks is (the real one: two readings that are the same thing)
        assert!(only_asks("你是問第三年要怎麼規劃，還是問第三年要聚焦什麼？"));
        assert!(only_asks("你是問甲，還是乙?"));
        assert!(!only_asks("如果你是問第三年的規劃，第三年聚焦跨城市推廣。你是問別的嗎？"));
        assert!(!only_asks("第三年聚焦跨城市推廣。"));
        assert!(!only_asks("你是問甲，還是乙？前者是時間軸上的剩餘部分，後者是內容上的重點分配。"));
        // the second ask carries the line, once, as an instruction (and the seat's own hand line stays)
        let m = sample::meeting();
        let seat = m.seat("expert-1").unwrap();
        let log = vec![author(1, "評估那一節要放哪幾個指標？"), seat_said(2, "expert-1", "放分割 IoU。"), author(3, "那第三年呢？")];
        let line = with_no_ask_back(Some("第三年聚焦跨城市推廣"));
        let again = speech_ask(&m, seat, &log, Some(&line));
        assert_eq!(again.matches(NO_ASK_BACK).count(), 1, "{again}");
        assert!(again.contains("你剛才舉手想補充：第三年聚焦跨城市推廣（") && !again.contains(&format!("你剛才舉手想補充：第三年聚焦跨城市推廣\n{NO_ASK_BACK}")), "{again}");
        let only = speech_ask(&m, seat, &log, Some(&with_no_ask_back(None)));
        assert_eq!(only.matches(NO_ASK_BACK).count(), 1, "{only}");
        assert!(!only.contains("你剛才舉手想補充"), "{only}");
        // the first ask has none
        assert!(!speech_ask(&m, seat, &log, None).contains(NO_ASK_BACK));
    }
}
