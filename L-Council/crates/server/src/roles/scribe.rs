//! Package H: the scribe (`lc-scribe`): short items of what was said, not word for word, and the
//! contradictions it can point at (which two utterances); and, when the minutes have grown, the
//! tidying of them ([`Scribe::tidy`]): the older items folded into fewer lines, every seat reads the
//! minutes instead of the old utterances, so they must not grow without end.
//!
//! The scribe asks with its own seat's cloud model (`Role::cloud` of the seat of kind
//! [`RoleKind::Scribe`]), both for noting and for tidying.
//!
//! Frozen: the name [`ModelScribe`], [`ModelScribe::new`], and `impl lc_core::Scribe for ModelScribe`.

use crate::llm::{Ask, Models, task};
use async_trait::async_trait;
use lc_core::export::{CLOSING_MARK, closing_tail};
use lc_core::prompt::{UNVERIFIED_MARK, is_wrap_up};
use lc_core::record::minutes_tokens;
use lc_core::text::estimate_tokens;
use lc_core::{Cloud, Contradiction, Error, Meeting, MinuteItem, Minutes, Result, RoleKind, SEAT_ROOM, Scribe, ScribeOut, Utterance, UtteranceKind, MINUTES_TOKENS};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// How many of the earlier utterances the model is shown (the last ones) when the log is long.
const EARLIER: usize = 60;

/// The first line of a request that follows the author's wrap-up.
const WRAP_UP_LINE: &str = "〔作者要求收尾〕這一次照規則 8 寫收尾的清單，每一條都加上 closing: true。\n\n";

/// The line between what the model has already been told and what is new to it.
const NEW_MARK: &str = "=== 以下是新的發言，只整理這些 ===";

/// The newest items a tidying leaves as they are, at least.
const KEEP_AT_LEAST: usize = 3;

/// With fewer items than this there is nothing to fold.
const TIDY_FROM: usize = 4;

/// The most estimated tokens of older items one tidying request carries. The task may fall back to
/// the local model (24,000 for a request), and the estimate runs low for English, so a third.
const TIDY_ROOM: usize = SEAT_ROOM / 3;

const SYSTEM: &str = "你是會議的書記。作者和幾位專家正在討論一篇論文，你的工作是把新的發言整理成簡短的記錄。\n\
整理的規則：\n\
1. 不逐字記錄。每一條記錄只有一句話，寫下被主張或被決定的事，不寫誰打了招呼，也不寫客套話。\n\
2. 大約每三到六句發言記一條。沒有值得記的，就不要寫。\n\
3. 每一條記錄的 refs 列出它整理的是哪幾句發言，用發言前面的編號（#後面的數字），而且只能用新的發言的編號。\n\
4. 只有在兩句發言不可能同時為真的時候，才回報矛盾，用 a 和 b 寫出兩句發言的編號（至少一句是新的發言），note 用一句話說明矛盾在哪裡。\n\
5. 只是看法不同、補充、或是前後說法有程度差別，都不算矛盾。有疑問就不要回報，沒有矛盾時 contradictions 就是空的。\n\
6. 已經在記錄裡的項目不要重複寫。\n\
7. 用繁體中文寫，發言是別的語言也一樣；發言裡的術語、專有名詞照原樣寫，不要翻譯。\n\
8. 發言後面如果有「〔未查證的數字：…〕」，表示那句話裡的這些數字不在那位專家的資料裡，也沒有人查證過：從那句話記下來的主張，開頭用「未查證：」，不要當成已經確定的事寫。\n\
只回答 JSON：{\"items\": [{\"text\": 字串, \"refs\": [編號]}], \"contradictions\": [{\"a\": 編號, \"b\": 編號, \"note\": 字串}]}。";

/// What the scribe is told once in a meeting without a document, before the 議題 and the rules:
/// nothing is edited there, what the meeting leaves is the record.
const TALK_HEAD: &str = "你是會議的書記。作者和幾位專家正在討論作者定的議題，這場會議沒有要編輯的文件，會議留下來的就是你的記錄。你的工作是把新的發言整理成簡短、有用的記錄。\n";

/// The rules of [`TALK_HEAD`]'s scribe. The record keeps what the meeting concluded, decided and
/// left open apart from what was only said: a label opens each item, so the shape of the answer
/// ([`ScribeOut`]) is the same as with a paper. Only the author decides; one idea is noted once;
/// when the author asks to wrap up, the closing block restates everything (rule 8).
const TALK_RULES: &str = "整理的規則：\n\
1. 不逐字記錄。每一條記錄只有一句話，寫下被主張、被決定或還沒解決的事，不寫誰打了招呼，也不寫客套話。\n\
2. 每一條記錄的開頭用一個標籤，分清楚它是哪一種：\n\
「結論：」只記作者接受了或自己說出口的事：作者說好、接著用某位專家的主張，或他自己下了判斷。需要的時候在句子裡寫是誰的看法。專家說得一樣、但作者沒有表示的，不是結論，記成「想法：」；作者只是問的事（例如他問「分兩階段可以嗎？」）也不是結論，在有答案之前記成「未解：」；\n\
「決定：」只有作者拍板才算，例如作者說「就這樣」「好，用 A」「那就…」。專家說的不是決定；作者自己提出的做法或問題（「我想…，你們覺得這樣夠嗎？」）也不是決定，在有答案之前記成「未解：」或「想法：」；\n\
「待辦（誰）：」有人說了會去做、或必須先查清楚的事，括號裡寫誰來做；發言裡沒說是誰，就寫「待辦（沒說誰）：」，不要猜。還沒有答案的事實問題，如果有人說了要查，寫「待辦（搜尋人員）：」，沒有人說要查就寫「未解：」；\n\
「未解：」提出了、還沒有答案的問題；\n\
「想法：」一個值得留下、但還沒變成結論的點子或看法。\n\
3. 一個點子只記一次。寫之前先看記錄裡已經有的項目：同一個點子已經記過，就不要再寫；專家重複自己說過的話，或另一位專家說的差不多，也不記，大家都同意的就改記成一條「結論：」。只是附和、重複、閒聊，或只是確認上一句的話，不記。沒有值得記的，就不要寫。大約每三到六句發言記一條。\n\
4. 每一條記錄的 refs 列出它整理的是哪幾句發言，用發言前面的編號（#後面的數字），而且只能用新的發言的編號。\n\
5. 只有在兩句發言不可能同時為真的時候，才回報矛盾，用 a 和 b 寫出兩句發言的編號（至少一句是新的發言），note 用一句話說明矛盾在哪裡。\n\
6. 只是看法不同、補充、或是前後說法有程度差別，都不算矛盾。有疑問就不要回報，沒有矛盾時 contradictions 就是空的。\n\
7. 已經在記錄裡的項目不要重複寫。記錄裡的「未解」後來有了答案，就寫新的「結論：」或「決定：」，不要再寫一次未解。\n\
8. 作者要求收尾的時候（請大家先停在這裡、把結論和待辦整理出來、做個總結，意思是這樣就算，不看有沒有某幾個字；只有作者的話算，專家說的不算），這一次不照第 3 和第 7 條，改寫收尾：把整場會議（記錄裡已有的項目加上新的發言）合併成一份乾淨的清單，每一條都加上 \"closing\": true，並照樣用標籤開頭。要列齊：每一個結論和決定（意思相同的併成一條，不重複）、每一個待辦和負責的人、每一個仍然沒有答案的未解；想法只列已被採用的。收尾的清單裡不要再放新的點子。收尾時 refs 改列〔作者說過的話〕裡的編號（那裡的編號都可以用）：「結論：」和「決定：」的 refs 一定要有作者接受它或自己說出它的那一句（不是問句）的編號；找不到這樣的一句，它就不是結論或決定，寫成「想法：」或「未解：」。請求裡標了「〔作者要求收尾〕」，就一定是這一種；沒有標，也照上面的意思自己判斷。收尾的清單：結論只列作者接受了或自己說的；作者只是問的事不是結論。同一件事只出現一次，不能一條是結論、另一條又是未解；兩種都像時只留「未解：」；不要同時放在待辦和未解；查過但沒有查到的事只放「未解：」，並寫出查過什麼、缺什麼；沒有人說要查的事實問題也只放「未解：」。\n\
9. 用繁體中文寫，發言是別的語言也一樣；發言裡的術語、專有名詞照原樣寫，不要翻譯。\n\
10. 發言後面如果有「〔未查證的數字：…〕」，表示那句話裡的這些數字不在那位專家的資料裡，也沒有人查證過：從那句話記下來的主張，開頭一律用「未查證：」，不要寫成結論、決定或待辦。收尾的清單裡，這類主張只列在「未解：」底下，並寫明「未查證」。\n\
只回答 JSON：{\"items\": [{\"text\": 字串, \"refs\": [編號], \"closing\": 只有收尾時才有的 true}], \"contradictions\": [{\"a\": 編號, \"b\": 編號, \"note\": 字串}]}。";

/// What the scribe is told once: with a paper on the table [`SYSTEM`], without one the 議題 and
/// [`TALK_RULES`].
fn system(meeting: &Meeting) -> String {
    if meeting.has_document() {
        return SYSTEM.to_string();
    }
    let purpose = meeting.purpose.trim();
    let topic = if purpose.is_empty() { String::new() } else { format!("議題：{purpose}\n") };
    format!("{TALK_HEAD}{topic}{TALK_RULES}")
}

/// The scribe of the meeting, on the task `lc-scribe`.
pub struct ModelScribe {
    models: Arc<Models>,
}

impl ModelScribe {
    pub fn new(models: Arc<Models>) -> ModelScribe {
        ModelScribe { models }
    }
}

/// The shape of the answer the model is asked for. Without a document an item may also carry
/// `closing` (the author asked to wrap up, rule 8 of [`TALK_RULES`]); it is not required.
fn schema(talk: bool) -> Value {
    let mut schema = json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {"text": {"type": "string"}, "refs": {"type": "array", "items": {"type": "integer"}}},
                    "required": ["text", "refs"]
                }
            },
            "contradictions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {"a": {"type": "integer"}, "b": {"type": "integer"}, "note": {"type": "string"}},
                    "required": ["a", "b", "note"]
                }
            }
        },
        "required": ["items", "contradictions"]
    });
    if talk {
        schema["properties"]["items"]["items"]["properties"]["closing"] = json!({"type": "boolean"});
    }
    schema
}

/// One utterance as the model reads it: `#<seq>【<name>】<text>`. What is not a plain speech says so
/// inside the brackets (a paragraph moved to, a question to the search person, its answer).
fn line(meeting: &Meeting, u: &Utterance) -> String {
    let who = meeting.name_of(&u.seat);
    let label = match u.kind {
        UtteranceKind::Say => who,
        UtteranceKind::Focus if !meeting.has_document() => "作者現在看的地方".to_string(),
        UtteranceKind::Focus => "現在討論的段落".to_string(),
        UtteranceKind::Ask => format!("{who} 問搜尋人員"),
        UtteranceKind::Answer => format!("{who} 查到"),
    };
    format!("#{}【{}】{}", u.seq, label, u.text.trim())
}

/// The author's latest sentence among `new` asks to wrap up.
fn wrap_up_in(new: &[Utterance]) -> bool {
    new.iter().rev().find(|u| u.seat == lc_core::AUTHOR && u.kind == UtteranceKind::Say).is_some_and(|u| is_wrap_up(&u.text))
}

/// Characters of one of the author's sentences in the block of what he said.
const SAID_CHARS: usize = 60;

/// The block 〔作者說過的話〕 of a closing request: every sentence the author said in the meeting, short, with its number;
/// a question is marked (a question is never what he accepted). A conclusion or a decision of the closing may only
/// rest on a sentence of this block ([`clean`] checks the numbers the model cites).
fn authors_words(log: &[Utterance]) -> String {
    let mut s = String::from("〔作者說過的話〕結論、決定只能來自這一段裡作者同意或自己說的事，其他寫成「想法：」或「未解：」；每一條結論、決定的 refs 列它依據的那一句的編號\n");
    for u in log.iter().filter(|u| u.seat == lc_core::AUTHOR && u.kind == UtteranceKind::Say && !u.text.trim().is_empty()) {
        let text: String = u.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let cut: String = text.chars().take(SAID_CHARS).collect();
        let more = if text.chars().count() > SAID_CHARS { "…" } else { "" };
        let mark = if lc_core::prompt::asks(&u.text) { "（問句）" } else { "" };
        s.push_str(&format!("#{} {cut}{more}{mark}\n", u.seq));
    }
    s.push('\n');
    s
}

/// The request: the items already noted, the earlier utterances (the last [`EARLIER`]), a clear
/// mark, then the new ones.
fn request(meeting: &Meeting, log: &[Utterance], new: &[Utterance], minutes: &Minutes) -> Ask {
    let first_new = new.iter().map(|u| u.seq).min().unwrap_or(0);
    let new_seqs: HashSet<u64> = new.iter().map(|u| u.seq).collect();
    let earlier: Vec<&Utterance> = log.iter().filter(|u| u.seq < first_new && !new_seqs.contains(&u.seq)).collect();
    let earlier = &earlier[earlier.len().saturating_sub(EARLIER)..];

    let mut user = String::new();
    // the one place that decides it (`prompt::is_wrap_up`): the scribe is told, it does not judge it again
    if !meeting.has_document() && wrap_up_in(new) {
        user.push_str(WRAP_UP_LINE);
    }
    if !meeting.has_document() && wrap_up_in(new) {
        user.push_str(&authors_words(log));
    }
    user.push_str("〔記錄裡已經有的項目〕\n");
    if minutes.items.is_empty() {
        user.push_str("（還沒有）\n");
    }
    for it in &minutes.items {
        user.push_str(&format!("- {}\n", it.text.trim()));
    }
    user.push_str("\n〔先前的發言〕\n");
    if earlier.is_empty() {
        user.push_str("（沒有）\n");
    }
    for u in earlier {
        user.push_str(&line(meeting, u));
        user.push_str("\n\n");
    }
    user.push_str(&format!("\n{NEW_MARK}\n"));
    for u in new {
        user.push_str(&line(meeting, u));
        user.push_str("\n\n");
    }
    Ask::new(system(meeting), user.trim_end().to_string()).json(schema(!meeting.has_document()))
}

fn bad_answer() -> Error {
    Error::Unavailable("書記的回答格式不對，請再試一次。".into())
}

/// What the model said, cleaned: only items with text, pointing at new utterances; only
/// contradictions between two real utterances (one of them new) that the minutes do not hold yet.
/// Without a document (`talk`): an item the model marked `closing` opens with [`CLOSING_MARK`], and
/// an item whose text is exactly one the minutes (or the same answer) already hold is dropped.
fn clean(answer: &Value, log: &[Utterance], new: &[Utterance], minutes: &Minutes, talk: bool) -> Result<ScribeOut> {
    let items = answer["items"].as_array().ok_or_else(bad_answer)?;
    let found = answer["contradictions"].as_array().ok_or_else(bad_answer)?;
    let new_at: HashMap<u64, &str> = new.iter().map(|u| (u.seq, u.at.as_str())).collect();
    let in_log: HashSet<u64> = log.iter().map(|u| u.seq).collect();

    // a wrap-up restates the whole meeting, every item of it: when the author asked for one (the same
    // test the conductor used), or the model marked any item as closing, every labelled item (結論, 決定,
    // 待辦, 未解) is, so that the closing is one run however many the model forgot to mark (the export
    // keeps the last run only; an 想法 or an item without a label may stay as it is)
    let wrapped = new.iter().rev().find(|u| u.seat == lc_core::AUTHOR && u.kind == UtteranceKind::Say).is_some_and(|u| is_wrap_up(&u.text));
    let closes = talk && (wrapped || items.iter().any(|it| it["closing"].as_bool() == Some(true)));
    // the new utterances that hold numbers nobody checked (the desk marked them for this reading)
    let unverified: HashSet<u64> = new.iter().filter(|u| u.text.contains(UNVERIFIED_MARK)).map(|u| u.seq).collect();
    let mut out = ScribeOut::default();
    // The closing's conclusions are checked against the author's own sentences only when the model cites them at
    // all: a reply whose items cite no sentence of his did not follow the rule, and turning every conclusion into an
    // idea would leave him a closing with none. Then the labels stay and one warning says so.
    let cites_author = items.iter().any(|it| it["refs"].as_array().into_iter().flatten().filter_map(Value::as_u64).any(|r| accepted_by_author(log, r)));
    for it in items {
        let text = it["text"].as_str().map(str::trim).unwrap_or_default();
        if text.is_empty() {
            continue;
        }
        let labelled = ["結論", "決定", "待辦", "未解"].iter().any(|l| text.trim_start_matches(CLOSING_MARK).starts_with(l));
        let closing = talk && (it["closing"].as_bool() == Some(true) || (closes && labelled));
        let text = if closing && !text.starts_with(CLOSING_MARK) { format!("{CLOSING_MARK}{text}") } else { text.to_string() };
        // 整理 pressed again: the closing still at the end is not written a second time (an older one, with minutes
        // after it, does not count: the last closing restates the whole meeting)
        if closing && minutes.items[closing_tail(&minutes.items)..].iter().any(|i| i.text.trim() == text) {
            continue;
        }
        if talk && !closing && (minutes.items.iter().chain(&out.items).any(|i| i.text.trim() == text)) {
            continue;
        }
        // the closing restates the whole meeting: it may cite any utterance of it (the author's own words, above all);
        // every other item cites the new utterances only
        let mut refs: Vec<u64> = it["refs"].as_array().into_iter().flatten().filter_map(Value::as_u64).filter(|s| if closing { in_log.contains(s) } else { new_at.contains_key(s) }).collect();
        refs.sort_unstable();
        refs.dedup();
        // a conclusion or a decision of the closing needs the author: one of its refs is a sentence of his that is no
        // question and no wrap-up request. What no such sentence supports is the experts' idea, not a conclusion
        let text = if closing && cites_author && !refs.iter().any(|r| accepted_by_author(log, *r)) { as_idea(&text) } else { text };
        // what rests only on a statement with unchecked numbers is never a conclusion or a decision
        let text = if !closing && !refs.is_empty() && refs.iter().all(|r| unverified.contains(r)) { unchecked(&text) } else { text };
        if refs.is_empty() {
            refs = new.iter().map(|u| u.seq).collect();
            refs.sort_unstable();
            refs.dedup();
        }
        let at = refs.first().and_then(|s| new_at.get(s).copied().or_else(|| log.iter().find(|u| u.seq == *s).map(|u| u.at.as_str()))).unwrap_or_default().to_string();
        out.items.push(MinuteItem { at, text, refs });
    }
    if closes {
        out.items = one_matter_once(std::mem::take(&mut out.items));
    }

    let known = |a: u64, b: u64, list: &[Contradiction]| list.iter().any(|c| (c.a, c.b) == (a, b) || (c.a, c.b) == (b, a));
    for c in found {
        let (Some(x), Some(y)) = (c["a"].as_u64(), c["b"].as_u64()) else { continue };
        let note = c["note"].as_str().map(str::trim).unwrap_or_default();
        let (a, b) = (x.min(y), x.max(y));
        if a == b || note.is_empty() || !in_log.contains(&a) || !in_log.contains(&b) {
            continue;
        }
        if !new_at.contains_key(&a) && !new_at.contains_key(&b) {
            continue;
        }
        if known(a, b, &minutes.contradictions) || known(a, b, &out.contradictions) {
            continue;
        }
        out.contradictions.push(Contradiction { a, b, note: note.to_string() });
    }
    Ok(out)
}

/// Utterance `seq` is one the author said that can make a conclusion or a decision: his own sentence, not only a
/// question ([`only_asks`]), no request to wrap up.
fn accepted_by_author(log: &[Utterance], seq: u64) -> bool {
    log.iter().any(|u| u.seq == seq && u.seat == lc_core::AUTHOR && u.kind == UtteranceKind::Say && !only_asks(&u.text) && !is_wrap_up(&u.text))
}

/// The author's words hold nothing but questions. 「好，頁數我先記著，配分沒查到就算了。換資料：兩千張要怎麼寫？」 settles
/// two things before it asks: the real closing of 2026-12-07 cited it for a decision and a conclusion, and the test
/// of the whole utterance (`prompt::asks`: any ？ in it) turned both into ideas. A correction stays a question.
fn only_asks(text: &str) -> bool {
    use lc_core::prompt::{Kind, asks};
    if Kind::of(text) == Kind::Correction {
        return true;
    }
    // each sentence with the mark that ends it; a part too short to settle anything (「好。」) does not count
    let mut parts: Vec<&str> = text.split_inclusive(['。', '！', '!', '？', '?', '\n']).map(str::trim).collect();
    parts.retain(|p| p.chars().filter(|c| c.is_alphanumeric()).count() >= SETTLES_CHARS);
    parts.is_empty() || parts.iter().all(|p| asks(p))
}

/// A sentence of the author's with fewer letters than this settles nothing by itself.
const SETTLES_CHARS: usize = 4;

/// An item of the closing that is labelled 結論 or 決定 becomes 「想法：」 (it keeps the closing mark and its words).
fn as_idea(text: &str) -> String {
    let body = text.trim_start_matches(CLOSING_MARK);
    for label in ["結論：", "結論:", "決定：", "決定:"] {
        if let Some(rest) = body.strip_prefix(label) {
            return format!("{CLOSING_MARK}想法：{}", rest.trim_start());
        }
    }
    text.to_string()
}

/// The words of a closing item after its label, and how much the label settles: 未解 over 待辦 over 決定 over 結論 (an
/// item without a label of these counts 0).
fn closing_body(text: &str) -> (&str, u8) {
    let body = text.trim_start_matches(CLOSING_MARK).trim_start();
    for (label, rank) in [("未解", 4u8), ("待辦", 3), ("決定", 2), ("結論", 1)] {
        if let Some(rest) = body.strip_prefix(label) {
            // 「待辦（誰）：」: after the first colon
            if let Some(at) = rest.find(['：', ':']) {
                return (rest[at..].trim_start_matches(['：', ':']).trim(), rank);
            }
        }
    }
    (body, 0)
}

/// One matter once: a closing item whose words (after its label) are the same matter as an earlier closing item
/// ([`crate::desk::similar_question`]) is dropped; when the two are labelled differently the one that settles less is
/// kept (未解 over 待辦 over 決定 over 結論), in the place of the earlier one. Two items that cite different sentences
/// are two matters however alike their words are: the real closing of 2026-12-07 lost its to-do about one city's
/// tree count to the open question about another city's. A duplicate may stay; an item is never dropped for it.
fn one_matter_once(items: Vec<MinuteItem>) -> Vec<MinuteItem> {
    let mut kept: Vec<MinuteItem> = Vec::new();
    for it in items {
        if !it.text.starts_with(CLOSING_MARK) {
            kept.push(it);
            continue;
        }
        let (body, rank) = closing_body(&it.text);
        let same = kept.iter().position(|k| {
            k.text.starts_with(CLOSING_MARK) && {
                let (other, r) = closing_body(&k.text);
                r > 0 && rank > 0 && k.refs.iter().any(|r| it.refs.contains(r)) && crate::desk::similar_question(other, body)
            }
        });
        match same {
            Some(at) if rank > closing_body(&kept[at].text).1 => kept[at] = it,
            Some(_) => {}
            None => kept.push(it),
        }
    }
    kept
}

/// The text of an item that rests on unchecked numbers: 「結論：」 and 「決定：」 become 「未查證：」, an item
/// with no label gets 「未查證：」 in front of it; 「未解：」, 「待辦」 and 「想法：」 stay as they are (none of
/// them says it is settled).
fn unchecked(text: &str) -> String {
    const UNCHECKED: &str = "未查證：";
    if text.starts_with(UNCHECKED) || ["未解：", "未解:", "待辦", "想法：", "想法:"].iter().any(|l| text.starts_with(l)) {
        return text.to_string();
    }
    for label in ["結論：", "結論:", "決定：", "決定:"] {
        if let Some(rest) = text.strip_prefix(label) {
            return format!("{UNCHECKED}{}", rest.trim_start());
        }
    }
    format!("{UNCHECKED}{text}")
}

// ── tidying the minutes ────────────────────────────────

/// What a tidying may fold the older items into: together with [`tail_budget`], the compressed
/// model minutes land at 20% of [`MINUTES_TOKENS`].
fn tidy_budget() -> usize {
    MINUTES_TOKENS / 5 - tail_budget()
}

/// Token budget reserved for keeping the newest items verbatim during a 80% → 20% compression.
fn tail_budget() -> usize {
    MINUTES_TOKENS / 15
}

/// What one item takes in the minutes, counted as `record.rs` counts it.
fn item_tokens(i: &MinuteItem) -> usize {
    estimate_tokens(&i.text) + 2
}

/// The cloud model of the scribe's own seat, when the meeting has one.
fn cloud_of(meeting: &Meeting) -> Option<&Cloud> {
    meeting.seats.iter().find(|s| s.role.kind == RoleKind::Scribe).map(|s| &s.role.cloud)
}

/// The request goes to the scribe seat's model (a meeting without a scribe seat leaves it to the task).
fn asked(meeting: &Meeting, ask: Ask) -> Ask {
    match cloud_of(meeting) {
        Some(c) => ask.cloud(c),
        None => ask,
    }
}

/// How many of the newest items stay as they are: as many as fit in [`tail_budget`], at least
/// [`KEEP_AT_LEAST`].
fn newest_kept(items: &[MinuteItem]) -> usize {
    let (mut used, mut kept) = (0usize, 0usize);
    for i in items.iter().rev() {
        let t = item_tokens(i);
        if kept >= KEEP_AT_LEAST && used + t > tail_budget() {
            break;
        }
        used += t;
        kept += 1;
    }
    kept
}

/// How many of the older items one request carries: the oldest ones that fit [`TIDY_ROOM`], at
/// least one. The rest wait for the next tidying.
fn fits_one_request(old: &[MinuteItem]) -> usize {
    let (mut used, mut n) = (0usize, 0usize);
    for i in old {
        let t = item_tokens(i);
        if n >= 1 && used + t > TIDY_ROOM {
            break;
        }
        used += t;
        n += 1;
    }
    n
}

/// The first rule of a tidying. In a meeting without a document the record is what the meeting
/// leaves, so what it concluded, decided and left open (the labels of [`TALK_RULES`]) stays.
fn tidy_keep(talk: bool) -> &'static str {
    if talk {
        "每一行只有一句話，保留結論、決定、要做的事與誰來做、還沒有答案的問題、數字，以及是誰說的；行首的標籤（結論、決定、待辦、未解、想法）照留，一個未解的問題後來有了答案，只留有答案的那一條；開頭是「【整理】」的行照留，不要和別的行併在一起。"
    } else {
        "每一行只有一句話，保留被決定的事、數字，以及是誰說的。"
    }
}

fn tidy_system(talk: bool) -> String {
    format!(
        "你是會議的書記。會議的記錄已經很長，你的工作是把下面較舊的記錄整理成更少、更短的幾行。\n\
整理的規則：\n\
1. {}\n\
2. 只能用下面給的記錄，記錄裡沒有的事不要加。\n\
3. 意思相近或重複的記錄併成一行，照時間先後排。\n\
4. 所有的行加起來不超過 {} 個字（英文與數字，四個字元算一個字）。\n\
5. 每一行的 from 列出它整理的是哪幾條記錄，用記錄前面方括號裡的編號，只能用給的編號。\n\
6. 用繁體中文寫；記錄裡的術語、專有名詞照原樣寫，不要翻譯。\n\
只回答 JSON：{{\"lines\": [{{\"text\": 字串, \"from\": [編號]}}]}}。",
        tidy_keep(talk),
        tidy_budget()
    )
}

/// The shape of the answer to a tidying.
fn tidy_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "lines": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {"text": {"type": "string"}, "from": {"type": "array", "items": {"type": "integer"}}},
                    "required": ["text", "from"]
                }
            }
        },
        "required": ["lines"]
    })
}

/// The tidying request: the older items numbered `[1]`, `[2]`… (never `#`, which is an utterance).
fn tidy_request(meeting: &Meeting, old: &[MinuteItem]) -> Ask {
    let mut user = String::from("〔較舊的記錄〕\n");
    for (n, it) in old.iter().enumerate() {
        user.push_str(&format!("[{}] {}\n", n + 1, it.text.trim().replace('\n', " ")));
    }
    asked(meeting, Ask::new(tidy_system(!meeting.has_document()), user.trim_end().to_string()).json(tidy_schema()))
}

fn not_tidied() -> Error {
    Error::Unavailable("書記這次整理沒有成功，記錄保持原樣".into())
}

/// The lines of the answer as items standing for the older ones (`old` as numbered in the request).
/// Lines without text are dropped; a line's `refs` are those of the items its `from` names (a
/// number that is no item is ignored); an old item no line names goes to the first line, so no ref
/// is lost. `None` when no line is left.
fn fold(old: &[MinuteItem], answer: &Value) -> Option<Vec<MinuteItem>> {
    let mut lines: Vec<(String, BTreeSet<usize>)> = Vec::new();
    for l in answer["lines"].as_array()? {
        let text = l["text"].as_str().map(str::trim).unwrap_or_default();
        if text.is_empty() {
            continue;
        }
        let from = l["from"].as_array().into_iter().flatten().filter_map(Value::as_u64).filter(|n| (1..=old.len() as u64).contains(n)).map(|n| n as usize - 1).collect();
        lines.push((text.to_string(), from));
    }
    let named: HashSet<usize> = lines.iter().flat_map(|(_, from)| from.iter().copied()).collect();
    let first = lines.first_mut()?;
    first.1.extend((0..old.len()).filter(|n| !named.contains(n)));

    // the earliest date among the items (an item without a date does not count)
    let earliest = |from: &mut dyn Iterator<Item = usize>| from.map(|n| old[n].at.as_str()).filter(|a| !a.is_empty()).min().unwrap_or_default().to_string();
    // a line that names no item is dated from the start of what is folded
    let span_at = earliest(&mut (0..old.len()));
    Some(
        lines
            .into_iter()
            .map(|(text, from)| {
                let mut seen = HashSet::new();
                let refs = from.iter().flat_map(|&n| old[n].refs.iter().copied()).filter(|r| seen.insert(*r)).collect();
                let at = if from.is_empty() { span_at.clone() } else { earliest(&mut from.iter().copied()) };
                MinuteItem { at, text, refs }
            })
            .collect(),
    )
}

#[async_trait]
impl Scribe for ModelScribe {
    async fn note(&self, meeting: &Meeting, log: &[Utterance], new: &[Utterance], minutes: &Minutes) -> Result<ScribeOut> {
        if new.is_empty() {
            return Ok(ScribeOut::default());
        }
        let ask = asked(meeting, request(meeting, log, new, minutes));
        let answer = self.models.json(task::SCRIBE, &ask).await?;
        clean(&answer, log, new, minutes, !meeting.has_document())
    }

    /// The newest items stay (as many as fit in a quarter of what a seat reads of the minutes, at
    /// least three); the older ones go to the model in one call to be folded into fewer lines.
    /// Nothing is written: the caller stores what comes back. An answer that does not make the
    /// minutes shorter, or an answer that is empty or of the wrong shape, is an error
    /// ("書記這次整理沒有成功，記錄保持原樣", the conductor warns with it) and changes nothing.
    async fn tidy(&self, meeting: &Meeting, minutes: &Minutes) -> Result<Minutes> {
        if minutes.items.len() < TIDY_FROM {
            return Ok(minutes.clone());
        }
        let old_all = minutes.items.len() - newest_kept(&minutes.items);
        if old_all == 0 {
            return Ok(minutes.clone());
        }
        let sent = fits_one_request(&minutes.items[..old_all]);
        let answer = self.models.json(task::SCRIBE, &tidy_request(meeting, &minutes.items[..sent])).await?;
        let mut items = fold(&minutes.items[..sent], &answer).ok_or_else(not_tidied)?;
        items.extend_from_slice(&minutes.items[sent..]);
        let tidied = Minutes { items, ..minutes.clone() };
        // never a record with nothing in it where there were items (the caller stores what comes back)
        if tidied.items.is_empty() || minutes_tokens(&tidied) >= minutes_tokens(minutes) {
            return Err(not_tidied());
        }
        Ok(tidied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lc_core::sample;

    /// The sample meeting with twelve utterances (seq 1001 to 1012): the first six are read, the
    /// last six are new.
    fn setup() -> (Meeting, Vec<Utterance>, Vec<Utterance>) {
        let m = sample::meeting();
        let log = sample::log(&m, 12);
        let new = log[6..].to_vec();
        (m, log, new)
    }

    fn scribe(reply: &str) -> (Arc<Models>, ModelScribe) {
        let models = Arc::new(Models::scripted(&[(task::SCRIBE, &[reply][..])]));
        (models.clone(), ModelScribe::new(models))
    }

    // ── step 1 ─────────────────────────────────────────

    #[tokio::test]
    async fn nothing_new_means_no_call() {
        let (m, log, _) = setup();
        let (models, s) = scribe(r#"{"items":[{"text":"不該出現","refs":[1001]}],"contradictions":[]}"#);
        let out = s.note(&m, &log, &[], &Minutes::default()).await.unwrap();
        assert_eq!(out, ScribeOut::default());
        assert!(models.sent().is_empty(), "no new utterance, no model call");
    }

    #[tokio::test]
    async fn items_point_at_the_utterances_they_sum_up() {
        let (m, log, new) = setup();
        let reply = r#"{"items":[
            {"text":"  微氣候專家認為樹冠遮蔭是降溫的主因。 ","refs":[1010,1008,1008]},
            {"text":"設計方面只談到樹種的選擇。","refs":[1003]},
            {"text":"","refs":[1009]},
            {"text":"   ","refs":[1011]},
            {"text":"最後一輪沒有新的結論。","refs":[1012,1004]}
        ],"contradictions":[]}"#;
        let (models, s) = scribe(reply);
        let out = s.note(&m, &log, &new, &Minutes::default()).await.unwrap();

        assert_eq!(out.items.len(), 3, "an item without text is dropped");
        // refs keep only seqs of `new`, once each, in order; `at` is the `at` of the first one
        assert_eq!(out.items[0].text, "微氣候專家認為樹冠遮蔭是降溫的主因。");
        assert_eq!(out.items[0].refs, vec![1008, 1010]);
        assert_eq!(out.items[0].at, log[7].at);
        // no ref of `new` left: all of them
        assert_eq!(out.items[1].refs, new.iter().map(|u| u.seq).collect::<Vec<_>>());
        assert_eq!(out.items[1].at, new[0].at);
        assert_eq!(out.items[2].refs, vec![1012]);
        assert_eq!(out.items[2].at, log[11].at);
        assert!(out.contradictions.is_empty());
        assert_eq!(models.sent().len(), 1, "one call");
        assert_eq!(models.sent()[0].0, task::SCRIBE);
    }

    #[tokio::test]
    async fn the_request_marks_what_is_new() {
        let m = sample::meeting();
        let log = sample::log(&m, 100); // seq 1001 to 1100
        let new = log[90..].to_vec(); // 1091 to 1100
        let minutes = Minutes {
            items: vec![
                MinuteItem { at: log[0].at.clone(), text: "已經記下的第一條。".into(), refs: vec![1001] },
                MinuteItem { at: log[1].at.clone(), text: "已經記下的第二條。".into(), refs: vec![1002] },
            ],
            contradictions: vec![],
            upto: 1090,
        };
        let (models, s) = scribe(r#"{"items":[],"contradictions":[]}"#);
        s.note(&m, &log, &new, &minutes).await.unwrap();

        let sent = models.sent();
        let ask = &sent[0].1;
        assert!(ask.system.contains("書記") && ask.system.contains("逐字") && ask.system.contains("矛盾"));
        let schema = ask.schema.as_ref().expect("a JSON schema");
        assert_eq!(schema["properties"]["items"]["items"]["properties"]["refs"]["items"]["type"], "integer");
        assert!(schema["properties"]["contradictions"]["items"]["required"].as_array().unwrap().len() == 3);

        let user = &ask.user;
        // the minutes' items, text only
        assert!(user.contains("- 已經記下的第一條。") && user.contains("- 已經記下的第二條。"));
        assert!(!user.contains(&log[0].at));
        // one clear mark; earlier before it, new after it
        assert_eq!(user.matches(NEW_MARK).count(), 1);
        let (before, after) = user.split_once(NEW_MARK).unwrap();
        for u in &new {
            assert!(after.contains(&format!("#{}【", u.seq)), "new #{} after the mark", u.seq);
            assert!(!before.contains(&format!("#{}【", u.seq)), "new #{} not before the mark", u.seq);
        }
        // only the last 60 earlier ones: 1031 to 1090
        assert!(before.contains("#1031【") && before.contains("#1090【"));
        assert!(!before.contains("#1030【") && !before.contains("#1001【"));
        assert_eq!(before.matches("\n#").count() + usize::from(before.starts_with('#')), EARLIER);
        // the name is the seat's name, not its id; the author is 作者
        let said: Vec<&Utterance> = new.iter().filter(|u| u.kind == UtteranceKind::Say).collect();
        assert!(!said.is_empty());
        for u in said {
            assert!(after.contains(&format!("#{}【{}】{}", u.seq, m.name_of(&u.seat), u.text.trim())));
        }
        assert!(after.contains("【作者】") && after.contains("【微氣候】") && !after.contains("expert-1"));
        // a paragraph moved to is not signed with the author's name
        assert!(after.contains("#1091【現在討論的段落】"));
        // the text of an utterance is there
        assert!(after.contains(new[1].text.trim()));
    }

    // ── step 2 ─────────────────────────────────────────

    #[tokio::test]
    async fn a_contradiction_names_two_real_utterances() {
        let (m, log, new) = setup();
        // asked the wrong way round: `a` is made the earlier one; one old, one new
        let reply = r#"{"items":[],"contradictions":[
            {"a":1011,"b":1004,"note":" 前面說樹冠降溫，現在說沒有影響。 "},
            {"a":1008,"b":1012,"note":"兩句都是新的，也算。"}
        ]}"#;
        let (_, s) = scribe(reply);
        let out = s.note(&m, &log, &new, &Minutes::default()).await.unwrap();
        assert_eq!(
            out.contradictions,
            vec![
                Contradiction { a: 1004, b: 1011, note: "前面說樹冠降溫，現在說沒有影響。".into() },
                Contradiction { a: 1008, b: 1012, note: "兩句都是新的，也算。".into() },
            ]
        );
    }

    #[tokio::test]
    async fn a_made_up_number_is_dropped() {
        let (m, log, new) = setup();
        let reply = r#"{"items":[],"contradictions":[
            {"a":9999,"b":1011,"note":"沒有這句話。"},
            {"a":1004,"b":4242,"note":"也沒有這句話。"},
            {"a":1011,"b":1011,"note":"同一句不能自己矛盾。"},
            {"a":1002,"b":1004,"note":"兩句都是舊的，不是這次的。"},
            {"a":1005,"b":1012,"note":""},
            {"a":1005,"b":1012,"note":"   "},
            {"a":1005,"b":1012,"note":"這一條才是真的。"},
            {"a":1012,"b":1005,"note":"同一對，只留一次。"}
        ]}"#;
        let (_, s) = scribe(reply);
        let out = s.note(&m, &log, &new, &Minutes::default()).await.unwrap();
        assert_eq!(out.contradictions, vec![Contradiction { a: 1005, b: 1012, note: "這一條才是真的。".into() }]);
    }

    #[tokio::test]
    async fn a_contradiction_already_noted_is_not_repeated() {
        let (m, log, new) = setup();
        let minutes = Minutes {
            items: vec![],
            contradictions: vec![Contradiction { a: 1004, b: 1011, note: "先前記下的。".into() }],
            upto: 1006,
        };
        let reply = r#"{"items":[],"contradictions":[
            {"a":1004,"b":1011,"note":"又說了一次。"},
            {"a":1011,"b":1004,"note":"反過來又說了一次。"},
            {"a":1005,"b":1012,"note":"這一對是新的。"}
        ]}"#;
        let (_, s) = scribe(reply);
        let out = s.note(&m, &log, &new, &minutes).await.unwrap();
        assert_eq!(out.contradictions, vec![Contradiction { a: 1005, b: 1012, note: "這一對是新的。".into() }]);
    }

    #[tokio::test]
    async fn no_contradiction_is_an_empty_list() {
        let (m, log, new) = setup();
        let reply = r#"{"items":[{"text":"討論了行道樹的樹冠。","refs":[1007]}],"contradictions":[]}"#;
        let (_, s) = scribe(reply);
        let out = s.note(&m, &log, &new, &Minutes::default()).await.unwrap();
        assert!(out.contradictions.is_empty());
        assert_eq!(out.items.len(), 1);
    }

    // ── step 3 ─────────────────────────────────────────

    #[tokio::test]
    async fn a_model_that_cannot_run_is_an_error() {
        let (m, log, new) = setup();
        let minutes = Minutes::default();

        // a machine without models
        let s = ModelScribe::new(Arc::new(Models::scripted(&[])));
        assert!(matches!(s.note(&m, &log, &new, &minutes).await, Err(Error::Unavailable(_))));

        // an answer that is not JSON at all
        let (_, s) = scribe("今天沒有什麼要記的。");
        assert!(matches!(s.note(&m, &log, &new, &minutes).await, Err(Error::Unavailable(_))));

        // JSON, but not the schema
        for bad in [r#"{"items":"一條","contradictions":[]}"#, r#"{"items":[]}"#, r#"[]"#, r#"{"items":[{"refs":[1007]}],"contradictions":[]}"#] {
            let (_, s) = scribe(bad);
            assert!(s.note(&m, &log, &new, &minutes).await.is_err(), "{bad}");
        }
    }

    // ── tidying ────────────────────────────────────────

    /// The text of minute `n`: it takes 40 estimated tokens in the minutes (37 characters, the
    /// number, and the two the minutes add), so what stays and what is folded can be counted by hand.
    fn text_of(n: usize) -> String {
        format!("{n:02}{}", "樹".repeat(37))
    }

    /// Minute `n`: refs `[2n, 2n+1]`, a time that grows with `n`.
    fn minute(n: usize) -> MinuteItem {
        MinuteItem { at: format!("2026-12-05T09:{:02}:00Z", n % 60), text: text_of(n), refs: vec![2 * n as u64, 2 * n as u64 + 1] }
    }

    /// `n` minutes of 40 tokens each, one contradiction, read up to 77.
    fn minutes_of(n: usize) -> Minutes {
        Minutes { items: (1..=n).map(minute).collect(), contradictions: vec![Contradiction { a: 3, b: 9, note: "留著".into() }], upto: 77 }
    }

    /// The answer of a tidying: lines of `(text, from)`.
    fn lines(l: &[(&str, &[u64])]) -> String {
        json!({"lines": l.iter().map(|(t, f)| json!({"text": t, "from": f})).collect::<Vec<_>>()}).to_string()
    }

    const NOT_TIDIED: &str = "書記這次整理沒有成功，記錄保持原樣";

    fn is_not_tidied(e: &Error) -> bool {
        matches!(e, Error::Unavailable(t) if t == NOT_TIDIED)
    }

    // ── step 1 ─────────────────────────────────────────

    #[tokio::test]
    async fn tidying_folds_the_older_items_and_keeps_the_newest() {
        let m = sample::meeting();
        let minutes = minutes_of(32); // 32 x 40 = 1,280 tokens: tidying is due
        assert!(lc_core::record::tidy_due(&minutes));
        // a quarter of 1,500 is 375: nine items of 40 fit, so items 1 to 23 are folded
        let reply = lines(&[
            ("樹冠遮蔭是降溫的主因，作者同意。", &[1, 2, 3, 4, 5, 6, 7, 8]),
            ("設計談了樹種與間距。", &[9, 10, 11, 12, 13, 14, 15, 16]),
            ("後來確認量測站的位置。", &[17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29]),
        ]);
        let (models, s) = scribe(&reply);
        let out = s.tidy(&m, &minutes).await.unwrap();

        assert_eq!(out.items.len(), 3 + 3);
        assert_eq!(&out.items[3..], &minutes.items[29..], "the newest three stay as they are");
        assert_eq!(out.items[0].text, "樹冠遮蔭是降溫的主因，作者同意。");
        // a folded line has the refs of the items it names, and the earliest time of them
        assert_eq!(out.items[0].refs, (2..=17).collect::<Vec<u64>>());
        assert_eq!(out.items[0].at, minutes.items[0].at);
        assert_eq!(out.items[1].refs, (18..=33).collect::<Vec<u64>>());
        assert_eq!(out.items[1].at, minutes.items[8].at);
        assert_eq!(out.items[2].refs, (34..=59).collect::<Vec<u64>>());
        assert_eq!(out.items[2].at, minutes.items[16].at);
        // the contradictions and what the scribe has read stay
        assert_eq!((out.contradictions.clone(), out.upto), (minutes.contradictions.clone(), 77));
        assert!(minutes_tokens(&out) < minutes_tokens(&minutes) && minutes_tokens(&out) <= MINUTES_TOKENS / 5, "{}", minutes_tokens(&out));
        assert!(!lc_core::record::tidy_due(&out));

        // one call; the request has the older items, numbered, and none of the newest
        let sent = models.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, task::SCRIBE);
        let ask = &sent[0].1;
        assert!(ask.system.contains("書記") && ask.system.contains(&tidy_budget().to_string()) && ask.system.contains("from"));
        let schema = ask.schema.as_ref().expect("a JSON schema");
        assert_eq!(schema["properties"]["lines"]["items"]["properties"]["from"]["items"]["type"], "integer");
        assert!(ask.user.contains(&format!("[1] {}", text_of(1))) && ask.user.contains(&format!("[29] {}", text_of(29))));
        assert!(!ask.user.contains(&text_of(30)) && !ask.user.contains(&text_of(32)));
        assert_eq!(ask.user.lines().filter(|l| l.starts_with('[')).count(), 29);
        // an item's number is never mistaken for an utterance (`#<seq>`), and its refs are not sent
        assert!(!ask.user.contains('#') && !ask.user.contains("1001"));
        assert!(!ask.user.contains(&minutes.items[0].at));
    }

    #[tokio::test]
    async fn the_newest_three_stay_even_when_they_are_long() {
        let m = sample::meeting();
        let big = |n: u64| MinuteItem { at: format!("2026-12-05T09:0{n}:00Z"), text: "長".repeat(298), refs: vec![n] };
        let minutes = Minutes { items: (1..=6).map(big).collect(), contradictions: vec![], upto: 9 };
        // each takes 300, more than a quarter of what a seat reads: the newest three stay anyway
        let (models, s) = scribe(&lines(&[("前三條合起來是一句。", &[1, 2, 3])]));
        let out = s.tidy(&m, &minutes).await.unwrap();
        assert_eq!(out.items.len(), 1 + 3);
        assert_eq!(&out.items[1..], &minutes.items[3..]);
        assert_eq!(out.items[0].refs, vec![1, 2, 3]);
        assert_eq!(models.sent().len(), 1);
        assert!(models.sent()[0].1.user.contains(&minutes.items[2].text) && !models.sent()[0].1.user.contains("[4]"));
    }

    #[tokio::test]
    async fn a_few_items_are_left_alone() {
        let m = sample::meeting();
        let (models, s) = scribe(&lines(&[("不該出現。", &[1])]));
        // fewer than four items: nothing to fold, however long they are
        let three = Minutes { items: (1..=3).map(|n| MinuteItem { text: "長".repeat(2000), ..minute(n) }).collect(), contradictions: vec![], upto: 5 };
        for minutes in [Minutes::default(), minutes_of(1), minutes_of(3), three] {
            assert_eq!(s.tidy(&m, &minutes).await.unwrap(), minutes);
        }
        // four items: three stay (exceeding tail_budget), so the oldest one is folded
        let four = minutes_of(4);
        let out = s.tidy(&m, &four).await.unwrap();
        assert_eq!((out.items.len(), models.sent().len()), (1 + 3, 1));
        assert_eq!(out.items[0].refs, four.items[0].refs);
    }

    // ── step 2 ─────────────────────────────────────────

    #[tokio::test]
    async fn every_ref_survives_tidying() {
        let m = sample::meeting();
        let mut minutes = minutes_of(9); // three stay, items 1 to 6 are folded
        minutes.items[1].refs = vec![3, 4]; // item 2 shares the ref 3 with item 1 [2, 3]
        minutes.items[2].at = String::new(); // item 3 has no time
        let old_refs: HashSet<u64> = minutes.items[..6].iter().flat_map(|i| i.refs.clone()).collect();

        // line 1 names 2 and 1 (twice); line 2 has no text and names 3; line 3 names 5, a
        // number that is no item (99) and 0; items 4 and 6 are named by nobody
        let reply = lines(&[("一二合併。", &[2, 1, 1]), ("", &[3]), ("第五條的整理。", &[5, 99, 0])]);
        let (_, s) = scribe(&reply);
        let out = s.tidy(&m, &minutes).await.unwrap();

        assert_eq!(out.items.len(), 2 + 3, "the empty line is dropped");
        assert_eq!(out.items[0].text, "一二合併。");
        // items 3, 4 and 6 went to the first line; refs in item order, none twice
        assert_eq!(out.items[0].refs, vec![2, 3, 4, 6, 7, 8, 9, 12, 13]);
        // the earliest time, an item without one is not the earliest
        assert_eq!(out.items[0].at, minutes.items[0].at);
        assert_eq!((out.items[1].text.as_str(), out.items[1].refs.clone(), out.items[1].at.clone()), ("第五條的整理。", vec![10, 11], minutes.items[4].at.clone()));
        let kept: HashSet<u64> = out.items[..2].iter().flat_map(|i| i.refs.clone()).collect();
        assert_eq!(kept, old_refs, "no ref of an older item is lost");

        // a line that names no item is kept, with no refs and the time the folded part begins
        let reply = lines(&[("全部整理成一句。", &[1, 2, 3, 4, 5, 6]), ("沒有編號的一句。", &[77])]);
        let (_, s) = scribe(&reply);
        let out = s.tidy(&m, &minutes).await.unwrap();
        assert_eq!(out.items.len(), 2 + 3);
        assert_eq!(out.items[0].refs, vec![2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13]);
        assert_eq!((out.items[1].refs.clone(), out.items[1].at.clone()), (vec![], minutes.items[0].at.clone()));

        // one line that names nothing at all stands for all of them
        let (_, s) = scribe(&lines(&[("什麼都沒有指。", &[])]));
        let out = s.tidy(&m, &minutes).await.unwrap();
        assert_eq!(out.items.len(), 1 + 3);
        assert_eq!(out.items[0].refs, vec![2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13]);
        assert_eq!(out.items[0].at, minutes.items[0].at);
    }

    // ── step 3 ─────────────────────────────────────────

    #[tokio::test]
    async fn a_tidy_that_is_not_shorter_changes_nothing() {
        let m = sample::meeting();
        let minutes = minutes_of(6); // 240 tokens; three stay; items 1 to 3 (120 tokens) are folded
        let before = minutes.clone();

        // longer than what it replaces, and exactly as long: neither is a tidying
        let long = "長".repeat(200);
        let same = "同".repeat(118); // 118 + 2 = 120
        for reply in [lines(&[(&long, &[1]), (&long, &[2]), (&long, &[3])]), lines(&[(&same, &[1, 2, 3])])] {
            let (models, s) = scribe(&reply);
            let err = s.tidy(&m, &minutes).await.unwrap_err();
            assert!(is_not_tidied(&err), "{err:?}");
            assert_eq!(models.sent().len(), 1);
        }
        // one token less is
        let less = "短".repeat(117);
        let (_, s) = scribe(&lines(&[(&less, &[1, 2, 3])]));
        assert_eq!(minutes_tokens(&s.tidy(&m, &minutes).await.unwrap()), minutes_tokens(&minutes) - 1);

        // an answer with no usable line
        for reply in [r#"{"lines":[]}"#.to_string(), lines(&[("   ", &[1]), ("", &[2, 3])])] {
            let (_, s) = scribe(&reply);
            let err = s.tidy(&m, &minutes).await.unwrap_err();
            assert!(is_not_tidied(&err), "{reply}: {err:?}");
        }
        assert_eq!(minutes, before, "nothing changed");

        // a model that fails: its own error passes on, not ours
        let s = ModelScribe::new(Arc::new(Models::scripted(&[])));
        let err = s.tidy(&m, &minutes).await.unwrap_err();
        assert!(matches!(&err, Error::Unavailable(t) if t.contains("lc-scribe")) && !is_not_tidied(&err), "{err:?}");
        let (_, s) = scribe("今天沒有什麼要整理的。");
        let err = s.tidy(&m, &minutes).await.unwrap_err();
        assert!(matches!(err, Error::Unavailable(_)) && !is_not_tidied(&err));
    }

    #[tokio::test]
    async fn a_huge_minutes_is_tidied_in_pieces_that_fit() {
        let m = sample::meeting();
        let minutes = minutes_of(600); // 24,000 tokens: far more than one request may carry
        let first_200: Vec<u64> = (1..=200).collect();
        let (models, s) = scribe(&lines(&[("前兩百條的整理。", first_200.as_slice())]));
        let out = s.tidy(&m, &minutes).await.unwrap();

        let ask = &models.sent()[0].1;
        assert_eq!(ask.user.lines().filter(|l| l.starts_with('[')).count(), 200, "the oldest that fit");
        // the room of a request of the local model, with the estimate running a quarter low
        assert!((estimate_tokens(&ask.system) + estimate_tokens(&ask.user)) * 5 / 4 + 2000 + 500 <= lc_core::SEAT_ROOM);
        // the rest of the older items waits for the next tidying, in place
        assert_eq!(out.items.len(), 1 + 400);
        assert_eq!(&out.items[1..], &minutes.items[200..]);
        assert_eq!(out.items[0].refs, (2..=401).collect::<Vec<u64>>());
        assert!(minutes_tokens(&out) < minutes_tokens(&minutes));
    }

    // ── step 4 ─────────────────────────────────────────

    #[tokio::test]
    async fn the_scribe_asks_with_its_seat_s_model() {
        let (mut m, log, new) = setup();
        let own = Cloud { model: "opus".into(), effort: "medium".into() };
        for seat in &mut m.seats {
            // every other seat has a model of its own, so that the scribe's is the only right one
            seat.role.cloud = if seat.role.kind == RoleKind::Scribe { own.clone() } else { Cloud { model: "haiku".into(), effort: "low".into() } };
        }
        let note_reply = r#"{"items":[{"text":"談了樹冠。","refs":[1007]}],"contradictions":[]}"#;
        let tidy_reply = lines(&[("前三條。", &[1, 2, 3])]);
        let models = Arc::new(Models::scripted(&[(task::SCRIBE, &[note_reply, tidy_reply.as_str()][..])]));
        let s = ModelScribe::new(models.clone());
        s.note(&m, &log, &new, &Minutes::default()).await.unwrap();
        s.tidy(&m, &minutes_of(12)).await.unwrap();
        let sent = models.sent();
        assert_eq!(sent.len(), 2);
        assert!(sent[0].1.schema.as_ref().is_some_and(|s| s["properties"].get("items").is_some()), "the first is the note");
        assert!(sent[1].1.schema.as_ref().is_some_and(|s| s["properties"].get("lines").is_some()), "the second is the tidying");
        assert_eq!(sent.iter().map(|(_, a)| a.cloud.clone()).collect::<Vec<_>>(), vec![Some(own.clone()), Some(own)]);

        // a meeting without a scribe seat leaves the model to the task
        m.seats.retain(|s| s.role.kind != RoleKind::Scribe);
        let models = Arc::new(Models::scripted(&[(task::SCRIBE, &[note_reply, tidy_reply.as_str()][..])]));
        let s = ModelScribe::new(models.clone());
        s.note(&m, &log, &new, &Minutes::default()).await.unwrap();
        s.tidy(&m, &minutes_of(12)).await.unwrap();
        assert_eq!(models.sent().iter().map(|(_, a)| a.cloud.clone()).collect::<Vec<_>>(), vec![None, None]);
    }

    // ── a meeting without a document ───────────────────

    /// Words that would tell the model there is a paper on the table.
    const PAPER_WORDS: [&str; 4] = ["論文", "段落", "一篇", "畫面"];

    /// A few utterances of the sample meeting without a document (seq 1001 to 1005), the third a
    /// move of the author's place.
    fn talk_log(m: &Meeting) -> Vec<Utterance> {
        let at = |seq: u64, seat: &str, kind: UtteranceKind, text: &str| Utterance { seq, at: format!("2026-12-06T09:{:02}:00Z", seq % 60), ..Utterance::new(seat, kind, text) };
        vec![
            at(1001, "author", UtteranceKind::Say, "先把十份的量測方法差在哪整理出來。"),
            at(1002, "expert-1", UtteranceKind::Say, "樹冠覆蓋率有的用空照，有的用現場調查，要先分開。"),
            at(1003, "author", UtteranceKind::Focus, "議題"),
            at(1004, "author", UtteranceKind::Say, "好，下週前我先把空照那幾份列成一張表。"),
            at(1005, "expert-2", UtteranceKind::Say, &format!("{}還沒有人回答：路面溫度是用哪一種感測器量的？", m.name_of("expert-2"))),
        ]
    }

    #[tokio::test]
    async fn a_meeting_without_a_document_notes_conclusions_decisions_and_open_questions() {
        let m = sample::talk();
        let log = talk_log(&m);
        let new = log[1..].to_vec();
        let (models, s) = scribe(r#"{"items":[{"text":"待辦（作者）：把空照那幾份列成一張表。","refs":[1004]}],"contradictions":[]}"#);
        let out = s.note(&m, &log, &new, &Minutes::default()).await.unwrap();
        // the shape of the answer is the one a paper has
        assert_eq!(out.items.len(), 1);
        assert_eq!((out.items[0].text.as_str(), out.items[0].refs.clone()), ("待辦（作者）：把空照那幾份列成一張表。", vec![1004]));

        let sent = models.sent();
        assert_eq!(sent.len(), 1);
        let ask = &sent[0].1;
        // the 議題 in full, and nothing speaks of a paper, of a paragraph or of a screen
        assert!(ask.system.contains(&format!("議題：{}", m.purpose)), "{}", ask.system);
        for words in PAPER_WORDS {
            assert!(!ask.system.contains(words) && !ask.user.contains(words), "the request says {words}");
        }
        // what is kept apart: conclusions, decisions, things to do and who, open questions, ideas; still tidied
        for want in ["結論：", "決定：", "待辦（誰）：", "沒說誰", "不要猜", "未解：", "想法：", "不逐字記錄", "不記", "矛盾", "refs"] {
            assert!(ask.system.contains(want), "system lacks {want}");
        }
        let schema = ask.schema.as_ref().expect("a JSON schema");
        assert_eq!(schema["required"], json!(["items", "contradictions"]));
        assert_eq!(schema["properties"]["items"]["items"]["required"], json!(["text", "refs"]));
        // the moved place is not a paragraph; the rest of the request is as with a paper
        assert!(ask.user.contains("#1003【作者現在看的地方】議題"), "{}", ask.user);
        assert!(ask.user.contains("#1005【") && ask.user.contains(NEW_MARK) && ask.user.contains("#1001【作者】"));

        // a meeting with no 議題 written has no empty line for it; one about a paper keeps its words
        let blank = Meeting { purpose: "  ".into(), ..m.clone() };
        assert!(!system(&blank).contains("議題："));
        let paper = sample::meeting();
        assert_eq!(system(&paper), SYSTEM);
    }

    #[tokio::test]
    async fn a_meeting_without_a_document_tidies_what_was_decided_and_left_open() {
        let m = sample::talk();
        let minutes = minutes_of(32);
        let reply = lines(&[("結論：樹冠遮蔭是降溫的主因。", &[1, 2, 3, 4, 5, 6, 7, 8]), ("待辦（作者）：列出量測方法的差別。", &[9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23])]);
        let (models, s) = scribe(&reply);
        let out = s.tidy(&m, &minutes).await.unwrap();
        // folded as with a paper: the newest three stay, every ref survives
        assert_eq!((out.items.len(), out.items[0].text.as_str()), (2 + 3, "結論：樹冠遮蔭是降溫的主因。"));
        assert_eq!(out.items[1].refs, (18..=47).collect::<Vec<u64>>());

        let ask = &models.sent()[0].1;
        let budget = tidy_budget().to_string();
        for want in ["結論、決定、待辦、未解、想法", "還沒有答案的問題", "誰來做", budget.as_str()] {
            assert!(ask.system.contains(want), "system lacks {want}");
        }
        assert!(PAPER_WORDS.iter().all(|w| !ask.system.contains(w) && !ask.user.contains(w)));
        // a meeting about a paper keeps its own first rule
        let (models, s) = scribe(&reply);
        s.tidy(&sample::meeting(), &minutes).await.unwrap();
        let system = &models.sent()[0].1.system;
        assert!(system.contains("1. 每一行只有一句話，保留被決定的事、數字，以及是誰說的。\n") && !system.contains("未解"), "{system}");
    }

    #[tokio::test]
    async fn a_tidy_that_returns_nothing_keeps_the_record_and_says_so() {
        let m = sample::talk();
        // a short record (< TIDY_FROM) is given back as it is, without a call
        let short = minutes_of(3);
        let (models, s) = scribe(r#"{"lines":[]}"#);
        assert_eq!(s.tidy(&m, &short).await.unwrap(), short);
        assert!(models.sent().is_empty());
        // a record with something to fold
        for n in [12usize] {
            let minutes = minutes_of(n);
            let before = minutes.clone();
            for reply in [r#"{"lines":[]}"#.to_string(), lines(&[("", &[1]), ("  ", &[2])])] {
                let (models, s) = scribe(&reply);
                let err = s.tidy(&m, &minutes).await.unwrap_err();
                assert!(is_not_tidied(&err), "{n} items, {reply}: {err:?}");
                assert_eq!(models.sent().len(), 1);
            }
            // the answer of the other branch, one without `lines`, one of the wrong shape: the model layer
            // refuses it, still an error and no record
            for reply in [r#"{"items":[],"contradictions":[]}"#, r#"{}"#, r#"{"lines":"沒有"}"#] {
                let (_, s) = scribe(reply);
                assert!(s.tidy(&m, &minutes).await.is_err(), "{reply}");
            }
            // a reply that is no JSON at all is the model's own error; either way no record comes back
            let (_, s) = scribe("今天沒有什麼要整理的。");
            assert!(s.tidy(&m, &minutes).await.is_err());
            assert_eq!(minutes, before, "the record is as it was");
        }
        // what the conductor warns with: one line that says the record stays
        assert_eq!(NOT_TIDIED, "書記這次整理沒有成功，記錄保持原樣");
    }

    // ── what the author asked of the minutes ───────────

    #[tokio::test]
    async fn the_authors_own_proposal_is_not_a_decision() {
        let m = sample::talk();
        let at = |seq: u64, seat: &str, text: &str| Utterance { seq, at: format!("2026-12-06T09:{:02}:00Z", seq % 60), ..Utterance::new(seat, UtteranceKind::Say, text) };
        let log = vec![at(1001, "author", "評估我想把分割好不好，跟對健康判讀有沒有幫助分開看。你們覺得這樣夠嗎？"), at(1002, "expert-1", "夠，不過要另外留一個行政區當沒看過的測試。"), at(1003, "author", "好，就這樣。")];
        let (models, s) = scribe(r#"{"items":[{"text":"未解：作者想把分割與健康判讀分開評估，專家還沒有答覆。","refs":[1001]},{"text":"決定：分開評估。","refs":[1003]}],"contradictions":[]}"#);
        let out = s.note(&m, &log, &log, &Minutes::default()).await.unwrap();
        assert_eq!(out.items.len(), 2, "the labels the model wrote are kept as they are");
        let system = &models.sent()[0].1.system;
        // only the author decides; his own proposal or question is not a decision, it is open (or an idea)
        for want in ["只有作者拍板才算", "專家說的不是決定", "自己提出的做法或問題", "也不是決定", "在有答案之前記成「未解：」或「想法：」"] {
            assert!(system.contains(want), "system lacks {want}: {system}");
        }
        // what a conclusion is: only what the author accepted or said himself; a question of his is not one
        for want in ["作者接受了或自己說出口", "作者說好、接著用", "作者只是問的事", "分兩階段可以嗎", "是誰的看法"] {
            assert!(system.contains(want), "system lacks {want}");
        }
        // things to do and who; a lookup that was promised
        for want in ["待辦（沒說誰）", "待辦（搜尋人員）", "沒有人說要查就寫「未解：」"] {
            assert!(system.contains(want), "system lacks {want}");
        }
        // the author's proposal is in what the model reads, named as the author's
        assert!(models.sent()[0].1.user.contains("#1001【作者】評估我想把分割好不好"));
        // a meeting about a paper is told none of it
        assert!(!SYSTEM.contains("拍板"));
    }

    #[tokio::test]
    async fn one_idea_is_noted_once() {
        let m = sample::talk();
        let log = talk_log(&m);
        let new = log[1..].to_vec();
        let minutes = Minutes { items: vec![MinuteItem { at: log[0].at.clone(), text: "想法：評估改用空間交叉驗證。".into(), refs: vec![1001] }], contradictions: vec![], upto: 1001 };
        // the model repeats a line the record holds, and writes one line twice
        let (models, s) = scribe(
            r#"{"items":[
            {"text":"想法：評估改用空間交叉驗證。","refs":[1002]},
            {"text":"想法：留一個行政區當測試。","refs":[1002]},
            {"text":"想法：留一個行政區當測試。","refs":[1004]},
            {"text":"結論：空照與現場調查要分開。","refs":[1002]}
        ],"contradictions":[]}"#,
        );
        let out = s.note(&m, &log, &new, &minutes).await.unwrap();
        let texts: Vec<&str> = out.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["想法：留一個行政區當測試。", "結論：空照與現場調查要分開。"]);
        // the model is told: the same idea once, a seat repeating itself or another seat saying the same adds nothing
        let ask = &models.sent()[0].1;
        for want in ["一個點子只記一次", "已經記過，就不要再寫", "專家重複自己說過的話", "另一位專家說的差不多", "改記成一條「結論：」"] {
            assert!(ask.system.contains(want), "system lacks {want}");
        }
        // and shown what the record holds
        assert!(ask.user.contains("- 想法：評估改用空間交叉驗證。"));
    }

    #[tokio::test]
    async fn a_request_to_wrap_up_asks_for_conclusions_things_to_do_and_open_questions() {
        let m = sample::talk();
        let at = |seq: u64, seat: &str, text: &str| Utterance { seq, at: format!("2026-12-06T09:{:02}:00Z", seq % 60), ..Utterance::new(seat, UtteranceKind::Say, text) };
        let log = vec![at(1000, "author", "好，空照和現場調查就先分開。"), at(1001, "expert-1", "空照和現場調查要先分開。"), at(1002, "author", "先到這裡，把結論和待辦整理出來。"), at(1003, "expert-1", "好。")];
        let new = log[2..].to_vec();
        let minutes = Minutes {
            items: vec![
                MinuteItem { at: log[1].at.clone(), text: "結論：空照和現場調查要先分開。".into(), refs: vec![1001] },
                MinuteItem { at: log[1].at.clone(), text: "未解：路面溫度用哪一種感測器量。".into(), refs: vec![1001] },
            ],
            contradictions: vec![],
            upto: 1001,
        };
        let reply = r#"{"items":[
            {"text":"結論：空照和現場調查要先分開。","refs":[1000],"closing":true},
            {"text":"【整理】待辦（作者）：把空照那幾份列成一張表。","refs":[1002],"closing":true},
            {"text":"未解：路面溫度用哪一種感測器量。","refs":[1003],"closing":true},
            {"text":"想法：另一個點子。","refs":[1003]}
        ],"contradictions":[]}"#;
        let (models, s) = scribe(reply);
        let out = s.note(&m, &log, &new, &minutes).await.unwrap();
        // every closing item opens with the mark once; the label stays after it; an item the model did not mark is as it was
        let texts: Vec<&str> = out.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["【整理】結論：空照和現場調查要先分開。", "【整理】待辦（作者）：把空照那幾份列成一張表。", "【整理】未解：路面溫度用哪一種感測器量。", "想法：另一個點子。"]);
        // a closing item may cite any sentence of the meeting (here the author's own, which is what makes it a conclusion)
        assert_eq!(out.items[0].refs, vec![1000]);
        // the request carries what the author said, short, each with its number, to cite from
        let user = &models.sent()[0].1.user;
        assert!(user.contains("〔作者說過的話〕") && user.contains("#1000 好，空照和現場調查就先分開。") && user.contains("#1002 先到這裡"), "{user}");

        let ask = &models.sent()[0].1;
        // the model judges from the sentence; the code holds no list of words
        for want in ["作者要求收尾", "意思是這樣就算，不看有沒有某幾個字", "只有作者的話算", "\"closing\": true"] {
            assert!(ask.system.contains(want), "system lacks {want}");
        }
        // what the closing must hold: every conclusion and decision once, every thing to do with its owner, every open question
        for want in ["每一個結論和決定（意思相同的併成一條，不重複）", "每一個待辦和負責的人", "每一個仍然沒有答案的未解"] {
            assert!(ask.system.contains(want), "system lacks {want}");
        }
        let schema = ask.schema.as_ref().expect("a JSON schema");
        assert_eq!(schema["properties"]["items"]["items"]["properties"]["closing"]["type"], "boolean");
        assert_eq!(schema["properties"]["items"]["items"]["required"], json!(["text", "refs"]), "closing is never required");
        // the wrap-up request itself and the whole record are what the model reads
        assert!(ask.user.contains("#1002【作者】先到這裡，把結論和待辦整理出來。") && ask.user.contains("- 結論：空照和現場調查要先分開。"));

        // with a paper on the table there is no closing: the mark is not added and the schema has no such field
        let paper = sample::meeting();
        let (models, s) = scribe(r#"{"items":[{"text":"結論：不加。","refs":[1008],"closing":true}],"contradictions":[]}"#);
        let plog = sample::log(&paper, 12);
        let pnew = plog[6..].to_vec();
        let out = s.note(&paper, &plog, &pnew, &Minutes::default()).await.unwrap();
        assert_eq!(out.items[0].text, "結論：不加。");
        assert!(models.sent()[0].1.schema.as_ref().unwrap()["properties"]["items"]["items"]["properties"].get("closing").is_none());
    }

    fn said(seq: u64, seat: &str, text: &str) -> Utterance {
        Utterance { seq, at: format!("2026-12-06T09:{:02}:00Z", seq % 60), ..Utterance::new(seat, UtteranceKind::Say, text) }
    }

    #[tokio::test]
    async fn the_scribe_is_told_which_claims_are_unverified() {
        let m = sample::talk();
        let marked = format!("一年期至多 30 頁。 {UNVERIFIED_MARK}30 頁〕");
        let log = vec![said(1001, "author", "方法一節要幾頁？"), said(1002, "expert-1", &marked)];
        let (models, s) = scribe(r#"{"items":[],"contradictions":[]}"#);
        s.note(&m, &log, &log, &Minutes::default()).await.unwrap();
        let ask = &models.sent()[0].1;
        // the rules say what the mark means and what never to do with such a line; the utterance is shown with it
        for want in ["〔未查證的數字：…〕", "開頭一律用「未查證：」", "不要寫成結論、決定或待辦", "只列在「未解：」底下"] {
            assert!(ask.system.contains(want), "system lacks {want}");
        }
        assert!(ask.user.contains(&format!("#1002【")) && ask.user.contains(&marked), "{}", ask.user);
        // a meeting about a paper is told what to do with the mark too (rule 8 of its own rules)
        assert!(SYSTEM.contains("〔未查證的數字：…〕") && SYSTEM.contains("未查證："));
    }

    #[tokio::test]
    async fn an_unverified_claim_is_never_a_conclusion() {
        let m = sample::talk();
        let marked = format!("一年期至多 30 頁。 {UNVERIFIED_MARK}30 頁〕");
        let log = vec![said(1001, "author", "好。"), said(1002, "expert-1", &marked), said(1003, "expert-2", "樹冠比樹種重要。")];
        let reply = r#"{"items":[
            {"text":"結論：一年期至多 30 頁。","refs":[1002]},
            {"text":"決定：一年期用 30 頁。","refs":[1002]},
            {"text":"一年期至多 30 頁。","refs":[1002]},
            {"text":"未解：一年期的頁數上限。","refs":[1002]},
            {"text":"待辦（搜尋人員）：查頁數上限。","refs":[1002]},
            {"text":"結論：頁數與樹冠都要看。","refs":[1002,1003]},
            {"text":"結論：樹冠比樹種重要。","refs":[1003]}
        ],"contradictions":[]}"#;
        let (_m, s) = scribe(reply);
        let out = s.note(&m, &log, &log[1..], &Minutes::default()).await.unwrap();
        let texts: Vec<&str> = out.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "未查證：一年期至多 30 頁。",
                "未查證：一年期用 30 頁。",
                "未查證：一年期至多 30 頁。",
                "未解：一年期的頁數上限。",
                "待辦（搜尋人員）：查頁數上限。",
                // one line that also rests on a checked sentence is the model's to word
                "結論：頁數與樹冠都要看。",
                "結論：樹冠比樹種重要。",
            ]
        );
        // one that is already worded as unchecked is not changed again
        assert_eq!(unchecked("未查證：甲。"), "未查證：甲。");
    }

    #[tokio::test]
    async fn a_wrap_up_sentence_is_flagged_in_the_request_and_every_labelled_item_closes() {
        let m = sample::talk();
        let log = vec![said(1000, "author", "好，那就分開。"), said(1001, "expert-1", "空照和現場調查要先分開。"), said(1002, "author", "好，先到這裡，把結論和待辦整理出來。")];
        // the model marked nothing: the sentence is a wrap-up all the same, so the list is one run
        let reply = r#"{"items":[
            {"text":"結論：空照和現場調查要分開。","refs":[1000]},
            {"text":"想法：另一個點子。","refs":[1001]},
            {"text":"待辦（作者）：列表。","refs":[1002]},
            {"text":"未解：感測器。","refs":[1001]}
        ],"contradictions":[]}"#;
        let (models, s) = scribe(reply);
        let out = s.note(&m, &log, &log, &Minutes::default()).await.unwrap();
        let texts: Vec<&str> = out.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["【整理】結論：空照和現場調查要分開。", "想法：另一個點子。", "【整理】待辦（作者）：列表。", "【整理】未解：感測器。"]);
        assert!(models.sent()[0].1.user.starts_with(WRAP_UP_LINE), "{}", models.sent()[0].1.user);
        // an ordinary sentence is asked as before, and a paper meeting never gets the line
        let (models, s) = scribe(r#"{"items":[],"contradictions":[]}"#);
        let plain = vec![said(1001, "author", "樹冠怎麼量？")];
        s.note(&m, &plain, &plain, &Minutes::default()).await.unwrap();
        assert!(models.sent()[0].1.user.starts_with("〔記錄裡已經有的項目〕"));
    }

    #[test]
    fn the_closing_rules_say_one_matter_once_and_what_is_a_conclusion() {
        let rules = TALK_RULES;
        for want in ["同一件事只出現一次", "不要同時放在待辦和未解", "查過但沒有查到的事只放「未解：」", "寫出查過什麼、缺什麼", "結論只列作者接受了或自己說的", "作者只是問的事不是結論"] {
            assert!(rules.contains(want), "rules lack {want}");
        }
    }

    /// A closing whose items cite none of the author's sentences did not follow the citing rule: its labels stay (a
    /// closing with every conclusion turned into an idea would be worse than one that may hold an expert's claim).
    #[tokio::test]
    async fn a_closing_that_cites_none_of_the_authors_sentences_keeps_its_labels() {
        let m = sample::talk();
        let log = vec![
            said(1001, "author", "頁數我先記著。"),
            said(1002, "expert-1", "兩千張標註不算異常。"),
            said(1003, "author", "好，先到這裡，把結論和待辦整理出來。"),
        ];
        let reply = r#"{"items":[
            {"text":"結論：研究方法沒有單獨的頁數上限。","refs":[]},
            {"text":"結論：約兩千張標註不算異常。","refs":[1002]},
            {"text":"待辦（作者）：確認頁數。","refs":[]}
        ],"contradictions":[]}"#;
        let (_, s) = scribe(reply);
        let out = s.note(&m, &log, &log[2..], &Minutes::default()).await.unwrap();
        let texts: Vec<&str> = out.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["【整理】結論：研究方法沒有單獨的頁數上限。", "【整理】結論：約兩千張標註不算異常。", "【整理】待辦（作者）：確認頁數。"]);
    }

    /// 整理 pressed again wrote the same closing a second time, and the minutes showed every decision twice.
    #[tokio::test]
    async fn a_second_wrap_up_does_not_repeat_the_closing() {
        let m = sample::talk();
        let log = vec![said(1001, "author", "頁數我先記著。"), said(1002, "author", "好，先到這裡，把結論和待辦整理出來。")];
        let reply = r#"{"items":[{"text":"待辦（作者）：確認頁數。","refs":[1001]}],"contradictions":[]}"#;
        let (_, s) = scribe(reply);
        let mut minutes = Minutes { items: s.note(&m, &log, &log[1..], &Minutes::default()).await.unwrap().items, ..Default::default() };
        assert_eq!(minutes.items.len(), 1);
        assert!(s.note(&m, &log, &log[1..], &minutes).await.unwrap().items.is_empty(), "the same closing again");
        // minutes written since: the new closing restates the whole meeting
        minutes.items.push(MinuteItem { at: String::new(), text: "結論：後來說的。".into(), refs: vec![1001] });
        assert_eq!(s.note(&m, &log, &log[1..], &minutes).await.unwrap().items.len(), 1);
    }

    /// The author's sentence that settles something and then asks about something else still accepts what it settles;
    /// two items alike in words that cite different sentences are both kept (the real closing of 2026-12-07).
    #[tokio::test]
    async fn a_sentence_that_settles_and_then_asks_still_accepts_and_two_cities_are_two_matters() {
        let m = sample::talk();
        let log = vec![
            said(1001, "author", "好，頁數我先記著，配分沒查到就算了。換資料：有標記的影像只有兩千張，方法裡要怎麼寫才站得住？"),
            said(1002, "author", "甲市公開的行道樹清冊大概有幾棵樹？"),
            said(1003, "author", "乙市公開的行道樹資料大概有幾棵樹？"),
            said(1004, "author", "方法一節就定四小節，就這樣寫。"),
            said(1005, "author", "好，先到這裡，把結論和待辦整理出來。"),
        ];
        let reply = r#"{"items":[
            {"text":"決定：審查配分百分比沒查到，作者決定不再查。","refs":[1001],"closing":true},
            {"text":"決定：方法一節定為四小節。","refs":[1004],"closing":true},
            {"text":"結論：甲市的樹很多。","refs":[1002],"closing":true},
            {"text":"待辦（搜尋人員）：查甲市公開行道樹清冊的棵數，目前還沒有結果。","refs":[1002],"closing":true},
            {"text":"未解：乙市公開行道樹的總棵數沒有答案，缺公開行道樹清冊或年度統計的棵數。","refs":[1003],"closing":true}
        ],"contradictions":[]}"#;
        let (_, s) = scribe(reply);
        let out = s.note(&m, &log, &log[4..], &Minutes::default()).await.unwrap();
        let texts: Vec<&str> = out.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "【整理】決定：審查配分百分比沒查到，作者決定不再查。",
                "【整理】決定：方法一節定為四小節。",
                "【整理】想法：甲市的樹很多。",
                "【整理】待辦（搜尋人員）：查甲市公開行道樹清冊的棵數，目前還沒有結果。",
                "【整理】未解：乙市公開行道樹的總棵數沒有答案，缺公開行道樹清冊或年度統計的棵數。",
            ]
        );
        assert!(only_asks("不是這個意思。我是問審查委員會先看哪一個指標，不是問全部。") && only_asks("好。那第三年呢？") && !only_asks("頁數我先記著。"));
    }

    /// The real closing of 2026-12-06 had five conclusions of which one was the author's. Now a 結論 or 決定 of the closing
    /// needs a ref that is a sentence of the author's own (not a question, not the wrap-up request); the rest become 想法.
    #[tokio::test]
    async fn a_conclusion_nobody_but_experts_said_is_not_a_conclusion() {
        let m = sample::talk();
        let log = vec![
            said(1001, "author", "頁數我先記著。"),
            said(1002, "expert-1", "兩千張標註不算異常，可以用預訓練編碼器微調。"),
            said(1003, "author", "分兩階段可以嗎？"),
            said(1004, "expert-2", "可以，分兩階段。"),
            said(1005, "author", "配分沒查到就算了。"),
            said(1006, "author", "好，先到這裡，把結論和待辦整理出來。"),
        ];
        let reply = r#"{"items":[
            {"text":"結論：研究方法沒有單獨的頁數上限。","refs":[1001]},
            {"text":"結論：約兩千張標註不算異常，用預訓練編碼器微調。","refs":[1002]},
            {"text":"結論：研究方法分兩階段。","refs":[1003,1004]},
            {"text":"決定：審查配分不再查。","refs":[1005,1006]},
            {"text":"決定：只靠請求收尾的那句話。","refs":[1006]},
            {"text":"結論：沒有任何依據。","refs":[]},
            {"text":"待辦（作者）：確認頁數。","refs":[]},
            {"text":"未解：兩千張還要補多少張。","refs":[1002]}
        ],"contradictions":[]}"#;
        let (_, s) = scribe(reply);
        let out = s.note(&m, &log, &log[5..], &Minutes::default()).await.unwrap();
        let texts: Vec<&str> = out.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                // the author said it (a sentence of his, no question): stays
                "【整理】結論：研究方法沒有單獨的頁數上限。",
                // only an expert said it
                "【整理】想法：約兩千張標註不算異常，用預訓練編碼器微調。",
                // the author only asked, an expert answered
                "【整理】想法：研究方法分兩階段。",
                // his own sentence among the refs
                "【整理】決定：審查配分不再查。",
                // the request to wrap up is not what he decided
                "【整理】想法：只靠請求收尾的那句話。",
                "【整理】想法：沒有任何依據。",
                "【整理】待辦（作者）：確認頁數。",
                "【整理】未解：兩千張還要補多少張。",
            ]
        );
        // the closing's refs are the ones the model cited, none is invented for a conclusion
        assert_eq!(out.items[0].refs, vec![1001]);
        // the rule is in the rules, and the block of the author's words marks the questions
        let (models, s) = scribe(r#"{"items":[],"contradictions":[]}"#);
        s.note(&m, &log, &log[5..], &Minutes::default()).await.unwrap();
        let ask = &models.sent()[0].1;
        assert!(ask.system.contains("「結論：」和「決定：」的 refs 一定要有作者接受它或自己說出它的那一句"), "{}", ask.system);
        let block = &ask.user[ask.user.find("〔作者說過的話〕").unwrap()..ask.user.find("〔記錄裡已經有的項目〕").unwrap()];
        assert!(block.contains("#1003 分兩階段可以嗎？（問句）") && block.contains("#1001 頁數我先記著。\n") && !block.contains("#1002") && !block.contains("#1004"), "only the author's sentences: {block}");
        assert!(ask.user.contains("結論、決定只能來自這一段裡作者同意或自己說的事，其他寫成「想法：」或「未解：」"));
        // an ordinary reading has no such block and no relabelling
        let (models, s) = scribe(r#"{"items":[{"text":"結論：專家說的。","refs":[1002]}],"contradictions":[]}"#);
        let out = s.note(&m, &log, &log[1..2], &Minutes::default()).await.unwrap();
        assert_eq!(out.items[0].text, "結論：專家說的。");
        assert!(!models.sent()[0].1.user.contains("〔作者說過的話〕"));
    }

    /// One matter once: of two closing items about the same thing the one that settles less is kept (未解 over 待辦 over 結論).
    #[tokio::test]
    async fn a_matter_is_in_the_closing_once() {
        let m = sample::talk();
        let log = vec![said(1001, "author", "好，兩千張的標註就先這樣。"), said(1002, "author", "好，先到這裡，把結論和待辦整理出來。")];
        let reply = r#"{"items":[
            {"text":"結論：兩千張標註不算異常，用預訓練編碼器微調。","refs":[1001]},
            {"text":"未解：兩千張標註不算異常，還要補多少張沒有答案。","refs":[1001]},
            {"text":"待辦（搜尋人員）：查台北市公開行道樹清冊的總樹數與格式。","refs":[]},
            {"text":"未解：台北市公開行道樹清冊的總樹數與格式沒有查到。","refs":[]},
            {"text":"結論：台北市公開行道樹清冊的總樹數與格式還沒有查到，先不寫。","refs":[1001]},
            {"text":"結論：資料小節第一段先交代來源與授權。","refs":[1001]},
            {"text":"想法：用修剪紀錄當對照。","refs":[]}
        ],"contradictions":[]}"#;
        let (_, s) = scribe(reply);
        let out = s.note(&m, &log, &log, &Minutes::default()).await.unwrap();
        let texts: Vec<&str> = out.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                // the first was a conclusion, the second is the same matter as an open question: the open one stays, in its place
                "【整理】未解：兩千張標註不算異常，還要補多少張沒有答案。",
                // a thing to do and an open question about the same matter: the open one
                "【整理】未解：台北市公開行道樹清冊的總樹數與格式沒有查到。",
                "【整理】結論：資料小節第一段先交代來源與授權。",
                // an 想法 the model did not mark is as it was
                "想法：用修剪紀錄當對照。",
            ]
        );
        // only the closing is judged: the items of an ordinary reading are left to the model
        let (_, s) = scribe(r#"{"items":[{"text":"想法：兩千張標註不算異常，用預訓練編碼器微調。","refs":[1001]},{"text":"想法：兩千張標註不算異常，用預訓練編碼器微調嗎。","refs":[1001]}],"contradictions":[]}"#);
        let out = s.note(&m, &log, &log[..1], &Minutes::default()).await.unwrap();
        assert_eq!(out.items.len(), 2);
    }
}
