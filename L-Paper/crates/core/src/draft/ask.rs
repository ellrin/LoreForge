//! The questions the author is asked besides 為什麼 ([`super::rules`]): the take-home message
//! settled before planning, what the words they typed on a question are, and the check that keeps
//! options out which would defeat their own paper.

use crate::compose::{json_array, json_object, json_string, Prompt};
use crate::draft::prompts::{json_bool, json_in, json_int, TW};
use crate::draft::rules::{Basis, Why, WhyOption, DEPENDS, NOT_A_REASON};
use serde::Deserialize;
use serde_json::{json, Value};

pub const TAKEAWAY_TASK: &str = "pc-draft-takeaway";
pub const REPLY_TASK: &str = "pc-draft-reply";
pub const CHECK_TASK: &str = "pc-draft-why-check";

/// The anchor of the take-home question: it hangs on no paragraph.
pub const TAKEAWAY_ANCHOR: &str = "takeaway";
const TAKEAWAY_ASK: &str = "讀者看完這篇，你最希望他們帶走哪一句？\n不論選哪個，主要比較仍放在 Results 最前面。";
/// The words of every question to the author: lab words and translated jargon made the first ones unreadable to them.
pub(crate) const PLAIN: &str = "Words: everyday Traditional Chinese that a clinician reads once and understands. Name models, groups and measures the way the paper does (its words are listed with the record); \
never the lab's word, a word listed as odd, the name of a stage or protocol step, or translated machine-learning jargon: say what the thing does (學到的特徵 rather than 表徵, what the model had seen before, what it learned to look for, \
the cut-off chosen beforehand, before the test set was opened). No coined terms, no literary or boastful phrases. Model, dataset and metric names stay in English.";

/// The take-home question, its first line saying which study: the author has several and asked "哪批病人".
pub fn takeaway_question(study: &str) -> String {
    format!("這篇研究：{}\n{TAKEAWAY_ASK}", study.split_whitespace().collect::<Vec<_>>().join(" "))
}
const RECOMMENDED: &str = "（建議）";

/// What the planner and the writers of Discussion, Conclusion and Abstract are told; `results`:
/// the line for a Results paragraph, which only gets it as context. Empty without a message.
pub fn takeaway_line(takeaway: &str, results: bool) -> String {
    let t = takeaway.trim();
    if t.is_empty() {
        String::new()
    } else if results {
        format!("\nContext only, never state it in Results. The author's take-home message: {t}\n")
    } else {
        format!("\nThe take-home message the author chose (serve it; it adds no fact, never claim more than the record supports): {t}\n")
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Takeaway {
    pub text: String,
    pub support: String,
    pub risk: String,
}

impl Takeaway {
    /// The option the author reads; the sentence is its first line ([`sentence`]).
    pub fn shown(&self, recommended: bool) -> String {
        let one = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        format!("{}{}\n根據：{}\n風險：{}", one(&self.text), if recommended { RECOMMENDED } else { "" }, one(&self.support), one(&self.risk))
    }
}

/// The sentence of a take-home option.
pub fn sentence(option: &str) -> &str {
    let first = option.lines().next().unwrap_or("").trim();
    first.strip_suffix(RECOMMENDED).unwrap_or(first).trim()
}

/// `card` = the confirmed card's writer block, `own` = what the author typed, `again` = the
/// question they did not answer and what they said instead.
pub fn takeaway_prompt(card: &str, key_value: &str, own: &str, rules: &str, again: &str) -> Prompt {
    let system = format!(
        "Before a research paper is planned, ask its author which sentence readers should take away. Draft exactly 3 different options, the one you recommend first.\n\
`study`: which study this is, in one short line of at most 40 Chinese characters: the patients, the number of images, what is compared.\n\
`text`: one sentence another researcher can act on, saying what to do or check, not recounting the results. When the record supports both, the recommended one joins a practical message and a second layer (what else to check). At most 55 Chinese characters. \
`support`: what in the study record supports it, with the deciding numbers, at most 50 characters. \
`risk`: what a reviewer would attack, or what choosing it changes in the paper, at most 50 characters.\n\
Every option must be supported by the record and give other researchers something: none may say or imply that the study shows nothing or has no value. \
An undetermined primary result is never worded as no difference, equal or equivalent. Exploratory evidence only \"supports\". A descriptive comparison names no cause. A use the study did not test is worth considering, never can replace or is ready. \
Never invent a number. Read on a phone.\n{PLAIN}\n{rules}{TW}"
    );
    let mut user = format!("Key value: {}\n{card}", key_value.trim());
    if !own.trim().is_empty() {
        user += &format!("\n## What the author said\n{}\n", own.trim());
    }
    user += again;
    Prompt { system, user }
}

pub fn takeaway_schema() -> Value {
    let option = json_object(&[("text", json_string()), ("support", json_string()), ("risk", json_string())]);
    json_object(&[("study", json_string()), ("options", json_array(option))])
}

/// The study's line and the three options.
pub fn parse_takeaway(reply: &str) -> Result<(String, Vec<Takeaway>), String> {
    #[derive(Deserialize)]
    struct Reply {
        study: String,
        options: Vec<Takeaway>,
    }
    let r = json_in::<Reply>(reply)?;
    if r.study.trim().is_empty() {
        return Err("要說這是哪一個研究".into());
    }
    let mut got = r.options;
    got.retain(|o| !o.text.trim().is_empty() && !o.support.trim().is_empty() && !o.risk.trim().is_empty());
    got.truncate(3);
    if got.len() < 3 {
        return Err("要有三個選項，各有根據與風險".into());
    }
    Ok((r.study, got))
}

// ── 打字的那句話 ─────────────────────────────────────────

/// What the words typed on a question are.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Heard {
    pub answer: bool,
    /// The option (1-based) the words only choose; 0: none.
    #[serde(default)]
    pub pick: usize,
}

pub fn reply_prompt(question: &str, options: &[String], words: &str) -> Prompt {
    let system = "The author of a paper was asked a question and typed words. `answer` is true when the words answer it: their own answer, a choice, or a choice with a change. \
It is false when they object, ask something back, say they do not understand, ask to be asked again, or paste new material (a letter, notes) without answering. \
`pick`: the number of an option only when the words do nothing but choose it, else 0."
        .to_string();
    let list: String = options.iter().enumerate().map(|(n, o)| format!("{}. {o}\n", n + 1)).collect();
    Prompt { system, user: format!("## Question\n{question}\n\n## Options\n{list}\n## The author typed\n{words}\n") }
}

pub fn reply_schema() -> Value {
    json_object(&[("answer", json_bool()), ("pick", json_int())])
}

pub fn parse_reply(reply: &str) -> Result<Heard, String> {
    json_in(reply)
}

/// The block that asks a question again: the question as it was and the author's words.
pub fn again_block(question: &str, options: &[String], words: &str) -> String {
    let list: String = options.iter().map(|o| format!("- {o}\n")).collect();
    format!(
        "\n## Ask again\nThe author did not answer this question:\n{question}\n{list}\
They typed instead:\n{words}\nRedraft it so that what they said is taken care of. Their words may hold new material: use it, but add no number that is not there or in the record.\n"
    )
}

// ── 選項檢查 ─────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
pub struct Verdict {
    pub id: String,
    pub offer: bool,
    pub supported: bool,
    /// The reason could move this very number.
    pub produces: bool,
    /// The record compares what this reason names, so a `data` mark is honest.
    pub tested: bool,
    /// A weakness of the study, not a reason.
    pub limit: bool,
    #[serde(default)]
    pub reason: String,
}

/// A whole question that should not be asked.
#[derive(Debug, Clone, Deserialize)]
pub struct Unasked {
    pub id: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Checked {
    pub verdicts: Vec<Verdict>,
    #[serde(default)]
    pub unasked: Vec<Unasked>,
}

/// An option taken out of a question.
#[derive(Debug, Clone, PartialEq)]
pub struct Dropped {
    /// The question's paragraph.
    pub para: String,
    pub text: String,
    pub reason: String,
    /// Kept for the author as a limitation to consider: never a reason that could not be true.
    pub note: bool,
}

fn option_id(q: &Why, k: usize) -> String {
    format!("{}.{}", q.id, k + 1)
}

/// All options of all questions judged together.
pub fn check_prompt(takeaway: &str, findings: &str, questions: &[Why]) -> Prompt {
    let system = format!(
        "You check the answer options of the questions an author is asked about their own study, all together, against the take-home message and the main findings. Judge every option id.\n\
`produces`: the reason could have produced the very number the question is about. {DEPENDS}\n\
`limit`: it is a weakness of the study rather than a mechanism in the data, task, labels or models ({NOT_A_REASON}).\n\
`tested`: the record compares groups, models or settings that differ in the thing the reason names; numbers that merely fit it, a before and after comparison, or a pattern in the outputs are not a test.\n\
`offer` is false when picking it would contradict the take-home message or another main finding (or another question's premise), meaning the two could not both be true \
(why one approach did not help does not contradict advice to use another), or would amount to saying the study has no value: \
its design cannot show anything, its result is only an artefact, its comparison is meaningless; also when `produces` is false or `limit` is true.\n\
`supported` is true when the findings or the card's numbers support the option. `reason`: when not offered, one short sentence saying why; else empty.\n\
`unasked`: the ids of questions that should not be asked at all, each with a short reason: its cause is the one an earlier question already asks, or its result is what any reader expects and carries no part of the message, or it asks why something vanished when the record only leaves it undetermined. Usually empty.\n{TW}"
    );
    let message = if takeaway.trim().is_empty() { "(none chosen)" } else { takeaway.trim() };
    let mut user = format!("## Take-home message\n{message}\n\n## Main findings\n{}\n", findings.trim());
    for q in questions {
        user += &format!("\n## Question {}\n{}\n", q.id, q.question());
        for (k, o) in q.options.iter().enumerate() {
            let mark = if o.basis == Basis::Data { format!(" [marked as shown by the data; comparison named: {}]", o.test.trim()) } else { String::new() };
            user += &format!("- {} {}{mark}\n", option_id(q, k), o.text);
        }
    }
    Prompt { system, user }
}

pub fn check_schema() -> Value {
    let flag = || json!({ "type": "boolean" });
    let v = json_object(&[("id", json_string()), ("produces", flag()), ("limit", flag()), ("tested", flag()), ("offer", flag()), ("supported", flag()), ("reason", json_string())]);
    let u = json_object(&[("id", json_string()), ("reason", json_string())]);
    json_object(&[("verdicts", json_array(v)), ("unasked", json_array(u))])
}

/// Every option needs a verdict: none goes out unchecked.
pub fn parse_check(reply: &str, questions: &[Why]) -> Result<Checked, String> {
    let got = json_in::<Checked>(reply)?;
    let missing: Vec<String> = questions.iter().flat_map(|q| (0..q.options.len()).map(move |k| option_id(q, k))).filter(|id| !got.verdicts.iter().any(|v| &v.id == id)).collect();
    if missing.is_empty() { Ok(got) } else { Err(format!("少了選項 {} 的判斷", missing.join("、"))) }
}

/// The questions without the options not to be offered (an untested `data` mark becomes a
/// conjecture), and those options.
pub fn screen(questions: Vec<Why>, verdicts: &[Verdict]) -> (Vec<Why>, Vec<Dropped>) {
    let mut dropped = vec![];
    let kept = questions
        .into_iter()
        .map(|mut q| {
            let mut options: Vec<WhyOption> = vec![];
            for (k, o) in q.options.iter().enumerate() {
                match verdicts.iter().find(|v| v.id == option_id(&q, k)) {
                    Some(v) if v.offer && v.produces && !v.limit => {
                        let mut o = o.clone();
                        if !v.tested && o.basis == Basis::Data {
                            o.basis = Basis::Conjecture;
                        }
                        options.push(o);
                    }
                    v => dropped.push(Dropped {
                        para: q.id.clone(),
                        text: o.text.clone(),
                        reason: v.map(|v| v.reason.clone()).unwrap_or_default(),
                        note: v.is_some_and(|v| v.produces && (v.limit || v.supported)),
                    }),
                }
            }
            q.options = options;
            q
        })
        .collect();
    (kept, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_home_option_keeps_its_sentence_first() {
        let reply = r#"{"study":"200 名病人，方法 A 對 B","options":[{"text":"先試方法 A","support":"0.91 對 0.87","risk":"只有一組資料"},{"text":"b","support":"s","risk":"r"},{"text":"c","support":"s","risk":"r"}]}"#;
        let (study, got) = parse_takeaway(reply).unwrap();
        assert!(takeaway_question(&study).starts_with("這篇研究：200 名病人，方法 A 對 B\n讀者看完"));
        let shown = got[0].shown(true);
        assert_eq!(shown, "先試方法 A（建議）\n根據：0.91 對 0.87\n風險：只有一組資料");
        assert_eq!(sentence(&shown), "先試方法 A");
        assert_eq!(sentence(&got[1].shown(false)), "b");
        assert!(parse_takeaway(r#"{"study":"s","options":[{"text":"a","support":"s","risk":"r"}]}"#).is_err());
        assert!(takeaway_line(" ", false).is_empty());
        assert!(takeaway_line("x", true).contains("never state it") && !takeaway_line("x", false).contains("never state it"));
        let p = takeaway_prompt("CARD", "KV", "OWN", "", &again_block("Q", &["o".into()], "看不懂"));
        assert!(["CARD", "KV", "OWN", "看不懂"].iter().all(|w| p.user.contains(w)));
    }

    #[test]
    fn the_words_typed_are_an_answer_or_not() {
        assert_eq!(parse_reply(r#"{"answer":false,"pick":0}"#).unwrap(), Heard { answer: false, pick: 0 });
        assert!(reply_prompt("Q", &["a".into(), "b".into()], "第二個").user.contains("2. b"));
    }

    fn why() -> Vec<Why> {
        let o = |text: &str, basis| WhyOption { text: text.into(), basis, test: "0.9 對 0.8".into() };
        vec![Why { id: "p1".into(), why: "為什麼？".into(), options: vec![o("甲", Basis::Data), o("研究沒有意義", Basis::Data), o("盛行率低所以特異度低", Basis::Data), o("只跑一次", Basis::Conjecture)], ..Default::default() }]
    }

    #[test]
    fn a_reason_that_cannot_be_is_gone_and_a_weakness_becomes_a_note() {
        let v = |id: &str, produces, limit, tested, offer, supported| format!(r#"{{"id":"{id}","produces":{produces},"limit":{limit},"tested":{tested},"offer":{offer},"supported":{supported},"reason":"r"}}"#);
        let all = [v("p1.1", true, false, false, true, true), v("p1.2", true, false, false, false, true), v("p1.3", false, false, false, true, true), v("p1.4", true, true, false, true, false)];
        let reply = format!(r#"{{"verdicts":[{}],"unasked":[{{"id":"p2","reason":"same cause"}}]}}"#, all.join(","));
        let got = parse_check(&reply, &why()).unwrap();
        assert_eq!(got.unasked[0].id, "p2");
        let (kept, dropped) = screen(why(), &got.verdicts);
        assert_eq!(kept[0].options.iter().map(|o| (o.text.as_str(), o.basis)).collect::<Vec<_>>(), [("甲", Basis::Conjecture)], "an untested mark is not kept");
        assert_eq!(dropped.iter().map(|d| (d.text.as_str(), d.note)).collect::<Vec<_>>(), [("研究沒有意義", true), ("盛行率低所以特異度低", false), ("只跑一次", true)]);
        assert!(parse_check(&format!(r#"{{"verdicts":[{}]}}"#, all[0]), &why()).is_err());
        let p = check_prompt("帶走這句", "FINDING", &why());
        assert!(["帶走這句", "FINDING", "p1.4 只跑一次", "comparison named: 0.9 對 0.8"].iter().all(|w| p.user.contains(w)), "{}", p.user);
    }
}
