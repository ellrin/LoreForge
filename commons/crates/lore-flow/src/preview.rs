//! A plain SVG drawing of canvas objects, to look at a figure without the
//! app or PowerPoint. It draws from the same objects that are exported
//! (preset and custom shapes, gradients, text runs, pictures, connectors with
//! their flips, rotation and adjust values, groups), so a wrong connector
//! shows here too. Math is drawn with the Unicode approximation of
//! [`crate::text`].

use base64::Engine;
use lore_canvas::{Frame, Kind, Object, Paint, SpObj, Stroke, TextBody};

use crate::build::connector_path;
use crate::modules::EMU_PT;
use crate::text::latex_pieces;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn n(v: f64) -> String {
    let s = format!("{:.2}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

struct State<'a> {
    defs: String,
    count: usize,
    pictures: &'a dyn Fn(&str) -> Option<Vec<u8>>,
}

fn fill_attr(p: &Paint, st: &mut State) -> String {
    match p {
        Paint::Solid { color, alpha } if *alpha < 0.999 => format!("fill=\"#{color}\" fill-opacity=\"{}\"", n(*alpha)),
        Paint::Solid { color, .. } => format!("fill=\"#{color}\""),
        Paint::Gradient { stops, angle, .. } => {
            st.count += 1;
            let id = format!("g{}", st.count);
            let (s, c) = angle.to_radians().sin_cos();
            st.defs.push_str(&format!("<linearGradient id=\"{id}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">", n(0.5 - c / 2.0), n(0.5 - s / 2.0), n(0.5 + c / 2.0), n(0.5 + s / 2.0)));
            for g in stops {
                st.defs.push_str(&format!("<stop offset=\"{}\" stop-color=\"#{}\" stop-opacity=\"{}\"/>", n(g.pos), g.color, n(g.alpha)));
            }
            st.defs.push_str("</linearGradient>");
            format!("fill=\"url(#{id})\"")
        }
        _ => "fill=\"none\"".into(),
    }
}

fn dash_attr(dash: &str, w: f64) -> String {
    let pat: &[f64] = match dash {
        "dash" => &[4.0, 3.0],
        "sysDash" => &[3.0, 1.0],
        "sysDot" | "dot" => &[1.0, 1.0],
        "lgDash" => &[8.0, 3.0],
        "dashDot" => &[4.0, 3.0, 1.0, 3.0],
        "lgDashDot" => &[8.0, 3.0, 1.0, 3.0],
        _ => return String::new(),
    };
    format!(" stroke-dasharray=\"{}\"", pat.iter().map(|v| n(v * w)).collect::<Vec<_>>().join(" "))
}

fn stroke_attr(s: &Option<Stroke>) -> String {
    match s {
        Some(s) => format!("stroke=\"#{}\" stroke-width=\"{}\"{}{}", s.color, n(s.width_pt), dash_attr(&s.dash, s.width_pt), if s.alpha < 0.999 { format!(" stroke-opacity=\"{}\"", n(s.alpha)) } else { String::new() }),
        None => "stroke=\"none\"".into(),
    }
}

struct Xf {
    /// group → page: scale then offset (pt)
    sx: f64,
    sy: f64,
    ox: f64,
    oy: f64,
}

impl Xf {
    fn rect(&self, f: &Frame) -> (f64, f64, f64, f64) {
        (self.ox + f.x as f64 / EMU_PT * self.sx, self.oy + f.y as f64 / EMU_PT * self.sy, f.w as f64 / EMU_PT * self.sx, f.h as f64 / EMU_PT * self.sy)
    }
    fn pt(&self, p: (f64, f64)) -> (f64, f64) {
        (self.ox + p.0 / EMU_PT * self.sx, self.oy + p.1 / EMU_PT * self.sy)
    }
}

fn arrow(out: &mut String, tip: (f64, f64), from: (f64, f64), kind: &str, s: &Stroke) {
    if kind == "none" {
        return;
    }
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    let size = 3.0 * s.width_pt.max(1.0);
    let (bx, by) = (tip.0 - ux * size, tip.1 - uy * size);
    let (px, py) = (-uy * size / 2.0, ux * size / 2.0);
    match kind {
        "oval" => out.push_str(&format!("<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"#{}\"/>", n(tip.0), n(tip.1), n(size / 2.0), s.color)),
        "arrow" => out.push_str(&format!("<polyline points=\"{},{} {},{} {},{}\" fill=\"none\" stroke=\"#{}\" stroke-width=\"{}\"/>", n(bx + px), n(by + py), n(tip.0), n(tip.1), n(bx - px), n(by - py), s.color, n(s.width_pt))),
        _ => out.push_str(&format!("<polygon points=\"{},{} {},{} {},{}\" fill=\"#{}\"/>", n(tip.0), n(tip.1), n(bx + px), n(by + py), n(bx - px), n(by - py), s.color)),
    }
}

fn polyline(out: &mut String, pts: &[(f64, f64)], s: &Stroke) {
    if pts.len() < 2 {
        return;
    }
    // stop the line inside the arrowhead so thick lines do not poke through the tip
    let mut p: Vec<(f64, f64)> = pts.to_vec();
    let size = 3.0 * s.width_pt.max(1.0);
    let shorten = |a: (f64, f64), b: (f64, f64)| {
        let (dx, dy) = (a.0 - b.0, a.1 - b.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len > size { (a.0 - dx / len * size * 0.6, a.1 - dy / len * size * 0.6) } else { a }
    };
    let last = p.len() - 1;
    if s.tail != "none" && s.tail != "arrow" {
        p[last] = shorten(p[last], p[last - 1]);
    }
    if s.head != "none" && s.head != "arrow" {
        p[0] = shorten(p[0], p[1]);
    }
    // dashes are counted from the arrow end, so the last stretch is always drawn
    p.reverse();
    out.push_str(&format!("<polyline points=\"{}\" fill=\"none\" {} stroke-linejoin=\"round\"/>", p.iter().map(|q| format!("{},{}", n(q.0), n(q.1))).collect::<Vec<_>>().join(" "), stroke_attr(&Some(s.clone()))));
    arrow(out, pts[last], pts[last - 1], &s.tail, s);
    arrow(out, pts[0], pts[1], &s.head, s);
}

fn text_svg(out: &mut String, tb: &TextBody, x: f64, y: f64, w: f64, h: f64, scale: f64) {
    let vert = tb.vert.as_deref();
    // a rotated body is laid out in a box of swapped sides and turned about the centre
    let (bw, bh) = if matches!(vert, Some("vert270") | Some("vert")) { (h, w) } else { (w, h) };
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let (bx, by) = (cx - bw / 2.0, cy - bh / 2.0);
    // PPTX import resolves a missing paragraph mark to the default font size
    // (often 18 pt). It sets the height of a blank line, not of a printed label.
    let lines: Vec<_> = tb.paras.iter().map(|p| {
        let printed = p.runs.iter().filter(|r| match r.kind.as_str() {
            "br" => false,
            "math" => !r.latex.as_deref().unwrap_or(&r.text).trim().is_empty(),
            _ => !r.text.trim().is_empty(),
        }).map(|r| r.look.size).reduce(f64::max);
        let size = printed.or_else(|| p.end.as_ref().map(|e| e.size))
            .unwrap_or_else(|| p.runs.iter().map(|r| r.look.size).fold(0.0, f64::max));
        (size * scale, printed.is_some())
    }).collect();
    let total: f64 = lines.iter().map(|(size, _)| size * 1.2).sum();
    let ins: Vec<f64> = tb.insets.iter().map(|v| *v as f64 / EMU_PT * scale).collect();
    let mut ty = match tb.anchor.as_str() {
        "ctr" => by + (bh - total) / 2.0,
        "b" => by + bh - total - ins[3],
        _ => by + ins[1],
    };
    let rot = match vert {
        Some("vert270") => format!(" transform=\"rotate(-90 {} {})\"", n(cx), n(cy)),
        Some("vert") => format!(" transform=\"rotate(90 {} {})\"", n(cx), n(cy)),
        _ => String::new(),
    };
    for (p, (size, visible)) in tb.paras.iter().zip(&lines) {
        let (anchor, tx) = match p.align.as_str() {
            "ctr" => ("middle", bx + bw / 2.0),
            "r" => ("end", bx + bw - ins[2]),
            _ => ("start", bx + ins[0]),
        };
        let base = ty + size * 0.92;
        ty += size * 1.2;
        if !visible {
            continue;
        }
        // a line holding LaTeX maths says so (its source, size, font, colour), so a page can set it
        // again with TeX glyphs (KaTeX) in place of the Unicode approximation drawn here
        let tex = p.runs.iter().any(|r| r.kind == "math" && r.latex.is_some()).then(|| {
            let src: String = p.runs.iter().map(|r| match (r.kind.as_str(), &r.latex) {
                ("math", Some(l)) => format!("${l}$"),
                ("br", _) => " ".to_string(),
                _ => r.text.replace('$', "\\$"),
            }).collect();
            let first = p.runs.iter().find(|r| r.kind != "br");
            // the words' font, even when the line starts with maths ("@auc, @diff = test AUC − VA AUC" was all
            // set in KaTeX_Main); a line of maths only is KaTeX_Main
            let fam = p.runs.iter().find(|r| r.kind != "br" && r.kind != "math").map(|r| r.look.font.clone()).unwrap_or_else(|| "KaTeX_Main".to_string());
            let bold = p.runs.iter().any(|r| r.kind != "math" && r.look.bold);
            format!(" data-tex=\"{}\" data-size=\"{}\" data-font=\"{}\" data-color=\"#{}\"{}", esc(&src), n(*size), esc(&fam), first.map(|r| r.look.color.as_str()).unwrap_or("000000"), if bold { " data-bold=\"1\"" } else { "" })
        }).unwrap_or_default();
        out.push_str(&format!("<text x=\"{}\" y=\"{}\" text-anchor=\"{anchor}\"{rot}{tex}>", n(tx), n(base)));
        for r in &p.runs {
            let fs = r.look.size * scale;
            let mut span = |text: &str, italic: bool, bold: bool, script: i8, font: &str| {
                let (shift, k) = match script {
                    1 => (-0.38, 0.68),
                    -1 => (0.2, 0.68),
                    _ => (0.0, 1.0),
                };
                out.push_str(&format!(
                    "<tspan font-family=\"{}\" font-size=\"{}\"{}{} fill=\"#{}\"{}>{}</tspan>",
                    esc(font),
                    n(fs * k),
                    if italic { " font-style=\"italic\"" } else { "" },
                    if bold { " font-weight=\"bold\"" } else { "" },
                    r.look.color,
                    if shift != 0.0 { format!(" dy=\"{}\"", n(fs * shift)) } else { String::new() },
                    esc(text)
                ));
                if shift != 0.0 {
                    // come back to the baseline
                    out.push_str(&format!("<tspan dy=\"{}\" font-size=\"0.1\">\u{200B}</tspan>", n(-fs * shift)));
                }
            };
            let ea = if r.look.ea_font.is_empty() { String::new() } else { format!("'{}', ", r.look.ea_font) };
            let sans = format!("'{}', {ea}Carlito, 'Helvetica Neue', Arial, 'PingFang TC', sans-serif", r.look.font);
            match r.kind.as_str() {
                "math" => {
                    let math = format!("'{}', 'STIX Two Math', 'STIX Two Text', 'Times New Roman', serif", r.look.font);
                    for pc in latex_pieces(r.latex.as_deref().unwrap_or(&r.text)) {
                        span(&pc.text, pc.italic, pc.bold || r.look.bold, pc.script, &math);
                    }
                }
                "br" => {}
                _ => {
                    let script = if r.look.baseline > 0.0 {
                        1
                    } else if r.look.baseline < 0.0 {
                        -1
                    } else {
                        0
                    };
                    let font = if r.look.italic || script != 0 { "'STIX Two Text', 'Times New Roman', serif".to_string() } else { sans.clone() };
                    span(&r.text, r.look.italic, r.look.bold, script, &font);
                }
            }
        }
        out.push_str("</text>");
    }
}

fn path_tokens(path: &str) -> Vec<String> {
    let mut toks = Vec::new();
    for t in path.replace(',', " ").split_whitespace() {
        let mut cur = String::new();
        for ch in t.chars() {
            if ch.is_ascii_alphabetic() {
                if !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur));
                }
                toks.push(ch.to_string());
            } else {
                cur.push(ch);
            }
        }
        if !cur.is_empty() {
            toks.push(cur);
        }
    }
    toks
}

/// A custom path (0..1 box, M/L/Q/C/Z) as SVG path data through `map`.
fn svg_path(path: &str, map: impl Fn(f64, f64) -> (f64, f64)) -> String {
    let toks = path_tokens(path);
    let mut d = String::new();
    let mut i = 0;
    while i < toks.len() {
        let c = toks[i].clone();
        i += 1;
        let k = match c.as_str() {
            "M" | "L" => 1,
            "Q" => 2,
            "C" => 3,
            "Z" | "z" => {
                d.push_str("Z ");
                continue;
            }
            _ => continue,
        };
        d.push_str(&c);
        for _ in 0..k {
            let u = toks.get(i).and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
            let v = toks.get(i + 1).and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
            i += 2;
            let (px, py) = map(u, v);
            d.push_str(&format!("{} {} ", n(px), n(py)));
        }
    }
    d.trim().to_string()
}

/// (start, first control) and (last control, end) of an open path, 0..1 box.
fn curve_ends(path: &str) -> (Option<((f64, f64), (f64, f64))>, Option<((f64, f64), (f64, f64))>) {
    let toks = path_tokens(path);
    let mut pts: Vec<(f64, f64)> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if toks[i].chars().all(|c| c.is_ascii_alphabetic()) {
            i += 1;
            continue;
        }
        let u = toks[i].parse::<f64>().unwrap_or(0.0);
        let v = toks.get(i + 1).and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
        pts.push((u, v));
        i += 2;
    }
    if pts.len() < 2 {
        return (None, None);
    }
    let l = pts.len();
    (Some((pts[0], pts[1])), Some((pts[l - 2], pts[l - 1])))
}

/// Path of a preset shape in its frame; `open` = stroke only.
fn preset_path(prst: &str, sp: &SpObj, x: f64, y: f64, w: f64, h: f64) -> (String, bool) {
    let adj = |k: &str, d: f64| sp.geom.adj.get(k).copied().unwrap_or(d) / 100_000.0;
    let pts = |v: &[(f64, f64)]| format!("M{} Z", v.iter().map(|p| format!("{} {}", n(x + p.0 * w), n(y + p.1 * h))).collect::<Vec<_>>().join(" L"));
    let p = |u: f64, v: f64| format!("{} {}", n(x + u), n(y + v));
    match prst {
        "trapezoid" => {
            let a = adj("adj", 25_000.0) * w.min(h) / w;
            (pts(&[(a, 0.0), (1.0 - a, 0.0), (1.0, 1.0), (0.0, 1.0)]), false)
        }
        "parallelogram" => {
            let a = adj("adj", 25_000.0) * w.min(h) / w;
            (pts(&[(a, 0.0), (1.0, 0.0), (1.0 - a, 1.0), (0.0, 1.0)]), false)
        }
        "diamond" => (pts(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]), false),
        "hexagon" => {
            let a = adj("adj", 25_000.0) * w.min(h) / w;
            (pts(&[(a, 0.0), (1.0 - a, 0.0), (1.0, 0.5), (1.0 - a, 1.0), (a, 1.0), (0.0, 0.5)]), false)
        }
        "triangle" => (pts(&[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]), false),
        "can" => {
            let ry = w.min(h) * adj("adj", 25_000.0) / 2.0;
            (format!("M{} A{} {} 0 0 1 {} V{} A{} {} 0 0 1 {} Z M{} A{} {} 0 0 0 {}", p(0.0, ry), n(w / 2.0), n(ry), p(w, ry), n(y + h - ry), n(w / 2.0), n(ry), p(0.0, h - ry), p(0.0, ry), n(w / 2.0), n(ry), p(w, ry)), false)
        }
        "rightBrace" => (format!("M{} Q{} {} V{} Q{} {} Q{} {} V{} Q{} {}", p(0.0, 0.0), p(w / 2.0, 0.0), p(w / 2.0, h / 4.0), n(y + h / 2.0 - w / 2.0), p(w / 2.0, h / 2.0), p(w, h / 2.0), p(w / 2.0, h / 2.0), p(w / 2.0, h / 2.0 + w / 2.0), n(y + 3.0 * h / 4.0), p(w / 2.0, h), p(0.0, h)), true),
        "leftBrace" => (format!("M{} Q{} {} V{} Q{} {} Q{} {} V{} Q{} {}", p(w, 0.0), p(w / 2.0, 0.0), p(w / 2.0, h / 4.0), n(y + h / 2.0 - w / 2.0), p(w / 2.0, h / 2.0), p(0.0, h / 2.0), p(w / 2.0, h / 2.0), p(w / 2.0, h / 2.0 + w / 2.0), n(y + 3.0 * h / 4.0), p(w / 2.0, h), p(w, h)), true),
        "leftBracket" => {
            let r = w.min(h / 2.0);
            (format!("M{} Q{} {} V{} Q{} {}", p(w, 0.0), p(0.0, 0.0), p(0.0, r), n(y + h - r), p(0.0, h), p(w, h)), true)
        }
        "rightBracket" => {
            let r = w.min(h / 2.0);
            (format!("M{} Q{} {} V{} Q{} {}", p(0.0, 0.0), p(w, 0.0), p(w, r), n(y + h - r), p(w, h), p(0.0, h)), true)
        }
        _ => (pts(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]), false),
    }
}

/// Top-level node id for a `flow:{fig}/{node}` object (excluding panels, regions, edges, legends, and child parts).
fn flow_node_id(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("flow:")?;
    let (_, after) = rest.split_once('/')?;
    if after.is_empty() || after.contains('/') || after.contains(':') {
        return None;
    }
    Some(after)
}

/// A slot is local to a node. Child shapes (e.g. the sun on a photo
/// placeholder) share its index, so replacing the slot hides them together.
fn photo_attr(name: &str, rect: (f64, f64, f64, f64)) -> Option<String> {
    let (parent, part) = name.rsplit_once("/photo:")?;
    flow_node_id(parent)?;
    let (id, decoration) = part.split_once(':').map_or((part, false), |(a, _)| (a, true));
    let id = id.parse::<u8>().ok().filter(|i| (1..=64).contains(i))?;
    if decoration {
        return Some(format!(r#" data-photo-detail="{id}""#));
    }
    let (x, y, w, h) = rect;
    Some(format!(r#" data-photo-slot="{id}" data-photo-box="{} {} {} {}""#, n(x), n(y), n(w), n(h)))
}

fn draw(out: &mut String, o: &Object, xf: &Xf, st: &mut State) {
    if o.hidden {
        return;
    }
    let (x, y, w, h) = xf.rect(&o.frame);
    let f = &o.frame;
    let mut tf = String::new();
    if f.rot != 0.0 && !matches!(o.kind, Kind::Connector(_)) {
        tf.push_str(&format!(" transform=\"rotate({} {} {})\"", n(f.rot), n(x + w / 2.0), n(y + h / 2.0)));
    }
    let node_id = flow_node_id(&o.name);
    let node_attr = node_id.map(|id| format!(" data-node-id=\"{}\"", esc(id))).or_else(|| photo_attr(&o.name, (x, y, w, h))).unwrap_or_default();
    match &o.kind {
        Kind::Text(sp) | Kind::Shape(sp) => {
            if !node_attr.is_empty() && !tf.is_empty() {
                out.push_str(&format!("<g{node_attr}><g{tf}>"));
            } else {
                out.push_str(&format!("<g{node_attr}{tf}>"));
            }
            if !(sp.fill.is_none() && sp.line.is_none()) {
                let paint = format!("{} {}", fill_attr(&sp.fill, st), stroke_attr(&sp.line));
                match sp.geom.prst.as_str() {
                    "custom" => {
                        let path = sp.geom.path.clone().unwrap_or_default();
                        let closed = path.trim_end().ends_with(['Z', 'z']);
                        let pts = lore_canvas::geom::path_vertices(&path);
                        let abs: Vec<(f64, f64)> = pts.iter().map(|(u, v)| (x + if f.flip_h { 1.0 - u } else { *u } * w, y + if f.flip_v { 1.0 - v } else { *v } * h)).collect();
                        if path.contains(['C', 'Q']) || path.matches('M').count() > 1 {
                            // curves, or several strokes in one shape (an icon): the path itself, mapped into the frame
                            let d = svg_path(&path, |u, v| (x + if f.flip_h { 1.0 - u } else { u } * w, y + if f.flip_v { 1.0 - v } else { v } * h));
                            match (&sp.line, closed) {
                                (Some(s), false) => {
                                    out.push_str(&format!("<path d=\"{d}\" fill=\"none\" {} stroke-linecap=\"round\"/>", stroke_attr(&Some(s.clone()))));
                                    // heads follow the last and first control legs
                                    let ctl = curve_ends(&path);
                                    if let (Some((a0, a1)), Some((b0, b1))) = ctl {
                                        let m = |p: (f64, f64)| (x + if f.flip_h { 1.0 - p.0 } else { p.0 } * w, y + if f.flip_v { 1.0 - p.1 } else { p.1 } * h);
                                        arrow(out, m(b1), m(b0), &s.tail, s);
                                        arrow(out, m(a0), m(a1), &s.head, s);
                                    }
                                }
                                (Some(s), true) if s.cap == "round" => out.push_str(&format!("<path d=\"{d}\" {paint} stroke-linejoin=\"round\" stroke-linecap=\"round\"/>")),
                                _ => out.push_str(&format!("<path d=\"{d}\" {paint} stroke-linejoin=\"round\"/>")),
                            }
                        } else if closed {
                            out.push_str(&format!("<polygon points=\"{}\" {paint} stroke-linejoin=\"round\"/>", abs.iter().map(|p| format!("{},{}", n(p.0), n(p.1))).collect::<Vec<_>>().join(" ")));
                        } else if let Some(s) = &sp.line {
                            polyline(out, &abs, s);
                        }
                    }
                    "ellipse" => out.push_str(&format!("<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {paint}/>", n(x + w / 2.0), n(y + h / 2.0), n(w / 2.0), n(h / 2.0))),
                    "rect" => out.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {paint}/>", n(x), n(y), n(w), n(h))),
                    "roundRect" => {
                        let r = sp.geom.adj.get("adj").copied().unwrap_or(16_667.0) / 100_000.0 * w.min(h);
                        out.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" {paint}/>", n(x), n(y), n(w), n(h), n(r)));
                    }
                    other => {
                        let (d, open) = preset_path(other, sp, x, y, w, h);
                        let paint = if open { format!("fill=\"none\" {}", stroke_attr(&sp.line)) } else { paint };
                        out.push_str(&format!("<path d=\"{d}\" {paint} stroke-linejoin=\"round\"/>"));
                    }
                }
            }
            if let Some(tb) = &sp.text {
                text_svg(out, tb, x, y, w, h, xf.sx.min(xf.sy));
            }
            if !node_attr.is_empty() && !tf.is_empty() {
                out.push_str("</g></g>");
            } else {
                out.push_str("</g>");
            }
        }
        Kind::Connector(c) => {
            if let Some(s) = &c.line {
                let pts: Vec<(f64, f64)> = connector_path(&c.geom, &c.adj, f).into_iter().map(|p| xf.pt(p)).collect();
                polyline(out, &pts, s);
            }
        }
        Kind::Group(g) => {
            let sx = if g.ch.w == 0 { 1.0 } else { f.w as f64 / g.ch.w as f64 };
            let sy = if g.ch.h == 0 { 1.0 } else { f.h as f64 / g.ch.h as f64 };
            let inner = Xf { sx: xf.sx * sx, sy: xf.sy * sy, ox: x - g.ch.x as f64 / EMU_PT * xf.sx * sx, oy: y - g.ch.y as f64 / EMU_PT * xf.sy * sy };
            if !node_attr.is_empty() && !tf.is_empty() {
                out.push_str(&format!("<g{node_attr}><g{tf}>"));
            } else {
                out.push_str(&format!("<g{node_attr}{tf}>"));
            }
            for ch in &g.children {
                draw(out, ch, &inner, st);
            }
            if !node_attr.is_empty() && !tf.is_empty() {
                out.push_str("</g></g>");
            } else {
                out.push_str("</g>");
            }
        }
        Kind::Picture(p) => {
            if !node_attr.is_empty() {
                out.push_str(&format!("<g{node_attr}>"));
            }
            let bytes = p.asset.strip_prefix("file:").and_then(|f| (st.pictures)(f).map(|b| (f.to_string(), b)));
            match bytes {
                Some((name, b)) => {
                    let mime = match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
                        "jpg" | "jpeg" => "image/jpeg",
                        "gif" => "image/gif",
                        "svg" => "image/svg+xml",
                        _ => "image/png",
                    };
                    // the crop: the visible part of the picture fills the frame
                    let (vw, vh) = ((1.0 - p.crop.l - p.crop.r).max(0.01), (1.0 - p.crop.t - p.crop.b).max(0.01));
                    out.push_str(&format!(
                        "<svg x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\" preserveAspectRatio=\"none\"{}><image width=\"1\" height=\"1\" preserveAspectRatio=\"none\" href=\"data:{mime};base64,{}\"/></svg>",
                        n(x),
                        n(y),
                        n(w),
                        n(h),
                        p.crop.l,
                        p.crop.t,
                        vw,
                        vh,
                        if p.alpha < 0.999 { format!(" opacity=\"{}\"", n(p.alpha)) } else { String::new() },
                        base64::engine::general_purpose::STANDARD.encode(b)
                    ));
                    if p.line.is_some() {
                        out.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" {}/>", n(x), n(y), n(w), n(h), stroke_attr(&p.line)));
                    }
                }
                None => out.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#DDDDDD\" stroke=\"#999999\"/>", n(x), n(y), n(w), n(h))),
            }
            if !node_attr.is_empty() {
                out.push_str("</g>");
            }
        }
        _ => {}
    }
}

/// Draw objects on a page of `w` × `h` pt (white paper). `zoom` = CSS px per pt.
pub fn svg(objects: &[Object], w: f64, h: f64, zoom: f64) -> String {
    svg_with(objects, w, h, zoom, &|_: &str| None)
}

/// As [`svg`], with the bytes of the picture files the objects name.
pub fn svg_with(objects: &[Object], w: f64, h: f64, zoom: f64, pictures: &dyn Fn(&str) -> Option<Vec<u8>>) -> String {
    let mut st = State { defs: String::new(), count: 0, pictures };
    let mut body = String::new();
    let xf = Xf { sx: 1.0, sy: 1.0, ox: 0.0, oy: 0.0 };
    for o in objects {
        draw(&mut body, o, &xf, &mut st);
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" width=\"{}\" height=\"{}\"><defs>{}</defs><rect width=\"100%\" height=\"100%\" fill=\"#FFFFFF\"/>{}</svg>\n",
        n(w),
        n(h),
        n(w * zoom),
        n(h * zoom),
        st.defs,
        body
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_canvas::{Geom, Look, Para, Run};

    fn run(text: &str, size: f64) -> Run {
        Run::text(text, "body", Look { size, ..Look::default() })
    }

    #[test]
    fn photo_slots_are_indexed_in_local_drawing_order() {
        use crate::figure::{Catalogue, FlowSpec, render, preview_svg};
        let spec = FlowSpec {
            dsl: "fig test\nx: image \"Input\"\ny: image-stack \"Pair\" style=gallery n=2\nx -> y".into(),
            ..Default::default()
        };
        let (fig, _) = render(&spec, &Catalogue::builtin(), None, &crate::NoMath, spec.frame_rect(), 2).unwrap();
        let svg = preview_svg(&fig, 600.);
        assert_eq!(svg.matches("data-photo-slot=").count(), 3);
        assert_eq!(svg.matches("data-photo-detail=").count(), 6);
        assert_eq!(svg.matches("data-photo-box=").count(), 3);
        assert_eq!(svg.matches(r#"data-photo-slot="1""#).count(), 2);
        assert!(super::photo_attr("flow:test/x/photo:0", (0.,0.,0.,0.)).is_none());
        assert!(super::photo_attr("flow:test/edge:a-b/photo:1", (0.,0.,0.,0.)).is_none());
    }
    #[test]
    fn small_labels_keep_their_baseline_after_pptx_import() {
        for anchor in ["t", "ctr", "b"] {
            let tb = TextBody {
                insets: [0; 4], anchor: anchor.into(),
                paras: vec![Para::new(vec![run("Layer", 10.0)])],
                ..TextBody::default()
            };
            let mut o = crate::modules::shape("layer", "rect", 8.0, 8.0, 60.0, 20.0, Paint::None, None);
            o.id = 2;
            o.kind.sp_mut().unwrap().text = Some(tb);
            let before = svg(std::slice::from_ref(&o), 100.0, 80.0, 1.0);
            let bytes = crate::pptx::single_slide(&[o], 100.0, 80.0).unwrap();
            let deck = crate::pptx::read(&bytes).unwrap();
            let after = svg(&deck.slides[0].objects, 100.0, 80.0, 1.0);
            assert_eq!(before, after, "anchor={anchor}");
        }
    }

    #[test]
    fn empty_line_uses_its_mark_and_printed_line_uses_its_largest_run() {
        let mut blank = Para::new(vec![]);
        blank.end = Some(Look { size: 15.0, ..Look::default() });
        let mut br = run("", 28.0);
        br.kind = "br".into();
        let mut math = run("", 10.0);
        math.kind = "math".into();
        math.latex = Some("x".into());
        let mut line = Para::new(vec![run("Value ", 8.0), math, run(" ", 24.0), br]);
        line.end = Some(Look { size: 18.0, ..Look::default() });
        for runs in [vec![], vec![run("", 10.0)]] {
            blank.runs = runs;
            let tb = TextBody { insets: [0; 4], paras: vec![blank.clone(), line.clone()], ..TextBody::default() };
            let mut out = String::new();
            text_svg(&mut out, &tb, 0.0, 0.0, 100.0, 80.0, 1.0);
            // Blank line 15 × 1.2, then the 10 pt formula's baseline at 10 × 0.92.
            assert_eq!(out.matches("<text ").count(), 1);
            assert!(out.contains(r#"y="27.2""#) && out.contains(r#"data-size="10""#), "{out}");
        }
    }

    #[test]
    fn flow_node_id_matches_only_top_level_nodes() {
        assert_eq!(flow_node_id("flow:demo/enc1"), Some("enc1"));
        assert_eq!(flow_node_id("flow:demo/panel:p1"), None);
        assert_eq!(flow_node_id("flow:demo/region:r1/title"), None);
        assert_eq!(flow_node_id("flow:demo/edge:a-b"), None);
        assert_eq!(flow_node_id("flow:demo/enc1/body"), None);
        assert_eq!(flow_node_id("other"), None);
    }

    #[test]
    fn preview_svg_tags_node_groups_with_data_node_id() {
        let mut node = Object {
            id: 1,
            name: "flow:demo/n1".into(),
            frame: Frame::new(0, 0, 127_000, 63_500),
            hidden: false,
            ph: None,
            slot: None,
            kind: Kind::Shape(SpObj {
                geom: Geom::preset("rect"),
                fill: Paint::solid("FFFFFF"),
                line: Some(Stroke::new("000000", 1.0)),
                text: None,
                equation: false,
            }),
            src: None,
        };
        let panel = Object {
            id: 2,
            name: "flow:demo/panel:p1".into(),
            ..node.clone()
        };
        node.frame.x = 12_700;
        let out = svg(&[panel, node], 100.0, 60.0, 1.0);
        assert!(out.contains("data-node-id=\"n1\""), "{out}");
        assert!(!out.contains("panel:p1"), "{out}");
    }
}
