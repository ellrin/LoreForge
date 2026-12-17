//! Local direction trials for new, forward-only diagrams. A panel can turn
//! downward or keep one row. Do not reorder nodes or change links.
use crate::{
    Figure, Graph,
    figure::{Catalogue, FlowSpec, render},
    fit, story,
    text::NoMath,
};
use std::path::Path;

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
fn choices(g: &Graph, f: &Figure) -> Vec<Graph> {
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
        out.push(flat);
        let mut vertical = g.clone();
        vertical.panels[i].dir = "down".into();
        out.push(vertical);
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
    min_pt: f64,
    max_height: Option<f64>,
) -> Option<(FlowSpec, Figure, Graph)> {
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
    let choices = choices(&raw, fig);
    if choices.is_empty() {
        return None;
    }
    let policy = fit::Policy::read(dir).ok()?;
    let print = |s: &FlowSpec| {
        let (picked, f) = fit::column(s.clone(), cat, notation, width, max_height, &policy).ok()?;
        let (g, _, _) = picked.prepare(cat, picked.frame_rect()).ok()?;
        Score::read(&picked, &g, &f, width)
    };
    let preview = Score::read(spec, graph, fig, width)?;
    let mut paper = None;
    let mut selected = None;
    let mut rank = None;
    for candidate in choices {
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
        if !new.safe(preview, min_pt, max_height) || new.key() >= preview.key() {
            continue;
        }
        let old = match paper {
            Some(v) => v,
            None => {
                let v = print(spec)?;
                paper = Some(v);
                v
            }
        };
        let Some(printed) = print(&s) else { continue };
        if !printed.safe(old, min_pt, max_height) || printed.key() >= old.key() {
            continue;
        }
        let key = (printed.key(), new.key());
        if rank.is_none_or(|v| key < v) {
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
