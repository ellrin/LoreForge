//! Choose an illustration only after the data dependencies are known. A
//! module with multiple styles may encode distinct scientific claims.
use crate::{modules::Library, spec::Graph};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Artwork {
    panel_tints: Vec<String>,
    bindings: Vec<Binding>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    role: String,
    candidates: Vec<String>,
    module: String,
    style: String,
    #[serde(default)]
    includes: Vec<String>,
    #[serde(default)]
    excludes: Vec<String>,
    /// Optional author-defined name for a single output, only on a
    /// specifically matched rule. No output claim for generic artwork.
    #[serde(default)]
    outlet: String,
}

fn mentions(text: &str, key: &str) -> bool {
    let key = key.trim().to_lowercase();
    if key.is_empty() {
        return false;
    }
    if !key.is_ascii() {
        return text.contains(&key);
    }
    text.match_indices(&key).any(|(i, _)| {
        !text[..i].ends_with(char::is_alphanumeric)
            && !text[i + key.len()..].starts_with(char::is_alphanumeric)
    })
}

impl Artwork {
    pub(super) fn apply(&self, g: &mut Graph, library: &Library) -> Result<(), String> {
        if self.bindings.is_empty() && self.panel_tints.is_empty() {
            return Ok(());
        }
        if self.bindings.len() > 128
            || self.panel_tints.len() > 32
            || self
                .panel_tints
                .iter()
                .any(|t| t.len() != 6 || !t.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("Invalid private artwork palette or binding count".into());
        }
        for (p, c) in g.panels.iter_mut().zip(self.panel_tints.iter().cycle()) {
            if p.tint.is_empty() {
                p.tint = c.clone();
            }
        }
        for n in &mut g.nodes {
            if !n.style.is_empty() || !n.params.is_empty() || !n.var.is_empty() || n.role.is_empty()
            {
                continue;
            }
            let label = n.label.to_lowercase();
            let matches = self.bindings.iter().filter(|b| {
                n.role == b.role
                    && b.candidates.contains(&n.module)
                    && (b.includes.is_empty() || b.includes.iter().any(|w| mentions(&label, w)))
                    && !b.excludes.iter().any(|w| mentions(&label, w))
            });
            // Multiple specific matches can imply contradictory states.
            // Prefer the unmarked variant over making a scientific claim.
            let mut specific = matches.clone().filter(|b| !b.includes.is_empty());
            let preferred = specific.next();
            let mut general = matches.filter(|b| b.includes.is_empty());
            let Some(b) = preferred
                .filter(|_| specific.next().is_none())
                .or_else(|| general.next())
            else {
                continue;
            };
            // No fallback to the first entry of a multi-style catalogue.
            if b.style.is_empty() || library.get(&b.module, &b.style).is_none() {
                return Err("The selected artwork style is unavailable in this library.".into());
            }
            if !b.outlet.is_empty() {
                let value = b.outlet.trim();
                if b.includes.is_empty()
                    || value.is_empty()
                    || value.chars().count() > 80
                    || value.chars().any(char::is_control)
                    || b.role != "model"
                {
                    return Err("Invalid local model output name.".into());
                }
                n.params.insert("outlet".into(), value.into());
            }
            n.module = b.module.clone();
            n.style = b.style.clone();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::ModuleTemplate;
    #[test]
    fn a_style_is_selected_by_local_role_and_word_boundaries() {
        let setting: Artwork = toml::from_str(
            r#"
panel_tints=["123ABC"]
[[bindings]]
role="model"
candidates=["box"]
module="custom"
style="marked"
outlet="Trained model"
includes=["fit"]
excludes=["do not fit"]
[[bindings]]
role="model"
candidates=["box"]
module="custom"
style="other"
includes=["hold"]
[[bindings]]
role="model"
candidates=["box"]
module="custom"
style="neutral"
"#,
        )
        .unwrap();
        let mut lib = Library::default();
        let sample: ModuleTemplate = serde_json::from_value(
            serde_json::json!({"kind":"custom","w":23.0,"h":19.0,"objects":[]}),
        )
        .unwrap();
        for name in ["marked", "neutral"] {
            lib.templates
                .entry("custom".into())
                .or_default()
                .insert(name.into(), sample.clone());
        }
        let mut g=crate::dsl::parse("fig sample\npanel main\na: box \"fit\" role=input\nb: box \"Fit model\" role=model\nc: box \"Outfit\" role=model\nd: box \"Do not fit\" role=model\ne: box \"fit\" role=model fill=red\na -> b -> c -> d -> e\nend").unwrap();
        let mut ambiguous = g.clone();
        ambiguous.nodes[1].label = "Fit and hold".into();
        setting.apply(&mut ambiguous, &lib).unwrap();
        assert_eq!(ambiguous.nodes[1].style, "neutral");
        assert!(ambiguous.nodes[1].str("outlet").is_none());
        let before = g.clone();
        setting.apply(&mut g, &lib).unwrap();
        assert_eq!(g.nodes[0], before.nodes[0]);
        assert_eq!(g.nodes[1].style, "marked");
        assert_eq!(g.nodes[1].str("outlet"), Some("Trained model"));
        assert!(g.nodes[3].str("outlet").is_none());
        assert_eq!(g.nodes[2].style, "neutral");
        assert_eq!(g.nodes[3].style, "neutral");
        assert_eq!(g.nodes[4], before.nodes[4]);
        assert_eq!(g.panels[0].tint, "123ABC");
        assert_eq!(g.edges, before.edges);
        assert!(
            setting
                .apply(&mut before.clone(), &Library::default())
                .is_err()
        );
    }
}
