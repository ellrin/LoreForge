//! ch-layout: N dashboard specs, each with an optional hero picture description and its parts.

use super::util::*;
use super::{LayoutAsk, LayoutIdea, Prompt};
use crate::types::*;
use serde_json::{Value, json};

pub fn prompt(ask: &LayoutAsk) -> Prompt {
    let system = format!(
        "你是儀表板版面設計助手，使用繁體中文。為一個專案設計 {n} 種不同的儀表板版面，每種都是一份 JSON spec，\
可以另外附一張主視覺圖的描述與部位清單。\n\n\
spec 規則：\n\
- {{\"version\":1,\"columns\":12,\"blocks\":[{{\"type\":積木種類,\"span\":1到12的寬度,…該積木的參數}}]}}。\n\
- 一列放不下（寬度加總超過 columns）就自動換列；最多 16 個積木，hero 最多一個。\n\
- 只能使用下列積木種類，參數裡引用的 id（里程碑、數值、動態資料夾、錨定日名稱）只能用使用者提供的：\n{blocks}\n\n\
主視覺（hero）規則：\n\
- 想要主視覺時，spec 要有一個 hero 積木，並在 hero 欄位寫 description（這張圖畫什麼，一兩句話）與 parts（2 到 8 個部位，每個有 name 與對應的 milestone id 或 null）。\n\
- 部位是圖上可以辨認、可以拉線標示的東西；一個部位對應一個里程碑（沒有適合的就 null）。不想要主視覺就把 hero 設為 null，spec 裡也不要放 hero 積木。\n\
- 圖裡不會有文字或數字，進度由介面疊上去。\n\n\
各種版面之間要有明顯差異（重點不同、排列不同）。保留的版面不要重做；被淘汰的版面是「不要這樣」，避開它們的風格。\n\
輸出 JSON 物件：{{\"ideas\":[{{\"spec\":…,\"hero\":…}}]}}，剛好 {n} 個 idea，不要多餘的文字。",
        n = ask.make,
        blocks = crate::layout::catalog_for_prompt()
    );
    let p = &ask.project;
    let mut u = format!("專案：{}\n", cap_chars(&p.name, MAX_TEXT_FIELD));
    if !p.description.trim().is_empty() {
        u.push_str(&format!("說明：{}\n", cap_chars(&p.description, 1000)));
    }
    if !p.tags.is_empty() {
        u.push_str(&format!("標籤：{}\n", tag_list(&p.tags)));
    }
    for a in &p.anchors {
        u.push_str(&format!("錨定日：{}（{}）\n", cap_chars(&a.name, MAX_TEXT_FIELD), a.date));
    }
    u.push_str("\n里程碑（id｜標題｜父項）：\n");
    for (id, title, parent) in &ask.milestones {
        u.push_str(&format!("- {id}｜{}｜{}\n", cap_chars(title, MAX_TEXT_FIELD), parent.as_deref().unwrap_or("無")));
    }
    u.push_str("\n數值（id｜名稱）：\n");
    for (id, name) in &ask.series {
        u.push_str(&format!("- {id}｜{}\n", cap_chars(name, MAX_TEXT_FIELD)));
    }
    if !ask.folders.is_empty() {
        let f: Vec<String> = ask.folders.iter().map(|f| cap_chars(f, MAX_TEXT_FIELD)).collect();
        u.push_str(&format!("\n動態資料夾：{}\n", f.join("、")));
    }
    if !ask.style.trim().is_empty() {
        u.push_str(&format!("\n風格說明：\n{}\n", cap_chars(&ask.style, 2000)));
    }
    if !ask.prompt.trim().is_empty() {
        u.push_str(&format!("\n這一輪使用者的要求：{}\n", cap_chars(&ask.prompt, 1000)));
    }
    let specs = |label: &str, v: &[Spec], max: usize, u: &mut String| {
        for (i, s) in v.iter().take(max).enumerate() {
            u.push_str(&format!("\n{label} {}：{}\n", i + 1, serde_json::to_string(s).unwrap_or_default()));
        }
    };
    specs("保留的版面", &ask.keep, MAX_KEEP_AVOID, &mut u);
    specs("不要這樣的版面", &ask.avoid, MAX_KEEP_AVOID, &mut u);
    specs("範例版面", &ask.examples, MAX_EXAMPLES, &mut u);
    u.push_str(&format!("\n請做 {} 個新版面。\n", ask.make));
    Prompt { system, user: u, schema: Some(schema()) }
}

fn schema() -> Value {
    json!({
        "type": "object",
        "required": ["ideas"],
        "properties": {"ideas": {"type": "array", "minItems": 1, "items": {
            "type": "object", "required": ["spec"],
            "properties": {
                "spec": {"type": "object", "required": ["version", "blocks"], "properties": {
                    "version": {"type": "integer"}, "columns": {"type": "integer"},
                    "blocks": {"type": "array", "items": {"type": "object", "required": ["type", "span"],
                        "properties": {"type": {"type": "string"}, "span": {"type": "integer"}}}}}},
                "hero": {"type": ["object", "null"], "properties": {
                    "description": {"type": "string"},
                    "parts": {"type": "array", "minItems": 2, "maxItems": 8, "items": {"type": "object",
                        "required": ["name"],
                        "properties": {"name": {"type": "string"}, "milestone": {"type": ["string", "null"]}}}}}}
            }}}}
    })
}

/// Parses the ideas. Milestone ids in hero parts are kept as given (see [`parse_with`]).
pub fn parse(answer: &str, make: usize) -> crate::Result<Vec<LayoutIdea>> {
    parse_inner(answer, make, None)
}

/// Like [`parse`]; a part's milestone id that is not in `milestone_ids` becomes `None`.
pub fn parse_with(answer: &str, make: usize, milestone_ids: &[Id]) -> crate::Result<Vec<LayoutIdea>> {
    parse_inner(answer, make, Some(milestone_ids))
}

fn parse_inner(answer: &str, make: usize, known: Option<&[Id]>) -> crate::Result<Vec<LayoutIdea>> {
    let items = array_answer(answer, &["ideas", "layouts"], "版面")?;
    let mut out = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        match idea(it, known) {
            Ok(x) => out.push(x),
            Err(e) => problems.push(format!("第 {} 個：{e}", i + 1)),
        }
    }
    out.truncate(make.max(1));
    if out.is_empty() {
        return Err(invalid(format!("沒有可用的版面。{}", problems.join("；"))));
    }
    Ok(out)
}

fn idea(v: &Value, known: Option<&[Id]>) -> Result<LayoutIdea, String> {
    let mut sv = v.get("spec").cloned().ok_or("缺少 spec")?;
    if let Some(o) = sv.as_object_mut() {
        o.entry("version").or_insert_with(|| 1.into());
    }
    let spec: Spec = serde_json::from_value(sv).map_err(|e| format!("spec 格式不對（{e}）"))?;
    if spec.blocks.is_empty() {
        return Err("spec 沒有積木".into());
    }
    for b in &spec.blocks {
        if !crate::layout::BLOCKS.iter().any(|d| d.kind == b.kind) {
            return Err(format!("不認得的積木「{}」", b.kind));
        }
    }
    let mut hero = None;
    let mut parts: Vec<(String, Option<Id>)> = Vec::new();
    if let Some(h) = v.get("hero").filter(|h| h.is_object()) {
        let desc = str_of(h, "description").unwrap_or("").to_string();
        for p in h.get("parts").and_then(Value::as_array).into_iter().flatten() {
            let (name, ms) = match p {
                Value::String(s) => (s.trim().to_string(), None),
                Value::Object(_) => (str_of(p, "name").unwrap_or("").to_string(), str_of(p, "milestone").map(String::from)),
                _ => continue,
            };
            if name.is_empty() || parts.iter().any(|(n, _)| *n == name) {
                continue;
            }
            let ms = match (ms, known) {
                (Some(m), Some(k)) if !k.contains(&m) => None,
                (m, _) => m,
            };
            parts.push((name, ms));
        }
        parts.truncate(8);
        if !desc.is_empty() && parts.len() >= 2 {
            hero = Some(HeroMeta { description: desc, parts: parts.iter().map(|(n, _)| n.clone()).collect(), format: "png".into() });
        } else {
            parts.clear();
        }
    }
    Ok(LayoutIdea { spec, hero, parts })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_parse_truncates_and_nulls_unknown_milestones() {
        let a = r#"Here you go:
{"ideas":[
 {"spec":{"version":1,"columns":12,"blocks":[{"type":"hero","span":8},{"type":"milestones","span":4,"root":null}]},
  "hero":{"description":"一幅圖","parts":[{"name":"甲","milestone":"m_1"},{"name":"乙","milestone":"m_zz"},{"name":"丙"}]}},
 {"spec":{"version":1,"blocks":[{"type":"timeline","span":12,"range":"30d"}]},"hero":null},
 {"spec":{"version":1,"blocks":[{"type":"bogus","span":12}]}},
 {"spec":{"version":1,"blocks":[{"type":"note","span":12,"text":"x"}]}}
]} bye"#;
        let known = vec!["m_1".to_string()];
        let v = parse_with(a, 2, &known).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].parts, vec![("甲".into(), Some("m_1".into())), ("乙".into(), None), ("丙".into(), None)]);
        assert_eq!(v[0].hero.as_ref().unwrap().parts, ["甲", "乙", "丙"]);
        assert!(v[1].hero.is_none() && v[1].parts.is_empty());
        // Unknown kind skipped: asking for more than usable returns what came.
        assert_eq!(parse(a, 5).unwrap().len(), 3);
        // Without a known list the ids stay as given.
        assert_eq!(parse(a, 1).unwrap()[0].parts[1].1.as_deref(), Some("m_zz"));
        assert!(parse(r#"{"ideas":[{"spec":{"version":1,"blocks":[{"type":"bogus","span":1}]}}]}"#, 1).is_err());
    }
}
