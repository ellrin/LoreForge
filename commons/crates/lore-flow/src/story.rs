//! Read-only checks of the directed story, independent of the router.
//! No implied relationships are written back to an author's diagram.
use crate::spec::{EdgeKind as Edge, Graph};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize, PartialEq)]
pub struct Finding<'a> {
    pub node: &'a str,
    pub code: &'static str,
}
#[derive(Default, Debug, Serialize, PartialEq)]
pub struct Story<'a> {
    pub starts: Vec<&'a str>,
    pub ends: Vec<&'a str>,
    pub findings: Vec<Finding<'a>>,
}

fn forward(k: Edge) -> bool {
    !matches!(
        k,
        Edge::Compare | Edge::Shared | Edge::Gather | Edge::Zoom | Edge::Feedback | Edge::Repeat
    )
}

/// An input may itself be a model. Determine flow from links and explicit
/// roles, never from a glyph or an application-specific label.
pub fn inspect(g: &Graph) -> Story<'_> {
    let mut story = Story::default();
    if g.edges.is_empty() {
        return story;
    }
    let ids: BTreeMap<&str, usize> = g
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let mut neighbours = vec![vec![]; g.nodes.len()];
    let mut incoming = vec![false; g.nodes.len()];
    let mut outgoing = incoming.clone();
    let mut joined = incoming.clone();
    let mut link = |a: &str, b: &str, dir: bool| {
        if let (Some(&u), Some(&v)) = (ids.get(a), ids.get(b)) {
            if u == v {
                return;
            }
            neighbours[u].push(v);
            neighbours[v].push(u);
            joined[u] = true;
            joined[v] = true;
            if dir {
                outgoing[u] = true;
                incoming[v] = true;
            }
        }
    };
    for e in &g.edges {
        link(&e.from, &e.to, forward(e.kind));
    }
    for n in &g.nodes {
        if n.module == "brace" {
            for key in ["gathers", "toward"] {
                if let Some(other) = n.str(key) {
                    link(&n.id, other, false);
                }
                for other in n.list(key) {
                    link(&n.id, &other, false);
                }
            }
        }
    }
    let panels: BTreeSet<_> = g
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| incoming[*i] || outgoing[*i])
        .map(|(_, n)| &n.panel)
        .collect();
    let mut seen = vec![false; g.nodes.len()];
    let mut first = BTreeSet::new();
    for (i, n) in g.nodes.iter().enumerate() {
        if !seen[i] && (incoming[i] || outgoing[i]) {
            // Two complete, disconnected paths in one panel can be valid
            // alternatives. Ask once per extra component; don't invent a join.
            let mut members = BTreeMap::new();
            let mut stack = vec![i];
            while let Some(j) = stack.pop() {
                if std::mem::replace(&mut seen[j], true) {
                    continue;
                }
                let m = &g.nodes[j];
                if incoming[j] || outgoing[j] {
                    members.entry(&m.panel).or_insert(j);
                }
                stack.extend(&neighbours[j]);
            }
            for (panel, j) in members {
                if !first.insert(panel) {
                    story.findings.push(Finding {
                        node: &g.nodes[j].id,
                        code: "separate",
                    });
                }
            }
        }
        if n.role == "note" || matches!(n.module.as_str(), "brace" | "label") && n.role.is_empty() {
            continue;
        }
        if !joined[i] && panels.contains(&n.panel) {
            story.findings.push(Finding {
                node: &n.id,
                code: "isolated",
            });
            continue;
        }
        if !incoming[i] && outgoing[i] {
            story.starts.push(&n.id);
        }
        if incoming[i] && !outgoing[i] {
            story.ends.push(&n.id);
        }
        if n.role == "input" && incoming[i] && !outgoing[i]
            || n.role == "output" && !incoming[i] && outgoing[i]
        {
            story.findings.push(Finding {
                node: &n.id,
                code: "direction",
            });
        }
    }
    // Every component with a directed workflow is now marked. Two models
    // comparing only to each other can otherwise look connected despite
    // having no relationship to the workflow in the same panel.
    for e in g.edges.iter().filter(|e| e.kind == Edge::Compare) {
        for id in [&e.from, &e.to] {
            let Some(&i) = ids.get(id.as_str()) else { continue };
            let n = &g.nodes[i];
            if seen[i] || !joined[i] || !panels.contains(&n.panel)
                || n.role == "note" || (n.role.is_empty() && matches!(n.module.as_str(), "label" | "brace"))
            {
                continue;
            }
            story.findings.push(Finding { node: &n.id, code: "separate" });
            let mut stack = vec![i];
            while let Some(j) = stack.pop() {
                if !std::mem::replace(&mut seen[j], true) {
                    stack.extend(&neighbours[j]);
                }
            }
        }
    }
    story
}

/// Forward links that double back in the rendered panel. Comparison,
/// feedback, side annotations and inter-panel transitions are intentional
/// alternatives, not evidence that the primary sequence is reversed.
pub(crate) fn returns(g: &Graph, layout: &crate::Layout) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let ids: BTreeMap<_, _> = g
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    for e in &g.edges {
        if !matches!(e.kind, Edge::Data | Edge::Concat | Edge::Stage) {
            continue;
        }
        let (Some(&a), Some(&b)) = (ids.get(e.from.as_str()), ids.get(e.to.as_str())) else {
            continue;
        };
        let (Some(x), Some(y)) = (layout.nodes.get(a), layout.nodes.get(b)) else {
            continue;
        };
        if x.panel != y.panel {
            continue;
        }
        let Some(p) = layout.panels.get(x.panel) else {
            continue;
        };
        if if p.down {
            x.rect.cy() > y.rect.cy()
        } else {
            x.rect.cx() > y.rect.cx()
        } {
            out.push((a, b));
        }
    }
    out
}

/// Check the actual reading order only when the author has identified
/// the entry. Do not infer prominence between peer inputs, or across panels.
pub fn review<'a>(g: &'a Graph, placed: &Graph, layout: &crate::Layout) -> Story<'a> {
    let mut story = inspect(g);
    let starts: BTreeSet<_> = story.starts.iter().copied().collect();
    let rects: BTreeMap<_, _> = placed
        .nodes
        .iter()
        .zip(&layout.nodes)
        .map(|(node, p)| (node.id.as_str(), (p.panel, p.reserve)))
        .collect();
    let mut inputs = BTreeMap::new();
    for n in &g.nodes {
        if n.role == "input"
            && starts.contains(n.id.as_str())
            && let Some(&(panel, r)) = rects.get(n.id.as_str())
        {
            inputs
                .entry(panel)
                .and_modify(|x| *x = None)
                .or_insert(Some(r));
        }
    }
    let mut flagged = BTreeSet::new();
    for n in &g.nodes {
        if n.role == "input" || !starts.contains(n.id.as_str()) {
            continue;
        }
        let Some(&(panel, b)) = rects.get(n.id.as_str()) else {
            continue;
        };
        let Some(Some(a)) = inputs.get(&panel) else {
            continue;
        };
        let above = b.bottom() <= a.y && b.x < a.right() && a.x < b.right();
        let left = b.right() <= a.x && b.y < a.bottom() && a.y < b.bottom();
        if (above || left)
            && flagged.insert(panel)
            && !story.findings.iter().any(|f| f.node == n.id)
        {
            story.findings.push(Finding {
                node: &n.id,
                code: "precedence",
            });
        }
    }
    story
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Edge as Line, Node};
    fn chain() -> Graph {
        Graph {
            nodes: ["source", "step", "result"]
                .into_iter()
                .map(|id| Node {
                    id: id.into(),
                    module: "box".into(),
                    ..Default::default()
                })
                .collect(),
            edges: vec![edge("source", "step"), edge("step", "result")],
            ..Default::default()
        }
    }
    fn edge(a: &str, b: &str) -> Line {
        Line {
            from: a.into(),
            to: b.into(),
            ..Default::default()
        }
    }
    #[test]
    fn first_glyph_can_be_a_model_or_an_unrelated_block() {
        let mut g = chain();
        g.nodes[0].module = "encoder".into();
        g.nodes.insert(
            0,
            Node {
                id: "unused".into(),
                module: "encoder".into(),
                ..Default::default()
            },
        );
        let before = g.clone();
        let s = inspect(&g);
        assert_eq!(s.starts, ["source"]);
        assert_eq!(s.ends, ["result"]);
        assert_eq!(
            s.findings,
            [Finding {
                node: "unused",
                code: "isolated"
            }]
        );
        assert_eq!(g, before);
    }
    #[test]
    fn explicit_roles_and_nonforward_lines() {
        let mut g = chain();
        g.nodes[0].role = "output".into();
        g.edges.push(Line {
            kind: Edge::Feedback,
            ..edge("result", "source")
        });
        assert_eq!(inspect(&g).findings[0].code, "direction");
        g.nodes[0].role = "input".into();
        g.nodes.push(Node {
            id: "ref".into(),
            ..Default::default()
        });
        g.edges.push(Line {
            kind: Edge::Compare,
            ..edge("ref", "step")
        });
        assert_eq!(
            inspect(&g),
            Story {
                starts: vec!["source"],
                ends: vec!["result"],
                findings: vec![]
            }
        );
    }
    #[test]
    fn comparison_only_components_need_a_link_in_a_workflow_panel() {
        let mut g = chain();
        for id in ["a", "b"] {
            g.nodes.push(Node { id: id.into(), role: "model".into(), ..Default::default() });
        }
        g.edges.push(Line { kind: Edge::Compare, ..edge("a", "b") });
        let before = g.clone();
        assert_eq!(inspect(&g).findings, [Finding { node: "a", code: "separate" }]);
        assert_eq!(g, before);
        for n in &mut g.nodes[3..] { n.panel = "alternatives".into(); }
        assert!(inspect(&g).findings.is_empty());
        g.edges.clear();
        g.edges.push(Line { kind: Edge::Compare, ..edge("a", "b") });
        assert_eq!(inspect(&g), Story::default());
    }

    #[test]
    fn components_are_local_and_notes_and_braces_stay_quiet() {
        let mut g = chain();
        for id in ["other", "end", "caption", "sketch"] {
            g.nodes.push(Node {
                id: id.into(),
                ..Default::default()
            });
        }
        g.nodes[5].role = "note".into();
        g.nodes[6].panel = "legend".into();
        g.edges.push(edge("other", "end"));
        assert_eq!(
            inspect(&g).findings,
            [Finding {
                node: "other",
                code: "separate"
            }]
        );
        g.nodes[3].panel = "independent".into();
        g.nodes[4].panel = "independent".into();
        assert!(inspect(&g).findings.is_empty());
        g.nodes[5].role.clear();
        let mut brace = Node {
            id: "b".into(),
            module: "brace".into(),
            ..Default::default()
        };
        brace
            .params
            .insert("gathers".into(), serde_json::json!(["caption", "step"]));
        g.nodes.push(brace);
        assert!(inspect(&g).findings.is_empty());
        g.edges.clear();
        assert_eq!(inspect(&g), Story::default());
    }
}
