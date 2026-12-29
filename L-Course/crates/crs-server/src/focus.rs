//! What L-Course offers through L-Echo while it is in front (`lore_shell::focus`, `docs/echo-focus.md`):
//! `ask` (`Kind::Talk`, `typed`): 問這堂課. L-Echo is the teaching assistant in class: the page reports the
//! lesson and the passage on the board as its state, so a question needs no explaining of where he is.
//! Confirmed notes (`note`, or `ask` replies prefixed with `〔筆記〕`) and classroom Q&A turns are
//! brought back into `lecture-notes/{slug}.{json,md}` when backed by a [`CourseStore`].

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crs_core::CourseStore;
use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, TurnDone};
use serde_json::{Value, json};

use crate::{LectureNoteKeyPoint, LectureNoteQa, record_lecture_note_in_store};

/// Longest piece of the board given to the model (characters).
const CUT: usize = 1500;

/// A reply of `ask` that begins with this mark is shown by L-Echo as a confirmable draft
/// and brought back as a lecture note key point when confirmed.
const NOTE_MARK: &str = "〔筆記〕";

const ASK_RULES: &str = "你是這堂課的助教，坐在學生旁邊小聲幫忙。用台灣繁體中文，術語保留英文，2 到 4 句。緊扣附上的這一段；附上的內容沒有、你又不確定的事，直接說不確定。\
學生要你把重點記進課堂筆記（不管怎麼說：記進筆記、記下來、幫我抄重點、存成筆記…）時，第一行以「〔筆記〕」開頭，後面直接寫 1 到 3 句重點摘要，不要加前言。你不會自己存檔：以「〔筆記〕」開頭的回答會先讓學生確認再存回筆記。";

const NOTE_RULES: &str = "把這堂課這一段的核心重點整理成 1 到 3 句精簡課堂筆記。用台灣繁體中文，術語保留英文，不要加前言，不要 Markdown 標題。只根據附上的這一段。";

/// Natural-language requests asking Echo to record a note into the lecture notes.
fn wants_note(question: &str) -> bool {
    let q = question.to_lowercase();
    [
        "記進筆記", "記到筆記", "存成筆記", "寫進筆記", "做筆記", "做個筆記",
        "抄重點", "記下來", "記一下", "幫我記", "take a note", "save note",
    ]
    .iter()
    .any(|w| q.contains(w))
}

#[derive(Default)]
pub struct CourseHost {
    store: Option<CourseStore>,
}

impl CourseHost {
    pub fn with_store(store: CourseStore) -> Self {
        Self { store: Some(store) }
    }
}

pub fn host(store: CourseStore) -> Arc<dyn Host> {
    Arc::new(CourseHost::with_store(store))
}

fn field<'a>(state: &'a Value, key: &str) -> &'a str {
    state[key].as_str().unwrap_or("").trim()
}

fn note_point_id(course: &str, section: &str, text: &str) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    course.hash(&mut h);
    section.hash(&mut h);
    text.hash(&mut h);
    format!("echo-{:012x}", h.finish() & 0xffff_ffff_ffff)
}

impl Host for CourseHost {
    fn functions(&self, doc: &str, _state: &Value) -> Vec<Function> {
        if doc.trim().is_empty() {
            return vec![];
        }
        let f = |id: &str, label: &str, icon: &str, typed| Function {
            id: id.into(),
            label: label.into(),
            icon: icon.into(),
            kind: Kind::Talk,
            needs: Needs::Doc,
            typed,
        };
        vec![
            f("ask", "問這堂課", "chat", true),
            f("simpler", "講簡單一點", "spark", false),
            f("quiz", "考我這一段", "check", false),
            f("note", "記進筆記", "pen", false),
        ]
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        Box::pin(async move {
            let s = &req.state;
            let (course, section, said, board) = (
                field(s, "course"),
                field(s, "section"),
                field(s, "said"),
                field(s, "board"),
            );
            if course.is_empty() {
                return Err((409, "先進教室開始上課".into()));
            }
            let lecturer = field(s, "lecturer");
            let lecturer = if lecturer.is_empty() { "Echo 助教" } else { lecturer };
            let function = if req.function == "ask" && wants_note(&req.question) {
                "note"
            } else {
                req.function.as_str()
            };
            let message = match (req.question.trim(), function) {
                (q, _) if !q.is_empty() => q.to_string(),
                (_, "simpler") => "這一段我沒聽懂，換個更簡單的說法，舉一個生活裡的例子。".into(),
                (_, "quiz") => "針對這一段問我一題，先不要給答案。".into(),
                (_, "ask") => "這一段的重點是什麼？".into(),
                (_, "note") => "把這一段整理成精簡的課堂筆記。".into(),
                (_, f) => return Err((404, format!("L-Course 沒有這個功能：{f}"))),
            };
            let cut = |t: &str| t.chars().take(CUT).collect::<String>();
            let mut context = format!("〔正在上的課〕{course}\n〔這一段〕{section}\n");
            for (name, text) in [("老師剛說", said), ("黑板上", board)] {
                if !text.is_empty() {
                    context += &format!("〔{name}〕{}\n", cut(text));
                }
            }
            let make_rec = |kind: &str| {
                json!({
                    "kind": kind,
                    "course": course,
                    "section": section,
                    "lecturer": lecturer,
                })
            };
            if function == "note" {
                return Ok(Brief {
                    rules: NOTE_RULES.into(),
                    context,
                    message,
                    persona: false,
                    draft: true,
                    record: make_rec("note"),
                    ..Default::default()
                });
            }
            Ok(Brief {
                rules: ASK_RULES.into(),
                context,
                message,
                persona: true,
                draft_mark: if function == "ask" { NOTE_MARK.into() } else { String::new() },
                draft_record: if function == "ask" { make_rec("note") } else { Value::Null },
                record: make_rec(function),
                ..Default::default()
            })
        })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let store = self.store.clone();
        Box::pin(async move {
            let answer = done.answer.trim();
            if answer.is_empty() {
                return Err((400, "沒有回答".into()));
            }
            let Some(store) = store else {
                return Ok(());
            };
            let doc = done.doc.trim();
            if doc.is_empty() {
                return Ok(());
            }
            let rec = &done.record;
            let kind = rec["kind"].as_str().unwrap_or(&done.function);
            let course_title = rec["course"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(doc);
            let section = rec["section"].as_str().map(str::trim).unwrap_or("");
            let lecturer = rec["lecturer"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Echo 助教");

            let (key_point, qa) = if kind == "note" {
                let heading = if section.is_empty() { "Echo 助教筆記" } else { section };
                (
                    Some(LectureNoteKeyPoint {
                        id: note_point_id(doc, heading, answer),
                        heading: heading.to_string(),
                        summary: answer.to_string(),
                    }),
                    None,
                )
            } else {
                let q = done.question.trim();
                let q = if q.is_empty() {
                    match kind {
                        "simpler" => "講簡單一點",
                        "quiz" => "考我這一段",
                        _ => "問這堂課",
                    }
                } else {
                    q
                };
                (
                    None,
                    Some(LectureNoteQa {
                        question: q.to_string(),
                        answer: answer.to_string(),
                        concept: if section.is_empty() {
                            course_title.to_string()
                        } else {
                            section.to_string()
                        },
                        asked_at: String::new(),
                    }),
                )
            };

            record_lecture_note_in_store(&store, doc, course_title, lecturer, key_point, qa)
                .map(|_| ())
                .map_err(|e| (500, e))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tempfile::TempDir;
    use tower::ServiceExt;

    fn ask(function: &str, question: &str, state: Value) -> BriefRequest {
        BriefRequest {
            function: function.into(),
            doc: "lesson-1".into(),
            state,
            selection: None,
            question: question.into(),
        }
    }

    #[tokio::test]
    async fn the_assistant_gets_the_passage_on_the_board_and_only_in_class() {
        let h = CourseHost::default();
        assert!(h.functions("", &Value::Null).is_empty(), "outside a lesson there is nothing to ask about");
        let fns = h.functions("lesson-1", &Value::Null);
        assert_eq!(fns.iter().filter(|f| f.typed).count(), 1);
        assert_eq!(fns.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["ask", "simpler", "quiz", "note"]);
        let s = json!({ "course": "機器人強化學習", "section": "獎勵函數", "said": "跌倒要扣分", "board": "r = v - e" });
        let b = h.brief(ask("ask", "為什麼要扣分？", s.clone())).await.unwrap();
        assert_eq!(b.message, "為什麼要扣分？");
        assert_eq!(b.draft_mark, NOTE_MARK);
        assert_eq!(b.draft_record["kind"], "note");
        for part in ["機器人強化學習", "獎勵函數", "跌倒要扣分", "r = v - e"] {
            assert!(b.context.contains(part), "{part}");
        }
        assert!(h.brief(ask("quiz", "", s.clone())).await.unwrap().message.contains("不要給答案"));
        let note_b = h.brief(ask("note", "", s.clone())).await.unwrap();
        assert!(note_b.draft);
        assert_eq!(note_b.record["kind"], "note");
        let natural_note = h.brief(ask("ask", "幫我把這段記進筆記", s)).await.unwrap();
        assert!(natural_note.draft, "natural language note request routes to draft brief");
        assert_eq!(natural_note.record["kind"], "note");
        assert_eq!(h.brief(ask("ask", "嗨", Value::Null)).await.unwrap_err().0, 409);
    }

    #[tokio::test]
    async fn turn_bringback_persists_notes_and_qa_into_lecture_notes() {
        let dir = TempDir::new().unwrap();
        let store = CourseStore::new(dir.path().to_path_buf());
        let h = CourseHost::with_store(store);

        // 1. Confirmed draft note brings back as a key point
        h.turn(TurnDone {
            function: "note".into(),
            doc: "lesson-rl-01".into(),
            record: json!({ "kind": "note", "course": "機器人強化學習", "section": "獎勵函數", "lecturer": "林教授" }),
            question: "整理重點".into(),
            answer: "獎勵函數透過跌倒扣分抑制不穩定姿態。".into(),
            engine: "claude".into(),
        })
        .await
        .unwrap();

        // 2. Ask Q&A turn brings back into qa_history
        h.turn(TurnDone {
            function: "ask".into(),
            doc: "lesson-rl-01".into(),
            record: json!({ "kind": "ask", "course": "機器人強化學習", "section": "獎勵函數", "lecturer": "林教授" }),
            question: "為什麼要扣分？".into(),
            answer: "避免策略學會靠向前摔倒來快速結束回合。".into(),
            engine: "claude".into(),
        })
        .await
        .unwrap();

        let md = std::fs::read_to_string(dir.path().join("lecture-notes/lesson-rl-01.md")).unwrap();
        assert!(md.contains("獎勵函數透過跌倒扣分抑制不穩定姿態。"), "{md}");
        assert!(md.contains("為什麼要扣分？"), "{md}");
        assert!(md.contains("避免策略學會靠向前摔倒來快速結束回合。"), "{md}");

        // Empty answer is refused
        let err = h
            .turn(TurnDone {
                function: "note".into(),
                doc: "lesson-rl-01".into(),
                record: json!({ "kind": "note" }),
                question: "".into(),
                answer: "   ".into(),
                engine: "claude".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(err.0, 400);
    }

    #[tokio::test]
    async fn invoke_and_turn_routes_work_through_isolated_router() {
        let dir = TempDir::new().unwrap();
        let app = crate::build_router(crate::AppState::new(
            dir.path().to_path_buf(),
            dir.path().join("packs"),
            dir.path().join("logs"),
            "ellrin".into(),
            false,
        ));
        // Isolated server must NOT launch real L-Echo: /api/lore/invoke returns 503 cleanly
        let inv = app
            .clone()
            .oneshot(
                Request::post("/api/lore/invoke")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "doc": "lesson-rl-02",
                            "title": "機器人強化學習",
                            "state": { "course": "機器人強化學習", "section": "獎勵設計" },
                            "function": "ask",
                            "prompt": "這段重點？"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(inv.status(), StatusCode::SERVICE_UNAVAILABLE);

        // /api/lore/turn brings back a confirmed note and GET /api/lecture/notes/{id} serves it
        let turn = app
            .clone()
            .oneshot(
                Request::post("/api/lore/turn")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "function": "note",
                            "doc": "lesson-rl-02",
                            "record": { "kind": "note", "course": "機器人強化學習", "section": "獎勵設計" },
                            "question": "記下來",
                            "answer": "稀疏獎勵容易讓探索停滯，常需搭配塑形項。",
                            "engine": "echo"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(turn.status(), StatusCode::OK);

        let notes_res = app
            .oneshot(Request::get("/api/lecture/notes/lesson-rl-02").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(notes_res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(notes_res.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["found"], true);
        assert_eq!(body["notes"]["keyPoints"][0]["summary"], "稀疏獎勵容易讓探索停滯，常需搭配塑形項。");
    }
}
