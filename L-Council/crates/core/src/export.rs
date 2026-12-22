//! Package M: the minutes of a meeting as Markdown (`GET /api/meetings/{id}/minutes.md`).
//!
//! Frozen: the signature below.
//!
//! The document is for the author: Traditional Chinese, short, what the scribe noted and not the
//! whole transcript. Text that came out of the meeting is content and is never rewritten; the only
//! thing done to it is to keep it from starting a heading, a list, a quote, a rule or a code
//! fence by accident (a backslash before the first mark), and to keep it in the place it belongs:
//! a list item is one line, a quoted text keeps its lines inside the quote.

use crate::types::*;
use chrono::{DateTime, FixedOffset, Local, Offset, TimeZone, Utc};

/// What opens an item of the scribe's closing block (「【整理】結論：…」), written when the author
/// asked to wrap up. In the minutes of a meeting without a document the last run of such items is
/// what the meeting concluded, decided, left to do and left open ([`talk_markdown`]).
pub const CLOSING_MARK: &str = "【整理】";

/// The offset east of UTC that the author's clock has at a moment.
pub type Zone<'a> = &'a dyn Fn(&DateTime<Utc>) -> FixedOffset;

/// This machine's zone (daylight saving included, for the moment asked about).
fn machine_zone(t: &DateTime<Utc>) -> FixedOffset {
    Local.offset_from_utc_datetime(&t.naive_utc()).fix()
}

/// UTC, as the times are stored.
fn utc_zone(_: &DateTime<Utc>) -> FixedOffset {
    FixedOffset::east_opt(0).expect("zero is an offset")
}

/// A quoted utterance of a contradiction is cut to this many characters (then `…`).
const QUOTE_CHARS: usize = 80;

/// The minutes: the topic and purpose, who sat at the table, the scribe's items, the
/// contradictions (which two utterances), the rewrites and what became of them. The times of a
/// meeting without a document are in this machine's time zone; those of a meeting about a paper
/// stay in UTC.
pub fn markdown(view: &MeetingView) -> String {
    markdown_in(view, &machine_zone)
}

/// [`markdown`] with the author's zone given (a test fixes it; the machine's zone is not theirs to know).
pub fn markdown_in(view: &MeetingView, zone: Zone) -> String {
    let m = &view.meeting;
    let mut blocks: Vec<String> = Vec::new();

    let title = if m.topic.title.trim().is_empty() { &m.topic.doc } else { &m.topic.title };
    blocks.push(format!("# 會議記錄：{}", one_line(title)));
    let paper_zone: Zone = &utc_zone;
    let when = stamp(&m.created, "%Y-%m-%d %H:%M", if m.has_document() { paper_zone } else { zone });
    if !when.is_empty() {
        blocks.push(plain(&when));
    }
    if !m.has_document() {
        return talk_markdown(view, blocks, zone);
    }
    let purpose = one_line(&m.purpose);
    if !purpose.is_empty() {
        blocks.push(format!("目的：{purpose}"));
    }

    let seats = m.seats.iter().map(|s| {
        let field = one_line(&s.field);
        if field.is_empty() {
            item(&s.role.name)
        } else {
            item(&format!("{}（{field}）", s.role.name))
        }
    });
    section(&mut blocks, "與會者", seats.collect(), "\n");

    let items = view.minutes.items.iter().map(|i| {
        let at = stamp(&i.at, "%H:%M", paper_zone);
        item(&if at.is_empty() { i.text.clone() } else { format!("{at} {}", i.text) })
    });
    section(&mut blocks, "記錄", items.collect(), "\n");

    let contradictions = view.minutes.contradictions.iter().map(|c| {
        format!("{}\n\n{}\n\n{}", item(&c.note), said(view, c.a), said(view, c.b))
    });
    section(&mut blocks, "前後不一致", contradictions.collect(), "\n\n");

    let rewrites = view.proposals.iter().map(|p| proposal(view, p));
    section(&mut blocks, "改寫", rewrites.collect(), "\n\n");

    let parked = view.parked.iter().map(|p| item(&format!("{}：{}", p.term, parked_state(p.state))));
    section(&mut blocks, "暫存的名詞", parked.collect(), "\n");

    blocks.join("\n\n") + "\n"
}

/// The item opens with [`CLOSING_MARK`]: it is part of the scribe's closing.
pub fn is_closing(i: &MinuteItem) -> bool {
    i.text.trim_start().starts_with(CLOSING_MARK)
}

/// Where the last closing run of `items` is: `(start, end)`, end exclusive; `(0, 0)` when there is none. An item
/// the scribe left unmarked inside the closing that has no label of its own (an 想法, a plain line) does not end the
/// run: it is a plain record wherever it stands, and ending the run there would drop every marked item before it as
/// "an earlier closing".
pub fn closing_run(items: &[MinuteItem]) -> (usize, usize) {
    let end = items.iter().rposition(is_closing).map_or(0, |n| n + 1);
    let plain = |i: &MinuteItem| Label::split(i.text.trim_start().trim_start_matches(CLOSING_MARK)).0 == Label::Record;
    let start = items[..end].iter().rposition(|i| !is_closing(i) && !plain(i)).map_or(0, |n| n + 1);
    (start, end)
}

/// What a labelled item of the minutes says.
#[derive(Debug, PartialEq, Eq)]
pub struct Labelled {
    /// `conclusion`, `decision`, `todo` or `question`.
    pub kind: &'static str,
    /// As the minutes head it: 結論, 決定, 待辦 or 未解.
    pub label: &'static str,
    /// One line, without the [`CLOSING_MARK`] and the label; a 待辦 keeps who (「誰：…」).
    pub text: String,
}

/// An item as its label reads it; `None` for a plain record (想法, no label, nothing after the label).
pub fn labelled(i: &MinuteItem) -> Option<Labelled> {
    let (label, body) = Label::split(i.text.trim_start().trim_start_matches(CLOSING_MARK));
    let kind = match label {
        Label::Concluded => "conclusion",
        Label::Decided => "decision",
        Label::Todo => "todo",
        Label::Open => "question",
        Label::Record => return None,
    };
    Some(Labelled { kind, label: label.heading(), text: one_line(&body) })
}

/// Where the closing at the very end of `items` begins (the last closing run, when nothing follows it); `items.len()`
/// when the minutes do not end with a closing (an unmarked 想法 after its last item is still the closing). What follows the index is the author's wrap-up list: the tidying of old
/// minutes never reads, folds or drops it ([`crate::export`]'s doc: it restates the whole meeting).
pub fn closing_tail(items: &[MinuteItem]) -> usize {
    let (start, end) = closing_run(items);
    // an 想法 or a plain line the scribe left unmarked at the end of the closing belongs to it
    let plain = |i: &MinuteItem| Label::split(i.text.trim_start()).0 == Label::Record;
    // the run starts at its first marked item: the plain lines before it are old minutes
    let first = items[start..end].iter().position(is_closing).map(|n| start + n);
    match first {
        Some(first) if items[end..].iter().all(plain) => first,
        _ => items.len(),
    }
}

/// The minutes of a meeting without a document, after its title and date (`blocks`): the 議題 as
/// the author wrote it, then what he keeps (結論, 決定, 待辦, 未解), then his files, who sat there,
/// and the rest of the record (記錄), the contradictions and the terms parked. There is no 改寫
/// section: nothing was edited. What the scribe kept is grouped by the label that opens each item
/// ([`Label`]).
///
/// The closing block: when the author asked to wrap up, the scribe wrote items opening with
/// [`CLOSING_MARK`]. The last run of such items (items that follow one another) is the closing; it
/// restates the whole meeting up to then, so (1) the groups hold the closing items, then the
/// labelled items written after it; (2) the labelled items written before it (結論, 決定, 待辦,
/// 未解) and the earlier closings are not repeated anywhere; (3) every other item before it (想法 and
/// what has no label) stays under 記錄. Without a closing nothing changes: every item is in its group.
fn talk_markdown(view: &MeetingView, mut blocks: Vec<String>, zone: Zone) -> String {
    let m = &view.meeting;
    let lines: Vec<&str> = m.purpose.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if !lines.is_empty() {
        blocks.push("## 議題".into());
        blocks.push(quote(&lines.join("\n"), ""));
    }

    // the items in the order they were written: where the last closing run is, and what each one is
    let items = &view.minutes.items;
    let closing = |i: &MinuteItem| is_closing(i);
    let (run_start, run_end) = closing_run(items);
    let has_closing = run_end > 0;

    // each group in time order (the sort is stable: what has the same time keeps its place); the
    // closing items come first in their group
    let mut kept: Vec<(Label, &MinuteItem, String, bool)> = Vec::new();
    for (n, i) in items.iter().enumerate() {
        let in_run = has_closing && (run_start..run_end).contains(&n);
        let text = if closing(i) { i.text.trim_start().trim_start_matches(CLOSING_MARK) } else { i.text.as_str() };
        let (label, body) = Label::split(text);
        if closing(i) && !in_run {
            continue; // an earlier closing: the last one restates it
        }
        if has_closing && n < run_start && label != Label::Record {
            continue; // written before the closing, which restates it
        }
        // an item with no label of its own (想法 too) is a plain record, whole
        kept.push((label, i, body, in_run));
    }
    kept.sort_by_key(|(_, i, _, in_run)| (!*in_run, chrono::DateTime::parse_from_rfc3339(i.at.trim()).ok().map(|t| t.timestamp_millis())));
    // 結論, 決定, 待辦, 未解: what he keeps
    for label in Label::ALL.into_iter().filter(|l| *l != Label::Record) {
        let list = kept.iter().filter(|(l, ..)| *l == label).map(|(_, i, text, _)| timed(i, text, zone));
        section(&mut blocks, label.heading(), list.collect(), "\n");
    }

    let files = m.contents.iter().map(|c| {
        let pages = if c.pages > 0 { format!("（{} 頁）", c.pages) } else { String::new() };
        let note = one_line(&c.note);
        let note = if note.is_empty() { String::new() } else { format!("：{note}") };
        item(&format!("{}{pages}{note}", one_line(&c.title)))
    });
    section(&mut blocks, "資料", files.collect(), "\n");

    let seats = m.seats.iter().map(|s| {
        let field = one_line(&s.field);
        if field.is_empty() {
            item(&s.role.name)
        } else {
            item(&format!("{}（{field}）", s.role.name))
        }
    });
    section(&mut blocks, "與會者", seats.collect(), "\n");

    // the rest, in time order
    let mut rest: Vec<&(Label, &MinuteItem, String, bool)> = kept.iter().filter(|(l, ..)| *l == Label::Record).collect();
    rest.sort_by_key(|(_, i, ..)| chrono::DateTime::parse_from_rfc3339(i.at.trim()).ok().map(|t| t.timestamp_millis()));
    section(&mut blocks, Label::Record.heading(), rest.iter().map(|(_, i, text, _)| timed(i, text, zone)).collect(), "\n");

    let contradictions = view.minutes.contradictions.iter().map(|c| format!("{}\n\n{}\n\n{}", item(&c.note), said(view, c.a), said(view, c.b)));
    section(&mut blocks, "前後不一致", contradictions.collect(), "\n\n");

    let parked = view.parked.iter().map(|p| item(&format!("{}：{}", p.term, parked_state(p.state))));
    section(&mut blocks, "暫存的名詞", parked.collect(), "\n");

    blocks.join("\n\n") + "\n"
}

/// A list item of the minutes: its time in the author's zone, then its text.
fn timed(i: &MinuteItem, text: &str, zone: Zone) -> String {
    let at = stamp(&i.at, "%H:%M", zone);
    item(&if at.is_empty() { text.to_string() } else { format!("{at} {text}") })
}

/// Which kind of item the scribe of a meeting without a document wrote: the label it opened the
/// item with. An item without one (or with another) is a plain record.
#[derive(Clone, Copy, PartialEq)]
enum Label {
    Concluded,
    Decided,
    Todo,
    Open,
    Record,
}

impl Label {
    /// The sections, in the order they are written.
    const ALL: [Label; 5] = [Label::Concluded, Label::Decided, Label::Todo, Label::Open, Label::Record];

    fn heading(self) -> &'static str {
        match self {
            Label::Concluded => "結論",
            Label::Decided => "決定",
            Label::Todo => "待辦",
            Label::Open => "未解",
            Label::Record => "記錄",
        }
    }

    /// The label of an item and the item without it. 「待辦（誰）：」 keeps who as 「誰：…」;
    /// 「待辦：」 and 「待辦（沒說誰）：」 say nobody. 「想法：」 and every other opening stay in the
    /// record as they are. A label with nothing after it is left as it is, never dropped.
    fn split(text: &str) -> (Label, String) {
        let text = text.trim();
        let plain = || (Label::Record, text.to_string());
        let words = [("結論", Label::Concluded), ("決定", Label::Decided), ("待辦", Label::Todo), ("未解", Label::Open), ("未決", Label::Open)];
        let Some((word, label)) = words.into_iter().find(|(w, _)| text.starts_with(w)) else {
            return plain();
        };
        let mut rest = &text[word.len()..];
        let mut who = String::new();
        if label == Label::Todo
            && let Some(inner) = rest.strip_prefix('（').or_else(|| rest.strip_prefix('('))
            && let Some(end) = inner.find(['）', ')'])
        {
            who = inner[..end].trim().to_string();
            let close = inner[end..].chars().next().map_or(0, char::len_utf8);
            rest = &inner[end + close..];
        }
        let rest = rest.trim_start();
        let Some(body) = rest.strip_prefix('：').or_else(|| rest.strip_prefix(':')) else {
            return plain();
        };
        let body = body.trim();
        if body.is_empty() {
            return plain();
        }
        if label == Label::Todo && !who.is_empty() && who != "沒說誰" {
            return (label, format!("{who}：{body}"));
        }
        (label, body.to_string())
    }
}

/// What became of a parked term, as the minutes say it.
fn parked_state(state: ParkedState) -> &'static str {
    match state {
        ParkedState::Waiting => "待處理",
        ParkedState::Drafted => "已有草稿",
        ParkedState::Saved => "已寫入 L-Brain",
    }
}

/// A heading and its items; nothing at all when there are no items.
fn section(blocks: &mut Vec<String>, heading: &str, items: Vec<String>, sep: &str) {
    if !items.is_empty() {
        blocks.push(format!("## {heading}"));
        blocks.push(items.join(sep));
    }
}

/// One rewrite: who, where, what became of it, the paragraph before and after, the problems.
fn proposal(view: &MeetingView, p: &Proposal) -> String {
    let state = match p.state {
        ProposalState::Open => "待決定",
        ProposalState::Applied => "已寫入",
        ProposalState::Rejected => "不要",
        ProposalState::Undone => "已退回",
        ProposalState::Stale => "已過期",
    };
    let who = view.meeting.name_of(&p.seat);
    let mut out = item(&format!("{who}：{} 第 {} 段（{state}）", p.anchor.file, p.anchor.index + 1));
    out += &format!("\n\n  原文：\n{}\n\n  改寫：\n{}", quote(&p.before, "  "), quote(&p.after, "  "));
    if !p.ok {
        out += "\n\n  檢查沒過：";
        if p.problems.is_empty() {
            out += "（沒有說明）";
        }
        for problem in &p.problems {
            out += &format!("\n  {}", item(problem));
        }
    }
    out
}

/// A quoted utterance of the log, nested under a list item; a seq that is not in the log says so.
fn said(view: &MeetingView, seq: u64) -> String {
    match view.log.iter().find(|u| u.seq == seq) {
        Some(u) => quote(&format!("{}：{}", one_line(&view.meeting.name_of(&u.seat)), cut(&u.text)), "  "),
        None => quote("（找不到這一則）", "  "),
    }
}

/// The first [`QUOTE_CHARS`] characters of a text, then `…` when there was more.
fn cut(text: &str) -> String {
    if text.chars().count() <= QUOTE_CHARS {
        return text.to_string();
    }
    let head: String = text.chars().take(QUOTE_CHARS).collect();
    format!("{}…", head.trim_end())
}

/// A time of an RFC 3339 stamp (stored in UTC) in the given format, in `zone`; a stamp that does
/// not parse is shown as it is, never dropped; an empty one stays empty.
fn stamp(at: &str, format: &str, zone: Zone) -> String {
    match DateTime::parse_from_rfc3339(at.trim()) {
        Ok(t) => {
            let t = t.with_timezone(&Utc);
            t.with_timezone(&zone(&t)).format(format).to_string()
        }
        Err(_) => one_line(at),
    }
}

/// A list item of one line; the text cannot start anything else behind the bullet.
fn item(text: &str) -> String {
    format!("- {}", plain(text))
}

/// A paragraph of one line that cannot turn into another kind of block.
fn plain(text: &str) -> String {
    escape_block_start(&one_line(text))
}

/// A quote, indented by `indent`: its lines stay inside the quote and none of them can turn into
/// a heading, a list or another block there. An empty text is an empty quote.
fn quote(text: &str, indent: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = text.trim().lines().map(|l| escape_block_start(l.trim())).collect();
    let lines = if lines.is_empty() { vec![String::new()] } else { lines };
    let line = |l: &String| if l.is_empty() { format!("{indent}>") } else { format!("{indent}> {l}") };
    lines.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// The lines of a text joined by one space each, without empty lines.
fn one_line(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A backslash before the first mark of a (trimmed) line when it would start a heading, a quote,
/// a list item, a rule, a code fence or an HTML block.
fn escape_block_start(line: &str) -> String {
    let Some(first) = line.chars().next() else { return String::new() };
    let rest = &line[first.len_utf8()..];
    let blank_or_end = |s: &str| s.is_empty() || s.starts_with([' ', '\t']);
    let uniform = || line.chars().all(|c| c == first || c == ' ');
    let escape = match first {
        '#' => {
            let hashes = line.chars().take_while(|&c| c == '#').count();
            hashes <= 6 && blank_or_end(&line[hashes..])
        }
        '>' | '<' => true,
        '-' | '+' | '*' => blank_or_end(rest) || uniform(),
        '_' | '=' => uniform(),
        '`' | '~' => line.starts_with(&first.to_string().repeat(3)),
        _ => false,
    };
    if escape {
        return format!("\\{line}");
    }
    // `1.` or `2)` then a space: an ordered list; the backslash goes before the dot.
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let (number, after) = line.split_at(digits);
        if let Some(mark) = after.chars().next().filter(|c| matches!(c, '.' | ')')) {
            if blank_or_end(&after[1..]) {
                return format!("{number}\\{mark}{}", &after[1..]);
            }
        }
    }
    line.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    /// A meeting with nothing in it but its seats.
    fn bare(m: Meeting) -> MeetingView {
        MeetingView {
            meeting: m,
            log: vec![],
            turn: None,
            hands: vec![],
            statuses: vec![],
            screen: Screen::default(),
            parked: vec![],
            proposals: vec![],
            minutes: Minutes::default(),
            view: None,
            last_event: 0,
            warnings: vec![],
        }
    }

    /// Three seats of the sample meeting: the scribe, one expert with a field, echo.
    fn small_meeting() -> Meeting {
        let m = sample::meeting();
        let pick: Vec<Seat> = ["scribe", "expert-1", "echo"].iter().filter_map(|id| m.seat(id).cloned()).collect();
        Meeting { seats: pick, ..m }
    }

    fn minute(at: &str, text: &str) -> MinuteItem {
        MinuteItem { at: at.into(), text: text.into(), refs: vec![] }
    }

    fn say(seq: u64, seat: &str, text: &str) -> Utterance {
        Utterance { seq, seat: seat.into(), at: "2026-12-05T09:01:00Z".into(), kind: UtteranceKind::Say, text: text.into(), to: None, about: None }
    }

    #[test]
    fn a_small_meeting_exports_to_exactly_this() {
        let mut v = bare(small_meeting());
        v.minutes.items = vec![minute("2026-12-05T09:01:30Z", "作者要先確認樣本涵蓋幾條街。"), minute("2026-12-05T09:14:05Z", "微氣候專家提醒蒸散量要看土壤水分。")];
        let expected = "\
# 會議記錄：行道樹對街道氣溫的影響

2026-12-05 09:00

目的：投稿前把論點與用詞再檢查一次

## 與會者

- 書記
- 微氣候（都市微氣候）
- echo

## 記錄

- 09:01 作者要先確認樣本涵蓋幾條街。
- 09:14 微氣候專家提醒蒸散量要看土壤水分。
";
        assert_eq!(markdown(&v), expected);
    }

    #[test]
    fn the_title_falls_back_to_the_document_and_an_empty_purpose_is_left_out() {
        let mut m = small_meeting();
        m.topic.title = "  ".into();
        m.purpose = String::new();
        m.seats.clear();
        let text = markdown(&bare(m));
        assert_eq!(text, "# 會議記錄：street-trees\n\n2026-12-05 09:00\n");
    }

    #[test]
    fn every_item_contradiction_rewrite_and_term_of_the_sample_is_there() {
        let v = sample::view();
        let text = markdown(&v);
        assert!(text.starts_with("# 會議記錄：行道樹對街道氣溫的影響\n\n2026-12-05 09:00\n\n目的：投稿前把論點與用詞再檢查一次\n\n## 與會者\n\n"), "{text}");
        for s in &v.meeting.seats {
            assert!(text.contains(&format!("\n- {}", s.role.name)), "{}", s.id);
        }
        assert!(text.contains("- 微氣候（都市微氣候）\n- 植物（植物生理）\n- 設計（都市設計）\n- 使用者\n- echo\n"));
        // the scribe's items, each with the time of its `at`
        assert_eq!(v.minutes.items.len(), 5);
        for i in &v.minutes.items {
            assert!(text.contains(&format!("\n- {} {}\n", &i.at[11..16], i.text)), "{}", i.text);
        }
        // the contradiction: its note and the two utterances it names, cut to 80 characters
        assert_eq!(v.minutes.contradictions.len(), 1);
        let c = &v.minutes.contradictions[0];
        assert!(text.contains(&format!("## 前後不一致\n\n- {}\n\n", c.note)));
        for seq in [c.a, c.b] {
            let u = v.log.iter().find(|u| u.seq == seq).unwrap();
            assert!(u.text.chars().count() > 80, "the sample must have a long one");
            let head: String = u.text.chars().take(80).collect();
            assert!(text.contains(&format!("  > {}：{head}…\n", v.meeting.name_of(&u.seat))), "{seq}");
            assert!(!text.contains(&u.text));
        }
        // the rewrite: who, where, what became of it, before and after, no problems
        let p = &v.proposals[0];
        assert!(text.contains("## 改寫\n\n- echo：intro.tex 第 2 段（待決定）\n\n  原文：\n"), "{text}");
        assert!(text.contains(&format!("  原文：\n  > {}\n\n  改寫：\n  > {}\n", p.before, p.after)));
        assert!(!text.contains("檢查沒過"));
        // the parked terms and their states
        assert!(text.contains("## 暫存的名詞\n\n- 葉面積指數：待處理\n- 反照率：已有草稿\n- 高寬比：已寫入 L-Brain\n"), "{text}");
        // order of the sections
        let at: Vec<usize> = ["## 與會者", "## 記錄", "## 前後不一致", "## 改寫", "## 暫存的名詞"].iter().map(|h| text.find(h).unwrap()).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
    }

    #[test]
    fn a_proposal_tells_what_became_of_it_and_a_failed_one_lists_its_problems() {
        let mut v = bare(small_meeting());
        let base = sample::proposal();
        let with = |state, ok, problems: Vec<&str>| Proposal { state, ok, problems: problems.into_iter().map(String::from).collect(), before: "舊的一段".into(), after: "新的一段".into(), ..base.clone() };
        v.proposals = vec![
            with(ProposalState::Applied, true, vec![]),
            with(ProposalState::Rejected, true, vec![]),
            with(ProposalState::Undone, true, vec![]),
            with(ProposalState::Stale, true, vec![]),
            with(ProposalState::Open, false, vec!["對照表缺了 \\ref{tab:a}", "- 用了全形冒號"]),
            with(ProposalState::Open, false, vec![]),
        ];
        let text = markdown(&v);
        for state in ["已寫入", "不要", "已退回", "已過期", "待決定"] {
            assert!(text.contains(&format!("- echo：intro.tex 第 2 段（{state}）\n")), "{state}");
        }
        assert!(text.contains("  改寫：\n  > 新的一段\n\n  檢查沒過：\n  - 對照表缺了 \\ref{tab:a}\n  - \\- 用了全形冒號\n\n- echo："), "{text}");
        assert!(text.contains("  檢查沒過：（沒有說明）\n"), "{text}");
        assert_eq!(text.matches("檢查沒過").count(), 2);
    }

    #[test]
    fn a_contradiction_without_its_utterance_says_so() {
        let mut v = bare(small_meeting());
        v.log = vec![say(7, "expert-1", "樣本涵蓋五條街。")];
        v.minutes.contradictions = vec![Contradiction { a: 7, b: 99, note: "前後說法不同。".into() }, Contradiction { a: 98, b: 99, note: "兩邊都不見了。".into() }];
        let text = markdown(&v);
        let expected = "\
## 前後不一致

- 前後說法不同。

  > 微氣候：樣本涵蓋五條街。

  > （找不到這一則）

- 兩邊都不見了。

  > （找不到這一則）

  > （找不到這一則）
";
        assert!(text.ends_with(expected), "{text}");
    }

    #[test]
    fn a_long_utterance_is_cut_at_eighty_characters_and_a_short_one_is_whole() {
        let mut v = bare(small_meeting());
        let long = "字".repeat(81);
        let exact = "數".repeat(80);
        v.log = vec![say(1, "author", &long), say(2, "echo", &exact)];
        v.minutes.contradictions = vec![Contradiction { a: 1, b: 2, note: "n".into() }];
        let text = markdown(&v);
        assert!(text.contains(&format!("  > 作者：{}…\n", "字".repeat(80))), "{text}");
        assert!(text.contains(&format!("  > echo：{exact}\n")));
        assert!(!text.contains(&format!("{exact}…")));
    }

    #[test]
    fn an_empty_meeting_has_only_its_header_and_seats() {
        let text = markdown(&bare(small_meeting()));
        assert_eq!(text, "# 會議記錄：行道樹對街道氣溫的影響\n\n2026-12-05 09:00\n\n目的：投稿前把論點與用詞再檢查一次\n\n## 與會者\n\n- 書記\n- 微氣候（都市微氣候）\n- echo\n");
        for heading in ["## 記錄", "## 前後不一致", "## 改寫", "## 暫存的名詞"] {
            assert!(!text.contains(heading), "{heading}");
        }
    }

    #[test]
    fn content_cannot_break_the_structure() {
        let mut v = bare(small_meeting());
        v.log = vec![
            say(1, "author", "# 假的標題\n- 假的清單\n\n1. 假的編號\n---\n第四行\n```\n> 假的引用"),
            say(2, "expert-1", "- 一個開頭是橫線的發言"),
        ];
        v.minutes.items = vec![minute("2026-12-05T09:02:00Z", "# 記錄裡的\n- 兩行"), minute("", "# 沒有時間的一項")];
        v.minutes.contradictions = vec![Contradiction { a: 1, b: 2, note: "## 備註\n* 第二行".into() }];
        v.parked = vec![Parked { term: "# 名詞\n- 第二行".into(), context: String::new(), seq: 1, state: ParkedState::Waiting, draft: None }];
        v.proposals = vec![Proposal { before: "# 原文\n- 一\n\n二".into(), after: "+ 改寫\n===".into(), ..sample::proposal() }];
        let text = markdown(&v);
        let expected = "\
## 記錄

- 09:02 # 記錄裡的 - 兩行
- \\# 沒有時間的一項

## 前後不一致

- \\## 備註 * 第二行

  > 作者：# 假的標題
  > \\- 假的清單
  >
  > 1\\. 假的編號
  > \\---
  > 第四行
  > \\```
  > \\> 假的引用

  > 微氣候：- 一個開頭是橫線的發言

## 改寫

- echo：intro.tex 第 2 段（待決定）

  原文：
  > \\# 原文
  > \\- 一
  >
  > 二

  改寫：
  > \\+ 改寫
  > \\===

## 暫存的名詞

- \\# 名詞 - 第二行：待處理
";
        assert!(text.ends_with(expected), "{text}");
        // no line of the document, behind any bullet or quote mark, starts a block of its own
        let headings: Vec<&str> = text.lines().filter(|l| l.starts_with('#')).collect();
        assert_eq!(headings, ["# 會議記錄：行道樹對街道氣溫的影響", "## 與會者", "## 記錄", "## 前後不一致", "## 改寫", "## 暫存的名詞"]);
    }

    #[test]
    fn escaping_touches_only_what_would_start_a_block() {
        for same in ["普通的一行", "#沒有空格的井號", "#######七個井號 不是標題", "-3 度", "1.5 倍", "12 條街", "*強調*的字", "**粗體**的字", "`code` 在行中", "``兩個`` 不是圍欄", "_底線_", "=1", "10)"] {
            let want = if same == "10)" { "10\\)" } else { same };
            assert_eq!(escape_block_start(same), want, "{same}");
        }
        for (text, out) in [("# 標題", "\\# 標題"), ("######  六個", "\\######  六個"), ("#", "\\#"), ("> 引用", "\\> 引用"), ("<div>", "\\<div>"), ("- a", "\\- a"), ("-", "\\-"), ("+ a", "\\+ a"), ("* a", "\\* a"), ("***", "\\***"), ("- - -", "\\- - -"), ("___", "\\___"), ("===", "\\==="), ("```rust", "\\```rust"), ("~~~", "\\~~~"), ("1. a", "1\\. a"), ("23) a", "23\\) a")] {
            assert_eq!(escape_block_start(text), out, "{text}");
        }
    }

    #[test]
    fn the_same_view_gives_the_same_text() {
        let v = sample::view();
        let a = markdown(&v);
        assert_eq!(a, markdown(&v));
        assert_eq!(a, markdown(&v.clone()));
        assert!(a.ends_with('\n') && !a.ends_with("\n\n"));
        let empty = markdown(&bare(small_meeting()));
        assert!(empty.ends_with('\n') && !empty.ends_with("\n\n"));
        // no line carries trailing spaces and no blank line comes twice
        assert!(a.lines().all(|l| l == l.trim_end()) && !a.contains("\n\n\n"));
    }

    #[test]
    fn a_time_that_does_not_parse_is_shown_as_it_is() {
        let mut v = bare(small_meeting());
        v.meeting.created = "gestern".into();
        v.minutes.items = vec![minute("kurz nach neun", "還是記下來")];
        let text = markdown(&v);
        assert!(text.contains("\n\ngestern\n\n"), "{text}");
        assert!(text.contains("- kurz nach neun 還是記下來\n"), "{text}");
    }

    /// Two seats of the sample talk, a purpose of two lines with an empty one between, two files.
    fn small_talk() -> Meeting {
        let m = sample::meeting();
        let pick: Vec<Seat> = ["scribe", "expert-1"].iter().filter_map(|id| m.seat(id).cloned()).collect();
        let purpose = "量樹冠和路面溫度的方法差在哪\n\n  想找我們自己資料做得出來的題目  \n";
        let file = |title: &str, pages: usize, note: &str| Content { id: "c1".into(), path: "/x/y".into(), title: title.into(), kind: "pdf".into(), pages, chars: 10, note: note.into() };
        Meeting {
            id: "m0talk".into(),
            topic: Topic::talk("m0talk", purpose),
            purpose: purpose.into(),
            seats: pick,
            created: "2026-12-06T09:00:00Z".into(),
            prep: None,
            scene: "idea".into(),
            contents: vec![file("canopy-review.pdf", 3, ""), file("survey-notes.md", 0, "沒有文字（可能是掃描檔）")],
        }
    }

    /// A fixed zone: the author's clock is `hours` east of UTC.
    fn east(hours: i32) -> impl Fn(&DateTime<Utc>) -> FixedOffset {
        move |_| FixedOffset::east_opt(hours * 3600).expect("an offset")
    }

    #[test]
    fn a_meeting_without_a_document_exports_to_exactly_this() {
        let mut v = bare(small_talk());
        v.minutes.items = vec![
            minute("2026-12-06T09:03:00Z", "結論：先看量法的差別。"),
            minute("2026-12-06T09:05:00Z", "想法：用修剪紀錄當對照。"),
            minute("2026-12-06T09:06:00Z", "待辦（作者）：確認修剪紀錄有沒有日期。"),
            minute("2026-12-06T09:07:00Z", "待辦（沒說誰）：問有沒有固定測站。"),
            minute("2026-12-06T09:08:00Z", "未解：固定測站夠不夠？"),
            minute("2026-12-06T09:09:00Z", "樹籍有三年的紀錄。"),
            minute("2026-12-06T09:10:00Z", "決定：往修剪前後的方向做。"),
            minute("2026-12-06T09:11:00Z", "待辦：整理有溫度資料的街段。"),
            minute("2026-12-06T09:12:00Z", "結論：量法分三種。"),
        ];
        // the author's clock is eight hours ahead of the stored UTC
        let expected = "\
# 會議記錄：量樹冠和路面溫度的方法差在哪

2026-12-06 17:00

## 議題

> 量樹冠和路面溫度的方法差在哪
> 想找我們自己資料做得出來的題目

## 結論

- 17:03 先看量法的差別。
- 17:12 量法分三種。

## 決定

- 17:10 往修剪前後的方向做。

## 待辦

- 17:06 作者：確認修剪紀錄有沒有日期。
- 17:07 問有沒有固定測站。
- 17:11 整理有溫度資料的街段。

## 未解

- 17:08 固定測站夠不夠？

## 資料

- canopy-review.pdf（3 頁）
- survey-notes.md：沒有文字（可能是掃描檔）

## 與會者

- 書記
- 微氣候（都市微氣候）

## 記錄

- 17:05 想法：用修剪紀錄當對照。
- 17:09 樹籍有三年的紀錄。
";
        assert_eq!(markdown_in(&v, &east(8)), expected);
    }

    #[test]
    fn times_are_in_the_authors_time_zone() {
        // the real case: 18:31 UTC is 02:31 the next morning by a clock eight hours ahead
        let mut v = bare(small_talk());
        v.meeting.created = "2026-12-05T18:25:00Z".into();
        v.minutes.items = vec![minute("2026-12-05T18:31:00Z", "結論：先分開量。"), minute("2026-12-05T18:32:10Z", "想法：留一個區。")];
        let text = markdown_in(&v, &east(8));
        assert!(text.contains("\n\n2026-12-06 02:25\n"), "{text}");
        assert!(text.contains("\n## 結論\n\n- 02:31 先分開量。\n"), "{text}");
        assert!(text.contains("\n## 記錄\n\n- 02:32 想法：留一個區。\n"), "{text}");
        // west of UTC the day goes back; a half hour is kept
        let west = |_: &DateTime<Utc>| FixedOffset::west_opt(3 * 3600 + 1800).expect("an offset");
        let text = markdown_in(&v, &west);
        assert!(text.contains("\n\n2026-12-05 14:55\n") && text.contains("- 15:01 先分開量。"), "{text}");
        // UTC is UTC
        assert!(markdown_in(&v, &east(0)).contains("- 18:31 先分開量。"));
        // the offset is asked for the moment of each time (summer time moves the clock)
        let summer = |t: &DateTime<Utc>| FixedOffset::east_opt(if t.format("%m").to_string() == "07" { 7200 } else { 3600 }).expect("an offset");
        v.minutes.items = vec![minute("2026-07-01T10:00:00Z", "結論：夏。"), minute("2026-12-01T20:00:00Z", "結論：冬。")];
        let text = markdown_in(&v, &summer);
        assert!(text.contains("- 12:00 夏。\n- 21:00 冬。"), "{text}");
        // a time that does not parse is shown as it is, in any zone
        v.meeting.created = "gestern".into();
        v.minutes.items = vec![minute("kurz nach neun", "結論：還是記下來")];
        let text = markdown_in(&v, &east(8));
        assert!(text.contains("\n\ngestern\n") && text.contains("- kurz nach neun 還是記下來\n"), "{text}");
        // a meeting about a paper keeps the times as they are stored, whatever the zone
        let mut p = bare(small_meeting());
        p.minutes.items = vec![minute("2026-12-05T09:01:30Z", "作者要先確認樣本涵蓋幾條街。")];
        assert_eq!(markdown_in(&p, &east(8)), markdown_in(&p, &east(0)));
        assert!(markdown_in(&p, &east(8)).contains("2026-12-05 09:00\n") && markdown_in(&p, &east(8)).contains("- 09:01 作者要先確認"));
        // the machine's own zone is used by `markdown`: the same text as with that zone given
        let local = |t: &DateTime<Utc>| Local.offset_from_utc_datetime(&t.naive_utc()).fix();
        assert_eq!(markdown(&v), markdown_in(&v, &local));
    }

    #[test]
    fn the_closing_items_lead_the_minutes() {
        let mut v = bare(small_talk());
        v.minutes.items = vec![
            minute("2026-12-06T09:03:00Z", "結論：先看量法的差別。"),
            minute("2026-12-06T09:04:00Z", "結論：量法分三種。"),
            minute("2026-12-06T09:05:00Z", "想法：用修剪紀錄當對照。"),
            minute("2026-12-06T09:06:00Z", "待辦（作者）：確認修剪紀錄有沒有日期。"),
            minute("2026-12-06T09:07:00Z", "未解：固定測站夠不夠？"),
            minute("2026-12-06T09:08:00Z", "決定：我先做有溫度資料的街段。"),
            minute("2026-12-06T09:09:00Z", "樹籍有三年的紀錄。"),
            // the wrap-up: one run of closing items
            minute("2026-12-06T09:20:00Z", "【整理】結論：量法分三種，先看差別。"),
            minute("2026-12-06T09:20:00Z", "【整理】決定：先做有溫度資料的街段。"),
            minute("2026-12-06T09:20:00Z", "【整理】待辦（作者）：確認修剪紀錄有沒有日期。"),
            minute("2026-12-06T09:20:00Z", "【整理】未解：固定測站夠不夠？"),
            // said after it
            minute("2026-12-06T09:25:00Z", "待辦（搜尋人員）：查固定測站的間距。"),
            minute("2026-12-06T09:26:00Z", "想法：先試兩條街。"),
        ];
        let text = markdown_in(&v, &east(0));
        let expected = "\
# 會議記錄：量樹冠和路面溫度的方法差在哪

2026-12-06 09:00

## 議題

> 量樹冠和路面溫度的方法差在哪
> 想找我們自己資料做得出來的題目

## 結論

- 09:20 量法分三種，先看差別。

## 決定

- 09:20 先做有溫度資料的街段。

## 待辦

- 09:20 作者：確認修剪紀錄有沒有日期。
- 09:25 搜尋人員：查固定測站的間距。

## 未解

- 09:20 固定測站夠不夠？

## 資料

- canopy-review.pdf（3 頁）
- survey-notes.md：沒有文字（可能是掃描檔）

## 與會者

- 書記
- 微氣候（都市微氣候）

## 記錄

- 09:05 想法：用修剪紀錄當對照。
- 09:09 樹籍有三年的紀錄。
- 09:26 想法：先試兩條街。
";
        assert_eq!(text, expected);
        // the labelled items before the closing are not said twice; nothing else is lost
        for gone in ["先看量法的差別。", "量法分三種。\n", "我先做有溫度資料的街段"] {
            assert!(!text.contains(gone), "{gone}");
        }
        assert!(!text.contains(CLOSING_MARK));

        // a second wrap-up replaces the first; the first is not shown beside it
        v.minutes.items.push(minute("2026-12-06T09:40:00Z", "【整理】結論：量法分三種，先試兩條街。"));
        v.minutes.items.push(minute("2026-12-06T09:40:00Z", "【整理】待辦（搜尋人員）：查固定測站的間距。"));
        v.minutes.items.push(minute("2026-12-06T09:40:00Z", "【整理】未解：固定測站夠不夠？"));
        let again = markdown_in(&v, &east(0));
        assert!(again.contains("## 結論\n\n- 09:40 量法分三種，先試兩條街。\n\n"), "{again}");
        assert!(!again.contains("先看差別") && !again.contains("## 決定"), "{again}");
        assert!(again.contains("## 待辦\n\n- 09:40 搜尋人員：查固定測站的間距。\n"), "{again}");

        // without a closing every item is in its group, as before
        v.minutes.items.retain(|i| !i.text.starts_with(CLOSING_MARK));
        let plain = markdown_in(&v, &east(0));
        assert!(plain.contains("## 結論\n\n- 09:03 先看量法的差別。\n- 09:04 量法分三種。\n"), "{plain}");
        assert!(plain.contains("## 決定\n\n- 09:08 我先做有溫度資料的街段。\n"), "{plain}");
    }

    #[test]
    fn a_closing_with_an_unmarked_line_inside_it_is_still_the_whole_closing() {
        // the shape of the unstable-network run: the wrap-up wrote its items with the mark, an 想法 in the middle
        // came without it, and the scribe wrote more after it
        let mut v = bare(small_talk());
        v.minutes.items = vec![
            minute("2026-12-06T09:03:00Z", "結論：先看量法的差別。"),
            minute("2026-12-06T09:04:00Z", "未解：固定測站夠不夠？"),
            minute("2026-12-06T09:20:00Z", "【整理】結論：量法分三種，先看差別。"),
            minute("2026-12-06T09:20:00Z", "想法：用修剪紀錄當對照。"),
            minute("2026-12-06T09:20:00Z", "【整理】待辦（作者）：確認修剪紀錄有沒有日期。"),
            minute("2026-12-06T09:20:00Z", "【整理】未解：固定測站夠不夠？"),
            minute("2026-12-06T09:25:00Z", "待辦（搜尋人員）：查固定測站的間距。"),
        ];
        let text = markdown_in(&v, &east(0));
        // all three marked items are shown (the mark itself is not), the idea is a plain record, the later line is kept,
        // and what was written before the closing is not said twice
        assert!(text.contains("## 結論\n\n- 09:20 量法分三種，先看差別。\n"), "{text}");
        assert!(text.contains("## 待辦\n\n- 09:20 作者：確認修剪紀錄有沒有日期。\n- 09:25 搜尋人員：查固定測站的間距。\n"), "{text}");
        assert!(text.contains("## 未解\n\n- 09:20 固定測站夠不夠？\n\n"), "{text}");
        assert!(text.contains("## 記錄\n\n- 09:20 想法：用修剪紀錄當對照。\n"), "{text}");
        assert!(!text.contains(CLOSING_MARK) && !text.contains("先看量法的差別。") && !text.contains("09:04"), "{text}");
        // an unmarked LABELLED line between marked ones does end the run (the scribe's own code marks every labelled
        // item of a closing, so this is only an old record): what is before it is the earlier closing, as it always was
        v.minutes.items[3] = minute("2026-12-06T09:20:00Z", "結論：另一條。");
        let broken = markdown_in(&v, &east(0));
        assert!(broken.contains("- 09:20 作者：確認修剪紀錄有沒有日期。") && !broken.contains("量法分三種"), "{broken}");
    }

    #[test]
    fn the_closing_at_the_end_is_found_for_the_tidying() {
        let items = |texts: &[&str]| texts.iter().map(|t| minute("2026-12-06T09:00:00Z", t)).collect::<Vec<_>>();
        // old minutes, then the closing run (an unmarked 想法 inside it and at its end belong to it)
        let a = items(&["結論：甲。", "舊的一行沒有標籤。", "【整理】結論：乙。", "想法：丙。", "【整理】未解：丁。", "想法：戊。"]);
        assert_eq!(closing_tail(&a), 2, "the plain line before the first marked item is old minutes");
        // something labelled after it: the closing is no longer the end
        let b = items(&["【整理】結論：乙。", "待辦（作者）：後來說的。"]);
        assert_eq!(closing_tail(&b), 2);
        // no closing
        assert_eq!(closing_tail(&items(&["結論：甲。", "想法：乙。"])), 2);
        assert_eq!(closing_tail(&[]), 0);
        // the whole minutes are a closing
        assert_eq!(closing_tail(&items(&["【整理】結論：乙。", "【整理】未解：丁。"])), 0);
    }

    #[test]
    fn the_minutes_of_the_sample_talk_group_its_conclusions_things_to_do_and_open_questions() {
        let v = sample::talk_view();
        let text = markdown_in(&v, &east(0));
        assert!(text.starts_with("# 會議記錄：這十份裡面，樹冠覆蓋率和路面溫度的關係大家量法都不一樣，我想找出"), "{text}");
        assert!(text.contains("\n## 議題\n\n> 這十份裡面"), "{text}");
        assert!(!text.contains("目的："));
        assert_eq!(v.meeting.contents.len(), 10);
        let files = text.split("## 資料\n\n").nth(1).unwrap().split("\n\n## ").next().unwrap();
        assert_eq!(files.lines().count(), 10, "{files}");
        for c in &v.meeting.contents {
            assert!(files.contains(&c.title), "{}", c.title);
        }
        assert!(!text.contains("/Users/"), "a path is never in the minutes");
        assert!(text.contains("（41 頁）") && text.contains("沒有文字（可能是掃描檔）"));
        assert!(text.contains("\n## 結論\n\n- 09:16 題目往「修剪前後的樹冠變化與同一街段的路面溫度」做。\n"), "{text}");
        assert!(text.contains("\n## 待辦\n\n- 09:16 作者：確認修剪紀錄有沒有日期與修剪量；確認哪些街段有溫度資料。\n"), "{text}");
        assert!(text.contains("\n## 未解\n\n- 09:16 溫度用手持量還是固定測站，還沒談。\n"), "{text}");
        // the label is gone from the items, the unlabelled ones stay in the record
        for gone in ["結論：", "待辦（", "未決："] {
            assert!(!text.contains(&format!("- 09:16 {gone}")), "{gone}");
        }
        assert!(text.contains("\n## 記錄\n\n- 09:04 十份的量法分三種"), "{text}");
        assert!(!text.contains("## 改寫"));
        let at: Vec<usize> = ["## 議題", "## 結論", "## 待辦", "## 未解", "## 資料", "## 與會者", "## 記錄", "## 暫存的名詞"].iter().map(|h| text.find(h).unwrap_or_else(|| panic!("{h}"))).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
    }

    #[test]
    fn a_file_title_cannot_break_the_structure() {
        let mut m = small_talk();
        m.contents[0].title = "# 第一章\n## 偷來的標題".into();
        m.contents[1].title = "- 假的清單".into();
        m.purpose = "# 不是標題\n- 不是清單\n```\n程式".into();
        let text = markdown_in(&bare(m), &east(0));
        assert!(text.contains("\n- \\# 第一章 ## 偷來的標題（3 頁）\n"), "{text}");
        assert!(text.contains("\n- \\- 假的清單：沒有文字（可能是掃描檔）\n"), "{text}");
        assert!(text.contains("\n> \\# 不是標題\n> \\- 不是清單\n> \\```\n> 程式\n"), "{text}");
        // the headings are the ones of the minutes and nothing else
        let headings: Vec<&str> = text.lines().filter(|l| l.starts_with('#')).collect();
        assert_eq!(headings, ["# 會議記錄：量樹冠和路面溫度的方法差在哪", "## 議題", "## 資料", "## 與會者"]);
    }

    #[test]
    fn a_label_is_split_off_an_item_only_when_it_is_one() {
        for (text, label, body) in [
            ("結論：好", "結論", "好"),
            ("結論:好", "結論", "好"),
            ("待辦（ellrin）：寄出", "待辦", "ellrin：寄出"),
            ("待辦(daidai):寄出", "待辦", "daidai：寄出"),
            ("待辦（沒說誰）：寄出", "待辦", "寄出"),
            ("待辦：寄出", "待辦", "寄出"),
            ("未解：夠不夠", "未解", "夠不夠"),
            ("想法：或許", "記錄", "想法：或許"),
            ("結論", "記錄", "結論"),
            ("結論：", "記錄", "結論："),
            ("結論很清楚。", "記錄", "結論很清楚。"),
        ] {
            let (l, b) = Label::split(text);
            assert_eq!((l.heading(), b.as_str()), (label, body), "{text}");
        }
    }

    #[test]
    fn a_labelled_item_is_given_without_mark_and_label() {
        let got = |t: &str| labelled(&minute("", t)).map(|l| (l.kind, l.label, l.text));
        for (text, kind, label, body) in [
            ("【整理】結論：好", "conclusion", "結論", "好"),
            (" 【整理】 決定:好", "decision", "決定", "好"),
            ("【整理】待辦（daidai）：寫問卷", "todo", "待辦", "daidai：寫問卷"),
            ("待辦(ellrin）:寄出", "todo", "待辦", "ellrin：寄出"),
            ("未決：第一行\n第二行", "question", "未解", "第一行 第二行"),
        ] {
            assert_eq!(got(text), Some((kind, label, body.to_string())), "{text}");
        }
        for plain in ["", "【整理】", "【整理】想法：或許", "結論：", "結論：　 ", "待辦（daidai）：", "閒聊"] {
            assert_eq!(got(plain), None, "{plain}");
        }
    }
}
