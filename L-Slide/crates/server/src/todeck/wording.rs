//! The author's wording rules (`style/wording.toml` of the shared folder, lore-notation
//! `punct`) for the English a 論文報告 plan writes: the slide lines, the takeaway line and the
//! speaker notes. Wording only (preferred spellings, hyphen compounds): no punctuation marks and
//! no sentence limits, a slide line is not prose. Titles, `Ref:` lines, citations, equations
//! and any text with Chinese are never touched. What the fix cannot settle is a job warning.

use std::collections::BTreeMap;

use lore_notation::punct::{self, Guard};

use super::plan::Plan;
use super::source::Material;

/// Extract hyphenated technical terms to exempt from the global hyphen-ban rule:
/// 1. Every hyphenated term in the paper's title, keywords, references, and notation.
/// 2. Any hyphenated term appearing repeatedly (`>= 2` times) across the paper's title,
///    abstract, and section headings/bodies (e.g., `"bi-objective"`, `"end-to-end"`).
pub fn paper_hyphen_whitelist(m: &Material) -> Vec<String> {
    let own = format!(
        "{} {} {} {}",
        m.title,
        m.keywords.join(" "),
        m.refs.values().cloned().collect::<Vec<_>>().join(" "),
        serde_json::to_string(&m.notation).unwrap_or_default()
    );
    let mut exempt = punct::hyphenated_terms(&own);
    let mut counts: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut tally = |text: &str| {
        for raw in text.split(|c: char| !(c.is_alphanumeric() || c == '-')) {
            let w = raw.trim_matches('-');
            if w.contains('-')
                && w.chars().any(char::is_alphabetic)
                && w.split('-').all(|p| !p.is_empty())
            {
                let low = w.to_lowercase();
                let entry = counts.entry(low).or_insert_with(|| (0, w.to_string()));
                entry.0 += 1;
            }
        }
    };
    tally(&m.title);
    tally(&m.abstract_text);
    for (h, body) in &m.sections {
        tally(h);
        tally(body);
    }
    for (_, (n, form)) in counts {
        if n >= 2 {
            exempt.push(form);
        }
    }
    exempt.sort_by_key(|w| w.to_lowercase());
    exempt.dedup_by_key(|w| w.to_lowercase());
    exempt
}

/// The shared wording rule as a wording-only guard (None: nothing to check).
pub fn guard_of(home: &lore_home::Home) -> Option<Guard> {
    let raw = std::fs::read_to_string(home.shared_file("style/wording.toml")?).ok()?;
    let rule = punct::Rule::from_toml(&raw)?.wording_only();
    rule.enabled().then(|| Guard { rule, exempt: vec![] })
}

fn has_han(s: &str) -> bool {
    s.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}

/// Fix the plan's English lines in place; returns the warnings (繁中) for what is left.
pub fn apply(plan: &mut Plan, m: &Material, guard: &Guard) -> Vec<String> {
    if !guard.active() {
        return vec![];
    }
    // the paper's own hyphenated terms stay: title/keywords/refs/notation + repeated (>= 2) in abstract/sections
    let g = Guard { rule: guard.rule.clone(), exempt: paper_hyphen_whitelist(m) };
    let mut warnings = vec![];
    let mut one = |s: &mut String, at: &str| {
        if s.trim().is_empty() || has_han(s) {
            return;
        }
        let (fixed, left) = g.finish(s);
        *s = fixed;
        for v in left {
            warnings.push(format!("{at}：用字規則還有一處沒有改掉（{}）", v.describe()));
        }
    };
    for (k, sl) in plan.slides.iter_mut().enumerate() {
        let at = format!("第 {} 頁", k + 1);
        for t in sl.bullets.iter_mut().chain(sl.steps.iter_mut()).chain(sl.flow.iter_mut()) {
            one(t, &at);
        }
        one(&mut sl.takeaway, &at);
        one(&mut sl.notes, &format!("{at}的講者備註"));
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::todeck::plan::PlanSlide;

    fn guard() -> Guard {
        let rule = punct::Rule::from_toml("[punctuation]\nspellings = [\"softmax\", \"cross entropy\"]\nhyphen_whitelist = [\"X-ray\"]\n").unwrap().wording_only();
        Guard { rule, exempt: vec![] }
    }

    #[test]
    fn spellings_are_fixed_in_lines_and_notes_but_not_titles_citations_or_chinese() {
        let mut m = Material { title: "A Self-Supervised Study".into(), ..Default::default() };
        m.refs.insert("a".into(), "Lee et al., Data-Driven Models".into());
        let mut plan = Plan {
            slides: vec![PlanSlide {
                title: "The soft-max head".into(),
                bullets: vec!["A soft-max with cross-entropy: 0.70–0.75, self-supervised, data-driven and task-specific.".into(), "中文的 soft-max 不改".into(), "See \\cite{soft-max} and $soft-max$.".into()],
                takeaway: "Soft max wins".into(),
                notes: "We use cross-entropy; a long long sentence is not checked here.".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let w = apply(&mut plan, &m, &guard());
        let s = &plan.slides[0];
        assert_eq!(s.title, "The soft-max head");
        assert_eq!(s.bullets[0], "A softmax with cross entropy: 0.70–0.75, self-supervised, data-driven and task specific.");
        assert_eq!(s.bullets[1], "中文的 soft-max 不改");
        assert_eq!(s.bullets[2], "See \\cite{soft-max} and $soft-max$.");
        assert_eq!(s.takeaway, "Softmax wins");
        assert_eq!(s.notes, "We use cross entropy; a long long sentence is not checked here.");
        assert!(w.is_empty(), "{w:?}");
        assert!(apply(&mut plan, &m, &Guard::default()).is_empty());
    }

    #[test]
    fn numbered_notes_keep_their_lines() {
        let mut plan = Plan { slides: vec![PlanSlide { notes: "This page covers the head.\n1. A soft-max turns scores into shares.\n2. The cross-entropy compares them.".into(), ..Default::default() }], ..Default::default() };
        apply(&mut plan, &Material::default(), &guard());
        assert_eq!(plan.slides[0].notes, "This page covers the head.\n1. A softmax turns scores into shares.\n2. The cross entropy compares them.");
        assert!(crate::todeck::plan::notes_shape_ok(&plan.slides[0].notes));
    }

    #[test]
    fn paper_local_repeated_hyphenated_terms_are_exempted_from_hyphen_ban() {
        let m = Material {
            title: "Adaptive Grader".into(),
            abstract_text: "We train an end-to-end bi-objective model for lesion grading.".into(),
            sections: vec![
                ("Method".into(), "Our bi-objective loss allows end-to-end optimization with a single-pass step.".into()),
            ],
            ..Default::default()
        };
        let wl = paper_hyphen_whitelist(&m);
        assert!(wl.iter().any(|w| w.eq_ignore_ascii_case("bi-objective")), "{wl:?}");
        assert!(wl.iter().any(|w| w.eq_ignore_ascii_case("end-to-end")), "{wl:?}");
        // Appeared only once in sections -> not whitelisted.
        assert!(!wl.iter().any(|w| w.eq_ignore_ascii_case("single-pass")), "{wl:?}");

        let mut plan = Plan {
            slides: vec![PlanSlide {
                bullets: vec!["Our bi-objective model enables end-to-end grading and task-specific tuning.".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let w = apply(&mut plan, &m, &guard());
        // bi-objective and end-to-end survive untouched with zero warnings; task-specific is still cleaned.
        assert!(w.is_empty(), "repeated paper-local terms should not trigger warnings: {w:?}");
        assert_eq!(plan.slides[0].bullets[0], "Our bi-objective model enables end-to-end grading and task specific tuning.");
    }
}
