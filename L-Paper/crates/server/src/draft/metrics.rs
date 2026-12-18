//! A local vocabulary for manuscript tables. Evidence stays in source coordinates.
use super::{Session, pd};
use pc_core::draft::session::ResultTable;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Policy {
    tasks: Vec<Task>,
    aliases: BTreeMap<String, Vec<String>>,
    roles: Vec<Role>,
    auxiliary: Vec<String>,
    exempt: Vec<String>,
    custom: Vec<String>,
    descriptors: Vec<String>,
}
#[derive(Deserialize)]
struct Task {
    name: String,
    signals: Vec<String>,
    recommended: Vec<String>,
    #[serde(default)]
    optional: Vec<String>,
}
#[derive(Deserialize)]
struct Role {
    name: String,
    signals: Vec<String>,
}

#[derive(Default, Serialize)]
pub(crate) struct Plan {
    id: String,
    role: String,
    observed: Vec<String>,
    pending: Vec<String>,
    fields: Vec<String>,
    suggestions: Vec<String>,
    auxiliary: Vec<String>,
    review: Vec<String>,
}
fn policy() -> Policy {
    crate::loreforge_home()
        .shared_file("style/metrics.json")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
fn norm(s: &str) -> String {
    s.to_ascii_lowercase()
        .split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
fn has(s: &str, word: &str) -> bool {
    let w = norm(word);
    !w.is_empty()
        && if w.is_ascii() {
            format!(" {} ", norm(s)).contains(&format!(" {w} "))
        } else {
            norm(s).contains(&w)
        }
}
fn any(s: &str, words: &[String]) -> bool {
    words.iter().any(|w| has(s, w))
}
impl Policy {
    fn matches(&self, s: &str, m: &str) -> bool {
        // A more specific alias (e.g. a qualified area) owns that match.
        let matches =
            |name: &str| has(s, name) || self.aliases.get(name).is_some_and(|a| any(s, a));
        if !matches(m) {
            return false;
        }
        let longer = self
            .aliases
            .iter()
            .filter(|(name, _)| name.as_str() != m)
            .flat_map(|(name, words)| std::iter::once(name).chain(words))
            .filter(|word| {
                has(s, word) && (has(word, m) || self.aliases.get(m).is_some_and(|a| any(word, a)))
            });
        !longer.into_iter().any(|word| norm(word) != norm(m))
    }
    fn task(&self, s: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| any(s, &t.signals))
    }
    fn classify(&self, t: &ResultTable) -> Option<&Task> {
        if self
            .roles
            .iter()
            .any(|r| any(&t.caption, &r.signals) || t.columns.iter().any(|c| any(c, &r.signals)))
        {
            return None;
        }
        self.task(&t.caption)
            .or_else(|| self.task(&t.columns.join(" ")))
    }
    fn skip(&self, t: &ResultTable) -> Vec<usize> {
        if self.classify(t).is_none() || any(&t.caption, &self.exempt) {
            return vec![];
        }
        let mut omit = vec![];
        for (i, h) in t.columns.iter().enumerate().skip(1) {
            if self.auxiliary.iter().any(|w| norm(h) == norm(w)) && !any(h, &self.custom) {
                omit.push(i);
            }
        }
        if t.columns.len() - omit.len() < 2 {
            vec![]
        } else {
            omit
        }
    }
    fn candidates(
        &self,
        task: &Task,
        venue: &pc_core::venue_blueprints::VenueBlueprintPack,
    ) -> Vec<String> {
        // Only count a paper once per metric. Never adopt arbitrary labels from examples.
        let mut metrics = task.recommended.clone();
        let relevant: Vec<_> = venue
            .blueprints
            .iter()
            .filter(|b| self.task(&b.task_type).is_some_and(|m| m.name == task.name))
            .collect();
        metrics.sort_by_cached_key(|m| {
            std::cmp::Reverse(
                relevant
                    .iter()
                    .filter(|b| {
                        b.tables_catalog
                            .iter()
                            .flat_map(|t| &t.metrics)
                            .any(|v| self.matches(v, m))
                    })
                    .count(),
            )
        });
        metrics
    }
    fn plans(
        &self,
        s: &Session,
        venue: &pc_core::venue_blueprints::VenueBlueprintPack,
    ) -> Vec<Plan> {
        let mut plans = vec![];
        for t in &s.tables {
            let mut p = Plan {
                id: t.id.clone(),
                ..Plan::default()
            };
            if let Some(task) = self.classify(t) {
                p.role = task.name.clone();
                let layout = super::table_layouts::lookup(t);
                if let Some(layout) = &layout {
                    p.fields = layout.fields(t, &s.pending);
                }
                let omit = self.skip(t);
                let mut known = task.recommended.clone();
                known.extend_from_slice(&task.optional);
                known.extend_from_slice(&self.custom);
                for (i, h) in t.columns.iter().enumerate().skip(1) {
                    if omit.contains(&i) {
                        p.auxiliary.push(h.clone());
                        continue;
                    }
                    let names: Vec<_> = known.iter().filter(|m| self.matches(h, m)).collect();
                    if names.is_empty()
                        && !any(h, &self.descriptors)
                        && !layout.as_ref().is_some_and(|l| l.maps(h))
                    {
                        p.review.push(h.clone());
                    }
                    let measured = t.rows.iter().enumerate().any(|(r, row)| {
                        pd::cell_item(t, &s.pending, r, i).is_none()
                            && row.get(i).is_some_and(|v| {
                                v.trim() != "999" && v.chars().any(|c| c.is_ascii_digit())
                            })
                    });
                    for m in names {
                        let dest = if measured {
                            &mut p.observed
                        } else {
                            &mut p.pending
                        };
                        if !dest.contains(m) {
                            dest.push(m.clone());
                        }
                    }
                }
                p.suggestions = self
                    .candidates(task, venue)
                    .into_iter()
                    .filter(|m| {
                        !p.observed.contains(m)
                            && !p.pending.contains(m)
                            && !p.fields.iter().any(|k| self.matches(k, m))
                    })
                    .collect();
            } else if let Some(role) = self.roles.iter().find(|r| {
                any(&t.caption, &r.signals) || t.columns.iter().any(|c| any(c, &r.signals))
            }) {
                p.role = role.name.clone();
            } else {
                continue;
            }
            plans.push(p);
        }
        for exp in &s.experiments {
            if let Some(task) = self.task(&format!("{} {}", exp.title, exp.metrics)) {
                if !plans.iter().any(|p| p.role == task.name) {
                    let candidates = self.candidates(task, venue);
                    let (review, suggestions) = candidates
                        .into_iter()
                        .partition(|m| self.matches(&exp.metrics, m));
                    plans.push(Plan {
                        id: exp.id.clone(),
                        role: task.name.clone(),
                        review,
                        suggestions,
                        ..Plan::default()
                    });
                }
            }
        }
        plans
    }
}
pub(crate) fn plan(ws: &Path, journal: Option<&str>, s: &Session) -> Vec<Plan> {
    let rules = policy();
    if rules.tasks.is_empty() || (s.tables.is_empty() && s.experiments.is_empty()) {
        return vec![];
    }
    let venue = journal
        .map(|j| pc_core::venue_blueprints::load(ws, j))
        .unwrap_or_default();
    rules.plans(s, &venue)
}
pub(crate) fn markdown(dir: &Path, journal: Option<&str>) -> String {
    let Ok(s) = Session::load_in(&dir.join("draft")) else {
        return String::new();
    };
    let Some(ws) = dir.parent().and_then(Path::parent) else {
        return String::new();
    };
    let mut md = String::new();
    for p in plan(ws, journal, &s) {
        let mut lines = String::new();
        for (title, values) in [
            ("已有數值", p.observed),
            ("尚無數值", p.pending),
            ("待補欄位", p.fields),
            ("另列分析", p.auxiliary),
            ("請確認用途", p.review),
            ("候選測度", p.suggestions),
        ] {
            if !values.is_empty() {
                lines += &format!(
                    "- {title}　{}\n",
                    values.join("、").replace(['\n', '\r'], " ")
                );
            }
        }
        if !lines.is_empty() {
            md += &format!(
                "\n### {} · {}\n\n{}",
                p.id.replace(['\n', '\r'], " "),
                p.role,
                lines
            );
        }
    }
    if md.is_empty() {
        return md;
    }
    format!(
        "\n\n## 測度與表格規劃\n\n以下依實驗記錄整理，候選測度不列入必做項目。已有數值不代表所有模型皆已完成。\n{md}"
    )
}

pub(super) fn guidance(c: &super::Ctx, s: &Session) -> String {
    if c.scope.chapter_id().is_some() {
        return String::new();
    }
    let mut out = String::new();
    for p in plan(&c.ws, super::meta::read_meta(&c.dir).journal.as_deref(), s) {
        if !p.observed.is_empty() || !p.auxiliary.is_empty() {
            out += &format!(
                "\n{} primary measures with data: {}. Separate secondary columns: {}. Use only reported cells. Never infer missing values or substitute intervals.",
                p.id,
                p.observed.join(", "),
                p.auxiliary.join(", ")
            );
        }
    }
    out
}
pub(super) fn omit(t: &ResultTable) -> Vec<usize> {
    policy().skip(t)
}
pub(super) fn project(t: &ResultTable, tsv: &str) -> String {
    let omit = omit(t);
    project_omitting(t, tsv, &omit)
}
fn project_omitting(t: &ResultTable, tsv: &str, omit: &[usize]) -> String {
    if omit.is_empty() {
        return tsv.to_owned();
    }
    let mut lines = tsv.lines();
    let headers: Vec<_> = lines.next().unwrap_or("").split('\t').collect();
    let drop: Vec<_> = headers
        .iter()
        .enumerate()
        .filter(|(_, h)| omit.iter().any(|&i| norm(&t.columns[i]) == norm(h)))
        .map(|(i, _)| i)
        .collect();
    tsv.lines()
        .map(|line| {
            line.split('\t')
                .enumerate()
                .filter(|(i, _)| !drop.contains(i))
                .map(|(_, v)| v)
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn match_terms() {
        assert!(has("測試分類", "分類"));
        assert!(has("ROC-AUC (%)", "roc auc"));
        assert!(!has("AUPRC", "auc"));
        assert!(!has("Jaccard", "acc"));
        let mut rules = Policy::default();
        rules.aliases.insert("area".into(), vec!["AUC".into()]);
        rules.aliases.insert("pr".into(), vec!["PR AUC".into()]);
        assert!(!rules.matches("PR-AUC", "area"));
        assert!(rules.matches("PR-AUC", "pr"));
    }
    #[test]
    fn classify_before_suggesting() {
        let policy: Policy = serde_json::from_value(serde_json::json!({
        "tasks":[{"name":"task","signals":["score"],"recommended":["score","ratio","other"]}],
        "roles":[{"name":"cohort","signals":["age"]}],
        "auxiliary":["position range"],"custom":["personal"],"exempt":["ordering"]
        }))
        .unwrap();
        let mut s = Session::default();
        let t = ResultTable {
            caption: "Score comparison".into(),
            columns: [
                "label",
                "Score",
                "Position range",
                "Ratio",
                "Personal",
                "unknown",
            ]
            .map(String::from)
            .to_vec(),
            rows: vec![
                ["a", "0.5", "1-2", "999", "7", "3"]
                    .map(String::from)
                    .to_vec(),
            ],
            ..Default::default()
        };
        s.tables.push(t.clone());
        s.tables.push(ResultTable {
            caption: "Age".into(),
            ..t.clone()
        });
        let p = policy.plans(&s, &Default::default());
        assert_eq!(p[0].observed, ["score", "personal"]);
        assert_eq!(p[0].pending, ["ratio"]);
        assert_eq!(p[0].review, ["unknown"]);
        assert_eq!(p[0].suggestions, ["other"]);
        assert_eq!(p[1].role, "cohort");
        assert!(p[1].suggestions.is_empty());
        assert_eq!(policy.skip(&t), [2]);
        assert_eq!(
            project_omitting(
                &t,
                "label\tScore\tPosition range\tRatio\nA\t0.5\t1-2\t999",
                &policy.skip(&t)
            ),
            "label\tScore\tRatio\nA\t0.5\t999"
        );
        assert!(
            policy
                .skip(&ResultTable {
                    caption: "Score ordering".into(),
                    ..t.clone()
                })
                .is_empty()
        );
        assert!(Policy::default().skip(&t).is_empty());
    }
}
