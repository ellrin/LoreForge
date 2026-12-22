//! A compact alternative to the normal placement for a directed tree,
//! reversed tree or fork with one common exit. Coordinates are recomputed
//! from connectivity, so moving a label between diagrams carries no pins.
use crate::{EdgeKind, Graph};
use std::collections::BTreeMap;

fn arrange(
    children: &[Vec<usize>],
    root: usize,
    exit: Option<usize>,
    upper: bool,
) -> Option<Vec<(usize, usize)>> {
    fn visit(
        i: usize,
        depth: usize,
        children: &[Vec<usize>],
        out: &mut [(usize, usize)],
        leaf: &mut usize,
        upper: bool,
    ) -> Option<usize> {
        if out[i].0 != usize::MAX {
            return None;
        }
        out[i].0 = depth;
        let start = *leaf;
        for &j in &children[i] {
            visit(j, depth + 1, children, out, leaf, upper)?;
        }
        if start == *leaf {
            *leaf += 1;
        }
        out[i].1 = (start + *leaf - 1 + usize::from(upper)) / 2;
        Some(out[i].1)
    }
    let mut out = vec![(usize::MAX, 0); children.len()];
    visit(root, 0, children, &mut out, &mut 0, upper)?;
    if let Some(last) = exit {
        let end = out
            .iter()
            .filter(|p| p.0 != usize::MAX)
            .map(|p| p.0)
            .max()?;
        if out[last].0 != usize::MAX {
            return None;
        }
        out[last] = (end + 1, out[root].1);
    }
    out.iter().all(|p| p.0 != usize::MAX).then_some(out)
}

fn grid(
    mut next: Vec<Vec<usize>>,
    mut prev: Vec<Vec<usize>>,
    upper: bool,
) -> Option<Vec<(usize, usize)>> {
    let reverse = next.iter().all(|v| v.len() <= 1);
    if reverse {
        std::mem::swap(&mut next, &mut prev)
    }
    if !next.iter().any(|v| v.len() > 1) {
        return None;
    }
    let roots: Vec<_> = (0..next.len()).filter(|&i| prev[i].is_empty()).collect();
    let &[root] = roots.as_slice() else {
        return None;
    };
    let merges: Vec<_> = (0..next.len()).filter(|&i| prev[i].len() > 1).collect();
    let exit = match merges.as_slice() {
        [] => None,
        &[last]
            if next[last].is_empty()
                && next.iter().filter(|v| v.is_empty()).count() == 1
                && prev[last].iter().all(|&i| next[i].len() == 1) =>
        {
            for &i in &prev[last] {
                next[i].clear();
            }
            Some(last)
        }
        _ => return None,
    };
    for kids in &mut next {
        kids.sort_unstable();
    }
    let mut positions = arrange(&next, root, exit, upper)?;
    if reverse {
        let max = positions.iter().map(|p| p.0).max()?;
        for p in &mut positions {
            p.0 = max - p.0;
        }
    }
    Some(positions)
}

pub(crate) fn apply(g: &mut Graph, panel: &str, upper: bool) -> bool {
    if !g.regions.is_empty() || !g.align.is_empty() {
        return false;
    }
    let ids: Vec<_> = (0..g.nodes.len())
        .filter(|&i| g.nodes[i].panel == panel)
        .collect();
    if !(3..=128).contains(&ids.len()) || ids.iter().any(|&i| !g.nodes[i].params.is_empty()) {
        return false;
    }
    let index: BTreeMap<_, _> = ids
        .iter()
        .enumerate()
        .map(|(n, &i)| (g.nodes[i].id.as_str(), n))
        .collect();
    let mut next = vec![vec![]; ids.len()];
    let mut prev = next.clone();
    for e in &g.edges {
        let (Some(&i), Some(&j)) = (index.get(e.from.as_str()), index.get(e.to.as_str())) else {
            continue;
        };
        if e.kind != EdgeKind::Data
            || e.curve
            || !e.off.is_empty()
            || !e.label.is_empty()
            || i == j
            || next[i].contains(&j)
        {
            return false;
        }
        next[i].push(j);
        prev[j].push(i);
    }
    let Some(pos) = grid(next, prev, upper) else {
        return false;
    };
    for (id, (col, lane)) in ids.into_iter().zip(pos) {
        g.nodes[id].params.insert("col".into(), col.into());
        g.nodes[id].params.insert("lane".into(), lane.into());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chart(edges: &str) -> Graph {
        crate::dsl::parse(&format!(
            "fig f\na: box \"A\"\nb: box \"B\"\nc: box \"C\"\nd: box \"D\"\n{edges}\n"
        ))
        .unwrap()
    }
    #[test]
    fn fork_join_has_shared_axis_and_is_independent_of_edge_order() {
        let mut a = chart("a -> b -> d\na -> c -> d");
        let mut b = a.clone();
        b.edges.reverse();
        assert!(apply(&mut a, "", false) && apply(&mut b, "", false));
        assert_eq!(a.nodes, b.nodes);
        assert_eq!(a.nodes[0].num("lane"), a.nodes[3].num("lane"));
        assert_ne!(a.nodes[1].num("lane"), a.nodes[2].num("lane"));
    }
    #[test]
    fn preserves_pins_disconnected_or_looped_graphs() {
        for edges in [
            "a -> b\na -> c",
            "a -> b -> c -> a\na -> d",
            "a -> b -> c -> d\nd -> a : feedback",
        ] {
            let mut g = chart(edges);
            let old = g.clone();
            assert!(!apply(&mut g, "", false));
            assert_eq!(g, old);
        }
        let mut g = chart("a -> b -> d\na -> c -> d");
        g.nodes[2].params.insert("lane".into(), 5.into());
        let old = g.clone();
        assert!(!apply(&mut g, "", true));
        assert_eq!(g, old);
    }
    #[test]
    fn reverse_tree_points_toward_one_terminal() {
        let mut g = chart("a -> d\nb -> d\nc -> d");
        assert!(apply(&mut g, "", false));
        assert_eq!(g.nodes[3].num("lane"), Some(1.));
        assert_eq!(g.nodes[3].num("col"), Some(1.));
    }
}
