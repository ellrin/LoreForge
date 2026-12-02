//! One round of layout generation (docs/l-chron.md §7, §8.2) as a lore-jobs job, and the job
//! object the page long-polls (`GET /api/jobs/{id}`).
//!
//! Stages: `plan` asks `ch-layout` for the new specs (each with a hero description and its
//! parts); `make` then works on every spec in parallel: hero (`Models::image`, else a sanitized
//! SVG from `ch-svg`, else none) → anchors (`ch-anchors`, pictures only) → `layout::validate` (one
//! retry of the layout call with the issues appended) → `Store::put_layout`. A spec that still
//! fails is stored with `meta.error` so the screen shows it and the other versions go on.

use crate::llm::Models;
use lore_chron::layout::{self, Ctx, RoundPlan};
use lore_chron::llm::{self, LayoutAsk, LayoutIdea, task};
use lore_chron::store::Store;
use lore_chron::types::*;
use lore_jobs::{Job, Jobs, Pipeline, StageCx, StageError, StageFuture, StageSpec};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub const PLAN: &str = "plan";
pub const MAKE: &str = "make";

const STAGES: &[StageSpec] = &[
    StageSpec { id: PLAN, label: "規劃版面", model: true, wait: false },
    StageSpec { id: MAKE, label: "做主視覺與錨點", model: true, wait: false },
];

/// Example specs sent along with the ask.
const EXAMPLES: usize = 2;
/// How long a write waits for the lock.
const LOCK_MS: u64 = crate::LOCK_WAIT_MS;

pub struct RoundPipeline {
    pub data: PathBuf,
    pub models: Arc<Models>,
    pub home: Option<lore_home::Home>,
}

fn stage_err(status: u16, m: impl Into<String>) -> StageError {
    StageError::new(status, m)
}

/// The author's style note (`private/shared/chron/style.md`, else the public default).
fn style_of(home: &Option<lore_home::Home>) -> String {
    home.as_ref().and_then(|h| h.shared_file("chron/style.md")).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

/// What `ch-layout` is told: titles and ids only, the specs kept and turned down, a few examples.
fn build_ask(p: &RoundPipeline, pid: &str, plan: &RoundPlan, prompt: &str) -> Result<(LayoutAsk, Ctx), String> {
    let store = Store::open(&p.data).map_err(|e| e.to_string())?;
    let project = store.project(pid).map_err(|e| e.to_string())?;
    let ms = store.milestones(pid).map_err(|e| e.to_string())?;
    let series = store.series_defs(pid).map_err(|e| e.to_string())?;
    let folders: Vec<String> = store.feed_folders(pid).map_err(|e| e.to_string())?.into_iter().map(|(f, _)| f).collect();
    let spec_of = |l: &Id| store.layout_spec(pid, l).ok();
    let examples = Store::starters(&crate::starters::dirs(&p.data, p.home.as_ref()))
        .unwrap_or_default()
        .iter()
        .filter_map(|s| std::fs::read_dir(s.dir.join("layouts")).ok()?.flatten().find_map(|e| serde_json::from_slice::<Spec>(&std::fs::read(e.path().join("spec.json")).ok()?).ok()))
        .take(EXAMPLES)
        .collect();
    let ctx = Ctx {
        milestones: ms.iter().map(|m| m.id.clone()).collect(),
        series: series.iter().map(|s| s.id.clone()).collect(),
        folders: folders.clone(),
        anchors: project.anchors.iter().map(|a| a.name.clone()).collect(),
        has_hero: false,
    };
    let ask = LayoutAsk {
        milestones: ms.iter().map(|m| (m.id.clone(), m.title.clone(), m.parent.clone())).collect(),
        series: series.iter().map(|s| (s.id.clone(), s.name.clone())).collect(),
        folders,
        style: style_of(&p.home),
        prompt: prompt.to_string(),
        keep: plan.keep.iter().filter_map(spec_of).collect(),
        avoid: plan.avoid.iter().filter_map(spec_of).collect(),
        examples,
        make: plan.make,
        project,
    };
    Ok((ask, ctx))
}

#[derive(Clone)]
struct MakeEnv {
    data: PathBuf,
    models: Arc<Models>,
    pid: String,
    plan: RoundPlan,
    prompt: String,
    ask: LayoutAsk,
    ctx: Ctx,
    work: PathBuf,
}

fn issues_text(issues: &[layout::Issue]) -> Vec<String> {
    issues.iter().map(|i| match i.block {
        Some(b) => format!("第 {} 個積木：{}", b + 1, i.message),
        None => i.message.clone(),
    }).collect()
}

/// The file extension of a generated picture's media type (`None` = not a picture we keep).
pub fn hero_ext(mime: &str) -> Option<&'static str> {
    match mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

/// A hero picture: the generated one (saved with the extension of its media type), else a
/// sanitized SVG, else nothing.
async fn make_hero(env: &MakeEnv, hero: &HeroMeta) -> Option<(&'static str, Vec<u8>)> {
    let style = &env.ask.style;
    match env.models.image(&llm::image_prompt(hero, style)).await {
        Ok(img) if !img.bytes.is_empty() => match hero_ext(&img.mime) {
            Some(ext) => return Some((ext, img.bytes)),
            None => eprintln!("ch-server: hero image: unknown type {}", img.mime),
        },
        Ok(_) => {}
        Err(e) => eprintln!("ch-server: hero image: {e}"),
    }
    let answer = env.models.complete(task::SVG, &llm::svg_prompt(hero, style)).await.ok()?;
    let svg = llm::svg_parse(&answer).ok()?;
    let clean = layout::sanitize_svg(&svg).ok()?;
    Some(("svg", clean.into_bytes()))
}

/// Anchors of the parts on a picture hero (`ext`: png, jpg or webp); empty when the vision model cannot say.
async fn make_anchors(env: &MakeEnv, i: usize, ext: &str, png: &[u8], idea: &LayoutIdea, parts: &[String]) -> Vec<HeroAnchor> {
    if parts.is_empty() {
        return vec![];
    }
    let path = env.work.join(format!("hero-{i}.{ext}"));
    if std::fs::create_dir_all(&env.work).and_then(|_| std::fs::write(&path, png)).is_err() {
        return vec![];
    }
    let found = async {
        let answer = env.models.complete_with_images(task::ANCHORS, &llm::anchors_prompt(parts), &[path.as_path()]).await?;
        llm::anchors_parse(&answer, parts).map_err(|e| e.to_string())
    }
    .await;
    let _ = std::fs::remove_file(&path);
    match found {
        Ok(mut a) => {
            for x in &mut a {
                x.milestone = idea.parts.iter().find(|(p, _)| *p == x.part).and_then(|(_, m)| m.clone()).filter(|m| env.ctx.milestones.contains(m));
            }
            a
        }
        Err(e) => {
            eprintln!("ch-server: anchors: {e}");
            vec![]
        }
    }
}

/// One idea → one stored layout. Returns its id.
async fn make_one(env: Arc<MakeEnv>, i: usize, mut idea: LayoutIdea) -> Result<Id, String> {
    // hero and anchors first: the spec is checked against what exists
    let mut hero_file: Option<(&'static str, Vec<u8>)> = None;
    let mut anchors = vec![];
    if let Some(h) = idea.hero.clone() {
        hero_file = make_hero(&env, &h).await;
        match hero_file.as_ref().map(|(f, b)| (*f, b)) {
            // An SVG names its parts itself (`<g id="part-<name>">`): keep the part → milestone
            // links with x = y = 0, and the page places them from the drawing's own boxes.
            Some(("svg", _)) => {
                anchors = idea
                    .parts
                    .iter()
                    .filter(|(_, m)| m.as_ref().is_some_and(|m| env.ctx.milestones.contains(m)))
                    .map(|(part, m)| HeroAnchor { part: part.clone(), milestone: m.clone(), x: 0, y: 0, bbox: None, side: LabelSide::Auto, manual: false })
                    .collect()
            }
            Some((ext, img)) => anchors = make_anchors(&env, i, ext, img, &idea, &h.parts).await,
            None => {}
        }
    }
    let ctx = Ctx { has_hero: hero_file.is_some(), ..env.ctx.clone() };
    let mut issues = issues_text(&layout::validate(&idea.spec, &ctx));
    if !issues.is_empty() {
        // one more try with the problems named
        let mut ask = env.ask.clone();
        ask.make = 1;
        ask.prompt = format!("{}\n\n上一版的版面有這些問題，請改正：\n- {}", ask.prompt, issues.join("\n- "));
        let again = async {
            let answer = env.models.complete(task::LAYOUT, &llm::layout_prompt(&ask)).await?;
            llm::layout_parse(&answer, 1).map_err(|e| e.to_string())
        }
        .await;
        if let Ok(mut v) = again {
            if let Some(n) = v.pop() {
                idea.spec = n.spec;
                issues = issues_text(&layout::validate(&idea.spec, &ctx));
            }
        }
    }
    let lid = lore_chron::ids::new(lore_chron::ids::LAYOUT);
    let hero_meta = idea.hero.as_ref().zip(hero_file.as_ref()).map(|(h, (fmt, _))| HeroMeta { description: h.description.clone(), parts: h.parts.clone(), format: fmt.to_string() });
    let meta = LayoutMeta {
        id: lid.clone(),
        round: env.plan.round,
        prompt: env.prompt.clone(),
        kept: env.plan.keep.clone(),
        rejected: env.plan.avoid.clone(),
        created: chrono::Local::now().to_rfc3339(),
        hero: hero_meta,
        error: (!issues.is_empty()).then(|| issues.join("；")),
    };
    let (data, pid) = (env.data.clone(), env.pid.clone());
    let meta2 = meta.clone();
    tokio::task::spawn_blocking(move || -> lore_chron::Result<()> {
        let store = Store::open(&data)?;
        let _lock = store.lock(LOCK_MS)?;
        let hero = hero_file.as_ref().map(|(f, b)| (*f, b.as_slice()));
        store.put_layout(&pid, &meta2, &idea.spec, &anchors, hero)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(lid)
}

impl Pipeline for RoundPipeline {
    fn stages(&self) -> &'static [StageSpec] {
        STAGES
    }

    fn run<'a>(&'a self, cx: &'a StageCx, stage: &'static str) -> StageFuture<'a> {
        Box::pin(async move {
            let params = cx.params();
            let pid = params["pid"].as_str().unwrap_or_default().to_string();
            let prompt = params["prompt"].as_str().unwrap_or_default().to_string();
            let plan: RoundPlan = serde_json::from_value(params["plan"].clone()).map_err(|e| stage_err(500, format!("工作內容不對：{e}")))?;
            let (ask, ctx) = build_ask(self, &pid, &plan, &prompt).map_err(|m| stage_err(500, m))?;
            match stage {
                PLAN => {
                    let answer = self.models.complete(task::LAYOUT, &llm::layout_prompt(&ask)).await.map_err(|m| stage_err(503, m))?;
                    let ideas = llm::layout_parse(&answer, plan.make).map_err(|e| stage_err(422, format!("模型的版面不能用：{e}")))?;
                    cx.counts(json!({ "ideas": ideas.len() }));
                    Ok(json!({ "ideas": ideas }))
                }
                MAKE => {
                    let ideas: Vec<LayoutIdea> = serde_json::from_value(cx.output(PLAN)?["ideas"].clone()).map_err(|e| stage_err(500, e.to_string()))?;
                    let total = ideas.len();
                    cx.counts(json!({ "total": total, "done": 0 }));
                    let env = Arc::new(MakeEnv { data: self.data.clone(), models: self.models.clone(), pid, plan, prompt, ask, ctx, work: cx.dir().to_path_buf() });
                    let mut set = tokio::task::JoinSet::new();
                    for (i, idea) in ideas.into_iter().enumerate() {
                        set.spawn(make_one(env.clone(), i, idea));
                    }
                    let (mut made, mut errors) = (vec![], vec![]);
                    while let Some(r) = set.join_next().await {
                        match r {
                            Ok(Ok(lid)) => made.push(lid),
                            Ok(Err(e)) => errors.push(e),
                            Err(e) => errors.push(e.to_string()),
                        }
                        cx.counts(json!({ "total": total, "done": made.len() + errors.len() }));
                    }
                    if made.is_empty() {
                        return Err(stage_err(500, format!("一個版面都沒做成：{}", errors.join("；"))));
                    }
                    Ok(json!({ "layouts": made, "errors": errors }))
                }
                other => Err(stage_err(500, format!("沒有這個階段：{other}"))),
            }
        })
    }
}

// ── the job object ────────────────────────────────────────────────────────────

fn is_settled(state: &str) -> bool {
    !matches!(state, lore_jobs::status::RUNNING | lore_jobs::status::REVIEW)
}

/// `{state: running|done|failed, message, seq, result?}` of a job. A stopped or interrupted job
/// is `failed` (the page offers a new round).
pub fn job_json(jobs: &Jobs, job: &Job) -> Value {
    let view = jobs.view(job);
    let raw = view["state"].as_str().unwrap_or("running");
    let state = match raw {
        lore_jobs::status::DONE => "done",
        lore_jobs::status::RUNNING | lore_jobs::status::REVIEW => "running",
        _ => "failed",
    };
    let message = match (state, raw) {
        ("failed", lore_jobs::status::STOPPED) => "已停止".to_string(),
        ("failed", lore_jobs::status::INTERRUPTED) => "上次沒有做完（程式中途關閉）".to_string(),
        ("failed", _) => view["error"].as_str().unwrap_or("失敗").to_string(),
        ("done", _) => "完成".to_string(),
        _ => String::new(),
    };
    let mut out = json!({ "state": state, "message": message, "seq": view["seq"] });
    if state == "done" {
        if let Some(r) = jobs.specs().last().and_then(|sp| job.output(sp.id)) {
            out["result"] = r;
        }
    }
    out
}

/// The long poll: returns when the job changed after `after` (default: its state when the
/// request came), when it is settled, or after `wait`. `None` for an unknown job.
pub async fn poll(jobs: &Arc<Jobs>, id: &str, wait: Duration, after: Option<u64>) -> Option<Value> {
    if !lore_jobs::valid_id(id) {
        return None;
    }
    let job = jobs.get(id)?;
    let seq = after.unwrap_or_else(|| job.seq());
    if !is_settled(&job.status()) {
        job.changed_after(seq, wait).await;
    }
    Some(job_json(jobs, &job))
}

/// Is a round of this project already running?
pub fn running_for(jobs: &Jobs, pid: &str) -> bool {
    jobs.list().iter().any(|j| j.is_running() && j.meta().params["pid"] == pid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    const DUMMY: &[StageSpec] = &[StageSpec { id: "a", label: "甲", model: false, wait: false }, StageSpec { id: "b", label: "乙", model: true, wait: false }];

    struct Dummy {
        gate: tokio::sync::Notify,
        open: AtomicBool,
    }

    impl Pipeline for Dummy {
        fn stages(&self) -> &'static [StageSpec] {
            DUMMY
        }
        fn run<'a>(&'a self, cx: &'a StageCx, stage: &'static str) -> StageFuture<'a> {
            Box::pin(async move {
                if stage == "b" {
                    cx.counts(json!({ "total": 2, "done": 1 }));
                    while !self.open.load(Ordering::SeqCst) {
                        self.gate.notified().await;
                    }
                    return Ok(json!({ "layouts": ["l_x"], "errors": [] }));
                }
                Ok(json!({}))
            })
        }
    }

    #[test]
    fn hero_extension_from_mime() {
        assert_eq!(hero_ext("image/png"), Some("png"));
        assert_eq!(hero_ext("image/jpeg"), Some("jpg"));
        assert_eq!(hero_ext("image/webp"), Some("webp"));
        assert_eq!(hero_ext("IMAGE/PNG; charset=binary"), Some("png"));
        assert_eq!(hero_ext("image/gif"), None);
        assert_eq!(hero_ext("text/html"), None);
        // and the route serves each extension back as its own type
        for ext in ["png", "jpg", "webp", "svg"] {
            let mime = crate::routes::layouts::hero_mime(ext);
            assert_eq!(hero_ext(mime).unwrap_or("svg"), ext, "{mime}");
        }
    }

    #[tokio::test]
    async fn jobs_long_poll_returns_on_change() {
        let dir = tempfile::tempdir().unwrap();
        let p = Arc::new(Dummy { gate: tokio::sync::Notify::new(), open: AtomicBool::new(false) });
        let jobs = Jobs::open(dir.path().to_path_buf(), p.clone());
        let job = jobs.create(json!({ "pid": "p_1" }), true, "t").unwrap();
        // stage a finishes, b is blocked: the first change comes quickly
        let first = poll(&jobs, &job.id, Duration::from_secs(5), Some(0)).await.unwrap();
        assert_eq!(first["state"], "running");
        assert!(running_for(&jobs, "p_1") && !running_for(&jobs, "p_2"));
        assert_eq!(first["message"], "");
        // a poll started now returns as soon as the job changes, not after the full wait
        let (jobs2, id) = (jobs.clone(), job.id.clone());
        let waiter = tokio::spawn(async move {
            let t = std::time::Instant::now();
            let v = poll(&jobs2, &id, Duration::from_secs(20), None).await.unwrap();
            (t.elapsed(), v)
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        p.open.store(true, Ordering::SeqCst);
        p.gate.notify_waiters();
        let (took, v) = waiter.await.unwrap();
        assert!(took < Duration::from_secs(10), "{took:?}");
        job.settled().await;
        let done = job_json(&jobs, &job);
        assert_eq!(done["state"], "done");
        assert_eq!(done["result"]["layouts"][0], "l_x");
        assert!(v["seq"].as_u64().unwrap() > 0);
        // a settled job answers at once; an unknown one is None
        let t = std::time::Instant::now();
        assert!(poll(&jobs, &job.id, Duration::from_secs(20), None).await.is_some());
        assert!(t.elapsed() < Duration::from_secs(2));
        assert!(poll(&jobs, "jnope", Duration::from_millis(10), None).await.is_none());
        assert!(!running_for(&jobs, "p_1"));
    }
}
