//! ch-digest, ch-feed, ch-search, ch-extract.

use super::util::*;
use super::{DigestAsk, Prompt, RawItem};
use crate::types::*;
use chrono::NaiveDate;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

// ───────────────────────────── digest ─────────────────────────────

pub fn digest_prompt(ask: &DigestAsk) -> Prompt {
    let (label, span, lines_are) = match &ask.period {
        DigestPeriod::Day { date } => (format!("{date} 這一天"), "當天", "當天的紀錄"),
        DigestPeriod::Week { year, week } => (format!("{year} 年第 {week} 週"), "這一週", "這一週每天的摘要"),
        DigestPeriod::Month { year, month } => (format!("{year} 年 {month} 月"), "這個月", "這個月每週的摘要"),
    };
    let system = format!(
        "你是專案紀錄的摘要助手，使用繁體中文。把{span}的資料寫成 3 到 6 句的摘要。\n\
規則：\n\
- 只根據提供的資料，不要補充、推測或編造任何事實、數字或原因；資料不足就簡短帶過。\n\
- 先講做了什麼，再講進度的變化與完成的里程碑，最後才提動態裡值得注意的消息（沒有就不提）。\n\
- 語氣平實，不下評價、不勸告、不寫標題或條列。\n\
只輸出摘要的文字。"
    );
    let mut u = format!("專案：{}\n期間：{label}\n\n{lines_are}：\n", cap_chars(&ask.project, MAX_TEXT_FIELD));
    if ask.lines.is_empty() {
        u.push_str("（沒有）\n");
    }
    for l in ask.lines.iter().take(MAX_DIGEST_LINES) {
        u.push_str(&format!("- {}\n", cap_chars(l, MAX_DIGEST_LINE_CHARS)));
    }
    if !ask.progress.is_empty() {
        u.push_str("\n進度變化與完成的里程碑：\n");
        for p in ask.progress.iter().take(MAX_DIGEST_LINES) {
            u.push_str(&format!("- {}\n", cap_chars(p, MAX_DIGEST_LINE_CHARS)));
        }
    }
    if !ask.feed.is_empty() {
        u.push_str("\n動態：\n");
        for f in ask.feed.iter().take(MAX_FEED_ITEMS) {
            u.push_str(&format!("- {}：{}\n", cap_chars(&f.title, MAX_TEXT_FIELD), cap_chars(&f.summary, MAX_DIGEST_LINE_CHARS)));
        }
    }
    Prompt { system, user: u, schema: None }
}

/// Hex sha256 of the canonical JSON of the whole ask.
pub fn digest_inputs_hash(ask: &DigestAsk) -> String {
    let json = serde_json::to_string(ask).unwrap_or_default();
    hex::encode(Sha256::digest(json.as_bytes()))
}

// ───────────────────────────── feed ─────────────────────────────

pub fn feed_prompt(items: &[RawItem], topic: &str) -> Prompt {
    let shown = &items[..items.len().min(MAX_FEED_ITEMS)];
    let n = shown.len();
    let system = format!(
        "你是新聞與資料摘要助手，使用繁體中文。使用者會給你 {n} 則項目，請為每一則寫 2 到 3 句摘要。\n\
規則：\n\
- 只根據該則提供的內容，客觀陳述事實；不要加入意見、評論、推測或內容裡沒有的資訊。\n\
- 每則 2 到 3 句，不要標題、不要條列、不要複製原文的長段落。\n\
- 原文若是其他語言，摘要仍用繁體中文，專有名詞可保留原文。\n\
- 輸出一個 JSON 陣列，剛好 {n} 個字串，順序與輸入相同。不要多餘的文字。"
    );
    let mut u = String::new();
    if !topic.trim().is_empty() {
        u.push_str(&format!("主題：{}\n\n", cap_chars(topic, MAX_TEXT_FIELD)));
    }
    for (i, it) in shown.iter().enumerate() {
        u.push_str(&format!("[{}] 標題：{}\n內容：{}\n\n", i + 1, cap_chars(&it.title, MAX_TEXT_FIELD), cap_chars(&it.text, MAX_FEED_TEXT_CHARS)));
    }
    let schema = json!({"type": "array", "minItems": n, "maxItems": n, "items": {"type": "string"}});
    Prompt { system, user: u, schema: Some(schema) }
}

/// Keeps at most `max` sentences. A sentence ends at 。！？!? or at `.` followed by
/// whitespace or the end of the text.
pub(crate) fn cut_sentences(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.trim().chars().collect();
    let mut count = 0;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let end = match c {
            '。' | '！' | '？' | '!' | '?' => true,
            '.' => chars.get(i + 1).is_none_or(|n| n.is_whitespace()),
            _ => false,
        };
        i += 1;
        if end {
            // Swallow repeated terminators and closing quotes (「…？！」).
            while i < chars.len() && matches!(chars[i], '。' | '！' | '？' | '!' | '?' | '」' | '』' | '”' | '"' | ')' | '）') {
                i += 1;
            }
            count += 1;
            if count == max {
                return chars[..i].iter().collect::<String>().trim().to_string();
            }
        }
    }
    chars.iter().collect::<String>().trim().to_string()
}

pub fn feed_parse(answer: &str, n: usize) -> crate::Result<Vec<String>> {
    let items = array_answer(answer, &["summaries", "items"], "摘要")?;
    if items.len() != n {
        return Err(invalid(format!("摘要數量不對：要 {n} 則，收到 {} 則", items.len())));
    }
    let mut out = Vec::with_capacity(n);
    for (i, it) in items.iter().enumerate() {
        let s = match it {
            Value::String(s) => s.clone(),
            Value::Object(_) => str_of(it, "summary").unwrap_or("").to_string(),
            _ => String::new(),
        };
        let s = cut_sentences(&s, 3);
        if s.is_empty() {
            return Err(invalid(format!("第 {} 則摘要是空的", i + 1)));
        }
        out.push(s);
    }
    Ok(out)
}

// ───────────────────────────── search ─────────────────────────────

pub fn search_prompt(query: &str, max_items: u32, today: NaiveDate) -> Prompt {
    let system = format!(
        "你是網路搜尋助手，使用繁體中文。今天是 {today}。請上網搜尋使用者給的查詢，挑出最相關、最新的結果，最多 {max_items} 則。\n\
規則：\n\
- 每則有 title、url（真實、可開啟的 http 或 https 網址，來自搜尋結果，不要編造）、summary（2 到 3 句繁體中文，客觀陳述事實，不加意見）。\n\
- 沒有可靠的結果就回空陣列，不要湊數。\n\
- 輸出 JSON 物件 {{\"items\":[…]}}，不要多餘的文字。"
    );
    let user = format!("查詢：{}\n", cap_chars(query, 500));
    let schema = json!({
        "type": "object", "required": ["items"],
        "properties": {"items": {"type": "array", "maxItems": max_items, "items": {
            "type": "object", "required": ["title", "url", "summary"],
            "properties": {"title": {"type": "string"}, "url": {"type": "string"}, "summary": {"type": "string"}}}}}
    });
    Prompt { system, user, schema: Some(schema) }
}

fn is_http(u: &str) -> bool {
    let l = u.to_ascii_lowercase();
    (l.starts_with("http://") && l.len() > 7 || l.starts_with("https://") && l.len() > 8) && !u.chars().any(char::is_whitespace)
}

pub fn search_parse(answer: &str, max_items: u32) -> crate::Result<Vec<(String, String, String)>> {
    let items = array_answer(answer, &["items", "results"], "搜尋結果")?;
    let mut out: Vec<(String, String, String)> = Vec::new();
    for it in &items {
        let (Some(title), Some(url)) = (str_of(it, "title"), str_of(it, "url")) else { continue };
        if !is_http(url) || out.iter().any(|(_, u, _)| u == url) {
            continue;
        }
        let summary = cut_sentences(str_of(it, "summary").unwrap_or(""), 3);
        out.push((title.to_string(), url.to_string(), summary));
        if out.len() >= max_items as usize {
            break;
        }
    }
    Ok(out)
}

// ───────────────────────────── extract ─────────────────────────────

pub fn extract_prompt(page_text: &str, want: &str) -> Prompt {
    let system = "你是網頁資料擷取助手，使用繁體中文。使用者給你一個網頁的文字內容與想取得的那個值，\
請提議一條之後可以重複使用的擷取規則，並回報這條規則在這份內容上取得的值。\n\
規則：\n\
- selector 是 CSS 選擇器（針對 HTML 結構，要盡量穩定，不要依賴會變的內容）；regex 是正規式（針對文字，用一個捕獲群取值）。至少給其中一個，兩個都能給更好。\n\
- value 是規則在這份內容上實際取得的值，必須是內容裡真的出現的文字，找不到就不要編造，回報 value 為空字串。\n\
只輸出一個 JSON 物件 {\"selector\":…,\"regex\":…,\"value\":…}，沒有的規則給 null，不要多餘的文字。"
        .to_string();
    let user = format!("想取得的值：{}\n\n網頁內容：\n{}\n", cap_chars(want, MAX_TEXT_FIELD), cap_chars(page_text, MAX_PAGE_CHARS));
    let schema = json!({
        "type": "object", "required": ["value"],
        "properties": {"selector": {"type": ["string", "null"]}, "regex": {"type": ["string", "null"]}, "value": {"type": "string"}}
    });
    Prompt { system, user, schema: Some(schema) }
}

pub fn extract_parse(answer: &str) -> crate::Result<(ExtractRule, String)> {
    let v = extract_json(answer, is_object).ok_or_else(|| invalid("擷取規則：回答裡找不到 JSON 物件"))?;
    let selector = str_of(&v, "selector").map(String::from);
    let regex = str_of(&v, "regex").map(String::from);
    if selector.is_none() && regex.is_none() {
        return Err(invalid("擷取規則：selector 和 regex 至少要有一個"));
    }
    let value = match v.get("value") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    if value.is_empty() {
        return Err(invalid("擷取規則：沒有取得值"));
    }
    Ok((ExtractRule { selector, regex, sample: Some(value.clone()), broken: false }, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dask() -> DigestAsk {
        DigestAsk {
            project: "甲".into(),
            period: DigestPeriod::Week { year: 2026, week: 49 },
            lines: vec!["一".into(), "二".into()],
            feed: vec![],
            progress: vec!["a: 10 → 20 %".into()],
        }
    }

    #[test]
    fn digest_hash_stable() {
        let a = dask();
        let h = digest_inputs_hash(&a);
        assert_eq!(h, digest_inputs_hash(&a.clone()));
        assert_eq!(h.len(), 64);
        let mut b = a.clone();
        b.lines.push("三".into());
        assert_ne!(h, digest_inputs_hash(&b));
        let p = digest_prompt(&a);
        assert!(p.schema.is_none() && p.system.contains("3 到 6 句") && p.user.contains("49 週"));
    }

    #[test]
    fn feed_parse_cuts_to_three_sentences() {
        let a = r#"["一句。二句！三句？四句。五句。", "只有一句", "A. B. C. D e.f g. "]"#;
        let v = feed_parse(a, 3).unwrap();
        assert_eq!(v[0], "一句。二句！三句？");
        assert_eq!(v[1], "只有一句");
        assert_eq!(v[2], "A. B. C.");
        // fence + prose
        let f = "好：\n```json\n[\"甲。\"]\n```";
        assert_eq!(feed_parse(f, 1).unwrap(), ["甲。"]);
    }

    #[test]
    fn feed_parse_count_mismatch_errs() {
        assert!(feed_parse(r#"["a","b"]"#, 3).is_err());
        assert!(feed_parse(r#"["a",""]"#, 2).is_err());
        assert!(feed_parse("no json", 1).is_err());
    }

    #[test]
    fn search_parse_filters_bad_urls() {
        let a = r#"{"items":[
         {"title":"a","url":"https://x.example/1","summary":"一。二。三。四。"},
         {"title":"b","url":"javascript:alert(1)","summary":"s"},
         {"title":"c","url":"ftp://x/y","summary":"s"},
         {"title":"d","url":"https://x.example/1","summary":"dup"},
         {"title":"e","url":"http://x.example/2","summary":"ok"},
         {"title":"f","url":"https://x.example/3","summary":"ok"}]}"#;
        let v = search_parse(a, 2).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].2, "一。二。三。");
        assert_eq!(v[1].1, "http://x.example/2");
        assert!(search_parse("[]", 3).unwrap().is_empty());
    }

    #[test]
    fn extract_parse_requires_rule() {
        assert!(extract_parse(r#"{"selector":null,"regex":"","value":"1"}"#).is_err());
        let (r, v) = extract_parse(r#"結果：{"selector":"span.p","regex":null,"value":" 123.5 ","x":1}"#).unwrap();
        assert_eq!(v, "123.5");
        assert_eq!(r.selector.as_deref(), Some("span.p"));
        assert_eq!(r.sample.as_deref(), Some("123.5"));
        assert!(r.regex.is_none() && !r.broken);
        assert!(extract_parse(r#"{"regex":"(\\d+)","value":""}"#).is_err());
    }
}
