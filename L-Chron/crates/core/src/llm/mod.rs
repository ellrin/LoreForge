//! P5 — the LLM tasks' contracts (docs/l-chron.md §11): for each task, the input, a prompt
//! builder and a parser of the model's answer. No model is called here (the server sends the
//! [`Prompt`] through lore-llm). Inputs are already capped by the caller (Top-K, §12A-7);
//! builders still truncate defensively. Every user-facing text is Traditional Chinese.
//!
//! Parsers accept the JSON alone or inside a ```json fence, ignore unknown fields, and refuse
//! (Err) rather than guess when a required field is missing or out of range.

mod draft;
mod hero;
mod intake;
mod layout_task;
mod quick;
mod text;
mod util;

pub use util::MAX_FEED_ITEMS;

use crate::types::*;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// Task ids as in `tasks.toml`. FROZEN.
pub mod task {
    pub const INTAKE: &str = "ch-intake";
    pub const DRAFT: &str = "ch-draft";
    pub const LAYOUT: &str = "ch-layout";
    pub const IMAGE: &str = "ch-image";
    pub const ANCHORS: &str = "ch-anchors";
    pub const SVG: &str = "ch-svg";
    pub const QUICK: &str = "ch-quick";
    pub const DIGEST: &str = "ch-digest";
    pub const FEED: &str = "ch-feed";
    pub const SEARCH: &str = "ch-search";
    pub const EXTRACT: &str = "ch-extract";
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prompt {
    pub system: String,
    pub user: String,
    /// JSON schema the answer must follow, when the task answers JSON.
    pub schema: Option<serde_json::Value>,
}

// ── ch-intake: 3–5 multiple-choice questions, asked once ──
pub fn intake_prompt(form: &IntakeForm, known_tags: &[String]) -> Prompt {
    intake::prompt(form, known_tags)
}
/// 3–5 questions, each 2–4 options, ids unique.
pub fn intake_parse(answer: &str) -> crate::Result<Vec<Question>> {
    intake::parse(answer)
}

// ── ch-draft: the project's building blocks ──
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub tags: Vec<String>,
    pub anchors: Vec<Anchor>,
    pub series: Vec<SeriesDef>,
    pub milestones: Vec<Milestone>,
    pub sources: Vec<SourceDef>,
    pub reminders: Vec<Reminder>,
    /// Tags the model made up (not in `known_tags`): the screen asks the author.
    pub new_tags: Vec<String>,
}
pub fn draft_prompt(intake: &Intake, known_tags: &[String], today: NaiveDate) -> Prompt {
    draft::prompt(intake, known_tags, today)
}
/// Gives fresh ids (the model's ids are only references between items and are remapped).
pub fn draft_parse(answer: &str, known_tags: &[String], today: NaiveDate) -> crate::Result<Draft> {
    draft::parse(answer, known_tags, today)
}

// ── ch-layout: N specs, each with a hero description and its parts ──
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutAsk {
    pub project: Project,
    /// Titles and ids only (no entries).
    pub milestones: Vec<(Id, String, Option<Id>)>,
    pub series: Vec<(Id, String)>,
    pub folders: Vec<String>,
    pub style: String,
    pub prompt: String,
    pub keep: Vec<Spec>,
    pub avoid: Vec<Spec>,
    pub examples: Vec<Spec>,
    pub make: usize,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutIdea {
    pub spec: Spec,
    /// `None` = no hero picture for this one.
    pub hero: Option<HeroMeta>,
    /// part name → milestone id.
    pub parts: Vec<(String, Option<Id>)>,
}
pub fn layout_prompt(ask: &LayoutAsk) -> Prompt {
    layout_task::prompt(ask)
}
pub fn layout_parse(answer: &str, make: usize) -> crate::Result<Vec<LayoutIdea>> {
    layout_task::parse(answer, make)
}

// ── ch-image: the picture (image output; no parser, the server gets bytes) ──
pub fn image_prompt(hero: &HeroMeta, style: &str) -> String {
    hero::image_prompt(hero, style)
}

// ── ch-anchors: boxes of named parts on the picture (vision) ──
pub fn anchors_prompt(parts: &[String]) -> Prompt {
    hero::anchors_prompt(parts)
}
/// `[{part, box_2d: [ymin, xmin, ymax, xmax]}]`, 0–1000; unknown parts dropped; x/y = centre.
pub fn anchors_parse(answer: &str, parts: &[String]) -> crate::Result<Vec<HeroAnchor>> {
    hero::anchors_parse(answer, parts)
}

// ── ch-svg: fallback picture ──
pub fn svg_prompt(hero: &HeroMeta, style: &str) -> Prompt {
    hero::svg_prompt(hero, style)
}
/// The `<svg>…</svg>` element out of the answer (sanitizing is `layout::sanitize_svg`).
pub fn svg_parse(answer: &str) -> crate::Result<String> {
    hero::svg_parse(answer)
}

// ── ch-quick: one sentence → entry / values / milestone ──
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuickAsk {
    pub text: String,
    pub today: NaiveDate,
    /// The forced project, if the author picked one.
    pub project: Option<Id>,
    /// Top-5 candidate projects (id, name, tags) from the index.
    pub projects: Vec<(Id, String, Vec<String>)>,
    /// Top-8 milestones (project, id, title).
    pub milestones: Vec<(Id, Id, String)>,
    /// Series of the candidate projects (project, id, name, kind, unit).
    pub series: Vec<(Id, Id, String, SeriesKind, String)>,
}
pub fn quick_prompt(ask: &QuickAsk) -> Prompt {
    quick::prompt(ask)
}
/// Refuses a project or series id not offered in `ask`.
pub fn quick_parse(answer: &str, ask: &QuickAsk) -> crate::Result<Preview> {
    quick::parse(answer, ask)
}

// ── ch-digest: layered (day ← entries+feed, week ← days, month ← weeks) ──
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DigestAsk {
    pub project: String,
    pub period: DigestPeriod,
    /// Day: entry texts (capped); week/month: the lower digests.
    pub lines: Vec<String>,
    pub feed: Vec<FeedItem>,
    /// `title: from → to %` and milestones done in the period.
    pub progress: Vec<String>,
}
pub fn digest_prompt(ask: &DigestAsk) -> Prompt {
    text::digest_prompt(ask)
}
/// The inputs hash written with the digest (stable across runs).
pub fn digest_inputs_hash(ask: &DigestAsk) -> String {
    text::digest_inputs_hash(ask)
}

// ── ch-feed: 2–3 sentences per item, one call per run ──
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RawItem {
    pub title: String,
    pub url: String,
    /// Body text, already cut to a few thousand characters. Never stored.
    pub text: String,
}
pub fn feed_prompt(items: &[RawItem], topic: &str) -> Prompt {
    text::feed_prompt(items, topic)
}
/// One summary per item, same order; a summary longer than three sentences is cut.
pub fn feed_parse(answer: &str, n: usize) -> crate::Result<Vec<String>> {
    text::feed_parse(answer, n)
}

// ── ch-search: web search source (the model searches) ──
pub fn search_prompt(query: &str, max_items: u32, today: NaiveDate) -> Prompt {
    text::search_prompt(query, max_items, today)
}
/// Items with title, url, and a 2–3 sentence summary each.
pub fn search_parse(answer: &str, max_items: u32) -> crate::Result<Vec<(String, String, String)>> {
    text::search_parse(answer, max_items)
}

// ── ch-extract: propose a rule for one value on a page ──
pub fn extract_prompt(page_text: &str, want: &str) -> Prompt {
    text::extract_prompt(page_text, want)
}
/// The rule and the value it found on this page.
pub fn extract_parse(answer: &str) -> crate::Result<(ExtractRule, String)> {
    text::extract_parse(answer)
}

/// Like [`draft_parse`], also accepting the intake form's anchors for relative deadlines.
pub fn draft_parse_with(answer: &str, known_tags: &[String], today: NaiveDate, intake_anchors: &[Anchor]) -> crate::Result<Draft> {
    draft::parse_with(answer, known_tags, today, intake_anchors)
}

/// Like [`layout_parse`]; a part's milestone id not in `milestone_ids` becomes `None`.
pub fn layout_parse_with(answer: &str, make: usize, milestone_ids: &[Id]) -> crate::Result<Vec<LayoutIdea>> {
    layout_task::parse_with(answer, make, milestone_ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_truncate_long_inputs() {
        // known_tags up to 60
        let tags: Vec<String> = (0..100).map(|i| format!("tag{i:03}")).collect();
        let form = IntakeForm { name: "n".into(), ..Default::default() };
        let p = intake_prompt(&form, &tags);
        assert!(p.user.contains("tag059") && !p.user.contains("tag060"));

        // digest: lines up to 80, each up to 400 chars
        let ask = DigestAsk {
            project: "p".into(),
            period: DigestPeriod::Day { date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap() },
            lines: (0..100).map(|i| format!("L{i:03}{}", "字".repeat(1000))).collect(),
            feed: vec![],
            progress: vec![],
        };
        let p = digest_prompt(&ask);
        assert!(p.user.contains("L079") && !p.user.contains("L080"));
        assert!(!p.user.contains(&"字".repeat(401)));

        // feed: 30 items, 3000 chars each
        let items: Vec<RawItem> = (0..40)
            .map(|i| RawItem { title: format!("T{i:02}"), url: "https://x.example".into(), text: "文".repeat(5000) })
            .collect();
        let p = feed_prompt(&items, "");
        assert!(p.user.contains("T29") && !p.user.contains("T30"));
        assert!(!p.user.contains(&"文".repeat(3001)) && p.user.contains(&"文".repeat(3000)));
        assert_eq!(p.schema.unwrap()["maxItems"], 30);

        // page_text up to 20000
        let p = extract_prompt(&"頁".repeat(30000), "want");
        assert!(p.user.contains(&"頁".repeat(20000)) && !p.user.contains(&"頁".repeat(20001)));

        // layout: examples up to 3, keep/avoid up to 6
        let spec = |i: u32| Spec { version: i, columns: 12, blocks: vec![] };
        let la = LayoutAsk {
            project: Project {
                id: "p_1".into(), name: "n".into(), description: String::new(), tags: vec![],
                created: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(), archived: false, order: 0,
                anchors: vec![], layout: None, starter: None, intake: None,
            },
            milestones: vec![], series: vec![], folders: vec![], style: String::new(), prompt: String::new(),
            keep: (1..=9).map(spec).collect(), avoid: (1..=9).map(spec).collect(), examples: (1..=9).map(spec).collect(), make: 2,
        };
        let p = layout_prompt(&la);
        assert_eq!(p.user.matches("範例版面 ").count(), 3);
        assert_eq!(p.user.matches("保留的版面 ").count(), 6);
        assert_eq!(p.user.matches("不要這樣的版面 ").count(), 6);

        // quick: texts to 200 chars
        let qa = QuickAsk {
            text: "字".repeat(500), today: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(), project: None,
            projects: vec![("p_a".into(), "名".repeat(300), vec![])], milestones: vec![], series: vec![],
        };
        let p = quick_prompt(&qa);
        assert!(!p.user.contains(&"字".repeat(201)) && !p.user.contains(&"名".repeat(201)));
    }
}
