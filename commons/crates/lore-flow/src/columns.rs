//! A study's workflow in four columns, placed and wired by one computation.
//!
//! The graph names each block's `col` (0 test data, 1 models and their training data, 2
//! predictions, 3 results) and, in column 1, its `lane` (top to bottom). Left to right is
//! inference and up and down is training, so a reader tells them apart before reading a word.
//!
//! One computation: the largest text whose columns, rows and gaps fit the frame, then the
//! largest pictures and model shapes that still fit at that text; what is left goes to the gaps.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;

use crate::layout::{Layout, LayoutOptions, Placed};
use crate::modules::{self, Body, Ctx, Library};
use crate::route::{Route, Side};
use crate::spec::{Graph, Node};
use crate::theme::Theme;
use crate::text::{self, Vars};

/// Printed text is searched between these (pt): larger looks like a slide beside the paper's own.
const TEXT_PT: (f64, f64) = (4.0, 8.5);
/// Pictures and model shapes grow at most this much over their natural size.
const GROW: f64 = 2.6;

/// A name up to this many times the text size stays on one line even where names are broken.
const SHORT_NAME: f64 = 5.5;
/// How much of its colour a compared path's band has.
const BAND_FILL: f64 = 0.05;
/// How much a band hides of a line that runs beneath it.
pub(crate) const BAND_COVER: f64 = 0.7;
/// The band's rim round its model and prediction, across and up, in parts of the text size.
const BAND_RIM: (f64, f64) = (0.8, 0.45);

/// Line weights in parts of the text size, whatever the theme: a theme's heavy main line drew the eye
/// to the wiring before the models.
const FLOW_W: f64 = 0.105;
const TRAIN_W: f64 = 0.085;
const MODEL_W: f64 = 0.13;
const RESULT_W: f64 = 0.12;
const BLOCK_W: f64 = 0.085;
/// How much of a path's own colour its model and its prediction are filled with: the model first.
const MODEL_FILL: f64 = 0.18;
const BLOCK_FILL: f64 = 0.09;
/// The narrow end of a model's shape: at half, a long name met the slanting sides.
const NARROW: f64 = 0.7;
/// A picture's side and a model's height stop growing here (text sizes): pictures outweighed the models.
const PICTURE_MAX: f64 = 2.9;
const MODEL_MAX: f64 = 3.4;
/// Reserved header strip & inner padding for the three visual phase panels (`a.`, `b.`, `c.`), in text sizes.
const PHASE_HEAD: f64 = 1.45;
const PHASE_PAD_X: f64 = 0.40;
const PHASE_PAD_Y: f64 = 0.35;

/// Dynamic titles for the three visual phase panels (`a.` test cohorts, `b.` training & models, `c.` evaluation).
fn phase_titles(g: &Graph) -> [String; 3] {
    let n_tests = (0..g.nodes.len()).filter(|&i| col(g, i) == 0).count();
    let a = if n_tests >= 2 { "a. Test Cohorts" } else { "a. Test Data" }.to_string();
    let train_verbs: Vec<String> = g
        .edges
        .iter()
        .filter(|e| e.dash.is_some())
        .map(|e| e.label.to_ascii_lowercase())
        .collect();
    let has_pre = train_verbs.iter().any(|v| v.contains("pretrain") || v.contains("pre-train"));
    let has_ft = train_verbs.iter().any(|v| v.contains("fine-tun") || v.contains("finetun"));
    let b = if has_pre && has_ft {
        "b. Pretraining & Fine-tuning"
    } else if has_pre {
        "b. Pretraining & Inference"
    } else if !train_verbs.is_empty() {
        "b. Training & Inference"
    } else {
        "b. Model Inference"
    }
    .to_string();
    let c = "c. Evaluation".to_string();
    [a, b, c]
}

pub(crate) struct Placement {
    pub graph: Graph,
    pub theme: Theme,
    pub layout: Layout,
    pub routes: Vec<Route>,
}

/// Where names are broken; every way is tried and the one with the largest text is drawn.
#[derive(Clone, Copy)]
struct Breaks {
    /// Names of several words stand on two lines, which trades width for height.
    names: bool,
    /// A prediction given a word to a line stands on two lines.
    predictions: bool,
}

struct One<'a> {
    g: &'a Graph,
    theme: &'a Theme,
    vars: &'a Vars,
    lib: &'a Library,
    size: &'a dyn Fn(&str) -> Option<(u32, u32)>,
}

/// Everything placed at one text size and one growth, from (0, 0).
struct Try {
    graph: Graph,
    k: f64,
    bodies: Vec<Body>,
    at: Vec<(f64, f64)>,
    routes: Vec<Route>,
    said: BTreeMap<usize, [f64; 2]>,
    phases: [(String, crate::layout::Rect, crate::layout::Rect); 3],
    w: f64,
    h: f64,
}

fn col(g: &Graph, i: usize) -> usize {
    g.nodes[i].num("col").unwrap_or(1.0).clamp(0.0, 3.0) as usize
}

fn rgb(hex: &str) -> Option<[f64; 3]> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let mut out = [0.0; 3];
    for (i, v) in out.iter_mut().enumerate() {
        *v = u8::from_str_radix(&h[2 * i..2 * i + 2], 16).ok()? as f64;
    }
    Some(out)
}

/// `share` of `colour` over `paper`.
fn over(colour: &str, paper: &str, share: f64) -> String {
    let (Some(c), Some(p)) = (rgb(colour), rgb(paper)) else { return colour.to_string() };
    (0..3).map(|i| format!("{:02X}", (p[i] + (c[i] - p[i]) * share).round() as u8)).collect()
}

/// WCAG contrast of two colours.
fn contrast(a: &str, b: &str) -> f64 {
    let light = |s: &str| {
        let part = |v: f64| {
            let v = v / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        rgb(s).map_or(0.0, |c| 0.2126 * part(c[0]) + 0.7152 * part(c[1]) + 0.0722 * part(c[2]))
    };
    let (x, y) = (light(a), light(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// A text colour darkened, its hue kept, until it reads in print (4.5 to 1) on paper and on a band,
/// which is a little darker than paper.
pub(crate) fn readable(colour: &str, theme: &Theme) -> String {
    let mut c = colour.to_string();
    for i in 1..=20 {
        if contrast(&c, &theme.colors.paper) >= 4.9 {
            break;
        }
        c = over("000000", colour, i as f64 / 20.0);
    }
    c
}

/// A name on two lines, broken where the longer line is shortest: a word to a line read as a list.
fn halved(name: &str, wide: &dyn Fn(&str) -> f64) -> String {
    let words: Vec<&str> = name.split(' ').collect();
    let at = |i: usize| (words[..i].join(" "), words[i..].join(" "));
    (1..words.len())
        .map(at)
        .min_by(|a, b| wide(&a.0).max(wide(&a.1)).total_cmp(&wide(&b.0).max(wide(&b.1))))
        .map_or(name.to_string(), |(a, b)| format!("{a}\\\\{b}"))
}

/// Push blocks centred at `want` apart until none overlaps (order kept).
fn spread(want: &mut [(usize, f64, f64)], gap: f64) {
    want.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    for i in 1..want.len() {
        let low = want[i - 1].1 + want[i - 1].2 / 2.0 + gap + want[i].2 / 2.0;
        want[i].1 = want[i].1.max(low);
    }
}

impl One<'_> {
    /// A block's weights and fills: models first, then the result, then predictions and data.
    fn dress(&self, node: &mut Node, model: bool, col: usize) {
        let (c, small) = (&self.theme.colors, self.theme.small_size());
        let set = |node: &mut Node, key: &str, v: serde_json::Value| {
            node.params.insert(key.into(), v);
        };
        if node.module == "image" {
            // a set of images, not one picture that failed to load
            node.module = "image-stack".into();
            set(node, "n", json!(2));
            set(node, "offset", json!(0.3 * small));
            set(node, "line", json!(over(&c.ink, &c.paper, 0.55)));
            set(node, "line_w", json!(BLOCK_W * small));
            return;
        }
        let own = node.str("line").and_then(|l| self.theme.tint(l)).map(|(_, l)| l);
        let share = if model { MODEL_FILL } else { BLOCK_FILL };
        set(node, "fill", json!(over(own.as_deref().unwrap_or(&c.ink), &c.paper, share)));
        set(node, "line_w", json!(small * if model { MODEL_W } else if col == 3 { RESULT_W } else { BLOCK_W }));
        if col == 3 {
            set(node, "bold", json!(true));
        }
    }

    /// `extra` = room given to each gap between columns and between rows.
    fn attempt(&self, t: f64, grow: f64, extra: (f64, f64), broken: Breaks) -> Option<Try> {
        let g = self.g;
        let n = g.nodes.len();
        let k = t / self.theme.small_size();
        let word = |s: &str| if s.is_empty() { 0.0 } else { text::block(&self.vars.resolve(s), t).0 as f64 };
        let cols: Vec<usize> = (0..n).map(|i| col(g, i)).collect();
        let ends: Vec<(usize, usize)> = g.edges.iter().map(|e| Some((g.node_index(&e.from)?, g.node_index(&e.to)?))).collect::<Option<_>>()?;
        let is_model = |i: usize| cols[i] == 1 && g.nodes[i].module != "image";
        // column 1, top to bottom
        let lanes: Vec<i64> = (0..n).filter(|&i| cols[i] == 1).map(|i| g.nodes[i].num("lane").unwrap_or(0.0) as i64).collect::<BTreeSet<_>>().into_iter().collect();
        let row_of = |i: usize| lanes.iter().position(|&l| l == g.nodes[i].num("lane").unwrap_or(0.0) as i64).unwrap_or(0);
        let rows: Vec<Vec<usize>> = (0..lanes.len()).map(|r| (0..n).filter(|&i| cols[i] == 1 && row_of(i) == r).collect()).collect();
        // a training line runs straight when only its two rows lie between its ends
        let straight = |a: usize, b: usize| row_of(a).abs_diff(row_of(b)) == 1;

        // a set that trains a model beyond its neighbour goes round, right of the column
        let round = ends.iter().any(|&(a, b)| cols[a] == 1 && cols[b] == 1 && !straight(a, b));
        // names of one column are broken alike
        let long: Vec<bool> = (0..4).map(|c| (0..n).any(|i| cols[i] == c && !is_model(i) && word(&g.nodes[i].label) > SHORT_NAME * t)).collect();
        // a model of a compared path stands on a band with its prediction: the band's height
        let banded = |i: usize| is_model(i) && g.nodes[i].str("line").is_some();
        let mut graph = g.clone();
        for i in 0..n {
            let node = &mut graph.nodes[i];
            // (a model's name is its shape's width and stays on one line)
            // (a training set alone in its row has free room beside it, unless a line goes round there)
            let beside = cols[i] == 1 && !round && rows[row_of(i)].len() == 1;
            if broken.names && !is_model(i) && long[cols[i]] && !beside {
                node.label = halved(&node.label, &word);
            }
            if broken.predictions && cols[i] == 2 && node.label.matches("\\\\").count() > 1 {
                node.label = halved(&node.label.replace("\\\\", " "), &word);
            }
            self.dress(node, is_model(i), cols[i]);
            if cols[i] == 3 {
                // measured in plain type, printed bold
                let w = (word(&node.label) * 1.08 + 1.3 * t).max(40.0 * k);
                node.params.insert("w".into(), json!(w / k));
            }
            if g.nodes[i].module == "image" {
                node.params.insert("size".into(), json!((28.0 * grow).min(PICTURE_MAX * self.theme.small_size())));
                // words stand where no line leaves the picture: beside a set alone in its row;
                // sets sharing a row are side by side, so there on the side away from the models
                if cols[i] == 1 {
                    let row = &rows[row_of(i)];
                    let alone = row.iter().filter(|&&j| !is_model(j)).count() == 1;
                    let trained: Vec<usize> = ends.iter().filter(|e| e.0 == i).map(|e| row_of(e.1)).collect();
                    let at = match () {
                        _ if !alone && trained.iter().all(|&r| r > row_of(i)) => "above",
                        _ if !alone && trained.iter().all(|&r| r < row_of(i)) => "below",
                        _ => "right",
                    };
                    node.params.insert("label_at".into(), json!(at));
                }
            }
        }
        let cx = Ctx { theme: self.theme, vars: self.vars, math: &crate::NoMath, lib: self.lib, k, symmetric: false, image_size: self.size };
        // data sets are measured first: a model is as wide as the lines from above and below need
        let mut bodies: Vec<Option<Body>> = (0..n).map(|i| (!is_model(i)).then(|| modules::make(&graph.nodes[i], &cx))).collect();
        // predictions are one kind of thing: one size
        let same = (0..n).filter(|&i| cols[i] == 2).filter_map(|i| bodies[i].as_ref()).fold((0.0_f64, 0.0_f64), |m, b| (m.0.max(b.art.2), m.1.max(b.art.3)));
        let outer = |i: usize| cols[i] == 1 && !is_model(i) && {
            let row = &rows[row_of(i)];
            row.iter().filter(|&&j| !is_model(j)).count() == 2 && row.iter().find(|&&j| !is_model(j)) == Some(&i)
        };
        let named = (0..n).filter(|&i| cols[i] == 2).map(|i| word(&graph.nodes[i].label)).fold(0.0, f64::max);
        let same = ((named + 1.3 * t).max(40.0 * k).min(same.0), same.1);
        for i in (0..n).filter(|&i| cols[i] == 2) {
            graph.nodes[i].params.insert("w".into(), json!(same.0 / k));
            graph.nodes[i].params.insert("h".into(), json!(same.1 / k));
            bodies[i] = Some(modules::make(&graph.nodes[i], &cx));
        }
        // where each block of column 1 stands, left to right of the column's axis (its art centre)
        let mut off = vec![0.0; n];
        for row in &rows {
            let sets: Vec<usize> = row.iter().copied().filter(|&i| !is_model(i)).collect();
            if sets.is_empty() {
                continue;
            }
            let mut x = 0.0;
            let mut centres = Vec::new();
            for (at, &i) in sets.iter().enumerate() {
                let b = bodies[i].as_ref()?;
                let centre = x + b.art.0 + b.art.2 / 2.0;
                centres.push((i, centre));
                // the line's verb stands beside its line, clear of the next set
                let verb = g.edges.iter().zip(&ends).filter(|(_, e)| e.0 == i).map(|(e, _)| word(&e.label)).fold(0.0, f64::max);
                let half = b.art.2 / 2.0;
                // two sets side by side: the first one's verb stands on the outer side of its line
                let inner = if sets.len() == 2 && at == 0 { 0.0 } else { verb };
                x = (x + b.w.max(b.reserve_w) + t).max(centre + inner + t - half);
            }
            let mid = (centres[0].1 + centres[centres.len() - 1].1) / 2.0;
            for (i, c) in centres {
                off[i] = c - mid;
            }
        }
        let mut shape: (f64, f64) = (5.0 * t, 2.8 * t);
        for i in (0..n).filter(|&i| is_model(i)) {
            let node = &graph.nodes[i];
            let span = ends.iter().filter(|e| e.1 == i && cols[e.0] == 1 && straight(e.0, e.1)).map(|e| off[e.0].abs()).fold(0.0, f64::max);
            let tests = ends.iter().filter(|e| e.1 == i && cols[e.0] == 0).count();
            let w = (word(&node.label) * 1.1 + 1.2 * t).max(2.0 * span + 1.6 * t).max((44.0 * k * grow).min(2.0 * MODEL_MAX * t));
            let h = (2.8 * t).max((28.0 * k * grow).min(MODEL_MAX * t)).max(tests as f64 * 1.8 * t);
            shape = (shape.0.max(w), shape.1.max(h));
        }
        // compared models are drawn alike, whatever the length of their names
        for i in (0..n).filter(|&i| is_model(i)) {
            let node = &mut graph.nodes[i];
            node.params.insert("w".into(), json!(shape.0 / k));
            node.params.insert("h".into(), json!(shape.1 / k));
            node.params.insert("narrow".into(), json!(NARROW));
            if node.module == "encoder" {
                node.style = "trapezoid".into();
            }
            bodies[i] = Some(modules::make(node, &cx));
        }
        let bodies: Vec<Body> = bodies.into_iter().collect::<Option<_>>()?;

        // rows of column 1: a gap a dashed line crosses holds its verb and its arrowhead
        let band_h = |i: usize| ends.iter().filter(|e| e.0 == i).map(|e| bodies[e.1].h).fold(bodies[i].h, f64::max) + 2.0 * BAND_RIM.1 * t;
        let row_h: Vec<f64> = rows.iter().map(|r| r.iter().map(|&i| if banded(i) { band_h(i) } else { bodies[i].h }).fold(0.0, f64::max)).collect();
        let mut top = vec![0.0; n];
        let mut y = 0.0;
        for (r, row) in rows.iter().enumerate() {
            for &i in row {
                top[i] = y + (row_h[r] - bodies[i].h) / 2.0;
            }
            let crossed = ends.iter().any(|&(a, b)| cols[a] == 1 && cols[b] == 1 && row_of(a).min(row_of(b)) <= r && r < row_of(a).max(row_of(b)));
            // (beside a band the arrowhead has the band's rim to stand on, so the verb alone needs room)
            let on_band = row.iter().any(|&i| banded(i)) || rows.get(r + 1).is_some_and(|next| next.iter().any(|&i| banded(i)));
            y += row_h[r] + if crossed && on_band { 1.6 * t } else if crossed { 2.6 * t } else { 1.4 * t } + extra.1;
        }
        let port = |top: &[f64], i: usize| top[i] + bodies[i].cy;
        // the other columns stand level with what they are wired to
        for (c, feeds) in [(2usize, false), (0, true), (3, false)] {
            let mut want: Vec<(usize, f64, f64)> = (0..n)
                .filter(|&i| cols[i] == c)
                .map(|i| {
                    let near: Vec<f64> = ends.iter().filter_map(|&(a, b)| if feeds { (a == i).then(|| port(&top, b)) } else { (b == i).then(|| port(&top, a)) }).collect();
                    let y = near.iter().sum::<f64>() / near.len().max(1) as f64;
                    // centred on its port line
                    (i, y - bodies[i].cy + bodies[i].h / 2.0, bodies[i].h)
                })
                .collect();
            spread(&mut want, t);
            for (i, mid, h) in want {
                top[i] = mid - h / 2.0;
            }
        }

        let titles = phase_titles(g);
        let pad_x = PHASE_PAD_X * t;
        let pad_y = PHASE_PAD_Y * t;
        let head_h = PHASE_HEAD * t;
        // columns, left to right
        let verb = |from: usize, to: usize| g.edges.iter().zip(&ends).filter(|(_, e)| cols[e.0] == from && cols[e.1] == to).map(|(e, _)| word(&e.label)).fold(0.0, f64::max);
        let width = |c: usize| (0..n).filter(|&i| cols[i] == c).map(|i| bodies[i].reserve_w.max(bodies[i].w)).fold(0.0, f64::max);
        let said_left = ends.iter().zip(&g.edges).filter(|(e, _)| outer(e.0)).map(|(e, x)| word(&x.label) + t - off[e.0]).fold(0.0, f64::max);
        let left = (0..n).filter(|&i| cols[i] == 1).map(|i| bodies[i].art.0 + bodies[i].art.2 / 2.0 - off[i]).fold(said_left, f64::max);
        let right = (0..n).filter(|&i| cols[i] == 1).map(|i| off[i] + bodies[i].w - bodies[i].art.0 - bodies[i].art.2 / 2.0).fold(0.0, f64::max);
        let model_half = (0..n).filter(|&i| is_model(i)).map(|i| bodies[i].w / 2.0).fold(0.0, f64::max);
        let sources: Vec<usize> = (0..n).filter(|&i| cols[i] == 0).collect();
        let results: Vec<usize> = (0..n).filter(|&i| cols[i] == 3).collect();
        let step = t;
        // room for an arrowhead with some line before it
        let arrow = 0.8 * t;
        let w0 = width(0).max(word(&titles[0]) * 1.08 + 0.5 * t);
        let w3 = width(3).max(word(&titles[2]) * 1.08 + 0.5 * t);
        // one trunk per test set, after the stub its verb is written on
        let stub = (verb(0, 1) + 0.8 * t).max(2.0 * pad_x + 0.8 * t);
        let trunk = |k: usize| w0 + stub + k as f64 * step;
        let axis = trunk(sources.len().saturating_sub(1)) + arrow + extra.0 + left.max(model_half + BAND_RIM.0 * t) + pad_x;
        let channel = axis + right + step;
        // a prediction's verb stands between the model and the channel where it fits, else past it
        let inside = !round || channel - (axis + model_half) >= verb(1, 2) + 0.7 * t;
        let clear = if inside { model_half } else { channel - axis };
        let col2 = (if round { axis + right + step + t } else { 0.0 }).max(axis + clear + verb(1, 2) + 0.7 * t + arrow).max(if round { channel + verb(1, 1) + t } else { 0.0 }) + extra.0;
        let w2 = width(2);
        // (predictions stand level with the models, so only the lines past them clear the sets' names)
        let merge = |k: usize| (col2 + w2 + BAND_RIM.0 * t + pad_x).max(axis + right + pad_x) + step * (k as f64 + 1.0);
        let col3 = merge(results.len().saturating_sub(1)) + (verb(2, 3) + t / 2.0 + arrow).max(pad_x + 0.8 * t) + extra.0;

        let mut at = vec![(0.0, 0.0); n];
        for i in 0..n {
            let b = &bodies[i];
            let x = match cols[i] {
                0 => (w0 - b.w) / 2.0,
                1 => axis + off[i] - b.art.0 - b.art.2 / 2.0,
                2 => col2 + (w2 - b.w) / 2.0,
                _ => col3 + (w3 - b.w) / 2.0,
            };
            at[i] = (x, top[i]);
        }
        let art = |i: usize| {
            let a = bodies[i].art;
            (at[i].0 + a.0, at[i].1 + a.1, a.2, a.3)
        };
        let py = |i: usize| at[i].1 + bodies[i].cy;

        let mut routes = Vec::new();
        let mut said = BTreeMap::new();
        let mut written: BTreeSet<(usize, String)> = BTreeSet::new();
        for (ei, &(a, b)) in ends.iter().enumerate() {
            let label = &g.edges[ei].label;
            let (ax, ay, aw, ah) = art(a);
            let (bx, by, bw, bh) = art(b);
            // where a vertical line meets a model's slanting side
            let edge_y = |x: f64, from_top: bool| {
                let slant = if graph.nodes[b].module == "encoder" { (1.0 - NARROW) / 2.0 * bh * ((x - bx) / bw).clamp(0.0, 1.0) } else { 0.0 };
                if from_top { by + slant } else { by + bh - slant }
            };
            let (points, sides, words) = match (cols[a], cols[b]) {
                (1, 1) => {
                    let above = row_of(a) < row_of(b);
                    let x = ax + aw / 2.0;
                    if straight(a, b) {
                        // the verb stands level between the picture and what it leads to
                        let edge = if banded(b) { (band_h(b) - bh) / 2.0 } else { 0.0 };
                        let level = if above { (ay + ah + by - edge) / 2.0 } else { (ay + by + bh + edge) / 2.0 };
                        let (y0, y1) = if above { (ay + ah, edge_y(x, true)) } else { (ay, edge_y(x, false)) };
                        (vec![(x, y0), (x, y1)], if above { (Side::Bottom, Side::Top) } else { (Side::Top, Side::Bottom) }, Some([x + (t / 2.0 + word(label) / 2.0) * if outer(a) { -1.0 } else { 1.0 }, level]))
                    } else {
                        let mx = bx + bw / 2.0;
                        let turn = if above { by - 1.2 * t } else { by + bh + 1.2 * t };
                        let y = py(a);
                        let start = at[a].0 + bodies[a].w;
                        (vec![(start, y), (channel, y), (channel, turn), (mx, turn), (mx, edge_y(mx, above))], (Side::Right, if above { Side::Top } else { Side::Bottom }), // by the turn, between the two model rows: level with a model it meets that model's verb
                        Some([channel + t / 2.0 + word(label) / 2.0, turn + if above { -0.8 * t } else { 0.8 * t }]))
                    }
                }
                (0, 1) => {
                    let k = sources.iter().position(|&s| s == a).unwrap_or(0);
                    let into: Vec<usize> = sources.iter().copied().filter(|&s| ends.contains(&(s, b))).collect();
                    let j = into.iter().position(|&s| s == a).unwrap_or(0);
                    let y1 = by + bh * (j as f64 + 1.0) / (into.len() as f64 + 1.0);
                    let y0 = py(a);
                    let points = if (y0 - y1).abs() < 0.5 { vec![(ax + aw, y1), (bx, y1)] } else { vec![(ax + aw, y0), (trunk(k), y0), (trunk(k), y1), (bx, y1)] };
                    let once = written.insert((a, label.clone()));
                    // a line that never turns has its verb over its middle
                    let straight_on = points.len() == 2 && ends.iter().filter(|e| e.0 == a).count() == 1;
                    // left of the first trunk, where no other test's line runs
                    (points, (Side::Right, Side::Left), once.then(|| [if straight_on { (ax + aw + bx) / 2.0 } else { trunk(0) - word(label) / 2.0 - 0.4 * t }, y0 - 0.8 * t]))
                }
                (1, 2) => {
                    let y = py(a);
                    (vec![(ax + aw, y), (bx, y)], (Side::Right, Side::Left), Some([if !round { (ax + aw + bx) / 2.0 } else if inside { (ax + aw + channel) / 2.0 } else { (channel + bx) / 2.0 }, y - 0.8 * t]))
                }
                (2, 3) => {
                    let k = results.iter().position(|&r| r == b).unwrap_or(0);
                    let (y0, y1) = (py(a), py(b));
                    let points = if (y0 - y1).abs() < 0.5 { vec![(ax + aw, y1), (bx, y1)] } else { vec![(ax + aw, y0), (merge(k), y0), (merge(k), y1), (bx, y1)] };
                    let once = written.insert((b, label.clone()));
                    (points, (Side::Right, Side::Left), once.then(|| [(merge(results.len() - 1) + bx) / 2.0, y1 - 0.8 * t]))
                }
                // not a shape this figure has
                _ => return None,
            };
            if let Some(c) = words.filter(|_| !label.is_empty()) {
                said.insert(ei, c);
            }
            routes.push(Route { edge: ei, points, from_side: sides.0, to_side: sides.1, from_site: crate::route::site_of(sides.0, 2), to_site: crate::route::site_of(sides.1, 2), forced: false, warnings: Vec::new(), curve: false, branch: false });
        }

        let mut low = f64::MAX;
        let mut high = f64::MIN;
        let mut wide = col3 + w3;
        for i in 0..n {
            let extra_band_y = if banded(i) { BAND_RIM.1 * t } else { 0.0 };
            low = low.min(at[i].1 - extra_band_y);
            high = high.max(at[i].1 + bodies[i].h + extra_band_y);
            wide = wide.max(at[i].0 + (bodies[i].w + bodies[i].reserve_w.max(bodies[i].w)) / 2.0);
        }
        for (ei, c) in &said {
            low = low.min(c[1] - 0.7 * t);
            high = high.max(c[1] + 0.7 * t);
            wide = wide.max(c[0] + word(&g.edges[*ei].label) / 2.0);
        }
        // Compute horizontal bounds of the three phase frames (`a.` col 0, `b.` col 1+2, `c.` col 3) before outer margin shift.
        let band_dx = BAND_RIM.0 * t;
        let a_x0 = -pad_x;
        let a_x1 = (w0 + pad_x).max(a_x0 + word(&titles[0]) * 1.08 + 2.0 * pad_x);
        let b_left_nodes = (0..n)
            .filter(|&i| cols[i] == 1)
            .map(|i| at[i].0 - if banded(i) { band_dx } else { 0.0 })
            .fold(f64::MAX, f64::min);
        let b_left_verbs = said
            .iter()
            .filter(|&(&ei, _)| cols[ends[ei].0] == 1 && cols[ends[ei].1] == 1)
            .map(|(&ei, c)| c[0] - word(&g.edges[ei].label) / 2.0)
            .fold(f64::MAX, f64::min);
        let b_x0 = b_left_nodes.min(b_left_verbs) - pad_x;
        let b_right_nodes = (0..n)
            .filter(|&i| cols[i] == 1 || cols[i] == 2)
            .map(|i| at[i].0 + (bodies[i].w + bodies[i].reserve_w.max(bodies[i].w)) / 2.0 + if cols[i] == 2 { band_dx } else { 0.0 })
            .fold(col2 + w2, f64::max);
        let b_right_verbs = said
            .iter()
            .filter(|&(&ei, _)| (cols[ends[ei].0] == 1 && cols[ends[ei].1] == 1) || (cols[ends[ei].0] == 1 && cols[ends[ei].1] == 2))
            .map(|(&ei, c)| c[0] + word(&g.edges[ei].label) / 2.0)
            .fold(b_right_nodes, f64::max);
        let b_x1 = b_right_nodes.max(b_right_verbs) + pad_x;
        let b_x1 = b_x1.max(b_x0 + word(&titles[1]) * 1.08 + 2.0 * pad_x);
        let c_x0 = col3 - pad_x;
        let c_x1 = (col3 + w3 + pad_x).max(c_x0 + word(&titles[2]) * 1.08 + 2.0 * pad_x);
        wide = wide.max(c_x1);

        // Shift everything right by `pad_x + t/2` and down by `t/2 + head_h + pad_y - low` so titles never collide with nodes/verbs.
        let dx = pad_x + t / 2.0;
        let dy = t / 2.0 + head_h + pad_y - low;
        at.iter_mut().for_each(|p| *p = (p.0 + dx, p.1 + dy));
        routes.iter_mut().for_each(|r| r.points.iter_mut().for_each(|p| *p = (p.0 + dx, p.1 + dy)));
        said.values_mut().for_each(|c| *c = [c[0] + dx, c[1] + dy]);

        let panel_y = t / 2.0;
        let panel_h = (high - low) + head_h + 2.0 * pad_y;
        let make_phase = |title: String, x0: f64, x1: f64| {
            let rect = crate::layout::Rect::new(x0 + dx, panel_y, (x1 - x0).max(1.0), panel_h);
            let trect = crate::layout::Rect::new(rect.x + pad_x, rect.y + 0.25 * t, (rect.w - 2.0 * pad_x).max(1.0), 1.1 * t);
            (title, rect, trect)
        };
        let phases = [
            make_phase(titles[0].clone(), a_x0, a_x1),
            make_phase(titles[1].clone(), b_x0, b_x1),
            make_phase(titles[2].clone(), c_x0, c_x1),
        ];
        let total_w = wide + dx + t / 2.0;
        let total_h = panel_h + t;
        Some(Try { graph, k, bodies, at, routes, said, phases, w: total_w, h: total_h })
    }

    fn fits(&self, t: f64, grow: f64, extra: (f64, f64), broken: Breaks, room: (f64, f64)) -> Option<Try> {
        self.attempt(t, grow, extra, broken).filter(|x| x.w <= room.0 + 0.01 && x.h <= room.1 + 0.01)
    }
}

/// The largest value of `range` that still fits, by halving.
fn largest(range: (f64, f64), fits: impl Fn(f64) -> bool) -> f64 {
    let (mut lo, mut hi) = range;
    if fits(hi) {
        return hi;
    }
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if fits(mid) { lo = mid } else { hi = mid }
    }
    lo
}

/// `g` placed and wired in `opt.frame`. `None`: not a four-column workflow (the ordinary layout
/// draws it).
pub(crate) fn place(g: &Graph, theme: &Theme, vars: &Vars, lib: &Library, opt: &LayoutOptions, size: &dyn Fn(&str) -> Option<(u32, u32)>) -> Option<Placement> {
    let mut theme = theme.clone();
    // one size of text everywhere
    theme.font.size = theme.small_size();
    theme.font.small_size = theme.font.size;
    theme.colors.muted = readable(&theme.colors.muted, &theme);
    let mut weighed = g.clone();
    for e in &mut weighed.edges {
        e.width = theme.small_size() * if e.dash.is_some() { TRAIN_W } else { FLOW_W };
    }
    let g = &weighed;
    let one = One { g, theme: &theme, vars, lib, size };
    let room = (opt.frame.w, opt.frame.h);
    // the largest text, then the largest pictures, with names on one line or broken: the better
    let sized = |broken: Breaks| {
        let t = largest(TEXT_PT, |t| one.fits(t, 1.0, (0.0, 0.0), broken, room).is_some());
        let grow = largest((1.0, GROW), |a| one.fits(t, a, (0.0, 0.0), broken, room).is_some());
        (t, grow, broken)
    };
    let ways = [(false, false), (false, true), (true, false), (true, true)].map(|(names, predictions)| sized(Breaks { names, predictions }));
    let better = |a: (f64, f64, Breaks), b: (f64, f64, Breaks)| if b.0 > a.0 + 0.05 || (b.0 >= a.0 - 0.05 && b.1 > a.1 + 0.2) { b } else { a };
    let (t, grow, broken) = ways.into_iter().reduce(better)?;
    // what is left goes between the columns, then between the rows
    let ex = largest((0.0, 2.0 * t), |x| one.fits(t, grow, (x, 0.0), broken, room).is_some());
    let ey = largest((0.0, 3.0 * t), |y| one.fits(t, grow, (ex, y), broken, room).is_some());
    // too much even at the least size: still drawn, the caller reads the size and says so
    let best = one.attempt(t, grow, (ex, ey), broken)?;

    let mut layout = crate::layout::layout_with(g, &theme, vars, lib, &LayoutOptions::default(), size);
    let (ox, oy) = (opt.frame.x + (room.0 - best.w).max(0.0) / 2.0, opt.frame.y + (room.1 - best.h).max(0.0) / 2.0);
    for (i, pl) in layout.nodes.iter_mut().enumerate() {
        let b = &best.bodies[i];
        let (x, y) = (ox + best.at[i].0, oy + best.at[i].1);
        let rect = crate::layout::Rect::new(x, y, b.w, b.h);
        let reserve = crate::layout::Rect::new(rect.cx() - b.reserve_w / 2.0, y, b.reserve_w, b.h);
        *pl = Placed { rect, reserve, port_y: y + b.cy, art: crate::layout::Rect::new(x + b.art.0, y + b.art.1, b.art.2, b.art.3), words: b.words, single: b.single, ellipse: b.ellipse, ends: BTreeMap::new(), origin: (ox, oy), ..pl.clone() };
    }
    let bounds = crate::layout::Rect::new(opt.frame.x, opt.frame.y, room.0.max(best.w), room.1.max(best.h));
    for p in &mut layout.panels {
        p.rect = bounds;
        p.title_rect = None;
        // blocks are measured tight: no equal room above and below
        p.down = true;
    }
    layout.legend.clear();
    layout.swatches.clear();
    layout.regions.clear();
    // Three equal-height visual phase frames (`a.`, `b.`, `c.`) rendered as base outer regions
    // so `contracts::inspect` panel containment stays 100% intact and every arrow stays exposed.
    let phase_ids = ["phase-a", "phase-b", "phase-c"];
    for (idx, (title, rect, trect)) in best.phases.into_iter().enumerate() {
        let shift = |r: crate::layout::Rect| crate::layout::Rect::new(ox + r.x, oy + r.y, r.w, r.h);
        layout.regions.push(crate::layout::RegionBox {
            id: phase_ids[idx].to_string(),
            title,
            rect: shift(rect),
            title_rect: Some(shift(trect)),
            depth: 0,
            line: "solid".into(),
            tint: String::new(),
            round: true,
            title_at: "top-left".into(),
        });
    }
    // a compared path's model and prediction stand on one pale band; a line only passing by runs
    // beneath it, so a shared training set's line is not read as part of the path
    for e in &g.edges {
        let (Some(i), Some(j)) = (g.node_index(&e.from), g.node_index(&e.to)) else { continue };
        let colour = best.graph.nodes[i].str("line").and_then(|l| theme.tint(l)).map(|(_, l)| l);
        let (Some(colour), 1, 2) = (colour, col(g, i), col(g, j)) else { continue };
        let (a, b) = (layout.nodes[i].rect, layout.nodes[j].rect);
        let (dx, dy) = (BAND_RIM.0 * t, BAND_RIM.1 * t);
        let (x, y) = (a.x - dx, a.y.min(b.y) - dy);
        let rect = crate::layout::Rect::new(x, y, b.right() + dx - x, a.bottom().max(b.bottom()) + dy - y);
        layout.regions.push(crate::layout::RegionBox { id: format!("path-{}", best.graph.nodes[i].id), title: String::new(), rect, title_rect: None, depth: 0, line: "none".into(), tint: over(&colour, &theme.colors.paper, BAND_FILL / BAND_COVER), round: true, title_at: String::new() });
    }
    layout.bounds = bounds;
    layout.scale = best.k;
    layout.said = Some(best.said.iter().map(|(e, c)| (*e, [ox + c[0], oy + c[1]])).collect());
    let mut routes = best.routes;
    routes.iter_mut().for_each(|r| r.points.iter_mut().for_each(|p| *p = (p.0 + ox, p.1 + oy)));
    Some(Placement { graph: best.graph, theme, layout, routes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_in_a_pale_colour_are_darkened_until_they_read() {
        let theme = Theme::classic_bw();
        for pale in ["8FB2E8", "F0B27A", "A9D8C0"] {
            let dark = readable(pale, &theme);
            assert!(contrast(&dark, &theme.colors.paper) >= 4.5, "{pale} -> {dark}");
            assert!(contrast(&dark, &over(pale, &theme.colors.paper, BAND_FILL)) >= 4.5, "{pale} on its band");
        }
        assert_eq!(readable("1A1A1A", &theme), "1A1A1A");
    }

    #[test]
    fn phase_panels_frame_columns_without_overlap_and_preserve_legible_size() {
        let dsl = "\
fig workflow
e0: image \"Test radiographs\" caption=\"n = 2,961\" look=photo col=0 lane=2
e1: image \"External CXR\" caption=\"n = 17,999\" look=photo col=0 lane=3
t0: image \"Public radiographs\" caption=\"n = 561,642\" look=photo col=1 lane=0
t1: image \"Trauma radiographs\" caption=\"n = 67,603\" look=photo col=1 lane=2
t2: image \"ImageNet\" look=photo col=1 lane=4
m0: encoder \"ConvNeXt-Tiny\" col=1 lane=1 fill=E3EEFA line=4A86D8
p0: box \"Thoracic\\\\trauma\" col=2 lane=1 fill=E3EEFA line=4A86D8
m1: encoder \"ConvNeXt-Tiny\" col=1 lane=3 fill=FDECD8 line=D9822B
p1: box \"Thoracic\\\\trauma\" col=2 lane=3 fill=FDECD8 line=D9822B
r0: box \"Trauma\\\\AUROC\" caption=\"on Test radiographs\\\\vs Chart review\" col=3 lane=2
r1: box \"External\\\\AUROC\" caption=\"on External CXR\\\\vs Radiologist\" col=3 lane=3
t0 -> m0 : data \"pretraining\" dash=dash color=4A86D8
t1 -> m0 : data \"fine-tuning\" dash=dash
t1 -> m1 : data \"fine-tuning\" dash=dash
t2 -> m1 : data \"pretraining\" dash=dash color=D9822B
e0 -> m0 : data \"inference\"
e0 -> m1 : data \"inference\"
e1 -> m0 : data \"inference\"
e1 -> m1 : data \"inference\"
m0 -> p0 : data \"predicting\" color=4A86D8
m1 -> p1 : data \"predicting\" color=D9822B
p0 -> r0 : data \"comparing\"
p1 -> r0 : data \"comparing\"
p0 -> r1 : data \"comparing\"
p1 -> r1 : data \"comparing\"
";
        let g = crate::dsl::parse_with(dsl, &[]).unwrap();
        let theme = Theme::classic_bw();
        let vars = Vars::default();
        let lib = Library::default();
        // JIIM full-width 16:9 canvas (~468 pt wide)
        let opt = LayoutOptions {
            columns: true,
            frame: crate::layout::Rect::new(0.0, 0.0, 468.0, 468.0 * 9.0 / 16.0),
            ..Default::default()
        };
        let p = place(&g, &theme, &vars, &lib, &opt, &|_| None).expect("columns_v1 placement");
        let phases: Vec<_> = p.layout.regions.iter().filter(|r| r.id.starts_with("phase-")).collect();
        assert_eq!(phases.len(), 3, "three phase frames a/b/c");
        assert_eq!(phases[0].title, "a. Test Cohorts");
        assert_eq!(phases[1].title, "b. Pretraining & Fine-tuning");
        assert_eq!(phases[2].title, "c. Evaluation");
        // Phase frames are strictly ordered left-to-right with zero horizontal overlap!
        assert!(phases[0].rect.right() < phases[1].rect.x, "a overlaps b");
        assert!(phases[1].rect.right() < phases[2].rect.x, "b overlaps c");
        // Every node sits strictly BELOW its phase frame's title_rect!
        let title_bottom = phases[0].title_rect.unwrap().bottom();
        for nd in &p.layout.nodes {
            assert!(nd.rect.y >= title_bottom - 0.1, "node collides with phase title: nd.y={} < title_bottom={}", nd.rect.y, title_bottom);
        }
        // Printed font size stays >= 7.0 pt floor on full-width JIIM page!
        let printed_pt = p.theme.font.size * p.layout.scale;
        assert!(printed_pt >= 7.0, "printed text dropped below 7 pt: {printed_pt:.2}");
    }

}
