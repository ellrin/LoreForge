//! ch-quick: one sentence → an entry, values for series, or a new milestone.

use super::util::*;
use super::{Prompt, QuickAsk};
use crate::ids;
use crate::types::*;
use chrono::NaiveDate;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn kind_word(k: SeriesKind) -> &'static str {
    match k {
        SeriesKind::Number => "number（數字讀數）",
        SeriesKind::Count => "count（數字，累加）",
        SeriesKind::Set => "set（名稱清單）",
    }
}

pub fn prompt(ask: &QuickAsk) -> Prompt {
    let system = "你是記錄助手，使用繁體中文。使用者用一句話說了某件事，你要判斷它屬於哪個專案，並整理成下列三種之一：\n\
- entry：一筆紀錄（發生了什麼事），可附帶數值；\n\
- values：只有數值，沒有值得保留的文字；\n\
- milestone：使用者要新增一個里程碑（目標），可有日期期限。\n\
規則：\n\
- project 只能是下面列出的專案 id；有指定專案時一定用它。不確定時照最可能的選，並把 confidence 設低（0 到 1）。\n\
- values 的 series 只能是該專案列出的數值 id；number 與 count 的 value 是數字，set 的 value 是名稱陣列。沒提到的數值不要填。\n\
- date 是事情發生的日期（YYYY-MM-DD），沒說就用今天；「昨天」「上週五」這類要依今天換算。\n\
- entry 的 text 是整理過的一句話（保留原意，不加沒說過的事）；tags 沒有把握就留空；milestone 欄位只有在明確屬於列出的里程碑時才填。\n\
- milestone 的 title 與 deadline（YYYY-MM-DD，沒有期限就 null）；parent 只能用列出的里程碑 id 或 null。\n\
- alternatives：其他可能的專案 id（最可能的在前）。\n\
只輸出一個 JSON 物件，不要多餘的文字。"
        .to_string();
    let mut u = format!("今天：{}\n使用者說：{}\n\n", ask.today, cap_chars(&ask.text, MAX_TEXT_FIELD));
    match &ask.project {
        Some(p) => u.push_str(&format!("指定專案：{p}\n")),
        None => u.push_str("沒有指定專案，請從候選裡選。\n"),
    }
    u.push_str("候選專案（id｜名稱｜標籤）：\n");
    for (id, name, tags) in &ask.projects {
        u.push_str(&format!("- {id}｜{}｜{}\n", cap_chars(name, MAX_TEXT_FIELD), tags.iter().map(|t| cap_chars(t, 60)).collect::<Vec<_>>().join("、")));
    }
    u.push_str("\n里程碑（專案｜id｜標題）：\n");
    for (p, id, title) in &ask.milestones {
        u.push_str(&format!("- {p}｜{id}｜{}\n", cap_chars(title, MAX_TEXT_FIELD)));
    }
    u.push_str("\n數值（專案｜id｜名稱｜種類｜單位）：\n");
    for (p, id, name, kind, unit) in &ask.series {
        u.push_str(&format!("- {p}｜{id}｜{}｜{}｜{}\n", cap_chars(name, MAX_TEXT_FIELD), kind_word(*kind), cap_chars(unit, 40)));
    }
    Prompt { system, user: u, schema: Some(schema()) }
}

fn schema() -> Value {
    json!({
        "type": "object",
        "required": ["do", "project", "confidence"],
        "properties": {
            "do": {"type": "string", "enum": ["entry", "values", "milestone"]},
            "project": {"type": "string"},
            "confidence": {"type": "number", "minimum": 0, "maximum": 1},
            "alternatives": {"type": "array", "items": {"type": "string"}},
            "date": {"type": ["string", "null"]},
            "text": {"type": "string"},
            "tags": {"type": "array", "items": {"type": "string"}},
            "milestone": {"type": ["string", "null"]},
            "values": {"type": "array", "items": {"type": "object", "required": ["series", "value"],
                "properties": {"series": {"type": "string"},
                    "value": {"anyOf": [{"type": "number"}, {"type": "array", "items": {"type": "string"}}]}}}},
            "title": {"type": "string"},
            "deadline": {"type": ["string", "null"]},
            "parent": {"type": ["string", "null"]}
        }
    })
}

pub fn parse(answer: &str, ask: &QuickAsk) -> crate::Result<Preview> {
    let v = extract_json(answer, is_object).ok_or_else(|| invalid("一句話：回答裡找不到 JSON 物件"))?;

    // Project: forced, else one of the offered.
    let project: Id = match &ask.project {
        Some(p) => p.clone(),
        None => {
            let p = str_of(&v, "project").ok_or_else(|| invalid("一句話：沒有選專案"))?;
            if !ask.projects.iter().any(|(id, _, _)| id == p) {
                return Err(invalid(format!("一句話：專案「{p}」不在候選裡")));
            }
            p.to_string()
        }
    };

    let confidence = match v.get("confidence").and_then(Value::as_f64) {
        None => 0.5,
        Some(c) if (0.0..=1.0).contains(&c) => c,
        Some(c) if c > 1.0 && c <= 100.0 => c / 100.0,
        Some(c) => return Err(invalid(format!("一句話：confidence {c} 不在 0–1"))),
    };

    let date = match str_of(&v, "date") {
        Some(s) => s.parse::<NaiveDate>().map_err(|_| invalid(format!("一句話：日期「{s}」不對")))?,
        None => ask.today,
    };

    let tags: Vec<String> = v
        .get("tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from))
        .collect();

    let what = str_of(&v, "do").or_else(|| str_of(&v, "kind")).unwrap_or("entry");
    let action = match what {
        "entry" | "values" => {
            let values = values_of(&v, &project, ask)?;
            if what == "values" {
                if values.is_empty() {
                    return Err(invalid("一句話：沒有可記的數值"));
                }
                PreviewAction::Values { date, values }
            } else {
                let text = str_of(&v, "text").map(|t| cap_chars(t, 2000)).unwrap_or_else(|| ask.text.trim().to_string());
                let milestone = str_of(&v, "milestone")
                    .filter(|m| ask.milestones.iter().any(|(p, id, _)| *p == project && id == m))
                    .map(String::from);
                PreviewAction::Entry {
                    entry: Entry {
                        id: ids::new(ids::ENTRY),
                        date,
                        time: None,
                        text,
                        tags,
                        refs: vec![],
                        milestone,
                        values,
                        origin: Origin::Manual,
                    },
                }
            }
        }
        "milestone" => {
            let title = str_of(&v, "title").or_else(|| str_of(&v, "text")).ok_or_else(|| invalid("一句話：里程碑沒有標題"))?;
            let deadline = match str_of(&v, "deadline") {
                Some(s) => Some(Deadline::Date { date: s.parse().map_err(|_| invalid(format!("一句話：期限「{s}」不對")))? }),
                None => None,
            };
            let parent = str_of(&v, "parent")
                .filter(|m| ask.milestones.iter().any(|(p, id, _)| *p == project && id == m))
                .map(String::from);
            PreviewAction::Milestone {
                milestone: Milestone {
                    id: ids::new(ids::MILESTONE),
                    parent,
                    title: cap_chars(title, 200),
                    tags,
                    start: None,
                    created: ask.today,
                    deadline,
                    weight: 1.0,
                    order: 0,
                    done_at: None,
                    progress: Progress::Manual { pct: 0.0 },
                },
            }
        }
        other => return Err(invalid(format!("一句話：do「{other}」不認得"))),
    };

    // Alternatives: the model's other offered projects first, then the rest, best first.
    let mut alternatives: Vec<(Id, String)> = Vec::new();
    let mut push = |id: &str| {
        if id != project && !alternatives.iter().any(|(i, _)| i == id)
            && let Some((i, n, _)) = ask.projects.iter().find(|(i, _, _)| i == id)
        {
            alternatives.push((i.clone(), n.clone()));
        }
    };
    for a in v.get("alternatives").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        push(a.trim());
    }
    for (id, _, _) in &ask.projects {
        push(id);
    }

    Ok(Preview {
        id: ids::new(ids::PREVIEW),
        text: ask.text.clone(),
        project,
        alternatives,
        confidence,
        action,
        from: String::new(),
    })
}

fn values_of(v: &Value, project: &str, ask: &QuickAsk) -> crate::Result<BTreeMap<Id, Value2>> {
    let mut out = BTreeMap::new();
    let list: Vec<(String, Value)> = match v.get("values") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| Some((str_of(x, "series")?.to_string(), x.get("value")?.clone())))
            .collect(),
        Some(Value::Object(o)) => o.iter().map(|(k, x)| (k.clone(), x.clone())).collect(),
        _ => vec![],
    };
    for (sid, raw) in list {
        let Some((_, _, name, kind, _)) = ask.series.iter().find(|(p, id, ..)| p == project && *id == sid) else {
            return Err(invalid(format!("一句話：數值「{sid}」不屬於這個專案")));
        };
        let value = match kind {
            SeriesKind::Set => match &raw {
                Value::Array(a) => {
                    let names: Vec<String> = a.iter().filter_map(|x| x.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from)).collect();
                    if names.is_empty() {
                        continue;
                    }
                    Value2::Names(names)
                }
                Value::String(s) if !s.trim().is_empty() => {
                    Value2::Names(s.split(['、', ',', '，', ';', '；']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect())
                }
                _ => return Err(invalid(format!("一句話：「{name}」要填名稱"))),
            },
            _ => match &raw {
                Value::Number(n) => Value2::Number(n.as_f64().unwrap_or(0.0)),
                Value::String(s) => Value2::Number(s.trim().parse().map_err(|_| invalid(format!("一句話：「{name}」的值不是數字")))?),
                _ => return Err(invalid(format!("一句話：「{name}」要填數字"))),
            },
        };
        out.insert(sid, value);
    }
    Ok(out)
}

// `Value` of the types module, named apart from serde_json's.
use crate::types::Value as Value2;

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(project: Option<&str>) -> QuickAsk {
        QuickAsk {
            text: "今天吃了菠菜和地瓜葉，跑了 30 分鐘".into(),
            today: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
            project: project.map(String::from),
            projects: vec![("p_a".into(), "甲".into(), vec!["t1".into()]), ("p_b".into(), "乙".into(), vec![]), ("p_c".into(), "丙".into(), vec![])],
            milestones: vec![("p_a".into(), "m_1".into(), "目標".into())],
            series: vec![
                ("p_a".into(), "s_set".into(), "名稱們".into(), SeriesKind::Set, "".into()),
                ("p_a".into(), "s_num".into(), "分鐘".into(), SeriesKind::Count, "分".into()),
                ("p_b".into(), "s_other".into(), "別的".into(), SeriesKind::Number, "".into()),
            ],
        }
    }

    #[test]
    fn quick_parse_refuses_unoffered_project() {
        let a = r#"{"do":"entry","project":"p_zzz","confidence":0.9,"text":"x"}"#;
        assert!(matches!(parse(a, &ask(None)), Err(crate::Error::Invalid(_))));
        // A series of another project is refused too.
        let a = r#"{"do":"values","project":"p_a","confidence":0.9,"values":[{"series":"s_other","value":3}]}"#;
        assert!(parse(a, &ask(None)).is_err());
        let a = r#"{"do":"values","project":"p_a","confidence":0.9,"values":[{"series":"s_nope","value":3}]}"#;
        assert!(parse(a, &ask(None)).is_err());
        assert!(parse(r#"{"do":"entry","project":"p_a","confidence":3000}"#, &ask(None)).is_err());
    }

    #[test]
    fn quick_parse_set_series_names() {
        let a = r#"```json
{"do":"entry","project":"p_a","confidence":0.8,"text":"整理過","tags":["t1"],"milestone":"m_1","alternatives":["p_c","p_a","p_x"],
 "values":[{"series":"s_set","value":["菠菜","地瓜葉"]},{"series":"s_num","value":"30"}]}
```"#;
        let p = parse(a, &ask(None)).unwrap();
        assert!(p.id.starts_with("q_") && p.project == "p_a" && p.confidence == 0.8);
        assert_eq!(p.alternatives, vec![("p_c".to_string(), "丙".to_string()), ("p_b".to_string(), "乙".to_string())]);
        let PreviewAction::Entry { entry } = p.action else { panic!() };
        assert_eq!(entry.date, NaiveDate::from_ymd_opt(2026, 12, 2).unwrap());
        assert_eq!(entry.milestone.as_deref(), Some("m_1"));
        assert_eq!(entry.values["s_set"], Value2::Names(vec!["菠菜".into(), "地瓜葉".into()]));
        assert_eq!(entry.values["s_num"], Value2::Number(30.0));
        assert!(entry.id.starts_with("e_"));
    }

    #[test]
    fn quick_parse_forced_project() {
        // The model names another project; the forced one wins.
        let a = r#"{"do":"milestone","project":"p_c","confidence":0.4,"title":"新目標","deadline":"2027-01-31","parent":"m_1"}"#;
        let p = parse(a, &ask(Some("p_a"))).unwrap();
        assert_eq!(p.project, "p_a");
        let PreviewAction::Milestone { milestone } = p.action else { panic!() };
        assert_eq!(milestone.parent.as_deref(), Some("m_1"));
        assert_eq!(milestone.deadline, Some(Deadline::Date { date: NaiveDate::from_ymd_opt(2027, 1, 31).unwrap() }));
        assert!(milestone.id.starts_with("m_"));
        // No deadline, and `values` with nothing is refused.
        let a = r#"{"do":"milestone","project":"p_a","confidence":1,"title":"x"}"#;
        let PreviewAction::Milestone { milestone } = parse(a, &ask(Some("p_a"))).unwrap().action else { panic!() };
        assert!(milestone.deadline.is_none());
        assert!(parse(r#"{"do":"values","confidence":1}"#, &ask(Some("p_a"))).is_err());
    }
}
