//! Local direction trials for new, forward-only diagrams. Try a single
//! panel first, then optionally cooperating panels in the same workflow.
//! Do not reorder nodes or change links.
use crate::{
    Figure, Graph,
    figure::{Catalogue, FlowSpec, render},
    fit, story,
    text::NoMath,
};
use std::path::Path;

/// Test the actual wrapped lines on a proposed plain shape. Font substitution
/// can consume the padding even when the estimated text still fits. Images,
/// composite modules, free text and equations have their own layout rules.
fn label_room(f: &Figure, limit: Option<f64>) -> bool {
    let Some(ratio) = limit else { return true };
    if !(ratio > 0. && ratio <= 1.) {
        return false;
    }
    for obj in f.objects() {
        let lore_canvas::Kind::Shape(shape) = &obj.kind else {
            continue;
        };
        let Some(body) = &shape.text else { continue };
        if obj.hidden || shape.equation || !f.built.node_ids.values().any(|&id| id == obj.id) {
            continue;
        }
        let available = obj.frame.w as f64 / crate::modules::EMU_PT * ratio;
        for line in &body.paras {
            if line.runs.iter().any(|r| r.kind == "math" || r.kind == "br") {
                continue;
            }
            let used: f64 = line
                .runs
                .iter()
                .map(|r| crate::text::width(&r.text, r.look.size))
                .sum();
            if used > available {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Copy, Debug)]
struct Score {
    back: usize,
    cross: usize,
    bends: usize,
    forced: usize,
    warnings: usize,
    faults: u64,
    pt: f64,
    height: f64,
    starts: usize,
}
impl Score {
    fn read(spec: &FlowSpec, g: &Graph, f: &Figure, width: f64) -> Option<Self> {
        let (pt, height) = fit::measured(spec, f, width);
        if !pt.is_finite() || !height.is_finite() || pt <= 0. {
            return None;
        }
        let (forced, cross, bends) = fit::complexity(f);
        let q = crate::web::quality_report(f, g, spec.page.as_ref());
        Some(Self {
            back: story::returns(g, &f.layout).len(),
            starts: story::review(g, g, &f.layout)
                .findings
                .iter()
                .filter(|x| x.code == "precedence")
                .count(),
            cross,
            bends,
            forced,
            pt,
            height,
            warnings: f.built.warnings.len(),
            faults: q["issues"].as_u64()?,
        })
    }
    fn safe(self, old: Self, floor: f64, max_height: f64) -> bool {
        self.back <= old.back
            && self.starts <= old.starts
            && self.cross <= old.cross
            && self.bends <= old.bends
            && self.forced <= old.forced
            && self.warnings <= old.warnings
            && self.faults <= old.faults
            && self.pt + 1e-6 >= old.pt.min(floor)
            && self.height <= max_height.max(old.height) + 1e-6
    }
    fn key(self) -> (usize, usize, usize, usize) {
        (self.back, self.starts, self.cross, self.bends)
    }
}
// A second turn may be needed for two panels feeding the same join.
// Only consider a small connected workflow, never an unrelated comparison.
fn joint_choices(g: &Graph, free: &[usize]) -> Vec<Graph> {
    if free.len() < 2 || g.panels.len() > 4 || !g.align.is_empty() {
        return vec![];
    }
    let mut connected = std::collections::BTreeSet::from([g.panels[free[0]].id.as_str()]);
    let links: Vec<_> = g
        .edges
        .iter()
        .filter(|e| e.kind.is_flow() || e.kind == crate::EdgeKind::Cross)
        .filter_map(|e| {
            Some((
                g.node(&e.from)?.panel.as_str(),
                g.node(&e.to)?.panel.as_str(),
            ))
        })
        .filter(|(a, b)| !a.is_empty() && !b.is_empty() && a != b)
        .collect();
    for _ in 1..g.panels.len() {
        for &(a, b) in &links {
            if connected.contains(a) || connected.contains(b) {
                connected.extend([a, b]);
            }
        }
    }
    if connected.len() != g.panels.len() {
        return vec![];
    }
    let mut out = Vec::new();
    for (j, &one) in free.iter().enumerate() {
        for &two in &free[..j] {
            let mut v = g.clone();
            for i in [one, two] {
                v.panels[i].dir = "down".into();
            }
            out.push(v);
        }
    }
    if free.len() == 3 && free.len() == g.panels.len() {
        let mut v = g.clone();
        for p in &mut v.panels {
            p.dir = "down".into();
        }
        out.push(v);
    }
    out
}

fn choices(g: &Graph, f: &Figure, joint: bool) -> Vec<(Graph, bool)> {
    if !g.regions.is_empty()
        || g.nodes
            .iter()
            .any(|n| n.num("lane").is_some() || n.num("col").is_some())
        || g.edges.iter().any(|e| {
            e.curve
                || !e.from_side.is_empty()
                || !e.to_side.is_empty()
                || !e.off.is_empty()
                || matches!(e.kind, crate::EdgeKind::Repeat | crate::EdgeKind::Feedback)
        })
    {
        return vec![];
    }
    let mut ids = Vec::new();
    for (a, _) in story::returns(g, &f.layout) {
        let id = &g.nodes[a].panel;
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    if fit::complexity(f).1 > 0 {
        for p in &g.panels {
            if !ids.contains(&p.id) {
                ids.push(p.id.clone());
            }
        }
    }
    let mut out = Vec::new();
    let mut free = Vec::new();
    for id in ids.iter().take(4) {
        let Some(i) = g
            .panels
            .iter()
            .position(|p| p.id == *id && p.dir.is_empty() && !p.bare)
        else {
            continue;
        };
        let Some(n) = g.nodes.iter().position(|n| n.panel == *id) else {
            continue;
        };
        let mut flat = g.clone();
        flat.nodes[n]
            .params
            .insert("unfold".into(), serde_json::json!(true));
        out.push((flat, false));
        free.push(i);
        let mut vertical = g.clone();
        vertical.panels[i].dir = "down".into();
        out.push((vertical, false));
    }
    if joint {
        out.extend(joint_choices(g, &free).into_iter().map(|v| (v, true)));
    }
    out
}
pub(crate) fn trial(
    spec: &FlowSpec,
    graph: &Graph,
    fig: &Figure,
    cat: &Catalogue,
    notation: Option<&lore_notation::Notation>,
    dir: Option<&Path>,
    options: &crate::indexed::Settings,
    max_height: Option<f64>,
) -> Option<(FlowSpec, Figure, Graph)> {
    let min_pt = options.direction_min_pt?;
    let page = spec.page.as_ref()?;
    let width = page.width_pt;
    let max_height = max_height.unwrap_or(f64::MAX);
    if !min_pt.is_finite()
        || min_pt <= 0.
        || !width.is_finite()
        || width <= 0.
        || !max_height.is_finite()
        || max_height <= 0.
        || !page.arrangement.is_empty()
        || !spec.dirs.is_empty()
        || !spec.place.is_empty()
        || !spec.ends.is_empty()
        || !spec.layout.is_empty()
        || spec.frame.is_some()
        || spec.timeline.is_some()
    {
        return None;
    }
    let raw = spec.graph(&cat.library).ok()?;
    let choices = choices(&raw, fig, options.joint_panels);
    if choices.is_empty() {
        return None;
    }
    let policy = fit::Policy::read(dir).ok()?;
    let print = |s: &FlowSpec, candidate: bool| {
        let (picked, f) = fit::column(s.clone(), cat, notation, width, max_height, &policy).ok()?;
        if candidate && !label_room(&f, options.direction_label_ratio) {
            return None;
        }
        let (g, _, _) = picked.prepare(cat, picked.frame_rect()).ok()?;
        Score::read(&picked, &g, &f, width)
    };
    let preview = Score::read(spec, graph, fig, width)?;
    let mut paper = None;
    let mut selected = None;
    let mut rank = None;
    let mut single = false;
    for (candidate, joint) in choices {
        if joint && single {
            break;
        }
        let s = FlowSpec {
            dsl: crate::dsl::to_dsl(&candidate),
            ..spec.clone()
        };
        if s.graph(&cat.library).ok().as_ref() != Some(&candidate) {
            continue;
        }
        let Ok((f, g)) = render(&s, cat, notation, &NoMath, s.frame_rect(), 2) else {
            continue;
        };
        let Some(new) = Score::read(&s, &g, &f, width) else {
            continue;
        };
        if !new.safe(preview, min_pt, max_height)
            || new.key() >= preview.key()
            || !label_room(&f, options.direction_label_ratio)
        {
            continue;
        }
        let old = match paper {
            Some(v) => v,
            None => {
                let v = print(spec, false)?;
                paper = Some(v);
                v
            }
        };
        let Some(printed) = print(&s, true) else {
            continue;
        };
        if !printed.safe(old, min_pt, max_height) || printed.key() >= old.key() {
            continue;
        }
        let key = (printed.key(), new.key());
        if rank.is_none_or(|v| key < v) {
            single = !joint;
            rank = Some(key);
            selected = Some((s, f, g));
        }
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn label_guard_is_optional_and_scoped_to_node_shapes() {
        let spec = FlowSpec {
            dsl: "fig t\npanel p \"A very long panel title\"\nx: box \"Measurement\"\nend\n".into(),
            ..Default::default()
        };
        let (f, _) = render(
            &spec,
            &Catalogue::default(),
            None,
            &NoMath,
            spec.frame_rect(),
            2,
        )
        .unwrap();
        assert!(label_room(&f, None));
        assert!(label_room(&f, Some(1.)));
        assert!(!label_room(&f, Some(0.1)));
        assert!(!label_room(&f, Some(f64::NAN)));
        let mut without_node = f.clone();
        without_node.built.node_ids.clear();
        assert!(label_room(&without_node, Some(0.1)));
    }

    #[test]
    fn joint_trials_keep_fixed_panels_and_exclude_independent_comparisons() {
        let g = crate::dsl::parse("fig t\npanel a\nx: box \"X\"\npanel b dir=right\ny: box \"Y\"\npanel c\nz: box \"Z\"\nend\nx -> y -> z\n").unwrap();
        let variants = joint_choices(&g, &[0, 2]);
        assert_eq!(variants.len(), 1);
        assert_eq!(variants[0].nodes, g.nodes);
        assert_eq!(variants[0].edges, g.edges);
        assert_eq!(variants[0].panels[1], g.panels[1]);
        assert_eq!(variants[0].panels[2].dir, "down");
        let mut detached = g.clone();
        detached.edges[1].kind = crate::EdgeKind::Compare;
        assert!(joint_choices(&detached, &[0, 2]).is_empty());
    }

    #[test]
    fn retain_small_type_and_protect_unaffected_panels() {
        let a = Score {
            back: 2,
            starts: 0,
            cross: 2,
            bends: 4,
            forced: 0,
            warnings: 0,
            faults: 0,
            pt: 6.5,
            height: 211.,
        };
        let b = Score {
            back: 0,
            cross: 0,
            ..a
        };
        assert!(b.safe(a, 8., 400.));
        for bad in [
            Score { pt: 6.4, ..b },
            Score { forced: 1, ..b },
            Score { height: 405., ..b },
            Score { faults: 1, ..b },
            Score { warnings: 1, ..b },
            Score { starts: 1, ..b },
        ] {
            assert!(!bad.safe(a, 8., 400.));
        }
    }
}
