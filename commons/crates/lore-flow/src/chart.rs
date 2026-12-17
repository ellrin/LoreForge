//! A small chart inside a flow figure (kind `chart`): a distribution, a few curves, a bar
//! chart, clusters, a surface. Drawn as plain canvas shapes (lines and filled paths) so it
//! stays vector on a slide; what the curves are comes from plain functions here, never from a
//! picture.

use std::collections::BTreeMap;

use lore_canvas::model::{Frame, Geom, Kind, Look, Object, Para, Paint, Run, SpObj, Stroke, TextBody};
use serde_json::Value;

/// The chart kinds a block may ask for (`chart=`).
pub const KINDS: [&str; 6] = ["bell", "bells", "membership", "bars", "scatter", "surface"];

/// Series colours of a document (Okabe–Ito, colour-blind safe: the plotting tool's first
/// palette). Kept here as plain data: `lore-plot` is a server crate (axum, tokio) and a figure
/// needs only these numbers.
pub const SERIES: [&str; 6] = ["0072B2", "E69F00", "009E73", "D55E00", "CC79A7", "56B4E9"];

/// Publication-grade colour-blind-safe palette used by modern embedded charts ([`objects_with`]).
pub const MODERN_SERIES: [&str; 7] = [
    "3B5BDB", "2B8A8E", "E67700", "C2255C", "2F9E44", "5F3DC4", "0C8599",
];

const EMU: f64 = 12700.0;
const SAMPLES: usize = 48;
const LABEL_H: f64 = 8.0;
/// Highest a curve or bar goes, as a share of the plot height.
const TOP: f64 = 0.94;

fn emu(pt: f64) -> i64 {
    (pt * EMU).round() as i64
}

fn get_str(p: &BTreeMap<String, Value>, k: &str) -> Option<String> {
    match p.get(k)? {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn get_num(p: &BTreeMap<String, Value>, k: &str, d: f64) -> f64 {
    match p.get(k) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(d),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(d),
        _ => d,
    }
}

fn get_flag(p: &BTreeMap<String, Value>, k: &str, d: bool) -> bool {
    match p.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !matches!(s.trim().to_lowercase().as_str(), "false" | "no" | "0" | "off"),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        _ => d,
    }
}

fn get_list(p: &BTreeMap<String, Value>, k: &str) -> Vec<Value> {
    match p.get(k) {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::String(s)) => {
            let t = s.trim().trim_start_matches('[').trim_end_matches(']');
            t.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()).map(|x| Value::String(x.to_string())).collect()
        }
        _ => vec![],
    }
}

fn get_texts(p: &BTreeMap<String, Value>, k: &str) -> Vec<String> {
    get_list(p, k)
        .iter()
        .map(|v| match v {
            Value::String(s) => s.trim().trim_matches('"').to_string(),
            o => o.to_string(),
        })
        .collect()
}

/// The plot area inside the box, in pt.
#[derive(Clone, Copy)]
struct Area {
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
}

impl Area {
    fn w(&self) -> f64 {
        self.x1 - self.x0
    }
    fn h(&self) -> f64 {
        self.y1 - self.y0
    }
    /// Unit coordinates (y up) to box points.
    fn at(&self, u: f64, v: f64) -> (f64, f64) {
        (self.x0 + u * self.w(), self.y1 - v * self.h())
    }
}

type Pts = Vec<(f64, f64)>;

struct Ctx<'a> {
    w: f64,
    h: f64,
    ink: &'a str,
    out: Vec<Object>,
}

fn blank(frame: Frame, kind: Kind) -> Object {
    Object { id: 0, name: String::new(), frame, hidden: false, ph: None, slot: None, kind, src: None }
}

fn num4(v: f64) -> String {
    let v = if v.abs() < 5e-5 { 0.0 } else { v };
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn custom(d: String, fill: Paint, line: Option<Stroke>) -> SpObj {
    SpObj { geom: Geom { prst: "custom".into(), adj: Default::default(), path: Some(d) }, fill, line, text: None, equation: false }
}

fn round(mut st: Stroke) -> Stroke {
    st.cap = "round".into();
    st
}

impl Ctx<'_> {
    /// Sub-paths (each a polyline, optionally closed) as one custom shape whose frame is their
    /// bounding box.
    fn path(&mut self, subs: &[(Pts, bool)], fill: Paint, line: Option<Stroke>) {
        let all: Vec<(f64, f64)> = subs.iter().flat_map(|(p, _)| p.iter().copied()).collect();
        if all.len() < 2 {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y) in &all {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        let (ew, eh) = ((x1 - x0).max(1e-3), (y1 - y0).max(1e-3));
        let mut d = String::new();
        for (pts, closed) in subs {
            for (i, &(x, y)) in pts.iter().enumerate() {
                let u = ((x - x0) / ew).clamp(0.0, 1.0);
                let v = ((y - y0) / eh).clamp(0.0, 1.0);
                if !d.is_empty() {
                    d.push(' ');
                }
                d.push_str(&format!("{} {} {}", if i == 0 { "M" } else { "L" }, num4(u), num4(v)));
            }
            if *closed {
                d.push_str(" Z");
            }
        }
        let frame = Frame::new(emu(x0), emu(y0), emu(ew), emu(eh));
        self.out.push(blank(frame, Kind::Shape(custom(d, fill, line))));
    }

    fn curve(&mut self, pts: Pts, color: &str) {
        self.path(&[(pts, false)], Paint::None, Some(round(Stroke::new(color, 1.25))));
    }

    /// The area under a curve down to the baseline, in the series colour at 25 % alpha.
    fn shade(&mut self, curve: &Pts, base: f64, color: &str) {
        let (Some(first), Some(last)) = (curve.first().copied(), curve.last().copied()) else { return };
        let mut pts = curve.clone();
        pts.push((last.0, base));
        pts.push((first.0, base));
        self.path(&[(pts, true)], Paint::Solid { color: color.to_uppercase(), alpha: 0.25 }, None);
    }

    fn axes(&mut self, a: &Area) {
        let st = round(Stroke::new(self.ink, 0.75));
        self.path(&[(vec![(a.x0, a.y0), (a.x0, a.y1), (a.x1, a.y1)], false)], Paint::None, Some(st));
    }

    /// Small text centred in the cell `[x, x + cw]`, top at `y`.
    fn label(&mut self, text: &str, x: f64, cw: f64, y: f64) {
        let cw = cw.min(self.w);
        let x = x.clamp(0.0, (self.w - cw).max(0.0));
        let look = Look { size: 6.0, color: self.ink.to_uppercase(), ..Look::default() };
        let mut para = Para::new(vec![Run::text(text, "body", look)]);
        para.align = "ctr".into();
        let tb = TextBody { insets: [0; 4], anchor: "t".into(), wrap: false, paras: vec![para], ..TextBody::default() };
        let frame = Frame::new(emu(x), emu(y), emu(cw), emu(LABEL_H.min(self.h - y)));
        let sp = SpObj { geom: Geom::preset("rect"), fill: Paint::None, line: None, text: Some(tb), equation: false };
        self.out.push(blank(frame, Kind::Text(sp)));
    }

    /// One label per cell, `n` cells across the plot, under the x axis.
    fn labels(&mut self, names: &[String], a: &Area, n: usize) {
        if names.is_empty() || n == 0 {
            return;
        }
        let cw = a.w() / n as f64;
        for (i, t) in names.iter().take(n).enumerate() {
            self.label(t, a.x0 + i as f64 * cw, cw, a.y1 + 2.0);
        }
    }
}

fn sample<F: Fn(f64) -> f64>(f: F, a: &Area) -> Pts {
    (0..SAMPLES)
        .map(|i| {
            let u = i as f64 / (SAMPLES - 1) as f64;
            a.at(u, f(u) * TOP)
        })
        .collect()
}

// Normalised curve controls describe a schematic, never a series of measurements.
// The domain stays fixed while the user edits centre, spread, slope and amplitude.
fn schematic(params: &BTreeMap<String, Value>, kind: &str, area: &Area, n: usize) -> Vec<Pts> {
    let centres = get_list(params, "centres");
    let spreads = get_list(params, "spreads");
    let gains = get_list(params, "gains");
    let slopes = get_list(params, "slopes");
    let at = |v: &[Value], i: usize, d: f64, lo: f64, hi: f64| {
        v.get(i).and_then(|x| x.as_f64().or_else(|| x.as_str()?.parse().ok()))
            .filter(|x| x.is_finite()).unwrap_or(d).clamp(lo,hi)
    };
    (0..n).map(|i| {
        let step = 1.0 / n.saturating_sub(1).max(1) as f64;
        let spacing = 0.6 / n as f64;
        let edge = kind == "membership" && (i == 0 || i+1 == n);
        let (mu, sigma) = match kind {
            "bell" => (0.5 + get_num(params, "mu", 0.) / 7., get_num(params, "sigma", 1.).abs() / 7.),
            "membership" if edge => (if i == 0 { step/2. } else { 1.-step/2. }, step/8.),
            "membership" => (i as f64*step, step/2./1.1774),
            _ => (0.5 + (i as f64 - (n as f64-1.)/2.)*spacing, spacing/2.355),
        };
        let x = at(&centres,i,mu,0.,1.);
        let width = at(&spreads,i,sigma,0.02,1.);
        let height = at(&gains,i,1.,0.05,1.);
        let slope = at(&slopes,i,1.,0.2,5.);
        sample(|u| {
            let t = (u-x) * slope / width;
            height * if edge { sigmoid(if i==0 {-t} else {t}) } else { gauss(t,0.,1.) }
        }, area)
    }).collect()
}

/// Both renderers share the same height function and camera. Shading
/// samples it more densely but never changes the outline's design scale.
fn surface(
    c: &mut Ctx,
    params: &BTreeMap<String, Value>,
    a: &Area,
    ink: &str,
    axes: bool,
    lw: f64,
    axis: f64,
) {
    let filled = get_flag(params, "surface_fill", false);
    let ramp = get_str(params, "surface_profile").as_deref() == Some("ramp");
    let count = if filled { 16 } else { 6 };
    let step = 5. / (count - 1) as f64;
    let steepness = get_num(params, "steepness", 6.).clamp(0.5, 30.);
    let radius = get_num(params, "radius", 0.62).clamp(0.1, 1.4);
    let z = |i: f64, j: f64| {
        let (u, v) = (i / 5. * 2. - 1., j / 5. * 2. - 1.);
        let distance = if ramp {
            0.58 + 0.7 * u.max(v)
        } else {
            (u * u + v * v).sqrt()
        };
        sigmoid(steepness * (radius - distance))
    };
    let proj = |i: f64, j: f64, z: f64| {
        if ramp {
            (0.52 * i - 0.84 * j, 0.6 * i + 0.21 * j - z * 2.6)
        } else {
            ((i - j) * 0.866, (i + j) * 0.5 - z * 3.4)
        }
    };
    let rows: Vec<Pts> = (0..count)
        .map(|j| {
            (0..count)
                .map(|i| {
                    let (x, y) = (i as f64 * step, j as f64 * step);
                    proj(x, y, z(x, y))
                })
                .collect()
        })
        .collect();
    let mut axl = Vec::new();
    if axes {
        let o = proj(-0.6, 5.6, 0.);
        for end in [proj(1.4, 5.6, 0.), proj(-0.6, 3.6, 0.), proj(-0.6, 5.6, 1.)] {
            axl.push(vec![o, end]);
        }
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in rows.iter().chain(axl.iter()).flatten() {
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    let scale = (a.w() / (x1 - x0)).min(a.h() / (y1 - y0));
    let (ox, oy) = (
        a.x0 + (a.w() - (x1 - x0) * scale) / 2.,
        a.y0 + (a.h() - (y1 - y0) * scale) / 2.,
    );
    let map = |p: &[(f64, f64)]| -> Pts {
        p.iter()
            .map(|&(x, y)| (ox + (x - x0) * scale, oy + (y - y0) * scale))
            .collect()
    };
    if filled {
        let colors = series_inks(params);
        let stops = ["443477", "24978E", "F4DB58"].map(|s| s.to_owned());
        let at = |i: usize| colors.get(i).filter(|s| !s.is_empty()).unwrap_or(&stops[i]);
        // Each quadrilateral is a native editable face. Paint from the
        // far corner towards the viewer to occlude the back of the peak.
        for j in 0..count - 1 {
            for i in 0..count - 1 {
                let level = z((i as f64 + 0.5) * step, (j as f64 + 0.5) * step) * 2.;
                let k = usize::from(level >= 1.);
                let weight = level - k as f64;
                let rgb = |s: &str, ch| u8::from_str_radix(&s[ch..ch + 2], 16).unwrap_or(0) as f64;
                let blend = |ch| {
                    (rgb(at(k), ch) * (1. - weight) + rgb(at(k + 1), ch) * weight).round() as u8
                };
                let color = format!("{:02X}{:02X}{:02X}", blend(0), blend(2), blend(4));
                let face = map(&[
                    rows[j][i],
                    rows[j][i + 1],
                    rows[j + 1][i + 1],
                    rows[j + 1][i],
                ]);
                c.path(
                    &[(face, true)],
                    Paint::solid(&color),
                    Some(round(Stroke::new(&color, 0.24))),
                );
            }
        }
    } else {
        let line = round(Stroke::new(ink, lw));
        for (i, row) in rows.iter().enumerate() {
            let col: Pts = rows.iter().map(|r| r[i]).collect();
            c.path(&[(map(row), false)], Paint::None, Some(line.clone()));
            c.path(&[(map(&col), false)], Paint::None, Some(line.clone()));
        }
    }
    for line in &axl {
        c.path(
            &[(map(line), false)],
            Paint::None,
            Some(round(Stroke::new(c.ink, axis))),
        );
    }
}

fn series_inks(params: &BTreeMap<String,Value>) -> Vec<String> {
    get_texts(params,"series_inks").iter().map(|s| {
        let hex=s.trim_start_matches('#');
        if hex.len()==6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {hex.to_ascii_uppercase()} else {String::new()}
    }).collect()
}

fn gauss(x: f64, mu: f64, sigma: f64) -> f64 {
    (-0.5 * ((x - mu) / sigma).powi(2)).exp()
}

fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z).exp())
}

/// A necessary check for proposed bars, never a claim of semantic agreement.
/// Read only the source brief, not example diagrams or model-generated notes.
#[cfg(feature = "web")]
pub(crate) fn missing_measurements(g: &crate::spec::Graph, source: &str, previous: Option<&crate::spec::Graph>) -> Vec<String> {
    // Thousands separators belong to a single measurement. Keep comma-separated lists.
    let mut numbers = String::with_capacity(source.len());
    for (i, ch) in source.char_indices() {
        if ch == ',' && numbers.ends_with(|c: char| c.is_ascii_digit())
            && source[i+1..].bytes().take_while(u8::is_ascii_digit).count() == 3 {
            continue;
        }
        numbers.push(ch);
    }
    let values: Vec<f64> = numbers.split(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '+' | '_' | '−')))
        .filter_map(|s| s.trim_end_matches('.').parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .collect();
    g.nodes.iter().filter(|n| {
        if n.module != "chart" || !get_str(&n.params, "chart").is_some_and(|s| s.eq_ignore_ascii_case("bars")) {
            return false;
        }
        if previous.is_some_and(|prev| prev.nodes.iter().any(|old| old.id == n.id && old.module == n.module
            && old.label == n.label && ["chart", "values", "labels"].iter().all(|k| old.params.get(*k) == n.params.get(*k)))) {
            return false;
        }
        bar_values(&n.params).is_none_or(|series| series.iter().any(|v| !values.contains(v)))
    }).map(|n| n.id.clone()).collect()
}

/// A new methods diagram can name an evaluation without making up a result.
/// Preserve identity, edges, variable bindings and captions. Existing figures
/// and user edits still go through the non-mutating measurement check.
#[cfg(feature = "web")]
pub(crate) fn evaluation_steps(g:&mut crate::spec::Graph, source:&str) -> Vec<String> {
    let missing = missing_measurements(g,source,None);
    let mut converted=Vec::new();
    for n in &mut g.nodes {
        if n.module!="chart" || !n.str("chart").is_some_and(|t|t.eq_ignore_ascii_case("bars"))
            || n.label.trim().is_empty() || n.role=="model" || crate::contracts::rigid(n) { continue; }
        let sparse=bar_values(&n.params).is_none_or(|v|v.len()<=3);
        if !sparse && !missing.contains(&n.id){ continue; }
        n.module="box".into();
        n.style.clear();
        n.params.retain(|key,_|matches!(key.as_str(),"col"|"lane"|"fill"|"line"|"bold"|"text"|"object_type"));
        converted.push(n.id.clone());
    }
    converted
}

// Keep positional correspondence between measurements and labels. Never make
// up a height, shift later measurements left, or silently truncate a series.
fn bar_values(params: &BTreeMap<String, Value>) -> Option<Vec<f64>> {
    let values = match params.get("values")? {
        Value::Array(v) => v.clone(),
        Value::String(v) => v.trim().trim_start_matches('[').trim_end_matches(']').split(',').map(|x| Value::String(x.trim().into())).collect(),
        _ => return None,
    };
    let labels = get_list(params, "labels");
    if !(1..=12).contains(&values.len()) || (!labels.is_empty() && labels.len() != values.len()) {
        return None;
    }
    values.iter().map(|value| {
        let n = match value {
            Value::Number(n) => n.as_f64()?,
            Value::String(s) => s.trim().parse::<f64>().ok()?,
            _ => return None,
        };
        (n.is_finite() && n >= 0.0).then_some(n)
    }).collect()
}

fn data_slot(w: f64, h: f64, ink: &str) -> Vec<Object> {
    let mut c = Ctx { w, h, ink, out: Vec::new() };
    c.label("No data", 0.0, w, (h - LABEL_H) / 2.0);
    c.out[0].name = "chart".into();
    c.out
}

/// The shapes of one chart in a `w` × `h` box (pt, origin top-left), drawn in `ink` (`RRGGBB`)
/// with the series in the document palette. `params` are the block's (`chart`, `n`, `labels`,
/// …). Object ids are 0 and names `chart`, `chart-2` …. Empty = no such chart (the block then
/// draws a dashed slot and says so).
pub fn objects(params: &BTreeMap<String, Value>, w: f64, h: f64, ink: &str) -> Vec<Object> {
    let kind = get_str(params, "chart").unwrap_or_default().to_lowercase();
    if !KINDS.contains(&kind.as_str()) || w < 8.0 || h < 8.0 {
        return Vec::new();
    }
    let ink = ink.trim_start_matches('#').to_uppercase();
    let names = get_texts(params, "labels");
    let label_h = if names.is_empty() { 0.0 } else { LABEL_H + 1.0 };
    let a = Area { x0: 2.0, x1: w - 2.0, y0: 2.0, y1: (h - 2.0 - label_h).max(6.0) };
    let mut c = Ctx { w, h, ink: &ink, out: Vec::new() };
    let axes = get_flag(params, "axes", true);
    let n_of = |lo: usize, hi: usize, d: usize| (get_num(params, "n", d as f64).round().max(lo as f64) as usize).min(hi);
    let inks = series_inks(params);
    let col = |i: usize| -> &str { inks.get(i).filter(|v| !v.is_empty()).map(String::as_str).unwrap_or(SERIES[i % SERIES.len()]) };

    match kind.as_str() {
        "bell" => {
            let curve = schematic(params, &kind, &a, 1).pop().unwrap();
            if get_flag(params, "curve_fill", get_flag(params, "fill", false)) {
                c.shade(&curve, a.y1, col(0));
            }
            if axes {
                c.axes(&a);
            }
            c.curve(curve, col(0));
            c.labels(&names, &a, 1);
        }
        "bells" => {
            let n = n_of(2, 5, 2);
            let curves = schematic(params, &kind, &a, n);
            if axes {
                c.axes(&a);
            }
            for (i, cv) in curves.into_iter().enumerate() {
                c.curve(cv, col(i));
            }
            c.labels(&names, &a, n);
        }
        "membership" => {
            let n = n_of(2, 5, 3);
            let curves = schematic(params, &kind, &a, n);
            if axes {
                c.axes(&a);
            }
            for (i, cv) in curves.into_iter().enumerate() {
                c.curve(cv, col(i));
            }
            c.labels(&names, &a, n);
        }
        "bars" => {
            let Some(vals) = bar_values(params) else { return data_slot(w, h, &ink) };
            let top = vals.iter().copied().fold(1.0, f64::max);
            let each = get_str(params, "colors").is_some_and(|s| s.eq_ignore_ascii_case("each"));
            if axes {
                c.axes(&a);
            }
            let cw = a.w() / vals.len() as f64;
            for (i, v) in vals.iter().enumerate() {
                let bh = v / top * TOP * a.h();
                if bh < 1e-6 {
                    continue;
                }
                let bw = cw * 0.78;
                let x = a.x0 + i as f64 * cw + (cw - bw) / 2.0;
                let sp = SpObj { geom: Geom::preset("rect"), fill: Paint::solid(col(if each { i } else { 0 })), line: None, text: None, equation: false };
                c.out.push(blank(Frame::new(emu(x), emu(a.y1 - bh), emu(bw), emu(bh)), Kind::Shape(sp)));
            }
            c.labels(&names, &a, vals.len());
        }
        "scatter" => {
            let n = n_of(1, 4, 3);
            let centres = [(0.3, 0.68), (0.72, 0.62), (0.45, 0.25), (0.8, 0.25)];
            // a fixed seed: the same points on every run
            let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
            let mut rnd = move || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((seed >> 33) as f64 + 1.0) / ((1u64 << 31) as f64 + 1.0)
            };
            let (sigma, r) = (0.075, 1.3);
            let mut clusters: Vec<Pts> = Vec::new();
            for i in 0..n {
                let (cx, cy) = if n == 1 { (0.5, 0.5) } else { centres[i] };
                let mut pts = Vec::new();
                for _ in 0..12 {
                    let (u1, u2) = (rnd(), rnd());
                    let m = (-2.0 * u1.ln()).sqrt() * sigma;
                    let ang = std::f64::consts::TAU * u2;
                    let (x, y) = a.at((cx + m * ang.cos()).clamp(0.02, 0.98), (cy + m * ang.sin()).clamp(0.02, 0.98));
                    pts.push((x.clamp(a.x0 + r, a.x1 - r), y.clamp(a.y0 + r, a.y1 - r)));
                }
                clusters.push(pts);
            }
            if axes {
                c.axes(&a);
            }
            for (i, pts) in clusters.iter().enumerate() {
                // all points of a cluster as one path of small circles (four Bézier arcs each)
                let k = 0.5523 * r;
                let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
                for &(x, y) in pts {
                    x0 = x0.min(x - r);
                    y0 = y0.min(y - r);
                    x1 = x1.max(x + r);
                    y1 = y1.max(y + r);
                }
                let (ew, eh) = (x1 - x0, y1 - y0);
                let u = |x: f64| num4(((x - x0) / ew).clamp(0.0, 1.0));
                let v = |y: f64| num4(((y - y0) / eh).clamp(0.0, 1.0));
                let mut d = String::new();
                for &(x, y) in pts {
                    if !d.is_empty() {
                        d.push(' ');
                    }
                    d.push_str(&format!(
                        "M {} {} C {} {} {} {} {} {} C {} {} {} {} {} {} C {} {} {} {} {} {} C {} {} {} {} {} {} Z",
                        u(x + r), v(y),
                        u(x + r), v(y + k), u(x + k), v(y + r), u(x), v(y + r),
                        u(x - k), v(y + r), u(x - r), v(y + k), u(x - r), v(y),
                        u(x - r), v(y - k), u(x - k), v(y - r), u(x), v(y - r),
                        u(x + k), v(y - r), u(x + r), v(y - k), u(x + r), v(y)
                    ));
                }
                c.out.push(blank(Frame::new(emu(x0), emu(y0), emu(ew), emu(eh)), Kind::Shape(custom(d, Paint::solid(col(i)), None))));
            }
            if get_flag(params, "ellipse", false) {
                for (i, pts) in clusters.iter().enumerate() {
                    let m = pts.len() as f64;
                    let (mx, my) = (pts.iter().map(|p| p.0).sum::<f64>() / m, pts.iter().map(|p| p.1).sum::<f64>() / m);
                    let sx = (pts.iter().map(|p| (p.0 - mx).powi(2)).sum::<f64>() / m).sqrt();
                    let sy = (pts.iter().map(|p| (p.1 - my).powi(2)).sum::<f64>() / m).sqrt();
                    let (rx, ry) = ((2.0 * sx).max(3.0), (2.0 * sy).max(3.0));
                    let (x0, y0) = ((mx - rx).max(a.x0), (my - ry).max(a.y0));
                    let (x1, y1) = ((mx + rx).min(a.x1), (my + ry).min(a.y1));
                    let mut st = Stroke::new(col(i), 1.0);
                    st.dash = "sysDash".into();
                    let sp = SpObj { geom: Geom::preset("ellipse"), fill: Paint::None, line: Some(st), text: None, equation: false };
                    c.out.push(blank(Frame::new(emu(x0), emu(y0), emu(x1 - x0), emu(y1 - y0)), Kind::Shape(sp)));
                }
            }
            c.labels(&names, &a, n);
        }
        _ => {
            surface(&mut c, params, &a, col(0), axes, 0.75, 0.75);
            c.labels(&names, &a, 1);
        }
    }
    let mut out = c.out;
    for (i, o) in out.iter_mut().enumerate() {
        o.name = if i == 0 { "chart".into() } else { format!("chart-{}", i + 1) };
    }
    out
}

fn text_width_units(s: &str) -> f64 {
    s.chars().map(|ch| if ch.is_ascii() { 0.58 } else { 1.05 }).sum::<f64>().max(1.0)
}

fn format_val(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn rounded_bar_shape(x: f64, y: f64, bw: f64, bh: f64, color: &str, scale: f64) -> Object {
    let r = (bw * 0.22).min(bh * 0.35).min(3.0 * scale);
    let sp = if r >= 0.35 && bw > 1.0 && bh > 1.0 {
        let rx = (r / bw).clamp(0.0, 0.48);
        let ry = (r / bh).clamp(0.0, 0.48);
        let d = format!(
            "M 0 1 L 0 {} Q 0 0 {} 0 L {} 0 Q 1 0 1 {} L 1 1 Z",
            num4(ry),
            num4(rx),
            num4(1.0 - rx),
            num4(ry)
        );
        custom(d, Paint::solid(color), None)
    } else {
        SpObj { geom: Geom::preset("rect"), fill: Paint::solid(color), line: None, text: None, equation: false }
    };
    blank(Frame::new(emu(x), emu(y), emu(bw), emu(bh)), Kind::Shape(sp))
}

impl Ctx<'_> {
    fn curve_w(&mut self, pts: Pts, color: &str, width_pt: f64) {
        self.path(&[(pts, false)], Paint::None, Some(round(Stroke::new(color, width_pt))));
    }

    fn shade_alpha(&mut self, curve: &Pts, base: f64, color: &str, alpha: f64) {
        let (Some(first), Some(last)) = (curve.first().copied(), curve.last().copied()) else { return };
        let mut pts = curve.clone();
        pts.push((last.0, base));
        pts.push((first.0, base));
        self.path(&[(pts, true)], Paint::Solid { color: color.to_uppercase(), alpha }, None);
    }

    fn gridlines(&mut self, a: &Area, scale: f64) {
        let lw = (0.45 * scale).max(0.3);
        let st = Stroke::new("E2E8F0", lw);
        for frac in [0.25, 0.50, 0.75] {
            let y = a.y1 - frac * TOP * a.h();
            if y > a.y0 + 0.5 && y < a.y1 - 0.5 {
                self.path(&[(vec![(a.x0, y), (a.x1, y)], false)], Paint::None, Some(st.clone()));
            }
        }
    }

    fn baseline(&mut self, a: &Area, scale: f64) {
        let lw = (0.65 * scale).max(0.45);
        let st = round(Stroke::new(self.ink, lw));
        self.path(&[(vec![(a.x0, a.y1), (a.x1, a.y1)], false)], Paint::None, Some(st));
    }

    fn axes_w(&mut self, a: &Area, scale: f64) {
        let lw = (0.65 * scale).max(0.45);
        let st = round(Stroke::new(self.ink, lw));
        self.path(&[(vec![(a.x0, a.y0), (a.x0, a.y1), (a.x1, a.y1)], false)], Paint::None, Some(st));
    }

    fn label_sized(&mut self, text: &str, x: f64, cw: f64, y: f64, size: f64, color: &str) {
        let cw = cw.min(self.w).max(1.0);
        let x = x.clamp(0.0, (self.w - cw).max(0.0));
        let y = y.clamp(0.0, (self.h - 1.0).max(0.0));
        let lh = (size * 1.35).min((self.h - y).max(0.5));
        let look = Look { size, color: color.to_uppercase(), ..Look::default() };
        let mut para = Para::new(vec![Run::text(text, "body", look)]);
        para.align = "ctr".into();
        let tb = TextBody { insets: [0; 4], anchor: "t".into(), wrap: false, paras: vec![para], ..TextBody::default() };
        let frame = Frame::new(emu(x), emu(y), emu(cw), emu(lh));
        let sp = SpObj { geom: Geom::preset("rect"), fill: Paint::None, line: None, text: Some(tb), equation: false };
        self.out.push(blank(frame, Kind::Text(sp)));
    }

    fn labels_adaptive(&mut self, names: &[String], a: &Area, n: usize, scale: f64, fs: f64) {
        if names.is_empty() || n == 0 {
            return;
        }
        let cw = a.w() / n as f64;
        let y = a.y1 + (2.0 * scale).min((self.h - a.y1).max(0.0) * 0.25);
        for (i, t) in names.iter().take(n).enumerate() {
            self.label_sized(t, a.x0 + i as f64 * cw, cw, y, fs, self.ink);
        }
    }
}

/// Modern publication-grade embedded chart shapes in a `w` × `h` box (pt, origin top-left),
/// scaled by `scale` and coloured with `palette` (or [`MODERN_SERIES`] when `None`).
pub fn objects_with(
    params: &BTreeMap<String, Value>,
    w: f64,
    h: f64,
    ink: &str,
    scale: f64,
    palette: Option<&[&str]>,
) -> Vec<Object> {
    let kind = get_str(params, "chart").unwrap_or_default().to_lowercase();
    if !KINDS.contains(&kind.as_str()) || w < 8.0 || h < 8.0 {
        return Vec::new();
    }
    let s = scale.max(0.25);
    let ink = ink.trim_start_matches('#').to_uppercase();
    let pal: Vec<String> = match palette {
        Some(p) if !p.is_empty() => p.iter().map(|c| c.trim_start_matches('#').to_uppercase()).collect(),
        _ => MODERN_SERIES.iter().map(|c| (*c).to_string()).collect(),
    };
    let inks = series_inks(params);
    let col = |i: usize| -> &str { inks.get(i).filter(|v| !v.is_empty()).map(String::as_str).unwrap_or(pal[i % pal.len()].as_str()) };
    let n_of = |lo: usize, hi: usize, d: usize| (get_num(params, "n", d as f64).round().max(lo as f64) as usize).min(hi);

    // Pre-parse bars values so cell count drives adaptive label sizing.
    let bar_vals: Vec<f64> = if kind == "bars" {
        let Some(vals) = bar_values(params) else { return data_slot(w, h, &ink) };
        vals
    } else {
        Vec::new()
    };

    let cell_n = match kind.as_str() {
        "bars" => bar_vals.len().max(1),
        "bells" => n_of(2, 5, 2),
        "membership" => n_of(2, 5, 3),
        "scatter" => n_of(1, 4, 3),
        _ => 1,
    };

    let names = get_texts(params, "labels");
    let pad_x = (4.0 * s).min(w * 0.08);
    let pad_top = (3.5 * s).min(h * 0.08);
    let pad_bot = (2.5 * s).min(h * 0.06);
    let plot_w = (w - 2.0 * pad_x).max(6.0);
    let cw_est = plot_w / cell_n as f64;
    let label_fs = if names.is_empty() {
        0.0
    } else {
        let max_u = names.iter().take(cell_n).map(|t| text_width_units(t)).fold(1.0, f64::max);
        let fit = (cw_est * 0.92) / max_u;
        (6.6 * s).min(fit).clamp(3.8 * s.min(1.0), 8.5 * s)
    };
    let label_h = if names.is_empty() { 0.0 } else { (label_fs * 1.35 + 2.5 * s).min(h * 0.30) };

    let show_values = kind == "bars" && get_flag(params, "show_values", false);
    let val_fs = if show_values {
        let max_u = bar_vals.iter().map(|v| text_width_units(&format_val(*v))).fold(1.0, f64::max);
        (5.4 * s).min((cw_est * 0.92) / max_u).clamp(3.6 * s.min(1.0), 6.8 * s)
    } else {
        0.0
    };
    let val_headroom = if show_values { (val_fs * 1.35 + 1.5 * s).min(h * 0.20) } else { 0.0 };

    let a = Area {
        x0: pad_x,
        x1: (w - pad_x).max(pad_x + 4.0),
        y0: (pad_top + val_headroom).min(h * 0.45),
        y1: (h - pad_bot - label_h).max((pad_top + val_headroom).min(h * 0.45) + 4.0).min(h - 1.0),
    };
    let mut c = Ctx { w, h, ink: &ink, out: Vec::new() };
    let axes = get_flag(params, "axes", true);
    let curve_lw = (1.35 * s).max(0.9);

    match kind.as_str() {
        "bell" => {
            let curve = schematic(params, &kind, &a, 1).pop().unwrap();
            if axes {
                c.gridlines(&a, s);
            }
            if get_flag(params, "curve_fill", get_flag(params, "fill", true)) {
                c.shade_alpha(&curve, a.y1, col(0), 0.14);
            }
            if axes {
                c.axes_w(&a, s);
            }
            c.curve_w(curve, col(0), curve_lw);
            c.labels_adaptive(&names, &a, 1, s, label_fs);
        }
        "bells" => {
            let n = n_of(2, 5, 2);
            let curves = schematic(params, &kind, &a, n);
            if axes {
                c.gridlines(&a, s);
            }
            if get_flag(params, "curve_fill", get_flag(params, "fill", true)) {
                for (i, cv) in curves.iter().enumerate() {
                    c.shade_alpha(cv, a.y1, col(i), 0.14);
                }
            }
            if axes {
                c.axes_w(&a, s);
            }
            for (i, cv) in curves.into_iter().enumerate() {
                c.curve_w(cv, col(i), curve_lw);
            }
            c.labels_adaptive(&names, &a, n, s, label_fs);
        }
        "membership" => {
            let n = n_of(2, 5, 3);
            let curves = schematic(params, &kind, &a, n);
            if axes {
                c.gridlines(&a, s);
            }
            if get_flag(params, "curve_fill", get_flag(params, "fill", true)) {
                for (i, cv) in curves.iter().enumerate() {
                    c.shade_alpha(cv, a.y1, col(i), 0.14);
                }
            }
            if axes {
                c.axes_w(&a, s);
            }
            for (i, cv) in curves.into_iter().enumerate() {
                c.curve_w(cv, col(i), curve_lw);
            }
            c.labels_adaptive(&names, &a, n, s, label_fs);
        }
        "bars" => {
            let top = bar_vals.iter().copied().fold(1e-9, f64::max).max(1.0);
            let color_mode = get_str(params, "colors");
            let bar_col = |i: usize| -> String {
                match color_mode.as_deref() {
                    Some(m) if m.eq_ignore_ascii_case("single") => col(0).to_string(),
                    Some(m) if m.eq_ignore_ascii_case("each") => col(i).to_string(),
                    Some(m) => {
                        let h = m.trim_start_matches('#');
                        if h.len() == 6 && h.chars().all(|ch| ch.is_ascii_hexdigit()) {
                            h.to_uppercase()
                        } else {
                            col(i).to_string()
                        }
                    }
                    None => col(i).to_string(),
                }
            };
            if axes {
                c.gridlines(&a, s);
            }
            let cw = a.w() / bar_vals.len() as f64;
            for (i, v) in bar_vals.iter().enumerate() {
                let bh = (v / top * TOP * a.h()).min(a.h());
                if bh < 1e-6 {
                    continue;
                }
                let bw = (cw * 0.58).max(1.2).min(cw * 0.85);
                let x = a.x0 + i as f64 * cw + (cw - bw) / 2.0;
                let y = a.y1 - bh;
                let fill_hex = bar_col(i);
                c.out.push(rounded_bar_shape(x, y, bw, bh, &fill_hex, s));
                if show_values {
                    let vy = (y - val_fs * 1.35 - 1.0 * s).max(0.5);
                    c.label_sized(&format_val(*v), a.x0 + i as f64 * cw, cw, vy, val_fs, &ink);
                }
            }
            if axes {
                c.baseline(&a, s);
            }
            c.labels_adaptive(&names, &a, bar_vals.len(), s, label_fs);
        }
        "scatter" => {
            let n = n_of(1, 4, 3);
            let centres = [(0.3, 0.68), (0.72, 0.62), (0.45, 0.25), (0.8, 0.25)];
            let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
            let mut rnd = move || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((seed >> 33) as f64 + 1.0) / ((1u64 << 31) as f64 + 1.0)
            };
            let sigma = 0.075;
            let r = (1.45 * s).clamp(1.0, 2.8);
            let mut clusters: Vec<Pts> = Vec::new();
            for i in 0..n {
                let (cx, cy) = if n == 1 { (0.5, 0.5) } else { centres[i] };
                let mut pts = Vec::new();
                for _ in 0..12 {
                    let (u1, u2) = (rnd(), rnd());
                    let m = (-2.0 * u1.ln()).sqrt() * sigma;
                    let ang = std::f64::consts::TAU * u2;
                    let (x, y) = a.at((cx + m * ang.cos()).clamp(0.02, 0.98), (cy + m * ang.sin()).clamp(0.02, 0.98));
                    pts.push((x.clamp(a.x0 + r, a.x1 - r), y.clamp(a.y0 + r, a.y1 - r)));
                }
                clusters.push(pts);
            }
            if axes {
                c.gridlines(&a, s);
                c.axes_w(&a, s);
            }
            for (i, pts) in clusters.iter().enumerate() {
                let k = 0.5523 * r;
                let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
                for &(x, y) in pts {
                    x0 = x0.min(x - r);
                    y0 = y0.min(y - r);
                    x1 = x1.max(x + r);
                    y1 = y1.max(y + r);
                }
                let (ew, eh) = ((x1 - x0).max(1e-3), (y1 - y0).max(1e-3));
                let u = |x: f64| num4(((x - x0) / ew).clamp(0.0, 1.0));
                let v = |y: f64| num4(((y - y0) / eh).clamp(0.0, 1.0));
                let mut d = String::new();
                for &(x, y) in pts {
                    if !d.is_empty() {
                        d.push(' ');
                    }
                    d.push_str(&format!(
                        "M {} {} C {} {} {} {} {} {} C {} {} {} {} {} {} C {} {} {} {} {} {} C {} {} {} {} {} {} Z",
                        u(x + r), v(y),
                        u(x + r), v(y + k), u(x + k), v(y + r), u(x), v(y + r),
                        u(x - k), v(y + r), u(x - r), v(y + k), u(x - r), v(y),
                        u(x - r), v(y - k), u(x - k), v(y - r), u(x), v(y - r),
                        u(x + k), v(y - r), u(x + r), v(y - k), u(x + r), v(y)
                    ));
                }
                c.out.push(blank(Frame::new(emu(x0), emu(y0), emu(ew), emu(eh)), Kind::Shape(custom(d, Paint::solid(col(i)), None))));
            }
            if get_flag(params, "ellipse", false) {
                for (i, pts) in clusters.iter().enumerate() {
                    let m = pts.len() as f64;
                    let (mx, my) = (pts.iter().map(|p| p.0).sum::<f64>() / m, pts.iter().map(|p| p.1).sum::<f64>() / m);
                    let sx = (pts.iter().map(|p| (p.0 - mx).powi(2)).sum::<f64>() / m).sqrt();
                    let sy = (pts.iter().map(|p| (p.1 - my).powi(2)).sum::<f64>() / m).sqrt();
                    let (rx, ry) = ((2.0 * sx).max(3.0), (2.0 * sy).max(3.0));
                    let (x0, y0) = ((mx - rx).max(a.x0), (my - ry).max(a.y0));
                    let (x1, y1) = ((mx + rx).min(a.x1), (my + ry).min(a.y1));
                    let mut st = Stroke::new(col(i), (0.9 * s).max(0.6));
                    st.dash = "sysDash".into();
                    let sp = SpObj { geom: Geom::preset("ellipse"), fill: Paint::None, line: Some(st), text: None, equation: false };
                    c.out.push(blank(Frame::new(emu(x0), emu(y0), emu(x1 - x0), emu(y1 - y0)), Kind::Shape(sp)));
                }
            }
            c.labels_adaptive(&names, &a, n, s, label_fs);
        }
        _ => {
            surface(&mut c, params, &a, col(0), axes, (0.8 * s).max(0.55), (0.65 * s).max(0.45));
            c.labels_adaptive(&names, &a, 1, s, label_fs);
        }
    }
    let mut out = c.out;
    for (i, o) in out.iter_mut().enumerate() {
        o.name = if i == 0 { "chart".into() } else { format!("chart-{}", i + 1) };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(kv: &[(&str, Value)]) -> BTreeMap<String, Value> {
        kv.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }
    fn make(kv: &[(&str, Value)]) -> Vec<Object> {
        objects(&p(kv), 84.0, 56.0, "1D3B63")
    }
    fn sp(o: &Object) -> &SpObj {
        o.kind.sp().unwrap()
    }
    /// All number pairs of a path, in order.
    fn pts(o: &Object) -> Vec<(f64, f64)> {
        let d = sp(o).geom.path.clone().unwrap();
        let nums: Vec<f64> = d.split_whitespace().filter_map(|t| t.parse().ok()).collect();
        nums.chunks(2).map(|c| (c[0], c[1])).collect()
    }
    /// The curves: round-capped lines 1.25 pt wide.
    fn curves(os: &[Object]) -> Vec<&Object> {
        os.iter().filter(|o| matches!(&o.kind, Kind::Shape(s) if s.line.as_ref().is_some_and(|l| l.width_pt == 1.25))).collect()
    }
    fn color(o: &Object) -> String {
        sp(o).line.as_ref().unwrap().color.clone()
    }
    fn fills(os: &[Object]) -> Vec<&Object> {
        os.iter().filter(|o| matches!(&o.kind, Kind::Shape(s) if matches!(s.fill, Paint::Solid { alpha, .. } if alpha < 1.0))).collect()
    }

    #[test]
    fn changing_one_curve_preserves_the_other_two_and_uses_a_stable_axis() {
        let make_three = |slope: f64| make(&[("chart", json!("bells")), ("n", json!(3)),
            ("slopes", json!([1,slope,1])), ("series_inks", json!(["auto","009966","auto"]))]);
        let (a,b) = (make_three(1.),make_three(2.));
        let (a,b) = (curves(&a),curves(&b));
        assert_eq!(pts(a[0]),pts(b[0]));
        assert_ne!(pts(a[1]),pts(b[1]));
        assert_eq!(pts(a[2]),pts(b[2]));
        assert_eq!(color(b[1]),"009966");
        assert_eq!(color(b[2]),SERIES[2]);
        let x = make(&[("chart", json!("bell"))]);
        let y = make(&[("chart", json!("bell")), ("mu",json!(1.))]);
        assert_ne!(pts(curves(&x)[0]),pts(curves(&y)[0]));
    }

    #[test]
    fn a_bell_is_one_curve_highest_at_its_mean() {
        let os = make(&[("chart", json!("bell"))]);
        let cs = curves(&os);
        assert_eq!(cs.len(), 1);
        let q = pts(cs[0]);
        let top = q.iter().cloned().fold((0.0, 2.0), |m, p| if p.1 < m.1 { p } else { m });
        assert!((top.0 - 0.5).abs() < 0.03, "peak at {}", top.0);
        assert!(q[0].1 > 0.95 && q[q.len() - 1].1 > 0.95, "tails reach the baseline");
        assert!(sp(cs[0]).line.as_ref().unwrap().cap == "round");
        assert!(fills(&os).is_empty());
    }

    #[test]
    fn a_filled_bell_has_a_shape_under_the_curve() {
        let os = make(&[("chart", json!("Bell")), ("fill", json!(true))]);
        let f = fills(&os);
        assert_eq!(f.len(), 1);
        assert!(sp(f[0]).line.is_none());
        assert!(sp(f[0]).geom.path.as_ref().unwrap().ends_with('Z'));
        // the fill comes before the curve
        let (fi, ci) = (os.iter().position(|o| o == f[0]).unwrap(), os.iter().position(|o| o == curves(&os)[0]).unwrap());
        assert!(fi < ci);
    }

    #[test]
    fn bells_overlap_and_each_has_its_colour() {
        let os = make(&[("chart", json!("bells")), ("n", json!(3))]);
        let cs = curves(&os);
        assert_eq!(cs.len(), 3);
        let cols: std::collections::BTreeSet<String> = cs.iter().map(|o| color(o)).collect();
        assert_eq!(cols.len(), 3);
        for pair in cs.windows(2) {
            let (a, b) = (&pair[0].frame, &pair[1].frame);
            assert!(a.x + a.w > b.x, "neighbouring bells overlap");
        }
        assert_eq!(make(&[("chart", json!("bells"))]).iter().filter(|o| curves(std::slice::from_ref(o)).len() == 1).count(), 2);
    }

    #[test]
    fn membership_first_falls_last_rises() {
        let os = make(&[("chart", json!("membership")), ("n", json!(3))]);
        let cs = curves(&os);
        assert_eq!(cs.len(), 3);
        let (f, m, l) = (pts(cs[0]), pts(cs[1]), pts(cs[2]));
        assert!(f[0].1 < 0.05 && f[f.len() - 1].1 > 0.95, "first: high then low");
        assert!(l[0].1 > 0.95 && l[l.len() - 1].1 < 0.05, "last: low then high");
        let top = m.iter().cloned().fold((0.0, 2.0), |a, p| if p.1 < a.1 { p } else { a });
        assert!((top.0 - 0.5).abs() < 0.05, "the middle one is a bell");
    }

    #[cfg(feature = "web")]
    #[test]
    fn a_methods_step_keeps_its_links_when_there_is_no_publishable_series() {
        for (values, expected) in [("1,2","box"),("1,2,3","box"),("1,2,3,8","box"),("1,2,3,4","chart")] {
            let mut g = crate::dsl::parse(&format!("fig sample\nx: box \"Test\"\ny: chart \"Accuracy\" chart=bars values=[{values}] col=1\nz: label \"Report\"\nx -> y -> z")).unwrap();
            let original=g.clone();
            let changed=evaluation_steps(&mut g,"Results 1, 2, 3 and 4");
            let y=&g.nodes[1];
            assert_eq!(g.edges,original.edges);
            assert_eq!(y.module,expected);
            assert_eq!(y.label,"Accuracy");
            assert_eq!(y.num("col"),Some(1.));
            if expected=="box" {
                assert_eq!(changed,["y"]);
                assert!(!y.params.contains_key("values"));
            } else {
                assert_eq!(g,original);
            }
        }
    }

    #[cfg(feature = "web")]
    #[test]
    fn proposed_bars_need_complete_source_values_not_substrings() {
        let g = crate::dsl::parse(r#"fig p
test: chart "Score" chart=bars values=[8,9,10] labels=["a","b","c"]"#).unwrap();
        assert_eq!(missing_measurements(&g, "8, 9 and 10.", None), Vec::<String>::new());
        assert!(missing_measurements(&g, "分別為8、9及10例", None).is_empty());
        for src in ["8, 9, 1,010", "8, 9, 110", "8, 9, -10", "8, 9, 0.10", "8, 9, M10", "8, 9, 10.3", "10 cases"] {
            assert_eq!(missing_measurements(&g, src, None), ["test"], "{src}");
        }
        assert!(missing_measurements(&g, "move it", Some(&g)).is_empty());
        let mut revised = g.clone();
        revised.nodes[0].label = "Different cohort".into();
        assert_eq!(missing_measurements(&revised, "move it", Some(&g)), ["test"]);
    }

    #[test]
    fn invalid_bars_show_a_data_slot_in_both_renderers() {
        for v in [json!([]), json!([1,null,2]), json!("1,,2"), json!([1,-1]), json!(["NaN"]), json!(vec![1;13])] {
            let params = p(&[("chart", json!("bars")), ("values", v)]);
            for out in [objects(&params, 90., 60., "111111"), objects_with(&params, 90., 60., "111111", 1., None)] {
                assert_eq!(out.len(), 1);
                assert!(matches!(out[0].kind, Kind::Text(_)));
            }
        }
        assert_eq!(bar_values(&p(&[("values", json!([0, "0.123456"]))])), Some(vec![0., 0.123456]));
        assert!(bar_values(&p(&[("values", json!([1])), ("labels", json!(["a","b"]))])).is_none());
    }

    #[test]
    fn bars_follow_their_values() {
        let os = make(&[("chart", json!("bars")), ("values", json!([0.25, 0.5, 1.0]))]);
        let bars: Vec<&Object> = os.iter().filter(|o| sp(o).geom.prst == "rect").collect();
        assert_eq!(bars.len(), 3);
        let r = bars[2].frame.h as f64 / bars[0].frame.h as f64;
        assert!((r - 4.0).abs() < 0.01, "ratio {r}");
        let bottoms: Vec<i64> = bars.iter().map(|b| b.frame.y + b.frame.h).collect();
        assert!(bottoms.windows(2).all(|w| w[0] == w[1]), "all stand on the axis");
        let one: std::collections::BTreeSet<String> = bars.iter().map(|b| format!("{:?}", sp(b).fill)).collect();
        assert_eq!(one.len(), 1);
        let each = make(&[("chart", json!("bars")), ("colors", json!("each")), ("values", json!([1, 2, 3, 4, 5]))]);
        let n: std::collections::BTreeSet<String> = each.iter().filter(|o| sp(o).geom.prst == "rect").map(|b| format!("{:?}", sp(b).fill)).collect();
        assert_eq!(n.len(), 5);
    }

    #[test]
    fn scatter_is_the_same_every_time() {
        let a = make(&[("chart", json!("scatter")), ("ellipse", json!(true))]);
        let b = make(&[("chart", json!("scatter")), ("ellipse", json!(true))]);
        assert_eq!(a, b);
        // axes + 3 clusters + 3 outlines
        assert_eq!(a.len(), 7);
        let dots = a.iter().filter(|o| sp(o).geom.path.as_ref().is_some_and(|d| d.matches('M').count() == 12)).count();
        assert_eq!(dots, 3);
    }

    #[test]
    fn surface_shading_is_optional_and_keeps_editable_faces_in_bounds() {
        let mut params = p(&[
            ("chart", json!("surface")),
            ("axes", json!(false)),
            ("surface_fill", json!(true)),
        ]);
        let faces = objects(&params, 160., 90., "222222");
        assert_eq!(faces.len(), 225);
        params.insert("surface_profile".into(), json!("ramp"));
        params.insert("series_inks".into(), json!(["112233", "aabbcc", "ff00ee"]));
        let next = objects_with(&params, 160., 90., "222222", 1., None);
        assert_eq!(faces.len(), next.len());
        assert_ne!(sp(&faces[0]).fill, sp(&next[0]).fill);
        for o in faces.iter().chain(next.iter()) {
            assert!(!sp(o).fill.is_none());
            assert!(
                o.frame.x >= 0
                    && o.frame.y >= 0
                    && o.frame.x + o.frame.w <= emu(160.)
                    && o.frame.y + o.frame.h <= emu(90.)
            );
        }
    }

    #[test]
    fn a_surface_is_lines_only() {
        let os = make(&[("chart", json!("surface"))]);
        assert!(os.len() >= 12 && os.len() < 40);
        for o in &os {
            let s = sp(o);
            assert!(s.fill.is_none());
            assert!(s.line.is_some());
            assert_eq!(s.geom.prst, "custom");
        }
        let bare = make(&[("chart", json!("surface")), ("axes", json!(false))]);
        assert_eq!(bare.len(), 12);
    }

    #[test]
    fn every_chart_stays_in_its_box() {
        for (w, h) in [(84.0, 56.0), (40.0, 30.0), (200.0, 120.0)] {
            for k in KINDS {
                for extra in [json!(false), json!(true)] {
                    let params = p(&[
                        ("chart", json!(k)),
                        ("fill", extra.clone()),
                        ("ellipse", extra.clone()),
                        ("n", json!(5)),
                        ("labels", json!(["alpha", "beta", "gamma", "delta", "eps"])),
                    ]);
                    let os = objects(&params, w, h, "000000");
                    assert!(!os.is_empty(), "{k}");
                    let (we, he) = (emu(w), emu(h));
                    for o in &os {
                        let f = &o.frame;
                        assert!(f.x >= 0 && f.y >= 0 && f.x + f.w <= we && f.y + f.h <= he, "{k} {} {:?}", o.name, f);
                        if let Some(d) = sp(o).geom.path.as_ref() {
                            for t in d.split_whitespace().filter_map(|t| t.parse::<f64>().ok()) {
                                assert!((-1e-6..=1.0 + 1e-6).contains(&t), "{k} coordinate {t}");
                            }
                        }
                    }
                    assert!(os.len() <= 45, "{k} has {} objects", os.len());
                }
            }
        }
    }

    #[test]
    fn axes_can_be_left_out() {
        for k in KINDS {
            let with = make(&[("chart", json!(k)), ("values", json!([1, 2]))]);
            let without = make(&[("chart", json!(k)), ("axes", json!(false)), ("values", json!([1, 2]))]);
            assert!(without.len() < with.len(), "{k}");
        }
        let os = make(&[("chart", json!("bell")), ("axes", json!("false"))]);
        assert_eq!(os.len(), 1);
        assert!(os.iter().all(|o| sp(o).line.as_ref().unwrap().width_pt != 0.75));
    }

    #[test]
    fn labels_are_written() {
        let os = make(&[("chart", json!("bells")), ("labels", json!(["low", "high"]))]);
        let texts: Vec<(String, f64)> = os
            .iter()
            .filter_map(|o| match &o.kind {
                Kind::Text(s) => {
                    let t = s.text.as_ref().unwrap();
                    Some((t.plain_text(), t.paras[0].runs[0].look.size))
                }
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec![("low".to_string(), 6.0), ("high".to_string(), 6.0)]);
        let ax = os.iter().find(|o| sp(o).line.as_ref().is_some_and(|l| l.width_pt == 0.75)).unwrap();
        let lab = os.iter().find(|o| matches!(o.kind, Kind::Text(_))).unwrap();
        assert!(lab.frame.y >= ax.frame.y + ax.frame.h, "labels sit under the x axis");
        // the labels may also be written as a bracket list in a string
        assert_eq!(make(&[("chart", json!("bell")), ("labels", json!("[x]"))]).iter().filter(|o| matches!(o.kind, Kind::Text(_))).count(), 1);
    }

    #[test]
    fn an_unknown_chart_draws_nothing() {
        assert!(make(&[("chart", json!("pie"))]).is_empty());
        assert!(make(&[]).is_empty());
        assert!(make(&[("chart", json!(3))]).is_empty());
    }

    #[test]
    fn names_count_up_from_chart() {
        let os = make(&[("chart", json!("bells")), ("n", json!(3)), ("labels", json!(["a", "b", "c"]))]);
        assert_eq!(os[0].name, "chart");
        for (i, o) in os.iter().enumerate().skip(1) {
            assert_eq!(o.name, format!("chart-{}", i + 1));
            assert_eq!(o.id, 0);
        }
    }

    #[test]
    fn objects_with_modern_bars_use_palette_gridlines_rounded_bars_and_values() {
        let params = p(&[
            ("chart", json!("bars")),
            ("values", json!([0.4, 0.85, 0.62])),
            ("labels", json!(["Base", "Ours", "Abl"])),
            ("show_values", json!(true)),
        ]);
        let os = objects_with(&params, 120.0, 72.0, "1E293B", 1.0, None);
        // 3 faint gridlines in #E2E8F0
        let grids = os.iter().filter(|o| sp(o).line.as_ref().is_some_and(|l| l.color == "E2E8F0")).count();
        assert_eq!(grids, 3);
        // 3 solid-filled bars with distinct MODERN_SERIES colors
        let bar_cols: Vec<String> = os
            .iter()
            .filter_map(|o| match &o.kind {
                Kind::Shape(s) => match &s.fill {
                    Paint::Solid { color, alpha } if *alpha >= 0.99 => Some(color.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(bar_cols, vec!["3B5BDB", "2B8A8E", "E67700"]);
        // Rounded top corners (custom Q path)
        let rounded = os.iter().filter(|o| sp(o).geom.path.as_deref().is_some_and(|d| d.contains(" Q "))).count();
        assert_eq!(rounded, 3);
        // 3 value labels + 3 x-axis labels
        let texts: Vec<String> = os
            .iter()
            .filter_map(|o| match &o.kind {
                Kind::Text(s) => Some(s.text.as_ref().unwrap().plain_text()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["0.4", "0.85", "0.62", "Base", "Ours", "Abl"]);

        // Single-color override works
        let single_p = p(&[("chart", json!("bars")), ("values", json!([1, 2, 3])), ("colors", json!("single"))]);
        let single_os = objects_with(&single_p, 100.0, 60.0, "1E293B", 1.0, None);
        let uniq: std::collections::BTreeSet<String> = single_os
            .iter()
            .filter_map(|o| match &o.kind {
                Kind::Shape(s) => match &s.fill {
                    Paint::Solid { color, alpha } if *alpha >= 0.99 => Some(color.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(uniq.len(), 1);
        assert!(uniq.contains("3B5BDB"));
    }

    #[test]
    fn objects_with_curves_have_soft_fill_and_stay_in_box() {
        for kind in ["bell", "bells", "membership"] {
            let params = p(&[("chart", json!(kind)), ("n", json!(3))]);
            let os = objects_with(&params, 110.0, 68.0, "1E293B", 1.0, None);
            let soft: Vec<&Object> = os
                .iter()
                .filter(|o| matches!(&o.kind, Kind::Shape(s) if matches!(s.fill, Paint::Solid { alpha, .. } if (alpha - 0.14).abs() < 1e-6)))
                .collect();
            let want = if kind == "bell" { 1 } else { 3 };
            assert_eq!(soft.len(), want, "{kind} should have {want} soft fills");
        }
        // Every kind stays strictly within its box across scales and sizes
        for (w, h, sc) in [(84.0, 56.0, 1.0), (48.0, 36.0, 0.7), (180.0, 110.0, 1.4)] {
            for k in KINDS {
                let params = p(&[
                    ("chart", json!(k)),
                    ("n", json!(4)),
                    ("show_values", json!(true)),
                    ("ellipse", json!(true)),
                    ("labels", json!(["alpha", "beta", "gamma", "delta"])),
                ]);
                let os = objects_with(&params, w, h, "1E293B", sc, None);
                assert!(!os.is_empty(), "{k}");
                let (we, he) = (emu(w), emu(h));
                for o in &os {
                    let f = &o.frame;
                    assert!(f.x >= 0 && f.y >= 0 && f.x + f.w <= we + 2 && f.y + f.h <= he + 2, "{k} {} {:?} vs ({we},{he})", o.name, f);
                    if let Some(d) = sp(o).geom.path.as_ref() {
                        for t in d.split_whitespace().filter_map(|t| t.parse::<f64>().ok()) {
                            assert!((-1e-6..=1.0 + 1e-6).contains(&t), "{k} coordinate {t}");
                        }
                    }
                }
            }
        }
    }
}
