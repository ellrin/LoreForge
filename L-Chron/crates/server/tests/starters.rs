//! Starter acceptance: for every starter of `private-example/LoreChron/starters/` that has a
//! week fixture `tests/fixtures/week-<id>.json`, create a project through the route, apply the
//! week (anchors, entries with values, checklist ticks), then check progress and the timeline.
//! Every starter must have a fixture: a starter is an example the author wants to run.
//!
//! Fixture: `{"anchors": {"<name>": "+<days>"}, "entries": [{"day": -6..0, "text", "values":
//! {"<starter series id>": number | ["names"]}, "milestone"?: "<starter milestone id>"}],
//! "checklist_done": {"<starter milestone id>": [item indexes]}, "expect": {"<starter milestone
//! id>": {"pct_min", "pct_max"}}, "timeline_days_with_entries": n}`. Starter ids become the new
//! ids through the `ids` of the create answer. No network, no model.

mod common;

use axum::http::StatusCode;
use ch_server::llm::Models;
use chrono::{Duration, Local};
use common::*;
use serde_json::{Value, json};

fn fixtures_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// The new id of a starter id (the answer's `ids`), or the id itself when the starter keeps it.
fn mapped(ids: &Value, old: &str) -> String {
    ids.get(old).and_then(Value::as_str).unwrap_or(old).to_string()
}

async fn run_starter(id: &str, fixture: &Value) {
    let app = app_with(Models::scripted(&[]));
    app.install_starter(&example_starters().join(id), id);
    let today = Local::now().date_naive();
    let days = |s: &str| -> i64 { s.trim_start_matches('+').parse().unwrap_or_else(|_| panic!("{id}: bad day offset {s}")) };

    // create through the route (the form is the one the 建立 screen sends)
    let anchors: Vec<Value> = fixture["anchors"].as_object().into_iter().flatten().map(|(name, off)| json!({ "name": name, "date": (today + Duration::days(days(off.as_str().unwrap_or("+0")))).to_string() })).collect();
    let form = json!({ "name": format!("驗收 {id}"), "summary": "", "description": "", "anchors": anchors });
    let (st, p) = app.post("/api/projects", json!({ "starter": id, "form": form })).await;
    assert_eq!(st, StatusCode::OK, "{id}: {p}");
    let (pid, ids) = (p["id"].as_str().unwrap().to_string(), p["ids"].clone());

    // the week's entries, values by the new series ids
    for e in fixture["entries"].as_array().into_iter().flatten() {
        let mut values = serde_json::Map::new();
        for (sid, v) in e["values"].as_object().into_iter().flatten() {
            values.insert(mapped(&ids, sid), v.clone());
        }
        let mut body = json!({ "date": (today + Duration::days(e["day"].as_i64().unwrap_or(0))).to_string(), "text": e["text"], "values": values });
        if let Some(m) = e["milestone"].as_str() {
            body["milestone"] = json!(mapped(&ids, m));
        }
        let (st, r) = app.post(&format!("/api/projects/{pid}/entries"), body).await;
        assert_eq!(st, StatusCode::OK, "{id}: entry {e}: {r}");
    }

    // checklist items ticked: read the milestones, set `done`, PUT the whole list back
    if let Some(done) = fixture["checklist_done"].as_object().filter(|d| !d.is_empty()) {
        let (_, one) = app.get(&format!("/api/projects/{pid}")).await;
        let mut ms = one["milestones"].clone();
        for (old, idx) in done {
            let new = mapped(&ids, old);
            let m = ms.as_array_mut().unwrap().iter_mut().find(|m| m["id"] == new).unwrap_or_else(|| panic!("{id}: no milestone {new} for {old}"));
            for i in idx.as_array().into_iter().flatten().filter_map(Value::as_u64) {
                m["progress"]["items"][i as usize]["done"] = json!(true);
            }
        }
        let (st, r) = app.put(&format!("/api/projects/{pid}/milestones"), ms).await;
        assert_eq!(st, StatusCode::OK, "{id}: {r}");
    }

    // progress
    let (_, rows) = app.get(&format!("/api/projects/{pid}/progress")).await;
    for (old, range) in fixture["expect"].as_object().into_iter().flatten() {
        let new = mapped(&ids, old);
        let row = rows.as_array().unwrap().iter().find(|r| r["milestone"] == new).unwrap_or_else(|| panic!("{id}: no progress row for {old}"));
        let pct = row["value"]["pct"].as_f64().unwrap();
        let (lo, hi) = (range["pct_min"].as_f64().unwrap_or(0.0), range["pct_max"].as_f64().unwrap_or(100.0));
        assert!(pct >= lo && pct <= hi, "{id}: {old} is {pct} %, expected {lo}..={hi} ({row})");
    }

    // timeline: the days of the week that have entries
    let (st, cells) = app.get(&format!("/api/projects/{pid}/timeline?from={}&to={today}&zoom=day", today - Duration::days(6))).await;
    assert_eq!(st, StatusCode::OK, "{id}: {cells}");
    let with_entries = cells.as_array().unwrap().iter().filter(|c| !c["entries"].as_array().unwrap().is_empty()).count();
    let want = fixture["timeline_days_with_entries"].as_u64().unwrap_or(with_entries as u64) as usize;
    assert_eq!(with_entries, want, "{id}: days with entries");
}

#[tokio::test]
async fn starters_acceptance() {
    // every starter is an example the author wants to run: each must have a week fixture
    let mut ran = 0;
    for e in std::fs::read_dir(example_starters()).into_iter().flatten().flatten() {
        let id = e.file_name().to_string_lossy().to_string();
        let text = std::fs::read_to_string(fixtures_dir().join(format!("week-{id}.json"))).unwrap_or_else(|_| panic!("starter {id} has no tests/fixtures/week-{id}.json"));
        let fixture: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("week-{id}.json: {e}"));
        run_starter(&id, &fixture).await;
        ran += 1;
    }
    assert!(ran >= 5, "only {ran} starters ran");
}
