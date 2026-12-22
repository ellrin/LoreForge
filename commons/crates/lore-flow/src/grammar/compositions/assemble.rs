//! Combine measured local layouts when a new graph specifies its own grid.
//! Only geometry is transferred. Cross-panel arrows are still routed by the
//! destination graph, including when both ends have changed position.
use super::*;
use crate::{
    figure::EdgeEnds,
    route::{Side, sides_of},
};

#[derive(Deserialize)]
struct Part {
    panels: BTreeMap<String, [f64; 4]>,
    slots: BTreeMap<String, [f64; 2]>,
    routes: BTreeMap<String, EdgeEnds>,
    regions: BTreeMap<String, [f64; 4]>,
}

fn translate(ends: &mut EdgeEnds, dx: f64, dy: f64, rect: [f64; 4]) -> Option<()> {
    if ends.turns.is_empty() {
        return Some(());
    }
    let sites = sides_of(ends.from?);
    let &[(side, _)] = sites.as_slice() else {
        return None;
    };
    let first_x = matches!(side, Side::Left | Side::Right);
    for (i, t) in ends.turns.iter_mut().enumerate() {
        let x = first_x ^ (i % 2 != 0);
        let j = usize::from(!x);
        if !(rect[j]..=rect[j] + rect[j + 2]).contains(t) {
            return None;
        }
        *t += if x { dx } else { dy };
    }
    Some(())
}

// Distinguish repeated modules by successive upstream and downstream
// neighbourhoods. A partition that stops splitting still contains twins;
// names, order of declaration and private captions cannot resolve them.
fn unambiguous(shape: &Pattern) -> bool {
    let mut ids = BTreeMap::new();
    let mut colors = Vec::new();
    for slot in &shape.slots {
        let id = ids.len();
        colors.push(*ids.entry(&slot.signature).or_insert(id));
    }
    let mut count = ids.len();
    while count < colors.len() {
        let mut links = vec![Vec::new(); colors.len()];
        for (a, b, kind) in &shape.edges {
            links[*a].push((false, kind, colors[*b]));
            links[*b].push((true, kind, colors[*a]));
        }
        let mut split = BTreeMap::new();
        for (color, mut neighbours) in colors.iter_mut().zip(links) {
            neighbours.sort();
            let id = split.len();
            *color = *split.entry((*color, neighbours)).or_insert(id);
        }
        if split.len() == count {
            return false;
        }
        count = split.len();
    }
    true
}

impl Grammar {
    fn sample_panel(&self, g: &Graph, ids: &[usize]) -> Option<Part> {
        let graph = local_graph(g, ids);
        let incoming = describe(g, ids);
        // Do not guess which of two interchangeable twins gets a named port.
        if !unambiguous(&incoming) {
            return None;
        }
        let mut plan = None;
        for source in self
            .layouts
            .iter()
            .filter(|r| r.panels.len() == 1 && r.graph.slots.len() == ids.len())
        {
            let mut sample = source.clone();
            for (i, input, kind, module) in &source.boundary {
                sample.graph.slots.get_mut(*i)?.signature.links.push((
                    *input,
                    kind.clone(),
                    module.clone(),
                    false,
                ));
            }
            for s in &mut sample.graph.slots {
                s.signature.links.sort()
            }
            let Some(value) = sample.project(&graph, &incoming) else {
                continue;
            };
            if plan.as_ref().is_some_and(|first| first != &value) {
                return None;
            }
            plan = Some(value);
        }
        serde_json::from_value(plan?).ok()
    }

    pub(super) fn assemble(&self, g: &Graph, theme: &crate::Theme) -> Option<Value> {
        if g.panels.len() < 2 || g.arrange.is_empty() || g.arrange.iter().any(Vec::is_empty) {
            return None;
        }
        let mut parts = BTreeMap::new();
        for ids in groups(g) {
            let id = &g.nodes[*ids.first()?].panel;
            parts.insert(id, self.sample_panel(g, &ids)?);
        }
        if parts.len() != g.panels.len() {
            return None;
        }
        let gap = theme.space.panel_gap;
        let mut panels = BTreeMap::new();
        let mut slots = BTreeMap::new();
        let mut regions = BTreeMap::new();
        let mut routes = BTreeMap::new();
        let mut top = 0.;
        let widths = g
            .arrange
            .iter()
            .map(|row| {
                let mut w = gap * row.len().saturating_sub(1) as f64;
                for id in row {
                    w += parts.get(id)?.panels.get(id)?[2];
                }
                Some(w)
            })
            .collect::<Option<Vec<_>>>()?;
        let widest = widths.iter().copied().fold(0_f64, f64::max);
        for (row, width) in g.arrange.iter().zip(widths) {
            let mut left = (widest - width) / 2.;
            let mut height = 0_f64;
            for id in row {
                let mut part = parts.remove(id)?;
                let bounds = *part.panels.get(id)?;
                let [x, y, w, h] = bounds;
                // A source with exterior captions can now have a heading
                // inside its frame. Preserve distances between all data
                // anchors by translating the content as a unit.
                let panel = g.panels.iter().find(|p| p.id == *id)?;
                let at = panel.title_at.as_str();
                let band = theme.title_size() * 1.3 + theme.space.pad;
                let has_title = !panel.bare && !panel.title.is_empty() && at != "none";
                let above = has_title
                    && (at == "above"
                        || (at.is_empty() && theme.panel.title.starts_with("outside")));
                let below = has_title && at == "below";
                let inset = if has_title && !above && !below {
                    band
                } else {
                    0.
                };
                let outside = if above || below { band } else { 0. };
                let y0 = top + if above { band } else { 0. };
                let (dx, dy) = (left - x, y0 + inset - y);
                for point in part.slots.values_mut() {
                    point[1] = (point[1] * h + inset) / (h + inset);
                }
                panels.insert(id, [left, y0, w, h + inset]);
                slots.append(&mut part.slots);
                for (key, [rx, ry, rw, rh]) in part.regions {
                    regions.insert(key, [rx + dx, ry + dy, rw, rh]);
                }
                for (key, mut ends) in part.routes {
                    // An ambiguous corner does not determine the axis of
                    // the first turn. Release the bend but keep the sockets.
                    if translate(&mut ends, dx, dy, bounds).is_none() {
                        ends.turns.clear()
                    }
                    routes.insert(key, ends);
                }
                height = height.max(h + inset + outside);
                left += w + gap;
            }
            top += height + gap;
        }
        if !parts.is_empty() || slots.len() != g.nodes.len() || regions.len() != g.regions.len() {
            return None;
        }
        let plan = json!({"panels":panels,"slots":slots,"regions":regions,"routes":routes});
        Composition::read(&plan).ok().map(|_| plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        NoMath,
        dsl::parse,
        figure::{Catalogue, render},
    };

    #[test]
    fn new_neighbours_must_use_the_same_boundary_sockets() {
        let old=parse("fig old\npanel a\nx: image \"A\"\ny: box \"B\"\nx -> y\nend\npanel b\nu: box \"C\"\nv: loss \"D\"\nu -> v\nend\ny -> u : cross").unwrap();
        let mut s = FlowSpec::default();
        s.other.insert("composition_v1".into(),json!({"panels":{"a":[0,0,260,120],"b":[290,0,265,120]},"slots":{"x":[0.25,0.5],"y":[0.75,0.5],"u":[0.25,0.5],"v":[0.75,0.5]}}));
        let mut book = Grammar::default();
        book.learn_figure(&old, &s);
        // Only the panel samples remain. Changing the boundary is no
        // longer allowed even though both internal chains still match.
        book.layouts.retain(|r| r.panels.len() == 1);
        let mut g = old;
        g.arrange = vec![vec!["a".into()], vec!["b".into()]];
        let blank = FlowSpec::default();
        assert!(book.composition_for(&g, &blank).is_some());
        g.edges.pop();
        assert!(book.composition_for(&g, &blank).is_none());
    }

    #[test]
    fn names_cannot_disambiguate_twins_but_a_directed_chain_can() {
        let fork =
            parse("fig test\na: image \"Source\"\nb: box \"One\"\nc: box \"Two\"\na -> b\na -> c")
                .unwrap();
        assert!(!unambiguous(&describe(&fork, &[0, 1, 2])));
        let chain=parse("fig test\na: box \"A\"\nb: box \"B\"\nc: box \"C\"\nd: box \"D\"\ne: box \"E\"\na -> b -> c -> d -> e").unwrap();
        assert!(unambiguous(&describe(&chain, &[0, 1, 2, 3, 4])));
    }
    #[test]
    fn combines_unseen_rows_and_rebases_inner_frames_and_turns() {
        let mut book = Grammar::default();
        for (src, plan) in [
            (
                "fig one\npanel p\na: image \"A\"\nb: box \"B\"\na -> b\nend",
                json!({"panels":{"p":[150,30,300,180]},"slots":{"a":[0.25,0.5],"b":[0.75,0.5]}}),
            ),
            (
                "fig two\npanel s\nregion small\nx: box \"X\"\ny: loss \"Y\"\nx -> y\nend\nend",
                json!({"panels":{"s":[500,300,320,190]},"slots":{"x":[0.2,0.4],"y":[0.8,0.6]},"regions":{"small":[508,307,304,176]},"routes":{"x>y":{"from":3,"to":1,"turns":[670.]}}}),
            ),
        ] {
            let mut spec = FlowSpec::default();
            spec.other.insert("composition_v1".into(), plan);
            book.learn_figure(&parse(src).unwrap(), &spec);
        }
        let src = "fig new\narrange r / t\npanel r\ni: image \"New\"\nj: box \"Apply\"\ni -> j\nend\npanel t\nregion detail\nk: box \"Mark\"\nl: loss \"Fit\"\nk -> l\nend\nend";
        let mut g = parse(src).unwrap();
        let mut s = FlowSpec {
            dsl: src.into(),
            ..Default::default()
        };
        let p = book.composition_for(&g, &s).unwrap();
        let top = p["panels"]["t"][1].as_f64().unwrap();
        assert!(top > 180.);
        assert_eq!(p["panels"]["r"][0], 10.);
        assert_eq!(p["regions"]["detail"], json!([8., top + 7., 304., 176.]));
        assert_eq!(p["routes"]["k>l"]["turns"], json!([170.]));
        s.other.insert("composition_v1".into(), p);
        let (f, _) = render(&s, &Catalogue::builtin(), None, &NoMath, s.frame_rect(), 2).unwrap();
        assert_eq!(f.composition_applied, Some(true));
        s.other.clear();
        g.arrange = vec![vec!["t".into(), "r".into()]];
        let p = book.composition_for(&g, &s).unwrap();
        assert!(p["panels"]["r"][0].as_f64().unwrap() > 320.);
        g.arrange[0][1] = "t".into();
        assert!(book.composition_for(&g, &s).is_none());
        let more = parse(&format!("{src}\nj -> k : cross")).unwrap();
        assert!(book.composition_for(&more, &s).is_none());
    }
    #[test]
    fn turns_follow_their_axis_and_stay_inside_the_source() {
        let mut ends = EdgeEnds {
            from: Some(2),
            turns: vec![60., 105., 90.],
            ..Default::default()
        };
        let rect = [70., 30., 100., 100.];
        translate(&mut ends, -70., 50., rect).unwrap();
        assert_eq!(ends.turns, vec![110., 35., 140.]);
        assert!(translate(&mut ends, 0., 0., rect).is_none());
        ends.from = Some(4);
        assert!(translate(&mut ends, 0., 0., rect).is_none());
    }
}
