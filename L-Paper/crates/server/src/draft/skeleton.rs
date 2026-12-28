//! 骨架 routes: `/api/papers/{name}/draft/skeleton...` (contract: `docs/skeleton-api.md`).
//!
//! Every write goes through [`with_sk`]: the lock, a fresh load, a change by id, `rev` up when
//! anything changed, save. Background tasks (plan, fill, write, repair) never hold a session
//! across a model call: they read what they need, call the model, then patch the fresh session
//! by id (a paragraph moved meanwhile is found where it is now; one removed drops the result).
//! What runs is kept in [`LIVE`]: a `busy` paragraph or a `job` saved by a task that is not
//! running any more (the app quit) is settled when the skeleton is read.

use super::*;
use super::autofloats::flow_list;
use pc_core::draft::ask;
use pc_core::draft::names as nm;
use pc_core::draft::oddwords as od;
use pc_core::draft::rules;
use pc_core::draft::skeleton::{self as sk, inventory, plan as skp, Skeleton};
use std::collections::{BTreeMap, BTreeSet};

#[path = "claims.rs"]
mod claims;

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
        .route("/api/papers/{name}/draft/skeleton/why", post(post_why))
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
    super::card::gate(&load(&c.draft_dir).map_err(|_| "讀不到 session".to_string())?)?;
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
    spawn_write_sections(s, &c, name, held, holds, by_section, true, mref, 6, ResultsMode::Each);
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

/// [`reply`] with what went wrong on the way (`warnings`, only when there is something to say).
fn reply_with(c: &Ctx, sess: &Session, warnings: &[String]) -> Resp {
    let mut shown = serde_json::json!(view_of(c, sess));
    if !warnings.is_empty() {
        shown["warnings"] = serde_json::json!(warnings);
    }
    Json(shown).into_response()
}

/// Keep a run's warnings where the author can look: a closed thread each, once. Not under the lock.
// a background job's warning is otherwise gone with the job
pub(super) async fn note_warnings(c: &Ctx, notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    let _ = with_sk(&c.draft_dir, |sess| {
        if let Some(k) = sess.skeleton.as_mut() {
            let at = results_paras(k).first().map(|p| p.id.clone()).or_else(|| k.paras().next().map(|p| p.id.clone()));
            if let Some(at) = at {
                add_notes(k, &at, notes);
            }
        }
        Ok(())
    })
    .await;
}

fn add_notes(k: &mut Skeleton, at: &str, notes: &[String]) {
    for note in notes {
        if !k.threads.iter().any(|t| t.conclusion == *note) {
            eprintln!("{note}");
            k.add_thread(sk::Thread { anchor: at.into(), kind: "missing".into(), status: "done".into(), conclusion: note.clone(), ..Default::default() });
        }
    }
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

/// What each result of the confirmed card may claim, for the intake of new results; empty without a card.
pub(crate) fn evidence_lines(draft_dir: &Path, sess: &Session) -> String {
    claims::for_outline(draft_dir, sess)
}

/// The plain names, then what each result may claim: once per card, everything after reads them.
pub(super) async fn prepare(s: &Shared, c: &Ctx) {
    let notes = super::card::ensure_names(s, c).await;
    keep_warnings(c, notes).await;
    claims::ensure(s, c, false).await;
}

/// Maximum points per paragraph before flagging as overloaded.
// Without an upper bound, one paragraph absorbs many unrelated items and exceeds the author's paragraph word budget.
const MAX_POINTS_PER_PARA: usize = 5;

#[derive(Debug, Clone, PartialEq)]
struct SectionBudget {
    role: String,
    label: String,
    venue_words_mean: f64,
    venue_words_max: f64,
    para_target: (usize, usize),
    para_bounds: (usize, usize),
    target_paras: (usize, usize),
}

fn find_para_range<'a>(
    ranges: &'a BTreeMap<String, lore_notation::punct::ParagraphRange>,
    role: &str,
    label: &str,
) -> Option<&'a lore_notation::punct::ParagraphRange> {
    ranges.iter().find_map(|(k, v)| {
        let kr = pc_core::venueprofile::canonical_role(k);
        if kr == role || k.eq_ignore_ascii_case(role) || k.eq_ignore_ascii_case(label) {
            Some(v)
        } else {
            None
        }
    })
}

fn section_word_cap(venue: &topaper::Venue, role: &str, label: &str) -> Option<usize> {
    venue.section_word_limits.iter().find_map(|(k, &v)| {
        let kr = pc_core::venueprofile::canonical_role(k);
        if v > 0 && (kr == role || k.eq_ignore_ascii_case(role) || k.eq_ignore_ascii_case(label)) {
            Some(v)
        } else {
            None
        }
    })
}

/// Compute per-section target paragraph counts upfront from venue section word means (or template section word limits) and author paragraph ranges.
// Without computing paragraph counts upfront, the planner under-allocates paragraphs and locks the draft below venue length.
fn section_para_budgets(
    venue: &topaper::Venue,
    ranges: &BTreeMap<String, lore_notation::punct::ParagraphRange>,
) -> Vec<SectionBudget> {
    if ranges.is_empty() {
        return vec![];
    }
    let mut out = Vec::new();
    if let Some(vp) = venue.profile.as_ref() {
        let n_art = vp.articles.len();
        for s in &vp.sections {
            if matches!(s.role.as_str(), "abstract" | "statements" | "appendix") {
                continue;
            }
            if n_art > 0 && s.present * 2 < n_art {
                continue;
            }
            if s.words.mean <= 0.0 {
                continue;
            }
            let label = s.titles.first().map(|t| t.text.as_str()).unwrap_or(&s.label);
            let Some(r) = find_para_range(ranges, &s.role, label) else { continue };
            let para_target = match s.paragraph_words {
                Some([lo, hi]) if lo > 0 && hi >= lo => (lo, hi),
                _ => r.target,
            };
            if para_target.0 == 0 || para_target.1 == 0 {
                continue;
            }
            // Respect explicit template `[word_limits.sections]` cap when stricter than venue profile stats.
            let cap = section_word_cap(venue, &s.role, label).map(|c| c as f64);
            let mean = cap.map_or(s.words.mean, |c| s.words.mean.min(c));
            let max = cap.map_or(s.words.max, |c| if s.words.max > 0.0 { s.words.max.min(c) } else { c });
            let min_p = (mean / para_target.1 as f64).ceil().max(1.0) as usize;
            let max_p = (mean / para_target.0 as f64).floor().max(min_p as f64) as usize;
            out.push(SectionBudget {
                role: s.role.clone(),
                label: label.to_string(),
                venue_words_mean: mean,
                venue_words_max: max,
                para_target,
                para_bounds: r.bounds,
                target_paras: (min_p, max_p),
            });
        }
    } else {
        // Without a venue profile, still compute upfront paragraph counts from template `[word_limits.sections]`.
        for (title, &limit) in &venue.section_word_limits {
            if limit == 0 {
                continue;
            }
            let role = pc_core::venueprofile::canonical_role(title).to_string();
            if matches!(role.as_str(), "abstract" | "statements" | "appendix") {
                continue;
            }
            let Some(r) = find_para_range(ranges, &role, title) else { continue };
            if r.target.0 == 0 || r.target.1 == 0 {
                continue;
            }
            let mean = limit as f64;
            let min_p = (mean / r.target.1 as f64).ceil().max(1.0) as usize;
            let max_p = (mean / r.target.0 as f64).floor().max(min_p as f64) as usize;
            out.push(SectionBudget {
                role,
                label: title.clone(),
                venue_words_mean: mean,
                venue_words_max: mean,
                para_target: r.target,
                para_bounds: r.bounds,
                target_paras: (min_p, max_p),
            });
        }
    }
    out
}

/// Prompt block combining `checks.toml` paragraph sizes with upfront per-section paragraph count budgets.
// Without passing both paragraph sizes and target counts upfront, the model guesses paragraph counts blindly.
fn para_budget_block(
    venue: &topaper::Venue,
    ranges: &BTreeMap<String, lore_notation::punct::ParagraphRange>,
) -> String {
    let mut s = crate::guard::outline_sizes(ranges);
    let budgets = section_para_budgets(venue, ranges);
    if budgets.is_empty() {
        return s;
    }
    let tot_min: usize = budgets.iter().map(|b| b.target_paras.0).sum();
    let tot_max: usize = budgets.iter().map(|b| b.target_paras.1).sum();
    s.push_str("\n## Target paragraph counts (by section, evaluated upfront)\n");
    s.push_str("Plan the paragraph count of each section upfront to match these ranges (venue section words ÷ author paragraph size). ");
    s.push_str("Each paragraph carries ONE claim and 2–5 points; if a topic has more than 5 distinct steps or items, split it into separate paragraphs upfront instead of overloading one paragraph.\n");
    for b in &budgets {
        s.push_str(&format!(
            "- {} ({}): {}–{} paragraphs (venue ~{:.0} words ÷ {}–{} words/para)\n",
            b.label, b.role, b.target_paras.0, b.target_paras.1, b.venue_words_mean, b.para_target.0, b.para_target.1
        ));
    }
    s.push_str(&format!("- Total body: {}–{} paragraphs\n", tot_min, tot_max));
    // Section budgets alone allowed every paragraph to pass in a short manuscript.
    if let Some(profile) = &venue.profile {
        let w = &profile.body_words;
        if w.max > 0.0 {
            s.push_str(&format!("Check the sum of paragraph target midpoints against the observed body range {:.0}–{:.0} words ({} sample articles, descriptive). Name uncovered claims before adding paragraphs. Never pad.\n", w.min, w.max, profile.articles.len()));
        }
    }
    if let Some(limit) = venue.total_words_max {
        s.push_str(&format!("The template caps total words at {limit}. Allow room for other counted material.\n"));
    }
    s
}

/// Build the deterministic formulaic slot blueprint (`固定項 × 變動項`) from venue stats,
/// author paragraph ranges, available references, and kept floats.
fn slot_blueprint_block(
    venue: &topaper::Venue,
    ranges: &BTreeMap<String, lore_notation::punct::ParagraphRange>,
    available_cites: usize,
    inventory: &[sk::Inv],
) -> String {
    let budgets = section_para_budgets(venue, ranges);
    if budgets.is_empty() {
        return String::new();
    }
    let sections: Vec<sk::slot::SectionSpec> = budgets
        .into_iter()
        .map(|b| {
            let vp_sec = venue.profile.as_ref().and_then(|vp| {
                vp.sections
                    .iter()
                    .find(|s| s.role == b.role || s.label.eq_ignore_ascii_case(&b.label))
            });
            let citation_density = vp_sec.map(|s| s.citation_density.mean).unwrap_or(0.0);
            let move_shares = vp_sec
                .map(|s| s.points.iter().map(|p| (p.category.clone(), p.share.mean)).collect())
                .unwrap_or_default();
            sk::slot::SectionSpec {
                role: b.role,
                label: b.label,
                venue_words_mean: b.venue_words_mean,
                venue_words_max: b.venue_words_max,
                para_target: b.para_target,
                target_paras: b.target_paras,
                citation_density,
                move_shares,
            }
        })
        .collect();
    let floats: Vec<sk::slot::FloatBrief> = inventory
        .iter()
        .filter(|i| i.keep && !i.label.is_empty() && matches!(i.kind.as_str(), "flow" | "table" | "figure"))
        .map(|i| sk::slot::FloatBrief {
            label: i.label.clone(),
            kind: i.kind.clone(),
            motive: i.motive.clone(),
            tool: i.tool.clone(),
            pending: i.pending,
        })
        .collect();
    sk::slot::build_blueprint(&sk::slot::BlueprintInput {
        sections,
        available_cites,
        floats,
    })
    .prompt_block()
}

/// Check planned paragraph counts per section against upfront budgets; returns warnings without blocking.
// Without post-plan budget checks, an under-planned skeleton silently locks the paper below venue word counts.
fn check_skeleton_plan(
    sections: &[sk::Section],
    venue: &topaper::Venue,
    ranges: &BTreeMap<String, lore_notation::punct::ParagraphRange>,
) -> Vec<String> {
    let budgets = section_para_budgets(venue, ranges);
    let mut warnings = Vec::new();
    let mut warned = BTreeSet::new();
    for b in &budgets {
        let before = warnings.len();
        let count: usize = sections
            .iter()
            .filter(|s| s.role == b.role)
            .flat_map(|s| &s.blocks)
            .map(|blk| blk.paras.len())
            .sum();
        let est_max_bounds = count * b.para_bounds.1;
        let est_min_bounds = count * b.para_bounds.0;
        if count < b.target_paras.0 && (est_max_bounds as f64) < b.venue_words_mean {
            warnings.push(format!(
                "{} 只排了 {} 段（建議 {}–{} 段），即使每段寫到上限也僅約 {} 字，低於期刊均值 {:.0} 字，建議拆段補齊。",
                b.label, count, b.target_paras.0, b.target_paras.1, est_max_bounds, b.venue_words_mean
            ));
        } else if count < b.target_paras.0 {
            warnings.push(format!(
                "{} 排了 {} 段，少於建議的 {}–{} 段（期刊約 {:.0} 字），請確認是否需要拆段。",
                b.label, count, b.target_paras.0, b.target_paras.1, b.venue_words_mean
            ));
        } else if count > b.target_paras.1 && b.venue_words_max > 0.0 && (est_min_bounds as f64) > b.venue_words_max {
            warnings.push(format!(
                "{} 排了 {} 段（建議 {}–{} 段），預估字數可能超過期刊上限，請確認是否合併段落。",
                b.label, count, b.target_paras.0, b.target_paras.1
            ));
        }
        if warnings.len() != before { warned.insert(b.role.as_str()); }
    }
    // Recompute after edits. Distinguish a venue sample from a template cap.
    let mut total = 0;
    let mut complete = true;
    for sec in sections.iter().filter(|s| !matches!(s.role.as_str(), "abstract" | "statements" | "appendix")) {
        let Some(range) = topaper::apply_venue_para_words(find_para_range(ranges, &sec.role, &sec.title).copied(), venue, &sec.role, &sec.title) else { complete = false; continue };
        let estimate: usize = sec.blocks.iter().flat_map(|b| &b.paras).enumerate().map(|(i, _)| {
            let (lo, hi) = range.aim(i);
            (lo + hi) / 2
        }).sum();
        total += estimate;
        if let Some(limit) = section_word_cap(venue, &sec.role, &sec.title).filter(|v| estimate > *v) {
            warnings.push(format!("{} 目標中點合計約 {estimate} 字，超出範本上限 {limit} 字。", sec.title));
        }
        if warned.contains(sec.role.as_str()) { continue; }
        if let Some(sample) = venue.profile.as_ref().and_then(|vp| vp.sections.iter().find(|x| x.role == sec.role)) {
            let w = &sample.words;
            if w.max > 0.0 && ((estimate as f64) < w.min || estimate as f64 > w.max) {
                warnings.push(format!("{} 目標中點合計約 {estimate} 字，期刊樣本為 {:.0}–{:.0} 字。請核對論點分配。", sec.title, w.min, w.max));
            }
        }
    }
    if let Some(limit) = venue.total_words_max.filter(|v| total > *v) {
        warnings.push(format!("正文目標中點合計約 {total} 字，已超出範本全文上限 {limit} 字。"));
    }
    if let Some(vp) = &venue.profile {
        let w = &vp.body_words;
        if complete && total > 0 && w.max > 0.0 && ((total as f64) < w.min || total as f64 > w.max) {
            warnings.push(format!("正文目標中點合計約 {total} 字，{} 篇期刊樣本範圍為 {:.0}–{:.0} 字。請核對缺漏或重複論點，不用補空話。", vp.articles.len(), w.min, w.max));
        }
    }
    warnings
}

/// Flag paragraphs with too many (>5) or zero points in `p.problems` and return summary warnings.
// Without flagging overloaded paragraphs, dense multi-item paragraphs pass with empty problems and later drop details during drafting.
fn flag_overloaded_paras(sections: &mut [sk::Section]) -> Vec<String> {
    let mut warnings = Vec::new();
    for sec in sections.iter_mut() {
        for blk in &mut sec.blocks {
            for p in &mut blk.paras {
                if p.points.len() > MAX_POINTS_PER_PARA {
                    let msg = format!("重點過多（{} 點，建議 2–{} 點），請拆成多段以免超過單段字數。", p.points.len(), MAX_POINTS_PER_PARA);
                    if !p.problems.contains(&msg) {
                        p.problems.push(msg);
                    }
                    warnings.push(format!("{}（{}）：重點過多（{} 點），建議拆成多段。", p.id, sec.title, p.points.len()));
                } else if p.points.is_empty() {
                    let msg = format!("缺少段落重點（建議 2–{} 點），請補上要寫的內容。", MAX_POINTS_PER_PARA);
                    if !p.problems.contains(&msg) {
                        p.problems.push(msg);
                    }
                }
            }
        }
    }
    warnings
}

/// The planner's prompt and what its reply is checked against, from the session as it is now.
/// `answers` = the interview so far (converting a session that has no outline yet).
fn plan_input(c: &Ctx, sess: &Session, answers: bool) -> (Prompt, skp::Known) {
    let (mat, mtext) = material_of(c);
    let k = sess.skeleton.clone().unwrap_or_default();
    // a confirmed 公版紀錄 stands in for the record files and everything read off them
    let shown = super::card::prompt_session(sess);
    let mut context = dp::context(&c.key_value, &shown, &mtext);
    context += &ask::takeaway_line(&sess.takeaway, false);
    if let Some(block) = super::card::plan_block(&c.draft_dir, sess) {
        context += &block;
    } else {
        let raw_record = ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX);
        if !raw_record.trim().is_empty() {
            context += &dp::record_facts(&Session::default(), &raw_record, 64_000);
        }
    }
    let turns = ds::read_turns_in(&c.draft_dir);
    let answers_text = if answers { sk::convert::answers_block(&shown, &turns) } else { String::new() };
    let venue_obj = topaper::venue_of(c);
    let ranges = crate::guard::paragraph_ranges(&c.ws);
    let profile = doc_profile(c);
    let mut style = match &profile {
        skp::DocProfile::ResearchPaper => pc_core::draft::research_plan_style(&c.ws),
        skp::DocProfile::BookChapter { .. } => style_text(&c.ws),
    };
    style += &para_budget_block(&venue_obj, &ranges);
    if matches!(profile, skp::DocProfile::ResearchPaper) {
        let avail_cites = ref_keys(&mat).len();
        style += &slot_blueprint_block(&venue_obj, &ranges, avail_cites, &k.inventory);
    }
    let venue = venue_obj.outline();
    let inv = inventory::block(&super::card::carded_skeleton(sess, &k));
    let mut prompt = skp::prompt(&skp::Input { context: &context, inventory: &inv, style: &style, venue: &venue, answers: &answers_text, profile: Some(&profile) });
    if crate::kb::rag_enabled(&c.ws) {
        let extra_q = match &profile {
            skp::DocProfile::BookChapter { book_title, chapter_title, chapter_goal, .. } => format!("{book_title} {chapter_title} {chapter_goal}"),
            skp::DocProfile::ResearchPaper => String::new(),
        };
        let kb_query = format!("{} {} {} {} {}", c.key_value, extra_q, sess.hook.reader_accepts, sess.hook.twist, shown.record_summary);
        let kb_cards = crate::kb::relevant_cards_for(&kb_query, 8);
        prompt = crate::kb::add_context(prompt, &kb_cards);
    }
    if let Some(card) = super::card::confirmed(sess) {
        prompt.user = nm::Renamer::of(card).text(&prompt.user);
        prompt.user += &claims::for_outline(&c.draft_dir, sess);
    }
    let known = skp::Known {
        labels: k.kept_labels().into_iter().collect(),
        cites: ref_keys(&mat).into_iter().collect(),
        sources: ca::known_ids(sess).into_iter()
            .chain(super::card::confirmed(sess).into_iter().flat_map(|rc| &rc.entries).map(|e| e.evidence_id()))
            .collect(),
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
            // before the plan: an outline in the lab's names, or past what a result allows, is copied by every chapter
            tokio::select! {
                _ = super::wait_cancel(&mut cancel) => {}
                _ = prepare(&s2, &c2) => {}
            }
            let sess = load(&c2.draft_dir).map_err(|_| "讀不到 session".to_string())?;
            let (mut prompt, known) = plan_input(&c2, &sess, convert);
            let profile = doc_profile(&c2);
            let is_research = matches!(profile, skp::DocProfile::ResearchPaper);
            let guide = local_research_plan(model.as_deref(), convert, &profile)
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
                    // Run material check for all research-paper models, not only local models, so missing methods/results or unattached floats are never silently accepted.
                    if is_research {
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
            let venue_obj = topaper::venue_of(&c2);
            let ranges = crate::guard::paragraph_ranges(&c2.ws);
            let mut plan_warnings: Vec<String> = Vec::new();
            with_sk(&c2.draft_dir, |sess| {
                let snapshot = sess.clone();
                let k = sess.skeleton.get_or_insert_with(Default::default);
                let mut planned = skp::parse(&reply, &known, k)?;
                if let Some(check) = method_check(&c2.draft_dir, &snapshot) {
                    neutral_method_questions(&mut planned.questions, &planned.sections, &check);
                }
                if !planned.dropped_ids.is_empty() {
                    plan_warnings.push(format!(
                        "骨架包含無效或未登錄的編號，已自動略過（{}），請確認是否漏綁證據或引用。",
                        planned.dropped_ids.join("、")
                    ));
                }
                let uses = planned.uses.clone();
                skp::install(k, planned);
                if convert {
                    sk::convert::attach_answers(k, &snapshot, &turns, &uses);
                }
                plan_warnings.extend(flag_overloaded_paras(&mut k.sections));
                plan_warnings.extend(check_skeleton_plan(&k.sections, &venue_obj, &ranges));
                Ok(())
            })
            .await
            .map_err(|_| "存不進骨架".to_string())?;
            if !plan_warnings.is_empty() {
                keep_warnings(&c2, plan_warnings).await;
            }
            reconcile(&c2).await;
            ask_why(&s2, &c2, None).await.map_err(|e| format!("骨架排好了，「為什麼」的題目沒出成：{e}"))?;
            Ok::<(), String>(())
        }
        .await;
        if let Err(e) = &r {
            eprintln!("排骨架: {e}");
        }
        end_job(&c2.draft_dir, r).await;
    });
}

/// Check step-0 prerequisites before planning a skeleton; missing items warn without blocking.
// Without this check, missing journal rules, venue stats, author phrases or paragraph ranges silently degrade the outline.
pub(super) fn setup_warnings(c: &Ctx, profile: Option<&Profile>) -> Vec<String> {
    let mut warnings = Vec::new();
    let m = meta::read_meta(&c.dir);
    let journal = m.journal.as_deref().and_then(|tpl| pc_core::journal::load(&c.ws.join("publishers"), tpl).map(|j| (tpl, j)));
    match &journal {
        None => {
            warnings.push("缺少期刊範本：請先選擇期刊，並於「模板」建立 publishers/<id>/template.toml。".to_string());
            warnings.push("缺少期刊寫法：選定期刊後，請於「期刊寫法」建立 venues/<id>/profile.toml。".to_string());
        }
        Some((tpl, j)) => {
            if pc_core::venueprofile::current(&c.ws, tpl, j.meta.venue.as_ref()).is_none() {
                warnings.push(format!("缺少期刊寫法：請於「期刊寫法」建立 venues/{tpl}/profile.toml，並在 template.toml 填寫 [venue].openalex。"));
            }
        }
    }
    let has_phrases = profile.is_some_and(|p| !p.phrases.is_empty() || !p.expressions.is_empty());
    if !has_phrases {
        warnings.push("缺少作者句型：請於「設定」補齊 profile/phrases.csv 或 expressions.csv。".to_string());
    }
    if crate::guard::paragraph_ranges(&c.ws).is_empty() {
        warnings.push("缺少段落長度：請於 style/checks.toml 補齊 [paragraph_words]。".to_string());
    }
    warnings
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
    let now = tri!(load(&c.draft_dir));
    tri!(super::card::gate(&now).map_err(bad));
    let exists = now.skeleton.as_ref().is_some_and(|k| k.exists());
    // the take-home question waits for the author: answering it starts the plan
    if now.skeleton.iter().flat_map(|k| &k.threads).any(|t| t.anchor == ask::TAKEAWAY_ANCHOR && matches!(t.status.as_str(), "open" | "answered")) {
        return reply(&c, &now);
    }
    if exists && !b.redo {
        return bad("已經有骨架了");
    }
    // the conclusion first: no take-home message yet, so it is asked before anything is planned
    let conclude = super::card::confirmed(&now).is_some() && now.takeaway.trim().is_empty() && matches!(doc_profile(&c), skp::DocProfile::ResearchPaper);
    if exists && !conclude {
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
            k.job = Some(if conclude { job("takeaway", "出題", 1) } else { job("plan", "排骨架", 1) });
            Ok(())
        })
        .await
    );
    let warnings = setup_warnings(&c, s.loaded.read().await.profile.as_ref());
    if conclude {
        spawn_takeaway(&s, &c, held, mref);
    } else {
        spawn_plan(&s, &c, held, false, mref);
    }
    reply_with(&c, &sess, &warnings)
}

/// 改用骨架: an old session → a skeleton (a copy archived first). With an outline: at once; in
/// the middle of the interview: planned afresh with the answers, then the answers hang on it.
async fn post_convert(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let Some(held) = hold(&c.draft_dir, "job") else { return conflict("還有工作在進行") };
    let sess = tri!(load(&c.draft_dir));
    tri!(super::card::gate(&sess).map_err(bad));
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
    if matches!(c.scope, ds::DraftScope::Paper) {
        if let Some(k) = &sess.skeleton {
            let warnings = check_skeleton_plan(&k.sections, &topaper::venue_of(&c), &crate::guard::paragraph_ranges(&c.ws));
            return reply_with(&c, &sess, &warnings);
        }
    }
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
            k.decide(&b.thread, &b.change, b.accept)?;
            // a text the author chose by taking a change is theirs: not rewritten unasked
            let chosen = k.thread(&b.thread).and_then(|t| t.changes.iter().find(|c| c.id == b.change)).filter(|c| b.accept && c.field == "text").map(|c| c.target.clone());
            if let Some(p) = chosen.and_then(|id| k.para_mut(&id)) {
                p.hand = true;
            }
            Ok(())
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
// Speed: an answer is worked into the paragraph in the background, so the next question comes at once.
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
        if is_asked(&k, &t) {
            if let Err(e) = heard(&s2, &c2, &t, model.as_deref()).await {
                eprintln!("回覆: {e}");
                reopen(&c2.draft_dir, &t.id, e).await;
            }
            return;
        }
        let target = fill_target(&k, &t.anchor);
        // the card waits for the author: the answer stays, filled in once it is confirmed
        if super::card::gate(&sess).is_err() {
            let _ = with_sk(&c2.draft_dir, |sess| {
                if let Some(p) = sess.skeleton.as_mut().zip(target.as_ref()).and_then(|(k, p)| k.para_mut(p)) {
                    p.busy = None;
                }
                Ok(())
            })
            .await;
            return;
        }
        let _para = target.as_ref().and_then(|p| hold(&c2.draft_dir, &format!("para:{p}")));
        let record = super::card::block(&c2.draft_dir, &sess).unwrap_or_else(|| pc_core::draft::fallback::cut(&ds::records_text_in(&c2.draft_dir, &sess.records, usize::MAX), 64_000));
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
        let prompt = skp::fill_prompt_with_refs(&c2.key_value, &super::card::carded_skeleton(&sess, &k), &t, &record, &refs_ctx);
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
    // a pick or a skip on the take-home question starts the plan: it needs the job's place
    let now = tri!(load(&c.draft_dir));
    let flow = now.skeleton.as_ref().and_then(|k| k.thread(&b.thread)).filter(|t| t.status == "open").and_then(|t| flow_list::label_of(&t.anchor));
    if let Some(label) = flow.filter(|_| !b.skip && b.text.trim().is_empty() && !b.picked.is_empty()) {
        tri!(confirm_flow(&s, &c, &b.thread, label).await.map_err(|e| bad(&e)));
        let sess = tri!(load(&c.draft_dir));
        return reply(&c, &sess);
    }
    let starts = (b.skip || b.text.trim().is_empty()) && now.skeleton.as_ref().is_some_and(|k| k.thread(&b.thread).is_some_and(|t| t.anchor == ask::TAKEAWAY_ANCHOR && t.status == "open"));
    let mut held = None;
    if starts {
        tri!(super::card::gate(&now).map_err(bad));
        let Some(h) = hold(&c.draft_dir, "job") else { return conflict("還有工作在進行") };
        held = Some(h);
        if now.skeleton.as_ref().is_some_and(|k| k.exists()) {
            tri!(ds::snapshot_in(&c.draft_dir).map_err(|e| bad(&e)));
        }
    }
    let (sess, fill) = tri!(
        with_sk(&c.draft_dir, |sess| {
            if !b.skip {
                super::card::gate(sess)?;
            }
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
                if starts {
                    k.job = Some(job("plan", "排骨架", 1));
                }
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
            if is_asked(k, &t) {
                // words typed may be an answer or not: one small call says which ([`heard`])
                if !b.text.trim().is_empty() {
                    let x = k.thread_mut(&b.thread).expect("checked");
                    x.messages.push(sk::Msg { who: "me".into(), text: b.text.trim().into() });
                    x.status = "answered".into();
                    return Ok(true);
                }
                if t.anchor == ask::TAKEAWAY_ANCHOR {
                    let option = t.options.iter().find(|o| b.picked.contains(&o.id)).ok_or("先選一個或說說看")?;
                    let said = ask::sentence(&option.text).to_string();
                    conclude(k, &t.id, &said)?;
                    k.thread_mut(&t.id).expect("checked").messages.push(sk::Msg { who: "me".into(), text: said.clone() });
                    k.job = Some(job("plan", "排骨架", 1));
                    sess.takeaway = said;
                } else {
                    answer_why(k, &t, &b.picked, "")?;
                }
                return Ok(false);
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
        spawn_fill_with(&s, &c, b.thread.clone(), mref.clone());
    }
    if let Some(h) = held {
        spawn_plan(&s, &c, h, false, mref);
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
            // (a citation check reads no record: only a fill-in waits for the card)
            let writing = super::card::gate(sess);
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
            writing?;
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
    /// How Results are written; never a setting on screen.
    #[serde(default)]
    results: ResultsMode,
}

/// Opt-in groups of two or up to four consecutive Results paragraphs in one block.
#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum ResultsMode {
    #[default]
    Each,
    Pair,
    Section,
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

// Speed: sections are written at the same time, and so are the paragraphs within one.
#[allow(clippy::too_many_arguments)]
fn spawn_write_sections(
    s: &Shared,
    c: &Ctx,
    name: &str,
    held: Held,
    holds: Vec<Held>,
    by_section: Vec<(String, Vec<String>)>,
    force: bool,
    model: Option<String>,
    concurrency: usize,
    mode: ResultsMode,
) {
    let (s2, c2, name) = (s.clone(), own(c), name.to_string());
    let mut cancel = super::cancel_rx(s, &c.draft_dir);
    tokio::spawn(async move {
        let _held = (held, holds);
        use futures_util::StreamExt;
        let (sr, cr) = (&s2, &c2);
        // the Conclusion is written from the written Results and Discussion, so after them
        let k = load(&cr.draft_dir).ok().and_then(|x| x.skeleton).unwrap_or_default();
        if matches!(cr.scope, ds::DraftScope::Paper) {
            let warnings = check_skeleton_plan(&k.sections, &topaper::venue_of(cr), &crate::guard::paragraph_ranges(&cr.ws));
            keep_warnings(cr, warnings).await;
        }
        let by_role: Vec<String> = by_section.iter().filter_map(|(sec, _)| k.sections.iter().find(|x| x.id == *sec).map(|x| x.role.clone())).collect();
        // Write Results first to lock numbers, then remaining body sections concurrently, then Conclusion last.
        let (results_secs, rest): (Vec<_>, Vec<_>) = by_section.into_iter().partition(|(sec, _)| k.sections.iter().any(|x| x.id == *sec && x.role == "results"));
        let (last, middle): (Vec<_>, Vec<_>) = rest.into_iter().partition(|(sec, _)| k.sections.iter().any(|x| x.id == *sec && x.role == "conclusion"));
        let round = |sections: Vec<(String, Vec<String>)>| {
            futures_util::stream::iter(sections.into_iter().map(|(sec, ids)| {
                let model_ref = model.clone();
                async move { write_section(sr, cr, &sec, &ids, force, model_ref.as_deref(), mode).await }
            }))
            .buffer_unordered(concurrency)
            .collect::<Vec<(Vec<String>, Vec<String>)>>()
        };
        let refused = sr.llm.limit.refused();
        let methods = by_role.iter().any(|r| r == "methods");
        let mut asked: Vec<String> = results_secs.iter().chain(&middle).chain(&last).flat_map(|(_, ids)| ids.clone()).collect();
        // only a paragraph of the Methods or the Results takes over a table's notes
        let tables = by_role.iter().any(|r| r == "methods" || r == "results");
        let work = async {
            // the skeleton is held to the methods that were used before anything is written from it
            let stale = reconcile(cr).await;
            asked.extend(stale.clone());
            // amend11: the tables first, rescue included, and only then what their notes hand to the text
            if tables {
                keep_warnings(cr, super::card::ensure_names(sr, cr).await).await;
                if let Ok(sess) = load(&cr.draft_dir) {
                    let (_, said) = super::table_loop::prepare_for_place(sr, cr, &sess).await;
                    keep_warnings(cr, said).await;
                }
            }
            if methods {
                if let Ok(sess) = load(&cr.draft_dir) {
                    super::table_loop::brief_names(sr, cr, &sess, &asked).await;
                }
            }
            let mut done = round(results_secs).await;
            done.extend(round(middle).await);
            done.extend(round(last).await);
            let (errors, written): (Vec<_>, Vec<_>) = done.into_iter().unzip();
            stock_twice(sr, cr, &written.concat(), model.as_deref()).await;
            odd_prose(sr, cr, &name, &written.concat()).await;
            mend_methods(sr, cr, &stale, &written.concat(), model.as_deref()).await;
            introduce_names(cr, &written.concat()).await;
            // last, so that what is proven is the text after every correction
            hand_over(sr, cr, &written.concat(), model.as_deref()).await;
            unmended(cr, &[written.concat(), stale].concat()).await;
            let mut errors = errors.concat();
            // a call over the ceiling was never made: the job did not finish, whatever else landed
            if let Some(left) = sr.llm.limit.left_since(refused) {
                keep_warnings(cr, vec![left.clone()]).await;
                errors.push(left);
            }
            errors
        };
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
        if let Some(errors) = outcome {
            end_job(&c2.draft_dir, if errors.is_empty() { Ok(()) } else { Err(errors.join("；")) }).await;
        }
    });
}

/// Write the text of a paragraph (again), or of every paragraph without text in a block, a
/// section or the whole paper, in the background: sections and their paragraphs side by side,
/// each landing as soon as it is written, then checked in paper order.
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
    tri!(super::card::gate(&tri!(load(&c.draft_dir))).map_err(bad));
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
    spawn_write_sections(&s, &c, &name, held, holds, by_section, force, mref, 6, b.results);
    reply(&c, &sess)
}

/// Paragraphs ready for background pre-generation: not yet written (`state != Text/Done`),
/// or written before an answer it uses ([`Skeleton::redoable`]), not busy/pending/empty, and
/// having no open or in-flight Q&A threads.
// Speed: paragraphs with no open question are written while the author answers the rest.
pub(crate) fn pregen_ready_ids(k: &Skeleton) -> Vec<String> {
    k.paras()
        .filter(|p| {
            (k.redoable(p) || (p.state != sk::State::Text && p.state != sk::State::Done && p.text.trim().is_empty()))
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

// Speed: paragraphs with no open question are written while the author answers the rest.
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
    tri!(super::card::gate(&tri!(load(&c.draft_dir))).map_err(bad));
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
    spawn_write_sections(&s, &c, &name, held, holds, by_section, false, mref, 6, ResultsMode::Each);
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
    tri!(super::card::gate(&tri!(load(&c.draft_dir))).map_err(bad));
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
    spawn_write_sections(&s, &c, &name, held, holds, by_section, true, None, 3, ResultsMode::Each);
    reply(&c, &sess)
}

/// Paragraphs of one section written at the same time, at most.
// Speed: a section took one model call after another.
const PARAS_AT_ONCE: usize = 4;

/// The paragraphs `ids` of section `sec`, at most [`PARAS_AT_ONCE`] together; then, in paper
/// order, what needs the earlier paragraphs' text ([`check_in_order`]) and the program's jump check
/// on the blocks written (the repair task says why and how to fix, one call). Returns the errors and
/// the paragraphs written.
async fn write_section(s: &Shared, c: &Ctx, sec: &str, ids: &[String], force: bool, model: Option<&str>, mode: ResultsMode) -> (Vec<String>, Vec<String>) {
    let mut errors = vec![];
    if load(&c.draft_dir).ok().and_then(|x| x.skeleton).is_some_and(|k| k.sections.iter().any(|x| x.id == sec && x.role != "other")) {
        // before any prompt: the plain names
        let notes = super::card::ensure_names(s, c).await;
        keep_warnings(c, notes).await;
    }
    claims::ensure(s, c, true).await;
    let whole = match mode {
        ResultsMode::Each => BTreeMap::new(),
        ResultsMode::Pair | ResultsMode::Section =>
            write_results_groups(s, c, sec, ids, force, model, if mode == ResultsMode::Pair { 2 } else { 4 }).await,
    };
    use futures_util::StreamExt;
    let whole = &whole;
    // Speed: each call reads only what was there before this job, so none waits for another.
    let calls: Vec<_> = ids.iter().map(|id| write_para(s, c, id, ids, force, model, whole.get(id), None)).collect();
    let done: Vec<Wrote> = futures_util::stream::iter(calls).buffered(PARAS_AT_ONCE).collect().await;
    let mut written = vec![];
    let mut blocks: Vec<String> = vec![];
    for (id, x) in ids.iter().zip(done) {
        errors.extend(x.errors);
        if x.landed.is_some() {
            written.push(id.clone());
        }
        if let Some(b) = x.block.filter(|b| !blocks.contains(b)) {
            blocks.push(b);
        }
    }
    check_in_order(s, c, sec, &written, model).await;
    // too far from the paragraph before: the program finds them, the model only says why
    let k = load(&c.draft_dir).ok().and_then(|x| x.skeleton);
    let Some(k) = k else { return (errors, written) };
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
    (errors, written)
}

/// A paragraph sent back after the check in paper order: what was wrong, and the text it replaces.
struct Again {
    note: String,
    was: String,
}

#[derive(Default)]
struct Wrote {
    errors: Vec<String>,
    /// The text that landed.
    landed: Option<String>,
    block: Option<String>,
}

/// One paragraph written and landed. `batch` = the paragraphs of its section this job writes.
/// `again` = sent back: it now reads every paragraph before it.
#[allow(clippy::too_many_arguments)]
async fn write_para(s: &Shared, c: &Ctx, id: &str, batch: &[String], force: bool, model: Option<&str>, first: Option<&GroupReply>, again: Option<Again>) -> Wrote {
    let mut out = Wrote::default();
    let Ok(sess) = load(&c.draft_dir) else { return out };
    let Some(k) = sess.skeleton.clone() else { return out };
    // moved or removed meanwhile: written where it is now, or not at all
    let (Some(p), Some(section)) = (k.para(id).cloned(), k.section_of(id).cloned()) else { return out };
    // text typed meanwhile (a block, a section or all): left as it is
    let stale = first.is_some_and(|r| !r.current(&k, &p));
    let failed = first.and_then(|r| r.text.as_ref().err()).filter(|_| !stale);
    if let Some(e) = failed { out.errors.push(format!("{id}：{e}")); }
    if stale || failed.is_some() || (again.is_none() && !force && !p.text.trim().is_empty() && !k.redoable(&p)) {
        let _ = with_sk(&c.draft_dir, |sess| {
            if let Some(k) = sess.skeleton.as_mut() {
                if let Some(x) = k.para_mut(id) {
                    if let Some(e) = failed.filter(|_| x.text == p.text && !x.hand && x.state != sk::State::Done) {
                        x.problems.push(format!("寫作失敗：{e}"));
                    }
                    x.busy = None;
                }
                if let Some(j) = k.job.as_mut() {
                    j.done += 1;
                }
            }
            Ok(())
        })
        .await;
        return out;
    }
    let section_paras: Vec<&sk::Para> = section.blocks.iter().flat_map(|b| b.paras.iter()).collect();
    let at = section_paras.iter().position(|x| x.id == *id).unwrap_or(0);
    // Retries must obey the same heading boundary as initial writes.
    let peers = k.block_of(id).map(|b| b.paras.as_slice()).unwrap_or_default();
    let start = peers.iter().take_while(|x| x.id != id).enumerate()
        .filter(|(_, x)| x.hand || x.state == sk::State::Done).map(|(i, _)| i + 1).last().unwrap_or(0);
    let earlier: Vec<String> = peers[start..].iter().take_while(|x| x.id != id).filter(|x| again.is_some() || !batch.contains(&x.id)).map(|x| x.text.clone()).filter(|t| !t.trim().is_empty()).collect();
    let mut env = super::compose_env(s, c, &sess, sk::old_section(&section), None, model.map(str::to_string)).await;
    // the other sections' text, for the notation checks
    env.other_drafts = k.sections.iter().filter(|x| x.id != section.id).map(|x| x.blocks.iter().flat_map(|b| b.paras.iter()).map(|p| p.text.clone()).collect::<Vec<_>>().join("\n\n")).collect();
    env.other_drafts.extend(stand_ins(c, &sess, &k));
    super::forget_removed(&c.ws, &c.dir, &env.section, &section_paras.iter().map(|x| x.id.as_str()).collect::<Vec<_>>());
    let mut more = skp::write_more(&super::card::carded_skeleton(&sess, &k), id);
    // the paragraph before is being written now: its one line stands in for its text
    if let Some(x) = peers[start..].iter().take_while(|x| x.id != id).last().filter(|x| again.is_none() && batch.contains(&x.id)) {
        more += &format!("The paragraph before will say (do not repeat it): {}\n", x.say);
    }
    if let Some(card) = super::card::confirmed(&sess) {
        more += &od::avoid_line(&card.odd);
    }
    let (avoid, voice_hint) = {
        let l = s.loaded.read().await;
        let avoid = l
            .profile
            .as_ref()
            .map(|p| p.vocabulary.iter().filter(|v| v.source.is_empty()).map(|v| v.avoid.clone()).collect::<Vec<_>>())
            .unwrap_or_default();
        let cache = if cfg!(test) { std::env::temp_dir().join("pc-test-cache") } else { crate::polish::cache_root() };
        let voice = l
            .profile
            .as_ref()
            .map(|prof| pc_core::styleprofile::load_or_build(&prof.phrases, &prof.expressions, &prof.root, &c.ws, &pc_core::styleprofile::cache_file(&cache, &c.ws)))
            .map(|sp| sp.draft_voice_hint(&section.title))
            .unwrap_or_default();
        (avoid, voice)
    };
    let mut methods_no_record = false;
    match rules_inputs(c, &sess, &k, id) {
        Some(Ok((name, leaf, mut inputs))) => match rules::leaf(&c.ws, root_leaf(name)) {
            Ok(root) => {
                // Without this flag, a Methods paragraph with no assigned record lines silently drops its points.
                methods_no_record = inputs.section == "Methods" && inputs.record.is_empty() && !p.points.is_empty();
                // the prompt and the check ask one range
                if let Some(r) = env.range {
                    inputs.length = r.aim(at);
                }
                env.words = inputs.length;
                env.rules = Some(rules::prompt(&leaf, &root, &inputs));
                env.first_reply = first.and_then(|r| r.text.as_ref().ok()?.as_ref()).map(|t| serde_json::json!({ "sentences": [{ "text": t, "phrase_id": null }] }).to_string());
                more = match inputs.section {
                    "" => results_more(&sess, &p),
                    "Discussion" => leaf_more(&sess, &k, &p, "Discussion"),
                    section => chapter_more(&sess, &k, &p, section, &env.notation, &avoid),
                };
            }
            Err(e) => out.errors.push(e),
        },
        Some(Err(e)) => out.errors.push(e),
        None => {}
    }
    // a rules paragraph has it already (its own lines, and its reason among the inputs)
    if env.rules.is_none() {
        more += &k.answers_for(id);
        match k.section_of(id).map(|s| s.role.as_str()) {
            Some("discussion" | "conclusion") => more += &ask::takeaway_line(&sess.takeaway, false),
            Some("results") => more += &ask::takeaway_line(&sess.takeaway, true),
            _ => {}
        }
    }
    more += &evidence_notes(c, &sess, &k, &p, env.rules.as_ref().map(|x| x.user.as_str()).unwrap_or_default());
    if !voice_hint.is_empty() {
        more += &format!("\n{voice_hint}");
    }
    more += "\nSentence rhythm: vary sentence lengths naturally within the paragraph by mixing shorter sentences (<=14 words) with medium-to-longer ones; avoid consecutive sentences of nearly identical length.\n";
    if let Some(a) = &again {
        more += &a.note;
    }
    let british = spelling_of(c, &sess);
    more += british.map(rules::spelling_line).unwrap_or_default();
    let pre_hash = sk::compute_evidence_hash(&sess, &p);
    let mut r = super::compose_one(s, c, &sess, &env, &skp::outline_para(&p), at, section_paras.len(), &earlier, &more).await;
    if let Ok((d, _)) = r.as_mut() {
        d.text = one_form(&d.text, british);
    }
    if let Err(e) = &r {
        out.errors.push(format!("{id}：{e}"));
    }
    let asked_with = k.answers_for(id);
    let _ = with_sk(&c.draft_dir, |sess| {
        let snap = sess.clone();
        let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
        out.block = k.block_of(id).map(|b| b.id.clone());
        // answered while this was being written: it lands marked
        let answered = k.answers_for(id) != asked_with;
        if let Some(x) = k.para_mut(id) {
            x.busy = None;
            let typed = match &again {
                Some(a) => x.hand || x.state == sk::State::Done || x.text != a.was,
                None => x.text != p.text || x.hand != p.hand || x.state != p.state,
            };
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
                if methods_no_record {
                    x.problems.push("這段沒有分到對應的研究紀錄，請確認重點是否都有寫到".into());
                }
                // Without post-draft coverage check, dropped skeleton points go unnoticed in any chapter.
                for missed in rules::uncovered_points(&x.points, &x.text) {
                    x.problems.push(format!("可能漏寫骨架重點：{missed}"));
                }
                if answered {
                    x.problems.push(skp::STALE_TEXT.into());
                }
                x.hand = false;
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
                out.landed = Some(x.text.clone());
            } else if let (Err(e), false, None) = (&r, typed, &again) {
                x.problems = vec![format!("寫作失敗：{e}")];
            }
        }
        // a paragraph sent back was counted the first time
        if let (Some(j), None) = (k.job.as_mut(), &again) {
            j.done += 1;
        }
        Ok(())
    })
    .await;
    out
}

// ── the methods the reported results used ────────────────

type MethodClaim = pc_core::draft::claims::MethodClaim;

/// The methods the confirmed card and the records report, the records read whole. None without a
/// confirmed card.
pub(super) fn reported_methods(draft_dir: &Path, sess: &Session) -> Option<Vec<pc_core::draft::claims::ReportedMethod>> {
    let card = super::card::confirmed(sess)?;
    let records: Vec<(String, String)> = sess.records.iter().filter_map(|f| Some((f.file.clone(), String::from_utf8_lossy(&std::fs::read(draft_dir.join(ds::RECORDS_DIR).join(&f.file)).ok()?).into_owned()))).collect();
    let records: Vec<(&str, &str)> = records.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    Some(pc_core::draft::claims::reported_methods(card, &records))
}

/// The one check of all four times: what a text claims that the confirmed card and the records do not
/// support. None without a confirmed card: there is nothing to hold it against.
fn method_check(draft_dir: &Path, sess: &Session) -> Option<impl Fn(&str) -> Vec<MethodClaim> + use<>> {
    let reported = reported_methods(draft_dir, sess)?;
    Some(move |text: &str| pc_core::draft::claims::unsupported_methods(text, &reported))
}

// Two choices can assume the same unverified method. Check only fresh planner text,
// before installing the question, so existing author discussions remain untouched.
fn neutral_method_questions(questions: &mut [sk::Thread], sections: &[sk::Section], check: &dyn Fn(&str) -> Vec<MethodClaim>) {
    for q in questions {
        if q.status != "open" || q.messages.iter().any(|m| m.who != "ai") { continue; }
        let mut methods: BTreeSet<_> = std::iter::once(q.question.as_str())
            .chain(q.options.iter().map(|o| o.text.as_str()))
            .flat_map(check).map(|c| c.method).collect();
        // A short name such as "the current joint fit" is ambiguous on its own.
        // Resolve it only against an unverified method in the same planned paragraph.
        let text = std::iter::once(q.question.as_str()).chain(q.options.iter().map(|o| o.text.as_str()))
            .collect::<Vec<_>>().join(" ").to_lowercase();
        if let Some(p) = sections.iter().flat_map(|s| &s.blocks).flat_map(|b| &b.paras).find(|p| p.id == q.anchor) {
            for claim in std::iter::once(p.say.as_str()).chain(p.points.iter()
                .flat_map(|pt| [pt.text.as_str(), pt.detail.as_str()])).flat_map(check) {
                let aliases: &[&str] = match claim.method.as_str() {
                    "joint estimation of slope and intercept" => &["聯合估計", "共同估計", "joint fit", "joint estimation"],
                    "modified integrated calibration index" => &["修正版指標", "改良版指標", "modified index"],
                    "modified expected calibration error" => &["修正校準誤差", "modified error"],
                    _ => &[],
                };
                if aliases.iter().any(|alias| text.contains(alias)) { methods.insert(claim.method); }
            }
        }
        if methods.is_empty() { continue; }
        let names = methods.into_iter().collect::<Vec<_>>().join("、");
        q.question = format!("紀錄尚無法確認是否使用 {names}。這項分析實際採用哪種方法？請提供依據，或先留待確認。");
        q.kind = "missing".into();
        q.options.clear();
        q.messages = vec![sk::Msg { who: "ai".into(), text: q.question.clone() }];
    }
}

/// Explicit writer constraint for any unverified methods still present in a paragraph's planned
/// `say` or `points` (including those with `remove == false` that `reconcile` could not auto-cut).
// Without this, unverified methods flagged by reconcile flow from the skeleton into drafted prose as facts.
fn unverified_methods_note_with(p: &sk::Para, claims: &dyn Fn(&str) -> Vec<MethodClaim>) -> String {
    let mut seen: Vec<(String, String)> = Vec::new();
    let lines = std::iter::once(p.say.as_str())
        .chain(p.points.iter().flat_map(|pt| [pt.text.as_str(), pt.detail.as_str()]));
    for line in lines {
        for c in claims(line) {
            if !seen.iter().any(|(m, _)| m.eq_ignore_ascii_case(&c.method)) {
                seen.push((c.method, c.why));
            }
        }
    }
    if seen.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "\nUnverified methods (not confirmed in the study's records; NEVER state these method names, formulas, or estimators as used in this study — report only the confirmed quantities and procedures from the record):\n",
    );
    for (method, why) in seen {
        out += &format!("- {method} ({why})\n");
    }
    out
}

fn unverified_methods_note(draft_dir: &Path, sess: &Session, p: &sk::Para) -> String {
    let Some(claims) = method_check(draft_dir, sess) else { return String::new() };
    unverified_methods_note_with(p, &claims)
}

/// What a look at the skeleton's methods found: the paragraphs to write again, and what to tell.
#[derive(Default)]
struct Reconciled {
    rewrite: Vec<String>,
    said: Vec<String>,
}

impl Reconciled {
    fn tell(&mut self, line: String) {
        if !self.said.contains(&line) {
            self.said.push(line);
        }
    }
}

/// `text` without `clause` and what joined it on; every other word and mark as it stood.
fn without_clause(text: &str, clause: &str) -> String {
    let Some(at) = text.find(clause) else { return text.to_string() };
    let join = |c: char| c.is_whitespace() || "，,；;、：:".contains(c);
    let mut before = text[..at].trim_end_matches(join);
    for word in [" and", " while", " whereas", " but", "並且", "並", "而", "且"] {
        before = before.strip_suffix(word).map_or(before, |x| x.trim_end_matches(join));
    }
    let mut after = &text[at + clause.len()..];
    let ends = ['.', '。'];
    if before.is_empty() {
        after = after.trim_start_matches(|c| join(c) || ends.contains(&c));
    } else if before.ends_with(ends) {
        after = after.strip_prefix(ends).unwrap_or(after);
    }
    let out = format!("{before}{after}");
    if out.chars().any(char::is_alphanumeric) { out } else { String::new() }
}

/// Cut from the planned lines the method clauses nothing reported supports, ids and order standing, and
/// name what was used where no line says it. What the author wrote or approved is only told.
// A development plan's method went into a point, the writer kept it, and the paper said it was done.
fn reconcile_reported_methods(k: &mut Skeleton, claims: &dyn Fn(&str) -> Vec<MethodClaim>) -> Reconciled {
    let mut out = Reconciled::default();
    for p in k.paras_mut() {
        let authors = p.hand || p.touched || p.state == sk::State::Done || !p.reason.is_empty();
        let id = p.id.clone();
        let whole = format!("{} {}", p.say, p.points.iter().map(|x| format!("{} {}", x.text, x.detail)).collect::<Vec<_>>().join(" ")).to_lowercase();
        let mut cut = false;
        // a point grown from an answer is the author's; a detail only adds to its point, so it may end empty
        let points = p.points.iter_mut().flat_map(|x| {
            let answered = x.from.is_some();
            [(&mut x.text, answered, false, false), (&mut x.detail, answered, true, false)]
        });
        for (line, answered, detail, is_say) in std::iter::once((&mut p.say, false, false, true)).chain(points) {
            for claim in claims(line) {
                let mut new = without_clause(line, &claim.clause);
                for used in claim.instead.iter().filter(|x| !detail && !whole.contains(&x.to_lowercase())) {
                    new = if new.is_empty() { used.clone() } else { format!("{new}；{used}") };
                }
                if new.is_empty() && !detail {
                    new = claim.instead.join("、");
                }
                if authors || answered {
                    out.tell(format!("{id}：「{}」沒有正式依據（{}），沒有自動改，請你看", claim.clause, claim.why));
                    continue;
                }
                if !claim.remove {
                    // Strip unverified methods from the planner's skeleton upfront so the writer never receives
                    // a contradictory prompt ("cover every point" vs "never state this method"), while surfacing
                    // the removal to the author in both job warnings and paragraph problems.
                    if new.is_empty() && is_say {
                        out.tell(format!("{id}：「{}」沒有正式依據（{}），沒有自動改，請你看", claim.clause, claim.why));
                        continue;
                    }
                    let msg = format!("已從骨架移除未確認方法「{}」（{}），請確認是否真的用過", claim.clause, claim.why);
                    out.tell(format!("{id}：{msg}"));
                    if !p.problems.contains(&msg) {
                        p.problems.push(msg);
                    }
                    *line = new;
                    cut = true;
                    continue;
                }
                if new.is_empty() && !detail {
                    out.tell(format!("{id}：「{}」沒有正式依據（{}），沒有自動改，請你看", claim.clause, claim.why));
                    continue;
                }
                out.tell(format!("{id}：骨架原寫「{line}」，改成「{new}」（{}；依 {}）", claim.why, claim.at));
                *line = new;
                cut = true;
            }
        }
        // Drop any planner point that became completely empty after stripping an unverified method so
        // the writer is never asked to cover an empty/removed point.
        if cut && !authors {
            p.points.retain(|pt| pt.from.is_some() || !pt.text.trim().is_empty() || !pt.detail.trim().is_empty());
        }
        let claimed = claims(&p.text);
        for claim in claimed.iter().filter(|c| authors || !c.remove) {
            out.tell(format!("{id}：內文「{}」沒有正式依據（{}），沒有自動改，請你看", claim.clause, claim.why));
        }
        if !authors && !p.text.trim().is_empty() && (cut || claimed.iter().any(|c| c.remove)) {
            out.rewrite.push(id);
        }
    }
    out
}

/// [`reconcile_reported_methods`] on the stored skeleton: after it is planned and before it is written
/// from. The paragraphs to write again.
async fn reconcile(c: &Ctx) -> Vec<String> {
    let Ok(sess) = load(&c.draft_dir) else { return vec![] };
    let Some(claims) = method_check(&c.draft_dir, &sess) else { return vec![] };
    let mut out = Reconciled::default();
    let _ = with_sk(&c.draft_dir, |sess| {
        if let Some(k) = sess.skeleton.as_mut() {
            out = reconcile_reported_methods(k, &claims);
        }
        Ok(())
    })
    .await;
    if !out.said.is_empty() {
        keep_warnings(c, out.said).await;
    }
    out.rewrite
}

/// Once the text is written: a paragraph that still claims a method nothing reported used, or whose
/// planned line was just cut, is written once more.
async fn mend_methods(s: &Shared, c: &Ctx, stale: &[String], written: &[String], model: Option<&str>) {
    let Ok(sess) = load(&c.draft_dir) else { return };
    let Some(claims) = method_check(&c.draft_dir, &sess) else { return };
    let mut said = vec![];
    // Without batching claims::check per section, each mended paragraph triggers its own full LLM check call.
    let mut recheck: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in written.iter().chain(stale.iter().filter(|x| !written.contains(x))) {
        let Some((section, p)) = load(&c.draft_dir).ok().and_then(|x| x.skeleton).and_then(|k| Some((k.section_of(id)?.id.clone(), k.para(id)?.clone()))) else { continue };
        if p.hand || p.state != sk::State::Text {
            continue;
        }
        let wrong: Vec<MethodClaim> = claims(&p.text).into_iter().filter(|x| x.remove).collect();
        if wrong.is_empty() && (written.contains(id) || !stale.contains(id)) {
            continue;
        }
        if !s.llm.limit.take_rewrite() {
            said.push(format!("{id}：統計方法沒有重寫（補寫次數已用完）"));
            continue;
        }
        let mut note = format!("\nThis paragraph is written:\n<<<\n{}\n>>>\nWrite it again, keeping everything else it says, with the methods as they were used.\n", p.text);
        for x in &wrong {
            let used = if x.instead.is_empty() { String::new() } else { format!(" It used {}.", x.instead.join(" and ")) };
            note += &format!("The records do not substantiate {}. Omit that attribution, preserving verified facts.{used}\n", x.method);
        }
        write_para(s, c, id, std::slice::from_ref(id), true, model, None, Some(Again { note, was: p.text.clone() })).await;
        recheck.entry(section).or_default().push(id.clone());
    }
    for (section, ids) in recheck {
        claims::check(s, c, &section, &ids).await;
    }
    if !said.is_empty() {
        keep_warnings(c, said).await;
    }
}

/// What the written paragraphs still claim after every correction.
async fn unmended(c: &Ctx, ids: &[String]) {
    let Ok(sess) = load(&c.draft_dir) else { return };
    let (Some(claims), Some(k)) = (method_check(&c.draft_dir, &sess), sess.skeleton.as_ref()) else { return };
    let said: Vec<String> = ids
        .iter()
        .filter_map(|id| k.para(id))
        .flat_map(|p| claims(&p.text).into_iter().map(move |x| format!("成品檢查 Unverified：{} 寫著沒有正式依據的方法「{}」（{}）", p.id, x.clause, x.why)))
        .collect();
    if !said.is_empty() {
        keep_warnings(c, said).await;
    }
}

/// Before an export: the paper's own text held to the same check.
pub(crate) fn method_marks(paper: &Path) -> Vec<String> {
    let dir = ds::draft_dir(paper);
    let Some(claims) = Session::load_in(&dir).ok().and_then(|sess| method_check(&dir, &sess)) else { return vec![] };
    let mut out = vec![];
    for paragraph in pc_core::open::sections(paper).iter().flat_map(|x| &x.paragraphs).filter(|p| !p.contains("\\begin{")) {
        for x in claims(paragraph) {
            let line = format!("成品檢查 Unverified：內文寫著沒有正式依據的方法「{}」（{}）", x.clause, x.why);
            if !out.contains(&line) {
                out.push(line);
            }
        }
    }
    out
}

// Never spend a paragraph rewrite on an alias. Unproved names keep their table notes.
async fn introduce_names(c: &Ctx, written: &[String]) {
    let mut said = vec![];
    let _ = with_sk(&c.draft_dir, |sess| {
        let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
        for id in written {
            let facts = super::table_loop::names_of(&c.draft_dir, id);
            if facts.is_empty() { continue; }
            let Some(p) = k.para_mut(id).filter(|p| !p.hand && p.state == sk::State::Text) else { continue };
            p.text = super::table_loop::add_names(&facts, &p.text);
            let missing = super::table_loop::names_missing(&facts, &p.text);
            if !missing.is_empty() {
                said.push(format!("{id}：短名 {} 沒有在內文和全名一起寫出，表下的註保留", missing.join("、")));
            }
        }
        Ok(())
    }).await;
    if !said.is_empty() { keep_warnings(c, said).await; }
}

/// What the tables' notes still need the text to say is worked into the paragraphs this job wrote. The
/// same writer writes such a paragraph once more with the facts as data; after the claim check the text
/// is read for them, and the paragraph is kept for those it states. Otherwise it is put back as it was. A
/// paragraph the author typed or approved is only read.
// A sentence forced in word for word read like a list, and the note stayed all the same.
async fn hand_over(s: &Shared, c: &Ctx, written: &[String], model: Option<&str>) {
    let Ok(sess) = load(&c.draft_dir) else { return };
    let wanted = super::table_loop::facts_for_writing(s, c, &sess).await;
    let Some(k) = sess.skeleton.as_ref() else { return };
    let ours = |x: &sk::Para| !x.hand && x.state == sk::State::Text;
    let para = |id: &str| load(&c.draft_dir).ok().and_then(|x| x.skeleton).and_then(|k| k.para(id).cloned());
    let mut said = vec![];
    // id, the paragraph as it was, its facts
    let mut open = vec![];
    for (id, facts) in wanted {
        let Some(clean) = k.para(&id).filter(|p| written.contains(&id) && ours(p)).cloned() else { continue };
        if !facts.iter().any(super::table_loop::worth_a_rewrite) {
            continue;
        }
        if !s.llm.limit.take_rewrite() {
            let why = "補寫次數已用完";
            super::table_loop::record_handover(&c.draft_dir, &id, &facts, &[], Some(why));
            said.push(format!("表註的內容沒有寫進內文（{why}），表註留在表下"));
            continue;
        }
        open.push((id, clean, facts));
    }
    for (id, clean, facts) in &open {
        let Some(was) = para(id).filter(|x| ours(x)).map(|x| x.text) else { continue };
        let note = super::table_loop::handover_note(&clean.text, facts, None);
        write_para(s, c, id, written, true, model, None, Some(Again { note, was })).await;
    }
    for section in &k.sections {
        let mine: Vec<String> = open.iter().filter(|x| k.section_of(&x.0).is_some_and(|s| s.id == section.id)).map(|x| x.0.clone()).collect();
        claims::check(s, c, &section.id, &mine).await;
    }
    for (id, clean, facts) in open {
        let Some(now) = para(&id) else { continue };
        let stated = super::table_loop::handover_proved(&facts, &id, &clean.text, &now.text);
        if !stated.is_empty() {
            super::table_loop::record_handover(&c.draft_dir, &id, &facts, &stated, None);
            continue;
        }
        let _ = with_sk(&c.draft_dir, |sess| {
            // edited meanwhile: the author's text stays
            if let Some(x) = sess.skeleton.as_mut().and_then(|k| k.para_mut(&id)).filter(|x| ours(x) && x.text == now.text) {
                *x = clean.clone();
                x.busy = None;
            }
            Ok(())
        })
        .await;
        let why = "補寫後沒有一項能核對";
        super::table_loop::record_handover(&c.draft_dir, &id, &facts, &[], Some(why));
        said.push(format!("表註的內容沒有寫進內文（{why}），段落改回原樣，表註留在表下"));
    }
    if !said.is_empty() {
        said.truncate(1);
        keep_warnings(c, said).await;
    }
}

/// The labels of the figures and tables that stand in the paper.
fn in_paper(c: &Ctx) -> Vec<String> {
    pc_core::draft::material::floats(&c.dir).into_iter().map(|f| f.id).collect()
}

/// The figure plan's kept floats the paper lacks: stand-ins, so `\ref`s resolve.
pub(super) fn planned_stand_ins(sess: &Session, in_paper: &[String]) -> Vec<String> {
    sess.figures.iter().flat_map(|f| f.kept()).filter(|f| !in_paper.contains(&f.label)).map(pc_core::draft::figures::placeholder).collect()
}

/// The kept inventory's labels the paper and the figure plan lack: stand-ins, so `\ref`s resolve.
fn stand_ins(c: &Ctx, sess: &Session, k: &Skeleton) -> Vec<String> {
    let planned: Vec<String> = sess.figures.iter().flat_map(|f| f.kept()).map(|f| f.label.clone()).collect();
    let in_paper = in_paper(c);
    let mut seen = BTreeSet::new();
    k.inventory
        .iter()
        .filter(|i| i.keep)
        .map(|i| (&i.id, &i.kind, &i.label, &i.title))
        // the confirmed card's own too
        .chain(super::card::confirmed(sess).into_iter().flat_map(|r| &r.cards).map(|x| (&x.label, &x.kind, &x.label, &x.caption)))
        .filter(|(_, _, label, _)| !label.is_empty() && !planned.contains(label) && !in_paper.contains(label) && seen.insert((*label).clone()))
        .map(|(id, kind, label, title)| {
            let kind = if kind == "table" { "table" } else { "figure" };
            pc_core::draft::figures::placeholder(&pc_core::draft::figures::PlannedFloat { id: id.clone(), kind: kind.into(), label: label.clone(), title: title.clone(), ..Default::default() })
        })
        .collect()
}

/// Short forms spelled out in a text, as `(AUROC)`.
fn spelled_out(text: &str) -> BTreeSet<String> {
    let short = |x: &str| x.len() > 1 && x.starts_with(|c: char| c.is_ascii_uppercase()) && x.ends_with(|c: char| c.is_ascii_uppercase()) && x.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
    text.split('(').skip(1).filter_map(|x| x.split_once(')')).map(|x| x.0.strip_suffix('s').unwrap_or(x.0)).filter(|x| short(x)).map(str::to_string).collect()
}

/// Deterministically collapse a duplicate acronym expansion `<expansion> (<ACR>)` (or plural `(<ACR>s)`)
/// to `<ACR>` (or `<ACR>s`) only when the words immediately before the parenthesis genuinely match every
/// letter of `<ACR>` in order. Returns `None` if the words before `(` do not form a clean expansion.
// Without matching all acronym letters in order, acronyms with repeated initials (e.g. ECE, CCN) or non-expansions get corrupted.
pub(crate) fn collapse_spelled_out(text: &str, acr: &str) -> Option<String> {
    const STOP: &[&str] = &["of", "the", "in", "for", "and", "on", "to", "by", "a", "an", "with", "from", "at", "or", "as"];
    let letters: Vec<char> = acr.chars().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_lowercase()).collect();
    if letters.len() < 2 {
        return None;
    }
    // Match either ` (ACR)` or plural ` (ACRs)`.
    let (at, needle_len, replacement) = {
        let singular = format!(" ({acr})");
        let plural = format!(" ({acr}s)");
        match (text.find(&singular), text.find(&plural)) {
            (Some(a), Some(b)) if a <= b => (a, singular.len(), acr.to_string()),
            (Some(_), Some(b)) => (b, plural.len(), format!("{acr}s")),
            (Some(a), None) => (a, singular.len(), acr.to_string()),
            (None, Some(b)) => (b, plural.len(), format!("{acr}s")),
            (None, None) => return None,
        }
    };
    let before = &text[..at];
    // Stay within the current clause so we never cross punctuation.
    let clause_start = before.rfind(['.', ';', ':', ',', '(', ')', '!', '?']).map_or(0, |i| i + 1);
    let clause = &before[clause_start..];
    // Split clause into sub-tokens (splitting on whitespace and hyphens), keeping byte offsets.
    let mut tokens: Vec<(usize, &str)> = Vec::new();
    let mut in_tok = false;
    let mut tstart = 0;
    for (i, c) in clause.char_indices() {
        let is_t = c.is_ascii_alphanumeric();
        if is_t && !in_tok {
            tstart = i;
            in_tok = true;
        } else if !is_t && in_tok {
            tokens.push((tstart, &clause[tstart..i]));
            in_tok = false;
        }
    }
    if in_tok {
        tokens.push((tstart, &clause[tstart..]));
    }
    if tokens.len() < letters.len() {
        return None;
    }
    // The token immediately before `(` must match the last letter of `acr`.
    let last_tok_initial = tokens.last()?.1.chars().next()?.to_ascii_lowercase();
    if last_tok_initial != *letters.last()? {
        return None;
    }
    let max_span = letters.len() + 3;
    let min_start = tokens.len().saturating_sub(max_span);
    // Allow at most 1 unmatched non-stop word only for longer acronyms (>= 4 letters, e.g. AUROC = area under the receiver operating characteristic curve).
    let max_extra = if letters.len() >= 4 { 1 } else { 0 };
    // Prefer exact matches (0 unmatched non-stop words) over 1-extra matches, then shortest span,
    // so a leading word sharing the first initial (e.g. "average area under ... (AUPRC)") is never eaten.
    let start_idx = (min_start..=tokens.len() - letters.len())
        .filter_map(|s| {
            let first_init = tokens[s].1.chars().next().map(|c| c.to_ascii_lowercase());
            if first_init != Some(letters[0]) {
                return None;
            }
            let mut li = 0usize;
            let mut extra = 0usize;
            for &(_, tok) in &tokens[s..] {
                let init = tok.chars().next().map(|c| c.to_ascii_lowercase());
                if li < letters.len() && init == Some(letters[li]) {
                    li += 1;
                } else if STOP.contains(&tok.to_ascii_lowercase().as_str()) {
                    // Prepositions/articles inside an expansion are allowed.
                } else {
                    extra += 1;
                    if extra > max_extra {
                        return None;
                    }
                }
            }
            (li == letters.len()).then_some((extra, tokens.len() - s, s))
        })
        .min_by_key(|&(extra, span, _)| (extra, span))
        .map(|(_, _, s)| s)?;
    let cut_from = clause_start + tokens[start_idx].0;
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..cut_from]);
    out.push_str(&replacement);
    out.push_str(&text[at + needle_len..]);
    Some(out)
}

const REPEATS: &str = "和這篇前面的句子重複";
const NOTATION: &str = "對照表：";

/// In paper order, over what was written together: what needs the earlier paragraphs' text
/// (repeated sentences, a short form spelled out twice, the notation checks). Only the paragraph
/// concerned is written again, once.
// Parallel writing cannot see its neighbours, so what they share is checked after they are back.
async fn check_in_order(s: &Shared, c: &Ctx, sec: &str, written: &[String], model: Option<&str>) {
    for id in written {
        let Ok(sess) = load(&c.draft_dir) else { return };
        let Some(k) = sess.skeleton.as_ref() else { return };
        let Some(section) = k.sections.iter().find(|x| x.id == sec) else { return };
        let paras: Vec<&sk::Para> = section.blocks.iter().flat_map(|b| &b.paras).collect();
        let Some(at) = paras.iter().position(|p| p.id == *id) else { continue };
        let before: Vec<String> = paras[..at].iter().map(|p| p.text.clone()).filter(|t| !t.trim().is_empty()).collect();
        // one paragraph, or the first: it was written with everything it could see
        if !paras[..at].iter().any(|p| written.contains(&p.id)) {
            continue;
        }
        let text = paras[at].text.clone();
        let sentences = pc_core::text::sentences(&text);
        let earlier: Vec<(&str, &str)> = before.iter().map(|t| ("", t.as_str())).collect();
        let card = super::card::confirmed(&sess);
        // a long name of the paper has to come back: only words beyond the names are a repeat
        let repeats: Vec<String> = pc_core::variants::copied_from(&sentences, &earlier, pc_core::variants::REPEATED_WORDS).into_iter().map(|f| f.words).filter(|w| card.is_none_or(|x| nm::beyond_names(x, w) >= 5)).collect();
        let said = spelled_out(&before.join("\n"));
        let mut text = text;
        let mut collapsed_any = false;
        let mut twice: Vec<String> = Vec::new();
        for x in spelled_out(&text).into_iter().filter(|x| said.contains(x)) {
            if let Some(shortened) = collapse_spelled_out(&text, &x) {
                text = shortened;
                collapsed_any = true;
            } else {
                twice.push(x);
            }
        }
        let mut context: Vec<String> = k.sections.iter().filter(|x| x.id != sec).flat_map(|x| &x.blocks).flat_map(|b| &b.paras).map(|p| p.text.clone()).collect();
        context.extend(stand_ins(c, &sess, k));
        // the planned floats too, as the writer had them: nine paragraphs were written again for a right \ref
        context.extend(planned_stand_ins(&sess, &in_paper(c)));
        context.push(before.join("\n\n"));
        let nc = crate::notation::check(&c.dir, &crate::notation::load(&c.ws, &c.dir), &crate::notation::options(&c.ws, &c.dir), &context, &text);
        let mut problems: Vec<String> = paras[at].problems.iter().filter(|x| !x.starts_with(REPEATS) && !x.starts_with(NOTATION)).cloned().collect();
        problems.extend(nc.shown.iter().map(|m| format!("{NOTATION}{m}")));
        problems.extend(repeats.iter().map(|w| format!("{REPEATS}：「{w}」")));
        let orig_text = paras[at].text.clone();
        let _ = with_sk(&c.draft_dir, |sess| {
            if let Some(x) = sess.skeleton.as_mut().and_then(|k| k.para_mut(id)).filter(|x| x.text == orig_text) {
                if collapsed_any {
                    x.text = text.clone();
                }
                x.problems = problems;
                if !repeats.is_empty() || !twice.is_empty() || !nc.blocking.is_empty() {
                    x.busy = Some("write".into());
                }
            }
            Ok(())
        })
        .await;
        if repeats.is_empty() && twice.is_empty() && nc.blocking.is_empty() {
            continue;
        }
        let mut note = String::from("\nThe paragraphs before this one are now written. Write this one again and fix:\n");
        for w in &repeats {
            note += &format!("- the words \"{w}\" repeat an earlier sentence: say it another way or leave it out\n");
        }
        for x in &twice {
            note += &format!("- {x} was spelled out in an earlier paragraph: write only {x}\n");
        }
        for x in &nc.blocking {
            note += &format!("- {x}\n");
        }
        write_para(s, c, id, written, true, model, None, Some(Again { note, was: text })).await;
    }
    claims::check(s, c, sec, written).await;
}

/// A stock sentence frame of the bank found twice in the whole paper: the later paragraph, when
/// this job wrote it, is written again once.
// The same "When a zorp has to keep ..." stood four times in one paper.
async fn stock_twice(s: &Shared, c: &Ctx, written: &[String], model: Option<&str>) {
    let Ok(sess) = load(&c.draft_dir) else { return };
    let Some(k) = sess.skeleton.as_ref() else { return };
    let paras: Vec<&sk::Para> = k.sections.iter().flat_map(|x| &x.blocks).flat_map(|b| &b.paras).collect();
    let texts: Vec<&str> = paras.iter().map(|p| p.text.as_str()).collect();
    let found = match &s.loaded.read().await.profile {
        Some(p) => pc_core::compose::bank_repeats(&p.phrases, &p.variants, &texts),
        None => return,
    };
    for (at, p) in paras.iter().enumerate().filter(|(_, p)| written.contains(&p.id)) {
        let said: Vec<&str> = found.iter().filter(|x| x.0 == at).map(|x| x.1.as_str()).collect();
        if said.is_empty() {
            continue;
        }
        let mut note = String::from("\nWrite this paragraph again. An earlier paragraph of the paper already has this sentence frame, say it in plain words of another shape:\n");
        for x in said {
            note += &format!("- \"{x}\"\n");
        }
        write_para(s, c, &p.id, written, true, model, None, Some(Again { note, was: p.text.clone() })).await;
    }
}

// ── 結果段：規則葉子 ─────────────────────────────────────

fn results_paras(k: &Skeleton) -> Vec<&sk::Para> {
    k.sections.iter().filter(|x| x.role == "results").flat_map(|x| &x.blocks).flat_map(|b| &b.paras).collect()
}

/// What the name sheet and the sharing out of findings left over goes where the author can look:
/// a closed thread on the first Results paragraph, each thing once.
// Nothing is dropped silently.
async fn keep_warnings(c: &Ctx, mut notes: Vec<String>) {
    let _ = with_sk(&c.draft_dir, |sess| {
        let left = match (super::card::confirmed(sess), sess.skeleton.as_ref()) {
            (Some(card), Some(k)) => rules::share_findings(card, &results_paras(k)).1,
            _ => vec![],
        };
        notes.extend(left.into_iter().map(|x| format!("紀錄裡這句發現沒有段落寫到：{x}")));
        if let (Some(card), Some(k)) = (super::card::confirmed(sess), sess.skeleton.as_ref()) {
            let methods: Vec<(&sk::Para, &str)> = k.sections.iter().filter(|x| x.role == "methods").flat_map(|x| &x.blocks).flat_map(|b| b.paras.iter().map(|p| (p, b.heading.as_deref().unwrap_or_default()))).collect();
            if !methods.is_empty() {
                let card = &nm::renamed(card);
                notes.extend(rules::share_methods(card, &methods).1.into_iter().map(|x| format!("紀錄裡這句沒有方法段落寫到：{x}")));
                // Without this warning, a Methods paragraph or point with zero matched record lines silently drops its planned content.
                notes.extend(rules::methods_uncovered_points(card, &methods).into_iter().map(|(id, pt)| {
                    if pt.is_empty() {
                        format!("{id}：這段沒有對應到研究紀錄，請確認骨架重點或補齊紀錄")
                    } else {
                        format!("{id}：重點「{pt}」沒有對應到研究紀錄，請確認或補齊紀錄")
                    }
                }));
                notes.extend(rules::left_to_the_record(card).into_iter().map(|x| format!("流程細節沒寫進正文：{x}")));
            }
        }
        let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
        let Some(at) = results_paras(k).first().map(|p| p.id.clone()) else { return Ok(()) };
        add_notes(k, &at, &notes);
        Ok(())
    })
    .await;
}

/// One line per cited work: its title and the author's note, all that is known of it.
pub(super) fn cited_lines(c: &Ctx, keys: &[String]) -> Vec<String> {
    let (mat, _) = material_of(c);
    // Titles are often only in the paper's own .bib: a note without one reads as the finding.
    let own: Vec<pc_core::bib::Entry> = std::fs::read_dir(&c.dir).into_iter().flatten().flatten().filter(|f| f.path().extension().is_some_and(|x| x == "bib")).filter_map(|f| std::fs::read_to_string(f.path()).ok()).flat_map(|t| pc_core::bib::parse(&t).0).collect();
    keys.iter()
        .filter_map(|key| mat.refs.iter().find(|r| &r.key == key && r.is_citable()))
        .map(|r| {
            let mine = own.iter().find(|e| e.key == r.key);
            let name = mine.filter(|_| r.title.is_empty()).map(|e| (e.title(), e.get("year").unwrap_or_default().to_string())).unwrap_or_else(|| (r.title.clone(), r.year.clone()));
            let title = if name.0.is_empty() { String::new() } else { format!(" {} ({})", name.0, name.1) };
            let note = if r.purpose.is_empty() { String::new() } else { format!("; the author's note: {}", r.purpose) };
            format!("\\cite{{{}}}:{title}{note}", r.key)
        })
        .collect()
}

// Bibliography notes sometimes mix a finding with comments on an old draft
// or code. Implementation details must come from the confirmed study record.
fn literature_only(mut lines: Vec<String>) -> Vec<String> {
    let internal = |note: &str| {
        let lower = note.to_ascii_lowercase();
        lower.split(|c: char| !c.is_ascii_alphabetic()).any(|word| matches!(word, "repo" | "repository"))
            || ["methods draft", "our draft", "our code", "our implementation", "舊稿", "本專案", "本研究程式", "程式碼"]
                .iter().any(|phrase| lower.contains(phrase))
    };
    for line in &mut lines {
        let Some((citation, note)) = line.split_once("; the author's note: ") else { continue };
        if !internal(note) { continue; }
        // Removing only the trigger word leaves the claim intact.
        let kept: Vec<_> = note.split(['／', '\n']).map(str::trim)
            .filter(|part| !part.is_empty() && !internal(part)).collect();
        let text = kept.join(" / ");
        *line = if text.is_empty() { citation.to_owned() } else { format!("{citation}; the author's note: {text}") };
    }
    lines
}

type RulesPart = (&'static str, rules::Leaf, rules::Inputs);

/// The leaf every paragraph of a chapter shares. Results and Discussion state findings first;
/// the other chapters must not.
fn root_leaf(name: &str) -> &'static str {
    if name.starts_with("results/") || name.starts_with("discussion/") { "root" } else { "common" }
}

/// What paragraph `id` is written from under the rule leaves. None: a paragraph the leaves do not
/// cover (no confirmed card, another chapter, or it waits for a pending result): today's path.
fn rules_inputs(c: &Ctx, sess: &Session, k: &Skeleton, id: &str) -> Option<Result<RulesPart, String>> {
    let card = super::card::confirmed(sess)?;
    let (p, section) = (k.para(id)?, k.section_of(id)?);
    if !p.pending.is_empty() {
        return None;
    }
    let heading = k.block_of(id).and_then(|b| b.heading.as_deref()).unwrap_or_default();
    let name = match section.role.as_str() {
        "results" => rules::results_leaf(&p.kind),
        "discussion" => rules::discussion_leaf(&p.kind, heading),
        role => {
            let last = section.blocks.iter().flat_map(|b| &b.paras).last().is_some_and(|x| x.id == p.id);
            rules::chapter_leaf(role, &p.kind, heading, last)?
        }
    };
    let leaf = match rules::leaf(&c.ws, name) {
        Ok(l) => l,
        Err(e) => return Some(Err(e)),
    };
    if section.role != "results" {
        // the plain names go in first: the paragraphs' shares are found in the words the text uses
        let plain = &nm::renamed(card);
        let mut inputs = match section.role.as_str() {
            "discussion" => rules::gather_discussion(plain, k, p, literature_only(cited_lines(c, &p.cites)), &sess.takeaway),
            "methods" => rules::gather_methods(plain, k, p, literature_only(cited_lines(c, &p.cites))),
            "conclusion" => rules::gather_conclusion(plain, k, p, &sess.takeaway),
            _ => rules::gather_introduction(plain, k, p, cited_lines(c, &p.cites), &sess.takeaway, &c.key_value),
        };
        if section.role == "discussion" {
            claims::place(c, sess, k, p, name, &mut inputs);
        }
        return Some(Ok((name, leaf, inputs.renamed(&nm::Renamer::of(card)))));
    }
    let (before, after) = k.writing_neighbours(id);
    let say = |x: Option<String>| x.and_then(|x| k.para(&x).map(|p| p.say.clone())).unwrap_or_default();
    let files: Vec<(String, String)> = sess
        .records
        .iter()
        .filter_map(|f| std::fs::read(c.draft_dir.join(ds::RECORDS_DIR).join(&f.file)).ok().map(|b| (f.file.clone(), String::from_utf8_lossy(&b).into_owned())))
        .collect();
    let tables = pc_core::draft::card::source_tables(&files);
    let mine = rules::share_findings(card, &results_paras(k)).0.remove(id).unwrap_or_default();
    let mut inputs = rules::gather(card, &tables, &ds::records_text_in(&c.draft_dir, &sess.records, usize::MAX), p, &mine, &say(before), &say(after));
    inputs = inputs.renamed(&nm::Renamer::of(card));
    claims::place(c, sess, k, p, name, &mut inputs);
    Some(Ok((name, leaf, inputs)))
}

/// What goes with a leaf prompt whatever the leaf: the number forms, the words to avoid, what
/// the author said never to write.
fn evidence_notes(c: &Ctx, sess: &Session, k: &Skeleton, p: &sk::Para, already: &str) -> String {
    let id = &p.id;
    let mut more = String::new();
    more += &claims::for_para(c, sess, k, id);
    if let Some(card) = super::card::confirmed(sess) {
        let ids = sk::collect_evidence_ids(p);
        let names = nm::Renamer::of(card);
        for e in &card.entries {
            if !ids.contains(&e.evidence_id()) || (!e.paras.is_empty() && !e.paras.contains(&p.id)) { continue; }
            let role = k.section_of(id).map(|s| s.role.as_str()).unwrap_or("");
            // An Introduction must never inherit study results through a mistaken point link.
            if !matches!((role, e.kind.as_str()),
                ("methods", "method" | "metric" | "population" | "limit" | "disclosure") |
                ("results", "finding" | "limit" | "metric") |
                ("discussion", "finding" | "limit") |
                ("introduction", "method")) { continue; }
            let fact = rules::extra_evidence(e, &names, already);
            if !fact.is_empty() {
                more += &format!("\nConfirmed {} for this paragraph only: {}\n", e.kind, fact);
            }
        }
    }
    more += &unverified_methods_note(&c.draft_dir, sess, p);
    more += &super::table_loop::name_brief(&super::table_loop::names_of(&c.draft_dir, id));
    more
}

fn results_more(sess: &Session, p: &sk::Para) -> String {
    let mut x = format!("\n{}", skp::NUMBER_RULE);
    if let Some(card) = super::card::confirmed(sess) {
        x += &od::avoid_line(&card.odd);
    }
    let banned: Vec<String> = pc_core::draft::notes::for_paragraph(sess, "Results", &skp::outline_para(p)).iter().flat_map(|n| n.banned.clone()).collect();
    if !banned.is_empty() {
        x += &format!("The author said never to use: {}.\n", banned.join(", "));
    }
    x += &match super::card::confirmed(sess) {
        Some(card) => nm::Renamer::of(card).text(&ask::takeaway_line(&sess.takeaway, true)),
        None => ask::takeaway_line(&sess.takeaway, true),
    };
    x
}

/// What goes with an Introduction, Methods or Conclusion leaf prompt: what [`leaf_more`] carries,
/// the author's answers for this paragraph, the number forms, his words to avoid and, in Methods,
/// the registered symbols.
fn chapter_more(sess: &Session, k: &Skeleton, p: &sk::Para, section: &str, notation: &lore_notation::Notation, avoid: &[String]) -> String {
    // leaf_more -> skp::write_more already appends NUMBER_RULE; adding it again duplicated the rule in the prompt.
    let mut x = leaf_more(sess, k, p, section) + &k.answers_for(&p.id);
    if !avoid.is_empty() {
        x += &format!("Avoid these words: {}.\n", avoid.join(", "));
    }
    if section == "Methods" {
        x += "End procedural Methods paragraphs on the last concrete step; do not add a generic closing sentence.\n";
    }
    // Without it a symbol of the equations or the workflow figure is never defined in the text.
    if section == "Methods" && !notation.entries.is_empty() {
        x += "\nDefine every symbol at its first use. Registered notation:\n";
        for e in notation.entries.iter().take(24) {
            x += &format!("- {} ({})\n", e.latex.as_deref().unwrap_or(&e.id), e.meaning.as_deref().unwrap_or(""));
        }
    }
    x
}

/// What goes with a Discussion leaf prompt: the rules the usual prompt gave this paragraph and no
/// leaf holds (its block and links, the author's decisions and notes, claims to call back, pending
/// results not to state).
// Rules were lost in rewrites before: each one the old Discussion prompt carried stays here or in a leaf.
fn leaf_more(sess: &Session, k: &Skeleton, p: &sk::Para, section: &str) -> String {
    let outline = skp::outline_para(p);
    let mut x = skp::write_more(&super::card::carded_skeleton(sess, k), &p.id);
    x += &pc_core::draft::pending::not_here(sess);
    let claims = |full: bool| sess.claims.iter().filter(|c| (c.home == section) == full && p.sources.contains(&c.id)).map(|c| format!("- {}\n", c.en)).collect::<String>();
    if !claims(true).is_empty() {
        x += &format!("State these claims in full here:\n{}", claims(true));
    }
    if !claims(false).is_empty() {
        x += &format!("Only call these back in a few words (they are stated in full elsewhere):\n{}", claims(false));
    }
    let accepted: String = sess.review.iter().flat_map(|r| &r.suggestions).filter(|x| x.accepted == Some(true)).map(|a| format!("- {}\n", a.detail)).collect();
    if !accepted.is_empty() {
        x += &format!("Decisions the author accepted for the whole paper (respect them):\n{accepted}");
    }
    x += &pc_core::draft::notes::block(&pc_core::draft::notes::for_paragraph(sess, section, &outline));
    x += &pc_core::draft::figures::paragraph_block(sess, &p.floats);
    if let Some(card) = super::card::confirmed(sess) {
        x += &od::avoid_line(&card.odd);
        x = nm::Renamer::of(card).text(&x);
    }
    x
}

// Identical headings may occur in different sections. Use block identity, never title text.
fn result_groups(section: &sk::Section, ids: &[String], force: bool, size: usize) -> Vec<Vec<String>> {
    let mut groups = vec![];
    if section.role != "results" || section.id.is_empty() || !matches!(size, 2 | 4) { return groups; }
    for block in &section.blocks {
        // Imported headings may have nested levels. Keep them on the single writer.
        if block.id.is_empty() || !block.raw_headings.is_empty() { continue; }
        let mut run = Vec::new();
        for p in &block.paras {
            let eligible = !p.id.is_empty() && ids.contains(&p.id) && !p.hand && p.state != sk::State::Done
                && p.pending.is_empty() && (force || p.text.trim().is_empty())
                && ![&p.text, &p.say].iter().any(|t| ["\\section", "\\subsection", "\\subsubsection"].iter().any(|h| t.contains(h)));
            if eligible { run.push(p.id.clone()); }
            if !eligible || run.len() == size {
                if run.len() > 1 { groups.push(std::mem::take(&mut run)); }
                run.clear();
            }
        }
        if run.len() > 1 { groups.push(run); }
    }
    groups
}

// Keep a snapshot for missing replies too. A user may have edited the draft during another call.
struct GroupReply {
    section: String,
    block: String,
    before: sk::Para,
    headings: Vec<String>,
    answers: String,
    text: Result<Option<String>, String>,
}

impl GroupReply {
    fn current(&self, k: &Skeleton, p: &sk::Para) -> bool {
        p == &self.before && !p.hand && p.state != sk::State::Done
            && k.answers_for(&p.id) == self.answers
            && k.section_of(&p.id).is_some_and(|s| s.id == self.section && s.role == "results")
            && k.block_of(&p.id).is_some_and(|b| b.id == self.block && b.raw_headings == self.headings)
    }
}

async fn write_results_groups(s: &Shared, c: &Ctx, sec: &str, ids: &[String], force: bool, model: Option<&str>, size: usize) -> BTreeMap<String, GroupReply> {
    let mut replies = BTreeMap::new();
    let Ok(sess) = load(&c.draft_dir) else { return replies };
    let Some(k) = sess.skeleton.as_ref() else { return replies };
    let Some(section) = k.sections.iter().find(|x| x.id == sec && x.role == "results") else { return replies };
    for id in ids {
        if let (Some(p), Some(b)) = (k.para(id), k.block_of(id)) {
            replies.insert(id.clone(), GroupReply {
                section: sec.into(), block: b.id.clone(), before: p.clone(), headings: b.raw_headings.clone(), answers: k.answers_for(id), text: Ok(None),
            });
        }
    }
    for group in result_groups(section, ids, force, size) {
        let reply = write_results_whole(s, c, &sess, k, &group, model).await;
        for id in group {
            if let Some(r) = replies.get_mut(&id) {
                r.text = reply.as_ref().map(|texts| texts.get(&id).cloned()).map_err(Clone::clone);
            }
        }
    }
    replies
}

async fn write_results_whole(s: &Shared, c: &Ctx, sess: &Session, k: &Skeleton, ids: &[String], model: Option<&str>) -> Result<BTreeMap<String, String>, String> {
    let mut parts = vec![];
    let mut more = Vec::<String>::new();
    let env = super::compose_env(s, c, &sess, "Results", None, None).await;
    for id in ids {
        if let Some(part) = rules_inputs(c, &sess, k, id) {
            let mut part = part?;
            part.2.length = env.results_length(k.section_of(id).and_then(|x| x.blocks.iter().flat_map(|b| &b.paras).position(|p| p.id == *id)).unwrap_or(0));
            parts.push(part);
            if let Some(p) = k.para(id) {
                // A longest-only rule dropped a shorter paragraph's bans and limits.
                let x = results_more(sess, p);
                if !more.contains(&x) { more.push(x); }
            }
        }
    }
    if parts.len() != ids.len() {
        return Ok(Default::default());
    }
    let want: Vec<String> = parts.iter().map(|p| p.2.id.clone()).collect();
    let mut prompt = rules::section_prompt(&rules::leaf(&c.ws, "root")?, &parts);
    let guard = crate::workspace_guard(s).await;
    prompt.system += &more.join("\n");
    for id in ids {
        if let Some(p) = k.para(id) {
            let notes = evidence_notes(c, sess, k, p, "");
            if !notes.is_empty() { prompt.user += &format!("\nFor {id} only:\n{notes}\n"); }
        }
    }
    // the journal's requirements, as for a paragraph written alone
    prompt.system += &super::topaper::venue_of(c).section("Results");
    prompt.system += &guard.rule.prompt_line();
    prompt.system += spelling_of(c, &sess).map(rules::spelling_line).unwrap_or_default();
    let (texts, _) = engine::structured(&engines(s), rules::SECTION_TASK, &prompt, rules::section_schema(&want), model, |x| rules::parse_group(x, &want)).await?;
    Ok(texts)
}

// ── 為什麼 ───────────────────────────────────────────────

/// The why questions of a skeleton, as `choice` threads on their paragraphs: the model picks
/// the results worth asking about (at most [`rules::MAX_WHY`]) and drafts premise and reasons from
/// the card, a second call takes out the options that would defeat the paper or cannot be true,
/// the program adds 只描述. A skeleton already asked is left alone: a cause is asked once.
async fn ask_why(s: &Shared, c: &Ctx, model: Option<&str>) -> Result<(), String> {
    if load(&c.draft_dir).ok().and_then(|x| x.skeleton).is_none_or(|k| k.threads.iter().any(|t| k.why.contains_key(&t.id))) {
        return Ok(());
    }
    let notes = super::card::ensure_names(s, c).await;
    keep_warnings(c, notes).await;
    let sess = load(&c.draft_dir).map_err(|_| "讀不到 session".to_string())?;
    let Some(k) = sess.skeleton.as_ref() else { return Ok(()) };
    let mains = k.sections.iter().filter(|x| x.role == "results").flat_map(|x| &x.blocks).flat_map(|b| &b.paras).filter(|p| rules::is_main(&p.kind));
    let mut inputs = vec![];
    for p in mains.filter(|p| p.result_reason.is_none()) {
        if let Some(part) = rules_inputs(c, &sess, k, &p.id) {
            inputs.push(part?.2);
        }
    }
    if inputs.is_empty() {
        return Ok(());
    }
    let (found, dropped) = draft_why(s, &sess, &inputs, "", model).await?;
    let unasked: Vec<&str> = inputs.iter().map(|i| i.id.as_str()).filter(|id| !found.iter().any(|q| q.id == *id)).collect();
    eprintln!("為什麼: 問 {} 題，不問 {}", found.len(), unasked.join("、"));
    with_sk(&c.draft_dir, |sess| {
        let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
        for q in found {
            if k.para(&q.id).is_none() {
                continue;
            }
            let (options, bases) = why_options(&q);
            let text = q.question();
            let tid = k.add_thread(sk::Thread { anchor: q.id.clone(), kind: "choice".into(), status: "open".into(), question: text.clone(), options, messages: vec![sk::Msg { who: "ai".into(), text }], ..Default::default() });
            k.why.insert(tid, bases);
        }
        keep_dropped(k, &dropped);
        Ok(())
    })
    .await
    .map(|_| ())
    .map_err(|_| "存不進骨架".to_string())
}

/// The thread's options and the basis of each: the drafted ones, the recommended first, then 只描述.
fn why_options(q: &rules::Why) -> (Vec<sk::Opt>, Vec<rules::Basis>) {
    let mut texts: Vec<String> = q.options.iter().enumerate().map(|(n, o)| o.shown(n == 0)).collect();
    texts.push(rules::DESCRIBE_ONLY.into());
    let mut bases: Vec<rules::Basis> = q.options.iter().map(|o| o.basis).collect();
    bases.push(rules::Basis::None);
    (sk::options(texts), bases)
}

/// A real limitation taken out of the options does not vanish: a closed thread on its paragraph.
fn keep_dropped(k: &mut Skeleton, dropped: &[ask::Dropped]) {
    for d in dropped {
        eprintln!("為什麼: 拿掉 {}「{}」{}", d.para, d.text, d.reason);
        let note = format!("可考慮寫成限制：{}（沒放進選項：{}）", d.text, d.reason);
        if d.note && k.para(&d.para).is_some() && !k.threads.iter().any(|t| t.anchor == d.para && t.conclusion == note) {
            k.add_thread(sk::Thread { anchor: d.para.clone(), kind: "missing".into(), status: "done".into(), conclusion: note, ..Default::default() });
        }
    }
}

/// What every why question and its check are given once: the card's shared entries, its words
/// (without them the lab's words reached the author) and the take-home message.
fn why_shared(sess: &Session) -> String {
    let mut x = String::from("## Study record\n");
    if let Some(card) = super::card::confirmed(sess) {
        for e in &card.entries {
            x += &format!("- [{}] {}\n", e.kind, e.text.trim());
        }
        if !card.terms.is_empty() {
            x += "\nUse the paper's word, never the lab's:\n";
            for t in &card.terms {
                x += &format!("- {} → {}\n", t.lab, t.paper);
            }
        }
        x += &od::avoid_line(&card.odd);
    }
    let take = sess.takeaway.trim();
    if !take.is_empty() {
        x += &format!("\nTake-home message the author chose: {take}\n");
    }
    match super::card::confirmed(sess) {
        // the lab side of the word list stays as it is: a name there is the one not to use
        Some(card) => nm::Renamer::of(card).text(&x),
        None => x,
    }
}

/// The questions drafted, their marks checked, and screened. One left with fewer than 2 options is
/// drafted once more; one left with none, or judged not worth asking, is gone. `again` = asks anew.
async fn draft_why(s: &Shared, sess: &Session, inputs: &[rules::Inputs], again: &str, model: Option<&str>) -> Result<(Vec<rules::Why>, Vec<ask::Dropped>), String> {
    let shared = why_shared(sess);
    let claims = super::card::confirmed(sess).map(|card| card.cards.iter().map(|x| format!("- {}: {}\n", x.caption, x.claim)).collect::<String>()).unwrap_or_default();
    let claims = super::card::confirmed(sess).map(|card| nm::Renamer::of(card).text(&claims)).unwrap_or(claims);
    let findings = format!("{shared}\n{claims}");
    let record: String = format!("{findings}\n{}", inputs.iter().map(|i| i.card.as_str()).collect::<Vec<_>>().join("\n"));
    let round = |inputs: Vec<rules::Inputs>, again: String| {
        let (shared, findings, record) = (&shared, &findings, &record);
        async move {
            let ids: Vec<String> = inputs.iter().map(|i| i.id.clone()).collect();
            let every = !again.is_empty();
            let prompt = rules::why_prompt(&inputs, shared, &again);
            let (mut found, _) = engine::structured(&engines(s), rules::WHY_TASK, &prompt, rules::why_schema(), model, |x| rules::parse_why(x, &ids, every)).await?;
            if found.is_empty() {
                return Ok((found, vec![]));
            }
            rules::mark(&mut found, record);
            let check = ask::check_prompt(&sess.takeaway, findings, &found);
            let (got, _) = engine::structured(&engines(s), ask::CHECK_TASK, &check, ask::check_schema(), model, |x| ask::parse_check(x, &found)).await?;
            // one asked again stays: the author wants it
            if !every {
                for u in got.unasked.iter() {
                    eprintln!("為什麼: 不問 {}：{}", u.id, u.reason);
                }
                found.retain(|q| !got.unasked.iter().any(|u| u.id == q.id));
            }
            Ok::<_, String>(ask::screen(found, &got.verdicts))
        }
    };
    let (mut found, mut dropped) = round(inputs.to_vec(), again.to_string()).await?;
    let thin: BTreeSet<String> = found.iter().filter(|q| q.options.len() < 2).map(|q| q.id.clone()).collect();
    if !thin.is_empty() {
        let out: String = dropped.iter().filter(|d| thin.contains(&d.para)).map(|d| format!("- {}: {} ({})\n", d.para, d.text, d.reason)).collect();
        let more = format!("{again}\n## Not offered\nThese options were rejected; draft others that are not open to the same objection:\n{out}");
        let (next, also) = round(inputs.iter().filter(|i| thin.contains(&i.id)).cloned().collect(), more).await?;
        for q in next {
            if let Some(old) = found.iter_mut().find(|x| x.id == q.id && x.options.len() <= q.options.len()) {
                *old = q;
            }
        }
        dropped.extend(also);
    }
    found.retain(|q| !q.options.is_empty());
    Ok((found, dropped))
}

// ── 先定結論 ─────────────────────────────────────────────

/// What the author typed in this paper's interview and on its skeleton.
fn own_words(c: &Ctx, sess: &Session) -> String {
    let mut own = vec![];
    if !sess.hook.reader_accepts.trim().is_empty() || !sess.hook.twist.trim().is_empty() {
        own.push(format!("Readers already accept: {} / the twist: {}", sess.hook.reader_accepts.trim(), sess.hook.twist.trim()));
    }
    own.extend(ds::read_turns_in(&c.draft_dir).into_iter().filter(|t| t.who == ds::Who::Me).map(|t| t.text));
    own.extend(sess.skeleton.iter().flat_map(|k| &k.threads).filter(|t| t.anchor != ask::TAKEAWAY_ANCHOR).flat_map(|t| &t.messages).filter(|m| m.who == "me").map(|m| m.text.clone()));
    pc_core::draft::fallback::cut(&own.join("\n"), 8_000)
}

/// The take-home question and its options, drafted from the confirmed card (never the raw record).
async fn draft_takeaway(s: &Shared, c: &Ctx, sess: &Session, again: &str, model: Option<&str>) -> Result<(String, Vec<sk::Opt>), String> {
    let card = super::card::block(&c.draft_dir, sess).ok_or("公版紀錄還沒確認")?;
    let root = rules::leaf(&c.ws, "root")?;
    let odd = super::card::confirmed(sess).map(|card| od::avoid_line(&card.odd)).unwrap_or_default();
    let house = format!("Writing rules of the paper: {} {}{odd}\n", root.check, root.avoid);
    let prompt = ask::takeaway_prompt(&card, &c.key_value, &own_words(c, sess), &house, again);
    let ((study, got), _) = engine::structured(&engines(s), ask::TAKEAWAY_TASK, &prompt, ask::takeaway_schema(), model, ask::parse_takeaway).await?;
    Ok((ask::takeaway_question(&study), sk::options(got.iter().enumerate().map(|(n, o)| o.shown(n == 0)).collect())))
}

/// Ask the take-home question on a task of its own. The job is marked and held by the caller.
fn spawn_takeaway(s: &Shared, c: &Ctx, held: Held, model: Option<String>) {
    let (s2, c2) = (s.clone(), own(c));
    let mut cancel = super::cancel_rx(s, &c.draft_dir);
    tokio::spawn(async move {
        let _held = held;
        let work = async {
            let sess = load(&c2.draft_dir).map_err(|_| "讀不到 session".to_string())?;
            let (text, options) = draft_takeaway(&s2, &c2, &sess, "", model.as_deref()).await?;
            with_sk(&c2.draft_dir, |sess| {
                let k = sess.skeleton.get_or_insert_with(Default::default);
                k.add_thread(sk::Thread { anchor: ask::TAKEAWAY_ANCHOR.into(), kind: "choice".into(), status: "open".into(), question: text.clone(), options, messages: vec![sk::Msg { who: "ai".into(), text }], ..Default::default() });
                Ok(())
            })
            .await
            .map(|_| ())
            .map_err(|_| "存不進骨架".to_string())
        };
        let r = tokio::select! {
            _ = super::wait_cancel(&mut cancel) => Ok(()),
            r = work => r,
        };
        if let Err(e) = &r {
            eprintln!("出題: {e}");
        }
        end_job(&c2.draft_dir, r).await;
    });
}

/// The take-home question or a why question: answered without a fill-in.
fn is_asked(k: &Skeleton, t: &sk::Thread) -> bool {
    t.anchor == ask::TAKEAWAY_ANCHOR || k.why.contains_key(&t.id) || flow_list::label_of(&t.anchor).is_some()
}

fn conclude(k: &mut Skeleton, thread: &str, said: &str) -> Result<(), String> {
    let x = k.thread_mut(thread).ok_or("沒有這一題")?;
    x.status = "done".into();
    x.conclusion = said.into();
    Ok(())
}

/// The words could not be used: the question is open again and the failure is shown.
async fn reopen(dir: &Path, thread: &str, why: String) {
    let _ = with_sk(dir, |sess| {
        if let Some(k) = sess.skeleton.as_mut() {
            if let Some(t) = k.thread_mut(thread).filter(|t| t.status == "answered") {
                t.status = "open".into();
            }
            if k.job.is_none() {
                k.job = Some(sk::Job { error: why, ..job("ask", "回覆沒有處理好", 1) });
            }
        }
        Ok(())
    })
    .await;
}

/// Fast deterministic check for an author's reply before calling the intent-judge LLM.
/// Only matches exact option text (e.g. "照這樣畫"); free-text replies always go to the LLM so the author's intent is never misread.
// Without exact-option fast path, confirming a flow list with "照這樣畫" wastes an LLM call and can misroute into redrafting.
pub(crate) fn fast_reply(shown: &[String], words: &str) -> Option<(bool, usize)> {
    let w = words.trim();
    if w.is_empty() {
        return None;
    }
    shown
        .iter()
        .position(|o| {
            let first = o.lines().next().unwrap_or(o).trim();
            o.trim() == w || first == w
        })
        .map(|i| (true, i + 1))
}

/// The words typed on an asked question (its last message of the author's): stored as the answer
/// when they are one, else the question is drafted again with them and stays open.
async fn heard(s: &Shared, c: &Ctx, t: &sk::Thread, model: Option<&str>) -> Result<(), String> {
    let sess = load(&c.draft_dir).map_err(|_| "讀不到 session".to_string())?;
    super::card::gate(&sess)?;
    let k = sess.skeleton.as_ref().ok_or("還沒有骨架")?;
    let mine: Vec<&str> = t.messages.iter().filter(|m| m.who == "me").map(|m| m.text.as_str()).collect();
    let words = mine.last().copied().ok_or("沒有回覆")?;
    let shown: Vec<String> = t.options.iter().map(|o| o.text.clone()).collect();
    let (got_answer, got_pick) = match fast_reply(&shown, words) {
        Some(r) => r,
        None => {
            let prompt = ask::reply_prompt(&t.question, &shown, words);
            let r = engine::structured(&engines(s), ask::REPLY_TASK, &prompt, ask::reply_schema(), model, ask::parse_reply).await?.0;
            (r.answer, r.pick)
        }
    };
    if let Some(label) = flow_list::label_of(&t.anchor) {
        // only words that do nothing but choose 「照這樣畫」 confirm: a change redrafts the list
        if got_answer && got_pick == 1 && !shown.is_empty() {
            return confirm_flow(s, c, &t.id, label).await;
        }
        return redraft_flow(s, c, &sess, t, label, &ask::again_block(&t.question, &shown, &mine.join("\n")), model).await;
    }
    let takeaway = t.anchor == ask::TAKEAWAY_ANCHOR;
    let picked = got_pick.checked_sub(1).and_then(|n| t.options.get(n));
    if got_answer && takeaway {
        let said = picked.map_or(words, |o| ask::sentence(&o.text)).to_string();
        let held = hold(&c.draft_dir, "job").ok_or("還有工作在進行")?;
        if k.exists() {
            ds::snapshot_in(&c.draft_dir)?;
        }
        with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().ok_or("還沒有骨架")?;
            conclude(k, &t.id, &said)?;
            k.job = Some(job("plan", "排骨架", 1));
            sess.takeaway = said.clone();
            Ok(())
        })
        .await
        .map_err(|_| "存不進骨架".to_string())?;
        spawn_plan(s, c, held, false, model.map(str::to_string));
        return Ok(());
    }
    if got_answer {
        return with_sk(&c.draft_dir, |sess| {
            let k = sess.skeleton.as_mut().ok_or("還沒有骨架")?;
            // the words are in the thread already
            let said = k.thread(&t.id).map(|x| x.messages.clone()).ok_or("沒有這一題")?;
            match picked {
                Some(o) => answer_why(k, t, std::slice::from_ref(&o.id), "")?,
                None => answer_why(k, t, &[], words)?,
            }
            k.thread_mut(&t.id).ok_or("沒有這一題")?.messages = said;
            Ok(())
        })
        .await
        .map(|_| ())
        .map_err(|_| "存不進回答".to_string());
    }
    let again = ask::again_block(&t.question, &shown, &mine.join("\n"));
    let (question, options, bases, dropped) = if takeaway {
        let (question, options) = draft_takeaway(s, c, &sess, &again, model).await?;
        (question, options, vec![], vec![])
    } else {
        let (_, _, inputs) = rules_inputs(c, &sess, k, &t.anchor).ok_or("這一段現在沒有可問的結果")??;
        let (found, dropped) = draft_why(s, &sess, std::slice::from_ref(&inputs), &again, model).await?;
        let q = found.first().ok_or("沒有重出成功")?;
        let (options, bases) = why_options(q);
        (q.question(), options, bases, dropped)
    };
    with_sk(&c.draft_dir, |sess| {
        let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
        if let Some(x) = k.thread_mut(&t.id) {
            x.question = question.clone();
            x.options = options;
            x.status = "open".into();
            x.messages.push(sk::Msg { who: "ai".into(), text: question });
            if !takeaway {
                k.why.insert(t.id.clone(), bases);
            }
        }
        keep_dropped(k, &dropped);
        Ok(())
    })
    .await
    .map(|_| ())
    .map_err(|_| "存不進骨架".to_string())
}

/// 「照這樣畫」: the list is confirmed and the figure drawn behind, as a job.
async fn confirm_flow(s: &Shared, c: &Ctx, thread: &str, label: &str) -> Result<(), String> {
    let mut stored = flow_list::stored(&c.draft_dir, label).ok_or("找不到這張圖的清單")?;
    // a figure with a nameless model is not drawn: the architecture is typed first
    if stored.list.unnamed() {
        return Err("先打字告訴我模型的架構".into());
    }
    let held = hold(&c.draft_dir, "job").ok_or("還有工作在進行")?;
    stored.confirmed = true;
    flow_list::store(&c.draft_dir, label, stored)?;
    let (sess, ()) = with_sk(&c.draft_dir, |sess| {
        let k = sess.skeleton.as_mut().ok_or("還沒有骨架")?;
        conclude(k, thread, flow_list::DRAW)?;
        k.job = Some(job("floats", "畫流程圖", 1));
        Ok(())
    })
    .await
    .map_err(|_| "存不進骨架".to_string())?;
    let (s2, c2, label) = (s.clone(), own(c), label.to_string());
    tokio::spawn(async move {
        let _held = held;
        let report = super::autofloats::materialize(&s2, &c2, &sk::project::reading(sess), Some(&label)).await;
        note_warnings(&c2, &report.warnings).await;
        let r = if report.errors.is_empty() { Ok(()) } else { Err(report.errors.join("；")) };
        end_job(&c2.draft_dir, r).await;
    });
    Ok(())
}

/// Words that are not a plain yes: the list drafted again with them and asked again.
async fn redraft_flow(s: &Shared, c: &Ctx, sess: &Session, t: &sk::Thread, label: &str, again: &str, model: Option<&str>) -> Result<(), String> {
    let stored = super::autofloats::redraft_flow_list(s, c, sess, label, again, model).await?;
    with_sk(&c.draft_dir, |sess| {
        if let Some(k) = sess.skeleton.as_mut().filter(|k| k.thread(&t.id).is_some()) {
            flow_list::ask(k, label, &stored);
        }
        Ok(())
    })
    .await
    .map(|_| ())
    .map_err(|_| "存不進骨架".to_string())
}

/// The answer to a why question fills the paragraph's reason; no model call. An option keeps its
/// basis; words of the author's own count as a conjecture unless an option marked as data was
/// picked with them.
fn answer_why(k: &mut Skeleton, t: &sk::Thread, picked: &[String], typed: &str) -> Result<(), String> {
    let bases = k.why.get(&t.id).cloned().unwrap_or_default();
    let at = picked.iter().find_map(|o| t.options.iter().position(|x| &x.id == o));
    let typed = typed.trim();
    let option = at.and_then(|i| Some((t.options.get(i)?, *bases.get(i)?)));
    let reason = match option {
        _ if !typed.is_empty() => rules::Reason { text: typed.into(), basis: if option.is_some_and(|o| o.1 == rules::Basis::Data) { rules::Basis::Data } else { rules::Basis::Conjecture } },
        Some((_, rules::Basis::None)) => rules::Reason::default(),
        Some((o, basis)) => rules::Reason { text: o.text.rsplit_once('（').map_or(o.text.as_str(), |x| x.0).into(), basis },
        None => return Err("先選一個或說說看".into()),
    };
    let said = if typed.is_empty() { option.map(|o| o.0.text.clone()).unwrap_or_default() } else { typed.to_string() };
    let x = k.thread_mut(&t.id).ok_or("沒有這一題")?;
    x.messages.push(sk::Msg { who: "me".into(), text: said.clone() });
    x.status = "done".into();
    x.conclusion = said;
    let before = k.answers_for(&t.anchor);
    if let Some(p) = k.para_mut(&t.anchor) {
        p.result_reason = Some(reason);
    }
    // only what the answer touches is redone; 只描述 leaves a text without a cause as it was
    if k.answers_for(&t.anchor) != before {
        k.mark_answered(&t.anchor);
    }
    Ok(())
}

/// Ask the why questions of a skeleton planned before there were any.
async fn post_why(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<PregenBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(super::model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    tri!(super::card::gate(&tri!(load(&c.draft_dir))).map_err(bad));
    let Some(_held) = hold(&c.draft_dir, "job") else { return conflict("還有工作在進行") };
    tri!(ask_why(&s, &c, mref.as_deref()).await.map_err(|e| bad(&e)));
    let sess = tri!(load(&c.draft_dir));
    reply(&c, &sess)
}

/// 用詞, once over what the job wrote and before it can reach the paper: only words the
/// confirmed card does not have. A sentence with a flagged word is rewritten once (潤飾's path);
/// the rewrite stays only if every reference, citation and number is as it was. What could not
/// be done is noted on the paragraph.
async fn odd_prose(s: &Shared, c: &Ctx, name: &str, ids: &[String]) {
    let Ok(sess) = load(&c.draft_dir) else { return };
    let (Some(card), Some(k)) = (super::card::confirmed(&sess), sess.skeleton.as_ref()) else { return };
    let paras: Vec<(&str, &str)> = ids.iter().filter_map(|id| k.para(id)).map(|p| (p.id.as_str(), p.text.as_str())).collect();
    let texts: Vec<&str> = paras.iter().map(|p| p.1).collect();
    let known = od::known_words(card);
    let journal = meta::read_meta(&c.dir).journal;
    let found = super::card::odd_words(&engines(s), &texts, &known, journal.as_deref()).await;
    // a word the author kept is not marked again; only a confirmed replacement is applied
    let kept = crate::guard::coined_kept(&c.dir);
    let own: Vec<(String, String)> = s.loaded.read().await.profile.iter().flat_map(|p| &p.vocabulary).filter(|v| v.source.is_empty()).map(|v| (v.avoid.clone(), v.prefer.clone())).collect();
    let pairs = od::confirmed_pairs(card, &own);
    for (k, (id, old)) in paras.iter().enumerate() {
        let (mut text, mut warnings) = (old.to_string(), vec![]);
        match &found {
            Ok(found) => {
                for sentence in pc_core::text::sentences(old) {
                    let mut sure = vec![];
                    for o in found.iter().filter(|o| od::found_in(&sentence, &o.word) && !kept.iter().any(|k| k.eq_ignore_ascii_case(&o.word))) {
                        match od::confirmed(o, &pairs) {
                            Some(x) => sure.push(x),
                            None if !warnings.contains(&od::mark_line(o)) => warnings.push(od::mark_line(o)),
                            None => {}
                        }
                    }
                    let hit: Vec<_> = sure.iter().collect();
                    if hit.is_empty() {
                        continue;
                    }
                    match reword(s, name, &text, &sentence, &hit).await {
                        Ok(new) => text = new,
                        Err(why) => warnings.push(format!("用詞「{}」沒有改，保留原句：{why}", hit.iter().map(|o| o.word.as_str()).collect::<Vec<_>>().join("、"))),
                    }
                }
            }
            // said once, on the first paragraph
            Err(e) if k == 0 => warnings.push(format!("用詞沒有檢查完：{e}")),
            Err(_) => {}
        }
        if text == *old && warnings.is_empty() {
            continue;
        }
        let _ = with_sk(&c.draft_dir, |sess| {
            // edited meanwhile: the author's text stays
            if let Some(x) = sess.skeleton.as_mut().and_then(|k| k.para_mut(id)).filter(|x| x.text == *old) {
                x.text = text;
                x.problems.extend(warnings);
            }
            Ok(())
        })
        .await;
    }
}

/// `text` with `sentence` (as [`pc_core::text::sentences`] gives it, single spaced) rewritten.
async fn reword(s: &Shared, name: &str, text: &str, sentence: &str, odd: &[&pc_core::draft::card::OddWord]) -> Result<String, String> {
    let words: Vec<&str> = sentence.split_whitespace().collect();
    let first = *words.first().ok_or("空的句子")?;
    let mut from = 0;
    let (a, b) = loop {
        // the sentence as it stands in the text, whatever its line breaks
        let a = from + text[from..].find(first).ok_or("在段落裡找不到這一句")?;
        let mut b = a;
        if words.iter().all(|w| {
            let rest = text[b..].trim_start();
            let hit = rest.starts_with(w);
            if hit {
                b = text.len() - rest.len() + w.len();
            }
            hit
        }) {
            break (a, b);
        }
        from = a + first.len();
    };
    let list: Vec<String> = odd.iter().map(|o| format!("\"{}\" (write \"{}\")", o.word, o.instead)).collect();
    let body = lore_polish::ProposeBody {
        doc: name.to_string(),
        text: text[a..b].to_string(),
        prefix: text[..a].to_string(),
        suffix: text[b..].to_string(),
        instruction: format!("Replace only the words a reader of the journal finds odd: {}. Change nothing else. Keep every \\ref, \\cite and number exactly.", list.join(", ")),
        ..Default::default()
    };
    let p = lore_polish::propose(&crate::polish::PcHost(s.clone()), body).await.map_err(|e| e.message().to_string())?;
    // a long sentence that was long before is no reason to keep the odd word
    if let Some(x) = p.problems.iter().find(|x| !x.starts_with("標點／句長")) {
        return Err(x.clone());
    }
    let after = crate::guard::number_forms(&p.after);
    if !od::same_facts(&text[a..b], &after) {
        return Err("改寫動到了引用或數字".into());
    }
    Ok(format!("{}{after}{}", &text[..a], &text[b..]))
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

/// The paper's one spelling: the journal profile's, else the card's ([`rules::spelling`]).
fn spelling_of(c: &Ctx, sess: &Session) -> Option<bool> {
    let card = super::card::confirmed(sess)?;
    let journal = meta::read_meta(&c.dir).journal.unwrap_or_default();
    let profile: String = ["profile.md", "profile.toml"].iter().filter_map(|f| std::fs::read_to_string(c.ws.join("venues").join(&journal).join(f)).ok()).collect();
    rules::spelling(if journal.is_empty() { "" } else { &profile }, card)
}

/// Written text in the paper's number forms and one spelling.
fn one_form(text: &str, british: Option<bool>) -> String {
    let text = crate::guard::number_forms(text);
    british.map(|b| rules::unify_spelling(&text, b)).unwrap_or(text)
}

/// What the abstract's prompt adds: the journal's rules, how numbers are written and the words
/// the confirmed card's check found odd.
fn abstract_more(venue: &topaper::Venue, sess: &Session) -> String {
    let odd = super::card::confirmed(sess).map(|c| od::avoid_line(&c.odd)).unwrap_or_default();
    topaper::abstract_rules(venue) + skp::NUMBER_RULE + &odd + &ask::takeaway_line(&sess.takeaway, false)
}

/// The abstract's prompt: with a confirmed card, its rule leaf and one line per claim of the
/// written text, never the record; else the usual prompt.
async fn abstract_job(s: &Shared, c: &Ctx, venue: &topaper::Venue, sess: &Session) -> (super::ComposeEnv, pc_core::draft::session::OutlinePara, String) {
    let mut env = super::compose_env(s, c, sess, "Abstract", None, None).await;
    let mut para = topaper::abstract_para(sess, &c.key_value);
    let spelled = spelling_of(c, sess).map(rules::spelling_line).unwrap_or_default();
    let more = abstract_more(venue, sess) + spelled;
    let (Some(card), Some(k), true) = (super::card::confirmed(sess), sess.skeleton.as_ref().filter(|k| k.exists()), para.pending.is_empty()) else { return (env, para, more) };
    let (Ok(leaf), Ok(root)) = (rules::leaf(&c.ws, "abstract"), rules::leaf(&c.ws, "common")) else { return (env, para, more) };
    let inputs = rules::gather_abstract(&nm::renamed(card), k, &sess.takeaway, topaper::abstract_words(venue)).renamed(&nm::Renamer::of(card));
    env.words = inputs.length;
    env.rules = Some(rules::prompt(&leaf, &root, &inputs));
    // the saved abstract as a style model brought back development numbers and lab words
    env.venue_extra = topaper::venue_of(c).section("Abstract") + &topaper::abstract_rules(venue);
    para.en.clear();
    (env, para, skp::NUMBER_RULE.to_string() + &od::avoid_line(&card.odd) + spelled)
}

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
    let refused = s.llm.limit.refused();
    let profile = doc_profile(&c);
    // a chapter's card tables are laid out before the lock too, as a paper's are
    let chapter_tables = if matches!(profile, skp::DocProfile::BookChapter { .. }) {
        let before = tri!(load(&c.draft_dir));
        Some(super::table_loop::prepare_for_place(&s, &c, &before).await)
    } else {
        None
    };
    let (sess, only) = {
        let _g = LOCK.lock().await;
        let sess = tri!(load(&c.draft_dir));
        tri!(super::card::gate(&sess).map_err(bad));
        let Some(k) = sess.skeleton.as_ref().filter(|k| k.exists()) else { return bad("還沒有骨架") };
        if let Some((tables, mut warnings)) = chapter_tables {
            let placed = tri!(topaper::place_prepared(&c.dir, &c.draft_dir, Some(&c.ws), &topaper::venue_of(&c), &sess, b.section.as_deref(), &profile, &tables).map_err(|e| bad(&e)));
            if placed.sections.is_empty() {
                return bad("沒有放進任何章節");
            }
            super::card::save_recheck(&c.draft_dir, &placed.rechecked, &placed.recheck);
            drop(_g);
            warnings.extend(placed.notation_warnings.iter().cloned());
            warnings.extend(super::table_loop::ask_evidence(&s, &c.dir, Some(&c.ws)).await);
            let after = super::table_loop::finalize_table_notes(&c.dir, Some(&c.ws)).await;
            warnings.extend(after);
            warnings.extend(s.llm.limit.left_since(refused));
            let apart: Vec<String> = warnings.iter().filter(|w| !placed.recheck.iter().any(|f| &f.detail == *w)).cloned().collect();
            note_warnings(&c, &apart).await;
            let sess = tri!(load(&c.draft_dir));
            return reply_with(&c, &sess, &warnings);
        }
        let only = match b.section.as_deref().filter(|x| !x.is_empty()) {
            None => None,
            Some(id) => match k.sections.iter().find(|x| x.id == id) {
                Some(sec) => Some(sk::old_section(sec).to_string()),
                None => return bad("沒有這一章"),
            },
        };
        (sess, only)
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
            let (env, abs_para, mut abs_rules) = abstract_job(&s, &c, &venue, &source).await;
            abs_rules += &claims::for_abstract(&c, &source);
            let mut abs_res = super::compose_one(&s, &c, &source, &env, &abs_para, 0, 1, &[], &abs_rules).await;
            if abs_res.is_err() {
                abs_res = super::compose_one(&s, &c, &source, &env, &abs_para, 0, 1, &[], &abs_rules).await;
            }
            if let Ok((mut abs_draft, new_syms)) = abs_res {
                abs_draft.text = one_form(&abs_draft.text, spelling_of(&c, &source));
                claims::check_abstract(&s, &c, &mut abs_draft).await;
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
    // card tables are laid out before the lock: TeX and a model never hold it
    let (tables, mut warnings) = super::table_loop::prepare_for_place(&s, &c, &source).await;
    let _g = LOCK.lock().await;
    let placed = tri!(topaper::place_prepared(&c.dir, &c.draft_dir, Some(&c.ws), &venue, &source, only.as_deref(), &profile, &tables).map_err(|e| bad(&e)));
    if placed.sections.is_empty() {
        return bad("沒有放進任何章節");
    }
    super::card::save_recheck(&c.draft_dir, &placed.rechecked, &placed.recheck);
    drop(_g);
    // what the card's findings do not already keep
    let mut kept_apart: Vec<String> = placed.notation_warnings.iter().filter(|w| !placed.recheck.iter().any(|f| &f.detail == *w)).cloned().collect();
    kept_apart.extend(warnings.iter().cloned());
    warnings.extend(placed.notation_warnings.iter().cloned());
    if only.is_none() && b.frontmatter {
        let _ = super::frontmatter::generate_and_apply(&s, &c, &source, &venue, None, false).await;
    }
    let mut to_keep = kept_apart;
    // a table alone needs its Chinese names in English too: only a paper with a figure left to draw got them,
    // and every other one printed `---` for the names
    let figure_left = pc_core::draft::figures::stand_ins(&c.dir).iter().any(|si| si.kind != "table");
    let table_names = super::autofloats::has_cjk_table(&source) && !(b.auto_floats && figure_left) && has_writing_engine(&s, None).await;
    if only.is_none() && (b.materialize_floats || table_names) {
        let report = super::autofloats::materialize_figures(&s, &c, &source).await;
        let said: Vec<String> = report.warnings.iter().chain(&report.errors).cloned().collect();
        warnings.extend(said.iter().cloned());
        to_keep.extend(said);
    }
    // the text is in the paper now: what it says may leave the table notes
    let mut after = super::table_loop::ask_evidence(&s, &c.dir, Some(&c.ws)).await;
    after.extend(super::table_loop::finalize_table_notes(&c.dir, Some(&c.ws)).await);
    warnings.extend(after.iter().cloned());
    to_keep.extend(after);
    if let Some(left) = s.llm.limit.left_since(refused) {
        warnings.push(left.clone());
        to_keep.push(left);
    }
    note_warnings(&c, &to_keep).await;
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
        let with_keywords = !b.frontmatter;
        tokio::spawn(async move {
            let c_bg = Ctx { dir: dir_bg, draft_dir: draft_dir_bg, scope: scope_bg, ws: ws_bg, key_value: kv_bg };
            let venue_bg = topaper::venue_of(&c_bg);
            let (env, abs_para, mut abs_rules) = abstract_job(&s_bg, &c_bg, &venue_bg, &source_bg).await;
            abs_rules += &claims::for_abstract(&c_bg, &source_bg);
            let mut abs_res = super::compose_one(&s_bg, &c_bg, &source_bg, &env, &abs_para, 0, 1, &[], &abs_rules).await;
            if abs_res.is_err() {
                abs_res = super::compose_one(&s_bg, &c_bg, &source_bg, &env, &abs_para, 0, 1, &[], &abs_rules).await;
            }
            if let Ok((mut abs_draft, new_syms)) = abs_res
                && !abs_draft.text.trim().is_empty()
            {
                abs_draft.text = one_form(&abs_draft.text, spelling_of(&c_bg, &source_bg));
                claims::check_abstract(&s_bg, &c_bg, &mut abs_draft).await;
                let lock = LOCK.lock().await;
                let mut said = vec![];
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
                    match topaper::place_with_profile(&c_bg.dir, &c_bg.draft_dir, Some(&c_bg.ws), &venue_bg, &src_now, Some("Abstract"), &prof) {
                        Ok(placed) => {
                            super::card::save_recheck(&c_bg.draft_dir, &placed.rechecked, &placed.recheck);
                            said = placed.notation_warnings;
                        }
                        Err(e) => said.push(format!("摘要沒有放進論文：{e}")),
                    }
                }
                drop(lock);
                note_warnings(&c_bg, &said).await;
            }
            if with_keywords {
                super::frontmatter::fill_keywords(&s_bg, &c_bg, &venue_bg).await;
            }
            // an abstract the ceiling kept from being written is said, not just missing
            note_warnings(&c_bg, &s_bg.llm.limit.left_since(refused).into_iter().collect::<Vec<_>>()).await;
        });
    } else if only.is_none() && !b.frontmatter {
        // the placeholder keywords: from the title and the abstract, when there is one
        let (s_kw, c_kw, venue_kw) = (s.clone(), own(&c), topaper::venue_of(&c));
        let job = tokio::spawn(async move { super::frontmatter::fill_keywords(&s_kw, &c_kw, &venue_kw).await });
        if b.sync_abstract {
            let _ = job.await;
        }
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
                note_warnings(&c_bg, &report.warnings).await;
                let mut after = super::table_loop::ask_evidence(&s_bg, &c_bg.dir, Some(&c_bg.ws)).await;
                after.extend(super::table_loop::finalize_table_notes(&c_bg.dir, Some(&c_bg.ws)).await);
                note_warnings(&c_bg, &after).await;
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
            return reply_with(&c, &sess_out, &warnings);
        }
    }
    // the warnings kept above are part of what the window shows next
    if !to_keep.is_empty() {
        sess_out = tri!(load(&c.draft_dir));
    }
    reply_with(&c, &sess_out, &warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Holds two clauses to be unsupported: the card says every interval was bootstrapped.
    #[test]
    fn proposed_methods_are_questions_not_premises_and_author_answers_are_preserved() {
        use pc_core::draft::claims::unsupported_methods;
        let q = sk::Thread {
            anchor: "p1".into(), kind: "choice".into(), status: "open".into(),
            question: "要維持現有斜率與截距聯合估計，還是另補數值？".into(),
            options: vec![sk::Opt { id: "o1".into(), text: "維持現有估計".into() }],
            ..Default::default()
        };
        let mut alt = q.clone();
        alt.question = "如何分析？".into();
        alt.options[0].text = "照舊使用改良版整合校準指標".into();
        let mut answered = q.clone();
        answered.messages.push(sk::Msg { who: "me".into(), text: "讓我查一下".into() });
        let mut qs = [q.clone(), alt, answered.clone()];
        neutral_method_questions(&mut qs, &[], &|text| unsupported_methods(text, &[]));
        for item in &qs[..2] {
            assert!(item.question.contains("是否使用") && item.options.is_empty(), "{item:?}");
            assert_eq!(item.messages[0].text, item.question);
            assert_eq!(item.status, "open");
            assert_eq!(item.anchor, "p1");
        }
        assert_eq!(qs[2], answered);
        let mut confirmed = [q.clone()];
        neutral_method_questions(&mut confirmed, &[], &|_| vec![]);
        assert_eq!(confirmed[0], q);
    }

    #[test]
    fn a_bibliography_key_survives_but_comments_about_draft_implementation_do_not() {
        let ref_line = r"\cite{ellrin}: Widget tests (2024)";
        let ordinary = format!("{ref_line}; the author's note: evaluation only");
        let mixed = format!("{ordinary} ／ repo 使用修正版估計");
        let draft = format!("{ref_line}; the author's note: methods draft used a modified index");
        let original = vec![ordinary.clone(), mixed, draft];
        let cleaned = literature_only(original.clone());
        assert_eq!(cleaned, [ordinary.clone(), ordinary, ref_line.to_owned()]);
        assert!(original[1].contains("repo"));
    }

    #[test]
    fn a_short_method_question_inherits_only_its_own_unverified_premise() {
        let k = methods_with(vec![stated("p1", &["聯合估計截距與斜率"], ""), stated("p2", &["其他模型"], "")]);
        let q = |id: &str, question: &str| sk::Thread { anchor: id.into(), status: "open".into(), question: question.into(), ..Default::default() };
        let old = "是否維持目前的聯合估計？";
        let mut qs = [q("p1", old), q("p2", old), q("p1", "如何呈現表格？")];
        let original = qs.clone();
        neutral_method_questions(&mut qs, &k.sections, &|x| pc_core::draft::claims::unsupported_methods(x, &[]));
        assert!(qs[0].question.contains("尚無法確認"));
        assert_eq!(qs[1..], original[1..]);
    }

    fn wilson(text: &str) -> Vec<pc_core::draft::claims::MethodClaim> {
        ["比例另以 Wilson", "proportions used Wilson intervals"]
            .iter()
            .filter(|c| text.contains(**c))
            .map(|c| pc_core::draft::claims::MethodClaim { clause: c.to_string(), method: "Wilson".into(), instead: vec!["BCa bootstrap".into()], at: "card metric".into(), remove: true, why: "正式結果沒有用 Wilson".into() })
            .collect()
    }

    fn stated(id: &str, points: &[&str], text: &str) -> sk::Para {
        let points = points.iter().enumerate().map(|(i, t)| sk::Point { id: format!("pt{i}"), text: t.to_string(), sources: vec!["R1".into()], ..Default::default() }).collect();
        sk::Para { id: id.into(), say: "統計方法".into(), points, text: text.into(), ..Default::default() }
    }

    fn methods_with(paras: Vec<sk::Para>) -> Skeleton {
        Skeleton { sections: vec![sk::Section { id: "s1".into(), role: "methods".into(), blocks: vec![sk::Block { id: "b1".into(), paras, ..Default::default() }], ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn removing_a_planned_estimator_keeps_the_next_independent_measure() {
        let mut p = stated("m", &["聯合估計截距與斜率", "報告期望校準誤差"], "");
        p.points[0].detail = "截距採聯合估計模型，有別於固定斜率的做法。".into();
        p.points[1].detail = "期望校準誤差改寫自另一個指標，另列各組誤差。".into();
        let mut hand = p.clone();
        hand.id = "author".into();
        hand.hand = true;
        let mut k = methods_with(vec![p, hand.clone()]);
        let check = |x: &str| pc_core::draft::claims::unsupported_methods(x, &[]);
        let report = reconcile_reported_methods(&mut k, &check);
        assert_eq!(k.para("author"), Some(&hand));
        let remaining = &k.para("m").unwrap().points;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "pt1");
        assert_eq!(remaining[0].detail, "另列各組誤差。");
        assert!(report.said.iter().any(|s| s.contains("有別於固定斜率")));
        let after = k.clone();
        reconcile_reported_methods(&mut k, &check);
        assert_eq!(k.para("m"), after.para("m"));
    }

    // the planner took a method from a development plan and the paper said it was done
    #[test]
    fn reconcile_preserves_unrelated_skeleton_points() {
        let mut k = methods_with(vec![
            stated("m1", &["以 BCa bootstrap 估計區間；比例另以 Wilson", "重抽以病人為單位"], "Intervals were bootstrapped, and proportions used Wilson intervals."),
            stated("m2", &["比較兩個網路"], "Two networks were compared."),
            stated("m3", &["比例另以 Wilson"], ""),
        ]);
        let was = k.clone();
        let out = reconcile_reported_methods(&mut k, &wilson);
        let points = |k: &Skeleton, id: &str| k.para(id).unwrap().points.iter().map(|p| (p.id.clone(), p.text.clone())).collect::<Vec<_>>();
        assert_eq!(points(&k, "m1"), [("pt0".to_string(), "以 BCa bootstrap 估計區間".to_string()), ("pt1".into(), "重抽以病人為單位".into())]);
        // a point that said nothing else says what was used instead
        assert_eq!(points(&k, "m3"), [("pt0".to_string(), "BCa bootstrap".to_string())]);
        assert_eq!(k.para("m2"), was.para("m2"));
        assert_eq!(k.paras().map(|p| (p.id.as_str(), p.say.as_str(), p.text.as_str())).collect::<Vec<_>>(), was.paras().map(|p| (p.id.as_str(), p.say.as_str(), p.text.as_str())).collect::<Vec<_>>(), "ids, order and text stand");
        assert_eq!(k.para("m1").unwrap().points[0].sources, ["R1"]);
        assert_eq!(out.rewrite, ["m1"], "only the paragraph whose text rests on it");
        assert!(out.said.iter().any(|w| w.starts_with("m1") && w.contains("比例另以 Wilson") && w.contains("card metric")), "{:?}", out.said);
        // nothing is left to say the second time, but the written text still claims it
        let again = reconcile_reported_methods(&mut k, &wilson);
        assert!(again.said.is_empty() && again.rewrite == ["m1"], "{:?}", again.said);
    }

    #[test]
    fn reconcile_strips_unverified_method_from_planner_points_and_marks_problem() {
        let mut k = methods_with(vec![
            stated("m4", &["依 Zorp 與 Wug 公式計算檢定力", "報告樣本數"], ""),
        ]);
        let out = reconcile_reported_methods(&mut k, &|text| {
            if text.contains("Zorp") {
                vec![pc_core::draft::claims::MethodClaim {
                    clause: "依 Zorp 與 Wug 公式計算檢定力".into(),
                    method: "Zorp–Wug method".into(),
                    instead: vec![],
                    at: String::new(),
                    remove: false,
                    why: "沒有本研究的依據".into(),
                }]
            } else {
                vec![]
            }
        });
        let p = k.para("m4").unwrap();
        // The unverified point is dropped upfront so the writer never gets a contradictory prompt.
        assert_eq!(p.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["報告樣本數"]);
        assert!(p.problems.iter().any(|m| m.contains("已從骨架移除未確認方法") && m.contains("Zorp")), "{:?}", p.problems);
        assert!(out.said.iter().any(|m| m.contains("m4") && m.contains("已從骨架移除未確認方法")), "{:?}", out.said);
    }

    #[test]
    fn unverified_methods_note_warns_writer_even_when_not_auto_removed() {
        let p = stated("m4", &["依 Zorp 與 Wug 公式計算檢定力"], "");
        let note = unverified_methods_note_with(&p, &|text| {
            if text.contains("Zorp") {
                vec![pc_core::draft::claims::MethodClaim {
                    clause: "依 Zorp 與 Wug 公式計算檢定力".into(),
                    method: "Zorp–Wug method".into(),
                    instead: vec![],
                    at: String::new(),
                    remove: false,
                    why: "沒有本研究的依據".into(),
                }]
            } else {
                vec![]
            }
        });
        assert!(note.contains("Unverified methods") && note.contains("Zorp–Wug method"), "{note}");
        let clean = stated("m5", &["報告主要比較結果"], "");
        assert!(unverified_methods_note_with(&clean, &|_| vec![]).is_empty());
    }

    // the clause stood in a point's opened detail, between two things that are true
    #[test]
    fn a_clause_is_cut_from_a_detail_and_the_rest_stands_word_for_word() {
        let mut point = stated("m1", &["估計區間"], "");
        point.points[0].detail = "Intervals use BCa bootstrap, proportions used Wilson intervals, with 500 draws.".into();
        let mut k = methods_with(vec![point]);
        let out = reconcile_reported_methods(&mut k, &wilson);
        let x = &k.para("m1").unwrap().points[0];
        assert_eq!((x.text.as_str(), x.detail.as_str()), ("估計區間", "Intervals use BCa bootstrap, with 500 draws."));
        assert!(out.said.iter().any(|w| w.starts_with("m1") && w.contains("proportions used Wilson intervals")), "{:?}", out.said);
        for (was, now) in [
            ("Draws were by patient, and proportions used Wilson intervals. Ties were kept.", "Draws were by patient. Ties were kept."),
            ("proportions used Wilson intervals; draws were by patient.", "draws were by patient."),
            ("以病人為單位重抽；比例另以 Wilson。", "以病人為單位重抽。"),
        ] {
            let clause = if was.contains("Wilson intervals") { "proportions used Wilson intervals" } else { "比例另以 Wilson" };
            assert_eq!(without_clause(was, clause), now);
        }
    }

    #[test]
    fn locked_author_text_is_never_rewritten() {
        let text = "Intervals were bootstrapped, and proportions used Wilson intervals.";
        let point = "以 BCa bootstrap 估計區間；比例另以 Wilson";
        let mut grown = stated("grown", &[point], "");
        grown.points[0].from = Some("t1".into());
        let mut k = methods_with(vec![
            sk::Para { hand: true, ..stated("typed", &[point], text) },
            sk::Para { state: sk::State::Done, ..stated("approved", &[point], text) },
            sk::Para { touched: true, ..stated("edited", &[point], "") },
            grown,
        ]);
        let was = k.clone();
        let out = reconcile_reported_methods(&mut k, &wilson);
        assert_eq!(k, was);
        assert!(out.rewrite.is_empty(), "{:?}", out.rewrite);
        for id in ["typed", "approved", "edited", "grown"] {
            assert!(out.said.iter().any(|w| w.starts_with(id) && w.contains("Wilson")), "{id}: {:?}", out.said);
        }
    }

    #[test]
    fn a_planned_tables_label_is_known_until_the_paper_has_it() {
        let item = |label: &str, status| pc_core::draft::figures::PlannedFloat { label: label.into(), kind: "table".into(), status, ..Default::default() };
        use pc_core::draft::figures::Status;
        let sess = Session { figures: Some(pc_core::draft::figures::FigurePlan { items: vec![item("tab:a", Status::default()), item("tab:b", Status::default()), item("tab:c", Status::Removed)], ..Default::default() }), ..Default::default() };
        let got = planned_stand_ins(&sess, &["tab:b".to_string()]);
        assert!(got.len() == 1 && got[0].contains("\\label{tab:a}"), "{got:?}");
    }

    #[test]
    fn groups_never_span_duplicate_titles_raw_headings_gaps_or_authors_work() {
        let block = |id: &str, range: std::ops::Range<usize>| sk::Block {
            id: id.into(), heading: Some("Same title".into()),
            paras: range.map(|i| sk::Para { id: format!("p{i}"), ..Default::default() }).collect(), ..Default::default()
        };
        let ids: Vec<_> = (0..14).filter(|i| *i != 5).map(|i| format!("p{i}")).collect();
        let mut section = sk::Section { role: "results".into(), id: "s".into(), title: "Results".into(),
            blocks: vec![block("a", 0..2), block("b", 2..10), block("c", 10..14)] };
        section.blocks[1].paras[2].hand = true;
        section.blocks[1].paras[5].state = sk::State::Done;
        section.blocks[2].raw_headings.push("\\subsubsection{Same title}".into());
        assert_eq!(result_groups(&section, &ids, true, 4), [["p0","p1"],["p2","p3"],["p8","p9"]]);
        assert_eq!(result_groups(&section, &ids, false, 2), [["p0","p1"],["p2","p3"],["p8","p9"]]);
        assert!(result_groups(&section, &ids, true, 1).is_empty());
        let k = Skeleton { sections: vec![section], ..Default::default() };
        assert_eq!(k.writing_neighbours("p1"), (Some("p0".into()), None));
        assert_eq!(k.writing_neighbours("p2"), (None, Some("p3".into())));
        assert_eq!(k.writing_neighbours("p3").1, None);
        assert_eq!(k.writing_neighbours("p8").0, None);
        let p = k.para("p0").unwrap();
        let r = GroupReply { section: k.section_of("p0").unwrap().id.clone(), block: k.block_of("p0").unwrap().id.clone(),
            before: p.clone(), headings: vec![], answers: k.answers_for("p0"), text: Ok(None) };
        assert!(r.current(&k, p));
        let mut edited = p.clone();
        edited.hand = true;
        assert!(!r.current(&k, &edited));
        let mut moved = k.clone();
        moved.sections[0].blocks[0].raw_headings.push(r"\subsubsection{New}".into());
        assert!(!r.current(&moved, p));
    }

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
        skp::install(&mut trial, skp::Planned { sections, questions: vec![], uses: Default::default(), left_out: vec![], dropped_ids: vec![] });
        assert!(check_material(&trial.sections, &trial.inventory).is_ok());
        assert_eq!(trial.sections[1].blocks[0].paras[0].floats, ["fig:f"]);
    }

    #[test]
    fn pre_writing_redoes_only_a_marked_text_that_is_not_the_authors() {
        use pc_core::draft::skeleton::{Block, Change, Para, Section, Skeleton, State, Thread};
        let para = |id: &str, stale: bool| Para { id: id.into(), say: id.into(), text: "Text.".into(), state: State::Text, problems: if stale { vec![skp::STALE_TEXT.into()] } else { vec![] }, ..Default::default() };
        let paras = vec![para("kept", false), para("old", true), Para { hand: true, ..para("mine", true) }, para("proposed", true)];
        let mut sk = Skeleton { sections: vec![Section { id: "s".into(), title: "Discussion".into(), role: "discussion".into(), blocks: vec![Block { id: "b".into(), paras, ..Default::default() }] }], ..Default::default() };
        let change = Change { target: "proposed".into(), state: "proposed".into(), ..Default::default() };
        sk.threads.push(Thread { id: "q".into(), status: "done".into(), changes: vec![change], ..Default::default() });
        assert_eq!(pregen_ready_ids(&sk), ["old"]);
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

    #[test]
    fn only_paper_plans_use_the_structural_examples() {
        let ws = tempfile::tempdir().unwrap();
        let paper = ws.path().join("papers/demo");
        let style = ws.path().join("style");
        std::fs::create_dir_all(&paper).unwrap();
        std::fs::create_dir_all(&style).unwrap();
        let mut ctx = Ctx {
            draft_dir: ds::draft_dir(&paper),
            dir: paper,
            scope: ds::DraftScope::Paper,
            ws: ws.path().to_path_buf(),
            key_value: String::new(),
        };
        std::fs::write(style.join("a.md"), "Keep the common rules.").unwrap();
        std::fs::write(style.join("b.md"), "Old score 0.987").unwrap();
        let original = style_text(&ctx.ws);
        let session = Session::default();
        let before = plan_input(&ctx, &session, false).0;
        assert!(before.user.contains(&original));

        let plan = style.join("research-plan");
        std::fs::create_dir(&plan).unwrap();
        std::fs::write(plan.join("b.md"), "Explain the missing comparison.").unwrap();
        for convert in [false, true] {
            let prompt = plan_input(&ctx, &session, convert).0;
            assert_eq!(prompt.system, before.system);
            assert_eq!(prompt.user.matches("Explain the missing comparison.").count(), 1);
            assert!(prompt.user.contains("Keep the common rules."));
            assert!(!prompt.user.contains("0.987"));
        }
        assert_eq!(style_text(&ctx.ws), original);
        ctx.scope = ds::DraftScope::Chapter("ch1".into());
        let chapter = plan_input(&ctx, &session, false).0;
        assert!(chapter.user.contains(&original));
        assert!(!chapter.user.contains("Explain the missing comparison."));
    }

    #[test]
    fn setup_warnings_reports_missing_items_and_clears_when_present() {
        let ws = tempfile::tempdir().unwrap();
        let paper = ws.path().join("papers/demo");
        std::fs::create_dir_all(&paper).unwrap();
        let ctx = Ctx {
            dir: paper.clone(),
            draft_dir: ds::draft_dir(&paper),
            scope: ds::DraftScope::Paper,
            ws: ws.path().to_path_buf(),
            key_value: String::new(),
        };
        let w_all = setup_warnings(&ctx, None);
        assert_eq!(w_all.len(), 4, "{w_all:?}");
        assert!(w_all.iter().any(|w| w.contains("期刊範本")));
        assert!(w_all.iter().any(|w| w.contains("期刊寫法")));
        assert!(w_all.iter().any(|w| w.contains("作者句型")));
        assert!(w_all.iter().any(|w| w.contains("段落長度")));

        // Provide all four prerequisites
        std::fs::create_dir_all(ws.path().join("publishers/demo-j")).unwrap();
        std::fs::write(
            ws.path().join("publishers/demo-j/template.toml"),
            "name = \"Demo\"\n[venue]\nopenalex = \"S12345\"\n",
        )
        .unwrap();
        std::fs::write(paper.join("paper.toml"), "journal = \"demo-j\"\n").unwrap();
        let vp = pc_core::venueprofile::Profile {
            template: "demo-j".into(),
            openalex: "S12345".into(),
            venue: "Demo".into(),
            ..Default::default()
        };
        pc_core::venueprofile::save(ws.path(), &vp).unwrap();
        std::fs::create_dir_all(ws.path().join("style")).unwrap();
        std::fs::write(
            ws.path().join("style/checks.toml"),
            "[paragraph_words.Methods]\ntarget = [70, 120]\nbounds = [40, 160]\n",
        )
        .unwrap();
        let prof = Profile {
            root: ws.path().join("profile"),
            manifest: pc_core::profile::Manifest { name: "demo".into(), schema_version: 1, language: "en".into() },
            phrases: vec![pc_core::profile::Phrase {
                id: "P1".into(),
                section: "Methods".into(),
                function: "setup".into(),
                position: "opening".into(),
                template: "We evaluated {x}.".into(),
                example: String::new(),
                tags: vec![],
                priority: 1,
            }],
            expressions: vec![],
            vocabulary: vec![],
            rules: vec![],
            variants: vec![],
            outside_exemplars: vec![],
            authors: vec![],
            affiliations: vec![],
            style_checks: Default::default(),
            exemplar_tags: Default::default(),
        };
        let w_none = setup_warnings(&ctx, Some(&prof));
        assert!(w_none.is_empty(), "{w_none:?}");
    }

    fn demo_venue_and_ranges() -> (topaper::Venue, BTreeMap<String, lore_notation::punct::ParagraphRange>) {
        use pc_core::venueprofile::{Profile as Vp, SectionProfile, Stat, Count};
        let vp = Vp {
            venue: "Demo Journal".into(),
            articles: vec![Default::default(), Default::default()],
            sections: vec![
                SectionProfile {
                    role: "methods".into(),
                    label: "方法".into(),
                    titles: vec![Count { text: "Methods".into(), n: 2 }],
                    present: 2,
                    words: Stat { mean: 1200.0, min: 900.0, max: 1500.0 },
                    ..Default::default()
                },
                SectionProfile {
                    role: "results".into(),
                    label: "結果".into(),
                    titles: vec![Count { text: "Results".into(), n: 2 }],
                    present: 2,
                    words: Stat { mean: 800.0, min: 600.0, max: 1000.0 },
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut ranges = BTreeMap::new();
        ranges.insert("Methods".into(), lore_notation::punct::ParagraphRange { target: (60, 100), bounds: (40, 130), sentences: None });
        ranges.insert("Results".into(), lore_notation::punct::ParagraphRange { target: (70, 110), bounds: (50, 140), sentences: None });
        (topaper::Venue { profile: Some(vp), ..Default::default() }, ranges)
    }

    #[test]
    fn para_budget_block_evaluates_section_paragraph_counts_upfront() {
        let (venue, ranges) = demo_venue_and_ranges();
        let block = para_budget_block(&venue, &ranges);
        assert!(block.contains("## Paragraph sizes (words, by section)"), "{block}");
        assert!(block.contains("- Methods: 60–100 words"), "{block}");
        assert!(block.contains("## Target paragraph counts (by section, evaluated upfront)"), "{block}");
        // 1200 / 100 = 12 .. 1200 / 60 = 20
        assert!(block.contains("- Methods (methods): 12–20 paragraphs"), "{block}");
        // 800 / 110 = 8 .. 800 / 70 = 11
        assert!(block.contains("- Results (results): 8–11 paragraphs"), "{block}");
        assert!(block.contains("- Total body: 20–31 paragraphs"), "{block}");
    }

    #[test]
    fn slot_blueprint_block_scales_with_venue_and_places_qualitative_last() {
        let (mut venue, mut ranges) = demo_venue_and_ranges();
        use pc_core::venueprofile::{Count, SectionProfile, Stat};
        venue.profile.as_mut().unwrap().sections.insert(0, SectionProfile {
            role: "introduction".into(),
            label: "引言".into(),
            titles: vec![Count { text: "Introduction".into(), n: 2 }],
            present: 2,
            words: Stat { mean: 650.0, min: 500.0, max: 900.0 },
            citation_density: Stat { mean: 2.0, min: 1.5, max: 3.0 },
            ..Default::default()
        });
        ranges.insert("Introduction".into(), lore_notation::punct::ParagraphRange { target: (110, 150), bounds: (90, 180), sentences: None });
        let inv = vec![
            sk::Inv { label: "fig:workflow".into(), kind: "flow".into(), motive: "workflow".into(), tool: "flow".into(), keep: true, ..Default::default() },
            sk::Inv { label: "tab:main".into(), kind: "table".into(), motive: "main_value".into(), tool: "table".into(), keep: true, ..Default::default() },
            sk::Inv { label: "fig:gradcam".into(), kind: "figure".into(), motive: "qualitative".into(), tool: "image".into(), keep: true, pending: true, ..Default::default() },
        ];
        // Sufficient references -> NO [Ref. 999]
        let ok = slot_blueprint_block(&venue, &ranges, 30, &inv);
        assert!(ok.contains("I1 [Intro background"), "{ok}");
        assert!(ok.contains("I5 [Intro aim"), "{ok}");
        assert!(ok.contains("do NOT insert [Ref. 999]"), "{ok}");
        assert!(ok.contains("M1 [Methods routine") && ok.contains("fig:workflow"), "{ok}");
        assert!(ok.contains("R1 [Results main") && ok.contains("tab:main"), "{ok}");
        assert!(ok.contains("qualitative visual cases") && ok.contains("fig:gradcam"), "{ok}");
        // Shortfall -> reserves [Ref. 999] safely without \cite{999}
        let short = slot_blueprint_block(&venue, &ranges, 3, &inv);
        assert!(short.contains("[Ref. 999 allowed]") && short.contains("NEVER \\cite{999}"), "{short}");
    }

    #[test]
    fn a_short_body_is_detected_even_if_both_sections_are_in_range() {
        let (mut venue, ranges) = demo_venue_and_ranges();
        let vp = venue.profile.as_mut().unwrap();
        vp.body_words.min = 1950.0;
        vp.body_words.max = 2200.0;
        let section = |role: &str, n| sk::Section {
            role: role.into(), title: role.into(), id: role.into(),
            blocks: vec![sk::Block { paras: vec![sk::Para::default(); n], ..Default::default() }],
        };
        let mut secs = vec![section("methods", 12), section("results", 8)];
        let warnings = check_skeleton_plan(&secs, &venue, &ranges);
        assert!(warnings.iter().any(|w| w.contains("正文") && w.contains("1673") && w.contains("樣本")), "{warnings:?}");
        secs[0] = section("methods", 16);
        assert!(!check_skeleton_plan(&secs, &venue, &ranges).iter().any(|w| w.contains("正文")));
        venue.total_words_max = Some(1900);
        assert!(check_skeleton_plan(&secs, &venue, &ranges).iter().any(|w| w.contains("範本全文上限")));
    }

    #[test]
    fn check_skeleton_plan_warns_when_section_cannot_reach_venue_words() {
        let (venue, ranges) = demo_venue_and_ranges();
        let make_paras = |n: usize| -> Vec<sk::Para> {
            (0..n).map(|i| sk::Para { id: format!("p{i}"), say: "claim".into(), ..Default::default() }).collect()
        };
        let sections = vec![
            sk::Section {
                id: "s1".into(),
                title: "Methods".into(),
                role: "methods".into(),
                blocks: vec![sk::Block { id: "b1".into(), paras: make_paras(5), ..Default::default() }],
            },
            sk::Section {
                id: "s2".into(),
                title: "Results".into(),
                role: "results".into(),
                blocks: vec![sk::Block { id: "b2".into(), paras: make_paras(9), ..Default::default() }],
            },
        ];
        let warnings = check_skeleton_plan(&sections, &venue, &ranges);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("Methods") && warnings[0].contains("只排了 5 段") && warnings[0].contains("建議 12–20 段"), "{warnings:?}");
    }

    #[test]
    fn flag_overloaded_paras_marks_excess_and_empty_points() {
        let pts = |n: usize| -> Vec<sk::Point> {
            (0..n).map(|i| sk::Point { id: format!("pt{i}"), text: format!("step {i}"), ..Default::default() }).collect()
        };
        let mut sections = vec![sk::Section {
            id: "s1".into(),
            title: "Methods".into(),
            role: "methods".into(),
            blocks: vec![sk::Block {
                id: "b1".into(),
                paras: vec![
                    sk::Para { id: "p1".into(), say: "ok".into(), points: pts(3), ..Default::default() },
                    sk::Para { id: "p2".into(), say: "too many".into(), points: pts(7), ..Default::default() },
                    sk::Para { id: "p3".into(), say: "none".into(), points: vec![], ..Default::default() },
                ],
                ..Default::default()
            }],
        }];
        let warnings = flag_overloaded_paras(&mut sections);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("p2") && warnings[0].contains("7 點"), "{warnings:?}");
        assert!(sections[0].blocks[0].paras[0].problems.is_empty());
        assert!(sections[0].blocks[0].paras[1].problems.iter().any(|m| m.contains("重點過多")));
        assert!(sections[0].blocks[0].paras[2].problems.iter().any(|m| m.contains("缺少段落重點")));
    }

    #[test]
    fn check_material_rejects_missing_methods_or_unattached_float() {
        let sections = vec![sk::Section {
            id: "s1".into(),
            title: "Results".into(),
            role: "results".into(),
            blocks: vec![sk::Block {
                id: "b1".into(),
                paras: vec![sk::Para { id: "p1".into(), say: "main".into(), ..Default::default() }],
                ..Default::default()
            }],
        }];
        let inv = vec![sk::Inv {
            id: "i1".into(),
            kind: "figure".into(),
            label: "fig:main".into(),
            keep: true,
            ..Default::default()
        }];
        let err = check_material(&sections, &inv).unwrap_err();
        assert!(err.contains("methods") && err.contains("fig:main"), "{err}");
    }

    #[test]
    fn section_para_budgets_uses_template_section_word_limits_without_profile() {
        let mut venue = topaper::Venue::default();
        venue.section_word_limits.insert("Methods".into(), 1200);
        let mut ranges = BTreeMap::new();
        ranges.insert(
            "Methods".into(),
            lore_notation::punct::ParagraphRange { target: (100, 150), bounds: (70, 200), sentences: None },
        );
        let budgets = section_para_budgets(&venue, &ranges);
        assert_eq!(budgets.len(), 1);
        assert_eq!(budgets[0].role, "methods");
        assert_eq!(budgets[0].target_paras, (8, 12));
    }

    #[test]
    fn chapter_more_includes_number_rule_only_once() {
        let p = sk::Para { id: "p1".into(), say: "Intro turn".into(), ..Default::default() };
        let k = Skeleton {
            sections: vec![sk::Section {
                id: "s1".into(),
                title: "Introduction".into(),
                role: "introduction".into(),
                blocks: vec![sk::Block { id: "b1".into(), paras: vec![p.clone()], ..Default::default() }],
            }],
            ..Default::default()
        };
        let sess = Session::default();
        let out = chapter_more(&sess, &k, &p, "Introduction", &lore_notation::Notation::default(), &[]);
        assert_eq!(out.matches(skp::NUMBER_RULE).count(), 1, "NUMBER_RULE must appear exactly once: {out}");
        assert!(!out.contains("End procedural Methods paragraphs"), "non-Methods must not get Methods rule: {out}");
        let m_out = chapter_more(&sess, &k, &p, "Methods", &lore_notation::Notation::default(), &[]);
        assert!(m_out.contains("End procedural Methods paragraphs"), "Methods must include end-on-content rule: {m_out}");
    }

    #[test]
    fn section_para_budgets_honors_optional_venue_paragraph_words_override() {
        let mut vp = pc_core::venueprofile::Profile::default();
        vp.sections.push(pc_core::venueprofile::SectionProfile {
            role: "methods".into(),
            label: "Methods".into(),
            present: 1,
            words: pc_core::venueprofile::Stat { mean: 600.0, min: 500.0, max: 700.0 },
            paragraph_words: Some([50, 75]),
            ..Default::default()
        });
        let venue = topaper::Venue { profile: Some(vp), ..Default::default() };
        let mut ranges = BTreeMap::new();
        ranges.insert(
            "Methods".into(),
            lore_notation::punct::ParagraphRange { target: (100, 150), bounds: (70, 200), sentences: None },
        );
        let budgets = section_para_budgets(&venue, &ranges);
        assert_eq!(budgets.len(), 1);
        assert_eq!(budgets[0].para_target, (50, 75), "venue paragraph_words override must take precedence");
        assert_eq!(budgets[0].target_paras, (8, 12));
    }

    #[test]
    fn collapse_spelled_out_shortens_duplicate_acronym() {
        // Repeated initials (ECE, CCN) must collapse the full expansion, never just the last word.
        assert_eq!(
            collapse_spelled_out("We evaluated expected calibration error (ECE) on the set.", "ECE").as_deref(),
            Some("We evaluated ECE on the set.")
        );
        assert_eq!(
            collapse_spelled_out("A convolutional classification network (CCN) was trained.", "CCN").as_deref(),
            Some("A CCN was trained.")
        );
        // Sentence start + plural (CIs).
        assert_eq!(
            collapse_spelled_out("Confidence intervals (CIs) were estimated.", "CI").as_deref(),
            Some("CIs were estimated.")
        );
        // Expansion containing prepositions/articles and extra word (AUROC).
        assert_eq!(
            collapse_spelled_out("We computed area under the receiver operating characteristic curve (AUROC) on the set.", "AUROC").as_deref(),
            Some("We computed AUROC on the set.")
        );
        // Leading word sharing the first initial must never be eaten.
        assert_eq!(
            collapse_spelled_out("Results differed across area under the precision recall curve (AUPRC).", "AUPRC").as_deref(),
            Some("Results differed across AUPRC.")
        );
        assert_eq!(
            collapse_spelled_out("The average area under the precision recall curve (AUPRC) rose.", "AUPRC").as_deref(),
            Some("The average AUPRC rose.")
        );
        // Non-expansion parentheses must return None and never delete unrelated words.
        assert_eq!(collapse_spelled_out("We checked the error (ECE) in detail.", "ECE"), None);
        assert_eq!(collapse_spelled_out("We compared models (CCN) on the set.", "CCN"), None);
        assert_eq!(collapse_spelled_out("Results appear in the table (AUC).", "AUC"), None);
    }

    #[test]
    fn fast_reply_matches_exact_option_only() {
        let opts = vec!["照這樣畫".to_string()];
        assert_eq!(fast_reply(&opts, "照這樣畫"), Some((true, 1)));
        // Free-text feedback must always fall through to the intent-judge LLM.
        assert_eq!(fast_reply(&opts, "太長了，短一點比較好"), None);
        assert_eq!(fast_reply(&opts, "這兩個選項我都不喜歡"), None);
        assert_eq!(fast_reply(&opts, "第二個比較好，但是不要提到年齡"), None);
        assert_eq!(fast_reply(&opts, "你寫的跟我的意思不一樣"), None);
    }
}
