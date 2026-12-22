//! 骨架 routes: `/api/papers/{name}/draft/skeleton...` (contract: `docs/skeleton-api.md`).
//!
//! Every write goes through [`with_sk`]: the lock, a fresh load, a change by id, `rev` up when
//! anything changed, save. Background tasks (plan, fill, write, repair) never hold a session
//! across a model call: they read what they need, call the model, then patch the fresh session
//! by id (a paragraph moved meanwhile is found where it is now; one removed drops the result).
//! What runs is kept in [`LIVE`]: a `busy` paragraph or a `job` saved by a task that is not
//! running any more (the app quit) is settled when the skeleton is read.

use super::*;
use pc_core::draft::skeleton::{self as sk, inventory, plan as skp, Skeleton};
use std::collections::BTreeSet;

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/papers/{name}/draft/skeleton", get(get_view))
        .route("/api/papers/{name}/draft/skeleton/inventory", post(post_inventory))
        .route("/api/papers/{name}/draft/skeleton/plan", post(post_plan))
        .route("/api/papers/{name}/draft/skeleton/ops", post(post_ops))
        .route("/api/papers/{name}/draft/skeleton/save", post(post_save))
        .route("/api/papers/{name}/draft/skeleton/change", post(post_change))
        .route("/api/papers/{name}/draft/skeleton/convert", post(post_convert))
        .route("/api/papers/{name}/draft/skeleton/answer", post(post_answer))
        .route("/api/papers/{name}/draft/skeleton/note", post(post_note))
        .route("/api/papers/{name}/draft/skeleton/verify", post(post_verify))
        .route("/api/papers/{name}/draft/skeleton/write", post(post_write))
        .route("/api/papers/{name}/draft/skeleton/pregen", post(post_pregen))
        .route("/api/papers/{name}/draft/skeleton/cancel", post(super::cancel_draft))
        .route("/api/papers/{name}/draft/skeleton/rewrite-stale", post(post_rewrite_stale))
        .route("/api/papers/{name}/draft/skeleton/refine", post(post_refine))
        .route("/api/papers/{name}/draft/skeleton/style", get(get_style))
        .route("/api/papers/{name}/draft/skeleton/place", post(post_place))
}

// ── what runs ────────────────────────────────────────────

/// `<paper dir>#<what>` for every background task of this process (`job`, `para:p9`, `fill:q2`).
static LIVE: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());

fn live_key(dir: &Path, what: &str) -> String {
    format!("{}#{what}", dir.display())
}

fn is_live(dir: &Path, what: &str) -> bool {
    LIVE.lock().is_ok_and(|v| v.contains(&live_key(dir, what)))
}

/// Held while a task runs; dropped (also on a panic) it is not live any more.
pub(crate) struct Held(String);

impl Drop for Held {
    fn drop(&mut self) {
        if let Ok(mut v) = LIVE.lock() {
            v.remove(&self.0);
        }
    }
}

/// Mark `what` as running; None when it already runs.
pub(crate) fn hold(dir: &Path, what: &str) -> Option<Held> {
    let k = live_key(dir, what);
    let mut v = LIVE.lock().ok()?;
    if !v.insert(k.clone()) {
        return None;
    }
    Some(Held(k))
}

/// A task saved as running that this process does not run: cut short. Returns the answered
/// threads whose fill-in has to run again.
fn settle(dir: &Path, k: &mut Skeleton) -> Vec<String> {
    if let Some(j) = k.job.as_mut().filter(|j| j.error.is_empty()) {
        if !is_live(dir, "job") {
            j.error = "上次沒有做完（App 關掉了）".into();
        }
    }
    for p in k.paras_mut() {
        if p.busy.is_some() && !is_live(dir, &format!("para:{}", p.id)) {
            p.busy = None;
        }
    }
    k.threads
        .iter()
        .filter(|t| t.status == "answered" && t.kind != "verify" && !is_live(dir, &format!("fill:{}", t.id)))
        .map(|t| t.id.clone())
        .collect()
}

// ── load, change, save ───────────────────────────────────

/// Lock, load, change the session (its skeleton is made when missing), and when the skeleton
/// changed: `rev` up, save. The closure's error leaves the file as it was.
pub(crate) async fn with_sk<T>(dir: &Path, f: impl FnOnce(&mut Session) -> Result<T, String>) -> Result<(Session, T), Resp> {
    let _g = LOCK.lock().await;
    let mut sess = load(dir)?;
    let before = sess.skeleton.clone();
    let out = f(&mut sess).map_err(|e| bad(&e))?;
    if sess.skeleton != before {
        let old_rev = before.as_ref().map(|k| k.rev).unwrap_or(0);
        if let Some(k) = sess.skeleton.as_mut() {
            if k.rev <= old_rev {
                k.rev = old_rev + 1;
            }
        }
        save(dir, &sess)?;
    }
    Ok((sess, out))
}

/// Start a background selective rewrite of ONLY `ids` using an already-acquired `"job"` hold.
/// Called directly from `result_intake::post_apply` so switching papers in the UI can never
/// trigger rewrites on another paper!
pub(crate) async fn start_selective_write(
    s: &Shared,
    name: &str,
    ids: Vec<String>,
    model: Option<String>,
    held: Held,
) -> Result<usize, String> {
    if ids.is_empty() {
        return Ok(0);
    }
    let mref = super::model_ref(model.as_deref()).map_err(|_| "無效的模型參數".to_string())?;
    let c = ctx_scoped(s, name, None)
        .await
        .map_err(|_| "找不到論文目錄".to_string())?;
    if !has_writing_engine_for(s, None, mref.as_deref()).await {
        return Err("沒有可用的寫作引擎".into());
    }
    if s.loaded.read().await.profile.is_none() {
        return Err("尚未載入寫作風格檔".into());
    }
    let (sess, valid_ids) = with_sk(&c.draft_dir, |sess| {
        let k = sess.skeleton.as_mut().filter(|k| k.exists()).ok_or("還沒有骨架")?;
        clear_failed(k);
        let mut seen = BTreeSet::new();
        let mut picked = Vec::new();
        for pid in &ids {
            if k.para(pid).is_some() && seen.insert(pid.clone()) {
                picked.push(pid.clone());
            }
        }
        if picked.is_empty() {
            return Ok(picked);
        }
        for p in k.paras_mut().filter(|p| picked.contains(&p.id)) {
            p.busy = Some("write".into());
        }
        k.job = Some(job("write", "更新受影響段落", picked.len()));
        Ok(picked)
    })
    .await
    .map_err(|_| "準備更新受影響段落失敗".to_string())?;
    if valid_ids.is_empty() {
        return Ok(0);
    }
    let holds: Vec<Held> = valid_ids
        .iter()
        .filter_map(|p| hold(&c.draft_dir, &format!("para:{p}")))
        .collect();
    let k0 = sess.skeleton.clone().unwrap_or_default();
    let by_section = group_by_section(&k0, &valid_ids);
    let n = valid_ids.len();
    spawn_write_sections(s, &c, held, holds, by_section, true, mref, 6);
    Ok(n)
}

/// The registry's numbered equations (label, what it is) for the inventory.
fn equations(c: &Ctx) -> Vec<(String, String)> {
    crate::notation::load(&c.ws, &c.dir)
        .entries
        .into_iter()
        .filter(|e| e.kind == Some(lore_notation::Kind::Equation))
        .filter_map(|e| {
            let label = e.label.clone().filter(|l| !l.trim().is_empty())?;
            let what = [e.meaning.clone(), e.caption.clone(), e.meaning_en.clone()].into_iter().flatten().find(|x| !x.trim().is_empty()).unwrap_or_default();
            Some((label, what))
        })
        .collect()
}

/// The page's view: the stored skeleton, or (none yet) the inventory the session gives now.
fn view_of(c: &Ctx, sess: &Session) -> sk::View {
    let targets = topaper::venue_of(c).profile.as_ref().map(inventory::targets);
    let can_convert = sk::convert::can_convert(sess);
    match &sess.skeleton {
        Some(k) => k.view(can_convert, targets),
        None => {
            let mut k = Skeleton::default();
            inventory::merge(&mut k, inventory::fresh(sess, &equations(c)));
            k.unused_results = inventory::unused_tables(sess);
            k.view(can_convert, targets)
        }
    }
}

fn reply(c: &Ctx, sess: &Session) -> Resp {
    Json(view_of(c, sess)).into_response()
}

/// Read: a stored skeleton gets the record's new inventory items and is settled (both only
/// written when something changed, so two reads with nothing in between give the same `rev`).
async fn read(s: &Shared, c: &Ctx) -> Result<Session, Resp> {
    let has = load(&c.draft_dir)?.skeleton.is_some();
    if !has {
        return load(&c.draft_dir);
    }
    let eqs = equations(c);
    let draft_dir = c.draft_dir.clone();
    let (sess, refill) = with_sk(&c.draft_dir, |sess| {
        let fresh = inventory::fresh(sess, &eqs);
        let unused = inventory::unused_tables(sess);
        let k = sess.skeleton.get_or_insert_with(Default::default);
        inventory::merge(k, fresh);
        k.unused_results = unused;
        k.ensure_point_ids();
        Ok(settle(&draft_dir, k))
    })
    .await?;
    for t in refill {
        spawn_fill(s, c, t);
    }
    Ok(sess)
}

async fn get_view(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let sess = tri!(read(&s, &c).await);
    reply(&c, &sess)
}

// ── 素材清單 ─────────────────────────────────────────────

#[derive(Deserialize)]
struct InventoryBody {
    #[serde(default)]
    keep: Vec<String>,
    #[serde(default)]
    add: Vec<inventory::Added>,
}

async fn post_inventory(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<InventoryBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let eqs = equations(&c);
    let (sess, _) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let fresh = inventory::fresh(sess, &eqs);
            let unused = inventory::unused_tables(sess);
            let k = sess.skeleton.get_or_insert_with(Default::default);
            inventory::merge(k, fresh);
            k.unused_results = unused;
            k.job = k.job.take().filter(|j| j.error.is_empty());
            inventory::choose(k, &b.keep, b.add)
        })
        .await
    );
    reply(&c, &sess)
}


// ── jobs ─────────────────────────────────────────────────

fn conflict(msg: &str) -> Resp {
    (StatusCode::CONFLICT, msg.to_string()).into_response()
}

fn job(kind: &str, label: &str, total: usize) -> sk::Job {
    sk::Job { kind: kind.into(), label: label.into(), done: 0, total, error: String::new() }
}

/// The job ends: gone when it worked, its error kept (shown until the next action) when not.
async fn end_job(dir: &Path, r: Result<(), String>) {
    let _ = with_sk(dir, |sess| {
        if let Some(k) = sess.skeleton.as_mut() {
            k.job = match r {
                Ok(()) => None,
                Err(e) => k.job.take().map(|j| sk::Job { error: if e.is_empty() { "沒有完成".into() } else { e }, ..j }),
            };
        }
        Ok(())
    })
    .await;
}

/// A finished job's error is cleared by the next action.
fn clear_failed(k: &mut Skeleton) {
    k.job = k.job.take().filter(|j| j.error.is_empty());
}

// ── 排骨架 ───────────────────────────────────────────────

/// The planner's prompt and what its reply is checked against, from the session as it is now.
/// `answers` = the interview so far (converting a session that has no outline yet).
fn plan_input(c: &Ctx, sess: &Session, answers: bool) -> (Prompt, skp::Known) {
    let (mat, mtext) = material_of(c);
    let k = sess.skeleton.clone().unwrap_or_default();
    let mut context = dp::context(&c.key_value, sess, &mtext);
    let raw_record = ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX);
    if !raw_record.trim().is_empty() {
        context += &dp::record_facts(&Session::default(), &raw_record, 64_000);
    }
    let turns = ds::read_turns_in(&c.draft_dir);
    let answers_text = if answers { sk::convert::answers_block(sess, &turns) } else { String::new() };
    let style = style_text(&c.ws);
    let venue = topaper::venue_of(c).outline();
    let inv = inventory::block(&k);
    let profile = doc_profile(c);
    let mut prompt = skp::prompt(&skp::Input { context: &context, inventory: &inv, style: &style, venue: &venue, answers: &answers_text, profile: Some(&profile) });
    if crate::kb::rag_enabled(&c.ws) {
        let extra_q = match &profile {
            skp::DocProfile::BookChapter { book_title, chapter_title, chapter_goal, .. } => format!("{book_title} {chapter_title} {chapter_goal}"),
            skp::DocProfile::ResearchPaper => String::new(),
        };
        let kb_query = format!("{} {} {} {} {}", c.key_value, extra_q, sess.hook.reader_accepts, sess.hook.twist, sess.record_summary);
        let kb_cards = crate::kb::relevant_cards_for(&kb_query, 8);
        prompt = crate::kb::add_context(prompt, &kb_cards);
    }
    let known = skp::Known {
        labels: k.kept_labels().into_iter().collect(),
        cites: ref_keys(&mat).into_iter().collect(),
        sources: ca::known_ids(sess),
        pending: sess.pending.iter().map(|p| p.id.clone()).collect(),
        groups: if answers { sk::convert::group_threads(sess, &turns).into_iter().map(|(g, _)| g).collect() } else { Default::default() },
    };
    (prompt, known)
}

// Optional local planning instructions are only read for an explicitly
// selected local model, never an automatic route with a cloud fallback.
fn local_research_plan(model: Option<&str>, convert: bool, profile: &skp::DocProfile) -> bool {
    !convert && matches!(profile, skp::DocProfile::ResearchPaper)
        && model.is_some_and(|id| id.strip_prefix("local:").is_some_and(|name| !name.trim().is_empty()))
}

fn check_material(sections: &[sk::Section], inventory: &[sk::Inv]) -> Result<(), String> {
    let missing: Vec<_> = inventory.iter()
        .filter(|i| i.keep && !i.label.is_empty() && matches!(i.kind.as_str(), "flow" | "table" | "figure"))
        .filter(|i| {
            !sections.iter().flat_map(|s| &s.blocks).flat_map(|b| &b.paras).any(|p| {
                p.floats.contains(&i.label) || p.points.iter().any(|pt| pt.floats.contains(&i.label))
            })
        })
        .map(|i| i.label.as_str()).collect();
    let absent: Vec<_> = ["methods", "results"].into_iter()
        .filter(|role| !sections.iter().any(|s| s.role == *role)).collect();
    if !missing.is_empty() || !absent.is_empty() {
        return Err(format!("研究骨架缺少章節角色 [{}] 或未分配所選圖表 [{}]", absent.join(", "), missing.join(", ")));
    }
    Ok(())
}

/// Plan (or, `convert`, plan with the interview's answers and hang them on the paragraphs) on a
/// task of its own. The job is marked and held by the caller.
fn spawn_plan(s: &Shared, c: &Ctx, held: Held, convert: bool, model: Option<String>) {
    let (s2, c2) = (s.clone(), own(c));
    let mut cancel = super::cancel_rx(s, &c.draft_dir);
    tokio::spawn(async move {
        let _held = held;
        let r = async {
            let sess = load(&c2.draft_dir).map_err(|_| "讀不到 session".to_string())?;
            let (mut prompt, known) = plan_input(&c2, &sess, convert);
            let guide = local_research_plan(model.as_deref(), convert, &doc_profile(&c2))
                .then(|| std::fs::read_to_string(c2.ws.join("prompts/local/research-plan.md")).ok())
                .flatten().filter(|s| !s.trim().is_empty() && s.len() <= 8192);
            let schema = if let Some(text) = &guide {
                prompt.user.push_str("\n\n");
                prompt.user.push_str(text);
                skp::research_schema(&known)
            } else { skp::schema() };
            let base = sess.skeleton.clone().unwrap_or_default();
            // checked on a copy (a reply that does not pass is asked again); applied below on the fresh one
            let eng = engines(&s2);
            let reply_res = tokio::select! {
                _ = super::wait_cancel(&mut cancel) => {
                    let _ = with_sk(&c2.draft_dir, |sess| {
                        if let Some(k) = sess.skeleton.as_mut()
                            && k.job.as_ref().is_some_and(|j| j.error.is_empty())
                        {
                            k.job = None;
                        }
                        Ok(())
                    })
                    .await;
                    return Ok::<(), String>(());
                }
                res = engine::structured(&eng, skp::TASK, &prompt, schema, model.as_deref(), |x| {
                    let mut k = base.clone();
                    let plan = skp::parse(x, &known, &mut k)?;
                    if guide.is_some() {
                        // Include the existing evidence-based placement step.
                        // Run it on the trial copy, never on the live session.
                        skp::install(&mut k, plan);
                        check_material(&k.sections, &k.inventory)?;
                    }
                    Ok(x.to_string())
                }) => res,
            };
            let (reply, _used) = reply_res?;
            let turns = ds::read_turns_in(&c2.draft_dir);
            with_sk(&c2.draft_dir, |sess| {
                let snapshot = sess.clone();
                let k = sess.skeleton.get_or_insert_with(Default::default);
                let planned = skp::parse(&reply, &known, k)?;
                let uses = planned.uses.clone();
                skp::install(k, planned);
                if convert {
                    sk::convert::attach_answers(k, &snapshot, &turns, &uses);
                }
                Ok(())
            })
            .await
            .map_err(|_| "存不進骨架".to_string())?;
            Ok::<(), String>(())
        }
        .await;
        if let Err(e) = &r {
            eprintln!("排骨架: {e}");
        }
        end_job(&c2.draft_dir, r).await;
    });
}

#[derive(Deserialize, Default)]
struct PlanBody {
    #[serde(default)]
    redo: bool,
    #[serde(default)]
    model: Option<String>,
}

async fn post_plan(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<PlanBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(super::model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let Some(held) = hold(&c.draft_dir, "job") else { return conflict("還有工作在進行") };
    let exists = tri!(load(&c.draft_dir)).skeleton.as_ref().is_some_and(|k| k.exists());
    if exists && !b.redo {
        return bad("已經有骨架了");
    }
    if exists {
        // 重排: the skeleton as it was goes to draft/archive/ first
        tri!(ds::snapshot_in(&c.draft_dir).map_err(|e| bad(&e)));
    }
    let eqs = equations(&c);
    let (sess, _) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let fresh = inventory::fresh(sess, &eqs);
            let unused = inventory::unused_tables(sess);
            let k = sess.skeleton.get_or_insert_with(Default::default);
            inventory::merge(k, fresh);
            k.unused_results = unused;
            k.job = Some(job("plan", "排骨架", 1));
            Ok(())
        })
        .await
    );
    spawn_plan(&s, &c, held, false, mref);
    reply(&c, &sess)
}

/// 改用骨架: an old session → a skeleton (a copy archived first). With an outline: at once; in
/// the middle of the interview: planned afresh with the answers, then the answers hang on it.
async fn post_convert(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let Some(held) = hold(&c.draft_dir, "job") else { return conflict("還有工作在進行") };
    let sess = tri!(load(&c.draft_dir));
    if !sk::convert::can_convert(&sess) {
        return bad("沒有可以轉換的內容");
    }
    tri!(ds::snapshot_in(&c.draft_dir).map_err(|e| bad(&e)));
    let turns = ds::read_turns_in(&c.draft_dir);
    let eqs = equations(&c);
    let (sess, later) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let fresh = inventory::fresh(sess, &eqs);
            let unused = inventory::unused_tables(sess);
            let converted = sk::convert::from_session(sess, &turns);
            let k = sess.skeleton.get_or_insert_with(Default::default);
            inventory::merge(k, fresh);
            k.unused_results = unused;
            match converted {
                Some(new) => {
                    k.sections = new.sections;
                    k.threads = new.threads;
                    k.undo.clear();
                    k.edits = 0;
                    k.sync_counters();
                    for (p, n) in &new.counters {
                        let c = k.counters.entry(p.clone()).or_insert(0);
                        *c = (*c).max(*n);
                    }
                    Ok(false)
                }
                None => {
                    k.job = Some(job("convert", "改用骨架", 1));
                    Ok(true)
                }
            }
        })
        .await
    );
    if later {
        spawn_plan(&s, &c, held, true, None);
    }
    reply(&c, &sess)
}

// ── edits ────────────────────────────────────────────────

#[derive(Deserialize)]
struct OpsBody {
    ops: Vec<sk::Op>,
}

/// The page's edits, in order, all or none; never a model call.
async fn post_ops(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<OpsBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let (sess, _) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().filter(|k| k.exists()).ok_or("還沒有骨架")?;
            clear_failed(k);
            k.apply_all(b.ops)
        })
        .await
    );
    reply(&c, &sess)
}

#[derive(Deserialize)]
struct ChangeBody {
    thread: String,
    change: String,
    accept: bool,
}

async fn post_change(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<ChangeBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let (sess, _) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().ok_or("還沒有骨架")?;
            clear_failed(k);
            k.decide(&b.thread, &b.change, b.accept)
        })
        .await
    );
    reply(&c, &sess)
}

/// 暫存: the touched paragraphs and their neighbours repaired in the background.
async fn post_save(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let Some(held) = hold(&c.draft_dir, "job") else { return conflict("還有工作在進行") };
    let (sess, scope) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().filter(|k| k.exists()).ok_or("還沒有骨架")?;
            clear_failed(k);
            let (paras, blocks) = k.repair_scope();
            if paras.is_empty() && blocks.is_empty() {
                k.clear_marks();
                return Ok(None);
            }
            for p in k.paras_mut().filter(|p| paras.contains(&p.id)) {
                p.busy = Some("repair".into());
            }
            k.job = Some(job("save", "暫存", 1));
            Ok(Some((paras, blocks)))
        })
        .await
    );
    let Some((paras, blocks)) = scope else { return reply(&c, &sess) };
    let holds: Vec<Held> = paras.iter().filter_map(|p| hold(&c.draft_dir, &format!("para:{p}"))).collect();
    let (s2, c2) = (s.clone(), own(&c));
    let k0 = sess.skeleton.clone().unwrap_or_default();
    let mut cancel = super::cancel_rx(&s, &c.draft_dir);
    tokio::spawn(async move {
        let _held = (held, holds);
        let prompt = skp::repair_prompt(&c2.key_value, &k0, &paras, &blocks);
        let eng = engines(&s2);
        let r = tokio::select! {
            _ = super::wait_cancel(&mut cancel) => {
                let _ = with_sk(&c2.draft_dir, |sess| {
                    if let Some(k) = sess.skeleton.as_mut() {
                        for p in k.paras_mut().filter(|p| p.busy.as_deref() == Some("repair")) {
                            p.busy = None;
                        }
                        if k.job.as_ref().is_some_and(|j| j.error.is_empty()) {
                            k.job = None;
                        }
                    }
                    Ok(())
                })
                .await;
                return;
            }
            res = engine::structured(&eng, skp::REPAIR_TASK, &prompt, skp::repair_schema(), None, skp::parse_repair) => res,
        };
        let failed = r.as_ref().err().cloned();
        let saved = with_sk(&c2.draft_dir, |sess| {
            let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
            for p in k.paras_mut().filter(|p| p.busy.as_deref() == Some("repair")) {
                p.busy = None;
            }
            if let Ok((reply, _)) = r {
                // paragraphs removed meanwhile are out of the scope
                let paras: Vec<String> = paras.iter().filter(|p| k.para(p).is_some()).cloned().collect();
                let blocks: Vec<String> = blocks.iter().filter(|b| k.block(b).is_some()).cloned().collect();
                skp::apply_repair(k, reply, &paras, &blocks);
            }
            Ok(())
        })
        .await;
        let res = match (failed, saved) {
            (Some(e), _) => Err(e),
            (None, Err(_)) => Err("存不進修補".to_string()),
            (None, Ok(_)) => Ok(()),
        };
        end_job(&c2.draft_dir, res).await;
    });
    reply(&c, &sess)
}

// ── 補肉 ─────────────────────────────────────────────────

/// The paragraph an answer goes into: the anchor, or a block's first paragraph.
fn fill_target(k: &Skeleton, anchor: &str) -> Option<String> {
    if k.para(anchor).is_some() {
        return Some(anchor.to_string());
    }
    k.block(anchor).and_then(|b| b.paras.first()).map(|p| p.id.clone())
}

/// The fill-in of an answered thread on a task of its own: the reply is applied to the session
/// as it is then (the paragraph found by id). A failed call still closes the thread with the
/// answer as said (never asked again, never polled forever).
fn spawn_fill(s: &Shared, c: &Ctx, thread: String) {
    spawn_fill_with(s, c, thread, None);
}

fn spawn_fill_with(s: &Shared, c: &Ctx, thread: String, model: Option<String>) {
    let Some(held) = hold(&c.draft_dir, &format!("fill:{thread}")) else { return };
    let (s2, c2) = (s.clone(), own(c));
    let mut cancel = super::cancel_rx(s, &c.draft_dir);
    tokio::spawn(async move {
        let _held = held;
        let Ok(sess) = load(&c2.draft_dir) else { return };
        let Some(k) = sess.skeleton.clone() else { return };
        let Some(t) = k.thread(&thread).cloned() else { return };
        let target = fill_target(&k, &t.anchor);
        let _para = target.as_ref().and_then(|p| hold(&c2.draft_dir, &format!("para:{p}")));
        let record = pc_core::draft::fallback::cut(&ds::records_text_in(&c2.draft_dir, &sess.records, usize::MAX), 64_000);
        let all_refs = pc_core::draft::material::workspace_refs(&c2.ws, &c2.dir);
        let paper_refs = pc_core::draft::material::refs(&c2.ws, &c2.dir);
        let author_text: String = t.messages.iter().filter(|m| m.who == "me").map(|m| m.text.as_str()).collect::<Vec<_>>().join(" ");
        let mut primary_keys: Vec<String> = vec![];
        if let Some(pid) = &target {
            if let Some(p) = k.para(pid) {
                for ck in &p.cites {
                    if !primary_keys.contains(ck) {
                        primary_keys.push(ck.clone());
                    }
                }
            }
            if let Some(b) = k.block_of(pid) {
                for bp in &b.paras {
                    for ck in &bp.cites {
                        if !primary_keys.contains(ck) {
                            primary_keys.push(ck.clone());
                        }
                    }
                }
            }
        }
        for m in pc_core::draft::material::match_refs(&author_text, &all_refs, 5) {
            if !primary_keys.contains(&m.key) {
                primary_keys.push(m.key.clone());
            }
        }
        let primary: Vec<&pc_core::draft::material::RefInfo> = primary_keys.iter().filter_map(|k| all_refs.iter().find(|r| &r.key == k)).collect();
        let others: Vec<&pc_core::draft::material::RefInfo> = paper_refs.iter().filter(|r| !primary_keys.contains(&r.key)).collect();
        let refs_ctx = pc_core::draft::material::format_refs_for_prompt(&primary, &others);
        let known_cites: BTreeSet<String> = all_refs.iter().map(|r| r.key.clone()).collect();
        let prompt = skp::fill_prompt_with_refs(&c2.key_value, &k, &t, &record, &refs_ctx);
        let eng = engines(&s2);
        let r = tokio::select! {
            _ = super::wait_cancel(&mut cancel) => {
                let _ = with_sk(&c2.draft_dir, |sess| {
                    if let Some(k) = sess.skeleton.as_mut() {
                        if let Some(pid) = &target
                            && let Some(p) = k.para_mut(pid)
                            && p.busy.as_deref() == Some("fill")
                        {
                            p.busy = None;
                        }
                        if let Some(th) = k.thread_mut(&thread)
                            && th.status == "answered"
                        {
                            th.status = "done".into();
                        }
                    }
                    Ok(())
                })
                .await;
                return;
            }
            res = engine::structured(&eng, skp::FILL_TASK, &prompt, skp::fill_schema(), model.as_deref(), skp::parse_fill) => res,
        };
        if let Err(e) = &r {
            eprintln!("要點回填 {thread}: {e}");
        }
        let guard_on = crate::workspace_guard(&s2).await.active();
        let ids = ca::known_ids(&sess);
        let _ = with_sk(&c2.draft_dir, |sess| {
            let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
            if k.thread(&thread).is_none_or(|t| t.status != "answered") {
                return Ok(());
            }
            let mut reply = r.map(|(x, _)| x).unwrap_or_default();
            let notes = std::mem::take(&mut reply.writing_notes);
            let at = k.thread(&thread).filter(|t| !k.orphaned.contains(&t.id)).and_then(|t| fill_target(k, &t.anchor));
            // the paragraph where it is now (its busy mark cleared); removed meanwhile: dropped
            skp::apply_fill_with_cites(k, &thread, reply, &ids, &known_cites);
            // how to write, said in the answer: 寫法筆記 on that paragraph
            if let Some(pid) = at {
                let section = k.section_of(&pid).map(|s| sk::old_section(s).to_string()).unwrap_or_default();
                if !notes.is_empty() {
                    pc_core::draft::notes::add_in(sess, &pid, &section, notes, guard_on);
                }
            }
            Ok(())
        })
        .await;
    });
}

#[derive(Deserialize, Default)]
struct AnswerBody {
    #[serde(default)]
    thread: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    picked: Vec<String>,
    #[serde(default)]
    skip: bool,
    #[serde(default)]
    model: Option<String>,
}

/// An answer: at once the thread is answered and `next` moves on; the fill-in runs behind.
async fn post_answer(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<AnswerBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(super::model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let (sess, fill) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().ok_or("還沒有骨架")?;
            clear_failed(k);
            let t = k.thread(&b.thread).cloned().ok_or("沒有這一題")?;
            if t.question.is_empty() || !(skp::QUESTION_KINDS.contains(&t.kind.as_str()) || t.kind == "audit") {
                return Err("這一串不是問題".into());
            }
            if t.status != "open" {
                return Err("這一題已經回答過了".into());
            }
            if b.skip {
                k.thread_mut(&b.thread).expect("checked").status = "skipped".into();
                return Ok(false);
            }
            // the options picked, then what was typed or said
            let mut said: Vec<String> = b.picked.iter().filter_map(|o| t.options.iter().find(|x| &x.id == o).map(|x| x.text.clone())).collect();
            if !b.text.trim().is_empty() {
                said.push(b.text.trim().to_string());
            }
            if said.is_empty() {
                return Err("先選一個或說說看".into());
            }
            let target = fill_target(k, &t.anchor);
            let x = k.thread_mut(&b.thread).expect("checked");
            x.messages.push(sk::Msg { who: "me".into(), text: said.join("。") });
            x.status = "answered".into();
            if let Some(p) = target.and_then(|p| k.para_mut(&p)) {
                p.busy = Some("fill".into());
            }
            Ok(true)
        })
        .await
    );
    if fill {
        spawn_fill_with(&s, &c, b.thread.clone(), mref);
    }
    reply(&c, &sess)
}

#[derive(Deserialize)]
struct NoteBody {
    anchor: String,
    text: String,
}

/// Something the author says about a paragraph or a block unasked: a `note` thread, folded in
/// like an answer — or routed to citation verification (`verify`) when asking whether a cited
/// paper supports a claim.
async fn post_note(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<NoteBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let text = b.text.trim().to_string();
    if text.is_empty() {
        return bad("說說看");
    }
    let all_refs = pc_core::draft::material::workspace_refs(&c.ws, &c.dir);
    let matched_keys: Vec<String> = pc_core::draft::material::match_refs(&text, &all_refs, 3).into_iter().map(|r| r.key.clone()).collect();
    let (sess, route) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().filter(|k| k.exists()).ok_or("還沒有骨架")?;
            clear_failed(k);
            if !k.has(&b.anchor) {
                return Err("沒有這一段或這個框".into());
            }
            let target = fill_target(k, &b.anchor);
            let para_cites: Vec<String> = target.as_deref().and_then(|pid| k.para(pid)).map(|p| p.cites.clone()).unwrap_or_default();
            if let Some(ref_key) = skp::detect_verify_intent(&text, &matched_keys, &para_cites) {
                let id = k.add_thread(sk::Thread {
                    anchor: b.anchor.clone(),
                    kind: "verify".into(),
                    status: "answered".into(),
                    messages: vec![sk::Msg { who: "me".into(), text: text.clone() }],
                    ..Default::default()
                });
                if let Some(p) = target.and_then(|p| k.para_mut(&p)) {
                    p.busy = Some("verify".into());
                }
                return Ok((id, Some(ref_key)));
            }
            let id = k.add_thread(sk::Thread { anchor: b.anchor.clone(), kind: "note".into(), status: "answered".into(), messages: vec![sk::Msg { who: "me".into(), text: text.clone() }], ..Default::default() });
            if let Some(p) = target.and_then(|p| k.para_mut(&p)) {
                p.busy = Some("fill".into());
            }
            Ok((id, None))
        })
        .await
    );
    match route {
        (id, Some(ref_key)) => spawn_verify(&s, &c, id, ref_key, text, None),
        (id, None) => spawn_fill(&s, &c, id),
    }
    reply(&c, &sess)
}

// ── 引文核查 (Citation Claim Verification) ───────────────

#[derive(Deserialize, Default)]
struct VerifyBody {
    anchor: String,
    #[serde(default)]
    ref_key: String,
    #[serde(default)]
    claim: String,
    #[serde(default)]
    model: Option<String>,
}

async fn post_verify(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<VerifyBody>) -> Resp {
    let mref = tri!(super::model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let ref_key = b.ref_key.trim().to_string();
    let claim = b.claim.trim().to_string();
    let user_msg = if !claim.is_empty() {
        claim.clone()
    } else if !ref_key.is_empty() {
        format!("核查引用 {ref_key} 是否支持本段論點")
    } else {
        "核查本段引用是否支持論點".into()
    };
    let (sess, id) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().filter(|k| k.exists()).ok_or("還沒有骨架")?;
            clear_failed(k);
            if !k.has(&b.anchor) {
                return Err("沒有這一段或這個框".into());
            }
            let target = fill_target(k, &b.anchor);
            let id = k.add_thread(sk::Thread {
                anchor: b.anchor.clone(),
                kind: "verify".into(),
                status: "answered".into(),
                messages: vec![sk::Msg { who: "me".into(), text: user_msg.clone() }],
                ..Default::default()
            });
            if let Some(p) = target.and_then(|p| k.para_mut(&p)) {
                p.busy = Some("verify".into());
            }
            Ok(id)
        })
        .await
    );
    spawn_verify(&s, &c, id, ref_key, user_msg, mref);
    reply(&c, &sess)
}

struct RefEvidence {
    bib_header: String,
    source_label: String,
    evidence: String,
    has_full_text: bool,
}

fn find_reader_match(rdir: &Path, ref_info: &pc_core::draft::material::RefInfo) -> Option<crate::reader::ReaderPaper> {
    let want_doi = crate::reader::norm_doi(&ref_info.doi);
    let want_title: String = pc_core::bib::clean(&ref_info.title).chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    let papers = crate::reader::list_papers(rdir);
    if !want_doi.is_empty() {
        if let Some(p) = papers.iter().find(|p| !p.doi.is_empty() && p.doi == want_doi) {
            return Some(p.clone());
        }
    }
    if want_title.len() >= 12 {
        if let Some(p) = papers.iter().find(|p| {
            let t: String = pc_core::bib::clean(&p.title).chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
            !t.is_empty() && t == want_title
        }) {
            return Some(p.clone());
        }
    }
    None
}

fn extract_relevant_pdf_pages(pdf_path: &Path, query: &str) -> Option<(Vec<u32>, String)> {
    let bytes = std::fs::read(pdf_path).ok()?;
    let pages = pdf_extract::extract_text_from_mem_by_pages(&bytes).ok()?;
    if pages.is_empty() {
        return None;
    }
    let q_words: Vec<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3 && !matches!(*w, "the" | "and" | "for" | "with" | "from" | "that" | "this" | "are" | "was" | "were" | "have" | "has"))
        .map(str::to_string)
        .collect();
    let mut scored: Vec<(usize, usize, String)> = pages
        .into_iter()
        .enumerate()
        .map(|(idx, text)| {
            let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let low = clean.to_lowercase();
            let mut score = 0usize;
            for w in &q_words {
                if low.contains(w) {
                    score += 1;
                }
            }
            // Boost abstract/results/discussion pages slightly when query has few ASCII words (e.g. Chinese claim)
            if idx == 0 {
                score += 1;
            }
            (score, idx + 1, clean)
        })
        .filter(|(_, _, t)| !t.is_empty())
        .collect();
    if scored.is_empty() {
        return None;
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut picked: Vec<(usize, String)> = scored.into_iter().take(5).map(|(_, p, t)| (p, t)).collect();
    picked.sort_by_key(|(p, _)| *p);
    let mut out = String::new();
    let mut page_nums = Vec::new();
    for (p, t) in picked {
        let chunk: String = t.chars().take(3600).collect();
        if out.len() + chunk.len() > 18_000 {
            break;
        }
        page_nums.push(p as u32);
        out.push_str(&format!("[p.{p}]\n{chunk}\n\n"));
    }
    (!page_nums.is_empty()).then_some((page_nums, out))
}

async fn gather_ref_evidence(ws: &Path, ref_info: &pc_core::draft::material::RefInfo, query: &str) -> RefEvidence {
    let by = [ref_info.authors.as_str(), ref_info.year.as_str(), ref_info.venue.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
    let bib_header = format!(
        "{} — {} ({}){}",
        ref_info.key,
        if ref_info.title.is_empty() { "?" } else { &ref_info.title },
        if by.is_empty() { "?" } else { &by },
        if ref_info.doi.is_empty() { String::new() } else { format!(" | DOI: {}", ref_info.doi) }
    );
    let mut parts: Vec<String> = vec![];
    let mut sources: Vec<String> = vec![];
    let mut has_full_text = false;

    // Tier 1: Local PDF (configured pdf_dir via notes.csv) or L-Reader's stored PDF
    let (_entries, notes) = crate::load_library(ws);
    let note = notes.iter().find(|n| n.key == ref_info.key).cloned().unwrap_or_else(|| pc_core::bib::Note { key: ref_info.key.clone(), doi: ref_info.doi.clone(), ..Default::default() });
    let mut pdf_path = crate::pdf_dir().and_then(|d| pc_core::bib::find_pdf(&d, &note));

    // Tier 2: L-Reader annotations / quotes (+ fallback PDF inside L-Reader folder)
    let mut reader_notes_text = String::new();
    if let Some(rdir) = crate::reader::reader_dir() {
        if let Some(rp) = find_reader_match(&rdir, ref_info) {
            if pdf_path.is_none() {
                let p_folder = rdir.join("papers").join(&rp.sha);
                if let Ok(rd) = std::fs::read_dir(&p_folder) {
                    pdf_path = rd.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")));
                }
            }
            let mats = crate::reader::material(&rdir, &rp.sha);
            if !mats.is_empty() {
                for m in mats.iter().take(25) {
                    let pg = if m.page > 0 { format!("[p.{}] ", m.page) } else { String::new() };
                    let note_s = if m.note.is_empty() { String::new() } else { format!(" (Note: {})", m.note) };
                    reader_notes_text.push_str(&format!("- {pg}{}{note_s}\n", m.text));
                }
            }
        }
    }

    if let Some(path) = pdf_path {
        let q_owned = query.to_string();
        if let Ok(Some((pages, text))) = tokio::task::spawn_blocking(move || extract_relevant_pdf_pages(&path, &q_owned)).await {
            has_full_text = true;
            let p_str = pages.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("、");
            sources.push(format!("本機 PDF（第 {p_str} 頁）"));
            parts.push(format!("### Full-text excerpts from local PDF\n{text}"));
        }
    }

    if !reader_notes_text.is_empty() {
        sources.push("L-Reader 閱讀筆記".into());
        parts.push(format!("### L-Reader highlights and quotes\n{reader_notes_text}"));
    }

    // Tier 3: Online abstract (OpenAlex / Semantic Scholar) when full text was not found locally
    if !has_full_text && !ref_info.doi.is_empty() {
        let oa = tokio::time::timeout(std::time::Duration::from_secs(6), crate::refimport::openalex(&ref_info.doi)).await.unwrap_or_default();
        let abs = if !oa.abstract_text.trim().is_empty() {
            oa.abstract_text
        } else {
            tokio::time::timeout(std::time::Duration::from_secs(6), crate::refimport::semantic_scholar_abstract(&ref_info.doi)).await.unwrap_or_default()
        };
        if !abs.trim().is_empty() {
            sources.push("線上摘要（無本機 PDF）".into());
            parts.push(format!("### Online Abstract\n{}", abs.trim()));
        }
    }

    // Tier 4: Library notes
    let mut lib_note = String::new();
    if !ref_info.purpose.is_empty() {
        lib_note.push_str(&format!("Paper citation purpose: {}\n", ref_info.purpose));
    }
    if !ref_info.one_liner.is_empty() {
        lib_note.push_str(&format!("One-liner: {}\n", ref_info.one_liner));
    }
    if !ref_info.summary.is_empty() {
        lib_note.push_str(&format!("Summary: {}\n", ref_info.summary));
    }
    if !lib_note.is_empty() {
        if sources.is_empty() {
            sources.push("文獻庫筆記（無本機 PDF）".into());
        }
        parts.push(format!("### Reference library notes\n{lib_note}"));
    }

    let source_label = if sources.is_empty() {
        "僅有書目（無本機 PDF 與摘要）".into()
    } else {
        sources.join("＋")
    };
    RefEvidence { bib_header, source_label, evidence: parts.join("\n"), has_full_text }
}

fn spawn_verify(s: &Shared, c: &Ctx, thread: String, ref_key: String, claim: String, model: Option<String>) {
    let Some(held) = hold(&c.draft_dir, &format!("verify:{thread}")) else { return };
    let (s2, c2) = (s.clone(), own(c));
    let mut cancel = super::cancel_rx(s, &c.draft_dir);
    tokio::spawn(async move {
        let _held = held;
        let Ok(sess) = load(&c2.draft_dir) else { return };
        let Some(k) = sess.skeleton.clone() else { return };
        let Some(t) = k.thread(&thread).cloned() else { return };
        let target = fill_target(&k, &t.anchor);
        let _para = target.as_ref().and_then(|p| hold(&c2.draft_dir, &format!("para:{p}")));
        let para = target.as_deref().and_then(|pid| k.para(pid)).cloned().unwrap_or_default();

        let all_refs = pc_core::draft::material::workspace_refs(&c2.ws, &c2.dir);
        let found = if !ref_key.is_empty() {
            all_refs.iter().find(|r| r.key == ref_key).cloned()
        } else {
            pc_core::draft::material::match_refs(&claim, &all_refs, 1).into_iter().next().cloned()
        };

        let Some(ref_info) = found else {
            let reply = skp::VerifyReply {
                verdict: "insufficient".into(),
                summary: format!(
                    "在目前工作區的文獻庫（library.bib）裡找不到「{}」，因此無法查證內容。請先到上方「文獻」分頁或文獻庫確認 key，或匯入該篇文獻後再核查。",
                    if ref_key.is_empty() { "你提到的論文" } else { &ref_key }
                ),
                conclusion: "文獻庫中找不到此篇文獻".into(),
                ..Default::default()
            };
            let _ = with_sk(&c2.draft_dir, |sess| {
                if let Some(k) = sess.skeleton.as_mut() {
                    skp::apply_verify(k, &thread, &ref_key, "文獻庫無此篇", reply);
                }
                Ok(())
            })
            .await;
            return;
        };

        let search_query = format!("{} {} {}", claim, para.say, para.points.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" "));
        let ev = gather_ref_evidence(&c2.ws, &ref_info, &search_query).await;
        let pts: Vec<String> = para.points.iter().map(|p| p.text.clone()).collect();
        let prompt = skp::verify_prompt(&skp::VerifyPromptInput {
            para_say: &para.say,
            para_points: &pts,
            para_text: &para.text,
            claim: &claim,
            ref_bib: &ev.bib_header,
            source_label: &ev.source_label,
            evidence: &ev.evidence,
            has_full_text: ev.has_full_text,
        });
        let eng = engines(&s2);
        let r = tokio::select! {
            _ = super::wait_cancel(&mut cancel) => {
                let _ = with_sk(&c2.draft_dir, |sess| {
                    if let Some(k) = sess.skeleton.as_mut() {
                        if let Some(pid) = &target && let Some(p) = k.para_mut(pid) && p.busy.as_deref() == Some("verify") {
                            p.busy = None;
                        }
                        if let Some(th) = k.thread_mut(&thread) && th.status == "answered" {
                            th.status = "done".into();
                        }
                    }
                    Ok(())
                })
                .await;
                return;
            }
            res = engine::structured(&eng, skp::VERIFY_TASK, &prompt, skp::verify_schema(), model.as_deref(), skp::parse_verify) => res,
        };
        let reply = match r {
            Ok((v, _)) => v,
            Err(e) => {
                eprintln!("引文核查 {thread}: {e}");
                skp::VerifyReply {
                    verdict: "insufficient".into(),
                    summary: format!("引文核查失敗：{e}"),
                    conclusion: "核查失敗".into(),
                    ..Default::default()
                }
            }
        };
        let _ = with_sk(&c2.draft_dir, |sess| {
            if let Some(k) = sess.skeleton.as_mut() {
                if k.thread(&thread).is_none_or(|t| t.status != "answered") {
                    return Ok(());
                }
                skp::apply_verify(k, &thread, &ref_info.key, &ev.source_label, reply);
            }
            Ok(())
        })
        .await;
    });
}

// ── 文字 ─────────────────────────────────────────────────

#[derive(Deserialize, Default)]
struct WriteBody {
    #[serde(default)]
    id: String,
    #[serde(default)]
    ids: Vec<String>,
    #[serde(default)]
    model: Option<String>,
}

#[derive(Deserialize, Default)]
struct PregenBody {
    #[serde(default)]
    model: Option<String>,
}

fn group_by_section(k: &Skeleton, ids: &[String]) -> Vec<(String, Vec<String>)> {
    let mut by_section: Vec<(String, Vec<String>)> = vec![];
    for sec in &k.sections {
        let mine: Vec<String> = sec.blocks.iter().flat_map(|b| b.paras.iter()).filter(|p| ids.contains(&p.id)).map(|p| p.id.clone()).collect();
        if !mine.is_empty() {
            by_section.push((sec.id.clone(), mine));
        }
    }
    by_section
}

#[allow(clippy::too_many_arguments)]
fn spawn_write_sections(
    s: &Shared,
    c: &Ctx,
    held: Held,
    holds: Vec<Held>,
    by_section: Vec<(String, Vec<String>)>,
    force: bool,
    model: Option<String>,
    concurrency: usize,
) {
    let (s2, c2) = (s.clone(), own(c));
    let mut cancel = super::cancel_rx(s, &c.draft_dir);
    tokio::spawn(async move {
        let _held = (held, holds);
        use futures_util::StreamExt;
        let (sr, cr) = (&s2, &c2);
        let work = futures_util::stream::iter(by_section.into_iter().map(|(sec, ids)| {
            let model_ref = model.clone();
            async move { write_section(sr, cr, &sec, &ids, force, model_ref.as_deref()).await }
        }))
        .buffer_unordered(concurrency)
        .collect::<Vec<Vec<String>>>();
        let outcome = tokio::select! {
            _ = super::wait_cancel(&mut cancel) => None,
            res = work => Some(res),
        };
        // whatever did not land is not busy any more
        let _ = with_sk(&c2.draft_dir, |sess| {
            if let Some(k) = sess.skeleton.as_mut() {
                for p in k.paras_mut().filter(|p| p.busy.as_deref() == Some("write")) {
                    p.busy = None;
                }
                if outcome.is_none() && k.job.as_ref().is_some_and(|j| j.error.is_empty()) {
                    k.job = None;
                }
            }
            Ok(())
        })
        .await;
        if let Some(res) = outcome {
            let errors: Vec<String> = res.into_iter().flatten().collect();
            end_job(&c2.draft_dir, if errors.is_empty() { Ok(()) } else { Err(errors.join("；")) }).await;
        }
    });
}

/// Write the text of a paragraph (again), or of every paragraph without text in a block, a
/// section or the whole paper, in the background: sections side by side, the paragraphs of a
/// section in order (each sees the ones before it), each landing as soon as it is written.
async fn post_write(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<WriteBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(super::model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    if !has_writing_engine_for(&s, None, mref.as_deref()).await {
        return bad("沒有可用的寫作引擎");
    }
    if s.loaded.read().await.profile.is_none() {
        return (StatusCode::SERVICE_UNAVAILABLE, "profile not loaded").into_response();
    }
    let Some(held) = hold(&c.draft_dir, "job") else { return conflict("還有工作在進行") };
    let is_explicit_ids = !b.ids.is_empty();
    let (sess, ids) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().filter(|k| k.exists()).ok_or("還沒有骨架")?;
            clear_failed(k);
            let ids = if is_explicit_ids {
                let mut seen = BTreeSet::new();
                let mut picked = Vec::new();
                for pid in &b.ids {
                    if k.para(pid).is_some() && seen.insert(pid.clone()) {
                        picked.push(pid.clone());
                    }
                }
                picked
            } else {
                skp::to_write(k, &b.id)?
            };
            if ids.is_empty() {
                return Err("沒有要寫的段落（已經有文字的段落請一段一段重寫）".into());
            }
            for p in k.paras_mut().filter(|p| ids.contains(&p.id)) {
                p.busy = Some("write".into());
            }
            let lbl = if is_explicit_ids { "更新受影響段落" } else { "寫文字" };
            k.job = Some(job("write", lbl, ids.len()));
            Ok(ids)
        })
        .await
    );
    let holds: Vec<Held> = ids.iter().filter_map(|p| hold(&c.draft_dir, &format!("para:{p}"))).collect();
    let k0 = sess.skeleton.clone().unwrap_or_default();
    let by_section = group_by_section(&k0, &ids);
    // explicit ids or one paragraph asked: written again; a block, a section or all: only while it has no text
    let force = is_explicit_ids || k0.para(&b.id).is_some();
    spawn_write_sections(&s, &c, held, holds, by_section, force, mref, 6);
    reply(&c, &sess)
}

/// Paragraphs ready for background pre-generation: not yet written (`state != Text/Done`),
/// not busy/pending/empty, and having no open or in-flight Q&A threads.
pub(crate) fn pregen_ready_ids(k: &Skeleton) -> Vec<String> {
    k.paras()
        .filter(|p| {
            p.state != sk::State::Text
                && p.state != sk::State::Done
                && p.text.trim().is_empty()
                && p.busy.is_none()
                && p.pending.is_empty()
                && (!p.say.trim().is_empty() || !p.points.is_empty())
                && !k.threads.iter().any(|t| {
                    matches!(t.status.as_str(), "open" | "answered")
                        && (t.anchor == p.id
                            || k.block(&t.anchor).is_some_and(|b| b.paras.iter().any(|bp| bp.id == p.id)))
                })
        })
        .map(|p| p.id.clone())
        .collect()
}

/// `POST /api/papers/{name}/draft/skeleton/pregen`:
/// pre-generate paragraphs that have no open Q&A threads while the author answers remaining threads.
async fn post_pregen(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<PregenBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(super::model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    if !has_writing_engine_for(&s, None, mref.as_deref()).await {
        return bad("沒有可用的寫作引擎");
    }
    if s.loaded.read().await.profile.is_none() {
        return (StatusCode::SERVICE_UNAVAILABLE, "profile not loaded").into_response();
    }
    let Some(held) = hold(&c.draft_dir, "job") else { return conflict("還有工作在進行") };
    let (sess, ids) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().filter(|k| k.exists()).ok_or("還沒有骨架")?;
            clear_failed(k);
            let ids = pregen_ready_ids(k);
            if ids.is_empty() {
                return Ok(ids);
            }
            for p in k.paras_mut().filter(|p| ids.contains(&p.id)) {
                p.busy = Some("write".into());
            }
            k.job = Some(job("write", "預先寫段落", ids.len()));
            Ok(ids)
        })
        .await
    );
    if ids.is_empty() {
        return reply(&c, &sess);
    }
    let holds: Vec<Held> = ids.iter().filter_map(|p| hold(&c.draft_dir, &format!("para:{p}"))).collect();
    let k0 = sess.skeleton.clone().unwrap_or_default();
    let by_section = group_by_section(&k0, &ids);
    spawn_write_sections(&s, &c, held, holds, by_section, false, mref, 6);
    reply(&c, &sess)
}

/// Paragraphs that need batch re-drafting: marked with `STALE_TEXT`, failed status,
/// or failed write (empty text with recorded problems).
pub(crate) fn stale_para_ids(k: &Skeleton) -> Vec<String> {
    k.paras()
        .filter(|p| {
            p.problems.iter().any(|x| x == skp::STALE_TEXT)
                || p.busy.as_deref() == Some("failed")
                || (p.text.trim().is_empty() && !p.problems.is_empty())
        })
        .map(|p| p.id.clone())
        .collect()
}

/// `POST /api/papers/{name}/draft/skeleton/rewrite-stale`:
/// re-draft ONLY paragraphs marked with `STALE_TEXT` or failed status.
async fn post_rewrite_stale(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    if !has_writing_engine(&s, None).await {
        return bad("沒有可用的寫作引擎");
    }
    if s.loaded.read().await.profile.is_none() {
        return (StatusCode::SERVICE_UNAVAILABLE, "profile not loaded").into_response();
    }
    let Some(held) = hold(&c.draft_dir, "job") else { return conflict("還有工作在進行") };
    let (sess, ids) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().filter(|k| k.exists()).ok_or("還沒有骨架")?;
            clear_failed(k);
            let ids = stale_para_ids(k);
            if ids.is_empty() {
                return Ok(ids);
            }
            for p in k.paras_mut().filter(|p| ids.contains(&p.id)) {
                p.busy = Some("write".into());
            }
            k.job = Some(job("write", "重寫過期段落", ids.len()));
            Ok(ids)
        })
        .await
    );
    if ids.is_empty() {
        return reply(&c, &sess);
    }
    let holds: Vec<Held> = ids.iter().filter_map(|p| hold(&c.draft_dir, &format!("para:{p}"))).collect();
    let k0 = sess.skeleton.clone().unwrap_or_default();
    let by_section = group_by_section(&k0, &ids);
    spawn_write_sections(&s, &c, held, holds, by_section, true, None, 3);
    reply(&c, &sess)
}

/// The paragraphs `ids` of section `sec`, one after the other; then the program's jump check on
/// the blocks written (the repair task says why and how to fix, one call). Returns the errors.
async fn write_section(s: &Shared, c: &Ctx, _sec: &str, ids: &[String], force: bool, model: Option<&str>) -> Vec<String> {
    let mut errors = vec![];
    let mut blocks: Vec<String> = vec![];
    for id in ids {
        let Ok(sess) = load(&c.draft_dir) else { break };
        let Some(k) = sess.skeleton.clone() else { break };
        // moved or removed meanwhile: written where it is now, or not at all
        let (Some(p), Some(section)) = (k.para(id).cloned(), k.section_of(id).cloned()) else { continue };
        // text typed meanwhile (a block, a section or all): left as it is
        if !force && !p.text.trim().is_empty() {
            let _ = with_sk(&c.draft_dir, |sess| {
                if let Some(k) = sess.skeleton.as_mut() {
                    if let Some(x) = k.para_mut(id) {
                        x.busy = None;
                    }
                    if let Some(j) = k.job.as_mut() {
                        j.done += 1;
                    }
                }
                Ok(())
            })
            .await;
            continue;
        }
        let section_paras: Vec<&sk::Para> = section.blocks.iter().flat_map(|b| b.paras.iter()).collect();
        let at = section_paras.iter().position(|x| x.id == *id).unwrap_or(0);
        let earlier: Vec<String> = section_paras[..at].iter().map(|x| x.text.clone()).filter(|t| !t.trim().is_empty()).collect();
        let mut env = super::compose_env(s, c, &sess, sk::old_section(&section), None, model.map(str::to_string)).await;
        // the other sections' text, for the notation checks
        env.other_drafts = k.sections.iter().filter(|x| x.id != section.id).map(|x| x.blocks.iter().flat_map(|b| b.paras.iter()).map(|p| p.text.clone()).collect::<Vec<_>>().join("\n\n")).collect();
        // the kept inventory's labels the paper and the figure plan lack: stand-ins, so `\ref`s resolve
        let planned: Vec<String> = sess.figures.iter().flat_map(|f| f.kept()).map(|f| f.label.clone()).collect();
        let in_paper: Vec<String> = pc_core::draft::material::floats(&c.dir).into_iter().map(|f| f.id).collect();
        env.other_drafts.extend(k.inventory.iter().filter(|i| i.keep && !i.label.is_empty() && !planned.contains(&i.label) && !in_paper.contains(&i.label)).map(|i| {
            let kind = if i.kind == "table" { "table" } else { "figure" };
            pc_core::draft::figures::placeholder(&pc_core::draft::figures::PlannedFloat { id: i.id.clone(), kind: kind.into(), label: i.label.clone(), title: i.title.clone(), ..Default::default() })
        }));
        super::forget_removed(&c.ws, &c.dir, &env.section, &section_paras.iter().map(|x| x.id.as_str()).collect::<Vec<_>>());
        let more = skp::write_more(&k, id);
        let pre_hash = sk::compute_evidence_hash(&sess, &p);
        let r = super::compose_one(s, c, &sess, &env, &skp::outline_para(&p), at, section_paras.len(), &earlier, &more).await;
        if r.is_err() {
            errors.push(format!("{id}：{}", r.as_ref().err().cloned().unwrap_or_default()));
        }
        let _ = with_sk(&c.draft_dir, |sess| {
            let snap = sess.clone();
            let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
            let block = k.block_of(id).map(|b| b.id.clone());
            if let Some(x) = k.para_mut(id) {
                x.busy = None;
                let typed = !force && !x.text.trim().is_empty();
                if let (Ok((d, _)), false) = (&r, typed) {
                    // Preserve any leading `\label{...}` attached to the paragraph so forced rewrites never break `\ref`!
                    let mut preserved_labels = Vec::new();
                    let mut rest_old = x.text.trim_start();
                    while let Some(after) = rest_old.strip_prefix("\\label{") {
                        if let Some(end) = after.find('}') {
                            let lbl = format!("\\label{{{}}}", &after[..end]);
                            if !d.text.contains(&lbl) {
                                preserved_labels.push(lbl);
                            }
                            rest_old = after[end + 1..].trim_start();
                        } else {
                            break;
                        }
                    }
                    x.text = if preserved_labels.is_empty() {
                        d.text.clone()
                    } else {
                        format!("{}\n{}", preserved_labels.join(""), d.text)
                    };
                    x.problems = d.problems.clone();
                    x.used_cards = d.used_cards.clone();
                    x.used_phrases = d.used_phrases.clone();
                    x.evidence_ids = sk::collect_evidence_ids(x);
                    x.evidence_hash = pre_hash.clone();
                    if sk::compute_evidence_hash(&snap, x) == pre_hash {
                        x.update_badge.clear();
                    } else {
                        x.update_badge = "有更新".into();
                    }
                    x.state = sk::State::Text;
                    x.jump = None;
                } else if let (Err(e), false) = (&r, typed) {
                    x.problems = vec![format!("寫作失敗：{e}")];
                }
            }
            if let Some(j) = k.job.as_mut() {
                j.done += 1;
            }
            if let Some(b) = block.filter(|b| !blocks.contains(b)) {
                blocks.push(b);
            }
            Ok(())
        })
        .await;
    }
    // too far from the paragraph before: the program finds them, the model only says why
    let k = load(&c.draft_dir).ok().and_then(|x| x.skeleton);
    let Some(k) = k else { return errors };
    let cands: Vec<String> = blocks.iter().flat_map(|b| skp::jump_candidates(&k, b)).collect();
    if !cands.is_empty() {
        let prompt = skp::jump_prompt(&k, &cands);
        if let Ok((r, _)) = engine::structured(&engines(s), skp::REPAIR_TASK, &prompt, skp::repair_schema(), None, skp::parse_repair).await {
            let _ = with_sk(&c.draft_dir, |sess| {
                if let Some(k) = sess.skeleton.as_mut() {
                    skp::apply_jumps(k, r, &cands);
                }
                Ok(())
            })
            .await;
        }
    }
    errors
}

// ── 細修 ─────────────────────────────────────────────────

#[derive(Deserialize)]
struct RefineBody {
    para: String,
    preset: String,
}

/// 用字 / 我的風格 (lore-polish's presets, the same as the 潤飾 window: locked LaTeX, the
/// notation check of the rewrite) or 檢查 (the program's checks only): a `refine` thread of
/// proposed changes, made in the background (`busy = "refine"`).
async fn post_refine(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<RefineBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let preset = match b.preset.as_str() {
        "wording" => crate::polish::DICTION,
        "style" => crate::polish::VOICE,
        "check" => "check",
        _ => return bad("沒有這種細修"),
    };
    let Some(held) = hold(&c.draft_dir, &format!("para:{}", b.para)) else { return conflict("這一段正在處理") };
    let (sess, (text, section)) = tri!(
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().ok_or("還沒有骨架")?;
            clear_failed(k);
            let section = k.section_of(&b.para).map(|x| sk::old_section(x).to_string()).unwrap_or_default();
            let p = k.para_mut(&b.para).ok_or("沒有這一段")?;
            if p.text.trim().is_empty() {
                return Err("這一段還沒有文字".into());
            }
            p.busy = Some("refine".into());
            Ok((p.text.clone(), section))
        })
        .await
    );
    let (s2, c2, para, name) = (s.clone(), own(&c), b.para.clone(), name.clone());
    tokio::spawn(async move {
        let _held = held;
        let label = match preset {
            crate::polish::DICTION => "用字",
            crate::polish::VOICE => "我的風格",
            _ => "檢查",
        };
        let (changes, note): (Vec<sk::Change>, String) = if preset == "check" {
            let (words, fixed) = {
                let l = s2.loaded.read().await;
                let words: Vec<(String, String, String)> = l
                    .profile
                    .as_ref()
                    .map(|prof| pc_core::check_text(prof, &text, Some(&section)).into_iter().flat_map(|r| r.findings).filter_map(|f| Some((f.found?, f.suggest.unwrap_or_default(), f.message))).collect())
                    .unwrap_or_default();
                let rules = l.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default();
                let g = crate::guard::load(&c2.ws, Some(&c2.dir), &rules);
                let fixed = g.active().then(|| g.finish(&text).0).filter(|f| *f != text);
                (words, fixed)
            };
            let ch = sk::style::changes_from_checks(&text, &words, fixed.as_deref());
            let note = if ch.is_empty() { "檢查沒有找到要改的".to_string() } else { String::new() };
            (ch, note)
        } else {
            let body = lore_polish::ProposeBody { doc: name, text: text.clone(), preset: Some(preset.into()), scope: section.clone(), ..Default::default() };
            match lore_polish::propose(&crate::polish::PcHost(s2.clone()), body).await {
                Ok(p) if p.ok => {
                    let ch = sk::style::changes_from_rewrite(&text, &p.after, label);
                    let note = if ch.is_empty() { "沒有要改的".to_string() } else { String::new() };
                    (ch, note)
                }
                Ok(p) => (vec![], format!("建議沒有通過檢查：{}", p.problems.join("；"))),
                Err(e) => (vec![], format!("{label}沒有完成：{}", e.message())),
            }
        };
        let _ = with_sk(&c2.draft_dir, |sess| {
            let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
            let Some(p) = k.para_mut(&para) else { return Ok(()) };
            p.busy = None;
            let t = sk::style::refine_thread(&para, changes, &note);
            k.add_thread(t);
            Ok(())
        })
        .await;
    });
    reply(&c, &sess)
}

/// 風格對照: the program's numbers per section next to the author's (no model).
async fn get_style(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let sess = tri!(load(&c.draft_dir));
    let Some(k) = sess.skeleton.as_ref().filter(|k| k.exists()) else { return bad("還沒有骨架") };
    let ranges = crate::guard::paragraph_ranges(&c.ws);
    let l = s.loaded.read().await;
    let rules = l.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default();
    let guard = crate::guard::load(&c.ws, Some(&c.dir), &rules);
    let cache = if cfg!(test) { std::env::temp_dir().join("pc-test-cache") } else { crate::polish::cache_root() };
    let sp = l.profile.as_ref().map(|prof| pc_core::styleprofile::load_or_build(&prof.phrases, &prof.expressions, &prof.root, &c.ws, &pc_core::styleprofile::cache_file(&cache, &c.ws)));
    let mut banned: Vec<String> = sess.writing_notes.iter().flat_map(|n| n.banned.clone()).collect();
    banned.extend(l.profile.as_ref().map(|p| p.vocabulary.iter().filter(|v| v.source.is_empty()).map(|v| v.avoid.clone()).collect::<Vec<_>>()).unwrap_or_default());
    banned.sort();
    banned.dedup();
    let mine = |sec: &sk::Section| {
        let old = sk::old_section(sec);
        sk::style::Mine { range: ranges.get(old).copied(), profile: sp.as_ref().and_then(|p| p.sections.get(&pc_core::patterns::canonical_section(old))) }
    };
    Json(sk::style::report(k, &mine, &banned, &guard)).into_response()
}

// ── 放進論文 ─────────────────────────────────────────────

#[derive(Deserialize, Default)]
struct PlaceBody {
    #[serde(default)]
    section: Option<String>,
    /// LP-7: when true, wait synchronously for auto-Abstract generation before responding
    /// (headless CLI/eval); defaults to false so UI clicks finish in <1s while Abstract drafts in background.
    #[serde(default)]
    sync_abstract: bool,
    /// When true, also generate & apply formal title, running title, keywords, and declarations to main.tex.
    #[serde(default)]
    frontmatter: bool,
    /// When true, also materialize planned flow/plot figures and tables headlessly (synchronously).
    #[serde(default)]
    materialize_floats: bool,
    /// When true (UI「放進論文」), materialize remaining planned figures asynchronously in a tracked
    /// skeleton job so the UI shows live progress without blocking the place response.
    #[serde(default)]
    auto_floats: bool,
}

/// 放進論文 from the skeleton: one section (the paper's section of its role) or every one with
/// text, the abstract too; what the paper had is archived first (topaper::place). When scoped to a
/// publish book chapter (`?chapter=<cid>`), writes directly into `chapters/<cid>.tex`, runs
/// `lore-notation` checks, and marks the chapter `"placed"` in `book/outline.json`.
async fn post_place(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<PlaceBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let (sess, only, profile) = {
        let _g = LOCK.lock().await;
        let sess = tri!(load(&c.draft_dir));
        let Some(k) = sess.skeleton.as_ref().filter(|k| k.exists()) else { return bad("還沒有骨架") };
        let profile = doc_profile(&c);
        if matches!(profile, skp::DocProfile::BookChapter { .. }) {
            let placed = tri!(topaper::place_with_profile(&c.dir, &c.draft_dir, Some(&c.ws), &topaper::venue_of(&c), &sess, b.section.as_deref(), &profile).map_err(|e| bad(&e)));
            if placed.sections.is_empty() {
                return bad("沒有放進任何章節");
            }
            return reply(&c, &sess);
        }
        let only = match b.section.as_deref().filter(|x| !x.is_empty()) {
            None => None,
            Some(id) => match k.sections.iter().find(|x| x.id == id) {
                Some(sec) => Some(sk::old_section(sec).to_string()),
                None => return bad("沒有這一章"),
            },
        };
        (sess, only, profile)
    };
    let mut source = sk::project::reading(sess.clone());
    if !source.drafts.iter().any(|d| only.as_deref().is_none_or(|o| o == d.section) && d.paras.iter().any(|p| !p.text.trim().is_empty())) {
        return bad("沒有可以放進論文的文字");
    }
    // LP-7: When placing the whole paper via skeleton and no Abstract draft exists yet:
    // - `sync_abstract: true` (batch/CLI): wait synchronously so `main.tex` immediately contains Abstract.
    // - `sync_abstract: false` (default UI): place sections immediately (<1s) and spawn a background
    //   job that drafts Abstract (with 1 retry) and writes `\abstract{...}` into `main.tex` atomically.
    let venue = topaper::venue_of(&c);
    let need_auto_abstract = only.is_none()
        && !source.drafts.iter().any(|d| d.section == "Abstract" && d.paras.iter().any(|p| !p.text.trim().is_empty()));
    let mut spawn_bg_abstract = false;
    if need_auto_abstract && has_writing_engine(&s, None).await && s.loaded.read().await.profile.is_some() {
        if b.sync_abstract {
            let abs_para = topaper::abstract_para(&source, &c.key_value);
            let abs_rules = topaper::abstract_rules(&venue);
            let env = super::compose_env(&s, &c, &source, "Abstract", None, None).await;
            let mut abs_res = super::compose_one(&s, &c, &source, &env, &abs_para, 0, 1, &[], &abs_rules).await;
            if abs_res.is_err() {
                abs_res = super::compose_one(&s, &c, &source, &env, &abs_para, 0, 1, &[], &abs_rules).await;
            }
            if let Ok((abs_draft, new_syms)) = abs_res {
                if !abs_draft.text.trim().is_empty() {
                    source.drafts.insert(0, ds::DraftSection {
                        section: "Abstract".into(),
                        paras: vec![abs_draft],
                        new_symbols: new_syms,
                        engine: String::new(),
                        placed: false,
                    });
                }
            }
        } else {
            spawn_bg_abstract = true;
        }
    }
    let _g = LOCK.lock().await;
    let placed = tri!(topaper::place_with_profile(&c.dir, &c.draft_dir, Some(&c.ws), &venue, &source, only.as_deref(), &profile).map_err(|e| bad(&e)));
    if placed.sections.is_empty() {
        return bad("沒有放進任何章節");
    }
    drop(_g);
    if only.is_none() && b.frontmatter {
        let _ = super::frontmatter::generate_and_apply(&s, &c, &source, &venue, None, false).await;
    }
    if only.is_none() && b.materialize_floats {
        let _ = super::autofloats::materialize_figures(&s, &c, &source).await;
    }
    let mut spawn_bg_floats = false;
    let mut bg_float_total = 0usize;
    if only.is_none() && b.auto_floats && !b.materialize_floats {
        let stand_ins = pc_core::draft::figures::stand_ins(&c.dir);
        let pending_figs = stand_ins.iter().filter(|si| si.kind != "table").count();
        if pending_figs > 0 && has_writing_engine(&s, None).await {
            spawn_bg_floats = true;
            bg_float_total = pending_figs;
        }
    }
    if spawn_bg_abstract {
        let s_bg = s.clone();
        let dir_bg = c.dir.clone();
        let draft_dir_bg = c.draft_dir.clone();
        let ws_bg = c.ws.clone();
        let kv_bg = c.key_value.clone();
        let scope_bg = c.scope.clone();
        let source_bg = source.clone();
        tokio::spawn(async move {
            let c_bg = Ctx { dir: dir_bg, draft_dir: draft_dir_bg, scope: scope_bg, ws: ws_bg, key_value: kv_bg };
            let venue_bg = topaper::venue_of(&c_bg);
            let abs_para = topaper::abstract_para(&source_bg, &c_bg.key_value);
            let abs_rules = topaper::abstract_rules(&venue_bg);
            let env = super::compose_env(&s_bg, &c_bg, &source_bg, "Abstract", None, None).await;
            let mut abs_res = super::compose_one(&s_bg, &c_bg, &source_bg, &env, &abs_para, 0, 1, &[], &abs_rules).await;
            if abs_res.is_err() {
                abs_res = super::compose_one(&s_bg, &c_bg, &source_bg, &env, &abs_para, 0, 1, &[], &abs_rules).await;
            }
            if let Ok((abs_draft, new_syms)) = abs_res
                && !abs_draft.text.trim().is_empty()
            {
                let _g = LOCK.lock().await;
                if let Ok(mut live_sess) = load(&c_bg.draft_dir) {
                    live_sess.drafts.retain(|d| d.section != "Abstract");
                    live_sess.drafts.insert(0, ds::DraftSection {
                        section: "Abstract".into(),
                        paras: vec![abs_draft],
                        new_symbols: new_syms,
                        engine: String::new(),
                        placed: true,
                    });
                    let _ = save(&c_bg.draft_dir, &live_sess);
                    let src_now = sk::project::reading(live_sess);
                    let prof = skp::DocProfile::ResearchPaper;
                    let _ = topaper::place_with_profile(&c_bg.dir, &c_bg.draft_dir, Some(&c_bg.ws), &venue_bg, &src_now, Some("Abstract"), &prof);
                }
            }
        });
    }
    let _g = LOCK.lock().await;
    // Remove untouched empty scaffold sections (e.g. an empty `02-related-work.tex`) when placing the full paper.
    if only.is_none() {
        let secs = pc_core::open::sections(&c.dir);
        let main_path = pc_core::open::main_file(&c.dir);
        if let Ok(mut main_tex) = std::fs::read_to_string(&main_path) {
            let mut changed = false;
            for sec in secs {
                if !topaper::has_prose(&sec) && !sec.paragraphs.iter().any(|p| p.contains("\\begin{")) {
                    let stem = sec.file.trim_end_matches(".tex");
                    let needle = format!("\\input{{sections/{stem}}}");
                    let needle2 = format!("\\input{{{stem}}}");
                    let filtered: Vec<&str> = main_tex.lines().filter(|l| !l.contains(&needle) && !l.contains(&needle2)).collect();
                    let next = filtered.join("\n") + "\n";
                    if next != main_tex {
                        main_tex = next;
                        changed = true;
                    }
                }
            }
            if changed {
                let _ = paper::write_atomic(&main_path, &main_tex);
            }
        }
        // Populate placeholder Springer `\keywords{keyword1, Keyword2, Keyword3, Keyword4}` from domain keywords
        if let Ok(main_tex) = std::fs::read_to_string(&main_path) {
            if main_tex.contains("\\keywords{keyword1, Keyword2, Keyword3, Keyword4}") {
                const META_KW: &[&str] = &[
                    "clinical motivation", "prior work", "related work", "baseline", "ablation",
                    "limitation", "limitations", "future work", "gap", "motivation", "overview",
                    "background", "setup", "experiment", "experiments", "evaluation", "method",
                    "methods", "result", "results", "discussion", "conclusion", "contribution",
                    "contributions", "dataset", "datasets", "implementation", "metric", "metrics",
                    "comparison", "summary", "problem statement",
                ];
                let mut kws: Vec<String> = Vec::new();
                if let Some(sk) = sess.skeleton.as_ref() {
                    for sec in &sk.sections {
                        for b in &sec.blocks {
                            for p in &b.paras {
                                for kw in &p.keywords {
                                    let k = kw.trim();
                                    let low = k.to_lowercase();
                                    if k.is_ascii()
                                        && k.len() >= 3
                                        && k.len() <= 36
                                        && !META_KW.contains(&low.as_str())
                                        && !kws.iter().any(|e| e.eq_ignore_ascii_case(k))
                                    {
                                        kws.push(k.to_string());
                                    }
                                    if kws.len() >= 5 {
                                        break;
                                    }
                                }
                                if kws.len() >= 5 {
                                    break;
                                }
                            }
                            if kws.len() >= 5 {
                                break;
                            }
                        }
                        if kws.len() >= 5 {
                            break;
                        }
                    }
                }
                if kws.len() >= 3 {
                    let kw_line = kws.into_iter().take(5).map(|k| pc_core::meta::tex_text(&k)).collect::<Vec<_>>().join(", ");
                    let updated = main_tex.replacen("\\keywords{keyword1, Keyword2, Keyword3, Keyword4}", &format!("\\keywords{{{kw_line}}}"), 1);
                    let _ = paper::write_atomic(&main_path, &updated);
                }
            }
        }
    }
    let mut sess_out = sess;
    if spawn_bg_floats {
        if let Some(held) = hold(&c.draft_dir, "job") {
            let job = sk::Job {
                kind: "floats".into(),
                label: "生成圖表".into(),
                done: 0,
                total: bg_float_total,
                error: String::new(),
            };
            if let Ok(mut live) = load(&c.draft_dir) {
                if let Some(k) = live.skeleton.as_mut() {
                    k.job = Some(job);
                    k.rev += 1;
                }
                let _ = save(&c.draft_dir, &live);
                sess_out = live;
            }
            drop(_g);
            let s_bg = s.clone();
            let dir_bg = c.dir.clone();
            let draft_dir_bg = c.draft_dir.clone();
            let ws_bg = c.ws.clone();
            let kv_bg = c.key_value.clone();
            let scope_bg = c.scope.clone();
            let source_bg = source.clone();
            tokio::spawn(async move {
                let _held = held;
                let c_bg = Ctx { dir: dir_bg, draft_dir: draft_dir_bg.clone(), scope: scope_bg, ws: ws_bg, key_value: kv_bg };
                let report = super::autofloats::materialize_figures(&s_bg, &c_bg, &source_bg).await;
                let _g = LOCK.lock().await;
                if let Ok(mut live) = load(&draft_dir_bg) {
                    if let Some(k) = live.skeleton.as_mut() {
                        if !report.errors.is_empty() {
                            k.job = Some(sk::Job {
                                kind: "floats".into(),
                                label: "生成圖表".into(),
                                done: report.figures_built.len(),
                                total: bg_float_total,
                                error: report.errors.join("；"),
                            });
                        } else {
                            k.job = None;
                        }
                        k.rev += 1;
                    }
                    let _ = save(&draft_dir_bg, &live);
                }
            });
            return reply(&c, &sess_out);
        }
    }
    reply(&c, &sess_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_planning_checks_selected_material_before_writing() {
        let profile = skp::DocProfile::ResearchPaper;
        assert!(!local_research_plan(None, false, &profile));
        assert!(!local_research_plan(Some("agy:other"), false, &profile));
        assert!(!local_research_plan(Some("local:current"), true, &profile));
        assert!(local_research_plan(Some("local:current"), false, &profile));
        let inv = [sk::Inv { keep:true, kind:"flow".into(), label:"fig:f".into(), ..Default::default() }];
        let mut sections = vec![sk::Section {role:"results".into(), ..Default::default()}];
        assert!(check_material(&sections, &inv).is_err());
        sections.push(sk::Section {role:"methods".into(), ..Default::default()});
        assert!(check_material(&sections, &inv).is_err());
        sections[1].blocks.push(sk::Block { paras: vec![sk::Para::default()], ..Default::default() });
        let mut trial = Skeleton { inventory: inv.to_vec(), ..Default::default() };
        skp::install(&mut trial, skp::Planned { sections, questions: vec![], uses: Default::default() });
        assert!(check_material(&trial.sections, &trial.inventory).is_ok());
        assert_eq!(trial.sections[1].blocks[0].paras[0].floats, ["fig:f"]);
    }

    #[test]
    fn pregen_ready_ids_filters_written_busy_pending_empty_and_open_threads() {
        use pc_core::draft::skeleton::{Block, Para, Point, Section, Skeleton, State, Thread};
        let mut sk = Skeleton::default();
        sk.sections.push(Section {
            id: "s1".into(),
            title: "Results".into(),
            role: "results".into(),
            blocks: vec![
                Block {
                    id: "b1".into(),
                    title: "B1".into(),
                    paras: vec![
                        Para { id: "p1".into(), say: "Ready outline".into(), state: State::Outline, ..Default::default() },
                        Para { id: "p2".into(), say: "Has open thread".into(), state: State::Outline, ..Default::default() },
                        Para { id: "p3".into(), say: "Already written".into(), text: "Done text.".into(), state: State::Text, ..Default::default() },
                        Para { id: "p4".into(), say: "Busy para".into(), state: State::Outline, busy: Some("fill".into()), ..Default::default() },
                        Para { id: "p5".into(), say: "Pending para".into(), state: State::Outline, pending: vec!["P1".into()], ..Default::default() },
                        Para { id: "p6".into(), say: "".into(), points: vec![], state: State::Outline, ..Default::default() },
                        Para { id: "p7".into(), say: "Closed thread ready".into(), points: vec![Point { text: "pt".into(), from: Some("q2".into()), ..Default::default() }], state: State::Points, ..Default::default() },
                        Para { id: "p8".into(), say: "Answered filling".into(), state: State::Outline, ..Default::default() },
                    ],
                    ..Default::default()
                },
                Block {
                    id: "b2".into(),
                    title: "B2".into(),
                    paras: vec![
                        Para { id: "p9".into(), say: "Block has open thread".into(), state: State::Outline, ..Default::default() },
                    ],
                    ..Default::default()
                },
            ],
        });
        sk.threads.push(Thread { id: "q1".into(), anchor: "p2".into(), kind: "missing".into(), status: "open".into(), question: "?".into(), ..Default::default() });
        sk.threads.push(Thread { id: "q2".into(), anchor: "p7".into(), kind: "missing".into(), status: "done".into(), question: "?".into(), ..Default::default() });
        sk.threads.push(Thread { id: "q3".into(), anchor: "p8".into(), kind: "missing".into(), status: "answered".into(), question: "?".into(), ..Default::default() });
        sk.threads.push(Thread { id: "q4".into(), anchor: "b2".into(), kind: "choice".into(), status: "open".into(), question: "?".into(), ..Default::default() });

        assert_eq!(pregen_ready_ids(&sk), vec!["p1".to_string(), "p7".to_string()]);
    }
}
