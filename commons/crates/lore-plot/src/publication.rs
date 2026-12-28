//! Journal-independent evidence requirements, before style selection and after binding.
//! Never count the error of an estimate as a second observation.
use crate::{Panel, Spec, Table};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn value(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|v| v.is_finite())
}
fn uncertainty(name: &str) -> bool {
    let l = name.to_lowercase();
    let words: Vec<_> = l.split(|c: char| !c.is_alphanumeric()).collect();
    let words: Vec<_> = words.into_iter().filter(|w| !w.is_empty()).collect();
    words.iter().enumerate().any(|(i, w)| {
        // `AIS 3 or lower` names a group, not the lower end of an interval
        if matches!(*w, "lower" | "upper") && i > 0 && matches!(words[i - 1], "or" | "and") {
            return false;
        }
        matches!(
            *w,
            "sd" | "se"
                | "sem"
                | "std"
                | "stderr"
                | "interval"
                | "ci"
                | "lower"
                | "upper"
                | "err"
                | "error"
                | "iqr"
                | "lci"
                | "uci"
                | "95ci"
                | "區間"
                | "標準差"
                | "信賴區間"
        )
    })
}
fn col(t: &Table, c: &str) -> Option<usize> {
    t.columns.iter().position(|x| x == c)
}
fn category(v: &Value) -> Option<String> {
    if let Some(n) = value(v) {
        return Some(n.to_string());
    }
    let s = v.as_str()?.trim();
    (!matches!(s, "" | "—" | "–" | "-" | "NA" | "N/A")).then(|| s.to_lowercase())
}
#[derive(Default)]
struct Evidence {
    groups: BTreeMap<String, BTreeMap<String, f64>>,
    repeated: bool,
}
impl Evidence {
    fn add(&mut self, k: String, metric: &str, y: f64) {
        if self
            .groups
            .entry(k)
            .or_default()
            .insert(metric.into(), y)
            .is_some()
        {
            self.repeated = true
        }
    }
    fn check(&self) -> Result<(), String> {
        let n = self.groups.len();
        if n < 2 {
            return Err(format!(
                "只有 {n} 個有效類別，請把估計值和區間寫入正文或表格"
            ));
        }
        let mut by_metric: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        for row in self.groups.values() {
            for (name, y) in row {
                by_metric.entry(name).or_default().push(*y);
            }
        }
        if by_metric
            .values()
            .any(|v| v.len() >= 4 && v.iter().any(|x| *x != v[0]))
        {
            return Ok(());
        }
        // A short series must be part of a real paired comparison. One
        // unrelated value, an error bound or an unseen series cannot qualify it.
        if by_metric.values().filter(|v| v.len() >= 2).count() < 2 {
            return Err(
                "單一數列需要至少四個有變化的有效觀測。請保留原資料，以正文或表格呈現。".into(),
            );
        }
        if !by_metric
            .values()
            .any(|v| v.len() >= 2 && v.iter().any(|x| *x != v[0]))
        {
            return Err(format!(
                "{n} 個有效類別沒有可比較的變化，請以正文或表格報告"
            ));
        }
        let rows: Vec<_> = self.groups.values().collect();
        for (i, a) in rows.iter().enumerate() {
            for b in &rows[i + 1..] {
                let mut pairs = Vec::new();
                for (name, y) in *a {
                    if let Some(z) = b.get(name) {
                        pairs.push((*y, *z));
                    }
                }
                if pairs.len() >= 2
                    && pairs.iter().any(|p| p != &pairs[0])
                    && pairs.iter().any(|(a, b)| a != b)
                {
                    return Ok(());
                }
            }
        }
        Err(format!(
            "{n} 個有效類別未形成可比較的多組差異或配對變化。請用正文或表格呈現數值與區間，或提供逐次觀測"
        ))
    }
}
/// For automatic comparison plots from a result table (first column = category).
pub fn comparison(t: &Table) -> Result<(), String> {
    let mut e = Evidence::default();
    for r in &t.rows {
        let Some(k) = r.first().and_then(category) else {
            continue;
        };
        for (c, v) in t.columns.iter().zip(r).skip(1) {
            if !uncertainty(c)
                && let Some(y) = value(v)
            {
                e.add(k.clone(), c, y);
            }
        }
    }
    e.check()
}
fn bound(t: &Table, p: &Panel) -> Result<(), String> {
    // Match the chart implementations. A leftover field from a previous
    // chart kind must never provide evidence for the current one.
    let shown: Vec<_> = p
        .series
        .iter()
        .filter(|s| s.rest.get("hidden") != Some(&Value::Bool(true)))
        .collect();
    let kind = p.kind.as_str();
    if matches!(kind, "bar" | "line" | "area" | "pie" | "radar" | "dumbbell") {
        let take = match kind {
            "pie" => 1,
            "dumbbell" if shown.len() < 2 => return Err("配對圖需要兩個可見數列".into()),
            "dumbbell" => 2,
            _ => shown.len(),
        };
        let mut ys = BTreeSet::new();
        let mut errors = BTreeSet::new();
        for s in shown.into_iter().take(take) {
            let y = s.y.as_ref().ok_or("缺少可見量測值")?;
            if !ys.insert(y) {
                return Err("重複使用同一量測欄".into());
            }
            errors.extend(s.err.iter().map(String::as_str));
            let limits = ["err_low", "err_high"].map(|key| s.rest.get(key).and_then(Value::as_str));
            if limits[0].is_some() != limits[1].is_some() {
                return Err("請同時指定區間上下界欄位".into());
            }
            if let [Some(lo), Some(hi)] = limits {
                if lo == hi || s.err.is_some() {
                    return Err("請用不同欄位記錄上下界，不能同時指定對稱誤差".into());
                }
                let (Some(lower), Some(upper), Some(estimate)) =
                    (col(t, lo), col(t, hi), col(t, y))
                else {
                    return Err("估計值或區間欄不存在".into());
                };
                for (index, row) in t.rows.iter().enumerate() {
                    let get = |i| row.get(i).and_then(value);
                    match (get(estimate), get(lower), get(upper)) {
                        (_, None, None) => {}
                        (Some(v), Some(a), Some(b)) if a <= v && v <= b => {}
                        _ => return Err(format!("第 {} 列區間與估計值不符", index + 1)),
                    }
                }
            }
            if let Some(name) = s.err.as_deref() {
                let Some(j) = col(t, name) else {
                    return Err("找不到誤差欄".into());
                };
                if t.rows
                    .iter()
                    .any(|r| r.get(j).and_then(value).is_some_and(|v| v < 0.))
                {
                    return Err("誤差幅度不得為負數".into());
                }
            }
            for name in limits.into_iter().flatten() {
                if !t.has(name) {
                    return Err("找不到指定的區間欄".into());
                }
                errors.insert(name);
            }
        }
        if kind == "bar" {
            let opts = &p.rest.get("opts");
            let option = |k: &str| opts.and_then(|v| v.get(k));
            let axis = if option("horizontal") == Some(&Value::Bool(true)) {
                "xaxis"
            } else {
                "yaxis"
            };
            if option("zoom") == Some(&Value::Bool(true))
                || p.rest.get(axis).is_some_and(|a| {
                    a.get("min").and_then(value).is_some_and(|x| x > 0.)
                        || a.get("max").and_then(value).is_some_and(|x| x < 0.)
                })
            {
                return Err("長條圖數值軸必須包含零點，細微差異請改用點圖".into());
            }
            if option("mode").and_then(Value::as_str) == Some("percent") && ys.len() < 2 {
                return Err("百分比堆疊需要至少兩個組成部分".into());
            }
        }
        let x = p.x.as_deref().and_then(|c| col(t, c)).ok_or("缺少比較軸")?;
        let mut e = Evidence::default();
        for c in ys {
            if uncertainty(c) || errors.contains(c.as_str()) {
                return Err("不能將誤差或區間欄當成獨立的比較數列".into());
            }
            let j = col(t, c).ok_or("缺少數值欄")?;
            if j == x {
                return Err("比較軸不能重複當成量測值".into());
            }
            let mut count = 0;
            for row in &t.rows {
                if let (Some(k), Some(v)) =
                    (row.get(x).and_then(category), row.get(j).and_then(value))
                {
                    if kind == "pie" && v <= 0. {
                        return Err("圓餅圖需要正值的占比資料".into());
                    }
                    count += 1;
                    e.add(k, c, v);
                }
            }
            if count < 2 {
                return Err(format!("{c} 少於兩個可比較的觀測值"));
            }
        }
        if e.repeated {
            return Err("同類別有重複觀測，請用配對點圖或分布圖呈現原始值".into());
        }
        return e.check();
    }
    // Count complete records per rendered series. Missing x and missing y
    // on different rows do not make one point. A hidden series cannot
    // increase the sample size of a visible one.
    let first = shown.first().and_then(|s| s.y.as_ref());
    let sample = |fields: &[Option<&String>]| -> Result<(), String> {
        let cols = fields
            .iter()
            .map(|name| name.and_then(|n| col(t, n)))
            .collect::<Option<Vec<_>>>()
            .ok_or("量測欄位不完整")?;
        let n = t
            .rows
            .iter()
            .filter(|r| cols.iter().all(|&j| r.get(j).and_then(value).is_some()))
            .take(4)
            .count();
        if n < 4 {
            return Err("有效資料不足以顯示關係或分布，請保留為文字或表格".into());
        }
        Ok(())
    };
    let x = p.x.as_ref();
    let y = p.y.as_ref();
    match kind {
        "scatter" => sample(&[x, y.or(first)]),
        "bland" => sample(&[first, shown.first().and_then(|s| s.y2.as_ref())]),
        "contour" | "surface" | "scatter3d" => sample(&[x, y, p.z.as_ref().or(first)]),
        "km" => sample(&[x, p.event.as_ref()]),
        "box" | "violin" | "ridge" if p.group.is_some() => sample(&[y.or(first)]),
        "heatmap" => {
            let cols: Vec<_> = if p.series.is_empty() {
                t.columns
                    .iter()
                    .enumerate()
                    .filter(|(j, c)| x.map_or(*j != 0, |name| name != *c))
                    .map(|(j, _)| j)
                    .collect()
            } else {
                shown
                    .iter()
                    .filter_map(|s| col(t, s.y.as_ref()?))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            };
            let cells = t
                .rows
                .iter()
                .map(|r| {
                    cols.iter()
                        .filter(|&&j| r.get(j).and_then(value).is_some())
                        .count()
                })
                .sum::<usize>();
            if cells < 4 {
                return Err("熱圖至少需要四個有效格值".into());
            }
            Ok(())
        }
        _ if shown.is_empty() => Err("沒有有效的可見數列".into()),
        _ => shown.iter().try_for_each(|s| match kind {
            "roc" | "pr" if s.score.is_none() => sample(&[s.x.as_ref().or(x), s.y.as_ref()]),
            "roc" | "pr" | "calib" | "dca" => sample(&[s.score.as_ref(), s.truth.as_ref()]),
            _ => sample(&[s.y.as_ref()]),
        }),
    }
}
pub fn check(s: &Spec) -> Result<(), String> {
    for (i, p) in s.panels.iter().enumerate() {
        if crate::equation::eq_of(p).is_some() {
            continue;
        }
        let t = s.table_of(p).ok_or("圖表缺少來源資料")?;
        bound(t, p).map_err(|e| format!("第 {} 格無法作為論文圖。{e}", i + 1))?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_named_or_lower_is_not_an_interval_column() {
        assert!(!uncertainty("AIS 3 or lower delta AUROC") && !uncertainty("Grade 4 and upper"));
        assert!(uncertainty("lower") && uncertainty("AUROC lower") && uncertainty("95% CI upper"));
    }
    use serde_json::json;
    fn spec(rows: Value) -> Spec {
        Spec::from_value(
            json!({"lore_plot":1,"data":{"A":{"columns":["group","y","z","y_sd"],"rows":rows}},
      "panels":[{"type":"bar","x":"group","data":"A","series":[{"y":"y","err":"y_sd"}]}]}),
        )
        .unwrap()
    }
    #[test]
    fn compare_only_visible_information() {
        for rows in [
            json!([["a", 1, null, 0.1]]),
            json!([
                ["a", 1, null, 0.1],
                ["b", 2, null, 0.2],
                ["c", null, null, 0.3]
            ]),
            json!([["a", 1], ["b", 1], ["c", 1]]),
        ] {
            let s = spec(rows);
            assert!(comparison(&s.data["A"]).is_err());
            assert!(check(&s).is_err());
        }
        let mut s = spec(json!([["a", 1, 3], ["b", 2, 4]]));
        assert!(comparison(&s.data["A"]).is_ok());
        assert!(check(&s).is_err());
        s.panels[0].series.push(crate::Series {
            y: Some("z".into()),
            ..Default::default()
        });
        assert!(check(&s).is_ok());
        s.panels[0].series[1]
            .rest
            .insert("hidden".into(), true.into());
        assert!(check(&s).is_err());
    }
    #[test]
    fn style_and_other_panels_cannot_rescue_a_single_estimate() {
        let mut s = spec(json!([
            ["a", 1, 1],
            ["b", 0, null],
            ["c", -1, null],
            ["d", 2, null]
        ]));
        assert!(check(&s).is_ok());
        let mut p = s.panels[0].clone();
        p.series[0].y = Some("z".into());
        s.panels.push(p);
        for style in ["clean", "other"] {
            s.style = Some(style.into());
            assert!(check(&s).unwrap_err().contains("第 2 格"));
        }
        s.panels[1].kind = "scatter".into();
        assert!(check(&s).is_err());
    }

    #[test]
    fn only_rendered_values_can_qualify_a_panel() {
        let mut s = spec(json!([["a", 1, 9, 0.2], ["b", 2, 8, 0.4]]));
        s.panels[0].series[0].score = Some("z".into());
        s.panels[0].series[0].y2 = Some("z".into());
        assert!(check(&s).is_err());
        s.panels[0].series.push(crate::Series {
            y: Some("z".into()),
            ..Default::default()
        });
        s.panels[0].kind = "pie".into();
        assert!(check(&s).is_err());
        s.panels[0].kind = "bar".into();
        assert!(check(&s).is_ok());
        s.panels[0].rest.insert("yaxis".into(), json!({"min":0.9}));
        assert!(check(&s).is_err());
        s.panels[0].rest.clear();
        s.panels[0].series[0]
            .rest
            .insert("err_low".into(), json!("z"));
        s.panels[0].series[0]
            .rest
            .insert("err_high".into(), json!("y_sd"));
        assert!(check(&s).is_err());
    }
    #[test]
    fn count_joint_observations_on_the_selected_axes() {
        let mut s = spec(json!([
            [0, 1, null],
            [1, null, 2],
            [2, null, 4],
            [3, null, 3],
            [4, null, 6]
        ]));
        s.panels[0].kind = "scatter".into();
        s.panels[0].y = Some("y".into());
        s.panels[0].series.push(crate::Series {
            y: Some("z".into()),
            ..Default::default()
        });
        assert!(check(&s).is_err());
        s.panels[0].y = Some("z".into());
        assert!(check(&s).is_ok());
        s.panels[0].kind = "bland".into();
        s.panels[0].series[0].y2 = Some("z".into());
        assert!(check(&s).is_err());
    }

    #[test]
    fn three_estimates_with_errors_do_not_make_a_paper_figure() {
        let mut s = spec(json!([
            ["a", 1, 2, 0.1],
            ["b", 2, null, 0.2],
            ["c", 3, null, 0.3]
        ]));
        assert!(comparison(&s.data["A"]).is_err());
        for kind in [
            "bar", "line", "area", "pie", "radar", "heatmap", "violin", "box",
        ] {
            s.panels[0].kind = kind.into();
            assert!(check(&s).is_err(), "{kind}");
        }
        s.panels[0].kind = "bar".into();
        s.data
            .get_mut("A")
            .unwrap()
            .rows
            .push(vec![json!("d"), json!(4)]);
        assert!(check(&s).is_ok());
    }

    #[test]
    fn intervals_cannot_be_inverted_partial_or_used_as_extra_measures() {
        let mut s = spec(json!([
            ["a", 2, 1, 2.3],
            ["b", 3, 2, 4],
            ["c", 4, null, null],
            ["d", 5, 4, 7]
        ]));
        let series = &mut s.panels[0].series[0];
        series.err = None;
        series.rest.insert("err_low".into(), json!("z"));
        series.rest.insert("err_high".into(), json!("y_sd"));
        assert!(check(&s).is_ok());
        for upper in [json!(null), json!(1.5), json!(0)] {
            s.data.get_mut("A").unwrap().rows[0][3] = upper;
            assert!(check(&s).is_err());
        }
    }
}
