//! ch-draft: the project's building blocks, as JSON with temporary ids that are remapped.

use super::util::*;
use super::{Draft, Prompt};
use crate::ids;
use crate::types::*;
use chrono::NaiveDate;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

pub fn prompt(intake: &Intake, known_tags: &[String], today: NaiveDate) -> Prompt {
    let system = format!(
        "你是專案規劃助手，使用繁體中文。根據使用者的表單、描述與問答，為這個專案設定追蹤用的積木，輸出一個 JSON 物件。\n\n\
{BUILDING_BLOCKS}\n\n\
輸出格式與規則：\n\
- 你自己給 series、milestones、sources 每一項一個暫時的 id（例如 \"s1\"、\"m1\"、\"c1\"），只用來在項目之間互相引用：\
milestone.parent、progress.series（counter、series_goal）、source.outputs.series、reminder.milestone。程式之後會換成正式 id。\n\
- anchors：把表單裡的關鍵日期原樣列入（name、date），需要時可再加；相對期限與 before_anchor 提醒只能用 anchors 裡有的名稱。\n\
- milestone.deadline：null、{{\"kind\":\"date\",\"date\":\"YYYY-MM-DD\"}} 或 {{\"kind\":\"relative\",\"anchor\":\"名稱\",\"offset_days\":-30}}。\n\
- milestone.progress 的 kind 只能是 manual、checklist、counter、series_goal、children、brain、reader、folder。\n\
- source.kind 只能是 feed、page、search、local；feed 要有 url，page 要有 url，search 要有 query，local 要有 path；網址必須是 http 或 https。\
source.schedule：{{\"every\":\"manual\"}}、{{\"every\":\"daily\",\"at\":\"HH:MM\"}}、{{\"every\":\"hours\",\"hours\":N}}、{{\"every\":\"weekly\",\"weekday\":0到6（0=週一，6=週日），\"at\":\"HH:MM\"}}。\
來源只在使用者的描述真的需要外部資訊時才提議，且只提議你有把握的網址。\n\
- reminder：{{\"when\":\"daily\",\"at\":\"HH:MM\"}}、{{\"when\":\"before_deadline\",\"milestone\":暫時id,\"days\":N}}、{{\"when\":\"before_anchor\",\"anchor\":名稱,\"days\":N}}，text 為提醒文字。\n\
- 項目不要太多：數值與里程碑各以必要為限；用不到的積木就給空陣列。\n\
- 所有名稱與文字用繁體中文；標籤優先使用已有的標籤。\n\
只輸出 JSON，不要多餘的文字。"
    );
    let f = &intake.form;
    let mut u = format!("今天：{today}\n專案名稱：{}\n", cap_chars(&f.name, MAX_TEXT_FIELD));
    if !f.summary.trim().is_empty() {
        u.push_str(&format!("一句話說明：{}\n", cap_chars(&f.summary, MAX_TEXT_FIELD)));
    }
    match (f.has_deadline, f.deadline) {
        (true, Some(d)) => u.push_str(&format!("總期限：{d}\n")),
        (true, None) => u.push_str("有總期限（日期未定）\n"),
        _ => u.push_str("沒有總期限\n"),
    }
    for a in &f.anchors {
        u.push_str(&format!("關鍵日期：{}＝{}\n", cap_chars(&a.name, MAX_TEXT_FIELD), a.date));
    }
    if !f.description.trim().is_empty() {
        u.push_str(&format!("描述：\n{}\n", cap_chars(&f.description, 4000)));
    }
    for (i, q) in intake.questions.iter().enumerate() {
        let Some(a) = intake.answers.iter().find(|a| a.question == q.id) else { continue };
        let mut picked: Vec<String> =
            a.picked.iter().filter_map(|&k| q.options.get(k)).map(|s| cap_chars(s, MAX_TEXT_FIELD)).collect();
        if let Some(o) = a.other.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            picked.push(format!("其他：{}", cap_chars(o, MAX_TEXT_FIELD)));
        }
        if picked.is_empty() {
            continue;
        }
        u.push_str(&format!("問答 {}：{} → {}\n", i + 1, cap_chars(&q.text, MAX_TEXT_FIELD), picked.join("；")));
    }
    u.push_str(&format!("\n已有的標籤：{}\n", tag_list(known_tags)));
    Prompt { system, user: u, schema: Some(schema()) }
}

fn schema() -> Value {
    let progress = json!({
        "type": "object", "required": ["kind"],
        "properties": {
            "kind": {"type": "string", "enum": ["manual","checklist","counter","series_goal","children","brain","reader","folder"]},
            "pct": {"type": "number"},
            "items": {"type": "array", "items": {"type": "object", "required": ["text"],
                "properties": {"text": {"type": "string"}, "done": {"type": "boolean"}}}},
            "series": {"type": "string"}, "target": {"type": "number"}, "baseline": {"type": "number"},
            "query": {"type": "object", "properties": {
                "tags": {"type": "array", "items": {"type": "string"}},
                "kinds": {"type": "array", "items": {"type": "string"}},
                "ids": {"type": "array", "items": {"type": "string"}}}},
            "papers": {"type": "array", "items": {"type": "string"}},
            "folder": {"type": "string"}, "path": {"type": "string"},
            "done": {"type": "object"}
        }
    });
    let tags = json!({"type": "array", "items": {"type": "string"}});
    json!({
        "type": "object",
        "required": ["tags", "anchors", "series", "milestones", "sources", "reminders"],
        "properties": {
            "tags": tags,
            "anchors": {"type": "array", "items": {"type": "object", "required": ["name", "date"],
                "properties": {"name": {"type": "string"}, "date": {"type": "string"}}}},
            "series": {"type": "array", "items": {"type": "object", "required": ["id", "name", "kind"],
                "properties": {
                    "id": {"type": "string"}, "name": {"type": "string"}, "unit": {"type": "string"},
                    "kind": {"type": "string", "enum": ["number", "count", "set"]},
                    "period": {"type": "string", "enum": ["day", "week", "month"]},
                    "aggregate": {"type": "string", "enum": ["last", "sum", "avg", "min", "max", "unique"]},
                    "tags": tags}}},
            "milestones": {"type": "array", "items": {"type": "object", "required": ["id", "title", "progress"],
                "properties": {
                    "id": {"type": "string"}, "parent": {"type": ["string", "null"]}, "title": {"type": "string"},
                    "tags": tags, "start": {"type": ["string", "null"]}, "weight": {"type": "number"},
                    "deadline": {"type": ["object", "null"]},
                    "progress": progress}}},
            "sources": {"type": "array", "items": {"type": "object", "required": ["id", "name", "kind"],
                "properties": {
                    "id": {"type": "string"}, "name": {"type": "string"},
                    "kind": {"type": "string", "enum": ["feed", "page", "search", "local"]},
                    "url": {"type": "string"}, "query": {"type": "string"}, "max_items": {"type": "integer"},
                    "path": {"type": "string"}, "folder": {"type": "string"},
                    "schedule": {"type": "object"}, "outputs": {"type": "object"}, "tags": tags}}},
            "reminders": {"type": "array", "items": {"type": "object", "required": ["when"],
                "properties": {
                    "when": {"type": "string", "enum": ["daily", "before_deadline", "before_anchor"]},
                    "at": {"type": "string"}, "milestone": {"type": "string"}, "anchor": {"type": "string"},
                    "days": {"type": "integer"}, "text": {"type": "string"}}}}
        }
    })
}

fn arr(root: &Value, k: &str) -> Vec<Value> {
    root.get(k).and_then(Value::as_array).cloned().unwrap_or_default()
}

fn obj(v: &Value, what: &str) -> crate::Result<Map<String, Value>> {
    v.as_object().cloned().ok_or_else(|| invalid(format!("{what}：格式不對")))
}

/// "08:00" → "08:00:00" (chrono wants seconds).
fn fix_time(m: &mut Map<String, Value>) {
    if let Some(Value::String(s)) = m.get_mut("at")
        && s.matches(':').count() == 1
    {
        s.push_str(":00");
    }
}

fn remap(map: &HashMap<String, String>, v: Option<&Value>, what: &str) -> crate::Result<Option<String>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => map
            .get(s.trim())
            .cloned()
            .map(Some)
            .ok_or_else(|| invalid(format!("{what}引用了不存在的項目「{s}」"))),
        _ => Err(invalid(format!("{what}的引用格式不對"))),
    }
}

fn collect_ids(items: &[Value], prefix: &str, what: &str) -> crate::Result<HashMap<String, String>> {
    let mut m = HashMap::new();
    for it in items {
        if let Some(t) = str_of(it, "id")
            && m.insert(t.to_string(), ids::new(prefix)).is_some()
        {
            return Err(invalid(format!("{what}的暫時 id「{t}」重複")));
        }
    }
    Ok(m)
}

fn tags_of(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in v.get("tags").and_then(Value::as_array).into_iter().flatten() {
        if let Some(s) = t.as_str().map(str::trim).filter(|s| !s.is_empty())
            && !out.iter().any(|x| norm_tag(x) == norm_tag(s))
        {
            out.push(s.to_string());
        }
    }
    out
}

pub fn parse(answer: &str, known_tags: &[String], today: NaiveDate) -> crate::Result<Draft> {
    parse_with(answer, known_tags, today, &[])
}

/// Like [`parse`], with the anchors of the intake form that relative deadlines and reminders
/// may also use (the model is asked to copy them into `anchors`, but may forget).
pub fn parse_with(answer: &str, known_tags: &[String], today: NaiveDate, intake_anchors: &[Anchor]) -> crate::Result<Draft> {
    let root = extract_json(answer, is_object).ok_or_else(|| invalid("草稿：回答裡找不到 JSON 物件"))?;

    let mut draft = Draft { tags: tags_of(&root), ..Default::default() };

    // Anchors.
    for a in arr(&root, "anchors") {
        let name = str_of(&a, "name").ok_or_else(|| invalid("錨定日缺少名稱"))?;
        let date: NaiveDate = a
            .get("date")
            .and_then(Value::as_str)
            .and_then(|s| s.trim().parse().ok())
            .ok_or_else(|| invalid(format!("錨定日「{name}」的日期不對（要 YYYY-MM-DD）")))?;
        if !draft.anchors.iter().any(|x| x.name == name) {
            draft.anchors.push(Anchor { name: name.to_string(), date });
        }
    }
    let anchor_names: HashSet<String> =
        draft.anchors.iter().map(|a| a.name.clone()).chain(intake_anchors.iter().map(|a| a.name.clone())).collect();

    // Series.
    let series_raw = arr(&root, "series");
    let smap = collect_ids(&series_raw, ids::SERIES, "數值")?;
    for s in &series_raw {
        let mut m = obj(s, "數值")?;
        let name = str_of(s, "name").ok_or_else(|| invalid("數值缺少名稱"))?.to_string();
        let new_id = str_of(s, "id").and_then(|t| smap.get(t).cloned()).unwrap_or_else(|| ids::new(ids::SERIES));
        m.insert("id".into(), new_id.into());
        let kind = str_of(s, "kind").ok_or_else(|| invalid(format!("數值「{name}」缺少 kind")))?;
        let (dp, da) = match kind {
            "number" => ("week", "last"),
            "count" => ("week", "sum"),
            "set" => ("week", "unique"),
            _ => return Err(invalid(format!("數值「{name}」的 kind「{kind}」不認得"))),
        };
        m.entry("period").or_insert_with(|| dp.into());
        m.entry("aggregate").or_insert_with(|| da.into());
        let def: SeriesDef = serde_json::from_value(Value::Object(m)).map_err(|e| invalid(format!("數值「{name}」：{e}")))?;
        if (def.kind == SeriesKind::Set) != (def.aggregate == Aggregate::Unique) {
            return Err(invalid(format!("數值「{name}」：unique 只能用於 set，set 也只能用 unique")));
        }
        draft.series.push(def);
    }

    // Milestones.
    let ms_raw = arr(&root, "milestones");
    let mmap = collect_ids(&ms_raw, ids::MILESTONE, "里程碑")?;
    for (idx, v) in ms_raw.iter().enumerate() {
        let mut m = obj(v, "里程碑")?;
        let title = str_of(v, "title").ok_or_else(|| invalid("里程碑缺少標題"))?.to_string();
        let tmp = str_of(v, "id").unwrap_or("");
        let new_id = mmap.get(tmp).cloned().unwrap_or_else(|| ids::new(ids::MILESTONE));
        if !tmp.is_empty() && remap(&mmap, v.get("parent"), "")?.as_deref() == Some(new_id.as_str()) {
            return Err(invalid(format!("里程碑「{title}」的父項是它自己")));
        }
        let parent = remap(&mmap, v.get("parent"), &format!("里程碑「{title}」的 parent"))?;
        m.insert("id".into(), new_id.into());
        m.insert("parent".into(), parent.map(Value::from).unwrap_or(Value::Null));
        m.insert("created".into(), today.to_string().into());
        m.entry("order").or_insert_with(|| (idx as i64).into());
        if m.get("start").is_some_and(|s| s.as_str().is_some_and(|s| s.trim().is_empty())) {
            m.insert("start".into(), Value::Null);
        }
        // Progress references.
        let prog = m.get_mut("progress").and_then(Value::as_object_mut).ok_or_else(|| invalid(format!("里程碑「{title}」缺少 progress")))?;
        if matches!(prog.get("kind").and_then(Value::as_str), Some("counter" | "series_goal")) {
            let new = remap(&smap, prog.get("series"), &format!("里程碑「{title}」的進度"))?
                .ok_or_else(|| invalid(format!("里程碑「{title}」的進度缺少 series")))?;
            prog.insert("series".into(), new.into());
        }
        if matches!(prog.get("kind").and_then(Value::as_str), Some("series_goal")) {
            prog.entry("baseline").or_insert_with(|| 0.into());
        }
        let ms: Milestone = serde_json::from_value(Value::Object(m)).map_err(|e| invalid(format!("里程碑「{title}」：{e}")))?;
        check_milestone(&ms, &anchor_names)?;
        draft.milestones.push(ms);
    }

    // Sources.
    for s in arr(&root, "sources") {
        let mut m = obj(&s, "來源")?;
        let name = str_of(&s, "name").ok_or_else(|| invalid("來源缺少名稱"))?.to_string();
        m.insert("id".into(), ids::new(ids::SOURCE).into());
        let kind = str_of(&s, "kind").unwrap_or("");
        match kind {
            "feed" | "page" => {
                let url = str_of(&s, "url").unwrap_or("");
                if !is_http(url) {
                    return Err(invalid(format!("來源「{name}」的網址必須是 http 或 https")));
                }
            }
            "search" => {
                if str_of(&s, "query").is_none() {
                    return Err(invalid(format!("來源「{name}」缺少 query")));
                }
            }
            "local" => {
                if str_of(&s, "path").is_none() {
                    return Err(invalid(format!("來源「{name}」缺少 path")));
                }
            }
            _ => return Err(invalid(format!("來源「{name}」的 kind「{kind}」不認得（只能 feed、page、search、local）"))),
        }
        if let Some(Value::Number(n)) = m.get("max_items").cloned() {
            m.insert("max_items".into(), n.as_u64().unwrap_or(5).clamp(1, 20).into());
        }
        if str_of(&s, "folder").is_none() {
            m.insert("folder".into(), name.clone().into());
        }
        match m.get_mut("schedule") {
            Some(Value::Object(sch)) => fix_time(sch),
            _ => {
                m.insert("schedule".into(), json!({"every": "manual"}));
            }
        }
        // outputs.series refers to a series of the draft.
        if let Some(Value::Object(o)) = m.get_mut("outputs") {
            let new = remap(&smap, o.get("series"), &format!("來源「{name}」的 outputs.series"))?;
            o.insert("series".into(), new.map(Value::from).unwrap_or(Value::Null));
        }
        let src: SourceDef = serde_json::from_value(Value::Object(m)).map_err(|e| invalid(format!("來源「{name}」：{e}")))?;
        if let Schedule::Hours { hours: 0 } = src.schedule {
            return Err(invalid(format!("來源「{name}」的間隔不能是 0 小時")));
        }
        draft.sources.push(src);
    }

    // Reminders.
    for r in arr(&root, "reminders") {
        let mut m = obj(&r, "提醒")?;
        m.insert("id".into(), ids::new(ids::REMINDER).into());
        fix_time(&mut m);
        match str_of(&r, "when") {
            Some("before_deadline") => {
                let new = remap(&mmap, r.get("milestone"), "提醒的 milestone")?.ok_or_else(|| invalid("提醒缺少 milestone"))?;
                m.insert("milestone".into(), new.into());
            }
            Some("before_anchor") => {
                let a = str_of(&r, "anchor").unwrap_or("");
                if !anchor_names.contains(a) {
                    return Err(invalid(format!("提醒用了不存在的錨定日「{a}」")));
                }
            }
            Some("daily") => {}
            other => return Err(invalid(format!("提醒的 when「{}」不認得", other.unwrap_or("")))),
        }
        let rem: Reminder = serde_json::from_value(Value::Object(m)).map_err(|e| invalid(format!("提醒：{e}")))?;
        draft.reminders.push(rem);
    }

    // New tags: those not known after normalization.
    let known: HashSet<String> = known_tags.iter().map(|t| norm_tag(t)).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let all = draft
        .tags
        .iter()
        .chain(draft.series.iter().flat_map(|s| s.tags.iter()))
        .chain(draft.milestones.iter().flat_map(|m| m.tags.iter()))
        .chain(draft.sources.iter().flat_map(|s| s.tags.iter()));
    for t in all {
        let k = norm_tag(t);
        if !k.is_empty() && !known.contains(&k) && seen.insert(k) {
            draft.new_tags.push(t.clone());
        }
    }
    Ok(draft)
}

fn is_http(u: &str) -> bool {
    let l = u.trim().to_ascii_lowercase();
    (l.starts_with("http://") && l.len() > 7) || (l.starts_with("https://") && l.len() > 8)
}

fn check_milestone(m: &Milestone, anchors: &HashSet<String>) -> crate::Result<()> {
    let t = &m.title;
    if !(m.weight.is_finite() && m.weight > 0.0) {
        return Err(invalid(format!("里程碑「{t}」的 weight 要大於 0")));
    }
    if let Some(Deadline::Relative { anchor, .. }) = &m.deadline
        && !anchors.contains(anchor)
    {
        return Err(invalid(format!("里程碑「{t}」的相對期限用了不存在的錨定日「{anchor}」")));
    }
    match &m.progress {
        Progress::Manual { pct } if !(0.0..=100.0).contains(pct) => Err(invalid(format!("里程碑「{t}」的 pct 要在 0–100"))),
        Progress::Checklist { items } if items.is_empty() => Err(invalid(format!("里程碑「{t}」的清單是空的"))),
        Progress::Counter { target, baseline, .. } if !(target.is_finite() && *target > *baseline) => {
            Err(invalid(format!("里程碑「{t}」的 counter 目標要大於 baseline")))
        }
        Progress::SeriesGoal { target, baseline, .. } if !(target.is_finite() && baseline.is_finite() && target != baseline) => {
            Err(invalid(format!("里程碑「{t}」的 series_goal 目標不能等於 baseline")))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    }

    const GOOD: &str = r#"```json
{"tags":["Deep Learning","alpha"],
 "anchors":[{"name":"終點","date":"2027-07-04"}],
 "series":[{"id":"s1","name":"數量","kind":"count","unit":"個"},
           {"id":"s2","name":"名稱們","kind":"set","tags":["new_tag"]}],
 "milestones":[
   {"id":"m1","title":"總目標","progress":{"kind":"children"},"deadline":{"kind":"relative","anchor":"終點","offset_days":-7}},
   {"id":"m2","parent":"m1","title":"子目標","progress":{"kind":"counter","series":"s1","target":100},"deadline":{"kind":"date","date":"2027-03-01"}}],
 "sources":[{"id":"x","name":"站","kind":"feed","url":"https://example.com/a.xml","schedule":{"every":"daily","at":"08:30"},"outputs":{"feed":true,"series":"s1"}}],
 "reminders":[{"when":"before_deadline","milestone":"m2","days":3,"text":"快到了"},{"when":"daily","at":"21:00"}]}
```"#;

    #[test]
    fn draft_parse_remaps_ids_and_refs() {
        let d = parse(GOOD, &[], today()).unwrap();
        assert_eq!(d.series.len(), 2);
        assert!(d.series[0].id.starts_with("s_") && d.milestones[0].id.starts_with("m_"));
        assert_eq!(d.milestones[1].parent.as_deref(), Some(d.milestones[0].id.as_str()));
        match &d.milestones[1].progress {
            Progress::Counter { series, baseline, .. } => {
                assert_eq!(series, &d.series[0].id);
                assert_eq!(*baseline, 0.0);
            }
            p => panic!("{p:?}"),
        }
        assert_eq!(d.milestones[1].created, today());
        assert_eq!(d.sources[0].outputs.series.as_deref(), Some(d.series[0].id.as_str()));
        assert!(d.sources[0].id.starts_with("src_"));
        match &d.reminders[0].when {
            ReminderWhen::BeforeDeadline { milestone, days } => {
                assert_eq!(milestone, &d.milestones[1].id);
                assert_eq!(*days, 3);
            }
            w => panic!("{w:?}"),
        }
        assert_eq!(d.series[1].aggregate, Aggregate::Unique);
    }

    #[test]
    fn draft_parse_rejects_unknown_ref() {
        let bad = GOOD.replace("\"series\":\"s1\",\"target\"", "\"series\":\"zz\",\"target\"");
        assert!(matches!(parse(&bad, &[], today()), Err(crate::Error::Invalid(_))));
        let bad = GOOD.replace("\"parent\":\"m1\"", "\"parent\":\"nope\"");
        assert!(parse(&bad, &[], today()).is_err());
        let bad = GOOD.replace("\"milestone\":\"m2\"", "\"milestone\":\"nope\"");
        assert!(parse(&bad, &[], today()).is_err());
    }

    #[test]
    fn draft_parse_new_tags_detected() {
        let known = vec!["deep_learning".to_string(), "ALPHA".to_string()];
        let d = parse(GOOD, &known, today()).unwrap();
        assert_eq!(d.new_tags, vec!["new_tag".to_string()]);
    }

    #[test]
    fn draft_parse_relative_deadline_needs_anchor() {
        let bad = GOOD.replace("\"anchor\":\"終點\"", "\"anchor\":\"別處\"");
        assert!(parse(&bad, &[], today()).is_err());
        // An anchor from the intake form is accepted by the `_with` variant.
        let a = Anchor { name: "別處".into(), date: today() };
        assert!(parse_with(&bad, &[], today(), &[a]).is_ok());
    }
}
