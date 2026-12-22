//! Local overrides of saved artwork. One name can occur many times in a
//! drawing (e.g. bars in a histogram); names alone are not selection IDs.
//! Select by resolved template and drawing order. No library writes.
use super::*;
use serde_json::json;

pub(super) fn prefix(t: &ModuleTemplate) -> String {
    let key = |s: &str| s.bytes().map(|v| format!("{v:02x}")).collect::<String>();
    format!("part.{}.{}.", key(&t.kind), key(&t.style))
}

pub(super) fn word(node: &Node, key: &str, index: usize) -> Option<String> {
    node.str(&format!("{key}t{index}")).map(str::to_owned)
}

/// A per-run size in drawing points. The renderer converts to the local
/// group coordinates only after it knows the final frame.
pub(super) fn point_size(node: &Node, key: &str, index: usize) -> Option<f64> {
    node.num(&format!("{key}t{index}.pt")).filter(|v| (1.0..=144.0).contains(v))
}

fn swatch(node: &Node, key: &str, channel: &str, color: &mut String) {
    if let Some(s) = node.str(&format!("{key}.{channel}"))
        && s.len() == 6
        && s.bytes().all(|c| c.is_ascii_hexdigit())
    {
        *color = s.to_ascii_uppercase();
    }
}

fn visitor(objects: &mut [Object], index: &mut usize, visit: &mut impl FnMut(&mut Object, usize)) {
    for o in objects {
        if let Kind::Group(g) = &mut o.kind {
            visitor(&mut g.children, index, visit);
        } else {
            *index += 1;
            visit(o, *index);
        }
    }
}

pub(super) fn paint(objects: &mut [Object], node: &Node, scope: &str) {
    visitor(objects, &mut 0, &mut |obj, index| {
        let key = format!("{scope}s{index}");
        if let Some(sp) = obj.kind.sp_mut() {
            if let Paint::Solid { color, .. } = &mut sp.fill {
                swatch(node, &key, "fill", color);
            }
            if let Some(stroke) = &mut sp.line {
                swatch(node, &key, "line", &mut stroke.color);
            }
            if let Some(tb) = &mut sp.text {
                for r in tb.paras.iter_mut().flat_map(|p| p.runs.iter_mut()) {
                    swatch(node, &key, "ink", &mut r.look.color);
                }
            }
        } else if let Kind::Connector(c) = &mut obj.kind
            && let Some(stroke) = &mut c.line
        {
            swatch(node, &key, "line", &mut stroke.color);
        }
    });
}

// Keep original texts and colours on the local preview route only. No
// catalogue-wide payload, assets, or model request is needed to edit a part.
#[cfg(feature = "web")]
pub(crate) fn fields(n: &Node, theme: &Theme, lib: &Library) -> Vec<Value> {
    let Some(t) = saved(n, theme, lib) else {
        return vec![];
    };
    let scope = prefix(t);
    let mut source = t.objects.clone();
    substitute(&mut source, &node_style(n, theme), theme);
    let Ok(mut objects) = serde_json::from_value::<Vec<Object>>(source) else {
        return vec![];
    };
    let mut out = vec![];
    let mut i = 0;
    let texts: Vec<String> = n.list("texts");
    let mut path = vec![];
    let mut index = 0;
    fn inspect(objects: &[Object], path: &mut Vec<String>, f: &mut impl FnMut(&Object, &[String])) {
        for o in objects {
            path.push(o.name.clone());
            if let Kind::Group(g) = &o.kind {
                inspect(&g.children, path, f)
            } else {
                f(o, path)
            }
            path.pop();
        }
    }
    paint(&mut objects, n, &scope);
    inspect(&objects, &mut path, &mut |obj, path| {
        index += 1;
        if obj.name.starts_with("photo:") {
            return;
        }
        let key = format!("{scope}s{index}");
        let mut fields = json!({});
        let mut words = vec![];
        let mut has_label = false;
        if let Some(sp) = obj.kind.sp() {
            if let Paint::Solid { color, alpha } = &sp.fill
                && *alpha > 0.
            {
                fields["fill"] = json!(color);
            }
            if let Some(st) = &sp.line
                && st.alpha > 0.
                && st.width_pt > 0.
            {
                fields["line"] = json!(st.color);
            }
            let mut first = true;
            for run in sp.text.iter().flat_map(|t| &t.paras).flat_map(|p| &p.runs) {
                if run.text.trim() == "{{label}}" {
                    has_label = true;
                    fields["ink"] = json!(run.look.color);
                    continue;
                }
                if run.kind != "text" || run.text.trim().is_empty() {
                    continue;
                }
                let mut previous = texts.get(i).and_then(|s| own_words(s));
                if first {
                    fields["ink"] = json!(run.look.color);
                    if let Some((_, v)) = n.params.iter().find(|(k, _)| {
                        k.strip_prefix("text.")
                            .is_some_and(|k| path.iter().any(|p| p == k))
                    }) {
                        previous = v.as_str().and_then(own_words);
                    }
                }
                let value =
                    word(n, &scope, i).unwrap_or_else(|| previous.unwrap_or(&run.text).to_string());
                words.push(json!({"key":format!("{scope}t{i}"),"value":value,"size":run.look.size}));
                i += 1;
                first = false;
            }
        } else if let Kind::Connector(c) = &obj.kind
            && let Some(st) = &c.line
            && st.alpha > 0.
            && st.width_pt > 0.
        {
            fields["line"] = json!(st.color);
        }
        if !words.is_empty() || fields.as_object().is_some_and(|m| !m.is_empty()) {
            out.push(
                json!({"key":key,"name":obj.name,"index":index,"words":words,"colors":fields,"has_label":has_label}),
            );
        }
    });
    out.sort_by_key(|item| item["words"].as_array().is_none_or(Vec::is_empty));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ModuleTemplate {
        serde_json::from_value(json!({"kind":"series","style":"x","w":40.,"h":40.,"objects":[
            {"id":0,"type":"shape","geom":{"prst":"rect"},"name":"bar","frame":{"x":0,"y":0,"w":100,"h":100},"fill":{"kind":"solid","color":"123456","alpha":0.4}},
            {"id":0,"type":"shape","geom":{"prst":"rect"},"name":"bar","frame":{"x":300,"y":0,"w":100,"h":100},"fill":{"kind":"solid","color":"123456","alpha":0.5}}
        ]})).unwrap()
    }
    #[test]
    fn run_sizes_stay_with_the_matching_template_and_text_position() {
        let key = prefix(&sample());
        let mut n = Node::default();
        let field = format!("{key}t2.pt");
        n.params.insert(format!("{key}t2"), json!("12"));
        for invalid in [0., -3., 145.] {
            n.params.insert(field.clone(), json!(invalid));
            assert_eq!(point_size(&n, &key, 2), None);
        }
        n.params.insert(field, json!(15.5));
        assert_eq!(word(&n, &key, 2).as_deref(), Some("12"));
        assert_eq!(point_size(&n, &key, 2), Some(15.5));
        assert_eq!(point_size(&n, &key, 1), None);
        assert_eq!(point_size(&n, "part.00.00.", 2), None);
    }

    #[test]
    fn repeated_names_do_not_share_overrides_or_lose_alpha() {
        let mut t = sample();
        let mut objs: Vec<Object> = serde_json::from_value(t.objects.clone()).unwrap();
        let key = prefix(&t);
        let mut node = Node::default();
        node.params.insert(format!("{key}s2.fill"), json!("F12167"));
        node.params.insert(format!("{key}s1.line"), json!("981176"));
        t.style = "y".into();
        let before = objs.clone();
        paint(&mut objs, &node, &prefix(&t));
        assert_eq!(objs, before);
        paint(&mut objs, &node, &key);
        assert_eq!(objs[0], before[0]);
        assert_eq!(
            objs[1].kind.sp().unwrap().fill,
            Paint::Solid {
                color: "F12167".into(),
                alpha: 0.5
            }
        );
    }
}
