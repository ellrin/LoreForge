//! Phrase retrieval.
//!
//! Stage 1 (this file): filter by the structured columns, then rank with
//! tag-first bilingual relevance (facet tags `place`/`tone`/`domain`/`paper`/`trigger`,
//! English words + CJK character bigrams) and priority. Works on every device
//! with no model at all.
//! Stage 2 (later): embedding search + reranker on top of the same filter.

use crate::profile::Phrase;
use crate::text::tokens;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Query {
    pub section: Option<String>,
    pub function: Option<String>,
    pub position: Option<String>,
    /// Free text, e.g. the user's bullet points.
    pub text: Option<String>,
    /// Optional tag/keyword hints (Chinese `place`/`tone` hints or English keywords).
    #[serde(default)]
    pub tags: Vec<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    pub phrase: Phrase,
    pub score: f32,
}

fn matches(field: &str, want: &Option<String>) -> bool {
    match want.as_deref().map(str::trim) {
        None | Some("") => true,
        Some(w) => field.eq_ignore_ascii_case(w) || field.eq_ignore_ascii_case("Any"),
    }
}

/// Split an optional facet prefix (`place:`, `tone:`, `domain:`, `paper:`, `trigger:`)
/// from a tag value. Plain tags return `("", tag)`.
pub fn split_facet(tag: &str) -> (&str, &str) {
    for prefix in ["place", "tone", "domain", "paper", "trigger"] {
        if let Some(rest) = tag.strip_prefix(prefix).and_then(|s| s.strip_prefix(':')) {
            return (prefix, rest.trim());
        }
    }
    ("", tag.trim())
}

/// Map a skeleton / outline paragraph `kind` (e.g. `"Intro turn"`, `"Results key result"`,
/// `"Exposition"`, `"Limitation"`) to a phrase-bank `(function, tag_hints)` pair so drafting
/// retrieves relevant templates even when bullet points are in Chinese.
pub fn map_kind(kind: &str) -> (Option<&'static str>, &'static [&'static str]) {
    let k = kind.trim().to_lowercase();
    if k.is_empty() {
        return (None, &[]);
    }
    if k.contains("intro turn") || k.contains("research gap") || k.contains("gap") || k == "turn" {
        (Some("research_gap"), &["前言/轉折", "研究缺口", "轉折", "對比", "gap", "limitation", "contrast"])
    } else if k.contains("intro origin") || k.contains("origin") || k.contains("contribution") {
        (Some("contribution"), &["前言/動機", "研究貢獻", "提出方法", "動機", "contribution", "propose", "motivation"])
    } else if k.contains("background") || k.contains("context") || k.contains("intro") {
        (Some("background"), &["前言/背景", "研究背景", "背景", "background", "context"])
    } else if k.contains("related") || k.contains("literature") || k.contains("survey") {
        (Some("comparison"), &["文獻回顧", "文獻", "比較", "survey", "prior", "comparison"])
    } else if k.contains("overview") || k.contains("pipeline") || k.contains("workflow") {
        (Some("overview"), &["方法/總覽", "流程", "架構", "overview", "pipeline", "figure"])
    } else if k.contains("exposition") || k.contains("definition") || k.contains("notation") || k.contains("formulation") {
        (Some("definition"), &["方法/定義", "定義", "公式", "說明", "definition", "notation", "denote"])
    } else if k.contains("custom decision") || k.contains("decision") || k.contains("justification") || k.contains("design") {
        (Some("justification"), &["方法/設計", "設計理由", "選擇", "理由", "justification", "design", "adopt"])
    } else if k.contains("data") || k.contains("dataset") || k.contains("setup") || k.contains("implementation") {
        (Some("setup"), &["方法/資料", "實驗設定", "資料集", "dataset", "setup", "training"])
    } else if k.contains("key result") || k.contains("main result") || k.contains("finding") {
        (Some("finding"), &["結果/主要結果", "主要發現", "數據比較", "優於", "finding", "improves", "outperforms", "baseline"])
    } else if k.contains("secondary") || k.contains("comparison") || k.contains("ablation") || k.contains("analysis") {
        (Some("comparison"), &["結果/比較", "消融", "分析", "對比", "comparison", "gain", "ablation"])
    } else if k.contains("limitation") || k.contains("caveat") || k.contains("threat") {
        (Some("limitation"), &["討論/限制", "研究限制", "限制", "不足", "limitation", "constraint"])
    } else if k.contains("future") {
        (Some("future_work"), &["討論/未來", "未來研究", "展望", "future"])
    } else if k.contains("evidence") || k.contains("interpretation") || k.contains("discussion") {
        (Some("evidence"), &["結果/解讀", "討論/詮釋", "討論", "推論", "顯示", "evidence", "indicate", "suggest"])
    } else if k.contains("conclusion") || k.contains("summary") {
        (Some("summary"), &["結論", "總結", "貢獻", "summary", "conclude"])
    } else if k.contains("method") {
        (None, &["方法", "設計", "流程", "method"])
    } else if k.contains("result") {
        (Some("finding"), &["結果", "發現", "數據", "result", "finding"])
    } else {
        (None, &[])
    }
}

/// Tag-first bilingual relevance score for `p` against `want_text` tokens,
/// `want_tag_tokens`, and raw lowercase `raw_hints`.
fn score_phrase(
    p: &Phrase,
    want_text: &HashSet<String>,
    want_tag_tokens: &HashSet<String>,
    raw_hints: &[String],
) -> f32 {
    let mut tag_values: Vec<(&str, String)> = Vec::with_capacity(p.tags.len());
    let mut tag_text = p.function.replace('_', " ");
    for raw in &p.tags {
        let (facet, val) = split_facet(raw);
        if !val.is_empty() {
            tag_text.push(' ');
            tag_text.push_str(val);
            tag_values.push((facet, val.to_lowercase()));
        }
    }
    let have_tags: HashSet<String> = tokens(&tag_text).into_iter().collect();

    // 1. Tag-first direct hint matches (place/tone/trigger/plain tags and function).
    let fn_low = p.function.to_lowercase();
    let fn_spaced = fn_low.replace('_', " ");
    let mut direct_hits: f32 = 0.0;
    if !raw_hints.is_empty() {
        for h in raw_hints {
            let mut best: f32 = 0.0;
            if fn_low == *h || fn_spaced == *h {
                best = best.max(1.0);
            }
            for (facet, val) in &tag_values {
                if val == h || val.contains(h.as_str()) || h.contains(val.as_str()) {
                    let w = match *facet {
                        "place" | "tone" | "trigger" => 1.25,
                        _ => 1.0,
                    };
                    best = best.max(w);
                }
            }
            direct_hits += best;
        }
    }
    let direct_score = if raw_hints.is_empty() {
        0.0
    } else {
        (direct_hits / raw_hints.len() as f32).min(1.5) * 12.0
    };

    // 2. Bilingual token overlap against tags (Chinese points -> Chinese place/tone tags).
    let text_to_tags = if want_text.is_empty() || have_tags.is_empty() {
        0.0
    } else {
        (want_text.intersection(&have_tags).count() as f32 / want_text.len() as f32) * 10.0
    };
    let hints_to_tags = if want_tag_tokens.is_empty() || have_tags.is_empty() {
        0.0
    } else {
        (want_tag_tokens.intersection(&have_tags).count() as f32 / want_tag_tokens.len() as f32) * 8.0
    };

    // 3. Body overlap (template + example + function + tags).
    let mut body_score = 0.0;
    if !want_text.is_empty() || !want_tag_tokens.is_empty() {
        let mut have_all: HashSet<String> = tokens(&format!("{} {}", p.template, p.example)).into_iter().collect();
        have_all.extend(have_tags);
        if !want_text.is_empty() {
            body_score += (want_text.intersection(&have_all).count() as f32 / want_text.len() as f32) * 10.0;
        }
        if !want_tag_tokens.is_empty() {
            body_score += (want_tag_tokens.intersection(&have_all).count() as f32 / want_tag_tokens.len() as f32) * 6.0;
        }
    }

    // Tag-first relevance + body overlap dominate; priority (1-5) breaks ties.
    direct_score + text_to_tags + hints_to_tags + body_score + p.priority as f32 * 0.2
}

fn prepare_query(text: Option<&str>, tags: &[String]) -> (HashSet<String>, HashSet<String>, Vec<String>) {
    let want_text: HashSet<String> = text.map(tokens).unwrap_or_default().into_iter().collect();
    let mut raw_hints: Vec<String> = Vec::new();
    let mut want_tag_tokens: HashSet<String> = HashSet::new();
    for raw in tags {
        let (_, val) = split_facet(raw);
        let low = val.to_lowercase();
        if !low.is_empty() {
            for part in low.split('/').map(str::trim).filter(|s| !s.is_empty()) {
                if !raw_hints.iter().any(|x| x == part) {
                    raw_hints.push(part.to_string());
                }
            }
            if !raw_hints.iter().any(|x| x == &low) {
                raw_hints.push(low);
            }
            want_tag_tokens.extend(tokens(val));
        }
    }
    (want_text, want_tag_tokens, raw_hints)
}

pub fn search(phrases: &[Phrase], q: &Query) -> Vec<Hit> {
    let (want_text, want_tag_tokens, raw_hints) = prepare_query(q.text.as_deref(), &q.tags);
    let mut hits: Vec<Hit> = phrases
        .iter()
        .filter(|p| {
            matches(&p.section, &q.section)
                && matches(&p.function, &q.function)
                && matches(&p.position, &q.position)
        })
        .map(|p| Hit { phrase: p.clone(), score: score_phrase(p, &want_text, &want_tag_tokens, &raw_hints) })
        .collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.phrase.id.cmp(&b.phrase.id)));
    hits.truncate(q.limit.unwrap_or(10).clamp(1, 50));
    hits
}

/// Retrieve transition phrases (`position == "transition"` OR `function == "transition"`),
/// preferring the current `section`, then `"Any"`, and falling back to any other section,
/// scored by bilingual tag + text relevance against `text` and `tags`.
pub fn search_transitions(
    phrases: &[Phrase],
    section: &str,
    text: Option<&str>,
    tags: &[String],
    limit: usize,
) -> Vec<Hit> {
    let (want_text, want_tag_tokens, raw_hints) = prepare_query(text, tags);
    let sec = section.trim();
    let mut hits: Vec<Hit> = phrases
        .iter()
        .filter(|p| p.position.eq_ignore_ascii_case("transition") || p.function.eq_ignore_ascii_case("transition"))
        .map(|p| {
            let sec_bonus = if !sec.is_empty() && !sec.eq_ignore_ascii_case("Any") && p.section.eq_ignore_ascii_case(sec) {
                3.0
            } else if p.section.eq_ignore_ascii_case("Any") {
                1.5
            } else {
                0.0
            };
            let score = score_phrase(p, &want_text, &want_tag_tokens, &raw_hints) + sec_bonus;
            Hit { phrase: p.clone(), score }
        })
        .collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.phrase.id.cmp(&b.phrase.id)));
    hits.truncate(limit.clamp(1, 50));
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: &str, section: &str, function: &str, template: &str, priority: u8) -> Phrase {
        Phrase {
            id: id.into(),
            section: section.into(),
            function: function.into(),
            position: "opening".into(),
            template: template.into(),
            example: String::new(),
            tags: vec![],
            priority,
        }
    }

    #[test]
    fn filters_by_section_and_ranks_by_overlap() {
        let ps = vec![
            p("A", "Introduction", "research_gap", "Despite progress in {field}, {problem} remains unexplored.", 3),
            p("B", "Result", "comparison", "Compared with {baseline}, our method improves {metric}.", 3),
            p("C", "Introduction", "motivation", "Recent work on retrieval has grown rapidly.", 5),
        ];
        let hits = search(&ps, &Query {
            section: Some("Introduction".into()),
            text: Some("problem remains unexplored".into()),
            ..Default::default()
        });
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].phrase.id, "A");
    }

    #[test]
    fn any_section_matches_every_filter() {
        let ps = vec![p("X", "Any", "transition", "In contrast, {x}.", 3)];
        let hits = search(&ps, &Query { section: Some("Method".into()), ..Default::default() });
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn transitions_match_position_and_prefer_current_section() {
        let mut t_method = p("P010", "Method", "contrast", "In contrast to {prev}, we adopt {next}.", 3);
        t_method.position = "transition".into();
        let mut t_result = p("P020", "Result", "elaboration", "Building on these numbers, {detail}.", 4);
        t_result.position = "transition".into();
        let mut t_intro = p("P030", "Introduction", "flow", "Motivated by this gap, {next}.", 5);
        t_intro.position = "transition".into();
        let non_t = p("P001", "Method", "overview", "Figure 1 shows the workflow.", 5);

        let hits = search_transitions(&[non_t, t_method, t_result, t_intro], "Method", Some("contrast adopt"), &[], 3);
        assert_eq!(hits.len(), 3, "finds position==transition rows even with no section==Any");
        assert_eq!(hits[0].phrase.id, "P010", "current section transition ranked first");
        assert!(hits.iter().all(|h| h.phrase.id != "P001"), "non-transition excluded");
    }

    #[test]
    fn chinese_points_and_facet_tags_retrieve_matching_english_phrases() {
        let mut p1 = p("P001", "Introduction", "background", "Deep learning has been widely used in {field}.", 5);
        p1.tags = vec!["place:前言/背景".into(), "tone:客觀陳述".into()];
        let mut p2 = p("P002", "Introduction", "research_gap", "However, existing methods suffer from {problem}.", 3);
        p2.tags = vec!["place:前言/轉折".into(), "tone:對比".into(), "trigger:限制".into()];
        let mut p3 = p("P003", "Introduction", "contribution", "In this study, we propose {method}.", 5);
        p3.tags = vec!["place:前言/動機".into(), "tone:提出主張".into()];

        let (mapped_fn, hints) = map_kind("Intro turn");
        assert_eq!(mapped_fn, Some("research_gap"));
        let hits = search(
            &[p1, p2, p3],
            &Query {
                section: Some("Introduction".into()),
                function: None,
                text: Some("然而現有方法在小資料場景仍有明顯限制與轉折".into()),
                tags: hints.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            },
        );
        assert_eq!(hits[0].phrase.id, "P002", "Chinese points + place/tone tags rank P002 first over higher-priority P001/P003");
        // Score must clearly exceed bare priority (3 * 0.2 = 0.6).
        assert!(hits[0].score > 2.0, "non-zero relevance score: {}", hits[0].score);
    }
}
