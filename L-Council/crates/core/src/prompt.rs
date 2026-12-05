//! What a seat reads before it writes (frozen in W0): the one place that turns a seat's buffer
//! and the meeting so far into text.
//!
//! The rule everything depends on: **the stream only grows at its end.** Buffer parts and
//! utterances share one counter (`seq`), the stream is all of them in that order, and each item
//! renders to a fixed piece of text. So the stream of turn n is the beginning of the stream of
//! turn n+1, and a local model keeps what it has already read. Only 整理 (folding old parts into
//! a summary) breaks this, on purpose, while the seat is idle.

use crate::types::{BufferPart, BufferSource, Meeting, RoleKind, Seat, Utterance, UtteranceKind};

/// One thing in a seat's stream.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamItem {
    Part(BufferPart),
    Said(Utterance),
}

impl StreamItem {
    pub fn seq(&self) -> u64 {
        match self {
            StreamItem::Part(p) => p.seq,
            StreamItem::Said(u) => u.seq,
        }
    }
}

/// The stream of a seat: its buffer parts and the meeting's utterances, by `seq`.
pub fn items(parts: &[BufferPart], log: &[Utterance]) -> Vec<StreamItem> {
    let mut out: Vec<StreamItem> = parts.iter().cloned().map(StreamItem::Part).chain(log.iter().cloned().map(StreamItem::Said)).collect();
    out.sort_by_key(|i| i.seq());
    out
}

fn source_label(s: BufferSource) -> &'static str {
    match s {
        BufferSource::Paper => "論文",
        BufferSource::Prep => "會前閱讀",
        BufferSource::Ghost => "補充",
        BufferSource::Search => "查到的",
        BufferSource::Summary => "先前的整理",
    }
}

/// One item as text. Always ends with a blank line.
pub fn render_item(item: &StreamItem, meeting: &Meeting) -> String {
    match item {
        StreamItem::Part(p) => format!("〔資料・{}〕\n{}\n\n", source_label(p.source), p.text.trim()),
        StreamItem::Said(u) => {
            let who = meeting.name_of(&u.seat);
            match u.kind {
                UtteranceKind::Say => match &u.to {
                    Some(to) => format!("【{who} 對 {}】{}\n\n", meeting.name_of(to), u.text.trim()),
                    None => format!("【{who}】{}\n\n", u.text.trim()),
                },
                UtteranceKind::Focus => match &u.about {
                    Some(a) => format!("〔現在討論：{} 第 {} 段〕\n{}\n\n", a.file, a.index + 1, u.text.trim()),
                    None => format!("〔現在討論〕\n{}\n\n", u.text.trim()),
                },
                UtteranceKind::Ask => format!("【{who} 問搜尋人員】{}\n\n", u.text.trim()),
                UtteranceKind::Answer => format!("【{who} 查到】{}\n\n", u.text.trim()),
            }
        }
    }
}

/// The whole stream as text: the items one after another, nothing between or around them.
pub fn stream(items: &[StreamItem], meeting: &Meeting) -> String {
    items.iter().map(|i| render_item(i, meeting)).collect()
}

/// Estimated tokens of a stream ([`crate::text::estimate_tokens`] of its text).
pub fn stream_tokens(items: &[StreamItem], meeting: &Meeting) -> usize {
    crate::text::estimate_tokens(&stream(items, meeting))
}

/// What a seat is told once, the same for the whole meeting.
pub fn system(seat: &Seat, meeting: &Meeting) -> String {
    let others: Vec<String> = meeting.seats.iter().filter(|s| s.id != seat.id).map(|s| s.role.name.clone()).collect();
    let part = match seat.role.kind {
        RoleKind::Expert if seat.field.is_empty() => "你是一位領域專家。".to_string(),
        RoleKind::Expert => format!("你是「{}」這個領域的專家，只從這個領域的觀點說話。", seat.field),
        RoleKind::User => "你最熟悉作者自己的說法與句型，專門提出作者會怎麼寫。".to_string(),
        RoleKind::Scribe => "你是書記。".to_string(),
        RoleKind::Search => "你是搜尋人員。".to_string(),
        RoleKind::Echo => "你是 echo。".to_string(),
    };
    let title = if meeting.topic.title.is_empty() { &meeting.topic.doc } else { &meeting.topic.title };
    let mut s = format!("你是「{}」，正在一場圍著圓桌的會議裡。{part}\n議題：{title}\n", seat.role.name);
    if !meeting.purpose.trim().is_empty() {
        s.push_str(&format!("目的：{}\n", meeting.purpose.trim()));
    }
    if !seat.role.traits.trim().is_empty() {
        s.push_str(&format!("你的特點：{}\n", seat.role.traits.trim()));
    }
    s.push_str(&format!("同桌的還有：作者、{}。\n", others.join("、")));
    s.push_str("規則：用繁體中文。只根據下面的資料與大家的發言；資料裡沒有的就直說不知道，不要編。你不能自己上網查。\n");
    s
}

/// The last lines of a request for one line (舉手).
pub fn hand_ask() -> String {
    "〔現在〕如果你有要講的重點，只寫一行（三十個字以內）；沒有就只寫「略過」。\n".to_string()
}

/// The last lines of a request for a speech; `line` = the line the seat raised its hand with.
pub fn speak_ask(line: Option<&str>) -> String {
    match line.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => format!("〔現在〕輪到你發言。你剛才舉手說：{l}\n用 3 到 10 句講完，不要條列。\n"),
        None => "〔現在〕輪到你發言。用 3 到 10 句講完，不要條列。\n".to_string(),
    }
}

/// A seat's request in three pieces. A model gets `system`, then `stream` + `ask` as the one
/// user message ([`Context::user`]); `stream` is the part that stays the same from turn to turn.
#[derive(Debug, Clone, PartialEq)]
pub struct Context {
    pub system: String,
    pub stream: String,
    pub ask: String,
}

impl Context {
    pub fn user(&self) -> String {
        format!("{}{}", self.stream, self.ask)
    }
}

pub fn context(seat: &Seat, meeting: &Meeting, items: &[StreamItem], ask: String) -> Context {
    Context { system: system(seat, meeting), stream: stream(items, meeting), ask }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn the_stream_only_grows_at_its_end() {
        let m = sample::meeting();
        let log = sample::log(&m, 12);
        let parts = sample::buffer("expert-1", 2_000);
        // turn n: the first 8 utterances; turn n+1: four more and a part that arrived meanwhile
        let before = stream(&items(&parts, &log[..8]), &m);
        let mut more = parts.clone();
        let mut late = sample::part(BufferSource::Ghost, "後來補上的一段。");
        late.seq = log[9].seq + 1_000_000;
        more.push(late);
        let after = stream(&items(&more, &log), &m);
        assert!(after.starts_with(&before) && after.len() > before.len());
        // and the system text does not move
        let seat = m.seat("expert-1").unwrap();
        assert_eq!(system(seat, &m), system(seat, &m));
    }

    #[test]
    fn a_request_is_system_then_stream_then_ask() {
        let m = sample::meeting();
        let log = sample::log(&m, 4);
        let seat = m.seat("expert-1").unwrap();
        let c = context(seat, &m, &items(&[], &log), speak_ask(Some("樹冠密度比樹種重要")));
        assert!(c.system.contains(&seat.role.name) && c.system.contains("不能自己上網查"));
        assert!(c.user().starts_with(&c.stream) && c.user().ends_with(&c.ask));
        assert!(c.ask.contains("樹冠密度比樹種重要") && hand_ask().contains("略過"));
        assert!(c.stream.contains("【作者】") && c.stream.contains("〔現在討論："));
    }
}
