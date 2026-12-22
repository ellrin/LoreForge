//! Optional display grouping for a fresh draft only. A pair of measures
//! can share a terminal box if its two input lists are identical, including
//! every edge attribute. Never remove a step, a control or an authored pin.
use crate::{
    Graph, Node,
    spec::{Edge, EdgeKind},
};
use serde_json::{Value, json};
fn sources(g: &Graph, n: &Node) -> Option<Vec<Edge>> {
    if n.role != "output"
        || n.module != "box"
        || !n.var.is_empty()
        || !n.params.is_empty()
        || !n.style.is_empty()
        || !n.caption.is_empty()
        || n.label.is_empty()
        || n.label.contains(['\\', '$', '@', '\n', '\r'])
    {
        return None;
    }
    if g.edges.iter().any(|e| e.from == n.id) {
        return None;
    }
    let mut inputs = vec![];
    for e in g.edges.iter().filter(|e| e.to == n.id) {
        if !matches!(e.kind, EdgeKind::Data | EdgeKind::Side)
            || *e
                != (Edge {
                    from: e.from.clone(),
                    to: e.to.clone(),
                    kind: e.kind,
                    ..Default::default()
                })
        {
            return None;
        }
        inputs.push(Edge {
            from: e.from.clone(),
            kind: e.kind,
            ..Default::default()
        });
    }
    inputs.sort_by(|a, b| a.from.cmp(&b.from));
    (inputs.len() > 1).then_some(inputs)
}
pub(crate) fn propose(g: &Graph) -> Option<(Graph, Value)> {
    if !g.align.is_empty() || !g.regions.is_empty() || !g.vars_new.is_empty() {
        return None;
    }
    let mut best = None;
    for (i, n) in g.nodes.iter().enumerate() {
        let Some(inputs) = sources(g, n) else {
            continue;
        };
        for m in &g.nodes[i + 1..] {
            if m.panel != n.panel || n.label == m.label || sources(g, m).as_ref() != Some(&inputs) {
                continue;
            }
            if best
                .as_ref()
                .is_none_or(|&(size, _, _)| inputs.len() > size)
            {
                best = Some((inputs.len(), i, m));
            }
        }
    }
    let (_, i, other) = best?;
    let mut alt = g.clone();
    let keep = &mut alt.nodes[i];
    let trace = json!({"id":keep.id,"members":[{"id":keep.id,"label":keep.label},{"id":other.id,"label":other.label}]});
    keep.label = crate::text::break_before(&keep.label, &other.label);
    alt.nodes.retain(|n| n.id != other.id);
    alt.edges.retain(|e| e.to != other.id);
    Some((alt, trace))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Graph {
        crate::dsl::parse("fig result\na: box \"Samples\" role=input\nb: box \"Process\" role=model\nc: box \"Score\" role=output\nd: box \"Time\" role=output\na -> b\na -> c\nb -> c\nb -> d\na -> d\n").unwrap()
    }
    #[test]
    fn identical_inputs_preserve_both_labels_and_links() {
        let original = example();
        let (alt, trace) = propose(&original).unwrap();
        assert_eq!(alt.nodes[2].label, "Score\\\\Time");
        assert_eq!(trace["members"][1]["id"], "d");
        assert_eq!(original.edges.len(), 5);
        assert_eq!(alt.edges, original.edges[..3]);
        assert_eq!(crate::dsl::parse(&crate::dsl::to_dsl(&alt)).unwrap(), alt);
    }
    #[test]
    fn distinct_groups_or_presentation_are_not_collapsed() {
        let mut g = example();
        g.nodes[3].panel = "other".into();
        assert!(propose(&g).is_none());
        let mut g = example();
        g.edges[3].kind = EdgeKind::Side;
        assert!(propose(&g).is_none());
        let mut g = example();
        g.nodes[3].caption = "Source".into();
        assert!(propose(&g).is_none());
        let mut g = example();
        g.edges[3].label = "Test".into();
        assert!(propose(&g).is_none());
        let mut g = example();
        g.nodes[3].params.insert("col".into(), json!(3));
        assert!(propose(&g).is_none());
        let mut g = example();
        g.edges.pop();
        assert!(propose(&g).is_none());
        let mut g = example();
        g.nodes[3].label = "$x$".into();
        assert!(propose(&g).is_none());
    }
}
