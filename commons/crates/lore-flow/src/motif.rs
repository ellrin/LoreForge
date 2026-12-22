//! Local, non-cascading display choices for newly generated diagrams.
//! Match only the original, directed neighbourhood. The selected module
//! travels in the DSL; user rules and their selectors stay on this machine.
use crate::{
    Figure, Graph, Node,
    figure::{Catalogue, FlowSpec, render},
    text::NoMath,
};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Rule {
    from: Vec<String>,
    to: String,
    inputs: Option<usize>,
    outputs: Option<usize>,
    upstream: Option<String>,
    downstream: Option<String>,
    min_chars: Option<usize>,
    tags: Vec<String>,
    /// Only roles explicitly assigned in the proposal, not module defaults.
    roles: Vec<String>,
}

impl Rule {
    fn matches(&self, g: &Graph, n: &Node, text: &str) -> bool {
        if (!self.roles.is_empty() && (n.role.is_empty() || !self.roles.contains(&n.role)))
            || !self.from.contains(&n.module)
            || !matches!(
                self.to.as_str(),
                "box"
                    | "label"
                    | "image"
                    | "image-stack"
                    | "feature-stack"
                    | "vector-bar"
                    | "cuboid-seq"
            )
            || self
                .min_chars
                .is_some_and(|len| n.label.chars().count() < len)
            || !n.params.is_empty()
            || !n.var.is_empty()
            || n.label.contains(['$', '@', '\\'])
            || matches!(n.module.as_str(), "chart" | "loss" | "icon")
        {
            return false;
        }
        let words = text.to_lowercase();
        if !self.tags.is_empty()
            && !self.tags.iter().any(|tag| {
                !tag.is_empty()
                    && words
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|x| x == tag.to_lowercase())
            })
        {
            return false;
        }
        // Reject rules without a local condition. No blanket replacements.
        if self.inputs.is_none()
            && self.outputs.is_none()
            && self.min_chars.is_none()
            && self.upstream.is_none()
            && self.downstream.is_none()
            && self.tags.is_empty()
            && self.roles.is_empty()
        {
            return false;
        }
        let check = |ins: bool, count: Option<usize>, neighbor: &Option<String>| {
            let ids: Vec<_> = g
                .edges
                .iter()
                .filter_map(|e| {
                    if ins {
                        (e.to == n.id).then_some(&e.from)
                    } else {
                        (e.from == n.id).then_some(&e.to)
                    }
                })
                .collect();
            count.is_none_or(|num| ids.len() == num)
                && neighbor.as_ref().is_none_or(|kind| {
                    g.nodes
                        .iter()
                        .any(|other| ids.contains(&&other.id) && &other.module == kind)
                })
        };
        check(true, self.inputs, &self.upstream) && check(false, self.outputs, &self.downstream)
    }
}

fn apply(rules: &[Rule], g: &Graph, steps: Option<&[&str]>) -> Graph {
    let mut result = g.clone();
    for (n, out) in g.nodes.iter().zip(&mut result.nodes) {
        let text = steps
            .and_then(|ss| {
                n.id.strip_prefix('n')?
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(1)
                    .and_then(|i| ss.get(i))
            })
            .copied()
            .unwrap_or(&n.label);
        if let Some(r) = rules.iter().find(|r| r.matches(g, n, text)) {
            out.module = r.to.clone();
        }
    }
    result
}

pub(crate) fn candidate(
    rules: &[Rule],
    steps: Option<&[&str]>,
    spec: &FlowSpec,
    fig: &Figure,
    g: &Graph,
    cat: &Catalogue,
    notation: Option<&lore_notation::Notation>,
) -> Option<(FlowSpec, Figure, Graph)> {
    if rules.is_empty() || rules.len() > 128 || !spec.place.is_empty() || !spec.ends.is_empty() {
        return None;
    }
    let original = spec.graph(&cat.library).ok()?;
    let changed = apply(rules, &original, steps);
    if changed == original {
        return None;
    }
    let before = crate::web::quality_report(fig, g, spec.page.as_ref());
    let (a, b, c) = crate::fit::complexity(fig);
    let width = spec
        .page
        .as_ref()
        .map_or(fig.layout.bounds.w, |p| p.width_pt);
    let old = crate::fit::measured(spec, fig, width).0;
    let check = |changed: &Graph| {
        let trial = FlowSpec {
            dsl: crate::dsl::to_dsl(changed),
            ..spec.clone()
        };
        if trial.graph(&cat.library).ok()? != *changed {
            return None;
        }
        let (next, new_g) = render(&trial, cat, notation, &NoMath, trial.frame_rect(), 2).ok()?;
        let quality =
            |f: &Figure, gr: &Graph| crate::web::quality_report(f, gr, spec.page.as_ref());
        let q = quality(&next, &new_g);

        let (x, y, z) = crate::fit::complexity(&next);
        let new = crate::fit::measured(&trial, &next, width).0;
        if q["clean"] != true
            || x > a
            || y > b
            || z > c
            || new + 1e-6 < old.min(7.)
            || next.built.warnings.len() > fig.built.warnings.len()
            || q["findings"].as_array()?.len() > before["findings"].as_array()?.len()
        {
            return None;
        }
        Some((trial, next, new_g))
    };
    if let Some(all) = check(&changed) {
        return Some(all);
    }
    // A tall module may block a separate, safe change. Try compatible
    // groups independently, still checking the complete drawing each time.
    let mut accepted = original.clone();
    let mut result = None;
    for (from, to) in groups(&original, &changed).into_iter().take(6) {
        let mut trial = accepted.clone();
        for ((seed, goal), out) in original
            .nodes
            .iter()
            .zip(&changed.nodes)
            .zip(&mut trial.nodes)
        {
            if seed.module == from && goal.module == to {
                out.module = to.clone();
            }
        }
        if trial != changed
            && let Some(value) = check(&trial)
        {
            accepted = trial;
            result = Some(value);
        }
    }
    result
}

fn groups(src: &Graph, chosen: &Graph) -> Vec<(String, String)> {
    let mut out = vec![];
    for (a, b) in src.nodes.iter().zip(&chosen.nodes) {
        if a.module == b.module {
            continue;
        }
        let pair = (a.module.clone(), b.module.clone());
        if !out.contains(&pair) {
            out.push(pair)
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn role_filter_does_not_replace_a_similar_looking_intermediate() {
        let g=crate::dsl::parse("fig f\nx: box \"Samples\" role=input\ny: box \"Samples\" role=model\nz: box \"Samples\"\nx -> y -> z\n").unwrap();
        let rule: Rule =
            toml::from_str("from=['box']\nto='image-stack'\nroles=['input']\ntags=['samples']")
                .unwrap();
        let out = apply(&[rule], &g, None);
        assert_eq!(out.nodes[0].module, "image-stack");
        assert_eq!(out.nodes[1..], g.nodes[1..]);
        assert_eq!(out.edges, g.edges);
        let implicit: Rule =
            toml::from_str("from=['box']\nto='image-stack'\nroles=['model']").unwrap();
        let next = apply(&[implicit], &g, None);
        assert_eq!(next.nodes[1].module, "image-stack");
        assert_eq!(next.nodes[2], g.nodes[2]);
    }
    #[test]
    fn directed_guards_do_not_cascade_or_change_other_arms() {
        let g = crate::dsl::parse(
            "fig f\nx: box \"Source\"\ny: op \"Text here\"\nz: op \"Other\"\nx -> y\nx -> z\n",
        )
        .unwrap();
        let rules = vec![
            Rule {
                from: vec!["box".into()],
                to: "image".into(),
                outputs: Some(2),
                ..Default::default()
            },
            Rule {
                from: vec!["op".into()],
                to: "label".into(),
                upstream: Some("image".into()),
                ..Default::default()
            },
            Rule {
                from: vec!["op".into()],
                to: "box".into(),
                inputs: Some(1),
                min_chars: Some(7),
                ..Default::default()
            },
        ];
        let out = apply(&rules, &g, None);
        assert_eq!(out.edges, g.edges);
        assert_eq!(
            groups(&g, &out),
            vec![("box".into(), "image".into()), ("op".into(), "box".into())]
        );
        assert_eq!(out.nodes[0].module, "image");
        assert_eq!(out.nodes[1].module, "box");
        assert_eq!(out.nodes[2], g.nodes[2]);
    }
    #[test]
    fn guards_respect_author_data_math_and_whole_words() {
        let g = crate::dsl::parse(
            "fig f\nx: box \"Projection\"\ny: box \"Image\" col=1\nz: box \"$x$\"\nx -> y -> z\n",
        )
        .unwrap();
        let mut r = Rule {
            from: vec!["box".into()],
            to: "image".into(),
            ..Default::default()
        };
        assert!(!r.matches(&g, &g.nodes[0], "Projection"));
        r.tags = vec!["image".into()];
        assert!(!r.matches(&g, &g.nodes[0], "imagery"));
        assert!(r.matches(&g, &g.nodes[0], "Input IMAGE"));
        assert!(!r.matches(&g, &g.nodes[1], "Image"));
        assert!(!r.matches(&g, &g.nodes[2], "Image"));
    }
}
