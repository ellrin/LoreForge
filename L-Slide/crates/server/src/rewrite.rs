//! 語句潤飾 in a deck (lore-polish, `docs/long-paper.md` §A) and the voice (lore-voice) for its
//! hold-to-talk. Not 排版用字 (`deckpolish.rs`, `polish.json`): this rewrites one selected run of
//! text by the author's instructions.
//!
//! | Method | Path | |
//! |---|---|---|
//! | * | /api/polish… | `lore_polish::web::router` (`doc` = the deck's name) |
//! | * | /api/voice… | `lore_voice::web::router` |
//!
//! The page sends the selected text of one paragraph with its equations as `$latex$` and line
//! breaks as `\n` (kept locked, `keep`); the rewrite comes back with every one of them in place
//! or it cannot be applied. The deck's registry macros are locked too. Proposals go to
//! `decks/<name>/polish-log.jsonl`; the author's tone = the example lines of his own decks
//! (`deckvoice.rs`, `voice/examples.json`), closest to the passage first, bounded.

use std::sync::Arc;

use axum::Router;

use crate::{AppState, Shared};

pub const LOG: &str = "polish-log.jsonl";
const TONE_CHARS: usize = 1200;

struct ScHost(Shared);

#[async_trait::async_trait]
impl lore_polish::Host for ScHost {
    fn app(&self) -> &str {
        "SlideComposer"
    }
    fn home(&self) -> lore_home::Home {
        self.0.home.clone()
    }
    async fn doc(&self, doc: &str, text: &str) -> Result<lore_polish::Doc, String> {
        let dir = self.0.ws.deck_dir(doc).map_err(|e| e.to_string())?;
        if !dir.is_dir() {
            return Err(format!("找不到簡報 {doc}"));
        }
        let (glob, own) = crate::notation::load(&dir, crate::global_notation(&self.0).as_deref());
        let mut macros = lore_polish::lock::macros_of(&glob);
        macros.extend(lore_polish::lock::macros_of(&own));
        let tone = if text.is_empty() {
            String::new()
        } else {
            let roles = slide_roles_for(&dir, text);
            crate::deckvoice::load(&self.0.home)
                .map(|v| {
                    if roles.is_empty() {
                        v.block(text, if mostly_latin(text) { "en" } else { "zh" }, TONE_CHARS)
                    } else {
                        let refs: Vec<&str> = roles.iter().map(String::as_str).collect();
                        v.block_for_roles(&refs, text, TONE_CHARS)
                    }
                })
                .unwrap_or_default()
        };
        Ok(lore_polish::Doc { log: dir.join(LOG), macros, language: String::new(), phrases: vec![], tone, style: String::new() })
    }
    /// The shared wording rules (preferred spellings, hyphen compounds), not the punctuation marks.
    async fn guard(&self, _doc: &str) -> lore_notation::punct::Guard {
        crate::todeck::wording::guard_of(&self.0.home).unwrap_or_default()
    }
    async fn complete(&self, req: lore_llm::LlmRequest, engine: Option<&str>) -> Result<(serde_json::Value, String), String> {
        let a = llm(&self.0).complete_json(lore_polish::TASK, req, engine.filter(|e| !e.is_empty())).await.map_err(|(m, _)| m)?;
        Ok((a.value, a.engine))
    }
}

fn llm(s: &AppState) -> &crate::llm::Llm {
    crate::todeck::llm(s)
}

fn mostly_latin(s: &str) -> bool {
    let han = s.chars().filter(|c| ('\u{3400}'..='\u{9fff}').contains(c)).count();
    han * 3 <= s.chars().filter(|c| !c.is_whitespace()).count()
}

/// Find the classified role(s) of the slide(s) in `deck_dir` that contain `text`
/// so single-slide polish retrieves only relevant voice examples.
fn slide_roles_for(deck_dir: &std::path::Path, text: &str) -> Vec<String> {
    let needle = text.trim();
    if needle.is_empty() {
        return vec![];
    }
    let Some(deck) = std::fs::read(deck_dir.join("deck.json")).ok().and_then(|b| serde_json::from_slice::<lore_canvas::Deck>(&b).ok()) else {
        return vec![];
    };
    let h = deck.size.h.max(1);
    let titles: Vec<String> = deck.slides.iter().map(|s| crate::deckstyle::title_text(s, h)).collect();
    let roles = crate::deckstyle::classify(&titles);
    let probe: String = needle.split('$').next().unwrap_or(needle).trim().chars().take(32).collect();
    let probe = if probe.chars().count() >= 4 { probe } else { needle.to_string() };
    let mut matched = vec![];
    for (slide, role) in deck.slides.iter().zip(roles) {
        if matches!(role.as_str(), "cover" | "thanks") {
            continue;
        }
        let has = slide.objects.iter().any(|o| {
            crate::deckstyle::body_of(o).is_some_and(|b| {
                let plain = b.plain_text();
                plain.contains(needle) || (!probe.is_empty() && plain.contains(&probe))
            })
        }) || (!slide.notes.is_empty() && (slide.notes.contains(needle) || (!probe.is_empty() && slide.notes.contains(&probe))));
        if has && !matched.contains(&role) {
            matched.push(role);
        }
    }
    matched
}

/// `/api/polish*` and `/api/voice*` over `voice`.
pub fn router(shared: &Shared, voice: lore_voice::Voice) -> Router {
    let def = lore_voice::SpeakRequest { language: "zh-TW".into(), ..Default::default() };
    lore_polish::web::router(Arc::new(ScHost(shared.clone()))).merge(lore_voice::web::router(voice, Arc::new(def)))
}
