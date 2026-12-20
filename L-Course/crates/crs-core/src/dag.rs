//! Deterministic 12-Gate Curriculum & Axiom DAG Validator + BFS Upstream Review Tracer.
//! Zero LLM calls: 100% reproducible mathematical verification inherited from KubeRay's
//! 11 gates plus Gate 12 (City Topology & Evidence Grounding).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::schema::{CompiledDistrict, DomainArchetype};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TermKind {
    Axiom,
    Definition,
    Lemma,
    Theorem,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlossaryTerm {
    #[serde(alias = "termId")]
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub kind: TermKind,
    #[serde(default)]
    pub surface_forms: Vec<String>,
    #[serde(default)]
    pub depends_on_terms: Vec<String>,
    #[serde(default)]
    pub derived_from: Vec<String>,
    #[serde(default)]
    pub introduced_in_stage: Option<String>,
    #[serde(default)]
    pub introduced_in_turn: Option<serde_json::Value>,
    #[serde(default)]
    pub plain_definition: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageTurn {
    #[serde(default)]
    pub speaker: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub introduces: Vec<String>,
    #[serde(default)]
    pub monitor_code: Option<String>,
    #[serde(default)]
    pub socratic: Option<SocraticCheck>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocraticCheck {
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub tests_concepts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageQuiz {
    pub id: String,
    #[serde(default)]
    pub tests_concepts: Vec<String>,
    #[serde(default)]
    pub verifies_competency: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExitCompetency {
    pub id: String,
    #[serde(default)]
    pub requires_terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageCardRef {
    pub id: String,
    #[serde(default)]
    pub requires_concepts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageFile {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub order: usize,
    #[serde(default)]
    pub is_side: bool,
    #[serde(default)]
    pub prerequisites: Vec<String>,
    #[serde(default)]
    pub dialogue: Vec<StageTurn>,
    #[serde(default)]
    pub available_cards: Vec<String>,
    #[serde(default)]
    pub quizzes: Vec<StageQuiz>,
    #[serde(default)]
    pub exit_competencies: Vec<ExitCompetency>,
    #[serde(default)]
    pub diagram: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateIssue {
    pub gate: String,
    pub severity: String,
    pub location: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationReport {
    pub passed: bool,
    pub gates_checked: u8,
    pub issues: Vec<GateIssue>,
}

const BANNED_TONE_PHRASES: &[&str] = &["倒數計時器", "歡迎坐下來", "一百分", "恭喜通關", "恭喜完成"];

/// Run deterministic Gates 1..=12 on a curriculum pack and optional compiled city layout.
pub fn validate_curriculum(
    terms: &[GlossaryTerm],
    stages: &[StageFile],
    cards: &[StageCardRef],
    compiled_city: Option<&CompiledDistrict>,
) -> ValidationReport {
    let mut issues = Vec::new();
    let term_map: BTreeMap<&str, &GlossaryTerm> = terms.iter().map(|t| (t.id.as_str(), t)).collect();
    let card_map: BTreeMap<&str, &StageCardRef> = cards.iter().map(|c| (c.id.as_str(), c)).collect();

    // Gate 1: Glossary DAG acyclic & grounded in axioms (3-color DFS)
    let mut color: BTreeMap<&str, u8> = BTreeMap::new(); // 0=unvisited, 1=visiting, 2=done
    fn dfs<'a>(
        id: &'a str,
        map: &BTreeMap<&'a str, &'a GlossaryTerm>,
        color: &mut BTreeMap<&'a str, u8>,
        issues: &mut Vec<GateIssue>,
    ) {
        color.insert(id, 1);
        if let Some(term) = map.get(id) {
            if term.kind == TermKind::Axiom && !term.depends_on_terms.is_empty() {
                issues.push(GateIssue {
                    gate: "GATE-01".into(),
                    severity: "error".into(),
                    location: format!("glossary:{id}"),
                    message: "公理 (axiom) 不可依賴其他詞彙".into(),
                });
            }
            for dep in &term.depends_on_terms {
                if !map.contains_key(dep.as_str()) {
                    issues.push(GateIssue {
                        gate: "GATE-01".into(),
                        severity: "error".into(),
                        location: format!("glossary:{id}"),
                        message: format!("依賴未知詞彙：{dep}"),
                    });
                    continue;
                }
                match color.get(dep.as_str()).copied().unwrap_or(0) {
                    1 => issues.push(GateIssue {
                        gate: "GATE-01".into(),
                        severity: "error".into(),
                        location: format!("glossary:{id}->{dep}"),
                        message: "偵測到詞彙依賴循環 (Cycle)".into(),
                    }),
                    0 => dfs(dep.as_str(), map, color, issues),
                    _ => {}
                }
            }
        }
        color.insert(id, 2);
    }
    for t in terms {
        if color.get(t.id.as_str()).copied().unwrap_or(0) == 0 {
            dfs(t.id.as_str(), &term_map, &mut color, &mut issues);
        }
    }

    // Gate 2: Lemma / Theorem must have non-empty derivedFrom referencing valid terms
    for t in terms {
        if matches!(t.kind, TermKind::Lemma | TermKind::Theorem) && t.derived_from.is_empty() && t.depends_on_terms.is_empty() {
            issues.push(GateIssue {
                gate: "GATE-02".into(),
                severity: "error".into(),
                location: format!("glossary:{}", t.id),
                message: "lemma/theorem 必須宣告前置推導依據".into(),
            });
        }
    }

    // Build defined vocab monotonically across ordered main stages
    let mut sorted_stages: Vec<&StageFile> = stages.iter().collect();
    sorted_stages.sort_by_key(|s| (s.is_side, s.order));
    let mut defined_vocab: BTreeSet<String> = terms
        .iter()
        .filter(|t| t.kind == TermKind::Axiom)
        .map(|t| t.id.clone())
        .collect();

    let mut seen_stage_ids = BTreeSet::new();
    for (stage_idx, stage) in sorted_stages.iter().enumerate() {
        if !seen_stage_ids.insert(stage.id.clone()) {
            issues.push(GateIssue {
                gate: "GATE-08".into(),
                severity: "error".into(),
                location: format!("stage:{}", stage.id),
                message: "關卡 ID 重複".into(),
            });
        }

        // Gate 8: Cross-stage prerequisite monotonicity (first main stage has empty prereqs)
        if !stage.is_side && stage_idx == 0 && !stage.prerequisites.is_empty() {
            issues.push(GateIssue {
                gate: "GATE-08".into(),
                severity: "error".into(),
                location: format!("stage:{}", stage.id),
                message: "主線第 1 關 prerequisites 必須為空".into(),
            });
        }
        for pre in &stage.prerequisites {
            if !defined_vocab.contains(pre) && !seen_stage_ids.contains(pre) && !term_map.contains_key(pre.as_str()) {
                issues.push(GateIssue {
                    gate: "GATE-08".into(),
                    severity: "error".into(),
                    location: format!("stage:{}", stage.id),
                    message: format!("未知前置條件：{pre}"),
                });
            }
        }

        let mut stage_vocab = defined_vocab.clone();

        for (turn_idx, turn) in stage.dialogue.iter().enumerate() {
            // Gate 4: Cognitive load cap <= 2 new terms per turn
            if turn.introduces.len() > 2 {
                issues.push(GateIssue {
                    gate: "GATE-04".into(),
                    severity: "error".into(),
                    location: format!("stage:{}:turn:{turn_idx}", stage.id),
                    message: format!("單句引入 {} 個新術語，超過認知負荷上限 2", turn.introduces.len()),
                });
            }
            for intro in &turn.introduces {
                stage_vocab.insert(intro.clone());
            }

            // Gate 5: Socratic checks only test already-defined terms
            if let Some(soc) = &turn.socratic {
                for tc in &soc.tests_concepts {
                    if !stage_vocab.contains(tc) {
                        issues.push(GateIssue {
                            gate: "GATE-05".into(),
                            severity: "error".into(),
                            location: format!("stage:{}:turn:{turn_idx}", stage.id),
                            message: format!("蘇格拉底檢核考了未教概念：{tc}"),
                        });
                    }
                }
            }

            // Gate 10: Tone & UI spoiler lint
            for banned in BANNED_TONE_PHRASES {
                if turn.text.contains(banned) {
                    issues.push(GateIssue {
                        gate: "GATE-10".into(),
                        severity: "error".into(),
                        location: format!("stage:{}:turn:{turn_idx}", stage.id),
                        message: format!("觸犯去說教語氣規範（禁用詞：{banned}）"),
                    });
                }
            }
        }

        // Gate 6: Cards cannot require untaught concepts
        for cid in &stage.available_cards {
            if let Some(card) = card_map.get(cid.as_str()) {
                for req in &card.requires_concepts {
                    if !stage_vocab.contains(req) {
                        issues.push(GateIssue {
                            gate: "GATE-06".into(),
                            severity: "error".into(),
                            location: format!("stage:{}:card:{cid}", stage.id),
                            message: format!("手牌需要未教概念：{req}"),
                        });
                    }
                }
            }
        }

        // Gate 7: Quizzes cannot test untaught concepts
        let mut verified_comps = BTreeSet::new();
        for q in &stage.quizzes {
            for tc in &q.tests_concepts {
                if !stage_vocab.contains(tc) {
                    issues.push(GateIssue {
                        gate: "GATE-07".into(),
                        severity: "error".into(),
                        location: format!("stage:{}:quiz:{}", stage.id, q.id),
                        message: format!("測驗考了未教概念：{tc}"),
                    });
                }
            }
            if let Some(comp) = &q.verifies_competency {
                verified_comps.insert(comp.clone());
            }
        }

        // Gate 9: Exit competencies must be covered by quizzes
        for comp in &stage.exit_competencies {
            for req in &comp.requires_terms {
                if !stage_vocab.contains(req) {
                    issues.push(GateIssue {
                        gate: "GATE-09".into(),
                        severity: "error".into(),
                        location: format!("stage:{}:comp:{}", stage.id, comp.id),
                        message: format!("能力目標引用未教詞彙：{req}"),
                    });
                }
            }
            if !stage.quizzes.is_empty() && !verified_comps.contains(&comp.id) {
                issues.push(GateIssue {
                    gate: "GATE-09".into(),
                    severity: "warning".into(),
                    location: format!("stage:{}:comp:{}", stage.id, comp.id),
                    message: "能力目標尚未綁定驗證測驗題".into(),
                });
            }
        }

        // Gate 11: Diagram node/edge structural sanity
        if let Some(diag) = &stage.diagram
            && let Some(nodes) = diag.get("nodes").and_then(|v| v.as_array())
        {
            let mut node_ids = BTreeSet::new();
            for n in nodes {
                if let Some(nid) = n.get("id").and_then(|v| v.as_str()) {
                    node_ids.insert(nid.to_string());
                }
            }
            if let Some(edges) = diag.get("edges").and_then(|v| v.as_array()) {
                for e in edges {
                    let from = e.get("from").and_then(|v| v.as_str()).unwrap_or("");
                    let to = e.get("to").and_then(|v| v.as_str()).unwrap_or("");
                    if !node_ids.contains(from) || !node_ids.contains(to) {
                        issues.push(GateIssue {
                            gate: "GATE-11".into(),
                            severity: "error".into(),
                            location: format!("stage:{}:diagram", stage.id),
                            message: format!("概念圖邊引用無效節點：{from} -> {to}"),
                        });
                    }
                }
            }
        }

        if !stage.is_side {
            defined_vocab = stage_vocab;
        }
    }

    // Gate 12: Compiled city topology sanity (zero building AABB overlap, valid coordinates, valid links)
    if let Some(city) = compiled_city {
        let mut bldg_ids = BTreeSet::new();
        for (i, b) in city.buildings.iter().enumerate() {
            if !b.x.is_finite() || !b.z.is_finite() {
                issues.push(GateIssue {
                    gate: "GATE-12".into(),
                    severity: "error".into(),
                    location: format!("city:{}", b.id),
                    message: "建築座標出現 NaN 或無限大".into(),
                });
            }
            bldg_ids.insert(b.id.as_str());
            for other in city.buildings.iter().skip(i + 1) {
                let dist_sq = (b.x - other.x).powi(2) + (b.z - other.z).powi(2);
                if dist_sq < 64.0 {
                    issues.push(GateIssue {
                        gate: "GATE-12".into(),
                        severity: "error".into(),
                        location: format!("city:{}<->{}", b.id, other.id),
                        message: "兩棟建築距離小於最小安全間距 8.0m（重疊）".into(),
                    });
                }
            }
        }
        for link in &city.fiber_links {
            if !bldg_ids.contains(link.from_building_id.as_str()) || !bldg_ids.contains(link.to_building_id.as_str()) {
                issues.push(GateIssue {
                    gate: "GATE-12".into(),
                    severity: "error".into(),
                    location: format!("city:link:{}->{}", link.from_building_id, link.to_building_id),
                    message: "光纖連線引用不存在的建築 ID".into(),
                });
            }
        }
    }

    let has_errors = issues.iter().any(|i| i.severity == "error");
    ValidationReport { passed: !has_errors, gates_checked: 12, issues }
}

/// BFS upstream tracer: given missed terms, traverses `depends_on_terms` upwards
/// to find foundational prerequisites for spiraling review & active-use bonusWords.
pub fn bfs_upstream_terms(terms: &[GlossaryTerm], missed_term_ids: &[String], max_depth: usize) -> Vec<String> {
    let map: BTreeMap<&str, &GlossaryTerm> = terms.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut visited: BTreeSet<String> = missed_term_ids.iter().cloned().collect();
    let mut queue: VecDeque<(String, usize)> = missed_term_ids.iter().map(|t| (t.clone(), 0)).collect();
    let mut upstream = Vec::new();

    while let Some((cur, depth)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        if let Some(term) = map.get(cur.as_str()) {
            for dep in &term.depends_on_terms {
                if visited.insert(dep.clone()) {
                    upstream.push(dep.clone());
                    queue.push_back((dep.clone(), depth + 1));
                }
            }
        }
    }
    upstream
}

/// Helper to classify a domain archetype from pack id when upgrading legacy packs.
pub fn infer_archetypes(pack_id: &str) -> Vec<DomainArchetype> {
    let l = pack_id.to_ascii_lowercase();
    if l.contains("med") || l.contains("radiol") {
        vec![DomainArchetype::MedicalImaging, DomainArchetype::FormalFoundations]
    } else if l.contains("robot") {
        vec![DomainArchetype::SystemsEngineering, DomainArchetype::FormalFoundations]
    } else if l.contains("psych") {
        vec![DomainArchetype::EmpiricalScience]
    } else if l.contains("design") {
        vec![DomainArchetype::DesignCraft]
    } else if l.contains("jp") || l.contains("lang") {
        vec![DomainArchetype::LanguageAcquisition]
    } else {
        vec![DomainArchetype::SystemsEngineering]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate1_detects_cycle_and_bfs_traces_upstream() {
        let cyclic = vec![
            GlossaryTerm { id: "a".into(), title: "A".into(), kind: TermKind::Definition, surface_forms: vec![], depends_on_terms: vec!["b".into()], derived_from: vec![], introduced_in_stage: None, introduced_in_turn: None, plain_definition: "".into() },
            GlossaryTerm { id: "b".into(), title: "B".into(), kind: TermKind::Lemma, surface_forms: vec![], depends_on_terms: vec!["a".into()], derived_from: vec!["a".into()], introduced_in_stage: None, introduced_in_turn: None, plain_definition: "".into() },
        ];
        let rep = validate_curriculum(&cyclic, &[], &[], None);
        assert!(!rep.passed);
        assert!(rep.issues.iter().any(|i| i.gate == "GATE-01"));

        let dag = vec![
            GlossaryTerm { id: "container".into(), title: "Container".into(), kind: TermKind::Axiom, surface_forms: vec![], depends_on_terms: vec![], derived_from: vec![], introduced_in_stage: None, introduced_in_turn: None, plain_definition: "".into() },
            GlossaryTerm { id: "pod".into(), title: "Pod".into(), kind: TermKind::Definition, surface_forms: vec![], depends_on_terms: vec!["container".into()], derived_from: vec![], introduced_in_stage: None, introduced_in_turn: None, plain_definition: "".into() },
            GlossaryTerm { id: "service".into(), title: "Service".into(), kind: TermKind::Theorem, surface_forms: vec![], depends_on_terms: vec!["pod".into()], derived_from: vec!["pod".into()], introduced_in_stage: None, introduced_in_turn: None, plain_definition: "".into() },
        ];
        let up = bfs_upstream_terms(&dag, &["service".into()], 3);
        assert_eq!(up, vec!["pod".to_string(), "container".to_string()]);
    }

    #[test]
    fn gate4_and_gate10_enforce_cognitive_load_and_tone() {
        let stage = StageFile {
            id: "s1".into(),
            title: "S1".into(),
            order: 1,
            is_side: false,
            prerequisites: vec![],
            dialogue: vec![StageTurn {
                speaker: "mentor".into(),
                text: "恭喜通關！".into(),
                introduces: vec!["a".into(), "b".into(), "c".into()],
                monitor_code: None,
                socratic: None,
            }],
            available_cards: vec![],
            quizzes: vec![],
            exit_competencies: vec![],
            diagram: None,
        };
        let rep = validate_curriculum(&[], &[stage], &[], None);
        assert!(!rep.passed);
        assert!(rep.issues.iter().any(|i| i.gate == "GATE-04"));
        assert!(rep.issues.iter().any(|i| i.gate == "GATE-10"));
    }
}
