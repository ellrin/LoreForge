//! LEAM Five-Axis Learning Efficacy Assessment Model (`M07`).
//! - MSI: FSRS-5 DSR sidecar (Stability S > 0, Difficulty D in [1, 10], Retrievability R in [0, 1])
//! - CGC: Closed-book concept map scoring (McClure precision + Novak weighted coverage + cross-links)
//! - FGMS: Closed-book Feynman defense 4-dim rubric (integer 0..=20)
//! - TRI: 4-parameter BKT + dual-track Skill Elo (near vs far transfer)
//! - AFPE: Bare-hand pass rate (zero Cyberware) + Pareto efficiency percentile
//! - Conjunctive Mastery Gate (AND logic across all 5 axes — prevents Duolingo-style XP farming)

use crate::schema::{FsrsCardState, LeamDimension, LeamMetrics};

/// FSRS-5 power forgetting curve: `R(t, S) = (1 + (19/81) * (t / S))^-0.5`.
/// Guaranteed strictly in `(0.0, 1.0]` for all `elapsed_days >= 0` and `stability > 0`.
pub fn fsrs_retrievability(elapsed_days: f64, stability: f64) -> f64 {
    let t = if elapsed_days.is_finite() { elapsed_days.max(0.0) } else { 0.0 };
    let s = if stability.is_finite() && stability > 1e-6 { stability } else { 1e-6 };
    let r = (1.0 + (19.0 / 81.0) * (t / s)).powf(-0.5);
    r.clamp(0.0, 1.0)
}

/// Updates FSRS sidecar state for rating `1=Again, 2=Hard, 3=Good, 4=Easy`.
/// Enforces hard invariants: `D in [1.0, 10.0]`, `S > 0.0`, finite numbers only.
pub fn review_fsrs(card: Option<&FsrsCardState>, rating: u8, elapsed_days: f64, now_iso: &str) -> FsrsCardState {
    let r_clamped = rating.clamp(1, 4);
    let t = if elapsed_days.is_finite() { elapsed_days.max(0.0) } else { 0.0 };

    match card {
        None => {
            let (d, s) = match r_clamped {
                1 => (7.2, 0.5),
                2 => (6.0, 1.5),
                3 => (5.0, 3.2),
                _ => (3.8, 6.5),
            };
            FsrsCardState {
                d,
                s,
                last_review: now_iso.to_string(),
                reps: 1,
                lapses: u32::from(r_clamped == 1),
            }
        }
        Some(prev) => {
            let prev_d = if prev.d.is_finite() { prev.d.clamp(1.0, 10.0) } else { 5.0 };
            let prev_s = if prev.s.is_finite() && prev.s > 0.1 { prev.s } else { 0.5 };
            let ret = fsrs_retrievability(t, prev_s);

            // Mean-reverting difficulty update
            let delta_d = match r_clamped {
                1 => 1.1,
                2 => 0.4,
                3 => -0.15,
                _ => -0.65,
            };
            let next_d = (prev_d + delta_d + 0.05 * (5.0 - prev_d)).clamp(1.0, 10.0);

            let next_s = if r_clamped == 1 {
                // Lapse shrinks stability cleanly without ever reaching 0
                (prev_s * 0.35).clamp(0.25, 3650.0)
            } else {
                let hard_penalty = if r_clamped == 2 { 0.75 } else { 1.0 };
                let easy_bonus = if r_clamped == 4 { 1.35 } else { 1.0 };
                let gain = 1.0 + (11.0 - next_d) * 0.18 * (1.0 - ret + 0.15) * hard_penalty * easy_bonus;
                (prev_s * gain.max(1.05)).clamp(0.25, 3650.0)
            };

            FsrsCardState {
                d: next_d,
                s: next_s,
                last_review: now_iso.to_string(),
                reps: prev.reps.saturating_add(1),
                lapses: prev.lapses.saturating_add(u32::from(r_clamped == 1)),
            }
        }
    }
}

/// Anti-farming XP curve: reviewing an already-solid card (`R > 0.95`) yields 0 XP.
pub fn effective_review_xp(base_xp: u64, retrievability: f64) -> u64 {
    if !retrievability.is_finite() || retrievability > 0.95 {
        return 0;
    }
    let scale = ((0.95 - retrievability.clamp(0.0, 0.95)) / 0.25).clamp(0.2, 1.0);
    ((base_xp as f64) * scale).round() as u64
}

/// Closed-book concept map scoring (McClure precision + Novak weighted coverage).
pub fn score_concept_map(
    valid_propositions: u32,
    total_drawn_edges: u32,
    valid_hierarchies: u32,
    valid_cross_links: u32,
    expert_weighted_baseline: u32,
) -> (f64, f64, u32) {
    let precision = if total_drawn_edges == 0 {
        0.0
    } else {
        (f64::from(valid_propositions.min(total_drawn_edges)) / f64::from(total_drawn_edges)).clamp(0.0, 1.0)
    };
    let weighted = valid_propositions
        .saturating_add(valid_hierarchies.saturating_mul(5))
        .saturating_add(valid_cross_links.saturating_mul(10));
    let coverage = if expert_weighted_baseline == 0 {
        0.0
    } else {
        (f64::from(weighted) / f64::from(expert_weighted_baseline)).clamp(0.0, 1.0)
    };
    (precision, coverage, valid_cross_links)
}

/// 4-parameter Bayesian Knowledge Tracing update (`p_known in [0, 1]`).
pub fn update_bkt(p_known: f64, correct: bool, p_transit: f64, p_slip: f64, p_guess: f64) -> f64 {
    let pk = if p_known.is_finite() { p_known.clamp(0.001, 0.999) } else { 0.3 };
    let pt = p_transit.clamp(0.0, 0.5);
    let ps = p_slip.clamp(0.01, 0.4);
    let pg = p_guess.clamp(0.01, 0.4);

    let posterior = if correct {
        let num = pk * (1.0 - ps);
        let den = num + (1.0 - pk) * pg;
        if den > 0.0 { num / den } else { pk }
    } else {
        let num = pk * ps;
        let den = num + (1.0 - pk) * (1.0 - pg);
        if den > 0.0 { num / den } else { pk }
    };
    (posterior + (1.0 - posterior) * pt).clamp(0.0, 1.0)
}

/// Bounded Skill Elo update (`[400.0, 3000.0]`, bounded K-factor).
pub fn update_skill_elo(player_elo: f64, item_elo: f64, correct: bool, k_factor: f64) -> f64 {
    let p = if player_elo.is_finite() { player_elo.clamp(400.0, 3000.0) } else { 1200.0 };
    let i = if item_elo.is_finite() { item_elo.clamp(400.0, 3000.0) } else { 1200.0 };
    let k = if k_factor.is_finite() { k_factor.clamp(4.0, 48.0) } else { 24.0 };
    let expected = 1.0 / (1.0 + 10f64.powf((i - p) / 400.0));
    let actual = if correct { 1.0 } else { 0.0 };
    (p + k * (actual - expected)).clamp(400.0, 3000.0)
}

pub struct LeamInput {
    pub stabilities_days: Vec<f64>,
    pub retrievabilities: Vec<f64>,
    pub cgc_precision: f64,
    pub cgc_coverage: f64,
    pub cgc_cross_links: u32,
    pub fgms_best_score: u8,
    pub tri_pkn: f64,
    pub tri_elo_near: f64,
    pub tri_elo_far: f64,
    pub afpe_bare_pass_rate: f64,
    pub afpe_pareto_percentile: f64,
}

/// Computes full 5-axis LEAM readout with Conjunctive Mastery Gate (AND across all 5 axes).
pub fn evaluate_leam(input: &LeamInput) -> LeamMetrics {
    let mut log_stabs: Vec<f64> = input
        .stabilities_days
        .iter()
        .filter(|s| s.is_finite() && **s > 0.0)
        .map(|s| (1.0 + *s).log2())
        .collect();
    log_stabs.sort_by(|a, b| a.total_cmp(b));
    let msi_log_median = if log_stabs.is_empty() {
        0.0
    } else {
        log_stabs[log_stabs.len() / 2]
    };

    let valid_r: Vec<f64> = input.retrievabilities.iter().filter(|r| r.is_finite()).map(|r| r.clamp(0.0, 1.0)).collect();
    let msi_mean_r = if valid_r.is_empty() {
        0.0
    } else {
        (valid_r.iter().sum::<f64>() / valid_r.len() as f64).clamp(0.0, 1.0)
    };

    let cgc_p = if input.cgc_precision.is_finite() { input.cgc_precision.clamp(0.0, 1.0) } else { 0.0 };
    let cgc_cov = if input.cgc_coverage.is_finite() { input.cgc_coverage.clamp(0.0, 1.0) } else { 0.0 };
    let fgms = input.fgms_best_score.min(20);
    let tri_p = if input.tri_pkn.is_finite() { input.tri_pkn.clamp(0.0, 1.0) } else { 0.0 };
    let elo_near = if input.tri_elo_near.is_finite() { input.tri_elo_near.clamp(400.0, 3000.0) } else { 1200.0 };
    let elo_far = if input.tri_elo_far.is_finite() { input.tri_elo_far.clamp(400.0, 3000.0) } else { 1200.0 };
    let afpe_pass = if input.afpe_bare_pass_rate.is_finite() { input.afpe_bare_pass_rate.clamp(0.0, 1.0) } else { 0.0 };
    let afpe_pct = if input.afpe_pareto_percentile.is_finite() { input.afpe_pareto_percentile.clamp(0.0, 100.0) } else { 0.0 };

    // Normalized ratios vs mastery threshold (>= 1.0 means passing that axis)
    let msi_ratio = (msi_log_median / (31.0_f64).log2()).min(msi_mean_r / 0.85);
    let cgc_ratio = (cgc_p / 0.85).min(cgc_cov / 0.75).min(f64::from(input.cgc_cross_links) / 3.0);
    let fgms_ratio = f64::from(fgms) / 15.0;
    let tri_ratio = (tri_p / 0.95).min(elo_far / 1450.0);
    let afpe_ratio = (afpe_pass / 0.80).min(afpe_pct / 65.0);

    let axes = [
        (LeamDimension::MSI, msi_ratio),
        (LeamDimension::CGC, cgc_ratio),
        (LeamDimension::FGMS, fgms_ratio),
        (LeamDimension::TRI, tri_ratio),
        (LeamDimension::AFPE, afpe_ratio),
    ];
    let weakest = axes
        .iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|a| a.0)
        .unwrap_or(LeamDimension::MSI);

    let mastery_gate_passed = axes.iter().all(|(_, ratio)| *ratio >= 1.0);

    LeamMetrics {
        msi_log_median_stability: msi_log_median,
        msi_mean_retrievability: msi_mean_r,
        cgc_relational_precision: cgc_p,
        cgc_coverage: cgc_cov,
        cgc_cross_links: input.cgc_cross_links,
        fgms_best_score: fgms,
        tri_pkn: tri_p,
        tri_elo_near: elo_near,
        tri_elo_far: elo_far,
        afpe_bare_pass_rate: afpe_pass,
        afpe_pareto_percentile: afpe_pct,
        mastery_gate_passed,
        weakest_dimension: weakest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anti_farming_and_conjunctive_mastery_gate_hold() {
        // Farming an easy/known card (R > 0.95) yields strictly 0 XP
        assert_eq!(effective_review_xp(100, 0.98), 0);
        assert!(effective_review_xp(100, 0.80) > 0);

        // Perfect on 4 axes, 0 on FGMS -> gate MUST be false and weakest MUST be FGMS
        let m = evaluate_leam(&LeamInput {
            stabilities_days: vec![60.0, 90.0],
            retrievabilities: vec![0.92, 0.95],
            cgc_precision: 0.95,
            cgc_coverage: 0.90,
            cgc_cross_links: 5,
            fgms_best_score: 0,
            tri_pkn: 0.99,
            tri_elo_near: 1800.0,
            tri_elo_far: 1750.0,
            afpe_bare_pass_rate: 0.95,
            afpe_pareto_percentile: 85.0,
        });
        assert!(!m.mastery_gate_passed);
        assert_eq!(m.weakest_dimension, LeamDimension::FGMS);
        assert!(m.validate_invariants().is_ok());
    }

    #[test]
    fn stress_5000_extreme_inputs_never_violate_numerical_invariants() {
        let mut card: Option<FsrsCardState> = None;
        let mut p_known = 0.25;
        let mut elo_near = 1200.0;
        let mut elo_far = 1150.0;

        for i in 0u64..5000 {
            let rating = ((i % 4) + 1) as u8;
            let elapsed = match i % 5 {
                0 => 0.0,
                1 => 0.001,
                2 => (i % 180) as f64,
                3 => 3650.0,
                _ => -10.0, // adversarial negative elapsed time
            };
            let next = review_fsrs(card.as_ref(), rating, elapsed, "2026-12-20T00:00:00Z");
            assert!(next.validate_invariants().is_ok(), "failed at iter {i}: {next:?}");
            let r = fsrs_retrievability(elapsed, next.s);
            assert!(r.is_finite() && (0.0..=1.0).contains(&r));

            let correct = rating >= 3;
            p_known = update_bkt(p_known, correct, 0.15, 0.1, 0.2);
            elo_near = update_skill_elo(elo_near, 1300.0 + ((i % 400) as f64), correct, 24.0);
            elo_far = update_skill_elo(elo_far, 1400.0 + ((i % 500) as f64), correct, 24.0);

            let (prec, cov, xl) = score_concept_map((i % 15) as u32, ((i % 12) + 1) as u32, (i % 4) as u32, (i % 5) as u32, 40);
            let m = evaluate_leam(&LeamInput {
                stabilities_days: vec![next.s],
                retrievabilities: vec![r],
                cgc_precision: prec,
                cgc_coverage: cov,
                cgc_cross_links: xl,
                fgms_best_score: (i % 25) as u8, // adversarial > 20 must clamp
                tri_pkn: p_known,
                tri_elo_near: elo_near,
                tri_elo_far: elo_far,
                afpe_bare_pass_rate: if i % 7 == 0 { f64::NAN } else { 0.82 },
                afpe_pareto_percentile: if i % 11 == 0 { 999.0 } else { 70.0 },
            });
            assert!(m.validate_invariants().is_ok(), "LEAM invariant broken at iter {i}: {m:?}");
            card = Some(next);
        }
    }
}
