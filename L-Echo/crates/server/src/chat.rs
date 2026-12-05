//! The chat (design §2): the page keeps the conversation (memory only; 新對話 clears it)
//! and sends all of it with every turn; the server keeps nothing. The reply streams back
//! as server-sent events through lore-llm's router (task `le-chat`).
//!
//! `POST /api/chat { messages: [{ role: "user" | "assistant", text }], character?, engine?, speak?, selection? }`
//! (`selection: {text, scope, context}` = text the author selected in another app ([`crate::selection`]):
//! one labelled block before his new message, never kept; the turn's engine is chosen as without it)
//! → `text/event-stream` (`speak: true`: the reply is also read aloud sentence by sentence with the
//! character's voice, lore-voice; the page follows it on `/api/voice/events`):
//!
//! | event | data |
//! |---|---|
//! | `search` | `{}` the author's L-Brain is being read (only when there is one) |
//! | `cards` | `{ cards, intent, quiz?, grade?, recorded?, notice?, available }` the cards this turn uses ([`crate::kbctx`]) |
//! | `start` | `{ engine, label }` (label 「本機 Gemma 4 12B」／「Claude Sonnet」, the catalog's name) |
//! | `delta` | `{ text }` the next piece |
//! | `say` | `{ id, start, end, spoken }` (`speak: true`) a sentence queued to speak: utterance `id` of `/api/voice/events`, `start..end` of the reply so far in UTF-16 units, `spoken` = the UTF-16 length of what is said (word events count in it) |
//! | `open` | an offer to open another Lore app ([`crate::open::Offer`]); the reply asks, the page shows the button |
//! | `opened` | `{ app, name }` he said yes to the offer: the app was opened |
//! | `done` | `{ engine, text }` the whole reply |
//! | `error` | `{ error }` one line, the call failed after it started |
//!
//! Before the stream starts: 400 `{ error }` for a bad request, 503 `{ error, alternative? }`
//! when no model can answer (the page offers 「改用本機」／「改用 Claude」, sent back as `engine`).

use std::convert::Infallible;

use axum::response::sse::{Event, KeepAlive, Sse};
use lore_llm::{LlmRequest, Message, StreamEvent};
use serde::Deserialize;
use serde_json::json;

use crate::characters::Character;

/// Every reply follows this, whatever the persona says.
pub const BREVITY_RULE: &str = "說話規則：每次只回 1 到 3 句短句，像面對面聊天；\
語言：使用者在這段對話裡要求過換語言（例如「說英文」「說中文」「speak English」）就照最近一次的要求，\
之後一直用那個語言，即使他用另一種語言說話，直到他再要求換；沒要求過就用他最新這句話的語言，\
英文就用口語英文，其他時候用口語的台灣繁體中文。不要列點、標題或 Markdown。使用者說「詳細一點」或明確要求解釋時，才展開成完整的說明。";
/// Turns sent to the model (the oldest are left out).
pub const MAX_TURNS: usize = 40;
/// Characters per message.
pub const MAX_CHARS: usize = 8000;
/// Local engines: a little livelier than the drafting tasks.
const LOCAL_TEMPERATURE: f32 = 0.6;

#[derive(Debug, Clone, Deserialize)]
pub struct Turn {
    pub role: String,
    #[serde(alias = "content")]
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatBody {
    #[serde(default)]
    pub messages: Vec<Turn>,
    pub character: Option<String>,
    /// `local` | `claude`: only that engine (the one-click alternative); `claude:<alias>` |
    /// `local:<catalog id>`: only that model (the header's model menu).
    pub engine: Option<String>,
    /// The page's L-Brain context (quiz in progress, cards of the last reply).
    #[serde(default)]
    pub kb: Option<crate::kbctx::Ask>,
    /// Read the reply aloud as it streams (朗讀回覆).
    #[serde(default)]
    pub speak: bool,
    /// Text selected in another app that this turn is about.
    #[serde(default)]
    pub selection: Option<Selection>,
    /// The turn belongs to a function of the app in front ([`crate::focus`]): the app's brief
    /// replaces the selection block, the brevity rule and the page's own transcript.
    #[serde(default)]
    pub app: Option<AppTurn>,
    /// The offer to open an app that the page still shows ([`crate::open`]): 「好」 opens it.
    #[serde(default)]
    pub open: Option<crate::open::Pending>,
}

/// A turn for the app in front (`lore_shell::focus`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AppTurn {
    /// The function's id in the app's report.
    #[serde(default)]
    pub function: String,
}

/// The selection a turn is about (翻譯／解釋／問他 on selected text).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Selection {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub context: String,
}

/// The selected text in the prompt (characters; the rest left out with "…").
pub const SELECTION_LIMIT: usize = 4000;
/// Its nearby text in the prompt.
pub const SELECTION_CONTEXT: usize = 1500;

/// The selection as one labelled block (`None`: no text).
pub fn selection_block(sel: &Selection) -> Option<String> {
    if sel.text.trim().is_empty() {
        return None;
    }
    let scope = clip(&sel.scope.replace('\n', " "), 60);
    let head = if scope.is_empty() { "他選取的文字：".to_string() } else { format!("他在{scope}選取的文字：") };
    let mut b = format!("{head}\n{}", clip(&sel.text, SELECTION_LIMIT));
    if !sel.context.trim().is_empty() {
        b.push_str(&format!("\n\n附近的內容：\n{}", clip(&sel.context, SELECTION_CONTEXT)));
    }
    Some(b)
}

/// The selection's block put before the author's new message (the transcript ends with it).
pub fn with_selection(mut messages: Vec<Message>, sel: Option<&Selection>) -> Vec<Message> {
    if let (Some(block), Some(last)) = (sel.and_then(selection_block), messages.last_mut()) {
        *last = Message::user(format!("{block}\n\n{}", last.text()));
    }
    messages
}

/// How much of 身分與背景 goes into the prompt (characters; the rest is left out with "…").
pub const BACKGROUND_LIMIT: usize = 800;
/// Each other profile line.
pub const LINE_LIMIT: usize = 120;
/// Example pairs sent as earlier turns, and characters per line of them.
pub const EXAMPLE_PAIRS: usize = 4;
pub const EXAMPLE_LIMIT: usize = 200;

/// `s` cut to `max` characters ("…" marks the cut).
pub fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max).collect::<String>()) }
}

/// Persona, name and the 角色設定 as short labelled lines (everything before the brevity rule).
pub fn persona_prompt(c: &Character) -> String {
    let persona = if c.persona.trim().is_empty() { Character::builtin().persona } else { c.persona.trim().to_string() };
    let p = &c.profile;
    let mut lines: Vec<String> = vec![];
    fn line(lines: &mut Vec<String>, label: &str, v: &str, max: usize) {
        if !v.trim().is_empty() {
            lines.push(format!("{label}：{}", clip(&v.replace('\n', " "), max)));
        }
    }
    line(&mut lines, "身分與背景", &p.background, BACKGROUND_LIMIT);
    line(&mut lines, "說話風格", &p.speech_style, LINE_LIMIT);
    let phrases: Vec<String> = p.catchphrases.iter().filter(|x| !x.trim().is_empty()).take(5).map(|x| format!("「{}」", clip(x, 30))).collect();
    if !phrases.is_empty() {
        lines.push(format!("口頭禪：{}（偶爾自然地用，不要每句都用）", phrases.join("")));
    }
    line(&mut lines, "稱呼使用者", &p.call_user, 30);
    line(&mut lines, "和使用者的關係", &p.relationship, LINE_LIMIT);
    line(&mut lines, "喜歡", &p.likes, LINE_LIMIT);
    line(&mut lines, "不喜歡", &p.dislikes, LINE_LIMIT);
    let about = if p.background.trim().is_empty() {
        "被問到你是誰、你的來歷或名字由來時，照上面的個性和設定回答，不要只重複名字；沒有設定的事就說你還沒想過，不要自己編身世。"
    } else {
        "被問到你是誰、你的來歷或名字由來時，根據「身分與背景」回答，不要只重複名字；沒寫到的事就說你還沒想過，不要編出和設定矛盾的身世。"
    };
    let profile = if lines.is_empty() { String::new() } else { format!("\n\n角色設定：\n{}", lines.join("\n")) };
    format!("{persona}\n\n你的名字是「{}」。{profile}\n\n{about}", c.name)
}

/// [`persona_prompt`], then the fixed brevity rule.
pub fn system_prompt(c: &Character) -> String {
    format!("{}\n\n{BREVITY_RULE}", persona_prompt(c))
}

/// The character's example pairs as earlier turns (user, character, …), oldest first.
pub fn example_turns(c: &Character) -> Vec<Message> {
    c.profile
        .examples
        .iter()
        .filter(|e| !e.user.trim().is_empty() && !e.reply.trim().is_empty())
        .take(EXAMPLE_PAIRS)
        .flat_map(|e| [Message::user(clip(&e.user, EXAMPLE_LIMIT)), Message::assistant(clip(&e.reply, EXAMPLE_LIMIT))])
        .collect()
}

/// The page's turns as a transcript for lore-llm: empty turns dropped, the last
/// [`MAX_TURNS`], starting with the user and ending with the user's new message.
pub fn transcript(turns: &[Turn]) -> Result<Vec<Message>, String> {
    let mut out = Vec::new();
    for t in turns {
        let text = t.text.trim();
        if text.chars().count() > MAX_CHARS {
            return Err(format!("訊息太長（最多 {MAX_CHARS} 字）"));
        }
        match t.role.as_str() {
            _ if text.is_empty() => {}
            "user" => out.push(Message::user(text)),
            "assistant" => out.push(Message::assistant(text)),
            other => return Err(format!("不認得的角色「{other}」")),
        }
    }
    if out.len() > MAX_TURNS {
        out.drain(..out.len() - MAX_TURNS);
    }
    while out.first().is_some_and(|m| m.role != lore_llm::Role::User) {
        out.remove(0);
    }
    match out.last() {
        Some(m) if m.role == lore_llm::Role::User => Ok(out),
        _ => Err("沒有要回答的訊息".into()),
    }
}

/// The request for `le-chat`: the example turns, then the conversation.
pub fn request(c: &Character, messages: Vec<Message>) -> LlmRequest {
    let mut all = example_turns(c);
    all.extend(messages);
    LlmRequest::chat(system_prompt(c), all).temperature(LOCAL_TEMPERATURE)
}

/// The request of a turn for the app in front: the app's rules (with the persona when it asks for the
/// character), its earlier turns, then its context and the author's message. Never the brevity rule.
pub fn app_request(c: &Character, brief: &lore_shell::focus::Brief) -> Result<LlmRequest, String> {
    let message = brief.message.trim();
    if message.is_empty() {
        return Err("沒有要回答的訊息".into());
    }
    let system = if brief.persona { format!("{}\n\n{}", persona_prompt(c), brief.rules) } else { brief.rules.clone() };
    let mut history: Vec<Message> = brief
        .history
        .iter()
        .filter(|t| !t.text.trim().is_empty())
        .filter_map(|t| match t.role.as_str() {
            "user" => Some(Message::user(clip(&t.text, MAX_CHARS))),
            "assistant" => Some(Message::assistant(clip(&t.text, MAX_CHARS))),
            _ => None,
        })
        .collect();
    while history.first().is_some_and(|m| m.role != lore_llm::Role::User) {
        history.remove(0);
    }
    if history.len() > MAX_TURNS {
        history.drain(..history.len() - MAX_TURNS);
        while history.first().is_some_and(|m| m.role != lore_llm::Role::User) {
            history.remove(0);
        }
    }
    let mut all = if brief.persona { example_turns(c) } else { vec![] };
    all.extend(history);
    let context = brief.context.trim();
    all.push(Message::user(if context.is_empty() { message.to_string() } else { format!("{context}\n\n{message}") }));
    Ok(LlmRequest::chat(system, all).temperature(LOCAL_TEMPERATURE))
}

fn event(name: &str, data: serde_json::Value) -> Event {
    Event::default().event(name).data(data.to_string())
}

/// Run `req` on `route` and stream it, after `kb` (the turn's L-Brain cards: `search`,
/// `cards`, the prompt note) and `shelf` (the turn's files from L-Shelf: `files`); each piece also goes to `speaker` when reading aloud. Stops the call
/// when the page goes away (and queues nothing more to speak). `after` gets (engine label, whole reply)
/// when the reply finished without error and is not blank.
pub fn stream(route: lore_llm::Route, req: LlmRequest, kb: Option<crate::kbctx::Pre>, shelf: Option<crate::shelfctx::Pre>, speaker: Option<lore_voice::Speaker>, after: Option<After>) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    stream_as(route, req, kb, shelf, speaker, after, false, None, None)
}

/// A reply in fixed words (no model): `events` first, then the text as one piece, spoken when
/// reading aloud.
pub fn fixed(events: Vec<(&'static str, serde_json::Value)>, text: String, mut speaker: Option<lore_voice::Speaker>) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let mut out: Vec<Event> = events.into_iter().map(|(name, data)| event(name, data)).collect();
    out.push(event("delta", json!({ "text": text })));
    if let Some(s) = speaker.as_mut() {
        out.extend(s.push(&text).into_iter().chain(s.finish()).map(|x| event("say", json!(x))));
    }
    out.push(event("done", json!({ "engine": "", "text": text })));
    Sse::new(futures_util::stream::iter(out.into_iter().map(Ok))).keep_alive(KeepAlive::default())
}

/// What happens to a finished reply: `(the model's label, the reply, it is a draft)`.
pub type After = Box<dyn FnOnce(String, String, bool) + Send>;

/// [`stream`]; with `draft` the `done` event also says `"draft": true` (the reply is only a
/// draft the author confirms before it goes back to the app). `mark`: a reply that begins with
/// this is a draft too (the app's brief told the model to begin so when the author wants
/// something kept): the mark is taken off the text of `done` and of what `after` gets.
/// `open`: the turn offers to open another app (SSE `open` first); a reply that does not say the
/// app's name (and the one document's title) exactly, or a model that fails, becomes the offer's fixed question.
pub fn stream_as(route: lore_llm::Route, req: LlmRequest, kb: Option<crate::kbctx::Pre>, shelf: Option<crate::shelfctx::Pre>, speaker: Option<lore_voice::Speaker>, after: Option<After>, draft: bool, mark: Option<String>, open: Option<crate::open::Offer>) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Event>();
    let engine = route.provider.id();
    let speaker = std::sync::Arc::new(std::sync::Mutex::new(speaker));
    tokio::spawn(async move {
        let req = match kb {
            Some(kb) => kb.run(req, |name, data| { let _ = tx.send(event(name, data)); }).await,
            None => req,
        };
        // the author's files (L-Shelf, while it runs): SSE `files`, a note in the prompt
        let req = match shelf {
            Some(sh) => sh.run(req, |name, data| { let _ = tx.send(event(name, data)); }).await,
            None => req,
        };
        if let Some(o) = &open {
            let _ = tx.send(event("open", json!(o)));
        }
        let _ = tx.send(event("start", json!({ "engine": engine, "label": crate::llm::engine_label(&engine) })));
        let req = route.apply(req);
        let pieces = tx.clone();
        let sp = speaker.clone();
        let on = move |ev: StreamEvent| {
            if let StreamEvent::Text { text } = ev
                && !text.is_empty()
            {
                let said = sp.lock().unwrap().as_mut().map(|s| s.push(&text)).unwrap_or_default();
                let _ = pieces.send(event("delta", json!({ "text": text })));
                for x in said {
                    let _ = pieces.send(event("say", json!(x)));
                }
            }
        };
        let finish = |cancel: bool| {
            if let Some(s) = speaker.lock().unwrap().as_mut() {
                if cancel {
                    s.cancel();
                } else if let Some(x) = s.finish() {
                    let _ = tx.send(event("say", json!(x)));
                }
            }
        };
        tokio::select! {
            r = route.provider.stream(&req, &on) => {
                finish(false);
                let _ = match r {
                    Ok(r) => {
                        let marked = mark.as_deref().filter(|m| !m.is_empty()).and_then(|m| r.text.trim_start().strip_prefix(m)).map(|rest| rest.trim().to_string());
                        let is_draft = draft || marked.is_some();
                        let text = marked.unwrap_or_else(|| r.text.clone());
                        let text = match &open {
                            // (a progress turn keeps its answer: the question is added)
                            Some(o) if !o.said_in(&text) && o.progress && !text.trim().is_empty() => format!("{}\n{}", text.trim_end(), o.ask),
                            Some(o) if !o.said_in(&text) => o.ask.clone(),
                            _ => text,
                        };
                        if let Some(f) = after.filter(|_| !text.trim().is_empty()) {
                            f(crate::llm::engine_label(&engine), text.clone(), is_draft);
                        }
                        let mut done = json!({ "engine": engine, "text": text });
                        if is_draft {
                            done["draft"] = json!(true);
                        }
                        tx.send(event("done", done))
                    }
                    Err(_) if open.is_some() => tx.send(event("done", json!({ "engine": engine, "text": open.as_ref().map(|o| o.ask.clone()).unwrap_or_default() }))),
                    Err(e) => {
                        let msg = format!("模型沒有回答：{e}");
                        tx.send(event("error", json!({ "error": msg.lines().next().unwrap_or("").trim() })))
                    }
                };
            }
            _ = tx.closed() => finish(true),
        }
    });
    let s = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (Ok(e), rx)) });
    Sse::new(s).keep_alive(KeepAlive::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(role: &str, text: &str) -> Turn {
        Turn { role: role.into(), text: text.into() }
    }

    #[test]
    fn transcript_starts_and_ends_with_the_user() {
        let m = transcript(&[t("assistant", "嗨"), t("user", "你好"), t("assistant", "  "), t("assistant", "嗯"), t("user", "再說")]).unwrap();
        assert_eq!(m.len(), 3);
        assert_eq!(m[0].text(), "你好");
        assert_eq!(m[2].text(), "再說");
        assert!(transcript(&[t("user", "a"), t("assistant", "b")]).is_err());
        assert!(transcript(&[]).is_err());
        assert!(transcript(&[t("system", "x")]).is_err());
        assert!(transcript(&[t("user", &"字".repeat(MAX_CHARS + 1))]).is_err());
    }

    #[test]
    fn long_conversations_keep_the_newest_turns() {
        let turns: Vec<Turn> = (0..100).map(|i| t(if i % 2 == 0 { "user" } else { "assistant" }, &format!("{i}"))).collect::<Vec<_>>();
        let mut turns = turns;
        turns.push(t("user", "last"));
        let m = transcript(&turns).unwrap();
        assert!(m.len() <= MAX_TURNS);
        assert_eq!(m[0].role, lore_llm::Role::User);
        assert_eq!(m.last().unwrap().text(), "last");
    }

    #[test]
    fn the_profile_goes_into_the_prompt_as_labelled_lines() {
        let mut c = Character::builtin();
        c.name = "King".into();
        c.profile = crate::characters::Profile {
            background: "從北方的圖書館來，\n管理一座會說話的書架。".into(),
            speech_style: "慢條斯理".into(),
            catchphrases: vec!["嗯哼".into(), "".into()],
            call_user: "小鬼".into(),
            ..Default::default()
        };
        let s = system_prompt(&c);
        assert!(s.contains("角色設定：\n身分與背景：從北方的圖書館來， 管理一座會說話的書架。"), "{s}");
        assert!(s.contains("說話風格：慢條斯理") && s.contains("口頭禪：「嗯哼」") && s.contains("稱呼使用者：小鬼"));
        assert!(!s.contains("喜歡：") && !s.contains("和使用者的關係"), "empty fields leave no line");
        assert!(s.contains("根據「身分與背景」回答"));
        assert!(s.ends_with(BREVITY_RULE), "the brevity rule stays last");
        // without a profile: no 角色設定 block, still told not to answer with the name only
        let plain = system_prompt(&Character::builtin());
        assert!(!plain.contains("角色設定") && plain.contains("不要只重複名字") && plain.ends_with(BREVITY_RULE));
    }

    #[test]
    fn a_long_background_is_cut() {
        let mut c = Character::builtin();
        c.profile.background = "字".repeat(BACKGROUND_LIMIT + 500);
        let s = system_prompt(&c);
        assert!(s.contains(&format!("{}…", "字".repeat(BACKGROUND_LIMIT))));
        assert!(!s.contains(&"字".repeat(BACKGROUND_LIMIT + 1)));
    }

    #[test]
    fn examples_come_before_the_conversation_in_order() {
        use crate::characters::Example;
        let mut c = Character::builtin();
        c.profile.examples = (1..=6).map(|i| Example { user: format!("問{i}"), reply: format!("答{i}") }).collect();
        c.profile.examples.insert(0, Example { user: "沒有回答".into(), reply: " ".into() });
        let req = request(&c, transcript(&[t("user", "真的問題")]).unwrap());
        let texts: Vec<String> = req.messages.iter().map(|m| m.text().to_string()).collect();
        assert_eq!(texts, vec!["問1", "答1", "問2", "答2", "問3", "答3", "問4", "答4", "真的問題"]);
        assert_eq!(req.messages[1].role, lore_llm::Role::Assistant);
    }

    #[test]
    fn chat_selection_block_goes_before_the_new_message() {
        let m = transcript(&[t("user", "嗨"), t("assistant", "嗨。"), t("user", "這是什麼意思")]).unwrap();
        let sel = Selection { text: "注意力機制".into(), scope: "第 3 頁的條列".into(), context: "字".repeat(SELECTION_CONTEXT + 50) };
        let out = with_selection(m.clone(), Some(&sel));
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].text(), "嗨");
        let last = out[2].text();
        assert!(last.starts_with("他在第 3 頁的條列選取的文字：\n注意力機制\n\n附近的內容：\n"), "{last}");
        assert!(last.ends_with("…\n\n這是什麼意思") && !last.contains(&"字".repeat(SELECTION_CONTEXT + 1)), "context cut");
        // no selection, or an empty one: the transcript as it was
        let same = |o: &[Message]| o.iter().map(|x| x.text().to_string()).collect::<Vec<_>>();
        assert_eq!(same(&with_selection(m.clone(), None)), same(&m));
        assert_eq!(same(&with_selection(m.clone(), Some(&Selection { text: " ".into(), ..Default::default() }))), same(&m));
        assert_eq!(selection_block(&Selection { text: "softmax".into(), ..Default::default() }).unwrap(), "他選取的文字：\nsoftmax");
    }

    #[test]
    fn system_prompt_has_persona_name_and_rule() {
        let mut c = Character::builtin();
        c.persona = "你是一隻貓。".into();
        c.name = "小咪".into();
        let s = system_prompt(&c);
        assert!(s.starts_with("你是一隻貓。") && s.contains("小咪") && s.contains(BREVITY_RULE));
    }

    fn brief(rules: &str, message: &str) -> lore_shell::focus::Brief {
        lore_shell::focus::Brief { rules: rules.into(), message: message.into(), ..Default::default() }
    }

    fn lt(role: &str, text: &str) -> lore_shell::focus::Turn {
        lore_shell::focus::Turn { role: role.into(), text: text.into() }
    }

    #[test]
    fn app_request_plain_has_only_the_rules() {
        let mut c = Character::builtin();
        c.profile.examples = vec![crate::characters::Example { user: "問".into(), reply: "答".into() }];
        let req = app_request(&c, &brief("只翻譯。", "hello")).unwrap();
        assert_eq!(req.system, "只翻譯。");
        assert_eq!(req.messages.len(), 1, "no example turns");
        assert_eq!(req.messages[0].text(), "hello");
    }

    #[test]
    fn app_request_with_persona_has_no_brevity_rule() {
        let mut c = Character::builtin();
        c.persona = "你是一隻貓。".into();
        c.profile.examples = vec![crate::characters::Example { user: "問".into(), reply: "答".into() }];
        let mut b = brief("用三句話。", "hi");
        b.persona = true;
        let req = app_request(&c, &b).unwrap();
        assert!(req.system.starts_with("你是一隻貓。") && req.system.ends_with("\n\n用三句話。"), "{}", req.system);
        assert!(!req.system.contains(BREVITY_RULE));
        let texts: Vec<String> = req.messages.iter().map(|m| m.text().to_string()).collect();
        assert_eq!(texts, ["問", "答", "hi"]);
    }

    #[test]
    fn app_request_history_then_context_and_message() {
        let c = Character::builtin();
        let mut b = brief("r", "這段是什麼");
        b.context = "段落：abc".into();
        b.history = vec![lt("assistant", "開頭的助理"), lt("user", "  "), lt("system", "x"), lt("user", "舊問"), lt("assistant", &"字".repeat(MAX_CHARS + 50)), lt("user", "再問"), lt("assistant", "再答")];
        let req = app_request(&c, &b).unwrap();
        let texts: Vec<String> = req.messages.iter().map(|m| m.text().to_string()).collect();
        assert_eq!(texts.len(), 5);
        assert_eq!(texts[0], "舊問");
        assert_eq!(texts[1].chars().count(), MAX_CHARS + 1, "clipped with the cut mark");
        assert_eq!(texts[2], "再問");
        assert_eq!(texts[4], "段落：abc\n\n這段是什麼");
        // blank context: the message alone
        b.context = "  ".into();
        assert_eq!(app_request(&c, &b).unwrap().messages.last().unwrap().text(), "這段是什麼");
        // only the newest turns
        b.history = (0..100).map(|i| lt(if i % 2 == 0 { "user" } else { "assistant" }, &format!("{i}"))).collect();
        let req = app_request(&c, &b).unwrap();
        assert!(req.messages.len() <= MAX_TURNS + 1);
        assert_eq!(req.messages[0].role, lore_llm::Role::User);
    }

    #[test]
    fn app_request_needs_a_message() {
        let c = Character::builtin();
        assert_eq!(app_request(&c, &brief("r", "  ")).unwrap_err(), "沒有要回答的訊息");
    }
}
