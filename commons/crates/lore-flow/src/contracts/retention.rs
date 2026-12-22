//! Contracts specific to a measured composition. Free layouts keep their
//! existing checks and timeline drawings have no graph composition.
use crate::Figure;

pub(super) fn issue(fig: &Figure) -> Option<String> {
    if !fig.composition_applied? {
        return Some("物件已超出原版型的空間或結構。現在顯示自動排版預覽。".into());
    }
    let report = crate::look::check(fig.objects());
    for (hits, reason) in [
        (&report.words_cut, "文字超出邊界"),
        (&report.over_text, "連線穿過文字"),
        (&report.hidden_heads, "箭頭遭遮擋"),
        (&report.loose_ends, "連線端點未接合"),
        (&report.on_line, "兩條獨立路徑重疊"),
        (&report.over_module, "連線蓋過其他模組"),
        (&report.through_open, "連線穿過透明物件"),
    ] {
        if let Some(hit) = hits.first() {
            let name = |s: &str| s.rsplit('/').next().unwrap_or_default().to_string();
            let mut parts = vec![name(&hit.line), name(&hit.other)];
            parts.retain(|s| !s.is_empty());
            parts.dedup();
            return Some(if parts.is_empty() {
                reason.to_string()
            } else {
                format!("{reason}（{}）", parts.join("、"))
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::{
        NoMath,
        contracts::Rules,
        figure::{Catalogue, FlowSpec, render},
    };
    use serde_json::json;

    #[test]
    fn preview_survives_a_reflow_but_delivery_needs_repair_or_explicit_detach() {
        let mut s = FlowSpec {
            dsl: "fig review\npanel p\nx: box \"Input\"\ny: box \"Output\"\nx -> y\nend".into(),
            ..Default::default()
        };
        let cat = Catalogue::builtin();
        let check = |s: &FlowSpec, expected| {
            let (f, g) = render(s, &cat, None, &NoMath, s.frame_rect(), 2).unwrap();
            assert_eq!(f.composition_applied, expected);
            assert!(!f.objects().is_empty());
            let report = Rules::default().inspect(&g, &f, &cat.library, &cat.theme(&s.theme));
            assert_eq!(
                report.composition_issue.is_some(),
                expected == Some(false),
                "{:?}",
                report.issues
            );
            if let Some(reason) = report.composition_issue {
                assert!(report.issues.contains(&reason));
            }
        };
        check(&s, None);
        s.other.insert(
            "composition_v1".into(),
            json!({
                "panels":{"p":[0,0,300,130]},"slots":{"x":[0.25,0.5],"y":[0.75,0.5]}
            }),
        );
        check(&s, Some(true));
        let small = s.dsl.clone();
        s.dsl = small.replace("Input", &"Signal ".repeat(20));
        check(&s, Some(false));
        s.dsl = small;
        check(&s, Some(true));
        s.dsl = s.dsl.replace("\nend", "\nz: box \"New\"\nend");
        check(&s, Some(false));
        s.other.remove("composition_v1");
        check(&s, None);
    }
}
