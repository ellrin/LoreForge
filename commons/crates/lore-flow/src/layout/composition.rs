//! A measured composition keeps the art's centre relative to its local panel.
//! Nodes, text and connections remain normal graph objects. A new topology
//! or a label that no longer fits returns to the standard layout algorithm.
use super::*;
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composition {
    #[serde(default)]
    routes: BTreeMap<String, crate::figure::EdgeEnds>,
    panels: BTreeMap<String, [f64; 4]>,
    slots: BTreeMap<String, [f64; 2]>,
    #[serde(default)]
    regions: BTreeMap<String, [f64; 4]>,
}
fn rect([x, y, w, h]: [f64; 4]) -> Rect {
    Rect::new(x, y, w, h)
}
pub(crate) fn safe(r: &crate::figure::EdgeEnds) -> bool {
    r.turns.len() <= 3
        && r.turns.iter().all(|t| t.is_finite() && t.abs() <= 1e6)
        && r.label_offset.is_none()
        && [r.from, r.to]
            .into_iter()
            .flatten()
            .all(|n| (n as usize) < crate::figure::SITES)
}
impl Composition {
    pub(crate) fn read(v: &serde_json::Value) -> Result<Self, String> {
        let c: Self = serde_json::from_value(v.clone()).map_err(|_| "Invalid composition")?;
        if c.routes.values().any(|r| !safe(r))
            || c.panels.is_empty()
            || c.panels.values().chain(c.regions.values()).any(|r| {
                r.iter().any(|v| !v.is_finite() || v.abs() > 1e6) || r[2] <= 0. || r[3] <= 0.
            })
            || c.slots.values().flatten().any(|v| !(0.0..=1.).contains(v))
        {
            return Err("Invalid panel bounds or relative anchors".into());
        }
        Ok(c)
    }

    pub(crate) fn layout(
        &self,
        g: &Graph,
        opt: &LayoutOptions,
        theme: &Theme,
        vars: &Vars,
        lib: &Library,
        size: &dyn Fn(&str) -> Option<(u32, u32)>,
    ) -> Option<Layout> {
        if self.slots.len() != g.nodes.len() || self.regions.len() != g.regions.len() {
            return None;
        }
        let mut lay = layout_with(g, theme, vars, lib, &LayoutOptions::default(), size);
        if self.panels.len() != lay.panels.len()
            || !lay.legend.is_empty()
            || !lay.swatches.is_empty()
            || !(lay.scale > 0.)
        {
            return None;
        }
        let inv = 1. / lay.scale;
        let mut frames = Vec::new();
        let mut titles = Vec::new();
        for p in &mut lay.panels {
            let r = rect(*self.panels.get(&p.id)?);
            if frames.iter().any(|other| r.overlaps(other)) {
                return None;
            }
            p.rect = r;
            frames.push(r);
            if let Some(t) = &mut p.title_rect {
                let at = g.panels.iter().find(|b| b.id == p.id)?.title_at.as_str();
                let (w, h) = (t.w * inv, t.h * inv);
                let pad = theme.space.pad;
                let (x, y) = match at {
                    "" if theme.panel.title.starts_with("outside") => {
                        let x = if theme.panel.title.ends_with("center") {
                            r.cx() - w / 2.
                        } else {
                            r.x
                        };
                        (x, r.y - h - pad / 2.)
                    }
                    "" if theme.panel.title.ends_with("center") => {
                        (r.cx() - w / 2., r.y + pad / 2.)
                    }
                    "above" => (r.cx() - w / 2., r.y - h - pad / 2.),
                    "below" => (r.cx() - w / 2., r.bottom() + pad / 2.),
                    "top" => (r.cx() - w / 2., r.y + pad / 2.),
                    "left" => return None,
                    _ => (r.x + pad, r.y + pad / 2.),
                };
                *t = Rect::new(x, y, w, h);
                titles.push(*t);
            }
        }
        for r in &mut lay.regions {
            let next = rect(*self.regions.get(&r.id)?);
            if !frames.iter().any(|f| f.contains(&next)) {
                return None;
            }
            if let Some(t) = &mut r.title_rect {
                // The ordinary layout measured the label before the region acquired its
                // new aspect ratio. Keep the distance to the named edge, including
                // the original type-dependent clearance, in design points.
                let (mut x, mut y) = (next.x - r.rect.x * inv, next.y - r.rect.y * inv);
                let dw = next.w - r.rect.w * inv;
                let dh = next.h - r.rect.h * inv;
                match r.title_at.as_str() {
                    "below" => {
                        x += dw / 2.;
                        y += dh;
                    }
                    "above" | "top" => x += dw / 2.,
                    "left" => y += dh / 2.,
                    _ => {}
                }
                *t = t.map(x, y, inv);
                if titles.iter().any(|b| t.overlaps(b)) {
                    return None;
                }
                titles.push(*t);
            }
            r.rect = next;
        }
        let mut rooms = Vec::new();
        for (n, pl) in g.nodes.iter().zip(&mut lay.nodes) {
            let [x, y] = *self.slots.get(&n.id)?;
            let r = lay.panels[pl.panel].rect;
            let ox = r.x + x * r.w - pl.art.cx() * inv;
            let oy = r.y + y * r.h - pl.port_y * inv;
            pl.art = pl.art.map(ox, oy, inv);
            pl.rect = pl.rect.map(ox, oy, inv);
            pl.reserve = pl.reserve.map(ox, oy, inv);
            pl.port_y = oy + pl.port_y * inv;
            pl.origin = (0., 0.);
            let room = pl.reserve.union(&pl.rect);
            if !r.contains(&room) || rooms.iter().chain(&titles).any(|b| room.overlaps(b)) {
                return None;
            }
            rooms.push(room);
        }
        for area in &g.regions {
            let bounds = rect(*self.regions.get(&area.id)?);
            if !area.parent.is_empty() && !rect(*self.regions.get(&area.parent)?).contains(&bounds)
            {
                return None;
            }
            for member in &area.members {
                if !bounds.contains(&rooms[g.node_index(member)?]) {
                    return None;
                }
            }
        }
        lay.bounds = frames
            .into_iter()
            .chain(titles)
            .reduce(|a, b| a.union(&b))?;
        lay.scale = 1.;
        let mut lay = lay.fitted(g, opt);
        apply_place(&mut lay, g, opt, theme);
        // Bind suggested connections only after this layout actually fits.
        // Explicit edits win, and moving either end releases this line.
        for (e, key) in g.edges.iter().zip(crate::route::edge_keys(g)) {
            if let Some(suggestion) = self.routes.get(&key)
                && !opt.ends.contains_key(&key)
                && !opt.place.contains_key(&e.from)
                && !opt.place.contains_key(&e.to)
                && e.off.is_empty()
                && !e.curve
            {
                lay.nodes[g.node_index(&e.from)?]
                    .ends
                    .insert(key, suggestion.clone());
            }
        }
        Some(lay)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        NoMath,
        figure::{Catalogue, FlowSpec, render},
    };
    use serde_json::json;
    fn plan() -> FlowSpec {
        let mut spec=FlowSpec {dsl:"fig example\npanel p\nsource: box \"In\"\ntransform: box \"Map\" role=model\nresult: box \"Out\"\nsource -> transform -> result\nend".into(),..Default::default()};
        spec.other.insert(
            "composition_v1".into(),
            json!({
        "panels":{"p":[5,5,400,120]},
        "slots":{"source":[0.1,0.35],"transform":[0.37,0.35],"result":[0.85,0.5]}}),
        );
        spec
    }
    fn draw(s: &FlowSpec) -> super::Layout {
        render(s, &Catalogue::builtin(), None, &NoMath, s.frame_rect(), 2)
            .unwrap()
            .0
            .layout
    }
    fn position(s: &FlowSpec) -> f64 {
        let l = draw(s);
        let p = l.panels[0].rect;
        (l.nodes[1].art.cx() - p.x) / p.w
    }
    #[test]
    fn composed_titles_follow_the_panel_theme_unless_explicitly_placed() {
        for outside in [false, true] {
            for centered in [false, true] {
                let mut cat = Catalogue::builtin();
                let mut s = plan();
                s.theme = cat.themes[0].0.clone();
                let mode = if outside { "outside" } else { "inside" };
                let anchor = if centered { "center" } else { "left" };
                cat.themes[0].2.panel.title = format!("{mode}-top-{anchor}");
                s.dsl = s.dsl.replace("panel p", r#"panel p "Sample""#);
                s.other.get_mut("composition_v1").unwrap()["panels"]["p"] = json!([5, 5, 400, 250]);
                let layout = |s: &FlowSpec| {
                    let fig = render(s, &cat, None, &NoMath, s.frame_rect(), 2).unwrap().0;
                    let p = &fig.layout.panels[0];
                    assert!((p.rect.w / fig.layout.scale - 400.).abs() < 1e-6);
                    (p.rect, p.title_rect.unwrap())
                };
                let (r, t) = layout(&s);
                assert_eq!(t.bottom() < r.y, outside);
                assert_eq!((t.cx() - r.cx()).abs() < 1e-6, centered);
                if outside && !centered {
                    assert!((t.x - r.x).abs() < 1e-6);
                }
                s.dsl = s.dsl.replace(r#""Sample""#, r#""Sample" title=below"#);
                let (r, t) = layout(&s);
                assert!(t.y > r.bottom());
            }
        }
    }
    #[test]
    fn geometry_transfers_at_two_frame_sizes_and_manual_edits_win() {
        for frame in [[450., 155.], [1200., 900.]] {
            let mut s = plan();
            s.frame = Some(frame);
            assert!((position(&s) - 0.37).abs() < 1e-6);
            s.place.insert("transform".into(), [12., 0.]);
            let t = FlowSpec::from_value(s.to_value()).unwrap();
            assert!((position(&t) - 0.40).abs() < 1e-6);
        }
    }
    #[test]
    fn changed_topology_and_collisions_use_the_normal_layout() {
        for mode in 0..3 {
            let mut s = plan();
            match mode {
                0 => s.dsl.push_str("\nx: box \"New\""),
                1 => {
                    s.other.get_mut("composition_v1").unwrap()["slots"]["result"] =
                        json!([0.38, 0.35])
                }
                _ => {
                    s.dsl = s
                        .dsl
                        .replace("In", "An extended label which no longer fits this slot")
                }
            }
            let l = draw(&s);
            s.other.clear();
            assert_eq!(l, draw(&s));
        }
    }
    #[test]
    fn region_captions_follow_the_new_edge_on_resize() {
        for at in ["below", "above", "top", "left"] {
            let mut s = plan();
            s.dsl = format!("fig test\npanel p\nregion a \"Detail\" title={at}\nitem: box \"X\"\nend\nend");
            s.other.insert("composition_v1".into(), json!({
                "panels":{"p":[0,0,450,350]},
                "regions":{"a":[40,50,300,200]},
                "slots":{"item":[0.5,0.5]}
            }));
            let l = draw(&s);
            let area = &l.regions[0];
            let t = area.title_rect.unwrap();
            assert!((area.rect.w / l.scale - 300.).abs() < 1e-6, "{at}");
            if at == "left" {
                assert!((t.cy() - area.rect.cy()).abs() < 1e-6);
            } else {
                assert!((t.cx() - area.rect.cx()).abs() < 1e-6);
                match at {
                    "below" => assert!(t.y > area.rect.bottom()),
                    "above" => assert!(t.bottom() < area.rect.y),
                    _ => assert!(area.rect.contains(&t)),
                }
            }
        }
    }
    #[test]
    fn reject_invalid_slots_before_render() {
        let mut s = plan();
        s.other.get_mut("composition_v1").unwrap()["slots"]["source"] = json!([1.1, 0.]);
        assert!(s.prepare(&Catalogue::builtin(), s.frame_rect()).is_err());
    }
}
