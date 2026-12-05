//! What a seat reads before it writes (owned by the main line): the one place that turns what a
//! seat is given into text.
//!
//! A seat's local model reads a [`Scene`]: its own 文案 about the whole paper, its 文案 for the
//! part of the paper the author is looking at, the blocks in view, the record as the scribe
//! tidied it, and the latest words. Nothing else: the paper as a whole, the literature and the
//! long record are read by the seat's 背後靈 (a cloud model), which writes the 文案 from them.
//!
//! The order is fixed, slowest-changing first, so a local model keeps what it has read: while the
//! author stays on one part, the 文案 and the blocks in view stay as they are and only the record
//! at the end is new (a few thousand tokens at most, when the scribe has just tidied it).
//! Moving to another part is one short read ([`crate::SCENE_TOKENS`] at most), by design.

use crate::types::{BlockKind, Brief, Meeting, MinuteItem, Minutes, PaperDoc, RoleKind, Seat, Utterance, UtteranceKind, View, BRIEF_TOKENS, OVERALL_TOKENS, VISIBLE_TOKENS};

// ── the scene ──────────────────────────────────────────

/// One block of the paper in view.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// 0-based place in its section.
    pub index: usize,
    pub text: String,
    /// 當前段落.
    pub current: bool,
}

/// Everything a seat reads before it answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    /// The seat's 文案 about the whole paper.
    pub overall: Option<Brief>,
    /// The seat's 文案 for the section in view.
    pub brief: Option<Brief>,
    /// Title of the section in view (empty = the author has not looked anywhere yet).
    pub section: String,
    pub view: Option<View>,
    pub visible: Vec<Seen>,
    /// The record: the scribe's items, then the latest utterances ([`crate::record::read`]).
    pub minutes: Vec<MinuteItem>,
    pub recent: Vec<Utterance>,
}

/// What did not go into a scene as it was; each is one line for the meeting's warnings.
pub type Notes = Vec<String>;

/// `text` cut at a sentence so that it takes at most `limit` estimated tokens.
fn cut_to(text: &str, limit: usize) -> (String, bool) {
    if crate::text::estimate_tokens(text) <= limit {
        return (text.to_string(), false);
    }
    let mut out = String::new();
    for s in crate::text::sentences(text) {
        if crate::text::estimate_tokens(&out) + crate::text::estimate_tokens(s) + 1 > limit {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(s);
    }
    (out, true)
}

impl Scene {
    /// The scene of one seat. `briefs` = the seat's 文案, the latest version of each key
    /// ([`crate::Store::briefs`]); `paper` = the paper as it reads now (`None` = it could not be
    /// read: the seat then has its 文案 and the record only).
    ///
    /// In view: the blocks `view.first..=view.last` of the section, the current one first and
    /// then its neighbours on both sides until [`VISIBLE_TOKENS`] is full; the current block is
    /// always there. A 文案 longer than its share is cut at a sentence. Both are said in the notes.
    pub fn of(paper: Option<&PaperDoc>, view: Option<&View>, briefs: &[Brief], minutes: &Minutes, log: &[Utterance]) -> (Scene, Notes) {
        let mut notes = Notes::new();
        let read = crate::record::read(minutes, log);
        if read.unread > 0 {
            notes.push(format!("書記還沒記到的發言有 {} 則放不下，這次沒有讀到。", read.unread));
        }
        if read.minutes_left > 0 {
            // only while the scribe's tidying has not caught up (or failed): said once, in the same words
            notes.push("會議記錄太長，較舊的幾條這次沒有讀到；書記整理之後會再讀到。".to_string());
        }
        let fit = |b: &Brief, limit: usize, what: &str, notes: &mut Notes| {
            let (text, cut) = cut_to(&b.text, limit);
            if cut {
                notes.push(format!("{what}的資料超過 {limit}，只讀了前面。"));
            }
            Brief { tokens: crate::text::estimate_tokens(&text), text, ..b.clone() }
        };
        let overall = briefs.iter().find(|b| b.key == Brief::OVERALL).map(|b| fit(b, OVERALL_TOKENS, "全篇", &mut notes));
        let mut scene = Scene { overall, minutes: read.minutes, recent: read.recent, view: view.cloned(), ..Scene::default() };
        let Some(v) = view else { return (scene, notes) };
        scene.brief = briefs.iter().find(|b| b.key == v.file).map(|b| fit(b, BRIEF_TOKENS, "這一節", &mut notes));
        let Some(sec) = paper.and_then(|p| p.section(&v.file)) else { return (scene, notes) };
        scene.section = sec.title.clone();
        let last = v.last.min(sec.paragraphs.len().saturating_sub(1));
        let current = v.current.min(last);
        let first = v.first.min(current);
        let mut chosen: Vec<usize> = Vec::new();
        let mut used = 0usize;
        // the current block, then one further out on each side in turn
        let order = std::iter::once(current).chain((1..=last - first).flat_map(|d| [current.checked_sub(d), current.checked_add(d)]).flatten().filter(|i| (first..=last).contains(i)));
        for i in order {
            let Some(text) = sec.paragraphs.get(i) else { continue };
            let t = crate::text::estimate_tokens(&seen_text(text));
            if chosen.is_empty() || used + t <= VISIBLE_TOKENS {
                used += t;
                chosen.push(i);
            }
        }
        chosen.sort_unstable();
        if !sec.paragraphs.is_empty() && chosen.len() < last - first + 1 {
            notes.push(format!("畫面上有 {} 段，專家一次讀不完，只讀了當前段落附近的 {} 段。", last - first + 1, chosen.len()));
        }
        scene.visible = chosen.into_iter().map(|i| Seen { index: i, text: sec.paragraphs[i].clone(), current: i == current }).collect();
        (scene, notes)
    }
}

/// A block as a seat reads it: prose as it is; a figure as its label and caption (the seat's
/// 文案 says what the picture shows); a table and an equation with their source.
fn seen_text(text: &str) -> String {
    let b = crate::text::block(text);
    let label = if b.label.is_empty() { String::new() } else { format!(" {}", b.label) };
    match b.kind {
        BlockKind::Text => text.trim().to_string(),
        BlockKind::Figure => format!("〔圖{label}〕{}", if b.caption.is_empty() { "（沒有圖說）" } else { &b.caption }),
        BlockKind::Table => format!("〔表{label}〕{}\n{}", b.caption, text.trim()),
        BlockKind::Equation => format!("〔式{label}〕\n{}", text.trim()),
    }
}

/// One utterance of the record as text. Always ends with a blank line.
pub fn render_said(u: &Utterance, meeting: &Meeting) -> String {
    let who = meeting.name_of(&u.seat);
    match u.kind {
        UtteranceKind::Say => match &u.to {
            Some(to) => format!("【{who} 對 {}】{}\n\n", meeting.name_of(to), u.text.trim()),
            None => format!("【{who}】{}\n\n", u.text.trim()),
        },
        // where the author was looking when the next words were said (one line, never the text)
        UtteranceKind::Focus => format!("〔作者看到：{}〕\n\n", u.text.trim().lines().next().unwrap_or("").trim()),
        UtteranceKind::Ask => format!("【{who} 問搜尋人員】{}\n\n", u.text.trim()),
        UtteranceKind::Answer => format!("【{who} 查到】{}\n\n", u.text.trim()),
    }
}

/// The scene as text, slowest-changing first: the seat's 文案 (whole paper, then this section),
/// what is in view, the tidied record, the latest words.
pub fn scene_text(scene: &Scene, meeting: &Meeting) -> String {
    let mut s = String::new();
    // a meeting without a document: the whole is what the author added, the part in view is the 議題
    let talk = !meeting.has_document();
    if let Some(b) = scene.overall.as_ref().filter(|b| !b.text.trim().is_empty()) {
        s.push_str(&format!("〔你的資料・{}〕\n{}\n\n", if talk { "全部內容" } else { "全篇" }, b.text.trim()));
    }
    if let Some(b) = scene.brief.as_ref().filter(|b| !b.text.trim().is_empty()) {
        s.push_str(&format!("〔你的資料・{}〕\n{}\n\n", scene.section, b.text.trim()));
    }
    if talk {
        // the 議題 is short and already in the instructions: it is not repeated as paragraphs on a screen
    } else if let Some(v) = scene.view.as_ref().filter(|_| !scene.visible.is_empty()) {
        s.push_str(&format!("〔畫面上：{} {}〕\n", scene.section, v.label()));
        for seen in &scene.visible {
            let mark = if seen.current { "・當前段落" } else { "" };
            s.push_str(&format!("（第 {} 段{mark}）{}\n", seen.index + 1, seen_text(&seen.text)));
        }
        s.push('\n');
    }
    if !scene.minutes.is_empty() {
        s.push_str("〔會議記錄・書記整理〕\n");
        for i in &scene.minutes {
            s.push_str(&format!("- {}\n", i.text.trim()));
        }
        s.push('\n');
    }
    for u in &scene.recent {
        s.push_str(&render_said(u, meeting));
    }
    s
}

/// Estimated tokens of a scene's text.
pub fn scene_tokens(scene: &Scene, meeting: &Meeting) -> usize {
    crate::text::estimate_tokens(&scene_text(scene, meeting))
}

/// A seat's request from its scene: `system`, then the scene and the ask as the one user message.
/// The ask ends with the language to answer in ([`tongue_line`]): the last line a small model
/// reads is the one it follows, and the paper on the screen may be in another language than the talk.
pub fn scene_context(seat: &Seat, meeting: &Meeting, scene: &Scene, ask: String) -> Context {
    Context { system: system(seat, meeting), stream: scene_text(scene, meeting), ask: format!("{ask}{}", tongue_line_of(meeting, &scene.recent)) }
}

/// The language a seat answers in: the one the author last spoke. The language of the paper does
/// not decide it (a paper in English is discussed in Chinese, or the other way round).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tongue {
    /// Traditional Chinese: the author's last words have Chinese in them, or he has not spoken yet.
    Chinese,
    /// The author's last words have no Chinese: the seat answers in the language of those words.
    AsAuthor,
}

/// Which language the author last spoke, from the latest of his own words that say enough to tell
/// (a Chinese character, or at least three letters); none of them → Chinese.
pub fn tongue(recent: &[Utterance]) -> Tongue {
    for u in recent.iter().rev().filter(|u| u.seat == crate::AUTHOR && matches!(u.kind, UtteranceKind::Say | UtteranceKind::Ask)) {
        if u.text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{3400}'..='\u{4dbf}').contains(&c)) {
            return Tongue::Chinese;
        }
        if u.text.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
            return Tongue::AsAuthor;
        }
    }
    Tongue::Chinese
}

/// The last line of every ask of a seat: the language of the answer, and that the paper's own
/// terms stay as the paper writes them.
pub fn tongue_line(recent: &[Utterance]) -> &'static str {
    match tongue(recent) {
        Tongue::Chinese => "用繁體中文回答；論文裡的術語、專有名詞照論文的寫法，不要翻譯。\n",
        Tongue::AsAuthor => "作者剛才不是用中文說的：用作者剛才說話的語言回答；論文裡的術語、專有名詞照論文的寫法。\n",
    }
}

/// [`tongue_line`] for this meeting: without a document there is no paper whose terms to keep,
/// the terms of what the author added stay as they are written there.
pub fn tongue_line_of(meeting: &Meeting, recent: &[Utterance]) -> &'static str {
    if meeting.has_document() {
        return tongue_line(recent);
    }
    match tongue(recent) {
        Tongue::Chinese => "用繁體中文回答；資料裡的術語、專有名詞照原文的寫法，不要翻譯。\n",
        Tongue::AsAuthor => "作者剛才不是用中文說的：用作者剛才說話的語言回答；資料裡的術語、專有名詞照原文的寫法。\n",
    }
}

/// The files the author added, as one line of a seat's instructions (at most twelve names, each
/// cut to 60 characters; the rest is counted).
fn contents_line(meeting: &Meeting) -> String {
    const SHOWN: usize = 12;
    let cut = |t: &str| {
        let mut s: String = t.chars().take(60).collect();
        if t.chars().count() > 60 {
            s.push('…');
        }
        s
    };
    let mut names: Vec<String> = meeting.contents.iter().take(SHOWN).map(|c| cut(&c.title)).collect();
    if meeting.contents.len() > SHOWN {
        names.push(format!("另外 {} 份", meeting.contents.len() - SHOWN));
    }
    format!("作者給的內容（{} 份，重點在你的資料裡）：{}\n", meeting.contents.len(), names.join("；"))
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
    let talk = !meeting.has_document();
    let part = match seat.role.kind {
        // nothing is being written here: the user expert speaks from what the author knows and how he says it
        RoleKind::User if talk => "你最熟悉作者自己的說法與已經懂的知識，從作者的角度提出看法。".to_string(),
        _ => part,
    };
    let mut s = format!("你是「{}」，正在一場圍著圓桌的會議裡。{part}\n", seat.role.name);
    if talk {
        // the 議題 is the author's own words, whole; there is no paper
        s.push_str(&format!("議題：{}\n這場會議沒有要改的文件：大家討論議題，書記把結論記下來。\n", meeting.purpose.trim()));
    } else {
        let title = if meeting.topic.title.is_empty() { &meeting.topic.doc } else { &meeting.topic.title };
        s.push_str(&format!("議題：{title}\n"));
        if !meeting.purpose.trim().is_empty() {
            s.push_str(&format!("目的：{}\n", meeting.purpose.trim()));
        }
    }
    if !meeting.contents.is_empty() {
        s.push_str(&contents_line(meeting));
    }
    if !seat.role.traits.trim().is_empty() {
        s.push_str(&format!("你的特點：{}\n", seat.role.traits.trim()));
    }
    s.push_str(&format!("同桌的還有：作者、{}。\n", others.join("、")));
    if talk {
        s.push_str("規則：跟著作者說話的語言回答，平常是繁體中文，資料是別的語言也一樣；資料裡的術語、專有名詞照原文的寫法，不要翻譯。只根據下面的資料與大家的發言；資料裡沒有的就直說不知道、請搜尋人員查，不要編。你不能自己上網查。\n");
        return s;
    }
    s.push_str("規則：跟著作者說話的語言回答，平常是繁體中文，論文是別的語言也一樣；論文裡的術語、專有名詞照論文的寫法，不要翻譯。只根據下面的資料、畫面上的段落與大家的發言；資料裡沒有的就直說不知道、請搜尋人員查，不要編。你不能自己上網查。\n");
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;
    use crate::{Content, Topic};

    fn said(seat: &str, kind: UtteranceKind, text: &str) -> Utterance {
        Utterance { seq: 1, seat: seat.into(), at: String::new(), kind, text: text.into(), to: None, about: None }
    }

    #[test]
    fn a_seat_of_a_meeting_without_a_document_is_told_the_topic_and_the_files_not_a_paper() {
        let m = sample::talk();
        let seat = m.seat("expert-1").unwrap().clone();
        let sys = system(&seat, &m);
        assert!(sys.contains(&format!("議題：{}", m.purpose)) && sys.contains("沒有要改的文件"), "{sys}");
        assert!(sys.contains("作者給的內容（10 份") && sys.contains("volunteer-survey-notes.md"), "{sys}");
        // a long name is cut, nothing speaks of a paper or of paragraphs on a screen
        assert!(sys.contains("canopy cover and its r…；") && !sys.contains("論文") && !sys.contains("畫面上"), "{sys}");
        // more than twelve files: the rest is counted
        let many = Meeting { contents: (0..15).map(|i| Content { title: format!("f{i}.pdf"), ..m.contents[0].clone() }).collect(), ..m.clone() };
        assert!(system(&seat, &many).contains("f11.pdf；另外 3 份") && !system(&seat, &many).contains("f12.pdf"));
        // the user expert has nothing to rewrite here
        assert!(system(m.seat("user").unwrap(), &m).contains("從作者的角度提出看法"));

        // the scene: the 文案 about everything, the 文案 for the 議題, the record; the 議題 is not repeated
        let doc = crate::table::talk_doc(&m);
        let view = View { file: Topic::TALK_FILE.into(), first: 0, last: 0, current: 0 };
        let briefs = vec![Brief::new(Brief::OVERALL, "十份內容各講什麼。", "s", 0), Brief::new(Topic::TALK_FILE, "議題的重點。", "s", 0)];
        let (scene, notes) = Scene::of(Some(&doc), Some(&view), &briefs, &Minutes::default(), &[said(crate::AUTHOR, UtteranceKind::Say, "先從量法談起")]);
        assert!(notes.is_empty(), "{notes:?}");
        let text = scene_text(&scene, &m);
        assert!(text.starts_with("〔你的資料・全部內容〕\n十份內容各講什麼。\n\n〔你的資料・議題〕\n議題的重點。\n\n"), "{text}");
        assert!(!text.contains("畫面上") && !text.contains("當前段落") && text.ends_with("【作者】先從量法談起\n\n"), "{text}");
        let c = scene_context(&seat, &m, &scene, hand_ask());
        assert!(c.ask.ends_with("資料裡的術語、專有名詞照原文的寫法，不要翻譯。\n"), "{}", c.ask);
        // a meeting about a paper reads as before
        let p = sample::meeting();
        assert!(system(p.seat("expert-1").unwrap(), &p).contains("論文是別的語言也一樣") && scene_context(p.seat("expert-1").unwrap(), &p, &scene, hand_ask()).ask.contains("照論文的寫法"));
    }

    #[test]
    fn minutes_too_long_for_a_seat_are_said() {
        let items: Vec<MinuteItem> = (0..300).map(|n| MinuteItem { at: String::new(), text: "記".repeat(40), refs: vec![n] }).collect();
        let long = Minutes { items, contradictions: vec![], upto: 0 };
        let (scene, notes) = Scene::of(None, None, &[], &long, &[]);
        assert!(scene.minutes.len() < 300);
        assert_eq!(notes.iter().filter(|n| n.contains("較舊的幾條這次沒有讀到")).count(), 1, "{notes:?}");
        let (_, notes) = Scene::of(None, None, &[], &Minutes::default(), &[]);
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn a_seat_answers_in_the_language_the_author_last_spoke() {
        let zh = said(crate::AUTHOR, UtteranceKind::Say, "這一段的 sky view factor 定義清楚嗎");
        let en = said(crate::AUTHOR, UtteranceKind::Say, "Is the sky view factor defined before it is used?");
        let seat_en = said("expert-1", UtteranceKind::Say, "The definition comes two paragraphs later.");
        let short = said(crate::AUTHOR, UtteranceKind::Say, "ok");
        let looked = said(crate::AUTHOR, UtteranceKind::Focus, "Methods 第 2–4 段");
        // nobody spoke yet; the paper's language is not asked: Chinese
        assert_eq!(tongue(&[]), Tongue::Chinese);
        assert_eq!(tongue(&[looked.clone(), seat_en.clone()]), Tongue::Chinese);
        // Chinese with the paper's English terms in it is Chinese
        assert_eq!(tongue(&[en.clone(), zh.clone(), seat_en.clone()]), Tongue::Chinese);
        // his last words decide, not a seat's and not where he looked; a word too short to tell is passed over
        assert_eq!(tongue(&[zh.clone(), en.clone(), seat_en.clone(), looked.clone(), short.clone()]), Tongue::AsAuthor);
        assert_eq!(tongue(&[short]), Tongue::Chinese);
        // the line is the end of the request of a seat
        let m = sample::meeting();
        let seat = m.seats.iter().find(|s| s.role.kind == RoleKind::Expert).expect("an expert").clone();
        for (recent, want) in [(vec![zh], "用繁體中文回答"), (vec![en], "用作者剛才說話的語言回答")] {
            let scene = Scene { recent, ..Scene::default() };
            let cx = scene_context(&seat, &m, &scene, speak_ask(None));
            let last = cx.user();
            let last = last.trim_end().lines().last().expect("a last line");
            assert!(last.contains(want) && last.contains("照論文的寫法"), "{last}");
            assert!(cx.ask.starts_with(&speak_ask(None)));
        }
        assert!(system(&seat, &m).contains("論文是別的語言也一樣"));
    }

    fn paper() -> PaperDoc {
        let sec = |file: &str, title: &str, n: usize| crate::PaperSection { file: file.into(), title: title.into(), paragraphs: (0..n).map(|i| format!("{title}的第 {} 段，講樹冠與氣溫。", i + 1)).collect() };
        PaperDoc { name: "street-trees".into(), title: "行道樹與街道氣溫".into(), sections: vec![sec("intro.tex", "前言", 6), sec("method.tex", "方法", 8)], stamp: String::new() }
    }

    fn brief(key: &str, text: &str) -> Brief {
        Brief { version: 1, at: "2026-12-05T09:00:00Z".into(), ..Brief::new(key, text, "s", 0) }
    }

    #[test]
    fn a_seat_reads_its_notes_what_is_in_view_and_the_tidied_record() {
        let m = sample::meeting();
        let log = sample::log(&m, 12);
        let minutes = Minutes { items: vec![MinuteItem { at: String::new(), text: "樹冠密度比樹種重要。".into(), refs: vec![1] }], contradictions: vec![], upto: log[7].seq };
        let briefs = vec![brief(Brief::OVERALL, "全篇的重點：樹蔭降溫。"), brief("method.tex", "方法這一節要注意量測高度。"), brief("intro.tex", "前言的資料。")];
        let view = View { file: "method.tex".into(), first: 2, last: 4, current: 3 };
        let (scene, notes) = Scene::of(Some(&paper()), Some(&view), &briefs, &minutes, &log);
        assert!(notes.is_empty(), "{notes:?}");
        let text = scene_text(&scene, &m);
        // its own notes for this part, not another part's; the three blocks in view, the current one marked
        assert!(text.contains("〔你的資料・全篇〕\n全篇的重點") && text.contains("〔你的資料・方法〕\n方法這一節") && !text.contains("前言的資料"));
        assert!(text.contains("〔畫面上：方法 第 3–5 段〕") && text.contains("（第 4 段・當前段落）方法的第 4 段") && text.contains("（第 3 段）") && !text.contains("方法的第 6 段"));
        // the record: the scribe's line, then only what the scribe has not read yet
        assert!(text.contains("〔會議記錄・書記整理〕\n- 樹冠密度比樹種重要。"));
        assert_eq!(scene.recent.iter().map(|u| u.seq).collect::<Vec<_>>(), log[8..].iter().map(|u| u.seq).collect::<Vec<_>>());
        let order: Vec<usize> = ["・全篇〕", "・方法〕", "〔畫面上", "書記整理〕", "【"].iter().map(|k| text.find(k).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
        assert!(scene_tokens(&scene, &m) <= crate::SCENE_TOKENS);
        let seat = m.seat("expert-1").unwrap();
        let c = scene_context(seat, &m, &scene, hand_ask());
        assert!(c.user().starts_with(&text) && c.ask.starts_with(&hand_ask()) && c.user().ends_with(tongue_line(&scene.recent)));
    }

    #[test]
    fn while_the_author_stays_only_the_end_of_a_request_changes() {
        let m = sample::meeting();
        let log = sample::log(&m, 12);
        let briefs = vec![brief("method.tex", "方法這一節的資料。")];
        let view = View { file: "method.tex".into(), first: 0, last: 2, current: 1 };
        let before = scene_text(&Scene::of(Some(&paper()), Some(&view), &briefs, &Minutes::default(), &log[..3]).0, &m);
        let after = scene_text(&Scene::of(Some(&paper()), Some(&view), &briefs, &Minutes::default(), &log[..5]).0, &m);
        assert!(after.starts_with(&before) && after.len() > before.len());
        // and when the scribe has tidied the record, everything before the record is still the same
        let minutes = Minutes { items: vec![MinuteItem { at: String::new(), text: "記了一行。".into(), refs: vec![] }], contradictions: vec![], upto: log[3].seq };
        let tidied = scene_text(&Scene::of(Some(&paper()), Some(&view), &briefs, &minutes, &log).0, &m);
        let fixed = &before[..before.find("〔作者看到").unwrap()];
        assert!(fixed.contains("〔畫面上") && tidied.starts_with(fixed));
    }

    #[test]
    fn a_scene_never_outgrows_the_seat() {
        let m = sample::meeting();
        let log = sample::log(&m, 40);
        let long = |file: &str, title: &str| crate::PaperSection { file: file.into(), title: title.into(), paragraphs: (0..30).map(|_| "樹".repeat(600)).collect() };
        let p = PaperDoc { name: "n".into(), title: String::new(), sections: vec![long("a.tex", "甲")], stamp: String::new() };
        let briefs = vec![brief(Brief::OVERALL, &"全篇的一句話。".repeat(400)), brief("a.tex", &"這一節的一句話。".repeat(900))];
        let minutes = Minutes { items: (0..200).map(|_| MinuteItem { at: String::new(), text: "記".repeat(30), refs: vec![] }).collect(), contradictions: vec![], upto: 0 };
        let view = View { file: "a.tex".into(), first: 0, last: 29, current: 12 };
        let (scene, notes) = Scene::of(Some(&p), Some(&view), &briefs, &minutes, &log);
        assert!(scene_tokens(&scene, &m) <= crate::SCENE_TOKENS + 200, "{}", scene_tokens(&scene, &m));
        // the current block is read, with its neighbours; what was cut is said
        let read: Vec<usize> = scene.visible.iter().map(|s| s.index).collect();
        assert!(read.contains(&12) && read.len() == 4 && read.windows(2).all(|w| w[1] == w[0] + 1), "{read:?}");
        assert!(notes.iter().any(|n| n.contains("畫面上有 30 段")) && notes.iter().any(|n| n.contains("全篇")) && notes.iter().any(|n| n.contains("這一節")), "{notes:?}");
        assert!(crate::SCENE_TOKENS * 5 / 4 < crate::SEAT_ROOM);
    }

    #[test]
    fn nothing_in_view_and_no_paper_still_make_a_scene() {
        let m = sample::meeting();
        let log = sample::log(&m, 4);
        let (none, _) = Scene::of(Some(&paper()), None, &[], &Minutes::default(), &log);
        let text = scene_text(&none, &m);
        assert!(none.visible.is_empty() && none.section.is_empty() && !text.contains("〔畫面上") && !text.contains("你的資料") && text.contains("【作者】"));
        let view = View { file: "method.tex".into(), first: 0, last: 1, current: 0 };
        let (blind, _) = Scene::of(None, Some(&view), &[brief("method.tex", "只有資料。")], &Minutes::default(), &log);
        assert!(blind.visible.is_empty() && blind.brief.is_some());
        // a view past the end of a section reads its last block
        let far = View { file: "intro.tex".into(), first: 9, last: 12, current: 10 };
        let (end, _) = Scene::of(Some(&paper()), Some(&far), &[], &Minutes::default(), &log);
        assert_eq!(end.visible.iter().map(|s| (s.index, s.current)).collect::<Vec<_>>(), vec![(5, true)]);
    }

    #[test]
    fn a_figure_is_read_as_its_caption_and_a_table_with_its_source() {
        let fig = "\\begin{figure}\n\\includegraphics{figures/trees.pdf}\n\\caption{樹冠密度與氣溫}\n\\label{fig:canopy}\n\\end{figure}";
        assert_eq!(seen_text(fig), "〔圖 fig:canopy〕樹冠密度與氣溫");
        let tab = "\\begin{table}\\caption{三條街}\\label{tab:s}\\begin{tabular}{ll}a&b\\end{tabular}\\end{table}";
        assert!(seen_text(tab).starts_with("〔表 tab:s〕三條街\n\\begin{table}"));
        let m = sample::meeting();
        let focus = Utterance { about: None, ..Utterance::new("author", UtteranceKind::Focus, "方法 第 3–5 段") };
        assert_eq!(render_said(&focus, &m), "〔作者看到：方法 第 3–5 段〕\n\n");
    }

    #[test]
    fn a_request_is_system_then_scene_then_ask() {
        let m = sample::meeting();
        let log = sample::log(&m, 4);
        let seat = m.seat("expert-1").unwrap();
        let scene = Scene { recent: log, ..Scene::default() };
        let c = scene_context(seat, &m, &scene, speak_ask(Some("樹冠密度比樹種重要")));
        assert!(c.system.contains(&seat.role.name) && c.system.contains("不能自己上網查"));
        assert!(c.user().starts_with(&c.stream) && c.user().ends_with(&c.ask));
        assert!(c.ask.contains("樹冠密度比樹種重要") && hand_ask().contains("略過"));
        assert!(c.stream.contains("【作者】") && c.stream.contains("〔作者看到：緒論 第 1–4 段〕"));
    }
}
