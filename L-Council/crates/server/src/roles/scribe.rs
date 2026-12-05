//! Package H: the scribe (`lc-scribe`): short items of what was said, not word for word, and the
//! contradictions it can point at (which two utterances).
//!
//! Frozen: the name [`ModelScribe`], [`ModelScribe::new`], and `impl lc_core::Scribe for ModelScribe`.

use crate::llm::{Ask, Models, task};
use async_trait::async_trait;
use lc_core::{Contradiction, Error, Meeting, MinuteItem, Minutes, Result, Scribe, ScribeOut, Utterance, UtteranceKind};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// How many of the earlier utterances the model is shown (the last ones) when the log is long.
const EARLIER: usize = 60;

/// The line between what the model has already been told and what is new to it.
const NEW_MARK: &str = "=== 以下是新的發言，只整理這些 ===";

const SYSTEM: &str = "你是會議的書記。作者和幾位專家正在討論一篇論文，你的工作是把新的發言整理成簡短的記錄。\n\
整理的規則：\n\
1. 不逐字記錄。每一條記錄只有一句話，寫下被主張或被決定的事，不寫誰打了招呼，也不寫客套話。\n\
2. 大約每三到六句發言記一條。沒有值得記的，就不要寫。\n\
3. 每一條記錄的 refs 列出它整理的是哪幾句發言，用發言前面的編號（#後面的數字），而且只能用新的發言的編號。\n\
4. 只有在兩句發言不可能同時為真的時候，才回報矛盾，用 a 和 b 寫出兩句發言的編號（至少一句是新的發言），note 用一句話說明矛盾在哪裡。\n\
5. 只是看法不同、補充、或是前後說法有程度差別，都不算矛盾。有疑問就不要回報，沒有矛盾時 contradictions 就是空的。\n\
6. 已經在記錄裡的項目不要重複寫。\n\
只回答 JSON：{\"items\": [{\"text\": 字串, \"refs\": [編號]}], \"contradictions\": [{\"a\": 編號, \"b\": 編號, \"note\": 字串}]}。";

/// The scribe of the meeting, on the task `lc-scribe`.
pub struct ModelScribe {
    models: Arc<Models>,
}

impl ModelScribe {
    pub fn new(models: Arc<Models>) -> ModelScribe {
        ModelScribe { models }
    }
}

/// The shape of the answer the model is asked for.
fn schema() -> Value {
    json!({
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
    })
}

/// One utterance as the model reads it: `#<seq>【<name>】<text>`. What is not a plain speech says so
/// inside the brackets (a paragraph moved to, a question to the search person, its answer).
fn line(meeting: &Meeting, u: &Utterance) -> String {
    let who = meeting.name_of(&u.seat);
    let label = match u.kind {
        UtteranceKind::Say => who,
        UtteranceKind::Focus => "現在討論的段落".to_string(),
        UtteranceKind::Ask => format!("{who} 問搜尋人員"),
        UtteranceKind::Answer => format!("{who} 查到"),
    };
    format!("#{}【{}】{}", u.seq, label, u.text.trim())
}

/// The request: the items already noted, the earlier utterances (the last [`EARLIER`]), a clear
/// mark, then the new ones.
fn request(meeting: &Meeting, log: &[Utterance], new: &[Utterance], minutes: &Minutes) -> Ask {
    let first_new = new.iter().map(|u| u.seq).min().unwrap_or(0);
    let new_seqs: HashSet<u64> = new.iter().map(|u| u.seq).collect();
    let earlier: Vec<&Utterance> = log.iter().filter(|u| u.seq < first_new && !new_seqs.contains(&u.seq)).collect();
    let earlier = &earlier[earlier.len().saturating_sub(EARLIER)..];

    let mut user = String::from("〔記錄裡已經有的項目〕\n");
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
    Ask::new(SYSTEM, user.trim_end().to_string()).json(schema())
}

fn bad_answer() -> Error {
    Error::Unavailable("書記的回答格式不對，請再試一次。".into())
}

/// What the model said, cleaned: only items with text, pointing at new utterances; only
/// contradictions between two real utterances (one of them new) that the minutes do not hold yet.
fn clean(answer: &Value, log: &[Utterance], new: &[Utterance], minutes: &Minutes) -> Result<ScribeOut> {
    let items = answer["items"].as_array().ok_or_else(bad_answer)?;
    let found = answer["contradictions"].as_array().ok_or_else(bad_answer)?;
    let new_at: HashMap<u64, &str> = new.iter().map(|u| (u.seq, u.at.as_str())).collect();
    let in_log: HashSet<u64> = log.iter().map(|u| u.seq).collect();

    let mut out = ScribeOut::default();
    for it in items {
        let text = it["text"].as_str().map(str::trim).unwrap_or_default();
        if text.is_empty() {
            continue;
        }
        let mut refs: Vec<u64> = it["refs"].as_array().into_iter().flatten().filter_map(Value::as_u64).filter(|s| new_at.contains_key(s)).collect();
        refs.sort_unstable();
        refs.dedup();
        if refs.is_empty() {
            refs = new.iter().map(|u| u.seq).collect();
            refs.sort_unstable();
            refs.dedup();
        }
        let at = refs.first().and_then(|s| new_at.get(s)).copied().unwrap_or_default().to_string();
        out.items.push(MinuteItem { at, text: text.to_string(), refs });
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

#[async_trait]
impl Scribe for ModelScribe {
    async fn note(&self, meeting: &Meeting, log: &[Utterance], new: &[Utterance], minutes: &Minutes) -> Result<ScribeOut> {
        if new.is_empty() {
            return Ok(ScribeOut::default());
        }
        let answer = self.models.json(task::SCRIBE, &request(meeting, log, new, minutes)).await?;
        clean(&answer, log, new, minutes)
    }
    async fn tidy(&self, _meeting: &Meeting, _minutes: &Minutes) -> Result<Minutes> {
        // a stand-in until the package that owns this file builds it
        Err(lc_core::Error::Unavailable("書記還不會整理記錄".into()))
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
}
