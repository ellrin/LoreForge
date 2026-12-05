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

/// A quoted utterance of a contradiction is cut to this many characters (then `…`).
const QUOTE_CHARS: usize = 80;

/// The minutes: the topic and purpose, who sat at the table, the scribe's items, the
/// contradictions (which two utterances), the rewrites and what became of them.
pub fn markdown(view: &MeetingView) -> String {
    let m = &view.meeting;
    let mut blocks: Vec<String> = Vec::new();

    let title = if m.topic.title.trim().is_empty() { &m.topic.doc } else { &m.topic.title };
    blocks.push(format!("# 會議記錄：{}", one_line(title)));
    let when = stamp(&m.created, "%Y-%m-%d %H:%M");
    if !when.is_empty() {
        blocks.push(plain(&when));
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
        let at = stamp(&i.at, "%H:%M");
        item(&if at.is_empty() { i.text.clone() } else { format!("{at} {}", i.text) })
    });
    section(&mut blocks, "記錄", items.collect(), "\n");

    let contradictions = view.minutes.contradictions.iter().map(|c| {
        format!("{}\n\n{}\n\n{}", item(&c.note), said(view, c.a), said(view, c.b))
    });
    section(&mut blocks, "前後不一致", contradictions.collect(), "\n\n");

    let rewrites = view.proposals.iter().map(|p| proposal(view, p));
    section(&mut blocks, "改寫", rewrites.collect(), "\n\n");

    let parked = view.parked.iter().map(|p| {
        let state = match p.state {
            ParkedState::Waiting => "待處理",
            ParkedState::Drafted => "已有草稿",
            ParkedState::Saved => "已寫入 L-Brain",
        };
        item(&format!("{}：{state}", p.term))
    });
    section(&mut blocks, "暫存的名詞", parked.collect(), "\n");

    blocks.join("\n\n") + "\n"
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

/// A time of an RFC 3339 stamp in the given format (UTC, as stored); a stamp that does not parse
/// is shown as it is, never dropped; an empty one stays empty.
fn stamp(at: &str, format: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(at.trim()) {
        Ok(t) => t.with_timezone(&chrono::Utc).format(format).to_string(),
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
}
