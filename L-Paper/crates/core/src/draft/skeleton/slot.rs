//! Formulaic skeleton slot blueprint (`固定項 × 變動項`).
//!
//! Computes deterministic per-section paragraph slots **before** the single-shot skeleton planner
//! call, combining:
//! - **Fixed rhetorical moves (`固定項`)**: the author's invariant narrative arc per section
//!   (e.g. Introduction: opening/pain -> prior solutions -> gap/turn -> study design -> contribution;
//!   Results: primary quantitative -> robustness/subgroups -> calibration/operating points ->
//!   benchmarks/ablations -> qualitative visual cases LAST).
//! - **Variable format parameters (`變動項`)**: target journal section word means/caps, citation
//!   density, author paragraph word targets, available reference count, and kept floats.
//!
//! Citation placeholder rule:
//! - When `available_cites >= total_target_cites`: ZERO `[Ref. 999]` placeholders are requested.
//! - When `available_cites < total_target_cites`: preserve full journal section format and allow
//!   plain-text `[Ref. 999]` (NEVER `\cite{999}`, NEVER fabricated studies or numbers) ONLY on the
//!   uncovered shortfall slots.

use serde::{Deserialize, Serialize};

/// Per-section journal + author sizing inputs computed upfront from `Venue` and `checks.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SectionSpec {
    pub role: String,
    pub label: String,
    pub venue_words_mean: f64,
    pub venue_words_max: f64,
    pub para_target: (usize, usize),
    pub target_paras: (usize, usize),
    /// Citations per 100 words from the venue profile (0.0 if unavailable).
    #[serde(default)]
    pub citation_density: f64,
    /// Optional venue move proportions `(category, share_mean)` (e.g. `("value", 0.32)`).
    #[serde(default)]
    pub move_shares: Vec<(String, f64)>,
}

/// Lightweight float descriptor from kept inventory items.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloatBrief {
    pub label: String,
    /// `"flow"`, `"table"`, `"figure"`
    pub kind: String,
    /// `"main_value"`, `"qualitative"`, `"comparison"`, `"workflow"`, etc.
    #[serde(default)]
    pub motive: String,
    /// `"plot"`, `"image"`, `"flow"`, `"table"`, etc.
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub pending: bool,
}

impl FloatBrief {
    /// True for qualitative non-plot case figures (e.g. Grad-CAM / example galleries) that must
    /// follow quantitative Results and never be placed in Methods.
    pub fn is_qualitative_case(&self) -> bool {
        if self.tool.eq_ignore_ascii_case("plot") || self.kind == "table" || self.kind == "flow" {
            return false;
        }
        if self.motive.eq_ignore_ascii_case("qualitative") {
            return true;
        }
        let low = self.label.to_ascii_lowercase();
        ["gradcam", "grad-cam", "saliency", "qualitative", "case-example", "case_example"]
            .iter()
            .any(|k| low.contains(k))
    }

    pub fn is_workflow(&self) -> bool {
        if self.kind == "flow" || self.motive.eq_ignore_ascii_case("workflow") {
            return true;
        }
        let low = self.label.to_ascii_lowercase();
        ["workflow", "pipeline", "framework", "overview", "arch", "diagram"]
            .iter()
            .any(|k| low.contains(k))
    }

    pub fn is_primary_quant(&self) -> bool {
        self.motive.eq_ignore_ascii_case("main_value")
    }
}

#[derive(Debug, Clone, Default)]
pub struct BlueprintInput {
    pub sections: Vec<SectionSpec>,
    pub available_cites: usize,
    pub floats: Vec<FloatBrief>,
}

/// One pre-allocated paragraph slot in the formulaic blueprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParaSlot {
    /// Stable slot code (`I1`, `M1`, `R1`, `D1`, `C1`, …).
    pub code: String,
    /// Paragraph `kind` from the author's fixed rhetorical moves.
    pub kind: String,
    /// Concise focus note for this slot.
    pub focus: String,
    /// Target word range `(lo, hi)` for this paragraph.
    pub words: (usize, usize),
    /// Point count range `(min_pts, max_pts)` matched to `words`.
    pub points: (usize, usize),
    /// Suggested citation count for this slot (0 when section has no citation density or none needed).
    pub cite_quota: usize,
    /// True ONLY when `available_cites < total_target_cites` and this slot covers part of the shortfall.
    pub allow_ref_999: bool,
    /// Floats pre-assigned to this slot (e.g. `fig:workflow` in `M1`, `fig:gradcam` in last `R*`).
    pub floats: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionBlueprint {
    pub role: String,
    pub label: String,
    pub target_paras: usize,
    pub target_cites: usize,
    pub slots: Vec<ParaSlot>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blueprint {
    pub sections: Vec<SectionBlueprint>,
    pub available_cites: usize,
    pub total_target_cites: usize,
    pub cite_shortfall: usize,
}

fn points_for_words(words: (usize, usize)) -> (usize, usize) {
    let mid = (words.0 + words.1) / 2;
    if mid < 95 {
        (2, 3)
    } else if mid <= 145 {
        (2, 4)
    } else {
        (3, 5)
    }
}

fn prefix_of(role: &str) -> &'static str {
    match role {
        "introduction" => "I",
        "related" => "RW",
        "methods" => "M",
        "results" => "R",
        "discussion" => "D",
        "conclusion" => "C",
        _ => "S",
    }
}

/// Hamilton (largest-remainder) allocation of `total` slots across fixed moves, preserving move
/// order and respecting per-move `(min_slots, max_slots)` bounds.
fn allocate_slots(total: usize, weights: &[f64], bounds: &[(usize, usize)]) -> Vec<usize> {
    let k = weights.len();
    if k == 0 || total == 0 {
        return vec![0; k];
    }
    let mut counts: Vec<usize> = bounds.iter().map(|&(mn, _)| mn).collect();
    let mut sum: usize = counts.iter().sum();

    // If minimum sum exceeds total (very short section), shrink from middle moves first, keeping
    // the first and last anchors intact whenever total >= 2.
    while sum > total {
        let pick = (0..k)
            .filter(|&i| counts[i] > 0)
            .min_by_key(|&i| {
                let edge_priority = if i == 0 || i + 1 == k { 1 } else { 0 };
                (edge_priority, (weights[i] * 1000.0) as i64)
            });
        let Some(idx) = pick else { break };
        counts[idx] -= 1;
        sum -= 1;
    }

    if sum < total {
        let rem = total - sum;
        let wsum: f64 = weights.iter().copied().filter(|w| *w > 0.0).sum();
        let norm_w: Vec<f64> = if wsum > 0.0 {
            weights.iter().map(|w| w.max(0.0) / wsum).collect()
        } else {
            vec![1.0 / k as f64; k]
        };
        let mut exact: Vec<f64> = norm_w.iter().map(|&w| w * rem as f64).collect();
        // Give integer parts within max bounds.
        let mut left = rem;
        for i in 0..k {
            let cap = bounds[i].1.saturating_sub(counts[i]);
            let add = (exact[i].floor() as usize).min(cap).min(left);
            counts[i] += add;
            exact[i] -= add as f64;
            left -= add;
        }
        // Distribute remaining slots by largest fractional remainder within max bounds.
        while left > 0 {
            let best = (0..k)
                .filter(|&i| counts[i] < bounds[i].1)
                .max_by(|&a, &b| {
                    exact[a]
                        .partial_cmp(&exact[b])
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| weights[a].partial_cmp(&weights[b]).unwrap_or(std::cmp::Ordering::Equal))
                });
            let Some(idx) = best else { break };
            counts[idx] += 1;
            exact[idx] = -1.0;
            left -= 1;
        }
        // If all bounded caps filled and slots still remain, add to highest-weight move.
        while left > 0 {
            let idx = (0..k)
                .max_by(|&a, &b| weights[a].partial_cmp(&weights[b]).unwrap_or(std::cmp::Ordering::Equal))
                .unwrap_or(0);
            counts[idx] += 1;
            left -= 1;
        }
    }
    counts
}

fn share_for(spec: &SectionSpec, cat: &str, fallback: f64) -> f64 {
    spec.move_shares
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(cat))
        .map(|(_, s)| *s)
        .filter(|s| *s > 0.01)
        .unwrap_or(fallback)
}

fn pick_target_n(spec: &SectionSpec) -> usize {
    let lo = spec.target_paras.0.max(1);
    let hi = spec.target_paras.1.max(lo);
    let mid_words = ((spec.para_target.0 + spec.para_target.1) as f64 / 2.0).max(1.0);
    if spec.venue_words_mean > 0.0 {
        let ideal = (spec.venue_words_mean / mid_words).round() as usize;
        ideal.clamp(lo, hi)
    } else {
        lo
    }
}

/// Build the deterministic formulaic blueprint from section budgets, available references, and
/// kept floats.
pub fn build_blueprint(input: &BlueprintInput) -> Blueprint {
    let workflows: Vec<String> = input
        .floats
        .iter()
        .filter(|f| f.is_workflow())
        .map(|f| f.label.clone())
        .collect();
    let qual_cases: Vec<String> = input
        .floats
        .iter()
        .filter(|f| f.is_qualitative_case())
        .map(|f| f.label.clone())
        .collect();
    let primary_quants: Vec<String> = input
        .floats
        .iter()
        .filter(|f| !f.is_workflow() && !f.is_qualitative_case() && f.is_primary_quant())
        .map(|f| f.label.clone())
        .collect();
    let secondary_quants: Vec<String> = input
        .floats
        .iter()
        .filter(|f| !f.is_workflow() && !f.is_qualitative_case() && !f.is_primary_quant())
        .map(|f| f.label.clone())
        .collect();

    let mut sections = Vec::new();
    let mut total_target_cites = 0usize;

    for spec in &input.sections {
        let mut n = pick_target_n(spec);
        // Ensure Results has at least 1 quantitative slot ahead of a trailing qualitative slot.
        if spec.role == "results" && !qual_cases.is_empty() {
            n = n.max(2);
        }
        let pts = points_for_words(spec.para_target);
        let prefix = prefix_of(&spec.role);

        let target_cites = if spec.citation_density > 0.0 && spec.venue_words_mean > 0.0
            && matches!(spec.role.as_str(), "introduction" | "related" | "methods" | "discussion")
        {
            ((spec.venue_words_mean / 100.0) * spec.citation_density).round() as usize
        } else {
            0
        };
        total_target_cites += target_cites;

        let mut slots = Vec::new();
        match spec.role.as_str() {
            "introduction" => {
                let moves: &[(&str, &str, f64, (usize, usize))] = &[
                    ("Intro background", "clinical setting & pain point", share_for(spec, "value", 0.25), (1, 6)),
                    ("Intro origin", "existing solutions & rationale", share_for(spec, "prior", 0.28), (1, 8)),
                    ("Intro turn", "untested gap & risk", share_for(spec, "motivation", 0.18), (1, 5)),
                    ("Intro design", "planned comparison echoing the gap", 0.14, (0, 4)),
                    ("Intro aim", "contribution closing (no result numbers)", share_for(spec, "contribution", 0.15), (1, 2)),
                ];
                let weights: Vec<f64> = moves.iter().map(|m| m.2).collect();
                let bounds: Vec<(usize, usize)> = moves.iter().map(|m| m.3).collect();
                let alloc = allocate_slots(n, &weights, &bounds);
                let mut idx = 1usize;
                for (mi, &cnt) in alloc.iter().enumerate() {
                    for sub in 0..cnt {
                        let focus = if cnt > 1 {
                            format!("{} (facet {}/{})", moves[mi].1, sub + 1, cnt)
                        } else {
                            moves[mi].1.to_string()
                        };
                        slots.push(ParaSlot {
                            code: format!("{prefix}{idx}"),
                            kind: moves[mi].0.to_string(),
                            focus,
                            words: spec.para_target,
                            points: pts,
                            cite_quota: 0,
                            allow_ref_999: false,
                            floats: vec![],
                        });
                        idx += 1;
                    }
                }
            }
            "related" => {
                for i in 0..n {
                    let focus = if i + 1 == n && n > 1 {
                        "shared gap left open by prior work".to_string()
                    } else {
                        format!("prior-work comparison theme {}/{}", i + 1, n)
                    };
                    slots.push(ParaSlot {
                        code: format!("{prefix}{}", i + 1),
                        kind: "Related work".into(),
                        focus,
                        words: spec.para_target,
                        points: pts,
                        cite_quota: 0,
                        allow_ref_999: false,
                        floats: vec![],
                    });
                }
            }
            "methods" => {
                let moves: &[(&str, &str, f64, (usize, usize))] = &[
                    ("Methods routine", "study overview (workflow figure) & datasets", 0.25, (1, 4)),
                    ("Methods routine", "reference standard & endpoints", 0.20, (0, 3)),
                    ("Methods decision", "models, training & design choices", 0.30, (1, 6)),
                    ("Methods evaluation", "evaluation, statistics & qualitative sampling only (NO case figure here)", 0.25, (1, 4)),
                ];
                let weights: Vec<f64> = moves.iter().map(|m| m.2).collect();
                let bounds: Vec<(usize, usize)> = moves.iter().map(|m| m.3).collect();
                let alloc = allocate_slots(n, &weights, &bounds);
                let mut idx = 1usize;
                for (mi, &cnt) in alloc.iter().enumerate() {
                    for sub in 0..cnt {
                        let focus = if cnt > 1 {
                            format!("{} (part {}/{})", moves[mi].1, sub + 1, cnt)
                        } else {
                            moves[mi].1.to_string()
                        };
                        let floats = if idx == 1 { workflows.clone() } else { vec![] };
                        slots.push(ParaSlot {
                            code: format!("{prefix}{idx}"),
                            kind: moves[mi].0.to_string(),
                            focus,
                            words: spec.para_target,
                            points: pts,
                            cite_quota: 0,
                            allow_ref_999: false,
                            floats,
                        });
                        idx += 1;
                    }
                }
            }
            "results" => {
                let has_qual = !qual_cases.is_empty();
                let quant_n = if has_qual { n.saturating_sub(1).max(1) } else { n };
                let moves: &[(&str, &str, f64, (usize, usize))] = &[
                    ("Results main", "cohort & primary quantitative comparison", 0.32, (1, 4)),
                    ("Results secondary", "robustness & subgroup quantitative checks", 0.22, (0, 4)),
                    ("Results secondary", "calibration & operating points", 0.23, (0, 4)),
                    ("Results secondary", "extended benchmarks, ablations & cross-domain checks", 0.23, (0, 5)),
                ];
                let weights: Vec<f64> = moves.iter().map(|m| m.2).collect();
                let bounds: Vec<(usize, usize)> = moves.iter().map(|m| m.3).collect();
                let alloc = allocate_slots(quant_n, &weights, &bounds);
                let mut idx = 1usize;
                for (mi, &cnt) in alloc.iter().enumerate() {
                    for sub in 0..cnt {
                        let focus = if cnt > 1 {
                            format!("{} (part {}/{})", moves[mi].1, sub + 1, cnt)
                        } else {
                            moves[mi].1.to_string()
                        };
                        let floats = if idx == 1 && !primary_quants.is_empty() {
                            primary_quants.clone()
                        } else {
                            vec![]
                        };
                        slots.push(ParaSlot {
                            code: format!("{prefix}{idx}"),
                            kind: moves[mi].0.to_string(),
                            focus,
                            words: spec.para_target,
                            points: pts,
                            cite_quota: 0,
                            allow_ref_999: false,
                            floats,
                        });
                        idx += 1;
                    }
                }
                // Distribute secondary quantitative floats evenly across quantitative slots after R1.
                if !secondary_quants.is_empty() && !slots.is_empty() {
                    let start_slot = if slots.len() > 1 { 1 } else { 0 };
                    let quant_span = slots.len() - start_slot;
                    for (fi, label) in secondary_quants.iter().enumerate() {
                        let slot_i = start_slot + (fi * quant_span / secondary_quants.len()).min(quant_span - 1);
                        slots[slot_i].floats.push(label.clone());
                    }
                }
                // Qualitative case illustrations ALWAYS go strictly LAST in Results!
                if has_qual {
                    slots.push(ParaSlot {
                        code: format!("{prefix}{idx}"),
                        kind: "Results secondary".into(),
                        focus: "qualitative visual cases (MUST follow all quantitative results)".into(),
                        words: spec.para_target,
                        points: (2, 3),
                        cite_quota: 0,
                        allow_ref_999: false,
                        floats: qual_cases.clone(),
                    });
                }
            }
            "discussion" => {
                let moves: &[(&str, &str, f64, (usize, usize))] = &[
                    ("Discussion main", "interpretation of primary findings", 0.30, (1, 4)),
                    ("Discussion comparison", "comparison with published work", 0.25, (0, 4)),
                    ("Discussion main", "clinical implications & secondary mechanisms", 0.25, (0, 4)),
                    ("Discussion limitation", "methodological limitations & bounds", 0.20, (1, 3)),
                ];
                let weights: Vec<f64> = moves.iter().map(|m| m.2).collect();
                let bounds: Vec<(usize, usize)> = moves.iter().map(|m| m.3).collect();
                let alloc = allocate_slots(n, &weights, &bounds);
                let mut idx = 1usize;
                for (mi, &cnt) in alloc.iter().enumerate() {
                    for sub in 0..cnt {
                        let focus = if cnt > 1 {
                            format!("{} (part {}/{})", moves[mi].1, sub + 1, cnt)
                        } else {
                            moves[mi].1.to_string()
                        };
                        slots.push(ParaSlot {
                            code: format!("{prefix}{idx}"),
                            kind: moves[mi].0.to_string(),
                            focus,
                            words: spec.para_target,
                            points: pts,
                            cite_quota: 0,
                            allow_ref_999: false,
                            floats: vec![],
                        });
                        idx += 1;
                    }
                }
            }
            "conclusion" => {
                for i in 0..n {
                    let focus = if n == 1 {
                        "deciding numbers, take-home, one limitation, one next step".to_string()
                    } else if i == 0 {
                        "deciding numbers & take-home message".to_string()
                    } else {
                        "limitation & concrete next step".to_string()
                    };
                    slots.push(ParaSlot {
                        code: format!("{prefix}{}", i + 1),
                        kind: "Conclusion".into(),
                        focus,
                        words: spec.para_target,
                        points: (2, 4),
                        cite_quota: 0,
                        allow_ref_999: false,
                        floats: vec![],
                    });
                }
            }
            _ => {
                for i in 0..n {
                    slots.push(ParaSlot {
                        code: format!("{prefix}{}", i + 1),
                        kind: String::new(),
                        focus: format!("{} paragraph {}/{}", spec.label, i + 1, n),
                        words: spec.para_target,
                        points: pts,
                        cite_quota: 0,
                        allow_ref_999: false,
                        floats: vec![],
                    });
                }
            }
        }

        // Distribute this section's `target_cites` across citation-eligible slots.
        if target_cites > 0 && !slots.is_empty() {
            let eligible: Vec<usize> = slots
                .iter()
                .enumerate()
                .filter(|(_, sl)| sl.kind != "Intro aim")
                .map(|(i, _)| i)
                .collect();
            let pool = if eligible.is_empty() {
                (0..slots.len()).collect::<Vec<_>>()
            } else {
                eligible
            };
            let base = target_cites / pool.len();
            let rem = target_cites % pool.len();
            for (k, &si) in pool.iter().enumerate() {
                slots[si].cite_quota = base + usize::from(k < rem);
            }
        }

        sections.push(SectionBlueprint {
            role: spec.role.clone(),
            label: spec.label.clone(),
            target_paras: slots.len(),
            target_cites,
            slots,
        });
    }

    // Conditional `[Ref. 999]` marking: ZERO placeholders when `available_cites >= total_target_cites`!
    let cite_shortfall = total_target_cites.saturating_sub(input.available_cites);
    if cite_shortfall > 0 {
        let mut remaining = cite_shortfall;
        // Mark shortfall slots from the back of citation-heavy sections (Intro origin/turn, Related, Discussion comparison)
        // so early slots always consume real references first.
        for sec in sections.iter_mut().rev() {
            if !matches!(sec.role.as_str(), "introduction" | "related" | "discussion") {
                continue;
            }
            for sl in sec.slots.iter_mut().rev() {
                if remaining == 0 {
                    break;
                }
                if sl.cite_quota > 0 {
                    sl.allow_ref_999 = true;
                    remaining = remaining.saturating_sub(sl.cite_quota);
                }
            }
        }
    }

    Blueprint {
        sections,
        available_cites: input.available_cites,
        total_target_cites,
        cite_shortfall,
    }
}

impl Blueprint {
    /// Render a compact, formulaic slot table for the skeleton planner prompt.
    pub fn prompt_block(&self) -> String {
        if self.sections.is_empty() {
            return String::new();
        }
        let mut s = String::from("\n## Pre-computed Section Slot Blueprint (fill every slot in order; do not drop slots)\n");
        s.push_str("Each slot fixes the section's rhetorical move, target word/point budget, and float position. Fill 1–2 concise lines per slot (`say` + `points`); keep section paragraph counts aligned to this table.\n");
        if self.total_target_cites > 0 {
            if self.cite_shortfall == 0 {
                s.push_str(&format!(
                    "Citation status: {} available references cover the journal target ({}). Use ONLY real library keys; do NOT insert [Ref. 999].\n",
                    self.available_cites, self.total_target_cites
                ));
            } else {
                s.push_str(&format!(
                    "Citation status: {} available references vs journal target {} (shortfall ~{}). Keep ALL slots to match journal format; assign real citations first, and ONLY on slots tagged `[Ref. 999 allowed]` use plain-text `[Ref. 999]` (NEVER \\cite{{999}}, NEVER invent studies or numbers).\n",
                    self.available_cites, self.total_target_cites, self.cite_shortfall
                ));
            }
        }
        for sec in &self.sections {
            s.push_str(&format!("\n### {} ({}, {} slots)\n", sec.label, sec.role, sec.target_paras));
            for sl in &sec.slots {
                let mut tags = Vec::new();
                if !sl.kind.is_empty() {
                    tags.push(sl.kind.clone());
                }
                tags.push(format!("{}-{}w", sl.words.0, sl.words.1));
                tags.push(format!("{}-{} pts", sl.points.0, sl.points.1));
                if sl.cite_quota > 0 {
                    tags.push(format!("~{} cites", sl.cite_quota));
                }
                if sl.allow_ref_999 {
                    tags.push("[Ref. 999 allowed]".into());
                }
                if !sl.floats.is_empty() {
                    tags.push(format!("floats: {}", sl.floats.join(", ")));
                }
                s.push_str(&format!("- {} [{}]: {}\n", sl.code, tags.join(" | "), sl.focus));
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intro_spec(words_mean: f64, min_p: usize, max_p: usize, density: f64) -> SectionSpec {
        SectionSpec {
            role: "introduction".into(),
            label: "Introduction".into(),
            venue_words_mean: words_mean,
            venue_words_max: words_mean * 1.4,
            para_target: (110, 150),
            target_paras: (min_p, max_p),
            citation_density: density,
            move_shares: vec![
                ("value".into(), 0.319),
                ("prior".into(), 0.276),
                ("motivation".into(), 0.168),
                ("contribution".into(), 0.237),
            ],
        }
    }

    #[test]
    fn short_vs_long_intro_keeps_fixed_move_order_while_scaling_slot_count() {
        let short = build_blueprint(&BlueprintInput {
            sections: vec![intro_spec(650.0, 4, 6, 2.1)],
            available_cites: 30,
            floats: vec![],
        });
        let long = build_blueprint(&BlueprintInput {
            sections: vec![intro_spec(2000.0, 13, 18, 2.1)],
            available_cites: 60,
            floats: vec![],
        });

        let s_slots = &short.sections[0].slots;
        let l_slots = &long.sections[0].slots;
        assert_eq!(s_slots.len(), 5, "650w / 130w = 5 slots");
        assert!(l_slots.len() >= 13 && l_slots.len() <= 18, "2000w scales cleanly: {}", l_slots.len());

        // Fixed rhetorical arc preserved in BOTH short and long journals:
        assert_eq!(s_slots.first().unwrap().kind, "Intro background");
        assert_eq!(s_slots.last().unwrap().kind, "Intro aim");
        assert_eq!(l_slots.first().unwrap().kind, "Intro background");
        assert_eq!(l_slots.last().unwrap().kind, "Intro aim");

        // Moves never appear out of order!
        let rank = |k: &str| match k {
            "Intro background" => 0,
            "Intro origin" => 1,
            "Intro turn" => 2,
            "Intro design" => 3,
            "Intro aim" => 4,
            _ => 9,
        };
        for w in l_slots.windows(2) {
            assert!(rank(&w[0].kind) <= rank(&w[1].kind), "order broken: {} -> {}", w[0].kind, w[1].kind);
        }
    }

    #[test]
    fn sufficient_references_emit_zero_ref_999_while_shortfall_reserves_plain_ref_999() {
        let enough = build_blueprint(&BlueprintInput {
            sections: vec![intro_spec(650.0, 4, 6, 2.1)], // target ~14 cites
            available_cites: 20,
            floats: vec![],
        });
        assert_eq!(enough.cite_shortfall, 0);
        assert!(enough.sections[0].slots.iter().all(|s| !s.allow_ref_999));
        let txt_ok = enough.prompt_block();
        assert!(txt_ok.contains("do NOT insert [Ref. 999]"), "{txt_ok}");

        let short = build_blueprint(&BlueprintInput {
            sections: vec![intro_spec(2000.0, 13, 18, 2.0)], // target ~40 cites
            available_cites: 8,
            floats: vec![],
        });
        assert!(short.cite_shortfall > 0);
        assert!(short.sections[0].slots.iter().any(|s| s.allow_ref_999));
        // Aim closing slot never gets citation placeholders; early slots keep real refs first.
        assert!(!short.sections[0].slots.last().unwrap().allow_ref_999);
        let txt_short = short.prompt_block();
        assert!(txt_short.contains("[Ref. 999 allowed]"));
        assert!(txt_short.contains("NEVER \\cite{999}"), "{txt_short}");
    }

    #[test]
    fn results_places_primary_quant_first_and_qualitative_cases_strictly_last() {
        let bp = build_blueprint(&BlueprintInput {
            sections: vec![
                SectionSpec {
                    role: "methods".into(),
                    label: "Materials and Methods".into(),
                    venue_words_mean: 800.0,
                    venue_words_max: 1100.0,
                    para_target: (110, 150),
                    target_paras: (5, 7),
                    citation_density: 0.5,
                    move_shares: vec![],
                },
                SectionSpec {
                    role: "results".into(),
                    label: "Results".into(),
                    venue_words_mean: 900.0,
                    venue_words_max: 1200.0,
                    para_target: (110, 150),
                    target_paras: (6, 8),
                    citation_density: 0.0,
                    move_shares: vec![],
                },
            ],
            available_cites: 25,
            floats: vec![
                FloatBrief { label: "fig:workflow".into(), kind: "flow".into(), motive: "workflow".into(), tool: "flow".into(), pending: false },
                FloatBrief { label: "tab:main".into(), kind: "table".into(), motive: "main_value".into(), tool: "table".into(), pending: false },
                FloatBrief { label: "fig:subgroups".into(), kind: "figure".into(), motive: "comparison".into(), tool: "plot".into(), pending: false },
                FloatBrief { label: "fig:gradcam".into(), kind: "figure".into(), motive: "qualitative".into(), tool: "image".into(), pending: true },
            ],
        });

        let methods = &bp.sections[0].slots;
        let results = &bp.sections[1].slots;
        // Workflow figure anchored to Methods slot 1; NO qualitative figure in Methods!
        assert!(methods[0].floats.contains(&"fig:workflow".to_string()));
        assert!(methods.iter().all(|s| !s.floats.contains(&"fig:gradcam".to_string())));

        // Primary quant at Results slot 1; qualitative figure strictly at LAST Results slot!
        assert!(results[0].floats.contains(&"tab:main".to_string()));
        assert!(results.last().unwrap().floats.contains(&"fig:gradcam".to_string()));
        assert!(results[..results.len() - 1].iter().all(|s| !s.floats.contains(&"fig:gradcam".to_string())));
    }
}
