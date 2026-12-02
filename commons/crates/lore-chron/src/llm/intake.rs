//! ch-intake: 3–5 multiple-choice questions, asked once.

use super::util::*;
use super::Prompt;
use crate::types::*;
use serde_json::{Value, json};

pub fn prompt(form: &IntakeForm, known_tags: &[String]) -> Prompt {
    let system = format!(
        "你是專案規劃助手，使用繁體中文。使用者正要建立一個新專案，你要根據他填的表單與描述，出 3 到 5 題選擇題，\
幫助之後自動規劃這個專案的追蹤方式。\n\n{BUILDING_BLOCKS}\n\n\
出題原則：\n\
- 題目要能決定上面哪些積木該怎麼設定（要記錄什麼數值、要不要里程碑與期限、要不要追蹤外部來源、多久提醒一次、時間尺度等）。\n\
- 不要假設主題；只根據使用者寫的內容出題。使用者已經說清楚的事不要再問。\n\
- 每題 2 到 4 個選項，選項要互斥、簡短；不要自己加「其他」選項，介面會加。\n\
- 可複選的題目 multi 設為 true。\n\
- 題目與選項都用繁體中文。\n\
只輸出一個 JSON 物件，不要多餘的文字。"
    );
    let mut u = String::new();
    u.push_str(&format!("專案名稱：{}\n", cap_chars(&form.name, MAX_TEXT_FIELD)));
    if !form.summary.trim().is_empty() {
        u.push_str(&format!("一句話說明：{}\n", cap_chars(&form.summary, MAX_TEXT_FIELD)));
    }
    if form.has_deadline {
        match form.deadline {
            Some(d) => u.push_str(&format!("總期限：{d}\n")),
            None => u.push_str("有總期限（日期未定）\n"),
        }
    } else {
        u.push_str("沒有總期限\n");
    }
    for a in &form.anchors {
        u.push_str(&format!("關鍵日期：{}（{}）\n", cap_chars(&a.name, MAX_TEXT_FIELD), a.date));
    }
    if !form.description.trim().is_empty() {
        u.push_str(&format!("描述：\n{}\n", cap_chars(&form.description, 4000)));
    }
    u.push_str(&format!("\n已有的標籤（供參考）：{}\n", tag_list(known_tags)));
    Prompt { system, user: u, schema: Some(schema()) }
}

fn schema() -> Value {
    json!({
        "type": "object",
        "required": ["questions"],
        "properties": {
            "questions": {
                "type": "array", "minItems": 3, "maxItems": 5,
                "items": {
                    "type": "object",
                    "required": ["id", "text", "options"],
                    "properties": {
                        "id": {"type": "string"},
                        "text": {"type": "string"},
                        "options": {"type": "array", "minItems": 2, "maxItems": 4, "items": {"type": "string"}},
                        "multi": {"type": "boolean"}
                    }
                }
            }
        }
    })
}

fn is_other(s: &str) -> bool {
    let t = s.trim().trim_end_matches(['。', '.', '…']);
    t == "其他" || t.starts_with("其他（") || t.starts_with("其他(") || t.eq_ignore_ascii_case("other") || t.starts_with("其它")
}

pub fn parse(answer: &str) -> crate::Result<Vec<Question>> {
    let arr = array_answer(answer, &["questions"], "出題")?;
    let mut out: Vec<Question> = Vec::new();
    for q in &arr {
        let Some(text) = str_of(q, "text") else { continue };
        let mut options: Vec<String> = Vec::new();
        for o in q.get("options").and_then(Value::as_array).into_iter().flatten() {
            let Some(s) = o.as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
            if is_other(s) || options.iter().any(|x| x == s) {
                continue;
            }
            options.push(s.to_string());
        }
        options.truncate(4);
        if options.len() < 2 {
            continue;
        }
        out.push(Question {
            id: str_of(q, "id").unwrap_or("").to_string(),
            text: text.to_string(),
            options,
            multi: q.get("multi").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    out.truncate(5);
    if out.len() < 3 {
        return Err(invalid(format!("出題不足：需要 3–5 題（每題 2–4 個選項），只得到 {} 題可用的", out.len())));
    }
    let mut seen = std::collections::HashSet::new();
    let bad = out.iter().any(|q| q.id.is_empty() || !seen.insert(q.id.clone()));
    if bad {
        for (i, q) in out.iter_mut().enumerate() {
            q.id = format!("q{}", i + 1);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> IntakeForm {
        IntakeForm { name: "測試專案".into(), summary: "一句話".into(), has_deadline: false, ..Default::default() }
    }

    #[test]
    fn intake_prompt_has_schema_and_no_topic_words() {
        let p = prompt(&form(), &["alpha".into(), "beta".into()]);
        assert!(p.schema.is_some());
        assert!(p.system.contains("繁體中文") && p.system.contains("manual") && p.system.contains("feed ＞ page ＞ search"));
        assert!(p.user.contains("測試專案") && p.user.contains("alpha"));
        let all = format!("{}{}", p.system, p.user);
        for w in ["股票", "日文", "飲食", "旅遊", "體重", "機器人", "論文研究", "健身"] {
            assert!(!all.contains(w), "topic word {w}");
        }
    }

    const FENCED: &str = "好的，以下是題目：\n```json\n{\"questions\":[\
{\"id\":\"a\",\"text\":\"T1\",\"options\":[\"x\",\"y\"]},\
{\"id\":\"a\",\"text\":\"T2\",\"options\":[\"x\",\"y\",\"z\"],\"multi\":true},\
{\"id\":\"\",\"text\":\"T3\",\"options\":[\"x\",\"y\"],\"extra\":1}]}\n```\n希望有幫助";

    #[test]
    fn intake_parse_fence_and_renumber() {
        let qs = parse(FENCED).unwrap();
        assert_eq!(qs.len(), 3);
        assert_eq!(qs.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), ["q1", "q2", "q3"]);
        assert!(qs[1].multi && !qs[0].multi);
    }

    #[test]
    fn intake_parse_drops_other_option() {
        let a = r#"[{"id":"q1","text":"A","options":["x","y","其他"]},
        {"id":"q2","text":"B","options":["x","y","z","w","v"]},
        {"id":"q3","text":"C","options":["x","其他（自己輸入）","y"]}]"#;
        let qs = parse(a).unwrap();
        assert_eq!(qs[0].options, ["x", "y"]);
        assert_eq!(qs[1].options.len(), 4);
        assert_eq!(qs[2].options, ["x", "y"]);
        assert_eq!(qs[0].id, "q1");
        // too few questions
        assert!(parse(r#"{"questions":[{"id":"q1","text":"A","options":["x","y"]}]}"#).is_err());
        assert!(parse("沒有 JSON").is_err());
    }
}
