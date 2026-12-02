//! ch-image (picture prompt), ch-anchors (part boxes) and ch-svg (fallback picture).

use super::util::*;
use super::Prompt;
use crate::types::*;
use serde_json::{Value, json};

/// One English paragraph (image models do best in English).
pub fn image_prompt(hero: &HeroMeta, style: &str) -> String {
    let parts: Vec<String> = hero.parts.iter().take(8).map(|p| format!("\"{}\"", cap_chars(p, MAX_TEXT_FIELD))).collect();
    let mut s = format!(
        "Create one illustration of the following scene (the description may be written in Chinese): {}. \
Compose the picture so that each of these parts is clearly visible, distinct and well separated from the others, \
with some empty space around each one: {}. ",
        cap_chars(&hero.description, 1000),
        parts.join(", ")
    );
    if !style.trim().is_empty() {
        s.push_str(&format!("Visual style: {}. ", cap_chars(style, 1500)));
    }
    s.push_str(
        "Use a clean, plain, uncluttered background of a single flat colour so that it can be removed easily. \
Do not put any text, letters, numbers, labels, captions or logos anywhere in the picture.",
    );
    s
}

pub fn anchors_prompt(parts: &[String]) -> Prompt {
    let system = "你是影像標註助手。使用者會給你一張圖與一份部位名稱清單，請找出每個部位在圖上的位置，\
回傳方框 box_2d：[ymin, xmin, ymax, xmax]，座標正規化到 0–1000（左上角為 0,0，右下角為 1000,1000）。\
只回報圖上看得到的部位；看不到的就省略，不要猜。part 必須與清單裡的名稱完全相同。\
只輸出 JSON 陣列，不要多餘的文字。"
        .to_string();
    let list: Vec<String> = parts.iter().take(8).map(|p| format!("- {}", cap_chars(p, MAX_TEXT_FIELD))).collect();
    let user = format!("部位清單：\n{}\n\n回傳格式：[{{\"part\":\"名稱\",\"box_2d\":[ymin,xmin,ymax,xmax]}}]", list.join("\n"));
    let schema = json!({
        "type": "array",
        "items": {"type": "object", "required": ["part", "box_2d"], "properties": {
            "part": {"type": "string"},
            "box_2d": {"type": "array", "minItems": 4, "maxItems": 4, "items": {"type": "number"}}}}
    });
    Prompt { system, user, schema: Some(schema) }
}

fn clamp(n: f64) -> u16 {
    if n.is_nan() { 0 } else { n.clamp(0.0, 1000.0).round() as u16 }
}

pub fn anchors_parse(answer: &str, parts: &[String]) -> crate::Result<Vec<HeroAnchor>> {
    let items = array_answer(answer, &["anchors", "parts", "items"], "錨點")?;
    let mut out: Vec<HeroAnchor> = Vec::new();
    for it in &items {
        let Some(name) = str_of(it, "part") else { continue };
        let Some(part) = parts
            .iter()
            .find(|p| p.as_str() == name)
            .or_else(|| parts.iter().find(|p| p.trim().to_lowercase() == name.to_lowercase()))
        else {
            continue;
        };
        if out.iter().any(|a| &a.part == part) {
            continue;
        }
        let Some(b) = it.get("box_2d").or_else(|| it.get("box")).and_then(Value::as_array) else { continue };
        let nums: Vec<f64> = b.iter().filter_map(Value::as_f64).collect();
        if nums.len() != 4 {
            continue;
        }
        let (mut ymin, mut xmin, mut ymax, mut xmax) = (clamp(nums[0]), clamp(nums[1]), clamp(nums[2]), clamp(nums[3]));
        if ymin > ymax {
            std::mem::swap(&mut ymin, &mut ymax);
        }
        if xmin > xmax {
            std::mem::swap(&mut xmin, &mut xmax);
        }
        out.push(HeroAnchor {
            part: part.clone(),
            milestone: None,
            x: ((xmin as u32 + xmax as u32) / 2) as u16,
            y: ((ymin as u32 + ymax as u32) / 2) as u16,
            bbox: Some([ymin, xmin, ymax, xmax]),
            side: LabelSide::Auto,
            manual: false,
        });
    }
    if out.is_empty() {
        return Err(invalid("錨點：回答裡沒有任何要求的部位"));
    }
    Ok(out)
}

pub fn svg_prompt(hero: &HeroMeta, style: &str) -> Prompt {
    let system = "你是向量圖繪製助手。畫一張簡潔的示意圖，輸出單一自成一體的 <svg> 元素：\
- 必須有 viewBox（例如 \"0 0 1000 1000\"），背景透明，不要畫背景方塊。\n\
- 每個指定部位用一個群組 <g id=\"part-名稱\"> 包起來（名稱與清單完全相同），部位之間要清楚分開。\n\
- 只用 svg、g、path、rect、circle、ellipse、line、polyline、polygon、defs、linearGradient、radialGradient、stop、title 這些元素；\
不要 script、不要事件屬性、不要外部連結或圖片、不要 style 的 url()。\n\
- 圖中不要放文字或數字。\n\
只輸出 <svg>…</svg>，不要其他說明。"
        .to_string();
    let parts: Vec<String> = hero.parts.iter().take(8).map(|p| format!("- part-{}", cap_chars(p, MAX_TEXT_FIELD))).collect();
    let mut user = format!("畫面內容：{}\n部位群組 id：\n{}\n", cap_chars(&hero.description, 1000), parts.join("\n"));
    if !style.trim().is_empty() {
        user.push_str(&format!("風格：{}\n", cap_chars(style, 1500)));
    }
    Prompt { system, user, schema: None }
}

/// The first `<svg …>…</svg>` element (nested `<svg>` counted).
pub fn svg_parse(answer: &str) -> crate::Result<String> {
    let lower = answer.to_ascii_lowercase();
    let start = lower
        .match_indices("<svg")
        .map(|(i, _)| i)
        .find(|&i| lower[i + 4..].chars().next().is_some_and(|c| c.is_whitespace() || c == '>'))
        .ok_or_else(|| invalid("SVG：回答裡沒有 <svg> 元素"))?;
    let mut depth = 0usize;
    let mut i = start;
    while i < lower.len() {
        let rest = &lower[i..];
        if rest.starts_with("</svg") {
            let close = rest.find('>').ok_or_else(|| invalid("SVG：結尾標籤不完整"))?;
            depth -= 1;
            i += close + 1;
            if depth == 0 {
                return Ok(answer[start..i].to_string());
            }
        } else if rest.starts_with("<svg") && rest[4..].chars().next().is_some_and(|c| c.is_whitespace() || c == '>') {
            depth += 1;
            i += 4;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    Err(invalid("SVG：缺少 </svg>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_parse_clamps_swaps_centres() {
        let parts = vec!["甲".to_string(), "乙".to_string()];
        let a = r#"```json
[{"part":"甲","box_2d":[100,200,300,400]},
 {"part":"乙","box_2d":[900,1200,-50,800.4]},
 {"part":"不存在","box_2d":[0,0,10,10]},
 {"part":"甲","box_2d":[0,0,1,1]}]
```"#;
        let v = anchors_parse(a, &parts).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].x, v[0].y), (300, 200));
        assert_eq!(v[0].bbox, Some([100, 200, 300, 400]));
        // y: 900 and -50→0 swapped to 0..900; x: 1200→1000, 800 → 800..1000.
        assert_eq!(v[1].bbox, Some([0, 800, 900, 1000]));
        assert_eq!((v[1].x, v[1].y), (900, 450));
        assert!(anchors_parse("[]", &parts).is_err());
    }

    #[test]
    fn svg_parse_extracts_element() {
        let a = "好的\n```svg\n<svg viewBox=\"0 0 10 10\"><g id=\"part-a\"><rect width=\"1\" height=\"1\"/></g></svg>\n```\n<svg></svg>";
        let s = svg_parse(a).unwrap();
        assert!(s.starts_with("<svg viewBox") && s.ends_with("</svg>") && s.contains("part-a") && !s.contains("```"));
        assert!(svg_parse("沒有圖").is_err());
        assert!(svg_parse("<svg viewBox='0 0 1 1'><g>").is_err());
    }

    #[test]
    fn image_prompt_is_english_and_lists_parts() {
        let h = HeroMeta { description: "d".into(), parts: vec!["甲".into(), "乙".into()], format: "png".into() };
        let p = image_prompt(&h, "flat");
        assert!(p.contains("\"甲\"") && p.contains("flat") && p.contains("Do not put any text"));
    }
}
