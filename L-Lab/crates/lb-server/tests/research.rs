//! Acceptance: experiments that really run and the research they belong to (`src/research.rs` holds the
//! contract). Written before the code; do not change.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use lb_core::fake::FakeHostBackend;
use lb_core::jobs::JobState;
use lb_server::{AppState, router};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn call(app: &Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let st = res.status();
    (st, serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null))
}

struct T {
    _dir: tempfile::TempDir,
    app: Router,
    hosts: Arc<FakeHostBackend>,
    pid: String,
    sid: String,
    eid: String,
    host: String,
}

impl T {
    async fn new() -> T {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let shared = lb_server::mock_state(None, d.join("private"), d.join("local"), d.join("web"), Some(d.join("chron"))).unwrap();
        let hosts = Arc::new(FakeHostBackend::default());
        let mut st = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("one owner"));
        st.hosts_backend = hosts.clone();
        let app = router(Arc::new(AppState { ..st }));
        let (c, v) = call(&app, "POST", "/api/research", json!({ "name": "街樹降溫", "question": "降溫多少？", "due": "2099-01-01" })).await;
        assert_eq!(c, StatusCode::OK, "{v}");
        let pid = v["id"].as_str().unwrap().to_string();
        let (c, b) = call(&app, "POST", &format!("/api/research/{pid}/study"), json!({})).await;
        assert_eq!(c, StatusCode::OK, "{b}");
        assert_eq!((&b["study"]["name"], &b["study"]["summary"], &b["study"]["chron_project_id"]), (&json!("街樹降溫"), &json!("降溫多少？"), &json!(pid)));
        let sid = b["study"]["id"].as_str().unwrap().to_string();
        let mut eids = vec![];
        for title in ["有樹", "沒有樹"] {
            let (c, e) = call(&app, "POST", &format!("/api/studies/{sid}/experiments"), json!({ "title": title, "change": "樹", "purpose": "比溫度", "primary_metric": "dice", "primary_unit": "" })).await;
            assert_eq!(c, StatusCode::OK, "{e}");
            eids.push(e["id"].as_str().unwrap().to_string());
        }
        let (_, h) = call(&app, "GET", "/api/hosts", Value::Null).await;
        let list = h.as_array().or_else(|| h["hosts"].as_array()).unwrap_or_else(|| panic!("{h}"));
        let host = list.iter().map(|x| x["host"]["id"].as_str().or_else(|| x["id"].as_str()).unwrap()).next().unwrap().to_string();
        T { _dir: dir, app, hosts, pid, sid, eid: eids[0].clone(), host }
    }
    async fn start(&self, command: &str) -> (StatusCode, Value) {
        call(&self.app, "POST", &format!("/api/studies/{}/experiments/{}/start", self.sid, self.eid), json!({ "host_id": self.host, "command": command, "cwd": "/work", "seed": 7 })).await
    }
    async fn run(&self, rid: &str, what: &str) -> (StatusCode, Value) {
        call(&self.app, "POST", &format!("/api/studies/{}/runs/{rid}/{what}", self.sid), json!({})).await
    }
    async fn stage(&self) -> Value {
        call(&self.app, "GET", &format!("/api/research/{}", self.pid), Value::Null).await.1["stages"][4].clone()
    }
    fn change(&self, f: impl Fn(&mut lb_core::jobs::JobStatus)) {
        self.hosts.jobs.lock().unwrap().values_mut().for_each(|(_, s)| f(s));
    }
}

#[tokio::test]
#[ignore = "package L-Lab"]
async fn a_research_has_one_study_and_it_is_linked() {
    let t = T::new().await;
    let (c, again) = call(&t.app, "POST", &format!("/api/research/{}/study", t.pid), json!({})).await;
    assert_eq!((c, &again["study"]["id"]), (StatusCode::OK, &json!(t.sid)), "the same study, not a second one");
    let l = &t.stage().await["links"];
    assert_eq!((l.as_array().map(Vec::len), &l[0]["app"], &l[0]["key"], l[0]["url"].as_str()), (Some(1), &json!("lb"), &json!(t.sid), Some(format!("lore-lb://study/{}", t.sid).as_str())));
    assert_eq!(call(&t.app, "POST", "/api/research/p_nowhere1/study", json!({})).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
#[ignore = "package L-Lab"]
async fn a_run_starts_really_and_comes_back_with_its_numbers() {
    let t = T::new().await;
    let (c, r) = t.start("python train.py --seed 7").await;
    assert_eq!((c, &r["status"], &r["seed"], &r["host_id"]), (StatusCode::OK, &json!("running"), &json!(7), &json!(t.host)), "{r}");
    let rid = r["id"].as_str().unwrap().to_string();
    let job = t.hosts.jobs.lock().unwrap().values().next().unwrap().0.clone();
    assert_eq!((job.command.as_str(), job.cwd.as_str(), Some(job.id.as_str())), ("python train.py --seed 7", "/work", r["tmux_session"].as_str()));
    let (_, live) = call(&t.app, "GET", "/api/runs/live", Value::Null).await;
    assert!(live["runs"].as_array().unwrap().iter().any(|x| x["run"]["id"] == json!(rid) && x["study"] == json!(t.sid)), "{live}");
    t.change(|s| (s.state, s.exit_code, s.ended_at, s.log, s.metrics) = (JobState::Done, Some(0), Some("2026-12-01T03:00:00Z".into()), "epoch 9\ndone\n".into(), [("dice".to_string(), 0.912)].into()));
    let (c, r) = t.run(&rid, "refresh").await;
    assert_eq!((c, &r["status"], &r["final_metrics"]["dice"], &r["ended_at"]), (StatusCode::OK, &json!("done"), &json!(0.912), &json!("2026-12-01T03:00:00Z")), "{r}");
    assert!(r["log_excerpt"].as_str().unwrap().contains("done"));
    let (_, l) = call(&t.app, "GET", &format!("/api/studies/{}/runs/{rid}/log?lines=1", t.sid), Value::Null).await;
    assert_eq!((l["text"].as_str().map(str::trim), &l["exit_code"]), (Some("done"), &json!(0)));
    // one of two experiments is done, L-Chron knows
    assert_eq!(t.stage().await["pct"], json!(50.0));
    let r = lore_chron::research::Research::at(&t._dir.path().join("chron")).unwrap();
    let day = chrono::Local::now().date_naive();
    let e = r.store().entries(&t.pid, day - chrono::Duration::days(1), day).unwrap();
    assert!(e.iter().any(|e| e.text.contains("跑完了") && e.text.contains("0.912")), "{e:?}");
}

#[tokio::test]
#[ignore = "package L-Lab"]
async fn what_did_not_start_is_no_run_and_not_knowing_is_no_failure() {
    let t = T::new().await;
    assert_eq!(t.start("   ").await.0, StatusCode::BAD_REQUEST);
    *t.hosts.unreachable.lock().unwrap() = Some("連不上".into());
    let (c, v) = t.start("python train.py").await;
    assert_eq!((c, v["error"].as_str().is_some_and(|e| e.contains("連不上"))), (StatusCode::BAD_GATEWAY, true), "{v}");
    let (_, b) = call(&t.app, "GET", &format!("/api/studies/{}", t.sid), Value::Null).await;
    assert_eq!(b["experiments"][0]["runs"], json!([]), "no run is written");
    *t.hosts.unreachable.lock().unwrap() = None;
    let (_, r) = t.start("python train.py").await;
    let rid = r["id"].as_str().unwrap().to_string();
    *t.hosts.unreachable.lock().unwrap() = Some("連不上".into());
    let (c, r) = t.run(&rid, "refresh").await;
    assert_eq!((c, &r["status"], r["anomaly"].as_str().is_some_and(|a| a.contains("連不上"))), (StatusCode::OK, &json!("running"), true), "{r}");
    *t.hosts.unreachable.lock().unwrap() = None;
    t.change(|s| s.state = JobState::Interrupted);
    let (_, r) = t.run(&rid, "refresh").await;
    assert_eq!((&r["status"], r["anomaly"].as_str().is_some_and(|a| a.contains("中斷"))), (&json!("interrupted"), true), "{r}");
    assert_eq!(t.stage().await["pct"], json!(0.0), "an interrupted run finishes nothing");
}

#[tokio::test]
#[ignore = "package L-Lab"]
async fn he_can_stop_a_run() {
    let t = T::new().await;
    let (_, r) = t.start("python train.py").await;
    let (c, r) = t.run(r["id"].as_str().unwrap(), "stop").await;
    assert_eq!((c, &r["status"]), (StatusCode::OK, &json!("stopped")), "{r}");
}

#[tokio::test]
#[ignore = "package L-Lab"]
async fn the_desktop_widget_may_read_and_strangers_may_not() {
    let t = T::new().await;
    for (origin, ok) in [("deck://desktop", true), ("http://127.0.0.1:7880", true), ("https://example.com", false), ("http://127.0.0.1.example.com", false)] {
        let req = Request::builder().uri("/api/deck/summary").header("origin", origin).body(Body::empty()).unwrap();
        let res = t.app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.headers().contains_key("access-control-allow-origin"), ok, "{origin}");
    }
}
