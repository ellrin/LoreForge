//! The LLM task `plot-propose`: data + one sentence → a figure spec the author then tunes.
//! The model picks from closed lists only (chart types, column names from the tables'
//! headers, style ids, legend places) and writes labels / a caption draft; colours, sizes
//! and coordinates always come from the style. The reply is checked against the schema,
//! then structurally ([`Spec::problems`]). Worked examples come from the author's private
//! folder (`private/shared/plot/examples/*.json`: `{ "sentence", "spec" }`), never from code.

use std::collections::BTreeMap;
use std::path::Path;

use lore_llm::{LlmRequest, Message, TaskTable};
use serde_json::{Value, json};

use crate::spec::{Spec, TYPES, Table};

pub const TASK: &str = "plot-propose";

/// The task definition, to merge into an app's task table.
pub fn task_table() -> TaskTable {
    TaskTable::parse(TASKS).expect("bundled tasks.toml parses")
}
pub const TASKS: &str = include_str!("../tasks.toml");

/// How the app runs a JSON request for a task (its own routing, engines, keys).
#[async_trait::async_trait]
pub trait Llm: Send + Sync {
    /// The reply as JSON (already schema-checked) and the engine id that answered.
    async fn complete_json(&self, task: &str, req: LlmRequest) -> Result<(Value, String), String>;
}

pub struct Ask<'a> {
    pub tables: &'a BTreeMap<String, Table>,
    pub sentence: &'a str,
    /// Style ids on offer, and the one in use.
    pub styles: &'a [String],
    pub style: &'a str,
    /// "paper" | "slide" | None.
    pub target: Option<&'a str>,
    /// (sentence, spec) worked examples.
    pub examples: &'a [(String, Value)],
}

const LEGEND: &[&str] = &["best", "upper right", "upper left", "lower right", "lower left", "outside right", "below", "above"];

fn columns(a: &Ask) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for t in a.tables.values() {
        for c in &t.columns {
            if !v.contains(c) {
                v.push(c.clone());
            }
        }
    }
    v
}

/// JSON schema of the reply; every list is closed.
pub fn schema(a: &Ask) -> Value {
    let mut cols: Vec<Value> = columns(a).into_iter().map(Value::from).collect();
    cols.push(Value::Null);
    let col = json!({ "type": ["string", "null"], "enum": cols });
    let tables: Vec<&String> = a.tables.keys().collect();
    json!({
        "type": "object",
        "required": ["panels"],
        "properties": {
            "style": { "type": "string", "enum": a.styles },
            "grid_cols": { "type": "integer" },
            "caption": { "type": "string" },
            "panels": { "type": "array", "items": {
                "type": "object",
                "required": ["type", "series"],
                "properties": {
                    "type": { "type": "string", "enum": TYPES },
                    "table": { "type": "string", "enum": tables },
                    "x": col, "y": col, "group": col, "event": col,
                    "series": { "type": "array", "items": { "type": "object", "properties": {
                        "y": col, "err": col, "y2": col, "score": col, "truth": col, "x": col,
                        "label": { "type": "string" }, "ours": { "type": "boolean" } } } },
                    "title": { "type": "string" },
                    "xlabel": { "type": "string" },
                    "ylabel": { "type": "string" },
                    "legend": { "type": "string", "enum": LEGEND },
                    "mode": { "type": "string", "enum": ["grouped", "stacked"] },
                    "values": { "type": "boolean" },
                    "ellipse": { "type": "boolean" },
                    "points": { "type": "boolean" },
                    "log_y": { "type": "boolean" }
                }
            } }
        }
    })
}

// No CI claim without an error column, and no delta rows beside models: the figure would show what the data do not.
fn system() -> String {
    "You plan scientific result figures for a researcher's papers and slides. You get data tables (column names and the first rows) and one sentence saying what the figure should show. \
Answer with JSON only, matching the schema. Choose the chart type per panel: line (trends over a numeric x), bar (methods compared on metrics; err = a standard-deviation column), \
scatter (2-D embeddings / clusters; group = the class column), box or violin (distributions: one series per column), hist, heatmap (confusion matrix: first column = row names), \
roc / pr (score + truth columns, or x/y columns of a computed curve), bland (two measurement methods: y and y2), km (survival: x = time, event, group), radar. \
Use only column names that exist. Write axis labels with units in parentheses, LaTeX maths between $…$ where symbols appear (e.g. $\\tau$, $\\mathrm{HD}_{95}$). \
One panel per metric when the sentence compares several metrics with different scales; otherwise one panel. Limit multi-panel figures to at most 3 clean panels so tick labels never overlap; \
if a table has more than 3 comparable datasets, select the 2–3 most informative panels. Never plot summary/delta/improvement rows alongside model rows. Never choose colours, sizes or positions. \
When comparing >= 2 methods (bar, line, roc, pr), mark the author's proposed method with \"ours\": true on its series so the emphasis colour highlights it. \
If the table has err, ci_low, or ci_high columns, bind err on the series; if no error column is bound, do NOT claim \"95% CI\" or \"± SD\" in caption. \
caption: one sentence describing what is shown (no numbers, no conclusions), in English."
        .into()
}

fn table_text(id: &str, t: &Table) -> String {
    let mut s = format!("table {id} ({} rows): {}\n", t.rows.len(), t.columns.join(" | "));
    for r in t.rows.iter().take(8) {
        s += &r.iter().map(|v| match v {
            Value::String(x) => x.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        }).collect::<Vec<_>>().join(" | ");
        s.push('\n');
    }
    s
}

pub fn request(a: &Ask) -> LlmRequest {
    let mut user = String::new();
    for (sentence, spec) in a.examples.iter().take(3) {
        user += &format!("Example request: {sentence}\nExample figure (the author's own): {}\n\n", serde_json::to_string(spec).unwrap_or_default());
    }
    for (id, t) in a.tables {
        user += &table_text(id, t);
    }
    user += &format!("\nStyles: {} (current: {}). Target: {}.\nRequest: {}\n", a.styles.join(", "), a.style, a.target.unwrap_or("paper"), a.sentence.trim());
    LlmRequest::chat(system(), vec![Message::user(user)]).json(schema(a)).max_tokens(4000)
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string)
}

/// Strip inline `[20]` citation brackets & parenthetical `(Author et al. 2021)` clutter from
/// overly long x-axis tick labels so bar charts stay crisp and readable.
fn clean_tick_label(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            if let Some(j) = chars[i + 1..].iter().position(|&c| c == ']') {
                let inside: String = chars[i + 1..i + 1 + j].iter().collect();
                if inside.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | '–' | ' ')) {
                    i += j + 2;
                    continue;
                }
            }
        }
        s.push(chars[i]);
        i += 1;
    }
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.len() > 26 {
        // Trim trailing "(Author et al. 2021)" parenthetical if still long
        if let Some(idx) = s.rfind(" (") {
            let inside = &s[idx + 2..];
            if inside.contains("et al") || inside.chars().filter(|c| c.is_ascii_digit()).count() >= 4 {
                let trimmed = s[..idx].trim();
                if trimmed.len() >= 4 {
                    return trimmed.to_string();
                }
            }
        }
    }
    s
}

/// Summary/delta rows ("Improvements led by...", "Relative Gain (%)", "Δ") should not be plotted as model bars.
fn is_summary_row(row: &[Value]) -> bool {
    let Some(first) = row.first().and_then(Value::as_str) else { return false };
    let low = first.trim().to_ascii_lowercase();
    low.starts_with("improvement")
        || low.starts_with("relative gain")
        || low.starts_with("gain ")
        || low == "gain"
        || low.starts_with("delta")
        || low.starts_with('Δ')
        || low.contains("improvements led by")
}

/// Clean a table copy for categorical bar charts (filter summary/delta rows, tidy tick labels).
fn sanitize_table(t: &Table, has_bar: bool) -> Table {
    let mut rows = Vec::with_capacity(t.rows.len());
    for r in &t.rows {
        if has_bar && is_summary_row(r) {
            continue;
        }
        let mut nr = r.clone();
        if has_bar {
            if let Some(Value::String(lbl)) = nr.first_mut() {
                *lbl = clean_tick_label(lbl);
            }
        }
        rows.push(nr);
    }
    if rows.is_empty() {
        rows = t.rows.clone();
    }
    Table { name: t.name.clone(), columns: t.columns.clone(), rows }
}

// A panel can only bind to one source. A closed list of names across all
// tables does not prevent a model from mixing measurements and errors.
fn source_table(p: &Value, tables: &BTreeMap<String, Table>) -> Result<String, String> {
    let mut cols: Vec<String> = ["x", "y", "event", "group"].into_iter().filter_map(|k| s(p, k)).collect();
    for line in p["series"].as_array().into_iter().flatten() {
        cols.extend(["x", "y", "err", "y2", "score", "truth"].into_iter().filter_map(|k| s(line, k)));
    }
    let named = s(p, "table");
    let mut matches = tables.iter().filter(|(key, t)| {
        named.as_ref().is_none_or(|id| id == *key)
            && cols.iter().all(|c| t.columns.iter().filter(|name| *name == c).count() == 1)
    });
    let Some((key,_)) = matches.next() else {
        return Err("無法在同一張表中核對所有指定欄位，請確認資料表與誤差欄。".into());
    };
    if matches.next().is_some() {
        return Err("多張表都有指定欄位，請明確選擇資料表。".into());
    }
    Ok(key.clone())
}

/// The model's reply → a spec (data from the request, everything visual from the style).
pub fn to_spec(reply: &Value, a: &Ask) -> Result<Spec, String> {
    if a.tables.is_empty() { return Err("沒有資料".into()); }
    let mut panels: Vec<Value> = reply["panels"]
        .as_array()
        .ok_or("回答沒有 panels")?
        .iter()
        .map(|p| {
            let table = source_table(p, a.tables)?;
            let series: Vec<Value> = p["series"]
                .as_array()
                .map(|v| {
                    v.iter()
                        .map(|q| {
                            let mut o = serde_json::Map::new();
                            for k in ["y", "err", "y2", "score", "truth", "x", "label"] {
                                if let Some(x) = s(q, k) {
                                    o.insert(k.into(), x.into());
                                }
                            }
                            if q["ours"].as_bool() == Some(true) {
                                o.insert("ours".into(), true.into());
                            }
                            Value::Object(o)
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut opts = serde_json::Map::new();
            if let Some(m) = s(p, "mode") {
                opts.insert("mode".into(), m.into());
            }
            for k in ["values", "ellipse", "points"] {
                if p[k].as_bool() == Some(true) {
                    opts.insert(k.into(), true.into());
                }
            }
            let mut yaxis = json!({ "label": s(p, "ylabel").unwrap_or_default() });
            if p["log_y"].as_bool() == Some(true) {
                yaxis["log"] = true.into();
            }
            let mut out = json!({
                "type": s(p, "type").unwrap_or_else(|| "bar".into()),
                "data": table,
                "series": series,
                "title": s(p, "title").unwrap_or_default(),
                "xaxis": { "label": s(p, "xlabel").unwrap_or_default() },
                "yaxis": yaxis,
                "legend": { "pos": s(p, "legend").unwrap_or_else(|| "best".into()) },
                "opts": opts,
                "notes": [],
            });
            for k in ["x", "y", "group", "event"] {
                if let Some(c) = s(p, k) {
                    out[k] = c.into();
                }
            }
            // A single y placed at panel level is an unambiguous series.
            // Preserve explicit series and never substitute another metric.
            if matches!(out["type"].as_str(), Some("bar" | "area" | "line" | "radar" | "pie"))
                && out["series"].as_array().is_some_and(Vec::is_empty)
                && let Some(y) = s(&out, "y")
            {
                out["series"] = json!([{ "y": y }]);
                out.as_object_mut().unwrap().remove("y");
            }
            Ok(out)
        })
        .collect::<Result<_, String>>()?;
    if panels.is_empty() {
        return Err("模型沒有給任何一格".into());
    }
    // The importer preserves ± as two columns. A fluent first response can
    // omit the second one and still validate, silently losing uncertainty.
    if let Some((_, metrics)) = paired_comparison(a) {
        let (_, table) = a.tables.first_key_value().ok_or("沒有資料")?;
        for p in &mut panels {
            if !matches!(p["type"].as_str(), Some("bar" | "line"))
                || p["x"].as_str() != Some(table.columns[0].as_str()) || p["opts"]["mode"] == "stacked" {
                continue;
            }
            for series in p["series"].as_array_mut().into_iter().flatten() {
                let Some(y) = series["y"].as_str() else { continue };
                if !metrics.iter().any(|name| name == y) {
                    return Err("比較圖必須選擇量測欄，不能單獨使用誤差欄".into());
                }
                let err = format!("{y}_sd");
                if series["err"].as_str().is_some_and(|e| e != err) {
                    return Err(format!("量測欄 {y} 的誤差欄應為 {err}"));
                }
                series["err"] = err.into();
            }
        }
    }
    let cleaned_tables: BTreeMap<String, Table> = a.tables.iter().map(|(k, t)| {
        let mut used = panels.iter().filter(|p| p["data"].as_str() == Some(k.as_str())).peekable();
        let bar_only = used.peek().is_some() && used.all(|p| p["type"] == "bar" && p["x"].as_str() == t.columns.first().map(String::as_str));
        (k.clone(), sanitize_table(t, bar_only))
    }).collect();

    // Verify every plotted y-column actually contains numeric data (prevents blank/empty charts),
    // and zoom bar charts whose values sit tightly clustered near the top of [0, 1] or [0, 100].
    for p in &mut panels {
        let ptype = p["type"].as_str().unwrap_or("");
        if !matches!(ptype, "bar" | "line" | "scatter") {
            continue;
        }
        let Some(tbl) = p["data"].as_str().and_then(|id| cleaned_tables.get(id)) else { continue };
        let mut y_cols: Vec<String> = Vec::new();
        if let Some(yc) = p["y"].as_str() {
            y_cols.push(yc.to_string());
        }
        if let Some(ser) = p["series"].as_array() {
            for q in ser {
                if let Some(yc) = q["y"].as_str() {
                    y_cols.push(yc.to_string());
                }
            }
        }
        let mut vals: Vec<f64> = Vec::new();
        for yc in &y_cols {
            let start = vals.len();
            if let Some(ci) = tbl.columns.iter().position(|c| c == yc) {
                for r in &tbl.rows {
                    if let Some(v) = r.get(ci).and_then(Value::as_f64).filter(|v| v.is_finite()) {
                        vals.push(v);
                    }
                }
            }
            if vals.len() == start {
                return Err(format!("圖表欄位 {yc} 沒有任何數值資料"));
            }
        }
        // For tightly clustered positive bar metrics (e.g. F1 0.79..0.87 or Dice 73..88), start
        // the y-axis cleanly below the minimum so small experimental gains stay visually legible.
        // The renderer includes uncertainty and stack totals in its domain.
        // A fixed range derived from the means alone would clip both.
        let needs_extent = p["opts"]["mode"] == "stacked"
            || p["series"].as_array().is_some_and(|series| series.iter().any(|s| s["err"].is_string()));
        if ptype == "bar" && !needs_extent && vals.len() >= 3 && p["yaxis"]["log"].as_bool() != Some(true) {
            let vmin = vals.iter().copied().fold(f64::INFINITY, f64::min);
            let vmax = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if vmin > 0.0 && vmax > vmin && vmin / vmax >= 0.72 {
                let span = vmax - vmin;
                let step = if vmax <= 1.05 { 0.05 } else if vmax <= 105.0 { 5.0 } else { 10.0 };
                let y_lo = ((vmin - span * 0.6).max(0.0) / step).floor() * step;
                let y_hi = ((vmax + span * 0.35) / step).ceil() * step;
                let y_hi = if vmax <= 1.0 && y_hi > 1.0 { 1.0 } else if vmax <= 100.0 && y_hi > 100.0 { 100.0 } else { y_hi };
                if y_lo > 0.0 && y_hi > y_lo {
                    p["yaxis"]["min"] = json!(y_lo);
                    p["yaxis"]["max"] = json!(y_hi);
                }
            }
        }
    }

    // When multiple panels share identical series labels (e.g. Real/Synthetic/Combined), show the
    // legend cleanly on the first panel only so adjacent top legends never collide horizontally.
    if panels.len() >= 2 {
        let sig = |p: &Value| -> Vec<String> {
            p["series"].as_array().into_iter().flatten().map(|s| s["label"].as_str().or_else(|| s["y"].as_str()).unwrap_or("").to_string()).collect()
        };
        let first_sig = sig(&panels[0]);
        if !first_sig.is_empty() && panels[1..].iter().all(|p| sig(p) == first_sig) {
            for p in &mut panels[1..] {
                p["legend"] = json!({ "show": false });
            }
        }
    }

    let n = panels.len();
    let cols = reply["grid_cols"].as_u64().map(|c| c.clamp(1, 3) as usize).unwrap_or(n.min(3)).min(n).max(1);
    let rows = n.div_ceil(cols);
    let style = s(reply, "style").filter(|x| a.styles.contains(x)).unwrap_or_else(|| a.style.to_string());

    // Compute a readable physical figure size (mm) so multi-panel and long-label bar charts never
    // cram into a tiny 85x60mm single-column box and overlap tick labels / panel badges.
    let mut max_cats: usize = 0;
    let mut max_label_len: usize = 0;
    for p in &panels {
        if let Some(tbl) = p["data"].as_str().and_then(|id| cleaned_tables.get(id)) {
            if p["type"].as_str() == Some("bar") {
                max_cats = max_cats.max(tbl.rows.len());
                let x_col = p["x"].as_str().and_then(|xc| tbl.columns.iter().position(|c| c == xc)).unwrap_or(0);
                for r in &tbl.rows {
                    if let Some(s) = r.get(x_col).and_then(Value::as_str) {
                        max_label_len = max_label_len.max(s.chars().count());
                    }
                }
            }
        }
    }
    let rotated = max_cats > 5 || max_label_len > 10;
    let width_mm: f64 = if cols >= 3 {
        178.0
    } else if cols == 2 {
        172.0
    } else if max_cats >= 7 || max_label_len >= 14 {
        155.0
    } else {
        95.0
    };
    let row_h_mm: f64 = 66.0 + if rotated { (max_label_len.min(26) as f64) * 1.15 } else { 0.0 };
    let gap_mm: f64 = if rotated { 14.0 } else { 8.0 };
    let height_mm: f64 = (rows as f64 * row_h_mm + (rows.saturating_sub(1) as f64) * gap_mm).clamp(64.0, 225.0);

    let data: serde_json::Map<String, Value> = cleaned_tables.iter().map(|(k, t)| (k.clone(), serde_json::to_value(t).unwrap_or_default())).collect();
    let v = json!({
        "lore_plot": crate::spec::VERSION,
        "style": style,
        "set": {},
        "size": [width_mm.round(), height_mm.round()],
        "grid": { "cols": cols, "rows": rows, "gap": gap_mm.round(), "labels": if n > 1 { "a" } else { "none" } },
        "data": data,
        "panels": panels,
        "caption": s(reply, "caption").unwrap_or_default(),
    });
    let spec = Spec::from_value(v).map_err(|e| e.to_string())?;
    spec.validate().map_err(|e| format!("模型給的圖不能用：{e}"))?;
    Ok(spec)
}

// Keep comparison plots balanced within the existing three-column limit.
pub(crate) fn comparison_columns(n: usize) -> usize {
    match n { 0 | 1 => 1, 2 | 4 => 2, _ => 3 }
}

// A bounded retry for a categorical comparison of *paired* means and SDs.
// Only an unambiguous rectangular table qualifies. One axis per metric
// avoids silently comparing different units. The model chooses metric names,
// never values, error bars or a synthetic category.
fn paired_comparison(a: &Ask) -> Option<(LlmRequest, Vec<String>)> {
    let request = a.sentence.to_lowercase();
    if ["no error", "without error", "omit error", "hide error", "means only", "mean only",
        "no sd", "without sd", "不顯示誤差", "不要誤差", "不畫誤差", "僅平均", "只畫平均"]
        .iter().any(|term| request.contains(term)) {
        return None;
    }
    if a.tables.len() != 1 || !(request.contains("comparison chart") || request.contains("比較圖")) {
        return None;
    }
    let t = a.tables.values().next()?;
    let x = t.columns.first()?;
    let mut names = std::collections::BTreeSet::new();
    if t.rows.len() < 2 || t.rows.iter().any(|r| {
        r.len() != t.columns.len() || is_summary_row(r) ||
            r.first().and_then(Value::as_str).is_none_or(|s| s.trim().is_empty() || !names.insert(clean_tick_label(s)))
    }) { return None; }
    let mut metrics = vec![];
    for (i, name) in t.columns.iter().enumerate().skip(1) {
        if t.columns.iter().filter(|c| *c == name).count() != 1 ||
            !t.rows.iter().all(|r| r[i].as_f64().is_some_and(|n| n.is_finite() && (!name.ends_with("_sd") || n >= 0.))) {
            return None;
        }
        if let Some(base) = name.strip_suffix("_sd") {
            if !t.columns[1..].iter().any(|c| c == base && !base.ends_with("_sd")) { return None; }
        } else {
            if !t.columns.contains(&format!("{name}_sd")) { return None; }
            metrics.push(name.clone());
        }
    }
    if metrics.is_empty() { return None; }
    let schema = json!({"type":"object","required":["metrics"],"additionalProperties":false,
        "properties":{"metrics":{"type":"array","items":{"type":"string","enum":metrics},"minItems":1,"maxItems":6}}});
    let message = format!("Category: {x}. Available metrics: {}. Request: {}", metrics.join(", "), a.sentence);
    Some((LlmRequest::chat("Select the requested metrics in display order.".to_string(),
        vec![Message::user(message)]).json(schema).max_tokens(300), metrics))
}

// For a numeric sweep, never treat the independent variable as equally
// spaced categories, or mix incompatible units on one y-axis.
pub(crate) fn sweep(a: &Ask) -> Option<LlmRequest> {
    let r = a.sentence.to_lowercase();
    if a.tables.len() != 1 || !(r.contains("comparison chart") || r.contains("比較圖"))
        || ["bar chart", "scatter", "boxplot", "長條", "散點", "箱形"].iter().any(|v| r.contains(v)) {
        return None;
    }
    let t = a.tables.values().next()?;
    let c = &t.columns;
    if !(2..=7).contains(&c.len()) || t.rows.len() < 3
        || c.iter().any(|name| {
            let key = name.trim().to_lowercase();
            key.is_empty() || key.ends_with("_sd") || key.ends_with("_se") || key.ends_with("_err")
                || matches!(key.as_str(), "id" | "index" | "no." | "rank")
        })
        || c.iter().collect::<std::collections::BTreeSet<_>>().len() != c.len()
        || t.rows.iter().any(|row| row.len() != c.len() || row.iter().any(|v| v.as_f64().is_none_or(|n| !n.is_finite())))
        || t.rows.windows(2).any(|w| w[0][0].as_f64() >= w[1][0].as_f64()) {
        return None;
    }
    let schema = json!({"type":"object","required":["x","metrics"],"additionalProperties":false,
        "properties":{"x":{"type":"string","enum":[c[0],""]},"metrics":{"type":"array",
         "items":{"type":"string","enum":&c[1..]},"minItems":1,"maxItems":c.len()-1}}});
    let msg = json!({"columns":c,"request":a.sentence});
    Some(LlmRequest::chat("Select the swept independent variable and requested measurements in display order. Use empty x if uncertain or if uncertainty columns are present.".to_string(),
        vec![Message::user(msg.to_string())]).json(schema).max_tokens(300))
}

// A fully specified categorical grid. Keep the model out of row
// selection, units and panel count even when its proposal parses.
fn metric_grid(a: &Ask) -> Option<Vec<String>> {
    let r = a.sentence.to_lowercase();
    if a.tables.len() != 1 || !(r.contains("one bar chart per metric") || r.contains("每個指標一張長條圖")) {
        return None;
    }
    let t = a.tables.values().next()?;
    let mut used = std::collections::BTreeSet::new();
    if !(2..=7).contains(&t.columns.len()) || t.rows.len() < 2
        || t.columns.iter().any(|s| s.trim().is_empty() || s.ends_with("_sd") || !used.insert(s))
        || t.rows.iter().any(|row| row.len()!=t.columns.len() || is_summary_row(row)
            || row[1..].iter().any(|v| v.as_f64().is_none_or(|x| !x.is_finite()))) {
        return None;
    }
    let mut names = std::collections::BTreeSet::new();
    for row in &t.rows {
        let label = clean_tick_label(row[0].as_str()?);
        if label.trim().is_empty() || !names.insert(label) { return None; }
    }
    Some(t.columns[1..].to_vec())
}

/// Ask the model; returns the spec and the engine that answered. One retry when the first
/// reply names columns that are not there.
pub async fn propose(llm: &dyn Llm, a: &Ask<'_>) -> Result<(Spec, String), String> {
    if let Some(metrics) = metric_grid(a) {
        let (id,t) = a.tables.first_key_value().ok_or("沒有資料")?;
        let schema = json!({"type":"object","required":["metrics"],"additionalProperties":false,
            "properties":{"metrics":{"type":"array","items":{"type":"string","enum":metrics},
                           "minItems":1,"maxItems":metrics.len()}}});
        let req = LlmRequest::chat("Order all metrics for a comparison figure. Keep paired outcomes adjacent.".to_string(),
            vec![Message::user(json!({"metrics":metrics,"request":a.sentence}).to_string())]).json(schema).max_tokens(320);
        let (order, engine) = llm.complete_json(TASK,req).await?;
        let mut seen = std::collections::BTreeSet::new();
        let mut panels = Vec::new();
        for name in order["metrics"].as_array().into_iter().flatten().filter_map(Value::as_str)
            .chain(metrics.iter().map(String::as_str)) {
            if !metrics.iter().any(|v| v==name) { return Err("指標不存在".into()); }
            if seen.insert(name) {
                panels.push(json!({"type":"bar","table":id,"x":t.columns[0],"ylabel":name,
                    "series":[{"y":name,"label":name}]}));
            }
        }
        let cols = comparison_columns(panels.len());
        return to_spec(&json!({"panels":panels,"grid_cols":cols}),a).map(|s|(s,engine));
    }
    let req = request(a);
    let (v, engine) = llm.complete_json(TASK, req.clone()).await?;
    match to_spec(&v, a) {
        Ok(s) => Ok((s, engine)),
        Err(why) => {
            if let Some((select, allowed)) = paired_comparison(a) {
                let (selection, engine) = llm.complete_json(TASK, select).await?;
                let mut panels = Vec::new();
                let mut seen = std::collections::BTreeSet::new();
                let (id,t) = a.tables.first_key_value().ok_or("沒有資料")?;
                for metric in selection["metrics"].as_array().into_iter().flatten() {
                    let name = metric.as_str().ok_or("指標必須是欄名")?;
                    if !allowed.iter().any(|s| s == name) { return Err("指標不存在".into()); }
                    if seen.insert(name) {
                        panels.push(json!({"type":"bar","table":id,"x":t.columns[0],"ylabel":name,
                            "series":[{"y":name,"err":format!("{name}_sd"),"label":name}]}));
                    }
                }
                let cols = comparison_columns(panels.len());
                return to_spec(&json!({"panels":panels, "grid_cols":cols}),a).map(|s|(s,engine));
            }
            if let Some(select) = sweep(a) {
                let (choice, engine) = llm.complete_json(TASK,select).await?;
                let (id,t) = a.tables.first_key_value().ok_or("沒有資料")?;
                let x = &t.columns[0];
                if choice["x"].as_str() != Some(x.as_str()) {
                    return Err("請指定連續的自變數欄位".into());
                }
                let mut panels = Vec::new();
                let mut seen = std::collections::BTreeSet::new();
                for metric in choice["metrics"].as_array().into_iter().flatten() {
                    let name = metric.as_str().ok_or("指標必須是欄名")?;
                    if !t.columns[1..].iter().any(|s| s == name) { return Err("指標不存在".into()); }
                    if seen.insert(name) {
                        panels.push(json!({"type":"line","table":id,"x":x,"xlabel":x,"ylabel":name,
                            "series":[{"y":name,"label":name}]}));
                    }
                }
                let cols = comparison_columns(panels.len());
                return to_spec(&json!({"panels":panels,"grid_cols":cols}),a).map(|s|(s,engine));
            }
            let mut again = req;
            let prior = v.to_string();
            if prior.len() <= 8000 {
                again.messages.push(Message::assistant(prior));
            }
            again.messages.push(Message::user(format!(
                "Correct this validation error: {why}. Return the complete figure. In each comparison panel set table, x and a nonempty series list. Set y on each series. Use only actual column names from that table."
            )));
            let (v, engine) = llm.complete_json(TASK, again).await?;
            to_spec(&v, a).map(|s| (s, engine))
        }
    }
}

/// The author's worked examples (`<dir>/*.json` with `sentence` and `spec`), at most 12.
pub fn examples(dir: &Path) -> Vec<(String, Value)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json")).collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|f| {
            let v: Value = serde_json::from_str(&std::fs::read_to_string(f).ok()?).ok()?;
            let mut spec = v.get("spec")?.clone();
            // the example's own data is not needed, only its shape
            if let Some(o) = spec.as_object_mut() {
                o.remove("data");
            }
            Some((v.get("sentence")?.as_str()?.to_string(), spec))
        })
        .take(12)
        .collect()
}
