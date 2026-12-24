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

/// The figure's caption: the one the author confirmed on the card, with the note on its error
/// bars; without one, what the columns say.
// The card's caption was dropped for "Panel 1. Wug delta AUROC by Subgroup stratum.".
pub(super) fn of(spec: &Spec, sess: &super::Session, label: &str, caption: &str) -> Result<String, String> {
    let confirmed = super::card::confirmed(sess).and_then(|r| r.cards.iter().find(|x| x.label == label).map(|x| pc_core::draft::names::Renamer::of(r).text(x.caption.trim())));
    let Some(mut text) = confirmed.filter(|x| !x.is_empty()) else {
        return Ok(comparison(spec)?.unwrap_or_else(|| caption.to_owned()));
    };
    if !text.ends_with('.') {
        text.push('.');
    }
    for p in &spec.panels {
        let Some(t) = spec.data.get(p.data.as_deref().unwrap_or_default()).or_else(|| spec.data.values().next()) else { continue };
        if let Some(note) = interval(t, p)?.filter(|n| !text.contains(n.as_str())) {
            text = format!("{text} {note}");
        }
    }
    Ok(text)
}

/// The figure with every name as the paper writes it, the short form where there is one.
// The text said "model pretrained on public images", the figure beside it "proxy checkpoint".
pub(super) fn in_paper_names(spec: Spec, card: &pc_core::draft::card::RecordCard) -> Result<Spec, String> {
    let mut short = card.clone();
    short.terms.iter_mut().filter(|t| t.plain && !t.short.is_empty()).for_each(|t| t.paper = t.short.clone());
    let names = pc_core::draft::names::Renamer::of(&short);
    fn walk(v: &mut Value, f: &impl Fn(&str) -> String) {
        match v {
            Value::String(s) => *s = f(s),
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, f)),
            Value::Object(o) => o.values_mut().for_each(|x| walk(x, f)),
            _ => {}
        }
    }
    let mut v: Value = serde_json::from_str(&spec.to_json()).map_err(|e| e.to_string())?;
    let first = |s: &str| {
        let new = names.text(s);
        // a name that opened the label opens it still
        if new != s && s.starts_with(char::is_uppercase) { new.chars().next().into_iter().flat_map(char::to_uppercase).chain(new.chars().skip(1)).collect() } else { new }
    };
    for part in ["data", "panels", "title"] {
        if let Some(x) = v.get_mut(part) {
            walk(x, &first);
        }
    }
    Spec::from_value(v).map_err(|e| e.to_string())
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
    fn a_figure_carries_the_papers_names_and_the_confirmed_caption() {
        use pc_core::draft::card::{Card, RecordCard, Term};
        let mut spec = sample();
        spec.data.get_mut("R").unwrap().rows[0][0] = json!("Medical proxy checkpoint");
        let card = RecordCard {
            confirmed: true,
            cards: vec![Card { label: "fig:a".into(), caption: "Response of the medical proxy checkpoint in four groups".into(), ..Default::default() }],
            terms: vec![Term { lab: "medical proxy checkpoint".into(), paper: "model pretrained on open images".into(), short: "pretrained model".into(), plain: true, ..Default::default() }],
            ..Default::default()
        };
        let spec = in_paper_names(spec, &card).unwrap();
        assert_eq!(spec.data["R"].rows[0][0], "Pretrained model");
        assert_eq!(spec.panels[0].series[0].y.as_deref(), Some("Response"));
        let sess = crate::draft::Session { record_card: Some(card), ..Default::default() };
        assert_eq!(of(&spec, &sess, "fig:a", "plan").unwrap(), "Response of the model pretrained on open images in four groups. Error bars show the reported 95% CI where available.");
        assert_eq!(of(&spec, &sess, "fig:b", "plan").unwrap(), comparison(&spec).unwrap().unwrap());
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
