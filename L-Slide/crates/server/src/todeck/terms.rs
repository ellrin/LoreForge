//! `terms` stage: the paper's domain terms against the author's L-Brain (熟／不熟,
//! docs/paper-deck.md 「不熟」標示). The work is `crate::kbterms` (its own owner); this is the
//! stage's call into it.
//!
//! ```ignore
//! pub fn terms(input: &TermsInput) -> kbterms::TermsResult
//! ```
//!
//! - Runs on a blocking thread (`spawn_blocking`): reads the L-Brain from disk.
//! - The stage stores the result as `terms.json` and shows 「名詞 n → 不熟 m」 (`counts.terms`
//!   = `total`, `counts.unknown` = `unfamiliar`). The review window lists the unfamiliar ones;
//!   我懂 there marks them `understood` in this checkpoint before the slides are made, and the
//!   `slides` stage marks the rest (`kbterms::mark_slide`) and saves them next to the deck.

use std::collections::{HashMap, HashSet};

pub use crate::kbterms::TermsResult;
use crate::kbterms::{Familiar, KbName, Term};

use super::source::Material;

pub struct TermsInput<'a> {
    pub material: &'a Material,
    pub notation: &'a lore_notation::Notation,
    pub home: &'a lore_home::Home,
}

pub fn terms(input: &TermsInput) -> TermsResult {
    let mut res = crate::kbterms::terms_for(input.home, &input.material.sections);
    if !input.material.reader.specialist_terms.is_empty() {
        let kb = crate::kbterms::load_names(&crate::kbterms::space_dirs(input.home), &crate::kbterms::member(input.home));
        merge_reader_specialist_terms(&mut res, &input.material.reader.specialist_terms, &kb);
    }
    res
}

/// Incorporate specialist ("red") terms from L-Reader's `nouns.json` into `TermsResult`,
/// respecting L-Brain familiarity states and avoiding duplicates.
pub fn merge_reader_specialist_terms(res: &mut TermsResult, specialist: &[String], kb: &[KbName]) {
    if specialist.is_empty() {
        return;
    }
    let mut existing: HashSet<String> = HashSet::new();
    for t in &res.terms {
        existing.insert(lore_words::phrase_key(&t.text));
        existing.insert(t.key.clone());
        for f in &t.forms {
            existing.insert(lore_words::phrase_key(f));
        }
        if let Some(s) = &t.short {
            existing.insert(lore_words::word_key(s));
        }
    }
    let mut kbk: HashMap<String, &KbName> = HashMap::new();
    for n in kb {
        kbk.entry(lore_words::phrase_key(&n.name)).or_insert(n);
    }
    let mut added = false;
    for raw in specialist {
        let text = raw.trim();
        let key = lore_words::phrase_key(text);
        if key.is_empty() || existing.contains(&key) {
            continue;
        }
        let (card, state, term_key) = match kbk.get(&key) {
            Some(kn) => (Some(kn.card.clone()), kn.state, format!("card:{}", kn.card)),
            None => (None, Familiar::Unknown, key.clone()),
        };
        if existing.contains(&term_key) {
            continue;
        }
        existing.insert(key);
        existing.insert(term_key.clone());
        res.terms.push(Term {
            key: term_key,
            text: text.to_string(),
            kind: "reader".into(),
            short: None,
            card,
            state,
            label: state.label().into(),
            count: 1,
            at: vec![],
            forms: vec![text.to_string()],
            understood: false,
        });
        added = true;
    }
    if added {
        res.terms.sort_by(|a, b| (b.state == Familiar::Unknown).cmp(&(a.state == Familiar::Unknown)).then(b.count.cmp(&a.count)).then(a.text.cmp(&b.text)));
        res.total = res.terms.len();
        res.unfamiliar = res.terms.iter().filter(|t| t.unfamiliar()).count();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_specialist_terms_merge_with_kb_states_and_dedup() {
        let mut res = TermsResult::default();
        let kb = vec![
            KbName { name: "Dice coefficient".into(), card: "c1".into(), title: "Dice coefficient".into(), state: Familiar::Known },
        ];
        let specialist = vec!["Dice coefficient".into(), "anisotropic diffusion".into(), "Anisotropic Diffusion".into()];
        merge_reader_specialist_terms(&mut res, &specialist, &kb);
        assert_eq!(res.total, 2, "{:?}", res.terms);
        assert_eq!(res.unfamiliar, 1, "known KB card is not counted unfamiliar");
        let ad = res.terms.iter().find(|t| t.text.eq_ignore_ascii_case("anisotropic diffusion")).unwrap();
        assert!(ad.unfamiliar() && ad.kind == "reader");
        let dice = res.terms.iter().find(|t| t.text == "Dice coefficient").unwrap();
        assert!(!dice.unfamiliar() && dice.card.as_deref() == Some("c1"));
    }
}
