//! Optional, private manuscript layouts. Match by source schema, never table number.
//! Keep each result editable in the normal table editor. A planned field has no
//! data unless its source column exists and survived pending-cell masking.
use pc_core::draft::session::ResultTable;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Layout {
    context: Vec<String>,
    required: Vec<String>,
    #[serde(default)]
    omit: Vec<String>,
    #[serde(default)]
    pub(super) panels: Vec<Panel>,
    #[serde(default)]
    caption: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    terms: BTreeMap<String, BTreeMap<String, String>>,
}
#[derive(Deserialize)]
pub(super) struct Panel {
    title: String,
    fields: Vec<Field>,
}
#[derive(Deserialize)]
struct Field {
    key: String,
    heading: String,
    #[serde(default)]
    interval: String,
    #[serde(default)]
    aliases: Vec<String>,
}

fn plain(s: &str) -> bool {
    !s.trim().is_empty()
        && !s.chars().any(|c| {
            c.is_control() || matches!(c, '\\' | '{' | '}' | '$' | '^' | '~' | '&' | '#' | '_')
        })
}
fn digits(s: &str) -> Vec<&str> {
    s.split(|c: char| !c.is_ascii_digit())
        .filter(|w| !w.is_empty())
        .collect()
}
impl Field {
    fn index(&self, headers: &[String]) -> Option<usize> {
        headers
            .iter()
            .position(|h| h == &self.key || self.aliases.contains(h))
    }
}
impl Layout {
    fn valid(&self, t: &ResultTable) -> bool {
        if self.required.is_empty()
            || self.context.is_empty()
            || !self
                .context
                .iter()
                .all(|x| !x.is_empty() && t.caption.to_lowercase().contains(&x.to_lowercase()))
            || !self.required.iter().all(|s| t.columns.contains(s))
            || t.columns.iter().collect::<BTreeSet<_>>().len() != t.columns.len()
        {
            return false;
        }
        if self.panels.is_empty() {
            return true;
        }
        let n = self.panels[0].fields.len();
        if n == 0
            || !plain(&self.caption)
            || !plain(&self.note)
            || t.rows.is_empty()
            || t.rows.iter().any(|r| r.len() != t.columns.len())
        {
            return false;
        }
        let mut used = BTreeSet::new();
        used.insert(0);
        let mut keys = BTreeSet::new();
        for panel in &self.panels {
            if !plain(&panel.title) || panel.fields.len() != n {
                return false;
            }
            for f in &panel.fields {
                if !plain(&f.heading) || f.key.trim().is_empty() || !keys.insert(&f.key) {
                    return false;
                }
                let indices: Vec<_> = t
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| *h == &f.key || f.aliases.contains(h))
                    .collect();
                if indices.len() > 1 || indices.first().is_some_and(|(i, _)| !used.insert(*i)) {
                    return false;
                }
            }
        }
        // Defer to the standard renderer on unexpected columns or an ambiguous source.
        used.len() > 1
            && t.columns
                .iter()
                .enumerate()
                .all(|(i, h)| used.contains(&i) || self.omit.contains(h))
    }
    pub(super) fn maps(&self, h: &str) -> bool {
        self.panels
            .iter()
            .flat_map(|p| &p.fields)
            .any(|f| f.key == h || f.aliases.iter().any(|k| k == h))
    }
    pub(super) fn fields(
        &self,
        t: &ResultTable,
        pending: &[pc_core::draft::pending::PendingItem],
    ) -> Vec<String> {
        let mut fields = vec![];
        for f in self.panels.iter().flat_map(|p| &p.fields) {
            let Some(i) = f.index(&t.columns) else {
                fields.push(f.key.clone());
                continue;
            };
            let mut missing = false;
            let mut interval = false;
            for (r, row) in t.rows.iter().enumerate() {
                if pc_core::draft::pending::cell_item(t, pending, r, i).is_some()
                    || matches!(
                        row[i].trim(),
                        "" | "?" | "999" | "TBD" | "pending" | "—" | "-"
                    )
                {
                    missing = true;
                } else if !f.interval.is_empty() {
                    // The estimate alone cannot stand in for its uncertainty.
                    let parts = row[i]
                        .split(|c: char| !c.is_ascii_digit() && c != '.')
                        .filter(|w| w.parse::<f64>().is_ok())
                        .count();
                    if parts < 3 {
                        interval = true;
                    }
                }
            }
            if missing {
                fields.push(f.key.clone());
            }
            if interval {
                fields.push(format!("{} ({})", f.key, f.interval));
            }
        }
        fields
    }
    pub(super) fn terms(&self, grid: &mut [Vec<String>]) {
        if let Some((headers, rows)) = grid.split_first_mut() {
            for (i, h) in headers.iter().enumerate() {
                if let Some(map) = self.terms.get(h) {
                    for row in rows.iter_mut() {
                        if let Some(cell) = row.get_mut(i) {
                            if let Some(v) = map.get(cell) {
                                if plain(v)
                                    && cell != "999"
                                    && cell.chars().any(char::is_alphabetic)
                                    && digits(v) == digits(cell)
                                {
                                    *cell = v.clone();
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    fn arranged(&self, grid: &[Vec<String>]) -> Option<Vec<Vec<String>>> {
        let headers = grid.first()?;
        let mut output = vec![];
        for panel in &self.panels {
            let mut headings = vec![panel.title.clone()];
            headings.extend(panel.fields.iter().map(|f| f.heading.clone()));
            output.push(headings);
            for row in &grid[1..] {
                let mut values = vec![row.first()?.clone()];
                for f in &panel.fields {
                    let v = match f.index(headers) {
                        Some(i) => row.get(i)?.as_str(),
                        None => "999",
                    };
                    values.push(if v == "999" { "---" } else { v }.into());
                }
                output.push(values);
            }
        }
        Some(output)
    }
    pub(super) fn render(
        &self,
        grid: &[Vec<String>],
        label: &str,
        style: &pc_core::textable::Style,
        geom: &pc_core::table_layout::DocGeometry,
        policy: &pc_core::table_compliance::TableTypePolicy,
    ) -> Option<(String, Vec<String>)> {
        if self.panels.is_empty() || grid.len() < 2 {
            return None;
        }
        let data = self.arranged(grid)?;
        let mut table = pc_core::textable::from_grid(&data, &self.caption, label, style);
        table.placement = Some("tp".into());
        table.caption_below = false;
        table.stretch = Some("1.18".into());
        table.gaps.fill(None);
        table.colsep = Some("3pt".into());
        table.width = Some("\\linewidth".into());
        table.fill = true;
        let mid = table.rules.get(1)?.clone();
        for i in (0..table.rows.len()).step_by(grid.len()) {
            for cell in &mut table.rows[i] {
                cell.text = format!("\\textbf{{{}}}", cell.text);
            }
            if i > 0 {
                table.rules[i] = mid.clone();
            }
            table.rules[i + 1] = mid.clone();
        }
        // in points from the paper's sizes: a named size is 7 pt in some classes, under the body's floor
        let font = pc_core::table_layout::analyze_with(&table, geom, None, policy).font;
        let body = pc_core::textable::explicit_pt(&font).unwrap_or(policy.body.min_pt);
        // some classes reset the size inside `tabular`: each column sets it again
        table.cols = table.cols.iter().map(|c| format!(">{{\\{font}}}{c}")).collect();
        table.font = Some(font);
        let note = pc_core::textable::size_command(policy.note.preferred_pt.min(body).max(policy.note.min_pt));
        table.after.push(format!(
            "\\begin{{tablenotes}}[flushleft]\n\\{note}\\item {}\n\\end{{tablenotes}}",
            self.note.replace('%', "\\%")
        ));
        let mut packages = style.packages.clone();
        packages.extend(pc_core::textable::needed_packages(&table));
        packages.sort();
        packages.dedup();
        Some((pc_core::textable::render(&table).trim_end().to_string(), packages))
    }
}
pub(super) fn lookup(t: &ResultTable) -> Option<Layout> {
    let file = crate::loreforge_home().shared_file("style/table-layouts.json")?;
    let rules: Vec<Layout> = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    rules.into_iter().find(|r| r.valid(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    // A named size is 7 pt in some classes, under the author's 8 pt floor for a table body.
    #[test]
    fn a_private_layout_is_set_in_the_policys_sizes() {
        let spec: Layout = serde_json::from_value(serde_json::json!({
            "context":["study"],"required":["Name","Value"],"caption":"Results","note":"Dashes indicate pending data.",
            "panels":[{"title":"Development","fields":[{"key":"Value","heading":"Score"}]}]
        }))
        .unwrap();
        let style = crate::find_style("springer-nature").unwrap();
        let grid: Vec<Vec<String>> = [["Name", "Value"], ["A", "0.7"]].iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect();
        let geom = pc_core::table_layout::DocGeometry::for_class("sn-jnl");
        for (rules, body, note) in [("{}", "9pt", "8pt"), (r#"{"body_preferred_pt":8.5,"note_preferred_pt":7.5}"#, "8.5pt", "7.5pt")] {
            let policy = pc_core::table_compliance::resolve_table_type(&serde_json::from_str(rules).unwrap(), Default::default()).unwrap();
            let (tex, packages) = spec.render(&grid, "tab:x", &style, &geom, &policy).unwrap();
            for named in ["\\footnotesize", "\\scriptsize", "\\small\n"] {
                assert!(!tex.contains(named), "{named} in {tex}");
            }
            // the body and, inside `tabular`, every column again; the notes apart
            assert_eq!(tex.matches(&format!("\\fontsize{{{body}}}")).count(), 3, "{tex}");
            assert!(tex.contains(&format!("\\fontsize{{{note}}}")) && tex.contains("\\item Dashes"), "{tex}");
            assert!(packages.contains(&"array".to_string()), "{packages:?}");
            assert_eq!(pc_core::textable::parse(&tex).map(|t| t.cols.len()), Ok(2), "{tex}");
        }
    }

    #[test]
    fn panel_projection_never_borrows_a_neighboring_value() {
        let spec:Layout=serde_json::from_value(serde_json::json!({
 "context":["study"],"required":["Name","Value"],"omit":["Order"],"caption":"Results","note":"Dashes indicate pending data.",
 "panels":[{"title":"Development","fields":[{"key":"measure","aliases":["Value"],"heading":"Score","interval":"CI"}]},
 {"title":"Testing","fields":[{"key":"held","heading":"Test score"}]}],
 "terms":{"Name":{"A1":"A2","B":"\\\\input{x}"}}
 })).unwrap();
        let mut t = ResultTable {
            caption: "Study".into(),
            columns: vec!["Name".into(), "Order".into(), "Value".into()],
            rows: vec![vec!["A1".into(), "3".into(), "0.7".into()]],
            ..Default::default()
        };
        assert!(spec.valid(&t));
        let mut grid = vec![t.columns.clone(), t.rows[0].clone()];
        spec.terms(&mut grid);
        let d = spec.arranged(&grid).unwrap();
        assert_eq!(d[1], ["A1", "0.7"]);
        assert_eq!(d[3], ["A1", "---"]);
        assert_eq!(spec.fields(&t, &[]), ["measure (CI)", "held"]);
        t.columns.push("custom".into());
        t.rows[0].push("0.4".into());
        assert!(!spec.valid(&t));
        t.columns[3] = "measure".into();
        assert!(!spec.valid(&t));
        t.columns[3] = "held".into();
        assert!(spec.valid(&t));
        t.rows[0][2] = "0.7 [0.4, 0.9]".into();
        assert!(spec.fields(&t, &[]).is_empty());
        t.rows[0][3] = "?".into();
        assert_eq!(spec.fields(&t, &[]), ["held"]);
    }
}
