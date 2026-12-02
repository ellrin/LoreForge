//! SVG sanitising for the fallback hero picture: an element and attribute allowlist.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

const ELEMENTS: &[&str] = &[
    "svg", "g", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "text", "tspan", "defs",
    "linearGradient", "radialGradient", "stop", "title",
];
const DRAWABLE: &[&str] = &["path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "text"];
const ATTRS: &[&str] = &[
    "id", "viewBox", "width", "height", "x", "y", "x1", "y1", "x2", "y2", "cx", "cy", "r", "rx", "ry", "fx", "fy", "d",
    "points", "transform", "fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "stroke-dasharray",
    "opacity", "fill-opacity", "stroke-opacity", "font-size", "font-family", "font-weight", "text-anchor",
    "dominant-baseline", "offset", "stop-color", "stop-opacity", "gradientUnits", "gradientTransform", "dx", "dy",
];

fn bad(msg: &str) -> crate::Error {
    crate::Error::Invalid(format!("SVG：{msg}"))
}

/// A value is safe when it has no script scheme and every `url(` is a local `url(#id)`.
fn value_ok(v: &str) -> bool {
    let low = v.to_ascii_lowercase();
    if low.contains("javascript:") || low.contains("data:") {
        return false;
    }
    let mut rest = low.as_str();
    while let Some(i) = rest.find("url(") {
        let after = rest[i + 4..].trim_start();
        let Some(end) = after.find(')') else { return false };
        let inner = after[..end].trim().trim_matches(|c| c == '\'' || c == '"');
        if !inner.starts_with('#') || inner.len() < 2 {
            return false;
        }
        rest = &after[end..];
    }
    true
}

/// The opening tag text (without `>`) for an allowed element, with only allowed attributes.
fn open_tag(e: &BytesStart, name: &str, root: bool) -> crate::Result<String> {
    let mut s = format!("<{name}");
    if root {
        s.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
    }
    for a in e.attributes() {
        let a = a.map_err(|_| bad("屬性格式錯誤"))?;
        let key = a.key.as_ref().to_string();
        let val = a.value.to_string();
        if !ATTRS.contains(&key.as_str()) || !value_ok(&val) {
            continue;
        }
        s.push_str(&format!(" {key}=\"{}\"", val.replace('"', "&quot;")));
    }
    Ok(s)
}

pub fn sanitize(input: &str) -> crate::Result<String> {
    let mut r = Reader::from_str(input);
    let mut out = String::new();
    let mut skip = 0usize; // depth inside a dropped subtree
    let mut depth = 0usize; // kept-element depth
    let mut started = false;
    let mut drawable = 0usize;
    loop {
        let ev = r.read_event().map_err(|e| bad(&format!("不是合法的 XML（{e}）")))?;
        match ev {
            Event::Eof => break,
            Event::Start(e) => {
                let name = e.name().as_ref().to_string();
                if skip > 0 {
                    skip += 1;
                    continue;
                }
                if !started {
                    if name != "svg" {
                        return Err(bad("根元素必須是 svg"));
                    }
                    started = true;
                }
                if !ELEMENTS.contains(&name.as_str()) {
                    skip = 1;
                    continue;
                }
                if DRAWABLE.contains(&name.as_str()) {
                    drawable += 1;
                }
                out.push_str(&open_tag(&e, &name, depth == 0)?);
                out.push('>');
                depth += 1;
            }
            Event::Empty(e) => {
                let name = e.name().as_ref().to_string();
                if skip > 0 {
                    continue;
                }
                if !started {
                    if name != "svg" {
                        return Err(bad("根元素必須是 svg"));
                    }
                    break; // an empty root draws nothing
                }
                if !ELEMENTS.contains(&name.as_str()) {
                    continue;
                }
                if DRAWABLE.contains(&name.as_str()) {
                    drawable += 1;
                }
                out.push_str(&open_tag(&e, &name, false)?);
                out.push_str("/>");
            }
            Event::End(e) => {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                out.push_str(&format!("</{}>", e.name().as_ref()));
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            // Text is kept raw (already escaped) and only inside kept elements.
            Event::Text(t) if skip == 0 && depth > 0 => out.push_str(&t),
            _ => {}
        }
    }
    if !started {
        return Err(bad("沒有 svg 根元素"));
    }
    if drawable == 0 {
        return Err(bad("沒有可畫的圖形"));
    }
    Ok(out)
}
