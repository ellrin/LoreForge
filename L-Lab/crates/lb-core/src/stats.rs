//! Deterministic statistical & metrics computation engine.
//!
//! Numbers reported for papers are ALWAYS computed by code here — never estimated,
//! rounded carelessly, or hallucinated by an LLM.

use crate::types::{Experiment, RunStatus, StudyBundle};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricSummary {
    pub metric: String,
    pub n: usize,
    pub mean: f64,
    pub sd: Option<f64>,
    pub median: f64,
    pub iqr: f64,
    pub ci95_half: Option<f64>,
    pub min: f64,
    pub max: f64,
    pub formatted_mean_sd: String,
    pub formatted_ci95: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedComparison {
    pub baseline_exp_id: String,
    pub target_exp_id: String,
    pub metric: String,
    pub n_pairs: usize,
    pub delta_mean: f64,
    pub formatted_delta: String,
    pub t_stat: Option<f64>,
    pub p_value_t: Option<f64>,
    pub significant_005: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperimentStats {
    pub exp_id: String,
    pub title: String,
    pub status: RunStatus,
    pub run_count: usize,
    pub done_run_count: usize,
    pub metrics: BTreeMap<String, MetricSummary>,
    pub primary_display: String,
    pub vs_baseline: Option<PairedComparison>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudyStatsReport {
    pub study_id: String,
    pub baseline_exp_id: Option<String>,
    pub experiments: Vec<ExperimentStats>,
}

/// `base` decimals, more when a value is so small that they would hide it (0.0012 is not 0.00):
/// the smallest one keeps two digits, six decimals at most.
pub fn enough_decimals(base: usize, vals: &[f64]) -> usize {
    let small = vals.iter().map(|v| v.abs()).filter(|v| *v > 0.0 && v.is_finite()).fold(f64::INFINITY, f64::min);
    if !small.is_finite() || small >= 10f64.powi(-(base as i32)) { base } else { base.max((1 - small.log10().floor() as i32).clamp(0, 6) as usize) }
}

/// Format a number with fixed decimals preserving trailing zeros (e.g. `14.20`).
pub fn fmt_fixed(v: f64, decimals: usize) -> String {
    let val = if v.abs() < 0.5 * 10f64.powi(-(decimals as i32)) {
        0.0
    } else {
        v
    };
    format!("{val:.decimals$}")
}

/// Format a signed delta with trailing zeros preserved (e.g. `+2.40`, `-0.35`).
pub fn fmt_signed(v: f64, decimals: usize, unit: &str) -> String {
    let val = if v.abs() < 0.5 * 10f64.powi(-(decimals as i32)) {
        0.0
    } else {
        v
    };
    let sign = if val > 0.0 {
        "+"
    } else if val < 0.0 {
        "-"
    } else {
        ""
    };
    let abs = val.abs();
    if unit.is_empty() {
        format!("{sign}{abs:.decimals$}")
    } else if unit == "%" {
        format!("{sign}{abs:.decimals$}%")
    } else {
        format!("{sign}{abs:.decimals$} {unit}")
    }
}

pub fn summarize_values(metric: &str, raw: &[f64], decimals: usize) -> Option<MetricSummary> {
    let mut vals: Vec<f64> = raw.iter().copied().filter(|v| v.is_finite()).collect();
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let n = vals.len();
    let mean = vals.iter().sum::<f64>() / (n as f64);
    let sd = if n >= 2 {
        let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / ((n - 1) as f64);
        Some(var.sqrt())
    } else {
        None
    };
    let decimals = enough_decimals(decimals, &vals);
    let median = percentile_sorted(&vals, 0.5);
    let q1 = percentile_sorted(&vals, 0.25);
    let q3 = percentile_sorted(&vals, 0.75);
    let iqr = q3 - q1;
    let ci95_half = sd.map(|s| student_t_crit_95(n - 1) * s / (n as f64).sqrt());

    let formatted_mean_sd = match sd {
        Some(s) => format!("{} ± {}", fmt_fixed(mean, decimals), fmt_fixed(s, decimals)),
        None => fmt_fixed(mean, decimals),
    };
    let formatted_ci95 = ci95_half.map(|h| {
        format!(
            "[{}, {}]",
            fmt_fixed(mean - h, decimals),
            fmt_fixed(mean + h, decimals)
        )
    });

    Some(MetricSummary {
        metric: metric.to_string(),
        n,
        mean,
        sd,
        median,
        iqr,
        ci95_half,
        min: vals[0],
        max: vals[n - 1],
        formatted_mean_sd,
        formatted_ci95,
    })
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.len() == 1 {
        return sorted[0];
    }
    let idx = p * ((sorted.len() - 1) as f64);
    let lo = idx.floor() as usize;
    let hi = idx.ceil() as usize;
    let frac = idx - (lo as f64);
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

/// Two-tailed 95% Student's t critical value for degrees of freedom `df >= 1`.
fn student_t_crit_95(df: usize) -> f64 {
    const TABLE: [f64; 30] = [
        12.7062, 4.3027, 3.1824, 2.7764, 2.5706, 2.4469, 2.3646, 2.3060, 2.2622, 2.2281,
        2.2010, 2.1788, 2.1604, 2.1448, 2.1314, 2.1199, 2.1098, 2.1009, 2.0930, 2.0860,
        2.0796, 2.0739, 2.0687, 2.0639, 2.0595, 2.0555, 2.0518, 2.0484, 2.0452, 2.0423,
    ];
    if df == 0 {
        1.96
    } else if df <= TABLE.len() {
        TABLE[df - 1]
    } else if df <= 60 {
        2.0003
    } else if df <= 120 {
        1.9799
    } else {
        1.9600
    }
}

/// Exact two-tailed paired Student's t-test (`target - baseline`).
pub fn paired_t_test(baseline: &[f64], target: &[f64]) -> Option<(f64, f64)> {
    let n = baseline.len().min(target.len());
    if n < 2 {
        return None;
    }
    let diffs: Vec<f64> = baseline
        .iter()
        .zip(target.iter())
        .map(|(b, t)| t - b)
        .filter(|d| d.is_finite())
        .collect();
    if diffs.len() < 2 {
        return None;
    }
    let nf = diffs.len() as f64;
    let mean = diffs.iter().sum::<f64>() / nf;
    let var = diffs.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / (nf - 1.0);
    let sd = var.sqrt();
    if sd == 0.0 {
        return if mean == 0.0 {
            Some((0.0, 1.0))
        } else {
            Some((if mean > 0.0 { f64::INFINITY } else { f64::NEG_INFINITY }, 0.0))
        };
    }
    let t = mean / (sd / nf.sqrt());
    let df = nf - 1.0;
    let p = student_t_two_tailed_p(t.abs(), df);
    Some((t, p))
}

fn student_t_two_tailed_p(t_abs: f64, df: f64) -> f64 {
    if !t_abs.is_finite() {
        return 0.0;
    }
    let x = df / (df + t_abs * t_abs);
    regularized_incomplete_beta(0.5 * df, 0.5, x).clamp(0.0, 1.0)
}

fn ln_gamma(z: f64) -> f64 {
    // Lanczos approximation (g = 7, n = 9), accurate to ~1e-13.
    const P: [f64; 9] = [
        0.9999999999998099,
        676.5203681218851,
        -1259.1392167224028,
        771.3234287776531,
        -176.6150291621406,
        12.507343278686905,
        -0.13857109526572012,
        9.984369578019572e-6,
        1.5056327351493116e-7,
    ];
    if z < 0.5 {
        std::f64::consts::PI.ln() - (std::f64::consts::PI * z).sin().ln() - ln_gamma(1.0 - z)
    } else {
        let z = z - 1.0;
        let mut x = P[0];
        for (i, &c) in P.iter().enumerate().skip(1) {
            x += c / (z + i as f64);
        }
        let t = z + 7.5;
        0.5 * (2.0 * std::f64::consts::PI).ln() + (z + 0.5) * t.ln() - t + x.ln()
    }
}

fn regularized_incomplete_beta(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let bt = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln()).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        bt * betacf(a, b, x) / a
    } else {
        1.0 - bt * betacf(b, a, 1.0 - x) / b
    }
}

fn betacf(a: f64, b: f64, x: f64) -> f64 {
    const MAX_IT: usize = 200;
    const EPS: f64 = 3.0e-12;
    const FPMIN: f64 = 1.0e-30;
    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < FPMIN {
        d = FPMIN;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..=MAX_IT {
        let mf = m as f64;
        let m2 = 2.0 * mf;
        let aa = mf * (b - mf) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa = -(a + mf) * (qab + mf) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < EPS {
            break;
        }
    }
    h
}

pub fn experiment_metric_values(exp: &Experiment, metric_key: &str) -> Vec<(u64, f64)> {
    let mut pairs: Vec<(u64, f64)> = exp
        .runs
        .iter()
        .filter(|r| r.status == RunStatus::Done)
        .filter_map(|r| r.final_metrics.get(metric_key).copied().map(|v| (r.seed, v)))
        .collect();
    pairs.sort_by_key(|(seed, _)| *seed);
    pairs
}

pub fn summarize_study(bundle: &StudyBundle, baseline_id: Option<&str>) -> StudyStatsReport {
    let base_exp = baseline_id
        .and_then(|id| bundle.experiments.iter().find(|e| e.id == id))
        .or_else(|| bundle.experiments.first());
    let base_exp_id = base_exp.map(|e| e.id.clone());

    let mut out = Vec::with_capacity(bundle.experiments.len());
    for exp in &bundle.experiments {
        let done_runs: Vec<_> = exp
            .runs
            .iter()
            .filter(|r| r.status == RunStatus::Done)
            .collect();
        let mut keys = std::collections::BTreeSet::new();
        for r in &done_runs {
            for k in r.final_metrics.keys() {
                keys.insert(k.clone());
            }
        }
        let mut metrics = BTreeMap::new();
        for k in keys {
            let vals: Vec<f64> = done_runs
                .iter()
                .filter_map(|r| r.final_metrics.get(&k).copied())
                .collect();
            if let Some(sum) = summarize_values(&k, &vals, exp.decimals) {
                metrics.insert(k, sum);
            }
        }

        let eff_metric = if !exp.primary_metric.trim().is_empty() {
            exp.primary_metric.trim()
        } else {
            metrics.keys().next().map(String::as_str).unwrap_or("")
        };

        let primary_display = if let Some(manual) = &exp.manual_result {
            manual.clone()
        } else if matches!(exp.status, RunStatus::Planned | RunStatus::Running) && done_runs.is_empty()
        {
            "?".to_string()
        } else if let Some(sum) = metrics.get(eff_metric) {
            if exp.primary_unit.is_empty() {
                sum.formatted_mean_sd.clone()
            } else if exp.primary_unit == "%" {
                format!("{}%", sum.formatted_mean_sd)
            } else {
                format!("{} {}", sum.formatted_mean_sd, exp.primary_unit)
            }
        } else {
            "?".to_string()
        };

        let vs_baseline = match (base_exp, eff_metric) {
            (Some(base), metric) if base.id != exp.id && !metric.is_empty() => {
                let b_map: BTreeMap<u64, f64> =
                    experiment_metric_values(base, metric).into_iter().collect();
                let t_pairs = experiment_metric_values(exp, metric);
                let mut paired_b = Vec::new();
                let mut paired_t = Vec::new();
                for (seed, tv) in &t_pairs {
                    if let Some(&bv) = b_map.get(seed) {
                        paired_b.push(bv);
                        paired_t.push(*tv);
                    }
                }
                if !paired_b.is_empty() {
                    let delta = paired_t
                        .iter()
                        .zip(paired_b.iter())
                        .map(|(t, b)| t - b)
                        .sum::<f64>()
                        / (paired_b.len() as f64);
                    let test = paired_t_test(&paired_b, &paired_t);
                    Some(PairedComparison {
                        baseline_exp_id: base.id.clone(),
                        target_exp_id: exp.id.clone(),
                        metric: metric.to_string(),
                        n_pairs: paired_b.len(),
                        delta_mean: delta,
                        formatted_delta: fmt_signed(delta, exp.decimals, &exp.primary_unit),
                        t_stat: test.map(|(t, _)| t),
                        p_value_t: test.map(|(_, p)| p),
                        significant_005: test.is_some_and(|(_, p)| p < 0.05),
                    })
                } else if let (Some(bs), Some(ts)) = (
                    summarize_values(
                        metric,
                        &experiment_metric_values(base, metric)
                            .into_iter()
                            .map(|(_, v)| v)
                            .collect::<Vec<_>>(),
                        exp.decimals,
                    ),
                    metrics.get(metric),
                ) {
                    let delta = ts.mean - bs.mean;
                    Some(PairedComparison {
                        baseline_exp_id: base.id.clone(),
                        target_exp_id: exp.id.clone(),
                        metric: metric.to_string(),
                        n_pairs: 0,
                        delta_mean: delta,
                        formatted_delta: fmt_signed(delta, exp.decimals, &exp.primary_unit),
                        t_stat: None,
                        p_value_t: None,
                        significant_005: false,
                    })
                } else {
                    None
                }
            }
            _ => None,
        };

        out.push(ExperimentStats {
            exp_id: exp.id.clone(),
            title: exp.title.clone(),
            status: exp.status,
            run_count: exp.runs.len(),
            done_run_count: done_runs.len(),
            metrics,
            primary_display,
            vs_baseline,
        });
    }

    StudyStatsReport {
        study_id: bundle.study.id.clone(),
        baseline_exp_id: base_exp_id,
        experiments: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_exact_mean_sd_and_trailing_zeros() {
        let s = summarize_values("Dice", &[82.0, 84.0, 86.0], 2).unwrap();
        assert_eq!(s.n, 3);
        assert!((s.mean - 84.0).abs() < 1e-12);
        assert!((s.sd.unwrap() - 2.0).abs() < 1e-12);
        assert_eq!(s.formatted_mean_sd, "84.00 ± 2.00");
        assert_eq!(fmt_signed(2.4, 2, "%"), "+2.40%");
    }

    #[test]
    fn paired_t_test_matches_textbook_p_value() {
        // Diffs = [2.0, 2.2, 1.8, 2.4, 1.6] -> mean = 2.0, sd = 0.316227766, t = 14.1421, df = 4
        let base = [80.0, 81.0, 79.5, 80.2, 80.8];
        let improved = [82.0, 83.2, 81.3, 82.6, 82.4];
        let (t, p) = paired_t_test(&base, &improved).unwrap();
        assert!((t - 14.1421356).abs() < 1e-3, "t={t}");
        assert!(p < 0.001 && p > 0.00005, "p={p}");
    }
}
