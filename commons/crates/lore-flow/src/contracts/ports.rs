//! Express a real cross-panel dependency at both local boundaries. A relay
//! subdivides an existing directed path, never supplies a missing dependency.
use super::*;
use crate::Edge;
use std::collections::BTreeSet;

impl Rules {
    pub(crate) fn connect_panels(&self, g: &Graph, lib: &Library, t: &Theme) -> Option<Graph> {
        if g.edges.iter().any(|e| !e.off.is_empty()) {
            return None;
        }
        let kinds: BTreeMap<_, _> = g
            .nodes
            .iter()
            .map(|n| Some((n.id.as_str(), self.kind(n, &self.key(n, lib, t)).ok()?)))
            .collect::<Option<_>>()?;
        let mut next = g.clone();
        let mut used: BTreeSet<_> = g
            .nodes
            .iter()
            .map(|n| n.id.clone())
            .chain(g.panels.iter().map(|p| p.id.clone()))
            .chain(g.regions.iter().map(|r| r.id.clone()))
            .collect();
        let mut sequence = 0;
        for n in &g.nodes {
            if kinds[n.id.as_str()] != Kind::Function {
                continue;
            }
            for input in [true, false] {
                let mut links = vec![];
                let mut local = false;
                for (i, e) in g
                    .edges
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| data(e.kind) && e.from != e.to)
                {
                    let (this, other) = if input {
                        (&e.to, &e.from)
                    } else {
                        (&e.from, &e.to)
                    };
                    if this != &n.id || !usable(*kinds.get(other.as_str())?) {
                        continue;
                    }
                    if n.panel == g.nodes[g.node_index(other)?].panel {
                        local = true;
                        break;
                    }
                    if matches!(e.kind, EdgeKind::Cross | EdgeKind::Stage | EdgeKind::Data) {
                        links.push(i)
                    }
                }
                if local || links.is_empty() {
                    continue;
                }
                // One producer can fan out. Independent incoming arrows are
                // not merged into a single synthetic input.
                let batch = if input { 1 } else { links.len() };
                for indices in links.chunks(batch) {
                    let id = loop {
                        sequence += 1;
                        let id = format!("port_{sequence}");
                        if used.insert(id.clone()) {
                            break id;
                        }
                    };
                    // Both ends refer to the same upstream producer. A target
                    // list changes on fan-out and cannot name what travels.
                    let source = &g.nodes[g.node_index(&g.edges[indices[0]].from)?];
                    let port = source.str("outlet").map(str::trim).filter(|v| {
                        !v.is_empty() && v.chars().count() <= 80 && !v.chars().any(char::is_control)
                    });
                    let label = if let Some(name) = port {
                        name.to_owned()
                    } else {
                        let p = g.panels.iter().find(|p| p.id == source.panel)?;
                        let title = p.title.split(':').next().unwrap_or_default().trim();
                        let key = if title.is_empty()
                            || title.chars().count() > 20
                            || g.nodes
                                .iter()
                                .filter(|n| {
                                    n.panel == p.id && kinds[n.id.as_str()] == Kind::Function
                                })
                                .count()
                                != 1
                        {
                            source.id.as_str()
                        } else {
                            title
                        };
                        format!("{key} output")
                    };
                    let node = Node {
                        id: id.clone(),
                        label,
                        module: "box".into(),
                        panel: n.panel.clone(),
                        ..Default::default()
                    };
                    next.nodes.push(node);
                    if let Some(r) = next.regions.iter_mut().find(|r| r.members.contains(&n.id)) {
                        r.members.push(id.clone())
                    }
                    for &i in indices {
                        let e = &mut next.edges[i];
                        if input {
                            e.to = id.clone();
                            e.to_side.clear()
                        } else {
                            e.from = id.clone();
                            e.from_side.clear()
                        }
                    }
                    let (from, to) = if input {
                        (id, n.id.clone())
                    } else {
                        (n.id.clone(), id)
                    };
                    next.edges.push(Edge {
                        from,
                        to,
                        kind: EdgeKind::Data,
                        from_side: g.port_side(n, false).into(),
                        to_side: g.port_side(n, true).into(),
                        ..Default::default()
                    });
                }
            }
        }
        for e in &mut next.edges {
            if !data(e.kind) {
                continue;
            }
            if kinds.get(e.from.as_str()) == Some(&Kind::Function) {
                e.from_side = g.port_side(&g.nodes[g.node_index(&e.from)?], false).into();
            }
            if kinds.get(e.to.as_str()) == Some(&Kind::Function) {
                e.to_side = g.port_side(&g.nodes[g.node_index(&e.to)?], true).into();
            }
        }
        // nothing was connected: the author's or the drafter's columns and lanes stand
        if sequence == 0 {
            return Some(next);
        }
        // Only release tracks in panels whose dependency placement is being
        // recalculated. No manual placements ever enter this candidate pass.
        let affected: BTreeSet<_> = g
            .nodes
            .iter()
            .filter(|n| kinds[n.id.as_str()] == Kind::Function)
            .map(|n| n.panel.as_str())
            .collect();
        for p in &mut next.panels {
            if p.dir != "left" && affected.contains(p.id.as_str()) {
                p.dir = "right".into()
            }
        }
        for n in &mut next.nodes {
            if affected.contains(n.panel.as_str()) {
                n.params.remove("col");
                n.params.remove("lane");
            }
        }
        next.validate(&lib.kinds()).ok()?;
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn apply(src: &str) -> Graph {
        let g = crate::dsl::parse(&format!("fig network\n{src}")).unwrap();
        let rules = Rules::default();
        let mut next = rules
            .connect_panels(&g, &Library::default(), &Theme::classic_bw())
            .unwrap();
        rules
            .prepare(&mut next, &Library::default(), &Theme::classic_bw(), src)
            .unwrap();
        assert_eq!(
            rules
                .connect_panels(&next, &Library::default(), &Theme::classic_bw())
                .unwrap(),
            next
        );
        crate::dsl::parse(&crate::dsl::to_dsl(&next)).unwrap()
    }
    #[test]
    fn fan_out_references_one_declared_artifact_without_adding_dependencies() {
        let g = apply(
            "panel a\nx: image \"Input\"\ne: encoder \"Encode\" outlet=\"Hidden state\"\nx -> e\nend\npanel b\nd: decoder \"Decode\"\ny: image \"Output\"\nd -> y\nend\npanel c\nz: box \"Log\"\nend\ne -> d : cross\ne -> z : cross",
        );
        let ports: Vec<_> = g
            .nodes
            .iter()
            .filter(|n| n.label == "Hidden state")
            .collect();
        assert_eq!(ports.len(), 2);
        let out = ports.iter().find(|n| n.panel == "a").unwrap();
        assert_eq!(g.edges.iter().filter(|e| e.from == out.id).count(), 2);
        assert!(g.edges.iter().any(|e| e.from == "e" && e.to == out.id));
    }

    #[test]
    fn cross_preserves_caption_colour_and_both_model_ports() {
        let g = apply(
            "panel a\nport_1: image \"Input\"\ne: encoder \"Encode\"\nport_1 -> e\nend\npanel b\nd: decoder \"Decode\"\ny: image \"Output\"\nd -> y\nend\ne -> d : cross \"Features\" color=teal",
        );
        assert_eq!((g.nodes.len(), g.edges.len()), (6, 5));
        let cross = g.edges.iter().find(|e| e.kind == EdgeKind::Cross).unwrap();
        assert_eq!((&*cross.label, &*cross.color), ("Features", "teal"));
        assert_eq!(g.nodes[g.node_index(&cross.from).unwrap()].panel, "a");
        assert_eq!(g.nodes[g.node_index(&cross.to).unwrap()].panel, "b");
        assert!(g.edges.iter().any(|e| e.from == "e" && e.to == cross.from));
        assert!(g.edges.iter().any(|e| e.from == cross.to && e.to == "d"));
    }
    #[test]
    fn adjacent_functions_share_their_own_arrow() {
        let g = apply("x: image\ne: encoder\nd: decoder\ny: image\nx -> e -> d -> y");
        assert_eq!((g.nodes.len(), g.edges.len()), (4, 3));
        assert_eq!((&*g.edges[1].from, &*g.edges[1].to), ("e", "d"));
    }
    #[test]
    fn feedback_cannot_manufacture_a_missing_result() {
        let g =
            crate::dsl::parse("fig bad\nx: image\ne: encoder\nx -> e\ne -> x : feedback").unwrap();
        let rules = Rules::default();
        let mut trial = rules
            .connect_panels(&g, &Library::default(), &Theme::classic_bw())
            .unwrap();
        assert_eq!(trial.nodes.len(), 2);
        assert!(
            rules
                .prepare(&mut trial, &Library::default(), &Theme::classic_bw(), "")
                .is_err()
        );
    }
}
