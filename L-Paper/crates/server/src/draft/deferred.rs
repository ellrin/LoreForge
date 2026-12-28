//! Preserve planned figure references at placement time instead of silently
//! demoting unrendered figures into tables. When a planned plot is still
//! awaiting data or fails `plot_review`, keep its original `\ref{fig:...}`,
//! emit a clean figure stand-in placeholder if none exists yet, and return
//! explicit warnings so nothing is skipped or rewritten behind the author's back.
use pc_core::draft::figures::{self as dfig, FloatReadiness};
use pc_core::draft::session::Session;
use std::path::Path;

pub(super) fn resolve(
    _dir: &Path,
    _journal: Option<&str>,
    sess: &Session,
    existing: &str,
    paragraphs: &mut [String],
    floats: &mut Vec<String>,
) -> Result<Vec<String>, String> {
    let mut warnings = Vec::new();
    for plot in sess.figures.iter().flat_map(|p| &p.items).filter(|p| {
        p.kept()
            && p.tool == "plot"
            && (p.plot_review.is_some() || p.readiness == FloatReadiness::Awaiting)
    }) {
        let label = &plot.label;
        let citation = format!("\\ref{{{label}}}");
        let marker = format!("\\label{{{label}}}");
        if label.is_empty()
            || existing.contains(&marker)
            || !paragraphs.iter().any(|p| p.contains(&citation))
        {
            continue;
        }
        // Never silently rewrite `\ref{fig:...}` to a table reference: preserve the figure
        // placeholder so LaTeX compiles cleanly and warn the author what data is missing.
        if !floats.iter().any(|f| f.contains(&marker)) {
            floats.push(dfig::placeholder(plot));
        }
        let reason = plot
            .plot_review
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("待補實測資料");
        warnings.push(format!("圖 {label} 尚未成圖（{reason}），已保留圖位與引用"));
    }
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::draft::figures::{FigurePlan, PlannedFloat};

    #[test]
    fn unrendered_plot_keeps_figure_reference_and_emits_placeholder_with_warning() {
        let mut sess = Session::default();
        let item = PlannedFloat {
            id: "F2".into(),
            kind: "figure".into(),
            label: "fig:pair".into(),
            title: "配對比較圖".into(),
            caption: "Paired comparison across conditions.".into(),
            tool: "plot".into(),
            evidence: vec!["R1".into()],
            plot_review: Some("缺少可繪製的實測資料".into()),
            ..Default::default()
        };
        sess.figures = Some(FigurePlan {
            items: vec![item],
            ..Default::default()
        });
        let dir = Path::new(".");
        let original =
            vec![r"Fig.~\ref{fig:pair} compares A and B with Figure \ref{fig:paired}.".to_owned()];
        let mut text = original.clone();
        let mut floats = Vec::new();
        // Already present in paper: no duplicate stand-in, no warning
        let w = resolve(dir, None, &sess, r"\label{fig:pair}", &mut text, &mut floats).unwrap();
        assert_eq!(text, original);
        assert!(floats.is_empty());
        assert!(w.is_empty());

        // Not yet in paper: preserve `\ref{fig:pair}` verbatim, emit figure placeholder + warning
        let w = resolve(dir, None, &sess, "", &mut text, &mut floats).unwrap();
        assert_eq!(text, original, "must never silently rewrite figure ref to a table");
        assert_eq!(floats.len(), 1);
        assert!(floats[0].contains(r"\label{fig:pair}") && floats[0].contains(r"\begin{figure}"));
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("fig:pair") && w[0].contains("缺少可繪製的實測資料"));
    }
}
