//! Bind reported interval endpoints after series selection. The midpoint of
//! an interval need not be the reported estimate, even after rounding.
use super::{Session, parse_bare_interval, sanitize_cjk_fallback};
use serde_json::Value;

fn bounds(s: &str) -> Option<(f64, f64)> {
    let clean = s.trim().trim_matches('$').replace(['−', '–', '—'], "-");
    if clean.contains('±') || clean.contains("+/-") {
        return None;
    }
    let inside = clean
        .find(['[', '('])
        .map(|i| &clean[i..])
        .unwrap_or(&clean);
    parse_bare_interval(inside)
}

pub(super) fn bind(spec: &mut lore_plot::Spec, sess: &Session) -> Result<(), String> {
    for panel in &mut spec.panels {
        if panel.kind != "bar" {
            continue;
        }
        let Some(key) = panel.data.as_deref() else {
            continue;
        };
        let Some(source) = sess.tables.iter().find(|t| t.id == key) else {
            continue;
        };
        let Some(table) = spec.data.get_mut(key) else {
            continue;
        };
        let Some(x) = panel.x.as_ref() else { continue };
        let Some(label) = source.columns.iter().position(|c| c.trim() == x) else {
            continue;
        };
        let Some(category) = table.columns.iter().position(|c| c == x) else {
            continue;
        };
        for series in &mut panel.series {
            let Some(base) = series.err.as_deref().and_then(|s| s.strip_suffix("_sd")) else {
                continue;
            };
            let Some(column) = source.columns.iter().position(|c| c.trim() == base) else {
                continue;
            };
            let Some(error) = table
                .columns
                .iter()
                .position(|c| Some(c) == series.err.as_ref())
            else {
                continue;
            };
            let mut values = Vec::new();
            let mut has_limits = false;
            for row in &table.rows {
                let Some(half) = row.get(error).and_then(Value::as_f64) else {
                    values.push((Value::Null, Value::Null));
                    continue;
                };
                let name = row
                    .get(category)
                    .and_then(Value::as_str)
                    .ok_or("找不到區間對應的類別")?;
                let mut rows = source.rows.iter().filter(|r| {
                    r.get(label)
                        .is_some_and(|v| sanitize_cjk_fallback(v.trim()) == name)
                });
                let record = rows.next().ok_or("找不到區間來源列")?;
                if rows.next().is_some() {
                    return Err("區間來源有重複列名".into());
                }
                let raw = record.get(column).ok_or("缺少區間來源欄")?;
                if let Some((a, b)) = bounds(raw) {
                    has_limits = true;
                    values.push((a.into(), b.into()));
                } else if base != series.y.as_deref().unwrap_or("") {
                    return Err("誤差與量測值未對應到同一來源".into());
                } else {
                    let centre = table
                        .columns
                        .iter()
                        .position(|c| c == base)
                        .and_then(|i| row.get(i))
                        .and_then(Value::as_f64)
                        .ok_or("缺少區間的估計值")?;
                    values.push(((centre - half).into(), (centre + half).into()));
                }
            }
            if !has_limits {
                continue;
            }
            let lo = format!("{base}_lower");
            let hi = format!("{base}_upper");
            if table.has(&lo) || table.has(&hi) {
                return Err("上下界欄名與既有資料重複".into());
            }
            table.columns.extend([lo.clone(), hi.clone()]);
            for (row, (l, h)) in table.rows.iter_mut().zip(values) {
                row.extend([l, h]);
            }
            series.err = None;
            series.rest.insert("err_low".into(), lo.into());
            series.rest.insert("err_high".into(), hi.into());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::draft::session::ResultTable;
    use serde_json::json;
    #[test]
    fn preserve_asymmetric_intervals_by_category_even_after_sort_and_omission() {
        let mut sess = Session::default();
        sess.tables.push(ResultTable {
            id: "R1".into(),
            columns: vec!["group".into(), "score".into(), "CI".into()],
            rows: [["a", "0.71", "[0.5,0.8]"], ["b", "—", "—"], ["c", "1", "—"]]
                .iter()
                .map(|r| r.iter().map(|s| s.to_string()).collect())
                .collect(),
            ..Default::default()
        });
        let mut spec=lore_plot::Spec::from_value(json!({"lore_plot":1,"data":{"R1":{"columns":["group","score","CI","CI_sd"],"rows":[["c",1,null,null],["a",0.71,0.65,0.15]]}},
            "panels":[{"type":"bar","x":"group","data":"R1","series":[{"y":"score","err":"CI_sd"}]}]})).unwrap();
        bind(&mut spec, &sess).unwrap();
        let t = &spec.data["R1"];
        assert_eq!(t.rows[1][1], json!(0.71));
        assert_eq!(&t.rows[1][4..], &[json!(0.5), json!(0.8)]);
        assert!(t.rows[0][4].is_null() && t.rows[0][5].is_null());
        assert!(spec.panels[0].series[0].err.is_none());
        let before = spec.to_json();
        bind(&mut spec, &sess).unwrap();
        assert_eq!(before, spec.to_json());
    }
}
