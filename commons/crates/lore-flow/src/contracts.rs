//! Object contracts are evaluated on the graph and again on actual routed geometry.
//! A function owns its body. Its neighbourhood is a union, not an additional
//! copy of the input/output nodes, so neighbouring functions may share data.
#[cfg(feature = "web")]
mod ports;
use crate::{
    Figure,
    layout::Rect,
    modules::{Library, style_name},
    route::Side,
    spec::{EdgeKind, Graph, Node},
    theme::Theme,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Function,
    Image,
    /// A named intermediate image is one stage's output and another's input.
    /// Inferred only from a verified pair of directed ports.
    #[serde(skip_deserializing)]
    Handoff,
    Input,
    Output,
    Annotation,
    Connector,
    Container,
    Operator,
    #[default]
    Data,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub objects: BTreeMap<String, Kind>,
    pub requires: BTreeMap<String, Vec<String>>,
    gap: f64,
    inset: f64,
    min_text_pt: f64,
}
#[derive(Default, Serialize)]
pub struct Report {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub composition_issue: Option<String>,
    pub issues: Vec<String>,
    pub types: BTreeMap<String, Kind>,
    pub footprints: BTreeMap<String, Rect>,
}
mod retention;
pub(crate) fn data(k: EdgeKind) -> bool {
    use EdgeKind::*;
    matches!(
        k,
        Data | Side | Concat | Down | Up | Cross | Stage | LossOut
    )
}
fn usable(k: Kind) -> bool {
    !matches!(k, Kind::Annotation | Kind::Connector | Kind::Container)
}
fn intrinsic(n: &Node) -> Kind {
    use Kind::*;
    match n.module.as_str() {
        "unet" | "encoder" | "decoder" | "autoencoder" | "nn" | "cuboid-seq" => Function,
        "image" | "image-stack" => Image,
        "brace" => Annotation,
        "op" => Operator,
        _ => match n.role.as_str() {
            "model" => Function,
            "input" | "gt" => Input,
            "output" => Output,
            "note" => Annotation,
            _ => Data,
        },
    }
}
pub fn rigid(n: &Node) -> bool {
    intrinsic(n) == Kind::Function || n.str("object_type") == Some("function")
}
impl Rules {
    pub fn min_text_pt(&self) -> f64 {
        self.min_text_pt
    }
    /// Upfront generation constraints derived from the active contract rules so the model
    /// designs to pass checks rather than drawing blind and failing post-layout validation.
    pub fn prompt_constraints(&self, page_width_pt: Option<f64>) -> String {
        let mut lines = Vec::new();
        if self.min_text_pt > 0.0 {
            if let Some(w) = page_width_pt.filter(|w| w.is_finite() && *w > 0.0) {
                lines.push(format!(
                    "- Print legibility contract: target figure width is {w:.0} pt and rendered text must be at least {:.1} pt. Keep every node label short (2–5 words; omit parenthetical sample counts, resolutions, or notes) and keep the graph compact (ideally 6–9 nodes across 2–3 panels; group parallel baseline/comparison arms into one node) so text does not shrink below {:.1} pt.",
                    self.min_text_pt, self.min_text_pt
                ));
            } else {
                lines.push(format!(
                    "- Print legibility contract: rendered text must be at least {:.1} pt. Keep node labels concise (2–5 words) and avoid overcrowding panels.",
                    self.min_text_pt
                ));
            }
        }
        lines.push(
            "- Module & block boundary contract: keep each processing stage self-contained inside its own panel (place a stage's input cohort beside its model in the same panel, at most 1–2 model nodes per panel, rather than putting all datasets in one panel and stacking many models in another). Every model/function node (role=\"model\" or neural-network modules) requires a left input and right output within its panel; use role=\"op\" with module=\"box\" for non-neural workflow/calibration steps."
                .into(),
        );
        lines.join("\n")
    }
    pub fn read(dir: Option<&Path>) -> Result<Self, String> {
        let Some(dir) = dir else {
            return Ok(Self::default());
        };
        let raw = match std::fs::read_to_string(dir.join("object-types.toml")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(_) => return Err("無法讀取本機物件型別表".into()),
            Ok(raw) => raw,
        };
        let rules: Self = toml::from_str(&raw).map_err(|_| "本機物件型別表格式錯誤")?;
        if [rules.gap, rules.inset, rules.min_text_pt]
            .iter()
            .any(|v| !v.is_finite() || *v < 0.)
            || rules
                .requires
                .values()
                .any(|xs| xs.is_empty() || xs.iter().any(|x| x.trim().is_empty()))
        {
            return Err("物件間距、字級或適用條件無效".into());
        }
        Ok(rules)
    }
    fn key(&self, n: &Node, lib: &Library, t: &Theme) -> String {
        if n.module == "icon" {
            return format!("icon/{}", n.str("icon").unwrap_or("").trim());
        }
        let s = style_name(n, t);
        let style = if s.is_empty() {
            lib.templates
                .get(&n.module)
                .and_then(|m| {
                    m.get_key_value(crate::modules::DEFAULT_STYLE)
                        .or_else(|| m.first_key_value())
                })
                .map(|(k, _)| k.as_str())
                .unwrap_or("")
        } else {
            &s
        };
        format!("{}/{style}", n.module)
    }
    fn kind(&self, n: &Node, key: &str) -> Result<Kind, String> {
        use Kind::*;
        let base = intrinsic(n);
        let declared = self
            .objects
            .get(key)
            .or_else(|| self.objects.get(&n.module))
            .copied();
        let k = if matches!(base, Function | Image) {
            base
        } else {
            declared.unwrap_or(base)
        };
        let explicit = n
            .params
            .get("object_type")
            .map(|v| serde_json::from_value::<Kind>(v.clone()))
            .transpose()
            .map_err(|_| format!("{} 未知物件型別", n.id))?;
        if let Some(e) = explicit {
            if k == Data {
                return Ok(e);
            }
            if e != k && !(k == Image && matches!(e, Input | Output)) {
                return Err(format!("{} 宣告與圖庫型別衝突", n.id));
            }
            return Ok(e);
        }
        Ok(k)
    }
    // Only neutralise art when the source does not support a specialised
    // architecture. Retain identity, edges, notation and the function contract.
    pub fn prepare(
        &self,
        g: &mut Graph,
        lib: &Library,
        t: &Theme,
        source: &str,
    ) -> Result<bool, String> {
        let old = g.clone();
        for n in &mut g.nodes {
            let key = self.key(n, lib, t);
            let kind = self.kind(n, &key)?;
            if kind == Kind::Function {
                if let Some(terms) = self
                    .requires
                    .get(&key)
                    .or_else(|| self.requires.get(&n.module))
                    && !terms
                        .iter()
                        .any(|x| source.to_lowercase().contains(&x.to_lowercase()))
                {
                    n.module = "box".into();
                    n.style.clear();
                }
                for k in ["grow", "size", "w", "h"] {
                    n.params.remove(k);
                }
                if intrinsic(n) != Kind::Function {
                    n.params.insert("object_type".into(), "function".into());
                }
            }
        }
        // A declaration is complete before invoking the layout engine.
        // An adjacent function is itself a valid endpoint of a data arrow.
        let mut kinds = BTreeMap::new();
        for n in &g.nodes {
            kinds.insert(n.id.as_str(), self.kind(n, &self.key(n, lib, t))?);
        }
        for n in &g.nodes {
            if n.role == "handoff" && kinds[&n.id.as_str()] != Kind::Image {
                return Err(format!("{} 交接埠只能用於中間影像", n.id));
            }
            if kinds[&n.id.as_str()] != Kind::Function && n.role != "handoff" {
                continue;
            }
            let peer = |id: &str| id != n.id && kinds.get(id).is_some_and(|k| usable(*k));
            let input = g
                .edges
                .iter()
                .any(|e| data(e.kind) && e.to == n.id && peer(&e.from));
            let output = g
                .edges
                .iter()
                .any(|e| data(e.kind) && e.from == n.id && peer(&e.to));
            if n.role == "handoff" && (!input || !output || n.label.trim().is_empty()) {
                return Err(format!("{} 中間影像需要名稱與兩端資料箭頭", n.id));
            }
            if !input || !output {
                return Err(format!(
                    "{} 缺少{}，請接成「輸入 → 模型 → 輸出」，模型之間可直接用箭頭串接",
                    n.id,
                    if !input {
                        "輸入箭頭"
                    } else {
                        "輸出箭頭"
                    }
                ));
            }
        }
        Ok(*g != old)
    }
    #[cfg(feature = "web")]
    pub fn check_page(&self, report: &mut Report, spec: &crate::figure::FlowSpec, fig: &Figure) {
        if let Some(p) = spec.page.as_ref().filter(|p| p.width_pt > 0.) {
            let (pt, _) = crate::fit::measured(spec, fig, p.width_pt);
            if pt > 0. && pt + 1e-6 < self.min_text_pt {
                report
                    .issues
                    .push(format!("排版後最小文字 {pt:.1} pt，請拆分區塊或增加圖寬"));
            }
        }
    }
    pub fn inspect(&self, g: &Graph, fig: &Figure, lib: &Library, t: &Theme) -> Report {
        use Kind::*;
        let mut out = Report::default();
        if let Some(issue) = retention::issue(fig) {
            out.issues.push(issue.clone());
            out.composition_issue = Some(issue);
        }
        let l = &fig.layout;
        if l.nodes.len() != g.nodes.len() {
            out.issues.push("排版物件數量不符".into());
            return out;
        }
        let ix: BTreeMap<_, _> = g
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        for n in &g.nodes {
            let k = self.kind(n, &self.key(n, lib, t)).unwrap_or_else(|e| {
                out.issues.push(e);
                intrinsic(n)
            });
            out.types.insert(n.id.clone(), k);
        }
        // Inspect declarations before resolving any image to an endpoint.
        // Otherwise the order in which nodes were pasted changes the result.
        let declared: Vec<_> = g.nodes.iter().map(|n| out.types[&n.id]).collect();
        let gap = self.gap * l.scale;
        let inset = self.inset * l.scale;
        let mut incoming = vec![vec![]; g.nodes.len()];
        let mut outgoing = incoming.clone();
        for (j, e) in g
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| data(e.kind) && e.from != e.to)
        {
            let (Some(&a), Some(&b)) = (ix.get(e.from.as_str()), ix.get(e.to.as_str())) else {
                continue;
            };
            if usable(out.types[&e.from]) && usable(out.types[&e.to]) {
                outgoing[a].push((b, j));
                incoming[b].push((a, j));
            }
        }
        let mut regions = BTreeMap::new();
        for r in &g.regions {
            for m in &r.members {
                regions.insert(m.as_str(), r.id.as_str());
            }
        }
        let same = |a: usize, b: usize| {
            l.nodes[a].panel == l.nodes[b].panel
                && regions.get(g.nodes[a].id.as_str()) == regions.get(g.nodes[b].id.as_str())
        };
        // A collection of input tensors can be grouped *inside* the model's
        // scope. A sibling, a parent or a different panel cannot supply a
        // missing local endpoint. Bounds below still include the actual peer.
        let within = |model: usize, peer: usize| {
            if l.nodes[model].panel != l.nodes[peer].panel {
                return false;
            }
            let Some(&owner) = regions.get(g.nodes[model].id.as_str()) else {
                return true;
            };
            let mut current = regions.get(g.nodes[peer].id.as_str()).copied();
            for _ in 0..=g.regions.len() {
                let Some(id) = current else { return false };
                if id == owner {
                    return true;
                }
                current = g
                    .regions
                    .iter()
                    .find(|r| r.id == id)
                    .map(|r| r.parent.as_str());
            }
            false
        };
        let occupied = |i: usize| l.nodes[i].reserve.union(&l.nodes[i].art);
        for (i, n) in g.nodes.iter().enumerate() {
            let kind = out.types[&n.id];
            let (ins, outs) = (&incoming[i], &outgoing[i]);
            let id = &n.id;
            let body = occupied(i);
            let mut area = body;
            // A panel can receive a cropped image from another panel. It
            // remains the input of its own stage, not an intra-stage relay.
            let local_in = ins.iter().any(|&(j, _)| same(i, j));
            let local_out = outs.iter().any(|&(j, _)| same(i, j));
            let endpoint = match (local_in, local_out) {
                (false, false) => (!ins.is_empty(), !outs.is_empty()),
                local => local,
            };
            // An intermediate is not a generic relabeling escape hatch.
            // It must have a named result, two real stages, and data arrows.
            // Never count feedback, optional lines or a return to the producer.
            if n.role == "handoff" {
                let stage = |k| matches!(k, Function | Operator);
                let pair = ins.iter().any(|&(a, _)| {
                    outs.iter().any(|&(b, _)| {
                        let left = declared[a];
                        let right = declared[b];
                        a != b
                            && (stage(left) || stage(right))
                            && left != Output
                            && (left != Image || incoming[a].is_empty())
                            && right != Input
                            && (right != Image || outgoing[b].is_empty())
                    })
                });
                if kind != Image || !pair || n.label.trim().is_empty() {
                    out.issues.push(format!(
                        "{id} 中間影像須標明名稱，並以資料箭頭連接不同處理階段"
                    ));
                } else {
                    out.types.insert(id.clone(), Handoff);
                }
            } else if kind == Image {
                match (!endpoint.0, !endpoint.1, n.role.as_str()) {
                    (true, false, r) if r != "output" => {
                        out.types.insert(id.clone(), Input);
                    }
                    (false, true, r) if !matches!(r, "input" | "gt") => {
                        out.types.insert(id.clone(), Output);
                    }
                    _ => out
                        .issues
                        .push(format!("{id} 圖片須為輸入或輸出，不能懸空、反向或中繼")),
                }
            }
            if (kind == Input && endpoint.0) || (kind == Output && endpoint.1) {
                out.issues.push(format!("{id} 輸入或輸出方向錯誤"));
            }
            if kind == Function {
                if ["grow", "size", "w", "h"]
                    .iter()
                    .any(|k| n.params.contains_key(*k))
                {
                    out.issues
                        .push(format!("{id} 模型尺寸由樣式固定，請移除個別縮放"));
                }
                if matches!(n.role.as_str(), "input" | "output" | "gt") {
                    out.issues.push(format!("{id} 模型不能當作資料端點"));
                }
                for (input, links) in [(true, ins), (false, outs)] {
                    let left = input != g.leftward(&n.panel);
                    let side = if left { Side::Left } else { Side::Right };
                    let mut found = false;
                    for &(other, j) in links {
                        if !within(i, other) {
                            continue;
                        }
                        let peer = occupied(other);
                        let fits = if left {
                            peer.right() + gap <= body.x + 1e-6
                        } else {
                            body.right() + gap <= peer.x + 1e-6
                        };
                        let port = fig.routes.iter().any(|r| {
                            r.edge == j
                                && if input { r.to_side == side } else { r.from_side == side }
                        });
                        if fits && port {
                            area = area.union(&peer);
                            found = true;
                        }
                    }
                    if !found {
                        let what = match (left, input) {
                            (true, true) => "左側輸入",
                            (false, true) => "右側輸入",
                            (true, false) => "左側輸出",
                            (false, false) => "右側輸出",
                        };
                        out.issues
                            .push(format!("{id} 同一模組內缺少有間距且正確接線的{what}"));
                    }
                }
            }
            out.footprints.insert(id.clone(), area);
            let check = |frame: Rect, title: Option<Rect>| {
                frame.inflate(-inset).contains(&area) && !title.is_some_and(|r| r.overlaps(&area))
            };
            if let Some(p) = l.panels.get(l.nodes[i].panel)
                && !p.bare
                && !check(p.rect, p.title_rect)
            {
                out.issues
                    .push(format!("{id} 含端點超出區塊 {} 或壓到標題", p.id));
            }
            let mut parent = regions.get(id.as_str()).copied().unwrap_or("");
            for _ in 0..=g.regions.len() {
                if parent.is_empty() {
                    break;
                }
                let Some(r) = l.regions.iter().find(|r| r.id == parent) else {
                    out.issues.push(format!("{id} 缺少父模組 {parent}"));
                    break;
                };
                if !check(r.rect, r.title_rect) {
                    out.issues
                        .push(format!("{id} 含端點超出模組 {parent} 或壓到標題"));
                }
                parent = g
                    .regions
                    .iter()
                    .find(|x| x.id == parent)
                    .map_or("", |x| x.parent.as_str());
            }
        }
        for child in &l.regions {
            if let Some(def) = g
                .regions
                .iter()
                .find(|r| r.id == child.id && !r.parent.is_empty())
                && let Some(p) = l.regions.iter().find(|r| r.id == def.parent)
                && (!p.rect.inflate(-inset).contains(&child.rect)
                    || p.title_rect.is_some_and(|t| t.overlaps(&child.rect)))
            {
                out.issues
                    .push(format!("子模組 {} 超出 {}", child.id, p.id));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        figure::{Catalogue, FlowSpec, render},
        text::NoMath,
    };
    fn layout(dsl: &str) -> (Graph, Figure) {
        let s = FlowSpec {
            lore_flow: 1,
            dsl: format!("fig architecture\n{dsl}\n"),
            ..Default::default()
        };
        let (f, g) = render(&s, &Catalogue::default(), None, &NoMath, s.frame_rect(), 2).unwrap();
        (g, f)
    }
    fn check(g: &Graph, f: &Figure) -> Report {
        Rules::default().inspect(g, f, &Library::default(), &Theme::classic_bw())
    }
    #[test]
    fn leftward_chain_reverses_only_its_own_placement_and_required_sockets() {
        use crate::figure::PageSpec;
        let mut spec = FlowSpec {
            dsl: format!("fig test\narrange a / b\npanel a dir=right\nu: box \"Start\"\nv: box \"End\"\nu -> v\nend\npanel b dir=left\n{PATH}\nend"),
            ..Default::default()
        };
        for page in [None, Some(PageSpec { width_pt: 540., ratio: [3, 2], arrangement: String::new() })] {
            spec.page = page;
            let (f, g) = render(&spec, &Catalogue::builtin(), None, &NoMath, spec.frame_rect(), 2).unwrap();
            assert_eq!(g.panels[1].dir, "left");
            assert!(crate::dsl::to_dsl(&g).contains("dir=left"));
            let ns = &f.layout.nodes;
            assert!(ns[0].art.cx() < ns[1].art.cx());
            assert!(ns[2..].windows(2).all(|w| w[0].art.cx() > w[1].art.cx()), "{:?} {:?}", spec.page, ns.iter().map(|n| n.art).collect::<Vec<_>>());
            let result = check(&g, &f);
            assert!(result.issues.is_empty(), "{:?}", result.issues);
            let mut wrong = g.clone();
            wrong.panels[1].dir = "right".into();
            assert!(!check(&wrong, &f).issues.is_empty());
        }
    }

    const PATH: &str = "x: image \"Input\"\ne: encoder \"E\"\nd: decoder \"D\"\ny: image \"Mask\"\nx -> e -> d -> y";
    #[test]
    fn shared_arrow_is_both_ports_without_an_intermediate_node() {
        let (g, f) = layout(PATH);
        let result = check(&g, &f);
        assert!(result.issues.is_empty(), "{:?}", result.issues);
        assert_eq!(result.types["x"], Kind::Input);
        assert_eq!(result.types["y"], Kind::Output);
        assert_eq!(result.types["e"], Kind::Function);
        assert!(result.footprints["e"].contains(&f.layout.nodes[2].reserve));
        assert!(result.footprints["d"].contains(&f.layout.nodes[1].reserve));
        assert!(!crate::modules::growable(&g.nodes[1]));
        let mut bad = f.clone();
        bad.routes.retain(|r| r.edge != 1);
        assert_eq!(check(&g, &bad).issues.len(), 2);
        let mut shifted = f.clone();
        shifted.layout.nodes[1].shift(-500., 0.);
        assert!(!check(&g, &shifted).issues.is_empty());
    }
    #[test]
    fn an_image_can_receive_a_handoff_and_start_its_own_panel() {
        let (g, f) = layout(
            "panel a \"Source\"\nr: box \"Crop\"\nend\npanel b \"Process\" dir=down\nx: image \"Input\"\ne: encoder \"E\"\ny: image \"Mask\"\nx -> e -> y\nend\nr -> x",
        );
        let result = check(&g, &f);
        assert!(result.issues.is_empty(), "{:?}", result.issues);
        assert_eq!(result.types["x"], Kind::Input);
        assert_eq!(g.panels[1].dir, "right");
    }
    #[test]
    fn image_handoff_needs_two_real_stages_and_a_name() {
        let flow = r#"x: image "Input"
a: encoder "A"
m: image "Projection" role=handoff
b: decoder "B"
y: image "Output"
x -> a -> m -> b -> y"#;
        let (g, f) = layout(flow);
        let r = check(&g, &f);
        assert!(r.issues.is_empty(), "{:?}", r.issues);
        assert_eq!(r.types["m"], Kind::Handoff);
        for bad in [
            flow.replace(" role=handoff", ""),
            flow.replace("Projection", ""),
            flow.replace("m -> b", "m -> a"),
            flow.replace("m -> b -> y", "m\nm -> b : shared\nb -> y"),
            flow.replace("m: image", "m: box"),
            flow.replace("role=handoff", "object_type=handoff"),
        ] {
            let (g, f) = layout(&bad);
            assert!(!check(&g, &f).issues.is_empty(), "{bad}");
        }
    }
    #[test]
    fn intermediate_image_order_is_irrelevant() {
        for nodes in [
            "x: image \"Raw\" col=0\nm: image \"Augmented\" role=handoff col=1",
            "m: image \"Augmented\" role=handoff col=1\nx: image \"Raw\" col=0",
        ] {
            let (g, f) = layout(&format!(
                "{nodes}\na: encoder \"A\" col=2\ny: box \"Features\" col=3\nx -> m -> a -> y"
            ));
            let r = check(&g, &f);
            assert!(r.issues.is_empty(), "{:?}", r.issues);
            assert_eq!(r.types["m"], Kind::Handoff);
        }
    }
    #[test]
    fn no_fake_neighbours() {
        for dsl in [
            "x: box \"Auxiliary\" role=model\ny: box \"Result\"\nx -> y",
            "x: box \"Input\"\nu: unet \"Segment\"\nx -> u",
            "x: box \"Input\"\nu: unet \"Segment\"\ny: box \"Result\"\nx -> u : compare\nu -> y",
            "x: box \"Input\"\nu: unet \"Segment\"\ny: box \"Result\"\nx -> u : shared\nu -> y",
            "x: box \"Input\"\nu: image \"Image\"\ny: box \"Result\"\nx -> u -> y",
            "x: box \"Input\"\nu: unet \"U\" object_type=data\ny: box \"Result\"\nx -> u -> y",
        ] {
            let (g, f) = layout(dsl);
            assert!(!check(&g, &f).issues.is_empty(), "{dsl}");
        }
    }
    #[test]
    fn nested_data_belongs_to_its_ancestors_but_not_its_siblings() {
        let chain = r#"panel p "Pipeline"
region outer "Model and data"
region tensors "Inputs"
x: image "Input" col=0
end
e: encoder "E" col=1
y: box "Output" col=2
end
x -> e -> y
end"#;
        let (g, f) = layout(chain);
        assert!(
            check(&g, &f).issues.is_empty(),
            "{:?}",
            check(&g, &f).issues
        );
        let sibling = chain
            .replace("e: encoder", "region other \"Other\"\ne: encoder")
            .replace("x -> e", "end\nx -> e");
        let (g, f) = layout(&sibling);
        assert!(check(&g, &f).issues.iter().any(|x| x.contains("左側")));
    }
    #[test]
    fn same_panel_and_every_ancestor_must_fit() {
        let (g, mut f) = layout(&format!(
            "panel p \"Pipeline\"\nregion outer \"Stages\"\nregion inner \"Transform\"\n{PATH}\nend\nend\nend"
        ));
        let result = check(&g, &f);
        assert!(result.issues.is_empty(), "{:?}", result.issues);
        f.layout
            .regions
            .iter_mut()
            .find(|r| r.id == "outer")
            .unwrap()
            .rect
            .w = 1.;
        assert!(check(&g, &f).issues.iter().any(|s| s.contains("outer")));
        let (g, f) = layout(
            "panel a \"Source\"\nx: image \"Input\"\npanel b \"Network\"\ne: encoder \"E\"\ny: box \"Embedding\"\nend\nx -> e : cross\ne -> y",
        );
        assert!(check(&g, &f).issues.iter().any(|s| s.contains("左側")));
    }
    #[test]
    fn local_types_apply_to_icons_and_fix_dimensions_before_layout() {
        let (g, mut f) = layout(
            "a: box \"X\"\nb: icon \"Network\" icon=tabler:server\nc: box \"Y\"\na -> b -> c",
        );
        let mut rules = Rules::default();
        rules
            .objects
            .insert("icon/tabler:server".into(), Kind::Function);
        let mut g = g;
        g.nodes[1].params.insert("w".into(), 23.into());
        let lib = Library::default();
        let t = Theme::classic_bw();
        assert!(rules.prepare(&mut g, &lib, &t, "").unwrap());
        assert!(!g.nodes[1].params.contains_key("w"));
        assert!(!crate::modules::growable(&g.nodes[1]));
        f.routes.clear();
        assert_eq!(rules.inspect(&g, &f, &lib, &t).issues.len(), 2);
    }
}
