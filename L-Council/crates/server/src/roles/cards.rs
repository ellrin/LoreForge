//! Where a confirmed card draft goes (main line, after C2): a pending card of L-Brain through the
//! shared writer `lore_cards::pending` (L-Brain's API while it runs, else a file in the author's
//! space, never both). A term that already has a card is refused, not written twice.

use async_trait::async_trait;
use kb_core::clock::{Clock, SystemClock};
use lc_core::{CardDraft, Cards, Error, Result};
use lore_cards::pending::{self, PendingDraft, PendingError, Via};

/// What a pending card of a meeting is filed as.
const KIND: &str = "concept";
/// Who proposed it, as L-Brain shows it.
const SOURCE: &str = "LoreCouncil";

pub struct BrainCards {
    home: Option<lore_home::Home>,
}

impl BrainCards {
    /// `None` (a test state, or LoreForge's folders not found): every save says L-Brain is not there.
    pub fn new(home: Option<lore_home::Home>) -> BrainCards {
        BrainCards { home }
    }
}

/// The part of a draft before its 來源 list: what the card says in one or two sentences.
fn summary(body: &str) -> String {
    body.split("\n## 來源").next().unwrap_or("").trim().to_string()
}

fn refused(e: PendingError) -> Error {
    match e {
        PendingError::Invalid(m) => Error::Invalid(m),
        PendingError::Refused(m) => Error::Refused(m),
        other => Error::Unavailable(format!("{other}，請確認 L-Brain 的資料夾還在，再存一次")),
    }
}

#[async_trait]
impl Cards for BrainCards {
    async fn save_pending(&self, draft: &CardDraft, from: &str) -> Result<String> {
        let Some(home) = &self.home else {
            return Err(Error::Unavailable("找不到 L-Brain，請先打開它再存一次".into()));
        };
        let brain = lore_cards::Brain::system(home);
        if let Ok(Some((_, title))) = brain.existing(&draft.term).await {
            return Err(Error::Conflict(format!("L-Brain 已經有「{title}」這張卡")));
        }
        let target = pending::target(&brain).await.map_err(refused)?;
        let card = PendingDraft { title: draft.term.trim().to_string(), kind: KIND.into(), summary: summary(&draft.body), body: draft.body.clone(), tags: Vec::new(), links: Vec::new(), source: SOURCE.into() };
        let saved = pending::write(&target, &[card], from, SystemClock.now()).await.map_err(refused)?;
        Ok(match saved.via {
            Via::Server => "L-Brain 的待審卡".into(),
            Via::File => "L-Brain 的待審卡（下次開 L-Brain 時出現）".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_is_the_draft_without_its_sources() {
        assert_eq!(summary("樹冠覆蓋率是樹冠投影面積占地面的比例。\n\n## 來源\n- https://example.org/a"), "樹冠覆蓋率是樹冠投影面積占地面的比例。");
        assert_eq!(summary("  只有一句。 "), "只有一句。");
    }

    #[tokio::test]
    async fn without_lore_s_folders_nothing_is_written_and_it_says_what_to_do() {
        let cards = BrainCards::new(None);
        let draft = CardDraft { term: "樹冠覆蓋率".into(), body: "一句。".into(), sources: Vec::new() };
        assert!(matches!(cards.save_pending(&draft, "會議裡的一句").await, Err(Error::Unavailable(m)) if m.contains("L-Brain")));
    }
}
