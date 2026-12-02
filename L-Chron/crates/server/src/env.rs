//! Progress rows live in `lore_chron::rows` (shared with the other apps); what stays here is the
//! one presentation rule only the project cards use.

pub use lore_chron::rows::{ProgressRow, StoreEnv, is_behind, is_due, rows, rows_of};
use lore_chron::types::DeadlineState;

/// The three rows a project card shows: urgent first (overdue, behind, on track, none), then
/// the nearest deadline; finished ones only when nothing else is left.
pub fn top(rows: &[ProgressRow], n: usize) -> Vec<ProgressRow> {
    let urgency = |r: &ProgressRow| match r.value.state {
        Some(DeadlineState::Overdue) => 0,
        Some(DeadlineState::Behind) => 1,
        Some(DeadlineState::OnTrack) => 2,
        None => 3,
        Some(DeadlineState::Done) => 4,
    };
    let mut open: Vec<&ProgressRow> = rows.iter().filter(|r| r.value.pct < 100.0 && r.value.state != Some(DeadlineState::Done)).collect();
    open.sort_by_key(|r| (urgency(r), r.value.due.is_none(), r.value.due));
    let mut out: Vec<ProgressRow> = open.into_iter().take(n).cloned().collect();
    if out.len() < n {
        out.extend(rows.iter().filter(|r| r.value.pct >= 100.0 || r.value.state == Some(DeadlineState::Done)).take(n - out.len()).cloned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_chron::types::ProgressValue;

    #[test]
    fn top_prefers_urgent_rows() {
        let row = |id: &str, pct: f64, st: Option<DeadlineState>| ProgressRow {
            milestone: id.into(),
            title: id.into(),
            parent: None,
            value: ProgressValue { pct, detail: String::new(), state: st, due: None, known: true },
        };
        let rows = vec![row("a", 100.0, Some(DeadlineState::Done)), row("b", 10.0, None), row("c", 5.0, Some(DeadlineState::Overdue)), row("d", 5.0, Some(DeadlineState::Behind))];
        let ids: Vec<String> = top(&rows, 3).into_iter().map(|r| r.milestone).collect();
        assert_eq!(ids, ["c", "d", "b"]);
    }
}
