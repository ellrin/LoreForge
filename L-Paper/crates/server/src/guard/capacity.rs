//! Match the venue's section sizes with the author's paragraph ranges at the
//! outline stage. A capacity estimate says nothing about the quality of prose.
use super::ParagraphRange;
use pc_core::draft::session::{OutlineSection, SECTIONS};
use pc_core::venueprofile::{Profile, canonical_role};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq)]
pub(crate) struct Budget {
    section: &'static str,
    words: usize,
    aim: usize,
    minimum: usize,
}

pub(crate) fn budgets(profile: Option<&Profile>, limit: Option<i64>, ranges: &BTreeMap<String, ParagraphRange>, only: Option<&str>) -> Vec<Budget> {
    let Some(profile) = profile else { return vec![] };
    let sections: Vec<_> = SECTIONS
        .into_iter()
        .filter_map(|name| {
            let s = profile.sections.iter().find(|s| s.role == canonical_role(name))?;
            let mean = s.words.mean;
            (mean.is_finite() && mean > 0.0).then_some((name, mean))
        })
        .collect();
    // Independent means don't necessarily add up to a typical paper. Scale
    // before filtering a single-section revision so its budget stays stable.
    let sum: f64 = sections.iter().map(|(_, mean)| mean).sum();
    let body = profile.body_words.mean;
    let mut total = if body.is_finite() && body > 0.0 && sections.len() == SECTIONS.len() {
        body
    } else {
        sum
    };
    if let Some(cap) = limit.filter(|n| *n > 0) {
        total = total.min(cap as f64);
    }
    sections
        .into_iter()
        .filter_map(|(section, mean)| {
            if only.is_some_and(|name| name != section) {
                return None;
            }
            let (lo, hi) = ranges.get(section)?.target;
            if hi == 0 || lo > hi {
                return None;
            }
            let words = (mean / sum * total).round().max(1.0) as usize;
            let minimum = words.div_ceil(hi);
            let midpoint = (lo as f64 + hi as f64) / 2.0;
            let aim = ((words as f64 / midpoint).round() as usize).max(minimum);
            Some(Budget {
                section,
                words,
                aim,
                minimum,
            })
        })
        .collect()
}

pub(crate) fn guidance(budgets: &[Budget]) -> String {
    if budgets.is_empty() {
        return String::new();
    }
    let mut out = String::from("## Outline capacity (across all subsections per section)\n");
    for b in budgets {
        out += &format!(
            "- {}: aim for {} paragraphs (~{} words in final prose, capacity floor {} paragraphs).\n",
            b.section, b.aim, b.words, b.minimum
        );
    }
    out += "Keep each outline entry brief. Use separate named subsections for distinct Methods or Results questions. \
Plan one purpose per paragraph. For a design decision, explain its rationale and implications. \
For a key comparison, identify the question, evidence, interpretation and limits. Link Discussion to those findings. \
Do not duplicate evidence, invent data or pad to meet a target. Distinguish pending analyses from observations.\n";
    out
}

/// Called only when the request opts in. Reject before replacing any outline.
pub(crate) fn validate(budgets: &[Budget], outline: &[OutlineSection]) -> Result<(), String> {
    let mut issues = Vec::new();
    for b in budgets {
        let count = outline.iter().filter(|s| s.section == b.section).map(|s| s.paras.len()).sum::<usize>();
        if count < b.minimum {
            issues.push(format!(
                "{} 目前 {} 段，約 {} 字至少需 {} 段，建議 {} 段",
                b.section, count, b.words, b.minimum, b.aim
            ));
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "骨架容量不足，未覆寫原骨架。{}。請依現有證據拆分研究問題與論證，或調整篇幅設定。",
            issues.join("。")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::draft::session::OutlinePara;
    use pc_core::venueprofile::{SectionProfile, Stat};

    fn profile() -> Profile {
        let sections = SECTIONS
            .iter()
            .map(|name| SectionProfile {
                role: canonical_role(name).into(),
                words: Stat::of(&[300.0]),
                ..Default::default()
            })
            .collect();
        Profile {
            sections,
            body_words: Stat::of(&[2000.0]),
            ..Default::default()
        }
    }

    fn ranges() -> BTreeMap<String, ParagraphRange> {
        SECTIONS
            .into_iter()
            .map(|name| {
                (
                    name.to_string(),
                    ParagraphRange {
                        target: (60, 100),
                        bounds: (40, 150),
                        sentences: None,
                    },
                )
            })
            .collect()
    }

    fn block(section: &str, n: usize) -> OutlineSection {
        OutlineSection {
            section: section.into(),
            paras: vec![OutlinePara::default(); n],
            ..Default::default()
        }
    }

    #[test]
    fn independent_means_normalize_before_section_filter() {
        let plan = budgets(Some(&profile()), None, &ranges(), Some("Methods"));
        assert_eq!(
            plan,
            [Budget {
                section: "Methods",
                words: 400,
                minimum: 4,
                aim: 5
            }]
        );
        assert!(guidance(&plan).contains("Methods: aim for 5 paragraphs"));
        let full = budgets(Some(&profile()), None, &ranges(), None);
        assert_eq!(full[1], plan[0]);
    }

    #[test]
    fn submission_cap_can_only_reduce_the_budget() {
        let p = profile();
        let r = ranges();
        assert_eq!(budgets(Some(&p), Some(1000), &r, None)[0].words, 200);
        assert_eq!(budgets(Some(&p), Some(5000), &r, None)[0].words, 400);
    }

    #[test]
    fn absent_data_is_neutral_and_partial_profiles_do_not_expand() {
        let mut p = profile();
        p.sections.truncate(1);
        let mut r = ranges();
        assert_eq!(budgets(Some(&p), None, &r, None)[0].words, 300);
        assert!(guidance(&budgets(None, None, &r, None)).is_empty());
        assert!(budgets(Some(&p), None, &r, Some("Methods")).is_empty());
        r.get_mut("Introduction").unwrap().target = (0, 0);
        assert!(budgets(Some(&p), None, &r, None).is_empty());
    }

    #[test]
    fn subsections_share_capacity_but_sections_cannot_subsidize_one_another() {
        let plan = budgets(Some(&profile()), None, &ranges(), Some("Results"));
        let mut outline = vec![block("Methods", 15), block("Results", 2)];
        let error = validate(&plan, &outline).unwrap_err();
        assert!(error.contains("Results") && error.contains("至少需 4 段"));
        outline.push(block("Results", 2));
        assert!(validate(&plan, &outline).is_ok());
        let all = budgets(Some(&profile()), None, &ranges(), None);
        assert!(validate(&all, &outline).unwrap_err().contains("Discussion"));
    }
}
