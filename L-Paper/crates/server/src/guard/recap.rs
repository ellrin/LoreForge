//! Detect one narrow form of redundant prose: a paragraph copying an entire
//! series of decimal results from a table it cites. The author decides the
//! minimum series size in private style/checks.toml. This is a review signal,
//! never a reason to remove a table, alter a number, or infer significance.
use pc_core::draft::session::{Finding, ResultTable, Session};
use std::collections::BTreeSet;
use std::path::Path;

fn threshold(ws: &Path) -> Option<usize> {
    let t = super::checks_raw(ws).parse::<toml::Table>().ok()?;
    let n = t.get("narrative")?.get("series_recap_min")?.as_integer()?;
    usize::try_from(n).ok().filter(|&n| n > 1)
}

// Conservative exact match. Ignore compound cells, intervals, percentages,
// missing markers, integer counts and numeric substrings of other values.
fn decimal(raw: &str) -> Option<&str> {
    let s = raw.trim().trim_start_matches('+');
    let (whole, frac) = s.strip_prefix('-').unwrap_or(s).split_once('.')?;
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    (digits(whole) && digits(frac)).then_some(s)
}

fn enumerates(t: &ResultTable, text: &str, min: usize) -> bool {
    if t.rows.len() < min {
        return false;
    }
    let numbers: BTreeSet<_> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '+' | '-' | '%'))
        .filter_map(|s| decimal(s.trim_end_matches('.')))
        .collect();
    (0..t.columns.len()).any(|col| {
        let series: Option<BTreeSet<_>> = t.rows.iter().map(|row| decimal(row.get(col)?)).collect();
        series.is_some_and(|s| s.len() >= min && s.is_subset(&numbers))
    })
}

fn flagged<'a>(session: &'a Session, text: &str, min: usize) -> Option<&'a str> {
    for f in &session.figures.as_ref()?.items {
        if f.kind != "table"
            || f.label.is_empty()
            || !text.contains(&format!("\\ref{{{}}}", f.label))
        {
            continue;
        }
        if session
            .tables
            .iter()
            .any(|t| !t.id.is_empty() && f.evidence.contains(&t.id) && enumerates(t, text, min))
        {
            return Some(&f.label);
        }
    }
    None
}

pub(crate) fn check(ws: &Path, session: &Session, section: &str, text: &str) -> Option<String> {
    if section != "Results" {
        return None;
    }
    let label = flagged(session, text, threshold(ws)?)?;
    Some(format!(
        "段落列出了表 {label} 的整欄數值。保留表格與引用，正文聚焦能回答研究問題的對照、數值及不確定性，解讀差距與限制。"
    ))
}

pub(crate) fn findings(ws: &Path, session: &Session) -> Vec<Finding> {
    session
        .drafts
        .iter()
        .filter(|d| d.section == "Results")
        .flat_map(|d| &d.paras)
        .filter_map(|p| {
            check(ws, session, "Results", &p.text).map(|why| Finding {
                id: format!("series-{}", p.para),
                kind: "repeat".into(),
                para: p.para.clone(),
                quote: String::new(),
                why,
                ask: String::new(),
                resolved: false,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn series() -> ResultTable {
        ResultTable {
            columns: vec!["Name".into(), "Score".into()],
            rows: ["0.121", "0.492", "-0.367"]
                .iter()
                .map(|x| vec!["k".into(), x.to_string()])
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn whole_column_only() {
        let s = series();
        assert!(enumerates(&s, "0.121, 0.492 and -0.367.", 3));
        assert!(!enumerates(&s, "0.121, 0.492 and -0.367.", 4));
        assert!(!enumerates(&s, "0.1219, 0.492 and -0.367.", 3));
        assert!(!enumerates(&s, "0.121, 0.492 and 0.367.", 3));
        let mut missing = s.clone();
        missing.rows.push(vec!["k".into(), "?".into()]);
        assert!(!enumerates(&missing, "0.121, 0.492 and -0.367.", 3));
    }

    #[test]
    fn requires_citation_and_explicit_source() {
        use pc_core::draft::figures::{FigurePlan, PlannedFloat};
        let mut session = Session::default();
        session.tables.push(ResultTable {
            id: "r".into(),
            ..series()
        });
        let f = PlannedFloat {
            kind: "table".into(),
            label: "tab:x".into(),
            ..Default::default()
        };
        session.figures = Some(FigurePlan {
            items: vec![f],
            ..Default::default()
        });
        let text = r"Table~\ref{tab:x} compares 0.121, 0.492 and -0.367.";
        assert_eq!(flagged(&session, text, 3), None);
        session.figures.as_mut().unwrap().items[0]
            .evidence
            .push("r".into());
        assert_eq!(flagged(&session, text, 3), Some("tab:x"));
        assert_eq!(flagged(&session, &text.replace("tab:x", "tab:y"), 3), None);
        let dir = tempfile::tempdir().unwrap();
        assert!(check(dir.path(), &session, "Results", text).is_none());
        std::fs::create_dir(dir.path().join("style")).unwrap();
        std::fs::write(
            dir.path().join("style/checks.toml"),
            "[narrative]\nseries_recap_min=3\n",
        )
        .unwrap();
        assert!(check(dir.path(), &session, "Results", text).is_some());
        assert!(check(dir.path(), &session, "Methods", text).is_none());
    }
}
