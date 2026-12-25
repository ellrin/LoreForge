//! Compare print candidates using the rendered objects, at final column width.
//! Trial settings live in the private flow directory, never in the document.
pub(crate) mod recompose;
use crate::figure::{Catalogue, FlowSpec, print_bounds, render};
use crate::{
    Figure, Graph,
    text::{NoMath, width},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

// A preview and the final print layout can select different routing and
// font trials. A shorter preview must not win at the expense of the paper.
pub(crate) fn fits_column(
    original: &FlowSpec,
    trial: &FlowSpec,
    cat: &Catalogue,
    notation: Option<&lore_notation::Notation>,
    height: Option<f64>,
    dir: Option<&Path>,
) -> bool {
    let Some(page) = original.page.as_ref() else { return false };
    let w = page.width_pt;
    let h = height.unwrap_or(f64::MAX);
    if !w.is_finite() || w <= 0. || !h.is_finite() || h <= 0. {
        return false;
    }
    let Ok(policy) = Policy::read(dir) else { return false };
    let metrics = |spec: &FlowSpec| {
        let (s, f) = column(spec.clone(), cat, notation, w, h, &policy).ok()?;
        let (size, used) = measured(&s, &f, w);
        Some((size, used, complexity(&f), f.built.warnings.len()))
    };
    let Some((p, used, (forced, cross, bends), warnings)) = metrics(original) else { return false };
    let Some((q, new_used, (a, b, c), n)) = metrics(trial) else { return false };
    q + 1e-6 >= p && new_used <= h.max(used) + 1e-6
        && a <= forced && b <= cross && c <= bends && n <= warnings
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    trials: Vec<Trial>,
    refine: Vec<Trial>,
    natural: Vec<Trial>,
    branches: bool,
    port_trials: usize,
    // Maximum cumulative print-size change when a side connector
    // regains both editable endpoints. Off unless the local profile opts in.
    attachment_budget_pt: f64,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Trial {
    scale: f64,
    note_ratio: f64,
    wrap_em: f64,
    #[serde(default)]
    chart_scale: Option<f64>,
    #[serde(default)]
    spacing: Option<f64>,
    #[serde(default)]
    art_scale: Option<f64>,
}

impl Policy {
    pub fn read(dir: Option<&Path>) -> Result<Self, String> {
        let Some(dir) = dir else {
            return Ok(Self::default());
        };
        match std::fs::read_to_string(dir.join("fit.toml")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
            Ok(s) => Self::parse(&s),
        }
    }

    fn parse(s: &str) -> Result<Self, String> {
        let cfg: Self = toml::from_str(s).map_err(|_| "Invalid private flow fit configuration")?;
        if !(0.0..=0.5).contains(&cfg.attachment_budget_pt)
            || cfg.trials.len() > 8
            || cfg.refine.len() > 6
            || cfg.natural.len() > 4
            || cfg
                .trials
                .iter()
                .chain(&cfg.refine)
                .chain(&cfg.natural)
                .any(|t| {
                    !(1.0..=3.0).contains(&t.scale)
                        || t.chart_scale.is_some_and(|v| !(1.0..=3.0).contains(&v))
                        || t.art_scale.is_some_and(|v| !(1.0..=3.0).contains(&v))
                        || t.spacing.is_some_and(|v| !(0.6..=1.0).contains(&v))
                        || !(0.5..=1.0).contains(&t.note_ratio)
                        || !(2.0..=100.0).contains(&t.wrap_em)
                })
        {
            return Err("Invalid flow type trial range".into());
        }
        Ok(cfg)
    }
}

// Split on one existing space, balancing measured widths, only on plain labels.
// Preserve explicit breaks, variables, math, number-unit pairs and expressions.
fn balance(s: &str, limit: f64) -> Option<String> {
    if s.len() > 512 || s.contains(['\\', '$', '@', '\n', '\r', '{', '}']) || width(s, 1.) <= limit
    {
        return None;
    }
    let (at, _) = s
        .match_indices(' ')
        .filter_map(|(i, _)| {
            let (left, right) = (&s[..i], &s[i + 1..]);
            if left.is_empty()
                || right.is_empty()
                || left.ends_with(char::is_whitespace)
                || right.starts_with(char::is_whitespace)
                || right.starts_with(['%', '_', '&', '#'])
                || left.ends_with(char::is_numeric)
                || crate::text::joined_at_space(left, right)
            {
                return None;
            }
            Some((i, width(left, 1.).max(width(right, 1.))))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    Some(format!("{}\\\\{}", &s[..at], &s[at + 1..]))
}

// Keep explicit line breaks and notation intact. At most one extra
// break per plain-text line, and at most four lines for this label.
fn wrap_existing(s: &str, limit: f64) -> Option<String> {
    if s.len() > 512 || !s.contains("\\\\") { return None; }
    let lines = s.split("\\\\").map(|line| balance(line, limit)
        .unwrap_or_else(||line.to_string())).collect::<Vec<_>>().join("\\\\");
    (lines != s && lines.split("\\\\").count() <= 4).then_some(lines)
}

impl Trial {
    fn resolve(&self, g: &Graph, theme: &crate::theme::Theme) -> Value {
        let body = theme.font.size * self.scale;
        let mut breaks = json!({});
        for n in &g.nodes {
            for (key, text) in [("label", &n.label), ("caption", &n.caption)] {
                if let Some(lines) = balance(text, self.wrap_em) {
                    breaks[&n.id][key] = json!(lines);
                }
            }
        }
        let mut plan = json!({"body":body,"note":(theme.small_size()*self.scale).max(body*self.note_ratio),
            "title":theme.title_size()*self.scale,"breaks":breaks,
            "chart_scale":self.chart_scale,"spacing":self.spacing});
        if let Some(k) = self.art_scale {
            plan["art_scale"] = json!(k);
            for n in &g.nodes {
                for (key,text) in [("label",&n.label),("caption",&n.caption)] {
                    if let Some(lines) = wrap_existing(text, self.wrap_em) {
                        plan["breaks"][&n.id][key] = json!(lines);
                    }
                }
            }
        }
        plan
    }
}

pub fn measured(spec: &FlowSpec, fig: &Figure, column_pt: f64) -> (f64, f64) {
    let b = print_bounds(fig, spec.frame.map(|_| spec.frame_rect()));
    (
        crate::look::smallest_text(fig.objects(), b.w, column_pt),
        column_pt * b.h / b.w,
    )
}

/// The smallest printed text of a landscape figure (the shared flow rules' own floor).
pub const LANDSCAPE_MIN_PT: f64 = 7.0;
/// Text larger than this looks like a slide beside the paper's own: a sparse figure is set smaller.
const LANDSCAPE_MAX_PT: f64 = 12.0;

/// Type settings tried for a landscape besides the policy's: (scale, wrap in ems, spacing).
const LANDSCAPE_TRIALS: [(f64, f64, f64); 5] = [(0.8, 95.0, 1.0), (1.35, 95.0, 0.65), (1.7, 95.0, 0.65), (2.1, 95.0, 0.65), (2.25, 8.0, 0.8)];

/// A workflow on a 16:9 sheet `width` points wide, the ratio never given up. The draft's panels,
/// their arrangement and directions and the blocks' `col`/`lane` are kept. A model shape is too
/// narrow for its name at print size, so the name stands under it. Of the type settings that print
/// between [`LANDSCAPE_MIN_PT`] and [`LANDSCAPE_MAX_PT`], the one whose blocks cover most of the
/// sheet wins; else the smallest text above that, else the largest below the floor. Returns the smallest text in points, which may be below the
/// floor: the caller decides. `Err`: not a diagram that can be drawn.
pub fn landscape(spec: &FlowSpec, cat: &Catalogue, notation: Option<&lore_notation::Notation>, width: f64, policy: &Policy) -> Result<(FlowSpec, Figure, f64), String> {
    landscape_with_ratio(spec, cat, notation, width, [16, 9], policy)
}

/// Same as [`landscape`], honoring an explicit aspect ratio `[rw, rh]` (such as `[2, 1]`)
/// without ever relaxing to a taller square frame.
pub fn landscape_with_ratio(
    spec: &FlowSpec,
    cat: &Catalogue,
    notation: Option<&lore_notation::Notation>,
    width: f64,
    ratio: [u32; 2],
    policy: &Policy,
) -> Result<(FlowSpec, Figure, f64), String> {
    let [rx, ry] = [ratio[0].max(1), ratio[1].max(1)];
    let mut g = spec.graph(&cat.library)?;
    if spec.timeline.is_some() {
        return Err("時間軸不是流程圖".into());
    }
    g.template.clear();
    for n in &mut g.nodes {
        if crate::contracts::rigid(n) && !n.label.is_empty() {
            let name = std::mem::take(&mut n.label);
            n.caption = if n.caption.is_empty() { name } else { format!("{name}\\\\{}", n.caption) };
        }
    }
    let mut s = spec.clone();
    s.dsl = crate::dsl::to_dsl(&g);
    s.layout.clear();
    s.place.clear();
    s.ends.clear();
    s.other.remove("typeset_v1");
    s.other.remove("auto_ports_v1");
    // the arrangement is named by its rows, or the plate picks its own and ignores the `arrange` line
    let arrangement = g.arrange.iter().map(|row| row.join(" ")).collect::<Vec<_>>().join(" / ");
    s.page = Some(crate::figure::PageSpec { width_pt: width, ratio: [rx, ry], arrangement });
    s.frame = Some([width, width * f64::from(ry) / f64::from(rx)]);
    let (fig, graph) = render(&s, cat, notation, &NoMath, s.frame_rect(), 2)?;
    // readable first; then fuller, or while unreadable larger
    let grade = |pt: f64, f: &Figure| {
        let cover = crate::look::page_cover(&f.layout, (rx, ry));
        if pt > LANDSCAPE_MAX_PT { (1, -pt, cover) } else if pt >= LANDSCAPE_MIN_PT { (2, cover, pt) } else { (0, pt, cover) }
    };
    let warnings = fig.built.warnings.len();
    let pt = measured(&s, &fig, width).0;
    let mut top = grade(pt, &fig);
    let mut best = (s.clone(), fig, pt);
    let theme = cat.theme(&s.theme);
    let own = LANDSCAPE_TRIALS.map(|(scale, wrap_em, spacing)| Trial { scale, note_ratio: 1.0, wrap_em, chart_scale: None, spacing: Some(spacing), art_scale: None });
    for trial in own.iter().chain(&policy.trials).chain(&policy.refine).chain(&policy.natural) {
        let mut candidate = s.clone();
        candidate.other.insert("typeset_v1".into(), trial.resolve(&graph, &theme));
        let Ok((next, _)) = render(&candidate, cat, notation, &NoMath, candidate.frame_rect(), 2) else { continue };
        let size = measured(&candidate, &next, width).0;
        let mark = grade(size, &next);
        if mark > top && next.built.warnings.len() <= warnings {
            (top, best) = (mark, (candidate, next, size));
        }
    }
    Ok(best)
}

fn near_square(width: f64, height: f64) -> Option<[u32; 2]> {
    if height <= 0. || width <= height {
        return None;
    }
    let x = (20. * width / height).ceil() as u32;
    (x > 20 && x <= 26).then_some([x, 20])
}

pub(crate) fn complexity(f: &Figure) -> (usize, usize, usize) {
    route_cost(f, &mut [])
}
fn route_cost(f: &Figure, touched: &mut [usize]) -> (usize, usize, usize) {
    let mut h = Vec::new();
    let mut v = Vec::new();
    let mut bends = 0;
    for r in &f.routes {
        bends += r.points.len().saturating_sub(2);
        for s in r.points.windows(2) {
            let [(x, y), (u, w)] = [s[0], s[1]];
            if (y - w).abs() < 0.001 {
                h.push((r.edge, y, x.min(u), x.max(u)));
            }
            if (x - u).abs() < 0.001 {
                v.push((r.edge, x, y.min(w), y.max(w)));
            }
        }
    }
    let mut cross = 0;
    for (a, y, l, r) in h {
        for &(b, x, t, d) in &v {
            if a != b && x > l + 0.001 && x < r - 0.001 && y > t + 0.001 && y < d - 0.001 {
                if let Some(n) = touched.get_mut(a) {
                    *n += 1;
                }
                if let Some(n) = touched.get_mut(b) {
                    *n += 1;
                }
                cross += 1
            }
        }
    }
    (f.routes.iter().filter(|r| r.forced).count(), cross, bends)
}

// Try the facing sides of each pair of objects. Prioritize lines involved
// in a crossing. Leave the choice of sites and obstacle clearance to the router.
fn port_choices(g: &Graph, fig: &Figure) -> Vec<(usize, [&'static str; 2])> {
    let mut hits = vec![0; g.edges.len()];
    route_cost(fig, &mut hits);
    let mut routes: Vec<_> = fig.routes.iter().collect();
    routes.sort_by_key(|r| std::cmp::Reverse((hits[r.edge], r.points.len())));
    let mut out = vec![];
    for route in routes {
        let i = route.edge;
        let edge = &g.edges[i];
        if (hits[i] == 0 && route.points.len() <= 3)
            || edge.curve
            || !edge.off.is_empty()
            || !edge.from_side.is_empty()
            || !edge.to_side.is_empty()
            || !(edge.kind == crate::EdgeKind::Data
                || (edge.kind == crate::EdgeKind::Side && hits[i] > 0))
        {
            continue;
        }
        let (Some(si), Some(ti)) = (g.node_index(&edge.from), g.node_index(&edge.to)) else {
            continue;
        };
        let a = &fig.layout.nodes[si];
        let b = &fig.layout.nodes[ti];
        let dx = b.rect.cx() - a.rect.cx();
        let dy = b.port_y - a.port_y;
        let [l, r] = if dx >= 0. {
            ["right", "left"]
        } else {
            ["left", "right"]
        };
        let [u, d] = if dy >= 0. {
            ["bottom", "top"]
        } else {
            ["top", "bottom"]
        };
        // A secondary input may skip a row of panels. Try a perimeter
        // route on the nearer flank before crossing that row. These are
        // candidates only: the full print and obstacle checks still apply.
        let mut pairs = Vec::new();
        if edge.kind == crate::EdgeKind::Side && g.nodes[si].panel != g.nodes[ti].panel {
            if dy.abs() >= dx.abs() {
                let near_left = a.rect.cx() + b.rect.cx() <= 2. * fig.layout.bounds.cx();
                let sides = if near_left { ["left", "right"] } else { ["right", "left"] };
                pairs.extend(sides.map(|s| [s, s]));
            } else {
                let near_top = a.rect.cy() + b.rect.cy() <= 2. * fig.layout.bounds.cy();
                let sides = if near_top { ["top", "bottom"] } else { ["bottom", "top"] };
                pairs.extend(sides.map(|s| [s, s]));
            }
        }
        pairs.extend([[l, d], [u, r], [l, r], [u, d]]);
        for pair in pairs {
            let [Some(x), Some(y)] = pair.map(crate::route::side_named) else {
                continue;
            };
            if (x == route.from_side && y == route.to_side)
                || crate::route::words_side(a, x)
                || crate::route::words_side(b, y)
            {
                continue;
            }
            out.push((i, pair));
        }
    }
    out
}

/// Automatic creation only. Keep the original source and all manual constraints.
/// First run the original aspect search, then compare private typography trials
/// to that control; never trade a new crossing or a hidden head for larger text.
pub fn column(
    spec: FlowSpec,
    cat: &Catalogue,
    notation: Option<&lore_notation::Notation>,
    width: f64,
    max_height: f64,
    policy: &Policy,
) -> Result<(FlowSpec, Figure), String> {
    if policy.refine.is_empty() && policy.natural.is_empty() {
        return compose(spec, cat, notation, width, max_height, policy);
    }
    let control = compose(spec.clone(), cat, notation, width, max_height, policy)?;
    let (pt, _) = measured(&control.0, &control.1, width);
    if pt >= 7.
        || pt <= 0.
        || !width.is_finite()
        || width < 120.
        || !max_height.is_finite()
        || max_height <= 0.
        || spec.frame.is_some()
        || spec.page.is_none()
        || !spec.place.is_empty()
        || !spec.ends.is_empty()
        || spec.timeline.is_some()
        || spec.other.contains_key("typeset_v1")
    {
        return Ok(control);
    }
    // Evaluate the secondary profile independently, including port selection.
    // A better type size must not undo a routing fix from the first pass.
    let profile = Policy {
        trials: policy.refine.clone(),
        branches: policy.branches,
        port_trials: policy.port_trials,
        ..Default::default()
    };
    let mut best = control;
    if !profile.trials.is_empty()
        && let Ok(alt) = compose(spec.clone(), cat, notation, width, max_height, &profile)
    {
        best = prefer_printed(best, alt, cat, width, max_height);
    }
    // A fixed frame can shrink a wide arrangement twice. Compare the
    // natural canvas at the same final printed width, keeping authored
    // columns and measuring the complete diagram after port selection.
    if !policy.natural.is_empty()
        && let Ok((g, theme, _)) = spec.prepare(cat, spec.frame_rect())
    {
        for trial in &policy.natural {
            if measured(&best.0, &best.1, width).0 >= 7. {
                break;
            }
            let mut candidate = spec.clone();
            candidate
                .other
                .insert("typeset_v1".into(), trial.resolve(&g, &theme));
            if let Ok(alt) = compose(candidate, cat, notation, width, max_height, &profile) {
                best = prefer_printed(best, alt, cat, width, max_height);
            }
        }
    }
    Ok(best)
}

fn prefer_printed(
    control: (FlowSpec, Figure),
    alt: (FlowSpec, Figure),
    cat: &Catalogue,
    width: f64,
    max_height: f64,
) -> (FlowSpec, Figure) {
    let (pt, _) = measured(&control.0, &control.1, width);
    let (size, height) = measured(&alt.0, &alt.1, width);
    let (fa, ca, ba) = complexity(&alt.1);
    let (fb, cb, bb) = complexity(&control.1);
    if size <= pt + 1e-6
        || height > max_height
        || fa > fb
        || ca > cb
        || ba > bb
        || alt.1.built.warnings.len() > control.1.built.warnings.len()
    {
        return control;
    }
    let grade = |s: &FlowSpec, f: &Figure| -> Option<usize> {
        let (g, _, _) = s.prepare(cat, s.frame_rect()).ok()?;
        let quality = crate::web::quality_report(f, &g, s.page.as_ref());
        if quality["clean"] != true {
            return None;
        }
        Some(quality["findings"].as_array()?.len())
    };
    match (grade(&alt.0, &alt.1), grade(&control.0, &control.1)) {
        (Some(a), Some(b)) if a <= b => alt,
        _ => control,
    }
}

fn compose(
    spec: FlowSpec,
    cat: &Catalogue,
    notation: Option<&lore_notation::Notation>,
    width: f64,
    max_height: f64,
    policy: &Policy,
) -> Result<(FlowSpec, Figure), String> {
    let eligible = (policy.branches || policy.port_trials > 0)
        && !spec.other.contains_key("auto_ports_v1")
        && spec.frame.is_none()
        && spec.place.is_empty()
        && spec.ends.is_empty()
        && spec.page.as_ref().is_some_and(|p| p.arrangement.is_empty())
        && spec.timeline.is_none()
        && !spec.other.contains_key("branch_layout_v1")
        && width.is_finite()
        && width >= 120.
        && max_height.is_finite();
    let mut best = typography(spec, cat, notation, width, max_height, policy)?;
    if !eligible {
        return Ok(best);
    }
    let (initial, _, _) = best.0.prepare(cat, best.0.frame_rect())?;
    let panels = initial
        .nodes
        .iter()
        .map(|n| n.panel.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let mut cost = complexity(&best.1);
    let mut grade = crate::web::quality_report(&best.1, &initial, best.0.page.as_ref());
    let mut consider = |candidate: FlowSpec, best: &mut (FlowSpec, Figure)| {
        let Ok((f, g)) = render(
            &candidate,
            cat,
            notation,
            &NoMath,
            candidate.frame_rect(),
            2,
        ) else {
            return;
        };
        let alt = complexity(&f);
        if alt == cost || alt.0 > cost.0 || alt.1 > cost.1 || alt.2 > cost.2 {
            return;
        }
        let (pt, h) = measured(&candidate, &f, width);
        if pt + 1e-6 < measured(&best.0, &best.1, width).0
            || h > max_height
            || f.built.warnings.len() > best.1.built.warnings.len()
        {
            return;
        }
        let q = crate::web::quality_report(&f, &g, candidate.page.as_ref());
        if q["clean"] != true
            || q["findings"].as_array().map(Vec::len) > grade["findings"].as_array().map(Vec::len)
        {
            return;
        }
        grade = q;
        cost = alt;
        *best = (candidate, f);
    };
    for panel in panels
        .into_iter()
        .take(if policy.branches { 16 } else { 0 })
    {
        if complexity(&best.1) == (0, 0, 0) {
            break;
        }
        if !crate::branches::apply(&mut initial.clone(), &panel, false) {
            continue;
        }
        for side in [false, true] {
            let mut candidate = best.0.clone();
            candidate
                .other
                .entry("branch_layout_v1".to_string())
                .or_insert_with(|| json!({}))[&panel] = json!(side);
            consider(candidate, &mut best);
        }
    }
    if policy.port_trials > 0 {
        let mut trials = policy.port_trials.min(32);
        let keys = crate::route::edge_keys(&initial);
        for (edge, pair) in port_choices(&initial, &best.1) {
            if trials == 0 {
                break;
            }
            let mut candidate = best.0.clone();
            let choices = candidate
                .other
                .entry("auto_ports_v1".into())
                .or_insert_with(|| json!({}));
            if choices.get(&keys[edge]).is_some() {
                continue;
            }
            choices[&keys[edge]] = json!(pair);
            trials -= 1;
            consider(candidate, &mut best);
        }
    }
    Ok(best)
}

fn typography(
    spec: FlowSpec,
    cat: &Catalogue,
    notation: Option<&lore_notation::Notation>,
    width: f64,
    max_height: f64,
    policy: &Policy,
) -> Result<(FlowSpec, Figure), String> {
    let draw = |s: &FlowSpec| render(s, cat, notation, &NoMath, s.frame_rect(), 2);
    let (fig, graph) = draw(&spec)?;
    let (mut pt, _) = measured(&spec, &fig, width);
    let locked = spec.frame.is_some()
        || spec.page.is_none()
        || spec.timeline.is_some()
        || !spec.place.is_empty()
        || !spec.ends.is_empty()
        || spec.other.contains_key("typeset_v1");
    if locked
        || width < 120.
        || !width.is_finite()
        || max_height <= 0.
        || !max_height.is_finite()
        || pt <= 0.
        || pt >= 7.
    {
        return Ok((spec, fig));
    }
    let findings = |q: &Value| q["findings"].as_array().map(Vec::len);
    let mut limit = findings(&crate::web::quality_report(
        &fig,
        &graph,
        spec.page.as_ref(),
    ));
    let mut best = (spec.clone(), fig);
    let theme = cat.theme(&spec.theme);
    let mut budget = None;
    for trial in std::iter::once(None).chain(policy.trials.iter().map(Some)) {
        let mut base = spec.clone();
        if let Some(t) = trial {
            base.other
                .insert("typeset_v1".into(), t.resolve(&graph, &theme));
            budget.get_or_insert_with(|| complexity(&best.1));
        }
        let ratios = [[2, 1], [3, 2], [4, 3], [1, 1], [4, 5], [3, 4]];
        for [x, y] in ratios.into_iter().chain(near_square(width, max_height)) {
            let h = width * f64::from(y) / f64::from(x);
            if h > max_height {
                continue;
            }
            let mut candidate = base.clone();
            candidate.frame = Some([width, h]);
            if let Some(p) = candidate.page.as_mut() {
                p.ratio = [x, y];
                p.width_pt = width;
            }
            let Ok((next, g)) = draw(&candidate) else {
                continue;
            };
            let (size, height) = measured(&candidate, &next, width);
            if height > max_height
                || size <= pt
                || next.built.warnings.len() > best.1.built.warnings.len()
            {
                continue;
            }
            if let Some((forced, cross, bends)) = budget {
                let (a, b, c) = complexity(&next);
                if a > forced || b > cross || c > bends {
                    continue;
                }
            }
            let q = crate::web::quality_report(&next, &g, candidate.page.as_ref());
            if q["clean"] != true || findings(&q) > limit {
                continue;
            }
            if trial.is_some() {
                limit = findings(&q);
            }
            best = (candidate, next);
            pt = size;
            if pt >= 7. {
                return Ok(best);
            }
        }
        if trial.is_none() && !policy.trials.is_empty() {
            let (g, _, _) = best.0.prepare(cat, best.0.frame_rect())?;
            limit = findings(&crate::web::quality_report(
                &best.1,
                &g,
                best.0.page.as_ref(),
            ));
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::PageSpec;
    fn print(dsl: &str, width: f64) -> (FlowSpec, Figure, f64) {
        let spec = FlowSpec { lore_flow: 1, dsl: dsl.into(), ..Default::default() };
        landscape(&spec, &Catalogue::builtin(), None, width, &Policy::default()).unwrap()
    }

    const STAGED: &str = "fig t\narrange a b\npanel a \"First\" dir=right\nx: image-stack \"Images\"\nm: encoder \"Shared network\" role=model\nw: box \"Weights\"\nend\npanel b \"Second\" dir=right\ny: image-stack \"Cases\"\nn: encoder \"Same network\" role=model\ns: box \"Scores\"\nend\nx -> m -> w\ny -> n -> s\nw -> y";

    const PATHS: &str = "fig t\na: box \"Slow ramp\" col=0 lane=0\nb: box \"Fast ramp\" col=0 lane=2\nc: box \"Coarse grains\" col=1 lane=0\nd: box \"Fine grains\" col=1 lane=2\ns: box \"Polishing\" col=2 lane=1\nr: box \"Strength\" col=3 lane=1\na -> c -> s\nb -> d -> s\ns -> r";

    #[test]
    fn a_landscape_stays_sixteen_to_nine_in_the_arrangement_it_states() {
        let (out, fig, pt) = print(STAGED, 510.0);
        assert_eq!(out.frame, Some([510.0, 510.0 * 9.0 / 16.0]));
        assert_eq!(out.page.as_ref().map(|p| (p.ratio, p.arrangement.as_str())), Some(([16, 9], "a b")));
        assert!(pt >= LANDSCAPE_MIN_PT && measured(&out, &fig, 510.0).0 == pt, "{pt}");
        assert!(fig.layout.panels[0].rect.right() <= fig.layout.panels[1].rect.x, "side by side as stated");
        let (out, fig, _) = print(&STAGED.replace("arrange a b", "arrange a / b"), 510.0);
        assert_eq!(out.page.unwrap().arrangement, "a / b");
        assert!(fig.layout.panels[0].rect.bottom() <= fig.layout.panels[1].rect.y, "stacked as stated");
    }

    #[test]
    fn compared_paths_keep_their_rows_and_meet_in_one_step() {
        let (_, fig, pt) = print(PATHS, 510.0);
        assert!(pt >= LANDSCAPE_MIN_PT && pt <= LANDSCAPE_MAX_PT, "{pt}");
        let y: Vec<f64> = fig.layout.nodes.iter().map(|n| n.rect.cy()).collect();
        assert!((y[0] - y[2]).abs() < 1.0 && (y[1] - y[3]).abs() < 1.0 && y[0] < y[4] && y[4] < y[1], "{y:?}");
    }

    #[test]
    fn a_model_name_stands_under_its_shape_and_the_shape_stays() {
        let cat = Catalogue::builtin();
        let (out, _, _) = print(&STAGED.replace("role=model\nw:", "role=model caption=\"small\"\nw:"), 510.0);
        let g = out.graph(&cat.library).unwrap();
        let (m, n) = (&g.nodes[g.node_index("m").unwrap()], &g.nodes[g.node_index("n").unwrap()]);
        assert_eq!((m.module.as_str(), m.label.as_str()), ("encoder", ""));
        assert_eq!(m.caption.replace("\\\\", " "), "Shared network small");
        assert_eq!(n.caption.replace("\\\\", " "), "Same network");
    }

    #[test]
    fn text_below_the_floor_is_returned_with_its_size() {
        let (out, _, pt) = print(STAGED, 130.0);
        assert!(pt > 0.0 && pt < LANDSCAPE_MIN_PT, "{pt}");
        assert_eq!(out.frame, Some([130.0, 130.0 * 9.0 / 16.0]), "never reshaped");
    }

    #[test]
    fn a_crossing_side_input_can_bypass_a_panel_but_cannot_move_a_fixed_endpoint() {
        let mut spec = input();
        spec.dsl = "fig test\npanel a \"First\"\nx: box \"Source\"\nend\npanel b \"Second\"\ny: box \"Other\"\nz: box \"Result\"\nend\nx -> z : side\ny -> z".into();
        let cat = Catalogue::builtin();
        let (mut f, mut g) = render(&spec, &cat, None, &NoMath, spec.frame_rect(), 2).unwrap();
        let side = g.edges.iter().position(|e| e.kind == crate::EdgeKind::Side).unwrap();
        for route in &mut f.routes {
            route.points = if route.edge == side { vec![(4., 0.), (4., 8.)] } else { vec![(0., 4.), (8., 4.)] };
        }
        assert!(port_choices(&g, &f).iter().any(|(i,p)| *i == side && p[0] == p[1]));
        g.edges[side].to_side = "left".into();
        assert!(port_choices(&g, &f).iter().all(|(i,_)| *i != side));
        g.edges[side].to_side.clear();
        for route in &mut f.routes {
            if route.edge == side { route.points = vec![(12.,0.),(12.,8.)]; }
        }
        assert!(port_choices(&g, &f).iter().all(|(i,_)| *i != side));
    }

    #[test]
    fn near_square_only_when_square_exceeds_the_page_budget() {
        assert_eq!(near_square(176.0, 176.0), None);
        assert_eq!(near_square(180.0, 176.0), Some([21, 20]));
        assert_eq!(near_square(180.0, 0.0), None);
        assert_eq!(near_square(240.0, 176.0), None);
        for width in 177..235 {
            if let Some([x, y]) = near_square(f64::from(width), 176.0) {
                assert!(width * y <= 176 * x);
                assert!(x > y && 3 * x < 4 * y);
            }
        }
    }

    fn input() -> FlowSpec {
        FlowSpec { lore_flow:1,dsl:"fig train\nx: box \"Sample preparation\"\ny: box \"Feature extraction\"\nz: box \"Validation results\"\nx -> y -> z".into(),page:Some(PageSpec{width_pt:200.,ratio:[2,1],arrangement:String::new()}), ..Default::default() }
    }

    fn policy() -> Policy {
        Policy::parse("[[trials]]\nscale=1.5\nnote_ratio=1.0\nwrap_em=6.0").unwrap()
    }
    #[test]
    fn grouping_checks_printed_type_and_rejects_unmeasurable_trials() {
        let cat = Catalogue::builtin();
        let page = input();
        let check = |spec: &FlowSpec, h| fits_column(&page, spec, &cat, None, h, None);
        assert!(check(&page, Some(400.0)));
        assert!(!check(&page, Some(f64::NAN)));
        let mut long = page.clone();
        long.dsl = long.dsl.replace("Validation results", &"A".repeat(180));
        assert!(!check(&long, Some(400.0)));
        long.dsl = "not a diagram".into();
        assert!(!check(&long, None));
    }

    #[test]
    fn keeps_sample_counts_together_in_labels_and_titles() {
        let label = "Validation split (n = 1,234 patients) with adjudication";
        for text in [balance(label, 5.).unwrap(), crate::plate::title_lines(label, 12.),
            crate::modules::label_lines(label, 12., 40.)] {
            assert!(text.contains("n = 1,234"), "{text}");
            assert_eq!(text.replace("\\\\", " "), label);
        }
        assert_eq!(balance("Longitudinal validation; cohort n = 1,200", 6.).unwrap().replace("\\\\"," "),
                   "Longitudinal validation; cohort n = 1,200");
    }

    #[test]
    fn respects_manual_and_scientific_text() {
        for s in [
            r"Input\\tensor",
            "$T_{input}$ samples",
            "@sample input",
            "25 mm",
            "n = 1,234",
            "p < 0.05",
            "3 ± 1",
            "224 × 224",
            "n ≥ 20",
            "已校正",
            "word",
        ] {
            assert_eq!(balance(s, 2.), None);
        }
        assert_eq!(
            balance("Feature extraction", 4.).unwrap(),
            r"Feature\\extraction"
        );
        assert!(Policy::parse("[[trials]]\nscale=nan\nnote_ratio=1.0\nwrap_em=6.0").is_err());
    }
    #[test]
    fn print_art_keeps_proportions_and_honours_explicit_sizes() {
        let cat = Catalogue::builtin();
        let mut spec = input();
        spec.page = None;
        spec.dsl = "fig scene\na: image\nb: image size=40\na -> b".to_owned();
        let draw = |s: &FlowSpec| render(s, &cat, None, &NoMath, s.frame_rect(), 2).unwrap().0;
        let original = draw(&spec);
        let profile = |k| Policy::parse(&format!("[[trials]]\nscale=1.5\nnote_ratio=1.0\nwrap_em=6.0\nart_scale={k}"));
        assert!(profile("3.1").is_err());
        assert!(profile("nan").is_err());
        let (g, theme, _) = spec.prepare(&cat, spec.frame_rect()).unwrap();
        let trial = profile("2.0").unwrap().trials[0].resolve(&g,&theme);
        spec.other.insert("typeset_v1".into(),trial);
        let reopened = FlowSpec::from_value(spec.to_value()).unwrap();
        let enlarged = draw(&reopened);
        for (i, factor) in [2.0,1.0].into_iter().enumerate() {
            let (a,b) = (&original.layout.nodes[i].art,&enlarged.layout.nodes[i].art);
            assert!((a.w*factor-b.w).abs()<0.01 && (a.h*factor-b.h).abs()<0.01);
        }
        assert_eq!(spec.dsl,reopened.dsl);
        let label = r"Data preparation\\$n = 42$";
        assert_eq!(wrap_existing(label,4.).unwrap(),r"Data\\preparation\\$n = 42$");
        assert_eq!(wrap_existing(r"A\\B\\C\\Large sample",3.),None);
    }

    #[test]
    fn reopens_exactly_and_drops_obsolete_breaks() {
        let cat = Catalogue::builtin();
        let mut spec = input();
        let (g, theme, _) = spec.prepare(&cat, spec.frame_rect()).unwrap();
        let trial = policy().trials[0].resolve(&g, &theme);
        spec.other.insert("typeset_v1".into(), trial);
        let mut reopened = FlowSpec::from_value(spec.to_value()).unwrap();
        let (g, t, _) = reopened.prepare(&cat, reopened.frame_rect()).unwrap();
        assert_eq!(t.font.size, theme.font.size * 1.5);
        assert_eq!(g.nodes[1].label, r"Feature\\extraction");
        reopened.dsl = reopened.dsl.replace("Feature extraction", "New name");
        let (g, _, _) = reopened.prepare(&cat, reopened.frame_rect()).unwrap();
        assert_eq!(g.nodes[1].label, "New name");
    }
    #[test]
    fn suggested_ports_survive_reopen_and_yield_to_local_edits() {
        let cat = Catalogue::builtin();
        let mut spec = input();
        let graph = |s: &FlowSpec| s.prepare(&cat, s.frame_rect()).unwrap().0;
        let keys = crate::route::edge_keys(&graph(&spec));
        spec.other.insert(
            "auto_ports_v1".into(),
            json!({
                (keys[0].clone()): ["bottom", "left"],
                (keys[1].clone()): ["right", "top"]
            }),
        );
        let mut s = FlowSpec::from_value(spec.to_value()).unwrap();
        let edges = graph(&s).edges;
        assert_eq!(edges[0].from_side, "bottom");
        assert_eq!(edges[0].to_side, "left");
        s.ends.insert(keys[0].clone(), Default::default());
        assert!(graph(&s).edges[0].from_side.is_empty());
        s.ends.clear();
        s.place.insert("x".into(), [30., 20.]);
        let edges = graph(&s).edges;
        assert!(edges[0].to_side.is_empty());
        assert_eq!(edges[1].from_side, "right");
    }

    #[test]
    fn detail_profile_enlarges_only_unpinned_labeled_charts() {
        let cat = Catalogue::builtin();
        let mut spec = input();
        spec.dsl = "fig test\nx: chart \"One\" chart=bars labels=[A,B] values=[1,2]\ny: chart \"Two\" chart=bars labels=[A,B] values=[1,2] w=120\nz: chart \"Three\" chart=bars values=[1,2]\nx -> y -> z".into();
        let (g, theme, _) = spec.prepare(&cat, spec.frame_rect()).unwrap();
        let text =
            "[[refine]]\nscale=1.1\nnote_ratio=1.0\nwrap_em=5.0\nspacing=0.8\nchart_scale=1.7";
        let cfg = Policy::parse(text).unwrap();
        assert!(Policy::parse(&text.replace("1.7", "9.0")).is_err());
        let saved = cfg.refine[0].resolve(&g, &theme);
        spec.other.insert("typeset_v1".into(), saved);
        let reopened = FlowSpec::from_value(spec.to_value()).unwrap();
        let (a, t, _) = reopened.prepare(&cat, reopened.frame_rect()).unwrap();
        assert_eq!(a.nodes[0].num("_print_chart"), Some(1.7));
        assert_eq!(a.nodes[1].num("_print_chart"), None);
        assert_eq!(a.nodes[2].num("_print_chart"), None);
        assert_eq!(a.nodes[0].params["values"], g.nodes[0].params["values"]);
        assert_eq!(t.space.gap_x, theme.space.gap_x * 0.8);
        assert_eq!(spec.dsl, reopened.dsl);
    }

    #[test]
    fn natural_canvas_obeys_print_and_pin_guards() {
        let mut spec = input();
        let cat = Catalogue::builtin();
        let config = "[[natural]]\nscale=1.6\nnote_ratio=1.0\nwrap_em=90.0\nspacing=0.7";
        let p = Policy::parse(config).unwrap();
        assert!(Policy::parse(&config.replace("0.7", "0.01")).is_err());
        let run = |s: FlowSpec, p: &Policy| column(s, &cat, None, 150., 350., p).unwrap();
        let (base, control) = run(spec.clone(), &Policy::default());
        let (better, fig) = run(spec.clone(), &p);
        assert!(measured(&better, &fig, 150.).0 >= measured(&base, &control, 150.).0);
        assert_eq!(better.dsl, spec.dsl);
        spec.frame = Some([270., 180.]);
        assert_eq!(run(spec.clone(), &p).0.to_value(), spec.to_value());
    }
    #[test]
    fn print_trials_are_monotone_and_respect_pins() {
        let cat = Catalogue::builtin();
        let mut spec = input();
        let fit = |s: FlowSpec, p: &Policy| column(s, &cat, None, 200., 400., p).unwrap();
        let (control, base) = fit(spec.clone(), &Policy::default());
        let (s, fig) = fit(spec.clone(), &policy());
        assert_eq!(s.dsl, spec.dsl);
        assert!(measured(&s, &fig, 200.).0 >= measured(&control, &base, 200.).0);
        assert!(measured(&s, &fig, 200.).1 <= 400.);
        assert_eq!(complexity(&base), complexity(&fig));
        spec.place.insert("x".into(), [10., 20.]);
        assert_eq!(fit(spec.clone(), &policy()).0.to_value(), spec.to_value());
    }
}
