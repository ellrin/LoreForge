//! 新發現: new papers on the streets. Pure rules, no network:
//!
//! - what is worth a place ([`judge`]): strict, zero is a fine answer, fresh preprints are watched first;
//! - where a paper belongs ([`place`]): a course, a course and a road to a second one, or the lab;
//! - how few wait ([`settle`]): three per course, the rest go to 檔案館 and stay findable; what
//!   overturns something already learned never leaves;
//! - how often to look ([`next_round`]): fast fields every two weeks, others monthly, reviews
//!   quarterly; unread rounds slow it down, then stop it until the learner is back.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};

pub const SCHEMA: &str = "lore.course.frontier/1";
/// Papers of the automatic search waiting on one street.
pub const MAX_WAITING: usize = 3;
/// The district for papers that fit no course.
pub const LAB: &str = "research-lab";
/// Papers of one topic in the lab before 開成特區 is offered.
pub const DISTRICT_AT: usize = 3;
const FAST_DAYS: i64 = 14;
const SLOW_DAYS: i64 = 30;
const REVIEW_DAYS: i64 = 90;
/// A preprint younger than this is only watched.
const FRESH_DAYS: i64 = 60;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Too new to judge: looked at again next round.
    Watch,
    /// On the street.
    #[default]
    Waiting,
    /// In 檔案館.
    Library,
    Read,
}

/// What a paper does to the course (K3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffectKind {
    /// 補強
    Support,
    /// 延伸
    Extend,
    /// 挑戰
    Challenge,
    /// 取代
    Replace,
    /// 無影響
    #[default]
    None,
}

/// The three lines of the approval card, and the concept they are about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Effect {
    pub kind: EffectKind,
    /// 改了什麼
    pub change: String,
    /// 為什麼重要
    pub why: String,
    /// The learned concept it touches (影響哪一課).
    pub concept: String,
    /// For `replace`: the concept that takes its place.
    pub by: String,
    /// `None` = not decided; `Some(true)` = in the course.
    pub merged: Option<bool>,
    pub merged_on: Option<NaiveDate>,
}

impl Effect {
    pub fn overturns(&self) -> bool {
        matches!(self.kind, EffectKind::Challenge | EffectKind::Replace) && !self.concept.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Paper {
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub published: Option<NaiveDate>,
    pub venue: Option<String>,
    pub doi: Option<String>,
    pub arxiv: Option<String>,
    pub url: Option<String>,
    pub pdf_url: Option<String>,
    pub is_oa: bool,
    #[serde(rename = "abstract")]
    pub abstract_text: Option<String>,
    pub citations: Option<u64>,
    pub is_review: bool,
    pub preprint: bool,
    /// L-Reader's id, once the PDF is in the library.
    pub sha: Option<String>,
    /// Added by the learner: never filtered, never moved away, not counted in the three.
    pub manual: bool,
    /// The topic it was added under ("JEPA").
    pub topic: Option<String>,
    /// One line: its part in the topic's story.
    pub note: String,
    pub district_id: String,
    /// A second course it belongs to: a road on the map.
    pub road_to: Option<String>,
    pub score: f64,
    pub effect: Effect,
    pub state: State,
    pub added_on: Option<NaiveDate>,
    pub opened_on: Option<NaiveDate>,
    pub read_on: Option<NaiveDate>,
    /// The lesson is written; until then the station is a wireframe.
    pub ready: bool,
    /// Why it has no lesson yet, with what to do.
    pub problem: Option<String>,
    /// The papers a merged story covers (H2).
    pub covers: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Round {
    pub last: Option<NaiveDate>,
    pub last_review: Option<NaiveDate>,
    /// Rounds in a row whose papers were not opened.
    pub unread: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shelf {
    pub schema: String,
    pub papers: Vec<Paper>,
    pub rounds: BTreeMap<String, Round>,
    /// Seen and not taken: never judged twice.
    pub passed: BTreeSet<String>,
}

/// A course as the filter and the placing see it.
#[derive(Debug, Clone, Default)]
pub struct Course {
    pub id: String,
    pub title: String,
    /// What it is about: title words, concepts, search words.
    pub words: Vec<String>,
    /// Searched for with these.
    pub query: String,
    /// AI and what lives on it: looks every two weeks.
    pub fast: bool,
}

impl Paper {
    /// The same paper from any source.
    pub fn key(&self) -> String {
        match (&self.doi, &self.arxiv) {
            (_, Some(a)) => format!("arxiv:{a}"),
            (Some(d), _) if d.starts_with("10.48550/arxiv.") => format!("arxiv:{}", &d[15..]),
            (Some(d), _) => format!("doi:{d}"),
            _ => format!("title:{}", self.title.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>()),
        }
    }
    pub fn text(&self) -> String {
        format!("{} {}", self.title, self.abstract_text.as_deref().unwrap_or("")).to_lowercase()
    }
    fn months(&self, today: NaiveDate) -> f64 {
        self.published.map(|d| ((today - d).num_days().max(15)) as f64 / 30.0).unwrap_or(12.0)
    }
    fn velocity(&self, today: NaiveDate) -> f64 {
        self.citations.unwrap_or(0) as f64 / self.months(today)
    }
}

/// Does `word` stand in `text` as a word (both lower case)? Chinese needs no word edges.
fn has_word(text: &str, word: &str) -> bool {
    let w = word.trim().to_lowercase();
    if w.is_empty() {
        return false;
    }
    if !w.is_ascii() {
        return text.contains(&w);
    }
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphanumeric());
    text.match_indices(&w).any(|(i, m)| {
        let after = &text[i + m.len()..];
        edge(text[..i].chars().next_back()) && (edge(after.chars().next()) || (after.starts_with('s') && edge(after.chars().nth(1))))
    })
}

/// How much a paper is about a course: 0–1 (three of its words, one of them in the title, is 1).
pub fn relevance(p: &Paper, c: &Course) -> f64 {
    let (title, text) = (p.title.to_lowercase(), p.text());
    let words: BTreeSet<String> = c.words.iter().map(|w| w.trim().to_lowercase()).filter(|w| w.chars().count() >= 2).collect();
    let hits = words.iter().filter(|w| has_word(&text, w)).count();
    let in_title = words.iter().any(|w| has_word(&title, w));
    ((hits.min(3) as f64) * 0.25 + if in_title { 0.25 } else { 0.0 }).min(1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Take(f64),
    Watch,
    Pass,
}

/// Is a paper of this round's `batch` worth the learner's time? Relevance first; then a review,
/// citations against papers of the same age, code, peer review. Two of the four, at least.
pub fn judge(p: &Paper, c: &Course, batch: &[Paper], today: NaiveDate) -> Verdict {
    let rel = relevance(p, c);
    if rel < 0.5 || p.abstract_text.as_deref().is_none_or(|a| a.chars().count() < 120) {
        return Verdict::Pass;
    }
    let mut same: Vec<f64> = batch.iter().filter(|q| (q.months(today) - p.months(today)).abs() <= 3.0).map(|q| q.velocity(today)).collect();
    same.sort_by(f64::total_cmp);
    let median = same.get(same.len() / 2).copied().unwrap_or(0.0);
    let rising = p.velocity(today) >= 1.0 && p.velocity(today) >= median * 2.0;
    let text = p.text();
    let code = ["github.com", "code is available", "code available", "open-source", "open source", "we release"].iter().any(|k| text.contains(k));
    let signs = [p.is_review, rising, code, !p.preprint].iter().filter(|x| **x).count();
    let age = p.published.map(|d| (today - d).num_days()).unwrap_or(i64::MAX);
    if signs >= 2 {
        return Verdict::Take(rel + signs as f64 * 0.25 + (p.velocity(today) + 1.0).ln() * 0.1);
    }
    if p.preprint && age < FRESH_DAYS && rel >= 0.75 { Verdict::Watch } else { Verdict::Pass }
}

/// Where a paper the learner brought belongs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub district_id: String,
    pub road_to: Option<String>,
}

pub fn place(p: &Paper, courses: &[Course]) -> Place {
    let mut v: Vec<(f64, &Course)> = courses.iter().map(|c| (relevance(p, c), c)).filter(|(r, _)| *r >= 0.5).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    match v.as_slice() {
        [] => Place { district_id: LAB.into(), road_to: None },
        [(best, c), rest @ ..] => Place { district_id: c.id.clone(), road_to: rest.first().filter(|(r, _)| *r >= best * 0.7).map(|(_, c)| c.id.clone()) },
    }
}

/// Keep at most three automatic papers waiting on a street; the rest go to 檔案館. The
/// learner's own papers and those that overturn something learned stay and take no place.
pub fn settle(shelf: &mut Shelf, district: &str) {
    let mut idx: Vec<usize> = (0..shelf.papers.len())
        .filter(|&i| {
            let p = &shelf.papers[i];
            p.district_id == district && p.state == State::Waiting && !p.manual && !p.effect.overturns()
        })
        .collect();
    // newest round first, then the better one
    idx.sort_by(|&a, &b| {
        let (a, b) = (&shelf.papers[a], &shelf.papers[b]);
        b.added_on.cmp(&a.added_on).then(b.score.total_cmp(&a.score))
    });
    for i in idx.into_iter().skip(MAX_WAITING) {
        shelf.papers[i].state = State::Library;
    }
}

/// Unread, unopened papers in 檔案館 that share a topic: `(topic, ids)`, for 「這段時間發生了什麼」.
pub fn mergeable(shelf: &Shelf, district: &str) -> Vec<(String, Vec<String>)> {
    let told: BTreeSet<&String> = shelf.papers.iter().flat_map(|p| &p.covers).collect();
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in shelf.papers.iter().filter(|p| p.district_id == district && p.state == State::Library && p.opened_on.is_none() && p.covers.is_empty() && !told.contains(&p.id)) {
        let topic = if p.effect.concept.is_empty() { p.topic.clone().unwrap_or_default() } else { p.effect.concept.clone() };
        if !topic.is_empty() {
            by.entry(topic).or_default().push(p.id.clone());
        }
    }
    by.into_iter().filter(|(_, v)| v.len() >= 2).collect()
}

/// Topics in the lab with enough papers to become a course of their own.
pub fn ripe_topics(shelf: &Shelf) -> Vec<String> {
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for p in shelf.papers.iter().filter(|p| p.district_id == LAB) {
        if let Some(t) = p.topic.as_deref() {
            *by.entry(t).or_insert(0) += 1;
        }
    }
    by.into_iter().filter(|(_, n)| *n >= DISTRICT_AT).map(|(t, _)| t.to_string()).collect()
}

/// When a course looks for new papers again: `None` = it waits until the learner is back.
pub fn next_round(r: &Round, fast: bool) -> Option<NaiveDate> {
    let last = match r.last {
        Some(d) => d,
        None => return Some(NaiveDate::MIN),
    };
    let base = if fast { FAST_DAYS } else { SLOW_DAYS };
    match r.unread {
        0 | 1 => Some(last + Duration::days(base)),
        2 | 3 => Some(last + Duration::days(SLOW_DAYS)),
        _ => None,
    }
}

pub fn review_due(r: &Round, today: NaiveDate) -> bool {
    r.last_review.is_none_or(|d| today - d >= Duration::days(REVIEW_DAYS))
}

/// Before a new round: did the last one get any attention?
pub fn count_unread(shelf: &mut Shelf, district: &str) {
    let last = shelf.rounds.get(district).and_then(|r| r.last);
    let Some(last) = last else { return };
    let round: Vec<&Paper> = shelf.papers.iter().filter(|p| p.district_id == district && !p.manual && p.added_on == Some(last)).collect();
    if round.is_empty() {
        return;
    }
    let ignored = round.iter().all(|p| p.opened_on.is_none());
    let r = shelf.rounds.entry(district.to_string()).or_default();
    r.unread = if ignored { r.unread + 1 } else { 0 };
}

/// The learner is back: the pace starts again.
pub fn back(shelf: &mut Shelf, district: &str) {
    shelf.rounds.entry(district.to_string()).or_default().unread = 0;
}

/// Fields that move fast enough for a look every two weeks.
pub fn is_fast(words: &[String]) -> bool {
    const FAST: [&str; 16] = ["llm", "language model", "deep learning", "neural", "machine learning", "reinforcement learning", "transformer", "foundation model", "diffusion", "vla", "jepa", "gpu", "ray", "agent", "機器學習", "深度學習"];
    let t = words.join(" ").to_lowercase();
    FAST.iter().any(|k| has_word(&t, k))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn course() -> Course {
        Course { id: "robotics-control".into(), title: "機器人控制".into(), words: ["model predictive control", "reinforcement learning", "legged locomotion", "MPC"].map(String::from).to_vec(), ..Default::default() }
    }
    fn paper(id: &str) -> Paper {
        Paper {
            id: id.into(),
            title: "Reinforcement learning for legged locomotion: a survey".into(),
            abstract_text: Some(format!("We review reinforcement learning and model predictive control for robots. {}", "More text here. ".repeat(10))),
            published: Some(d("2026-06-01")),
            citations: Some(40),
            is_review: true,
            doi: Some(format!("10.1/{id}")),
            district_id: "robotics-control".into(),
            added_on: Some(d("2026-12-01")),
            ..Default::default()
        }
    }

    #[test]
    fn the_filter_is_strict_and_zero_is_fine() {
        let (c, t) = (course(), d("2026-12-22"));
        assert!(matches!(judge(&paper("a"), &c, &[paper("a")], t), Verdict::Take(_)));
        let off = Paper { title: "A survey of coral reefs".into(), abstract_text: Some("Reefs and fish. ".repeat(20)), ..paper("b") };
        assert_eq!(judge(&off, &c, &[], t), Verdict::Pass);
        // a fresh preprint with nothing but its subject is watched, an old one is not taken
        let pre = Paper { preprint: true, is_review: false, citations: Some(0), published: Some(d("2026-12-10")), ..paper("c") };
        assert_eq!(judge(&pre, &c, &[], t), Verdict::Watch);
        assert_eq!(judge(&Paper { published: Some(d("2026-05-10")), ..pre.clone() }, &c, &[], t), Verdict::Pass);
        // no abstract, no judgement
        assert_eq!(judge(&Paper { abstract_text: None, ..paper("d") }, &c, &[], t), Verdict::Pass);
        // citations count against papers of the same age
        let rising = Paper { preprint: true, is_review: false, citations: Some(60), abstract_text: Some(format!("{} Code is available.", paper("x").abstract_text.unwrap())), ..paper("e") };
        let crowd: Vec<Paper> = (0..5).map(|i| Paper { citations: Some(2), ..paper(&i.to_string()) }).collect();
        assert!(matches!(judge(&rising, &c, &crowd, t), Verdict::Take(_)));
        let famous: Vec<Paper> = (0..5).map(|i| Paper { citations: Some(900), ..paper(&i.to_string()) }).collect();
        assert_eq!(judge(&rising, &c, &famous, t), Verdict::Pass);
    }

    #[test]
    fn words_match_whole() {
        assert!(has_word("two rays and a pod", "ray") && !has_word("an array of pods", "ray"));
        assert!(has_word("機器學習的歷史", "學習"));
    }

    #[test]
    fn a_paper_goes_to_its_course_a_road_or_the_lab() {
        let k8s = Course { id: "k8s-campaign".into(), words: vec!["Kubernetes".into(), "container".into(), "reinforcement learning".into(), "model predictive control".into(), "robots".into()], ..Default::default() };
        let one = place(&paper("a"), &[course()]);
        assert_eq!((one.district_id.as_str(), one.road_to), ("robotics-control", None));
        let two = place(&paper("a"), &[k8s.clone(), course()]);
        assert_eq!(two.road_to.as_deref().map(|r| r != two.district_id), Some(true));
        let none = Paper { title: "Coral".into(), abstract_text: None, ..Default::default() };
        assert_eq!(place(&none, &[k8s, course()]).district_id, LAB);
    }

    #[test]
    fn three_wait_and_what_overturns_never_leaves() {
        let mut s = Shelf::default();
        for i in 0..5 {
            s.papers.push(Paper { score: i as f64, ..paper(&format!("p{i}")) });
        }
        s.papers.push(Paper { manual: true, added_on: Some(d("2026-01-01")), ..paper("mine") });
        s.papers.push(Paper { added_on: Some(d("2026-01-01")), effect: Effect { kind: EffectKind::Replace, concept: "MPC".into(), ..Default::default() }, ..paper("big") });
        settle(&mut s, "robotics-control");
        let on: Vec<&str> = s.papers.iter().filter(|p| p.state == State::Waiting).map(|p| p.id.as_str()).collect();
        assert_eq!(on, ["p2", "p3", "p4", "mine", "big"]);
        assert_eq!(s.papers.len(), 7, "nothing is thrown away");
    }

    #[test]
    fn a_busy_learner_slows_the_search_then_stops_it() {
        let mut s = Shelf::default();
        s.rounds.insert("robotics-control".into(), Round { last: Some(d("2026-12-01")), ..Default::default() });
        s.papers.push(paper("a"));
        let next = |s: &Shelf| next_round(&s.rounds["robotics-control"], true);
        assert_eq!(next(&s), Some(d("2026-12-15")));
        for _ in 0..2 {
            count_unread(&mut s, "robotics-control");
        }
        assert_eq!(next(&s), Some(d("2026-12-31")), "monthly after two unread rounds");
        for _ in 0..2 {
            count_unread(&mut s, "robotics-control");
        }
        assert_eq!(next(&s), None);
        back(&mut s, "robotics-control");
        assert_eq!(next(&s), Some(d("2026-12-15")));
        s.papers[0].opened_on = Some(d("2026-12-03"));
        count_unread(&mut s, "robotics-control");
        assert_eq!(s.rounds["robotics-control"].unread, 0);
        assert_eq!(next_round(&Round::default(), true), Some(NaiveDate::MIN));
    }

    #[test]
    fn library_papers_of_one_topic_merge_and_topics_ripen() {
        let mut s = Shelf::default();
        for i in 0..3 {
            s.papers.push(Paper { state: State::Library, topic: Some("JEPA".into()), district_id: LAB.into(), ..paper(&format!("j{i}")) });
        }
        assert_eq!(mergeable(&s, LAB), vec![("JEPA".to_string(), vec!["j0".into(), "j1".into(), "j2".into()])]);
        assert_eq!(ripe_topics(&s), ["JEPA"]);
        // once one lesson tells them all, they are not offered again
        s.papers.push(Paper { covers: vec!["j0".into(), "j1".into(), "j2".into()], ..paper("story") });
        assert!(mergeable(&s, LAB).is_empty());
        s.papers.pop();
        s.papers[0].opened_on = Some(d("2026-12-02"));
        s.papers[1].opened_on = Some(d("2026-12-02"));
        assert!(mergeable(&s, LAB).is_empty());
    }

    #[test]
    fn one_paper_one_key() {
        let a = Paper { arxiv: Some("2301.08243".into()), doi: Some("10.48550/arxiv.2301.08243".into()), ..Default::default() };
        let b = Paper { doi: Some("10.48550/arxiv.2301.08243".into()), ..Default::default() };
        assert_eq!(a.key(), b.key());
        assert!(is_fast(&["Ray cluster".into()]) && !is_fast(&["array".into()]));
    }
}
