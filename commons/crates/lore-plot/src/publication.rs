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
    words.iter().any(|w| {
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
            .any(|v| v.len() >= 3 && v.iter().any(|x| *x != v[0]))
        {
            return Ok(());
        }
        // Any metric with three or more entries at this point is constant.
        if !by_metric.values().any(|v| v.len() == 2 && v[0] != v[1]) {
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
    let mut ys = BTreeSet::new();
    let mut errors = BTreeSet::new();
    let mut xs = BTreeSet::new();
    if let Some(x) = &p.x {
        xs.insert(x);
    }
    for s in &p.series {
        if s.rest.get("hidden") == Some(&Value::Bool(true)) {
            continue;
        }
        if let Some(x) = &s.x {
            xs.insert(x);
        }
        ys.extend(
            [s.y.as_ref(), s.y2.as_ref(), s.score.as_ref()]
                .into_iter()
                .flatten(),
        );
        errors.extend(s.err.iter());
        for key in ["err_low", "err_high"] {
            if let Some(name) = s.rest.get(key).and_then(Value::as_str)
                && !t.has(name)
            {
                return Err("找不到指定的區間欄".into());
            }
        }
    }
    if p.series.is_empty() {
        ys.extend(p.y.iter());
    }
    ys.extend(p.z.iter());
    ys.extend(p.event.iter());
    ys.retain(|c| !errors.contains(c));
    if matches!(
        p.kind.as_str(),
        "bar" | "line" | "area" | "pie" | "radar" | "dumbbell"
    ) {
        let x = p.x.as_deref().and_then(|c| col(t, c)).ok_or("缺少比較軸")?;
        let mut e = Evidence::default();
        for c in ys {
            if uncertainty(c) {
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
    // Other data-backed panels must contain at least a relation or sample.
    // Rows of a matrix can represent several observations in one labelled row.
    let matrix = matches!(
        p.kind.as_str(),
        "heat" | "heatmap" | "matrix" | "confusion" | "corr"
    );
    let mut cols: Vec<_> = ys.iter().filter_map(|c| col(t, c)).collect();
    if cols.is_empty() && (!p.series.is_empty() || p.y.is_some()) {
        return Err("沒有有效的可見數列".into());
    }
    if cols.is_empty() {
        cols = (0..t.columns.len())
            .filter(|j| !xs.contains(&t.columns[*j]))
            .collect()
    }
    let valid = |row: &&Vec<Value>| {
        xs.iter().all(|c| {
            col(t, c)
                .and_then(|j| row.get(j))
                .and_then(category)
                .is_some()
        })
    };
    let counts: Vec<_> = t
        .rows
        .iter()
        .filter(valid)
        .map(|r| {
            cols.iter()
                .filter(|&&j| r.get(j).and_then(value).is_some())
                .count()
        })
        .collect();
    if counts.iter().filter(|&&c| c > 0).count() < 2
        && !(matrix && counts.iter().sum::<usize>() >= 3)
    {
        return Err("有效資料不足以顯示關係或分布，請保留為文字或表格".into());
    }
    Ok(())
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
        let mut s = spec(json!([["a", 1, 1], ["b", 0, null], ["c", -1, null]]));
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
}
