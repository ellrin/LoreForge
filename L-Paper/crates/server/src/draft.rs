//! 討論草稿 routes: `/api/papers/{name}/draft/...`.
//!
//! The session is plain JSON in the paper folder (pc_core::draft::session).
//! Model calls run without holding the lock; the session is re-read after the
//! call and the result applied to the fresh copy, so a slow model never
//! blocks the window or loses an edit made meanwhile.
//!
//! Each step runs on Claude when it is available and on the local model
//! otherwise ([`engine`]); the engine that ran is kept in the session and
//! shown next to the step.

pub(crate) mod autofloats;
mod deferred;
pub(crate) mod metrics;
mod table_layouts;
pub(crate) mod table_loop;
pub(crate) mod engine;
pub(crate) mod frontmatter;
pub(crate) mod topaper;
mod abstract_context;

use super::*;
use pc_core::draft::candidates::{self as ca, Prep};
use pc_core::draft::discuss as dz;
use pc_core::draft::lens::Lens;
use pc_core::draft::pending::{self as pd, Direction, PendingStatus};
use pc_core::draft::material::{self, Material};
use pc_core::draft::prompts as dp;
use pc_core::draft::revise::{self as rv, Revision, RevisionStatus};
use pc_core::draft::session::{self as ds, Phase, Session, Who};
use pc_core::draft::skeleton::project::reading;
use pc_core::draft::style_text;
use pc_core::draft::venue;

/// Serialises read-modify-write of draft sessions.
pub(crate) static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());


/// The scripted mock's log, for tests: debug builds only, and only with `PAPERCOMPOSER_LLM_MOCK`.
#[cfg(debug_assertions)]
async fn mock_asked(State(s): State<Shared>) -> Resp {
    match &s.llm.mock {
        Some(m) => Json(m.asked.lock().map(|a| a.clone()).unwrap_or_default()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub fn routes() -> Router<Shared> {
    let r = Router::new();
    #[cfg(debug_assertions)]
    let r = r.route("/api/draft/mock-asked", get(mock_asked));
    r.route("/api/draft/record-schema", get(|| async { Json(dp::record_schema()) }))
        .route("/api/papers/{name}/draft", get(get_draft))
        .route("/api/papers/{name}/draft/topic", put(put_topic))
        // the framework's 2 MB default turned away a record with figures in it: the same ceiling as a record read from a path
        .route("/api/papers/{name}/draft/records", post(upload_record).layer(axum::extract::DefaultBodyLimit::max(RECORD_MAX_BYTES as usize)))
        .route("/api/papers/{name}/draft/records/text", post(record_from_text))
        .route("/api/papers/{name}/draft/records/{file}", axum::routing::delete(delete_record))
        .route("/api/papers/{name}/draft/record", post(run_record))
        .route("/api/papers/{name}/draft/decision", post(decision::decide))
        .route("/api/papers/{name}/draft/local-preview", post(decision::preview))
        .route("/api/papers/{name}/draft/experiments", put(put_experiments))
        .route("/api/papers/{name}/draft/plan", post(run_plan).put(put_plan))
        .route("/api/papers/{name}/draft/turn", post(run_turn))
        .route("/api/papers/{name}/draft/confirm", post(confirm_record))
        .route("/api/papers/{name}/draft/prefetch", post(prefetch))
        .route("/api/papers/{name}/draft/round/answer", post(round_answer))
        .route("/api/papers/{name}/draft/round/skip", post(round_skip))
        .route("/api/papers/{name}/draft/round/check", post(round_check))
        .route("/api/papers/{name}/draft/group/{id}", post(group_action))
        .route("/api/papers/{name}/draft/items/{id}/exclude", post(exclude_item))
        .route("/api/papers/{name}/draft/figures", post(run_figures).put(put_figures))
        .route("/api/papers/{name}/draft/notes", put(put_notes))
        .route("/api/papers/{name}/draft/notes/keep", post(keep_notes))
        .route("/api/papers/{name}/draft/discuss", post(discuss_open))
        .route("/api/papers/{name}/draft/discuss/{id}", post(discuss_say))
        .route("/api/papers/{name}/draft/discuss/{id}/answer", post(discuss_answer))
        .route("/api/papers/{name}/draft/discuss/{id}/close", post(discuss_close))
        .route("/api/papers/{name}/draft/claims", post(run_claims).put(put_claims))
        .route("/api/papers/{name}/draft/review", post(run_review).put(put_review))
        .route("/api/papers/{name}/draft/outline", post(run_outline).put(put_outline))
        .route("/api/papers/{name}/draft/compose", post(run_compose))
        .route("/api/papers/{name}/draft/compose-all", post(run_compose_all))
        .route("/api/papers/{name}/draft/insert", post(insert_drafts))
        .route("/api/papers/{name}/draft/audit", post(run_audit).put(put_audit))
        .route("/api/papers/{name}/draft/audit/apply", post(audit_apply))
        .route("/api/papers/{name}/draft/audit/{id}/ask", post(audit_ask))
        .route("/api/papers/{name}/draft/phase", put(put_phase))
        .route("/api/papers/{name}/draft/cancel", post(cancel_draft))
        .route("/api/papers/{name}/draft/restart", post(restart))
        .route("/api/papers/{name}/draft/rewind", post(rewind))
        .route("/api/papers/{name}/draft/templates", get(template_choices))
        .route("/api/papers/{name}/draft/template", put(put_template))
        .route("/api/papers/{name}/draft/floats", post(add_floats))
        .route("/api/papers/{name}/draft/tables/{id}/insert", post(insert_table))
        .route("/api/papers/{name}/draft/frontmatter", post(run_frontmatter))
        .route("/api/papers/{name}/draft/materialize-floats", post(autofloats::materialize_floats_route))
        .route("/api/papers/{name}/draft/revisions", post(new_revision))
        .route("/api/papers/{name}/draft/notation/register", post(register_symbols))
        .route("/api/papers/{name}/draft/revisions/{id}/plan", post(plan_revision))
        .route("/api/papers/{name}/draft/revisions/{id}/changes/{cid}", post(decide_change))
        .route("/api/papers/{name}/draft/revisions/{id}/status", post(revision_status))
        .route("/api/papers/{name}/draft/pending", get(pending_list).put(put_pending))
        .route("/api/papers/{name}/draft/pending/{id}/fill", post(fill_pending))
        .merge(skeleton::routes())
        .merge(card::routes())
}

type Resp = axum::response::Response;

fn cancel_key(draft_dir: &Path) -> String {
    draft_dir.display().to_string()
}

pub(crate) fn cancel_rx(s: &Shared, draft_dir: &Path) -> tokio::sync::watch::Receiver<bool> {
    let key = cancel_key(draft_dir);
    let mut map = s.cancel_tokens.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tx) = map.get(&key)
        && !*tx.borrow()
    {
        return tx.subscribe();
    }
    let (tx, rx) = tokio::sync::watch::channel(false);
    map.insert(key, tx);
    rx
}

pub(crate) fn trigger_cancel(s: &Shared, draft_dir: &Path) {
    let key = cancel_key(draft_dir);
    let tx = {
        let mut map = s.cancel_tokens.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(&key)
    };
    if let Some(tx) = tx {
        let _ = tx.send(true);
    }
}

pub(crate) async fn wait_cancel(rx: &mut tokio::sync::watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() {
            return;
        }
        if rx.changed().await.is_err() {
            if *rx.borrow() {
                return;
            }
            std::future::pending::<()>().await;
        }
    }
}

/// Cancel any active draft/skeleton background or long-running tasks for this paper, clear
/// `busy` / `running` flags in `session.json` / `skeleton`, and return `{ "cancelled": true }`.
pub(crate) async fn cancel_draft(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = match ctx_scoped(&s, &name, q.chapter.as_deref()).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    trigger_cancel(&s, &c.draft_dir);
    let _g = LOCK.lock().await;
    if let Ok(mut sess) = load(&c.draft_dir) {
        let mut changed = false;
        if let Some(f) = sess.figures.as_mut().filter(|f| f.running) {
            f.running = false;
            changed = true;
        }
        if let Some(r) = sess.record_card.as_mut().filter(|r| r.running) {
            r.running = false;
            changed = true;
        }
        for g in &mut sess.groups {
            if g.prep == Some(Prep::Running) {
                let some = sess.items.iter().any(|i| i.group == g.id && i.candidates_tried);
                g.prep = Some(if some { Prep::Done } else { Prep::Failed });
                changed = true;
            }
        }
        if let Some(k) = sess.skeleton.as_mut() {
            let mut sk_changed = false;
            if k.job.as_ref().is_some_and(|j| j.error.is_empty()) {
                k.job = None;
                sk_changed = true;
            }
            for p in k.paras_mut() {
                if p.busy.is_some() {
                    p.busy = None;
                    sk_changed = true;
                }
            }
            for t in &mut k.threads {
                if t.status == "answered" {
                    t.status = "done".into();
                    if t.conclusion.trim().is_empty() {
                        t.conclusion = t
                            .messages
                            .iter()
                            .filter(|m| m.who == "me")
                            .map(|m| m.text.clone())
                            .collect::<Vec<_>>()
                            .join("。")
                            .lines()
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string();
                    }
                    sk_changed = true;
                }
            }
            if sk_changed {
                k.rev += 1;
                changed = true;
            }
        }
        if changed {
            let _ = save(&c.draft_dir, &sess);
        }
    }
    Json(serde_json::json!({ "cancelled": true })).into_response()
}

#[derive(Deserialize, Default)]
struct ModelBody {
    #[serde(default)]
    model: Option<String>,
}

#[derive(Deserialize, Default)]
pub(crate) struct ChapterQuery {
    #[serde(default)]
    chapter: Option<String>,
}

#[derive(Clone)]
struct Ctx {
    /// Paper or book root folder (`main.tex`, `paper.toml`, `notation.json`, `book/outline.json`, `chapters/`).
    dir: PathBuf,
    /// Scope-aware draft directory (`<app_dir>/draft` or `<app_dir>/draft/chapters/<cid>`).
    draft_dir: PathBuf,
    scope: ds::DraftScope,
    ws: PathBuf,
    key_value: String,
}

async fn ctx(s: &Shared, name: &str) -> Result<Ctx, Resp> {
    ctx_scoped(s, name, None).await
}

async fn ctx_scoped(s: &Shared, name: &str, chapter: Option<&str>) -> Result<Ctx, Resp> {
    let dir = paper_dir(s, name).await?;
    let ws = s.loaded.read().await.workspace.clone().ok_or_else(|| bad("no workspace"))?;
    let scope = ds::DraftScope::from_chapter(chapter).map_err(|e| bad(&e))?;
    let draft_dir = scope.dir(&dir);
    let mut key_value = meta::read_meta(&dir).key_value;
    if let ds::DraftScope::Chapter(cid) = &scope {
        if let Ok(Some(outline)) = pc_core::book_outline::load(&dir) {
            if key_value.trim().is_empty() && !outline.key_value.trim().is_empty() {
                key_value = outline.key_value.clone();
            }
            if let Some(ch) = outline.chapters.iter().find(|c| c.id == *cid) {
                if key_value.trim().is_empty() && !ch.goal.trim().is_empty() {
                    key_value = ch.goal.clone();
                }
            }
        }
    }
    Ok(Ctx { dir, draft_dir, scope, ws, key_value })
}

/// Resolve the [`DocProfile`] for `c`: research paper by default, or `BookChapter`
/// when scoped to a chapter (`?chapter=<cid>`).
fn doc_profile(c: &Ctx) -> pc_core::draft::skeleton::plan::DocProfile {
    use pc_core::draft::skeleton::plan::DocProfile;
    let ds::DraftScope::Chapter(cid) = &c.scope else {
        return DocProfile::ResearchPaper;
    };
    if let Ok(Some(outline)) = pc_core::book_outline::load(&c.dir) {
        let mut prior = Vec::new();
        for ch in &outline.chapters {
            if ch.id == *cid {
                return DocProfile::BookChapter {
                    book_title: outline.title.clone(),
                    book_premise: if outline.premise.trim().is_empty() { outline.key_value.clone() } else { outline.premise.clone() },
                    chapter_id: ch.id.clone(),
                    chapter_title: ch.title.clone(),
                    chapter_goal: ch.goal.clone(),
                    prior_chapters: prior,
                    target_file: ch.file.clone(),
                };
            }
            prior.push((ch.title.clone(), ch.goal.clone()));
        }
        return DocProfile::BookChapter {
            book_title: outline.title,
            book_premise: outline.premise,
            chapter_id: cid.clone(),
            chapter_title: cid.clone(),
            chapter_goal: String::new(),
            prior_chapters: prior,
            target_file: format!("chapters/{cid}.tex"),
        };
    }
    DocProfile::BookChapter {
        book_title: c.dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        book_premise: c.key_value.clone(),
        chapter_id: cid.clone(),
        chapter_title: cid.clone(),
        chapter_goal: String::new(),
        prior_chapters: vec![],
        target_file: format!("chapters/{cid}.tex"),
    }
}

/// Metadata about the active chapter (for the draft UI header), if scoped to one.
fn chapter_info(c: &Ctx) -> Option<serde_json::Value> {
    let ds::DraftScope::Chapter(cid) = &c.scope else {
        return None;
    };
    if let Ok(Some(outline)) = pc_core::book_outline::load(&c.dir) {
        if let Some((idx, ch)) = outline.chapters.iter().enumerate().find(|(_, ch)| ch.id == *cid) {
            return Some(serde_json::json!({
                "id": ch.id,
                "index": idx + 1,
                "title": ch.title,
                "file": ch.file,
                "goal": ch.goal,
                "status": ch.status,
                "book_title": outline.title,
            }));
        }
    }
    Some(serde_json::json!({
        "id": cid,
        "index": 1,
        "title": cid,
        "file": format!("chapters/{cid}.tex"),
        "goal": "",
        "status": "outline",
        "book_title": "",
    }))
}

/// The paper's tables, figures and references, and the same as prompt text.
/// …plus the author's notation registry and its rules, so every step writes
/// with the registered macros and labels.
fn material_of(c: &Ctx) -> (Material, String) {
    let m = material::load(&c.ws, &c.dir);
    let text = material::describe(&m) + &crate::notation::describe(&crate::notation::load(&c.ws, &c.dir), crate::notation::ref_words(&c.ws, &c.dir).as_ref());
    (m, text)
}

fn ref_keys(m: &Material) -> Vec<String> {
    m.refs.iter().filter(|r| r.is_citable()).map(|r| r.key.clone()).collect()
}

fn load(draft_dir: &Path) -> Result<Session, Resp> {
    let mut s = Session::load_in(draft_dir).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e).into_response())?;
    settle_stale_prep(draft_dir, &mut s);
    // a figure plan cut short (the app quit) is not running any more
    if let Some(f) = s.figures.as_mut().filter(|f| f.running) {
        let live = FIGURING.lock().map(|v| v.contains(&draft_dir.display().to_string())).unwrap_or(true);
        if !live {
            f.running = false;
            f.failed = "上次沒有做完（App 關掉了）".into();
        }
    }
    card::settle(draft_dir, &mut s);
    autofloats::review_plots(&mut s);
    Ok(s)
}

fn save(draft_dir: &Path, sess: &Session) -> Result<(), Resp> {
    sess.save_in(draft_dir).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e).into_response())
}

/// The session's lens: its own choice, else `mine` / the first lens in the
/// workspace, else the built-in one.
fn lens_for(ws: &Path, sess: &Session) -> Result<Lens, Resp> {
    let avail = Lens::available(ws);
    let name = if !sess.lens.is_empty() {
        sess.lens.clone()
    } else if avail.iter().any(|n| n == "mine") {
        "mine".into()
    } else {
        avail.first().cloned().unwrap_or_else(|| "default".into())
    };
    Lens::load(ws, &name).map_err(|e| bad(&e))
}

/// Everything the window shows.
fn view(c: &Ctx, sess: &Session) -> Result<Resp, Resp> {
    view_with(c, sess, vec![])
}

/// [`view`] with what went wrong on the way (`warnings`, only when there is something to say).
fn view_with(c: &Ctx, sess: &Session, warnings: Vec<String>) -> Result<Resp, Resp> {
    let lens = lens_for(&c.ws, sess)?;
    let states: Vec<_> = sess.groups.iter().map(|g| sess.group_state(&lens, &g.id)).collect();
    let mut shown = serde_json::json!({
        "key_value": c.key_value,
        "local_models_only": std::env::var_os("PAPERCOMPOSER_LOCAL_MODELS_ONLY").is_some(),
        "chapter": c.scope.chapter_id(),
        "chapter_info": chapter_info(c),
        // the journal template (step 1 picks it; 期刊寫法 and the requirements follow it)
        "journal": meta::read_meta(&c.dir).journal,
        "session": sess,
        "turns": ds::read_turns_in(&c.draft_dir),
        "lens": {
            "name": lens.name,
            "available": Lens::available(&c.ws),
            "scale": lens.scale,
            "modes": lens.modes,
            "flags": lens.flags,
            "max_turns": lens.stop.max_turns_per_group,
        },
        "states": states,
        // the record's answers each group shows for 對／不對 before its first question
        "to_confirm": sess.groups.iter().map(|g| (g.id.clone(), to_confirm(sess, &g.id))).filter(|(_, v)| !v.is_empty()).collect::<std::collections::BTreeMap<_, _>>(),
        // 規劃題組 started after 整理 is still running
        "planning": planning(&c.draft_dir),
        "has_style": !style_text(&c.ws).trim().is_empty(),
        // 待補清單: the paper's marks (and the draft's, before it is copied in)
        "metric_plan": if c.scope.chapter_id().is_none() { metrics::plan(&c.ws, meta::read_meta(&c.dir).journal.as_deref(), sess) } else { vec![] },
        "pending_report": pending_report(c, sess),
        "material": material::load(&c.ws, &c.dir),
        // 圖表規劃's stand-ins already in the paper (the plan offers 用流程圖做／用繪圖做 on them)
        "stand_ins": pc_core::draft::figures::stand_ins(&c.dir),
    });
    if !warnings.is_empty() {
        shown["warnings"] = serde_json::json!(warnings);
    }
    Ok(Json(shown).into_response())
}

fn pending_report(c: &Ctx, sess: &Session) -> Vec<pd::ReportEntry> {
    let mut all = pd::locate(&c.dir);
    // the session's draft counts only until it is in the paper, and never once filled
    let in_paper: std::collections::BTreeSet<String> = all.iter().map(|p| p.id.clone()).collect();
    let filled = |id: &str| sess.pending.iter().any(|p| p.id == id && p.status == PendingStatus::Filled);
    all.extend(pd::draft_places(sess).into_iter().filter(|p| !in_paper.contains(&p.id) && !filled(&p.id)));
    pd::report_from(&all, sess)
}

// ── 預想選項 (in the background, never inside a turn) ───────

/// Groups whose candidates a task of this process is preparing now. A group
/// saved as `running` that is not here was cut off (the app quit): it shows
/// as failed, with 重試.
static PREPARING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn prep_key(dir: &Path, group: &str) -> String {
    format!("{}#{group}", dir.display())
}

fn settle_stale_prep(dir: &Path, sess: &mut Session) {
    let live = PREPARING.lock().map(|v| v.clone()).unwrap_or_default();
    let items = sess.items.clone();
    for g in &mut sess.groups {
        if g.prep == Some(Prep::Running) && !live.contains(&prep_key(dir, &g.id)) {
            // cut short (the app quit): the items that got their options keep them
            let some = items.iter().any(|i| i.group == g.id && i.candidates_tried);
            g.prep = Some(if some { Prep::Done } else { Prep::Failed });
        }
    }
}

/// Mark the groups whose items want candidates as being prepared; returns them.
fn mark_prep(sess: &mut Session, lens: &Lens, groups: &[String]) -> Vec<String> {
    let mut out = vec![];
    for g in groups {
        if sess.group(g).is_some_and(|x| x.prep == Some(Prep::Running)) || ca::targets(sess, lens, std::slice::from_ref(g)).is_empty() {
            continue;
        }
        if let Some(x) = sess.group_mut(g) {
            x.prep = Some(Prep::Running);
            out.push(g.clone());
        }
    }
    out
}

/// One batched candidates call for `groups` (already marked by [`mark_prep`],
/// the session saved), on a task of its own: the caller's reply never waits on it.
fn spawn_candidates(s: &Shared, c: &Ctx, groups: Vec<String>) {
    if groups.is_empty() {
        return;
    }
    let s2 = s.clone();
    let c = own(c);
    let keys: Vec<String> = groups.iter().map(|g| prep_key(&c.draft_dir, g)).collect();
    if let Ok(mut v) = PREPARING.lock() {
        v.extend(keys.iter().cloned());
    }
    let mut cancel = cancel_rx(s, &c.draft_dir);
    tokio::spawn(async move {
        // the items, in pieces of ca::BATCH (a long plan never outgrows one reply); each piece is
        // kept as it lands, a failed piece marks its items tried (重試 asks again)
        let ready = async {
            let sess = Session::load_in(&c.draft_dir)?;
            let lens = lens_for(&c.ws, &sess).map_err(|_| "lens".to_string())?;
            let ids: Vec<String> = ca::targets(&sess, &lens, &groups).iter().map(|i| i.id.clone()).collect();
            let record = ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX);
            let (_, mtext) = material_of(&c);
            let mtext = mtext + &topaper::venue_of(&c).emphasis();
            Ok::<_, String>((sess, lens, ids, record, mtext))
        }
        .await;
        let mut ok = ready.is_ok();
        if let Ok((sess, lens, ids, record, mtext)) = ready {
            // group by group in plan order: the first groups are ready while the later ones wait
            let order = |id: &String| sess.items.iter().find(|i| &i.id == id).and_then(|i| groups.iter().position(|g| *g == i.group)).unwrap_or(usize::MAX);
            let mut ids = ids;
            ids.sort_by_key(order);
            let mut done_ids: Vec<String> = Vec::new();
            // three pieces at a time (one Opus reply takes minutes); results land in plan order
            use futures_util::StreamExt;
            let first: Vec<String> = ids.iter().take_while(|id| order(id) == ids.first().map(order).unwrap_or(0)).take(ca::BATCH).cloned().collect();
            let mut pieces: Vec<Vec<String>> = vec![first.clone()];
            pieces.extend(ids[first.len()..].chunks(ca::BATCH).map(|p| p.to_vec()));
            pieces.retain(|p| !p.is_empty());
            let (sess_r, lens_r, rec_r, mt_r, kv_r, s_r) = (&sess, &lens, &record, &mtext, &c.key_value, &s2);
            let mut results = futures_util::stream::iter(pieces.into_iter().map(|piece| async move {
                let items: Vec<&ds::Item> = sess_r.items.iter().filter(|i| piece.contains(&i.id)).collect();
                let res = engine::candidates(&engines(s_r), kv_r, sess_r, lens_r, &items, rec_r, mt_r).await;
                (piece, res)
            }))
            // Speed: options are prepared before the author reaches the item, three pieces at once, first batch first.
            .buffered(3);
            while let Some((piece, res)) = tokio::select! {
                _ = wait_cancel(&mut cancel) => {
                    ok = false;
                    None
                }
                item = results.next() => item,
            } {
                let piece = piece.as_slice();
                let _g = LOCK.lock().await;
                let Ok(mut now) = Session::load_in(&c.draft_dir) else { break };
                match &res {
                    Ok((checked, _)) => {
                        ca::apply(&mut now, piece, checked);
                    }
                    Err(e) => {
                        eprintln!("預想選項: {e}");
                        ca::mark_tried(&mut now, piece);
                        ok = false;
                    }
                }
                // a group whose items all had their turn is ready now (the window looks every 3 s)
                done_ids.extend(piece.iter().cloned());
                if res.is_ok() {
                    for g in &groups {
                        let mine: Vec<&String> = ids.iter().filter(|id| sess.items.iter().any(|i| &i.id == *id && i.group == *g)).collect();
                        if mine.iter().all(|id| done_ids.contains(id)) {
                            if let Some(x) = now.group_mut(g) {
                                if x.prep == Some(Prep::Running) {
                                    x.prep = Some(Prep::Done);
                                }
                            }
                        }
                    }
                }
                let _ = now.save_in(&c.draft_dir);
                // the group the author is on: its next turn asked ahead with the options it now has
                if let Some(cur) = now.current_group().map(|g| g.id.clone()).filter(|g| piece.iter().any(|id| now.items.iter().any(|i| &i.id == id && &i.group == g))) {
                    speculate(s_r, &c, &cur);
                }
            }
        }
        let _g = LOCK.lock().await;
        if let Ok(mut v) = PREPARING.lock() {
            v.retain(|k| !keys.contains(k));
        }
        let Ok(mut sess) = Session::load_in(&c.draft_dir) else { return };
        for g in &groups {
            if let Some(x) = sess.group_mut(g) {
                x.prep = Some(if ok { Prep::Done } else { Prep::Failed });
            }
        }
        let _ = sess.save_in(&c.draft_dir);
    });
}

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(r) => return r,
        }
    };
}

pub(crate) mod card;

async fn get_draft(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let sess = tri!(load(&c.draft_dir));
    tri!(view(&c, &sess))
}

/// The app's engines for the draft steps, with the task table as it is now
/// (the user's tasks.toml included).
/// The engines in a fixed order (the wizard's engine choice first, then the
/// local model): what a step that used to be Claude-only tries.
struct Ordered<'a> {
    inner: engine::Live<'a>,
    order: Vec<String>,
}

#[async_trait::async_trait]
impl engine::Engines for Ordered<'_> {
    fn candidates(&self, _task: &str, _picked: Option<&str>) -> Vec<String> {
        self.order.clone()
    }
    async fn complete(&self, task: &str, model_ref: &str, prompt: &Prompt, extra: Option<&str>, schema: serde_json::Value) -> Result<String, String> {
        self.inner.complete(task, model_ref, prompt, extra, schema).await
    }
    async fn local_context(&self, task: &str) -> Option<u32> {
        self.inner.local_context(task).await
    }
}

/// One structured step for the wizard and the reference search: Claude on
/// the chosen route first (subscription or API), then the local model when
/// Claude is not available or gives nothing usable. Choosing 本機 asks the
/// local model only. A small local model gets the prompt fitted to its
/// context and its reply repaired (see `engine::ask`).
pub(crate) async fn claude_then_local<T>(s: &Shared, task: &str, choice: EngineChoice, prompt: &Prompt, schema: &serde_json::Value, parse: impl Fn(&str) -> Result<T, String>) -> Result<T, String> {
    let order = match choice {
        EngineChoice::Local => vec!["local:current".to_string()],
        c => vec![c.model_ref(), "local:current".to_string()],
    };
    let e = Ordered { inner: engines(s), order };
    let mut at = engine::Attempts::new(&e, task, None);
    while let Some(c) = at.next(&e).await {
        match engine::ask(&e, task, &c, prompt, schema, &parse).await {
            Ok(v) => return Ok(v),
            Err(f) => at.failed(&c, f),
        }
    }
    Err(at.error())
}

fn engines(s: &Shared) -> engine::Live<'_> {
    let user = config_path().map(|p| p.with_file_name("tasks.toml"));
    let table = Llm::task_table(user.as_deref()).or_else(|_| Llm::task_table(None)).unwrap_or_default();
    engine::Live { llm: &s.llm, table }
}

// ── Step 1 ──────────────────────────────────────────────

#[derive(Deserialize)]
struct TopicBody {
    /// The paper's key value: asked here, kept in paper.toml.
    #[serde(default)]
    key_value: Option<String>,
    #[serde(default)]
    reader_accepts: String,
    #[serde(default)]
    twist: String,
    #[serde(default)]
    lens: Option<String>,
}

async fn put_topic(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<TopicBody>) -> Resp {
    let mut c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    if let Some(kv) = &b.key_value {
        let kv = match meta::check_key_value(kv) {
            Ok(k) => k,
            Err(e) => return bad(&e),
        };
        let mut m = meta::read_meta(&c.dir);
        if m.key_value != kv {
            m.key_value = kv.clone();
            if let Err(e) = meta::write_meta(&c.dir, &m) {
                return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
            }
        }
        c.key_value = kv;
    }
    if c.key_value.trim().is_empty() && c.scope.chapter_id().is_none() {
        return bad("請填寫 Key value：這篇論文通篇要強調的一件事");
    }
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    sess.hook = ds::Hook { reader_accepts: b.reader_accepts.trim().into(), twist: b.twist.trim().into() };
    if let Some(l) = b.lens.filter(|l| paper::safe_name(l)) {
        sess.lens = l;
    }
    if sess.phase < Phase::Record {
        sess.phase = Phase::Record;
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct PhaseBody {
    phase: Phase,
}

async fn put_phase(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<PhaseBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    sess.phase = b.phase;
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

// ── 重來 ────────────────────────────────────────────────

/// 重新開始: the whole draft/ folder goes to draft/archive/<time>/.
async fn restart(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    if let Err(e) = ds::restart_in(&c.draft_dir) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
    }
    let sess = tri!(load(&c.draft_dir));
    tri!(view(&c, &sess))
}

/// 從這步重來: back to a step; later steps' results are cleared (a copy
/// of the session goes to draft/archive/ first).
async fn rewind(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<PhaseBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    match ds::rewind_in(&c.draft_dir, b.phase) {
        Ok(sess) => tri!(view(&c, &sess)),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

// ── Step 2 ──────────────────────────────────────────────

#[derive(Deserialize)]
struct RecordQuery {
    file: String,
    #[serde(default)]
    chapter: Option<String>,
}

/// A record file's bytes as stored: text as it is, a PDF as its text; formats to convert first are refused.
fn record_bytes(name: &str, body: &[u8]) -> Result<(String, Vec<u8>), String> {
    if body.is_empty() {
        return Err("檔案是空的".into());
    }
    let lower = name.to_lowercase();
    if lower.ends_with(".pdf") {
        match pdf_extract::extract_text_from_mem(body) {
            Ok(t) if !t.trim().is_empty() => Ok((format!("{}.txt", name.trim_end_matches(".pdf").trim_end_matches(".PDF")), t.into_bytes())),
            _ => Err("讀不到這份 PDF 的文字（可能是掃描檔）".into()),
        }
    } else if [".xlsx", ".xls", ".docx", ".doc", ".pptx", ".numbers", ".pages"].iter().any(|e| lower.ends_with(e)) {
        Err("請另存成 CSV、Markdown 或純文字再上傳（試算表：檔案 → 下載 → CSV）".into())
    } else if std::str::from_utf8(body).is_err() {
        Err("只接受文字檔（.md .txt .csv .tsv .json .log）或 PDF".into())
    } else {
        Ok((name.to_string(), body.to_vec()))
    }
}

/// Store record files (already converted) in the session.
async fn store_records(c: &Ctx, files: Vec<(String, Vec<u8>)>) -> Resp {
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    for (file, data) in files {
        let rec = match ds::save_record_in(&c.draft_dir, &file, &data) {
            Ok(r) => r,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        };
        sess.records.retain(|r| r.file != rec.file);
        sess.records.push(rec);
    }
    if sess.phase < Phase::Record {
        sess.phase = Phase::Record;
    }
    // a new or changed record file: the card is to be confirmed again
    card::settle(&c.draft_dir, &mut sess);
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct RecordText {
    text: String,
}

/// A record the author typed or pasted: stored as `手寫紀錄-<time>.md`.
async fn record_from_text(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<RecordText>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    if b.text.trim().is_empty() {
        return bad("沒有內容");
    }
    let stamp: String = lore_polish::log::now().chars().take(19).filter(|c| c.is_ascii_digit() || *c == 'T').collect::<String>().replace('T', "-");
    let file = format!("手寫紀錄-{stamp}.md");
    store_records(&c, vec![(file, b.text.into_bytes())]).await
}

/// Text records are stored as they are; a PDF is stored as its text.
async fn upload_record(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<RecordQuery>, body: axum::body::Bytes) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    match record_bytes(&q.file, &body) {
        Ok(f) => store_records(&c, vec![f]).await,
        Err(e) => bad(&e),
    }
}

/// Largest record file read from a path.
const RECORD_MAX_BYTES: u64 = 20 * 1024 * 1024;

/// A typed or pasted path (`~/…`, quoted, `file://…`) as a path inside the home folder.
pub(crate) fn record_path(raw: &str, home: &Path) -> Result<PathBuf, String> {
    let mut s = raw.trim().trim_matches(|c| c == '"' || c == '\'' ).trim().to_string();
    if let Some(rest) = s.strip_prefix("file://") {
        s = percent_decode(rest);
    }
    let s = s.replace("\\ ", " ");
    let p = if s == "~" { home.to_path_buf() } else if let Some(r) = s.strip_prefix("~/") { home.join(r) } else { PathBuf::from(&s) };
    if !p.is_absolute() {
        return Err("請貼完整路徑（/Users/… 或 ~/…）".into());
    }
    let real = p.canonicalize().map_err(|_| format!("找不到：{s}"))?;
    let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    if !real.starts_with(&home) {
        return Err("只讀家目錄底下的檔案".into());
    }
    Ok(real)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The record files at a path: the file itself, or a folder's files (not its subfolders),
/// with the ones that cannot be records listed by name and reason.
fn record_files_at(p: &Path) -> Result<(Vec<(String, Vec<u8>)>, Vec<String>), String> {
    let paths: Vec<PathBuf> = if p.is_dir() {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).filter(|x| x.is_file() && !x.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'))).collect();
        v.sort();
        v
    } else {
        vec![p.to_path_buf()]
    };
    let (mut ok, mut skipped) = (vec![], vec![]);
    for f in paths {
        let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        // any name: save_record turns it into a safe one
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len > RECORD_MAX_BYTES {
            skipped.push(format!("{name}：超過 20 MB"));
            continue;
        }
        match std::fs::read(&f).map_err(|e| e.to_string()).and_then(|b| record_bytes(&name, &b)) {
            Ok(x) => ok.push(x),
            Err(e) => skipped.push(format!("{name}：{e}")),
        }
    }
    Ok((ok, skipped))
}

/// 搜尋檔案 (L-Echo, `lore_shell::findfile`): a file the author chose for 實驗紀錄 becomes a
/// record of paper `name`. Only inside `home`; a folder gives its files. `Ok` = what L-Echo says.
pub(crate) async fn record_picked(s: &Shared, name: &str, path: &Path, home: &Path) -> Result<String, String> {
    let c = ctx(s, name).await.map_err(|_| "找不到這篇論文".to_string())?;
    let p = record_path(&path.to_string_lossy(), home)?;
    let (files, skipped) = record_files_at(&p)?;
    if files.is_empty() {
        return Err(if skipped.is_empty() { "這裡沒有檔案".to_string() } else { format!("不能用：{}", skipped.join("；")) });
    }
    let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    let r = store_records(&c, files).await;
    if !r.status().is_success() {
        let b = axum::body::to_bytes(r.into_body(), 64 * 1024).await.unwrap_or_default();
        return Err(String::from_utf8_lossy(&b).trim().to_string());
    }
    Ok(if skipped.is_empty() { names.join("、") } else { format!("{}（略過 {} 個）", names.join("、"), skipped.len()) })
}

/// Collect readable record files from `path`: a single file, top-level files of a folder,
/// or (when top-level has no files) one level of non-hidden subfolders, capped at 32 files.
fn record_files_for_dispatch(p: &Path) -> Result<(Vec<(String, Vec<u8>)>, Vec<String>), String> {
    let (ok, skipped) = record_files_at(p)?;
    if !ok.is_empty() || !p.is_dir() {
        return Ok((ok, skipped));
    }
    let mut subdirs: Vec<PathBuf> = std::fs::read_dir(p)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|x| x.is_dir() && !x.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.')))
        .collect();
    subdirs.sort();
    let mut all_ok = Vec::new();
    let mut all_skipped = skipped;
    for dir in subdirs {
        let (sub_ok, sub_skip) = record_files_at(&dir)?;
        all_skipped.extend(sub_skip);
        for item in sub_ok {
            if all_ok.len() >= 32 {
                all_skipped.push(format!("{}：超過單次匯入上限（32 個檔案）", item.0));
                continue;
            }
            all_ok.push(item);
        }
    }
    Ok((all_ok, all_skipped))
}

/// Echo→Paper dispatch (`POST /api/papers/from-folder`): ingest record files from `path`
/// into paper `name`'s draft records reusing `store_records`. Returns `(added_files, skipped)`.
pub(crate) async fn ingest_folder_records(s: &Shared, name: &str, path: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    let c = ctx(s, name).await.map_err(|_| "找不到這篇論文".to_string())?;
    let (files, skipped) = record_files_for_dispatch(path)?;
    if files.is_empty() {
        return Ok((Vec::new(), skipped));
    }
    let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    let r = store_records(&c, files).await;
    if !r.status().is_success() {
        let b = axum::body::to_bytes(r.into_body(), 64 * 1024).await.unwrap_or_default();
        return Err(String::from_utf8_lossy(&b).trim().to_string());
    }
    Ok((names, skipped))
}

async fn delete_record(State(s): State<Shared>, AxPath((name, file)): AxPath<(String, String)>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    if !paper::safe_name(&file) {
        return bad("invalid file");
    }
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    sess.records.retain(|r| r.file != file);
    let _ = std::fs::remove_file(c.draft_dir.join(ds::RECORDS_DIR).join(&file));
    card::settle(&c.draft_dir, &mut sess);
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

async fn run_record(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<ModelBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let sess = tri!(load(&c.draft_dir));
    if sess.records.is_empty() {
        return bad("先上傳實驗記錄");
    }
    let lens = tri!(lens_for(&c.ws, &sess));
    let imported = tri!(crate::record_import::read(&c.draft_dir, &sess.records, &lens).map_err(|e| bad(&e)));
    let direct = imported.is_some();
    let (r, used) = if let Some(record) = imported {
        (record, ds::EngineUsed { label: "本機匯入".into(), note: "已驗證格式，請核對數據與原始記錄".into() })
    } else {
        let text = ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX);
        let (_, mtext) = material_of(&c);
        let mut cancel = cancel_rx(&s, &c.draft_dir);
        let eng = engines(&s);
        tokio::select! {
            _ = wait_cancel(&mut cancel) => return bad("已取消"),
            res = engine::record(&eng, &c.key_value, &lens, &text, &mtext, mref.as_deref()) => {
                tri!(res.map_err(|e| bad(&e)))
            }
        }
    };
    let _g = LOCK.lock().await;
    let input = sess.records;
    let mut sess = tri!(load(&c.draft_dir));
    if sess.records != input {
        return bad("記錄已變更，請重新整理");
    }
    sess.defer_record_jobs = direct || used.label == pc_core::draft::fallback::engine_label("local:current");
    if direct && r.tables.iter().any(|t| sess.tables.iter().any(|k| k.inserted && k.caption == t.caption)) {
        return bad("已有同名表格插入文章，請先核對並更換匯入表格的標題");
    }
    sess.engines.insert("record".into(), used);
    // Use incremental merge on re-runs so user edits and inserted tables are not wiped.
    pc_core::draft::intake::apply_record_rerun(&mut sess, r, "重新整理");
    // 待補: items follow their tables; `?` in the record becomes a pending item
    let tables = sess.tables.clone();
    pd::rebind_tables(&mut sess.pending, &tables);
    let exps = sess.experiments.clone();
    pd::rebind_experiments(&mut sess.pending, &exps);
    pd::from_record(&mut sess.pending, &exps, &tables);
    // results already filled stay in the record read again
    let filled: Vec<String> = sess.pending.iter().filter(|p| p.status == PendingStatus::Filled).map(|p| p.id.clone()).collect();
    for id in &filled {
        pd::write_back(&mut sess, id);
    }
    // the record now has a waiting result: its 修訂 is made, the conversation settles the direction
    let mut prep = vec![];
    for k in pd::arrived(&sess) {
        // the record's words go into the request, not into the paper: the values come from the author
        let line = sess.pending[k].experiment.as_ref().and_then(|e| sess.experiments.iter().find(|x| &x.id == e)).map(|e| format!("{} {} {}", e.title, e.metrics, e.result)).unwrap_or_default();
        let it = &mut sess.pending[k];
        it.status = PendingStatus::Filled;
        it.direction = Some(Direction::Unsure);
        prep.extend(open_fill(&c, &mut sess, k));
        if let Some(r) = sess.pending[k].revision.clone().and_then(|r| sess.revisions.iter_mut().find(|x| x.id == r)) {
            r.request = format!("{}。記錄：{}", r.request, line.trim());
        }
    }
    pd::sync_group(&mut sess);
    if sess.phase < Phase::Plan {
        sess.phase = Phase::Plan;
    }
    if sess.defer_record_jobs {
        for id in &prep {
            if let Some(group) = sess.group_mut(id) {
                group.prep = None;
            }
        }
    }
    tri!(save(&c.draft_dir, &sess));
    if !sess.defer_record_jobs {
        spawn_candidates(&s, &c, prep);
        if sess_figures_idle(&c) {
            spawn_figures(&s, &c);
        }
        // the task marks it only once it has the lock: say it runs now, or the window never looks again
        sess.figures.get_or_insert_with(Default::default).running = true;
    }
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct ExperimentsBody {
    #[serde(default)]
    summary: Option<String>,
    experiments: Vec<ds::Experiment>,
    timeline: Vec<ds::TimelineStep>,
}

async fn put_experiments(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<ExperimentsBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    if let Some(x) = b.summary {
        sess.record_summary = x;
    }
    sess.experiments = b.experiments;
    sess.timeline = b.timeline;
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

// ── Step 3 ──────────────────────────────────────────────

/// Papers whose plan a task of this process is making now (started when 整理 finishes: no
/// decision of the author's lies between the two, so the questions are ready sooner).
static PLANNING: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

fn planning(dir: &Path) -> bool {
    PLANNING.lock().is_ok_and(|v| v.iter().any(|d| d == dir))
}

fn own(c: &Ctx) -> Ctx {
    Ctx {
        dir: c.dir.clone(),
        draft_dir: c.draft_dir.clone(),
        scope: c.scope.clone(),
        ws: c.ws.clone(),
        key_value: c.key_value.clone(),
    }
}

/// 規劃題組 (with 圖表規劃 beside it and 預想選項 after it); the session it leaves.
async fn do_plan(s: &Shared, c: &Ctx) -> Result<Session, Resp> {
    // 圖表規劃 at the same time (its own task; the plan never waits for it)
    if sess_figures_idle(c) {
        spawn_figures(s, c);
    }
    let sess = load(&c.draft_dir)?;
    let lens = lens_for(&c.ws, &sess)?;
    let (_, mtext) = material_of(c);
    let mut cancel = cancel_rx(s, &c.draft_dir);
    let eng = engines(s);
    let style = style_text(&c.ws);
    let (groups, used) = tokio::select! {
        _ = wait_cancel(&mut cancel) => return Err(bad("已取消")),
        res = engine::plan(&eng, &c.key_value, &sess, &lens, &style, &mtext) => {
            res.map_err(|e| bad(&e))?
        }
    };
    let _g = LOCK.lock().await;
    let mut sess = load(&c.draft_dir)?;
    if sess.groups.iter().any(|g| g.turns > 0) {
        return Err(bad("已經開始對話了；要重新規劃請先在題組清單裡調整"));
    }
    sess.engines.insert("plan".into(), used);
    sess.set_plan(groups);
    pd::sync_group(&mut sess);
    if sess.phase < Phase::Interview {
        sess.phase = Phase::Interview;
    }
    // 預想選項 for every group, before the interview starts
    let all: Vec<String> = sess.groups.iter().map(|g| g.id.clone()).collect();
    let prep = mark_prep(&mut sess, &lens, &all);
    save(&c.draft_dir, &sess)?;
    spawn_candidates(s, c, prep);
    Ok(sess)
}

/// The plan on a task of its own (after 整理); the window looks again while it runs.
// kept with the rest of the replaced interview until the skeleton has been used on a real paper
#[allow(dead_code)]
fn spawn_plan(s: &Shared, c: &Ctx) {
    if let Ok(mut v) = PLANNING.lock() {
        if v.contains(&c.dir) {
            return;
        }
        v.push(c.dir.clone());
    }
    let (s2, c2) = (s.clone(), own(c));
    let mut cancel = cancel_rx(s, &c.draft_dir);
    tokio::spawn(async move {
        struct PlanDone(PathBuf);
        impl Drop for PlanDone {
            fn drop(&mut self) {
                if let Ok(mut v) = PLANNING.lock() {
                    v.retain(|d| d != &self.0);
                }
            }
        }
        let _done = PlanDone(c2.dir.clone());
        tokio::select! {
            _ = wait_cancel(&mut cancel) => {}
            res = do_plan(&s2, &c2) => {
                if let Err(e) = res {
                    eprintln!("規劃題組: {}", e.status());
                }
            }
        }
    });
}

async fn run_plan(State(s): State<Shared>, AxPath(name): AxPath<String>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    if planning(&c.dir) {
        // started after 整理: wait for it instead of asking twice
        while planning(&c.dir) {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        let sess = tri!(load(&c.draft_dir));
        return tri!(view(&c, &sess));
    }
    let sess = tri!(do_plan(&s, &c).await);
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct PlanEdit {
    /// Groups in the new order; groups left out are removed with their items.
    groups: Vec<ds::Group>,
    /// New or edited items (by id; a new item has an empty id).
    #[serde(default)]
    items: Vec<ds::Item>,
}

async fn put_plan(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<PlanEdit>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let mut groups = vec![];
    for mut g in b.groups {
        if !ds::SECTIONS.contains(&g.section.as_str()) {
            return bad("未知的章節");
        }
        if let Some(old) = sess.group(&g.id) {
            // Keep what the conversation produced; only the plan's fields change.
            let (title, purpose, section) = (g.title, g.purpose, g.section);
            g = ds::Group { title, purpose, section, ..old.clone() };
        } else {
            g.id = format!("g{}", sess.groups.len() + groups.len() + 1);
            while sess.group(&g.id).is_some() || groups.iter().any(|x: &ds::Group| x.id == g.id) {
                g.id = format!("{}x", g.id);
            }
            g.status = ds::GroupStatus::Pending;
            g.turns = 0;
        }
        groups.push(g);
    }
    let keep: Vec<String> = groups.iter().map(|g| g.id.clone()).collect();
    sess.items.retain(|i| keep.contains(&i.group));
    sess.groups = groups;
    for mut it in b.items {
        if !keep.contains(&it.group) || it.label.trim().is_empty() {
            continue;
        }
        match sess.items.iter_mut().find(|x| !it.id.is_empty() && x.id == it.id) {
            Some(x) => {
                x.label = it.label;
                x.role = it.role;
            }
            None => {
                it.id = sess.new_item_id();
                sess.items.push(it);
            }
        }
    }
    if sess.active.as_ref().is_some_and(|a| !keep.contains(a)) {
        sess.active = None;
    }
    // the 待補項目 group comes back while results wait
    pd::sync_group(&mut sess);
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

// ── Step 4 ──────────────────────────────────────────────

#[derive(Deserialize, Clone, Default)]
struct TurnBody {
    group: String,
    /// Candidates the author chose for this answer (ids of the item asked about).
    #[serde(default)]
    picked: Vec<String>,
    /// The item they belong to, when chosen from the ledger (default: the item the last question was about).
    #[serde(default)]
    item: Option<String>,
    /// None: open the group with its first question.
    #[serde(default)]
    answer: Option<String>,
    /// "haiku" | "sonnet" | "opus" | "local"; none = the task's own order.
    #[serde(default)]
    model: Option<String>,
}

pub(crate) fn model_ref(m: Option<&str>) -> Result<Option<String>, Resp> {
    match m.map(str::trim).filter(|m| !m.is_empty() && *m != "auto") {
        None => Ok(None),
        Some("local") => Ok(Some("local:current".into())),
        Some(a @ ("haiku" | "sonnet" | "opus")) => Ok(Some(format!("claude:{a}"))),
        Some(full)
            if lore_llm::shared::is_model_ref(full) =>
        {
            Ok(Some(full.to_string()))
        }
        Some(_) => Err(bad("未知的模型")),
    }
}

/// 記錄寫的對: the author's verdict on the record's answers of a group's items (`yes` 對, `no`
/// 不對), set on the items; the answer the interview gets, or None when nothing was decided.
fn apply_confirm(sess: &mut Session, group: &str, yes: &[String], no: &[String]) -> Option<String> {
    let (mut ok, mut wrong) = (vec![], vec![]);
    for it in sess.items.iter_mut().filter(|i| i.group == group && !i.excluded) {
        let Some(r) = it.from_record.as_mut().filter(|r| r.said.is_none()) else { continue };
        if yes.contains(&it.id) {
            r.said = Some(true);
            ok.push(format!("- {}：{}", it.label, r.text));
        } else if no.contains(&it.id) {
            r.said = Some(false);
            wrong.push(it.label.clone());
        }
    }
    let mut a = String::new();
    if !ok.is_empty() {
        a += &format!("記錄寫的對：\n{}", ok.join("\n"));
    }
    if !wrong.is_empty() {
        a += &format!("{}這幾項記錄寫的不對：{}", if a.is_empty() { "" } else { "\n" }, wrong.join("、"));
    }
    (!a.is_empty()).then_some(a)
}

/// Items of a group whose record answer waits for the author's 對／不對 (shown before its first question).
fn to_confirm(sess: &Session, group: &str) -> Vec<String> {
    ca::to_confirm(sess, group)
}

/// What a turn sends the model, from the session as it is. Nothing is written: a speculative turn
/// builds the same prompt, and a real turn with the same prompt takes its reply.
struct Prepared {
    prompt: Prompt,
    answer: Option<String>,
    picked: Vec<String>,
    about: String,
}

fn prepare_turn(c: &Ctx, sess: &Session, lens: &Lens, turns: &[ds::Turn], b: &TurnBody) -> Prepared {
    let (_, mut mtext) = material_of(c);
    if let Some(r) = sess.revisions.iter().find(|r| r.group == b.group) {
        match r.pending.as_deref().and_then(|p| sess.pending.iter().find(|x| x.id == p)) {
            // 回填: what came in, the author's explanation, every dependent sentence
            Some(item) => {
                let rep = pending_report(c, sess).into_iter().find(|e| e.id == item.id);
                mtext += &pd::turn_context(item, rep.as_ref());
                mtext += &rv::turn_context(r, &c.dir);
            }
            None => mtext += &rv::turn_context(r, &c.dir),
        }
    }
    // a choice among the prepared candidates: the item asked about last
    let about = b
        .item
        .clone()
        .filter(|i| sess.items.iter().any(|x| &x.id == i && x.group == b.group))
        .unwrap_or_else(|| turns.iter().rev().find(|t| t.group == b.group && t.who == Who::Ai).map(|t| t.about.clone()).unwrap_or_default());
    let answer = b.answer.as_ref().map(|a| a.trim().to_string()).filter(|a| !a.is_empty());
    let (answer, picked) = ca::resolve_answer(sess, &about, answer, b.picked.clone());
    let shown = answer.as_ref().map(|a| if picked.is_empty() { a.clone() } else { format!("{a}\n(picked {} for {about})", picked.join(", ")) });
    let prompt = dp::turn_prompt(&c.key_value, sess, lens, &b.group, turns, shown.as_deref(), &mtext);
    Prepared { prompt, answer, picked, about }
}

// ── 先準備下一題 (speculative turns) ─────────────────────

type TurnResult = Result<(dp::TurnReply, ds::EngineUsed), String>;
/// The reply, and when it was ready (to report how long after the question it was).
type SpecCell = std::sync::Arc<(tokio::sync::OnceCell<TurnResult>, std::time::Instant, std::sync::Mutex<Option<f32>>)>;
/// Replies asked ahead, by paper and prompt (the prompt holds the session state it was made from:
/// an edit in between changes it, and the real turn then asks again).
// Speed: the next question is asked ahead for each likely answer.
static SPEC: std::sync::Mutex<Vec<(PathBuf, u64, SpecCell)>> = std::sync::Mutex::new(Vec::new());
/// At most this many speculative calls at once (the options' Opus pieces run beside them).
// Speed: several of those run at once, a few so the option pieces beside them are not starved.
static SPEC_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
/// The model picker's last choice per paper (what a speculative turn runs on).
static LAST_MODEL: std::sync::Mutex<Vec<(PathBuf, Option<String>)>> = std::sync::Mutex::new(Vec::new());

fn spec_key(p: &Prompt, mref: Option<&str>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&p.system, &p.user, mref).hash(&mut h);
    h.finish()
}

fn remember_model(dir: &Path, mref: Option<&str>) {
    if let Ok(mut v) = LAST_MODEL.lock() {
        v.retain(|(d, _)| d != dir);
        v.push((dir.to_path_buf(), mref.map(str::to_string)));
    }
}

fn last_model(dir: &Path) -> Option<String> {
    LAST_MODEL.lock().ok().and_then(|v| v.iter().find(|(d, _)| d == dir).and_then(|x| x.1.clone()))
}

/// The answers the author is likely to send next in `group`, as the window shows them: each
/// candidate or option of the question (unedited), the record's answers all confirmed, or the
/// opening of a group not started; after a group that has what it needs, the next group's opening.
fn likely_answers(sess: &Session, lens: &Lens, turns: &[ds::Turn], group: &str) -> Vec<(TurnBody, bool)> {
    let Some(g) = sess.group(group) else { return vec![] };
    let open = |id: &str| -> Vec<(TurnBody, bool)> {
        let Some(x) = sess.group(id) else { return vec![] };
        if x.prep == Some(Prep::Running) || matches!(x.status, ds::GroupStatus::Done | ds::GroupStatus::Skipped) || turns.iter().any(|t| t.group == id) {
            return vec![];
        }
        let conf = to_confirm(sess, id);
        if conf.is_empty() {
            vec![(TurnBody { group: id.into(), ..Default::default() }, false)]
        } else {
            vec![(TurnBody { group: id.into(), picked: conf, ..Default::default() }, true)]
        }
    };
    if !turns.iter().any(|t| t.group == group) {
        return open(group);
    }
    let st = sess.group_state(lens, group);
    if st.ready || st.over_budget || matches!(g.status, ds::GroupStatus::Done | ds::GroupStatus::Skipped) {
        let i = sess.groups.iter().position(|x| x.id == group).unwrap_or(0);
        let next = sess.groups.iter().skip(i + 1).chain(sess.groups.iter().take(i)).find(|x| x.status == ds::GroupStatus::Pending && x.id != group);
        return next.map(|n| open(&n.id)).unwrap_or_default();
    }
    let Some(last) = turns.iter().rev().find(|t| t.group == group).filter(|t| t.who == Who::Ai) else { return vec![] };
    let mut out = vec![];
    if let Some(it) = sess.items.iter().find(|i| i.id == last.about) {
        for k in shown_cands(turns, last, it) {
            if let Some(c) = it.candidates.iter().find(|c| c.id == k) {
                out.push((TurnBody { group: group.into(), answer: Some(c.text.clone()), picked: vec![k], item: Some(it.id.clone()), model: None }, false));
            }
        }
    }
    for o in &last.options {
        out.push((TurnBody { group: group.into(), answer: Some(o.clone()), ..Default::default() }, false));
    }
    out
}

/// The candidate ids a question shows: those the turn named, or (a turn from before) the item's.
fn shown_cands(_turns: &[ds::Turn], t: &ds::Turn, it: &ds::Item) -> Vec<String> {
    match &t.cands {
        Some(ids) => ids.clone(),
        None => it.candidates.iter().map(|c| c.id.clone()).collect(),
    }
}

/// Ask ahead what the author is likely to send next in `group` (on tasks of their own; nothing
/// is written). A real turn with the same prompt takes the reply, or waits for it if it runs.
fn speculate(s: &Shared, c: &Ctx, group: &str) {
    let (s2, c2, group) = (s.clone(), own(c), group.to_string());
    let mref = last_model(&c.dir);
    tokio::spawn(async move {
        let Ok(sess) = Session::load_in(&c2.draft_dir) else { return };
        let Ok(lens) = lens_for(&c2.ws, &sess) else { return };
        let turns = ds::read_turns_in(&c2.draft_dir);
        for (mut b, confirm) in likely_answers(&sess, &lens, &turns, &group) {
            let mut sx = sess.clone();
            if confirm {
                let Some(a) = apply_confirm(&mut sx, &b.group, &b.picked, &[]) else { continue };
                b.answer = Some(a);
                b.picked = vec![];
            }
            let tturns: Vec<ds::Turn> = turns.clone();
            let p = prepare_turn(&c2, &sx, &lens, &tturns, &b);
            let key = spec_key(&p.prompt, mref.as_deref());
            let cell: SpecCell = {
                let Ok(mut v) = SPEC.lock() else { return };
                if v.iter().any(|(d, k, _)| d == &c2.dir && *k == key) {
                    continue;
                }
                let cell: SpecCell = std::sync::Arc::new((tokio::sync::OnceCell::new(), std::time::Instant::now(), std::sync::Mutex::new(None)));
                v.push((c2.dir.clone(), key, cell.clone()));
                if v.len() > 48 {
                    v.remove(0);
                }
                cell
            };
            let (s3, mref3, prompt) = (s2.clone(), mref.clone(), p.prompt);
            let dir3 = c2.dir.clone();
            tokio::spawn(async move {
                let Ok(_slot) = SPEC_SLOTS.acquire().await else { return };
                // the author answered something else meanwhile: this one is no longer wanted
                if !SPEC.lock().is_ok_and(|v| v.iter().any(|(d, k, _)| d == &dir3 && *k == key)) {
                    return;
                }
                let t0 = std::time::Instant::now();
                let r = cell.0.get_or_init(|| async { engine::turn(&engines(&s3), mref3.as_deref(), &prompt).await }).await;
                if let Ok(mut x) = cell.2.lock() {
                    x.get_or_insert(cell.1.elapsed().as_secs_f32());
                }
                eprintln!("先準備下一題: {:.1} s{}", t0.elapsed().as_secs_f32(), if r.is_err() { "（失敗）" } else { "" });
            });
        }
    });
}

/// The reply for this prompt: asked ahead (`hit`, or `wait` while it still runs) or asked now
/// (`miss`); with the seconds it took to be ready since it was asked (ahead: since the question).
async fn turn_reply(s: &Shared, dir: &Path, mref: Option<&str>, prompt: &Prompt) -> (TurnResult, &'static str, f32) {
    let key = spec_key(prompt, mref);
    let cell = SPEC.lock().ok().and_then(|v| v.iter().find(|(d, k, _)| d == dir && *k == key).map(|x| x.2.clone()));
    if let Some(cell) = cell {
        let tag = if cell.0.initialized() { "hit" } else { "wait" };
        let r = cell.0.get_or_init(|| async { engine::turn(&engines(s), mref, prompt).await }).await.clone();
        let ready = cell.2.lock().ok().and_then(|x| *x).unwrap_or_else(|| cell.1.elapsed().as_secs_f32());
        if r.is_ok() {
            return (r, tag, ready);
        }
    }
    let t0 = std::time::Instant::now();
    let r = engine::turn(&engines(s), mref, prompt).await;
    (r, "miss", t0.elapsed().as_secs_f32())
}

fn forget_speculation(dir: &Path) {
    if let Ok(mut v) = SPEC.lock() {
        v.retain(|(d, _, _)| d != dir);
    }
}

async fn run_turn(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<TurnBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    turn_with(&s, &c, b, None).await
}

#[derive(Deserialize)]
struct ConfirmBody {
    group: String,
    /// Items whose record answer is right (對).
    #[serde(default)]
    items: Vec<String>,
    /// Items whose record answer is wrong (不對): asked like any item.
    #[serde(default)]
    no: Vec<String>,
    #[serde(default)]
    model: Option<String>,
}

/// 對 on the record's answers of a group: one answer for all of them, then the next question.
async fn confirm_record(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<ConfirmBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let body = TurnBody { group: b.group, model: b.model, ..Default::default() };
    turn_with(&s, &c, body, Some((b.items, b.no))).await
}

// ── 輪 (rounds): every question of a round is answered before anything is checked ──────────
//
// Round 1 asks each group its open points at once (the question is built by code, so answering
// never waits). Each answer is checked behind the author's next answers (the turn call, in round
// mode: grade, and one follow-up with everything the group still lacks). When a round is answered
// and checked, the follow-ups become the next round: at most half as many, at most three rounds.

#[derive(Deserialize, Default)]
struct RoundBody {
    group: String,
    #[serde(default)]
    answer: Option<String>,
    /// Chosen candidates, `<item id>:<candidate id>`.
    #[serde(default)]
    picked: Vec<String>,
    /// 記錄寫的: items whose record answer is right / wrong.
    #[serde(default)]
    yes: Vec<String>,
    #[serde(default)]
    no: Vec<String>,
    #[serde(default)]
    model: Option<String>,
}

/// Does `group` have a question waiting for an answer (its last turn is the interviewer's)?
fn waiting(turns: &[ds::Turn], group: &str) -> bool {
    turns.iter().rev().find(|t| t.group == group).is_some_and(|t| t.who == Who::Ai)
}

/// Start the next round if this one is answered and checked: its follow-ups become questions.
fn advance_round(draft_dir: &Path, sess: &mut Session) -> Result<(), String> {
    let turns = ds::read_turns_in(draft_dir);
    let next = sess.advance_round(&|g| waiting(&turns, g));
    for (group, f) in next {
        ds::append_turn_with_in(draft_dir, ds::Turn { n: 0, group, who: Who::Ai, text: f.text, options: f.options, engine: f.engine, about: f.about, picked: vec![], cands: f.cands })?;
    }
    if sess.interview_finished() && sess.phase == Phase::Interview {
        sess.phase = Phase::Claims;
    }
    Ok(())
}

/// An answer of the round: kept at once (no model in the way), checked in the background.
async fn round_answer(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<RoundBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let mref = tri!(model_ref(b.model.as_deref()));
    {
        let _g = LOCK.lock().await;
        let mut sess = tri!(load(&c.draft_dir));
        if sess.group(&b.group).is_none() {
            return bad("沒有這個題組");
        }
        let turns = ds::read_turns_in(&c.draft_dir);
        let mut parts: Vec<String> = vec![];
        if let Some(a) = apply_confirm(&mut sess, &b.group, &b.yes, &b.no) {
            parts.push(a);
        }
        let mut picked = vec![];
        for p in &b.picked {
            let Some((item, k)) = p.split_once(':') else { continue };
            let Some(it) = sess.items.iter().find(|i| i.id == item && i.group == b.group) else { continue };
            let Some(cand) = it.candidates.iter().find(|x| x.id == k) else { continue };
            // its words are in the answer already (the window puts a chosen option into the box)
            let _ = cand;
            picked.push(p.clone());
            let (item, k) = (item.to_string(), k.to_string());
            ca::note_picked(&mut sess, &item, &[k]);
        }
        if let Some(a) = b.answer.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
            parts.push(a.to_string());
        }
        if parts.is_empty() {
            return bad("沒有內容");
        }
        if sess.round == 0 {
            sess.round = 1;
            sess.round_sizes = vec![sess.groups.iter().filter(|g| !matches!(g.status, ds::GroupStatus::Done | ds::GroupStatus::Skipped)).count().max(1)];
        }
        // the question it answers is part of the transcript (round 1: the group's opening)
        if !waiting(&turns, &b.group) {
            let q = ds::Turn { n: 0, group: b.group.clone(), who: Who::Ai, text: sess.opening_question(&b.group), options: vec![], engine: String::new(), about: String::new(), picked: vec![], cands: Some(vec![]) };
            tri!(ds::append_turn_with_in(&c.draft_dir, q).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e).into_response()));
        }
        let me = ds::Turn { n: 0, group: b.group.clone(), who: Who::Me, text: parts.join("\n"), options: vec![], engine: String::new(), about: String::new(), picked, cands: None };
        tri!(ds::append_turn_with_in(&c.draft_dir, me).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e).into_response()));
        sess.start_group(&b.group);
        sess.active = None;
        for d in sess.discussions.iter_mut().filter(|d| d.group == b.group && d.status == dz::Status::Open) {
            d.status = dz::Status::Closed;
        }
        if let Some(g) = sess.group_mut(&b.group) {
            g.turns += 1;
            g.grade = Some(Prep::Running);
            g.follow = None;
        }
        if sess.phase < Phase::Interview {
            sess.phase = Phase::Interview;
        }
        tri!(save(&c.draft_dir, &sess));
    }
    spawn_check(&s, &c, b.group.clone(), mref);
    let sess = tri!(load(&c.draft_dir));
    tri!(view(&c, &sess))
}

/// 略過: nothing (more) to say in this group.
async fn round_skip(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<RoundBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let Some(g) = sess.group_mut(&b.group) else { return bad("沒有這個題組") };
    let said = g.turns > 0;
    g.follow = None;
    sess.close_group(&b.group, !said);
    tri!(advance_round(&c.draft_dir, &mut sess).map_err(|e| bad(&e)));
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

/// 重試 a check that failed.
async fn round_check(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<RoundBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let mref = tri!(model_ref(b.model.as_deref()));
    {
        let _g = LOCK.lock().await;
        let mut sess = tri!(load(&c.draft_dir));
        let Some(g) = sess.group_mut(&b.group) else { return bad("沒有這個題組") };
        g.grade = Some(Prep::Running);
        tri!(save(&c.draft_dir, &sess));
    }
    spawn_check(&s, &c, b.group.clone(), mref);
    let sess = tri!(load(&c.draft_dir));
    tri!(view(&c, &sess))
}

/// Check a group's latest answer behind the author's back: grade it into the ledger, and keep the
/// one follow-up it still needs for the next round (none: the group is done).
/// At most this many checks at once.
// Speed: an answer is graded behind the author's back, never while they wait.
static CHECK_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

fn spawn_check(s: &Shared, c: &Ctx, group: String, mref: Option<String>) {
    let (s2, c2) = (s.clone(), own(c));
    tokio::spawn(async move {
        let Ok(_slot) = CHECK_SLOTS.acquire().await else { return };
        let mut done = false;
        for _ in 0..2 {
            match check_group(&s2, &c2, &group, mref.as_deref()).await {
                Ok(()) => {
                    done = true;
                    break;
                }
                Err(e) => eprintln!("輪: 檢查 {group} 失敗：{e}"),
            }
        }
        if !done {
            let _g = LOCK.lock().await;
            if let Ok(mut sess) = Session::load_in(&c2.draft_dir) {
                if let Some(g) = sess.group_mut(&group) {
                    g.grade = Some(Prep::Failed);
                }
                let _ = advance_round(&c2.draft_dir, &mut sess);
                let _ = sess.save_in(&c2.draft_dir);
            }
        }
    });
}

async fn check_group(s: &Shared, c: &Ctx, group: &str, mref: Option<&str>) -> Result<(), String> {
    let (prompt, lens) = {
        let _g = LOCK.lock().await;
        let sess = Session::load_in(&c.draft_dir)?;
        let lens = lens_for(&c.ws, &sess).map_err(|_| "讀不到視角".to_string())?;
        let mut turns = ds::read_turns_in(&c.draft_dir);
        // the answer to check: the group's last turn
        let Some(k) = turns.iter().rposition(|t| t.group == group && t.who == Who::Me) else { return Err("沒有回答".into()) };
        let answer = turns.remove(k).text;
        let b = TurnBody { group: group.into(), answer: Some(answer), ..Default::default() };
        let mut p = prepare_turn(c, &sess, &lens, &turns, &b).prompt;
        p.user += dp::ROUND_RULE;
        (p, lens)
    };
    let t0 = std::time::Instant::now();
    let (mut r, used) = engine::turn(&engines(s), mref, &prompt).await?;
    eprintln!("輪: 檢查 {group} {:.1} s", t0.elapsed().as_secs_f32());
    let (mat, _) = material_of(c);
    let _g = LOCK.lock().await;
    let mut sess = Session::load_in(&c.draft_dir)?;
    if r.discuss {
        dp::drop_grading(&mut r);
    }
    let known = ref_keys(&mat);
    sess.apply(&lens, group, &known, std::mem::take(&mut r.updates));
    dp::add_ref_notes(&c.dir, &r.ref_notes, &known).map_err(|e| e.to_string())?;
    dp::apply_pending_notes(&mut sess, &r.pending_notes);
    let guard_on = crate::workspace_guard(s).await.active();
    pc_core::draft::notes::add(&mut sess, group, std::mem::take(&mut r.writing_notes), guard_on);
    let say = [r.reply.trim(), r.question.trim()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join("\n");
    let asks = !r.question.trim().is_empty();
    let about = r.item.take().filter(|i| sess.items.iter().any(|x| &x.id == i && x.group == group)).unwrap_or_default();
    let turns_now = ds::read_turns_in(&c.draft_dir);
    let (cands, options) = question_choices(&sess, &turns_now, group, &about, std::mem::take(&mut r.cands), std::mem::take(&mut r.options), || ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX));
    let ready = sess.group_state(&lens, group).ready;
    if let Some(g) = sess.group_mut(group) {
        let keep = |new: String, old: &str| if new.trim().is_empty() { old.to_string() } else { new };
        let old = g.summary.clone();
        g.summary = ds::GroupSummary {
            explain: keep(r.summary.explain, &old.explain),
            motive: keep(r.summary.motive, &old.motive),
            conclusion: keep(r.summary.conclusion, &old.conclusion),
            reader_accepts: keep(r.summary.reader_accepts, &old.reader_accepts),
            twist: keep(r.summary.twist, &old.twist),
        };
        g.grade = Some(Prep::Done);
        // one follow-up at most per round, and never past the last round's answer
        g.follow = (asks && !ready && g.turns < ds::MAX_ROUNDS).then(|| ds::Follow { text: say, options, about, cands, engine: used.label.clone() });
    }
    if sess.group(group).is_some_and(|g| g.follow.is_none()) {
        sess.close_group(group, false);
    }
    let prep = mark_prep(&mut sess, &lens, &[group.to_string()]);
    advance_round(&c.draft_dir, &mut sess)?;
    sess.save_in(&c.draft_dir)?;
    spawn_candidates(s, c, prep);
    Ok(())
}

/// 先準備: the window shows a group (its options and the record's answers are prepared for every
/// group not yet read; the group's next turn is asked ahead).
#[derive(Deserialize)]
struct PrefetchBody {
    group: String,
    #[serde(default)]
    model: Option<String>,
}

async fn prefetch(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<PrefetchBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let mref = tri!(model_ref(b.model.as_deref()));
    remember_model(&c.dir, mref.as_deref());
    let prep = {
        let _g = LOCK.lock().await;
        let mut sess = tri!(load(&c.draft_dir));
        let lens = tri!(lens_for(&c.ws, &sess));
        // the active group first (its piece lands first)
        let mut all: Vec<String> = sess.groups.iter().filter(|g| !matches!(g.status, ds::GroupStatus::Done | ds::GroupStatus::Skipped)).map(|g| g.id.clone()).collect();
        if let Some(i) = all.iter().position(|g| *g == b.group) {
            let g = all.remove(i);
            all.insert(0, g);
        }
        let prep = mark_prep(&mut sess, &lens, &all);
        if !prep.is_empty() {
            tri!(save(&c.draft_dir, &sess));
        }
        prep
    };
    spawn_candidates(&s, &c, prep);
    speculate(&s, &c, &b.group);
    StatusCode::NO_CONTENT.into_response()
}

async fn turn_with(s: &Shared, c: &Ctx, b: TurnBody, confirm: Option<(Vec<String>, Vec<String>)>) -> Resp {
    let mref = tri!(model_ref(b.model.as_deref()));
    remember_model(&c.dir, mref.as_deref());
    let mut b = b;
    let (prompt, lens, me_turn, answer) = {
        let _g = LOCK.lock().await;
        let mut sess = tri!(load(&c.draft_dir));
        let lens = tri!(lens_for(&c.ws, &sess));
        if sess.group(&b.group).is_none() {
            return bad("沒有這個題組");
        }
        if let Some((yes, no)) = &confirm {
            match apply_confirm(&mut sess, &b.group, yes, no) {
                Some(a) => b.answer = Some(a),
                None => return bad("沒有要確認的記錄"),
            }
        }
        let turns = ds::read_turns_in(&c.draft_dir);
        let p = prepare_turn(c, &sess, &lens, &turns, &b);
        // The answer is kept even if the model call fails; sending it again
        // after a failure does not record it twice.
        let resent = p.answer.as_ref().is_some_and(|a| turns.iter().rev().find(|t| t.group == b.group).is_some_and(|t| t.who == Who::Me && &t.text == a));
        let mut me_turn = None;
        if let Some(a) = p.answer.as_ref().filter(|_| !resent) {
            let t = ds::Turn { n: 0, group: b.group.clone(), who: Who::Me, text: a.clone(), options: vec![], engine: String::new(), about: if p.picked.is_empty() { String::new() } else { p.about.clone() }, picked: p.picked.clone(), cands: None };
            match ds::append_turn_with_in(&c.draft_dir, t) {
                Ok(t) => me_turn = Some(t.n),
                Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
            }
            if let Some(g) = sess.group_mut(&b.group) {
                g.turns += 1;
            }
            ca::note_picked(&mut sess, &p.about, &p.picked);
        }
        sess.start_group(&b.group);
        if sess.phase < Phase::Interview {
            sess.phase = Phase::Interview;
        }
        tri!(save(&c.draft_dir, &sess));
        (p.prompt, lens, me_turn, p.answer)
    };
    let t0 = std::time::Instant::now();
    let (res, tag, ready) = turn_reply(s, &c.dir, mref.as_deref(), &prompt).await;
    eprintln!("問答: {:.1} s（{tag}，問題出現後 {ready:.1} s 就緒）", t0.elapsed().as_secs_f32());
    let ready_h = axum::http::HeaderValue::from_str(&format!("{ready:.1}")).ok();
    let (mut r, used) = tri!(res.map_err(|e| bad(&e)));
    forget_speculation(&c.dir);
    let (mat, _) = material_of(c);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    // a question back: not an answer. It leaves the interview for 深度討論 (the model's
    // explanation opens it); nothing of it is graded or kept as material
    if r.discuss {
        dp::drop_grading(&mut r);
        let last_q = ds::read_turns_in(&c.draft_dir).into_iter().rev().find(|t| t.group == b.group && t.who == Who::Ai);
        if let Some(n) = me_turn {
            if let Err(e) = ds::remove_turn_in(&c.draft_dir, n) {
                return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
            }
            if let Some(g) = sess.group_mut(&b.group) {
                g.turns = g.turns.saturating_sub(1);
            }
        }
        let (question, item) = last_q.map(|t| (t.text, t.about)).unwrap_or_default();
        let d = pc_core::draft::discuss::open(&mut sess, &b.group, &item, &question);
        if let Some(a) = answer.as_ref() {
            d.messages.push(dz::Message { who: Who::Me, text: a.clone() });
        }
        if !r.reply.trim().is_empty() {
            d.messages.push(dz::Message { who: Who::Ai, text: r.reply.trim().to_string() });
        }
        tri!(save(&c.draft_dir, &sess));
        let mut v = tri!(view(c, &sess));
        v.headers_mut().insert("x-prefetch", axum::http::HeaderValue::from_static(tag));
        if let Some(h) = ready_h {
            v.headers_mut().insert("x-ready", h);
        }
        return v;
    }
    // a real answer: a discussion still open on this group's question is over (never reopened by itself)
    for d in sess.discussions.iter_mut().filter(|d| d.group == b.group && d.status == dz::Status::Open) {
        d.status = dz::Status::Closed;
    }
    let known = ref_keys(&mat);
    sess.apply(&lens, &b.group, &known, r.updates);
    if let Err(e) = dp::add_ref_notes(&c.dir, &r.ref_notes, &known) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }
    dp::apply_pending_notes(&mut sess, &r.pending_notes);
    // 寫法筆記: how he said to write, in his words (a punctuation wish against his rule is flagged)
    let guard_on = crate::workspace_guard(s).await.active();
    pc_core::draft::notes::add(&mut sess, &b.group, std::mem::take(&mut r.writing_notes), guard_on);
    if let Some(g) = sess.group_mut(&b.group) {
        let keep = |new: String, old: &str| if new.trim().is_empty() { old.to_string() } else { new };
        let old = g.summary.clone();
        g.summary = ds::GroupSummary {
            explain: keep(r.summary.explain, &old.explain),
            motive: keep(r.summary.motive, &old.motive),
            conclusion: keep(r.summary.conclusion, &old.conclusion),
            reader_accepts: keep(r.summary.reader_accepts, &old.reader_accepts),
            twist: keep(r.summary.twist, &old.twist),
        };
    }
    let say = [r.reply.trim(), r.question.trim()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join("\n");
    // the question's item: the prepared candidates that answer THIS question (never one already
    // picked); none named → the turn's own options, number-checked against the record
    let about = r.item.filter(|i| sess.items.iter().any(|x| &x.id == i && x.group == b.group)).unwrap_or_default();
    let turns_now = ds::read_turns_in(&c.draft_dir);
    let (cands, options) = question_choices(&sess, &turns_now, &b.group, &about, r.cands, r.options, || ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX));
    if !say.is_empty() {
        let t = ds::Turn { n: 0, group: b.group.clone(), who: Who::Ai, text: say, options, engine: used.label.clone(), about, picked: vec![], cands };
        if let Err(e) = ds::append_turn_with_in(&c.draft_dir, t) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
        }
    }
    // items the answer added: their candidates come in the background (the turn's own options meanwhile)
    let prep = mark_prep(&mut sess, &lens, std::slice::from_ref(&b.group));
    tri!(save(&c.draft_dir, &sess));
    spawn_candidates(s, c, prep);
    // the next answer is asked ahead while the author reads
    speculate(s, c, &b.group);
    let mut v = tri!(view(c, &sess));
    v.headers_mut().insert("x-prefetch", axum::http::HeaderValue::from_static(tag));
    if let Some(h) = ready_h {
        v.headers_mut().insert("x-ready", h);
    }
    v
}

/// The choices under a question: the item's prepared candidates the turn named (existing, not
/// picked); when it named none and gave no options, the item's candidates no earlier question
/// showed; options only when no candidate is shown, and only those whose numbers the record has.
fn question_choices(sess: &Session, turns: &[ds::Turn], group: &str, about: &str, named: Vec<String>, options: Vec<String>, record: impl FnOnce() -> String) -> (Option<Vec<String>>, Vec<String>) {
    let it = sess.items.iter().find(|i| i.id == about);
    let mut cands: Vec<String> = vec![];
    if let Some(it) = it {
        // shown under an earlier question on this item: never again (picked or passed over)
        let shown: Vec<String> = turns.iter().filter(|t| t.group == group && t.who == Who::Ai && t.about == about).flat_map(|t| t.cands.clone().unwrap_or_else(|| it.candidates.iter().map(|c| c.id.clone()).collect())).collect();
        let fresh = |k: &String| it.candidates.iter().any(|c| &c.id == k) && !it.picked.contains(k) && !shown.contains(k);
        for k in named.iter().filter(|k| fresh(k)) {
            if !cands.contains(k) {
                cands.push(k.clone());
            }
        }
        if cands.is_empty() && options.is_empty() {
            cands = it.candidates.iter().map(|c| c.id.clone()).filter(|k| fresh(k)).collect();
        }
    }
    let options = if cands.is_empty() && !options.is_empty() {
        let corpus: std::collections::BTreeSet<String> = ca::numbers(&ca::corpus(sess, &record())).into_iter().collect();
        options.into_iter().filter(|o| ca::numbers(o).iter().all(|n| corpus.contains(n))).collect()
    } else {
        vec![]
    };
    (Some(cands), options)
}

#[derive(Deserialize)]
struct GroupBody {
    /// start | close | skip | reopen
    action: String,
}

async fn group_action(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>, Json(b): Json<GroupBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    if sess.group(&id).is_none() {
        return bad("沒有這個題組");
    }
    let mut prep = vec![];
    match b.action.as_str() {
        "start" | "reopen" => {
            sess.start_group(&id);
            if let Ok(lens) = lens_for(&c.ws, &sess) {
                prep = mark_prep(&mut sess, &lens, std::slice::from_ref(&id));
            }
        }
        // 重試 the options of this group's items that have none
        "prepare" => {
            ca::retry(&mut sess, &id);
            if let Ok(lens) = lens_for(&c.ws, &sess) {
                prep = mark_prep(&mut sess, &lens, std::slice::from_ref(&id));
            }
        }
        "close" => sess.close_group(&id, false),
        "skip" => sess.close_group(&id, true),
        _ => return bad("unknown action"),
    }
    if sess.interview_finished() && sess.phase == Phase::Interview {
        sess.phase = Phase::Claims;
    }
    tri!(save(&c.draft_dir, &sess));
    spawn_candidates(&s, &c, prep);
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct ExcludeBody {
    #[serde(default = "yes")]
    excluded: bool,
}
fn yes() -> bool {
    true
}

/// 這題不用寫進論文: the item is never asked again, never in the ledger, the claims or the draft.
async fn exclude_item(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>, Json(b): Json<ExcludeBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let Some(it) = sess.items.iter_mut().find(|i| i.id == id) else { return bad("沒有這個項目") };
    it.excluded = b.excluded;
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

// ── 圖表規劃 ─────────────────────────────────────────────

fn sess_figures_idle(c: &Ctx) -> bool {
    load(&c.draft_dir).map(|s| !s.figures.as_ref().is_some_and(|f| f.running)).unwrap_or(false)
}

/// Papers whose figure plan a task of this process is making now; a plan saved as running that
/// is not here was cut off (the app quit): it shows as failed, with 重新規劃圖表.
static FIGURING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Labels of the tables and figures already in the paper.
fn paper_labels(c: &Ctx) -> Vec<String> {
    material::floats(&c.dir).into_iter().map(|f| f.id).collect()
}

/// One call on a task of its own: the list lands in the session when it is ready (the window
/// looks again); the author's choices on an earlier list are kept for items with the same label.
fn spawn_figures(s: &Shared, c: &Ctx) {
    spawn_figures_with(s, c, None);
}

fn spawn_figures_with(s: &Shared, c: &Ctx, mref: Option<String>) {
    let s2 = s.clone();
    let c = own(c);
    let key = c.draft_dir.display().to_string();
    if let Ok(mut v) = FIGURING.lock() {
        v.push(key.clone());
    }
    let mut cancel = cancel_rx(s, &c.draft_dir);
    tokio::spawn(async move {
        struct Done(String);
        impl Drop for Done {
            fn drop(&mut self) {
                if let Ok(mut v) = FIGURING.lock() {
                    v.retain(|k| *k != self.0);
                }
            }
        }
        let _done = Done(key);
        {
            let _g = LOCK.lock().await;
            let Ok(mut sess) = Session::load_in(&c.draft_dir) else { return };
            let plan = sess.figures.get_or_insert_with(Default::default);
            plan.running = true;
            plan.failed.clear();
            let _ = sess.save_in(&c.draft_dir);
        }
        let t0 = std::time::Instant::now();
        let sess = match Session::load_in(&c.draft_dir) { Ok(x) => x, Err(_) => return };
        let venue = topaper::venue_of(&c);
        let bp_pack = meta::read_meta(&c.dir)
            .journal
            .as_deref()
            .filter(|j| !j.trim().is_empty())
            .map(|j| pc_core::venue_blueprints::load(&c.ws, j));
        let targets = venue.profile.as_ref().map(|p| p.float_targets()).or_else(|| {
            bp_pack.as_ref().filter(|p| p.float_motives.papers_analyzed > 0).map(|p| {
                let b = &p.float_motives.bounds;
                (b.total_figures, b.tables)
            })
        });
        let mut floats = venue.profile.as_ref().map(|p| p.floats_block()).unwrap_or_default();
        if !venue.blueprints.is_empty() {
            floats.push('\n');
            floats.push_str(&venue.blueprints);
        } else if let Some(pack) = bp_pack.as_ref() {
            let mot = pc_core::venue_blueprints::motives_prompt_block(pack);
            if !mot.is_empty() {
                floats.push('\n');
                floats.push_str(&mot);
            }
        }
        let (_, mtext) = material_of(&c);
        let context = dp::context(&c.key_value, &sess, &mtext) + &metrics::guidance(&c, &sess);
        let prompt = pc_core::draft::figures::prompt(&context, &floats, targets);
        let known = ca::known_ids(&sess);
        let pending: Vec<String> = sess.pending.iter().filter(|p| p.status == PendingStatus::Waiting).map(|p| p.id.clone()).collect();
        let eng = engines(&s2);
        let labels = paper_labels(&c);
        let res = tokio::select! {
            _ = wait_cancel(&mut cancel) => {
                let _g = LOCK.lock().await;
                if let Ok(mut now) = Session::load_in(&c.draft_dir) {
                    if let Some(f) = now.figures.as_mut() {
                        f.running = false;
                    }
                    let _ = now.save_in(&c.draft_dir);
                }
                return;
            }
            res = engine::figures(&eng, &prompt, &known, &pending, &labels, mref.as_deref()) => res,
        };
        let secs = t0.elapsed().as_secs();
        eprintln!("圖表規劃: {secs} s");
        let _g = LOCK.lock().await;
        let Ok(mut now) = Session::load_in(&c.draft_dir) else { return };
        let old = now.figures.take().unwrap_or_default();
        let mut plan = pc_core::draft::figures::FigurePlan { figures: targets.map(|t| t.0), tables: targets.map(|t| t.1), seconds: Some(secs), ..Default::default() };
        match res {
            Ok((mut items, used)) => {
                for it in items.iter_mut() {
                    if let Some(o) = old.items.iter().find(|o| o.label == it.label) {
                        // left out for want of data, not by the author: this plan decides again
                        if !o.warnings.iter().any(|w| w.starts_with(pc_core::draft::figures::NOT_PLANNED)) {
                            it.status = o.status;
                        }
                        it.own = o.own.clone();
                        it.chosen = o.chosen.filter(|k| *k < it.options.len());
                        it.author_requested = o.author_requested;
                    }
                }
                plan.items = items;
                plan.engine = used.label;
            }
            Err(e) => {
                plan.items = old.items;
                plan.failed = e;
            }
        }
        now.figures = Some(plan);
        autofloats::review_plots(&mut now);
        card::follow_plan(&mut now);
        if !now.claims.is_empty() {
            pc_core::draft::figures::reconcile(&mut now);
        }
        if let Some(fp) = &now.figures {
            let mut tlist = pc_core::todos::load(&c.dir);
            if pc_core::todos::sync_from_figure_plan(&mut tlist, fp, &pc_core::review::now()) > 0 {
                let _ = pc_core::todos::save(&c.dir, &tlist);
            }
        }
        let _ = now.save_in(&c.draft_dir);
    });
}

/// 重新規劃圖表 (or the first time, when the plan already exists).
async fn run_figures(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<ModelBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    if !sess_figures_idle(&c) {
        // Already running in the background (e.g. auto-started by /draft/record):
        // return 200 idempotently with current view so callers can poll cleanly without 400.
        let sess = tri!(load(&c.draft_dir));
        return tri!(view(&c, &sess));
    }
    spawn_figures_with(&s, &c, mref);
    // the task marks it running at once; the window looks again
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let sess = tri!(load(&c.draft_dir));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct FiguresEdit {
    items: Vec<pc_core::draft::figures::PlannedFloat>,
}

/// The author's choices: keep / remove, the rendering, their own words, a new item.
async fn put_figures(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<FiguresEdit>) -> Resp {
    use pc_core::draft::figures::{PlannedFloat, Status};
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let plan = sess.figures.get_or_insert_with(Default::default);
    let mut out: Vec<PlannedFloat> = vec![];
    for mut e in b.items {
        match plan.items.iter().find(|x| !e.id.is_empty() && x.id == e.id) {
            // only the author's fields change
            Some(x) => {
                let mut x = x.clone();
                x.status = e.status;
                x.chosen = e.chosen.filter(|k| *k < x.options.len());
                x.own = e.own.trim().to_string();
                out.push(x);
            }
            None if !e.title.trim().is_empty() => {
                // an item the author adds: kept, drawn their way
                let kind = if e.kind == "table" { "table" } else { "figure" };
                let n = plan.items.iter().chain(out.iter()).filter(|x| x.kind == kind).count() + 1;
                e.id = format!("{}{n}", if kind == "table" { "T" } else { "F" });
                e.kind = kind.into();
                let slug: String = e.title.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ').collect::<String>().split_whitespace().take(4).collect::<Vec<_>>().join("-").to_lowercase();
                e.label = format!("{}:{}", if kind == "table" { "tab" } else { "fig" }, if slug.is_empty() { e.id.to_lowercase() } else { slug });
                if e.tool.is_empty() {
                    e.tool = if kind == "table" { "table".into() } else { "image".into() };
                }
                if e.own.trim().is_empty() {
                    e.own = e.title.clone();
                }
                e.status = Status::Kept;
                out.push(e);
            }
            None => {}
        }
    }
    plan.items = out;
    autofloats::review_plots(&mut sess);
    if !sess.claims.is_empty() {
        pc_core::draft::figures::reconcile(&mut sess);
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

// ── 寫法筆記 ─────────────────────────────────────────────

#[derive(Deserialize)]
struct NotesEdit {
    notes: Vec<pc_core::draft::notes::WritingNote>,
}

/// The author edits the notes: text, scope, 以後也用; a note left out is deleted.
async fn put_notes(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<NotesEdit>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let mut out = vec![];
    let mut added = vec![];
    for e in b.notes {
        // a note the author adds himself (typed or said): it gets an id and its group's section
        if e.id.is_empty() {
            added.push(e);
            continue;
        }
        let Some(old) = sess.writing_notes.iter().find(|n| n.id == e.id) else { continue };
        let text = e.text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        let mut n = old.clone();
        n.text = text;
        n.scope = if matches!(e.scope.as_str(), "paper" | "section" | "paragraph") { e.scope } else { n.scope };
        n.keep = e.keep;
        n.banned = e.banned.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        out.push(n);
    }
    sess.writing_notes = out;
    let guard_on = crate::workspace_guard(&s).await.active();
    for e in added {
        let group = if sess.group(&e.group).is_some() { e.group.clone() } else { sess.active.clone().unwrap_or_default() };
        pc_core::draft::notes::add(&mut sess, &group, vec![pc_core::draft::notes::NoteUpdate { text: e.text, scope: e.scope, banned: e.banned }], guard_on);
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

/// 存進我的寫法: the notes marked 以後也用 into the workspace's style/ (only on this click).
async fn keep_notes(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let (file, n) = tri!(pc_core::draft::notes::keep(&c.ws, &name, &pc_core::venueprofile::today(), &mut sess).map_err(|e| bad(&e)));
    tri!(save(&c.draft_dir, &sess));
    let _ = file;
    let mut v = tri!(view(&c, &sess));
    if n > 0 {
        v.headers_mut().insert("x-kept", axum::http::HeaderValue::from(n as u64));
    }
    v
}

// ── 深度討論 ─────────────────────────────────────────────

#[derive(Deserialize)]
struct DiscussOpen {
    group: String,
}

/// Open (or reopen) the discussion of the group's current question.
async fn discuss_open(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<DiscussOpen>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    if sess.group(&b.group).is_none() {
        return bad("沒有這個題組");
    }
    // the question on screen: the group's waiting question, or (first round) its opening
    let (about, text) = match ds::read_turns_in(&c.draft_dir).into_iter().rev().find(|t| t.group == b.group) {
        Some(q) if q.who == Who::Ai => (q.about, q.text),
        _ => (String::new(), format!("{}：{}", sess.group(&b.group).map(|g| g.title.clone()).unwrap_or_default(), sess.opening_question(&b.group))),
    };
    let fresh = dz::open(&mut sess, &b.group, &about, &text).messages.is_empty();
    tri!(save(&c.draft_dir, &sess));
    if fresh {
        // while the author types the first question: the record + references go into the prompt cache
        let mut record = ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX);
        let refs = pc_core::draft::material::refs(&c.ws, &c.dir);
        let ref_ptrs: Vec<&pc_core::draft::material::RefInfo> = refs.iter().collect();
        record += &pc_core::draft::material::format_refs_for_prompt(&[], &ref_ptrs);
        // Speed: the record goes into the prompt cache while the author types.
        let warm = dz::warm_prompt(&c.key_value, &record);
        let s2 = s.clone();
        tokio::spawn(async move {
            let _ = engine::discuss(&engines(&s2), &warm).await;
        });
    }
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct DiscussSay {
    text: String,
}

/// The author says something; the discussion model (Sonnet) replies.
async fn discuss_say(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>, Json(b): Json<DiscussSay>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let text = b.text.trim().to_string();
    if text.is_empty() {
        return bad("沒有內容");
    }
    let prompt = {
        let _g = LOCK.lock().await;
        let mut sess = tri!(load(&c.draft_dir));
        let Some(d) = sess.discussions.iter_mut().find(|d| d.id == id && d.status == dz::Status::Open) else { return bad("這個討論已經結束") };
        // resent after a failure: not twice
        if !d.messages.last().is_some_and(|m| m.who == Who::Me && m.text == text) {
            d.messages.push(dz::Message { who: Who::Me, text });
        }
        let d = d.clone();
        tri!(save(&c.draft_dir, &sess));
        let mut record = ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX);
        let all_refs = pc_core::draft::material::workspace_refs(&c.ws, &c.dir);
        let paper_refs = pc_core::draft::material::refs(&c.ws, &c.dir);
        let matched = pc_core::draft::material::match_refs(&d.messages.last().map(|m| m.text.as_str()).unwrap_or(""), &all_refs, 5);
        let matched_keys: std::collections::BTreeSet<&str> = matched.iter().map(|r| r.key.as_str()).collect();
        let others: Vec<&pc_core::draft::material::RefInfo> = paper_refs.iter().filter(|r| !matched_keys.contains(r.key.as_str())).collect();
        record += &pc_core::draft::material::format_refs_for_prompt(&matched, &others);
        dz::prompt(&c.key_value, &sess, &record, &ds::read_turns_in(&c.draft_dir), &d)
    };
    let (reply, _) = tri!(engine::discuss(&engines(&s), &prompt).await.map_err(|e| bad(&e)));
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    if let Some(d) = sess.discussions.iter_mut().find(|d| d.id == id) {
        d.messages.push(dz::Message { who: Who::Ai, text: reply });
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

/// 整理成這題的回答: the author's answer from the discussion, for them to edit (nothing is sent yet).
async fn discuss_answer(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let sess = tri!(load(&c.draft_dir));
    let Some(d) = sess.discussions.iter().find(|d| d.id == id) else { return bad("沒有這個討論") };
    if !d.messages.iter().any(|m| m.who == Who::Me) {
        return bad("還沒有討論內容");
    }
    let p = dz::answer_prompt(&c.key_value, &sess, d);
    let (answer, _) = tri!(engine::discuss_answer(&engines(&s), &p).await.map_err(|e| bad(&e)));
    Json(serde_json::json!({ "answer": answer })).into_response()
}

#[derive(Deserialize)]
struct DiscussClose {
    /// The confirmed answer: sent through the interview as the answer to the discussed item.
    #[serde(default)]
    answer: Option<String>,
    /// 這題不用寫進論文
    #[serde(default)]
    exclude: bool,
    #[serde(default)]
    model: Option<String>,
}

/// End a discussion: with the author's confirmed answer (a normal turn, graded like any
/// answer), without one, or with the item left out of the paper.
async fn discuss_close(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>, Json(b): Json<DiscussClose>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let answer = b.answer.as_deref().map(str::trim).filter(|a| !a.is_empty()).map(str::to_string);
    let d = {
        let _g = LOCK.lock().await;
        let mut sess = tri!(load(&c.draft_dir));
        let Some(d) = sess.discussions.iter_mut().find(|d| d.id == id) else { return bad("沒有這個討論") };
        d.status = if answer.is_some() { dz::Status::Answered } else { dz::Status::Closed };
        if let Some(a) = &answer {
            d.answer = a.clone();
        }
        let d = d.clone();
        if b.exclude {
            if let Some(it) = sess.items.iter_mut().find(|i| i.id == d.item) {
                it.excluded = true;
            }
        }
        tri!(save(&c.draft_dir, &sess));
        d
    };
    match answer {
        // the discussion's answer is the round's answer to that question (checked like any other)
        Some(a) => round_answer(State(s), AxPath(name), Json(RoundBody { group: d.group.clone(), answer: Some(dz::as_answer(&d, &a)), model: b.model, ..Default::default() })).await,
        None => {
            let sess = tri!(load(&c.draft_dir));
            tri!(view(&c, &sess))
        }
    }
}

// ── Step 4.5 and 5 ──────────────────────────────────────

async fn run_claims(State(s): State<Shared>, AxPath(name): AxPath<String>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    // 骨架: the skeleton read in the shapes this step takes
    let sess = reading(tri!(load(&c.draft_dir)));
    tri!(card::gate(&sess).map_err(bad));
    let lens = tri!(lens_for(&c.ws, &sess));
    let (mat, mtext) = material_of(&c);
    // the card goes first: a small model's cut takes the end
    let mtext = card::block(&c.draft_dir, &sess).unwrap_or_default() + &mtext;
    let (mut claims, used) = tri!(engine::claims(&engines(&s), &c.key_value, &card::prompt_session(&sess), &lens, &mtext).await.map_err(|e| bad(&e)));
    let known = ref_keys(&mat);
    for c in &mut claims {
        c.refs.retain(|k| known.contains(k));
    }
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    sess.claims = claims;
    // 圖表規劃: each figure and table against the claims it backs
    pc_core::draft::figures::reconcile(&mut sess);
    sess.engines.insert("claims".into(), used);
    if sess.phase < Phase::Review {
        sess.phase = Phase::Review;
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct ClaimsBody {
    claims: Vec<ds::Claim>,
}

async fn put_claims(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<ClaimsBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let mut claims: Vec<ds::Claim> = b.claims.into_iter().filter(|c| !c.zh.trim().is_empty()).collect();
    let mut n = claims.iter().filter_map(|c| c.id.strip_prefix('c')?.parse::<usize>().ok()).max().unwrap_or(0);
    for c in &mut claims {
        if c.id.is_empty() {
            n += 1;
            c.id = format!("c{n}");
        }
    }
    sess.claims = claims;
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

async fn run_review(State(s): State<Shared>, AxPath(name): AxPath<String>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    // 骨架: the skeleton read in the shapes this step takes
    let sess = reading(tri!(load(&c.draft_dir)));
    let lens = tri!(lens_for(&c.ws, &sess));
    let (review, used) = tri!(engine::review(&engines(&s), &c.key_value, &sess, &lens).await.map_err(|e| bad(&e)));
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    sess.review = Some(review);
    sess.engines.insert("review".into(), used);
    if sess.phase < Phase::Template {
        sess.phase = Phase::Template;
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct ReviewBody {
    /// Suggestion id → accepted.
    decisions: std::collections::HashMap<String, Option<bool>>,
}

async fn put_review(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<ReviewBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    if let Some(r) = &mut sess.review {
        for x in &mut r.suggestions {
            if let Some(d) = b.decisions.get(&x.id) {
                x.accepted = *d;
            }
        }
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

// ── ★ 版型 ──────────────────────────────────────────────

/// Every template in the workspace, as the suggester sees it; `except` is
/// the paper itself (its own template is not a habit).
fn candidates(ws: &Path, except: &Path) -> Vec<venue::Candidate> {
    let mut uses: std::collections::HashMap<String, usize> = Default::default();
    for e in std::fs::read_dir(ws.join("papers")).into_iter().flatten().flatten() {
        if e.path() != except {
            if let Some(j) = meta::read_meta(&e.path()).journal {
                *uses.entry(j).or_default() += 1;
            }
        }
    }
    let publishers = ws.join("publishers");
    pc_core::journal::list(&publishers)
        .into_iter()
        .map(|j| venue::Candidate {
            sections: pc_core::journal::read_sample(&publishers.join(&j.id)).map(|x| crate::wizard::sample_sections(&x)).unwrap_or_default(),
            uses: uses.get(&j.id).copied().unwrap_or(0),
            kind: j.meta.kind,
            id: j.id,
        })
        .collect()
}

async fn template_choices(State(s): State<Shared>, AxPath(name): AxPath<String>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let sess = tri!(load(&c.draft_dir));
    let suggested = venue::suggest(&sess, &candidates(&c.ws, &c.dir), 3);
    Json(serde_json::json!({ "current": meta::read_meta(&c.dir).journal, "suggested": suggested })).into_response()
}

/// Put the paper on `template` (None = the plain article), with its
/// authors written again from the profile in the new class's style.
pub(crate) async fn set_paper_template(s: &Shared, ws: &Path, dir: &Path, template: Option<&str>) -> Result<(), Resp> {
    let people = resolve_people(s, &meta::read_meta(dir).authors).await.map_err(|e| bad(&e))?;
    retemplate(ws, dir, template, people).map_err(|e| bad(&e)).map(|_| ())
}

/// The section files keep every word; the old main.tex is kept in
/// draft/archive/. False when the paper is on that template already.
fn retemplate(ws: &Path, dir: &Path, template: Option<&str>, people: Option<(Vec<Person>, Vec<Affiliation>)>) -> Result<bool, String> {
    if let Some(t) = template {
        if !paper::safe_name(t) || !ws.join("publishers").join(t).join("sample.tex").is_file() {
            return Err("找不到這個版型".into());
        }
    }
    let mut m = meta::read_meta(dir);
    if m.journal.as_deref() == template {
        return Ok(false);
    }
    // A LaTeX project opened as it is keeps its own main file and structure.
    if pc_core::open::is_custom(dir) {
        return Err("這篇是原地開啟的 LaTeX 專案，版型請在它自己的主檔裡改；按「稍後」繼續".into());
    }
    // Already on this journal's class (a main file set up by hand: its declarations, its blind
    // switch): the journal is only recorded, main.tex is not rebuilt.
    if let Some(t) = template
        && paper::same_class(dir, &ws.join("publishers").join(t))
    {
        m.journal = Some(t.to_string());
        meta::write_meta(dir, &m)?;
        return Ok(true);
    }
    let old = paper::apply_template(dir, template.map(|t| ws.join("publishers").join(t)).as_deref())?;
    let keep = ds::new_archive(dir)?;
    std::fs::write(keep.join("main.tex"), old).map_err(|e| e.to_string())?;
    if let Some((p, a)) = people {
        let path = dir.join("main.tex");
        let main = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        paper::write_atomic(&path, &authors::apply(&main, &p, &a)).map_err(|e| e.to_string())?;
    }
    m.journal = template.map(String::from);
    meta::write_meta(dir, &m)?;
    Ok(true)
}

#[derive(Deserialize)]
struct TemplateBody {
    /// A folder under publishers/; none = the plain article.
    #[serde(default)]
    template: Option<String>,
    /// 稍後: keep the paper's template and go on.
    #[serde(default)]
    later: bool,
    /// Chosen in step 1 (主題): the session stays where it is.
    #[serde(default)]
    stay: bool,
}

async fn put_template(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<TemplateBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    if !b.later {
        let t = b.template.as_deref().map(str::trim).filter(|t| !t.is_empty());
        tri!(set_paper_template(&s, &c.ws, &c.dir, t).await);
        // an empty paper takes the journal's own sections (期刊寫法 skeleton)
        if let Err(e) = topaper::relayout_if_empty(&c.dir, &topaper::venue_of(&c)) {
            eprintln!("版型：章節沒有重排：{e}");
        }
    }
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    if sess.phase < Phase::Outline && !b.stay {
        sess.phase = Phase::Outline;
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

// ── Step 6 ──────────────────────────────────────────────

// Paragraph ids are numbered afresh when an outline is regenerated. Keep
// edited drafts visible, but never treat old prose as matching by id alone.
const CHANGED_PLAN: &str = "骨架已變更，原稿已保留。請先核對並重新生成本節。";

fn same_plan(a: &[ds::OutlineSection], b: &[ds::OutlineSection], section: &str) -> bool {
    // Confirmation toggles do not change the scientific plan.
    let relevant = |o: &&ds::OutlineSection| section == "Abstract" || o.section == section;
    a.iter().filter(relevant).map(|s| (&s.section, &s.subsection, &s.paras))
        .eq(b.iter().filter(relevant).map(|s| (&s.section, &s.subsection, &s.paras)))
}

fn stale(draft: &ds::DraftSection) -> bool {
    draft.paras.iter().any(|p| p.problems.iter().any(|m| m == CHANGED_PLAN))
}

fn flag_changed_plans(sess: &mut Session, before: &[ds::OutlineSection]) {
    for draft in &mut sess.drafts {
        if !same_plan(before, &sess.outline, &draft.section) && !stale(draft)
            && let Some(first) = draft.paras.first_mut()
        {
            first.problems.push(CHANGED_PLAN.into());
        }
    }
}

#[derive(Deserialize, Default)]
struct OutlineBody {
    /// Reject undersized section plans before changing the current outline.
    #[serde(default)]
    strict_capacity: bool,
    /// Revise only this section, following `comment`.
    #[serde(default)]
    section: Option<String>,
    #[serde(default)]
    comment: Option<String>,
}

async fn run_outline(State(s): State<Shared>, AxPath(name): AxPath<String>, body: Option<Json<OutlineBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let c = tri!(ctx(&s, &name).await);
    let sess = tri!(load(&c.draft_dir));
    tri!(card::gate(&sess).map_err(bad));
    let lens = tri!(lens_for(&c.ws, &sess));
    let only = match (&b.section, &b.comment) {
        (Some(sec), comment) => {
            if !ds::SECTIONS.contains(&sec.as_str()) {
                return bad("未知的章節");
            }
            Some((sec.as_str(), comment.as_deref().unwrap_or("").trim()))
        }
        _ => None,
    };
    let (mat, mtext) = material_of(&c);
    use crate::guard::capacity;
    let venue = topaper::venue_of(&c);
    let ranges = crate::guard::paragraph_ranges(&c.ws);
    let budgets = capacity::budgets(venue.profile.as_ref(), venue.sub.as_ref().and_then(|s| s.words), &ranges, b.section.as_deref());
    if b.strict_capacity && budgets.is_empty() {
        return bad("無法檢查骨架容量，請確認期刊章節字數與個人段落範圍已設定。");
    }
    // Small models retain more of the style context at the head.
    let style = capacity::guidance(&budgets) + &style_text(&c.ws) + &venue.outline() + &crate::guard::outline_sizes(&ranges) + &metrics::guidance(&c, &card::prompt_session(&sess));
    let mtext = card::block(&c.draft_dir, &sess).unwrap_or_default() + &mtext;
    let (mut new, used) = tri!(engine::outline(&engines(&s), &c.key_value, &card::prompt_session(&sess), &lens, &style, only, &mtext).await.map_err(|e| bad(&e)));
    if b.strict_capacity {
        tri!(capacity::validate(&budgets, &new).map_err(|e| bad(&e)));
    }
    let known = ref_keys(&mat);
    for p in new.iter_mut().flat_map(|o| o.paras.iter_mut()) {
        p.cites.retain(|k| known.contains(k));
    }
    let started = sess.outline;
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    if !same_plan(&started, &sess.outline, b.section.as_deref().unwrap_or("Abstract")) {
        return bad("生成期間骨架已有修改，請重新載入。");
    }
    let previous = sess.outline.clone();
    match only {
        Some((sec, _)) => dp::replace_section(&mut sess.outline, sec, new),
        None => {
            sess.outline = new;
            dp::number_paras(&mut sess.outline);
        }
    }
    flag_changed_plans(&mut sess, &previous);
    sess.engines.insert("outline".into(), used);
    if sess.phase < Phase::Outline {
        sess.phase = Phase::Outline;
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct OutlineEdit {
    outline: Vec<ds::OutlineSection>,
}

async fn put_outline(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<OutlineEdit>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let previous = sess.outline.clone();
    sess.outline = b.outline.into_iter().filter(|o| ds::SECTIONS.contains(&o.section.as_str())).collect();
    dp::number_paras(&mut sess.outline);
    flag_changed_plans(&mut sess, &previous);
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

// ── Step 7 ──────────────────────────────────────────────

#[derive(Deserialize, Default)]
struct ComposeDraftBody {
    #[serde(default)]
    section: String,
    #[serde(default)]
    engine: Option<EngineChoice>,
    #[serde(default)]
    model: Option<String>,
}

/// Section names in the phrase bank ("Method", "Result").
fn bank_section(s: &str) -> &str {
    match s {
        "Methods" => "Method",
        "Results" => "Result",
        other => other,
    }
}

/// The record's text given to each paragraph (a long record is cut).
const FACTS_CHARS_CLOUD: usize = 64_000;
const FACTS_CHARS_LOCAL: usize = 12_000;

/// What drafting the paragraphs of one section needs, loaded once: the journal's habits, the
/// author's rules and guard, the notation registry, the record's facts, the other drafts.
struct ComposeEnv {
    /// One of the SECTIONS, or "Abstract".
    pub section: String,
    is_abstract: bool,
    words: (usize, usize),
    range: Option<lore_notation::punct::ParagraphRange>,
    guard: lore_notation::punct::Guard,
    venue_extra: String,
    notation: lore_notation::Notation,
    check_opt: lore_notation::CheckOptions,
    style: String,
    mat: Material,
    facts: String,
    #[allow(dead_code)]
    known_values: String,
    /// The other sections' text: context for the notation checks.
    pub other_drafts: Vec<String>,
    guide: Vec<pc_core::patterns::Pattern>,
    pub engine: Option<EngineChoice>,
    pub model: Option<String>,
    /// A Results paragraph written from its rule leaves ([`pc_core::draft::rules`]): this prompt
    /// replaces the usual one (phrases, style notes, the whole record).
    rules: Option<compose::Prompt>,
    /// The first answer, already there (the whole section written in one call).
    first_reply: Option<String>,
}

impl ComposeEnv {
    /// Words asked of Results paragraph `k`, by its rules prompt and by the check alike.
    // One range: the prompt asked one and the check another, and half the replies were rewritten.
    fn results_length(&self, k: usize) -> (usize, usize) {
        self.range.map(|r| r.aim(k)).unwrap_or(pc_core::draft::rules::LENGTH)
    }
}

/// Load the [`ComposeEnv`] of `section` for `sess`.
async fn compose_env(s: &Shared, c: &Ctx, sess: &Session, section: &str, engine: Option<EngineChoice>, model: Option<String>) -> ComposeEnv {
    let is_abstract = section == "Abstract";
    let venue = topaper::venue_of(c);
    let words = if is_abstract { topaper::abstract_words(&venue) } else { (60, 160) };
    // the author's punctuation, sentence and paragraph rules (style/checks.toml; off by default)
    let rules = s.loaded.read().await.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default();
    let guard = crate::guard::load(&c.ws, Some(&c.dir), &rules);
    let range = if is_abstract {
        None
    } else {
        let base = crate::guard::paragraph_ranges(&c.ws).get(section).copied();
        let role = pc_core::venueprofile::canonical_role(section);
        topaper::apply_venue_para_words(base, &venue, role, section)
    };
    // the journal's habits for this section (期刊寫法), and the abstract's own rules
    let mut venue_extra = venue.section(section) + &if is_abstract { topaper::abstract_rules(&venue) } else { String::new() };
    if is_abstract && c.scope.chapter_id().is_none() {
        venue_extra.push_str(&abstract_context::load(&c.dir, &c.ws));
    }
    let notation = crate::notation::load(&c.ws, &c.dir);
    let check_opt = crate::notation::options(&c.ws, &c.dir);
    let style = style_text(&c.ws) + &crate::notation::describe(&notation, check_opt.ref_words.as_ref());
    let (mat, _) = material_of(c);
    // the record's facts (counts, datasets, settings) and every results table: what the draft
    // used to ask the author with [Author to confirm …] although the record had it
    let is_local_pick = matches!(engine, Some(EngineChoice::Local)) || model.as_deref().is_some_and(|m| m.starts_with("local:"));
    let facts_budget = if is_local_pick { FACTS_CHARS_LOCAL } else { FACTS_CHARS_CLOUD };
    let facts = card::block(&c.draft_dir, sess).unwrap_or_else(|| dp::record_facts(sess, &ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX), facts_budget))
        + &material::describe(&Material { floats: mat.floats.clone(), refs: vec![] });
    // the values the record already has: a sentence of only these never waits for a pending result
    let known_values = ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX) + &sess.tables.iter().map(|t| t.tsv()).collect::<Vec<_>>().join("\n");
    // Other sections already drafted count as context for the notation checks.
    let other_drafts: Vec<String> = sess.drafts.iter().filter(|d| d.section != section && !stale(d)).map(|d| d.paras.iter().map(|p| p.text.clone()).collect::<Vec<_>>().join("\n\n")).collect();
    let (guide, _) = pc_core::patterns::load(&c.ws);
    ComposeEnv { section: section.to_string(), is_abstract, words, range, guard, venue_extra, notation, check_opt, style, mat, facts, known_values, other_drafts, guide, engine, model, rules: None, first_reply: None }
}

/// Runs of words a draft repeats: (the words, true = from a sentence the author published,
/// false = from this paper's earlier paragraphs). One finding per sentence, the published first.
fn said_before(d: &compose::Draft, published: &[(String, String)], other_drafts: &[String], earlier: &[String]) -> Vec<(String, bool)> {
    use pc_core::variants as v;
    let sentences: Vec<String> = d.sentences.iter().map(|x| x.text.clone()).collect();
    let pubs: Vec<(&str, &str)> = published.iter().map(|(id, t)| (id.as_str(), t.as_str())).collect();
    let own: Vec<(&str, &str)> = other_drafts.iter().chain(earlier).map(|t| ("", t.as_str())).collect();
    let mut out: Vec<(usize, String, bool)> = vec![];
    for (found, is_pub) in [(v::copied_from(&sentences, &pubs, v::COPIED_WORDS), true), (v::copied_from(&sentences, &own, v::REPEATED_WORDS), false)] {
        for f in found {
            if !out.iter().any(|(s, ..)| *s == f.sentence) {
                out.push((f.sentence, f.words, is_pub));
            }
        }
    }
    out.sort_by_key(|(s, ..)| *s);
    out.into_iter().map(|(_, w, p)| (w, p)).collect()
}

/// The wordings a drafted paragraph used go into the workspace's record ([`pc_core::usage`]),
/// replacing what the paragraph had. A record that cannot be written is not worth failing a draft.
fn remember_used(ws: &Path, paper: &str, para: &str, used: Vec<String>) {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut u = pc_core::usage::Usage::load(ws);
    u.record(paper, para, used);
    let _ = u.save(ws);
}

/// Before a section is drafted: the record forgets the paragraphs the section no longer has.
pub(crate) fn forget_removed(ws: &Path, dir: &Path, section: &str, ids: &[&str]) {
    let paper = dir.to_string_lossy();
    let mut u = pc_core::usage::Usage::load(ws);
    let before = u.clone();
    u.keep(&paper, section, ids);
    if u != before {
        let _ = u.save(ws);
    }
}

/// Extract every label referenced by `\ref{...}`, `\eqref{...}`, `\autoref{...}`, `\cref{...}`,
/// `\Cref{...}`, or `\pageref{...}` in `text`, and return any labels in `floats` that are missing.
pub(crate) fn missing_float_refs(floats: &[String], text: &str) -> Vec<String> {
    if floats.is_empty() {
        return vec![];
    }
    let mut referenced = std::collections::HashSet::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            let cmd = &text[start..j];
            if matches!(cmd, "ref" | "eqref" | "autoref" | "cref" | "Cref" | "pageref") {
                let mut k = j;
                while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b'{' {
                    if let Some(rel_end) = text[k + 1..].find('}') {
                        let inner = &text[k + 1..k + 1 + rel_end];
                        for lbl in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                            referenced.insert(lbl.to_string());
                        }
                        i = k + 1 + rel_end + 1;
                        continue;
                    }
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    floats
        .iter()
        .map(|f| f.trim())
        .filter(|f| !f.is_empty() && !referenced.contains(*f))
        .map(str::to_string)
        .collect()
}

/// Bounded convergence tracker for `compose_one` (max 3 attempts):
/// prefers candidates with fewer `lore-notation` blocking errors first, then fewer total
/// remaining violations; stops early on 0 violations OR when total violations fail to strictly
/// decrease (preventing oscillation while keeping the lowest-violation draft).
#[derive(Debug)]
pub(crate) struct BoundedBest<T> {
    best: Option<((usize, usize), T)>,
    prev_total: Option<usize>,
}

impl<T> Default for BoundedBest<T> {
    fn default() -> Self {
        Self { best: None, prev_total: None }
    }
}

impl<T> BoundedBest<T> {
    /// Record an attempt with `(notation_blocking, total_violations)`.
    /// Returns `true` if the loop should stop early (converged to 0 or non-decreasing violations).
    pub(crate) fn record(&mut self, notation_blocking: usize, total_violations: usize, value: T) -> bool {
        let key = (notation_blocking, total_violations);
        let better = self.best.as_ref().is_none_or(|(best_key, _)| key < *best_key);
        if better {
            self.best = Some((key, value));
        }
        if key == (0, 0) {
            return true;
        }
        let stalled = self.prev_total.is_some_and(|prev| total_violations >= prev);
        self.prev_total = Some(total_violations);
        stalled
    }

    pub(crate) fn into_best(self) -> Option<T> {
        self.best.map(|(_, v)| v)
    }
}

/// LP-4: compact cross-section ledger of factual/numeric claims already stated in earlier sections
/// so `compose_one` references them concisely instead of repeating full parameter/metric descriptions.
// Without it a section repeats numbers that another section already stated.
pub(crate) fn stated_facts_ledger(other_drafts: &[String], current_section: &str) -> String {
    if other_drafts.is_empty() || current_section.eq_ignore_ascii_case("Abstract") {
        return String::new();
    }
    let mut facts: Vec<String> = Vec::new();
    for para in other_drafts {
        for raw_sent in para.split(". ") {
            let s = raw_sent.trim().trim_end_matches('.');
            if s.len() < 35 || s.len() > 260 {
                continue;
            }
            if !s.chars().any(|c| c.is_ascii_digit()) {
                continue;
            }
            if !facts.iter().any(|f| f == s) {
                facts.push(s.to_string());
                if facts.len() >= 8 {
                    break;
                }
            }
        }
        if facts.len() >= 8 {
            break;
        }
    }
    if facts.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nAlready stated in other sections (do NOT repeat verbatim; cite briefly if needed):\n");
    for f in facts {
        out.push_str("- ");
        out.push_str(&f);
        out.push('\n');
    }
    out
}

/// One paragraph, `k` of `count` in its section, through the phrase bank with every check of the
/// draft step (the notation registry, float `\ref` check, pending marks, record ids, banned words,
/// punctuation and sentence length, the abstract's length) in a bounded convergence loop (max 3
/// attempts) with deterministic guard fixes applied before counting remaining violations.
/// `earlier` = this section's paragraphs before it; `more` = extra instructions (骨架: the
/// block's purpose, the links to the paragraphs around it). Returns the paragraph and the
/// symbols the registry does not have.
/// The English the card and the 骨架 hold, for the marks.
pub(crate) async fn drafted_texts(s: &Shared, name: &str) -> String {
    let Ok(c) = ctx_scoped(s, name, None).await else { return String::new() };
    let Ok(sess) = load(&c.draft_dir) else { return String::new() };
    let mut out: Vec<String> = sess.record_card.iter().flat_map(|r| pc_core::draft::oddwords::card_texts(r)).map(|x| x.1.to_string()).collect();
    out.extend(sess.skeleton.iter().flat_map(|k| &k.sections).flat_map(|x| &x.blocks).flat_map(|b| &b.paras).map(|p| p.text.clone()));
    out.join("\n")
}

/// The name sheet's plain names the author has not confirmed yet, as they may stand in the text:
/// marked like a coined word, so he keeps or changes each once.
pub(crate) async fn proposed_names(s: &Shared, name: &str) -> Vec<String> {
    let Ok(c) = ctx_scoped(s, name, None).await else { return vec![] };
    let Ok(sess) = load(&c.draft_dir) else { return vec![] };
    let kept = crate::guard::coined_kept(&c.dir);
    let names = sess.record_card.iter().flat_map(|r| &r.terms).filter(|t| t.plain && !kept.iter().any(|k| k.eq_ignore_ascii_case(&t.paper)));
    let capital = |x: &str| {
        let mut c = x.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    };
    names.flat_map(|t| [t.paper.clone(), t.many.clone()]).filter(|x| !x.is_empty()).flat_map(|x| [capital(&x), x]).collect()
}

async fn compose_one(s: &Shared, c: &Ctx, sess: &Session, env: &ComposeEnv, p: &ds::OutlinePara, k: usize, count: usize, earlier: &[String], more: &str) -> Result<(ds::DraftPara, Vec<String>), String> {
    let first = compose_once(s, c, sess, env, p, k, count, earlier, more).await?;
    let words = crate::guard::coined(&c.ws, &c.dir, &first.0.text);
    if words.is_empty() {
        return Ok(first);
    }
    // returned once with the words named; what is left is kept and marked for the author
    let more = format!("{more}{}", pc_core::draft::oddwords::coined_note(&words));
    Ok(compose_once(s, c, sess, env, p, k, count, earlier, &more).await.unwrap_or(first))
}

/// The points, kind and length one paragraph asks the phrase bank with.
fn phrase_request(p: &ds::OutlinePara, section: &str, k: usize, count: usize, key_value: &str, turn: u64) -> ComposeRequest {
    let points = if p.en.is_empty() { p.zh.clone() } else { p.en.iter().map(|x| format!("- {x}")).collect::<Vec<_>>().join("\n") };
    let (mapped_fn, kind_hints) = pc_core::retrieve::map_kind(&p.kind);
    let mut tag_hints: Vec<String> = kind_hints.iter().map(|s| s.to_string()).collect();
    for kw in &p.keywords {
        let kw = kw.trim();
        if !kw.is_empty() && !tag_hints.iter().any(|h| h.eq_ignore_ascii_case(kw)) {
            tag_hints.push(kw.to_string());
        }
    }
    ComposeRequest {
        points,
        section: bank_section(section).into(),
        function: mapped_fn.map(str::to_string),
        min_words: 0,
        max_words: 0,
        language: "en".into(),
        before: None,
        after: None,
        key_value: Some(key_value.to_string()).filter(|k| !k.is_empty()),
        index: Some(k),
        count: Some(count),
        turn,
        tag_hints,
    }
}

fn para_key(c: &Ctx, section: &str, id: &str) -> String {
    match c.scope.chapter_id() {
        Some(cid) => format!("{cid}/{section}/{id}"),
        None => format!("{section}/{id}"),
    }
}

/// Every paragraph the phrase bank will serve, in paper order (with a confirmed card, Results and
/// Discussion are written from their rules instead), then the one being written if it is not there.
fn bank_paragraphs(c: &Ctx, sess: &Session, section: &str, p: &ds::OutlinePara, k: usize, count: usize) -> Vec<(String, ComposeRequest)> {
    let paper = c.dir.to_string_lossy();
    let request = |p: &ds::OutlinePara, section: &str, k: usize, count: usize| {
        let key = para_key(c, section, &p.id);
        let req = phrase_request(p, section, k, count, &c.key_value, pc_core::usage::seed(&[&paper, &key]));
        (key, req)
    };
    let carded = card::confirmed(sess).is_some();
    let ruled = |section: &str, pending: &[String]| carded && matches!(section, "Results" | "Discussion") && pending.is_empty();
    let mut out: Vec<(String, ComposeRequest)> = vec![];
    match sess.skeleton.as_ref().filter(|x| x.exists()) {
        Some(sk) => {
            for s in &sk.sections {
                let name = pc_core::draft::skeleton::old_section(s);
                let paras: Vec<_> = s.blocks.iter().flat_map(|b| &b.paras).collect();
                for (i, x) in paras.iter().enumerate().filter(|(_, x)| !ruled(name, &x.pending)) {
                    out.push(request(&pc_core::draft::skeleton::plan::outline_para(x), name, i, paras.len()));
                }
            }
        }
        None => {
            for name in ds::SECTIONS {
                let paras: Vec<_> = sess.outline.iter().filter(|o| o.section == name).flat_map(|o| &o.paras).collect();
                for (i, x) in paras.iter().enumerate().filter(|(_, x)| !ruled(name, &x.pending)) {
                    out.push(request(x, name, i, paras.len()));
                }
            }
        }
    }
    let mine = request(p, section, k, count);
    if !out.iter().any(|x| x.0 == mine.0) {
        out.push(mine);
    }
    out
}

/// Only retry when paragraph length is severely outside `checks.toml` bounds (>25% over max or
/// <50% of min). Minor drift outside bounds is recorded in `problems` without spending another LLM call.
// Without this threshold, a 1-word drift wastes a full rewrite call, while a runaway or stub paragraph slips through.
fn length_needs_retry(range: Option<lore_notation::punct::ParagraphRange>, n_words: usize) -> bool {
    let Some(r) = range else { return false };
    let severe_high = r.bounds.1 + (r.bounds.1 / 4).max(1);
    let severe_low = r.bounds.0 / 2;
    n_words > severe_high || (r.bounds.0 > 0 && n_words < severe_low)
}

#[allow(clippy::too_many_arguments)]
async fn compose_once(s: &Shared, c: &Ctx, sess: &Session, env: &ComposeEnv, p: &ds::OutlinePara, k: usize, count: usize, earlier: &[String], more: &str) -> Result<(ds::DraftPara, Vec<String>), String> {
    // every paragraph, from every route and background job, passes here
    card::gate(sess)?;
    let section = env.section.as_str();
    let is_abstract = env.is_abstract;
    let (min_words, max_words) = env.words;
    // the guide's sentence structures that fit this paragraph (not the author's voice)
    let guide_block = pc_core::patterns::block(&pc_core::patterns::select(&env.guide, &pc_core::patterns::Situation { section, function: &p.kind, index: k, count }));
    // within the section's range, a different slice for each paragraph (no three alike)
    let (min_words, max_words) = match &env.rules {
        // the range the leaf prompt asked for
        Some(_) => env.range.filter(|_| !is_abstract).map(|r| r.aim(k)).unwrap_or(env.words),
        None => env.range.map(|r| r.aim(k)).unwrap_or((min_words, max_words)),
    };
    // what this section and the other papers have already said (and this paragraph's last draft)
    let paper = c.dir.to_string_lossy().to_string();
    let para_key = para_key(c, section, &p.id);
    let usage = pc_core::usage::Usage::load(&c.ws);
    let seen = usage.seen(&paper, &para_key);
    // among equally used wordings the paper and the paragraph decide, not "the first one"
    let mut req = phrase_request(p, section, k, count, &c.key_value, pc_core::usage::seed(&[&paper, &para_key]));
    (req.min_words, req.max_words, req.before) = (min_words, max_words, earlier.last().cloned());
    let plan = bank_paragraphs(c, sess, section, p, k, count);
    // Speed: worked out from the outline by every call alike, so none waits for another to take its patterns.
    let taken = usage.taken(&paper, &para_key);
    let shared = pc_core::usage::Seen { elsewhere: seen.elsewhere.clone(), ..Default::default() };
    let (pts, refs, mut prompt, offered, published) = {
        let l = s.loaded.read().await;
        let Some(prof) = &l.profile else { return Err("profile not loaded".into()) };
        let pts = compose::parse_points(&req.points);
        let mut refs = compose::reserve(prof, &plan, &shared).remove(&para_key).unwrap_or_default();
        refs.retain(|h| !taken.contains(&h.phrase.id));
        // the style notes go in through compose_extra below, not twice
        let prompt = match &env.rules {
            // Without attaching author patterns here, the rules-leaf path drops the author's phrase bank.
            Some(r) => compose::with_patterns(compose::with_author_patterns(r.clone(), prof, &req, &refs, &seen), &guide_block),
            None => compose::with_patterns(compose::build_prompt_seen(prof, &req, &pts, &refs, "", &seen), &guide_block),
        };
        let offered: Vec<String> = compose::offered(prof, &req, &refs, &seen).into_iter().map(|c| c.key).collect();
        // his published sentences: never sent to the model, only compared with what comes back
        let published: Vec<(String, String)> = prof.phrases.iter().filter(|x| !x.example.trim().is_empty()).map(|x| (x.id.clone(), x.example.clone())).collect();
        (pts, refs, prompt, offered, published)
    };
    // Cached relevance-filtered L-Brain cards (when available and not explicitly disabled).
    let used_cards: Vec<String> = if env.rules.is_none() && crate::kb::rag_enabled(&c.ws) {
        let kb_query = format!("{} {} {} {}", p.kind, p.zh, p.en.join(" "), p.keywords.join(" "));
        let found = tokio::task::spawn_blocking(move || crate::kb::relevant_cards_for(&kb_query, 8)).await.unwrap_or_default();
        if !found.is_empty() {
            prompt = crate::kb::add_context(prompt, &found);
        }
        found.into_iter().map(|c| c.title).collect()
    } else {
        vec![]
    };
    let used_phrases: Vec<String> = refs.iter().map(|h| h.phrase.id.clone()).collect();
    let ledger_guard = stated_facts_ledger(&env.other_drafts, section);
    let methods_symbol_guard = if bank_section(section) == "Method" && !env.notation.entries.is_empty() {
        let syms: Vec<String> = env
            .notation
            .entries
            .iter()
            .take(24)
            .map(|e| format!("- {} ({})", e.latex.as_deref().unwrap_or(&e.id), e.meaning.as_deref().unwrap_or("")))
            .collect();
        format!("\nMethods symbol discipline (LP-5): Define every mathematical symbol used in equations or the workflow diagram on first appearance in prose. Registered notation:\n{}\n", syms.join("\n"))
    } else {
        String::new()
    };
    // Without it drafts carry [Author to confirm] notes into the paper and recite every table cell.
    let quality_guard = "\nDrafting discipline: Never emit editorial meta-commentary or placeholders like \"[Author to confirm...]\", \"to be filled\", \"are planned\", or \"misprint to be replaced\". In Results paragraphs, lead with the key finding and cite \\ref{tab:...}/\\ref{fig:...} rather than reciting every cell of a table verbatim. In Methods paragraphs, include core mathematical equations from the record with symbol definitions.\n";
    let extra = if env.rules.is_some() {
        // the journal's requirements hold for a rules paragraph too
        more.to_string() + &env.venue_extra + &env.guard.rule.prompt_line()
    } else {
        dp::compose_extra(p, &card::prompt_session(sess), section, &env.style, earlier, &env.mat.refs, &env.facts) + more + &env.venue_extra + &env.guard.rule.prompt_line() + quality_guard + &methods_symbol_guard + &ledger_guard
    };
    // the names the paragraph will meet
    let introduces = is_abstract || !["results", "discussion", "conclusion"].iter().any(|x| section.to_lowercase().starts_with(x));
    let extra = extra.clone() + &card::confirmed(sess).map(|r| pc_core::draft::names::sheet_line(r, &(prompt.user.clone() + &extra), introduces)).unwrap_or_default();
    let mut feedback = extra.clone();
    let mut tracker: BoundedBest<(ds::DraftPara, Vec<String>, Vec<String>)> = BoundedBest::default();
    let mut err = String::new();
    const MAX_ATTEMPTS: usize = 2;
    for attempt in 0..MAX_ATTEMPTS {
        let answer = match env.first_reply.as_ref().filter(|_| attempt == 0) {
            Some(r) => Ok(r.clone()),
            None => compose_call_with_retry(s, env, &prompt, &feedback).await,
        };
        let reply = match answer {
            Ok(reply) => reply,
            Err(e) if local_truncation(env.model.as_deref(), &e) => {
                if tracker.best.as_ref().is_some_and(|((blocking, _), _)| *blocking == 0) {
                    break;
                }
                if attempt + 1 == MAX_ATTEMPTS { return Err(e); }
                // Reuse the normal second pass, with the same evidence, labels,
                // local-only model selection and all existing output checks.
                feedback = format!("{extra}\nYour response was truncated. Return one concise paragraph as JSON. Keep required references, units and notation. Omit repetition.");
                continue;
            }
            Err(e) => return Err(e),
        };
        match compose::parse_draft(&reply) {
            Ok(mut d) => {
                let l = s.loaded.read().await;
                let Some(prof) = &l.profile else { break };
                let check = compose::check_draft(prof, &req, &pts, &refs, &mut d);
                drop(l);
                let used = compose::used_keys(&refs, &offered, &d);
                // a sentence that repeats one he published, or one of this paper's earlier paragraphs
                let again = said_before(&d, &published, &env.other_drafts, earlier);
                // ≤, −, ⁺… as LaTeX before the checks, so pdflatex never stops on them
                let text = lore_notation::unicode::prose_to_latex(&d.sentences.iter().map(|x| x.text.trim()).collect::<Vec<_>>().join(" "));
                // 999 pending convention: never leave orange \pending / \pendingdep marks in newly drafted prose.
                let text = pd::strip_marks_to_999(&text);
                if mismatched_prose(env.model.as_deref(), &req.language, &text) {
                    // Only freshly sampled text. Never translate an author's draft.
                    err = "本機模型未按英文要求撰寫，請核對本段。".into();
                    feedback = format!("{extra}\nWrite the paragraph in English. Keep the source numbers and reference keys unchanged.");
                    continue;
                }
                // Apply safe deterministic fixes BEFORE counting remaining violations.
                let (text, still_guard) = env.guard.finish(&text);
                // The registry's checks run on EVERY attempt (never accept dropped/invented macros).
                let mut ctx_texts = env.other_drafts.clone();
                // planned figures and tables the paper does not have yet: their labels resolve
                ctx_texts.extend(sess.figures.iter().flat_map(|f| f.kept()).filter(|f| !env.mat.floats.iter().any(|x| x.id == f.label)).map(pc_core::draft::figures::placeholder));
                ctx_texts.push(earlier.join("\n\n"));
                let nc = crate::notation::check(&c.dir, &env.notation, &env.check_opt, &ctx_texts, &text);
                // Every float label listed in `p.floats` must be referenced via \ref / \eqref.
                let missing_floats = missing_float_refs(&p.floats, &text);

                let mut problems = check.problems.clone();
                problems.extend(nc.shown.iter().map(|m| format!("對照表：{m}")));
                problems.extend(missing_floats.iter().map(|lbl| format!("未引用圖表：{lbl}")));
                problems.extend(again.iter().map(|(w, published)| if *published { format!("和你發表過的句子重複：「{w}」") } else { format!("和這篇前面的句子重複：「{w}」") }));
                // the record's ids (E1, T2…) are the discussion's, never the paper's
                // only ids the record really has (a vertebra "T12" or a slice "P1" in a paper is prose)
                let known_rec = ca::known_ids(sess);
                let leaked: Vec<String> = dp::leaked_ids(&text).into_iter().filter(|id| known_rec.contains(id)).collect();
                problems.extend(leaked.iter().map(|id| format!("草稿寫出了記錄的編號 {id}")));
                // the abstract's word limit is the journal's, counted, not trusted
                let n_words = pc_core::text::strip_latex(&text).split_whitespace().count();
                let too_long = is_abstract && n_words > max_words;
                if too_long {
                    problems.push(format!("摘要 {n_words} 字，超過 {max_words}"));
                }
                // his own words from the interview: a word he banned is a hard failure
                let banned = pc_core::draft::notes::banned_in(&pc_core::draft::notes::for_paragraph(sess, section, p), &text);
                problems.extend(banned.iter().map(|w| format!("用了訪談裡說不要的「{w}」")));
                let length = env.range.and_then(|r| r.problem(&text));
                if let Some(l) = &length {
                    problems.push(format!("段落長度：{l}"));
                }
                problems.extend(crate::guard::flags(&still_guard));

                let mut why: Vec<String> = check.problems.clone();
                let recap = crate::guard::recap::check(&c.ws, sess, section, &text);
                if let Some(note) = &recap {
                    problems.push(note.clone());
                    why.push(note.clone());
                }
                why.extend(nc.blocking.iter().cloned());
                why.extend(missing_floats.iter().map(|lbl| {
                    let cmd = if lbl.starts_with("eq:") { format!("\\eqref{{{lbl}}}") } else { format!("\\ref{{{lbl}}}") };
                    format!("this paragraph presents {lbl} but does not reference it: include {cmd} in the prose")
                }));
                why.extend(leaked.iter().map(|id| format!("the text names the record's id {id}: the reader never saw the record; describe the experiment or table in words (or \\ref the table)")));
                why.extend(again.iter().map(|(w, published)| {
                    let whose = if *published { "a sentence the author already published" } else { "an earlier sentence of this paper" };
                    format!("the words \"{w}\" repeat {whose}: say it another way, with another verb and another order of parts")
                }));
                if !still_guard.is_empty() {
                    why.push(lore_notation::punct::repair_note(&still_guard));
                }
                if !banned.is_empty() {
                    why.push(format!("the author said never to use: {}", banned.join(", ")));
                }
                if let Some(l) = &length {
                    why.push(format!("this paragraph has {l}"));
                }
                if too_long {
                    why.push(format!("the abstract has {n_words} words; the journal allows at most {max_words}: cut it to {min_words}–{max_words} words"));
                }

                let draft_para = ds::DraftPara {
                    pending: lore_notation::pending::ids(&text).into_iter().collect(),
                    para: p.id.clone(),
                    text,
                    problems,
                    used_cards: used_cards.clone(),
                    used_phrases: used_phrases.clone(),
                };
                // Only force a second full LLM call for real structural/blocking defects (not minor
                // soft warnings or slight length drift), keeping multi-section generation fast and crisp.
                let severe_length = length_needs_retry(env.range, n_words);
                let retry_triggers = nc.blocking.len()
                    + usize::from(recap.is_some())
                    + missing_floats.len()
                    + leaked.len()
                    + banned.len()
                    + again.iter().filter(|(_, published)| *published).count()
                    + usize::from(too_long)
                    + usize::from(severe_length)
                    + still_guard.len();
                let stop = tracker.record(nc.blocking.len(), retry_triggers, (draft_para, used, nc.new_symbols));
                if stop {
                    break;
                }
                feedback = format!("{extra}\nYour previous answer still had problems: {}. Fix only these remaining issues.", why.join("; "));
            }
            Err(e) => {
                err = e;
                feedback = format!("{extra}\nReply with the JSON object only.");
            }
        }
    }
    match tracker.into_best() {
        Some((d, used, new_symbols)) => {
            remember_used(&c.ws, &paper, &para_key, used);
            Ok((d, new_symbols))
        }
        None => Err(format!("{}：{err}", p.id)),
    }
}

fn mismatched_prose(model: Option<&str>, lang: &str, text: &str) -> bool {
    if !lang.starts_with("en") || !model.is_some_and(|m| m.starts_with("local:") && m.len() > 6) {
        return false;
    }
    let ideographs = text.chars().filter(|c| ('一'..='鿿').contains(c)).count();
    ideographs >= 8 && ideographs > text.chars().filter(char::is_ascii_alphabetic).count()
}

fn local_truncation(model: Option<&str>, error: &str) -> bool {
    model.is_some_and(|m| m.strip_prefix("local:").is_some_and(|id| !id.trim().is_empty()))
        && error.contains("max_tokens")
        && (error.contains("截斷") || error.to_ascii_lowercase().contains("truncat"))
}

fn is_transient_llm_error(err: &str) -> bool {
    let l = err.to_ascii_lowercase();
    [
        "empty conversation id",
        "failed to start conversation",
        "timed out",
        "timeout",
        "connection",
        "reset by peer",
        "broken pipe",
        "unexpected eof",
        "temporarily unavailable",
        "502",
        "503",
        "504",
        "429",
        "rate limit",
        "overloaded",
    ]
    .iter()
    .any(|k| l.contains(k))
}

async fn compose_call_with_retry(
    s: &Shared,
    env: &ComposeEnv,
    prompt: &compose::Prompt,
    feedback: &str,
) -> Result<String, String> {
    const MAX_NET_RETRIES: usize = 3;
    let mut last_err = String::new();
    for retry in 0..MAX_NET_RETRIES {
        let res = if let Some(m) = env.model.as_deref() {
            engine::raw(&engines(s), "pc-compose-paragraph", Some(m), prompt, Some(feedback), compose::reply_schema())
                .await
                .map(|(r, _)| r)
        } else if env.engine.is_some() {
            writing_complete(s, "pc-compose-paragraph", env.engine, prompt, Some(feedback), Some(compose::reply_schema())).await
        } else {
            engine::raw(&engines(s), "pc-compose-paragraph", None, prompt, Some(feedback), compose::reply_schema())
                .await
                .map(|(r, _)| r)
        };
        match res {
            Ok(reply) => return Ok(reply),
            Err(e) => {
                if retry + 1 < MAX_NET_RETRIES && is_transient_llm_error(&e) {
                    let delay_secs = [2u64, 5, 10][retry.min(2)];
                    tokio::time::sleep(std::time::Duration::from_secs(delay_secs)).await;
                    last_err = e;
                    continue;
                }
                return Err(e);
            }
        }
    }
    Err(last_err)
}

/// Checkpoint partial or complete drafted paragraphs for one section into `session.json` so a
/// transient disconnect never loses already-completed paragraphs.
// Speed: a cut-off run resumes from the saved paragraphs instead of starting over.
async fn checkpoint_draft_section(
    draft_dir: &Path,
    section: &str,
    out: &[ds::DraftPara],
    new_symbols: &[String],
    engine: &str,
    baseline: &mut Session,
    first_write: bool,
) -> Result<(), String> {
    let _g = LOCK.lock().await;
    let mut sess = load(draft_dir).map_err(|_| "讀取草稿失敗".to_string())?;
    // Parallel workers can change other sections. Only compare our own draft
    // and its source, then save into the live session under the same lock.
    let previous = baseline.drafts.iter().find(|d| d.section == section);
    if !same_plan(&baseline.outline, &sess.outline, section)
        || baseline.skeleton.as_ref().map(|k| k.rev) != sess.skeleton.as_ref().map(|k| k.rev)
        || previous != sess.drafts.iter().find(|d| d.section == section)
    {
        return Err(format!("{section} 的骨架或草稿已變更，已停止寫入，請重新載入。"));
    }
    if first_write && previous.is_some_and(|d| !out.starts_with(&d.paras)) {
        ds::snapshot_in(draft_dir)?;
    }
    sess.drafts.retain(|d| d.section != section);
    let mut syms = new_symbols.to_vec();
    syms.sort();
    syms.dedup();
    sess.drafts.push(ds::DraftSection {
        section: section.to_string(),
        paras: out.to_vec(),
        new_symbols: syms,
        engine: engine.to_string(),
        placed: false,
    });
    sess.drafts.sort_by_key(|d| ds::SECTIONS.iter().position(|x| *x == d.section));
    if sess.phase < Phase::Draft {
        sess.phase = Phase::Draft;
    }
    save(draft_dir, &sess).map_err(|_| "儲存草稿失敗".to_string())?;
    baseline.drafts = sess.drafts;
    Ok(())
}

async fn compose_section_resilient(
    s: &Shared,
    c: &Ctx,
    section: &str,
    engine_choice: Option<EngineChoice>,
    mref: Option<String>,
    resume: bool,
) -> Result<usize, String> {
    let mut baseline = load(&c.draft_dir).map_err(|_| "讀取草稿失敗".to_string())?;
    let sess = reading(baseline.clone());
    if resume && sess.drafts.iter().any(|d| d.section == section && stale(d)) {
        return Err(format!("{section} {CHANGED_PLAN}"));
    }
    let is_abstract = section == "Abstract";
    let paras: Vec<ds::OutlinePara> = if is_abstract {
        if sess.claims.is_empty() && sess.outline.is_empty() {
            return Err("先在骨架排出段落".into());
        }
        vec![topaper::abstract_para(&sess, &c.key_value)]
    } else {
        sess.outline.iter().filter(|o| o.section == section).flat_map(|o| o.paras.clone()).collect()
    };
    if paras.is_empty() {
        return Err(format!("{section} 在骨架裡還沒有段落"));
    }
    let env = compose_env(s, c, &sess, section, engine_choice, mref.clone()).await;
    let engine_lbl = if let Some(m) = mref.as_deref() {
        pc_core::draft::fallback::engine_label(m)
    } else {
        match resolve_engine(s, engine_choice).await {
            Some(EngineChoice::Local) => "本機".to_string(),
            Some(_) => pc_core::draft::fallback::engine_label(&format!("claude:{}", s.llm.model())),
            None => String::new(),
        }
    };

    // Resume support: keep already-drafted paragraphs whose ids match the current outline.
    let existing: std::collections::HashMap<String, ds::DraftPara> = if resume {
        sess.drafts
            .iter()
            .find(|d| d.section == section)
            .map(|d| d.paras.iter().map(|p| (p.para.clone(), p.clone())).collect())
            .unwrap_or_default()
    } else {
        std::collections::HashMap::new()
    };

    let mut new_symbols: Vec<String> = vec![];
    let mut out: Vec<ds::DraftPara> = vec![];
    forget_removed(&c.ws, &c.dir, section, &paras.iter().map(|p| p.id.as_str()).collect::<Vec<_>>());
    let mut cancel = cancel_rx(s, &c.draft_dir);
    let mut first_write = true;

    for (k, p) in paras.iter().enumerate() {
        if let Some(prev) = existing.get(&p.id) {
            if !prev.text.trim().is_empty() {
                out.push(prev.clone());
                continue;
            }
        }
        let earlier: Vec<String> = out.iter().map(|d| d.text.clone()).collect();
        let res = tokio::select! {
            _ = wait_cancel(&mut cancel) => return Err("已取消".into()),
            res = compose_one(s, c, &sess, &env, p, k, paras.len(), &earlier, "") => res,
        };
        match res {
            Ok((d, syms)) => {
                new_symbols.extend(syms);
                out.push(d);
                // Persist per-paragraph checkpoint immediately so disconnects never lose completed work.
                checkpoint_draft_section(&c.draft_dir, section, &out, &new_symbols, &engine_lbl, &mut baseline, first_write).await?;
                first_write = false;
            }
            Err(e) => return Err(e),
        }
    }
    // An entirely resumed draft is already saved. Keep its placement flag,
    // symbols and engine instead of replacing its metadata with this run's.
    if !first_write {
        checkpoint_draft_section(&c.draft_dir, section, &out, &new_symbols, &engine_lbl, &mut baseline, false).await?;
    }
    Ok(out.len())
}

#[derive(Deserialize, Default)]
struct ComposeAllBody {
    /// Sections to compose; defaults to all outlined body sections + Abstract.
    #[serde(default)]
    sections: Vec<String>,
    /// Bounded parallel section workers (default 3, clamped 1..=5).
    #[serde(default)]
    concurrency: Option<usize>,
    /// Resume from already-checkpointed paragraphs (default true).
    #[serde(default = "default_true")]
    resume: bool,
    #[serde(default)]
    engine: Option<EngineChoice>,
    #[serde(default)]
    model: Option<String>,
}

fn default_true() -> bool {
    true
}

/// Section-parallel resilient prose composer:
/// - Keeps outline/skeleton single-threaded and logically unified.
/// - Composes body sections (`Introduction`, `Methods`, `Results`, `Discussion`, `Conclusion`)
///   in parallel with bounded concurrency (keeping sequential `&earlier` paragraph flow INSIDE each section),
///   with per-paragraph transient retry and immediate checkpoint persistence.
/// - Composes `Abstract` AFTER body sections finish so it summarizes the real drafted manuscript.
/// - Runs one unified cross-manuscript `lore-notation` consistency check across all drafted sections.
async fn run_compose_all(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    AxQuery(q): AxQuery<ChapterQuery>,
    body: Option<Json<ComposeAllBody>>,
) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    tri!(card::gate(&tri!(load(&c.draft_dir))).map_err(bad));
    if !has_writing_engine_for(&s, b.engine, mref.as_deref()).await {
        return bad("沒有可用的寫作引擎");
    }
    if s.loaded.read().await.profile.is_none() {
        return (StatusCode::SERVICE_UNAVAILABLE, "profile not loaded").into_response();
    }
    let sess = reading(tri!(load(&c.draft_dir)));
    let requested: Vec<String> = if b.sections.is_empty() {
        let mut secs: Vec<String> = ds::SECTIONS
            .iter()
            .filter(|sec| sess.outline.iter().any(|o| o.section == **sec && !o.paras.is_empty()))
            .map(|x| (*x).to_string())
            .collect();
        secs.push("Abstract".into());
        secs
    } else {
        b.sections.clone()
    };

    let want_abstract = requested.iter().any(|x| x == "Abstract");
    let body_sections: Vec<String> = requested.into_iter().filter(|x| x != "Abstract").collect();
    let concurrency = b.concurrency.unwrap_or(3).clamp(1, 5);
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(concurrency));

    // Phase A: parallel body sections (sequential paragraphs inside each section).
    let mut handles = Vec::new();
    for sec in body_sections {
        let permit = sem.clone().acquire_owned().await.expect("semaphore");
        let s_cl = s.clone();
        let c_cl = c.clone();
        let m_cl = mref.clone();
        let eng = b.engine;
        let resume = b.resume;
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let res = compose_section_resilient(&s_cl, &c_cl, &sec, eng, m_cl, resume).await;
            (sec, res)
        }));
    }

    let mut sections_done = Vec::new();
    let mut failed = Vec::new();
    for h in handles {
        match h.await {
            Ok((sec, Ok(n))) => sections_done.push(serde_json::json!({ "section": sec, "paragraphs": n })),
            Ok((sec, Err(e))) => failed.push(serde_json::json!({ "section": sec, "error": e })),
            Err(e) => failed.push(serde_json::json!({ "section": "unknown", "error": e.to_string() })),
        }
    }

    // Phase B: Abstract after body sections converge.
    if want_abstract && failed.is_empty() {
        match compose_section_resilient(&s, &c, "Abstract", b.engine, mref.clone(), b.resume).await {
            Ok(n) => sections_done.push(serde_json::json!({ "section": "Abstract", "paragraphs": n })),
            Err(e) => failed.push(serde_json::json!({ "section": "Abstract", "error": e })),
        }
    }

    // Phase C: Unified cross-manuscript notation / variable / equation / ref consistency sweep.
    let final_sess = tri!(load(&c.draft_dir));
    let not = crate::notation::load(&c.ws, &c.dir);
    let opt = crate::notation::options(&c.ws, &c.dir);
    let all_draft_text: String = final_sess
        .drafts
        .iter()
        .flat_map(|d| d.paras.iter().map(|p| p.text.as_str()))
        .collect::<Vec<_>>()
        .join("\n\n");
    let checked = crate::notation::check(&c.dir, &not, &opt, &[], &all_draft_text);
    let mut cross_section_issues = checked.blocking;
    cross_section_issues.extend(checked.shown);

    Json(serde_json::json!({
        "ok": failed.is_empty(),
        "concurrency": concurrency,
        "sections_done": sections_done,
        "failed": failed,
        "cross_section_issues": cross_section_issues,
    }))
    .into_response()
}

/// Draft one section paragraph by paragraph through the phrase bank (the
/// same tone lock as 寫作), with the outline's unit plan, the claim register
/// and the author's style notes as extra instructions.
async fn run_compose(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<ComposeDraftBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let is_abstract = b.section == "Abstract";
    if !ds::SECTIONS.contains(&b.section.as_str()) && !is_abstract {
        return bad("未知的章節");
    }
    tri!(card::gate(&tri!(load(&c.draft_dir))).map_err(bad));
    if !has_writing_engine_for(&s, b.engine, mref.as_deref()).await {
        return bad("沒有可用的寫作引擎");
    }
    if s.loaded.read().await.profile.is_none() {
        return (StatusCode::SERVICE_UNAVAILABLE, "profile not loaded").into_response();
    }
    if let Err(e) = compose_section_resilient(&s, &c, &b.section, b.engine, mref, false).await {
        return bad(&e);
    }
    let sess = tri!(load(&c.draft_dir));
    tri!(view(&c, &sess))
}

#[derive(Deserialize, Default)]
struct InsertDraftBody {
    /// One drafted section ("Methods", "Abstract"); none = every drafted section.
    #[serde(default)]
    section: Option<String>,
}

/// 放進論文: the drafts into the paper's section files and the abstract into the title block,
/// or (when `?chapter=<cid>` is set) directly into the chapter's `chapters/<cid>.tex` file.
async fn insert_drafts(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<InsertDraftBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let profile = doc_profile(&c);
    // card tables are laid out before the lock: TeX and a model never hold it
    let before = tri!(load(&c.draft_dir));
    let (tables, mut warnings) = table_loop::prepare_for_place(&s, &c, &before).await;
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    tri!(card::gate(&sess).map_err(bad));
    let source = if matches!(profile, pc_core::draft::skeleton::plan::DocProfile::BookChapter { .. }) && sess.skeleton.as_ref().is_some_and(|k| k.exists()) {
        sess.clone()
    } else {
        let s = reading(sess.clone());
        if s.drafts.is_empty() {
            return bad("還沒有草稿");
        }
        s
    };
    if let Some(d) = source.drafts.iter().find(|d| b.section.as_ref().is_none_or(|sec| sec == &d.section) && stale(d)) {
        return bad(&format!("{} {CHANGED_PLAN}", d.section));
    }
    let placed = tri!(topaper::place_prepared(&c.dir, &c.draft_dir, Some(&c.ws), &topaper::venue_of(&c), &source, b.section.as_deref(), &profile, &tables).map_err(|e| bad(&e)));
    warnings.extend(placed.notation_warnings.iter().cloned());
    if c.scope.chapter_id().is_none() {
        // Keep pc-refs.bib synchronized with every newly inserted \cite{...} key from the library
        // so compiling (in L-Paper or externally) never produces `[?]` for known library references.
        if let Ok(bib_out) = crate::write_paper_bib(&c.ws, &c.dir) {
            if !bib_out.missing.is_empty() {
                eprintln!("L-Paper: draft/insert: missing bib keys not in library: {:?}", bib_out.missing);
            }
        }
    }
    for d in sess.drafts.iter_mut().filter(|d| placed.sections.iter().any(|(x, _)| *x == d.section)) {
        d.placed = true;
    }
    card::keep_recheck(&mut sess, &placed.rechecked, &placed.recheck);
    tri!(save(&c.draft_dir, &sess));
    drop(_g);
    warnings.extend(table_loop::finalize_table_notes(&c.dir, Some(&c.ws)).await);
    // what the card's findings do not already keep
    let apart: Vec<String> = warnings.iter().filter(|w| !placed.recheck.iter().any(|f| &f.detail == *w)).cloned().collect();
    skeleton::note_warnings(&c, &apart).await;
    let sess = tri!(load(&c.draft_dir));
    tri!(view_with(&c, &sess, warnings))
}

// ── Step 8 ──────────────────────────────────────────────

async fn run_audit(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<ModelBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    // 骨架: the skeleton read in the shapes this step takes
    let sess = reading(tri!(load(&c.draft_dir)));
    if sess.drafts.is_empty() {
        return bad("先在骨架寫出文字");
    }
    let lens = tri!(lens_for(&c.ws, &sess));
    let (_, mtext) = material_of(&c);
    let venue = topaper::venue_of(&c);
    let mut cancel = cancel_rx(&s, &c.draft_dir);
    let eng = engines(&s);
    let audit_style = style_text(&c.ws) + &venue.checklist();
    let (findings, used) = tokio::select! {
        _ = wait_cancel(&mut cancel) => return bad("已取消"),
        res = engine::audit(&eng, &c.key_value, &sess, &lens, &audit_style, &mtext, mref.as_deref()) => {
            tri!(res.map_err(|e| bad(&e)))
        }
    };
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    // marked pending text is never a missing number or an overclaim
    sess.audit = pd::filter_findings(findings, &sess);
    let recaps = crate::guard::recap::findings(&c.ws, &reading(sess.clone()));
    sess.audit.extend(recaps);
    // the journal's requirements, checked by the code (abstract length, keywords, statements) — papers only
    if c.scope.chapter_id().is_none() {
        let n = sess.audit.len();
        for (k, mut f) in topaper::requirement_findings(&c.dir, &venue, &reading(sess.clone())).into_iter().enumerate() {
            f.id = format!("r{}", n + k + 1);
            sess.audit.push(f);
        }
    }
    // 圖表規劃 against the journal's habit (warnings)
    let n = sess.audit.len();
    for (k, w) in sess.figures.as_ref().map(|f| f.count_warnings()).unwrap_or_default().into_iter().enumerate() {
        sess.audit.push(ds::Finding { id: format!("g{}", n + k + 1), kind: "venue".into(), para: String::new(), quote: String::new(), why: format!("圖表規劃：{w}"), ask: String::new(), resolved: false });
    }
    // the author's punctuation and sentence rules over the whole paper, his own text too (warnings: he decides)
    let rules = s.loaded.read().await.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default();
    let n = sess.audit.len();
    for (k, (at, why)) in crate::guard::audit(&crate::guard::load(&c.ws, Some(&c.dir), &rules), &c.dir).into_iter().enumerate() {
        sess.audit.push(ds::Finding { id: format!("u{}", n + k + 1), kind: "punctuation".into(), para: at, quote: String::new(), why, ask: String::new(), resolved: false });
    }
    sess.engines.insert("audit".into(), used);
    sess.phase = Phase::Audit;
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct AuditEdit {
    /// Additional paragraph-specific review notes, never replacements for prose.
    #[serde(default)]
    comments: Vec<ds::Finding>,
    #[serde(default)]
    /// Finding id → resolved.
    resolved: std::collections::HashMap<String, bool>,
}

async fn put_audit(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<AuditEdit>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    if !b.comments.is_empty() {
        let current = reading(sess.clone());
        tri!(crate::guard::reviewer::append(&mut sess.audit, &current.drafts, b.comments).map_err(|e| bad(&e)));
    }
    for f in &mut sess.audit {
        if let Some(r) = b.resolved.get(&f.id) {
            f.resolved = *r;
        }
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize, Default)]
struct AuditApplyBody {
    /// Route this explicit request through the composition model picker.
    #[serde(default)]
    model: Option<String>,
    /// Specific finding ids (`["f1", "f2"]`); empty = all unresolved fixable findings.
    #[serde(default)]
    ids: Vec<String>,
    /// Maximum number of affected paragraphs to revise in one batch (default 12).
    #[serde(default)]
    max_paras: Option<usize>,
    /// When true, immediately re-place revised sections into `sections/*.tex`.
    #[serde(default)]
    place: bool,
}

/// Select unresolved findings that can be fixed in prose without inventing external facts (LP-1).
pub(crate) fn select_fixable_findings<'a>(audit: &'a [ds::Finding], ids: &[String]) -> Vec<&'a ds::Finding> {
    let want_all = ids.is_empty();
    let priority = |kind: &str| -> u8 {
        match kind {
            "contradiction" => 0,
            "overclaim" => 1,
            "missing-number" => 2,
            "repeat" => 3,
            "buried-origin" => 4,
            "venue" => 5,
            "generic" => 6,
            _ => 7,
        }
    };
    let mut picked: Vec<&ds::Finding> = audit
        .iter()
        .filter(|f| {
            !f.resolved
                && !f.para.trim().is_empty()
                && (if want_all { true } else { ids.iter().any(|x| x == &f.id) })
        })
        .collect();
    picked.sort_by_key(|f| (priority(&f.kind), f.id.clone()));
    picked
}

/// Unwrap structured `{"text": "..."}` replies from `pc-draft-revise`, handling accidental
/// double-wrapped JSON envelopes and stray literal `\n` escapes that would break LaTeX.
pub(crate) fn unwrap_revised_text(reply: &str) -> Option<String> {
    let trimmed = reply.trim();
    let json_slice = trimmed
        .find('{')
        .and_then(|s| trimmed.rfind('}').map(|e| &trimmed[s..=e]))
        .unwrap_or(trimmed);
    let mut cur = serde_json::from_str::<serde_json::Value>(json_slice)
        .ok()
        .and_then(|v| v.get("text").and_then(|t| t.as_str()).map(|s| s.trim().to_string()))?;
    for _ in 0..3 {
        let t = cur.trim();
        if !(t.starts_with('{') && t.ends_with('}')) {
            break;
        }
        let parsed = serde_json::from_str::<serde_json::Value>(t)
            .or_else(|_| serde_json::from_str::<serde_json::Value>(&t.replace('\n', "\\n")));
        match parsed.ok().and_then(|v| v.get("text").and_then(|x| x.as_str()).map(|s| s.trim().to_string())) {
            Some(inner) if !inner.is_empty() => cur = inner,
            _ => break,
        }
    }
    // Guard against stray literal `\n` (not part of `\nu`, `\neq`, `\nabla`, `\noindent`, etc.).
    let chars: Vec<char> = cur.chars().collect();
    let mut clean = String::with_capacity(cur.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] == 'n' {
            let next_is_letter = chars.get(i + 2).is_some_and(|c| c.is_ascii_alphabetic());
            if !next_is_letter {
                clean.push('\n');
                i += 2;
                continue;
            }
        }
        clean.push(chars[i]);
        i += 1;
    }
    let out = clean.trim().to_string();
    if out.is_empty() { None } else { Some(out) }
}

// Preserve reference keys and multiplicity even if a sentence moves.
fn audit_anchors(text: &str) -> Vec<&str> {
    let mut anchors: Vec<_> = text.split('\\').skip(1).filter_map(|cmd| {
        let name = &cmd[..cmd.bytes().take_while(u8::is_ascii_alphabetic).count()];
        if !(name.contains("cite") || name.ends_with("ref") || matches!(name, "label" | "pending" | "pendingdep")) {
            return None;
        }
        Some(cmd.split_once('}').map_or(cmd, |(anchor, _)| anchor))
    }).collect();
    anchors.sort_unstable();
    anchors
}

// Keep signs, percentages and single-digit counts. A number in an author's
// style examples does not constitute evidence for the current experiment.
fn audit_values(text: &str) -> Vec<String> {
    let text = text.replace('−', "-").replace("\\%", "%").replace("{,}", ",");
    let bytes = text.as_bytes();
    let mut values = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        // TeX uses two hyphens for an en dash between numeric endpoints.
        // Keep unary minus (including a negative upper endpoint) intact.
        let range = i >= 3 && &bytes[i - 2..i] == b"--"
            && (bytes[i - 3].is_ascii_digit() || bytes[i - 3] == b'%');
        let start = if !range && i > 0 && matches!(bytes[i - 1], b'+' | b'-' | b'.') { i - 1 } else { i };
        while i < bytes.len() && (bytes[i].is_ascii_digit() ||
            (matches!(bytes[i], b'.' | b',') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))) {
            i += 1;
        }
        if bytes.get(i) == Some(&b'%') { i += 1; }
        values.push(text[start..i].to_owned());
    }
    values
}

fn audit_evidence(
    before: &str,
    after: &str,
    findings: &[ds::Finding],
    record: &std::collections::HashSet<String>,
) -> Result<(), &'static str> {
    if audit_anchors(before) != audit_anchors(after) {
        return Err("引用、交叉參照或待補標記有變動");
    }
    let requested: Vec<_> = findings.iter().flat_map(|f| audit_values(&f.why)).collect();
    let mut removed = audit_values(before);
    for value in audit_values(after) {
        if let Some(i) = removed.iter().position(|n| *n == value) {
            removed.swap_remove(i);
        } else if !record.contains(&value) || !requested.contains(&value) {
            return Err("新增數字缺乏對應的審稿意見或實驗紀錄");
        }
    }
    let can_trim = findings.iter().any(|f| matches!(f.kind.as_str(), "repeat" | "overclaim" | "contradiction"));
    if removed.iter().any(|n| n == "999" || (!can_trim && !requested.contains(n))) {
        return Err("刪除了未要求修改的數字或待補值");
    }
    Ok(())
}

fn audit_plan(session: &Session, section: &str, id: &str, key_value: &str) -> String {
    let plan = if section == "Abstract" {
        Some(topaper::abstract_para(session, key_value))
    } else {
        session.outline.iter().filter(|o| o.section == section).flat_map(|s| &s.paras).find(|p| p.id == id).cloned()
    };
    plan.map(|p| format!("{}\n{}\n{}\n{}", p.kind, p.plan, p.zh, p.en.join("\n"))).unwrap_or_default()
}

fn audit_unchanged(initial: &Session, current: &Session, section: &str, id: &str, before: &str, findings: &[String]) -> bool {
    same_plan(&initial.outline, &current.outline, section)
        && current.drafts.iter().filter(|d| d.section == section).flat_map(|d| &d.paras).any(|p| p.para == id && p.text == before)
        && findings.iter().all(|fid| initial.audit.iter().find(|f| f.id == *fid).is_some_and(|f| current.audit.contains(f)))
}

/// LP-1: closed-loop audit-to-revision handler (`POST /api/papers/{name}/draft/audit/apply`).
async fn audit_apply(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    AxQuery(q): AxQuery<ChapterQuery>,
    body: Option<Json<AuditApplyBody>>,
) -> Resp {
    use futures_util::stream::{self, StreamExt};
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let model = tri!(model_ref(b.model.as_deref()));
    let max_paras = b.max_paras.unwrap_or(12).clamp(1, 30);
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);

    let (sess, grouped): (Session, Vec<(String, String, String, Vec<ds::Finding>)>) = {
        let _g = LOCK.lock().await;
        let sess = reading(tri!(load(&c.draft_dir)));
        tri!(card::gate(&sess).map_err(bad));
        let picked = select_fixable_findings(&sess.audit, &b.ids);
        if picked.is_empty() {
            return Json(serde_json::json!({
                "applied_paras": 0,
                "resolved_findings": 0,
                "remaining_unresolved": sess.audit.iter().filter(|f| !f.resolved).count(),
                "diffs": [],
                "skipped": [],
            }))
            .into_response();
        }
        let mut by_para: std::collections::BTreeMap<String, Vec<ds::Finding>> = std::collections::BTreeMap::new();
        for f in picked {
            by_para.entry(f.para.trim().to_string()).or_default().push(f.clone());
        }
        let mut tasks = Vec::new();
        for (pid, findings) in by_para {
            if tasks.len() >= max_paras {
                break;
            }
            let current = sess.drafts.iter().find_map(|d| {
                d.paras.iter().find(|p| p.para == pid && !p.text.trim().is_empty()).map(|p| (d.section.clone(), p.text.clone()))
            });
            if let Some((sec_title, text)) = current {
                tasks.push((pid, sec_title, text, findings));
            }
        }
        (sess, tasks)
    };

    if grouped.is_empty() {
        return Json(serde_json::json!({
            "applied_paras": 0,
            "resolved_findings": 0,
            "remaining_unresolved": sess.audit.iter().filter(|f| !f.resolved).count(),
            "diffs": [],
            "skipped": [],
        }))
        .into_response();
    }

    let schema = serde_json::json!({
        "type": "object",
        "properties": { "text": { "type": "string" } },
        "required": ["text"]
    });
    let facts_clip = card::block(&c.draft_dir, &sess).unwrap_or_else(|| dp::record_facts(&sess, &ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX), FACTS_CHARS_CLOUD));

    let venue = topaper::venue_of(&c);
    let style = style_text(&c.ws);
    let record: std::collections::HashSet<_> = audit_values(&facts_clip).into_iter().collect();
    let results: Vec<_> = stream::iter(grouped)
        .map(|(pid, sec_title, before, findings)| {
            let s = s.clone();
            let schema = schema.clone();
            let model = model.as_deref();
            let plan = audit_plan(&sess, &sec_title, &pid, &c.key_value);
            let mut section_style = venue.section(&sec_title);
            let limit = venue.abstract_max;
            if sec_title == "Abstract" {
                section_style.push_str(&topaper::abstract_rules(&venue));
            }
            let (facts_clip, style, record) = (&facts_clip, &style, &record);
            async move {
                let mut issues_txt = String::new();
                let mut fids = Vec::new();
                for f in &findings {
                    fids.push(f.id.clone());
                    issues_txt.push_str(&format!("- [{}] {}", f.kind, f.why.trim()));
                    if !f.quote.trim().is_empty() {
                        issues_txt.push_str(&format!(" (quote: \"{}\")", f.quote.trim()));
                    }
                    issues_txt.push('\n');
                }
                let prompt = pc_core::compose::Prompt {
                    system: "You revise ONE academic LaTeX paragraph to resolve specific peer-review audit findings. \
Keep all valid experimental numbers, \\ref{...}, \\eqref{...}, \\cite{...}, and \\label{...} intact. \
Tone down overclaims, resolve contradictions against the record, remove verbatim repetition, and NEVER invent new numbers or citations. \
Change only the selected findings. Keep the paragraph purpose and the author's reasoning. \
Drop redundant values for a repetition finding while retaining key comparisons. Keep pending values pending. \
A new number must be explicitly requested in a finding and supported in the record. Style examples are never evidence. \
Never output editorial placeholders or meta-comments. \
Put ONLY the plain revised LaTeX paragraph prose inside the schema's text field (never nest another JSON object inside text)."
                        .into(),
                    user: format!(
                        "Author style:\n{style}\nJournal guidance:\n{section_style}\nOriginal paragraph plan:\n{plan}\nSection: {sec_title}\nParagraph ID: {pid}\n\nCurrent LaTeX paragraph:\n{before}\n\nAudit findings to resolve:\n{issues_txt}\nRecord excerpt (ground truth):\n{facts_clip}\n\nRevise the paragraph now."
                    ),
                };
                let reply = if let Some(model) = model {
                    engine::raw(&engines(&s), "pc-draft-revise", Some(model), &prompt, None, schema).await.map(|(text, _)| text)
                } else {
                    writing_complete(&s, "pc-draft-revise", None, &prompt, None, Some(schema)).await
                };
                let skip = |reason: &str| serde_json::json!({"para": pid, "reason": reason});
                let reply = reply.map_err(|_| skip("模型呼叫失敗"))?;
                let raw = unwrap_revised_text(&reply).ok_or_else(|| skip("無法讀取修訂內容"))?;
                let after = lore_notation::unicode::prose_to_latex(&raw);
                if after.trim() == before.trim() {
                    return Err(skip("內容未變更"));
                }
                topaper::revision_length(&sec_title, limit, &after).map_err(skip)?;
                audit_evidence(&before, &after, &findings, record).map_err(skip)?;
                Ok((pid, sec_title, before, after, fids))
            }
        })
        .buffer_unordered(4)
        .collect()
        .await;

    // card tables are laid out before the lock: TeX and a model never hold it
    let (tables, mut warnings) = if b.place { table_loop::prepare_for_place(&s, &c, &sess).await } else { Default::default() };
    let _g = LOCK.lock().await;
    let initial = sess;
    let mut sess = tri!(load(&c.draft_dir));
    let live = reading(sess.clone());
    let mut revised = Vec::new();
    let mut skipped = Vec::new();
    for result in results {
        match result {
            Ok((pid, section, before, after, ids)) if audit_unchanged(&initial, &live, &section, &pid, &before, &ids) => {
                revised.push((pid, section, before, after, ids));
            }
            Ok((pid, ..)) => skipped.push(serde_json::json!({"para": pid, "reason": "審稿期間骨架、文字或意見已變更"})),
            Err(note) => skipped.push(note),
        }
    }
    if let Some(d) = live.drafts.iter().find(|d| stale(d) && revised.iter().any(|(_, section, ..)| d.section == *section)) {
        return bad(&format!("{} {CHANGED_PLAN}", d.section));
    }
    let mut diffs = Vec::new();
    let mut resolved_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    // warnings the card's findings already keep
    let mut carded: Vec<String> = vec![];

    for (pid, sec_title, before, after, fids) in &revised {
        if let Some(k) = sess.skeleton.as_mut() {
            if let Some(p) = k.para_mut(pid).filter(|p| p.text == *before) {
                p.text = after.clone();
                p.settle_state();
                k.rev += 1;
            }
        }
        for d in sess.drafts.iter_mut().filter(|d| d.section == *sec_title) {
            if let Some(p) = d.paras.iter_mut().find(|x| x.para == *pid && x.text == *before) {
                p.text = after.clone();
            }
        }
        for id in fids {
            resolved_ids.insert(id.clone());
        }
        diffs.push(serde_json::json!({
            "para": pid,
            "section": sec_title,
            "before": before,
            "after": after,
            "findings": fids,
        }));
    }
    let mut resolved_count = 0usize;
    for f in &mut sess.audit {
        if resolved_ids.contains(&f.id) && !f.resolved {
            f.resolved = true;
            resolved_count += 1;
        }
    }
    if !revised.is_empty() {
        tri!(ds::snapshot_in(&c.draft_dir).map_err(|e| bad(&e)));
        tri!(save(&c.draft_dir, &sess));
        if b.place {
            let mut source = reading(sess.clone());
            source.drafts.retain(|d| revised.iter().any(|(_, section, ..)| d.section == *section));
            let placed = tri!(topaper::place_prepared(&c.dir, &c.draft_dir, Some(&c.ws), &venue, &source, None, &doc_profile(&c), &tables).map_err(|e| bad(&e)));
            card::save_recheck(&c.draft_dir, &placed.rechecked, &placed.recheck);
            carded.extend(placed.recheck.iter().map(|f| f.detail.clone()));
            warnings.extend(placed.notation_warnings);
        }
    }

    let remaining = sess.audit.iter().filter(|f| !f.resolved).count();
    drop(_g);
    if b.place {
        warnings.extend(table_loop::finalize_table_notes(&c.dir, Some(&c.ws)).await);
    }
    let apart: Vec<String> = warnings.iter().filter(|w| !carded.contains(w)).cloned().collect();
    skeleton::note_warnings(&c, &apart).await;
    Json(serde_json::json!({
        "applied_paras": diffs.len(),
        "resolved_findings": resolved_count,
        "remaining_unresolved": remaining,
        "diffs": diffs,
        "skipped": skipped,
        "warnings": warnings,
    }))
    .into_response()
}

/// Convert an audit finding into an anchored `audit` thread on the matching skeleton paragraph
/// without switching to legacy `Phase::Interview`. Returns the thread id when `sess.skeleton` exists.
pub(crate) fn audit_finding_to_skeleton_thread(sess: &mut Session, f: &ds::Finding) -> Option<String> {
    let k = sess.skeleton.as_mut()?;
    let anchor = if !f.para.trim().is_empty() && k.has(f.para.trim()) {
        f.para.trim().to_string()
    } else {
        k.paras().next().map(|p| p.id.clone()).unwrap_or_default()
    };
    if anchor.is_empty() {
        return None;
    }
    let q = if f.ask.trim().is_empty() {
        format!("{} 這裡要怎麼處理？", f.why.trim())
    } else {
        format!("{} {}", f.why.trim(), f.ask.trim())
    };
    if let Some(existing) = k.threads.iter().find(|t| t.kind == "audit" && t.anchor == anchor && t.question == q) {
        return Some(existing.id.clone());
    }
    let tid = k.add_thread(pc_core::draft::skeleton::Thread {
        id: String::new(),
        anchor,
        kind: "audit".into(),
        status: "open".into(),
        question: q.clone(),
        options: vec![],
        messages: vec![pc_core::draft::skeleton::Msg { who: "ai".into(), text: q }],
        conclusion: String::new(),
        changes: vec![],
        verify: None,
    });
    k.rev += 1;
    Some(tid)
}

/// Put a finding's question back to the author: when the session uses a skeleton, create an
/// anchored `audit` thread on the matching skeleton paragraph (staying in the skeleton flow);
/// otherwise create a legacy 審稿追問 group in `Phase::Interview`.
async fn audit_ask(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let Some(f) = sess.audit.iter().find(|f| f.id == id).cloned() else { return bad("沒有這項審稿意見") };
    if sess.skeleton.is_some() {
        if audit_finding_to_skeleton_thread(&mut sess, &f).is_some() {
            tri!(save(&c.draft_dir, &sess));
            return tri!(view(&c, &sess));
        }
    }
    let section = sess
        .outline
        .iter()
        .find(|o| o.paras.iter().any(|p| p.id == f.para))
        .map(|o| o.section.clone())
        .unwrap_or_else(|| "Discussion".into());
    let gid = format!("a{}", f.id);
    if sess.group(&gid).is_none() {
        sess.groups.push(ds::Group {
            id: gid.clone(),
            section,
            title: format!("審稿追問：{}", f.kind),
            purpose: f.why.clone(),
            ..Default::default()
        });
        let iid = sess.new_item_id();
        sess.items.push(ds::Item { id: iid, group: gid.clone(), label: if f.quote.is_empty() { f.why.clone() } else { f.quote.clone() }, role: "audit".into(), ..Default::default() });
        let q = if f.ask.trim().is_empty() { format!("{}\n這裡要怎麼處理？", f.why) } else { format!("{}\n{}", f.why, f.ask) };
        if let Err(e) = ds::append_turn_in(&c.draft_dir, &gid, Who::Ai, &q, vec![]) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
        }
    }
    sess.start_group(&gid);
    sess.phase = Phase::Interview;
    let prep = lens_for(&c.ws, &sess).map(|l| mark_prep(&mut sess, &l, std::slice::from_ref(&gid))).unwrap_or_default();
    tri!(save(&c.draft_dir, &sess));
    spawn_candidates(&s, &c, prep);
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct RegisterBody {
    symbols: Vec<String>,
}

/// Put symbols a draft or a revision introduced into the paper's registry
/// (tagged `suggested`; the author fills in the meaning in the notation panel).
async fn register_symbols(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<RegisterBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    if let Err(e) = crate::notation::register(&c.dir, &b.symbols) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
    }
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    for d in &mut sess.drafts {
        d.new_symbols.retain(|x| !b.symbols.contains(x));
    }
    for r in &mut sess.revisions {
        if let Some(p) = &mut r.plan {
            p.new_symbols.retain(|x| !b.symbols.contains(x));
        }
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

// ── 修訂 ────────────────────────────────────────────────

#[derive(Deserialize)]
struct NewRevision {
    /// What has to be added, in the author's (or the reviewer's) words.
    request: String,
    /// Section where it probably belongs (for the conversation's grouping).
    #[serde(default)]
    section: Option<String>,
    /// Library keys to add to this paper's references.
    #[serde(default)]
    refs: Vec<String>,
    /// A figure already uploaded to figures/.
    #[serde(default)]
    figure: Option<String>,
}

fn short(s: &str, n: usize) -> String {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > n { t.chars().take(n).collect::<String>() + "…" } else { t }
}

/// A revision request becomes a conversation group (`v1`, `v2`, …); its new
/// references are added to the paper's citations.csv so every step knows them.
async fn new_revision(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<NewRevision>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let request = b.request.trim().to_string();
    if request.is_empty() {
        return bad("請寫下要補什麼");
    }
    if let Some(f) = &b.figure {
        if !paper::safe_name(f) || !c.dir.join("figures").join(f).is_file() {
            return bad("找不到這個圖檔，請先上傳");
        }
    }
    let section = b.section.filter(|x| ds::SECTIONS.contains(&x.as_str())).unwrap_or_else(|| "Results".into());
    let lib: Vec<String> = bib::parse(&std::fs::read_to_string(c.ws.join("refs/library.bib")).unwrap_or_default()).0.into_iter().map(|e| e.key).collect();
    let refs: Vec<String> = b.refs.into_iter().filter(|k| lib.contains(k)).collect();
    if !refs.is_empty() {
        let path = pc_core::paper::citations_file(&c.dir);
        let mut cit = bib::read_citations(&path);
        for k in &refs {
            cit.entry(k.clone()).or_insert_with(|| format!("修訂：{}", short(&request, 40)));
        }
        if let Err(e) = bib::write_citations(&path, &cit) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    }
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let n = sess.revisions.len() + 1;
    let (id, mut gid) = (format!("v{n}"), format!("v{n}"));
    while sess.group(&gid).is_some() {
        gid.push('x');
    }
    sess.groups.push(ds::Group { id: gid.clone(), section, title: format!("修訂：{}", short(&request, 24)), purpose: request.clone(), ..Default::default() });
    let iid = sess.new_item_id();
    sess.items.push(ds::Item { id: iid, group: gid.clone(), label: short(&request, 60), role: "revision".into(), refs: refs.clone(), ..Default::default() });
    sess.revisions.push(Revision { id, request, group: gid.clone(), refs, figure: b.figure, status: RevisionStatus::Open, plan: None, pending: None });
    sess.start_group(&gid);
    let prep = lens_for(&c.ws, &sess).map(|l| mark_prep(&mut sess, &l, std::slice::from_ref(&gid))).unwrap_or_default();
    tri!(save(&c.draft_dir, &sess));
    spawn_candidates(&s, &c, prep);
    tri!(view(&c, &sess))
}

/// The concrete changes for a revision (Opus), from its conversation.
async fn plan_revision(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let sess = tri!(load(&c.draft_dir));
    let Some(r) = sess.revisions.iter().find(|r| r.id == id).cloned() else { return bad("沒有這個修訂") };
    let fill = r.pending.as_deref().and_then(|p| sess.pending.iter().find(|x| x.id == p)).cloned();
    // 回填 as expected, nothing to write: the code fills the numbers, no model
    let code = fill.as_ref().map(|i| pd::fill_changes(&c.dir, i));
    if let (Some(item), Some((changes, effects))) = (&fill, &code)
        && item.direction == Some(Direction::Matches)
        && !effects.iter().any(|e| e.contains("預留的段落"))
    {
        let mut changes = changes.clone();
        for (k, ch) in changes.iter_mut().enumerate() {
            ch.id = format!("x{}", k + 1);
        }
        if changes.is_empty() {
            return bad("論文裡找不到這一項的待補記號");
        }
        let plan = rv::RevisionPlan { summary: format!("{} 符合預期：只換數字（{} 處）", item.id, changes.len()), changes, effects: effects.clone(), new_symbols: vec![], engine: String::new() };
        let _g = LOCK.lock().await;
        let mut sess = tri!(load(&c.draft_dir));
        if let Some(x) = sess.revisions.iter_mut().find(|x| x.id == id) {
            x.plan = Some(plan);
            x.status = RevisionStatus::Planned;
        }
        tri!(save(&c.draft_dir, &sess));
        return tri!(view(&c, &sess));
    }
    // (the code's own number fills above need no model and no card)
    tri!(card::gate(&sess).map_err(bad));
    let conversation = ds::read_turns_in(&c.draft_dir)
        .iter()
        .filter(|t| t.group == r.group)
        .map(|t| format!("{}: {}", if t.who == Who::Ai { "Q" } else { "A" }, t.text))
        .collect::<Vec<_>>()
        .join("\n");
    let summary = sess.group(&r.group).map(|g| format!("\nSummary: {} / {} / {}", g.summary.explain, g.summary.motive, g.summary.conclusion)).unwrap_or_default();
    let (_, mtext) = material_of(&c);
    let mtext = card::block(&c.draft_dir, &sess).unwrap_or_default() + &mtext + &fill.as_ref().map(pd::plan_rule).unwrap_or_default() + &crate::workspace_guard(&s).await.rule.prompt_line();
    let talk = conversation + &summary;
    let coined = |plan: &pc_core::draft::revise::RevisionPlan| {
        let text: Vec<&str> = plan.changes.iter().map(|x| x.text.as_str()).collect();
        crate::guard::coined(&c.ws, &c.dir, &text.join("\n"))
    };
    let (mut plan, mut used) = tri!(engine::revise(&engines(&s), &c.key_value, &card::prompt_session(&sess), &r, &c.dir, &mtext, &style_text(&c.ws), &talk).await.map_err(|e| bad(&e)));
    let words = coined(&plan);
    if !words.is_empty() {
        let talk = talk + &pc_core::draft::oddwords::coined_note(&words);
        if let Ok(again) = engine::revise(&engines(&s), &c.key_value, &card::prompt_session(&sess), &r, &c.dir, &mtext, &style_text(&c.ws), &talk).await {
            (plan, used) = again;
        }
    }
    plan.engine = used.label;
    // the model's rewritten paragraphs keep to the author's punctuation rule (mechanical fixes;
    // what is left is said in the plan). The code's own number fills below are not touched.
    {
        let rules = s.loaded.read().await.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default();
        let guard = crate::guard::load(&c.ws, Some(&c.dir), &rules);
        for ch in plan.changes.iter_mut() {
            let (t, still) = guard.finish(&ch.text);
            ch.text = t;
            plan.effects.extend(crate::guard::flags(&still).into_iter().map(|f| format!("{}：{f}", ch.file)));
        }
    }
    // 回填: numbers from the code, every paragraph with a mark covered, dependents flagged
    if let (Some(item), Some((changes, effects))) = (&fill, code) {
        plan.changes = pd::merge_plan(item, std::mem::take(&mut plan.changes), changes);
        plan.effects.extend(effects);
    }
    for ch in plan.changes.iter_mut() {
        ch.text = lore_notation::unicode::prose_to_latex(&ch.text);
    }
    // The registry's checks on every change; findings join the effects.
    let notation = crate::notation::load(&c.ws, &c.dir);
    let check_opt = crate::notation::options(&c.ws, &c.dir);
    for ch in &plan.changes {
        let nc = crate::notation::check(&c.dir, &notation, &check_opt, &[], &ch.text);
        plan.effects.extend(nc.shown.iter().map(|m| format!("{}：對照表：{m}", ch.id)));
        plan.new_symbols.extend(nc.new_symbols);
    }
    plan.new_symbols.sort();
    plan.new_symbols.dedup();
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    if let Some(x) = sess.revisions.iter_mut().find(|x| x.id == id) {
        x.plan = Some(plan);
        x.status = RevisionStatus::Planned;
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct Decide {
    apply: bool,
}

async fn decide_change(State(s): State<Shared>, AxPath((name, id, cid)): AxPath<(String, String, String)>, Json(b): Json<Decide>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let Some(r) = sess.revisions.iter_mut().find(|x| x.id == id) else { return bad("沒有這個修訂") };
    let Some(plan) = r.plan.as_mut() else { return bad("還沒有修改方案") };
    let Some(ch) = plan.changes.iter_mut().find(|x| x.id == cid) else { return bad("沒有這項修改") };
    if ch.applied == Some(true) {
        return bad("已經套用過了");
    }
    if b.apply {
        // the review sees this save too (tracked changes, comment anchors)
        let _review = crate::REVIEW_LOCK.lock().await;
        let paras = |d: &std::path::Path| pc_core::open::read_section(d, &ch.file).map(|s| s.paragraphs).unwrap_or_default();
        let old = paras(&c.dir);
        if let Err(e) = rv::apply(&c.dir, ch) {
            return bad(&e);
        }
        crate::review_saved(&c.dir, &ch.file, &old, &paras(&c.dir));
        if let Err(e) = pd::ensure_tex(&c.dir).and_then(|_| pd::release_tex(&c.dir)) {
            return bad(&e);
        }
    }
    ch.applied = Some(b.apply);
    if plan.changes.iter().all(|x| x.applied.is_some()) {
        r.status = RevisionStatus::Done;
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct RevStatus {
    status: RevisionStatus,
}

async fn revision_status(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>, Json(b): Json<RevStatus>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let Some(r) = sess.revisions.iter_mut().find(|x| x.id == id) else { return bad("沒有這個修訂") };
    r.status = b.status;
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct FloatsBody {
    /// Tables pasted from a spreadsheet and figures already uploaded to
    /// figures/, each put at the end of its section in this order.
    tables: Vec<TableSpec>,
}

/// Results the author already has, straight into the paper (the new-paper
/// wizard's 圖表 step, on an existing paper).
async fn add_floats(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<FloatsBody>) -> Resp {
    let c = tri!(ctx(&s, &name).await);
    if b.tables.is_empty() {
        return bad("沒有圖表");
    }
    if let Err(e) = add_tables(&c.dir, meta::read_meta(&c.dir).journal.as_deref(), &b.tables) {
        return bad(&e);
    }
    let sess = tri!(load(&c.draft_dir));
    tri!(view(&c, &sess))
}

#[derive(Deserialize, Default)]
struct InsertBody {
    /// Section title to put it in; default: the Results section.
    #[serde(default)]
    section: Option<String>,
}

/// Put a table built from the record at the end of a section, in the
/// journal's table style (the same path as the new-paper wizard's tables).
async fn insert_table(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>, body: Option<Json<InsertBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let c = tri!(ctx(&s, &name).await);
    let lock = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let Some(t) = sess.tables.iter().find(|t| t.id == id).cloned() else { return bad("沒有這個表格") };
    let labels_before = crate::existing_labels(&pc_core::paper::load_paper(&c.dir));
    // Match the table to any kept skeleton inventory table item (by record id or caption overlap)
    // that has not already been placed as a real table, so each table gets a unique `\label{tab:...}`.
    let taken_real: Vec<String> = pc_core::paper::load_paper(&c.dir)
        .iter()
        .flat_map(|sec| sec.paragraphs.iter())
        .filter(|p| !p.contains("Planned table"))
        .flat_map(|p| {
            let mut out = Vec::new();
            let mut rest = p.as_str();
            while let Some(i) = rest.find("\\label{") {
                rest = &rest[i + 7..];
                if let Some(j) = rest.find('}') {
                    out.push(rest[..j].trim().to_string());
                    rest = &rest[j + 1..];
                } else {
                    break;
                }
            }
            out
        })
        .collect();
    let matched_label: Option<String> = sess.skeleton.as_ref().and_then(|sk| {
        sk.inventory
            .iter()
            .find(|i| i.keep && i.kind == "table" && !i.label.is_empty() && !taken_real.contains(&i.label) && i.evidence.iter().any(|ev| ev.eq_ignore_ascii_case(&t.id)))
            .or_else(|| {
                let cap_low = t.caption.to_lowercase();
                sk.inventory.iter().find(|i| {
                    i.keep && i.kind == "table" && !i.label.is_empty() && !taken_real.contains(&i.label) && {
                        let tl = i.title.to_lowercase();
                        !tl.is_empty() && (cap_low.contains(&tl) || tl.contains(&cap_low))
                    }
                })
            })
            .map(|i| i.label.clone())
    });
    let spec = TableSpec {
        kind: "table".into(),
        caption: t.caption.clone(),
        section: b.section.unwrap_or_else(|| "Results".into()),
        // the record's −0.039 and ≤ as LaTeX: the table compiles with pdflatex.
        // Preserve legacy \pendingcell marks only if the paper already uses \pending* macros; otherwise use 999.
        data: {
            let tsv = if !pd::blockers(&c.dir).is_empty() { pd::table_tsv(&t, &sess.pending) } else { pd::table_tsv_999(&t, &sess.pending) };
            metrics::project(&t, &tsv).lines().map(lore_notation::unicode::prose_to_latex).collect::<Vec<_>>().join("\n")
        },
        file: String::new(),
        style: None,
        label: matched_label,
    };
    if let Err(e) = add_tables(&c.dir, meta::read_meta(&c.dir).journal.as_deref(), std::slice::from_ref(&spec)) {
        return bad(&e);
    }
    // pending cells compile in the draft (pending.tex, \input in the preamble)
    if let Err(e) = pd::ensure_tex(&c.dir) {
        return bad(&e);
    }
    if let Some(x) = sess.tables.iter_mut().find(|x| x.id == id) {
        x.inserted = true;
    }
    tri!(save(&c.draft_dir, &sess));
    let mut added: Vec<String> = crate::existing_labels(&pc_core::paper::load_paper(&c.dir)).into_iter().filter(|l| !labels_before.contains(l)).collect();
    if added.is_empty() {
        // it took a stand-in's place and label
        added.extend(spec.label.clone());
    }
    drop(lock);
    // the author's table goes in as asked; it is only checked, without the lock while TeX runs
    let mut checked = vec![];
    for label in &added {
        checked.extend(table_loop::check_manual(&c.dir, &c.ws, label).await);
    }
    let _g = LOCK.lock().await;
    let mut warnings: Vec<String> = checked.iter().filter(|d| d.status != pc_core::table_compliance::DecisionStatus::Passed).flat_map(|d| d.warnings.iter().cloned()).collect();
    let outcomes: Vec<_> = checked.into_iter().map(|d| (d, true)).collect();
    warnings.extend(table_loop::keep(&c.dir, &outcomes, None));
    drop(_g);
    skeleton::note_warnings(&c, &warnings).await;
    let sess = tri!(load(&c.draft_dir));
    tri!(view_with(&c, &sess, warnings))
}

#[derive(Deserialize, Default)]
struct FrontMatterBody {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    force: bool,
}

/// Generate and apply JIIM-compliant title, running short title, keywords, and declarations to `main.tex`.
async fn run_frontmatter(State(s): State<Shared>, AxPath(name): AxPath<String>, body: Option<Json<FrontMatterBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(model_ref(b.model.as_deref()));
    let c = tri!(ctx(&s, &name).await);
    let sess = {
        let _g = LOCK.lock().await;
        tri!(load(&c.draft_dir))
    };
    tri!(card::gate(&sess).map_err(bad));
    let venue = topaper::venue_of(&c);
    match frontmatter::generate_and_apply(&s, &c, &sess, &venue, mref.as_deref(), b.force).await {
        Ok(plan) => Json(plan).into_response(),
        Err(e) => bad(&e),
    }
}

// ── 待補 ────────────────────────────────────────────────

async fn pending_list(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let sess = tri!(load(&c.draft_dir));
    Json(serde_json::json!({ "items": sess.pending, "report": pending_report(&c, &sess) })).into_response()
}

#[derive(Deserialize)]
struct PendingBody {
    items: Vec<pd::PendingItem>,
    /// Results tables with a row or column added for a pending result
    /// (cells are text; a table already in the paper is not changed).
    #[serde(default)]
    tables: Option<Vec<ds::ResultTable>>,
}

/// The author's 等資料 list (record step): new items get ids, the interview's
/// notes and results stay; the 待補項目 group follows.
async fn put_pending(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<PendingBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    for i in &b.items {
        if !i.id.is_empty() && !lore_notation::pending::valid_id(&i.id) {
            return bad("待補編號只能用英數字");
        }
    }
    if let Some(new) = b.tables {
        for t in new {
            if let Some(x) = sess.tables.iter_mut().find(|x| x.id == t.id && !x.inserted) {
                if t.rows.iter().all(|r| r.len() == t.columns.len()) {
                    x.columns = t.columns;
                    x.rows = t.rows;
                }
            }
        }
    }
    sess.pending = pd::merge_edit(&sess.pending, b.items);
    let exps = sess.experiments.clone();
    for i in &mut sess.pending {
        i.experiment_title = i.experiment.as_deref().and_then(|e| exps.iter().find(|x| x.id == e)).map(|e| e.title.clone()).unwrap_or_default();
    }
    let tables = sess.tables.clone();
    for i in &mut sess.pending {
        if let Some(t) = i.table.as_deref().and_then(|t| tables.iter().find(|x| x.id == t)) {
            i.table_caption = t.caption.clone();
        } else {
            i.table = None;
            i.cells.clear();
        }
    }
    pd::sync_group(&mut sess);
    let prep = if sess.defer_record_jobs { vec![] } else { lens_for(&c.ws, &sess).map(|l| mark_prep(&mut sess, &l, &[pd::GROUP_ID.to_string()])).unwrap_or_default() };
    tri!(save(&c.draft_dir, &sess));
    if !sess.defer_record_jobs { spawn_candidates(&s, &c, prep); }
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
struct FillBody {
    /// The result as the author says it (`0.74`, `Dice 0.74 ± 0.02`).
    #[serde(default)]
    result: String,
    /// Values per cell / per number mark.
    #[serde(default)]
    values: std::collections::BTreeMap<String, String>,
    direction: Direction,
}

/// 回填: the result came in. The item is filled and a 修訂 is made from it,
/// carrying the interview's explanation and every place and dependent; the
/// conversation and the plan go through 修訂 as for any request.
async fn fill_pending(State(s): State<Shared>, AxPath((name, id)): AxPath<(String, String)>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<FillBody>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    if b.result.trim().is_empty() && b.values.values().all(|v| v.trim().is_empty()) {
        return bad("請填結果");
    }
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let Some(k) = sess.pending.iter().position(|x| x.id == id) else { return bad("沒有這個待補項目") };
    {
        let it = &mut sess.pending[k];
        it.result = b.result.trim().to_string();
        // values given before and not typed again stay
        for (k, v) in b.values {
            let v = v.trim().to_string();
            if v.is_empty() {
                it.values.remove(&k);
            } else {
                it.values.insert(k, v);
            }
        }
        it.direction = Some(b.direction);
        it.status = PendingStatus::Filled;
    }
    let prep = open_fill(&c, &mut sess, k);
    tri!(save(&c.draft_dir, &sess));
    if !sess.defer_record_jobs { spawn_candidates(&s, &c, prep); }
    tri!(view(&c, &sess))
}

/// The 修訂 of a filled item (made, or the open one updated); the record gets
/// the result. A conversation opens unless the result is as expected. Returns
/// the groups whose candidates to prepare.
fn open_fill(c: &Ctx, sess: &mut Session, k: usize) -> Vec<String> {
    let id = sess.pending[k].id.clone();
    // the record has the result now (the experiment's `?`, the table's cells)
    pd::write_back(sess, &id);
    let item = sess.pending[k].clone();
    let rep = pending_report(c, sess).into_iter().find(|e| e.id == id);
    // one 修訂 per item: filled again = the same request, updated
    let existing = item.revision.as_deref().and_then(|r| sess.revisions.iter().position(|x| x.id == r && x.status != RevisionStatus::Done));
    let gid = match existing {
        Some(at) => {
            let r = &mut sess.revisions[at];
            r.request = pd::request_text(&item, rep.as_ref());
            r.plan = None;
            r.status = RevisionStatus::Open;
            r.group.clone()
        }
        None => {
            let n = sess.revisions.len() + 1;
            let (rid, mut gid) = (format!("v{n}"), format!("v{n}"));
            while sess.group(&gid).is_some() {
                gid.push('x');
            }
            let section = rep.as_ref().and_then(|r| r.places.first()).map(|p| p.section.clone()).filter(|x| ds::SECTIONS.contains(&x.as_str())).unwrap_or_else(|| "Results".into());
            sess.groups.push(ds::Group { id: gid.clone(), section, title: format!("回填：{} {}", item.id, short(&item.what, 20)), purpose: pd::request_text(&item, rep.as_ref()), ..Default::default() });
            let iid = sess.new_item_id();
            sess.items.push(ds::Item { id: iid, group: gid.clone(), label: format!("{}：{}", item.id, short(&item.what, 50)), role: "revision".into(), ..Default::default() });
            sess.revisions.push(pd::revision_for(&item, &rid, &gid, rep.as_ref()));
            sess.pending[k].revision = Some(rid);
            gid
        }
    };
    pd::sync_group(sess);
    // as expected = numbers only, nothing to discuss; otherwise the conversation gets its options
    if item.direction == Some(Direction::Matches) {
        return vec![];
    }
    sess.start_group(&gid);
    if sess.defer_record_jobs { return vec![]; }
    lens_for(&c.ws, sess).map(|l| mark_prep(sess, &l, std::slice::from_ref(&gid))).unwrap_or_default()
}

// 骨架 (after `tri!`: the module uses it)
pub(crate) mod skeleton;
mod decision;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_model_picker_is_optional_and_validates_explicit_choice() {
        let absent: AuditApplyBody = serde_json::from_str("{}").unwrap();
        assert!(model_ref(absent.model.as_deref()).unwrap().is_none());
        assert!(!absent.place);
        let chosen: AuditApplyBody = serde_json::from_str(r#"{"model":"agy:example", "ids":["check-1"]}"#).unwrap();
        assert_eq!(model_ref(chosen.model.as_deref()).unwrap().as_deref(), Some("agy:example"));
        assert_eq!(chosen.ids, ["check-1"]);
        assert!(model_ref(Some("agy:")).is_err());
        assert_eq!(model_ref(Some("key:vendor/m-1")).unwrap().as_deref(), Some("key:vendor/m-1"));
    }

    #[test]
    fn audit_trim_keeps_pending_values_and_every_reference() {
        let repeat = [ds::Finding { kind: "repeat".into(), ..Default::default() }];
        let record = Default::default();
        let original = r"See \ref{tab:main} and \citep[Fig. 2]{key}. Scores 0.80, 0.71, 0.69. Awaiting 999.";
        let shorter = r"See \citep[Fig. 2]{key}. The leading score was 0.80 in \ref{tab:main}. Awaiting 999.";
        assert!(audit_evidence(original, shorter, &repeat, &record).is_ok());
        for change in [shorter.replace("tab:main", "tab:other"), shorter.replace("key", "new"), shorter.replace("999", ""), shorter.replace("0.80", "0.81")] {
            assert!(audit_evidence(original, &change, &repeat, &record).is_err());
        }
        assert!(audit_evidence(original, shorter, &[ds::Finding::default()], &record).is_err());
    }

    #[test]
    fn audit_changes_need_both_a_requested_value_and_record_evidence() {
        let findings = [ds::Finding { kind: "contradiction".into(), why: "Correct to −3.1%".into(), ..Default::default() }];
        let supported = audit_values(r"Difference $-3.1\%$, range 2 to 8.").into_iter().collect();
        let fixed = r"Difference $-3.1\%$.";
        assert!(audit_evidence("Difference 0.", fixed, &findings, &supported).is_ok());
        assert!(audit_evidence("Difference 0.", fixed, &findings, &Default::default()).is_err());
        for change in ["Difference 2.", "Difference +3.1%.", "Difference -3.1.", "Difference 80."] {
            assert!(audit_evidence("Difference 0.", change, &findings, &supported).is_err());
        }
    }

    #[test]
    fn audit_distinguishes_tex_ranges_from_negative_measurements() {
        assert_eq!(audit_values("0.1--0.2"), audit_values("0.1 to 0.2"));
        assert_eq!(audit_values("-8---3"), audit_values("-8 to -3"));
        assert_eq!(audit_values("1%--3%"), audit_values("1% to 3%"));
        assert_ne!(audit_values("0.1--0.2"), audit_values("0.1 to -0.2"));
    }

    #[test]
    fn audit_apply_requires_the_same_plan_paragraph_and_pending_finding() {
        let mut initial = checkpoint_example();
        initial.audit.push(ds::Finding { id: "f1".into(), para: "p2".into(), ..Default::default() });
        assert!(audit_plan(&initial, "Results", "p2", "").contains("before"));
        let valid = |s: &Session| audit_unchanged(&initial, s, "Results", "p2", "author edit", &["f1".into()]);
        assert!(valid(&initial));
        let mut live = initial.clone();
        live.audit[0].resolved = true;
        assert!(!valid(&live));
        live = initial.clone();
        live.drafts[1].paras[0].text = "user changed this".into();
        assert!(!valid(&live));
        live = initial.clone();
        live.outline[1].paras[0].plan = "another argument".into();
        assert!(!valid(&live));
    }

    fn checkpoint_example() -> Session {
        let mut s = Session::default();
        for (section, id) in [("Methods", "p1"), ("Results", "p2"), ("Abstract", "abs")] {
            if section != "Abstract" {
                s.outline.push(ds::OutlineSection {
                    section: section.into(),
                    paras: vec![ds::OutlinePara { id: id.into(), plan: "before".into(), ..Default::default() }],
                    ..Default::default()
                });
            }
            s.drafts.push(ds::DraftSection {
                section: section.into(),
                paras: vec![ds::DraftPara { para: id.into(), text: "author edit".into(), ..Default::default() }],
                ..Default::default()
            });
        }
        s
    }

    #[test]
    fn checkpoint_reused_ids_do_not_authorize_resume_after_outline_edit() {
        let mut s = checkpoint_example();
        let prior = s.outline.clone();
        s.outline[0].confirmed = true;
        flag_changed_plans(&mut s, &prior);
        assert!(!s.drafts.iter().any(stale));
        s.outline[1].paras[0].plan = "different study question".into();
        flag_changed_plans(&mut s, &prior);
        flag_changed_plans(&mut s, &prior);
        assert_eq!(s.drafts.iter().map(stale).collect::<Vec<_>>(), [false, true, true]);
        assert_eq!(s.drafts[1].paras[0].text, "author edit");
        assert_eq!(s.drafts[1].paras[0].problems.len(), 1);
    }

    #[tokio::test]
    async fn checkpoint_rejects_inflight_outline_or_text_change_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let mut start = checkpoint_example();
        for plan in [true, false] {
            let mut current = start.clone();
            if plan {
                current.outline[1].paras[0].zh = "new detail".into();
            } else {
                current.drafts[1].paras[0].text = "new edit".into();
            }
            current.save_in(dir.path()).unwrap();
            assert!(checkpoint_draft_section(dir.path(), "Results", &[], &[], "", &mut start, true).await.is_err());
            assert_eq!(Session::load_in(dir.path()).unwrap(), current);
        }
    }

    #[tokio::test]
    async fn checkpoint_snapshots_replacement_once_and_preserves_parallel_section() {
        let dir = tempfile::tempdir().unwrap();
        let mut start = checkpoint_example();
        let mut current = start.clone();
        current.outline[0].paras[0].zh = "updated independently".into();
        current.drafts[0].paras[0].text = "parallel work".into();
        current.save_in(dir.path()).unwrap();
        let mut out = current.drafts[1].paras.clone();
        out[0].text = "replacement".into();
        for first in [true, false] {
            checkpoint_draft_section(dir.path(), "Results", &out, &[], "test", &mut start, first).await.unwrap();
        }
        let archive = std::fs::read_dir(dir.path().join(ds::ARCHIVE_DIR)).unwrap().flatten().collect::<Vec<_>>();
        assert_eq!(archive.len(), 1);
        assert_eq!(Session::load_in(&archive[0].path()).unwrap(), current);
        let saved = Session::load_in(dir.path()).unwrap();
        assert_eq!(saved.drafts.iter().find(|d| d.section == "Results").unwrap().paras, out);
        assert!(saved.drafts.contains(&current.drafts[0]));
    }

    #[test]
    fn a_pasted_path_reads_a_file_or_a_folders_files() {
        let home = std::env::temp_dir().join(format!("pc-recpath-{}", std::process::id()));
        let dir = home.join("Shelf/Run 1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("log.md"), "E1 lr 1e-4, AUC 0.81").unwrap();
        std::fs::write(dir.join("看板 (Copy) - x.md"), "H1 想法").unwrap();
        std::fs::write(dir.join("table.csv"), "a,b\n1,2\n").unwrap();
        std::fs::write(dir.join("sheet.xlsx"), [0u8, 159, 1]).unwrap();
        std::fs::write(dir.join(".DS_Store"), [0u8]).unwrap();
        // ~/, quotes, a backslash-escaped space, file:// with %20 all name the same place
        for raw in ["~/Shelf/Run 1/log.md", "'~/Shelf/Run 1/log.md'", "~/Shelf/Run\\ 1/log.md"] {
            let p = record_path(raw, &home).unwrap();
            assert!(p.ends_with("log.md"), "{raw}");
        }
        let url = format!("file://{}", home.join("Shelf/Run%201/log.md").display());
        assert!(record_path(&url, &home).unwrap().ends_with("log.md"));
        // a folder: its files, the spreadsheet named as skipped, dot files ignored
        let (ok, skipped) = record_files_at(&record_path("~/Shelf/Run 1", &home).unwrap()).unwrap();
        assert_eq!(ok.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["log.md", "table.csv", "看板 (Copy) - x.md"]);
        // a pasted path with spaces, parentheses and Chinese, quoted the way Finder copies it
        let p = record_path("'~/Shelf/Run 1/看板 (Copy) - x.md'", &home).unwrap();
        assert_eq!(record_files_at(&p).unwrap().0.len(), 1);
        assert_eq!(skipped.len(), 1);
        assert!(skipped[0].starts_with("sheet.xlsx"));
        // outside the home folder, relative, or missing: refused
        assert!(record_path("/etc/hosts", &home).is_err());
        assert!(record_path("Shelf/Run 1", &home).is_err());
        assert!(record_path("~/nope.md", &home).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_new_template_keeps_the_text_and_the_notation_checks() {
        use lore_notation::{check_document, CheckOptions, Document};
        let ws = std::env::temp_dir().join(format!("pc-draft-tpl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        let tpl = ws.join("publishers/demo-conf");
        std::fs::create_dir_all(&tpl).unwrap();
        std::fs::write(tpl.join("template.toml"), "name = \"Demo Conference\"\nkind = \"conference\"\n").unwrap();
        std::fs::write(tpl.join("sample.tex"), "\\documentclass{article}\n\\usepackage{cite}\n\\begin{document}\n\\title{T}\\maketitle\n\\section{Introduction}\nSample.\n\\section{Method}\nSample.\n\\section{Results}\nSample.\n\\bibliography{refs}\n\\end{document}\n").unwrap();
        let dir = paper::create_paper(&ws.join("papers"), "P").unwrap();
        // another paper on the same template: the author's habit
        let other = paper::create_paper(&ws.join("papers"), "Q").unwrap();
        meta::write_meta(&other, &meta::PaperMeta { journal: Some("demo-conf".into()), ..Default::default() }).unwrap();
        std::fs::write(dir.join("notation.json"), r#"{"version":1,"entries":[{"id":"w","kind":"symbol","latex":"\\boldsymbol{w}","macro":"vw","meaning_en":"frame weight"},{"id":"t1","kind":"table","label":"tab:main","caption":"Main comparison"}]}"#).unwrap();
        std::fs::write(dir.join("notation.tex"), "\\newcommand{\\vw}{\\boldsymbol{w}}\n").unwrap();
        let main = std::fs::read_to_string(dir.join("main.tex")).unwrap().replace("\\usepackage{amsmath,amssymb}\n", "\\usepackage{amsmath,amssymb}\n\\input{notation}\n");
        std::fs::write(dir.join("main.tex"), main).unwrap();
        std::fs::write(dir.join("sections/result.tex"), "\\section{Result}\n\nTable~\\ref{tab:main} shows that $\\vw$ matters.\n\n\\begin{table}\n\\caption{Main comparison.}\n\\label{tab:main}\n\\begin{tabular}{l}\nx\n\\end{tabular}\n\\end{table}\n").unwrap();
        let checks = |d: &Path| {
            let mut files = vec![("main.tex".to_string(), std::fs::read_to_string(d.join("main.tex")).unwrap())];
            for f in paper::section_files(d) {
                files.push((format!("sections/{f}"), std::fs::read_to_string(d.join("sections").join(&f)).unwrap()));
            }
            let n = crate::notation::load(&ws, d);
            let mut codes: Vec<String> = check_document(Document::from_files(&files), &n, &CheckOptions::default()).issues.iter().map(|i| format!("{} {}", i.code, i.message)).collect();
            codes.sort();
            codes
        };
        let before = checks(&dir);
        assert!(!before.iter().any(|c| c.starts_with("ref_undefined") || c.starts_with("hardcoded_reference")), "{before:?}");
        let text = std::fs::read_to_string(dir.join("sections/result.tex")).unwrap();

        assert!(retemplate(&ws, &dir, Some("demo-conf"), None).unwrap());
        assert_eq!(meta::read_meta(&dir).journal.as_deref(), Some("demo-conf"));
        assert_eq!(std::fs::read_to_string(dir.join("sections/result.tex")).unwrap(), text);
        let main = std::fs::read_to_string(dir.join("main.tex")).unwrap();
        assert!(main.contains("\\usepackage{cite}") && main.contains("\\input{notation}") && main.contains("\\input{sections/result}"), "{main}");
        assert_eq!(checks(&dir), before, "the registry's checks say the same after the change");
        let archived: Vec<_> = std::fs::read_dir(ds::draft_dir(&dir).join(ds::ARCHIVE_DIR)).unwrap().flatten().collect();
        assert!(archived[0].path().join("main.tex").is_file(), "the old main.tex is kept");
        assert!(!retemplate(&ws, &dir, Some("demo-conf"), None).unwrap(), "same template: nothing to do");
        assert!(retemplate(&ws, &dir, Some("../x"), None).is_err() && retemplate(&ws, &dir, Some("nope"), None).is_err());

        // the suggester sees the template, its sections and the other paper's habit
        let c = candidates(&ws, &dir);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].kind.as_str(), c[0].uses), ("conference", 1));
        assert_eq!(c[0].sections, ["Introduction", "Method", "Results"]);
        assert_eq!(venue::suggest(&Session::default(), &c, 3), ["demo-conf"]);

        // back to the plain article
        assert!(retemplate(&ws, &dir, None, None).unwrap());
        assert_eq!(meta::read_meta(&dir).journal, None);
        assert_eq!(checks(&dir), before);
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn a_paper_set_up_by_hand_on_the_journal_class_only_records_the_journal() {
        let ws = std::env::temp_dir().join(format!("pc-draft-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        let tpl = ws.join("publishers/jx");
        std::fs::create_dir_all(&tpl).unwrap();
        std::fs::write(tpl.join("template.toml"), "name = \"Journal X\"\n\n[limits]\nanonymous = true\n\n[submission]\nrequired_statements = [\"Funding\"]\n").unwrap();
        std::fs::write(tpl.join("sample.tex"), "%% \\documentclass{other}\n\\documentclass[pdflatex]{sn-jnl}\n\\begin{document}\n\\maketitle\n\\section{Introduction}\nSample.\n\\backmatter\n\\bmhead{Acknowledgements}\nAcknowledgements are not compulsory.\n\\bibliography{x}\n\\end{document}\n").unwrap();
        let dir = ws.join("papers/P");
        std::fs::create_dir_all(dir.join("sections")).unwrap();
        let own = "\\documentclass[pdflatex,sn-vancouver-num]{sn-jnl}\n\\newcommand{\\blinded}[2]{\\ifdefined\\blindmode #2\\else #1\\fi}\n\\begin{document}\n\\ifdefined\\blindmode\\else\n\\author{A}\n\\fi\n\\maketitle\n\\input{sections/01-introduction}\n\\backmatter\n\\bmhead{Funding}\n\\blinded{No funding.}{Removed.}\n\\bibliography{x}\n\\end{document}\n";
        std::fs::write(dir.join("main.tex"), own).unwrap();
        std::fs::write(dir.join("sections/01-introduction.tex"), "\\section{Introduction}\nOurs.\n").unwrap();
        assert!(retemplate(&ws, &dir, Some("jx"), None).unwrap());
        assert_eq!(meta::read_meta(&dir).journal.as_deref(), Some("jx"));
        assert_eq!(std::fs::read_to_string(dir.join("main.tex")).unwrap(), own, "his main.tex is not rebuilt");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn a_preparation_cut_off_shows_as_failed() {
        let dir = std::env::temp_dir().join(format!("pc-prep-{}", std::process::id()));
        let mut s = Session::default();
        s.groups.push(ds::Group { id: "g1".into(), prep: Some(Prep::Running), ..Default::default() });
        s.groups.push(ds::Group { id: "g2".into(), prep: Some(Prep::Running), ..Default::default() });
        PREPARING.lock().unwrap().push(prep_key(&dir, "g2"));
        settle_stale_prep(&dir, &mut s);
        assert_eq!(s.groups[0].prep, Some(Prep::Failed), "saved as running, no task here: the app quit");
        assert_eq!(s.groups[1].prep, Some(Prep::Running), "a task of this process is on it");
        PREPARING.lock().unwrap().retain(|k| k != &prep_key(&dir, "g2"));
    }

    #[test]
    fn model_picker_maps_to_refs() {
        assert_eq!(model_ref(None).unwrap(), None);
        assert_eq!(model_ref(Some("auto")).unwrap(), None);
        assert_eq!(model_ref(Some("local")).unwrap().as_deref(), Some("local:current"));
        assert_eq!(model_ref(Some("sonnet")).unwrap().as_deref(), Some("claude:sonnet"));
        assert_eq!(model_ref(Some("agy:gemini-4-hydrogen-medium")).unwrap().as_deref(), Some("agy:gemini-4-hydrogen-medium"));
        assert_eq!(model_ref(Some("claude:opus")).unwrap().as_deref(), Some("claude:opus"));
        assert!(model_ref(Some("gpt")).is_err());
        assert_eq!(bank_section("Methods"), "Method");
    }

    #[test]
    fn draft_tasks_route_as_intended() {
        let t = Llm::task_table(None).unwrap();
        let res = |r: &str| lore_llm::model_tiers::resolve(r).unwrap();
        assert_eq!(res(&t.task["pc-draft-turn"].default), "agy:gemini-4-hydrogen-low");
        assert_eq!(t.task["pc-draft-turn"].fallback.as_deref().map(res).as_deref(), Some("claude:haiku"));
        assert_eq!(res(&t.task["pc-draft-audit"].default), "agy:gemini-4-neon-medium");
        assert_eq!(t.task["pc-draft-audit"].fallback.as_deref().map(res).as_deref(), Some("claude:opus"));
        assert_eq!(res(&t.task["pc-draft-record"].default), "agy:gemini-4-neon-medium");
        assert_eq!(t.task["pc-draft-record"].fallback.as_deref().map(res).as_deref(), Some("claude:opus"));
        assert_eq!(res(&t.task["pc-draft-revise"].default), "agy:gemini-4-hydrogen-high");
        assert_eq!(t.task["pc-draft-revise"].fallback.as_deref().map(res).as_deref(), Some("claude:sonnet"));
        assert_eq!(res(&t.task["pc-draft-plan"].default), "agy:gemini-4-hydrogen-medium");
        assert_eq!(t.task["pc-draft-plan"].fallback.as_deref().map(res).as_deref(), Some("claude:sonnet"));
        assert_eq!(res(&t.task["pc-draft-figures"].default), "agy:gemini-4-neon-medium", "圖表規劃 via tier:deep");
        assert_eq!(t.task["pc-draft-figures"].fallback.as_deref().map(res).as_deref(), Some("claude:opus"));
        assert_eq!(res(&t.task["pc-draft-skeleton"].default), "agy:gemini-4-neon-medium", "骨架規劃 via tier:deep");
        assert_eq!(res(&t.task["pc-record-impact"].default), "agy:gemini-4-neon-medium", "新結果影響評估 via tier:deep");
        assert_eq!(res(&t.task["pc-draft-candidates"].default), "agy:gemini-4-neon-medium", "預想選項 via tier:deep");
        for id in ["pc-draft-claims", "pc-draft-review", "pc-draft-outline"] {
            assert_eq!(res(&t.task[id].default), "agy:gemini-4-hydrogen-medium", "{id}");
        }
    }

    #[test]
    fn missing_float_refs_checks_ref_eqref_and_cref() {
        let floats = vec!["fig:overview".into(), "tab:main".into(), "eq:loss".into()];
        let full = r"As shown in Fig.~\ref{fig:overview} and \Cref{tab:main}, the objective \eqref{eq:loss} converges.";
        assert!(missing_float_refs(&floats, full).is_empty());

        let partial = r"Table~\ref{tab:main} reports the accuracy.";
        assert_eq!(missing_float_refs(&floats, partial), vec!["fig:overview", "eq:loss"]);
    }

    #[test]
    fn stated_facts_ledger_extracts_numeric_claims_and_skips_abstract() {
        let other = vec![
            "Our model achieved 94.2% Dice on the validation cohort with batch size 16. This is general prose without numbers.".to_string(),
        ];
        let led = stated_facts_ledger(&other, "Discussion");
        assert!(led.contains("94.2% Dice"), "{led}");
        assert!(!led.contains("general prose"));
        assert!(stated_facts_ledger(&other, "Abstract").is_empty());
    }

    #[test]
    fn select_fixable_findings_prioritizes_contradiction_and_overclaim() {
        let f = |id: &str, kind: &str, para: &str, resolved: bool| ds::Finding {
            id: id.into(),
            kind: kind.into(),
            para: para.into(),
            quote: String::new(),
            why: "issue".into(),
            ask: String::new(),
            resolved,
        };
        let audit = vec![
            f("f1", "generic", "p1", false),
            f("f2", "contradiction", "p2", false),
            f("f3", "overclaim", "p3", true),
            f("f4", "overclaim", "p4", false),
        ];
        let picked = select_fixable_findings(&audit, &[]);
        let ids: Vec<&str> = picked.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, vec!["f2", "f4", "f1"]);
    }

    #[test]
    fn preserve_names_and_intentional_chinese_in_local_drafts() {
        let s = "此段文字沒有依照指定的語言生成。";
        assert!(mismatched_prose(Some("local:current"), "en", s));
        assert!(!mismatched_prose(Some("local:current"), "zh-TW", s));
        assert!(!mismatched_prose(Some("local:current"), "en", "Data came from 臺北醫學大學附設醫院 in Taiwan."));
        assert!(!mismatched_prose(None, "en", s));
    }

    #[test]
    fn truncated_local_paragraph_reuses_only_the_bounded_pass() {
        let why = "本機：llama-server 的回覆被截斷（max_tokens）";
        assert!(local_truncation(Some("local:current"), why));
        assert!(!local_truncation(None, why));
        assert!(!local_truncation(Some("agy:other"), why));
        assert!(!local_truncation(Some("local:current"), "invalid max_tokens"));
        assert!(!is_transient_llm_error(why));
    }

    #[tokio::test]
    async fn preserves_retry_checkpoint_and_cancel() {
        let d = tempfile::tempdir().unwrap();
        let fail = |why: &str| serde_json::json!({ "_when": { "pc-compose-paragraph": [{ "has": "paragraph", "fail": why }] } }).to_string();
        // a passing fault is tried three times, any other once
        for (why, calls) in [("connection reset by peer", 3), ("invalid request", 1)] {
            let s = autofloats::tests::shared(&fail(why));
            let c = Ctx { dir: d.path().into(), draft_dir: d.path().join("draft"), scope: ds::DraftScope::Paper, ws: d.path().into(), key_value: String::new() };
            let env = compose_env(&s, &c, &Session::default(), "Results", None, Some("claude:selected".into())).await;
            let prompt = compose::Prompt { system: String::new(), user: "Write one paragraph.".into() };
            assert!(compose_call_with_retry(&s, &env, &prompt, "").await.is_err_and(|e| e.contains(why)));
            assert_eq!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().len(), calls, "{why}");
            // a cancel reaches the waiting call, and the next run starts clean
            let mut rx = cancel_rx(&s, &c.draft_dir);
            trigger_cancel(&s, &c.draft_dir);
            tokio::time::timeout(std::time::Duration::from_secs(1), wait_cancel(&mut rx)).await.unwrap();
            assert!(!*cancel_rx(&s, &c.draft_dir).borrow());
        }
    }

    /// The author may still put a record table in by hand, confirmed cards or not.
    #[tokio::test]
    async fn preserves_explicit_record_table_insertion() {
        use pc_core::draft::card::{Card, RecordCard};
        let ws = tempfile::tempdir().unwrap();
        let paper = ws.path().join("papers/p1");
        std::fs::create_dir_all(paper.join("sections")).unwrap();
        std::fs::write(paper.join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        std::fs::write(paper.join("sections/results.tex"), "\\section{Results}\nThe two methods differ.\n").unwrap();
        let mut rc = RecordCard { cards: vec![Card { label: "tab:main".into(), kind: "table".into(), caption: "Confirmed card".into(), ..Default::default() }], confirmed: true, ..Default::default() };
        rc.grids.insert("tab:main".into(), vec![vec!["Method".into(), "Accuracy".into()], vec!["A".into(), "0.91".into()]]);
        let raw = ds::ResultTable { id: "R1".into(), caption: "Every run of the record".into(), columns: vec!["Method".into(), "Accuracy".into()], rows: vec![vec!["A".into(), "0.11".into()], vec!["B".into(), "0.12".into()]], ..Default::default() };
        let sess = Session { tables: vec![raw], record_card: Some(rc), ..Default::default() };
        sess.save_in(&ds::DraftScope::Paper.dir(&paper)).unwrap();
        let s = autofloats::tests::shared("{}");
        s.loaded.write().await.workspace = Some(ws.path().to_path_buf());
        // no TeX here: the check of a hand-inserted table is stood in for
        table_loop::tests::stand_ins(|_| (200.0, 100.0));

        let resp = insert_table(State(s), AxPath(("p1".into(), "R1".into())), None).await;
        assert!(resp.status().is_success(), "{:?}", resp.status());
        let text = std::fs::read_to_string(paper.join("sections/results.tex")).unwrap();
        assert!(text.contains("Every run of the record") && text.contains("0.11") && text.contains("0.12") && !text.contains("0.91"), "{text}");
        let after = Session::load_in(&ds::DraftScope::Paper.dir(&paper)).unwrap();
        assert!(after.tables[0].inserted);
    }

    #[test]
    fn bounded_convergence_keeps_best_and_stops_on_non_decreasing() {
        // Case 1: attempt 1 has 2 violations, attempt 2 regresses to 3 -> stops early and keeps attempt 1.
        let mut b = BoundedBest::default();
        assert!(!b.record(0, 2, "attempt-1"), "should retry after 2 violations");
        assert!(b.record(0, 3, "attempt-2"), "should stop when violations fail to strictly decrease");
        assert_eq!(b.into_best(), Some("attempt-1"));

        // Case 2: attempt 1 has 1 notation error + 1 total, attempt 2 has 0 notation errors + 2 total -> keeps attempt 2 (notation safety first!).
        let mut b2 = BoundedBest::default();
        assert!(!b2.record(1, 1, "bad-macro"));
        assert!(b2.record(0, 2, "safe-macro"));
        assert_eq!(b2.into_best(), Some("safe-macro"));

        // Case 3: converges cleanly to 0 violations on attempt 2.
        let mut b3 = BoundedBest::default();
        assert!(!b3.record(0, 2, "v1"));
        assert!(b3.record(0, 0, "v2"));
        assert_eq!(b3.into_best(), Some("v2"));
    }

    #[test]
    fn audit_ask_creates_anchored_skeleton_thread_without_legacy_interview() {
        use pc_core::draft::skeleton::{Block, Para, Section, Skeleton};
        let mut sess = Session { phase: Phase::Audit, ..Default::default() };
        sess.skeleton = Some(Skeleton {
            rev: 1,
            sections: vec![Section {
                id: "s1".into(),
                title: "Results".into(),
                role: "results".into(),
                blocks: vec![Block {
                    id: "b1".into(),
                    title: "Main".into(),
                    heading: None,
                    raw_headings: vec![],
                    purpose: "Report Table 1".into(),
                    of: None,
                    paras: vec![Para { id: "p1".into(), say: "A beats B".into(), text: "A reached 0.91.".into(), ..Default::default() }],
                }],
            }],
            ..Default::default()
        });
        let finding = ds::Finding {
            id: "f1".into(),
            kind: "overclaim".into(),
            para: "p1".into(),
            quote: "A reached 0.91.".into(),
            why: "未說明測試集大小".into(),
            ask: "請確認樣本數".into(),
            resolved: false,
        };
        let tid = audit_finding_to_skeleton_thread(&mut sess, &finding).expect("thread created");
        assert_eq!(sess.phase, Phase::Audit, "must NOT switch to legacy Phase::Interview");
        assert!(sess.groups.is_empty(), "must NOT create legacy interview group");
        let k = sess.skeleton.as_ref().unwrap();
        let t = k.thread(&tid).expect("thread present");
        assert_eq!((t.anchor.as_str(), t.kind.as_str(), t.status.as_str()), ("p1", "audit", "open"));
        assert!(t.question.contains("未說明測試集大小") && t.question.contains("請確認樣本數"));
        // Calling again with the same finding is idempotent.
        let tid2 = audit_finding_to_skeleton_thread(&mut sess, &finding).unwrap();
        assert_eq!(tid2, tid);
    }

    #[test]
    fn unwrap_revised_text_handles_plain_double_json_and_stray_backslash_n() {
        assert_eq!(
            unwrap_revised_text(r#"{"text": "Plain LaTeX with 15\\% and $\\neq 0$."}"#).as_deref(),
            Some(r#"Plain LaTeX with 15\% and $\neq 0$."#)
        );
        // Double-wrapped JSON envelope (observed when model nests {"text": "..."} inside schema text field).
        let nested = serde_json::json!({
            "text": r#"{"text": "Contributions:\n\\begin{itemize}\n\\item One (15\\%).\n\\end{itemize}"}"#
        })
        .to_string();
        let got = unwrap_revised_text(&nested).expect("unwrapped");
        assert!(!got.starts_with('{'), "must strip nested JSON wrapper: {got}");
        assert!(got.contains("Contributions:\n") && got.contains(r"\begin{itemize}") && got.contains(r"15\%"));
        // Preserves valid LaTeX commands starting with \n (\neq, \nabla, \nu).
        let math = r#"{"text": "Given $\\nu \\neq 0$ and $\\nabla f$, see below:\\n\\begin{itemize}"}"#;
        let got_math = unwrap_revised_text(math).expect("math preserved");
        assert!(got_math.contains(r"\nu") && got_math.contains(r"\neq") && got_math.contains(r"\nabla"));
        assert!(got_math.contains("below:\n\\begin{itemize}"));
    }

    #[test]
    fn length_needs_retry_only_triggers_on_severe_drift_not_one_word_over() {
        let r = Some(lore_notation::punct::ParagraphRange { target: (100, 140), bounds: (80, 160), sentences: None });
        assert!(!length_needs_retry(None, 500));
        assert!(!length_needs_retry(r, 120));
        // 1 word outside bounds must NOT waste another LLM call (it is still recorded in `problems`).
        assert!(!length_needs_retry(r, 161));
        assert!(!length_needs_retry(r, 79));
        // Severely over (>125% of bounds.1 = 200) or severely under (<50% of bounds.0 = 40) triggers retry.
        assert!(length_needs_retry(r, 201));
        assert!(length_needs_retry(r, 39));
    }
}
