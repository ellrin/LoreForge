//! A saved draft can predate the current plot review. Resolve direct
//! references at placement time, preserving the source discussion and
//! already inserted artwork. Never guess the evidence by similar captions.
use pc_core::draft::session::Session;
use std::path::Path;

fn reference(text: &str, from: &str, to: &str) -> String {
    let mut result = text.to_owned();
    for (figure, table) in [
        ("Fig.", "Table"),
        ("Figure", "Table"),
        ("figure", "table"),
        ("圖", "表"),
    ] {
        for gap in ["~", " ", ""] {
            let old = format!("{figure}{gap}\\ref{{{from}}}");
            let new = format!("{table}{gap}\\ref{{{to}}}");
            // A subfigure has its own reference semantics.
            let source = result;
            result = String::with_capacity(source.len());
            let mut start = 0;
            for (idx, _) in source.match_indices(&old) {
                if figure.is_ascii() && source[..idx].ends_with(|c: char| c.is_ascii_alphabetic()) {
                    continue;
                }
                result.push_str(&source[start..idx]);
                result.push_str(&new);
                start = idx + old.len();
            }
            result.push_str(&source[start..]);
        }
    }
    result
}

pub(super) fn resolve(
    dir: &Path,
    journal: Option<&str>,
    sess: &Session,
    existing: &str,
    paragraphs: &mut [String],
    floats: &mut Vec<String>,
) -> Result<(), String> {
    for plot in sess
        .figures
        .iter()
        .flat_map(|p| &p.items)
        .filter(|p| p.plot_review.is_some() && p.tool == "plot")
    {
        let label = &plot.label;
        let citation = format!("\\ref{{{label}}}");
        if label.is_empty()
            || existing.contains(&format!("\\label{{{label}}}"))
            || !paragraphs.iter().any(|p| p.contains(&citation))
        {
            continue;
        }
        let error = || format!("圖 {label} 目前不適合作圖。請在骨架確認引用的結果表或調整引文。");
        if sess.skeleton.as_ref().is_some_and(|s| {
            s.inventory_set
                && s.inventory
                    .iter()
                    .any(|i| !i.keep && i.by_author && i.label == *label)
        }) {
            return Err(error());
        }
        let mut evidence = sess.tables.iter().filter(|t| {
            !t.id.is_empty()
                && plot
                    .evidence
                    .iter()
                    .any(|id| id.trim().eq_ignore_ascii_case(&t.id))
        });
        let table = evidence.next().ok_or_else(error)?;
        if evidence.next().is_some()
            || !table
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(error());
        }
        let prior = sess.figures.iter().flat_map(|p| p.kept()).find(|item| {
            item.kind == "table"
                && item
                    .evidence
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&table.id))
                && existing.contains(&format!("\\label{{{}}}", item.label))
        });
        let target = prior
            .map(|p| p.label.clone())
            .unwrap_or_else(|| format!("tab:source-{}", table.id));
        let marker = format!("\\label{{{target}}}");
        let replacement: Vec<_> = paragraphs
            .iter()
            .map(|p| reference(p, label, &target))
            .collect();
        if replacement.iter().any(|p| p.contains(&citation)) {
            return Err(error());
        }
        if !existing.contains(&marker) && !floats.iter().any(|f| f.contains(&marker)) {
            let block = super::autofloats::render_planned_table(
                dir,
                journal,
                sess,
                &target,
                &table.caption,
                std::slice::from_ref(&table.id),
            )
            .ok_or_else(error)?;
            floats.push(block);
        }
        paragraphs.clone_from_slice(&replacement);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::draft::figures::{FigurePlan, PlannedFloat};

    #[test]
    fn old_references_only_move_with_unambiguous_source_data() {
        assert_eq!(
            reference(r"Subfigure~\ref{a}", "a", "b"),
            r"Subfigure~\ref{a}"
        );
        let mut sess = Session::default();
        let item = PlannedFloat {
            label: "fig:pair".into(),
            tool: "plot".into(),
            evidence: vec!["R1".into()],
            plot_review: Some("sparse".into()),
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
        resolve(
            dir,
            None,
            &sess,
            r"\label{fig:pair}",
            &mut text,
            &mut floats,
        )
        .unwrap();
        assert_eq!(text, original);
        assert!(resolve(dir, None, &sess, "", &mut text, &mut floats).is_err());
        assert_eq!(text, original);
        let mut data = pc_core::draft::session::ResultTable::default();
        data.id = "R1".into();
        sess.tables.push(data);
        resolve(
            dir,
            None,
            &sess,
            r"\label{tab:source-R1}",
            &mut text,
            &mut floats,
        )
        .unwrap();
        assert_eq!(
            text[0],
            r"Table~\ref{tab:source-R1} compares A and B with Figure \ref{fig:paired}."
        );
        assert!(floats.is_empty());
        assert!(sess.figures.unwrap().items[0].plot_review.is_some());
    }
}
