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
use lc_core::{BufferSource, Ctx, Decision, Emit, Event, ProposalState, QueryState, Room, Store, UtteranceKind, prompt, sample};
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

#[tokio::test]
async fn a_meeting_runs_from_the_author_s_words_to_the_ghost_s_update_and_a_rewrite() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pages: Arc<dyn LlmProvider> = Arc::new(MockProvider::new(vec![json!({"answer": "樹冠覆蓋率是樹冠投影面積除以街道面積。"}).to_string()]).with_sources(&["https://example.org/canopy"]));
    let models = Arc::new(Models::with_providers(vec![
        (task::HAND, mock(&["樣本只有三條街", "樣本只有三條街", "樣本只有三條街"])),
        (task::SPEAK, mock(&["這一段的推論太快。樣本只有三條街。夜間的資料也還沒有。"])),
        (task::GHOST, mock(&[r#"{"append":["三條街的樣本不足以推到整個城市。"],"queries":["樹冠覆蓋率怎麼量？"]}"#, r#"{"append":[],"queries":[]}"#])),
        (task::SEARCH, pages),
        (task::SCRIBE, mock(&[r#"{"items":[{"text":"樣本只有三條街，推論要保守。","refs":[6]}],"contradictions":[]}"#])),
    ]));
    let hub = Arc::new(Hub::new());
    let fakes = Fakes::new();
    let store = Arc::new(FileStore::open(dir.path()));
    let cx = Ctx {
        store: store.clone(),
        emit: hub.clone(),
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
    };
    let room = Conductor::new(cx);
    let m = sample::meeting();
    let id = m.id.as_str();
    store.create(&m).expect("the meeting");
    for seat in ["expert-1", "expert-2", "expert-3"] {
        store.append_part(id, seat, sample::part(BufferSource::Paper, "論文：行道樹對街道氣溫的影響。")).expect("the paper");
    }

    // the discussion starts at a paragraph, the author asks, the first hand speaks
    room.focus(id, "intro.tex", 1).await.expect("focus");
    room.say(id, "這一段的論點夠不夠？", None).await.expect("say");
    room.settled().await;

    let log = store.log(id).expect("log");
    assert_eq!(log.iter().map(|u| (u.seat.as_str(), u.kind)).collect::<Vec<_>>(), [("author", UtteranceKind::Focus), ("author", UtteranceKind::Say), ("expert-1", UtteranceKind::Say)]);
    assert_eq!(log[2].text, "這一段的推論太快。樣本只有三條街。夜間的資料也還沒有。");

    // only the seat that spoke learned: what its ghost added, then the answer to its question
    let sources = |seat: &str| store.buffer(id, seat).expect("buffer").iter().map(|p| p.source).collect::<Vec<_>>();
    assert_eq!(sources("expert-1"), [BufferSource::Paper, BufferSource::Ghost, BufferSource::Search]);
    assert_eq!(sources("expert-2"), [BufferSource::Paper]);
    let queries = store.queries(id).expect("queries");
    assert_eq!(queries.iter().map(|q| (q.seat.as_str(), q.state, q.sources.len())).collect::<Vec<_>>(), [("expert-1", QueryState::Done, 1)]);

    // one stream that only grew at its end: the seq of what expert-1 reads never goes back
    let items = prompt::items(&store.buffer(id, "expert-1").expect("buffer"), &log);
    let stream = prompt::stream(&items, &m);
    assert!(stream.contains("論文：行道樹") && stream.contains("這一段的論點夠不夠") && stream.contains("三條街的樣本不足"));
    let ghosts: Vec<String> = models.sent().into_iter().filter(|(t, _)| t == task::GHOST).map(|(_, a)| a.user).collect();
    assert_eq!(ghosts.len(), 2, "one update after the speech, one after the answer came");

    // the minutes, the hands still up, and the events in the order the page gets them
    let view = room.view(id).await.expect("view");
    assert_eq!(view.minutes.items.len(), 1);
    assert_eq!(view.hands.iter().map(|h| h.seat.as_str()).collect::<Vec<_>>(), ["expert-2", "expert-3"]);
    assert_eq!(view.turn, None);
    assert_eq!(view.last_event, hub.last(id));
    let k = kinds(&hub, id);
    let at = |name: &str| k.iter().position(|x| *x == name).unwrap_or_else(|| panic!("no {name} event in {k:?}"));
    assert!(at("hand") < at("delta") && at("delta") < at("status") && k.contains(&"minute"), "{k:?}");
    assert!(!k.contains(&"error"), "{k:?}");
    assert!(view.warnings.is_empty(), "{:?}", view.warnings);

    // the author asks echo for a rewrite of that paragraph, agrees, and the paper is written once
    room.say(id, "把這一段寫得保守一點", Some("echo")).await.expect("say to echo");
    room.settled().await;
    let open = store.proposals(id).expect("proposals");
    assert_eq!(open.iter().map(|p| (p.seat.as_str(), p.state)).collect::<Vec<_>>(), [("echo", ProposalState::Open)]);
    assert_eq!(*fakes.paper.writes.lock().unwrap(), 0, "nothing is written before the author agrees");
    room.proposal(id, &open[0].id, Decision::Agree).await.expect("agree");
    room.settled().await;
    assert_eq!(*fakes.paper.writes.lock().unwrap(), 1);
    assert_eq!(store.proposals(id).expect("proposals")[0].state, ProposalState::Applied);
    assert!(!kinds(&hub, id).contains(&"error"), "{:?}", kinds(&hub, id));

    // a second store on the same folder reads the same meeting back
    let again = FileStore::open(dir.path());
    assert_eq!(again.log(id).expect("log").len(), store.log(id).expect("log").len());
    assert!(again.warnings(id).is_empty());
}
