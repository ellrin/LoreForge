//! Constrained-Branch Hybrid RPG Dialogue Engine (`M05`) + Anti-Hallucination Citation Verifier
//! + Actor/Judge Paper Defense Boss Fight evaluator.
//!
//! Design core:
//! 1. Deterministic router maps player input into a small finite `DialogueOutcome` enum.
//! 2. Fixed truth layer locks material cards, reward items and quest transitions (zero hallucination).
//! 3. Fast local 4B LLM (`LocalPolisher`, 2.5s hard timeout) optionally customizes NPC phrasing
//!    in character voice; timeout or invalid output gracefully falls back to curated static prose.
//! 4. Citation verifier strictly filters `[[cite:chunk_id]]` against the current retrieval whitelist
//!    and generates verified `L-Reader` page jump links (`http://127.0.0.1:7890/open?sha=&page=`).

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::schema::{DialogueOutcome, ScholarReply, VerifiedCitation, VoiceHint};

pub const LOCAL_LLM_TIMEOUT_MS: u64 = 2500;
pub const READER_BASE_URL: &str = "http://127.0.0.1:7890";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchAction {
    pub fixed_material_card_id: Option<String>,
    pub fixed_reward_item_id: Option<String>,
    pub next_quest_action: Option<String>,
    pub emotion: String,
    pub static_fallback_text: String,
    pub local_llm_style_guide: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialogueNodeSpec {
    pub npc_id: String,
    pub node_id: String,
    pub correct_keywords: Vec<String>,
    pub partial_keywords: Vec<String>,
    pub side_quest_keywords: Vec<String>,
    pub branches: BTreeMap<String, BranchAction>,
    #[serde(default)]
    pub voice_hint: Option<VoiceHint>,
}

#[derive(Debug, Clone)]
pub struct RetrievedChunk {
    pub chunk_id: i64,
    pub paper_title: String,
    pub year: i32,
    pub paper_sha256: String,
    pub page: u32,
    pub doc_total_pages: u32,
    pub snippet: String,
}

#[async_trait]
pub trait LocalPolisher: Send + Sync {
    async fn polish(&self, system_prefix: &str, style_guide: &str, player_msg: &str, base_reply: &str) -> Result<String, String>;
}

/// Deterministic no-op polisher for offline / mock mode.
pub struct StaticOnlyPolisher;

#[async_trait]
impl LocalPolisher for StaticOnlyPolisher {
    async fn polish(&self, _sys: &str, _style: &str, _msg: &str, _base: &str) -> Result<String, String> {
        Err("static-only mode".into())
    }
}

/// Real local-LLM polisher wired into `lore-llm::shared_runtime` (zero extra GPU duplication).
/// - Discovers any running shared `llama-server` via `SharedRuntime::process("crs")` or
///   an explicit `LORE_COURSE_LOCAL_LLM_URL` endpoint.
/// - Sends a compact prompt keeping every `[[cite:id]]` tag intact under the 2.5s hard timeout.
/// - If no local model is running or it takes > 2.5s, returns `Err` so `evaluate_npc_turn`
///   gracefully serves curated static prose with zero latency stall.
pub struct LoreLocalPolisher {
    explicit_url: Option<String>,
    explicit_model: Option<String>,
}

impl LoreLocalPolisher {
    pub fn shared() -> Self {
        Self {
            explicit_url: std::env::var("LORE_COURSE_LOCAL_LLM_URL").ok().filter(|s| !s.trim().is_empty()),
            explicit_model: std::env::var("LORE_COURSE_LOCAL_LLM_MODEL").ok().filter(|s| !s.trim().is_empty()),
        }
    }

    fn resolve_live_endpoint(&self) -> Option<(String, String)> {
        if let Some(url) = &self.explicit_url {
            let model = self
                .explicit_model
                .clone()
                .unwrap_or_else(|| "local-default".into());
            return Some((url.clone(), model));
        }
        let rt = lore_llm::shared_runtime::SharedRuntime::process("crs")?;
        let snap = rt.snapshot_blocking();
        let srv = snap.registry.server?;
        if srv.loading {
            return None;
        }
        Some((srv.url, srv.model))
    }
}

#[async_trait]
impl LocalPolisher for LoreLocalPolisher {
    async fn polish(
        &self,
        system_prefix: &str,
        style_guide: &str,
        player_msg: &str,
        base_reply: &str,
    ) -> Result<String, String> {
        let (url, model) = self
            .resolve_live_endpoint()
            .ok_or_else(|| "no local llama-server active".to_string())?;

        let mut cfg = lore_llm::OpenAiCompatConfig::llama_server(url, model);
        cfg.timeout = Duration::from_millis(LOCAL_LLM_TIMEOUT_MS);
        let provider = lore_llm::OpenAiCompat::new(cfg);

        let mut req = lore_llm::LlmRequest::prompt(
            format!(
                "{system_prefix}\n你是 L-Course 數位學院的導師 NPC。請用台灣繁體中文在 2 句內依指定口吻潤飾回覆：\n- 口吻：{style_guide}\n- 嚴格保留原文中的 [[cite:...]] 標記與技術事實，絕不捏造新道具或新頁碼。"
            ),
            format!("玩家提問：{player_msg}\n固定事實草稿：{base_reply}"),
        );
        req.max_tokens = 180;
        req.temperature = Some(0.35);

        let resp = lore_llm::LlmProvider::complete(&provider, &req)
            .await
            .map_err(|e| format!("local llm failed: {e}"))?;
        let text = resp.trim().to_string();
        if text.is_empty() {
            return Err("empty local llm reply".into());
        }
        Ok(text)
    }
}

/// Deterministic intent classifier mapping free-form player response to finite RPG branches.
pub fn classify_outcome(node: &DialogueNodeSpec, player_message: &str) -> DialogueOutcome {
    let lower = player_message.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return DialogueOutcome::AskExample;
    }
    if node.side_quest_keywords.iter().any(|k| lower.contains(&k.to_ascii_lowercase())) {
        return DialogueOutcome::RouteSideQuest;
    }
    if lower.contains("舉例") || lower.contains("example") || lower.contains("比喻") || lower.ends_with('?') || lower.ends_with('？') {
        return DialogueOutcome::AskExample;
    }
    let correct_hits = node
        .correct_keywords
        .iter()
        .filter(|k| lower.contains(&k.to_ascii_lowercase()))
        .count();
    if correct_hits >= 1 && (node.correct_keywords.len() <= 1 || correct_hits * 2 >= node.correct_keywords.len().min(4)) {
        return DialogueOutcome::Correct;
    }
    if node.partial_keywords.iter().any(|k| lower.contains(&k.to_ascii_lowercase())) || correct_hits > 0 {
        return DialogueOutcome::PartialMisconception;
    }
    DialogueOutcome::WrongAxiom
}

fn outcome_key(o: DialogueOutcome) -> &'static str {
    match o {
        DialogueOutcome::Correct => "CORRECT",
        DialogueOutcome::PartialMisconception => "PARTIAL_MISCONCEPTION",
        DialogueOutcome::WrongAxiom => "WRONG_AXIOM",
        DialogueOutcome::AskExample => "ASK_EXAMPLE",
        DialogueOutcome::RouteSideQuest => "ROUTE_SIDE_QUEST",
    }
}

/// Strict citation verifier:
/// - Only keeps `[[cite:<id>]]` where `<id>` is in `whitelist` AND `1 <= page <= doc_total_pages`.
/// - Strips every hallucinated/out-of-whitelist citation tag completely.
pub fn verify_and_rewrite_citations(raw_text: &str, whitelist: &[RetrievedChunk]) -> (String, Vec<VerifiedCitation>) {
    let map: HashMap<i64, &RetrievedChunk> = whitelist.iter().map(|c| (c.chunk_id, c)).collect();
    let mut out = String::with_capacity(raw_text.len());
    let mut verified = Vec::new();
    let mut rest = raw_text;

    while let Some(start) = rest.find("[[cite:") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 7..];
        let Some(end) = after.find("]]") else {
            // Unclosed tag: drop rest of malformed marker safely
            rest = after;
            break;
        };
        let id_str = after[..end].trim();
        if let Ok(cid) = id_str.parse::<i64>()
            && let Some(chunk) = map.get(&cid)
            && chunk.page >= 1
            && (chunk.doc_total_pages == 0 || chunk.page <= chunk.doc_total_pages)
        {
            let short_title: String = chunk.paper_title.chars().take(28).collect();
            let label = format!("[{short_title}, {}, p.{}]", chunk.year, chunk.page);
            out.push_str(&label);
            if !verified.iter().any(|v: &VerifiedCitation| v.chunk_id == cid) {
                verified.push(VerifiedCitation {
                    chunk_id: cid,
                    label,
                    paper_sha256: chunk.paper_sha256.clone(),
                    page: chunk.page,
                    reader_url: format!("{READER_BASE_URL}/open?sha={}&page={}", chunk.paper_sha256, chunk.page),
                });
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    (out.trim().to_string(), verified)
}

/// Evaluates one constrained-branch NPC turn with active bonus-word detection and local LLM timeout fallback.
pub async fn evaluate_npc_turn(
    node: &DialogueNodeSpec,
    player_message: &str,
    bonus_words_pool: &[String],
    whitelist: &[RetrievedChunk],
    polisher: &dyn LocalPolisher,
    system_prefix: &str,
) -> ScholarReply {
    let outcome = classify_outcome(node, player_message);
    let branch = node
        .branches
        .get(outcome_key(outcome))
        .or_else(|| node.branches.values().next())
        .cloned()
        .unwrap_or_else(|| BranchAction {
            fixed_material_card_id: None,
            fixed_reward_item_id: None,
            next_quest_action: None,
            emotion: "speaking".into(),
            static_fallback_text: "先確認前置公理，再把關鍵詞之間的因果關係說清楚。".into(),
            local_llm_style_guide: String::new(),
        });

    let lower = player_message.to_ascii_lowercase();
    let matched_bonus_words: Vec<String> = bonus_words_pool
        .iter()
        .filter(|w| !w.trim().is_empty() && lower.contains(&w.trim().to_ascii_lowercase()))
        .cloned()
        .collect();
    let bonus_multiplier = if matched_bonus_words.is_empty() { 1.0 } else { 1.2 };

    // Fast local 4B polish under hard 2.5s timeout; fallback seamlessly on error/empty/timeout.
    let polish_res = tokio::time::timeout(
        Duration::from_millis(LOCAL_LLM_TIMEOUT_MS),
        polisher.polish(system_prefix, &branch.local_llm_style_guide, player_message, &branch.static_fallback_text),
    )
    .await;

    let (raw_reply, used_local_llm, fallback_static) = match polish_res {
        Ok(Ok(txt)) if !txt.trim().is_empty() && txt.chars().count() <= 600 => (txt, true, false),
        _ => (branch.static_fallback_text.clone(), false, true),
    };

    let (clean_text, citations) = verify_and_rewrite_citations(&raw_reply, whitelist);

    ScholarReply {
        npc_id: node.npc_id.clone(),
        outcome,
        reply_text: clean_text,
        emotion: branch.emotion,
        used_local_llm,
        fallback_static,
        fixed_material_card_id: branch.fixed_material_card_id,
        fixed_reward_item_id: branch.fixed_reward_item_id,
        next_quest_action: branch.next_quest_action,
        bonus_multiplier,
        matched_bonus_words,
        citations,
        voice_hint: node.voice_hint.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebateRubric {
    pub logic: u8,     // 0..=5
    pub evidence: u8,  // 0..=5
    pub boundary: u8,  // 0..=5
    pub evolution: u8, // 0..=5
}

impl DebateRubric {
    pub fn clamped(logic: u8, evidence: u8, boundary: u8, evolution: u8) -> Self {
        Self {
            logic: logic.min(5),
            evidence: evidence.min(5),
            boundary: boundary.min(5),
            evolution: evolution.min(5),
        }
    }

    pub fn total(&self) -> u8 {
        self.logic + self.evidence + self.boundary + self.evolution
    }

    /// Maps total rubric score [0..=20] to boss shield damage [0..=40].
    pub fn shield_damage(&self) -> u8 {
        self.total().saturating_mul(2)
    }
}

/// Applies one boss debate round with guaranteed shield HP invariant in `[0, 100]`.
pub fn apply_debate_round(current_shield_hp: u8, rubric: &DebateRubric) -> (u8, u8, bool) {
    let clamped_hp = current_shield_hp.min(100);
    let dmg = rubric.shield_damage();
    let next_hp = clamped_hp.saturating_sub(dmg);
    (next_hp, dmg, next_hp == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SlowPolisher;
    #[async_trait]
    impl LocalPolisher for SlowPolisher {
        async fn polish(&self, _: &str, _: &str, _: &str, _: &str) -> Result<String, String> {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok("too late".into())
        }
    }

    struct HallucinatingPolisher;
    #[async_trait]
    impl LocalPolisher for HallucinatingPolisher {
        async fn polish(&self, _: &str, _: &str, _: &str, _: &str) -> Result<String, String> {
            Ok("正確！詳見 [[cite:101]] 與假論文 [[cite:999]]。".into())
        }
    }

    fn sample_node() -> DialogueNodeSpec {
        let mut branches = BTreeMap::new();
        branches.insert("CORRECT".into(), BranchAction {
            fixed_material_card_id: Some("card-service".into()),
            fixed_reward_item_id: Some("bp-service".into()),
            next_quest_action: Some("ADVANCE".into()),
            emotion: "happy".into(),
            static_fallback_text: "答對了！收下固定教材卡。".into(),
            local_llm_style_guide: "簡短肯定".into(),
        });
        branches.insert("WRONG_AXIOM".into(), BranchAction {
            fixed_material_card_id: Some("card-pod".into()),
            fixed_reward_item_id: None,
            next_quest_action: Some("REMEDIAL".into()),
            emotion: "thinking".into(),
            static_fallback_text: "先回去看 Pod IP 為什麼會漂移。".into(),
            local_llm_style_guide: "反問引導".into(),
        });
        DialogueNodeSpec {
            npc_id: "mentor-demo".into(),
            node_id: "n1".into(),
            correct_keywords: vec!["service".into(), "endpoints".into()],
            partial_keywords: vec!["pod".into()],
            side_quest_keywords: vec!["支線".into()],
            branches,
            voice_hint: None,
        }
    }

    #[tokio::test]
    async fn verifier_strips_hallucinated_citations_and_locks_fixed_items() {
        let node = sample_node();
        let wl = vec![RetrievedChunk {
            chunk_id: 101,
            paper_title: "Kubernetes Architecture".into(),
            year: 2016,
            paper_sha256: "abc123".into(),
            page: 4,
            doc_total_pages: 20,
            snippet: "Service tracks Endpoints".into(),
        }];
        let reply = evaluate_npc_turn(
            &node,
            "因為 Service 會透過 Selector 追蹤 Endpoints",
            &["Endpoints".into()],
            &wl,
            &HallucinatingPolisher,
            "prefix",
        )
        .await;
        assert_eq!(reply.outcome, DialogueOutcome::Correct);
        assert_eq!(reply.fixed_reward_item_id.as_deref(), Some("bp-service"));
        assert_eq!(reply.bonus_multiplier, 1.2);
        assert_eq!(reply.citations.len(), 1);
        assert_eq!(reply.citations[0].chunk_id, 101);
        assert!(!reply.reply_text.contains("999"));
        assert!(reply.reply_text.contains("p.4"));
    }

    #[tokio::test]
    async fn timeout_gracefully_falls_back_to_static_prose() {
        let node = sample_node();
        let reply = evaluate_npc_turn(&node, "完全不知道", &[], &[], &SlowPolisher, "prefix").await;
        assert_eq!(reply.outcome, DialogueOutcome::WrongAxiom);
        assert!(reply.fallback_static);
        assert!(!reply.used_local_llm);
        assert_eq!(reply.bonus_multiplier, 1.0);
        assert_eq!(reply.fixed_reward_item_id, None);
    }

    #[test]
    fn rejects_invalid_page_numbers_in_citations() {
        let wl = vec![RetrievedChunk {
            chunk_id: 202,
            paper_title: "Bad Page".into(),
            year: 2026,
            paper_sha256: "deadbeef".into(),
            page: 99,
            doc_total_pages: 10, // page > total_pages -> must be rejected!
            snippet: "x".into(),
        }];
        let (text, cites) = verify_and_rewrite_citations("見 [[cite:202]]", &wl);
        assert!(cites.is_empty());
        assert!(!text.contains("202"));
    }
}
