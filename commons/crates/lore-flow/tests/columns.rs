//! The looks of a study's workflow in four columns (`columns_v1`). Invented studies only.

use lore_canvas::Paint;
use lore_flow::figure::{Catalogue, FlowSpec, render};
use lore_flow::{Figure, Graph, NoMath};

/// The full text width of a one-column journal page (pt).
const PAGE: f64 = 372.0;
const TINTS: [&str; 3] = ["blue", "orange", "green"];

/// `models` compared models, a set of its own above the first, one shared set, `tests` test sets.
fn study(models: usize, tests: usize) -> (Graph, Figure, f64) {
    let cat = Catalogue::builtin();
    let theme = cat.theme("");
    let mut blocks = String::from("fig workflow\nt0: image \"Wide zorp pictures\" caption=\"n = 412,345\" look=photo col=1 lane=0\nt1: image \"Shared wug pictures\" caption=\"n = 12,345\" look=photo col=1 lane=2\nr0: box \"Paired blick difference\" caption=\"on Later wug set\\\\vs expert reading\" col=3 lane=2\n");
    let mut lines = String::from("t0 -> m0 : data \"pretraining\" dash=dash\n");
    for e in 0..tests {
        blocks += &format!("e{e}: image \"Later wug set\" caption=\"n = 2,345\" look=photo col=0 lane={}\n", 2 + e);
    }
    for m in 0..models {
        // one model alone is no compared path and has no colour
        let (own, line) = match theme.tint(TINTS[m]) {
            Some((f, l)) if models > 1 => (format!(" fill={f} line={l}"), format!(" color={l}")),
            _ => Default::default(),
        };
        let lane = [1, 3, 4][m];
        let name = ["Zorpnet-Tiny", "Wug", "Fep"][m];
        blocks += &format!("m{m}: encoder \"{name}\" col=1 lane={lane}{own}\np{m}: box \"Fracture\\\\wug\\\\findings\" col=2 lane={lane}{own}\n");
        lines += &format!("t1 -> m{m} : data \"fine-tuning\" dash=dash\nm{m} -> p{m} : data \"predicting\"{line}\np{m} -> r0 : data \"comparing\"\n");
        for e in 0..tests {
            lines += &format!("e{e} -> m{m} : data \"inference\"\n");
        }
    }
    let spec = FlowSpec::from_value(serde_json::json!({
        "lore_flow": 1, "dsl": blocks + &lines, "columns_v1": true,
        "frame": [PAGE, PAGE * 9.0 / 16.0], "page": {"width_pt": PAGE, "ratio": [16, 9]},
    }))
    .unwrap();
    let (fig, g) = render(&spec, &cat, None, &NoMath, spec.frame_rect(), 2).unwrap();
    let pt = lore_flow::fit::measured(&spec, &fig, PAGE).0;
    (g, fig, pt)
}

#[test]
fn a_landscape_page_prints_text_of_seven_points_and_equal_shapes() {
    for (models, tests) in [(1, 1), (2, 1), (3, 1)] {
        let (g, fig, pt) = study(models, tests);
        assert!(pt >= 7.0, "{models} models: {pt:.2} pt");
        let size = |id: &str| {
            let a = fig.layout.nodes[g.node_index(id).unwrap()].art;
            (a.w, a.h)
        };
        for m in 1..models {
            for kind in ["m", "p"] {
                let (a, b) = (size(&format!("{kind}0")), size(&format!("{kind}{m}")));
                assert!((a.0 - b.0).abs() < 0.1 && (a.1 - b.1).abs() < 0.1, "{kind}{m}: {a:?} {b:?}");
            }
        }
        // a picture never outweighs a model
        assert!(size("t0").1 <= size("m0").1 * 1.15, "{:?} {:?}", size("t0"), size("m0"));
    }
}

#[test]
fn compared_paths_stand_on_bands_and_a_single_model_does_not() {
    assert!(study(1, 1).1.layout.regions.is_empty());
    let (g, fig, _) = study(3, 2);
    assert_eq!(fig.layout.regions.len(), 3);
    for (m, band) in fig.layout.regions.iter().enumerate() {
        for id in [format!("m{m}"), format!("p{m}")] {
            assert!(band.rect.contains(&fig.layout.nodes[g.node_index(&id).unwrap()].rect), "{id}");
        }
        assert!(fig.layout.regions[m + 1..].iter().all(|b| !b.rect.overlaps(&band.rect)), "band {m} meets another");
    }
}

#[test]
fn a_line_that_only_passes_a_path_runs_beneath_its_band_and_stays_seen() {
    let (g, fig, _) = study(3, 1);
    let place = |name: &str| fig.objects().iter().position(|o| o.name == name).unwrap_or_else(|| panic!("{name}"));
    // the shared set reaches the third model past the second one's path
    let passing = place("flow:workflow/edge:t1-m2");
    let band = place("flow:workflow/region:path-m1");
    assert!(passing < band, "the line lies over the band it only passes");
    let r = fig.routes.iter().find(|r| g.edges[r.edge].from == "t1" && g.edges[r.edge].to == "m2").unwrap();
    let rect = &fig.layout.regions[1].rect;
    assert!(r.points.windows(2).any(|w| w[0].0 == w[1].0 && w[0].1.min(w[1].1) < rect.y && w[0].1.max(w[1].1) > rect.bottom()), "it does pass");
    let Some(shape) = fig.objects()[band].kind.sp() else { panic!("a band is a plain shape") };
    assert!(matches!(shape.fill, Paint::Solid { alpha, .. } if alpha < 0.8), "{:?}", shape.fill);
    // the path's own line lies over its band
    assert!(place("flow:workflow/edge:m1-p1") > band);
}
