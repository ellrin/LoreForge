//! A seat's 背後靈 (`lc-ghost`), the cloud side of an expert. It reads everything (the whole paper,
//! the seat's whole material, the whole record, the figures) and writes the 文案 its seat's small
//! local model speaks from ([`Ghost::brief`]), and what to ask the search person; too slow is
//! `Link::Slow`, a failure `Link::Off`. No conversation is kept: every call stands alone.
//!
//! Frozen: the name [`CloudGhost`], [`CloudGhost::new`], and `impl lc_core::Ghost for CloudGhost`.

use crate::llm::{Ask, Models, task};
use async_trait::async_trait;
use lc_core::prompt;
use lc_core::text::{block, estimate_tokens, norm, now, sentences};
use lc_core::{
    BRIEF_TOKENS, BlockKind, BriefIn, BriefOut, BufferPart, BufferSource, Ghost, LIBRARY_TOKENS, Link, Meeting, MinuteItem, Minutes, OVERALL_TOKENS, PaperDoc, PaperSection, Query, QueryState, Seat, SeatStatus, Utterance,
};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

/// After this the call is dropped: `Link::Slow`, nothing written, nothing asked.
pub const GIVE_UP: Duration = Duration::from_secs(90);
/// At most this many new questions for the search person per [`Ghost::brief`].
const QUERIES_MAX: usize = 3;
/// The most of the record's utterances a [`Ghost::brief`] request holds, newest kept, in estimated
/// tokens. The 背後靈 is a cloud model: this is far above what a seat's local model reads.
const UTTERANCE_TOKENS: usize = 30_000;

/// How much of another seat's answer is shown beside its question in the list of questions asked.
const ASKED_ANSWER_CHARS: usize = 400;
/// Where the questions already asked begin in the request.
const ASKED_HEAD: &str = "〔已經問過搜尋人員的問題〕\n";

pub struct CloudGhost {
    models: Arc<Models>,
    give_up: Duration,
}

impl CloudGhost {
    pub fn new(models: Arc<Models>) -> CloudGhost {
        CloudGhost { models, give_up: GIVE_UP }
    }

    /// Another limit than 90 s (tests give a short one).
    pub fn with_timeouts(mut self, give_up: Duration) -> CloudGhost {
        self.give_up = give_up;
        self
    }
}

fn state_label(s: QueryState) -> &'static str {
    match s {
        QueryState::Open => "還沒有答案",
        QueryState::Running => "正在查",
        QueryState::Done => "已查到",
        QueryState::Failed => "沒查到，不用再問同樣的",
    }
}

/// `text` cut at the end of a sentence so that it is about `max` estimated tokens or fewer. A text
/// whose first sentence alone is longer than that is cut at the limit itself.
fn cut_at_sentence(text: &str, max: usize) -> String {
    if estimate_tokens(text) <= max {
        return text.to_string();
    }
    // every sentence is a slice of `text`, so its place in it is the difference of the addresses
    let base = text.as_ptr() as usize;
    let (mut used, mut end) = (0usize, 0usize);
    for s in sentences(text) {
        let to = (s.as_ptr() as usize).wrapping_sub(base) + s.len();
        used += estimate_tokens(&text[end..to]);
        if used > max {
            break;
        }
        end = to;
    }
    if end > 0 {
        return text[..end].to_string();
    }
    let (mut ascii, mut other, mut stop) = (0usize, 0usize, 0usize);
    for (i, c) in text.char_indices() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
        if ascii.div_ceil(4) + other > max {
            break;
        }
        stop = i + c.len_utf8();
    }
    text[..stop].trim_end().to_string()
}

// ── brief: what the 背後靈 reads and what it writes ─────

/// Marks the section to write for, in the paper as the 背後靈 reads it.
const MARKED: &str = "【要寫資料的就是這一節】";

/// What the 背後靈 is asked to write: about 80% of [`BRIEF_TOKENS`]. A notes text came out about a
/// quarter over the size it was given (1658 to 2302 estimated tokens for 1500, 2026-12-06), so the
/// cut removed the last lines; with a margin the whole text fits.
const BRIEF_TARGET: usize = BRIEF_TOKENS * 4 / 5;

/// The 背後靈's instructions for writing one 文案 for one expert. The same text for the same seat
/// every time.
fn brief_system(seat: &Seat, meeting: &Meeting) -> String {
    if !meeting.has_document() {
        return brief_system_talk(seat);
    }
    let title = if meeting.topic.title.is_empty() { &meeting.topic.doc } else { &meeting.topic.title };
    let mut s = format!("你是「{}」這位專家的背後靈，在背景替它寫它發言時看的資料。你只為這一位專家工作。\n", seat.role.name);
    if !seat.field.trim().is_empty() {
        s.push_str(&format!("這位專家的領域：{}\n", seat.field.trim()));
    }
    if !seat.role.traits.trim().is_empty() {
        s.push_str(&format!("這位專家的特點：{}\n", seat.role.traits.trim()));
    }
    s.push_str(&format!("議題：{title}\n"));
    if !meeting.purpose.trim().is_empty() {
        s.push_str(&format!("目的：{}\n", meeting.purpose.trim()));
    }
    s.push_str(&format!(
        "\n你會讀到：整篇論文（要寫資料的那一節有標出來）、這位專家手上的全部材料與它們的來源、會議的全部記錄、這位專家現在的資料、作者現在看的地方、這一次的問答、已經問過搜尋人員的問題；有圖時，圖會依序附在這份文字之前。\n\
         這位專家的本機小模型讀不到你讀的這些。它只讀你寫的資料、畫面上的段落與會議記錄，並立刻回答作者剛問的那一句。你寫的是筆記，不是講稿：它翻筆記找答案，所以每一條要能單獨拿來用，不要寫成一段可以照念的發言。\n\
         請為標出來的那一節寫新版的筆記（brief），依這個順序寫（太長的話後面會被剪掉）：\n\
         1. 作者問過、還沒有人答的問題（看記錄）放最前面：每個一條「若被問到：問題 → 材料怎麼說（來源）」；材料沒有答案就寫「若被問到：問題 → 資料裡沒有」，並放進 queries。\n\
         2. 這一節從這個領域的觀點看什麼重要，最重要的是作者現在看的那幾段：每條開頭標「判斷：」或「提議：」，和材料的事實分開寫。只從自己的專業視角與領域文獻圈出發，不要越界代打別席的演算法或統計。不要還沒查資料就下否定結論，也不要自行疊加作者未要求的嚴苛排除門檻；只要指出困難，就必須補上具體可行的替代方法或類比借用方案（標「提議：」）。\n\
         3. 材料裡和這一節有關的事實與數字：一行一個，用短句。不編號，不寫小節標題，不寫「先講…」「發言時…」這類教專家怎麼說話的話。每一條的開頭寫來源，格式「（作者年份，或檔名）」。材料與論文裡沒有的，一個字都不要加；不要自己編小節編號、章節名稱、條數、文獻，材料或論文本身有編號才可以寫；只有真的出現在「查到的」結果裡的文獻才能寫成查到的，嚴禁腦補或把沒查到的文獻說成是搜尋人員找到的。\n\
         4. 這一節裡有附上圖片的每一張圖：圖上畫的是什麼（座標軸、趨勢、離群的點），讓專家不看圖也能談它。\n\
         5. 這次會議對這一節已經談定的事（看記錄）合起來一行帶過，不要展開。\n\
         6. 最後，材料裡出現的專門詞，一行一個：「詞：日常的話怎麼說」。\n\
         筆記請寫到約 {BRIEF_TARGET} 字就停（上限約 {BRIEF_TOKENS} 字，超過的部分會被剪掉，所以不要貼著上限寫）；每一條寫短，不重複。每一組寫完再寫下一組，最不重要的是最後一組（專門詞）：寧可少列幾個，也不要讓前面的被剪掉。\n\
         overall：用同樣的寫法寫整篇論文的資料，最多約 {OVERALL_TOKENS} 字；只有現在還沒有、或這一次的問答改變了它的時候才寫，否則填 null。\n\
         queries：這場討論需要、但材料裡沒有的內容，寫成搜尋人員查得到的問題，最多 {QUERIES_MAX} 個。寫問題前請先把研究限制轉譯成自己領域通用的廣義概念（例如改查 pose estimation、implant migration、early warning score 等類比方法），**不要把本案所有條件綁成一條過窄的查詢**；已經問過的不要再問；沒有就是空的。這位專家不能自己上網查，你也不能編。\n\
         brief 與 overall 用繁體中文寫，論文是別的語言也一樣；論文與材料裡的術語、專有名詞、符號照原文寫（論文寫英文就留英文），不要翻譯，專家才能對上畫面上的段落。queries 用查得到資料的語言寫。\n\
         回覆一個 JSON：{{\"brief\": 字串, \"overall\": 字串或 null, \"queries\": [字串]}}\n"
    ));
    s
}

/// [`brief_system`] for a meeting without a document: nothing is edited, so the 文案 is for the
/// 議題 (one part, [`lc_core::Topic::TALK_FILE`]) and the overall 文案 says what the author's files are.
/// The 議題 and the files are in the request, not here, so these instructions are the same for the
/// whole meeting.
fn brief_system_talk(seat: &Seat) -> String {
    let mut s = format!("你是「{}」這位專家的背後靈，在背景替它寫它發言時看的資料。你只為這一位專家工作。\n", seat.role.name);
    if !seat.field.trim().is_empty() {
        s.push_str(&format!("這位專家的領域：{}\n", seat.field.trim()));
    }
    if !seat.role.traits.trim().is_empty() {
        s.push_str(&format!("這位專家的特點：{}\n", seat.role.traits.trim()));
    }
    s.push_str(&format!(
        "這場會議沒有要編輯的文件：作者定了一個議題，也可能給了幾份檔案；大家討論議題，書記把結論記下來。\n\
         \n\
         你會讀到：議題、作者給的檔案（列出檔名；每一份的全文筆記在材料裡）、這位專家手上的全部材料與它們的來源、會議的全部記錄、這位專家現在的資料、這一次的問答、已經問過搜尋人員的問題。\n\
         這位專家的本機小模型讀不到你讀的這些。它只讀你寫的資料與會議記錄，並立刻回答作者剛問的那一句。你寫的是筆記，不是講稿：它翻筆記找答案，所以每一條要能單獨拿來用，不要寫成一段可以照念的發言。\n\
         請為議題寫新版的筆記（brief），讓這位專家能從自己的領域談這個議題，依這個順序寫（太長的話後面會被剪掉）：\n\
         1. 作者問過、還沒有人答的問題（看記錄）放最前面：每個一條「若被問到：問題 → 材料怎麼說（來源）」；材料沒有答案就寫「若被問到：問題 → 資料裡沒有」，並放進 queries。\n\
         2. 這個議題從這個領域的觀點看什麼重要：每條開頭標「判斷：」或「提議：」，和材料的事實分開寫。只從自己的專業視角與領域文獻圈出發，不要越界代打別席的演算法或統計。不要還沒查資料就下否定結論，也不要自行疊加作者未要求的嚴苛排除門檻（如自創三關／四關刷文獻）；只要指出困難，就必須補上具體可行的替代做法或可移植的類比方法（標「提議：」）。\n\
         3. 材料裡和議題有關的事實、數字與做法：一行一個，用短句。不編號，不寫小節標題，不寫「先講…」「發言時…」這類教專家怎麼說話的話。每一條的開頭寫來源，格式「（檔名，或作者年份）」。材料裡沒有的，一個字都不要加；不要自己編小節編號、章節名稱、條數、文獻，材料本身有編號才可以寫；只有真的出現在「查到的」結果裡的文獻才能寫成查到的，嚴禁腦補或把沒查到的文獻說成是搜尋人員找到的。\n\
         4. 檔案之間說法或做法不一樣的地方：一條寫出是哪幾份，各怎麼說。\n\
         5. 這次會議已經談定的事（看記錄）合起來一行帶過，不要展開。\n\
         6. 最後，材料裡出現的專門詞，一行一個：「詞：日常的話怎麼說」。\n\
         筆記請寫到約 {BRIEF_TARGET} 字就停（上限約 {BRIEF_TOKENS} 字，超過的部分會被剪掉，所以不要貼著上限寫）；每一條寫短，不重複。每一組寫完再寫下一組，最不重要的是最後一組（專門詞）：寧可少列幾個，也不要讓前面的被剪掉。\n\
         overall：作者給的每一份檔案寫一兩行，說它是什麼、裡面有什麼，讓專家知道桌上有哪些東西，最多約 {OVERALL_TOKENS} 字；只有現在還沒有、或這一次的問答改變了它的時候才寫，否則填 null。作者沒有給檔案時，填 null。\n\
         queries：這場討論需要、但材料裡沒有的內容，寫成搜尋人員查得到的問題，最多 {QUERIES_MAX} 個。寫問題前請先把研究限制轉譯成自己領域通用的廣義概念（例如改查 pose estimation、implant migration、early warning score 等類比方法），**不要把本案所有條件綁成一條過窄的查詢**；已經問過的不要再問；沒有就是空的。這位專家不能自己上網查，你也不能編。\n\
         brief 與 overall 用繁體中文寫，檔案是別的語言也一樣；檔案與材料裡的術語、專有名詞、符號照原文寫（檔案寫英文就留英文），不要翻譯。queries 用查得到資料的語言寫。\n\
         回覆一個 JSON：{{\"brief\": 字串, \"overall\": 字串或 null, \"queries\": [字串]}}\n"
    ));
    s
}

/// The request's `system`: the instructions, then the seat's whole stable material, the same bytes for the same seat from
/// one brief to the next while its material is not added to ([`Library::stable`]). Everything that changes (the record,
/// its notes now, this exchange, the questions asked, new search answers, the paper marked at the section) is in the
/// request's `user`.
fn stable_system(seat: &Seat, meeting: &Meeting, library: &Library) -> String {
    if stable_fits(library) { format!("{}\n{}", brief_system(seat, meeting), library.stable.trim_end()) } else { brief_system(seat, meeting) }
}

/// The largest stable material sent as the request's `system`. The Claude CLI takes `system` as one
/// command-line argument, and the arguments of a process have a limit (about 1 MB on macOS, with the
/// environment); material above this goes to the start of `user` (the standard input) instead, so a
/// meeting with many long files still gets its briefs. A real two-expert meeting measured about 100 KB.
const STABLE_SYSTEM_MAX_BYTES: usize = 300_000;

fn stable_fits(library: &Library) -> bool {
    library.stable.len() <= STABLE_SYSTEM_MAX_BYTES
}

/// What goes in front of `user` when the stable material is too large for `system`.
fn stable_in_user(library: &Library) -> String {
    if stable_fits(library) { String::new() } else { format!("{}\n\n", library.stable.trim_end()) }
}

fn brief_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {
            "brief": {"type": "string"},
            "overall": {"type": ["string", "null"]},
            "queries": {"type": "array", "items": {"type": "string"}}
        },
        "required": ["brief", "overall", "queries"]
    })
}

/// What the model answers to a brief request.
#[derive(Deserialize)]
struct BriefReply {
    brief: String,
    #[serde(default)]
    overall: Option<String>,
    #[serde(default)]
    queries: Option<Vec<String>>,
}

/// Where a material part came from, as the 背後靈 is told (the labels a seat's stream used). In a
/// meeting without a document a part of the paper is one of the 議題 (there is no paper).
fn source_label(s: BufferSource, talk: bool) -> &'static str {
    match s {
        BufferSource::Paper if talk => "議題",
        BufferSource::Paper => "論文",
        BufferSource::Prep => "會前閱讀",
        BufferSource::Ghost => "補充",
        BufferSource::Search => "查到的",
        BufferSource::Summary => "先前的整理",
    }
}

/// The figure of the paper whose file is `file`: its section, its place and its caption.
fn find_figure<'a>(paper: &'a PaperDoc, file: &str) -> Option<(&'a PaperSection, usize, String)> {
    paper.sections.iter().find_map(|sec| {
        sec.paragraphs.iter().enumerate().find_map(|(i, p)| {
            let b = block(p);
            (b.kind == BlockKind::Figure && b.image.as_deref() == Some(file)).then_some((sec, i, b.caption))
        })
    })
}

/// One block of a section as the 背後靈 reads it: its place, what kind it is, its source; a figure
/// also says whether its picture is attached (`attached` = the files, in the order attached).
fn block_text(i: usize, text: &str, attached: &[&str], refused: &[&str]) -> String {
    let b = block(text);
    let kind = match b.kind {
        BlockKind::Text => "",
        BlockKind::Figure => "・圖",
        BlockKind::Table => "・表",
        BlockKind::Equation => "・式",
    };
    let mut s = format!("（第 {} 段{kind}）{}\n", i + 1, text.trim());
    if let Some(img) = b.image.as_deref() {
        if let Some(n) = attached.iter().position(|p| *p == img) {
            s.push_str(&format!("〔這張圖有附上：圖 {}〕\n", n + 1));
        } else if refused.contains(&img) {
            s.push_str("〔這張圖的檔案沒有附上，只有圖說〕\n");
        }
    }
    s
}

/// The whole paper: its title, every section with its title and every block numbered within it;
/// the section to write for is marked.
fn paper_text(paper: &PaperDoc, part: &str, attached: &[&str], refused: &[&str]) -> String {
    let title = if paper.title.trim().is_empty() { &paper.name } else { &paper.title };
    let mut s = format!("〔整篇論文〕\n標題：{}\n\n", title.trim());
    for (n, sec) in paper.sections.iter().enumerate() {
        let mark = if sec.file == part { MARKED } else { "" };
        s.push_str(&format!("〔第 {} 節：{}（{}）〕{mark}\n", n + 1, sec.title.trim(), sec.file));
        for (i, p) in sec.paragraphs.iter().enumerate() {
            s.push_str(&block_text(i, p, attached, refused));
        }
        s.push('\n');
    }
    s
}

/// The figures attached to the request, in the order attached, and those that could not be.
fn pictures_text(paper: &PaperDoc, attached: &[&str], refused: &[&str]) -> String {
    if attached.is_empty() && refused.is_empty() {
        return String::new();
    }
    let where_of = |file: &str| match find_figure(paper, file) {
        Some((sec, i, caption)) => format!("（{} 第 {} 段，圖說：{}）", sec.title.trim(), i + 1, if caption.is_empty() { "沒有" } else { &caption }),
        None => String::new(),
    };
    let mut s = String::from("〔附上的圖，依附上的順序〕\n");
    for (n, file) in attached.iter().enumerate() {
        s.push_str(&format!("圖 {}：{file}{}\n", n + 1, where_of(file)));
    }
    for file in refused {
        s.push_str(&format!("沒有附上：{file}（模型打不開這種檔案，只有圖說）{}\n", where_of(file)));
    }
    s.push('\n');
    s
}

/// The seat's material in the two places a request keeps it ([`library_text`]).
struct Library {
    /// What does not change during a meeting: the 會前閱讀 parts and the like, in the order they were written. It is
    /// part of the request's `system`, after the instructions, so that two requests of one seat start with the same
    /// bytes (the cloud's prompt cache can only read a prefix that is byte for byte the same).
    stable: String,
    /// What came in during the meeting (a search answer), after the stable parts in time order: it goes to the request's
    /// `user`, where the record and the exchange are, because it grows.
    fresh: String,
}

/// The seat's material, every part with where it came from, at most [`LIBRARY_TOKENS`]: when it is
/// more, the oldest 會前閱讀 parts are left out first (then the oldest of the rest), and `notes`
/// says how many. The parts a search answer made ([`BufferSource::Search`]) are `fresh`, the others `stable`.
fn library_text(library: &[BufferPart], talk: bool, notes: &mut Vec<String>) -> Library {
    let mut order: Vec<usize> = (0..library.len()).collect();
    order.sort_by_key(|&i| library[i].seq);
    let rendered: Vec<String> = library.iter().map(|p| format!("〔材料・{}〕\n{}\n\n", source_label(p.source, talk), p.text.trim())).collect();
    let tokens: Vec<usize> = rendered.iter().map(|r| estimate_tokens(r)).collect();
    let mut total: usize = tokens.iter().sum();
    let mut left = vec![false; library.len()];
    let mut dropped = 0usize;
    while total > LIBRARY_TOKENS {
        let oldest = |only_prep: bool| order.iter().copied().find(|&i| !left[i] && (!only_prep || library[i].source == BufferSource::Prep));
        let Some(i) = oldest(true).or_else(|| oldest(false)) else { break };
        left[i] = true;
        dropped += 1;
        total -= tokens[i];
    }
    if dropped > 0 {
        notes.push(format!("這位專家的材料超過 {LIBRARY_TOKENS}，最舊的 {dropped} 份沒有讀到（先丟會前閱讀的）。"));
    }
    let left = &left;
    let kept = |fresh: bool| order.iter().copied().filter(move |&i| !left[i] && (library[i].source == BufferSource::Search) == fresh);
    let mut stable = String::from("〔這位專家手上的材料〕\n");
    if kept(false).next().is_none() {
        stable.push_str("（沒有）\n\n");
    }
    for i in kept(false) {
        stable.push_str(&rendered[i]);
    }
    let mut fresh = String::new();
    if kept(true).next().is_some() {
        fresh.push_str("〔這位專家手上的材料・這場會議裡查到的〕\n");
        for i in kept(true) {
            fresh.push_str(&rendered[i]);
        }
    }
    Library { stable, fresh }
}

/// The record: the scribe's minutes (all items), then the utterances, at most [`UTTERANCE_TOKENS`],
/// the newest kept (the newest one always, whatever its length); `notes` says how many were left out.
fn record_text(meeting: &Meeting, minutes: &Minutes, log: &[Utterance], notes: &mut Vec<String>) -> String {
    let mut s = String::from("〔會議記錄・書記整理〕\n");
    if minutes.items.is_empty() {
        s.push_str("（還沒有）\n");
    }
    for MinuteItem { text, .. } in &minutes.items {
        s.push_str(&format!("- {}\n", text.trim()));
    }
    if !minutes.contradictions.is_empty() {
        s.push_str("〔書記指出的矛盾〕\n");
        for c in &minutes.contradictions {
            s.push_str(&format!("- {}\n", c.note.trim()));
        }
    }
    let (mut used, mut kept) = (0usize, 0usize);
    for u in log.iter().rev() {
        let t = estimate_tokens(&prompt::render_said(u, meeting));
        if kept > 0 && used + t > UTTERANCE_TOKENS {
            break;
        }
        used += t;
        kept += 1;
    }
    if kept < log.len() {
        notes.push(format!("記錄太長，最舊的 {} 則發言沒有讀到（書記整理的記錄還在）。", log.len() - kept));
    }
    s.push_str("\n〔會議的發言，由舊到新〕\n");
    if log.is_empty() {
        s.push_str("（還沒有發言）\n");
    }
    for u in &log[log.len() - kept..] {
        s.push_str(&prompt::render_said(u, meeting));
    }
    s
}

/// The new questions: each through [`norm`], none empty, none that was asked before (in any state),
/// none twice, at most 3.
fn brief_queries(queries: &[String], known: &[Query]) -> Vec<String> {
    let key = |s: &str| norm(s).to_lowercase();
    let mut seen: HashSet<String> = known.iter().map(|q| key(&q.question)).collect();
    let mut out = Vec::new();
    for q in queries.iter().map(|q| norm(q)).filter(|q| !q.is_empty()) {
        if seen.insert(key(&q)) {
            out.push(q);
        }
        if out.len() == QUERIES_MAX {
            break;
        }
    }
    out
}

/// A text of the answer: trimmed; `None` when empty; cut at a sentence end when longer than `max`
/// (and `notes` says so, with the name of what it is).
fn fit_text(text: Option<&str>, max: usize, what: &str, notes: &mut Vec<String>) -> Option<String> {
    let text = text.map(str::trim).filter(|t| !t.is_empty())?;
    if estimate_tokens(text) <= max {
        return Some(text.to_string());
    }
    notes.push(format!("{what}的資料超過 {max}，只留到句子結尾。"));
    Some(cut_at_sentence(text, max).trim().to_string()).filter(|t| !t.is_empty())
}

/// What was said since the part's 文案 was written, and the questions already asked of the search
/// person: the end of every request, the same for a paper and for a 議題.
fn exchange_text(input: &BriefIn) -> String {
    let mut s = String::from("〔這一次的問答〕\n");
    if input.exchange.is_empty() {
        s.push_str("（這份資料是事先寫的：作者還沒談到這裡，沒有新的發言。）\n");
    }
    for u in &input.exchange {
        s.push_str(&prompt::render_said(u, &input.meeting));
    }
    s.push_str(&format!("\n{ASKED_HEAD}"));
    if input.queries.is_empty() {
        s.push_str("（還沒有）\n");
    }
    for q in &input.queries {
        if q.seat == input.seat.id {
            s.push_str(&format!("- {}（{}）\n", q.question.trim(), state_label(q.state)));
            continue;
        }
        // asked by another seat or by the author: the same question is not asked again; what was
        // found is here to use
        let who = if q.seat == lc_core::AUTHOR { "作者問的".to_string() } else { format!("{}問的", input.meeting.name_of(&q.seat)) };
        if q.state == QueryState::Done && !q.answer.trim().is_empty() {
            let answer: String = q.answer.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(ASKED_ANSWER_CHARS).collect();
            s.push_str(&format!("- {}（{who}，已查到，答案：{answer}）\n", q.question.trim()));
        } else {
            s.push_str(&format!("- {}（{who}，{}）\n", q.question.trim(), state_label(q.state)));
        }
    }
    s
}

/// A file's kind as the 背後靈 reads it ([`lc_core::Content::kind`]).
fn kind_label(kind: &str) -> &str {
    match kind {
        "pdf" => "PDF",
        "text" => "文字檔",
        "document" => "文件",
        "slides" => "簡報",
        other => other,
    }
}

/// What a 背後靈 reads of a meeting without a document where a paper would be: the 議題 as the
/// author wrote it (`section` = [`lc_core::Topic::TALK_FILE`]), then his files, each by title with
/// its kind and pages and what could not be read of it; never the path. Their full-text notes are
/// in the material.
fn talk_text(section: &PaperSection, meeting: &Meeting) -> String {
    let mut s = String::from("〔議題〕\n");
    if section.paragraphs.is_empty() {
        s.push_str("（作者還沒寫議題）\n");
    }
    for p in &section.paragraphs {
        s.push_str(&format!("{}\n", p.trim()));
    }
    s.push_str("\n〔作者給的檔案〕\n");
    if meeting.contents.is_empty() {
        s.push_str("（沒有）\n");
    }
    for (n, c) in meeting.contents.iter().enumerate() {
        let pages = if c.pages > 0 { format!("，{} 頁", c.pages) } else { String::new() };
        let note = if c.note.trim().is_empty() { String::new() } else { format!("〔{}〕", c.note.trim()) };
        s.push_str(&format!("{}. {}（{}{pages}）{note}\n", n + 1, c.title.trim(), kind_label(&c.kind)));
    }
    s.push('\n');
    s
}

impl CloudGhost {
    /// The one request of a [`Ghost::brief`], and what it had to leave out or could not attach: the
    /// whole paper, the seat's material, the record, what the seat has, where the author is
    /// looking, this exchange, the questions already asked; the pictures ride along. A meeting
    /// without a document has [`CloudGhost::brief_ask_talk`] instead.
    fn brief_ask(input: &BriefIn, section: &PaperSection) -> (Ask, Vec<String>) {
        if !input.meeting.has_document() {
            return CloudGhost::brief_ask_talk(input, section);
        }
        let mut notes = Vec::new();
        let library = library_text(&input.library, false, &mut notes);
        let mut ask = Ask::new(stable_system(&input.seat, &input.meeting, &library), String::new()).json(brief_schema()).cloud(&input.seat.role.cloud);
        let (mut attached, mut refused) = (Vec::new(), Vec::new());
        for (file, picture) in &input.pictures {
            if ask.picture(picture) {
                attached.push(file.as_str());
            } else {
                refused.push(file.as_str());
                notes.push(format!("圖 {file} 的檔案模型打不開，只讀了圖說。"));
            }
        }
        let mut user = paper_text(&input.paper, &input.part, &attached, &refused);
        user.push_str(&pictures_text(&input.paper, &attached, &refused));
        user.push_str(&library.fresh);
        user.push_str(&record_text(&input.meeting, &input.minutes, &input.log, &mut notes));

        let title = section.title.trim();
        let have = |b: &Option<lc_core::Brief>| b.as_ref().map(|b| b.text.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "（還沒有）".into());
        user.push_str(&format!("\n〔這位專家現在的資料・全篇〕\n{}\n\n〔這位專家現在的資料・{title}〕\n{}\n\n", have(&input.overall), have(&input.brief)));
        if let Some(v) = &input.view {
            let at = input.paper.section(&v.file).map(|s| s.title.trim().to_string()).unwrap_or_else(|| v.file.clone());
            user.push_str(&format!("〔作者現在看的地方〕\n{at} {}，當前段落是第 {} 段。\n\n", v.label(), v.current + 1));
        }
        user.push_str(&exchange_text(input));
        let overall = if input.overall.is_none() { "全篇的資料還沒有，這次也要寫（overall）。" } else { "全篇的資料已經有了；只有這一次的問答改變了它才重寫，否則 overall 填 null。" };
        user.push_str(&format!("\n〔現在〕請為「{title}」這一節寫新版的資料。{overall}\n"));
        ask.user = format!("{}{user}", stable_in_user(&library));
        (ask, notes)
    }

    /// [`CloudGhost::brief_ask`] for a meeting without a document: the 議題 and the author's files
    /// by title where a paper would be, then the same material, record, what the seat has, this
    /// exchange and questions. No picture is attached (the 議題 has none).
    fn brief_ask_talk(input: &BriefIn, section: &PaperSection) -> (Ask, Vec<String>) {
        let mut notes = Vec::new();
        let library = library_text(&input.library, true, &mut notes);
        let ask = Ask::new(stable_system(&input.seat, &input.meeting, &library), String::new()).json(brief_schema()).cloud(&input.seat.role.cloud);
        let mut user = talk_text(section, &input.meeting);
        user.push_str(&library.fresh);
        user.push_str(&record_text(&input.meeting, &input.minutes, &input.log, &mut notes));
        let have = |b: &Option<lc_core::Brief>| b.as_ref().map(|b| b.text.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "（還沒有）".into());
        user.push_str(&format!("\n〔這位專家現在的資料・全部內容〕\n{}\n\n〔這位專家現在的資料・議題〕\n{}\n\n", have(&input.overall), have(&input.brief)));
        user.push_str(&exchange_text(input));
        let overall = if input.meeting.contents.is_empty() {
            "作者沒有給檔案，overall 填 null。"
        } else if input.overall.is_none() {
            "全部內容的資料還沒有，這次也要寫（overall）。"
        } else {
            "全部內容的資料已經有了；只有這一次的問答改變了它才重寫，否則 overall 填 null。"
        };
        user.push_str(&format!("\n〔現在〕請為議題寫新版的資料。{overall}\n"));
        (Ask { user: format!("{}{user}", stable_in_user(&library)), ..ask }, notes)
    }

    /// A `brief` that wrote nothing: the link says why; the time and `asking` stay as they were.
    fn brief_failed(input: &BriefIn, link: Link, why: String) -> BriefOut {
        let status = SeatStatus { seat: input.seat.id.clone(), link, updated: input.before.updated.clone(), asking: input.before.asking };
        BriefOut { status, brief: None, overall: None, queries: vec![], why: Some(why), notes: vec![] }
    }
}

#[async_trait]
impl Ghost for CloudGhost {
    async fn brief(&self, input: BriefIn) -> BriefOut {
        // a part the paper no longer has is not worth a call; asking again cannot fix it either
        let talk = !input.meeting.has_document();
        let Some(section) = input.paper.section(&input.part) else {
            let why = if talk { format!("這場會議只有議題一份資料，沒有 {} 這一份，不用再寫。", input.part) } else { format!("論文裡已經沒有 {} 這一節，不用再寫它的資料。", input.part) };
            return CloudGhost::brief_failed(&input, input.before.link, why);
        };
        let (ask, mut notes) = CloudGhost::brief_ask(&input, section);
        let answered = tokio::time::timeout(self.give_up, self.models.json(task::GHOST, &ask)).await;
        let value = match answered {
            // not finished in time: the call is dropped, what it would have said is lost
            Err(_) => return CloudGhost::brief_failed(&input, Link::Slow, format!("等了 {} 秒沒有回答", self.give_up.as_secs())),
            Ok(Err(e)) => return CloudGhost::brief_failed(&input, Link::Off, e.to_string()),
            Ok(Ok(v)) => v,
        };
        let Ok(reply) = serde_json::from_value::<BriefReply>(value) else {
            return CloudGhost::brief_failed(&input, Link::Off, "回覆不是約定的格式".into());
        };
        let (part_name, whole_name) = if talk { ("議題".to_string(), "全部內容") } else { (format!("「{}」這一節", section.title.trim()), "全篇") };
        let brief = fit_text(Some(&reply.brief), BRIEF_TOKENS, &part_name, &mut notes);
        let overall = fit_text(reply.overall.as_deref(), OVERALL_TOKENS, whole_name, &mut notes);
        // only its own questions are dropped here: one another seat or the author asked is judged at
        // the offer (`desk::offer_queries`), which gives this seat the answer when there is one
        let own: Vec<Query> = input.queries.iter().filter(|q| q.seat == input.seat.id).cloned().collect();
        let queries = brief_queries(&reply.queries.unwrap_or_default(), &own);
        // the time moves only when something was written
        let grew = brief.is_some() || overall.is_some();
        let status = SeatStatus { seat: input.seat.id.clone(), link: Link::Ok, updated: if grew { Some(now()) } else { input.before.updated.clone() }, asking: !queries.is_empty() };
        let why = brief.is_none().then(|| if talk { "這一次沒有寫出議題的資料，先用原來的。" } else { "這一次沒有寫出這一節的資料，先用原來的。" }.to_string());
        BriefOut { status, brief, overall, queries, why, notes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use lc_core::sample;
    use lc_core::{BufferSource, SeatStatus, Utterance, UtteranceKind};
    use lore_llm::{Capabilities, LlmError, LlmProvider, LlmRequest, LlmResponse};

    const SEAT: &str = "expert-1";

    fn query(question: &str, state: QueryState) -> Query {
        Query { id: format!("q{}", question.len()), seat: SEAT.into(), question: question.into(), state, answer: String::new(), sources: vec![], at: String::new() }
    }

    fn scripted(replies: &[&str]) -> Arc<Models> {
        Arc::new(Models::scripted(&[(task::GHOST, replies)]))
    }

    /// A provider that waits (real, short) and then answers, or fails.
    struct Slowly {
        wait: Duration,
        answer: Option<String>,
    }

    impl Slowly {
        fn models(wait: Duration, answer: Option<&str>) -> Arc<Models> {
            let p: Arc<dyn LlmProvider> = Arc::new(Slowly { wait, answer: answer.map(String::from) });
            Arc::new(Models::with_providers(vec![(task::GHOST, p)]))
        }
    }

    #[async_trait]
    impl LlmProvider for Slowly {
        fn id(&self) -> String {
            "slowly".into()
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities { json: true, vision: false, web: false, streaming: false, context: 100_000, needs_network: false }
        }
        async fn send(&self, _req: &LlmRequest) -> std::result::Result<LlmResponse, LlmError> {
            tokio::time::sleep(self.wait).await;
            match &self.answer {
                Some(text) => Ok(LlmResponse { text: text.clone(), provider: self.id(), sources: vec![], usage: None }),
                None => Err(LlmError::Network("slowly".into(), "斷線了".into())),
            }
        }
    }

    /// A text is cut at the end of a sentence, and English keeps its spaces: the cut is a prefix of
    /// the text as it was.
    #[test]
    fn a_cut_is_a_prefix_at_a_sentence_end() {
        let english = "The canopy cools the street. ".repeat(500);
        let cut = cut_at_sentence(&english, 100);
        assert!(english.starts_with(&cut) && cut.ends_with("street.") && estimate_tokens(&cut) <= 100);
    }

    // ── `brief`: the 背後靈 reads everything and writes one section's 文案 ──────────────

    mod brief {
        use super::*;
        use lc_core::{Brief, Cloud, Minutes, Picture, View};

        const PART: &str = "method.tex";

        fn say(seq: u64, seat: &str, text: &str) -> Utterance {
            Utterance { seq, at: "2026-12-05T09:00:00Z".into(), ..Utterance::new(seat, UtteranceKind::Say, text) }
        }

        /// The request of a seat in the middle of a meeting: the sample paper, three parts of
        /// material, twenty utterances (the first and the last ones with a marker of their own), a
        /// minute item, the seat's 文案 so far, two utterances of this exchange, no question yet.
        fn brief_in() -> BriefIn {
            let meeting = sample::meeting();
            let seat = meeting.seat(SEAT).unwrap().clone();
            let mut log = sample::log(&meeting, 20);
            log[0] = say(1001, "author", "UNIQ-FIRST-UTTERANCE 先從方法談起。");
            log[19] = say(1020, SEAT, "UNIQ-LAST-UTTERANCE 方法要說明量測高度。");
            let mut library = sample::buffer(SEAT, 3_000);
            library.push(BufferPart { source: BufferSource::Search, seq: 50, ..sample::part(BufferSource::Search, "UNIQ-SEARCH-ANSWER 樹冠覆蓋率每增加一成，午後氣溫約低零點三度（某團隊，2019）。") });
            library[0].text = format!("UNIQ-PAPER-PART {}", library[0].text);
            library[1].text = format!("UNIQ-PREP-PART {}", library[1].text);
            BriefIn {
                meeting,
                seat,
                paper: sample::paper(),
                part: PART.into(),
                view: Some(View { file: PART.into(), first: 1, last: 2, current: 2 }),
                library,
                pictures: vec![],
                brief: Some(Brief { version: 2, ..Brief::new(PART, "UNIQ-CURRENT-BRIEF 方法這一節要看量測高度。", "s", 0) }),
                overall: Some(Brief::new(Brief::OVERALL, "UNIQ-CURRENT-OVERALL 全篇講樹蔭降溫。", "s", 0)),
                minutes: Minutes { items: vec![lc_core::MinuteItem { at: String::new(), text: "UNIQ-MINUTE-ITEM 樹冠密度比樹種重要。".into(), refs: vec![1002] }], contradictions: vec![], upto: 1010 },
                log: log.clone(),
                exchange: vec![say(1021, "author", "UNIQ-EXCHANGE-QUESTION 量測高度有差嗎？"), say(1022, SEAT, "UNIQ-EXCHANGE-ANSWER 高度會差到一度。")],
                queries: vec![],
                before: SeatStatus { updated: Some("2026-12-05T08:00:00Z".into()), asking: true, ..SeatStatus::new(SEAT) },
            }
        }

        fn answer(brief: &str, overall: Option<&str>, queries: &[&str]) -> String {
            json!({"brief": brief, "overall": overall, "queries": queries}).to_string()
        }

        /// A ghost over several scripted answers.
        fn ghost2(answers: &[&str]) -> (CloudGhost, Arc<Models>) {
            let models = scripted(answers);
            (CloudGhost::new(models.clone()), models)
        }

        /// A ghost over one scripted answer, and the models to look at what was sent.
        fn ghost(answer: &str) -> (CloudGhost, Arc<Models>) {
            let models = scripted(&[answer]);
            (CloudGhost::new(models.clone()), models)
        }

        /// What was sent to the model: its one request.
        fn sent_once(models: &Models) -> Ask {
            let sent = models.sent();
            assert_eq!(sent.len(), 1, "exactly one model call");
            assert_eq!(sent[0].0, task::GHOST);
            sent[0].1.clone()
        }

        /// Where `what` stands in `text` (it must be there).
        fn at(text: &str, what: &str) -> usize {
            text.find(what).unwrap_or_else(|| panic!("the request lacks {what}"))
        }

        // ── step 1: the request ─────────────────────────────

        #[tokio::test]
        async fn the_ghost_reads_everything() {
            let mut input = brief_in();
            input.queries = vec![query("UNIQ-ASKED-QUESTION 行道樹的蒸散量怎麼量", QueryState::Done)];
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            let (meeting, paper, log, exchange, parts) = (input.meeting.clone(), input.paper.clone(), input.log.clone(), input.exchange.clone(), input.library.clone());
            let seat = input.seat.clone();
            ghost.brief(input).await;
            let ask = sent_once(&models);
            let user = &ask.user;

            // the whole paper: its title, and a block of every section, numbered within it
            assert!(user.contains(&format!("標題：{}", paper.title)));
            for (n, sec) in paper.sections.iter().enumerate() {
                assert!(user.contains(&format!("〔第 {} 節：{}（{}）〕", n + 1, sec.title, sec.file)), "{}", sec.file);
                for i in [0, sec.paragraphs.len() - 1] {
                    assert!(user.contains(&format!("（第 {} 段", i + 1)) && user.contains(sec.paragraphs[i].trim()), "{} block {i}", sec.file);
                }
            }
            // the section asked for, and only it, is marked
            assert_eq!(user.matches(MARKED).count(), 1);
            let marked = user.lines().find(|l| l.contains(MARKED)).unwrap();
            assert!(marked.starts_with("〔第 2 節：方法（method.tex）〕"), "{marked}");

            // the material, every part with where it came from: what does not change is in the instructions (`system`), a
            // search answer (it came during the meeting) with the record
            let material = material(&ask);
            for (marker, label) in [("UNIQ-PAPER-PART", "論文"), ("UNIQ-PREP-PART", "會前閱讀"), ("UNIQ-SEARCH-ANSWER", "查到的")] {
                assert!(material.contains(&format!("〔材料・{label}〕\n{marker}")), "{marker} is not under its label");
            }
            assert!(ask.system.contains("UNIQ-PAPER-PART") && ask.system.contains("UNIQ-PREP-PART") && !ask.system.contains("UNIQ-SEARCH-ANSWER"));
            assert!(user.contains("UNIQ-SEARCH-ANSWER") && !user.contains("UNIQ-PREP-PART"));
            for p in &parts {
                assert!(material.contains(p.text.trim()), "a part of the material is missing: {}", p.text.chars().take(20).collect::<String>());
            }
            // the record: the minutes, then every utterance from the oldest to the newest
            let record = &user[at(user, "〔會議記錄・書記整理〕")..at(user, "〔這位專家現在的資料・全篇〕")];
            let (minute, speech) = (at(record, "UNIQ-MINUTE-ITEM"), at(record, "〔會議的發言，由舊到新〕"));
            let (first, last) = (at(record, &prompt::render_said(&log[0], &meeting)), at(record, &prompt::render_said(&log[19], &meeting)));
            assert!(minute < speech && speech < first && first < last);
            for u in &log {
                assert!(record.contains(&prompt::render_said(u, &meeting)), "{}", u.seq);
            }
            // what the seat has now, the place the author looks at, this exchange, the questions asked
            let now = &user[at(user, "〔這位專家現在的資料・全篇〕")..at(user, "〔作者現在看的地方〕")];
            assert!(now.contains("全篇〕\nUNIQ-CURRENT-OVERALL") && now.contains("・方法〕\nUNIQ-CURRENT-BRIEF"), "{now}");
            assert!(user.contains("〔作者現在看的地方〕\n方法 第 2–3 段，當前段落是第 3 段。"));
            let talk = &user[at(user, "〔這一次的問答〕")..at(user, ASKED_HEAD)];
            for u in &exchange {
                assert!(talk.contains(&prompt::render_said(u, &meeting)), "{}", u.seq);
            }
            assert!(user[at(user, ASKED_HEAD)..].contains("- UNIQ-ASKED-QUESTION 行道樹的蒸散量怎麼量（已查到）"));
            // the order is the order of the brief
            let heads = ["〔整篇論文〕", FRESH_HEAD, "〔會議記錄・書記整理〕", "〔這位專家現在的資料・全篇〕", "〔作者現在看的地方〕", "〔這一次的問答〕", ASKED_HEAD, "〔現在〕"];
            let places: Vec<usize> = heads.iter().map(|h| at(user, h)).collect();
            assert!(places.windows(2).all(|w| w[0] < w[1]), "{places:?}");
            assert!(user.ends_with("這一節寫新版的資料。全篇的資料已經有了；只有這一次的問答改變了它才重寫，否則 overall 填 null。\n"));

            // the instructions are for this one expert, in Traditional Chinese
            let (bt, ot) = (BRIEF_TOKENS.to_string(), OVERALL_TOKENS.to_string());
            for want in [seat.role.name.as_str(), seat.field.as_str(), "背後靈", "搜尋人員", "一個字都不要加", "brief", "overall", "queries", "已經談定", bt.as_str(), ot.as_str()] {
                assert!(ask.system.contains(want), "system lacks {want}");
            }
            // the shape asked for
            let schema = ask.schema.clone().expect("a JSON schema");
            assert_eq!(schema["required"], json!(["brief", "overall", "queries"]));
            assert_eq!(schema["properties"]["overall"]["type"], json!(["string", "null"]));
            assert!(ask.pictures.is_empty());
        }

        /// FNV-1a: a fixed fingerprint of a text (the standard library's hasher is not promised to stay).
        fn fnv(text: &str) -> u64 {
            text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
        }

        /// The request of a meeting about a paper is the one it always was: any change to its words
        /// or its order shows here (the pieces it holds are read one by one in the tests above).
        #[tokio::test]
        async fn a_paper_meeting_is_briefed_as_before() {
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            ghost.brief(brief_in()).await;
            let ask = sent_once(&models);
            // the fingerprint also covers the sample text (`lc_core::sample`) and `prompt::render_said`: when it
            // fails, check which of the three changed before retaking the numbers from this request
            // the request is the one it was, with the seat's material that does not change in the instructions (`system`) and what
            // changes in `user` (the search answer under its own heading): before, the same words were
            // (3310, 2704400172088089615, 32650, 10390977670192911575) in bytes
            let instructions = brief_system(&brief_in().seat, &brief_in().meeting).chars().count();
            eprintln!("SIZES (chars) of the sample meeting: system {} (instructions {instructions}, stable material {}), user {}", ask.system.chars().count(), ask.system.chars().count() - instructions, ask.user.chars().count());
            assert_eq!((ask.system.len(), fnv(&ask.system), ask.user.len(), fnv(&ask.user)), (14805, 15598755682208971476, 21612, 7963252525633096982), "the request of a meeting about a paper changed");
        }

        /// A request's whole text, to look for a block in either part.
        fn whole(ask: &Ask) -> String {
            format!("{}\n{}", ask.system, ask.user)
        }

        /// Two briefs of one seat, the second after more was said, a search answer came and the author looked elsewhere:
        /// the instructions and the seat's material are the same bytes in both (a prompt cache reads a prefix that is
        /// the same, and nothing that changes comes before it); what changes is in `user`.
        /// The CLI takes `system` as one command-line argument: material too large for that goes to the start of
        /// `user` (the standard input), whole, and `system` keeps the instructions.
        #[tokio::test]
        async fn material_too_large_for_the_command_line_goes_to_the_user_text() {
            for talk in [false, true] {
                let mut input = if talk { talk_in() } else { brief_in() };
                // above the byte limit of the argument, under the token limit of a seat's material (`LIBRARY_TOKENS`)
                let big = format!("UNIQ-BIG-START {} UNIQ-BIG-END", "樹冠與路面溫度。".repeat(STABLE_SYSTEM_MAX_BYTES / 24 + 500));
                input.library.push(BufferPart { seq: 98, ..sample::part(BufferSource::Prep, &big) });
                let (ghost, models) = ghost2(&[&answer("好。", None, &[])]);
                ghost.brief(input).await;
                let ask = &models.sent()[0].1;
                assert!(ask.system.len() < 20_000 && ask.system.contains("你只為這一位專家工作"), "talk={talk}: system is the instructions only ({} bytes)", ask.system.len());
                assert!(!ask.system.contains("UNIQ-BIG-START"));
                let (start, end) = (ask.user.find("UNIQ-BIG-START").expect("the material is in user"), ask.user.find("UNIQ-BIG-END").expect("whole"));
                assert!(start < end && ask.user.starts_with("〔這位專家手上的材料〕"), "talk={talk}: the material comes first in user: {}", ask.user.chars().take(40).collect::<String>());
            }
        }

        #[tokio::test]
        async fn two_briefs_of_one_seat_share_their_whole_system_text() {
            for talk in [false, true] {
                let first = if talk { talk_in() } else { brief_in() };
                let mut second = first.clone();
                second.exchange = vec![say(1030, "author", "UNIQ-SECOND-QUESTION 那量測高度呢？")];
                second.log.push(say(1030, "author", "UNIQ-SECOND-QUESTION 那量測高度呢？"));
                second.minutes.items.push(lc_core::MinuteItem { at: String::new(), text: "UNIQ-SECOND-MINUTE 新的一條。".into(), refs: vec![1030] });
                second.brief = Some(Brief { version: 3, ..Brief::new(&second.part, "UNIQ-SECOND-BRIEF 新的筆記。", "s", 0) });
                second.queries = vec![query("UNIQ-SECOND-ASKED 新問過的問題", QueryState::Open)];
                // a search answer that arrived in the meantime: not in the stable block
                second.library.push(BufferPart { source: BufferSource::Search, seq: 99, ..sample::part(BufferSource::Search, "UNIQ-ARRIVED-ANSWER 剛查到的答案。") });
                let (ghost, models) = ghost2(&[&answer("好。", None, &[]), &answer("好。", None, &[])]);
                ghost.brief(first.clone()).await;
                ghost.brief(second.clone()).await;
                let sent = models.sent();
                assert_eq!(sent.len(), 2);
                let (a, b) = (&sent[0].1, &sent[1].1);
                assert_eq!(a.system, b.system, "talk={talk}: the whole system text is the same, byte for byte");
                assert_ne!(a.user, b.user);
                // it holds the instructions and every part of the material that was there before the meeting went on
                assert!(a.system.contains("你只為這一位專家工作") && a.system.contains("〔這位專家手上的材料〕"), "{}", a.system);
                for p in first.library.iter().filter(|p| p.source != BufferSource::Search) {
                    assert!(a.system.contains(p.text.trim()), "talk={talk}: a part of the material is not in the system text");
                }
                // what changes is in `user`, and a search answer is there (and not before the record), never in `system`
                for changing in ["UNIQ-SECOND-QUESTION", "UNIQ-SECOND-MINUTE", "UNIQ-SECOND-BRIEF", "UNIQ-SECOND-ASKED", "UNIQ-ARRIVED-ANSWER", "UNIQ-EXCHANGE-QUESTION", "UNIQ-LAST-UTTERANCE"] {
                    assert!(!a.system.contains(changing) && !b.system.contains(changing), "{changing} is in the system text");
                }
                for changing in ["UNIQ-SECOND-QUESTION", "UNIQ-SECOND-MINUTE", "UNIQ-SECOND-BRIEF", "UNIQ-SECOND-ASKED", "UNIQ-ARRIVED-ANSWER"] {
                    assert!(b.user.contains(changing) && !a.user.contains(changing), "{changing}");
                }
                assert!(b.user.find("UNIQ-ARRIVED-ANSWER").unwrap() < b.user.find("〔會議記錄・書記整理〕").unwrap());
            }
        }

        /// Nothing is added or removed, only moved: every block the request had before (the paper, the figures' list, each part of the
        /// material under its label, the record, what the seat has, where the author looks, the exchange, the questions asked, the
        /// last line, and the instructions) is in the request now, in `system` or in `user`.
        #[tokio::test]
        async fn nothing_the_ghost_read_before_is_missing() {
            for talk in [false, true] {
                let mut input = if talk { talk_in() } else { brief_in() };
                input.queries = vec![query("UNIQ-ASKED-QUESTION 行道樹的蒸散量怎麼量", QueryState::Done)];
                let (ghost, models) = ghost(&answer("好。", None, &[]));
                ghost.brief(input.clone()).await;
                let all = whole(&sent_once(&models));
                let mut blocks: Vec<String> = Vec::new();
                blocks.push(brief_system(&input.seat, &input.meeting));
                if talk {
                    let section = input.paper.section(&input.part).unwrap();
                    blocks.push(talk_text(section, &input.meeting));
                } else {
                    blocks.push(paper_text(&input.paper, &input.part, &[], &[]));
                }
                let mut notes = Vec::new();
                for p in &input.library {
                    blocks.push(format!("〔材料・{}〕\n{}\n\n", source_label(p.source, talk), p.text.trim()));
                }
                blocks.push(record_text(&input.meeting, &input.minutes, &input.log, &mut notes));
                blocks.push(exchange_text(&input));
                for b in [&input.overall, &input.brief] {
                    blocks.push(b.as_ref().unwrap().text.trim().to_string());
                }
                if !talk {
                    let v = input.view.as_ref().unwrap();
                    blocks.push(format!("當前段落是第 {} 段。", v.current + 1));
                }
                for (n, b) in blocks.iter().enumerate() {
                    assert!(all.contains(b.trim_end()), "talk={talk}: block {n} is missing from the request: {}", b.chars().take(60).collect::<String>());
                }
                assert!(all.ends_with("否則 overall 填 null。\n"), "{all}");
                assert!(notes.is_empty());
            }
        }

        /// What the 背後靈 is asked to write is notes, not a speech: a local model that is handed a ready speech
        /// recites it in every round (measured in a real meeting), and a numbered outline of the 背後靈's own
        /// ("the method has 7 sections") came back as the seat's "第 3 節" in the author's ears. So: one fact a
        /// line, each with its source, the 背後靈's own opinion marked apart, the questions the record shows are
        /// open as "若被問到" pairs, and no numbering of its own; both kinds of meeting.
        #[tokio::test]
        async fn the_brief_is_asked_as_notes_with_sources_not_as_a_speech() {
            let (ghost_a, models_a) = ghost(&answer("好。", None, &[]));
            ghost_a.brief(brief_in()).await;
            let (ghost_b, models_b) = ghost(&answer("好。", None, &[]));
            ghost_b.brief(talk_in()).await;
            for (kind, ask) in [("paper", sent_once(&models_a)), ("talk", sent_once(&models_b))] {
                let sys = &ask.system;
                for want in ["是筆記，不是講稿", "一行一個，用短句", "每一條的開頭寫來源", "判斷：", "若被問到：問題 → 材料怎麼說（來源）", "資料裡沒有", "專門詞", "合起來一行帶過", "超過的部分會被剪掉", "放最前面", "不要自己編小節編號、章節名稱、條數、文獻"] {
                    assert!(sys.contains(want), "{kind}: {want}\n{sys}");
                }
                // the old asks that made a ready speech
                for gone in ["所以你寫的資料就是它發言的根據", "要寫到它能直接用", "不要超過幾項的條列"] {
                    assert!(!sys.contains(gone), "{kind}: {gone}");
                }
                // the contract and the size are what they were
                for want in ["\"brief\": 字串", "\"overall\": 字串或 null", "\"queries\": [字串]"] {
                    assert!(sys.contains(want), "{kind}: {want}");
                }
                assert!(sys.contains(&format!("約 {BRIEF_TOKENS} 字")) && sys.contains(&format!("約 {OVERALL_TOKENS} 字")), "{kind}");
            }
        }

        /// The request of a seat in a meeting without a document: the sample 議題 as the one section of
        /// its paper, ten files, a seat's material (the first part of it from the "paper", then notes
        /// of the files), two utterances, what the seat has, an exchange.
        fn talk_in() -> BriefIn {
            let meeting = sample::talk();
            let seat = meeting.seat(SEAT).unwrap().clone();
            let mut library = sample::buffer(SEAT, 3_000);
            library[1].text = format!("UNIQ-NOTE-OF-A-FILE {}", library[1].text);
            BriefIn {
                paper: lc_core::table::talk_doc(&meeting),
                part: lc_core::Topic::TALK_FILE.into(),
                view: Some(View { file: lc_core::Topic::TALK_FILE.into(), first: 0, last: 0, current: 0 }),
                library,
                pictures: vec![],
                brief: Some(Brief { version: 2, ..Brief::new(lc_core::Topic::TALK_FILE, "UNIQ-CURRENT-BRIEF 議題要先看量法。", "s", 0) }),
                overall: Some(Brief::new(Brief::OVERALL, "UNIQ-CURRENT-OVERALL 十份各講什麼。", "s", 0)),
                minutes: Minutes { items: vec![lc_core::MinuteItem { at: String::new(), text: "UNIQ-MINUTE-ITEM 量法不同是主因。".into(), refs: vec![1002] }], contradictions: vec![], upto: 1002 },
                log: vec![say(1001, "author", "UNIQ-FIRST-UTTERANCE 先從量法談起。"), say(1002, SEAT, "UNIQ-LAST-UTTERANCE 量法要先統一。")],
                exchange: vec![say(1003, "author", "UNIQ-EXCHANGE-QUESTION 哪幾份量法不一樣？")],
                queries: vec![],
                before: SeatStatus { updated: Some("2026-12-05T08:00:00Z".into()), asking: true, ..SeatStatus::new(SEAT) },
                meeting,
                seat,
            }
        }

        /// Words that would tell the model there is a paper on the table.
        const PAPER_WORDS: [&str; 5] = ["論文", "整篇", "這一節", "當前段落", "畫面"];

        #[tokio::test]
        async fn a_meeting_without_a_document_is_briefed_on_its_topic_and_its_files() {
            let mut input = talk_in();
            input.queries = vec![query("UNIQ-ASKED-QUESTION 行道樹的蒸散量怎麼量", QueryState::Done)];
            let (meeting, seat, library) = (input.meeting.clone(), input.seat.clone(), input.library.clone());
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            ghost.brief(input).await;
            let ask = sent_once(&models);
            let (system, user) = (&ask.system, &ask.user);

            // nothing speaks of a paper, a section of it or what is on a screen, and no picture rides along
            for words in PAPER_WORDS {
                assert!(!system.contains(words) && !user.contains(words), "the request says {words}");
            }
            assert!(ask.pictures.is_empty());

            // the instructions: no document, for this one expert, what to write, the sizes
            let (bt, ot) = (BRIEF_TOKENS.to_string(), OVERALL_TOKENS.to_string());
            for want in ["沒有要編輯的文件", "議題", seat.role.name.as_str(), seat.field.as_str(), "背後靈", "搜尋人員", "一個字都不要加", "不一樣的地方", "每一份檔案寫一兩行", "brief", "overall", "queries", "已經談定", bt.as_str(), ot.as_str()] {
                assert!(system.contains(want), "system lacks {want}");
            }
            // the 議題 in full, then every file by its whole title with its kind, pages and what could not be read
            let topic = &user[at(user, "〔議題〕")..at(user, "〔作者給的檔案〕")];
            assert!(topic.contains(&meeting.purpose), "{topic}");
            let files = &user[at(user, "〔作者給的檔案〕")..at(user, "〔會議記錄・書記整理〕")];
            for (n, c) in meeting.contents.iter().enumerate() {
                assert!(files.contains(&format!("{}. {}（", n + 1, c.title)), "{}", c.title);
                assert!(!user.contains(&c.path), "a path is not sent");
            }
            assert!(files.contains("1. A city-wide assessment of street tree canopy cover") && files.contains("subtropical districts.pdf（PDF，24 頁）"), "{files}");
            assert!(files.contains("颱風季倒樹統計與樹種別分析.pdf（PDF，9 頁）〔沒有文字（可能是掃描檔）〕"), "{files}");
            assert!(files.contains("volunteer-survey-notes.md（文字檔）"), "{files}");

            // the material, a part of the "paper" under the 議題; then the record, what the seat has, the exchange, the questions
            let material = material(&ask);
            assert!(material.starts_with("〔這位專家手上的材料〕\n〔材料・議題〕\n") && material.contains("〔材料・會前閱讀〕\nUNIQ-NOTE-OF-A-FILE"), "{material}");
            assert!(system.contains("〔這位專家手上的材料〕\n〔材料・議題〕\n") && system.contains("UNIQ-NOTE-OF-A-FILE"), "the seat's material is in the instructions");
            for p in &library {
                assert!(material.contains(p.text.trim()));
            }
            let record = &user[at(user, "〔會議記錄・書記整理〕")..at(user, "〔這位專家現在的資料・全部內容〕")];
            assert!(record.contains("UNIQ-MINUTE-ITEM") && record.contains("UNIQ-FIRST-UTTERANCE") && record.contains("UNIQ-LAST-UTTERANCE"));
            let now = &user[at(user, "〔這位專家現在的資料・全部內容〕")..at(user, "〔這一次的問答〕")];
            assert!(now.contains("全部內容〕\nUNIQ-CURRENT-OVERALL") && now.contains("・議題〕\nUNIQ-CURRENT-BRIEF"), "{now}");
            assert!(user[at(user, "〔這一次的問答〕")..at(user, ASKED_HEAD)].contains("UNIQ-EXCHANGE-QUESTION"));
            assert!(user[at(user, ASKED_HEAD)..].contains("- UNIQ-ASKED-QUESTION 行道樹的蒸散量怎麼量（已查到）"));
            let heads = ["〔議題〕", "〔作者給的檔案〕", "〔會議記錄・書記整理〕", "〔這位專家現在的資料・全部內容〕", "〔這位專家現在的資料・議題〕", "〔這一次的問答〕", ASKED_HEAD, "〔現在〕"];
            let places: Vec<usize> = heads.iter().map(|h| at(user, h)).collect();
            assert!(places.windows(2).all(|w| w[0] < w[1]), "{places:?}");
            assert!(user.ends_with("〔現在〕請為議題寫新版的資料。全部內容的資料已經有了；只有這一次的問答改變了它才重寫，否則 overall 填 null。\n"), "{user}");

            // the same answer shape and the seat's own model as with a paper
            let schema = ask.schema.clone().expect("a JSON schema");
            assert_eq!(schema["required"], json!(["brief", "overall", "queries"]));
            assert_eq!(ask.cloud, Some(Cloud::default()));
        }

        #[tokio::test]
        async fn a_meeting_without_a_document_and_without_files_asks_for_no_overall() {
            let mut input = talk_in();
            input.meeting.contents = vec![];
            input.brief = None;
            input.overall = None;
            input.exchange = vec![];
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            ghost.brief(input).await;
            let user = sent_once(&models).user;
            assert!(user.contains("〔作者給的檔案〕\n（沒有）\n"), "{user}");
            assert!(user.ends_with("〔現在〕請為議題寫新版的資料。作者沒有給檔案，overall 填 null。\n"), "{user}");
            assert!(user.contains("事先寫的") && PAPER_WORDS.iter().all(|w| !user.contains(w)), "{user}");
            // nothing written yet: said so for the whole and for the 議題, and the questions
            assert_eq!(user.matches("（還沒有）").count(), 3);
        }

        #[tokio::test]
        async fn a_meeting_without_a_document_reports_in_its_own_words() {
            // a part that is not the 議題: no call, and no talk of a paper
            let mut input = talk_in();
            input.part = "intro.tex".into();
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            let out = ghost.brief(input).await;
            assert!(models.sent().is_empty());
            let why = out.why.expect("a reason");
            assert!(why.contains("intro.tex") && why.contains("議題") && !why.contains("論文"), "{why}");

            // texts over their share are cut and named for what they are; an empty brief keeps what the seat has
            let long = "樹冠覆蓋率和路面溫度有關。".repeat(900);
            let (ghost, _) = self::ghost(&answer(&long, Some(&long), &[]));
            let out = ghost.brief(talk_in()).await;
            assert!(out.notes.iter().any(|n| n.starts_with("議題的資料超過")) && out.notes.iter().any(|n| n.starts_with("全部內容的資料超過")), "{:?}", out.notes);
            assert!(out.notes.iter().all(|n| !n.contains("論文") && !n.contains("全篇") && !n.contains("這一節")), "{:?}", out.notes);
            let (ghost, _) = self::ghost(&answer("  ", None, &[]));
            let out = ghost.brief(talk_in()).await;
            assert!(out.brief.is_none() && out.why.as_deref() == Some("這一次沒有寫出議題的資料，先用原來的。"), "{:?}", out.why);
        }

        #[tokio::test]
        async fn it_asks_with_the_seat_s_own_model() {
            let mut input = brief_in();
            input.seat.role.cloud = Cloud { model: "opus".into(), effort: "medium".into() };
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            ghost.brief(input).await;
            assert_eq!(sent_once(&models).cloud, Some(Cloud { model: "opus".into(), effort: "medium".into() }));
            // a seat that chose nothing asks with the author's default
            let (ghost, models) = self::ghost(&answer("好。", None, &[]));
            ghost.brief(brief_in()).await;
            assert_eq!(sent_once(&models).cloud, Some(Cloud::default()));
        }

        #[tokio::test]
        async fn written_ahead_says_so() {
            let mut ahead = brief_in();
            ahead.exchange = vec![];
            ahead.brief = None;
            ahead.overall = None;
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            ghost.brief(ahead).await;
            let user = sent_once(&models).user;
            let talk = &user[at(&user, "〔這一次的問答〕")..at(&user, ASKED_HEAD)];
            assert!(talk.contains("事先寫的") && !talk.contains("UNIQ-EXCHANGE"), "{talk}");
            // nothing yet: said so, for the part and for the whole paper
            assert_eq!(user.matches("（還沒有）").count(), 3, "the 文案 of the whole paper, of the part, the questions");
            assert!(user.contains("全篇的資料還沒有，這次也要寫"));
            // with an exchange it is not said
            let (ghost, models) = self::ghost(&answer("好。", None, &[]));
            ghost.brief(brief_in()).await;
            assert!(!sent_once(&models).user.contains("事先寫的"));
        }

        // ── step 2: the answer ──────────────────────────────

        #[tokio::test]
        async fn the_answer_becomes_the_part_s_notes_the_whole_paper_s_and_the_questions() {
            let part = "方法這一節：量測高度固定在一點五公尺，數字來自資料（某團隊，2019）。";
            let whole = "全篇：樹冠覆蓋率與午後氣溫成反比。";
            let (ghost, _) = ghost(&answer(&format!("  \n{part}\n  "), Some(&format!(" {whole} ")), &["  樹冠覆蓋率   與午後氣溫 的實測", "鋪面反照率的典型範圍"]));
            let input = brief_in();
            let before = input.before.clone();
            let out = ghost.brief(input).await;
            assert_eq!((out.brief.as_deref(), out.overall.as_deref()), (Some(part), Some(whole)));
            assert_eq!(out.queries, vec!["樹冠覆蓋率 與午後氣溫 的實測", "鋪面反照率的典型範圍"]);
            assert_eq!((out.status.seat.as_str(), out.status.link, out.status.asking), (SEAT, Link::Ok, true));
            let updated = out.status.updated.clone().expect("the time moved");
            assert!(updated.ends_with('Z') && Some(&updated) != before.updated.as_ref(), "{updated}");
            assert!(out.why.is_none() && out.notes.is_empty(), "{:?} {:?}", out.why, out.notes);

            // no whole-paper 文案 when the answer has none (null, or only white space); no question: not asking
            for overall in [None, Some("  ")] {
                let (ghost, _) = self::ghost(&answer(part, overall, &[]));
                let out = ghost.brief(brief_in()).await;
                assert_eq!((out.brief.as_deref(), out.overall, out.queries.len(), out.status.asking), (Some(part), None, 0, false));
            }
        }

        #[tokio::test]
        async fn notes_over_their_share_are_cut_at_a_sentence_and_said() {
            let long = sample::text("long", 120);
            let long_overall = sample::text("long-overall", 60);
            assert!(estimate_tokens(&long) > BRIEF_TOKENS && estimate_tokens(&long_overall) > OVERALL_TOKENS, "the test texts are long enough");
            let (ghost, _) = ghost(&answer(&long, Some(&long_overall), &[]));
            let out = ghost.brief(brief_in()).await;
            let (brief, overall) = (out.brief.expect("a part 文案"), out.overall.expect("a whole-paper 文案"));
            for (cut, whole, max) in [(&brief, &long, BRIEF_TOKENS), (&overall, &long_overall, OVERALL_TOKENS)] {
                assert!(whole.starts_with(cut.as_str()) && cut.len() < whole.len(), "a prefix of what was written");
                assert!(cut.ends_with('。') && estimate_tokens(cut) <= max && estimate_tokens(cut) + 80 > max, "{}", estimate_tokens(cut));
            }
            // each cut is said, with the name of the thing
            assert_eq!(out.notes.len(), 2, "{:?}", out.notes);
            assert!(out.notes[0].contains("方法") && out.notes[0].contains(&BRIEF_TOKENS.to_string()), "{:?}", out.notes);
            assert!(out.notes[1].contains("全篇") && out.notes[1].contains(&OVERALL_TOKENS.to_string()), "{:?}", out.notes);
            assert!(out.status.updated.is_some() && out.why.is_none());

            // one that fits is not cut and says nothing; no sentence end at all: cut at the limit, not dropped
            let exact = "樹".repeat(BRIEF_TOKENS);
            let (ghost, _) = self::ghost(&answer(&exact, None, &[]));
            let out = ghost.brief(brief_in()).await;
            assert_eq!((out.brief.as_deref(), out.notes.is_empty()), (Some(exact.as_str()), true));
            let never_ends = "沒有句點的一長串".repeat(400);
            let (ghost, _) = self::ghost(&answer(&never_ends, None, &[]));
            let out = ghost.brief(brief_in()).await;
            let cut = out.brief.expect("cut, not dropped");
            assert!(never_ends.starts_with(&cut) && estimate_tokens(&cut) <= BRIEF_TOKENS && estimate_tokens(&cut) > BRIEF_TOKENS - 10);
            assert_eq!(out.notes.len(), 1);
        }

        #[tokio::test]
        async fn an_empty_answer_changes_nothing_and_says_why() {
            for (brief, overall) in [("", None), ("  \n ", None), ("", Some("  "))] {
                let (ghost, _) = ghost(&answer(brief, overall, &[" ", ""]));
                let input = brief_in();
                let before = input.before.clone();
                let out = ghost.brief(input).await;
                assert!(out.brief.is_none() && out.overall.is_none() && out.queries.is_empty());
                assert!(out.why.as_deref().is_some_and(|w| !w.trim().is_empty()), "says why");
                // the model answered, so the link is fine; nothing grew, so the time stays, and so does the asking
                assert_eq!((out.status.link, out.status.updated, out.status.asking), (Link::Ok, before.updated, false));
            }
            // an empty part 文案 with a question: the question is still asked, the part keeps what it has
            let (ghost, _) = self::ghost(&answer("", None, &["要查的問題"]));
            let out = ghost.brief(brief_in()).await;
            assert!(out.brief.is_none() && out.why.is_some());
            assert_eq!((out.queries, out.status.asking), (vec!["要查的問題".to_string()], true));
        }

        #[tokio::test]
        async fn a_question_already_asked_is_not_asked_again() {
            let (ghost, _) = ghost(&answer(
                "好。",
                None,
                &["  樹冠覆蓋率   與午後氣溫 ", "abc DEF", "Failed One", "新問題", "  新問題 ", "另一個新問題", "第四個問題", ""],
            ));
            let mut input = brief_in();
            input.queries = vec![query("樹冠覆蓋率 與午後氣溫", QueryState::Open), query("ABC  def", QueryState::Done), query("failed one", QueryState::Failed), query("run", QueryState::Running)];
            let out = ghost.brief(input).await;
            // the questions already asked are dropped, in any state and however the white space lies; none twice; at most three
            assert_eq!(out.queries, vec!["新問題", "另一個新問題", "第四個問題"]);
            assert!(out.status.asking);

            // nothing new: no question, and the seat is not asking
            let (ghost, _) = self::ghost(&answer("好。", None, &["abc def"]));
            let mut input = brief_in();
            input.queries = vec![query("ABC DEF", QueryState::Done)];
            let out = ghost.brief(input).await;
            assert!(out.queries.is_empty() && !out.status.asking);
        }

        /// The list of questions asked holds every question of the meeting: the seat's own, another
        /// seat's and the author's, in every state, and an answer found for someone else comes with it.
        #[tokio::test]
        async fn the_list_of_questions_asked_is_the_whole_meetings() {
            let (ghost, models) = ghost(&answer("好。", None, &["樹冠覆蓋率怎麼量？", "新的問題"]));
            let mut input = brief_in();
            let other = |id: &str, seat: &str, q: &str, state: QueryState, a: &str| Query { id: id.into(), seat: seat.into(), question: q.into(), state, answer: a.into(), sources: vec![], at: String::new() };
            input.queries = vec![
                other("g1", SEAT, "自己問的蒸散量", QueryState::Running, ""),
                other("g2", "expert-2", "別席問的頁數規定", QueryState::Done, "上限三十頁。\n第二句。"),
                other("g3", "expert-3", "別席問的失敗題", QueryState::Failed, ""),
                other("q4", "author", "作者問的樹冠覆蓋率怎麼量？", QueryState::Done, "投影面積比。"),
                other("g5", "expert-2", "別席還在查的光譜", QueryState::Open, ""),
            ];
            let out = ghost.brief(input).await;
            let ask = sent_once(&models);
            let asked = &ask.user[at(&ask.user, ASKED_HEAD)..];
            assert!(asked.contains("- 自己問的蒸散量（正在查）"), "{asked}");
            assert!(asked.contains("- 別席問的頁數規定（") && asked.contains("已查到，答案：上限三十頁。 第二句。"), "{asked}");
            assert!(asked.contains("- 別席問的失敗題（") && asked.contains("沒查到，不用再問同樣的"), "{asked}");
            assert!(asked.contains("- 作者問的樹冠覆蓋率怎麼量？（作者問的，已查到，答案：投影面積比。）"), "{asked}");
            assert!(asked.contains("- 別席還在查的光譜（") && asked.contains("還沒有答案"), "{asked}");
            // what it asks for is judged against its own questions here; the others' at the offer, which
            // gives it the answer
            assert_eq!(out.queries, vec!["樹冠覆蓋率怎麼量？", "新的問題"]);
        }

        // ── step 3: limits and pictures ─────────────────────

        /// The heading of the material that came in during the meeting (in the request's `user`).
        const FRESH_HEAD: &str = "〔這位專家手上的材料・這場會議裡查到的〕";

        /// The material part of a request: the seat's stable material (the end of `system`), then what came during the meeting
        /// (in `user`, before the record).
        fn material(ask: &Ask) -> String {
            let stable = &ask.system[at(&ask.system, "〔這位專家手上的材料〕")..];
            let fresh = ask.user.find(FRESH_HEAD).map(|f| &ask.user[f..at(&ask.user, "〔會議記錄・書記整理〕")]).unwrap_or("");
            format!("{stable}\n{fresh}")
        }

        fn big_part(source: BufferSource, seq: u64, marker: &str, tokens: usize) -> BufferPart {
            BufferPart { seq, ..sample::part(source, &format!("{marker} {}", "樹".repeat(tokens))) }
        }

        #[tokio::test]
        async fn material_over_the_limit_leaves_out_the_oldest_and_says_so() {
            // a part of the paper, six 會前閱讀 parts of 30,000 each, a search answer: 190,000 and more
            let mut library = vec![big_part(BufferSource::Paper, 1, "KEEP-PAPER", 100)];
            library.extend((1..=6).map(|n| big_part(BufferSource::Prep, 1 + n, &format!("PREP-{n}"), 30_000)));
            library.push(big_part(BufferSource::Search, 100, "KEEP-SEARCH", 100));
            let mut input = brief_in();
            input.library = library;
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            let out = ghost.brief(input).await;
            let ask = sent_once(&models);
            let read = &material(&ask);
            // the oldest 會前閱讀 parts went first, as many as it took; everything else stayed
            let left: Vec<usize> = (1..=6).filter(|n| !read.contains(&format!("PREP-{n} "))).collect();
            assert_eq!(left, vec![1, 2, 3], "the three oldest");
            assert!(read.contains("KEEP-PAPER") && read.contains("KEEP-SEARCH"));
            assert!(estimate_tokens(read) <= LIBRARY_TOKENS, "{}", estimate_tokens(read));
            // and the order of what is left is the order of the material
            assert!(at(read, "PREP-4") < at(read, "PREP-5") && at(read, "KEEP-PAPER") < at(read, "PREP-4") && at(read, "PREP-6") < at(read, "KEEP-SEARCH"));
            // one line says how many, and the answer is used all the same
            assert_eq!(out.notes.len(), 1, "{:?}", out.notes);
            assert!(out.notes[0].contains('3') && out.notes[0].contains(&LIBRARY_TOKENS.to_string()), "{}", out.notes[0]);
            assert_eq!(out.brief.as_deref(), Some("好。"));

            // 會前閱讀 gone and still too much: the oldest of the rest, and said
            let mut input = brief_in();
            input.library = vec![big_part(BufferSource::Search, 1, "OLD-SEARCH", 70_000), big_part(BufferSource::Search, 2, "NEW-SEARCH", 70_000)];
            let (ghost, models) = self::ghost(&answer("好。", None, &[]));
            let out = ghost.brief(input).await;
            let ask = sent_once(&models);
            assert!(!material(&ask).contains("OLD-SEARCH") && material(&ask).contains("NEW-SEARCH"));
            assert_eq!(out.notes.len(), 1);

            // within the limit: all of it, in order, and nothing said
            let (ghost, models) = self::ghost(&answer("好。", None, &[]));
            let out = ghost.brief(brief_in()).await;
            let ask = sent_once(&models);
            let read = material(&ask);
            assert!(out.notes.is_empty(), "{:?}", out.notes);
            assert!(at(&read, "UNIQ-PAPER-PART") < at(&read, "UNIQ-PREP-PART") && at(&read, "UNIQ-PREP-PART") < at(&read, "UNIQ-SEARCH-ANSWER"));
        }

        #[tokio::test]
        async fn a_long_record_keeps_its_latest_words_and_says_so() {
            let mut input = brief_in();
            let meeting = input.meeting.clone();
            // 300 utterances of about 215 estimated tokens each: about 64,000 in all
            input.log = (1..=300u64).map(|n| say(n, if n % 2 == 0 { "author" } else { SEAT }, &format!("UTT-{n:04} {}", "樹".repeat(200)))).collect();
            input.minutes = Minutes { items: (0..40).map(|n| lc_core::MinuteItem { at: String::new(), text: format!("MIN-{n:02} 記錄一行。"), refs: vec![] }).collect(), contradictions: vec![], upto: 0 };
            let log = input.log.clone();
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            let out = ghost.brief(input).await;
            let user = sent_once(&models).user;
            let record = &user[at(&user, "〔會議記錄・書記整理〕")..at(&user, "〔這位專家現在的資料・全篇〕")];
            // the newest are kept, the oldest are not, and what is kept is the newest in an unbroken run
            let kept: Vec<usize> = (1..=300).filter(|n| record.contains(&format!("UTT-{n:04} "))).collect();
            assert_eq!(kept.last(), Some(&300));
            assert!(kept.len() < 300 && kept.len() > 100 && kept.windows(2).all(|w| w[1] == w[0] + 1), "{}", kept.len());
            let spoken = &record[at(record, "〔會議的發言，由舊到新〕")..];
            let held: usize = log[300 - kept.len()..].iter().map(|u| estimate_tokens(&prompt::render_said(u, &meeting))).sum();
            assert!(held <= UTTERANCE_TOKENS && estimate_tokens(spoken) <= UTTERANCE_TOKENS + 40, "{held}");
            // the scribe's minutes are all there, and the cut is said with its number
            assert!((0..40).all(|n| record.contains(&format!("MIN-{n:02} "))));
            assert_eq!(out.notes.len(), 1, "{:?}", out.notes);
            assert!(out.notes[0].contains(&(300 - kept.len()).to_string()), "{}", out.notes[0]);

            // the newest utterance is kept whatever its length, and nothing is said when nothing was left out
            let mut input = brief_in();
            input.log = vec![say(1, "author", "UTT-SHORT 短的。"), say(2, "author", &format!("UTT-HUGE {}", "樹".repeat(UTTERANCE_TOKENS + 5_000)))];
            let (ghost, models) = self::ghost(&answer("好。", None, &[]));
            let out = ghost.brief(input).await;
            let user = sent_once(&models).user;
            assert!(user.contains("UTT-HUGE") && !user.contains("UTT-SHORT"), "the newest alone fills the limit");
            assert_eq!(out.notes.len(), 1);
            let (ghost, _) = self::ghost(&answer("好。", None, &[]));
            assert!(ghost.brief(brief_in()).await.notes.is_empty());
        }

        fn png(byte: u8) -> Picture {
            Picture { mime: "image/png".into(), bytes: vec![byte, 1, 2] }
        }

        /// The sample paper with a second figure in the results (block 6).
        fn paper_with_two_figures() -> lc_core::PaperDoc {
            let mut paper = sample::paper();
            let results = paper.sections.iter_mut().find(|s| s.file == "results.tex").unwrap();
            results.paragraphs[5] = "\\begin{figure}\n\\includegraphics{figures/second.png}\n\\caption{第二張圖：高度與氣溫}\n\\label{fig:second}\n\\end{figure}".into();
            paper
        }

        #[tokio::test]
        async fn a_picture_goes_to_the_model_and_a_pdf_is_said() {
            let pdf = Picture { mime: "application/pdf".into(), bytes: vec![9, 9] };
            let mut input = brief_in();
            input.paper = paper_with_two_figures();
            input.part = "results.tex".into();
            input.view = None;
            input.pictures = vec![("figures/canopy-temperature.pdf".into(), pdf), ("figures/second.png".into(), png(7))];
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            let out = ghost.brief(input).await;
            let ask = sent_once(&models);
            // the picture goes along, the pdf does not, and the request says which is which
            assert_eq!(ask.pictures, vec![png(7)]);
            assert!(ask.user.contains("〔附上的圖，依附上的順序〕\n圖 1：figures/second.png（結果 第 6 段，圖說：第二張圖：高度與氣溫）"), "{}", &ask.user[at(&ask.user, "〔附上的圖")..]);
            assert!(ask.user.contains("沒有附上：figures/canopy-temperature.pdf"));
            // in the paper itself: the attached figure is marked with its number, the other says it has only its caption
            assert!(ask.user.contains("〔這張圖有附上：圖 1〕") && ask.user.contains("〔這張圖的檔案沒有附上，只有圖說〕"));
            assert!(ask.user.contains("（第 3 段・圖）") && ask.user.contains("（第 5 段・表）"));
            // and it is said to the author, in the words of the brief
            assert_eq!(out.notes, vec!["圖 figures/canopy-temperature.pdf 的檔案模型打不開，只讀了圖說。".to_string()]);
            assert_eq!(out.brief.as_deref(), Some("好。"));

            // two pictures go in the order they were given, and the request names them in that order
            let mut input = brief_in();
            input.paper = paper_with_two_figures();
            input.part = "results.tex".into();
            input.pictures = vec![("figures/second.png".into(), png(1)), ("figures/canopy-temperature.pdf".into(), png(2))];
            let (ghost, models) = self::ghost(&answer("好。", None, &[]));
            let out = ghost.brief(input).await;
            let ask = sent_once(&models);
            assert_eq!(ask.pictures, vec![png(1), png(2)]);
            let list = &ask.user[at(&ask.user, "〔附上的圖")..at(&ask.user, FRESH_HEAD)];
            assert!(at(list, "圖 1：figures/second.png") < at(list, "圖 2：figures/canopy-temperature.pdf"), "{list}");
            assert!(out.notes.is_empty());

            // no picture: no list, nothing said
            let (ghost, models) = self::ghost(&answer("好。", None, &[]));
            let out = ghost.brief(brief_in()).await;
            assert!(!sent_once(&models).user.contains("〔附上的圖") && out.notes.is_empty());
        }

        // ── step 4: failures ────────────────────────────────

        fn assert_nothing(out: &BriefOut, before: &SeatStatus) {
            assert!(out.brief.is_none() && out.overall.is_none() && out.queries.is_empty());
            assert!(out.why.as_deref().is_some_and(|w| !w.trim().is_empty()), "says why");
            assert_eq!((out.status.seat.as_str(), &out.status.updated, out.status.asking), (SEAT, &before.updated, before.asking));
        }

        #[tokio::test]
        async fn too_slow_is_slow_and_a_failure_is_off_with_the_reason() {
            // too slow: dropped at give-up time (the real wait is a few hundred milliseconds), nothing used
            let models = Slowly::models(Duration::from_secs(60), Some(&answer("來不及的資料。", Some("來不及的全篇。"), &["來不及的問題"])));
            let ghost = CloudGhost::new(models).with_timeouts(Duration::from_millis(200));
            let input = brief_in();
            let before = input.before.clone();
            let began = std::time::Instant::now();
            let out = ghost.brief(input).await;
            assert!(began.elapsed() < Duration::from_secs(5), "the call was dropped at give-up time");
            assert_eq!(out.status.link, Link::Slow);
            assert_nothing(&out, &before);
            assert!(out.why.as_deref().unwrap().contains("等了"), "{:?}", out.why);

            // a failed call: off, and the reason of the engine is the reason said
            let out = CloudGhost::new(Slowly::models(Duration::ZERO, None)).brief(brief_in()).await;
            assert_eq!(out.status.link, Link::Off);
            assert_nothing(&out, &before);
            assert!(out.why.as_deref().unwrap().contains("斷線了"), "{:?}", out.why);

            // no model at all, an answer that is no JSON, and JSON of another shape: all off, each with a reason
            for models in [
                Arc::new(Models::scripted(&[])),
                scripted(&["我覺得不用寫。"]),
                scripted(&[r#"{"資料": "x"}"#]),
                scripted(&[r#"{"brief": 5, "overall": null, "queries": []}"#]),
                scripted(&[r#"{"brief": "x", "overall": null, "queries": "y"}"#]),
            ] {
                let out = CloudGhost::new(models).brief(brief_in()).await;
                assert_eq!(out.status.link, Link::Off);
                assert_nothing(&out, &before);
            }
            // a seat that was not asking before is not asking after, and a seat that was keeps asking
            let quiet = BriefIn { before: SeatStatus { asking: false, ..before.clone() }, ..brief_in() };
            let out = CloudGhost::new(Slowly::models(Duration::ZERO, None)).brief(quiet).await;
            assert!(!out.status.asking);
        }

        #[tokio::test]
        async fn a_late_answer_within_the_give_up_time_is_used() {
            // a late answer is not Slow: only giving up is
            let models = Slowly::models(Duration::from_millis(300), Some(&answer("晚到的資料。", None, &[])));
            let ghost = CloudGhost::new(models).with_timeouts(Duration::from_secs(10));
            let out = ghost.brief(brief_in()).await;
            assert_eq!((out.status.link, out.brief.as_deref()), (Link::Ok, Some("晚到的資料。")));
        }

        #[tokio::test]
        async fn a_part_the_paper_does_not_have_is_not_asked_for() {
            let mut input = brief_in();
            input.part = "gone.tex".into();
            let before = input.before.clone();
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            let out = ghost.brief(input).await;
            assert!(models.sent().is_empty(), "no call is spent on it");
            assert!(out.why.as_deref().is_some_and(|w| w.contains("gone.tex")) && out.brief.is_none() && out.overall.is_none());
            assert_eq!((out.status.link, out.status.updated, out.status.asking), (before.link, before.updated, before.asking));
        }

        #[tokio::test]
        async fn nothing_is_kept_between_briefs() {
            let (ghost, models) = ghost(&answer("好。", None, &[]));
            let first = brief_in();
            let mut second = brief_in();
            second.seat = second.meeting.seat("expert-2").unwrap().clone();
            second.before = SeatStatus::new("expert-2");
            second.exchange = vec![say(1030, "author", "只有第二位聽到的獨特問題")];
            second.queries = vec![query("只有第二位問過的獨特問題", QueryState::Done)];
            ghost.brief(first.clone()).await;
            ghost.brief(second.clone()).await;
            ghost.brief(first.clone()).await;
            let sent = models.sent();
            assert_eq!(sent.len(), 3);
            // the same input gives the same request, whatever came between; and nothing of the second is in the first
            assert_eq!(sent[0].1, sent[2].1);
            assert!(sent[1].1.user.contains("只有第二位聽到的獨特問題") && !sent[0].1.user.contains("只有第二位聽到的獨特問題"));
            assert!(!sent[0].1.user.contains("只有第二位問過的獨特問題") && !sent[2].1.user.contains("只有第二位問過的獨特問題"));
            assert!(sent[1].1.system.contains(&second.seat.role.name) && !sent[1].1.system.contains(&first.seat.field));
        }
    }
}
