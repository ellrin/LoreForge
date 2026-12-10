//! Gather Assets (`FlowAssets`) and `lore-icons` keyword-to-id resolution for `lore-flow`
//! (`commons/README.md` §4, `docs/icons.md`).
//!
//! Strictly orthogonal to `lore-notation`: never modifies `@var`, `node.var`, or `vars_new`.

use std::collections::{BTreeMap, HashSet};

use lore_icons::Look;
use lore_notation::{Kind, Notation};
use serde::{Deserialize, Serialize};

use crate::knowledge::{self, Knowledge};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconCandidate {
    pub id: String,
    pub set: String,
    pub title: String,
    pub look: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconGroup {
    pub query: String,
    pub hits: Vec<IconCandidate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetVar {
    pub id: String,
    pub latex: String,
    pub meaning: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetEq {
    pub id: String,
    pub latex: String,
    pub role: String,
    pub animatable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FlowAssets {
    pub icons: Vec<IconGroup>,
    pub variables: Vec<AssetVar>,
    pub equations: Vec<AssetEq>,
    pub modules: Vec<String>,
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct IconResolveResult {
    pub dsl: String,
    pub resolved: Vec<(String, String)>,
    pub unresolved: Vec<String>,
}

pub const CJK_ICON_MAP: &[(&str, &str)] = &[
    ("醫師", "doctor"),
    ("醫生", "doctor"),
    ("臨床", "stethoscope"),
    ("病人", "patient"),
    ("病患", "patient"),
    ("患者", "patient"),
    ("影像", "radiology"),
    ("胸片", "lungs"),
    ("肺", "lungs"),
    ("眼底", "eye"),
    ("眼睛", "eye"),
    ("心臟", "heart"),
    ("腦", "brain"),
    ("神經", "brain"),
    ("資料庫", "database"),
    ("資料集", "database"),
    ("資料", "database"),
    ("模型", "cpu"),
    ("晶片", "cpu"),
    ("網路", "network"),
    ("校準", "adjustments"),
    ("門檻", "adjustments"),
    ("參數", "adjustments"),
    ("鎖定", "lock"),
    ("盲測", "lock"),
    ("加密", "lock"),
    ("安全", "shield"),
    ("標註", "pencil"),
    ("共識", "users"),
    ("團隊", "users"),
    ("使用者", "user"),
    ("審核", "check"),
    ("驗證", "check"),
    ("檢查", "check"),
    ("測試", "flask"),
    ("實驗", "flask"),
    ("報告", "file-text"),
    ("文件", "file-text"),
    ("檔案", "file"),
    ("圖片", "photo"),
    ("照片", "photo"),
    ("圖表", "chart"),
    ("表格", "table"),
    ("程式碼", "code"),
    ("伺服器", "server"),
    ("雲端", "cloud"),
    ("凍結", "snowflake"),
    ("火焰", "flame"),
    ("訓練", "flame"),
    ("搜尋", "search"),
    ("篩選", "filter"),
    ("過濾", "filter"),
    ("醫院", "hospital"),
    ("顯微鏡", "microscope"),
    ("病理", "microscope"),
    ("設定", "settings"),
    ("時間", "clock"),
    ("目標", "target"),
    ("分支", "git-branch"),
    ("警告", "alert-triangle"),
];

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "from", "into", "that", "this", "then", "than", "when", "where",
    "which", "while", "after", "before", "stage", "step", "panel", "figure", "fig", "flow",
    "flowchart", "diagram", "using", "used", "based", "over", "under", "each", "both", "all",
    "only", "also", "have", "has", "are", "was", "were", "not", "but", "our", "their", "set",
];

fn extract_icon_queries(description: &str) -> Vec<String> {
    let mut queries = Vec::new();
    let mut seen = HashSet::new();

    for (zh, en) in CJK_ICON_MAP {
        if description.contains(zh) && seen.insert((*en).to_string()) {
            queries.push((*en).to_string());
        }
    }

    for raw in description.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
        let w = raw.trim_matches('-').to_ascii_lowercase();
        if w.len() < 3 || w.len() > 24 || w.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if STOP_WORDS.contains(&w.as_str()) {
            continue;
        }
        if seen.insert(w.clone()) {
            queries.push(w);
        }
        if queries.len() >= 18 {
            break;
        }
    }
    queries
}

fn look_str(look: Look) -> &'static str {
    match look {
        Look::Line => "line",
        Look::Filled => "filled",
    }
}

fn eq_role(id: &str, meaning: &str) -> &'static str {
    let s = format!("{} {}", id, meaning).to_ascii_lowercase();
    if s.contains("loss") || s.contains("l_") || s.contains("損失") {
        "loss"
    } else if s.contains("calib") || s.contains("platt") || s.contains("temp") || s.contains("校準") {
        "calibration"
    } else if s.contains("auroc") || s.contains("dice") || s.contains("f1") || s.contains("metric") {
        "metric"
    } else if s.contains("enc") || s.contains("proj") || s.contains("attn") || s.contains("conv") {
        "transform"
    } else {
        "other"
    }
}

/// Gather rich candidate assets (icons, notation variables, equations, modules, examples)
/// before drafting a flowchart.
pub fn gather_assets(
    description: &str,
    notation: Option<&Notation>,
    knowledge: &Knowledge,
    look: Look,
) -> FlowAssets {
    let mut icons = Vec::new();
    for query in extract_icon_queries(description) {
        let hits: Vec<IconCandidate> = lore_icons::search(&query, Some(look), 8)
            .into_iter()
            .map(|h| IconCandidate {
                id: h.id,
                set: h.set.to_string(),
                title: h.title,
                look: look_str(h.look).to_string(),
            })
            .collect();
        if !hits.is_empty() {
            icons.push(IconGroup { query, hits });
        }
        if icons.len() >= 10 {
            break;
        }
    }

    let mut variables = Vec::new();
    let mut equations = Vec::new();
    if let Some(n) = notation {
        for e in &n.entries {
            let Some(latex) = e.latex.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let meaning = e
                .meaning
                .as_deref()
                .or(e.meaning_en.as_deref())
                .unwrap_or("")
                .trim()
                .to_string();
            match e.kind {
                Some(Kind::Equation) => {
                    equations.push(AssetEq {
                        id: e.id.clone(),
                        latex: latex.to_string(),
                        role: eq_role(&e.id, &meaning).to_string(),
                        animatable: latex.contains('='),
                    });
                }
                Some(Kind::Symbol) => {
                    variables.push(AssetVar {
                        id: e.id.clone(),
                        latex: latex.to_string(),
                        meaning,
                        source: "notation".to_string(),
                    });
                }
                _ => {}
            }
        }
    }

    let modules = knowledge::pick_modules(description, knowledge, 12)
        .into_iter()
        .map(|p| {
            if p.item.style.is_empty() {
                format!("{}: {}", p.item.kind, p.item.title)
            } else {
                format!("{}/{}: {}", p.item.kind, p.item.style, p.item.title)
            }
        })
        .collect();

    let examples = knowledge::pick_examples(description, knowledge, 4)
        .into_iter()
        .map(|p| format!("{} ({})", p.item.title, p.why))
        .collect();

    FlowAssets {
        icons,
        variables,
        equations,
        modules,
        examples,
    }
}

/// Format gathered assets as a compact prompt block appended to the draft description.
pub fn assets_prompt_block(assets: &FlowAssets) -> String {
    if assets.icons.is_empty() && assets.equations.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n\n[Gathered Assets — prefer these real ids when relevant]");
    if !assets.icons.is_empty() {
        out.push_str("\nAvailable icons (use as `icon=<set:name>` on icon nodes):");
        for g in assets.icons.iter().take(8) {
            let ids: Vec<&str> = g.hits.iter().take(5).map(|h| h.id.as_str()).collect();
            out.push_str(&format!("\n- {}: {}", g.query, ids.join(", ")));
        }
    }
    if !assets.equations.is_empty() {
        out.push_str("\nRegistered equations (keep symbols consistent with paper):");
        for eq in assets.equations.iter().take(8) {
            out.push_str(&format!("\n- @{} ({}): ${}$", eq.id, eq.role, eq.latex));
        }
    }
    out
}

/// Find unresolved `icon=<keyword>` tokens in a DSL string (those without `:` and not valid icon ids).
pub fn find_unresolved_icon_keywords(dsl: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in dsl.lines() {
        for tok in line.split_whitespace() {
            if let Some(raw) = tok.strip_prefix("icon=") {
                let val = raw.trim_matches(|c| c == '"' || c == '\'' || c == ',');
                if !val.is_empty() && !val.contains(':') && !lore_icons::exists(val) && seen.insert(val.to_string()) {
                    out.push(val.to_string());
                }
            }
        }
    }
    out
}

fn replace_icon_token(dsl: &str, keyword: &str, resolved_id: &str) -> String {
    let mut out_lines = Vec::new();
    for line in dsl.lines() {
        let mut rebuilt = String::with_capacity(line.len() + 16);
        let mut rest = line;
        let needle = format!("icon={keyword}");
        while let Some(idx) = rest.find(&needle) {
            let after = idx + needle.len();
            let boundary_before = idx == 0 || rest[..idx].ends_with(char::is_whitespace);
            let boundary_after = after == rest.len()
                || rest[after..].starts_with(|c: char| c.is_whitespace() || c == ',');
            if boundary_before && boundary_after {
                rebuilt.push_str(&rest[..idx]);
                rebuilt.push_str("icon=");
                rebuilt.push_str(resolved_id);
                rest = &rest[after..];
            } else {
                rebuilt.push_str(&rest[..after]);
                rest = &rest[after..];
            }
        }
        rebuilt.push_str(rest);
        out_lines.push(rebuilt);
    }
    let mut joined = out_lines.join("\n");
    if dsl.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// Optional post-draft step: resolve `icon=<keyword>` placeholders into verified `<set>:<name>` ids
/// from `lore-icons` using a single closed-choice LLM call (`flow-icons`).
#[cfg(feature = "llm")]
pub async fn resolve_icons(
    dsl: &str,
    look: Look,
    llm: &dyn crate::llm::Llm,
) -> Result<IconResolveResult, String> {
    let keywords = find_unresolved_icon_keywords(dsl);
    if keywords.is_empty() {
        return Ok(IconResolveResult {
            dsl: dsl.to_string(),
            resolved: vec![],
            unresolved: vec![],
        });
    }

    let mut candidates: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut unresolved = Vec::new();
    for kw in &keywords {
        let hits: Vec<String> = lore_icons::search(kw, Some(look), 8)
            .into_iter()
            .map(|h| h.id)
            .collect();
        if hits.is_empty() {
            unresolved.push(kw.clone());
        } else {
            candidates.insert(kw.clone(), hits);
        }
    }

    if candidates.is_empty() {
        return Ok(IconResolveResult {
            dsl: dsl.to_string(),
            resolved: vec![],
            unresolved,
        });
    }

    let schema = serde_json::json!({
        "type": "object",
        "required": ["picks"],
        "properties": {
            "picks": {
                "type": "object",
                "additionalProperties": { "type": ["string", "null"] }
            }
        }
    });
    let sys = "Pick the best icon id from each keyword's candidate list, or null if none fits. Reply with JSON {\"picks\": {\"<keyword>\": \"<set>:<name>\" | null}} only. Never invent an id outside the candidates.";
    let user = serde_json::to_string_pretty(&serde_json::json!({ "candidates": candidates }))
        .unwrap_or_default();
    let req = lore_llm::LlmRequest::chat(sys.to_string(), vec![lore_llm::Message::user(user)])
        .json(schema);
    let (reply, _) = llm.complete_json("flow-icons", req).await?;

    let mut next_dsl = dsl.to_string();
    let mut resolved = Vec::new();
    let picks = reply.get("picks").and_then(|v| v.as_object());
    for (kw, cand_list) in &candidates {
        let picked = picks
            .and_then(|m| m.get(kw))
            .and_then(|v| v.as_str())
            .filter(|id| cand_list.iter().any(|c| c == id) && lore_icons::exists(id));
        if let Some(id) = picked {
            next_dsl = replace_icon_token(&next_dsl, kw, id);
            resolved.push((kw.clone(), id.to_string()));
        } else {
            unresolved.push(kw.clone());
        }
    }

    Ok(IconResolveResult {
        dsl: next_dsl,
        resolved,
        unresolved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_notation::Entry;

    #[test]
    fn gather_assets_collects_icons_variables_equations_and_examples() {
        let notation = Notation {
            version: 1,
            entries: vec![
                Entry {
                    id: "x".into(),
                    kind: Some(Kind::Symbol),
                    latex: Some("\\boldsymbol{x}".into()),
                    meaning: Some("input chest radiograph".into()),
                    ..Default::default()
                },
                Entry {
                    id: "eq_loss".into(),
                    kind: Some(Kind::Equation),
                    latex: Some("\\mathcal{L} = \\alpha L_1 + L_2".into()),
                    meaning: Some("training loss".into()),
                    ..Default::default()
                },
            ],
            conventional: vec![],
            ignored: vec![],
        };
        let assets = gather_assets(
            "醫師標註胸片影像後送入資料庫與模型驗證",
            Some(&notation),
            &Knowledge::default(),
            Look::Line,
        );
        assert!(!assets.icons.is_empty(), "should find icon candidates for CJK medical concepts");
        assert_eq!(assets.variables.len(), 1);
        assert_eq!(assets.variables[0].id, "x");
        assert_eq!(assets.equations.len(), 1);
        assert_eq!(assets.equations[0].role, "loss");
        assert!(assets.equations[0].animatable);
        let block = assets_prompt_block(&assets);
        assert!(block.contains("Available icons"));
        assert!(block.contains("@eq_loss"));
    }

    #[cfg(feature = "llm")]
    #[test]
    fn resolve_icons_replaces_valid_ids_and_preserves_notation_refs() {
        struct MockLlm(serde_json::Value);
        #[async_trait::async_trait]
        impl crate::llm::Llm for MockLlm {
            async fn complete_json(
                &self,
                _task: &str,
                _req: lore_llm::LlmRequest,
            ) -> Result<(serde_json::Value, String), String> {
                Ok((self.0.clone(), "mock".into()))
            }
        }

        let doc_hits = lore_icons::search("doctor", Some(Look::Line), 4);
        assert!(!doc_hits.is_empty());
        let valid_id = doc_hits[0].id.clone();

        let dsl = "fig study\na: icon \"Review @x\" icon=doctor\nb: icon \"Unknown\" icon=notarealiconxyz\na -> b\n";
        let llm = MockLlm(serde_json::json!({
            "picks": {
                "doctor": valid_id,
                "notarealiconxyz": "fake:does-not-exist"
            }
        }));
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let res = rt.block_on(resolve_icons(dsl, Look::Line, &llm)).unwrap();
        assert_eq!(res.resolved, vec![("doctor".to_string(), valid_id.clone())]);
        assert_eq!(res.unresolved, vec!["notarealiconxyz".to_string()]);
        assert!(res.dsl.contains(&format!("icon={valid_id}")));
        assert!(res.dsl.contains("Review @x"), "must not touch @var notation references");
        assert!(res.dsl.contains("icon=notarealiconxyz"), "invalid id must not be substituted");
    }
}
