//! Manuscript headings are presentation text. Keep source headers intact for
//! matching, pending-cell coordinates, plots, and best-value detection.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    #[serde(default)]
    context: Vec<String>,
    headings: BTreeMap<String, String>,
}

fn normalized(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn select(raw: &str, source: &[String], context: &str) -> Option<Vec<String>> {
    let rules: Vec<Rule> = serde_json::from_str(raw).ok()?;
    let keys: Vec<_> = source.iter().map(|s| normalized(s)).collect();
    if keys.iter().collect::<BTreeSet<_>>().len() != source.len() {
        return None;
    }
    let context = normalized(context);
    for rule in rules {
        if rule.headings.is_empty()
            || !rule
                .context
                .iter()
                .all(|s| context.contains(&normalized(s)))
        {
            continue;
        }
        let map: BTreeMap<_, _> = rule
            .headings
            .iter()
            .map(|(k, v)| (normalized(k), v))
            .collect();
        if map.len() != rule.headings.len() || !map.keys().all(|k| keys.contains(k)) {
            continue;
        }
        // Never feed layout commands or another row from a profile into TeX.
        if map.values().any(|v| {
            v.trim().is_empty()
                || !v.is_ascii()
                || v.chars()
                    .any(|c| c.is_control() || matches!(c, '\\' | '$' | '{' | '}' | '~' | '^'))
        }) {
            continue;
        }
        let display: Vec<_> = source
            .iter()
            .zip(&keys)
            .map(|(s, k)| map.get(k).copied().unwrap_or(s).clone())
            .collect();
        if display
            .iter()
            .map(|s| normalized(s))
            .collect::<BTreeSet<_>>()
            .len()
            == source.len()
        {
            return Some(display);
        }
    }
    None
}

pub(super) fn for_print(source: &[String], caption: &str, note: &str) -> Option<Vec<String>> {
    let file = crate::loreforge_home().shared_file("style/table-headings.json")?;
    let raw = std::fs::read_to_string(file).ok()?;
    select(&raw, source, &format!("{caption} {note}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminology_requires_context_and_companion_columns_and_follows_keys() {
        let rules = r#"[{"context":["duration"],"headings":{"group":"Study group","avg":"Mean duration (s)"}}]"#;
        let columns = vec!["Avg".into(), "Group".into(), "Range".into()];
        assert_eq!(
            select(rules, &columns, "Duration by group").unwrap(),
            ["Mean duration (s)", "Study group", "Range"]
        );
        assert_eq!(columns, ["Avg", "Group", "Range"]);
        assert!(select(rules, &columns, "Distance").is_none());
        assert!(select(rules, &columns[..1], "Duration").is_none());
    }

    #[test]
    fn invalid_or_ambiguous_renames_leave_the_table_alone() {
        let src = vec!["A".into(), "B".into()];
        for raw in [
            "bad",
            r#"[{"headings":{"A":"b"}}]"#,
            r#"[{"headings":{"A":"x\\ny"}}]"#,
            r#"[{"headings":{"A":"\\\\input{file}"}}]"#,
            r#"[{"headings":{"A":" "}}]"#,
        ] {
            assert!(select(raw, &src, "").is_none());
        }
    }
}
