//! Package E: a seat's 背後靈 (`lc-ghost`): from the seat's knowledge and the last exchange, what to
//! append and what to ask the search person; too slow is `Link::Slow`, a failure `Link::Off`. No
//! conversation is kept. Also 整理 (`fold`).
//!
//! Frozen: the name [`CloudGhost`], [`CloudGhost::new`], and `impl lc_core::Ghost for CloudGhost`.

use crate::llm::{Ask, Models, task};
use async_trait::async_trait;
use lc_core::prompt::{self, StreamItem};
use lc_core::text::{estimate_tokens, norm, now, sentences};
use lc_core::{BufferPart, Error, Ghost, GhostIn, GhostOut, Link, Meeting, Query, QueryState, Result, Seat, SeatStatus};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// An answer that takes longer than this is `Link::Slow` (it is still used).
pub const SLOW: Duration = Duration::from_secs(20);
/// After this the call is dropped: `Link::Slow`, nothing appended, nothing asked.
pub const GIVE_UP: Duration = Duration::from_secs(90);
/// At most this many texts are appended by one update.
const APPEND_MAX: usize = 5;
/// One appended text is cut at a sentence end to about this many estimated tokens.
const APPEND_TOKENS: usize = 1_500;
/// At most this many new questions for the search person per update.
const QUERIES_MAX: usize = 3;

/// Where the exchange and the questions already asked begin in the request (after the stream).
const EXCHANGE_HEAD: &str = "〔這一次的問答〕\n";
const ASKED_HEAD: &str = "〔已經問過搜尋人員的問題〕\n";

pub struct CloudGhost {
    models: Arc<Models>,
    slow: Duration,
    give_up: Duration,
}

impl CloudGhost {
    pub fn new(models: Arc<Models>) -> CloudGhost {
        CloudGhost { models, slow: SLOW, give_up: GIVE_UP }
    }

    /// Other limits than 20 s and 90 s (tests give short ones).
    pub fn with_timeouts(mut self, slow: Duration, give_up: Duration) -> CloudGhost {
        self.slow = slow;
        self.give_up = give_up;
        self
    }

    /// The one request of an update: the instructions, then the seat's stream (the part that only
    /// grows at its end), then this exchange, then the questions already asked.
    fn ask(input: &GhostIn) -> Ask {
        let mut user = prompt::stream(&input.items, &input.meeting);
        user.push_str(EXCHANGE_HEAD);
        if input.exchange.is_empty() {
            user.push_str("（沒有新的發言）\n\n");
        }
        for u in &input.exchange {
            user.push_str(&prompt::render_item(&StreamItem::Said(u.clone()), &input.meeting));
        }
        user.push_str(ASKED_HEAD);
        if input.queries.is_empty() {
            user.push_str("（還沒有）\n");
        }
        for q in &input.queries {
            user.push_str(&format!("- {}（{}）\n", q.question.trim(), state_label(q.state)));
        }
        user.push_str("\n〔現在〕請只補上這位專家下一步會用到、而上面還沒有的內容；答不了的寫成給搜尋人員的問題。\n");
        Ask::new(system(&input.seat, &input.meeting), user).json(schema())
    }

    /// An update that adds nothing and asks nothing: the link says why.
    fn nothing(input: &GhostIn, link: Link, why: String) -> GhostOut {
        GhostOut { status: status(input, link, false, false), append: vec![], queries: vec![], why: Some(why) }
    }
}

/// The 背後靈's instructions for one expert. The same text for the same seat every time.
fn system(seat: &Seat, meeting: &Meeting) -> String {
    let title = if meeting.topic.title.is_empty() { &meeting.topic.doc } else { &meeting.topic.title };
    let mut s = format!("你是「{}」這位專家的背後靈，在背景替它補充它下一步要用的知識。你只為這一位專家工作。\n", seat.role.name);
    if !seat.field.trim().is_empty() {
        s.push_str(&format!("這位專家的領域：{}\n", seat.field.trim()));
    }
    if !seat.role.traits.trim().is_empty() {
        s.push_str(&format!("這位專家的特點：{}\n", seat.role.traits.trim()));
    }
    s.push_str(&format!("議題：{title}\n"));
    if !meeting.purpose.trim().is_empty() {
        s.push_str(&format!("目的：{}\n", meeting.purpose.trim()));
    }
    s.push_str(
        "\n你會讀到：這位專家手上現有的資料與會議到目前的發言、這一次的問答、已經問過搜尋人員的問題。\n\
         你的工作：只補上這位專家接下來會用到、而它還沒有的東西。\n\
         規則：\n\
         1. 只補新的。資料與發言裡已經有的，不要重寫，也不要換個說法再講一次。\n\
         2. 簡短、講事實。有數字就寫出數字，並寫出它從哪裡來（哪一份資料、哪一位的發言）。\n\
         3. 這位專家不能自己上網查，你也不能編。根據現有的資料答不了、但專家會需要的，寫成一個給搜尋人員的問題，放進 queries。問題要能直接拿去搜尋：有具體的名詞、對象與範圍。已經問過的不要再問。\n\
         4. 沒有要補的，append 就是空的；沒有要問的，queries 就是空的。\n\
         5. 用繁體中文。\n\
         回覆一個 JSON：{\"append\": [要追加的內容，最多 5 段，每段不超過約 1500 字], \"queries\": [給搜尋人員的問題，最多 3 個]}\n",
    );
    s
}

fn schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {
            "append": {"type": "array", "items": {"type": "string"}},
            "queries": {"type": "array", "items": {"type": "string"}}
        },
        "required": ["append", "queries"]
    })
}

fn state_label(s: QueryState) -> &'static str {
    match s {
        QueryState::Open => "還沒有答案",
        QueryState::Running => "正在查",
        QueryState::Done => "已查到",
        QueryState::Failed => "沒查到，可以換個問法再問",
    }
}

/// What the model answers.
#[derive(Deserialize)]
struct Reply {
    append: Vec<String>,
    queries: Vec<String>,
}

/// The status after an update. `grew` = something was appended (the time moves); `asks` = there
/// are new questions.
fn status(input: &GhostIn, link: Link, grew: bool, asks: bool) -> SeatStatus {
    let waiting = input.queries.iter().any(|q| matches!(q.state, QueryState::Open | QueryState::Running));
    SeatStatus { seat: input.seat.id.clone(), link, updated: if grew { Some(now()) } else { input.before.updated.clone() }, asking: asks || waiting }
}

/// `text` cut at the end of a sentence so that it is about `max` estimated tokens or fewer. A text
/// whose first sentence alone is longer than that is cut at the limit itself.
fn cut_at_sentence(text: &str, max: usize) -> String {
    if estimate_tokens(text) <= max {
        return text.to_string();
    }
    // every sentence is a slice of `text`, so its place in it is the difference of the addresses
    let base = text.as_ptr() as usize;
    let (mut used, mut end) = (0usize, 0usize);
    for s in sentences(text) {
        let to = (s.as_ptr() as usize).wrapping_sub(base) + s.len();
        used += estimate_tokens(&text[end..to]);
        if used > max {
            break;
        }
        end = to;
    }
    if end > 0 {
        return text[..end].to_string();
    }
    let (mut ascii, mut other, mut stop) = (0usize, 0usize, 0usize);
    for (i, c) in text.char_indices() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
        if ascii.div_ceil(4) + other > max {
            break;
        }
        stop = i + c.len_utf8();
    }
    text[..stop].trim_end().to_string()
}

/// The texts to append: trimmed, empty ones dropped, at most 5, each cut at a sentence end.
fn tidy_append(append: &[String]) -> Vec<String> {
    append.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).take(APPEND_MAX).map(|s| cut_at_sentence(s, APPEND_TOKENS)).collect()
}

/// The new questions: trimmed, at most 3, none that was asked before and did not fail, none twice.
fn tidy_queries(queries: &[String], known: &[Query]) -> Vec<String> {
    let key = |s: &str| norm(s).to_lowercase();
    let mut seen: HashSet<String> = known.iter().filter(|q| q.state != QueryState::Failed).map(|q| key(&q.question)).collect();
    let mut out = Vec::new();
    for q in queries.iter().map(|q| q.trim()).filter(|q| !q.is_empty()) {
        if seen.insert(key(q)) {
            out.push(q.to_string());
        }
        if out.len() == QUERIES_MAX {
            break;
        }
    }
    out
}

#[async_trait]
impl Ghost for CloudGhost {
    async fn update(&self, input: GhostIn) -> GhostOut {
        let ask = CloudGhost::ask(&input);
        let began = Instant::now();
        let answered = tokio::time::timeout(self.give_up, self.models.json(task::GHOST, &ask)).await;
        let took = began.elapsed();
        let value = match answered {
            // not finished in time: the call is dropped, what it would have said is lost
            Err(_) => return CloudGhost::nothing(&input, Link::Slow, format!("等了 {} 秒沒有回答", self.give_up.as_secs())),
            Ok(Err(e)) => return CloudGhost::nothing(&input, Link::Off, e.to_string()),
            Ok(Ok(v)) => v,
        };
        let Ok(reply) = serde_json::from_value::<Reply>(value) else {
            return CloudGhost::nothing(&input, Link::Off, "回覆不是約定的格式".into());
        };
        let append = tidy_append(&reply.append);
        let queries = tidy_queries(&reply.queries, &input.queries);
        let link = if took > self.slow { Link::Slow } else { Link::Ok };
        GhostOut { status: status(&input, link, !append.is_empty(), !queries.is_empty()), append, queries, why: None }
    }

    async fn fold(&self, meeting: &Meeting, seat: &Seat, parts: &[BufferPart]) -> Result<String> {
        let mut user: String = parts.iter().map(|p| prompt::render_item(&StreamItem::Part(p.clone()), meeting)).collect();
        user.push_str("〔現在〕請把上面這些資料整理成一段比它短的文字。\n");
        let system = format!(
            "你是「{}」這位專家的背後靈。這位專家手上的資料滿了，你要把最舊的幾段整理成一段比較短的文字。\n\
             規則：\n\
             1. 保留所有數字、結論，以及它們從哪裡來（哪一份資料、哪一位的發言）。\n\
             2. 去掉重複、客套與已經被後面的資料取代的部分；不要加進原本沒有的內容。\n\
             3. 用繁體中文，只回整理後的文字，不要說明。\n",
            seat.role.name
        );
        let text = self.models.text(task::GHOST, &Ask::new(system, user)).await?;
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Unavailable("背後靈整理的結果是空的，稍後會再試一次".into()));
        }
        Ok(text.to_string())
    }
    async fn brief(&self, input: lc_core::BriefIn) -> lc_core::BriefOut {
        // a stand-in until the package that owns this file builds it
        lc_core::BriefOut { status: input.before, brief: None, overall: None, queries: vec![], why: Some("背後靈還不會寫這一段的資料".into()), notes: vec![] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use lc_core::sample;
    use lc_core::{BufferSource, SeatStatus, Utterance, UtteranceKind};
    use lore_llm::{Capabilities, LlmError, LlmProvider, LlmRequest, LlmResponse};

    const SEAT: &str = "expert-1";

    fn input() -> GhostIn {
        let meeting = sample::meeting();
        let seat = meeting.seat(SEAT).unwrap().clone();
        let log = sample::log(&meeting, 10);
        let items = prompt::items(&sample::buffer(SEAT, 1_000), &log);
        let exchange = log[log.len() - 2..].to_vec();
        let before = SeatStatus { updated: Some("2026-12-05T08:00:00Z".into()), ..SeatStatus::new(SEAT) };
        GhostIn { meeting, seat, items, exchange, queries: vec![], before }
    }

    fn query(question: &str, state: QueryState) -> Query {
        Query { id: format!("q{}", question.len()), seat: SEAT.into(), question: question.into(), state, answer: String::new(), sources: vec![], at: String::new() }
    }

    fn reply(append: &[&str], queries: &[&str]) -> String {
        json!({"append": append, "queries": queries}).to_string()
    }

    fn scripted(replies: &[&str]) -> Arc<Models> {
        Arc::new(Models::scripted(&[(task::GHOST, replies)]))
    }

    /// A provider that waits (real, short) and then answers, or fails.
    struct Slowly {
        wait: Duration,
        answer: Option<String>,
    }

    impl Slowly {
        fn models(wait: Duration, answer: Option<&str>) -> Arc<Models> {
            let p: Arc<dyn LlmProvider> = Arc::new(Slowly { wait, answer: answer.map(String::from) });
            Arc::new(Models::with_providers(vec![(task::GHOST, p)]))
        }
    }

    #[async_trait]
    impl LlmProvider for Slowly {
        fn id(&self) -> String {
            "slowly".into()
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities { json: true, vision: false, web: false, streaming: false, context: 100_000, needs_network: false }
        }
        async fn send(&self, _req: &LlmRequest) -> std::result::Result<LlmResponse, LlmError> {
            tokio::time::sleep(self.wait).await;
            match &self.answer {
                Some(text) => Ok(LlmResponse { text: text.clone(), provider: self.id(), sources: vec![], usage: None }),
                None => Err(LlmError::Network("slowly".into(), "斷線了".into())),
            }
        }
    }

    // ── step 1: a normal update ─────────────────────────

    #[tokio::test]
    async fn an_update_appends_and_asks() {
        let say = "樹冠覆蓋率每增加一成，午後氣溫約低零點三度，數字來自資料第二段。";
        let ask = "行道樹樹冠覆蓋率與午後氣溫的實測研究";
        let models = scripted(&[&reply(&[say], &[ask])]);
        let ghost = CloudGhost::new(models.clone());
        let input = input();
        let before = input.before.clone();
        let out = ghost.update(input).await;
        assert_eq!(out.append, vec![say.to_string()]);
        assert_eq!(out.queries, vec![ask.to_string()]);
        assert_eq!((out.status.seat.as_str(), out.status.link, out.status.asking), (SEAT, Link::Ok, true));
        let updated = out.status.updated.clone().expect("the time moved");
        assert!(updated.ends_with('Z') && Some(&updated) != before.updated.as_ref(), "{updated}");
        // one call, to the 背後靈's task
        let sent = models.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, task::GHOST);
    }

    #[tokio::test]
    async fn the_request_holds_the_stream_the_exchange_and_the_questions_already_asked() {
        let models = scripted(&[&reply(&[], &[])]);
        let ghost = CloudGhost::new(models.clone());
        let mut input = input();
        input.queries = vec![query("行道樹的蒸散量怎麼量", QueryState::Done), query("鋪面反照率的典型範圍", QueryState::Open)];
        let stream = prompt::stream(&input.items, &input.meeting);
        let (meeting, exchange, queries, seat) = (input.meeting.clone(), input.exchange.clone(), input.queries.clone(), input.seat.clone());
        ghost.update(input).await;

        let ask = &models.sent()[0].1;
        // the stream comes first and whole, so that what was read before stays the same
        assert!(ask.user.starts_with(&stream), "the stream is the beginning of the request");
        let tail = &ask.user[stream.len()..];
        let (at_exchange, at_asked) = (tail.find(EXCHANGE_HEAD).expect("the exchange"), tail.find(ASKED_HEAD).expect("the questions"));
        assert!(at_exchange < at_asked);
        for u in &exchange {
            let line = prompt::render_item(&StreamItem::Said(u.clone()), &meeting);
            assert!(tail[at_exchange..at_asked].contains(&line), "{line}");
        }
        for q in &queries {
            assert!(tail[at_asked..].contains(&q.question), "{}", q.question);
        }
        // the instructions are for this one expert, in Traditional Chinese, and say what a ghost does
        for want in [seat.role.name.as_str(), seat.field.as_str(), "背後靈", "搜尋人員", "不要重寫", "數字", "queries", "append"] {
            assert!(ask.system.contains(want), "system lacks {want}");
        }
        // the shape asked for
        let schema = ask.schema.clone().expect("a JSON schema");
        assert_eq!(schema["required"], json!(["append", "queries"]));
        assert_eq!(schema["properties"]["append"]["items"]["type"], "string");
    }

    // ── step 2: cleaning ────────────────────────────────

    #[tokio::test]
    async fn a_question_already_asked_is_not_asked_again() {
        let models = scripted(&[&reply(
            &[],
            &["  樹冠覆蓋率   與午後氣溫 ", "abc DEF", "Failed One", "failed one ", "新問題", "另一個新問題", "第四個問題", ""],
        )]);
        let ghost = CloudGhost::new(models);
        let mut input = input();
        input.queries = vec![query("樹冠覆蓋率 與午後氣溫", QueryState::Open), query("ABC  def", QueryState::Done), query("failed one", QueryState::Failed), query("run", QueryState::Running)];
        let out = ghost.update(input).await;
        // the first two were asked (white space and capitals do not matter); a failed one may be
        // asked again, but once; at most three
        assert_eq!(out.queries, vec!["Failed One", "新問題", "另一個新問題"]);
        assert!(out.status.asking);

        // nothing new: nothing asked, and a seat with only finished questions is not asking
        let ghost = CloudGhost::new(scripted(&[&reply(&[], &["abc def"])]));
        let mut input = self::input();
        input.queries = vec![query("ABC DEF", QueryState::Done)];
        let out = ghost.update(input).await;
        assert!(out.queries.is_empty() && !out.status.asking);
    }

    #[tokio::test]
    async fn long_and_empty_additions_are_tidied() {
        let long = sample::text("long", 80);
        assert!(estimate_tokens(&long) > APPEND_TOKENS, "the test text is long enough");
        let never_ends = "沒有句點的一長串".repeat(400);
        let models = scripted(&[&reply(&["  ", "", &long, "  短的一段。 ", "c", "d", "e", "f", "g"], &[])]);
        let out = CloudGhost::new(models).update(input()).await;
        // empty ones go first, then the first five stay
        assert_eq!(out.append.len(), 5);
        assert_eq!(&out.append[1..], ["短的一段。", "c", "d", "e"]);
        let cut = &out.append[0];
        assert!(long.starts_with(cut.as_str()) && cut.len() < long.len());
        assert!(estimate_tokens(cut) <= APPEND_TOKENS && estimate_tokens(cut) > APPEND_TOKENS - 100, "{}", estimate_tokens(cut));
        assert!(cut.ends_with('。'), "cut at the end of a sentence: {cut}");
        assert!(out.status.updated.is_some());

        // a text with no sentence end at all is cut at the limit, not dropped
        let out = CloudGhost::new(scripted(&[&reply(&[&never_ends], &[])])).update(input()).await;
        assert_eq!(out.append.len(), 1);
        assert!(estimate_tokens(&out.append[0]) <= APPEND_TOKENS && never_ends.starts_with(&out.append[0]) && estimate_tokens(&out.append[0]) > APPEND_TOKENS - 10);

        // English keeps its spaces: the cut is a prefix of the text as it was
        let english = "The canopy cools the street. ".repeat(500);
        let cut = cut_at_sentence(&english, 100);
        assert!(english.starts_with(&cut) && cut.ends_with("street.") && estimate_tokens(&cut) <= 100);

        // nothing usable appended: the time does not move
        let input = input();
        let before = input.before.updated.clone();
        let out = CloudGhost::new(scripted(&[&reply(&["", "  "], &[])])).update(input).await;
        assert!(out.append.is_empty());
        assert_eq!((out.status.link, out.status.updated), (Link::Ok, before));
    }

    // ── step 3: time and failure ────────────────────────

    #[tokio::test]
    async fn a_late_answer_is_slow_but_used() {
        let models = Slowly::models(Duration::from_millis(300), Some(&reply(&["補上的一句。"], &["要查的問題"])));
        let ghost = CloudGhost::new(models).with_timeouts(Duration::from_millis(100), Duration::from_secs(10));
        let input = input();
        let before = input.before.updated.clone();
        let out = ghost.update(input).await;
        assert_eq!(out.status.link, Link::Slow);
        assert_eq!((out.append, out.queries), (vec!["補上的一句。".to_string()], vec!["要查的問題".to_string()]));
        assert!(out.status.updated.is_some() && out.status.updated != before && out.status.asking);

        // an answer within the time is Ok
        let ghost = CloudGhost::new(Slowly::models(Duration::ZERO, Some(&reply(&["補上的一句。"], &[])))).with_timeouts(Duration::from_secs(5), Duration::from_secs(10));
        assert_eq!(ghost.update(self::input()).await.status.link, Link::Ok);
    }

    #[tokio::test]
    async fn giving_up_appends_nothing() {
        let models = Slowly::models(Duration::from_secs(60), Some(&reply(&["來不及的一句。"], &["來不及的問題"])));
        let ghost = CloudGhost::new(models).with_timeouts(Duration::from_millis(50), Duration::from_millis(200));
        let input = input();
        let before = input.before.clone();
        let began = std::time::Instant::now();
        let out = ghost.update(input).await;
        assert!(began.elapsed() < Duration::from_secs(5), "the call was dropped at give-up time");
        assert_eq!(out.status.link, Link::Slow);
        assert!(out.append.is_empty() && out.queries.is_empty());
        assert_eq!((out.status.updated, out.status.asking), (before.updated.clone(), false));

        // an older open question is still being asked
        let mut input = self::input();
        input.queries = vec![query("older", QueryState::Open)];
        let out = ghost.update(input).await;
        assert!(out.status.asking && out.append.is_empty());
    }

    #[tokio::test]
    async fn a_failure_is_off_and_keeps_the_old_time() {
        let failing = CloudGhost::new(Slowly::models(Duration::ZERO, None));
        let input = input();
        let before = input.before.clone();
        let out = failing.update(input).await;
        assert_eq!(out.status.link, Link::Off);
        assert!(out.append.is_empty() && out.queries.is_empty());
        assert_eq!((out.status.updated.as_ref(), out.status.asking, out.status.seat.as_str()), (before.updated.as_ref(), false, SEAT));

        // no model at all, an answer that is no JSON, and JSON of another shape: all Off
        for models in [Arc::new(Models::scripted(&[])), scripted(&["我覺得不用補。"]), scripted(&[r#"{"補充": ["x"]}"#]), scripted(&[r#"{"append": "x", "queries": []}"#])] {
            let out = CloudGhost::new(models).update(self::input()).await;
            assert_eq!(out.status.link, Link::Off);
            assert!(out.append.is_empty() && out.queries.is_empty());
            assert_eq!(out.status.updated, before.updated);
        }
    }

    #[tokio::test]
    async fn asking_stays_on_while_an_older_question_is_open() {
        let nothing_new = reply(&["補一句。"], &[]);
        for (state, asking) in [(QueryState::Open, true), (QueryState::Running, true), (QueryState::Done, false), (QueryState::Failed, false)] {
            let mut input = input();
            input.queries = vec![query("older", state)];
            let out = CloudGhost::new(scripted(&[&nothing_new])).update(input).await;
            assert_eq!((out.status.asking, out.queries.is_empty()), (asking, true), "{state:?}");
        }
        // it stays on when the update itself failed, and with new questions it is on anyway
        let mut input = input();
        input.queries = vec![query("older", QueryState::Running)];
        let out = CloudGhost::new(Slowly::models(Duration::ZERO, None)).update(input).await;
        assert_eq!((out.status.link, out.status.asking), (Link::Off, true));
        let out = CloudGhost::new(scripted(&[&reply(&[], &["新的"])])).update(self::input()).await;
        assert!(out.status.asking);
    }

    // ── step 4: fold, and no memory ─────────────────────

    #[tokio::test]
    async fn fold_gives_one_shorter_text_or_an_error() {
        let summary = "樹冠與氣溫的關係：覆蓋率越高越涼（資料第二段），樣本只涵蓋三條街（論文）。";
        let models = scripted(&[&format!("\n  {summary} \n")]);
        let ghost = CloudGhost::new(models.clone());
        let meeting = sample::meeting();
        let seat = meeting.seat(SEAT).unwrap().clone();
        let mut parts = sample::buffer(SEAT, 3_000);
        parts[1].source = BufferSource::Search;
        let text = ghost.fold(&meeting, &seat, &parts).await.unwrap();
        assert_eq!(text, summary);
        let all: usize = parts.iter().map(|p| estimate_tokens(&p.text)).sum();
        assert!(estimate_tokens(&text) < all);
        // one call, a plain text one, with every part in it and where each came from
        let sent = models.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, task::GHOST);
        assert!(sent[0].1.schema.is_none());
        for p in &parts {
            assert!(sent[0].1.user.contains(p.text.trim()));
        }
        assert!(sent[0].1.user.contains("資料・論文") && sent[0].1.user.contains("資料・查到的"));
        assert!(sent[0].1.system.contains("數字") && sent[0].1.system.contains("從哪裡來"));

        // an empty answer, no model, and a failed call are errors
        for models in [scripted(&["  "]), Arc::new(Models::scripted(&[])), Slowly::models(Duration::ZERO, None)] {
            assert!(CloudGhost::new(models).fold(&meeting, &seat, &parts).await.is_err());
        }
    }

    #[tokio::test]
    async fn nothing_is_kept_between_calls() {
        let models = scripted(&[&reply(&["補一句。"], &[])]);
        let ghost = CloudGhost::new(models.clone());
        let first = input();
        // a second seat with its own knowledge and its own exchange
        let mut second = input();
        second.seat = second.meeting.seat("expert-2").unwrap().clone();
        second.before = SeatStatus::new("expert-2");
        second.items = prompt::items(&sample::buffer("expert-2", 500), &[]);
        second.exchange = vec![Utterance::new("author", UtteranceKind::Say, "只有第二位聽到的獨特問題")];
        second.queries = vec![query("只有第二位問過的獨特問題", QueryState::Done)];

        ghost.update(first.clone()).await;
        ghost.update(second.clone()).await;
        ghost.update(first.clone()).await;
        let sent = models.sent();
        assert_eq!(sent.len(), 3);
        // the same input gives the same request, whatever came between
        assert_eq!(sent[0].1, sent[2].1);
        // and what was said to the first call is nowhere in the second
        for u in &first.exchange {
            assert!(!sent[1].1.user.contains(u.text.trim()), "the second request holds a sentence of the first");
        }
        assert!(sent[1].1.user.contains("只有第二位聽到的獨特問題") && !sent[0].1.user.contains("只有第二位聽到的獨特問題"));
        assert!(!sent[0].1.user.contains("只有第二位問過的獨特問題") && !sent[2].1.user.contains("只有第二位問過的獨特問題"));
        assert!(sent[1].1.system.contains(&second.seat.role.name) && !sent[1].1.system.contains(&first.seat.field));
        // the defaults of the limits
        assert_eq!((ghost.slow, ghost.give_up), (Duration::from_secs(20), Duration::from_secs(90)));
    }
}
