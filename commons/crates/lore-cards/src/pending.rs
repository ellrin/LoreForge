//! 待審卡 (pending cards) into L-Brain from any Lore app: its API while it runs, a file when it is
//! closed, never both.
//!
//! A pending card is a candidate the author confirms in L-Brain's 待審 list; it is not a card yet
//! (kb-core's `pending`). Where one write goes:
//!
//! * L-Brain runs ([`Target::Server`]): `POST /api/pending`, so its window sees the card at once.
//!   A refusal is [`PendingError::Refused`] (L-Brain's own message) and an L-Brain that does not
//!   answer is [`PendingError::Unreachable`]: both stop there, no local copy is ever written
//!   after a running app was asked;
//! * L-Brain is closed ([`Target::File`]): kb-core's `pending::add` writes one file per card
//!   into `<space>/pending/` of the member's personal space (L-Brain lists them when it next
//!   opens); nothing else in the space is touched.
//!
//! The decision is made once, before the write, by [`target`] (the same rule as [`Brain::place`]),
//! or by the caller when it knows better (its own lookup); [`write`] takes the one target
//! it is given and takes no other path. The conversation itself is never written: `topic` is one
//! line (the first question) kept as the card's `from_conversation`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kb_core::clock::Time;
use kb_core::lore_store::{Space, SpaceKind};
use serde_json::{Value, json};

use crate::{Brain, Place};

/// A link from a pending card to an existing card (kb-core's `{to, rel}`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingLink {
    /// The card's id.
    pub to: String,
    /// `related`, …
    pub rel: String,
}

/// One candidate card to hand to L-Brain's 待審 list. Only the title is required.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingDraft {
    pub title: String,
    /// `concept`, … (empty: L-Brain's default).
    pub kind: String,
    pub summary: String,
    pub body: String,
    pub tags: Vec<String>,
    pub links: Vec<PendingLink>,
    /// Who proposed it and for what, one line, as L-Brain shows where a pending card came from
    /// (e.g. `LoreEcho：<question>`). The caller words it.
    pub source: String,
}

/// Where one write goes: decided before the write, one of the two, never both.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// L-Brain answers at this address (`http://127.0.0.1:<port>`).
    Server(String),
    /// L-Brain is closed: this space folder (`<space>/pending/` is written).
    File(PathBuf),
}

/// Which of the two paths a write took (`kb` = L-Brain's API, `file` = a pending-card file).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Server,
    File,
}

impl Via {
    pub fn as_str(self) -> &'static str {
        match self {
            Via::Server => "kb",
            Via::File => "file",
        }
    }
}

/// What a successful write did.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    pub via: Via,
    /// The pending ids, in the order of the cards.
    pub ids: Vec<String>,
    /// The space folder that was written ([`Via::File`] only).
    pub space: Option<PathBuf>,
}

/// Why a pending write did not happen. Every message is ready for the author; nothing was
/// written in any of these cases (an `Invalid` is checked before anything is sent or written).
#[derive(Debug, Clone, PartialEq)]
pub enum PendingError {
    /// No card to write, or a card without a title.
    Invalid(String),
    /// The running L-Brain said no (its message kept): shown, never followed by a local copy.
    Refused(String),
    /// L-Brain runs (or its address answers) but gave no usable answer: shown, no local copy.
    Unreachable(String),
    /// No running L-Brain and no space folder to write into.
    Down,
    /// The pending-card file could not be written.
    File(String),
}

impl PendingError {
    /// The HTTP status for a page: 400 invalid, 502 the app said no or did not answer, 503
    /// nowhere to write, 500 the file.
    pub fn status(&self) -> u16 {
        match self {
            PendingError::Invalid(_) => 400,
            PendingError::Refused(_) | PendingError::Unreachable(_) => 502,
            PendingError::Down => 503,
            PendingError::File(_) => 500,
        }
    }
}

impl std::fmt::Display for PendingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PendingError::Invalid(m) | PendingError::Refused(m) | PendingError::Unreachable(m) | PendingError::File(m) => f.write_str(m),
            PendingError::Down => f.write_str("找不到 L-Brain"),
        }
    }
}

impl std::error::Error for PendingError {}

/// Where a pending card of this machine's L-Brain goes: its API when it answers (as
/// [`Brain::place`]: its port in ports.json, else the given addresses), else the member's
/// personal space. An L-Brain that answers wrongly is `Unreachable`, never a reason for a file.
pub async fn target(brain: &Brain) -> Result<Target, PendingError> {
    match brain.place().await {
        Ok(Place::Server(url)) => Ok(Target::Server(url)),
        Ok(Place::Disk) => {
            let usable: Vec<PathBuf> = brain.spaces().iter().filter(|d| d.join("space.toml").is_file()).cloned().collect();
            personal_space(&usable, brain.member()).map(Target::File).ok_or(PendingError::Down)
        }
        Err(e) if e.down => Err(PendingError::Down),
        Err(e) => Err(PendingError::Unreachable(e.message)),
    }
}

/// The member's personal space among `spaces` (else the first), as L-Brain picks it for a write.
pub fn personal_space(spaces: &[PathBuf], member: &str) -> Option<PathBuf> {
    let personal = spaces.iter().find(|r| Space::open(r.as_path()).is_ok_and(|sp| sp.kind() == SpaceKind::Personal && sp.is_member(member)));
    personal.or(spaces.first()).cloned()
}

/// Write `cards` to `target`: one path, once. `topic` is kept as each card's `from_conversation`
/// (empty: none); `now` stamps the files. Nothing is written when a card has no title.
pub async fn write(target: &Target, cards: &[PendingDraft], topic: &str, now: Time) -> Result<Saved, PendingError> {
    if cards.is_empty() {
        return Err(PendingError::Invalid("沒有要寫入的卡".into()));
    }
    if cards.iter().any(|c| c.title.trim().is_empty()) {
        return Err(PendingError::Invalid("每張卡都要有名稱".into()));
    }
    match target {
        Target::Server(url) => send(url, cards, topic).await,
        Target::File(space) => {
            let (space, cards, topic) = (space.clone(), cards.to_vec(), topic.to_string());
            let sp = space.clone();
            match tokio::task::spawn_blocking(move || write_file(&sp, &cards, &topic, now)).await {
                Ok(Ok(ids)) => Ok(Saved { via: Via::File, ids, space: Some(space) }),
                Ok(Err(e)) => Err(e),
                Err(e) => Err(PendingError::File(e.to_string())),
            }
        }
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(10)).no_proxy().build().unwrap_or_default()
}

/// L-Brain's `POST /api/pending` (`{cards:[{title, summary?, body?, tags?, links?, kind?, source?,
/// from_conversation?}]}` → `{space, ids}`).
async fn send(url: &str, cards: &[PendingDraft], topic: &str) -> Result<Saved, PendingError> {
    let body: Vec<Value> = cards
        .iter()
        .map(|c| {
            json!({
                "title": c.title, "summary": c.summary, "body": c.body, "tags": c.tags,
                "links": c.links.iter().map(|l| json!({ "to": l.to, "rel": l.rel })).collect::<Vec<_>>(),
                "kind": c.kind, "source": c.source, "from_conversation": topic,
            })
        })
        .collect();
    let res = client().post(format!("{}/api/pending", url.trim_end_matches('/'))).json(&json!({ "cards": body })).send().await.map_err(|e| PendingError::Unreachable(format!("L-Brain 沒有回應：{e}")))?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(PendingError::Refused(format!("L-Brain 沒有收下：{}", v["error"].as_str().unwrap_or(status.as_str()))));
    }
    let ids = v["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    Ok(Saved { via: Via::Server, ids, space: None })
}

/// The cards into `space`'s 待審 (kb-core `pending::add`: only `<space>/pending/` is written;
/// L-Brain lists them under 待審 when it next opens). Returns the ids.
fn write_file(space: &Path, cards: &[PendingDraft], topic: &str, now: Time) -> Result<Vec<String>, PendingError> {
    let space = Space::open(space).map_err(|e| PendingError::File(format!("打不開 L-Brain 的空間：{e}")))?;
    let new: Vec<kb_core::pending::NewPending> = cards
        .iter()
        .map(|c| kb_core::pending::NewPending {
            title: c.title.clone(),
            kind: c.kind.clone(),
            tags: c.tags.clone(),
            summary: c.summary.clone(),
            body: c.body.clone(),
            links: c.links.iter().map(|l| kb_core::node::Link { to: l.to.clone(), rel: l.rel.clone(), extra: Default::default() }).collect(),
            source: c.source.clone(),
            from_conversation: (!topic.is_empty()).then(|| topic.to_string()),
            ..Default::default()
        })
        .collect();
    let added = kb_core::pending::add(&space, now, new).map_err(|e| PendingError::File(format!("待審卡沒有寫好：{e}")))?;
    Ok(added.into_iter().map(|c| c.id).collect())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::Json;
    use axum::Router;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::routing::{get, post};
    use kb_core::lore_store::SpaceConfig;
    use kb_core::{Clock, FixedClock};

    use super::*;

    const LINKED: &str = "nAAAAAAAAAAAAAAAAAAAAAAAAA1";

    /// A fake L-Brain: `GET /api/spaces` answers, `POST /api/pending` records the body and
    /// answers `reply`. Returns its address and what it received.
    async fn fake_brain(reply: (StatusCode, Value)) -> (String, Arc<Mutex<Vec<Value>>>) {
        type Seen = Arc<Mutex<Vec<Value>>>;
        let seen: Seen = Arc::default();
        let app = Router::new()
            .route("/api/spaces", get(|| async { Json(json!({ "spaces": [] })) }))
            .route(
                "/api/pending",
                post(move |State(seen): State<Seen>, Json(b): Json<Value>| {
                    let reply = reply.clone();
                    async move {
                        seen.lock().unwrap().push(b);
                        (reply.0, Json(reply.1))
                    }
                }),
            )
            .with_state(seen.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (url, seen)
    }

    /// A port nothing listens on.
    fn dead_url() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = l.local_addr().unwrap().port();
        drop(l);
        format!("http://127.0.0.1:{p}")
    }

    fn personal(root: &Path) -> PathBuf {
        let d = root.join("personal");
        Space::create(&d, SpaceConfig { id: "me".into(), name: "我的知識庫".into(), kind: SpaceKind::Personal, members: vec!["ellrin".into()], assets: Default::default() }).unwrap();
        d
    }

    fn now() -> Time {
        FixedClock::at("2026-11-08T21:10:00+08:00").now()
    }

    fn draft(title: &str) -> PendingDraft {
        PendingDraft {
            title: title.into(),
            kind: "concept".into(),
            summary: "取樣不足時高頻變成低頻。".into(),
            body: "內文".into(),
            tags: vec!["訊號".into()],
            links: vec![PendingLink { to: LINKED.into(), rel: "related".into() }],
            source: "LoreEcho：傅立葉轉換和取樣有什麼關係？".into(),
        }
    }

    fn files(dir: &Path) -> Vec<PathBuf> {
        let mut out = vec![];
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                if e.path().is_dir() { stack.push(e.path()) } else { out.push(e.path()) }
            }
        }
        out.sort();
        out
    }

    #[tokio::test]
    async fn while_l_brain_runs_the_card_goes_through_its_api() {
        let (url, seen) = fake_brain((StatusCode::CREATED, json!({ "space": "me", "ids": ["pAPI1"] }))).await;
        let d = tempfile::tempdir().unwrap();
        let sp = personal(d.path());
        let brain = Brain::at(Some(&url), vec![sp.clone()], "ellrin");
        assert_eq!(target(&brain).await, Ok(Target::Server(url.clone())), "an answering L-Brain is the target, though a space exists");
        let saved = write(&Target::Server(url), &[draft("混疊")], "傅立葉轉換和取樣有什麼關係？", now()).await.unwrap();
        assert_eq!(saved, Saved { via: Via::Server, ids: vec!["pAPI1".into()], space: None });
        assert_eq!(saved.via.as_str(), "kb");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        let c = &seen[0]["cards"][0];
        assert_eq!((c["title"].as_str(), c["kind"].as_str(), c["summary"].as_str(), c["body"].as_str()), (Some("混疊"), Some("concept"), Some("取樣不足時高頻變成低頻。"), Some("內文")));
        assert_eq!(c["tags"], json!(["訊號"]));
        assert_eq!(c["links"], json!([{ "to": LINKED, "rel": "related" }]));
        assert_eq!(c["source"], "LoreEcho：傅立葉轉換和取樣有什麼關係？");
        assert!(!sp.join("pending").exists(), "the app wrote it, not this side");
    }

    #[tokio::test]
    async fn when_l_brain_is_closed_the_card_becomes_a_file() {
        let d = tempfile::tempdir().unwrap();
        let sp = personal(d.path());
        let before = files(&sp);
        let brain = Brain::at(Some(&dead_url()), vec![sp.clone()], "ellrin");
        let t = target(&brain).await.unwrap();
        assert_eq!(t, Target::File(sp.clone()));
        let saved = write(&t, &[draft("混疊"), draft("量化誤差")], "傅立葉轉換和取樣有什麼關係？", now()).await.unwrap();
        assert_eq!((saved.via, saved.space.as_deref()), (Via::File, Some(sp.as_path())));
        assert_eq!(saved.via.as_str(), "file");
        assert_eq!(saved.ids.len(), 2);
        assert!(saved.ids.iter().all(|id| id.starts_with('p') && sp.join(format!("pending/{id}.json")).is_file()), "{:?}", saved.ids);
        // read back as L-Brain would
        let listed = kb_core::pending::list(&Space::open(&sp).unwrap());
        assert_eq!(listed.len(), 2);
        let c = listed.iter().find(|c| c.title == "混疊").unwrap();
        assert_eq!((c.kind.as_str(), c.source.as_str()), ("concept", "LoreEcho：傅立葉轉換和取樣有什麼關係？"));
        assert_eq!(c.links.iter().map(|l| (l.to.as_str(), l.rel.as_str())).collect::<Vec<_>>(), vec![(LINKED, "related")]);
        let after: Vec<PathBuf> = files(&sp).into_iter().filter(|p| !p.starts_with(sp.join("pending"))).collect();
        assert_eq!(after, before, "nothing outside pending/ changes");
    }

    #[tokio::test]
    async fn a_refusal_from_a_running_app_is_never_followed_by_a_file() {
        let (url, seen) = fake_brain((StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": "壞了" }))).await;
        let d = tempfile::tempdir().unwrap();
        let sp = personal(d.path());
        // a space exists, so a local copy would be possible: it must not happen
        let t = target(&Brain::at(Some(&url), vec![sp.clone()], "ellrin")).await.unwrap();
        let err = write(&t, &[draft("混疊")], "問題", now()).await.unwrap_err();
        assert!(matches!(&err, PendingError::Refused(m) if m.contains("壞了")), "{err:?}");
        assert!(err.to_string().contains("壞了"), "the message is kept for the author");
        assert_eq!(err.status(), 502);
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert!(!sp.join("pending").exists(), "no file after a refusal");
        // an address that does not answer at all is shown too, and writes nothing
        let err = write(&Target::Server(dead_url()), &[draft("混疊")], "問題", now()).await.unwrap_err();
        assert!(matches!(&err, PendingError::Unreachable(m) if m.starts_with("L-Brain 沒有回應")), "{err:?}");
        assert!(!sp.join("pending").exists(), "no file when the running app did not answer");
    }

    #[tokio::test]
    async fn the_two_paths_are_never_both_taken() {
        let d = tempfile::tempdir().unwrap();
        let sp = personal(d.path());
        // running: the API once, no file
        let (url, seen) = fake_brain((StatusCode::CREATED, json!({ "space": "me", "ids": ["pAPI1"] }))).await;
        let t = target(&Brain::at(Some(&url), vec![sp.clone()], "ellrin")).await.unwrap();
        let saved = write(&t, &[draft("混疊")], "問題", now()).await.unwrap();
        assert_eq!(saved.via, Via::Server);
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert!(!sp.join("pending").exists());
        // closed: one file, and the fake app (still up, but not this Brain's address) hears nothing more
        let t = target(&Brain::at(Some(&dead_url()), vec![sp.clone()], "ellrin")).await.unwrap();
        let saved = write(&t, &[draft("混疊")], "問題", now()).await.unwrap();
        assert_eq!(saved.via, Via::File);
        assert_eq!(seen.lock().unwrap().len(), 1, "the API was not called again");
        assert_eq!(kb_core::pending::list(&Space::open(&sp).unwrap()).len(), 1);
        // an L-Brain that answers wrongly is an error, not a reason for a file
        let wrong = Router::new().route("/api/spaces", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let wrong_url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, wrong).await.unwrap() });
        let err = target(&Brain::at(Some(&wrong_url), vec![sp.clone()], "ellrin")).await.unwrap_err();
        assert!(matches!(err, PendingError::Unreachable(_)), "{err:?}");
        // neither running nor a space: nowhere to write
        let err = target(&Brain::at(Some(&dead_url()), vec![], "ellrin")).await.unwrap_err();
        assert_eq!((err.clone(), err.status()), (PendingError::Down, 503));
        assert_eq!(kb_core::pending::list(&Space::open(&sp).unwrap()).len(), 1, "still only the one file");
    }

    #[tokio::test]
    async fn the_first_question_is_kept_as_from_conversation() {
        let question = "傅立葉轉換和取樣有什麼關係？";
        // as a file
        let d = tempfile::tempdir().unwrap();
        let sp = personal(d.path());
        write(&Target::File(sp.clone()), &[draft("混疊")], question, now()).await.unwrap();
        let card = kb_core::pending::list(&Space::open(&sp).unwrap()).remove(0);
        assert_eq!(card.from_conversation.as_deref(), Some(question));
        // through the API
        let (url, seen) = fake_brain((StatusCode::CREATED, json!({ "ids": ["pAPI1"] }))).await;
        write(&Target::Server(url), &[draft("混疊")], question, now()).await.unwrap();
        assert_eq!(seen.lock().unwrap()[0]["cards"][0]["from_conversation"], question);
        // no question: none kept in the file
        let d2 = tempfile::tempdir().unwrap();
        let sp2 = personal(d2.path());
        write(&Target::File(sp2.clone()), &[draft("混疊")], "", now()).await.unwrap();
        assert_eq!(kb_core::pending::list(&Space::open(&sp2).unwrap()).remove(0).from_conversation, None);
    }

    #[tokio::test]
    async fn a_card_without_a_title_writes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let sp = personal(d.path());
        let (url, seen) = fake_brain((StatusCode::CREATED, json!({ "ids": [] }))).await;
        for t in [Target::File(sp.clone()), Target::Server(url)] {
            let err = write(&t, &[draft("混疊"), draft("  ")], "問題", now()).await.unwrap_err();
            assert!(matches!(err, PendingError::Invalid(_)), "{err:?}");
            assert_eq!(err.status(), 400);
            let err = write(&t, &[], "問題", now()).await.unwrap_err();
            assert!(matches!(err, PendingError::Invalid(_)), "{err:?}");
        }
        assert!(!sp.join("pending").exists());
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn the_members_personal_space_is_picked_else_the_first() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("household");
        Space::create(&home, SpaceConfig { id: "home".into(), name: "家".into(), kind: SpaceKind::Household, members: vec!["ellrin".into(), "daidai".into()], assets: Default::default() }).unwrap();
        let mine = personal(d.path());
        assert_eq!(personal_space(&[home.clone(), mine.clone()], "ellrin"), Some(mine.clone()));
        assert_eq!(personal_space(&[home.clone(), mine.clone()], "daidai"), Some(home.clone()), "no personal space of his: the first");
        assert_eq!(personal_space(&[], "ellrin"), None);
    }
}
