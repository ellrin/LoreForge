//! Independent timelines can share a frame without sharing dates or point counts.
//! The first track keeps all legacy part names. Extra tracks use the same figure
//! prefix so replacing or deleting a figure also removes its secondary tracks.
use super::{Built, Rect, TimelineSpec, palette_for, style};
use crate::{figure::Catalogue, modules::emu, theme::Font};

const ROWS: &str = "rows_after_v1";

pub(crate) fn render(
    t: &TimelineSpec,
    cat: &Catalogue,
    fonts: &Font,
    frame: Rect,
    first: u32,
) -> Result<(Rect, f64, Built), String> {
    let mut rows = vec![t.clone()];
    if let Some(value) = rows[0].other.remove(ROWS) {
        let more = value.as_array().ok_or("時間軸的附加列應為陣列")?;
        for (i, v) in more.iter().enumerate() {
            let mut row: TimelineSpec = serde_json::from_value(v.clone())
                .map_err(|e| format!("時間軸第 {} 列格式錯誤：{e}", i + 2))?;
            if row.other.contains_key(ROWS) {
                return Err("時間軸的附加列不能再分列".into());
            }
            row.id.clone_from(&t.id);
            rows.push(row);
        }
    }
    let styles: Vec<_> = rows
        .iter()
        .map(|r| {
            let mut s = style::pick(&cat.timelines, &r.style);
            s.to_mut().colors.palette = palette_for(r, &s, &cat.timeline_colors);
            s
        })
        .collect();
    if rows.len() == 1 {
        let (p, b) = super::render(t, &styles[0], fonts, frame, first)?;
        return Ok((p.bounds, p.scale, b));
    }
    // Fit from measured content, keeping the full width for wrapping text.
    let mut canvas = frame;
    let mut result = Vec::new();
    let mut gap = 0.;
    let mut total = 0.;
    for _ in 0..8 {
        result.clear();
        gap = (canvas.h / 357.).min(canvas.w / 672.) * 8.;
        total = gap * (rows.len() - 1) as f64;
        let mut next = first;
        for (i, (row, s)) in rows.iter().zip(&styles).enumerate() {
            let (plan, built) = super::render(row, s, fonts, canvas, next)
                .map_err(|e| format!("時間軸第 {} 列：{e}", i + 1))?;
            total += plan.bounds.h;
            next = built.next_id;
            result.push((plan, built));
        }
        if total <= frame.h {
            break;
        }
        canvas.h *= 0.995 * frame.h / total;
    }
    if total > frame.h {
        return Err("時間軸高度不足，請擴大畫布或減少列數".into());
    }

    let mut top = frame.cy() - total / 2.;
    let mut bounds = None::<Rect>;
    let mut scale = f64::INFINITY;
    let mut out = Built {
        objects: vec![],
        next_id: first,
        node_ids: Default::default(),
        pictures: vec![],
        warnings: vec![],
        edge_labels: Default::default(),
    };
    let prefix = crate::build::node_name(t.fig_id(), "");
    for (i, (plan, mut built)) in result.into_iter().enumerate() {
        let mut b = plan.bounds;
        let dy = emu(top - b.y);
        b.y = top;
        bounds = Some(bounds.map_or(b, |a| a.union(&b)));
        top += b.h + gap;
        scale = scale.min(plan.scale);
        let part = if i == 0 {
            String::new()
        } else {
            format!("row{}-", i + 1)
        };
        for obj in &mut built.objects {
            obj.frame.y += dy;
            obj.name.insert_str(prefix.len(), &part);
        }
        out.objects.extend(built.objects);
        out.node_ids.extend(
            built
                .node_ids
                .into_iter()
                .map(|(key, id)| (format!("{part}{key}"), id)),
        );
        out.next_id = built.next_id;
        out.pictures.extend(built.pictures);
        out.warnings.extend(built.warnings);
    }
    Ok((bounds.unwrap_or(frame), scale, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample() -> TimelineSpec {
        serde_json::from_value(json!({"id":"history", "points":[{"time":"2024"}],
            "rows_after_v1":[{"style":"cards","points":[{"title":"A"},{"title":"B"}]},
                             {"points":[{"title":"C"}]}]}))
        .unwrap()
    }
    #[test]
    fn tracks_fit_without_sharing_identity() {
        let cat = Catalogue::default();
        for h in [100., 370., 490.] {
            let frame = Rect::new(15., 34., 680., h);
            let (b, _, built) = render(&sample(), &cat, &cat.theme("").font, frame, 42).unwrap();
            assert!(b.y >= frame.y - 0.01 && b.bottom() <= frame.bottom() + 0.01);
            assert_eq!(built.objects.len() as u32, built.next_id - 42);
            assert_eq!(built.node_ids.len(), 4);
            let mut names = std::collections::BTreeSet::new();
            for obj in &built.objects {
                assert!(crate::build::is_flow_object(obj, "history"));
                assert!(names.insert(&obj.name));
            }
            assert!(built.node_ids.contains_key("row2-p2"));
            assert!(built.node_ids.contains_key("p1"));
        }
    }
    #[test]
    fn reject_broken_or_nested_secondary_tracks_before_export() {
        let cat = Catalogue::default();
        for extra in [
            json!(true),
            json!([{}]),
            json!([{"points":[{}],"rows_after_v1":[]}]),
        ] {
            let mut t = sample();
            t.other.insert(ROWS.into(), extra);
            assert!(
                render(
                    &t,
                    &cat,
                    &cat.theme("").font,
                    Rect::new(0., 0., 640., 300.),
                    1
                )
                .is_err()
            );
        }
    }
}
