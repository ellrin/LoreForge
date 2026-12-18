//! Bounded print search for a newly generated, unpinned figure. This pass
//! cannot drop a panel, replace any node, or relax a contract to gain space.
use super::*;
use crate::contracts::{Report, Rules};
use crate::{dsl, look};
use std::collections::BTreeSet;

type Choice = (FlowSpec, Figure, Graph, Report);

// A visual line can survive export even though moving its source in a
// slide no longer moves the line. Compare native attachments by node ID,
// including partially attached lines, never by warning text or shape order.
fn attachments(f: &Figure) -> Vec<(&str, Option<&str>, Option<&str>)> {
    let owner = |id| f.built.node_ids.iter().find_map(|(key, &n)| (id == n).then_some(key.as_str()));
    f.objects().iter().filter_map(|o| {
        if !o.name.contains("/edge:") { return None; }
        let lore_canvas::Kind::Connector(c) = &o.kind else { return None };
        let start = c.start.as_ref().and_then(|a| owner(a.id));
        let end = c.end.as_ref().and_then(|a| owner(a.id));
        (start.is_some() || end.is_some()).then_some((o.name.as_str(), start, end))
    }).collect()
}

fn restored_link(before: &Figure, after: &Figure, graph: &Graph, edge: usize) -> bool {
    let Some(e) = graph.edges.get(edge) else { return false };
    if e.kind != crate::EdgeKind::Side || !e.from_side.is_empty() || !e.to_side.is_empty()
        || !before.routes.iter().any(|r| r.edge == edge && !r.branch && r.bends() > 3) {
        return false;
    }
    let key = format!("flow:{}/edge:{}-{}", graph.fig, e.from, e.to);
    let old = attachments(before);
    let mut new = attachments(after);
    let target = (key.as_str(), Some(e.from.as_str()), Some(e.to.as_str()));
    if old.contains(&target) || !new.contains(&target) { return false; }
    for (name, a, b) in old {
        let Some(i) = new.iter().position(|&(k, x, y)| name == k && (a.is_none() || x == a) && (b.is_none() || y == b))
        else { return false };
        new.swap_remove(i);
    }
    true
}

fn within_budget(initial: f64, next: f64, budget: f64) -> bool {
    budget > 0. && next.is_finite() && next >= 7. && next + budget + 1e-6 >= initial
}

/// A two-node receiving panel can place its independent side input
/// below the merge. Never infer this pattern from synthetic relay nodes.
fn lower_side_input(original: &Graph, trial: &mut Graph, from: &str, to: &str) -> Option<()> {
    use crate::EdgeKind::{Cross, Data, Side};
    let dst = &original.nodes[original.node_index(to)?];
    let panel = &dst.panel;
    if panel.is_empty() || original.nodes[original.node_index(from)?].panel == *panel
        || !original.align.is_empty() || !original.arrange.is_empty()
        || !original.template.is_empty()
        || !original.panels.iter().find(|p| p.id == *panel)?.dir.is_empty()
        || !original.edges.iter().any(|e| e.from == from && e.to == to && matches!(e.kind, Data | Cross))
    {
        return None;
    }
    let local = |g: &Graph| g.nodes.iter().filter(|n| n.panel == *panel).count() == 2;
    if !local(original) || !local(trial) { return None; }
    let src = &original.nodes.iter().find(|n| n.panel == *panel && n.id != to)?.id;
    if !original.edges.iter().any(|e| e.from == *src && e.to == to && e.kind == Side)
        || original.edges.iter().any(|e| e.to == *src || e.from == *src && e.to != to || e.from == to)
    {
        return None;
    }
    for g in [original, &*trial] {
        for id in [src.as_str(), to] {
            let n = &g.nodes[g.node_index(id)?];
            if n.panel != *panel || crate::contracts::rigid(n)
                || ["lane", "col", "branch_slot"].iter().any(|k| n.params.contains_key(*k))
                || g.regions.iter().any(|r| r.members.contains(&n.id))
            {
                return None;
            }
        }
    }
    for (id, row) in [(src.as_str(), 1), (to, 0)] {
        let i = trial.node_index(id)?;
        trial.nodes[i].params.insert("col".into(), json!(0));
        trial.nodes[i].params.insert("lane".into(), json!(row));
    }
    Some(())
}

pub(crate) fn two_rows(graph: &Graph, spec: &FlowSpec) -> bool {
    spec.page
        .as_ref()
        .is_some_and(|p| p.ratio[1] > 0 && p.ratio[0] > p.ratio[1] && p.arrangement.is_empty())
        && graph.panels.len() == 4
        && graph.arrange.is_empty()
        && graph.template.is_empty()
        && graph.regions.is_empty()
        && graph.nodes.iter().all(|n| {
            !n.panel.is_empty()
                && !["lane", "col", "branch_slot"]
                    .iter()
                    .any(|k| n.params.contains_key(*k))
        })
}

// Side inputs that form independent pairs can share a row with their
// destinations. Leave mixed panels and authored positions untouched.
fn paired_rows(graph: &Graph, lower: &[String]) -> Option<Graph> {
    if !graph.arrange.is_empty() || !graph.template.is_empty() {
        return None;
    }
    let mut trial = graph.clone();
    let mut changed = false;
    for panel in &mut trial.panels {
        if !lower.contains(&panel.id) || !panel.dir.is_empty() {
            continue;
        }
        let ids: BTreeSet<_> = graph
            .nodes
            .iter()
            .filter(|n| n.panel == panel.id)
            .map(|n| &n.id)
            .collect();
        if ids.is_empty()
            || graph.nodes.iter().any(|n| {
                ids.contains(&n.id)
                    && (crate::contracts::rigid(n)
                        || ["lane", "col", "branch_slot"]
                            .iter()
                            .any(|k| n.params.contains_key(*k))
                        || graph.regions.iter().any(|r| r.members.contains(&n.id)))
            })
        {
            continue;
        }
        let pairs: Vec<_> = graph
            .edges
            .iter()
            .filter(|e| ids.contains(&e.from) && ids.contains(&e.to))
            .collect();
        if pairs.len() * 2 != ids.len()
            || pairs.iter().any(|e| e.kind != crate::EdgeKind::Side)
            || pairs
                .iter()
                .flat_map(|e| [&e.from, &e.to])
                .collect::<BTreeSet<_>>()
                != ids
        {
            continue;
        }
        for (row, pair) in pairs.iter().enumerate() {
            for (col, id) in [&pair.from, &pair.to].into_iter().enumerate() {
                let node = &mut trial.nodes[graph.node_index(id)?];
                node.params.insert("col".into(), json!(col));
                node.params.insert("lane".into(), json!(row));
            }
        }
        let terminal = !graph
            .edges
            .iter()
            .any(|e| ids.contains(&e.from) && !ids.contains(&e.to));
        panel.dir = if terminal && pairs.len() > 1 {
            "left"
        } else {
            "right"
        }
        .into();
        changed = true;
    }
    changed.then_some(trial)
}

/// An explicit page arrangement is necessary here. Changing the DSL's
/// arrangement alone leaves the page renderer free to choose the same row.
pub(crate) fn draft(
    spec: &FlowSpec,
    cat: &Catalogue,
    notation: Option<&lore_notation::Notation>,
    rules: &Rules,
    policy: &Policy,
    max_height: Option<f64>,
    source: &str,
) -> Option<Choice> {
    if spec.timeline.is_some()
        || !spec.place.is_empty()
        || !spec.ends.is_empty()
        || spec.frame.is_some()
        || !spec.layout.is_empty()
        || spec.other.contains_key("composition_v1")
        || spec.other.contains_key("typeset_v1")
        || spec
            .page
            .as_ref()
            .is_some_and(|p| !p.arrangement.is_empty())
    {
        return None;
    }
    if max_height.is_some_and(|h| !h.is_finite() || h <= 0.) {
        return None;
    }
    let theme = cat.theme(&spec.theme);
    let original = spec.graph(&cat.library).ok()?;
    let mut g = rules.connect_panels(&original, &cat.library, &theme)?;
    rules.prepare(&mut g, &cat.library, &theme, source).ok()?;
    let base = FlowSpec {
        dsl: dsl::to_dsl(&g),
        ..spec.clone()
    };
    let check = |candidate: FlowSpec| -> Option<Choice> {
        let (f, gr) = render(
            &candidate,
            cat,
            notation,
            &NoMath,
            candidate.frame_rect(),
            2,
        )
        .ok()?;
        let mut report = rules.inspect(&gr, &f, &cat.library, &theme);
        rules.check_page(&mut report, &candidate, &f);
        if !report.issues.is_empty() || f.routes.iter().any(|r| r.forced) {
            return None;
        }
        if let (Some(p), Some(h)) = (&candidate.page, max_height) {
            let (pt, used) = measured(&candidate, &f, p.width_pt);
            if !pt.is_finite() || !used.is_finite() || used > h + 1e-6 {
                return None;
            }
        }
        let v = look::check(f.objects());
        let frame = look::frame_faults(&gr, &f.layout);
        if !frame.overlaps.is_empty()
            || !frame.titles.is_empty()
            || !frame.strays.is_empty()
            || !v.over_text.is_empty()
            || !v.words_cut.is_empty()
            || !v.hidden_heads.is_empty()
            || !v.loose_ends.is_empty()
            || !v.behind_block.is_empty()
        {
            return None;
        }
        Some((candidate, f, gr, report))
    };
    let refine = |mut best: Choice| {
        let bad: Vec<usize> = best
            .1
            .routes
            .iter()
            .filter(|r| r.bends() > 3)
            .map(|r| r.edge)
            .collect();
        let rank = |c: &Choice| (c.1.built.warnings.len(), complexity(&c.1));
        let mut trials = policy.port_trials;
        for &edge in &bad {
            if trials == 0 || best.1.built.warnings.is_empty() {
                break;
            }
            if !best
                .1
                .routes
                .iter()
                .any(|r| r.edge == edge && r.bends() > 3)
            {
                continue;
            }
            let Ok(ref mut trial) = best.0.graph(&cat.library) else {
                continue;
            };
            let Some(e) = trial.edges.get(edge) else {
                continue;
            };
            let (Some(a), Some(b)) = (trial.node_index(&e.from), trial.node_index(&e.to)) else {
                continue;
            };
            if e.curve
                || !e.off.is_empty()
                || !matches!(
                    e.kind,
                    crate::EdgeKind::Data | crate::EdgeKind::Cross | crate::EdgeKind::Stage
                )
            {
                continue;
            }
            let (start, end) = (&best.1.layout.nodes[a], &best.1.layout.nodes[b]);
            let (x, y) = (
                end.rect.cx() - start.rect.cx(),
                end.rect.cy() - start.rect.cy(),
            );
            let (out, incoming) = if x >= 0. {
                ("right", "left")
            } else {
                ("left", "right")
            };
            let (vertical, reverse) = if y >= 0. {
                ("bottom", "top")
            } else {
                ("top", "bottom")
            };
            let mut next = None;
            for (from, to) in [
                (vertical, reverse),
                (out, reverse),
                (vertical, incoming),
                (out, incoming),
                ("bottom", "bottom"),
                ("top", "top"),
            ] {
                if trials == 0 {
                    break;
                }
                if (crate::contracts::rigid(&trial.nodes[a]) && from != trial.port_side(&trial.nodes[a], false))
                    || (crate::contracts::rigid(&trial.nodes[b]) && to != trial.port_side(&trial.nodes[b], true))
                {
                    continue;
                }
                let e = &mut trial.edges[edge];
                if e.from_side == from && e.to_side == to {
                    continue;
                }
                e.from_side = from.to_owned();
                e.to_side = to.to_owned();
                trials -= 1;
                let candidate = FlowSpec {
                    dsl: dsl::to_dsl(trial),
                    ..best.0.clone()
                };
                if let Some(ok) = check(candidate)
                    && rank(&ok) < rank(&best)
                    && next.as_ref().is_none_or(|n| rank(&ok) < rank(n))
                {
                    next = Some(ok);
                }
            }
            if let Some(n) = next {
                best = n
            }
        }
        // A side input above its receiving node can occupy the only
        // approach from the previous row. Try one local inversion within
        // the remaining budget, retaining all edges and published text.
        for edge in bad {
            if trials == 0 || best.1.built.warnings.is_empty() { break; }
            if best.0.other.contains_key("auto_ports_v1") || !best.1.routes.iter().any(|r| r.edge == edge && r.bends() > 3) { continue; }
            let Some(e) = best.2.edges.get(edge) else { continue };
            let (Some(a), Some(b)) = (best.2.node_index(&e.from), best.2.node_index(&e.to)) else { continue };
            if best.1.layout.nodes[a].rect.bottom() >= best.1.layout.nodes[b].rect.y { continue; }
            let Ok(mut trial) = best.0.graph(&cat.library) else { continue };
            if lower_side_input(&original, &mut trial, &e.from, &e.to).is_none() { continue; }
            let mut candidate = best.0.clone();
            candidate.dsl = dsl::to_dsl(&trial);
            trials -= 1;
            if let Some(next) = check(candidate) {
                let (w, (a, b, c)) = rank(&next);
                let (warnings, (forced, cross, bends)) = rank(&best);
                let width = best.0.page.as_ref().map_or(1., |p| p.width_pt);
                if w < warnings && a <= forced && b <= cross && c <= bends
                    && measured(&next.0, &next.1, width).0 + 1e-6 >= measured(&best.0, &best.1, width).0
                {
                    best = next;
                }
            }
        }
        // A short secondary route can cross an unrelated row even when
        // the router reports no warnings. Share the remaining trial budget
        // and validate the actual printed candidate before adopting a port.
        if trials > 0 && complexity(&best.1).1 > 0 {
            let keys = crate::route::edge_keys(&best.2);
            let width = best.0.page.as_ref().map_or(1., |p| p.width_pt);
            let initial_pt = measured(&best.0, &best.1, width).0;
            for (edge, pair) in port_choices(&best.2, &best.1) {
                if trials == 0 || complexity(&best.1).1 == 0 {
                    break;
                }
                if best.2.edges[edge].kind != crate::EdgeKind::Side {
                    continue;
                }
                let mut candidate = best.0.clone();
                let map = candidate.other.entry("auto_ports_v1".to_string()).or_insert_with(|| json!({}));
                if !map.is_object() || map.get(&keys[edge]).is_some() {
                    continue;
                }
                map[&keys[edge]] = json!(pair);
                trials -= 1;
                if let Some(next) = check(candidate) {
                    let (w, (a, b, c)) = rank(&next);
                    let (warnings, (forced, cross, bends)) = rank(&best);
                    let pt = measured(&next.0, &next.1, width).0;
                    if w <= warnings && a <= forced && b < cross && c <= bends
                        && (pt + 1e-6 >= measured(&best.0, &best.1, width).0
                            || (w < warnings && best.0.page.is_some()
                                && within_budget(initial_pt, pt, policy.attachment_budget_pt)
                                && restored_link(&best.1, &next.1, &best.2, edge)))
                    {
                        best = next;
                    }
                }
            }
        }
        best
    };
    let control = check(base.clone());
    if !two_rows(&g, &base) {
        if let Some(ok) = control {
            return Some(refine(ok));
        }
    }
    let page = base.page.as_ref()?;
    if page.width_pt <= 0. || !page.width_pt.is_finite() {
        return None;
    }
    let mut order = if g.arrange.is_empty() {
        g.panels.iter().map(|p| p.id.clone()).collect::<Vec<_>>()
    } else {
        g.arrange.iter().flatten().cloned().collect::<Vec<_>>()
    };
    if g.nodes.iter().any(|n| n.panel.is_empty()) && !order.iter().any(|p| p == "_") {
        order.push("_".into());
    }
    for p in &g.panels {
        if !order.contains(&p.id) {
            order.push(p.id.clone())
        }
    }
    if order.is_empty() || order.len() != order.iter().collect::<BTreeSet<_>>().len() {
        return None;
    }
    let mut plans = Vec::new();
    let root = (order.len() as f64).sqrt().ceil() as usize;
    for cols in [root, 1, root + 1, order.len()] {
        let arrangement = order
            .chunks(cols)
            .map(|row| row.join(" "))
            .collect::<Vec<_>>()
            .join(" / ");
        if !plans.contains(&arrangement) {
            plans.push(arrangement);
        }
    }
    // For 3 panels, also consider 1-over-2 (`p1 / p2 p3`) so a compact input panel
    // can sit alone while two heavier downstream panels share the lower row (or vice versa).
    if order.len() == 3 {
        let alt = format!("{} / {} {}", order[0], order[1], order[2]);
        if !plans.contains(&alt) {
            plans.push(alt);
        }
    }
    let mut best = None;
    let limit = max_height
        .filter(|h| h.is_finite() && *h > 0.)
        .map(|h| [100, (100. * h / page.width_pt).floor().min(200.) as u32])
        .unwrap_or([3, 4]);
    let mut seen = BTreeSet::new();
    let wide = two_rows(&g, &base);
    let preferred = if wide { page.ratio } else { limit };
    for ratio in [preferred, limit, [1, 1], [3, 4], [4, 3], page.ratio] {
        if !seen.insert(ratio) {
            continue;
        }
        if ratio[0] == 0
            || ratio[1] == 0
            || max_height
                .is_some_and(|h| page.width_pt * ratio[1] as f64 / ratio[0] as f64 > h + 1e-6)
        {
            continue;
        }
        for arrangement in &plans {
            // A valid original beats any other fallback ratio or grid.
            let compact = wide && ratio == preferred && arrangement == &plans[0];
            if !compact {
                if let Some(ok) = control {
                    return Some(refine(ok));
                }
            }
            let pairs = if compact {
                paired_rows(&g, &order[2..])
            } else {
                None
            };
            for g in pairs.iter().chain(std::iter::once(&g)) {
                let mut trial = base.clone();
                trial.dsl = dsl::to_dsl(g);
                let p = trial.page.as_mut()?;
                p.arrangement = arrangement.clone();
                p.ratio = ratio;
                // Stop at the first grid with a valid print trial. A local policy
                // supplies all type sizes, spacings, and wrap thresholds.
                if compact {
                    let aspect = ratio[0] as f64 / ratio[1] as f64;
                    // print_bounds adds the vertical bleed to the plate.
                    // Reserve the same proportion horizontally in the editor.
                    let h = trial.frame_rect().w / aspect;
                    trial.frame = Some([(h + 2. * crate::figure::PRINT_BLEED) * aspect, h]);
                }
                for variant in std::iter::once(None)
                    .chain(policy.trials.iter().chain(policy.refine.iter()).map(Some))
                {
                    if let Some(v) = variant {
                        let mut plan = v.resolve(g, &theme);
                        if compact {
                            plan["compact_rows"] = json!(true);
                        }
                        trial.other.insert("typeset_v1".into(), plan);
                    }
                    if let Some(ok) = check(trial.clone()) {
                        let score = (ok.1.built.warnings.len(), complexity(&ok.1));
                        let size = measured(&ok.0, &ok.1, page.width_pt).0;
                        if best.as_ref().is_none_or(|(cost, pt, _)| {
                            score < *cost || score == *cost && size > *pt
                        }) {
                            best = Some((score, size, ok))
                        }
                    }
                }
            }
            if let Some((_, _, ok)) = best {
                return Some(refine(ok));
            }
        }
    }
    control.map(refine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rigid_models_allow_panel_grid_but_not_rearranging_authored_lanes() {
        let text = "fig x\npanel a \"A\"\nx: image \"Input\"\ny: unet \"Function\"\nz: box \"Output\"\nend\npanel b \"B\"\nb1: box \"B\"\nend\npanel c \"C\"\nc1: box \"C\"\nend\npanel d \"D\"\nd1: box \"D\"\nend\nx -> y\ny -> z\nz -> b1\nb1 -> c1\nc1 -> d1";
        let g = dsl::parse(text).unwrap();
        let mut spec = FlowSpec::from_value(json!({"page":{"width_pt":360,"ratio":[16,8]}})).unwrap();
        assert!(crate::contracts::rigid(&g.nodes[1]));
        assert!(two_rows(&g, &spec));
        let mut pinned = g.clone();
        pinned.nodes[1].params.insert("lane".into(), json!(1));
        assert!(!two_rows(&pinned, &spec));
        spec.page.as_mut().unwrap().arrangement = "a / b / c / d".into();
        assert!(!two_rows(&g, &spec));
        spec.page.as_mut().unwrap().arrangement.clear();
        spec.page.as_mut().unwrap().ratio = [16, 7];
        assert!(two_rows(&g, &spec));
        spec.page.as_mut().unwrap().ratio = [7, 16];
        assert!(!two_rows(&g, &spec));
    }

    #[test]
    fn paired_inputs_keep_their_arrows_and_leave_manual_or_mixed_panels_alone() {
        let text = "fig x\npanel a \"First\"\ns: box \"First\"\nend\npanel b \"Second\"\nx: image \"A\"\ny: box \"B\"\nu: image \"C\"\nv: box \"D\"\nend\ns -> y\ns -> v\nx -> y : side\nu -> v : side";
        let g = dsl::parse(text).unwrap();
        let ids = ["b".into()];
        let t = paired_rows(&g, &ids).unwrap();
        assert_eq!(t.edges, g.edges);
        assert_eq!(t.panels[1].dir, "left");
        assert_eq!(t.nodes[1].num("col"), Some(0.));
        assert_eq!(t.nodes[2].num("col"), Some(1.));
        assert_eq!(t.nodes[3].num("lane"), Some(1.));
        assert_eq!(t.nodes[4].num("lane"), Some(1.));
        for protected in [text.replace("image \"A\"", "image \"A\" lane=2"),
            text.replace("Second\"", "Second\" dir=right"), text.replace(": side", ": data"),
            text.replace("u -> v", "u -> y")] {
            assert!(paired_rows(&dsl::parse(&protected).unwrap(), &ids).is_none());
        }
    }

    #[test]
    fn only_an_independent_unpinned_pair_can_yield_the_upper_inlet() {
        let src = "fig x\npanel a \"A\"\nx: box \"Source\"\nend\npanel b \"B\"\ny: image \"Other\"\nz: box \"Result\"\nend\nx -> z\ny -> z : side";
        let g = dsl::parse(src).unwrap();
        let mut t = g.clone();
        assert!(lower_side_input(&g, &mut t, "x", "z").is_some());
        assert_eq!(t.edges, g.edges);
        assert_eq!(t.nodes[1].num("lane"), Some(1.));
        assert_eq!(t.nodes[2].num("lane"), Some(0.));
        assert!(lower_side_input(&g, &mut t, "x", "z").is_none());
        for text in [src.replace("Other\"", "Other\" col=1"), src.replace(": side", ": data"),
            src.replace("y: image", "w: box \"Third\"\ny: image"), format!("{src}\nx -> y")] {
            let pinned = dsl::parse(&text).unwrap();
            let mut same = pinned.clone();
            assert!(lower_side_input(&pinned, &mut same, "x", "z").is_none());
            assert_eq!(same, pinned);
        }
    }

    #[test]
    fn a_shorter_side_route_must_restore_the_correct_nodes_and_preserve_other_attachments() {
        let s = FlowSpec {
            lore_flow: 1,
            dsl: "fig t\nx: box \"Source\"\ny: box \"Auxiliary\"\nz: box \"Output\"\nx -> z\ny -> z : side".into(),
            ..Default::default()
        };
        let draw = || render(&s, &Catalogue::builtin(), None, &NoMath, s.frame_rect(), 2).unwrap();
        let (mut old, g) = draw();
        let (mut new, _) = draw();
        let id = g.edges.iter().position(|e| e.from == "y").unwrap();
        let r = old.routes.iter_mut().find(|r| r.edge == id).unwrap();
        r.points.resize(6, (1., 2.));
        old.built.objects.retain(|o| !o.name.ends_with("/edge:y-z"));
        assert!(restored_link(&old, &new, &g, id));
        assert!(!restored_link(&new, &old, &g, id));
        let mut pinned = g.clone();
        pinned.edges[id].to_side = "left".into();
        assert!(!restored_link(&old, &new, &pinned, id));
        let mut wrong = draw().0;
        wrong.built.node_ids.remove("y");
        assert!(!restored_link(&old, &wrong, &g, id));
        new.built.objects.retain(|o| !o.name.ends_with("/edge:x-z"));
        assert!(!restored_link(&old, &new, &g, id));
    }

    #[test]
    fn connector_allowance_is_opt_in_and_cannot_compound_or_cross_the_print_floor() {
        let d = Policy::parse("").unwrap();
        assert!(!within_budget(8., 7.99, d.attachment_budget_pt));
        for bad in ["-1", "nan", "inf", "1.0"] {
            assert!(Policy::parse(&format!("attachment_budget_pt = {bad}")).is_err());
        }
        let b = Policy::parse("attachment_budget_pt = 0.2").unwrap().attachment_budget_pt;
        assert!(within_budget(8., 7.8, b));
        assert!(!within_budget(8., 7.79, b));
        assert!(!within_budget(7.1, 6.99, b));
        assert!(!within_budget(8., f64::NAN, b));
    }

    fn sample() -> FlowSpec {
        FlowSpec {
            lore_flow: 1,
            dsl: "fig sample\npanel a \"First\"\nx: image \"Source\"\ne: encoder \"Encode\"\nx -> e\nend\npanel b \"Second\"\nd: decoder \"Decode\"\ny: image \"Result\"\nd -> y\nend\ne -> d : cross \"Latent\"".into(),
            ..Default::default()
        }
    }

    fn try_spec(s: &FlowSpec, h: f64) -> Option<Choice> {
        draft(
            s,
            &Catalogue::builtin(),
            None,
            &Rules::default(),
            &Policy::default(),
            Some(h),
            "",
        )
    }

    #[test]
    fn every_panel_can_retain_its_own_function_and_boundary() {
        let spec = sample();
        let (saved, fig, g, report) = try_spec(&spec, 500.).unwrap();
        assert!(report.issues.is_empty());
        assert!(fig.routes.iter().all(|r| !r.forced));
        assert_eq!(g.panels.len(), 2);
        assert_eq!(g.nodes.len(), 6);
        assert!(saved.dsl.contains("Latent"));
        // A cross-panel transfer keeps its own edge caption. Both ports
        // name the producer so that adding destinations cannot stale a list.
        let cross = g.edges.iter().find(|e| e.label == "Latent").unwrap();
        let output = &g.nodes[g.node_index(&cross.from).unwrap()];
        let input = &g.nodes[g.node_index(&cross.to).unwrap()];
        assert_eq!((&*output.panel, &*input.panel), ("a", "b"));
        assert_eq!(output.label, "First output");
        assert_eq!(input.label, output.label);
        let mut renamed = sample();
        renamed.dsl = renamed.dsl.replace("Second", "Later");
        let (_, _, next, _) = try_spec(&renamed, 500.).unwrap();
        assert_eq!(next.nodes.iter().filter(|n| n.label == output.label).count(), 2);
        let again = FlowSpec::from_value(saved.to_value()).unwrap();
        assert_eq!(again.dsl, saved.dsl);
        let (_, _, g2, _) = try_spec(&again, 500.).unwrap();
        assert_eq!(g2, g);
    }

    #[test]
    fn rejects_incomplete_pinned_or_unprintable_inputs() {
        let mut spec = sample();
        assert!(try_spec(&spec, f64::NAN).is_none());
        spec.page = Some(crate::figure::PageSpec {
            width_pt: 320.,
            ratio: [1, 1],
            arrangement: String::new(),
        });
        assert!(try_spec(&spec, 1.).is_none());
        spec.page.as_mut().unwrap().arrangement = "a / b".into();
        assert!(try_spec(&spec, 700.).is_none());
        spec.page = None;
        spec.frame = Some([400., 300.]);
        assert!(try_spec(&spec, 700.).is_none());
        spec.frame = None;
        spec.dsl = "fig x\na: image\nb: encoder\na -> b".into();
        assert!(try_spec(&spec, 700.).is_none());
    }
}
