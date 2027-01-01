//! What the learner really did, per course: lectures heard, reports taken, concepts learned,
//! predictions, teach-backs, diagnoses and links. Every number the app shows is counted from
//! here (or from L-Brain); nothing is estimated.
//!
//! L-Brain owns the review dates. A concept here only remembers which card it is, how often it was
//! asked (to rotate the kind of question) and the one first check offered while its card is
//! still waiting for the author in L-Brain's 待審.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// The three kinds of question, asked in turn (「是什麼」「和誰有關」「換個情境」).
pub const QUESTION_KINDS: [&str; 3] = ["what", "relation", "apply"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptQuestion {
    /// `what` | `relation` | `apply`
    pub kind: String,
    pub question: String,
    pub answer: String,
}

/// A concept as a lesson teaches it: the L-Brain card it becomes and how it is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConceptCard {
    /// The card's title in L-Brain.
    pub term: String,
    pub summary: String,
    pub questions: Vec<ConceptQuestion>,
    /// Where it was taught (`lore-crs://…`) or read (`lore-lr://…`).
    pub source: String,
    /// Building (or station) that shows this concept's state in the world.
    pub building_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptRecord {
    #[serde(flatten)]
    pub card: ConceptCard,
    pub learned_on: NaiveDate,
    #[serde(default)]
    pub card_id: Option<String>,
    /// Handed to L-Brain's 待審 already.
    #[serde(default)]
    pub sent: bool,
    /// Passed the lesson mastery check (`true` = eligible for L-Brain writeback).
    /// Legacy records without this field default to `true` so existing courses keep working.
    #[serde(default = "default_checked_true")]
    pub check_passed: bool,
    /// Queued for chapter-end batch confirmation because the lesson already sent 3 new cards.
    #[serde(default)]
    pub chapter_queued: bool,
    /// Optional Program id for fixed-key `Program+Concept` deduplication.
    #[serde(default)]
    pub program_id: Option<String>,
    #[serde(default)]
    pub asked: u32,
    #[serde(default)]
    pub first_check_on: Option<NaiveDate>,
    /// A newer idea replaced it: kept as history, no longer asked.
    #[serde(default)]
    pub superseded_by: Option<String>,
}

fn default_checked_true() -> bool {
    true
}

/// Canonical fixed key `Program+Concept` used for idempotent L-Brain card binding.
/// Synced with frozen M0 contract `schema::format_brain_writeback_key`.
pub fn program_concept_key(program_id: &str, term: &str) -> String {
    let norm_term = term
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    crate::schema::format_brain_writeback_key(program_id, &norm_term)
}

/// Maximum new pending cards sent to L-Brain per lesson; excess concepts wait for chapter-end batch.
pub const MAX_PENDING_CARDS_PER_LESSON: usize = 3;

/// Partition newly checked concepts into `(send_now, defer_to_chapter_batch)`.
/// Concepts that did NOT pass the mastery check are excluded from both lists.
pub fn partition_lesson_brain_cards(
    concepts: &[ConceptRecord],
    max_immediate: usize,
) -> (Vec<String>, Vec<String>) {
    let mut send_now = Vec::new();
    let mut defer_batch = Vec::new();
    for c in concepts {
        if !c.check_passed || c.sent || c.card_id.is_some() || c.superseded_by.is_some() {
            continue;
        }
        if send_now.iter().any(|t: &String| same_term(t, &c.card.term))
            || defer_batch.iter().any(|t: &String| same_term(t, &c.card.term))
        {
            continue;
        }
        if send_now.len() < max_immediate {
            send_now.push(c.card.term.clone());
        } else {
            defer_batch.push(c.card.term.clone());
        }
    }
    (send_now, defer_batch)
}

impl ConceptRecord {
    /// The question to ask now: the kinds in turn, skipping kinds this concept has none of.
    pub fn next_question(&self) -> Option<&ConceptQuestion> {
        if self.card.questions.is_empty() {
            return None;
        }
        (0..QUESTION_KINDS.len())
            .map(|i| QUESTION_KINDS[(self.asked as usize + i) % QUESTION_KINDS.len()])
            .find_map(|k| self.card.questions.iter().find(|q| q.kind == k))
            .or_else(|| self.card.questions.first())
    }

    /// Learned on an earlier day, not in L-Brain yet, never checked: asked once, here.
    pub fn first_check_due(&self, today: NaiveDate) -> bool {
        self.superseded_by.is_none() && self.card_id.is_none() && self.first_check_on.is_none() && self.learned_on < today
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    pub right: u32,
    pub total: u32,
}

impl Tally {
    pub fn add(&mut self, right: bool) {
        self.total = self.total.saturating_add(1);
        if right {
            self.right = self.right.saturating_add(1);
        }
    }
    pub fn pct(&self) -> Option<u32> {
        (self.total > 0).then(|| (self.right * 100 + self.total / 2) / self.total)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CourseLearning {
    pub completed_lectures: Vec<String>,
    pub confirmed_reports: Vec<String>,
    /// Links the learner drew right, and how many were tried.
    pub links: Vec<String>,
    pub link_tries: Tally,
    pub concepts: Vec<ConceptRecord>,
    /// Best teach-back per topic: key points covered of all.
    pub teach_backs: BTreeMap<String, Tally>,
    /// Predictions made before the answer was shown, per id: 0–100 closeness (first try).
    pub predictions: BTreeMap<String, u32>,
    /// Choices made while diagnosing, first tries only.
    pub diagnosis: Tally,
    /// Review answers per kind of question.
    pub reviews: BTreeMap<String, Tally>,
    pub exported_to_paper: Option<String>,
}

impl CourseLearning {
    pub fn concept(&self, term: &str) -> Option<&ConceptRecord> {
        self.concepts.iter().find(|c| same_term(&c.card.term, term))
    }
    pub fn concept_mut(&mut self, term: &str) -> Option<&mut ConceptRecord> {
        self.concepts.iter_mut().find(|c| same_term(&c.card.term, term))
    }
    /// Add what a lesson taught; a concept already there keeps its history and gets the new wording.
    pub fn learn(&mut self, card: ConceptCard, today: NaiveDate) {
        if card.term.trim().is_empty() {
            return;
        }
        match self.concept_mut(&card.term) {
            Some(c) => c.card = ConceptCard { term: c.card.term.clone(), ..card },
            None => self.concepts.push(ConceptRecord {
                card,
                learned_on: today,
                card_id: None,
                sent: false,
                check_passed: true,
                chapter_queued: false,
                program_id: None,
                asked: 0,
                first_check_on: None,
                superseded_by: None,
            }),
        }
    }
}

pub fn same_term(a: &str, b: &str) -> bool {
    let key = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    key(a) == key(b)
}

/// One axis of 學習分析: `None` = nothing to count yet, and the page leaves it blank.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Axis {
    pub id: String,
    pub name: String,
    pub pct: Option<u32>,
}

/// The five axes from what was counted. `card_scores` are L-Brain's 0–100 scores of this
/// course's cards.
pub fn axes(l: &CourseLearning, card_scores: &[u32]) -> Vec<Axis> {
    let mean = |v: &mut dyn Iterator<Item = u32>| {
        let (n, sum) = v.fold((0u32, 0u32), |(n, s), x| (n + 1, s + x));
        (n > 0).then(|| (sum + n / 2) / n)
    };
    let axis = |id: &str, name: &str, pct| Axis { id: id.into(), name: name.into(), pct };
    vec![
        axis("memory", "記憶穩固度", mean(&mut card_scores.iter().copied())),
        axis("links", "概念連結度", l.link_tries.pct()),
        axis("teach", "費曼表達度", mean(&mut l.teach_backs.values().filter_map(Tally::pct))),
        axis("transfer", "跨題遷移力", l.reviews.get("apply").and_then(Tally::pct)),
        axis("practice", "實戰判斷力", l.diagnosis.pct()),
    ]
}

/// Consecutive days with activity, ending today or yesterday (`days` in any order).
pub fn streak(days: &[NaiveDate], today: NaiveDate) -> u32 {
    let set: std::collections::BTreeSet<_> = days.iter().copied().collect();
    let mut day = if set.contains(&today) { today } else { today - chrono::Duration::days(1) };
    let mut n = 0;
    while set.contains(&day) {
        n += 1;
        day -= chrono::Duration::days(1);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn card(term: &str) -> ConceptCard {
        let q = |k: &str| ConceptQuestion { kind: k.into(), question: format!("{k}?"), answer: "a".into() };
        ConceptCard { term: term.into(), questions: vec![q("what"), q("relation"), q("apply")], ..Default::default() }
    }

    #[test]
    fn questions_rotate_and_skip_missing_kinds() {
        let mut l = CourseLearning::default();
        l.learn(card("etcd"), d("2026-12-01"));
        let kinds: Vec<String> = (0..4)
            .map(|_| {
                let c = l.concept_mut("ETCD").unwrap();
                let k = c.next_question().unwrap().kind.clone();
                c.asked += 1;
                k
            })
            .collect();
        assert_eq!(kinds, ["what", "relation", "apply", "what"]);
        let c = l.concept_mut("etcd").unwrap();
        c.card.questions.retain(|q| q.kind != "relation");
        c.asked = 1;
        assert_eq!(c.next_question().unwrap().kind, "apply");
        c.card.questions.clear();
        assert!(c.next_question().is_none());
    }

    #[test]
    fn learning_again_keeps_history() {
        let mut l = CourseLearning::default();
        l.learn(card("etcd"), d("2026-12-01"));
        l.concept_mut("etcd").unwrap().asked = 2;
        l.learn(ConceptCard { summary: "新".into(), ..card("Etcd") }, d("2026-12-09"));
        assert_eq!(l.concepts.len(), 1);
        let c = &l.concepts[0];
        assert_eq!((c.asked, c.card.summary.as_str(), c.card.term.as_str(), c.learned_on), (2, "新", "etcd", d("2026-12-01")));
    }

    #[test]
    fn first_check_waits_a_day_and_happens_once() {
        let mut l = CourseLearning::default();
        l.learn(card("etcd"), d("2026-12-01"));
        let c = l.concept_mut("etcd").unwrap();
        assert!(!c.first_check_due(d("2026-12-01")));
        assert!(c.first_check_due(d("2026-12-02")));
        c.first_check_on = Some(d("2026-12-02"));
        assert!(!c.first_check_due(d("2026-12-20")));
        c.first_check_on = None;
        c.card_id = Some("k1".into());
        assert!(!c.first_check_due(d("2026-12-20")), "a card in L-Brain is asked when L-Brain says");
    }

    #[test]
    fn axes_are_blank_without_data() {
        let mut l = CourseLearning::default();
        assert!(axes(&l, &[]).iter().all(|a| a.pct.is_none()));
        l.diagnosis.add(true);
        l.diagnosis.add(false);
        l.teach_backs.insert("a".into(), Tally { right: 3, total: 4 });
        let v = axes(&l, &[60, 81]);
        assert_eq!(v.iter().map(|a| a.pct).collect::<Vec<_>>(), [Some(71), None, Some(75), None, Some(50)]);
    }

    #[test]
    fn streak_counts_back_from_today_or_yesterday() {
        let t = d("2026-12-22");
        assert_eq!(streak(&[], t), 0);
        assert_eq!(streak(&[d("2026-12-20"), d("2026-12-21")], t), 2);
        assert_eq!(streak(&[d("2026-12-22"), d("2026-12-21"), d("2026-12-19")], t), 2);
        assert_eq!(streak(&[d("2026-12-19")], t), 0);
    }

    #[test]
    fn program_concept_key_and_lesson_card_partition_prevent_brain_spam() {
        assert_eq!(
            program_concept_key("Prog-KubeRay", "  Ray   Autoscaler "),
            "lorecourse:brain:prog-kuberay::ray autoscaler"
        );
        let mut l = CourseLearning::default();
        for i in 1..=5 {
            l.learn(card(&format!("Concept-{i}")), d("2026-12-30"));
        }
        // Mark Concept-2 as NOT checked yet: must be skipped entirely.
        l.concepts[1].check_passed = false;
        let (send_now, defer_batch) =
            partition_lesson_brain_cards(&l.concepts, MAX_PENDING_CARDS_PER_LESSON);
        assert_eq!(send_now, vec!["Concept-1", "Concept-3", "Concept-4"]);
        assert_eq!(defer_batch, vec!["Concept-5"]);
    }
}
