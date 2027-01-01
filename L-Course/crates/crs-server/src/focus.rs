//! What L-Course offers through L-Echo while it is in front (`lore_shell::focus`, `docs/echo-focus.md`):
//! - Full-scene `EchoSceneContext` (`scene`, `facility`, `course`, `lesson`, `step`, `objective`, `board`, `error`)
//!   so Echo stays helpful across campus streets, facilities, study room, AND the lecture board.
//! - Injects current course familiarity from `review::standings` into `CourseHost::brief`.
//! - Supports `create-course` (`Kind::Talk`, `draft: true`) for oral course creation: once the
//!   learner confirms the draft in L-Echo, `TurnDone` builds & persists a Phase 1 skeleton +
//!   Phase 2 sliding window queue in `CourseStore`.
//! - Confirmed notes (`note`, or `ask` replies prefixed with `〔筆記〕`) and classroom Q&A turns are
//!   brought back into `lecture-notes/{slug}.{json,md}` when backed by a [`CourseStore`].

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crs_core::curriculum_architect::{
    CourseTrackMode, Program, build_kuberay_spiral_program, build_kubernetes_prereq_program,
    build_physical_ai_program,
};
use crs_core::facilities::default_campus_facilities;
use crs_core::lesson::SlidingWindowQueue;
use crs_core::schema::{CourseMode, CourseRequest, CourseSourceKind, CourseSourceRef, EchoSceneContext};
use crs_core::CourseStore;
use lore_cards::Standing;
use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, TurnDone};
use serde_json::{Value, json};

use crate::{LectureNoteKeyPoint, LectureNoteQa, record_lecture_note_in_store, review};

/// Longest piece of the board given to the model (characters).
const CUT: usize = 1500;

/// A reply of `ask` that begins with this mark is shown by L-Echo as a confirmable draft
/// and brought back as a lecture note key point when confirmed.
const NOTE_MARK: &str = "〔筆記〕";

/// A reply of `ask` that begins with this mark proposes an oral course creation draft.
const COURSE_MARK: &str = "〔開課〕";

const ASK_RULES: &str = "你是 Echo，陪學生走在數位學院裡的隨行助教。用台灣繁體中文，術語保留英文，2 到 4 句。緊扣附上的場景、目標、黑板與熟悉度狀態；學生已懂的概念不必重頭解釋，正在學的可以順手追問一句；附上的內容沒有、你又不確定的事，直接說不確定。\
學生要你把重點記進課堂筆記（不管怎麼說：記進筆記、記下來、幫我抄重點、存成筆記…）時，第一行以「〔筆記〕」開頭，後面直接寫 1 到 3 句重點摘要，不要加前言。你不會自己存檔：以「〔筆記〕」開頭的回答會先讓學生確認再存回筆記。";

const NOTE_RULES: &str = "把這堂課這一段的核心重點整理成 1 到 3 句精簡課堂筆記。用台灣繁體中文，術語保留英文，不要加前言，不要 Markdown 標題。只根據附上的這一段。";

const CREATE_COURSE_RULES: &str = "學生想用口述開啟一門新課程。請整理成一份簡短開課草案讓學生確認，格式嚴格為三行：\n主題：<領域或課名>\n目標：<一句話學習目標>\n課型：<spiral 或 textbook>\n用台灣繁體中文，不要加前言或額外段落。確認後系統會自動啟動分層骨架生成。";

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

/// Natural-language requests asking Echo to start a new course orally.
/// Supports both contiguous phrases ("幫我開一門課：KubeRay") and split phrases ("幫我開一門 KubeRay 課").
pub(crate) fn wants_oral_course(question: &str) -> bool {
    let q = question.to_lowercase();
    let direct = [
        "開一門課", "開門課", "開一堂課", "幫我排課", "口述開課", "建立課程", "想學一門",
        "幫我開課", "開新課", "create course", "new course",
    ]
    .iter()
    .any(|w| q.contains(w));
    if direct {
        return true;
    }
    let has_open_prefix = ["開一門", "開一堂", "開個", "排一門", "幫我開", "想開"].iter().any(|p| q.contains(p));
    let has_course_noun = q.contains('課') || q.contains("course");
    has_open_prefix && has_course_noun
}

/// Extract a clean topic name from an oral course request by stripping polite/command prefixes and trailing "課".
pub(crate) fn extract_oral_topic(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    let prefixes = [
        "請幫我", "請", "幫我", "我想", "我要", "可以幫我",
        "口述開課", "建立課程", "幫我排課", "排一門課", "排一門",
        "開一門課", "開一堂課", "開門課", "開新課", "開課",
        "開一門", "開一堂", "開個", "想學一門", "想學",
        "create a course on", "create course", "new course",
    ];
    loop {
        let trimmed = s
            .trim()
            .trim_start_matches(['：', ':', '，', ',', '、', '「', '『'])
            .trim();
        let lower = trimmed.to_lowercase();
        let next = prefixes.iter().find_map(|p| {
            lower
                .starts_with(p)
                .then(|| trimmed.chars().skip(p.chars().count()).collect::<String>())
        });
        if let Some(cut) = next {
            s = cut;
        } else {
            s = trimmed.to_string();
            break;
        }
    }
    // Strip leading connector verb like "學 " or "關於 " after "開一門課"
    for conn in ["關於", "學一下", "學習", "學"] {
        if let Some(rest) = s.strip_prefix(conn) {
            let r = rest.trim();
            if !r.is_empty() {
                s = r.to_string();
            }
        }
    }
    // Strip trailing punctuation and trailing "的課" / "課程" / "課" when topic remains non-empty
    s = s
        .trim()
        .trim_end_matches(['？', '?', '。', '！', '!', '」', '』'])
        .trim()
        .to_string();
    for suffix in ["的課程", "的課", "課程", "課"] {
        if let Some(rest) = s.strip_suffix(suffix) {
            let r = rest.trim();
            if !r.is_empty() {
                s = r.to_string();
                break;
            }
        }
    }
    s.chars().take(48).collect()
}

#[derive(Default)]
pub struct CourseHost {
    store: Option<CourseStore>,
    standings_override: Option<BTreeMap<String, Option<Standing>>>,
}

impl CourseHost {
    pub fn with_store(store: CourseStore) -> Self {
        Self { store: Some(store), standings_override: None }
    }

    #[allow(dead_code)]
    pub fn with_standings(mut self, standings: BTreeMap<String, Option<Standing>>) -> Self {
        self.standings_override = Some(standings);
        self
    }

    fn current_standings(&self) -> BTreeMap<String, Option<Standing>> {
        self.standings_override
            .clone()
            .unwrap_or_else(review::latest_standings)
    }
}

pub fn host(store: CourseStore) -> Arc<dyn Host> {
    Arc::new(CourseHost::with_store(store))
}

fn field<'a>(state: &'a Value, key: &str) -> &'a str {
    state[key].as_str().unwrap_or("").trim()
}

fn parse_scene_context(state: &Value) -> EchoSceneContext {
    let opt = |k: &str| {
        let s = field(state, k);
        (!s.is_empty()).then(|| s.to_string())
    };
    EchoSceneContext {
        scene: field(state, "scene").to_string(),
        facility: opt("facility"),
        course: opt("course"),
        lesson: opt("lesson").or_else(|| opt("section")),
        step: opt("step"),
        objective: opt("objective"),
        board: opt("board"),
        error: opt("error"),
    }
}

/// Format L-Brain familiarity standings into a compact context block for Echo.
pub(crate) fn format_standings_summary(
    standings: &BTreeMap<String, Option<Standing>>,
) -> Option<String> {
    if standings.is_empty() {
        return None;
    }
    let mut known = Vec::new();
    let mut learning = Vec::new();
    let mut fresh = Vec::new();
    for (term, st) in standings {
        match st.as_ref().and_then(|s| s.state.as_deref()) {
            Some("known") => known.push(term.as_str()),
            Some("learning") | Some("stale") => learning.push(term.as_str()),
            _ => fresh.push(term.as_str()),
        }
    }
    let mut parts = Vec::new();
    if !known.is_empty() {
        parts.push(format!("已懂：{}", known.into_iter().take(8).collect::<Vec<_>>().join("、")));
    }
    if !learning.is_empty() {
        parts.push(format!("正在學：{}", learning.into_iter().take(8).collect::<Vec<_>>().join("、")));
    }
    if !fresh.is_empty() {
        parts.push(format!("尚未建卡：{}", fresh.into_iter().take(8).collect::<Vec<_>>().join("、")));
    }
    (!parts.is_empty()).then(|| parts.join("；"))
}

fn note_point_id(course: &str, section: &str, text: &str) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    course.hash(&mut h);
    section.hash(&mut h);
    text.hash(&mut h);
    format!("echo-{:012x}", h.finish() & 0xffff_ffff_ffff)
}

/// Parse an oral-course draft answer into a structured `CourseRequest` and launch Phase 1 skeleton.
pub(crate) fn parse_oral_course_draft(draft_text: &str, fallback_question: &str) -> CourseRequest {
    let mut topic = String::new();
    let mut goal = String::new();
    let mut mode = Some(CourseMode::Spiral);

    for raw in draft_text.lines() {
        let line = raw.trim().trim_start_matches(COURSE_MARK).trim();
        if let Some(rest) = line.strip_prefix("主題：").or_else(|| line.strip_prefix("主題:")) {
            topic = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("目標：").or_else(|| line.strip_prefix("目標:")) {
            goal = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("課型：").or_else(|| line.strip_prefix("課型:")) {
            let lower = rest.trim().to_lowercase();
            mode = Some(if lower.contains("textbook") || lower.contains("教科書") {
                CourseMode::Textbook
            } else {
                CourseMode::Spiral
            });
        }
    }
    if topic.is_empty() {
        topic = extract_oral_topic(fallback_question);
    }
    if topic.is_empty() {
        topic = "自訂探索課程".into();
    }
    if goal.is_empty() {
        goal = format!("掌握 {topic} 核心概念與實戰排錯");
    }
    CourseRequest {
        topic,
        goal,
        sources: vec![CourseSourceRef {
            kind: CourseSourceKind::Speech,
            uri: None,
            title: Some("口述開課草案".into()),
            text: Some(draft_text.trim().to_string()),
            paper_sha256: None,
        }],
        preferred_mode: mode,
        target_facility_ids: None,
    }
}

/// Build and persist a Phase 1 skeleton + Phase 2 sliding window (1..=3) from an oral `CourseRequest`.
pub(crate) fn launch_skeleton_from_request(
    store: &CourseStore,
    req: &CourseRequest,
) -> Result<Program, String> {
    let facilities = default_campus_facilities();
    let lower = req.topic.to_lowercase();
    let mut prog = if lower.contains("kuberay") || lower.contains("ray") {
        build_kuberay_spiral_program(&facilities)
    } else if lower.contains("kubernetes") || lower.contains("k8s") {
        build_kubernetes_prereq_program(&facilities)
    } else if lower.contains("physical ai") || lower.contains("具身") || lower.contains("機器人") {
        build_physical_ai_program(&facilities)
    } else {
        crate::courses::build_generic_program_from_request(req, &facilities)
    };

    if let Some(pref) = req.preferred_mode {
        let mode = match pref {
            CourseMode::Spiral => CourseTrackMode::Spiral,
            CourseMode::Textbook => CourseTrackMode::Textbook,
        };
        for c in &mut prog.courses {
            c.mode = mode;
        }
    }
    if !req.goal.trim().is_empty() {
        prog.goal = req.goal.clone();
    }
    let id = prog.id.clone();
    let queue = SlidingWindowQueue::new(&prog);
    store
        .write_json(&format!("programs/{id}/request.json"), req)
        .map_err(|e| format!("口述開課請求沒有存下來：{e}"))?;
    store
        .write_json(&format!("programs/{id}/program.json"), &prog)
        .map_err(|e| format!("課程骨架沒有存下來：{e}"))?;
    store
        .write_json(&format!("programs/{id}/window.json"), &queue)
        .map_err(|e| format!("滑動視窗佇列沒有存下來：{e}"))?;
    Ok(prog)
}

impl Host for CourseHost {
    fn functions(&self, doc: &str, state: &Value) -> Vec<Function> {
        let ctx = parse_scene_context(state);
        let has_any_context = !doc.trim().is_empty()
            || !ctx.scene.is_empty()
            || ctx.facility.is_some()
            || ctx.course.is_some();
        if !has_any_context {
            return vec![];
        }
        let in_class = !doc.trim().is_empty()
            || ctx.board.is_some()
            || ctx.lesson.is_some()
            || ctx.scene == "lecture";
        let f = |id: &str, label: &str, icon: &str, typed| Function {
            id: id.into(),
            label: label.into(),
            icon: icon.into(),
            kind: Kind::Talk,
            needs: Needs::Doc,
            typed,
        };
        let mut out = vec![f("ask", "問這堂課", "chat", true)];
        if in_class {
            out.push(f("simpler", "講簡單一點", "spark", false));
            out.push(f("quiz", "考我這一段", "check", false));
            out.push(f("note", "記進筆記", "pen", false));
        }
        out.push(f("create-course", "口述開課", "book", false));
        out
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let standings = self.current_standings();
        Box::pin(async move {
            let s = &req.state;
            let ctx = parse_scene_context(s);
            let course = ctx.course.as_deref().unwrap_or("");
            let section = field(s, "section");
            let said = field(s, "said");
            let board = ctx.board.as_deref().unwrap_or("");
            let has_scene = !ctx.scene.is_empty() || ctx.facility.is_some() || !course.is_empty();

            let function = if req.function == "ask" && wants_oral_course(&req.question) {
                "create-course"
            } else if req.function == "ask" && wants_note(&req.question) {
                "note"
            } else {
                req.function.as_str()
            };

            if function != "create-course" && !has_scene {
                return Err((409, "先進入校園或教室再問 Echo".into()));
            }

            let lecturer = field(s, "lecturer");
            let lecturer = if lecturer.is_empty() { "Echo 助教" } else { lecturer };
            let message = match (req.question.trim(), function) {
                (q, _) if !q.is_empty() => q.to_string(),
                (_, "simpler") => "這一段我沒聽懂，換個更簡單的說法，舉一個生活裡的例子。".into(),
                (_, "quiz") => "針對這一段問我一題，先不要給答案。".into(),
                (_, "ask") => "我現在在這裡，這一步的重點是什麼？".into(),
                (_, "note") => "把這一段整理成精簡的課堂筆記。".into(),
                (_, "create-course") => "我想開一門新課程，請幫我整理主題、目標與課型草案。".into(),
                (_, f) => return Err((404, format!("L-Course 沒有這個功能：{f}"))),
            };
            let cut = |t: &str| t.chars().take(CUT).collect::<String>();
            let mut context = String::new();
            if !ctx.scene.is_empty() {
                context += &format!("〔場景〕{}\n", ctx.scene);
            }
            if let Some(fac) = &ctx.facility {
                context += &format!("〔所在場館〕{fac}\n");
            }
            if !course.is_empty() {
                context += &format!("〔正在上的課〕{course}\n");
            }
            if let Some(lesson) = &ctx.lesson {
                context += &format!("〔課次／段落〕{lesson}\n");
            }
            if let Some(step) = &ctx.step {
                context += &format!("〔目前步驟〕{step}\n");
            }
            if let Some(obj) = &ctx.objective {
                context += &format!("〔當前目標〕{obj}\n");
            }
            for (name, text) in [("老師剛說", said), ("黑板上", board)] {
                if !text.is_empty() {
                    context += &format!("〔{name}〕{}\n", cut(text));
                }
            }
            if let Some(err) = &ctx.error {
                context += &format!("〔目前錯誤／卡點〕{}\n", cut(err));
            }
            if let Some(fam) = format_standings_summary(&standings) {
                context += &format!("〔本課熟悉度〕{fam}\n");
            }

            let make_rec = |kind: &str| {
                json!({
                    "kind": kind,
                    "scene": ctx.scene,
                    "facility": ctx.facility,
                    "course": course,
                    "section": if section.is_empty() { ctx.lesson.as_deref().unwrap_or("") } else { section },
                    "lecturer": lecturer,
                })
            };
            if function == "create-course" {
                return Ok(Brief {
                    rules: CREATE_COURSE_RULES.into(),
                    context,
                    message,
                    persona: false,
                    draft: true,
                    record: make_rec("create-course"),
                    ..Default::default()
                });
            }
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
            let rec = &done.record;
            let kind = rec["kind"].as_str().unwrap_or(&done.function);

            // Oral course creation confirmed by learner -> trigger Phase 1 skeleton + Phase 2 queue!
            if kind == "create-course" || done.function == "create-course" {
                let req = parse_oral_course_draft(answer, &done.question);
                launch_skeleton_from_request(&store, &req).map_err(|e| (500, e))?;
                return Ok(());
            }

            let doc = done.doc.trim();
            if doc.is_empty() {
                return Ok(());
            }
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
    async fn full_scene_context_familiarity_injection_and_in_class_functions_work() {
        let mut stand = BTreeMap::new();
        stand.insert(
            "pid".into(),
            Some(Standing {
                id: "k1".into(),
                title: "PID".into(),
                aliases: vec![],
                summary: "閉迴路".into(),
                state: Some("known".into()),
                score: 90,
                due: false,
                next_check_at: None,
            }),
        );
        stand.insert(
            "mpc".into(),
            Some(Standing {
                id: "k2".into(),
                title: "MPC".into(),
                aliases: vec![],
                summary: "模型預測".into(),
                state: Some("learning".into()),
                score: 40,
                due: true,
                next_check_at: None,
            }),
        );
        let h = CourseHost::default().with_standings(stand);

        assert!(h.functions("", &Value::Null).is_empty(), "blank state stays quiet");
        // Campus street outside whiteboard still exposes Echo ask + oral course creation!
        let street_fns = h.functions("", &json!({ "scene": "street", "facility": "dept-csie" }));
        assert_eq!(
            street_fns.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["ask", "create-course"]
        );

        let fns = h.functions("lesson-1", &Value::Null);
        assert_eq!(fns.iter().filter(|f| f.typed).count(), 1);
        assert_eq!(
            fns.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["ask", "simpler", "quiz", "note", "create-course"]
        );

        let s = json!({
            "scene": "lecture",
            "facility": "digital-lecture-hall",
            "course": "機器人強化學習",
            "section": "獎勵函數",
            "objective": "理解跌倒扣分設計",
            "said": "跌倒要扣分",
            "board": "r = v - e",
            "error": "模擬機器人向前摔倒"
        });
        let b = h.brief(ask("ask", "為什麼要扣分？", s.clone())).await.unwrap();
        assert_eq!(b.message, "為什麼要扣分？");
        assert_eq!(b.draft_mark, NOTE_MARK);
        assert_eq!(b.draft_record["kind"], "note");
        for part in [
            "lecture",
            "digital-lecture-hall",
            "機器人強化學習",
            "獎勵函數",
            "跌倒要扣分",
            "r = v - e",
            "模擬機器人向前摔倒",
            "已懂：pid",
            "正在學：mpc",
        ] {
            assert!(b.context.contains(part), "missing {part} in {}", b.context);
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
    async fn oral_course_talk_draft_triggers_skeleton_and_sliding_window_on_turn_done() {
        let dir = TempDir::new().unwrap();
        let store = CourseStore::new(dir.path().to_path_buf());
        let h = CourseHost::with_store(store.clone());

        let brief = h
            .brief(ask(
                "ask",
                "幫我開一門課學 KubeRay 分散式推論",
                json!({ "scene": "street", "facility": "dept-csie" }),
            ))
            .await
            .unwrap();
        assert!(brief.draft, "oral course creation uses Talk + draft");
        assert_eq!(brief.record["kind"], "create-course");

        h.turn(TurnDone {
            function: "create-course".into(),
            doc: "campus".into(),
            record: brief.record,
            question: "幫我開一門課學 KubeRay".into(),
            answer: "主題：KubeRay 分散式算力\n目標：從零掌握 RayCluster 到 RayService 排錯\n課型：spiral".into(),
            engine: "echo".into(),
        })
        .await
        .unwrap();

        let prog: Program = store.read_json("programs/prog-kuberay/program.json").unwrap();
        assert_eq!(prog.id, "prog-kuberay");
        let win: SlidingWindowQueue = store.read_json("programs/prog-kuberay/window.json").unwrap();
        assert_eq!(win.jobs.len(), 3, "Phase 2 initial 1..=3 sliding window created on TurnDone");

        // Natural split phrasing & prefix stripping verification
        assert!(wants_oral_course("幫我開一門 KubeRay 課"));
        assert!(wants_oral_course("幫我開一門課：KubeRay"));
        assert!(wants_oral_course("開個 Rust 的課"));
        assert_eq!(extract_oral_topic("幫我開一門 KubeRay 課"), "KubeRay");
        assert_eq!(extract_oral_topic("幫我開一門課：KubeRay"), "KubeRay");
        assert_eq!(extract_oral_topic("幫我開一門課學 KubeRay 分散式推論"), "KubeRay 分散式推論");
        assert_eq!(extract_oral_topic("口述開課：Physical AI"), "Physical AI");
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
