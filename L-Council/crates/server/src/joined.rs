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
        paper: fakes.paper.clone(),
        editor: Arc::new(Echo::new(fakes.paper.clone())),
        stylist: Arc::new(UserExpert::new(fakes.paper.clone())),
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

/// Not a test: the whole server on the joined parts, for walking the page by hand or with a
/// driver without a real model, a real paper, the network or `private/`. Scripted models (the last
/// reply of a task repeats), the fake desk paper, a temp folder, no voice.
/// `LC_WALK_PORT=18932 cargo test -p lc-server joined::walk -- --ignored --nocapture`; it serves
/// for `LC_WALK_SECONDS` (900).
#[tokio::test]
#[ignore = "serves the page until its time is up"]
async fn walk() {
    let port: u16 = std::env::var("LC_WALK_PORT").ok().and_then(|p| p.parse().ok()).expect("LC_WALK_PORT");
    let seconds: u64 = std::env::var("LC_WALK_SECONDS").ok().and_then(|p| p.parse().ok()).unwrap_or(900);
    let dir = tempfile::tempdir().expect("temp dir");
    let pages: Arc<dyn LlmProvider> = Arc::new(MockProvider::new(vec![json!({"answer": "樹冠覆蓋率是樹冠投影面積除以街道面積。"}).to_string()]).with_sources(&["https://example.org/canopy"]));
    let experts = json!({"experts": [{"name": "微氣候", "field": "都市微氣候", "why": "氣溫的量測"}, {"name": "樹木", "field": "都市林業", "why": "樹種與樹冠"}, {"name": "統計", "field": "實驗設計與統計", "why": "樣本與推論"}]});
    let models = Arc::new(Models::with_providers(vec![
        (task::SUGGEST, mock(&[&experts.to_string()])),
        // 會前閱讀: the search strings can be written; there is no network here, so the reading
        // finds no paper, says so, and goes on to every seat's 文案 from the paper alone
        (task::PREP_QUERIES, mock(&[&json!({"queries": [{"q": "street trees afternoon air temperature review", "aim": "review"}, {"q": "canopy cover cooling street canyon", "aim": "classic"}]}).to_string()])),
        (task::HAND, mock(&["樣本只有三條街", "樹種沒有分開看", "夜間的資料呢"])),
        (task::SPEAK, mock(&["這一段的推論太快。樣本只有三條街，而且都在同一個行政區。夜間的資料也還沒有，白天的降溫不能直接推到整天。", "樹種應該分開看。闊葉與針葉的樹冠密度差很多，合在一起算會把差異抹平。"])),
        (task::GHOST, mock(&[r#"{"brief":"這一節從本領域看：三條街的樣本不足以推到整個城市；夜間沒有量。","overall":"全篇談行道樹與午後氣溫，樣本偏少。","queries":["樹冠覆蓋率怎麼量？"]}"#, r#"{"brief":"這一節從本領域看：三條街的樣本不足以推到整個城市；夜間沒有量。","overall":null,"queries":[]}"#])),
        (task::SEARCH, pages),
        (task::SCRIBE, mock(&[r#"{"items":[{"text":"樣本只有三條街，推論要保守。","refs":[]}],"contradictions":[]}"#, r#"{"items":[],"contradictions":[]}"#])),
    ]));
    // the example roles, as a first run seeds them
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreCouncil/roles");
    for role in std::fs::read_dir(&example).expect("the example roles").flatten() {
        let to = dir.path().join("data/roles").join(role.file_name());
        std::fs::create_dir_all(&to).expect("a role folder");
        for file in std::fs::read_dir(role.path()).expect("a role").flatten() {
            std::fs::copy(file.path(), to.join(file.file_name())).expect("a role file");
        }
    }
    let hub = Arc::new(Hub::new());
    let fakes = Fakes::new();
    let store = Arc::new(FileStore::open(&dir.path().join("data")));
    let mut cx = parts(store, hub.clone(), &fakes, models.clone());
    // `LC_WALK_HAND_MS`: every seat takes this long to decide whether it raises its hand (a real
    // first round takes minutes; the wait is part of what the page has to show)
    let wait = std::time::Duration::from_millis(std::env::var("LC_WALK_HAND_MS").ok().and_then(|p| p.parse().ok()).unwrap_or(0));
    cx.speaker = Arc::new(SlowHands(cx.speaker.clone(), wait));
    let deps = crate::Deps { models, room: Conductor::new(cx.clone()), cx, hub, http: Arc::new(lore_research::MockHttp::new()), voice: lore_voice::Voice::unavailable("這裡沒有語音"), isolated: true };
    let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web");
    let shared = crate::state_with(None, dir.path().join("data"), dir.path().join("cache"), web, deps);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.expect("the port");
    println!("walk: http://127.0.0.1:{port}/ for {seconds} s");
    let _ = tokio::time::timeout(std::time::Duration::from_secs(seconds), axum::serve(listener, crate::router(shared))).await;
}

#[tokio::test]
async fn a_meeting_runs_from_where_the_author_looks_to_a_seat_s_new_notes_and_a_rewrite() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pages: Arc<dyn LlmProvider> = Arc::new(MockProvider::new(vec![json!({"answer": "樹冠覆蓋率是樹冠投影面積除以街道面積。"}).to_string()]).with_sources(&["https://example.org/canopy"]));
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

    // the seat that spoke got one more version, from the exchange; the question its 背後靈 asks
    // again is the one already answered, so nothing is looked up twice
    assert_eq!(store.queries(id).expect("queries").len(), 4);
    for seat in GHOST_SEATS {
        assert_eq!(store.buffer(id, seat).expect("buffer").len(), 1, "{seat}");
        assert_eq!(notes(seat, "intro.tex"), if seat == "expert-1" { 3 } else { 2 }, "{seat}");
        assert_eq!(notes(seat, "method.tex"), 1, "{seat}: the next section was not talked about");
    }
    assert_eq!(ghosts(), 12 + 1, "one after the speech");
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
