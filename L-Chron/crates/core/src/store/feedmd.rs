//! `feed/<folder>/<YYYY>-<MM>.md`: `# folder YYYY-MM`, `## YYYY-MM-DD` headings ascending,
//! lines `- HH:MM · title · summary · url`.

use crate::types::FeedItem;
use chrono::{NaiveDate, NaiveTime};

const SEP: &str = " · ";

/// A field must not contain the separator or a line break (they are replaced, not lost).
fn clean(s: &str) -> String {
    let mut s: String = s.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    s = s.trim().to_string();
    while s.contains(SEP) {
        s = s.replace(SEP, " - ");
    }
    if s.starts_with('·') {
        s.replace_range(..'·'.len_utf8(), "-");
    }
    if s.ends_with('·') {
        let n = s.len() - '·'.len_utf8();
        s.replace_range(n.., "-");
    }
    s
}

pub(crate) fn render_line(it: &FeedItem) -> String {
    let t = it.time.map(|t| t.format("%H:%M").to_string()).unwrap_or_else(|| "--:--".into());
    format!("- {t}{SEP}{}{SEP}{}{SEP}{}", clean(&it.title), clean(&it.summary), clean(&it.url))
}

fn parse_line(date: NaiveDate, line: &str) -> Option<FeedItem> {
    let rest = line.strip_prefix("- ")?;
    let mut parts = rest.splitn(4, SEP);
    let t = parts.next()?;
    let time = if t.trim() == "--:--" { None } else { Some(NaiveTime::parse_from_str(t.trim(), "%H:%M").ok()?) };
    let title = parts.next().unwrap_or("").to_string();
    let summary = parts.next().unwrap_or("").to_string();
    let url = parts.next().unwrap_or("").to_string();
    Some(FeedItem { date, time, title, summary, url })
}

pub(crate) fn parse(text: &str) -> Vec<FeedItem> {
    let mut out = Vec::new();
    let mut day: Option<NaiveDate> = None;
    for line in text.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            day = NaiveDate::parse_from_str(h.trim(), "%Y-%m-%d").ok();
        } else if let Some(d) = day
            && let Some(it) = parse_line(d, line)
        {
            out.push(it);
        }
    }
    out
}

fn heading_date(line: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(line.strip_prefix("## ")?.trim(), "%Y-%m-%d").ok()
}

/// Insert `items` (all in one month) into the file text under their day headings, keeping
/// every other line as it was. `text = None` starts a new file.
pub(crate) fn insert(text: Option<&str>, folder: &str, year: i32, month: u32, items: &[FeedItem]) -> String {
    let mut lines: Vec<String> = match text {
        Some(t) => t.lines().map(String::from).collect(),
        None => vec![format!("# {folder} {year:04}-{month:02}")],
    };
    for it in items {
        let head = format!("## {}", it.date.format("%Y-%m-%d"));
        let new_line = render_line(it);
        if let Some(h) = lines.iter().position(|l| l.trim_end() == head) {
            // After the last item line of this day's block.
            let mut end = h + 1;
            let mut last_item = h;
            while end < lines.len() && !lines[end].starts_with("## ") {
                if lines[end].starts_with("- ") {
                    last_item = end;
                }
                end += 1;
            }
            if last_item == h {
                lines.splice(h + 1..h + 1, [String::new(), new_line]);
            } else {
                lines.insert(last_item + 1, new_line);
            }
        } else if let Some(at) = lines.iter().position(|l| heading_date(l).is_some_and(|d| d > it.date)) {
            lines.splice(at..at, [head, String::new(), new_line, String::new()]);
        } else {
            while lines.last().is_some_and(|l| l.is_empty()) {
                lines.pop();
            }
            lines.extend([String::new(), head, String::new(), new_line]);
        }
    }
    let mut s = lines.join("\n");
    s.push('\n');
    s
}
