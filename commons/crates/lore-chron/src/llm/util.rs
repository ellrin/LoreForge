//! Shared helpers of the LLM task modules: JSON extraction, caps, tag keys, prompt pieces.

use crate::Error;
use serde_json::Value;

pub(crate) const MAX_KNOWN_TAGS: usize = 60;
pub(crate) const MAX_EXAMPLES: usize = 3;
pub(crate) const MAX_KEEP_AVOID: usize = 6;
pub(crate) const MAX_TEXT_FIELD: usize = 200;
pub(crate) const MAX_DIGEST_LINES: usize = 80;
pub(crate) const MAX_DIGEST_LINE_CHARS: usize = 400;
/// One `ch-feed` call carries at most this many items; the caller chunks larger runs.
pub const MAX_FEED_ITEMS: usize = 30;
pub(crate) const MAX_FEED_TEXT_CHARS: usize = 3000;
pub(crate) const MAX_PAGE_CHARS: usize = 20000;

pub(crate) fn invalid(msg: impl Into<String>) -> Error {
    Error::Invalid(msg.into())
}

/// Trim and cut to at most `n` characters.
pub(crate) fn cap_chars(s: &str, n: usize) -> String {
    let t = s.trim();
    match t.char_indices().nth(n) {
        Some((i, _)) => t[..i].to_string(),
        None => t.to_string(),
    }
}

/// The first JSON value in `text` that satisfies `pred`: the whole text, a fenced block,
/// or any `{`/`[` start (trailing prose after the value is ignored).
pub(crate) fn extract_json(text: &str, pred: fn(&Value) -> bool) -> Option<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t)
        && pred(&v)
    {
        return Some(v);
    }
    // Fenced blocks.
    let mut rest = t;
    while let Some(a) = rest.find("```") {
        let after = &rest[a + 3..];
        let Some(b) = after.find("```") else { break };
        let mut body = &after[..b];
        // Drop the language tag line (```json).
        if let Some(nl) = body.find('\n') {
            let first = body[..nl].trim();
            if first.chars().all(|c| c.is_ascii_alphanumeric()) {
                body = &body[nl + 1..];
            }
        }
        if let Ok(v) = serde_json::from_str::<Value>(body.trim())
            && pred(&v)
        {
            return Some(v);
        }
        rest = &after[b + 3..];
    }
    // Any value start, tolerating prose before and after.
    for (i, c) in t.char_indices() {
        if c != '{' && c != '[' {
            continue;
        }
        let mut it = serde_json::Deserializer::from_str(&t[i..]).into_iter::<Value>();
        if let Some(Ok(v)) = it.next()
            && pred(&v)
        {
            return Some(v);
        }
    }
    None
}

pub(crate) fn is_object(v: &Value) -> bool {
    v.is_object()
}
pub(crate) fn is_object_or_array(v: &Value) -> bool {
    v.is_object() || v.is_array()
}

/// An array answer: either the bare array or an object holding it under one of `keys`.
pub(crate) fn array_answer(answer: &str, keys: &[&str], what: &str) -> crate::Result<Vec<Value>> {
    let v = extract_json(answer, is_object_or_array).ok_or_else(|| invalid(format!("{what}：回答裡找不到 JSON")))?;
    match v {
        Value::Array(a) => Ok(a),
        Value::Object(o) => {
            for k in keys {
                if let Some(Value::Array(a)) = o.get(*k) {
                    return Ok(a.clone());
                }
            }
            Err(invalid(format!("{what}：缺少 {} 清單", keys.first().copied().unwrap_or("items"))))
        }
        _ => Err(invalid(format!("{what}：格式不對"))),
    }
}

/// Tag key used to compare tags: the facet (lowercased) kept apart, the text through
/// [`crate::tags::key`].
pub(crate) fn norm_tag(t: &str) -> String {
    let (facet, text) = crate::tags::parse(t.trim());
    if facet.is_empty() { crate::tags::key(text) } else { format!("{}:{}", facet.to_lowercase(), crate::tags::key(text)) }
}

pub(crate) fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// Description of every block kind, built from the registry (P6's catalog is not used).
pub(crate) fn block_list() -> String {
    crate::layout::BLOCKS.iter().map(|b| format!("- {}：{}", b.kind, b.doc)).collect::<Vec<_>>().join("\n")
}

pub(crate) fn tag_list(tags: &[String]) -> String {
    let v: Vec<&str> = tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).take(MAX_KNOWN_TAGS).collect();
    if v.is_empty() { "（無）".into() } else { v.join("、") }
}

/// What the program offers, said without any topic. Shared by the creation prompts.
pub(crate) const BUILDING_BLOCKS: &str = "\
本程式只提供固定的積木，不認識任何主題；主題由使用者的描述決定。積木如下：
1. 數值（series）：kind 為 number（讀數）、count（每次加上的數量）、set（記名稱，彙整時算不重複數）；\
period 為 day、week、month；aggregate 為 last、sum、avg、min、max、unique（unique 只用於 set）。
2. 里程碑（milestone）：可以有父子關係；可以沒有期限，或有絕對日期期限，或相對於某個錨定日的期限（anchor 加 offset_days，負數表示之前）。\
進度只能是下列八種之一：manual（pct 0–100，由使用者自己拉）、checklist（items 勾選）、counter（series、target、baseline：累計數量達目標的比例）、\
series_goal（series、target、baseline：數值從 baseline 走向 target，可以往下）、children（子項加權平均）、\
brain（query：符合標籤的知識卡片中已懂的比例）、reader（papers 或 folder：論文已讀懂的比例）、folder（path 與 done 規則：資料夾內達標檔案的比例）。
3. 錨定日（anchor）：有名稱的關鍵日期，相對期限與提醒都從它算。
4. 來源（source）：kind 為 feed（RSS／Atom 網址）、page（單一網頁加擷取規則）、search（由模型搜尋）、local（本機資料夾）；\
優先順序是 feed ＞ page ＞ search，能用前面的就不要用後面的。每個來源有 folder（動態存放的資料夾名稱）與 schedule。
5. 提醒（reminder）：每日回顧、期限前 N 天、錨定日前 N 天。
6. 標籤：沿用已有的標籤；沒有合適的才新增，新標籤要短。";
