//! One meeting through the real parts joined together: the store on disk, the hub, the turn
//! machine, the conductor, the desk and the seats' model sides, on scripted models. Offline; the
//! paper is the fake desk paper (L-Paper's own routes are pinned in L-Paper's contract tests).

use crate::conductor::Conductor;
use crate::events::Hub;
use crate::llm::{Models, task};
use crate::roles::{echo::Echo, ghost::CloudGhost, scribe::ModelScribe, search::WebSearcher, speaker::ModelSpeaker, terms::BrainTerms, user::UserExpert};
use lc_core::fake::Fakes;
use lc_core::store::FileStore;
use lc_core::turns::Machine;
use lc_core::{Ctx, Decision, Emit, Event, ProposalState, QueryState, Room, Store, UtteranceKind, View, sample};
use lore_llm::{LlmProvider, MockProvider};
use serde_json::json;
use std::sync::Arc;

fn mock(replies: &[&str]) -> Arc<dyn LlmProvider> {
    Arc::new(MockProvider::new(replies.iter().map(|s| s.to_string()).collect()))
}

/// The kinds of the events of a meeting, in the order the hub numbered them.
fn kinds(hub: &Hub, id: &str) -> Vec<&'static str> {
    hub.subscribe(id, 0)
        .0
        .into_iter()
        .map(|e| match e.event {
            Event::Turn { .. } => "turn",
            Event::Delta { .. } => "delta",
            Event::Said { .. } => "said",
            Event::Hand { .. } => "hand",
            Event::Status { .. } => "status",
            Event::Screen { .. } => "screen",
            Event::Parked { .. } => "parked",
            Event::Proposal { .. } => "proposal",
            Event::Minute { .. } => "minute",
            Event::Error { .. } => "error",
        })
        .collect()
}

/// The real parts over `store` and `hub` on these models; the paper, the cards and the mouth are
/// the fakes.
fn parts(store: Arc<FileStore>, hub: Arc<Hub>, fakes: &Fakes, models: Arc<Models>) -> Ctx {
    // every meeting reads what lies on its table through one seam, as the real server does: the
    // fake desk paper for a paper, the meeting's own 議題 without a document
    let paper: Arc<dyn lc_core::Paper> = Arc::new(lc_core::table::Table::new(fakes.paper.clone(), store.clone()));
    Ctx {
        store,
        emit: hub,
        turns: Arc::new(|seats| Box::new(Machine::new(seats))),
        speaker: Arc::new(ModelSpeaker::new(models.clone())),
        ghost: Arc::new(CloudGhost::new(models.clone())),
        search: Arc::new(WebSearcher::new(models.clone())),
        terms: Arc::new(BrainTerms::new(models.clone(), None)),
        cards: fakes.cards.clone(),
        scribe: Arc::new(ModelScribe::new(models.clone())),
        editor: Arc::new(Echo::new(paper.clone())),
        stylist: Arc::new(UserExpert::new(paper.clone())),
        paper,
        mouth: fakes.mouth.clone(),
    }
}

/// A speaker whose hands take a while.
struct SlowHands(Arc<dyn lc_core::Speaker>, std::time::Duration);

#[async_trait::async_trait]
impl lc_core::Speaker for SlowHands {
    async fn hand(&self, s: &lc_core::Situation) -> lc_core::Result<Option<String>> {
        tokio::time::sleep(self.1).await;
        self.0.hand(s).await
    }
    async fn speak(&self, s: &lc_core::Situation, on: lc_core::OnPiece<'_>) -> lc_core::Result<String> {
        self.0.speak(s, on).await
    }
}

/// A scripted model that answers by what it is asked: `talk` when the request (its system text or
/// a message) holds `needle`, else `paper`. One task serves both kinds of meeting on the walk, so
/// a meeting without a document gets its own lines and the paper meeting keeps its own.
struct Keyed {
    needle: &'static str,
    talk: Arc<dyn LlmProvider>,
    paper: Arc<dyn LlmProvider>,
}

#[async_trait::async_trait]
impl LlmProvider for Keyed {
    fn id(&self) -> String {
        "mock-keyed".into()
    }
    fn capabilities(&self) -> lore_llm::Capabilities {
        self.paper.capabilities()
    }
    async fn send(&self, req: &lore_llm::LlmRequest) -> Result<lore_llm::LlmResponse, lore_llm::LlmError> {
        let mut seen = req.system.clone();
        for m in &req.messages {
            for p in &m.content {
                if let lore_llm::Part::Text { text } = p {
                    seen.push_str(text);
                }
            }
        }
        if seen.contains(self.needle) { self.talk.send(req).await } else { self.paper.send(req).await }
    }
}

/// The text of the messages of a request.
fn user_text(req: &lore_llm::LlmRequest) -> String {
    let mut s = String::new();
    for m in &req.messages {
        for p in &m.content {
            if let lore_llm::Part::Text { text } = p {
                s.push_str(text);
            }
        }
    }
    s
}

/// The speech of a seat on the walk: `plain` as it is, except that a seat whose latest words to
/// answer are the author's and have 「查」 in them promises a lookup and marks its question
/// (`promise`), and a seat that is asked to report what it looked up reports (`report`). This is
/// how the walk shows one pending lookup from the page without a model that follows the marker.
struct Promising {
    plain: Arc<dyn LlmProvider>,
    promise: Arc<dyn LlmProvider>,
    report: Arc<dyn LlmProvider>,
}

#[async_trait::async_trait]
impl LlmProvider for Promising {
    fn id(&self) -> String {
        "mock-promising".into()
    }
    fn capabilities(&self) -> lore_llm::Capabilities {
        self.plain.capabilities()
    }
    async fn send(&self, req: &lore_llm::LlmRequest) -> Result<lore_llm::LlmResponse, lore_llm::LlmError> {
        let user = user_text(req);
        let (scene, ask) = user.split_at(user.rfind("〔現在〕").unwrap_or(user.len()));
        if ask.contains("你剛才舉手說：查到了：") || scene.contains("〔剛查到的〕") {
            return self.report.send(req).await;
        }
        let last = scene.trim_end().rsplit("\n\n").next().unwrap_or("");
        if last.starts_with("【作者") && last.contains('查') { self.promise.send(req).await } else { self.plain.send(req).await }
    }
}

/// A model that takes `ms` milliseconds over a quick lookup (low effort): what the page shows
/// while a seat's lookup is pending.
struct Late(Arc<dyn LlmProvider>, u64);

#[async_trait::async_trait]
impl LlmProvider for Late {
    fn id(&self) -> String {
        "mock-late".into()
    }
    fn capabilities(&self) -> lore_llm::Capabilities {
        self.0.capabilities()
    }
    async fn send(&self, req: &lore_llm::LlmRequest) -> Result<lore_llm::LlmResponse, lore_llm::LlmError> {
        if req.effort.as_deref() == Some("low") {
            tokio::time::sleep(std::time::Duration::from_millis(self.1)).await;
        }
        self.0.send(req).await
    }
}

/// `paper` for a meeting with a paper, `talk` for one whose request holds `needle`.
fn keyed(needle: &'static str, paper: Arc<dyn LlmProvider>, talk: Arc<dyn LlmProvider>) -> Arc<dyn LlmProvider> {
    Arc::new(Keyed { needle, talk, paper })
}

/// Ten synthetic files of street-tree notes in `dir/files` (some with long names, a few
/// paragraphs each, `.txt` or `.md`); the last one is empty, so that its row says no text could
/// be read. Nothing of them is real.
fn walk_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let folder = dir.join("files");
    std::fs::create_dir_all(&folder).expect("the files folder");
    let names = [
        "canopy-cover-and-pavement-surface-temperature-field-notes-summer-campaign-three-districts-complete-version.md",
        "inventory-methods-lidar-versus-field-survey-reading-notes.md",
        "行道樹健康檢查作業手冊讀書筆記（第三版）含附錄與現場記錄表範例.txt",
        "species-diversity-municipal-planting.txt",
        "pruning-frequency-and-branch-failure-ten-year-record-summary.md",
        "shade-provision-models-for-sidewalks.md",
        "颱風季倒樹統計與樹種別分析.txt",
        "root-space-and-soil-volume-notes.md",
        "volunteer-survey-notes.md",
        "empty-placeholder.txt",
    ];
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let path = folder.join(name);
            let body = if i == names.len() - 1 {
                String::new()
            } else {
                (1..=4).map(|n| format!("第 {n} 段（{name}）：街道上的行道樹以樹冠遮蔭降低路面溫度，量測的方法、時間與地點各篇不同，樹冠覆蓋率與路面溫度的關係要看量法才能比較。")).collect::<Vec<_>>().join("\n\n")
            };
            std::fs::write(&path, body).expect("a file");
            path
        })
        .collect()
}

/// The whole server on the joined parts, in `dir`: what [`walk`] serves and what the tests of the
/// entrance go through.
struct Served {
    shared: crate::Shared,
    /// For `settled()`: the same conductor the state holds.
    room: Arc<Conductor>,
    /// The synthetic files the fake file dialog answers with.
    files: Vec<std::path::PathBuf>,
}

/// Scripted models (the last reply of a task repeats; a task that serves both kinds of meeting
/// answers a meeting without a document with its own lines, [`keyed`]), the fake desk paper read
/// through the table, a temp folder, no voice, a file dialog that answers with [`walk_files`].
/// Every seat takes `hand_ms` to decide whether it raises its hand; a quick lookup takes
/// `search_ms`. An author sentence with 「查」 makes the seat that answers promise a lookup
/// ([`Promising`]).
fn served(dir: &std::path::Path, hand_ms: u64, search_ms: u64) -> Served {
    let pages: Arc<dyn LlmProvider> = Arc::new(MockProvider::new(vec![json!({"answer": "樹冠覆蓋率是樹冠投影面積除以街道面積。", "answered": true, "pages": [{"title": "樹冠覆蓋率", "url": "https://example.org/canopy"}]}).to_string()]).with_sources(&["https://example.org/canopy"]));
    let experts = json!({"experts": [{"name": "微氣候", "field": "都市微氣候", "why": "氣溫的量測"}, {"name": "樹木", "field": "都市林業", "why": "樹種與樹冠"}, {"name": "統計", "field": "實驗設計與統計", "why": "樣本與推論"}]});
    let talk_experts = json!({"experts": [{"name": "量測", "field": "遙測與量測方法", "why": "十份的量法不同"}, {"name": "樹籍", "field": "行道樹管理與修剪", "why": "修剪紀錄與樹籍"}]});
    let talk_brief = r#"{"brief":"議題從本領域看：十份的量法分三種，修剪前後的對照還沒有人做；要確認紀錄的日期。","overall":"十份是行道樹與路面溫度的筆記，量法不同。","queries":["修剪對遮蔭的影響怎麼量？"]}"#;
    let talk_brief_again = r#"{"brief":"議題從本領域看：十份的量法分三種，修剪前後的對照還沒有人做；要確認紀錄的日期。","overall":null,"queries":[]}"#;
    let talk_notes = [
        json!({"items": [{"text": "結論：十份的量法分三種，先比較量法再選題目。", "refs": []}, {"text": "待辦（作者）：確認修剪紀錄有沒有日期與修剪量。", "refs": []}, {"text": "未解：溫度用手持量還是固定測站，還沒談。", "refs": []}, {"text": "想法：用修剪前後的樹冠變化當同一街段的對照。", "refs": []}], "contradictions": []}).to_string(),
        json!({"items": [{"text": "決定：往修剪前後的樹冠變化與路面溫度做。", "refs": []}], "contradictions": []}).to_string(),
        json!({"items": [], "contradictions": []}).to_string(),
    ];
    let models = Arc::new(Models::with_providers(vec![
        (task::SUGGEST, keyed("你是討論會的召集人",mock(&[&experts.to_string()]), mock(&[&talk_experts.to_string()]))),
        // 會前閱讀: the search strings can be written; there is no network here, so the reading
        // finds no paper, says so, and goes on to every seat's 文案 from the paper alone
        (task::PREP_QUERIES, mock(&[&json!({"queries": [{"q": "street trees afternoon air temperature review", "aim": "review"}, {"q": "canopy cover cooling street canyon", "aim": "classic"}]}).to_string()])),
        (task::HAND, keyed("這場會議沒有要改的文件", mock(&["樣本只有三條街", "樹種沒有分開看", "夜間的資料呢"]), mock(&["量法要先分三種", "修剪紀錄有沒有日期", "固定測站夠不夠"]))),
        (
            task::SPEAK,
            Arc::new(Promising {
                plain: keyed(
                    "這場會議沒有要改的文件",
                    mock(&["這一段的推論太快。樣本只有三條街，而且都在同一個行政區。夜間的資料也還沒有，白天的降溫不能直接推到整天。", "樹種應該分開看。闊葉與針葉的樹冠密度差很多，合在一起算會把差異抹平。"]),
                    mock(&["十份的量法大致分三種：空拍影像配手持紅外線、光達分開算樹高與冠幅、衛星地表溫度。先比較這三種，再看我們自己的資料做得出哪一種。", "修剪紀錄是十份裡都沒有的。要先確認它有沒有日期與修剪量，才能對上同一街段的溫度。"]),
                ),
                promise: mock(&["這個我要查一下。修剪前後的樹冠對照，我手上的資料沒有。\n〔要查：修剪前後的樹冠對照有哪些研究〕"]),
                report: mock(&["查到了。修剪前後的樹冠對照在幾篇研究裡做過，用空拍影像比較同一街段。先用這個做對照，再看我們自己的修剪紀錄對得上幾條街。"]),
            }),
        ),
        (
            task::GHOST,
            keyed(
                "這場會議沒有要編輯的文件",
                mock(&[r#"{"brief":"這一節從本領域看：三條街的樣本不足以推到整個城市；夜間沒有量。","overall":"全篇談行道樹與午後氣溫，樣本偏少。","queries":["樹冠覆蓋率怎麼量？"]}"#, r#"{"brief":"這一節從本領域看：三條街的樣本不足以推到整個城市；夜間沒有量。","overall":null,"queries":[]}"#]),
                mock(&[talk_brief, talk_brief_again]),
            ),
        ),
        (
            task::SEARCH,
            Arc::new(Late(
                keyed(
                    "修剪前後的樹冠對照",
                    pages,
                    Arc::new(MockProvider::new(vec![json!({"answer": "修剪前後的樹冠對照在幾篇研究裡做過。做法是用空拍影像比較同一街段修剪前後的樹冠，再對上路面溫度。", "answered": true, "pages": [{"title": "修剪前後的樹冠", "url": "https://example.org/pruning"}]}).to_string()]).with_sources(&["https://example.org/pruning"])),
                ),
                search_ms,
            )),
        ),
        (
            task::SCRIBE,
            keyed(
                "這場會議沒有要編輯的文件",
                mock(&[r#"{"items":[{"text":"樣本只有三條街，推論要保守。","refs":[]}],"contradictions":[]}"#, r#"{"items":[],"contradictions":[]}"#]),
                mock(&[&talk_notes[0], &talk_notes[1], &talk_notes[2]]),
            ),
        ),
    ]));
    // the example roles, as a first run seeds them
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreCouncil/roles");
    for role in std::fs::read_dir(&example).expect("the example roles").flatten() {
        let to = dir.join("data/roles").join(role.file_name());
        std::fs::create_dir_all(&to).expect("a role folder");
        for file in std::fs::read_dir(role.path()).expect("a role").flatten() {
            std::fs::copy(file.path(), to.join(file.file_name())).expect("a role file");
        }
    }
    let hub = Arc::new(Hub::new());
    let fakes = Fakes::new();
    let store = Arc::new(FileStore::open(&dir.join("data")));
    let mut cx = parts(store, hub.clone(), &fakes, models.clone());
    // `LC_WALK_HAND_MS`: every seat takes this long to decide whether it raises its hand (a real
    // first round takes minutes; the wait is part of what the page has to show)
    cx.speaker = Arc::new(SlowHands(cx.speaker.clone(), std::time::Duration::from_millis(hand_ms)));
    let room = Conductor::new(cx.clone());
    let deps = crate::Deps { models, room: room.clone(), cx, hub, http: Arc::new(lore_research::MockHttp::new()), voice: lore_voice::Voice::unavailable("這裡沒有語音"), isolated: true };
    let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web");
    let shared = crate::state_with(None, dir.join("data"), dir.join("cache"), web, deps);
    // 「加入檔案」: the dialog of the desktop shell answers with the ten files
    let files = walk_files(dir);
    let chosen = files.clone();
    let _ = shared.dialog.set(Arc::new(move |_req| chosen.clone()));
    Served { shared, room, files }
}

/// Not a test: the whole server on the joined parts, for walking the page by hand or with a
/// driver without a real model, a real paper, the network or `private/` ([`served`]). It serves
/// for `LC_WALK_SECONDS` (900).
/// `LC_WALK_PORT=18932 cargo test -p lc-server joined::walk -- --ignored --nocapture`
///
/// A meeting with a paper is made as always (the fake desk paper). A meeting without a document
/// is reached through the entrance's own requests: `POST /api/shell/dialog {"kind":"files"}` (ten
/// synthetic files, the last one empty), `POST /api/contents {"paths"}`, `POST /api/suggest`
/// without a `topic` (two experts) and `POST /api/meetings` without a `topic`.
#[tokio::test]
#[ignore = "serves the page until its time is up"]
async fn walk() {
    let port: u16 = std::env::var("LC_WALK_PORT").ok().and_then(|p| p.parse().ok()).expect("LC_WALK_PORT");
    let seconds: u64 = std::env::var("LC_WALK_SECONDS").ok().and_then(|p| p.parse().ok()).unwrap_or(900);
    let hand_ms: u64 = std::env::var("LC_WALK_HAND_MS").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
    // `LC_WALK_SEARCH_MS`: a lookup a seat asked for takes this long (a real one takes up to a minute)
    let search_ms: u64 = std::env::var("LC_WALK_SEARCH_MS").ok().and_then(|p| p.parse().ok()).unwrap_or(6000);
    let dir = tempfile::tempdir().expect("temp dir");
    let served = served(dir.path(), hand_ms, search_ms);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.expect("the port");
    println!("walk: http://127.0.0.1:{port}/ for {seconds} s");
    let _ = tokio::time::timeout(std::time::Duration::from_secs(seconds), axum::serve(listener, crate::router(served.shared.clone()))).await;
}

#[test]
fn the_walk_has_ten_files_and_one_of_them_has_no_text() {
    let dir = tempfile::tempdir().expect("temp dir");
    let files = walk_files(dir.path());
    assert_eq!(files.len(), 10);
    let read: Vec<lc_core::Content> = files.iter().map(|f| crate::contents::add(&dir.path().join("cache"), f)).collect();
    assert_eq!(read.iter().filter(|c| c.chars == 0).count(), 1, "{read:?}");
    let empty = read.iter().find(|c| c.chars == 0).expect("one");
    assert_eq!((empty.title.as_str(), empty.note.is_empty()), ("empty-placeholder.txt", false));
    assert!(read.iter().any(|c| c.title.chars().count() > 80), "a long name is there");
    assert!(read.iter().all(|c| c.kind == "text"));
}

#[tokio::test]
async fn a_meeting_runs_from_where_the_author_looks_to_a_seat_s_new_notes_and_a_rewrite() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pages: Arc<dyn LlmProvider> = Arc::new(MockProvider::new(vec![json!({"answer": "樹冠覆蓋率是樹冠投影面積除以街道面積。", "answered": true, "pages": [{"title": "樹冠覆蓋率", "url": "https://example.org/canopy"}]}).to_string()]).with_sources(&["https://example.org/canopy"]));
    let models = Arc::new(Models::with_providers(vec![
        (task::HAND, mock(&["樣本只有三條街", "樣本只有三條街", "樣本只有三條街"])),
        (task::SPEAK, mock(&["這一段的推論太快。樣本只有三條街。夜間的資料也還沒有。"])),
        (task::GHOST, mock(&[r#"{"brief":"這一節從本領域看：三條街的樣本不足以推到整個城市。","overall":"全篇：行道樹與午後氣溫。","queries":["樹冠覆蓋率怎麼量？"]}"#])),
        (task::SEARCH, pages),
        (task::SCRIBE, mock(&[r#"{"items":[{"text":"樣本只有三條街，推論要保守。","refs":[6]}],"contradictions":[]}"#])),
    ]));
    let hub = Arc::new(Hub::new());
    let fakes = Fakes::new();
    let store = Arc::new(FileStore::open(dir.path()));
    let room = Conductor::new(parts(store.clone(), hub.clone(), &fakes, models.clone()));
    let m = sample::meeting();
    let id = m.id.as_str();
    store.create(&m).expect("the meeting");

    let ghosts = || models.sent().into_iter().filter(|(t, _)| t == task::GHOST).count();
    let notes = |seat: &str, file: &str| store.briefs(id, seat).expect("briefs").into_iter().filter(|b| b.key == file).map(|b| b.version).max().unwrap_or(0);
    const GHOST_SEATS: [&str; 4] = ["expert-1", "expert-2", "expert-3", "user"];

    // 滑到哪邊討論到哪邊: the author looks at the introduction, and every seat with a 背後靈 gets
    // its 文案 for that section and the next one before anybody speaks. What the 背後靈 asked for
    // while writing is looked up by the search person right then, reaches each seat's material,
    // and the 文案 of the section in view is written again from it; nothing is logged yet
    room.look(id, View { file: "intro.tex".into(), first: 0, last: 3, current: 1 }).await.expect("look");
    room.settled().await;
    assert_eq!(ghosts(), 8 + 4, "four seats, the section in view and the next; then four after the answers came");
    for seat in GHOST_SEATS {
        assert_eq!((notes(seat, "intro.tex"), notes(seat, "method.tex"), notes(seat, "results.tex")), (2, 1, 0), "{seat}");
        assert_eq!(store.buffer(id, seat).expect("buffer").iter().map(|p| p.source).collect::<Vec<_>>(), [lc_core::BufferSource::Search], "{seat}");
    }
    let queries = store.queries(id).expect("queries");
    assert_eq!(queries.iter().map(|q| (q.seat.as_str(), q.state, q.sources.len())).collect::<Vec<_>>(), GHOST_SEATS.map(|s| (s, QueryState::Done, 1)));
    assert!(store.log(id).expect("log").is_empty());

    // the author asks; where he is looking is logged once, then the first hand speaks
    room.say(id, "這一段的論點夠不夠？", None).await.expect("say");
    room.settled().await;
    let log = store.log(id).expect("log");
    assert_eq!(log.iter().map(|u| (u.seat.as_str(), u.kind)).collect::<Vec<_>>(), [("author", UtteranceKind::Focus), ("author", UtteranceKind::Say), ("expert-1", UtteranceKind::Say)]);
    assert_eq!(log[0].text, "緒論 第 1–4 段");
    assert_eq!(log[2].text, "這一段的推論太快。樣本只有三條街。夜間的資料也還沒有。");

    // the seat that spoke got one more version, from the exchange; the others are owed it (one brief
    // covers what they are owed when they speak, when three are owed or when the meeting is quiet)
    assert_eq!(store.queries(id).expect("queries").len(), 4);
    for seat in GHOST_SEATS {
        assert_eq!(store.buffer(id, seat).expect("buffer").len(), 1, "{seat}");
        assert_eq!(notes(seat, "intro.tex"), if seat == "expert-1" { 3 } else { 2 }, "{seat}");
        assert_eq!(notes(seat, "method.tex"), 1, "{seat}: the next section was not talked about");
    }
    assert_eq!(ghosts(), 12 + 1, "one after the speech: the seat that spoke");
    let latest = store.briefs(id, "expert-1").expect("briefs").into_iter().filter(|b| b.key == "intro.tex").max_by_key(|b| b.version).expect("a 文案");
    assert_eq!(latest.upto, log[2].seq, "it read up to the speech");

    // the minutes, the hands still up, and the events in the order the page gets them
    let view = room.view(id).await.expect("view");
    assert_eq!(view.minutes.items.len(), 1);
    assert_eq!(view.hands.iter().map(|h| h.seat.as_str()).collect::<Vec<_>>(), ["expert-2", "expert-3"]);
    assert_eq!(view.turn, None);
    assert_eq!(view.view, Some(View { file: "intro.tex".into(), first: 0, last: 3, current: 1 }));
    assert_eq!(view.last_event, hub.last(id));
    let k = kinds(&hub, id);
    let at = |name: &str| k.iter().position(|x| *x == name).unwrap_or_else(|| panic!("no {name} event in {k:?}"));
    assert!(at("screen") < at("said") && at("hand") < at("delta") && k.contains(&"minute"), "{k:?}");
    assert!(!k.contains(&"error"), "{k:?}");
    assert!(view.warnings.is_empty(), "{:?}", view.warnings);

    // the author asks echo for a rewrite of the current block, agrees, the paper is written
    // once, and the section's 文案 is written again for every seat
    room.say(id, "把這一段寫得保守一點", Some("echo")).await.expect("say to echo");
    room.settled().await;
    let open = store.proposals(id).expect("proposals");
    assert_eq!(open.iter().map(|p| (p.seat.as_str(), p.state)).collect::<Vec<_>>(), [("echo", ProposalState::Open)]);
    assert_eq!(*fakes.paper.writes.lock().unwrap(), 0, "nothing is written before the author agrees");
    room.proposal(id, &open[0].id, Decision::Agree).await.expect("agree");
    room.settled().await;
    assert_eq!(*fakes.paper.writes.lock().unwrap(), 1);
    assert_eq!(store.proposals(id).expect("proposals")[0].state, ProposalState::Applied);
    // echo has no 背後靈: its exchange briefs nobody (the others are owed it); four after the rewrite was written
    assert_eq!(ghosts(), 13 + 4);
    for seat in GHOST_SEATS {
        assert_eq!(notes(seat, "intro.tex"), if seat == "expert-1" { 4 } else { 3 }, "{seat}");
    }
    assert!(!kinds(&hub, id).contains(&"error"), "{:?}", kinds(&hub, id));
    assert!(room.view(id).await.expect("view").warnings.is_empty());

    // a second store on the same folder reads the same meeting back
    let again = FileStore::open(dir.path());
    assert_eq!(again.log(id).expect("log").len(), store.log(id).expect("log").len());
    assert_eq!(again.briefs(id, "expert-1").expect("briefs").len(), store.briefs(id, "expert-1").expect("briefs").len());
    assert!(again.warnings(id).is_empty());
}

/// The entrance and the room of a meeting without a document, through the real routes: files are
/// added, the meeting is made without a topic, the author speaks, a seat answers, the scribe
/// keeps labelled items, and the minutes come out grouped. Nothing in it reads a paper.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_meeting_without_a_document_runs_from_setup_to_minutes() {
    use crate::testkit::{call, call_raw};
    let dir = tempfile::tempdir().expect("temp dir");
    let served = served(dir.path(), 0, 0);
    let app = crate::router(served.shared.clone());
    let texts = dir.path().join("mine");
    std::fs::create_dir_all(&texts).expect("folder");
    let (a, b) = (texts.join("canopy-notes.txt"), texts.join("pruning-record.md"));
    std::fs::write(&a, "樹冠覆蓋率的量法。\n\n空拍影像與手持紅外線。").expect("a file");
    std::fs::write(&b, "修剪紀錄有三年。\n\n每條街的修剪日期不同。").expect("a file");

    // the dialog of the shell answers with the ten files of the walk; the two files are added by path
    let (status, chosen) = call(&app, "POST", "/api/shell/dialog", Some(json!({"kind": "files"}))).await;
    assert_eq!((status.as_u16(), chosen["paths"].as_array().map(Vec::len)), (200, Some(10)), "{chosen}");
    assert_eq!(chosen["paths"][0], served.files[0].to_string_lossy().as_ref());
    let paths = [a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()];
    let (status, added) = call(&app, "POST", "/api/contents", Some(json!({"paths": paths}))).await;
    assert_eq!(status.as_u16(), 200, "{added}");
    let contents = added["contents"].clone();
    assert_eq!(contents.as_array().map(Vec::len), Some(2));
    assert!(contents.as_array().unwrap().iter().all(|c| c["chars"].as_u64().unwrap_or(0) > 0), "{contents}");

    // two experts are suggested for a 議題 without a topic
    let purpose = "量樹冠和路面溫度的方法差在哪\n想找我們自己資料做得出來的題目";
    let (status, suggested) = call(&app, "POST", "/api/suggest", Some(json!({"purpose": purpose, "contents": contents}))).await;
    assert_eq!(status.as_u16(), 200, "{suggested}");
    assert_eq!(suggested["experts"].as_array().map(Vec::len), Some(2), "{suggested}");

    // the meeting: no topic, no echo seat
    let experts: Vec<_> = suggested["experts"].as_array().unwrap().iter().map(|e| json!({"name": e["name"], "field": e["field"]})).collect();
    let (status, made) = call(&app, "POST", "/api/meetings", Some(json!({"purpose": purpose, "contents": contents, "experts": experts}))).await;
    assert_eq!(status.as_u16(), 200, "{made}");
    let id = made["meeting"]["id"].as_str().expect("an id").to_string();
    assert_eq!(made["meeting"]["topic"]["app"], "lc");
    let seats: Vec<&str> = made["meeting"]["seats"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(seats, ["scribe", "search", "expert-1", "expert-2", "user"], "no echo seat");
    // the reading before the meeting is not what is tested here: it is stopped, so that nothing
    // it writes meets the author's words
    if let Some(job) = served.shared.jobs.get(made["job"].as_str().expect("a job")) {
        served.shared.jobs.stop(&job).await;
    }

    // the author speaks once; seats raise their hands and one speaks; the scribe writes items
    let (status, _) = call(&app, "POST", &format!("/api/meetings/{id}/say"), Some(json!({"text": "十份的量法差在哪？"}))).await;
    assert_eq!(status.as_u16(), 202);
    served.room.settled().await;
    let (status, view) = call(&app, "GET", &format!("/api/meetings/{id}"), None).await;
    assert_eq!(status.as_u16(), 200);
    let log = view["log"].as_array().unwrap();
    assert!(log.iter().all(|u| u["kind"] != "focus"), "no place is logged: {log:?}");
    assert!(log.iter().any(|u| u["seat"] == "author" && u["kind"] == "say"));
    assert!(log.iter().any(|u| u["seat"].as_str().is_some_and(|s| s.starts_with("expert") || s == "user") && u["kind"] == "say"), "a seat answered: {log:?}");
    assert_eq!(view["view"], serde_json::Value::Null, "no view was ever reported");
    let items: Vec<&str> = view["minutes"]["items"].as_array().unwrap().iter().map(|i| i["text"].as_str().unwrap()).collect();
    assert!(items.iter().any(|t| t.starts_with("結論：")) && items.iter().any(|t| t.starts_with("待辦（作者）：")), "{items:?}");

    // the minutes: the 議題, both files, the grouped items
    let (status, bytes) = call_raw(&app, "GET", &format!("/api/meetings/{id}/minutes.md"), None).await;
    assert_eq!(status.as_u16(), 200);
    let md = String::from_utf8(bytes).expect("text");
    assert!(md.contains("## 議題\n\n> 量樹冠和路面溫度的方法差在哪\n> 想找我們自己資料做得出來的題目\n"), "{md}");
    assert!(md.contains("canopy-notes.txt") && md.contains("pruning-record.md"), "{md}");
    assert!(md.contains("\n## 結論\n\n- ") && md.contains("\n## 待辦\n\n- ") && md.contains("作者：確認修剪紀錄"), "{md}");
    assert!(!md.contains("目的："), "{md}");

    // a file's text, by its content id
    let first = &contents[0];
    let (status, got) = call(&app, "GET", &format!("/api/meetings/{id}/contents/{}", first["id"].as_str().unwrap()), None).await;
    assert_eq!(status.as_u16(), 200, "{got}");
    assert!(got["text"].as_str().unwrap().contains("樹冠覆蓋率的量法"), "{got}");

    // a rewrite cannot be had here: one that was stored is refused with the table's own words and
    // nothing is written; a seat that is not at the table cannot be pointed at
    let stale = lc_core::Proposal { id: "p1".into(), seat: "user".into(), ..sample::proposal() };
    served.shared.cx.store.put_proposal(&id, &stale).expect("a proposal");
    let (status, refused) = call(&app, "POST", &format!("/api/meetings/{id}/proposals/p1"), Some(json!({"action": "agree"}))).await;
    assert!(!status.is_success() && refused["error"].as_str().is_some_and(|e| e.contains("沒有要編輯的文件")), "{status} {refused}");
    assert_eq!(served.shared.cx.store.proposals(&id).expect("proposals")[0].state, ProposalState::Open);
    let (status, _) = call(&app, "POST", &format!("/api/meetings/{id}/hands/echo"), None).await;
    assert_eq!(status.as_u16(), 400);
    // a view the page should not send is accepted and changes nothing
    let (status, _) = call(&app, "POST", &format!("/api/meetings/{id}/view"), Some(json!({"file": "topic", "first": 0, "last": 0, "current": 0}))).await;
    assert_eq!(status.as_u16(), 202);
    assert_eq!(served.shared.cx.store.view(&id).expect("view"), None);
    served.room.settled().await;
}

/// One pending lookup from the page's side, through the real routes, the real turn machine and
/// the real speaker on scripted models: the author's words have 「查」 in them, the seat that
/// answers promises and marks its question, shows as asking while the search person is slow, and
/// raises its hand with the answer; nobody is made to listen to it, and when it is picked it
/// reports from what was found.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_seat_s_lookup_is_pending_then_raises_its_hand_and_is_heard_when_picked() {
    use crate::testkit::call;
    let dir = tempfile::tempdir().expect("temp dir");
    let served = served(dir.path(), 0, 400);
    let app = crate::router(served.shared.clone());
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "修剪紀錄有三年。\n\n每條街的修剪日期不同。").expect("a file");
    let (_, added) = call(&app, "POST", "/api/contents", Some(json!({"paths": [file.to_string_lossy()]}))).await;
    let contents = added["contents"].clone();
    let purpose = "量樹冠和路面溫度的方法差在哪";
    let (_, suggested) = call(&app, "POST", "/api/suggest", Some(json!({"purpose": purpose, "contents": contents}))).await;
    let experts: Vec<_> = suggested["experts"].as_array().unwrap().iter().map(|e| json!({"name": e["name"], "field": e["field"]})).collect();
    let (status, made) = call(&app, "POST", "/api/meetings", Some(json!({"purpose": purpose, "contents": contents, "experts": experts}))).await;
    assert_eq!(status.as_u16(), 200, "{made}");
    let id = made["meeting"]["id"].as_str().expect("an id").to_string();
    if let Some(job) = served.shared.jobs.get(made["job"].as_str().expect("a job")) {
        served.shared.jobs.stop(&job).await;
    }
    served.room.settled().await;

    let (status, _) = call(&app, "POST", &format!("/api/meetings/{id}/say"), Some(json!({"text": "修剪前後的樹冠對照有人查過嗎？"}))).await;
    assert_eq!(status.as_u16(), 202);
    // the seat shows as asking while the search person is slow
    let mut asking = None;
    for _ in 0..200 {
        let (_, view) = call(&app, "GET", &format!("/api/meetings/{id}"), None).await;
        asking = view["statuses"].as_array().unwrap().iter().find(|s| s["asking"] == true).map(|s| s["seat"].as_str().unwrap().to_string());
        if asking.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let seat = asking.expect("a seat is asking while its lookup is pending");
    let (_, view) = call(&app, "GET", &format!("/api/meetings/{id}"), None).await;
    let said: Vec<&str> = view["log"].as_array().unwrap().iter().filter(|u| u["seat"] == seat.as_str() && u["kind"] == "say").map(|u| u["text"].as_str().unwrap()).collect();
    assert!(said.iter().any(|t| t.starts_with("這個我要查一下。")), "{said:?}");
    assert!(view["hands"].as_array().unwrap().iter().all(|h| !h["line"].as_str().unwrap_or("").starts_with("查到了")), "nothing is reported before the answer");

    served.room.settled().await;
    let (_, view) = call(&app, "GET", &format!("/api/meetings/{id}"), None).await;
    let log = view["log"].as_array().unwrap();
    assert!(log.iter().all(|u| !u["text"].as_str().unwrap_or("").contains('〔')), "the marker is nowhere in the record: {log:?}");
    assert!(log.iter().any(|u| u["seat"] == "search" && u["kind"] == "answer"), "the search person's answer is in the record");
    assert!(view["statuses"].as_array().unwrap().iter().all(|s| s["asking"] == false), "{}", view["statuses"]);
    let report = view["hands"].as_array().unwrap().iter().find(|h| h["seat"] == seat.as_str()).expect("its hand is up");
    assert!(report["line"].as_str().unwrap().starts_with("查到了："), "{report}");
    let says = log.iter().filter(|u| u["seat"] == seat.as_str() && u["kind"] == "say").count();
    // the record has kept what the scribe wrote before the lookup, and grew with the lookup round
    let items_after_lookup = view["minutes"]["items"].as_array().unwrap().len();
    assert!(items_after_lookup >= 4, "the record is not wiped by the lookup round: {}", view["minutes"]);

    // picked, it reports from what it found
    let (status, _) = call(&app, "POST", &format!("/api/meetings/{id}/hands/{seat}"), None).await;
    assert_eq!(status.as_u16(), 202);
    served.room.settled().await;
    let (_, view) = call(&app, "GET", &format!("/api/meetings/{id}"), None).await;
    let log = view["log"].as_array().unwrap();
    assert_eq!(log.iter().filter(|u| u["seat"] == seat.as_str() && u["kind"] == "say").count(), says + 1);
    let last = log.iter().rev().find(|u| u["seat"] == seat.as_str() && u["kind"] == "say").unwrap();
    assert!(last["text"].as_str().unwrap().starts_with("查到了。"), "{last}");
    assert!(view["hands"].as_array().unwrap().iter().all(|h| h["seat"] != seat.as_str() || !h["line"].as_str().unwrap_or("").starts_with("查到了")), "its report hand is down");
    // the scribe read the seat's report too (its last scripted reply is an empty one): the record is
    // still all it was, and what it holds is in the page's view of the minutes
    let items = view["minutes"]["items"].as_array().unwrap();
    assert!(items.len() >= items_after_lookup && items.iter().any(|i| i["text"].as_str().is_some_and(|t| t.starts_with("結論："))), "the record keeps its earlier items: {}", view["minutes"]);
}
