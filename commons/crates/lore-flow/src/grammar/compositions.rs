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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    regions: Vec<RegionFrame>,
    /// Panel indices only. Older samples always read left to right or down.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    leftward: BTreeSet<usize>,
    // Local node index, incoming, edge kind, peer module. No neighbouring IDs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    boundary: Vec<(usize, bool, String, String)>,
    graph: Pattern,
    panels: Vec<([f64; 4], Vec<usize>)>,
    points: Vec<[f64; 2]>,
}

/// Region identifiers and captions are author content. Match a nested
/// frame by its descendant slots and nesting level, even for a wrapper
/// whose members are all inside another region.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct RegionFrame {
    bounds: [f64; 4],
    depth: usize,
    slots: Vec<usize>,
}

fn regions<'a>(g: &'a Graph, map: &[usize]) -> Option<Vec<(&'a str, usize, Vec<usize>)>> {
    let mut frames = Vec::new();
    for r in &g.regions {
        let mut depth = 0;
        let mut current = r;
        while !current.parent.is_empty() {
            depth += 1;
            if depth >= g.regions.len() {
                return None;
            }
            current = g.regions.iter().find(|reg| reg.id == current.parent)?;
        }
        let mut ids = Vec::new();
        for (i, n) in g.nodes.iter().enumerate() {
            let mut cursor = g.regions.iter().find(|reg| reg.members.contains(&n.id));
            for _ in 0..g.regions.len() {
                let Some(reg) = cursor else { break };
                if reg.id == r.id {
                    ids.push(*map.get(i)?);
                    break;
                }
                if reg.parent.is_empty() {
                    break;
                }
                cursor = g.regions.iter().find(|a| a.id == reg.parent);
            }
        }
        ids.sort_unstable();
        if ids.is_empty() {
            return None;
        }
        frames.push((r.id.as_str(), depth, ids));
    }
    Some(frames)
}

fn local_graph(g: &Graph, ids: &[usize]) -> Graph {
    let mut local = Graph::default();
    local.panels = g.panels.iter().filter(|p| p.id == g.nodes[ids[0]].panel).cloned().collect();
    local.nodes = ids.iter().map(|&i| g.nodes[i].clone()).collect();
    local.edges = g
        .edges
        .iter()
        .filter(|e| {
            local.node_index(&e.from).is_some() && local.node_index(&e.to).is_some()
        })
        .cloned()
        .collect();
    // Preserve only complete region trees in a standalone panel.
    let mut names = BTreeSet::new();
    for r in &g.regions {
        if r.members.iter().any(|id| local.node_index(id).is_some()) {
            let mut item = r;
            while names.insert(item.id.clone()) && !item.parent.is_empty() {
                let Some(parent) = g.regions.iter().find(|p| p.id == item.parent)
                else {
                    break;
                };
                item = parent;
            }
        }
    }
    local.regions = g
        .regions
        .iter()
        .filter(|r| names.contains(&r.id))
        .cloned()
        .collect();
    local
}

impl Recipe {
    pub(super) fn valid(&self) -> bool {
        let n = self.points.len();
        let mut seen = BTreeSet::new();
        let mut scopes = BTreeSet::new();
        n > 0
            && self.boundary.iter().all(|(i, _, _, _)| *i < n)
            && self.leftward.iter().all(|i| *i < self.panels.len())
            && self.regions.iter().all(|r| {
                r.depth < self.regions.len()
                    && !r.slots.is_empty()
                    && r.slots.windows(2).all(|xs| xs[0] < xs[1])
                    && r.slots.iter().all(|&i| i < n)
                    && r.bounds.iter().all(|x| x.is_finite() && x.abs() <= 1e6)
                    && r.bounds[2] > 0.
                    && r.bounds[3] > 0.
                    && scopes.insert((r.depth, &r.slots))
            })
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
        let mut leftward = BTreeSet::new();
        for ids in groups(g) {
            let panel = &g.nodes[ids[0]].panel;
            if s.dirs.get(panel).map_or_else(|| g.leftward(panel), |dir| dir == "left") {
                leftward.insert(panels.len());
            }
            panels.push((
                serde_json::from_value(v["panels"][panel].clone()).ok()?,
                ids,
            ));
        }
        let mut routes = Vec::new();
        for (edge, key) in g.edges.iter().zip(crate::route::edge_keys(g)) {
            let learned = v.get("routes").and_then(|routes| routes.get(&key))
                .and_then(|r| serde_json::from_value(r.clone()).ok());
            // Preserve socket and turn geometry on a second generation.
            // Manual choices supersede a suggestion, even if cleared. The
            // label offset belongs only to the original wording.
            if let Some(mut ends) = s.ends.get(&key).cloned().or(learned)
                && {
                    ends.label_offset = None;
                    ends != Default::default() && crate::layout::composition::safe(&ends)
                }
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
                    ends,
                ));
            }
        }
        let mut shapes = vec![];
        for (key, depth, slots) in regions(g, &(0..g.nodes.len()).collect::<Vec<_>>())? {
            shapes.push(RegionFrame {
                bounds: serde_json::from_value(v["regions"][key].clone()).ok()?,
                depth,
                slots,
            });
        }
        let r = Self {
            leftward,
            boundary: Vec::new(),
            regions: shapes,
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
            let index = self.panels.iter().position(|(_, v)| *v == group)?;
            if self.leftward.contains(&index) != g.leftward(panel) {
                return None;
            }
            let (bounds, _) = &self.panels[index];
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
        if self.regions.len() != g.regions.len() {
            return None;
        }
        let mut frames = BTreeMap::new();
        for (key, depth, ids) in regions(g, &map)? {
            let r = self
                .regions
                .iter()
                .find(|r| r.depth == depth && r.slots == ids)?;
            frames.insert(key, r.bounds);
        }
        let value = json!({"panels":panels,"slots":slots,"routes":routes,"regions":frames});
        Composition::read(&value).ok().map(|_| value)
    }
}
mod assemble;
impl Grammar {
    /// Learn both the conventional tracks and, if present, a measured composition.
    /// No prose, artwork, actual node IDs or measurements travel.
    pub fn learn_figure(&mut self, g: &Graph, s: &FlowSpec) {
        self.learn(g);
        let Some(v) = s.other.get("composition_v1") else {
            return;
        };
        if Composition::read(v).is_err() {
            return;
        }
        let mut add = |src: &Graph| {
            if let Some(mut r) = Recipe::from_graph(src, v, s) {
                // Retain exterior sockets for assembly, while allowing the
                // author to reuse the extracted subfigure on its own.
                if src.nodes.len() < g.nodes.len() {
                    let Some(ids) = src.nodes.iter().map(|n| g.node_index(&n.id)).collect::<Option<Vec<_>>>() else { return };
                    for (i, slot) in describe(g, &ids).slots.into_iter().enumerate() {
                        for (input, kind, module, local) in slot.signature.links {
                            if !local { r.boundary.push((i,input,kind,module)); }
                        }
                    }
                }
                if !self.layouts.contains(&r) { self.layouts.push(r); }
            }
        };
        add(g);
        if g.panels.len() > 1 {
            for ids in groups(g) {
                let local = local_graph(g, &ids);
                if !local.edges.is_empty() {
                    add(&local)
                }
            }
        }
    }

    /// Only offer a layout before track placement. Preserve authored geometry.
    pub fn composition_for(&self, g: &Graph, s: &FlowSpec) -> Option<Value> {
        self.composition_in(g, s, &crate::Theme::classic_bw())
    }

    /// New combinations use the target document's heading and gutter metrics.
    pub(crate) fn composition_in(&self, g:&Graph, s:&FlowSpec, theme:&crate::Theme) -> Option<Value> {
        if self.layouts.is_empty()
            || !s.dirs.is_empty()
            || !s.ends.is_empty()
            || !s.place.is_empty()
            || !s.layout.is_empty()
            || s.other.contains_key("composition_v1")
            || s.timeline.is_some()
            || g.nodes
                .iter()
                .any(|n| n.params.contains_key("col") || n.params.contains_key("lane"))
        {
            return None;
        }
        let pattern = describe(g, &(0..g.nodes.len()).collect::<Vec<_>>());
        self.layouts.iter().find_map(|r| r.project(g, &pattern))
            .or_else(|| self.assemble(g,theme))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn learned_routes_survive_a_second_generation_but_not_the_authors_label_offset() {
        let g = crate::dsl::parse("fig old\npanel side\na: image \"Input\"\nb: encoder \"Process\"\nc: image \"Output\"\na -> b -> c\nend").unwrap();
        let mut s = FlowSpec::default();
        s.other.insert("composition_v1".into(), json!({
            "panels":{"side":[0,0,500,160]},
            "slots":{"a":[0.2,0.5],"b":[0.5,0.5],"c":[0.8,0.5]},
            "routes":{"a>b":{"from":3,"to":1,"turns":[154.]},"b>c":{"from":1}}
        }));
        s.ends.insert("b>c".into(),crate::figure::EdgeEnds{
            from:Some(3),to:Some(1),label_offset:Some([1.,-4.]),..Default::default()
        });
        let mut book = Grammar::default();
        book.learn_figure(&g, &s);
        let plan = book.composition_for(&g, &FlowSpec::default()).unwrap();
        assert_eq!(plan["routes"]["a>b"]["turns"],json!([154.]));
        assert_eq!(plan["routes"]["b>c"],json!({"from":3,"to":1}));
        s.ends.clear();
        s.other.insert("composition_v1".into(),plan.clone());
        let mut next = Grammar::default();
        next.learn_figure(&g,&s);
        assert_eq!(next.composition_for(&g,&FlowSpec::default()),Some(plan));
    }

    #[test]
    fn leftward_slots_never_migrate_to_an_ordinary_chain() {
        let mut g = crate::dsl::parse("fig old\npanel side dir=left\na: image \"Input\"\nb: encoder \"Process\"\nc: image \"Output\"\na -> b -> c\nend").unwrap();
        let mut s = FlowSpec::default();
        s.other.insert("composition_v1".into(), json!({
            "panels":{"side":[0,0,500,160]},
            "slots":{"a":[0.8,0.5],"b":[0.5,0.5],"c":[0.2,0.5]}
        }));
        let mut book = Grammar::default();
        book.learn_figure(&g, &s);
        let plain = FlowSpec::default();
        assert!(book.composition_for(&g, &plain).is_some());
        g.panels[0].dir.clear();
        assert!(book.composition_for(&g, &plain).is_none());
        let mut legacy = serde_json::to_value(&book).unwrap();
        legacy["layouts"][0].as_object_mut().unwrap().remove("leftward");
        let old: Grammar = serde_json::from_value(legacy).unwrap();
        assert!(old.composition_for(&g, &plain).is_some());
        g.panels[0].dir = "left".into();
        assert!(old.composition_for(&g, &plain).is_none());
    }

    #[test]
    fn transfers_nested_region_bounds_by_membership_without_source_names() {
        let old = crate::dsl::parse("fig old\npanel pane\nregion outside \"Secret title\"\nregion inside \"Secret note\"\nx: box \"Input\"\ny: box \"Step\"\nx -> y\nend\nend\nend").unwrap();
        let mut s = FlowSpec::default();
        s.other.insert(
            "composition_v1".into(),
            json!({
                "panels":{"pane":[0,0,500,350]},
                "slots":{"x":[0.3,0.6],"y":[0.7,0.6]},
                "regions":{"outside":[10,30,480,300],"inside":[40,90,400,200]}
            }),
        );
        let mut book = Grammar::default();
        book.learn_figure(&old, &s);
        let raw = serde_json::to_string(&book).unwrap();
        assert!(!raw.contains("Secret") && !raw.contains("outside"));
        let mut target=crate::dsl::parse("fig new\npanel train\nregion main \"Three\"\nregion pair \"Two\"\na: box \"Start\"\nb: box \"Finish\"\na -> b\nend\nend\nend").unwrap();
        let projected = book.composition_for(&target, &FlowSpec::default()).unwrap();
        assert_eq!(projected["regions"]["pair"], json!([40., 90., 400., 200.]));
        assert_eq!(projected["regions"]["main"], json!([10., 30., 480., 300.]));
        target.regions.clear();
        assert!(
            book.composition_for(&target, &FlowSpec::default())
                .is_none()
        );
    }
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
