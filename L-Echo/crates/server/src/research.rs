//! What L-Echo knows about the author's research, for the offers in the chat ([`crate::open`]) and the
//! sentence it adds to a turn. It reads lore-chron's files; it opens nothing and changes nothing.
//!
//! **He may only want to talk.** An idea (「我有一個新的點子，想做…」), a worry or a question is a chat turn:
//! no offer. An offer is made when he asks for something to be done (a stage's verb before one of its
//! things in `open.toml`, 「下一步」, 「繼續研究」), as one question and a button; the app opens only when
//! he presses it or says yes. One he let pass is not made again in this conversation unless he names the
//! app or says 開.
//!
//! `open.toml` gains `[stage.<id>]` tables (`verbs`, `things`, as `[app.*]`), the words of
//! [`lore_chron::research::Stage`], `next = […]` (下一步, 繼續研究, …) and the app `crs`. The author's own
//! `private/LoreEcho/open.toml` adds words to them like to the others.
//!
//! The `open` event gains two fields, left out when empty: `doing` (`Stage::doing`) and `research` (the
//! id). `ask` = 「要開 L-Reader 找《街樹降溫》的文獻嗎？」 (`Stage::doing_for`), or without a research
//! 「要開 L-Reader 找文獻嗎？」. `url`:
//! - a research is meant: `lore_chron::research::url(app, pid)`;
//! - 排時程 and no research is meant, but the conversation is about an idea (研究, 點子, 題目, 論文題, idea,
//!   research in his own sentences): `lore-ch://research/new?about=<his sentences of this conversation,
//!   oldest first, the newest kept when over 400 characters, percent-encoded>`;
//! - else the app alone, as today.
//!
//! Which research is meant: the one whose name (or two words of it) is in the sentence, else in his last
//! six sentences, else the only one there is. Several and none named → `choices` (at most
//! [`crate::open::MAX_CHOICES`], one per research, each with its `url`) and `ask` 「要繼續哪一個研究？」.
//! 「下一步」 → the stage `View::next` of that research; all stages done → no offer, the chat answers.
//!
//! The chat body gains `asked: [string]`: `"<app>:<doing>"` of the offers he let pass.
//! A turn about a research tells the model where it stands: one line, name, question, next stage and its
//! date ([`line`]), when an offer about it is made, when it is named in the sentence, or when it is the only
//! one and the sentence says 研究 or research. An ordinary turn carries nothing of it.
//!
//! A sentence that means an app without any research works as before ([`crate::open`]'s own tests): the
//! stage words add `doing`, they take nothing away.

use axum::Router;
use lore_chron::research::{Card, Research, Stage, url};
use lore_chron::research_http::At;

use crate::Shared;
use crate::open::{Choice, Found, Hit, MAX_CHOICES, Offer, Table, clean, has, offer, places};

pub fn routes() -> Router<Shared> {
    Router::new()
}

/// Most characters of his words carried into a new research.
const ABOUT_CHARS: usize = 400;
/// Sentences before this one that may name the research.
const BACK: usize = 6;

// ── is he asking? ──────────────────────────────────────────────────────────

fn any(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}

/// The sentence in clauses, each with its own mark.
fn clauses(s: &str) -> impl Iterator<Item = &str> {
    s.split_inclusive(['，', '。', '！', '？', ',', '!', '?', '；', ';', '…', '\n']).filter(|c| !c.trim().is_empty())
}

/// 「幫我…」, 「麻煩…」: said outright.
fn outright(clause: &str) -> bool {
    let c = clause.replace("請問", "").replace("請教", "").replace("幫助", "").replace("好麻煩", "").replace("很麻煩", "");
    any(&c, &["幫", "請", "麻煩", "please", "help me", "can you", "could you"])
}

/// 「不要」, 「還沒」 before the verb at `at`.
fn negated(clause: &str, at: usize) -> bool {
    let mut before = clause[..at].replace("要不要", "");
    for w in ["別人", "別的", "特別", "分別", "區別", "個別", "性別", "類別", "級別"] {
        before = before.replace(w, "");
    }
    any(&before, &["不要", "不用", "不想", "先不", "別", "不必", "不需要", "還不", "暫時不", "沒有要", "沒要", "打算不", "不打算", "沒打算", "沒空", "don't", "dont ", "not ", "no need"])
        || before.trim_end().ends_with(['不', '沒'])
        || before.trim_end().ends_with("沒有")
        || any(clause, &["不用了", "不要了", "先不要", "先不用", "免了"])
}

/// 「找了」, 「昨天…」: it is told, not asked for.
fn past(clause: &str, verb: &str, at: usize) -> bool {
    let after = &clause[at + verb.len()..];
    // 「打開上次的簡報」 after the verb says which one, not when
    let then = any(&clause[..at], &["昨天", "昨晚", "前天", "上週", "上周", "上禮拜", "上星期", "上次", "上個月", "剛剛", "剛才", "已經", "yesterday", "already", "last week"]);
    after.starts_with(['了', '過']) || (then && (!outright(clause) || clause.trim_end_matches(['。', '，', '！', ',', '!']).ends_with('了')))
}

fn worried(s: &str) -> bool {
    any(s, &["好煩", "很煩", "好累", "很累", "好難", "很難", "好麻煩", "很麻煩", "難過", "痛苦", "緊張", "焦慮", "擔心", "怎麼辦", "不完", "失敗", "被", "壓力", "討厭", "懶得", "無聊", "迷惘", "迷茫", "猶豫", "頭痛"])
}

/// A question, a thought or a 「如果」.
fn wondering(s: &str) -> bool {
    any(s, &["嗎", "呢", "?", "？", "怎麼", "如何", "為什麼", "為何", "什麼", "多久", "哪", "是不是", "要不要", "有沒有", "該不該", "覺得", "點子", "想法", "如果", "要是", "假如", "也許", "或許", "how ", "what ", "why ", "should i", "do you"])
}

/// Does what comes before the verb make it a request: nothing but a filler, or 「我想」, 「來」 …
fn cued(before: &str) -> bool {
    let mut b = before.trim();
    const FILLERS: [&str; 14] = ["那麼", "那就", "接下來", "現在", "然後", "順便", "直接", "我們", "那", "就", "好", "嗯", "先", "再"];
    while let Some(rest) = FILLERS.iter().find_map(|f| b.strip_prefix(f)) {
        b = rest.trim_start_matches(['，', ',', ' ', '　']);
    }
    b.is_empty()
        || b.starts_with(['把', '替', '為'])
        || any(b, &["幫", "請", "麻煩", "我想", "我要", "想要", "我來", "來", "可以", "能不能", "能否", "繼續", "開始", "please", "help", "can you", "could you", "let's", "lets", "i want", "i'd like"])
}

/// Every word of `words` in `clause`, with where it is.
fn found<'a>(clause: &'a str, words: impl Iterator<Item = &'a String> + 'a) -> impl Iterator<Item = (&'a str, usize)> + 'a {
    words.flat_map(move |w| places(clause, w).into_iter().map(move |at| (w.as_str(), at)))
}

/// He speaks of doing something only to say he did or will not, or to complain: no offer at all.
pub fn refused(t: &Table, text: &str) -> bool {
    let s = clean(t, text);
    let verbs = || t.app.values().chain(t.stage.values()).flat_map(|w| &w.verbs).chain(&t.open).chain(&t.next);
    let mut any_verb = false;
    for c in clauses(&s) {
        let Some(first) = found(c, verbs()).map(|(_, at)| at).min() else { continue };
        any_verb = true;
        let told = negated(c, first) || found(c, verbs()).any(|(v, at)| past(c, v, at)) || (!outright(c) && worried(&s));
        if !told {
            return false;
        }
    }
    any_verb
}

/// What a sentence asks to be done.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Stage(Stage),
    /// 「下一步」.
    Next,
}

/// The step `text` asks for. `meant`: the app its words mean; a named one takes only its own step.
pub fn step(t: &Table, text: &str, meant: Option<&Hit>) -> Option<Step> {
    let s = clean(t, text);
    let named = meant.filter(|h| h.named);
    // (the end of the thing, its length): the last thing said is what he wants (「做實驗的簡報」)
    let mut best: Option<((usize, usize), Stage)> = None;
    let mut start = 0;
    for c in clauses(&s) {
        for stage in Stage::ALL {
            let Some(w) = t.stage.get(stage.id()) else { continue };
            if named.is_some_and(|h| h.app != stage.app()) {
                continue;
            }
            for (thing, at) in found(c, w.things.iter()) {
                let Some((verb, v)) = found(c, w.verbs.iter()).filter(|(_, v)| *v < at).max_by_key(|(_, v)| *v) else { continue };
                // 「打開」 is read as 「打開」, not as its 「開」
                let v0 = if c[..v].ends_with('打') { v - '打'.len_utf8() } else { v };
                let asks = !negated(c, v0)
                    && !past(c, verb, v)
                    && (outright(c) || (!worried(&s) && !wondering(&s) && (named.is_some() || cued(&c[..v0]))));
                let key = (start + at + thing.len(), thing.len());
                if asks && best.is_none_or(|(k, _)| key > k) {
                    best = Some((key, stage));
                }
            }
        }
        start += c.len();
    }
    if let Some((_, stage)) = best {
        return Some(Step::Stage(stage));
    }
    let next = clauses(&s).any(|c| found(c, t.next.iter()).any(|(w, at)| !negated(c, at) && !past(c, w, at)));
    (next && !worried(&s) && !any(&s, &["要不要", "有沒有", "該不該", "如果"])).then_some(Step::Next)
}

// ── which research ─────────────────────────────────────────────────────────

fn cards(s: &Shared) -> Vec<Card> {
    At::home(&s.home).open().ok().and_then(|r| r.list().ok()).unwrap_or_default()
}

fn research(s: &Shared) -> Option<Research> {
    At::home(&s.home).open().ok()
}

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x3040..=0x30FF)
}

/// How surely `sentence` (cleaned) names the research: its whole name, or two words of it.
fn naming(t: &Table, name: &str, sentence: &str) -> usize {
    let name = clean(t, name);
    let name = name.trim();
    if name.chars().count() >= 2 && has(sentence, name) {
        return 1000;
    }
    // words of every research, and of the steps, say nothing about which one
    let common = |w: &str| w == "研究" || w == "research" || t.ignore.iter().any(|x| x == w) || t.stage.values().any(|x| x.things.iter().any(|y| y == w));
    let mut words: Vec<String> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.len() >= 3 && !common(w) && has(sentence, w)).map(str::to_string).collect();
    let chars: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i + 1 < chars.len() {
        let w: String = chars[i..i + 2].iter().collect();
        if cjk(chars[i]) && cjk(chars[i + 1]) && !common(&w) && sentence.contains(&w) {
            words.push(w);
            i += 2;
        } else {
            i += 1;
        }
    }
    words.sort();
    words.dedup();
    if words.len() >= 2 { words.len() } else { 0 }
}

/// The research a sentence names best (several when they fit alike).
fn named_in<'a>(t: &Table, cards: &'a [Card], sentence: &str) -> Vec<&'a Card> {
    let s = clean(t, sentence);
    let scored: Vec<(usize, &Card)> = cards.iter().map(|c| (naming(t, &c.name, &s), c)).filter(|(n, _)| *n > 0).collect();
    let top = scored.iter().map(|(n, _)| *n).max().unwrap_or(0);
    scored.into_iter().filter(|(n, _)| *n == top).map(|(_, c)| c).collect()
}

/// The research meant (one), or those to choose from; and whether this sentence names it.
fn which<'a>(t: &Table, cards: &'a [Card], said: &[String]) -> (Vec<&'a Card>, bool) {
    let Some((last, before)) = said.split_last() else { return (vec![], false) };
    let now = named_in(t, cards, last);
    if !now.is_empty() {
        return (now, true);
    }
    let earlier = before.iter().rev().take(BACK).map(|x| named_in(t, cards, x)).find(|x| !x.is_empty());
    (earlier.unwrap_or_else(|| cards.iter().collect()), false)
}

/// Did he name one of his research in this sentence or the last few?
fn which_named(t: &Table, cards: &[Card], said: &[String]) -> bool {
    said.iter().rev().take(BACK + 1).any(|x| !named_in(t, cards, x).is_empty())
}

// ── the offer ──────────────────────────────────────────────────────────────

/// `lore-ch://research/new?about=…` with his words, when the conversation is about an idea.
pub fn new_link(said: &[String]) -> Option<String> {
    let all = said.join("\n");
    if !any(&all.to_lowercase(), &["研究", "點子", "題目", "論文題", "想法", "構想", "主意", "idea", "research"]) {
        return None;
    }
    let chars: Vec<char> = all.chars().collect();
    let mut from = chars.len().saturating_sub(ABOUT_CHARS);
    loop {
        let about: String = chars[from..].iter().collect();
        let link = reqwest::Url::parse_with_params("lore-ch://research/new", [("about", about.as_str())]).ok()?.to_string();
        if lore_engines::link_allowed(&link) || from >= chars.len() {
            return Some(link);
        }
        // long characters (emoji) encode past what a link may be
        from = (from + 20).min(chars.len());
    }
}

/// What a step comes to.
pub enum About {
    /// An offer about a research.
    Offer(Box<Offer>),
    /// Nothing to offer: every step is done.
    Nothing,
    /// No research is meant: the app, as for any sentence.
    Plain,
}

/// The offer about a research for `step`. `document`: the sentence names a document of the app,
/// which counts for more than a research the sentence does not name.
pub async fn about(s: &Shared, t: &Table, said: &[String], step: Step, document: bool) -> About {
    let (s, t, said) = (s.clone(), t.clone(), said.to_vec());
    tokio::task::spawn_blocking(move || about_now(&s, &t, &said, step, document)).await.unwrap_or(About::Plain)
}

fn about_now(s: &Shared, t: &Table, said: &[String], step: Step, document: bool) -> About {
    let all = cards(s);
    let (meant, now) = which(t, &all, said);
    if meant.is_empty() || (document && !now) {
        return About::Plain;
    }
    // an idea he talks about, and no research of his named: a new one, also when he has only one
    // (「這個想法」 went to the one research there was)
    let this = said.last().is_some_and(|x| any(x, &["這個想法", "這個點子", "這個題目", "這個構想", "這個主意", "this idea"]));
    if !which_named(t, &all, said) && (step == Step::Stage(Stage::Plan) || (this && step != Step::Next)) && new_link(said).is_some() {
        return About::Plain;
    }
    let stage_of = |c: &Card| match step {
        Step::Stage(x) => Some(x),
        Step::Next => c.next,
    };
    let open: Vec<(&Card, Stage)> = meant.iter().filter_map(|c| stage_of(c).map(|x| (*c, x))).collect();
    let Some(&(card, stage)) = open.first() else { return About::Nothing };
    let mut o = offer(stage.app(), Found::default());
    if open.iter().all(|(_, x)| *x == stage) {
        o.doing = Some(stage.doing().to_string());
    }
    if meant.len() == 1 {
        o.url = Some(url(stage.app(), &card.id));
        o.research = Some(card.id.clone());
        o.ask = format!("要開 {} {}嗎？", o.name, stage.doing_for(&card.name));
        o.topic = Some((card.name.clone(), stage.doing_for(&card.name)));
    } else {
        o.ask = "要繼續哪一個研究？".to_string();
        o.more = open.len().saturating_sub(MAX_CHOICES);
        o.choices = open
            .iter()
            .take(MAX_CHOICES)
            .map(|(c, x)| Choice { title: c.name.clone(), url: Some(url(x.app(), &c.id)), file: None, app: (x.app() != o.app).then(|| x.app().to_string()), place: String::new() })
            .collect();
    }
    About::Offer(Box::new(o))
}

// ── the line for the model ─────────────────────────────────────────────────

/// Where the research `pid` stands, in one line.
pub fn line_of(s: &Shared, pid: &str) -> Option<String> {
    let v = research(s)?.view(pid).ok()?;
    let one = |x: &str| x.split_whitespace().collect::<Vec<_>>().join(" ");
    let next = match v.next.and_then(|n| v.stages.iter().find(|x| x.stage == n)) {
        Some(x) => format!("下一步：{}{}", x.title, x.due.map(|d| format!("（{d} 前）")).unwrap_or_default()),
        None => "每一步都完成了".to_string(),
    };
    let question = match one(&v.question) {
        q if q.is_empty() => String::new(),
        q => format!("問題：{}；", crate::chat::clip(&q, 200)),
    };
    Some(format!("使用者的研究《{}》：{question}{next}。", one(&v.name)))
}

/// The line for the model, or `None` when no research is meant: the newest of `said` names it, or
/// says 研究 and there is only one.
pub fn line(s: &Shared, said: &[String]) -> Option<String> {
    let text = said.last()?;
    let t = Table::load(s.dir.as_deref());
    let all = cards(s);
    let meant = match named_in(&t, &all, text).as_slice() {
        [one] => Some(one.id.clone()),
        [] if all.len() == 1 && any(&text.to_lowercase(), &["研究", "research"]) => Some(all[0].id.clone()),
        _ => None,
    }?;
    line_of(s, &meant)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `plan` would take as a request.
    fn asks(s: &str) -> Option<Step> {
        let t = Table::builtin();
        if refused(&t, s) {
            return None;
        }
        step(&t, s, crate::open::detect(&t, s, false).as_ref())
    }

    #[test]
    fn the_table_has_words_for_every_step_and_takes_his() {
        let mut t = Table::builtin();
        assert!(Stage::ALL.iter().all(|x| t.stage.get(x.id()).is_some_and(|w| !w.verbs.is_empty() && !w.things.is_empty())));
        assert!(t.next.contains(&"下一步".to_string()) && t.app.contains_key("crs"));
        t.add(Table::parse("next = [\"接著呢\"]\n[stage.deck]\nthings = [\"講稿\"]\n[stage.nope]\nverbs = [\"x\"]\n").unwrap());
        assert!(!t.stage.contains_key("nope"));
        assert_eq!(step(&t, "幫我做講稿", None), Some(Step::Stage(Stage::Deck)));
        assert_eq!(step(&t, "接著呢", None), Some(Step::Next));
    }

    #[test]
    fn a_request_names_its_step() {
        for (s, stage) in [
            ("幫我找文獻", Stage::Literature),
            ("可以幫我找文獻嗎？", Stage::Literature),
            ("開始寫論文", Stage::Paper),
            ("那就幫我排個時程吧", Stage::Plan),
            ("我想做實驗的簡報", Stage::Deck),
            ("幫我開一門課", Stage::Teach),
            ("please make slides", Stage::Deck),
        ] {
            assert_eq!(asks(s), Some(Step::Stage(stage)), "{s}");
        }
        assert_eq!(asks("下一步要做什麼"), Some(Step::Next));
    }

    #[test]
    fn telling_worrying_and_wondering_ask_for_nothing() {
        for s in [
            "我昨天找了文獻",
            "先不要排時程",
            "我不想寫論文",
            "別幫我做簡報",
            "不用幫我找文獻",
            "我還沒做教材",
            "他已經幫我找文獻了",
            "你幫我找過文獻",
            "老師要我寫論文",
            "做簡報好累",
            "寫論文，好煩",
            "要怎麼找文獻？",
            "寫論文要多久啊",
            "我在想要不要做實驗",
            "如果寫論文的話應該很久",
            "我有個點子，想做實驗看看",
            "簡報被老師罵了",
            "文獻好多，看不完",
            "我不想繼續研究了",
            "下一步好迷惘",
        ] {
            assert_eq!(asks(s), None, "{s}");
        }
        let t = Table::builtin();
        assert!(!refused(&t, "打開上次碎石的簡報") && !refused(&t, "改昨天那篇論文"));
        assert!(refused(&t, "我昨天改了論文") && !refused(&t, "我昨天改了論文，幫我打開") && !refused(&t, "我想改一下論文"));
    }

    #[test]
    fn a_named_app_takes_only_its_own_step() {
        let t = Table::builtin();
        let at = |s: &str| step(&t, s, crate::open::detect(&t, s, false).as_ref());
        assert_eq!(at("開 L-Reader 找文獻"), Some(Step::Stage(Stage::Literature)));
        assert_eq!(at("開 L-Paper 找文獻"), None);
    }

    #[test]
    fn a_research_is_named_by_its_name_or_two_words_of_it() {
        let t = Table::builtin();
        assert_eq!(naming(&t, "街樹降溫", "街樹降溫的文獻"), 1000);
        assert_eq!(naming(&t, "街樹降溫", "降溫跟街樹那個"), 2);
        assert_eq!(naming(&t, "街樹降溫", "天氣降溫了"), 0);
        assert_eq!(naming(&t, "Street Tree Cooling", "the tree cooling one"), 2);
        assert_eq!(naming(&t, "屋頂研究", "研究屋內"), 0);
    }

    #[test]
    fn the_new_research_link_carries_only_an_idea_and_stays_short() {
        assert_eq!(new_link(&["幫我排個時程".into()]), None);
        let link = new_link(&["一個點子".into(), "😀".repeat(900)]).unwrap();
        assert!(link.starts_with("lore-ch://research/new?about=") && lore_engines::link_allowed(&link), "{}", link.len());
    }
}
