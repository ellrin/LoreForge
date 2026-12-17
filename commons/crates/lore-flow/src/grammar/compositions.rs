//! Record geometric constraints against anonymous graph slots, including the
//! partition into panels. An independently useful subgraph can also stand alone.
use super::*;
use crate::{figure::FlowSpec, layout::composition::Composition};
use serde_json::json;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Recipe {
    #[serde(default)]
    routes: Vec<(usize, usize, crate::figure::EdgeEnds)>,
    graph: Pattern,
    panels: Vec<([f64; 4], Vec<usize>)>,
    points: Vec<[f64; 2]>,
}

impl Recipe {
    pub(super) fn valid(&self) -> bool {
        let n = self.points.len();
        let mut seen = BTreeSet::new();
        n > 0
            && self.graph.slots.len() == n
            && self
                .routes
                .iter()
                .all(|(i, j, r)| *i < n && *j < n && crate::layout::composition::safe(r))
            && self.points.iter().flatten().all(|x| (0.0..=1.).contains(x))
            && self.panels.iter().all(|(r, ids)| {
                r.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
                    && r[2] > 0.
                    && r[3] > 0.
                    && !ids.is_empty()
                    && ids.iter().all(|&i| i < n && seen.insert(i))
            })
            && seen.len() == n
            && self
                .graph
                .slots
                .iter()
                .all(|s| s.appearance.is_empty() && s.column.is_none() && s.row.is_none())
    }
    fn from_graph(g: &Graph, v: &Value, s: &FlowSpec) -> Option<Self> {
        let mut graph = describe(g, &(0..g.nodes.len()).collect::<Vec<_>>());
        for s in &mut graph.slots {
            s.row = None;
            s.column = None;
            s.appearance.clear();
        }
        let points = g
            .nodes
            .iter()
            .map(|n| serde_json::from_value(v["slots"][&n.id].clone()).ok())
            .collect::<Option<Vec<_>>>()?;
        let mut panels = vec![];
        for ids in groups(g) {
            let panel = &g.nodes[ids[0]].panel;
            panels.push((
                serde_json::from_value(v["panels"][panel].clone()).ok()?,
                ids,
            ));
        }
        let mut routes = Vec::new();
        for (edge, key) in g.edges.iter().zip(crate::route::edge_keys(g)) {
            if let Some(ends) = s.ends.get(&key)
                && crate::layout::composition::safe(ends)
                && edge.off.is_empty()
                && !edge.curve
                && g.edges
                    .iter()
                    .filter(|e| e.from == edge.from && e.to == edge.to)
                    .count()
                    == 1
            {
                routes.push((
                    g.node_index(&edge.from)?,
                    g.node_index(&edge.to)?,
                    ends.clone(),
                ));
            }
        }
        let r = Self {
            routes,
            graph,
            panels,
            points,
        };
        r.valid().then_some(r)
    }
    fn project(&self, g: &Graph, pattern: &Pattern) -> Option<Value> {
        let map = self.graph.mapping(pattern)?;
        let mut panels = BTreeMap::new();
        let mut slots = BTreeMap::new();
        for (i, n) in g.nodes.iter().enumerate() {
            slots.insert(&n.id, self.points[map[i]]);
        }
        for ids in groups(g) {
            let panel = &g.nodes[ids[0]].panel;
            let mut group = ids.iter().map(|&i| map[i]).collect::<Vec<_>>();
            group.sort();
            let (bounds, _) = self.panels.iter().find(|(_, v)| *v == group)?;
            panels.insert(panel, *bounds);
        }
        let mut routes = BTreeMap::new();
        for (edge, key) in g.edges.iter().zip(crate::route::edge_keys(g)) {
            let a = map[g.node_index(&edge.from)?];
            let b = map[g.node_index(&edge.to)?];
            if let Some((_, _, ends)) = self.routes.iter().find(|(i, j, _)| (*i, *j) == (a, b)) {
                routes.insert(key, ends);
            }
        }
        let value = json!({"panels":panels,"slots":slots,"routes":routes});
        Composition::read(&value).ok().map(|_| value)
    }
}
impl Grammar {
    /// Learn both the conventional tracks and, if present, a measured composition.
    /// No prose, artwork, actual node IDs or measurements travel.
    pub fn learn_figure(&mut self, g: &Graph, s: &FlowSpec) {
        self.learn(g);
        let Some(v) = s.other.get("composition_v1") else {
            return;
        };
        if !g.regions.is_empty() || Composition::read(v).is_err() {
            return;
        }
        let mut add = |src: &Graph| {
            if let Some(r) = Recipe::from_graph(src, v, s)
                && !self.layouts.contains(&r)
            {
                self.layouts.push(r)
            }
        };
        add(g);
        if g.panels.len() > 1 {
            for ids in groups(g) {
                let mut local = Graph::default();
                local.nodes = ids.iter().map(|&i| g.nodes[i].clone()).collect();
                local.edges = g
                    .edges
                    .iter()
                    .filter(|e| {
                        local.node_index(&e.from).is_some() && local.node_index(&e.to).is_some()
                    })
                    .cloned()
                    .collect();
                if !local.edges.is_empty() {
                    add(&local)
                }
            }
        }
    }

    /// Only offer a layout before track placement. Preserve authored geometry.
    pub fn composition_for(&self, g: &Graph, s: &FlowSpec) -> Option<Value> {
        if self.layouts.is_empty()
            || !s.ends.is_empty()
            || !s.place.is_empty()
            || !s.layout.is_empty()
            || s.other.contains_key("composition_v1")
            || s.timeline.is_some()
            || !g.regions.is_empty()
            || g.nodes
                .iter()
                .any(|n| n.params.contains_key("col") || n.params.contains_key("lane"))
        {
            return None;
        }
        let pattern = describe(g, &(0..g.nodes.len()).collect::<Vec<_>>());
        self.layouts.iter().find_map(|r| r.project(g, &pattern))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_renamed_graph_and_its_standalone_branch_without_material() {
        let g=crate::dsl::parse("fig source\npanel p\nx: image \"Private first\"\ny: box \"Secret\"\nx -> y\nend\npanel q\nu: box \"Second\"\nv: label \"Merit\"\nu -> v\nend\ny -> u : cross").unwrap();
        let mut s = FlowSpec::default();
        s.other.insert("composition_v1".into(),json!({"panels":{"p":[0,0,200,100],"q":[210,0,250,100]},"slots":{"x":[0.25,0.5],"y":[0.75,0.5],"u":[0.2,0.3],"v":[0.8,0.7]}}));
        s.ends.insert(
            "x>y".into(),
            crate::figure::EdgeEnds {
                from: Some(3),
                to: Some(1),
                ..Default::default()
            },
        );
        let mut b = Grammar::default();
        b.learn_figure(&g, &s);
        let text = serde_json::to_string(&b).unwrap();
        assert!(!text.contains("Private") && !text.contains("Merit") && !text.contains("Secret"));
        let b: Grammar = serde_json::from_str(&text).unwrap();
        let other = FlowSpec::default();
        let mut standalone = crate::dsl::parse(
            "fig example\npanel branch\nb: box \"Another\"\na: image \"New\"\na -> b\nend",
        )
        .unwrap();
        let v = b.composition_for(&standalone, &other).unwrap();
        assert_eq!(v["slots"]["a"], json!([0.25, 0.5]));
        assert_eq!(v["panels"]["branch"][2], 200.);
        assert_eq!(v["routes"]["a>b"]["from"], 3);
        assert!(!text.contains("x>y"));
        standalone.nodes[0].params.insert("col".into(), 1.into());
        assert!(b.composition_for(&standalone, &other).is_none());
        let mut renamed = g.clone();
        for n in &mut renamed.nodes {
            if n.panel == "p" {
                n.panel = "renamed".into()
            }
        }
        assert_eq!(
            b.composition_for(&renamed, &other).unwrap()["panels"]["renamed"][2],
            200.
        );
        renamed.nodes[0].panel = "q".into();
        assert!(b.composition_for(&renamed, &other).is_none());
        assert!(b.composition_for(&g, &s).is_none());
    }
}
