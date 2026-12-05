//! Package D1: a seat that talks (`lc-hand`, `lc-speak`): one line or a pass, and a speech of 3 to 10
//! sentences streamed piece by piece. The request is `llm::Ask::of(&lc_core::prompt::context(..))`,
//! so what a seat has read stays the beginning of what it reads next.
//!
//! Frozen: the name [`ModelSpeaker`], [`ModelSpeaker::new`], and `impl lc_core::Speaker for ModelSpeaker`.
//!
//! Nothing is kept between calls. The request text is made in `lc_core::prompt` and only there; this
//! file adds nothing to it and reorders nothing in it. What a seat says is cleaned on its way to the
//! page: [`hand_line`] for the one line, [`Filter`] for the speech.

use crate::llm::{Ask, Models, task};
use async_trait::async_trait;
use lc_core::prompt::{context, hand_ask, speak_ask};
use lc_core::{Error, OnPiece, Result, SENTENCES_MAX, Situation, Speaker};
use std::sync::{Arc, Mutex};

/// A raised hand is one short line: at most this many characters.
const HAND_CHARS: usize = 30;

/// What the author sees when a seat said nothing at all.
const SAID_NOTHING: &str = "這一席沒有回答，請再點一次它的座位";

pub struct ModelSpeaker {
    models: Arc<Models>,
}

impl ModelSpeaker {
    pub fn new(models: Arc<Models>) -> ModelSpeaker {
        ModelSpeaker { models }
    }
}

#[async_trait]
impl Speaker for ModelSpeaker {
    async fn hand(&self, s: &Situation) -> Result<Option<String>> {
        let ask = Ask::of(&context(&s.seat, &s.meeting, &s.items, hand_ask()));
        let answer = self.models.text(task::HAND, &ask).await?;
        Ok(hand_line(&answer))
    }

    async fn speak(&self, s: &Situation, on: OnPiece<'_>) -> Result<String> {
        let ask = Ask::of(&context(&s.seat, &s.meeting, &s.items, speak_ask(s.line.as_deref())));
        let filter = Mutex::new(Filter::new());
        let relay = |piece: &str| {
            let out = lock(&filter).push(piece);
            if !out.is_empty() {
                on(&out);
            }
        };
        let whole = self.models.stream(task::SPEAK, &ask, &relay).await?;
        // what is left in the filter: an engine that gave no piece at all hands over its text now; what
        // was held back at a line start (it may have been a list marker) is let go
        let (tail, text) = {
            let mut f = lock(&filter);
            let mut tail = if !f.fed && !whole.is_empty() { f.push(&whole) } else { String::new() };
            tail.push_str(&f.finish());
            (tail, f.out.trim().to_string())
        };
        if !tail.is_empty() {
            on(&tail);
        }
        if text.is_empty() {
            return Err(Error::Unavailable(SAID_NOTHING.into()));
        }
        Ok(text)
    }
}

fn lock(f: &Mutex<Filter>) -> std::sync::MutexGuard<'_, Filter> {
    f.lock().unwrap_or_else(|e| e.into_inner())
}

// ── the one line of a raised hand ──────────────────────

/// The line of a raised hand from the model's answer, or `None` = the seat passes.
fn hand_line(answer: &str) -> Option<String> {
    let line = answer.lines().map(clean_line).find(|l| !l.is_empty())?;
    if is_pass(&line) {
        return None;
    }
    Some(line.chars().take(HAND_CHARS).collect::<String>().trim_end().to_string())
}

/// One line of an answer without a list marker and without quotes or brackets around all of it.
fn clean_line(raw: &str) -> String {
    let mut s = strip_marker(raw.trim()).trim();
    loop {
        let inner = unwrap_once(s).trim();
        if inner == s {
            return s.to_string();
        }
        s = inner;
    }
}

/// `- `, `1. `, `一、` and the like at the start of a line, taken off.
fn strip_marker(s: &str) -> &str {
    let chars: Vec<char> = s.chars().collect();
    for n in 1..=chars.len().min(6) {
        match marker(&chars[..n]) {
            Marker::Complete => return &s[s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)..],
            Marker::Maybe => {}
            Marker::No => break,
        }
    }
    s
}

const PAIRS: [(char, char); 13] =
    [('「', '」'), ('『', '』'), ('“', '”'), ('"', '"'), ('‘', '’'), ('\'', '\''), ('(', ')'), ('（', '）'), ('[', ']'), ('【', '】'), ('《', '》'), ('〈', '〉'), ('〔', '〕')];

/// The text inside a pair of quotes or brackets that wrap the whole of `s` (a full stop after the
/// closing mark goes too); `s` itself when nothing wraps it, or when the pair only looks like a wrap
/// (`「甲」和「乙」`).
fn unwrap_once(s: &str) -> &str {
    let core = s.trim_end_matches(['。', '.']);
    let (Some(first), Some(last)) = (core.chars().next(), core.chars().next_back()) else { return s };
    if core.chars().count() < 2 || !PAIRS.contains(&(first, last)) {
        return s;
    }
    let inner = &core[first.len_utf8()..core.len() - last.len_utf8()];
    if inner.contains(first) || inner.contains(last) {
        return s;
    }
    inner
}

/// A line that says only 略過 or `pass`, with whatever punctuation, quotes or spaces around it.
fn is_pass(line: &str) -> bool {
    let core = line.trim_matches(|c: char| !c.is_alphanumeric());
    core == "略過" || core.eq_ignore_ascii_case("pass")
}

// ── list markers ───────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marker {
    /// These characters cannot be the start of a list marker.
    No,
    /// They could be, with more characters.
    Maybe,
    /// They are one, all of them.
    Complete,
}

const NUMERALS: [char; 10] = ['一', '二', '三', '四', '五', '六', '七', '八', '九', '十'];

/// Whether `cand` (the first characters of a line) is a list marker: `- `, `* `, `• `, `1. `, `1、`,
/// `1)`, `一、`. `3.5` and `-3` are not.
fn marker(cand: &[char]) -> Marker {
    let Some(&first) = cand.first() else { return Marker::Maybe };
    match first {
        '-' | '*' | '•' | '·' | '・' => match cand.get(1) {
            None => Marker::Maybe,
            Some(' ' | '\u{3000}') if cand.len() == 2 => Marker::Complete,
            _ => Marker::No,
        },
        '0'..='9' => {
            let digits = cand.iter().take_while(|c| c.is_ascii_digit()).count();
            if digits > 2 {
                return Marker::No;
            }
            match cand.get(digits) {
                None => Marker::Maybe,
                Some('、' | ')' | '）') if cand.len() == digits + 1 => Marker::Complete,
                Some('.') => match cand.get(digits + 1) {
                    None => Marker::Maybe,
                    Some(c) if c.is_whitespace() && cand.len() == digits + 2 => Marker::Complete,
                    _ => Marker::No,
                },
                _ => Marker::No,
            }
        }
        c if NUMERALS.contains(&c) => {
            let n = cand.iter().take_while(|c| NUMERALS.contains(c)).count();
            if n > 3 {
                return Marker::No;
            }
            match cand.get(n) {
                None => Marker::Maybe,
                Some('、') if cand.len() == n + 1 => Marker::Complete,
                _ => Marker::No,
            }
        }
        _ => Marker::No,
    }
}

// ── the speech on its way to the page ──────────────────

/// Chinese, Japanese and Korean text and its punctuation (and the full-width forms).
fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

fn is_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// A mark that stays with the sentence it follows (as in `lc_core::text::sentences`).
fn is_closer(c: char) -> bool {
    matches!(c, '」' | '』' | '）' | ')' | '”' | '"' | '’')
}

/// What stands between the model and the page while a speech is written. It is fed the pieces as they
/// come and gives back what may be shown, so that the text shown is the speech itself:
///
/// - a line break inside the speech is nothing between CJK text and one space between Latin words;
/// - a list marker at the start of a line is dropped (what could still become one is held back until it
///   is known, at most four characters);
/// - after the 10th sentence end (as `lc_core::text::sentences` counts them) nothing more goes on;
/// - white space is held until the next character, so what is shown never begins or ends with a space.
///
/// It works character by character, so how the model cuts its pieces does not change the result.
struct Filter {
    /// Everything given out so far: exactly the pieces handed to the page, joined.
    out: String,
    /// Some piece has come (an engine that does not stream gives none until the end).
    fed: bool,
    last: Option<char>,
    /// White space waiting for the next character, and whether it holds a line break.
    ws: String,
    ws_break: bool,
    /// At the start of a line, where a list marker may stand; `head` is what might become one.
    line_start: bool,
    head: Vec<char>,
    /// Sentences that ended so far; the last mark was one that may take a closing quote.
    ended: usize,
    closers_ok: bool,
    /// The last character shown was `.`: it ends a sentence only if what follows is a space.
    dot_pending: bool,
    stopped: bool,
}

impl Filter {
    fn new() -> Filter {
        Filter { out: String::new(), fed: false, last: None, ws: String::new(), ws_break: false, line_start: true, head: Vec::new(), ended: 0, closers_ok: false, dot_pending: false, stopped: false }
    }

    /// The next piece from the model; what may go to the page now (maybe nothing).
    fn push(&mut self, piece: &str) -> String {
        if !piece.is_empty() {
            self.fed = true;
        }
        let from = self.out.len();
        for c in piece.chars() {
            self.feed(c);
        }
        self.out[from..].to_string()
    }

    /// The model is done: what was held back as a possible list marker is text after all; waiting
    /// white space is dropped.
    fn finish(&mut self) -> String {
        let from = self.out.len();
        self.flush_head();
        self.ws.clear();
        self.ws_break = false;
        self.out[from..].to_string()
    }

    fn feed(&mut self, c: char) {
        if self.stopped {
            return;
        }
        if c.is_whitespace() {
            if !self.head.is_empty() {
                let mut cand = self.head.clone();
                cand.push(c);
                if marker(&cand) == Marker::Complete {
                    // the white space that ends a marker is part of it, unless it is a line break
                    self.head.clear();
                    self.line_start = false;
                    if !is_break(c) {
                        return;
                    }
                } else {
                    self.flush_head();
                }
            }
            if is_break(c) {
                self.ws_break = true;
                self.line_start = true;
            }
            self.ws.push(c);
        } else if self.line_start {
            let mut cand = self.head.clone();
            cand.push(c);
            match marker(&cand) {
                Marker::Maybe => self.head = cand,
                Marker::Complete => {
                    self.head.clear();
                    self.line_start = false;
                }
                Marker::No => {
                    self.flush_head();
                    self.accept(c);
                }
            }
        } else {
            self.accept(c);
        }
    }

    /// What was held at a line start is text.
    fn flush_head(&mut self) {
        self.line_start = false;
        for c in std::mem::take(&mut self.head) {
            self.accept(c);
        }
    }

    /// What goes between the last character shown and `next`: the white space that waited, a line
    /// break becoming nothing between CJK text and a space between Latin words.
    fn separator(&mut self, next: char) -> String {
        let ws = std::mem::take(&mut self.ws);
        let broke = std::mem::take(&mut self.ws_break);
        match self.last {
            Some(prev) if !ws.is_empty() => match (broke, is_cjk(prev) || is_cjk(next)) {
                (false, _) => ws,
                (true, true) => String::new(),
                (true, false) => " ".into(),
            },
            _ => String::new(),
        }
    }

    /// One character of the speech itself: shown, or the point where the speech ends.
    fn accept(&mut self, c: char) {
        if self.stopped {
            return;
        }
        let sep = self.separator(c);
        if self.dot_pending {
            self.dot_pending = false;
            if !sep.is_empty() {
                self.ended += 1;
                if self.ended >= SENTENCES_MAX {
                    self.stopped = true;
                    return;
                }
            }
        } else if self.ended >= SENTENCES_MAX && !(sep.is_empty() && self.closers_ok && is_closer(c)) {
            self.stopped = true;
            return;
        }
        self.out.push_str(&sep);
        self.out.push(c);
        self.last = Some(c);
        match c {
            '。' | '！' | '？' | '!' | '?' => {
                self.ended += 1;
                self.closers_ok = true;
            }
            '.' => {
                self.dot_pending = true;
                self.closers_ok = false;
            }
            _ => self.closers_ok = self.closers_ok && is_closer(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lc_core::fake::{MemStore, sample_items};
    use lc_core::prompt::StreamItem;
    use lc_core::{BufferSource, Store, UtteranceKind, sample};
    use lore_llm::{Capabilities, LlmError, LlmProvider, LlmRequest, LlmResponse, StreamEvent};

    const LINE: &str = "樹冠密度比樹種重要";

    /// The sample meeting at real size, and the situation of one expert in it.
    fn situation(store: &MemStore, line: Option<&str>) -> Situation {
        let m = sample::meeting();
        let seat = m.seat("expert-1").unwrap().clone();
        Situation { meeting: m, items: sample_items(store, "expert-1"), scene: Default::default(), seat, line: line.map(str::to_string) }
    }

    fn models_with(hand: &[&str], speak: &[&str]) -> Arc<Models> {
        Arc::new(Models::scripted(&[(task::HAND, hand), (task::SPEAK, speak)]))
    }

    /// A model that streams exactly these pieces, then ends (or fails).
    struct Pieces {
        pieces: Vec<String>,
        fail_at_end: bool,
        silent: bool,
    }

    impl Pieces {
        fn of(pieces: Vec<String>) -> Pieces {
            Pieces { pieces, fail_at_end: false, silent: false }
        }
    }

    #[async_trait]
    impl LlmProvider for Pieces {
        fn id(&self) -> String {
            "pieces".into()
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities { json: false, vision: false, web: false, streaming: true, context: 32_000, needs_network: false }
        }
        async fn send(&self, _req: &LlmRequest) -> std::result::Result<LlmResponse, LlmError> {
            Ok(LlmResponse { text: self.pieces.concat(), provider: self.id(), sources: vec![], usage: None })
        }
        async fn stream(&self, req: &LlmRequest, on: lore_llm::OnEvent<'_>) -> std::result::Result<LlmResponse, LlmError> {
            if !self.silent {
                for p in &self.pieces {
                    on(StreamEvent::Text { text: p.clone() });
                }
            }
            if self.fail_at_end {
                return Err(LlmError::NotConfigured("連線中斷".into()));
            }
            self.send(req).await
        }
    }

    /// `text` cut into pieces of `n` characters.
    fn cut(text: &str, n: usize) -> Vec<String> {
        text.chars().collect::<Vec<_>>().chunks(n).map(|c| c.iter().collect()).collect()
    }

    /// A speech through a model that streams `pieces`: what the page was given piece by piece, and what came back.
    async fn say(provider: Pieces) -> (Vec<String>, Result<String>) {
        let models = Arc::new(Models::with_providers(vec![(task::SPEAK, Arc::new(provider) as Arc<dyn LlmProvider>)]));
        let speaker = ModelSpeaker::new(models);
        let given = Mutex::new(Vec::new());
        let r = speaker.speak(&situation(&MemStore::with_sample(6, 1_500), None), &|p| given.lock().unwrap().push(p.to_string())).await;
        let given = given.into_inner().unwrap();
        (given, r)
    }

    async fn say_pieces(pieces: Vec<String>) -> (Vec<String>, Result<String>) {
        say(Pieces::of(pieces)).await
    }

    // ── step 1: the hand ───────────────────────────────

    #[tokio::test]
    async fn a_pass_is_none_and_a_line_is_one_short_line() {
        let store = MemStore::with_sample(6, 1_500);
        let s = situation(&store, None);
        let cases: [(&str, Option<&str>); 23] = [
            ("略過", None),
            ("「略過」", None),
            ("略過。", None),
            ("（略過）", None),
            ("- 略過", None),
            ("pass", None),
            ("Pass.", None),
            ("\"PASS\"", None),
            ("", None),
            (" \n \n", None),
            (LINE, Some(LINE)),
            ("「樹冠密度比樹種重要」", Some(LINE)),
            ("「樹冠密度比樹種重要」。", Some(LINE)),
            ("「樹冠密度比樹種重要。」", Some("樹冠密度比樹種重要。")),
            ("\"樹冠密度比樹種重要\"", Some(LINE)),
            ("- 樹冠密度比樹種重要", Some(LINE)),
            ("1. 樹冠密度比樹種重要\n其他的我不說了", Some(LINE)),
            ("\n\n  一、樹冠密度比樹種重要  \n略過", Some(LINE)),
            ("「樹冠」比「樹種」重要", Some("「樹冠」比「樹種」重要")),
            ("3.5 倍的差距要說明", Some("3.5 倍的差距要說明")),
            ("略過這一段的原因要說明", Some("略過這一段的原因要說明")),
            ("-3 度的差距要說明", Some("-3 度的差距要說明")),
            ("passing shade matters", Some("passing shade matters")),
        ];
        for (answer, want) in cases {
            let speaker = ModelSpeaker::new(models_with(&[answer], &[]));
            assert_eq!(speaker.hand(&s).await.unwrap().as_deref(), want, "answer {answer:?}");
        }
    }

    #[tokio::test]
    async fn a_long_line_is_cut_to_thirty_characters() {
        let store = MemStore::with_sample(6, 1_500);
        let s = situation(&store, None);
        let long = "樹冠密度比樹種重要，而且窄街比寬街更明顯，這一點論文裡還沒有寫清楚。";
        assert!(long.chars().count() > 30);
        let at = |answer: &str| {
            let speaker = ModelSpeaker::new(models_with(&[answer], &[]));
            let s = s.clone();
            async move { speaker.hand(&s).await.unwrap().unwrap() }
        };
        let cut30 = at(long).await;
        assert_eq!(cut30.chars().count(), 30);
        assert!(long.starts_with(&cut30));
        let quoted = at(&format!("「{long}」")).await;
        assert_eq!(quoted, cut30, "quotes come off before the cut");
        // exactly 30 stays whole, 31 loses one; Latin and mixed text count characters too
        let thirty: String = long.chars().take(30).collect();
        assert_eq!(at(&thirty).await, thirty);
        assert_eq!(at(&format!("{thirty}字")).await, thirty);
        assert_eq!(at(&"a".repeat(45)).await, "a".repeat(30));
        let mixed = "canopy 樹冠 density 密度 matters more than species";
        let got = at(mixed).await;
        assert_eq!((got.chars().count(), mixed.starts_with(&got)), (30, true));
    }

    #[tokio::test]
    async fn a_model_that_cannot_run_is_unavailable() {
        let store = MemStore::with_sample(6, 1_500);
        let s = situation(&store, None);
        let speaker = ModelSpeaker::new(Arc::new(Models::scripted(&[])));
        assert!(matches!(speaker.hand(&s).await, Err(Error::Unavailable(_))));
        let pieces = Mutex::new(Vec::<String>::new());
        let r = speaker.speak(&s, &|p| pieces.lock().unwrap().push(p.to_string())).await;
        assert!(matches!(r, Err(Error::Unavailable(_))) && pieces.lock().unwrap().is_empty());
    }

    // ── step 2: the requests ───────────────────────────

    #[tokio::test]
    async fn the_request_of_one_turn_is_the_beginning_of_the_next() {
        let store = MemStore::with_sample(40, 8_000);
        let id = sample::meeting().id;
        let models = models_with(&["略過"], &["第一句。第二句。第三句。"]);
        let speaker = ModelSpeaker::new(models.clone());
        let first = situation(&store, Some(LINE));
        assert!(first.items.len() > 40, "real size: buffer parts and utterances");
        speaker.hand(&first).await.unwrap();
        speaker.speak(&first, &|_| {}).await.unwrap();
        // the meeting goes on: two more utterances, then one more buffer part at the end
        store.append_utterance(&id, lc_core::Utterance::new("expert-2", UtteranceKind::Say, "補充一點，樹種也要看。")).unwrap();
        store.append_utterance(&id, lc_core::Utterance::new("author", UtteranceKind::Say, "請再說明樹冠密度。")).unwrap();
        store.append_part(&id, "expert-1", sample::part(BufferSource::Search, "查到的一段資料。")).unwrap();
        let second = situation(&store, Some(LINE));
        assert_eq!(second.items.len(), first.items.len() + 3);
        assert!(matches!(second.items.last(), Some(StreamItem::Part(_))));
        speaker.hand(&second).await.unwrap();
        speaker.speak(&second, &|_| {}).await.unwrap();

        let sent = models.sent();
        let tasks: Vec<&str> = sent.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(tasks, [task::HAND, task::SPEAK, task::HAND, task::SPEAK]);
        let (hand1, speak1, hand2, speak2) = (&sent[0].1, &sent[1].1, &sent[2].1, &sent[3].1);
        for (a, b, ask_a) in [(hand1, hand2, hand_ask()), (speak1, speak2, speak_ask(Some(LINE)))] {
            assert_eq!(a.system, b.system, "what a seat is told once does not move");
            let read = a.user.strip_suffix(&ask_a).expect("a request ends with its ask");
            assert!(read.chars().count() > 5_000, "{}", read.chars().count());
            assert!(b.user.starts_with(read), "what was read stays the beginning of what is read");
            assert!(b.user.len() > a.user.len());
            assert!(b.user.ends_with(&ask_a));
        }
    }

    #[tokio::test]
    async fn hand_and_speech_differ_only_in_their_last_lines() {
        let store = MemStore::with_sample(40, 4_000);
        let models = models_with(&[LINE], &["第一句。第二句。第三句。"]);
        let speaker = ModelSpeaker::new(models.clone());
        let s = situation(&store, Some(LINE));
        assert_eq!(speaker.hand(&s).await.unwrap().as_deref(), Some(LINE));
        speaker.speak(&s, &|_| {}).await.unwrap();
        let sent = models.sent();
        let (hand, speak) = (&sent[0].1, &sent[1].1);
        assert_eq!((sent[0].0.as_str(), sent[1].0.as_str()), (task::HAND, task::SPEAK));
        assert_eq!(hand.system, speak.system);
        assert_eq!((hand.temperature, hand.schema.is_none(), speak.schema.is_none()), (speak.temperature, true, true));
        let (a, b) = (hand.user.strip_suffix(&hand_ask()).unwrap(), speak.user.strip_suffix(&speak_ask(Some(LINE))).unwrap());
        assert_eq!(a, b, "the stream is the same, only the ask differs");
        assert!(hand_ask().lines().count() <= 2 && speak_ask(Some(LINE)).lines().count() <= 3 && speak_ask(Some(LINE)).contains(LINE));
        // a speech without a line asks without it
        speaker.speak(&situation(&store, None), &|_| {}).await.unwrap();
        assert!(models.sent()[2].1.user.ends_with(&speak_ask(None)));
    }

    // ── step 3: the speech ─────────────────────────────

    #[tokio::test]
    async fn what_is_returned_is_what_was_streamed() {
        let speech = sample::text("a-speech", 5);
        assert_eq!(sentences_of(&speech), 5);
        let (given, r) = say_pieces(cut(&speech, 7)).await;
        let whole = r.unwrap();
        assert_eq!(whole, speech);
        assert_eq!(given.concat(), whole, "exactly the pieces given to the page, joined");
        assert!(given.len() > 3, "it streams, it is not handed over in one piece: {}", given.len());
        // white space at the ends goes, and the pieces carry none of it either
        let (given, r) = say_pieces(vec!["\n ".into(), "第一句。".into(), "第二句。".into(), "第三句。 \n".into(), " ".into()]).await;
        assert_eq!(r.unwrap(), "第一句。第二句。第三句。");
        assert_eq!(given.concat(), "第一句。第二句。第三句。");
        // fewer than three sentences is accepted as it is
        let (given, r) = say_pieces(vec!["先講這一句。".into()]).await;
        assert_eq!((r.unwrap().as_str(), given.concat().as_str()), ("先講這一句。", "先講這一句。"));
        // no full stop at the end is accepted too
        assert_eq!(say_pieces(cut("這一句沒有句號", 2)).await.1.unwrap(), "這一句沒有句號");
    }

    fn sentences_of(text: &str) -> usize {
        lc_core::text::sentences(text).len()
    }

    #[tokio::test]
    async fn a_speech_stops_after_ten_sentences() {
        let long = sample::text("a-long-speech", 14);
        assert_eq!(sentences_of(&long), 14);
        let ten = lc_core::text::sentences(&long)[..10].concat();
        for n in [1, 3, 5, 1_000] {
            let (given, r) = say_pieces(cut(&long, n)).await;
            let whole = r.unwrap();
            assert_eq!(whole, ten, "pieces of {n}");
            assert_eq!(sentences_of(&whole), SENTENCES_MAX);
            assert_eq!(given.concat(), whole);
        }
        // the 10th sentence keeps its closing quote; the 11th does not start
        let s = format!("{}他說「好。」還有話。", sample::text("q", 9));
        let (_, r) = say_pieces(cut(&s, 2)).await;
        assert!(r.unwrap().ends_with("他說「好。」"));
        // Latin: a full stop ends a sentence only before a space; 3.5 stays whole
        let latin = "Trees cool streets by 3.5 degrees. ".repeat(12);
        let (_, r) = say_pieces(cut(&latin, 4)).await;
        let whole = r.unwrap();
        assert_eq!((sentences_of(&whole), whole.matches("3.5").count()), (10, 10));
        assert!(whole.ends_with("degrees."));
        // a line break after a full stop is a space, so that counts too
        let broken = "One.\n".repeat(12);
        assert_eq!(sentences_of(&say_pieces(cut(&broken, 3)).await.1.unwrap()), 10);
        // 10 sentences and not a word more, even in one piece
        let (given, r) = say_pieces(vec![long.clone()]).await;
        assert_eq!((r.unwrap(), given.len()), (ten, 1));
    }

    #[tokio::test]
    async fn list_markers_and_line_breaks_do_not_reach_the_page() {
        let cases: [(&str, &str); 10] = [
            ("- 第一點很重要。\n- 第二點也是。\n* 第三點。\n1. 第四點。\n一、第五點。\n2、第六點。", "第一點很重要。第二點也是。第三點。第四點。第五點。第六點。"),
            ("第一句。\n\n第二句，\n接著講。\n\n\n第三句。", "第一句。第二句，接著講。第三句。"),
            ("The canopy matters.\nSo does\nthe wind.\n\n  And the soil.", "The canopy matters. So does the wind. And the soil."),
            ("樹冠 canopy\n密度 matters。\n\nSo 樹蔭\nstays。", "樹冠 canopy密度 matters。So 樹蔭stays。"),
            ("3.5 度的差距。\n10. 第二點。\n-3 度也算。", "3.5 度的差距。第二點。-3 度也算。"),
            ("一般來說，樹冠有用。\n十分重要。\n二、真的。", "一般來說，樹冠有用。十分重要。真的。"),
            ("高度 - 溫度 * 面積。\n1.5 倍。", "高度 - 溫度 * 面積。1.5 倍。"),
            ("\r\n第一句。\r\n第二句。\r\n", "第一句。第二句。"),
            ("- \n第一句。", "第一句。"),
            ("第零句。\n1.\n2. 第二句。", "第零句。第二句。"),
        ];
        for (raw, want) in cases {
            for n in [1, 2, 3, 1_000] {
                let (given, r) = say_pieces(cut(raw, n)).await;
                let whole = r.unwrap_or_else(|e| panic!("{raw:?} in pieces of {n}: {e}"));
                assert_eq!(whole, want, "{raw:?} in pieces of {n}");
                assert_eq!(given.concat(), whole);
                assert!(given.iter().all(|p| !p.is_empty() && !p.contains('\n') && !p.contains('\r')), "{given:?}");
            }
        }
        // a marker cut between two pieces is held until it is known
        let (given, r) = say_pieces(vec!["-".into(), " 第一點。\n".into(), "-".into(), " 第二點。\n".into(), "1".into(), ".".into(), "5 倍。".into()]).await;
        assert_eq!(r.unwrap(), "第一點。第二點。1.5 倍。");
        assert_eq!(given.concat(), "第一點。第二點。1.5 倍。");
        // a possible marker at the very end is text
        assert_eq!(say_pieces(vec!["第一句。\n".into(), "一".into()]).await.1.unwrap(), "第一句。一");
    }

    #[tokio::test]
    async fn an_empty_answer_says_what_to_do() {
        for pieces in [vec![], vec!["".to_string()], vec!["  \n ".to_string()], vec!["- ".to_string()], vec!["\n".to_string(), "1. ".to_string()]] {
            let (given, r) = say_pieces(pieces.clone()).await;
            let Err(Error::Unavailable(msg)) = r else { panic!("{pieces:?}") };
            assert!(msg.contains("再點一次") && msg.contains("座位") && !msg.contains('\n'), "{msg}");
            assert!(given.is_empty(), "{given:?}");
        }
    }

    #[tokio::test]
    async fn a_model_that_fails_midway_gives_the_error_and_one_that_does_not_stream_is_still_heard() {
        let mut p = Pieces::of(vec!["第一句。".into(), "第二".into()]);
        p.fail_at_end = true;
        let (given, r) = say(p).await;
        assert!(matches!(r, Err(Error::Unavailable(_))), "what the page already has stays there, the error is the answer");
        assert_eq!(given.concat(), "第一句。第二");
        // an engine that gives its text only at the end: the filter is applied to it, the page gets it as one piece
        let mut p = Pieces::of(vec!["- 第一句。\n第二句。\n".into()]);
        p.silent = true;
        let (given, r) = say(p).await;
        assert_eq!((r.unwrap().as_str(), given), ("第一句。第二句。", vec!["第一句。第二句。".to_string()]));
    }

    #[test]
    fn the_filter_gives_the_same_text_however_the_pieces_are_cut() {
        let raw = "- 第一點。\n\n* Second point.\nstill the second.\n3.5 度。\n一、第四點，\n接著。「好。」\n";
        let whole = {
            let mut f = Filter::new();
            let mut s = f.push(raw);
            s.push_str(&f.finish());
            s
        };
        assert_eq!(whole, "第一點。Second point. still the second. 3.5 度。第四點，接著。「好。」");
        for n in 1..8 {
            let mut f = Filter::new();
            let mut s = String::new();
            for piece in cut(raw, n) {
                s.push_str(&f.push(&piece));
            }
            s.push_str(&f.finish());
            assert_eq!((s.as_str(), f.out.as_str()), (whole.as_str(), whole.as_str()), "pieces of {n}");
        }
    }
}
