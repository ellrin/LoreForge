//! Automatic comparisons must describe the columns that survived evidence
//! selection. The plan may mention further analyses that have no results yet.
use lore_plot::{Panel, Spec, Table};
use serde_json::Value;
use std::collections::BTreeSet;

fn field(name: &str) -> Result<String, String> {
    let name = name.trim();
    // Source headers are data. Never interpret a command from a table
    // or a category as part of the author's LaTeX.
    if name.is_empty()
        || name.chars().count() > 140
        || name.contains(['\\', '{', '}', '$', '^', '~'])
        || name.chars().any(char::is_control)
    {
        return Err("圖說含不適合直接排印的欄名，請在圖表編輯器核對".into());
    }
    let words = name.replace('_', " ");
    if super::clean_english_latex(&words).is_none() {
        return Err("請提供可排印的英文量測欄名".into());
    }
    Ok(words)
}

fn interval(t: &Table, p: &Panel) -> Result<Option<String>, String> {
    if p.kind != "bar" {
        return Ok(None);
    }
    let mut labels = BTreeSet::new();
    for line in &p.series {
        if line.rest.get("hidden") == Some(&Value::Bool(true)) {
            continue;
        }
        let [Some(lo), Some(hi)] =
            ["err_low", "err_high"].map(|k| line.rest.get(k).and_then(Value::as_str))
        else {
            continue;
        };
        let Some(base) = lo
            .strip_suffix("_lower")
            .filter(|b| Some(*b) == hi.strip_suffix("_upper"))
        else {
            continue;
        };
        let index = |v: &str| t.columns.iter().position(|c| c == v);
        let (Some(a), Some(b), Some(y)) = (index(lo), index(hi), line.y.as_deref().and_then(index))
        else {
            continue;
        };
        if !t.rows.iter().any(|row| {
            [y, a, b]
                .into_iter()
                .all(|i| row.get(i).is_some_and(Value::is_number))
        }) {
            continue;
        }
        // Only call the reported limits a CI if the source says so. In
        // particular, never infer a confidence level from the width.
        let source = base.split_whitespace().collect::<Vec<_>>();
        if source.last().is_some_and(|s| s.eq_ignore_ascii_case("ci"))
            && (source.len() == 1
                || source.len() == 2
                    && source[0]
                        .strip_suffix('%')
                        .and_then(|s| s.parse::<f64>().ok())
                        .is_some_and(|n| n > 0. && n < 100.))
        {
            labels.insert(field(base)?);
        } else {
            labels.insert("interval".to_owned());
        }
    }
    Ok(match labels.len() {
        0 => None,
        1 => Some(format!(
            "Error bars show the reported {} where available.",
            labels.first().unwrap()
        )),
        _ => Some("Error bars show reported intervals where available.".to_owned()),
    })
}

pub(super) fn comparison(spec: &Spec) -> Result<Option<String>, String> {
    let mut clauses = Vec::new();
    for (i, p) in spec.panels.iter().enumerate() {
        if !matches!(
            p.kind.as_str(),
            "bar" | "line" | "area" | "dumbbell" | "radar" | "pie"
        ) {
            return Ok(None);
        }
        let t = spec.table_of(p).ok_or("圖說缺少圖表來源")?;
        let take = match p.kind.as_str() {
            "pie" => 1,
            "dumbbell" => 2,
            _ => usize::MAX,
        };
        let mut measurements = vec![];
        let mut axes = BTreeSet::new();
        for line in p
            .series
            .iter()
            .filter(|s| s.rest.get("hidden") != Some(&Value::Bool(true)))
            .take(take)
        {
            let y = line
                .y
                .as_deref()
                .filter(|y| t.has(y))
                .ok_or("找不到可見數列的量測欄")?;
            measurements.push(field(y)?);
            if let Some(x) = line.x.as_ref().or(p.x.as_ref()).filter(|x| t.has(x)) {
                axes.insert(field(x)?);
            }
        }
        if measurements.is_empty() {
            return Err("沒有可用於圖說的量測欄".into());
        }
        let mut text = if spec.panels.len() > 1 {
            format!("Panel {}. ", i + 1)
        } else {
            String::new()
        };
        text.push_str(&measurements.join(", "));
        if axes.len() == 1 {
            let name = axes.first().unwrap();
            let axis = if name.len() > 1 && name.bytes().skip(1).all(|b| b.is_ascii_lowercase()) {
                name.to_ascii_lowercase()
            } else {
                name.clone()
            };
            text.push_str(&format!(" by {axis}"));
        } else {
            text.push_str(" across the displayed observations");
        }
        text.push('.');
        if let Some(note) = interval(t, p)? {
            text.push(' ');
            text.push_str(&note);
        }
        clauses.push(text);
    }
    Ok((!clauses.is_empty()).then(|| clauses.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample() -> Spec {
        Spec::from_value(json!({"lore_plot":1,"caption":"The planned analysis and a second endpoint.",
    "data":{"R":{"columns":["Group","Response","Count","95% CI_lower","95% CI_upper"],
    "rows":[["one",0.5,2,0.4,0.7],["two",0.6,4,null,null],["three",0.3,8,null,null],["four",0.2,9,null,null]]}},
    "panels":[{"type":"bar","x":"Group","data":"R","series":[{"y":"Response","err_low":"95% CI_lower","err_high":"95% CI_upper"},{"y":"Count","hidden":true}]}]})).unwrap()
    }
    #[test]
    fn caption_tracks_binding_after_sort_and_omission() {
        let mut s = sample();
        s.data.get_mut("R").unwrap().rows.reverse();
        assert_eq!(
            comparison(&s).unwrap().unwrap(),
            "Response by group. Error bars show the reported 95% CI where available."
        );
        let cap = lore_notation::unicode::prose_to_latex(&comparison(&s).unwrap().unwrap());
        let tex = lore_plot::figure::figure_block("figures/test.pdf", &cap, "fig:test", false);
        assert!(tex.contains(r"95\% CI"));
        assert!(!tex.contains(r"95\\% CI"));
        s.data.get_mut("R").unwrap().rows.pop();
        assert_eq!(comparison(&s).unwrap().unwrap(), "Response by group.");
        s.panels[0].series[1].rest.remove("hidden");
        assert_eq!(
            comparison(&s).unwrap().unwrap(),
            "Response, Count by group."
        );
    }
    #[test]
    fn different_charts_and_untrusted_names() {
        let mut s = sample();
        s.panels[0].kind = "line".into();
        let mut more = s.panels[0].clone();
        more.series.remove(0);
        more.series[0].rest.remove("hidden");
        s.panels.push(more);
        assert_eq!(
            comparison(&s).unwrap().unwrap(),
            "Panel 1. Response by group. Panel 2. Count by group."
        );
        assert!(field("bad\\\\command").is_err());
        assert_eq!(field("A_B").unwrap(), "A B");
        s.panels[1].kind = "heatmap".into();
        assert!(comparison(&s).unwrap().is_none());
    }
}
