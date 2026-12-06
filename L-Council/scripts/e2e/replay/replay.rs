//! Replays what one seat of a recorded meeting would say to one author sentence, on the real local
//! model and nothing else (no cloud call is ever started from here). `#[ignore]`d: it is a tool, not
//! a test. It is compiled into the tests of `roles/speaker.rs` (`#[path]`), so it uses the seat's own
//! code path: `Situation` as the conductor builds it, `ModelSpeaker`, `Models::run`.
//!
//! Run it with `scripts/e2e/replay/run.sh <cases.json>` (see `README.md` next to this file).
//!
//! The case file:
//! ```json
//! { "data": "/scratch/copy-of-lc-data", "meeting": "m0mxaqtsuf00", "out": "/scratch/out",
//!   "cases": [ { "id": "c1", "seat": "expert-1", "say": "那第二年呢？", "upto": 40,
//!                "to": null, "what": "both", "brief_version": 2 } ] }
//! ```
//! - `upto`: the utterance `say` takes the place of: the log is read up to it (what was said before,
//!   from the recorded log), `say` is added as the author's words. Left out = after the whole log.
//! - `brief_version`: the version of the seat's 文案 for the section in view (left out = the newest);
//!   `brief_file` / `overall_file` replace the text of the 文案 by the text of a file.
//! - `minutes`: `"recorded"` (default; the recorded minutes cut to what was said before `upto`) or `"none"`.
//! - `what`: `speak` (the seat is asked to speak, no hand line), `hand` (only the hand line) or `both`
//!   (the hand line, then a speech that carries it, as when the author points at a raised hand).
//! - `repeat`: how many times to run it (a small model answers differently each time).
//!
//! What the conductor's code would decide from what the model wrote is part of the result (`decision`): for a hand line whether it is
//! a lookup (`prompt::lookup_of_hand`, with the case's `say` as the author's sentence); for a speech whether it says its material lacks
//! the answer (a lookup would start, `prompt::says_it_lacks`), and for a terse sentence whether it only asks back (the seat is asked
//! once more with the line 「不要反問…」: that second speech is `speech_again`, as `Inner::model_speech` does it).
//!
//! Results: `<out>/results.json` and `<out>/results.md` (request, hand line, speech, seconds), and the
//! trace of every call in `<out>/trace/`.

use super::*;
use lc_core::prompt::Scene;
use lc_core::{Brief, Meeting, Minutes, Store, Utterance, UtteranceKind, View};
use serde_json::Value;
use std::path::PathBuf;

fn text_of(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from)
}

/// The seat's 文案 as the case wants them: the newest version of each key, or the version asked for.
fn briefs_of(data: &std::path::Path, meeting: &str, seat: &str, case: &Value) -> Vec<Brief> {
    let file = data.join("meetings").join(meeting).join("seats").join(seat).join("briefs.jsonl");
    let all: Vec<Brief> = std::fs::read_to_string(&file).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let want = case.get("brief_version").and_then(Value::as_u64).map(|v| v as u32);
    let mut keys: Vec<String> = all.iter().map(|b| b.key.clone()).collect();
    keys.sort();
    keys.dedup();
    let mut out: Vec<Brief> = Vec::new();
    for key in keys {
        let mine = all.iter().filter(|b| b.key == key && (key.is_empty() || want.is_none_or(|w| b.version <= w)));
        if let Some(b) = mine.max_by_key(|b| b.version) {
            out.push(b.clone());
        }
    }
    let mut replace = |key: &str, file: Option<String>| {
        if let Some(f) = file {
            let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{f}: {e}"));
            out.retain(|b| b.key != key);
            out.push(Brief { version: 1, at: "2026-12-05T00:00:00Z".into(), ..Brief::new(key, &text, "replay", 0) });
        }
    };
    replace(lc_core::Topic::TALK_FILE, text_of(case, "brief_file"));
    replace(Brief::OVERALL, text_of(case, "overall_file"));
    out
}

/// What the situation is at the author's sentence.
fn situation_at(data: &std::path::Path, store: &lc_core::store::FileStore, meeting: &Meeting, case: &Value) -> Situation {
    let seat_id = text_of(case, "seat").unwrap_or_else(|| "expert-1".into());
    let seat = meeting.seat(&seat_id).unwrap_or_else(|| panic!("no seat {seat_id}")).clone();
    let full = store.log(&meeting.id).unwrap();
    let at = case.get("upto").and_then(Value::as_u64).unwrap_or_else(|| full.last().map_or(1, |u| u.seq + 1));
    let mut log: Vec<Utterance> = full.into_iter().filter(|u| u.seq < at).collect();
    let mut said = Utterance::new(lc_core::AUTHOR, UtteranceKind::Say, text_of(case, "say").expect("a case needs `say`"));
    said.seq = at;
    said.to = text_of(case, "to");
    log.push(said);
    let minutes = if text_of(case, "minutes").as_deref() == Some("none") {
        Minutes::default()
    } else {
        let m = store.minutes(&meeting.id).unwrap();
        Minutes { items: m.items.into_iter().filter(|i| i.refs.iter().all(|r| *r < at)).collect(), contradictions: vec![], upto: m.upto.min(at.saturating_sub(1)) }
    };
    let briefs = briefs_of(data, &meeting.id, &seat_id, case);
    let doc = lc_core::table::talk_doc(meeting);
    let lines = doc.section(lc_core::Topic::TALK_FILE).map_or(0, |s| s.paragraphs.len());
    let view = View { file: lc_core::Topic::TALK_FILE.into(), first: 0, last: lines.saturating_sub(1), current: 0 };
    let (scene, _notes) = Scene::of(Some(&doc), Some(&view), &briefs, &minutes, &log);
    Situation { meeting: meeting.clone(), seat, scene, line: None }
}

#[tokio::test]
#[ignore = "a tool: needs the real local model; run it with scripts/e2e/replay/run.sh"]
async fn replay_a_seat() {
    let cases_file = std::env::var("LC_REPLAY_CASES").expect("LC_REPLAY_CASES = the case file");
    let spec: Value = serde_json::from_str(&std::fs::read_to_string(&cases_file).expect("the case file")).expect("the case file is JSON");
    let data = PathBuf::from(spec["data"].as_str().expect("`data`: a COPY of a meeting's data folder"));
    assert!(!data.starts_with(dirs::data_dir().unwrap_or_default().join("LoreCouncil")), "never the real data folder");
    assert!(std::env::var("LOREFORGE_NO_KEYCHAIN").is_ok_and(|v| v == "1"), "set LOREFORGE_NO_KEYCHAIN=1: this tool never reaches the cloud or the keychain");
    let out = PathBuf::from(spec["out"].as_str().expect("`out`: a folder for the results"));
    std::fs::create_dir_all(&out).unwrap();
    let store = lc_core::store::FileStore::open(&data);
    let meeting = store.meeting(spec["meeting"].as_str().expect("`meeting`")).expect("the meeting");
    let home = lore_home::Home::discover(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let models = Arc::new(Models::new(Some(home), &data).traced(out.join("trace")));
    let speaker = ModelSpeaker::new(models);
    let mut results: Vec<Value> = Vec::new();
    let mut md = String::new();
    for case in spec["cases"].as_array().expect("`cases`") {
        let id = text_of(case, "id").unwrap_or_default();
        let what = text_of(case, "what").unwrap_or_else(|| "both".into());
        for run in 0..case.get("repeat").and_then(Value::as_u64).unwrap_or(1) {
            let mut sit = situation_at(&data, &store, &meeting, case);
            let (mut hand, mut hand_s) = (None, 0.0);
            if what != "speak" {
                let t = std::time::Instant::now();
                hand = Some(speaker.hand(&sit).await.map_err(|e| e.to_string()));
                hand_s = t.elapsed().as_secs_f64();
            }
            let line = match &hand {
                Some(Ok(Some(l))) => Some(l.clone()),
                _ => None,
            };
            let hand_text = match &hand {
                None => Value::Null,
                Some(Ok(Some(l))) => Value::String(l.clone()),
                Some(Ok(None)) => Value::String("（略過）".into()),
                Some(Err(e)) => Value::String(format!("（錯誤：{e}）")),
            };
            let say = text_of(case, "say").unwrap_or_default();
            let mut decision: Vec<String> = Vec::new();
            if let Some(Ok(Some(l))) = &hand {
                decision.push(match lc_core::prompt::lookup_of_hand(l, &say) {
                    Some(q) => format!("手：查（問「{q}」）"),
                    None => "手：一般的手".into(),
                });
            }
            let (mut speech, mut speech_s) = (Value::Null, 0.0);
            let mut again = Value::Null;
            if what != "hand" && (what == "speak" || line.is_some()) {
                sit.line = line.clone();
                let t = std::time::Instant::now();
                let said = speaker.speak(&sit, &|_| {}).await;
                speech_s = t.elapsed().as_secs_f64();
                speech = match &said {
                    Ok(s) => Value::String(s.clone()),
                    Err(e) => Value::String(format!("（錯誤：{e}）")),
                };
                if let Ok(s) = &said {
                    let words = lc_core::prompt::split_lookup(s).speech;
                    let terse = lc_core::prompt::Kind::of(&say) == lc_core::prompt::Kind::Plain && lc_core::prompt::is_terse(&say);
                    let asks = lc_core::prompt::asks(&say);
                    decision.push(format!(
                        "發言：{}；{}",
                        if lc_core::prompt::split_lookup(s).question.is_some() { "有〔要查〕標記，查" } else if asks && lc_core::prompt::says_it_lacks(&words) { "沒有標記但說資料裡沒有，程式開始查" } else { "不查" },
                        if terse && lc_core::prompt::only_asks(&words) { "短句只反問，再問一次" } else if terse { "短句，先說讀法再回答" } else { "不是短句" }
                    ));
                    if terse && lc_core::prompt::only_asks(&words) {
                        let mut second = sit.clone();
                        second.line = Some(lc_core::prompt::with_no_ask_back(sit.line.as_deref()));
                        let t = std::time::Instant::now();
                        let r = speaker.speak(&second, &|_| {}).await;
                        again = Value::String(match r {
                            Ok(s) => format!("（{:.1} 秒）{s}", t.elapsed().as_secs_f64()),
                            Err(e) => format!("（錯誤：{e}）"),
                        });
                    }
                }
            }
            let request = Ask::of(&speech_context(&sit.seat, &sit.meeting, &sit.scene, sit.line.as_deref())).user;
            md.push_str(&format!("## {id} #{run}　{}\n\n作者：{}\n\n", sit.seat.role.name, case["say"].as_str().unwrap_or("")));
            if !hand_text.is_null() {
                md.push_str(&format!("舉手（{hand_s:.1} 秒）：{}\n\n", hand_text.as_str().unwrap_or("")));
            }
            if let Some(s) = speech.as_str() {
                md.push_str(&format!("發言（{speech_s:.1} 秒，{} 字）：\n\n{s}\n\n", s.chars().count()));
            }
            if let Some(s) = again.as_str() {
                md.push_str(&format!("再問一次的發言：\n\n{s}\n\n"));
            }
            if !decision.is_empty() {
                md.push_str(&format!("程式的判斷：{}\n\n", decision.join("｜")));
            }
            md.push_str(&format!("<details><summary>request（{} 字）</summary>\n\n```\n{request}\n```\n\n</details>\n\n", request.chars().count()));
            results.push(serde_json::json!({"id": id, "run": run, "seat": sit.seat.id, "say": case["say"], "hand": hand_text, "hand_seconds": hand_s, "speech": speech, "speech_seconds": speech_s, "speech_again": again, "decision": decision, "request": request}));
            std::fs::write(out.join("results.json"), serde_json::to_string_pretty(&results).unwrap()).unwrap();
            std::fs::write(out.join("results.md"), &md).unwrap();
            eprintln!("replay {id} #{run}: hand {} · speech {speech_s:.1}s · {} · {}", hand_text.as_str().unwrap_or("-"), speech.as_str().unwrap_or("-").chars().take(60).collect::<String>(), decision.join("｜"));
        }
    }
    Models::quit();
}
