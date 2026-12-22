//! Local layout patterns for *new* drafts. Learn relative tracks, never text,
//! retrieval queries, images, measurements, variables or article identifiers.
//! A panel can be reused independently of its neighbours. A smaller match
//! supplies visual defaults only and leaves placement to the graph layout.
mod compositions;
use crate::spec::Graph;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Signature {
    /// Position within a repeated semantic group. This is never an
    /// inferred coordinate and must be supplied by both template and input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    branch_slot: Option<std::num::NonZeroU16>,
    module: String,
    role: String,
    variant: String,
    depth: usize,
    links: Vec<(bool, String, String, bool)>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Slot {
    signature: Signature,
    row: Option<u32>,
    column: Option<u32>,
    appearance: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Pattern {
    slots: Vec<Slot>,
    // Indices refer to slots, not to author-assigned IDs.
    edges: Vec<(usize, usize, String)>,
    scopes: Vec<Vec<usize>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Grammar {
    patterns: Vec<Pattern>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    layouts: Vec<compositions::Recipe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_scale: Option<ScalePolicy>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScalePolicy {
    min_panels: usize,
    max_ratio: f64,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Applied {
    pub panels: usize,
    pub defaults: usize,
    pub inferred_sizes: usize,
}

// Learn only bounded, literal drawing attributes. Never copy annotations,
// image paths, channel counts, labels, measured series or user selections.
fn visual(k: &str, v: &Value) -> bool {
    match k {
        "size" | "w" | "h" => v.as_f64().is_some_and(|n| (1.0..=2000.).contains(&n)),
        "text_pt" => v.as_f64().is_some_and(|n| (1.0..=144.).contains(&n)),
        "enclosure" | "gap" | "offset" => v.as_f64().is_some_and(|n| (0.0..=48.).contains(&n)),
        "bar_w" | "bar_h" => v.as_f64().is_some_and(|n| (1.0..=1000.).contains(&n)),
        "fan_out" => v.as_str() == Some("direct"),
        "fan" => v.as_str() == Some("right"),
        "label_at" => matches!(v.as_str(), Some("above" | "split")),
        "fill" | "line" | "text" | "colors" => v
            .as_str()
            .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())),
        _ => false,
    }
}

fn describe(g: &Graph, ids: &[usize]) -> Pattern {
    let local: BTreeMap<_, _> = ids
        .iter()
        .enumerate()
        .map(|(slot, &i)| (g.nodes[i].id.as_str(), slot))
        .collect();
    let mut scopes = Vec::new();
    let mut depths = vec![0; ids.len()];
    for r in &g.regions {
        let mut group = Vec::new();
        for (i, &ix) in ids.iter().enumerate() {
            let name = &g.nodes[ix].id;
            let mut part = g.regions.iter().find(|other| other.members.contains(name));
            for _ in 0..g.regions.len() {
                let Some(p) = part else { break };
                if p.id == r.id {
                    group.push(i);
                    depths[i] += 1;
                    break;
                }
                if p.parent.is_empty() {
                    break;
                }
                part = g.regions.iter().find(|q| q.id == p.parent);
            }
        }
        if !group.is_empty() {
            scopes.push(group);
        }
    }
    scopes.sort();
    let mut slots: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(i, &ix)| {
            let n = &g.nodes[ix];
            let track = |k| {
                n.num(k)
                    .filter(|v| (0.0..=1024.).contains(v) && v.fract() == 0.)
                    .map(|v| v as u32)
            };
            let appearance = n
                .params
                .iter()
                .filter(|(k, v)| visual(k, v))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            Slot {
                signature: Signature {
                    branch_slot: n.num("branch_slot").and_then(|v| std::num::NonZeroU16::new(v as u16)),
                    module: n.module.clone(),
                    role: n.role.clone(),
                    variant: if n.module == "chart" {
                        n.str("chart").unwrap_or("bars").into()
                    } else {
                        n.style.clone()
                    },
                    depth: depths[i],
                    links: Vec::new(),
                },
                row: track("lane"),
                column: track("col"),
                appearance,
            }
        })
        .collect();
    let modules: BTreeMap<_, _> = g
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), n.module.as_str()))
        .collect();
    let mut edges = Vec::new();
    for e in &g.edges {
        let head = local.get(e.to.as_str()).copied();
        let tail = local.get(e.from.as_str()).copied();
        let kind = e.kind.as_str();
        if let Some(i) = head {
            slots[i].signature.links.push((
                true,
                kind.into(),
                modules.get(e.from.as_str()).copied().unwrap_or("").into(),
                tail.is_some(),
            ));
        }
        if let Some(i) = tail {
            slots[i].signature.links.push((
                false,
                kind.into(),
                modules.get(e.to.as_str()).copied().unwrap_or("").into(),
                head.is_some(),
            ));
        }
        if let (Some(i), Some(j)) = (tail, head) {
            edges.push((i, j, kind.into()));
        }
    }
    for slot in &mut slots {
        slot.signature.links.sort();
    }
    edges.sort();
    Pattern {
        slots,
        edges,
        scopes,
    }
}

fn groups(g: &Graph) -> Vec<Vec<usize>> {
    let mut panels: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, n) in g.nodes.iter().enumerate() {
        panels.entry(&n.panel).or_default().push(i);
    }
    panels.into_values().collect()
}

impl Pattern {
    // Match directed topology, including all parallel edges and submodule
    // membership. Stable declaration order breaks ties for identical twins.
    fn mapping(&self, other: &Self) -> Option<Vec<usize>> {
        if self.slots.len() != other.slots.len()
            || self.edges.len() != other.edges.len()
            || self.scopes.len() != other.scopes.len()
        {
            return None;
        }
        let mut available: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for (i, slot) in self.slots.iter().enumerate().rev() {
            available.entry(&slot.signature).or_default().push(i);
        }
        let map: Vec<usize> = other
            .slots
            .iter()
            .map(|s| available.get_mut(&s.signature)?.pop())
            .collect::<Option<_>>()?;
        let mut edges: Vec<_> = other
            .edges
            .iter()
            .map(|(a, b, k)| (map[*a], map[*b], k.clone()))
            .collect();
        edges.sort();
        if edges != self.edges {
            return None;
        }
        let mut scopes: Vec<Vec<_>> = other
            .scopes
            .iter()
            .map(|members| {
                let mut mapped: Vec<_> = members.iter().map(|&m| map[m]).collect();
                mapped.sort();
                mapped
            })
            .collect();
        scopes.sort();
        (scopes == self.scopes).then_some(map)
    }
}

// Preserve the port contract even when the neighbouring artwork changes.
// Several copies of one image in a panel give that panel just one vote.
fn ports(s: &Signature) -> Vec<(bool, &str, bool)> {
    s.links
        .iter()
        .map(|(input, kind, _, inside)| (*input, kind.as_str(), *inside))
        .collect()
}
fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some((v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.)
}

impl Grammar {
    fn local_size(&self, target: &Signature) -> Option<f64> {
        let policy = self.local_scale.as_ref()?;
        let shape = ports(target);
        if shape.is_empty() {
            return None;
        }
        let mut votes = Vec::new();
        for p in &self.patterns {
            let mut sizes: Vec<_> = p
                .slots
                .iter()
                .filter_map(|slot| {
                    let sig = &slot.signature;
                    if sig.module != target.module
                        || sig.role != target.role
                        || sig.variant != target.variant
                        || sig.depth != target.depth
                        || ports(sig) != shape
                        || slot.appearance.contains_key("w")
                        || slot.appearance.contains_key("h")
                    {
                        return None;
                    }
                    slot.appearance.get("size")?.as_f64()
                })
                .collect();
            if let Some(size) = median(&mut sizes) {
                votes.push(size);
            }
        }
        if votes.len() < policy.min_panels {
            return None;
        }
        let size = median(&mut votes)?;
        (votes.last()? / votes.first()? <= policy.max_ratio).then_some(size)
    }

    pub fn read(dir: Option<&Path>) -> Result<Self, String> {
        let Some(root) = dir else {
            return Ok(Self::default());
        };
        let data = match std::fs::read(root.join("layout-patterns.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(_) => return Err("無法讀取本機版型".into()),
            Ok(v) => v,
        };
        let book: Self = serde_json::from_slice(&data).map_err(|_| "本機版型格式錯誤")?;
        if book
            .local_scale
            .as_ref()
            .is_some_and(|p| p.min_panels < 2 || !p.max_ratio.is_finite() || p.max_ratio < 1.)
        {
            return Err("本機版型尺寸取樣條件錯誤".into());
        }
        if book.layouts.iter().any(|r| !r.valid()) {
            return Err("本機版型的構圖或座標無效".into());
        }
        for s in book.patterns.iter().flat_map(|p| &p.slots) {
            if [s.row, s.column].into_iter().flatten().any(|i| i > 1024)
                || s.appearance.iter().any(|(k, v)| !visual(k, v))
            {
                return Err("本機版型含無效座標或非外觀欄位".into());
            }
        }
        Ok(book)
    }

    pub fn learn(&mut self, g: &Graph) {
        for ids in groups(g) {
            let p = describe(g, &ids);
            if !self.patterns.contains(&p) {
                self.patterns.push(p);
            }
        }
    }

    pub fn apply(&self, g: &mut Graph) -> Applied {
        let mut applied = Applied::default();
        if self.patterns.is_empty() {
            return applied;
        }
        for ids in groups(g) {
            let panel = describe(g, &ids);
            let exact = self
                .patterns
                .iter()
                .find_map(|p| p.mapping(&panel).map(|map| (p, map)));
            // Keep the entire panel's tracks if even one element is pinned.
            let pinned = panel
                .slots
                .iter()
                .any(|s| s.row.is_some() || s.column.is_some());
            if exact.is_some() && !pinned {
                applied.panels += 1;
            }
            for (i, &ix) in ids.iter().enumerate() {
                let n = &mut g.nodes[ix];
                let sized = crate::contracts::rigid(n)
                    || ["w", "h", "size", "grow"]
                        .iter()
                        .any(|k| n.params.contains_key(*k));
                let slot = if let Some((p, map)) = &exact {
                    let slot = &p.slots[map[i]];
                    if !pinned {
                        for (key, track) in [("col", slot.column), ("lane", slot.row)] {
                            if let Some(v) = track {
                                n.params.insert(key.into(), v.into());
                            }
                        }
                    }
                    slot
                } else {
                    // Transfer a local preference only if all observed
                    // instances of this typed neighbourhood agree.
                    let sig = &panel.slots[i].signature;
                    if sig.links.is_empty() {
                        continue;
                    }
                    let mut candidates = self
                        .patterns
                        .iter()
                        .flat_map(|p| &p.slots)
                        .filter(|s| s.signature == *sig);
                    if let Some(first) = candidates.next().filter(|first| {
                        !first.appearance.is_empty()
                            && candidates.all(|s| s.appearance == first.appearance)
                    }) {
                        first
                    } else {
                        if !sized && let Some(size) = self.local_size(sig) {
                            n.params.insert("size".into(), size.into());
                            applied.inferred_sizes += 1;
                            applied.defaults += 1;
                        }
                        continue;
                    }
                };
                for (k, v) in &slot.appearance {
                    if n.params.contains_key(k)
                        || (sized && matches!(k.as_str(), "w" | "h" | "size"))
                    {
                        continue;
                    }
                    if visual(k, v) {
                        n.params.insert(k.clone(), v.clone());
                        applied.defaults += 1;
                    }
                }
            }
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(body: &str) -> Graph {
        crate::dsl::parse(&format!("fig sample\n{body}\n")).unwrap()
    }
    #[test]
    fn named_sibling_positions_survive_reordering_without_guessing_missing_roles() {
        let mut book = Grammar::default();
        let source = parse("x: box \"Start\"\na: image \"First\" branch_slot=1 lane=0\nb: image \"Second\" branch_slot=2 lane=2\nx -> a\nx -> b");
        book.learn(&source);
        let mut reordered = parse("z: image \"New\" branch_slot=2\ny: image \"Fresh\" branch_slot=1\nw: box \"Input\"\nw -> z\nw -> y");
        assert_eq!(book.apply(&mut reordered).panels,1);
        assert_eq!(reordered.nodes[0].num("lane"),Some(2.));
        assert_eq!(reordered.nodes[1].num("lane"),Some(0.));
        for value in ["0","-1","0.1","65536","name"] {
            assert!(crate::dsl::parse(&format!("fig demo\nx: image \"A\" branch_slot={value}")).is_err());
        }
        let mut unspecified = parse("x: box \"A\"\na: image \"B\"\nb: image \"C\"\nx -> a\nx -> b");
        assert_eq!(book.apply(&mut unspecified).panels,0);
        assert!(unspecified.nodes.iter().all(|n| n.num("lane").is_none()));
    }

    #[test]
    fn numeric_label_size_is_a_default_and_cannot_carry_text() {
        let mut book = Grammar::default();
        book.learn(&parse("x: box \"First\" text_pt=13.5\ny: label \"Second\" text_pt=9\nx -> y"));
        let mut g = parse("a: box \"A\"\nb: label \"B\" text_pt=11\na -> b");
        book.apply(&mut g);
        assert_eq!(g.nodes[0].num("text_pt"), Some(13.5));
        assert_eq!(g.nodes[1].num("text_pt"), Some(11.));
        for value in [Value::from("private"), Value::from(0), Value::from(145)] {
            assert!(!visual("text_pt", &value));
        }
        assert!(!visual("texts", &Value::from("secret")));
    }

    #[test]
    fn transfer_anonymous_panel_despite_renaming_and_reordering() {
        let a = parse(
            "x: image \"Private prose\" size=54 col=0 lane=1\ne: encoder \"Encoder\" col=1 lane=1\ny: chart \"Source\" chart=bars values=[9001,5,3] col=2 lane=1\nx -> e -> y",
        );
        let mut book = Grammar::default();
        book.learn(&a);
        let encoded = serde_json::to_string(&book).unwrap();
        for token in ["Private prose", "9001", "Source", "Encoder"] {
            assert!(!encoded.contains(token));
        }
        let mut b = parse(
            "z: chart \"Fresh\" chart=bars values=[4,3,1]\nq: image \"New\"\nm: encoder \"Model\"\nq -> m -> z",
        );
        let original = b.clone();
        assert_eq!(book.apply(&mut b).panels, 1);
        assert_eq!(b.nodes[1].num("size"), Some(54.));
        assert_eq!(b.nodes[0].num("col"), Some(2.));
        assert_eq!(
            b.nodes[0].params["values"],
            original.nodes[0].params["values"]
        );
        assert_eq!(b.edges, original.edges);
    }
    #[test]
    fn honour_user_layout_even_if_only_one_lane_was_set() {
        let mut book = Grammar::default();
        book.learn(&parse(
            "x: image \"X\" size=44 col=2 lane=1\ny: box \"Y\" col=3 lane=1\nx -> y",
        ));
        let mut b = parse("x: image \"A\" w=71 lane=3\ny: box \"Result\"\nx -> y");
        assert_eq!(book.apply(&mut b).panels, 0);
        assert_eq!(b.nodes[0].num("size"), None);
        assert_eq!(b.nodes[1].num("col"), None);
        let mut reversed = parse("x: image \"A\"\ny: box \"Result\"\ny -> x");
        assert_eq!(book.apply(&mut reversed).panels, 0);
        assert_eq!(reversed.nodes[0].num("size"), None);
    }
    #[test]
    fn local_defaults_transfer_without_copying_a_larger_graph() {
        let mut book = Grammar::default();
        book.learn(&parse(
            "x: image \"X\" size=52 col=0\ny: encoder \"E\" col=1\nz: box \"Z\" col=2\nx -> y -> z",
        ));
        let mut b = parse(
            "a: image \"Photo\"\nb: encoder \"B\"\nc: decoder \"C\"\nd: box \"Output\"\na -> b -> c -> d",
        );
        let edges = b.edges.clone();
        assert_eq!(book.apply(&mut b).panels, 0);
        assert_eq!(b.nodes[0].num("size"), Some(52.));
        assert_eq!(b.nodes[1].num("col"), None);
        assert_eq!(b.edges, edges);
    }

    #[test]
    fn opt_in_scale_balances_panels_and_preserves_directed_ports() {
        let mut book = Grammar::default();
        book.learn(&parse("a: image size=48\nb: encoder\na -> b"));
        book.learn(&parse("a: image size=60\nb: decoder\na -> b"));
        let mut new = parse("a: image\nb: box\na -> b");
        assert_eq!(book.apply(&mut new).defaults, 0);
        book.local_scale = Some(ScalePolicy {
            min_panels: 2,
            max_ratio: 1.1,
        });
        assert_eq!(book.apply(&mut new).defaults, 0);
        book.local_scale.as_mut().unwrap().max_ratio = 1.3;
        assert_eq!(book.apply(&mut new).inferred_sizes, 1);
        assert_eq!(new.nodes[0].num("size"), Some(54.));
        for body in [
            "a: image\nb: box\nb -> a",
            "a: image w=80\nb: box\na -> b",
            "a: image\nb: box\nc: box\na -> b\na -> c",
            "a: image role=handoff\nb: box\na -> b",
        ] {
            let mut g = parse(body);
            let before = g.clone();
            assert_eq!(book.apply(&mut g).inferred_sizes, 0);
            assert_eq!(before, g);
        }
    }
}
