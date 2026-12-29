//! L-Echo focus host (`lore_shell::focus::Host`) for L-Brain.
//!
//! While L-Brain is in front (or explicitly invokes L-Echo via `POST /api/lore/invoke`), L-Echo
//! offers native knowledge-base actions backed directly by `KnowledgeBase` and `Hub`:
//! - `ask` (`Kind::Talk`, `typed = true` when a card/item is open): discuss the open card, pending
//!   card, or hub item; replies prefixed with `〔待審卡〕` become confirmation drafts that bring back
//!   into L-Brain's `pending/` queue.
//! - `card` (`Kind::Talk`, `draft = true`): propose a candidate knowledge card for the author to
//!   confirm in L-Echo, then save it natively via `KnowledgeBase::pending_add` in `turn()`.
//! - `links` (`Kind::Talk`, when a card/item is open): suggest connections (`[[標題]]` and link
//!   relations) to existing cards in the space and identify missing bridge concepts.

use std::sync::Arc;

use kb_core::index::Filter;
use kb_core::node::Link;
use kb_core::{KnowledgeBase, NewPending};
use lore_know::Sink;
use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, Refusal, TurnDone};
use serde_json::{Value, json};

use crate::Shared;

/// Prefix that turns an `ask` / `links` reply into a confirmation draft saved to `pending/`.
const PENDING_MARK: &str = "〔待審卡〕";

/// Maximum body characters injected from a single card into `Brief::context`.
const BODY_CUT: usize = 4_000;

const ASK_RULES: &str = "你是 L-Brain 知識庫的夥伴，協助作者理解、補充或檢視目前這張卡片。\
請用台灣繁體中文回答（專業術語保留英文原文），直接針對卡片內容與問題講重點。\
若作者明確要求你把討論整理成一張新知識卡（例如「做成待審卡」「幫我建一張卡」「存成知識卡」），\
請把回答第一行以「〔待審卡〕」開頭，接著用以下格式輸出，不要加多餘前言：\n\
〔待審卡〕\n\
標題：<卡片名稱>\n\
別名：<選填，逗號分隔>\n\
摘要：<1 到 2 句精簡定義>\n\n\
<內文，可用 Markdown、LaTeX 與 [[既有卡片標題]]>";

const CARD_RULES: &str = "你是 L-Brain 知識庫的卡片起草助手，為作者擬定一張高品質的待審知識卡。\
請用台灣繁體中文撰寫（英文術語保留原文），只輸出以下格式，不要加前言或解釋（作者確認後會存入待審區）：\n\
標題：<簡明精確的概念名稱>\n\
別名：<選填，英文原文或常見別名，逗號分隔>\n\
標籤：<選填，逗號分隔>\n\
領域：<選填，沿用知識庫既有領域>\n\
摘要：<1 到 2 句話講清楚核心定義>\n\n\
<精簡清楚的內文，可用 Markdown、LaTeX 公式，並以 [[既有卡片標題]] 串聯相關卡片>";

const LINKS_RULES: &str = "你是 L-Brain 知識庫的概念串聯助手。根據目前這張卡片與知識庫既有的卡片清單，\
指出最值得建立的連結（明確區分既有卡片可直接用的 `[[標題]]` 與建議關係類型，例如 prerequisite / extends / contrasts / related），\
並點出 1 到 3 個目前缺少、值得補建的橋接概念。用台灣繁體中文簡潔條列。\
若作者要求直接把某個缺口概念建成待審卡，回答第一行以「〔待審卡〕」開頭並用「標題：／別名：／摘要：／內文」格式輸出。";

/// L-Brain as a `lore_shell::focus::Host`.
pub struct BrainHost {
    shared: Shared,
}

impl BrainHost {
    pub fn new(shared: Shared) -> Arc<Self> {
        Arc::new(Self { shared })
    }
}

fn func(id: &str, label: &str, icon: &str, typed: bool) -> Function {
    Function {
        id: id.into(),
        label: label.into(),
        icon: icon.into(),
        kind: Kind::Talk,
        needs: Needs::Doc,
        typed,
    }
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn split_csv(s: &str) -> Vec<String> {
    s.split([',', '，', '、'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect()
}

fn default_space(kb: &KnowledgeBase) -> Result<String, Refusal> {
    kb.spaces()
        .default_for(kb.member())
        .or_else(|| kb.spaces().iter().next())
        .map(|s| s.id().to_string())
        .ok_or_else(|| (400, "知識庫裡沒有可用的空間。".into()))
}

struct DocContext {
    space: String,
    source_card: Option<String>,
    text: String,
}

fn card_context(kb: &KnowledgeBase, id: &str, include_catalog: bool) -> Result<DocContext, Refusal> {
    let view = kb.view(id).map_err(|e| (404, format!("找不到這張卡片：{e}")))?;
    let n = &view.node;
    let mut out = format!("目前卡片：{}\n種類：{}\n", n.title, n.kind);
    if !n.aliases.is_empty() {
        out.push_str(&format!("別名：{}\n", n.aliases.join("、")));
    }
    if !n.domains.is_empty() {
        out.push_str(&format!("領域：{}\n", n.domains.join("、")));
    }
    if !n.tags.is_empty() {
        out.push_str(&format!("標籤：{}\n", n.tags.join("、")));
    }
    if !n.summary.trim().is_empty() {
        out.push_str(&format!("摘要：{}\n", n.summary.trim()));
    }
    if !n.body.trim().is_empty() {
        out.push_str(&format!("\n內文：\n{}\n", cut(n.body.trim(), BODY_CUT)));
    }
    if !n.links.is_empty() {
        out.push_str("\n明確連結：\n");
        for l in n.links.iter().take(20) {
            let target = kb.summary(&l.to).ok().flatten().map(|s| s.title).unwrap_or_else(|| l.to.clone());
            out.push_str(&format!("- [{}] {}\n", l.rel, target));
        }
    }
    if !view.backlinks.is_empty() {
        out.push_str("\n反向連結：\n");
        for b in view.backlinks.iter().take(20) {
            let from = kb.summary(&b.from).ok().flatten().map(|s| s.title).unwrap_or_else(|| b.from.clone());
            out.push_str(&format!("- {} ({})\n", from, b.rel));
        }
    }
    if !view.unresolved.is_empty() {
        out.push_str(&format!("\n尚未建立的 [[連結]]：{}\n", view.unresolved.join("、")));
    }
    if include_catalog {
        append_catalog(kb, &view.space, Some(id), &mut out);
    }
    Ok(DocContext {
        space: view.space,
        source_card: Some(n.id.clone()),
        text: out,
    })
}

fn pending_context(kb: &KnowledgeBase, pid: &str, include_catalog: bool) -> Result<DocContext, Refusal> {
    let all = kb.pending_list(None).map_err(|e| (500, e.to_string()))?;
    let (space, c) = all
        .into_iter()
        .find(|(_, c)| c.id == pid)
        .ok_or_else(|| (404, format!("找不到這張待審卡：{pid}")))?;
    let mut out = format!("目前待審卡：{}\n種類：{}\n", c.title, c.kind);
    if !c.aliases.is_empty() {
        out.push_str(&format!("別名：{}\n", c.aliases.join("、")));
    }
    if !c.domains.is_empty() {
        out.push_str(&format!("領域：{}\n", c.domains.join("、")));
    }
    if !c.tags.is_empty() {
        out.push_str(&format!("標籤：{}\n", c.tags.join("、")));
    }
    if !c.summary.trim().is_empty() {
        out.push_str(&format!("摘要：{}\n", c.summary.trim()));
    }
    if !c.body.trim().is_empty() {
        out.push_str(&format!("\n內文：\n{}\n", cut(c.body.trim(), BODY_CUT)));
    }
    if include_catalog {
        append_catalog(kb, &space, None, &mut out);
    }
    Ok(DocContext { space, source_card: None, text: out })
}

fn hub_context(shared: &Shared, item_id: &str, space: String) -> Result<DocContext, Refusal> {
    let Some(m) = shared.hub.as_ref() else {
        return Err((404, "知識中樞目前沒有開啟。".into()));
    };
    let h = m.lock().unwrap_or_else(|p| p.into_inner());
    let item = h
        .store
        .get(item_id)
        .map_err(|e| (500, e.to_string()))?
        .ok_or_else(|| (404, format!("找不到這條知識項目：{item_id}")))?;
    let mut out = format!("知識中樞項目：{}\n類別：{}（格式：{}）\n", item.title, item.category, item.format);
    if !item.triggers.is_empty() {
        out.push_str(&format!("觸發關鍵字：{}\n", item.triggers.join("、")));
    }
    for (k, v) in &item.fields {
        let s = match v {
            Value::String(t) => t.clone(),
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("、"),
            other => other.to_string(),
        };
        if !s.trim().is_empty() {
            out.push_str(&format!("{k}：{}\n", cut(s.trim(), 800)));
        }
    }
    Ok(DocContext { space, source_card: None, text: out })
}

fn append_catalog(kb: &KnowledgeBase, space: &str, exclude_id: Option<&str>, out: &mut String) {
    if let Ok(reg) = kb.registry(space) {
        let rels: Vec<String> = reg.link_types.iter().map(|r| format!("{}({})", r.id, r.label)).collect();
        if !rels.is_empty() {
            out.push_str(&format!("\n可用的連結類型：{}\n", rels.join("、")));
        }
    }
    if let Ok(tags) = kb.tags(space) && !tags.domains.is_empty() {
        let ds: Vec<String> = tags
            .domains
            .iter()
            .map(|(k, v)| match v.label.as_deref().filter(|l| !l.is_empty()) {
                Some(label) => format!("{k}({label})"),
                None => k.clone(),
            })
            .collect();
        out.push_str(&format!("既有領域：{}\n", ds.join("、")));
    }
    let filter = Filter { space: Some(space.to_string()), limit: Some(60), ..Default::default() };
    if let Ok(nodes) = kb.list(&filter) {
        let titles: Vec<&str> = nodes
            .iter()
            .filter(|n| exclude_id != Some(n.id.as_str()))
            .map(|n| n.title.as_str())
            .collect();
        if !titles.is_empty() {
            out.push_str(&format!("\n同空間既有卡片（供 [[連結]] 參考）：\n{}\n", titles.join("、")));
        }
    }
}

/// Parse L-Echo's confirmed draft text into a [`NewPending`] card.
fn parse_pending_card(answer: &str, question: &str, source_card: Option<&str>) -> NewPending {
    let raw = answer.trim();
    let stripped = raw.strip_prefix(PENDING_MARK).map(str::trim_start).unwrap_or(raw);
    let mut title = String::new();
    let mut kind = String::new();
    let mut aliases = Vec::new();
    let mut tags = Vec::new();
    let mut domains = Vec::new();
    let mut summary = String::new();
    let mut body_lines: Vec<&str> = Vec::new();
    let mut in_body = false;

    for line in stripped.lines() {
        if !in_body {
            let t = line.trim();
            if t.is_empty() {
                if !title.is_empty() || !summary.is_empty() || !aliases.is_empty() || !tags.is_empty() || !domains.is_empty() {
                    in_body = true;
                }
                continue;
            }
            if let Some(v) = t.strip_prefix("標題：").or_else(|| t.strip_prefix("標題:")) {
                title = v.trim().to_string();
                continue;
            }
            if let Some(v) = t.strip_prefix("# ") && title.is_empty() {
                title = v.trim().to_string();
                continue;
            }
            if let Some(v) = t.strip_prefix("種類：").or_else(|| t.strip_prefix("種類:")) {
                kind = v.trim().to_string();
                continue;
            }
            if let Some(v) = t.strip_prefix("別名：").or_else(|| t.strip_prefix("別名:")) {
                aliases.extend(split_csv(v));
                continue;
            }
            if let Some(v) = t.strip_prefix("標籤：").or_else(|| t.strip_prefix("標籤:")) {
                tags.extend(split_csv(v));
                continue;
            }
            if let Some(v) = t.strip_prefix("領域：").or_else(|| t.strip_prefix("領域:")) {
                domains.extend(split_csv(v));
                continue;
            }
            if let Some(v) = t.strip_prefix("摘要：").or_else(|| t.strip_prefix("摘要:")) {
                summary = v.trim().to_string();
                continue;
            }
            in_body = true;
        }
        body_lines.push(line);
    }

    let body = body_lines.join("\n").trim().to_string();
    if title.is_empty() {
        let fallback_line = stripped
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(|l| l.trim_start_matches('#').trim())
            .unwrap_or("");
        let base = if !question.trim().is_empty() { question.trim() } else { fallback_line };
        title = if base.is_empty() { "L-Echo 建議卡片".into() } else { cut(base, 60) };
    }

    let links = source_card
        .filter(|id| !id.trim().is_empty())
        .map(|id| vec![Link { to: id.to_string(), rel: "related".into(), extra: Default::default() }])
        .unwrap_or_default();

    NewPending {
        title,
        kind,
        aliases,
        domains,
        tags,
        summary,
        body,
        links,
        source: "LoreEcho".into(),
        ..Default::default()
    }
}

impl Host for BrainHost {
    fn functions(&self, doc: &str, _state: &Value) -> Vec<Function> {
        if doc.trim().is_empty() {
            return vec![func("card", "擬待審卡", "cards", true)];
        }
        vec![
            func("ask", "討論這張卡", "spark", true),
            func("card", "擬待審卡", "cards", false),
            func("links", "串聯概念", "link", false),
        ]
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let shared = self.shared.clone();
        Box::pin(async move {
            let doc = req.doc.trim();
            if !matches!(req.function.as_str(), "ask" | "card" | "links") {
                return Err((404, format!("L-Brain 沒有這個功能：{}", req.function)));
            }
            if doc.is_empty() && req.function != "card" {
                return Err((400, "請先開啟或選取一張知識卡。".into()));
            }
            let include_catalog = req.function == "links" || req.function == "card";
            let ctx = {
                let kb = shared.kb.lock().unwrap_or_else(|p| p.into_inner());
                let def_space = default_space(&kb)?;
                if doc.is_empty() {
                    let mut out = String::new();
                    append_catalog(&kb, &def_space, None, &mut out);
                    DocContext { space: def_space, source_card: None, text: out }
                } else if let Some(pid) = doc.strip_prefix("pending:") {
                    pending_context(&kb, pid, include_catalog)?
                } else if let Some(hid) = doc.strip_prefix("hub:") {
                    drop(kb);
                    hub_context(&shared, hid, def_space)?
                } else {
                    card_context(&kb, doc, include_catalog)?
                }
            };

            let q = req.question.trim();
            let pending_record = json!({
                "kind": "pending",
                "space": ctx.space,
                "source_card": ctx.source_card,
            });
            let (rules, message, draft, draft_mark, draft_record, record) = match req.function.as_str() {
                "ask" => (
                    ASK_RULES,
                    if q.is_empty() { "請幫我快速檢視這張知識卡的重點與可能可以補充的地方。".into() } else { q.into() },
                    false,
                    PENDING_MARK.to_string(),
                    pending_record,
                    json!({ "kind": "ask", "space": ctx.space, "source_card": ctx.source_card }),
                ),
                "card" => (
                    CARD_RULES,
                    if q.is_empty() {
                        if ctx.source_card.is_some() {
                            "請根據目前這張卡片的延伸概念，幫我擬一張新的待審知識卡。".into()
                        } else {
                            "請幫我擬一張精簡的待審知識卡。".into()
                        }
                    } else {
                        q.into()
                    },
                    true,
                    String::new(),
                    Value::Null,
                    pending_record,
                ),
                "links" => (
                    LINKS_RULES,
                    if q.is_empty() { "請幫我找出這張卡片與知識庫中其他卡片的關聯，並建議值得補建的橋接概念。".into() } else { q.into() },
                    false,
                    PENDING_MARK.to_string(),
                    pending_record,
                    json!({ "kind": "links", "space": ctx.space, "source_card": ctx.source_card }),
                ),
                _ => unreachable!(),
            };

            Ok(Brief {
                rules: rules.into(),
                context: ctx.text,
                message,
                history: Vec::new(),
                persona: true,
                draft,
                draft_mark,
                draft_record,
                record,
            })
        })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let shared = self.shared.clone();
        Box::pin(async move {
            let is_pending = done.function == "card"
                || done.record.get("kind").and_then(Value::as_str) == Some("pending");
            if !is_pending {
                return Ok(());
            }
            if done.answer.trim().is_empty() {
                return Err((400, "待審卡內容是空的。".into()));
            }
            let source_card = done
                .record
                .get("source_card")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let mut card = parse_pending_card(&done.answer, &done.question, source_card);
            let kb = shared.kb.lock().unwrap_or_else(|p| p.into_inner());
            let space = done
                .record
                .get("space")
                .and_then(Value::as_str)
                .filter(|sp| kb.spaces().get(sp).is_some())
                .map(String::from)
                .unwrap_or(default_space(&kb)?);
            // Drop any link whose target is not a card in this space.
            card.links.retain(|l| kb.space_of(&l.to).ok().as_deref() == Some(space.as_str()));
            kb.pending_add(&space, vec![card]).map_err(|e| (400, e.to_string()))?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use kb_core::{FixedClock, KbOptions, NodeFields};
    use tower::ServiceExt;

    use crate::reminders::Reminders;
    use crate::{AppState, Config};

    fn setup() -> (tempfile::TempDir, Shared, axum::Router) {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("personal");
        std::fs::create_dir_all(p.join("nodes")).unwrap();
        std::fs::write(p.join("space.toml"), "id = \"me\"\nname = \"我的\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n").unwrap();
        let config = Config {
            spaces: vec![p],
            member: "ellrin".into(),
            port: 0,
            web: dir.path().join("web"),
            intervals: Default::default(),
            app_dir: None,
        };
        let clock = Arc::new(FixedClock::at("2026-12-20T10:00:00+08:00"));
        let kb = crate::open(&config, KbOptions { clock, ..Default::default() }).unwrap();
        let rem = Reminders::isolated(&dir.path().join("app"), Arc::new(lore_store::SystemRunner), "http://127.0.0.1:7700");
        let shared = AppState::with_llm(kb, config.web.clone(), rem, crate::llm::Llm::none());
        let app = crate::router_isolated(shared.clone());
        (dir, shared, app)
    }

    async fn call(app: &axum::Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    #[test]
    fn functions_adapt_to_whether_a_card_is_open() {
        let (_d, shared, _) = setup();
        let host = BrainHost::new(shared);
        let empty = host.functions("", &Value::Null);
        assert_eq!(empty.len(), 1);
        assert_eq!((empty[0].id.as_str(), empty[0].typed), ("card", true));

        let open = host.functions("01JABCDEFGHJKMNPQRSTVWXYZ", &Value::Null);
        let ids: Vec<&str> = open.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, vec!["ask", "card", "links"]);
        assert!(open[0].typed && !open[1].typed && !open[2].typed);
    }

    #[tokio::test]
    async fn brief_and_bring_back_to_pending_work_end_to_end() {
        let (_d, shared, app) = setup();
        let card_id = {
            let mut kb = shared.kb.lock().unwrap();
            let other = kb
                .create(
                    "me",
                    NodeFields {
                        title: Some("Attention".into()),
                        summary: Some("Weighted aggregation over keys and values.".into()),
                        ..Default::default()
                    },
                    Some("kb"),
                )
                .unwrap();
            let main = kb
                .create(
                    "me",
                    NodeFields {
                        title: Some("Transformer".into()),
                        aliases: Some(vec!["變換器".into()]),
                        summary: Some("Sequence model built on self-attention.".into()),
                        body: Some("Relies on [[Attention]] and [[LayerNorm]].".into()),
                        links: Some(vec![Link { to: other.id, rel: "prerequisite".into(), extra: Default::default() }]),
                        ..Default::default()
                    },
                    Some("kb"),
                )
                .unwrap();
            main.id
        };

        // 1. `ask` brief includes card details + draft_mark for bring-back.
        let (st, v) = call(&app, "POST", "/api/lore/brief", json!({ "function": "ask", "doc": card_id, "question": "解釋核心機制" })).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let brief: Brief = serde_json::from_value(v).unwrap();
        assert!(!brief.draft);
        assert_eq!(brief.draft_mark, PENDING_MARK);
        assert!(brief.context.contains("Transformer"));
        assert!(brief.context.contains("Attention"));
        assert!(brief.context.contains("LayerNorm"));

        // 2. `links` brief includes existing catalog titles and link types.
        let (st, v) = call(&app, "POST", "/api/lore/brief", json!({ "function": "links", "doc": card_id })).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let links_brief: Brief = serde_json::from_value(v).unwrap();
        assert!(links_brief.context.contains("同空間既有卡片"));
        assert!(links_brief.context.contains("Attention"));

        // 3. `card` brief sets draft=true and returns a pending record.
        let (st, v) = call(&app, "POST", "/api/lore/brief", json!({ "function": "card", "doc": card_id, "question": "幫我做一張 LayerNorm 卡片" })).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let card_brief: Brief = serde_json::from_value(v).unwrap();
        assert!(card_brief.draft);
        assert_eq!(card_brief.record["kind"], "pending");
        assert_eq!(card_brief.record["source_card"], card_id);

        // 4. Bring-back via POST /api/lore/turn writes a real pending card into L-Brain.
        let answer = "標題：Layer Normalization\n別名：LayerNorm, 層歸一化\n標籤：deep-learning\n摘要：沿特徵維度做標準化以穩定訓練。\n\n在 [[Transformer]] 中常與殘差連接搭配使用。";
        let (st, v) = call(
            &app,
            "POST",
            "/api/lore/turn",
            json!({
                "function": "card",
                "doc": card_id,
                "record": card_brief.record,
                "question": "LayerNorm",
                "answer": answer,
                "engine": "echo"
            }),
        )
        .await;
        assert_eq!((st, v), (StatusCode::OK, json!({ "ok": true })));

        let pending = shared.kb.lock().unwrap().pending_list(Some("me")).unwrap();
        assert_eq!(pending.len(), 1);
        let (_, saved) = &pending[0];
        assert_eq!(saved.title, "Layer Normalization");
        assert_eq!(saved.aliases, vec!["LayerNorm", "層歸一化"]);
        assert_eq!(saved.tags, vec!["deep-learning"]);
        assert_eq!(saved.summary, "沿特徵維度做標準化以穩定訓練。");
        assert!(saved.body.contains("[[Transformer]]"));
        assert_eq!(saved.source, "LoreEcho");
        assert_eq!(saved.links.len(), 1);
        assert_eq!(saved.links[0].to, card_id);
        assert_eq!(saved.links[0].rel, "related");
    }

    #[tokio::test]
    async fn router_isolated_never_probes_or_launches_real_echo() {
        let (_d, _shared, app) = setup();
        // Focus report stays quiet with echo: false.
        let (st, v) = call(&app, "POST", "/api/lore/focus", json!({ "doc": "", "title": "L-Brain" })).await;
        assert_eq!((st, v), (StatusCode::OK, json!({ "ok": true, "echo": false })));
        // Invoke returns 503 immediately without touching ports.json or launching L-Echo.
        let (st, _) = call(&app, "POST", "/api/lore/invoke", json!({ "doc": "", "function": "card", "launch": true })).await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    }
}
