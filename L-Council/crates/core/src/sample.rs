//! A made-up meeting of real size for tests and for the page on mock data: a paper of 30
//! paragraphs, forty utterances, buffers of tens of thousands of tokens. Everything is generated
//! from a few phrases about street trees, the same every time; nothing here is anybody's paper.

use crate::types::*;

const SUBJECTS: [&str; 10] = ["樹冠覆蓋率", "蒸散作用", "地表溫度", "行人的熱舒適", "街道的高寬比", "午後的風向", "葉面積指數", "鋪面的反照率", "夜間的散熱", "量測站的位置"];
const VERBS: [&str; 5] = ["會影響", "明顯拉低", "在夏季左右了", "不一定改變", "比預期更能解釋"];
const OBJECTS: [&str; 5] = ["午後兩點的氣溫", "人行道上的體感溫度", "同一條街兩側的溫差", "整個街廓的降溫幅度", "量測結果的變異"];
const TAILS: [&str; 5] = ["，這在窄街更明顯。", "，但樣本只涵蓋三條街。", "，前提是土壤水分充足。", "，文獻裡的數字差距很大。", "，需要用夜間資料再確認。"];

/// A small fixed-step generator: the same numbers for the same seed.
struct Gen(u64);

impl Gen {
    fn new(seed: &str) -> Gen {
        Gen(seed.bytes().fold(0x9E37_79B9_7F4A_7C15, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01B3)))
    }
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }
    fn sentence(&mut self) -> String {
        format!("{}{}{}{}", SUBJECTS[self.next(10)], VERBS[self.next(5)], OBJECTS[self.next(5)], TAILS[self.next(5)])
    }
    fn sentences(&mut self, n: usize) -> String {
        (0..n).map(|_| self.sentence()).collect()
    }
}

/// `n` sentences, the same for the same seed.
pub fn text(seed: &str, n: usize) -> String {
    Gen::new(seed).sentences(n)
}

fn role(id: &str, name: &str, kind: RoleKind, traits: &str) -> Role {
    Role {
        id: id.into(),
        name: name.into(),
        kind,
        traits: traits.into(),
        speaks_first: kind == RoleKind::Expert,
        web: kind == RoleKind::Search,
        edits: kind == RoleKind::Echo,
        voice: String::new(),
        voice_rate: 1.0,
        picture: None,
        cloud: Cloud::default(),
    }
}

/// The five kinds of role, one each.
pub fn roles() -> Vec<Role> {
    vec![
        role("scribe", "書記", RoleKind::Scribe, "整理重點，不逐字記。發現前後矛盾才舉手，指出是哪兩句。"),
        role("search", "搜尋", RoleKind::Search, "不主動發言。被問到才上網查，並附上讀過的頁面。"),
        role("expert", "專家", RoleKind::Expert, "從自己的領域回答，說出根據。"),
        role("user", "使用者", RoleKind::User, "熟悉作者的慣用說法，提出另一種寫法。"),
        role("echo", "echo", RoleKind::Echo, "作者說要改才動，同意後才寫進論文。"),
    ]
}

/// Seven seats: scribe, search, three experts, the user expert, echo.
pub fn meeting() -> Meeting {
    let r = roles();
    let seat = |id: &str, role: &Role, name: &str, field: &str| Seat { id: id.into(), role: Role { name: name.into(), ..role.clone() }, field: field.into(), search: SearchProfile::default() };
    Meeting {
        id: "m0sample".into(),
        topic: Topic { app: "pc".into(), doc: "street-trees".into(), title: "行道樹對街道氣溫的影響".into() },
        purpose: "投稿前把論點與用詞再檢查一次".into(),
        seats: vec![
            seat("scribe", &r[0], "書記", ""),
            seat("search", &r[1], "搜尋", ""),
            seat("expert-1", &r[2], "微氣候", "都市微氣候"),
            seat("expert-2", &r[2], "植物", "植物生理"),
            seat("expert-3", &r[2], "設計", "都市設計"),
            seat("user", &r[3], "使用者", ""),
            seat("echo", &r[4], "echo", ""),
        ],
        created: "2026-12-05T09:00:00Z".into(),
        prep: None,
        scene: String::new(),
        contents: Vec::new(),
    }
}

/// The files of the sample meeting without a document: ten, with long names, one without text.
pub fn contents() -> Vec<Content> {
    let names: [(&str, &str, usize, usize); 10] = [
        ("A city-wide assessment of street tree canopy cover and its relationship to summer pavement surface temperature in subtropical districts.pdf", "pdf", 24, 61_200),
        ("Review_urban_forest_inventory_methods_lidar_vs_field_survey_2019_final_v3_accepted_manuscript.pdf", "pdf", 41, 118_400),
        ("Tree species diversity indices for municipal planting programmes.pdf", "pdf", 12, 30_900),
        ("行道樹健康檢查作業手冊（第三版）含附錄一至附錄七與現場記錄表範例.pdf", "pdf", 88, 96_000),
        ("Estimating_tree_height_from_airborne_point_clouds_error_sources.pdf", "pdf", 17, 44_100),
        ("Pruning frequency, branch failure and reported incidents: a ten-year municipal record.pdf", "pdf", 19, 52_300),
        ("Shade provision models for sidewalks - a comparison of three approaches.pdf", "pdf", 22, 58_800),
        ("颱風季倒樹統計與樹種別分析.pdf", "pdf", 9, 0),
        ("Root_space_soil_volume_and_canopy_growth_of_street_trees_meta_analysis.pdf", "pdf", 33, 90_500),
        ("volunteer-survey-notes.md", "text", 0, 4_200),
    ];
    names
        .iter()
        .enumerate()
        .map(|(i, (title, kind, pages, chars))| Content {
            id: format!("c{:010x}", (i as u64 + 1) * 0x9e37_79b9),
            path: format!("/Users/ellrin/Documents/street-trees/{title}"),
            title: title.to_string(),
            kind: kind.to_string(),
            pages: *pages,
            chars: *chars,
            note: if *chars == 0 { "沒有文字（可能是掃描檔）".into() } else { String::new() },
        })
        .collect()
}

/// The sample meeting without a document (研究發想): the 議題, ten files, no echo seat.
pub fn talk() -> Meeting {
    let m = meeting();
    let purpose = "這十份裡面，樹冠覆蓋率和路面溫度的關係大家量法都不一樣，我想找出一個我們自己資料做得出來、別人還沒做過的題目，順便整理各篇的量測方法差在哪。";
    Meeting {
        id: "m0talk".into(),
        topic: Topic::talk("m0talk", purpose),
        purpose: purpose.into(),
        seats: m.seats.into_iter().filter(|s| s.role.kind != RoleKind::Echo).collect(),
        created: "2026-12-06T09:00:00Z".into(),
        prep: None,
        scene: "idea".into(),
        contents: contents(),
    }
}

/// Five sections of six paragraphs, four to seven sentences each.
pub fn paper() -> PaperDoc {
    let sections = [("intro.tex", "緒論"), ("method.tex", "方法"), ("results.tex", "結果"), ("discussion.tex", "討論"), ("conclusion.tex", "結論")];
    PaperDoc {
        name: "street-trees".into(),
        title: "行道樹對街道氣溫的影響".into(),
        sections: sections
            .iter()
            .map(|(file, title)| PaperSection {
                file: file.to_string(),
                title: title.to_string(),
                paragraphs: (0..6)
                    .map(|i| match (*file, i) {
                        // one figure and one table, as L-Paper writes them (a block each)
                        ("results.tex", 2) => "\\begin{figure}[t]\n\\centering\n\\includegraphics[width=\\linewidth]{figures/canopy-temperature.pdf}\n\\caption{樹冠覆蓋率與午後街道氣溫的關係，每一點是一個街段。}\n\\label{fig:canopy}\n\\end{figure}".to_string(),
                        ("results.tex", 4) => "\\begin{table}[t]\n\\caption{三種街道的午後平均氣溫。}\n\\label{tab:streets}\n\\begin{tabular}{lrr}\n街道 & 樹冠覆蓋率 & 氣溫 \\\\\n窄街 & 62\\% & 30.1 \\\\\n大路 & 18\\% & 33.4 \\\\\n廣場 & 5\\% & 34.8\n\\end{tabular}\n\\end{table}".to_string(),
                        _ => text(&format!("{file}{i}"), 4 + (i % 4)),
                    })
                    .collect(),
            })
            .collect(),
        stamp: "sample-stamp-1".into(),
    }
}

/// The first `n` utterances of the sample meeting (`seq` from 1001): the discussion opens on the
/// first paragraph, then the author and the experts take turns; every ninth moves on a paragraph
/// (a `Focus` line reads like a live one: the section and the paragraphs in view, 「緒論 第 1–4 段」).
pub fn log(m: &Meeting, n: usize) -> Vec<Utterance> {
    let p = paper();
    let experts: Vec<&Seat> = m.seats.iter().filter(|s| s.role.kind == RoleKind::Expert).collect();
    let mut out = Vec::with_capacity(n);
    let mut para = 0usize;
    for i in 0..n {
        let seq = 1001 + i as u64;
        let at = format!("2026-12-05T09:{:02}:{:02}Z", 1 + i / 2, (i % 2) * 30);
        let u = if i % 9 == 0 {
            let sec = &p.sections[(para / 6) % p.sections.len()];
            let idx = para % 6;
            para += 1;
            let seen = View { file: sec.file.clone(), first: idx, last: (idx + 3).min(sec.paragraphs.len() - 1), current: idx };
            Utterance { seq, seat: AUTHOR.into(), at, kind: UtteranceKind::Focus, text: format!("{} {}", sec.title, seen.label()), to: None, about: p.anchor(&sec.file, idx) }
        } else if i % 3 == 1 {
            Utterance { seq, seat: AUTHOR.into(), at, kind: UtteranceKind::Say, text: text(&format!("author{i}"), 1 + i % 3), to: None, about: None }
        } else {
            let s = experts[i % experts.len().max(1)];
            Utterance { seq, seat: s.id.clone(), at, kind: UtteranceKind::Say, text: text(&format!("{}{i}", s.id), 3 + i % 6), to: None, about: None }
        };
        out.push(u);
    }
    out
}

/// A buffer part not yet placed (`seq` 0, `at` empty: the store fills them).
pub fn part(source: BufferSource, text: &str) -> BufferPart {
    BufferPart { id: crate::text::new_id("b"), seq: 0, at: String::new(), source, text: text.to_string(), tokens: crate::text::estimate_tokens(text) }
}

/// A seat's buffer of about `tokens` estimated tokens, in parts of about 1,500 (`seq` from 1,
/// fixed ids): the paper first, then 會前閱讀.
pub fn buffer(seat: &str, tokens: usize) -> Vec<BufferPart> {
    let mut out: Vec<BufferPart> = Vec::new();
    let mut total = 0;
    while total < tokens {
        let i = out.len();
        let text = text(&format!("{seat}-buffer-{i}"), 62);
        let t = crate::text::estimate_tokens(&text);
        total += t;
        out.push(BufferPart {
            id: format!("b{seat}{i}").replace('-', ""),
            seq: 1 + i as u64,
            at: "2026-12-05T08:50:00Z".into(),
            source: if i == 0 { BufferSource::Paper } else { BufferSource::Prep },
            text,
            tokens: t,
        });
    }
    out
}

pub fn proposal() -> Proposal {
    let p = paper();
    let before = p.sections[0].paragraphs[1].clone();
    Proposal {
        id: "p0sample".into(),
        seat: "echo".into(),
        anchor: p.anchor("intro.tex", 1).expect("the sample paper has it"),
        after: format!("{}{}", text("rewrite", 2), &before),
        before,
        ok: true,
        problems: vec![],
        state: ProposalState::Open,
        change: None,
    }
}

pub fn draft(term: &str) -> CardDraft {
    CardDraft {
        term: term.into(),
        body: format!("**{term}**：{}\n\n來源：街道微氣候入門", text(term, 2)),
        sources: vec![Source { url: "https://example.org/street-microclimate".into(), title: "街道微氣候入門".into() }],
    }
}

/// The room in the middle of a meeting: forty utterances, an expert speaking, two hands raised,
/// one seat waiting for data, a rewrite on the second screen, three parked terms.
pub fn view() -> MeetingView {
    let m = meeting();
    let log = log(&m, 40);
    let p = paper();
    let pr = proposal();
    let mut minutes = Minutes::default();
    for (i, chunk) in log.chunks(8).enumerate() {
        minutes.items.push(MinuteItem { at: chunk[0].at.clone(), text: text(&format!("minute{i}"), 1), refs: chunk.iter().map(|u| u.seq).collect() });
    }
    minutes.contradictions.push(Contradiction { a: log[5].seq, b: log[23].seq, note: "前面說樣本涵蓋五條街，後面說三條。".into() });
    minutes.upto = log.last().map(|u| u.seq).unwrap_or(0);
    // the author is looking at the paragraph the rewrite is about and the one after it
    let seen = View { file: pr.anchor.file.clone(), first: pr.anchor.index, last: (pr.anchor.index + 1).min(p.sections[0].paragraphs.len() - 1), current: pr.anchor.index };
    let status = |seat: &str, link: Link, updated: Option<&str>, asking: bool| SeatStatus { seat: seat.into(), link, updated: updated.map(String::from), asking };
    MeetingView {
        turn: Some("expert-1".into()),
        hands: vec![Hand { seat: "expert-2".into(), line: "蒸散量要看土壤水分，不只看樹種".into() }, Hand { seat: "expert-3".into(), line: "窄街的結果不能直接推到大路".into() }],
        statuses: vec![
            status("expert-1", Link::Ok, Some("2026-12-05T09:18:00Z"), false),
            status("expert-2", Link::Slow, Some("2026-12-05T09:11:00Z"), true),
            status("expert-3", Link::Off, None, false),
            status("user", Link::Ok, Some("2026-12-05T09:02:00Z"), false),
        ],
        screen: Screen {
            main: Some(Shown::Paper { view: seen.clone() }),
            second: Some(Shown::Proposal { id: pr.id.clone() }),
        },
        parked: vec![
            Parked { term: "葉面積指數".into(), context: log[2].text.clone(), seq: log[2].seq, state: ParkedState::Waiting, draft: None },
            Parked { term: "反照率".into(), context: log[6].text.clone(), seq: log[6].seq, state: ParkedState::Drafted, draft: Some(draft("反照率")) },
            Parked { term: "高寬比".into(), context: log[11].text.clone(), seq: log[11].seq, state: ParkedState::Saved, draft: Some(draft("高寬比")) },
        ],
        proposals: vec![pr],
        minutes,
        view: Some(seen),
        last_event: 0,
        warnings: vec![],
        log,
        meeting: m,
    }
}

/// The meeting without a document as the page shows it: the 議題 on the table, a few utterances,
/// the scribe's record so far (conclusions, things to do, open questions), one hand, one seat
/// still looking something up.
pub fn talk_view() -> MeetingView {
    let m = talk();
    let said = [
        (AUTHOR, "先講我想要的：十份裡面量樹冠和路面溫度的方法都不一樣，我想知道差在哪，再看我們自己的資料做得出什麼。"),
        ("expert-1", "量法大致分三種。空拍影像算樹冠覆蓋率，配手持紅外線量路面，是最多篇用的。光達的那兩篇把樹高和冠幅分開算，遮蔭可以直接模擬。還有一篇只用衛星地表溫度，解析度到不了單一街段。"),
        (AUTHOR, "那我們的資料比較接近哪一種？"),
        ("expert-2", "你們有逐株的樹籍和三年的修剪紀錄，這是十份裡都沒有的。樹冠在修剪前後的變化可以對上同一街段的溫度，等於每條街自己當對照。"),
        ("expert-3", "要小心街道走向。同樣的覆蓋率，東西向和南北向的午後遮蔭差很多，有兩篇沒有控制這一點。"),
        (AUTHOR, "修剪前後這個角度有人做過嗎？幫我查一下。"),
        ("search", "查到兩篇談修剪對遮蔭的影響，都是單一樹種、一個夏天；沒有看到用多年修剪紀錄對街段溫度的。"),
        (AUTHOR, "好，那就往這個方向。資料夠不夠先不管，把要確認的列出來。"),
    ];
    let log: Vec<Utterance> = said
        .iter()
        .enumerate()
        .map(|(i, (seat, text))| Utterance {
            seq: 2001 + i as u64,
            seat: seat.to_string(),
            at: format!("2026-12-06T09:{:02}:00Z", 2 + i * 2),
            kind: if *seat == "search" { UtteranceKind::Answer } else if i == 5 { UtteranceKind::Ask } else { UtteranceKind::Say },
            text: text.to_string(),
            to: None,
            about: None,
        })
        .collect();
    let item = |at: usize, text: &str, refs: &[u64]| MinuteItem { at: format!("2026-12-06T09:{at:02}:00Z"), text: text.into(), refs: refs.to_vec() };
    let minutes = Minutes {
        items: vec![
            item(4, "十份的量法分三種：空拍影像配手持紅外線（最多）、光達分開算樹高與冠幅、衛星地表溫度（到不了單一街段）。", &[2001, 2002]),
            item(8, "我們有而十份都沒有的：逐株樹籍與三年修剪紀錄，可以拿同一街段修剪前後互相對照。", &[2003, 2004]),
            item(10, "注意：街道走向要控制，東西向與南北向的午後遮蔭差很多；十份裡有兩篇沒有做。", &[2005]),
            item(14, "查過：修剪對遮蔭的研究有兩篇，都是單一樹種、一個夏天；沒有用多年修剪紀錄對街段溫度的。", &[2006, 2007]),
            item(16, "結論：題目往「修剪前後的樹冠變化與同一街段的路面溫度」做。", &[2008]),
            item(16, "待辦（作者）：確認修剪紀錄有沒有日期與修剪量；確認哪些街段有溫度資料。", &[2008]),
            item(16, "未解：溫度用手持量還是固定測站，還沒談。", &[2008]),
        ],
        contradictions: vec![],
        upto: 2008,
    };
    let status = |seat: &str, link: Link, updated: Option<&str>, asking: bool| SeatStatus { seat: seat.into(), link, updated: updated.map(String::from), asking };
    let seen = View { file: Topic::TALK_FILE.into(), first: 0, last: 0, current: 0 };
    MeetingView {
        turn: None,
        hands: vec![Hand { seat: "expert-3".into(), line: "固定測站太少，建議先盤點有溫度資料的街段".into() }],
        statuses: vec![
            status("expert-1", Link::Ok, Some("2026-12-06T09:16:00Z"), false),
            status("expert-2", Link::Ok, Some("2026-12-06T09:12:00Z"), true),
            status("expert-3", Link::Ok, Some("2026-12-06T09:15:00Z"), false),
            status("user", Link::Ok, Some("2026-12-06T09:02:00Z"), false),
        ],
        screen: Screen { main: Some(Shown::Paper { view: seen }), second: None },
        parked: vec![Parked { term: "冠幅".into(), context: said[1].1.into(), seq: 2002, state: ParkedState::Waiting, draft: None }],
        proposals: vec![],
        minutes,
        view: None,   // no place is reported in a meeting without a document
        last_event: 0,
        warnings: vec![],
        log,
        meeting: m,
    }
}

/// One event of every kind, in envelopes numbered from 1 (the page's tests read these).
pub fn events() -> Vec<Envelope> {
    let v = view();
    let said = Utterance { seq: 1041, seat: "expert-1".into(), at: "2026-12-05T09:21:30Z".into(), kind: UtteranceKind::Say, text: text("said", 4), to: None, about: None };
    let all = vec![
        Event::Turn { seat: Some("expert-1".into()) },
        Event::Delta { seat: "expert-1".into(), text: "樹冠覆蓋率".into() },
        Event::Said { utterance: said },
        Event::Hand { hands: v.hands.clone() },
        Event::Status { status: v.statuses[1].clone() },
        Event::Screen { screen: v.screen.clone() },
        Event::Parked { parked: v.parked.clone() },
        Event::Proposal { proposal: Proposal { state: ProposalState::Applied, change: Some("c1".into()), ..v.proposals[0].clone() } },
        Event::Minute { minutes: v.minutes.clone() },
        Event::Error { seat: Some("expert-3".into()), message: "這一席的資料更新失敗".into(), action: "再問一次，或先聽其他人".into() },
        Event::Turn { seat: None },
    ];
    all.into_iter().enumerate().map(|(i, event)| Envelope { seq: 1 + i as u64, at: "2026-12-05T09:21:30Z".into(), event }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_is_the_same_every_time_and_of_real_size() {
        assert_eq!(view(), view());
        let v = view();
        assert_eq!(v.log.len(), 40);
        assert_eq!(v.meeting.seats.len(), 7);
        assert_eq!(paper().sections.iter().map(|s| s.paragraphs.len()).sum::<usize>(), 30);
        let b = buffer("expert-1", 30_000);
        let total: usize = b.iter().map(|p| p.tokens).sum();
        assert!((30_000..32_000).contains(&total), "{total}");
        assert!(b.windows(2).all(|w| w[0].seq < w[1].seq) && b.last().unwrap().seq < v.log[0].seq);
        // the proposal's anchor fits the sample paper
        assert_eq!(paper().paragraph(&v.proposals[0].anchor), Some(v.proposals[0].before.as_str()));
        // a Focus line says the section and the paragraphs in view, as the live ones do, and names a paragraph
        let p = paper();
        let focus: Vec<&Utterance> = v.log.iter().filter(|u| u.kind == UtteranceKind::Focus).collect();
        assert!(focus.len() >= 4 && focus[0].text == "緒論 第 1–4 段", "{:?}", focus.iter().map(|u| u.text.as_str()).collect::<Vec<_>>());
        for u in focus {
            let a = u.about.as_ref().expect("a paragraph");
            let title = &p.section(&a.file).expect("a section of the paper").title;
            assert!(p.paragraph(a).is_some() && u.text.starts_with(&format!("{title} 第 ")) && u.text.ends_with(" 段"), "{}", u.text);
        }
        // every seat's speech has 3 to 10 sentences
        for u in v.log.iter().filter(|u| u.seat != AUTHOR && u.kind == UtteranceKind::Say) {
            let n = crate::text::sentences(&u.text).len();
            assert!((SENTENCES_MIN..=SENTENCES_MAX).contains(&n), "{n}");
        }
    }

    #[test]
    fn every_kind_of_event_is_in_the_sample_and_survives_json() {
        let ev = events();
        let kinds: std::collections::BTreeSet<String> = ev.iter().map(|e| serde_json::to_value(e).unwrap()["type"].as_str().unwrap().to_string()).collect();
        assert_eq!(kinds.into_iter().collect::<Vec<_>>(), ["delta", "error", "hand", "minute", "parked", "proposal", "said", "screen", "status", "turn"]);
        for e in &ev {
            let back: Envelope = serde_json::from_str(&serde_json::to_string(e).unwrap()).unwrap();
            assert_eq!(&back, e);
        }
        let v = view();
        assert_eq!(serde_json::from_value::<MeetingView>(serde_json::to_value(&v).unwrap()).unwrap(), v);
        assert_eq!(toml::from_str::<Meeting>(&toml::to_string(&v.meeting).unwrap()).unwrap(), v.meeting);
    }

    /// The page's tests (`web/tests/`) read the same sample as JSON. `LC_WRITE_FIXTURES=1 cargo
    /// test -p lc-core fixtures` writes the files again after a shape changed.
    #[test]
    fn the_fixtures_of_the_page_are_this_sample() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/tests/fixtures");
        let files = [("view.json", serde_json::to_value(view()).unwrap()), ("events.json", serde_json::to_value(events()).unwrap()), ("paper.json", serde_json::to_value(paper()).unwrap()), ("talk.json", serde_json::to_value(talk_view()).unwrap())];
        for (name, v) in files {
            let path = dir.join(name);
            if std::env::var_os("LC_WRITE_FIXTURES").is_some() {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
            }
            let on_disk: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"))).unwrap();
            assert_eq!(on_disk, v, "{name} is out of date: LC_WRITE_FIXTURES=1 cargo test -p lc-core fixtures");
        }
    }
}
