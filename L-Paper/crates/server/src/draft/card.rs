//! 公版紀錄 routes and the places the writers read it (package C).
//!
//! HTTP (every one answers with the draft view; `session.record_card` carries the record and
//! its `grids`):
//! - `POST /api/papers/{name}/draft/card` `{model?}` — build in the background from the record files
//!   and the figure plan (`running` until done, `failed` says why).
//! - `PUT  /api/papers/{name}/draft/card` `{entries?, cards?}` — the author's edits replace those
//!   lists; the program checks run again, `confirmed` goes back to false.
//! - `POST /api/papers/{name}/draft/card/confirm` `{force?}` — refused while running, when nothing
//!   was built, when a finding is `bad_ref` or `typed_number` (such a table cannot be printed), or
//!   when other unresolved findings (`note == false`, except `review_failed`) remain unless
//!   `force: true` is passed.

use super::*;
use pc_core::draft::card::{self as rc, CheckInput, Finding, RecordCard, SourceTable, TableLimits};
use pc_core::draft::card_prompt as cp;
use pc_core::draft::names as nm;
use pc_core::draft::oddwords as od;
use pc_core::draft::skeleton::Skeleton;
use std::borrow::Cow;
use std::collections::BTreeMap;

/// What every writing step answers while a card waits for its author.
pub(super) const UNCONFIRMED: &str = "請先確認公版紀錄";

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/papers/{name}/draft/card", post(build).put(edit))
        .route("/api/papers/{name}/draft/card/confirm", post(confirm))
}

// ── what the writers may read ────────────────────────────

/// A record card that counts: being built, or built. A first build that failed alone does not.
pub(super) fn applies(card: &RecordCard) -> bool {
    card.running || card.built()
}

pub(super) fn confirmed(sess: &Session) -> Option<&RecordCard> {
    sess.record_card.as_ref().filter(|r| r.confirmed && r.built())
}

/// Nothing is written while the card waits for its author.
pub(super) fn gate(sess: &Session) -> Result<(), &'static str> {
    match sess.record_card.as_ref().filter(|r| applies(r)) {
        Some(r) if r.running || !r.confirmed => Err(UNCONFIRMED),
        _ => Ok(()),
    }
}

/// The session as a writing prompt may read it: with a confirmed card, without anything the
/// record step took from the raw record, with the card's captions on its floats and the
/// 素材清單 the card allows ([`carded_skeleton`]).
pub(super) fn prompt_session(sess: &Session) -> Cow<'_, Session> {
    let Some(card) = confirmed(sess) else { return Cow::Borrowed(sess) };
    let card = &nm::renamed(card);
    let mut s = sess.clone();
    s.record_summary.clear();
    s.experiments.clear();
    s.timeline.clear();
    s.thoughts.clear();
    s.tables.clear();
    s.conflicts.clear();
    for it in s.figures.iter_mut().flat_map(|p| p.items.iter_mut()) {
        if let Some(x) = card.card(&it.label) {
            it.caption = x.caption.clone();
            it.supports = x.claim.clone();
        }
    }
    s.skeleton = sess.skeleton.as_ref().map(|k| carded_skeleton(sess, k).into_owned());
    Cow::Owned(s)
}

/// Only planning needs IDs. They must not appear in finished prose.
pub(super) fn plan_block(draft_dir: &Path, sess: &Session) -> Option<String> {
    let card = confirmed(sess)?;
    let tables = rc::source_tables(&files(draft_dir, &sess.records));
    Some(rc::plan_block(card, &tables, &ds::records_text_in(draft_dir, &sess.records, usize::MAX)))
}

/// [`rc::writer_block`] of a confirmed card: what replaces the raw record in a writing prompt.
pub(super) fn block(draft_dir: &Path, sess: &Session) -> Option<String> {
    let card = confirmed(sess)?;
    let tables = rc::source_tables(&files(draft_dir, &sess.records));
    Some(rc::writer_block(&nm::renamed(card), &tables, &ds::records_text_in(draft_dir, &sess.records, usize::MAX)))
}

/// The skeleton as a writing prompt may read its 素材清單: with a confirmed card, no findings
/// copied from the record, no record notes, and the card's captions as titles.
pub(super) fn carded_skeleton<'a>(sess: &Session, k: &'a Skeleton) -> Cow<'a, Skeleton> {
    let Some(card) = confirmed(sess) else { return Cow::Borrowed(k) };
    let card = &nm::renamed(card);
    let mut out = k.clone();
    let src = &k.inv_src;
    out.inventory.retain(|i| {
        if i.by_author {
            return true;
        }
        let from = src.get(&i.id).map(String::as_str).unwrap_or("");
        if from.starts_with("exp:") || from.starts_with("thought:") {
            return false;
        }
        // a record table nobody planned: only when a card shows it or the paper already has it
        !(from.starts_with("tab:") || from.starts_with("table:")) || i.author_locked || card.card(&i.label).is_some()
    });
    for i in out.inventory.iter_mut().filter(|i| !i.by_author) {
        i.note.clear();
        i.evidence.clear();
        if let Some(x) = card.card(&i.label) {
            i.title = x.caption.clone();
            i.note = x.claim.clone();
        }
    }
    Cow::Owned(out)
}

/// The session the tables and figures are made from: a writing prompt's session with the card
/// as the study summary (the flow chart's description).
pub(super) fn float_session<'a>(draft_dir: &Path, sess: &'a Session) -> Cow<'a, Session> {
    let Some(block) = block(draft_dir, sess) else { return Cow::Borrowed(sess) };
    let mut s = prompt_session(sess).into_owned();
    s.record_summary = block;
    Cow::Owned(s)
}

/// The session with the sheet's plain names on its planned captions and titles: what a float
/// written into the paper takes them from.
pub(super) fn named_session(sess: &Session) -> Cow<'_, Session> {
    let Some(r) = confirmed(sess).map(nm::Renamer::of).filter(|r| !r.is_empty()) else { return Cow::Borrowed(sess) };
    let mut s = sess.clone();
    for it in s.figures.iter_mut().flat_map(|p| p.items.iter_mut()) {
        it.caption = r.text(&it.caption);
    }
    for i in s.skeleton.iter_mut().flat_map(|k| k.inventory.iter_mut()) {
        i.title = r.text(&i.title);
    }
    Cow::Owned(s)
}

// ── 名稱表 ───────────────────────────────────────────────

/// One sheet is made at a time per paper: who asks meanwhile waits and finds it made.
static NAMING: std::sync::Mutex<BTreeMap<PathBuf, std::sync::Arc<tokio::sync::Mutex<()>>>> = std::sync::Mutex::new(BTreeMap::new());
/// The check name of a note about the sheet, kept on the card so a sheet made behind still tells.
const NAME_NOTE: &str = "name_sheet";

fn name_notes(card: &RecordCard) -> Vec<String> {
    card.findings.iter().filter(|f| f.check == NAME_NOTE).map(|f| f.detail.clone()).collect()
}

/// Make the paper's name sheet ([`nm`]) if the card has none or changed since. One call, a second
/// when the first sheet was wrong somewhere. Returns what to tell the author; writing goes on.
// Speed: made once per card (behind the confirmation) and reused until the card changes.
pub(super) async fn ensure_names(s: &Shared, c: &Ctx) -> Vec<String> {
    let one = NAMING.lock().unwrap_or_else(|e| e.into_inner()).entry(c.draft_dir.clone()).or_default().clone();
    let _making = one.lock().await;
    let Ok(sess) = load(&c.draft_dir) else { return vec![] };
    let Some(card) = confirmed(&sess) else { return vec![] };
    let hash = nm::made_from(card);
    if card.names_for == hash {
        return name_notes(card);
    }
    let found = nm::candidates(card);
    if found.is_empty() {
        return vec![];
    }
    let kept = crate::guard::coined_kept(&c.dir);
    // a proposal the author kept is his name from then on
    let fixed: Vec<rc::Term> = card.terms.iter().filter(|t| t.plain && kept.iter().any(|k| k.eq_ignore_ascii_case(&t.paper))).cloned().collect();
    let mut bare = card.clone();
    bare.terms.retain(|t| !t.plain);
    let eng = engines(s);
    let ask = async |wrong: &[String]| {
        let prompt = nm::prompt(&bare, &found, &fixed, wrong);
        engine::structured(&eng, od::TASK, &prompt, nm::schema(), None, nm::parse).await.map(|x| x.0)
    };
    let judged = |got: Vec<nm::Proposal>| {
        let (ok, mut wrong) = nm::sift(&bare, got, &kept);
        wrong.extend(nm::leftovers(&bare, &ok, &kept));
        (ok, wrong)
    };
    let first = match ask(&[]).await {
        Ok(x) => x,
        Err(e) => return vec![format!("名稱表沒有做出來，這次照卡片原名寫（{e}）")],
    };
    let (mut ok, mut wrong) = judged(first.clone());
    if !wrong.is_empty() {
        let said: Vec<String> = wrong.iter().map(|w| w.1.clone()).collect();
        match ask(&said).await {
            // the second answer wins where it names a thing, the first keeps what it left out
            Ok(x) => (ok, wrong) = judged(x.into_iter().chain(first).collect()),
            Err(e) => eprintln!("名稱表（重做）: {e}"),
        }
    }
    let mut sheet = fixed.clone();
    sheet.extend(nm::entries(ok, &wrong).into_iter().filter(|t| !fixed.iter().any(|f| f.lab.eq_ignore_ascii_case(&t.lab))));
    for t in &sheet {
        eprintln!("名稱表: {} → {}", t.lab, t.paper);
    }
    let _g = LOCK.lock().await;
    let Ok(mut now) = load(&c.draft_dir) else { return vec![] };
    let Some(card) = now.record_card.as_mut().filter(|r| r.confirmed && nm::made_from(r) == hash) else { return vec![] };
    card.terms.retain(|t| !t.plain);
    card.terms.extend(sheet);
    card.names_for = hash;
    card.findings.retain(|f| f.check != NAME_NOTE);
    card.findings.extend(wrong.into_iter().map(|w| Finding { check: NAME_NOTE.into(), card: String::new(), detail: format!("這個名稱沒有換成白話，保留原名：{}", w.1), note: true }));
    let notes = name_notes(card);
    let _ = save(&c.draft_dir, &now);
    notes
}

// ── the record files ─────────────────────────────────────

/// The record files `(name, content)`, in the session's order (table ids follow it).
fn files(draft_dir: &Path, records: &[ds::RecordFile]) -> Vec<(String, String)> {
    records
        .iter()
        .filter_map(|f| std::fs::read(draft_dir.join(ds::RECORDS_DIR).join(&f.file)).ok().map(|b| (f.file.clone(), String::from_utf8_lossy(&b).into_owned())))
        .collect()
}

fn hashes(draft_dir: &Path, records: &[ds::RecordFile]) -> Vec<String> {
    records.iter().filter_map(|f| std::fs::read(draft_dir.join(ds::RECORDS_DIR).join(&f.file)).ok().map(|b| ds::content_hash(&b))).collect()
}

/// The workspace's `style/checks.toml` (empty when there is none).
fn checks_toml(ws: &Path) -> String {
    std::fs::read_to_string(ws.join(pc_core::draft::STYLE_DIR).join(pc_core::stylecheck::FILE)).unwrap_or_default()
}

fn lab_list(toml: &str) -> Vec<String> {
    pc_core::stylecheck::StyleChecks::parse(toml).0.list("lab_words").iter().map(|e| e.find.clone()).collect()
}

/// What the program reads to check a card.
struct Record {
    tables: Vec<SourceTable>,
    headings: Vec<String>,
    text: String,
    limits: TableLimits,
    banned: Vec<String>,
    table_limit: Option<usize>,
}

fn read_record(c: &Ctx, records: &[ds::RecordFile]) -> Record {
    let files = files(&c.draft_dir, records);
    let toml = checks_toml(&c.ws);
    let table_limit = meta::read_meta(&c.dir)
        .journal
        .and_then(|t| pc_core::journal::load(&c.ws.join("publishers"), &t))
        .and_then(|j| j.meta.limits.tables)
        .map(|n| n as usize);
    Record {
        tables: rc::source_tables(&files),
        headings: rc::source_headings(&files),
        text: ds::records_text_in(&c.draft_dir, records, usize::MAX),
        limits: TableLimits::parse(&toml),
        banned: lab_list(&toml),
        table_limit,
    }
}

/// The grids copied in again, then the program's findings (with every unreadable cell).
fn program_checks(card: &mut RecordCard, r: &Record) -> Vec<Finding> {
    let bad = rc::fill_grids(card, &r.tables, &r.text);
    let input = CheckInput { tables: &r.tables, headings: &r.headings, records_text: &r.text, banned: &r.banned, limits: r.limits, table_limit: r.table_limit };
    let mut out = rc::check(card, &input);
    let told: Vec<String> = out.iter().filter(|f| f.check == "bad_ref" || f.check == "typed_number").map(|f| f.card.clone()).collect();
    out.extend(bad.into_iter().filter(|f| !told.contains(&f.card)));
    out
}

/// The figure plan follows the cards: one planned float per card.
pub(super) fn follow_plan(sess: &mut Session) {
    let Some(card) = sess.record_card.as_ref().filter(|r| !r.cards.is_empty()) else { return };
    let plan = sess.figures.get_or_insert_with(Default::default);
    rc::sync_plan(&mut plan.items, card);
    autofloats::review_plots(sess);
}

// ── build ────────────────────────────────────────────────

/// Papers whose card a task of this process is building now, each with the number of its build.
static CARDING: std::sync::Mutex<Vec<(String, u64)>> = std::sync::Mutex::new(Vec::new());

struct Live(String, u64);

impl Live {
    fn new(dir: &Path) -> Live {
        static BUILDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let (key, nth) = (dir.display().to_string(), BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        CARDING.lock().unwrap_or_else(|e| e.into_inner()).push((key.clone(), nth));
        Live(key, nth)
    }

    /// A later build of the same paper has started.
    fn superseded(&self) -> bool {
        CARDING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(k, n)| *k == self.0 && *n > self.1)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let mut v = CARDING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = v.iter().position(|(k, n)| *k == self.0 && *n == self.1) {
            v.remove(i);
        }
    }
}

/// On every load: a build cut short is not running; a card whose record files changed is not
/// confirmed any more.
pub(super) fn settle(draft_dir: &Path, sess: &mut Session) {
    let Some(card) = sess.record_card.as_mut() else { return };
    let key = draft_dir.display().to_string();
    if card.running && !CARDING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(k, _)| *k == key) {
        card.running = false;
        card.failed = "上次沒有做完（App 關掉了），再整理一次".into();
    }
    if card.confirmed && card.built_from != hashes(draft_dir, &sess.records) {
        card.confirmed = false;
    }
}

/// The card is confirmed and made from the record files as they are.
pub(crate) fn current(draft_dir: &Path, sess: &Session) -> bool {
    confirmed(sess).is_some_and(|c| c.built_from == hashes(draft_dir, &sess.records))
}

/// 放入新結果: the facts of the accepted ops join the confirmed card, which stays confirmed.
// The author has just accepted them one by one: a whole rebuild would ask everything again and rename the paper.
pub(crate) fn take_in(draft_dir: &Path, sess: &mut Session, delta: &pc_core::draft::delta::SkeletonDelta) {
    let now = hashes(draft_dir, &sess.records);
    let accepted: Vec<_> = delta.ops.iter().filter(|o| o.decision == "accepted").collect();
    let new: Vec<rc::Entry> = delta
        .record_entries
        .iter()
        .filter(|e| !e.text.trim().is_empty())
        .filter_map(|e| {
            let ops: Vec<_> = accepted.iter().filter(|o| e.op_ids.contains(&o.id)).collect();
            // a new paragraph got its id when it was put in
            let at = |say: &str| sess.skeleton.iter().flat_map(|k| k.paras()).find(|p| p.say == say).map(|p| p.id.clone());
            let paras = ops.iter().filter_map(|o| if o.para_id.is_empty() { at(o.after_say.as_deref()?) } else { Some(o.para_id.clone()) }).collect();
            (!ops.is_empty()).then(|| rc::Entry { kind: e.kind.clone(), text: e.text.trim().into(), sources: delta.files_new.clone(), paras })
        })
        .collect();
    // ops that bring a fact the card would not have: the card has to be read again
    if new.is_empty() && !accepted.is_empty() {
        return;
    }
    let Some(card) = sess.record_card.as_mut() else { return };
    let named = card.names_for == nm::made_from(card);
    card.entries.extend(new);
    if named {
        card.names_for = nm::made_from(card);
    }
    card.built_from = now;
}

async fn build(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<ModelBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let mref = tri!(model_ref(b.model.as_deref()));
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let (sess, live) = {
        let _g = LOCK.lock().await;
        let mut sess = tri!(load(&c.draft_dir));
        if sess.record_card.as_ref().is_some_and(|r| r.running) {
            return tri!(view(&c, &sess));
        }
        if sess.records.is_empty() {
            return bad("先上傳實驗記錄");
        }
        if sess.figures.as_ref().is_some_and(|f| f.running) {
            return bad("圖表規劃還在進行，完成後再整理公版紀錄");
        }
        let live = Live::new(&c.draft_dir);
        let card = sess.record_card.get_or_insert_with(Default::default);
        card.running = true;
        card.failed.clear();
        card.confirmed = false;
        tri!(save(&c.draft_dir, &sess));
        (sess, live)
    };
    let mut cancel = cancel_rx(&s, &c.draft_dir);
    let (s2, c2, input) = (s.clone(), own(&c), sess.clone());
    tokio::spawn(async move {
        let _live = live;
        let made = tokio::select! {
            _ = wait_cancel(&mut cancel) => None,
            made = make(&s2, &c2, &input, mref.as_deref()) => Some(made),
        };
        land(&c2.draft_dir, &_live, made).await;
    });
    view(&c, &sess).unwrap_or_else(|r| r)
}

/// What a build leaves in the session when its task ends; `made` is none when it was cancelled.
async fn land(draft_dir: &Path, live: &Live, made: Option<Result<RecordCard, String>>) {
    let _g = LOCK.lock().await;
    // A cancelled or superseded task that ends late would clear the next build's `running` or fill it with old text.
    let Some(made) = made.filter(|_| !live.superseded()) else { return };
    let Ok(mut now) = load(draft_dir) else { return };
    // the record step was done over meanwhile: nothing to put back
    let Some(card) = now.record_card.as_mut().filter(|r| r.running) else { return };
    match made {
        Ok(new) => {
            // names the author kept outlive a rebuilt card
            let names: Vec<rc::Term> = card.terms.iter().filter(|t| t.plain).cloned().collect();
            *card = new;
            card.terms.extend(names);
            follow_plan(&mut now);
        }
        Err(e) => {
            eprintln!("公版紀錄: {e}");
            card.running = false;
            card.failed = format!("公版紀錄沒有做出來：{e}。到設定確認模型後，再整理一次");
        }
    }
    let _ = save(draft_dir, &now);
}

/// The two calls: build (once more when the program finds something to send back), then review.
async fn make(s: &Shared, c: &Ctx, sess: &Session, mref: Option<&str>) -> Result<RecordCard, String> {
    let r = read_record(c, &sess.records);
    let built_from = hashes(&c.draft_dir, &sess.records);
    let planned: Vec<_> = sess.figures.iter().flat_map(|f| f.kept()).cloned().collect();
    let journal = meta::read_meta(&c.dir).journal;
    let table_limit = r.table_limit;
    let records_text = ds::records_text_in(&c.draft_dir, &sess.records, engine::RECORD_MAX_CHARS);
    let prompt = |previous: Option<&RecordCard>, feedback: &[Finding]| {
        cp::prompt(&cp::BuildInput {
            key_value: &c.key_value,
            planned: &planned,
            records_text: &records_text,
            tables: &r.tables,
            headings: &r.headings,
            limits: r.limits,
            table_limit,
            previous,
            feedback,
        })
    };
    let eng = engines(s);
    let (mut card, mut used) = engine::record_card(&eng, &prompt(None, &[]), mref).await?;
    let mut findings = program_checks(&mut card, &r);
    let mut back: Vec<Finding> = findings.iter().filter(|f| !f.note).cloned().collect();
    // coined compounds are named back once; what is left is marked for the author, not blocked
    let joined: std::collections::BTreeSet<String> = od::card_texts(&card).iter().flat_map(|x| crate::guard::coined(&c.ws, &c.dir, x.1)).collect();
    back.extend(joined.into_iter().map(|w| Finding { check: "coined_compound".into(), card: String::new(), detail: od::coined_note(&[w]).trim().to_string(), note: false }));
    if !back.is_empty() {
        match engine::record_card(&eng, &prompt(Some(&card), &back), mref).await {
            Ok((mut again, u)) => {
                findings = program_checks(&mut again, &r);
                (card, used) = (again, u);
            }
            // the first reply stays, with its findings for the author
            Err(e) => eprintln!("公版紀錄（重做）: {e}"),
        }
    }
    if !card.built() {
        return Err("模型沒有給出任何內容".into());
    }
    let mut reviewed = review(&eng, &card, &r, &records_text).await;
    let (odd, odd_failed) = match odd_words(&eng, &od::card_texts(&card).iter().map(|x| x.1).collect::<Vec<_>>(), &Default::default(), journal.as_deref()).await {
        Ok(found) => (found, None),
        Err(e) => (vec![], Some(Finding { check: "odd_failed".into(), card: String::new(), detail: format!("用詞沒有檢查完（{e}）"), note: true })),
    };
    let odd_back = od::card_findings(&card, &odd, false);
    // what the reviewer and the word check found goes back once; the revision is checked and reviewed again
    if !odd_back.is_empty() || reviewed.iter().any(|f| f.check != "review_failed") {
        let back: Vec<Finding> = findings.iter().chain(&reviewed).chain(&odd_back).filter(|f| !f.note).cloned().collect();
        match engine::record_card(&eng, &prompt(Some(&card), &back), mref).await {
            Ok((mut again, u)) => {
                let checked = program_checks(&mut again, &r);
                // never trade a printable record for one with broken tables
                if again.built() && broken(&checked) <= broken(&findings) {
                    reviewed = review(&eng, &again, &r, &records_text).await;
                    (card, used, findings) = (again, u, checked);
                }
            }
            Err(e) => eprintln!("公版紀錄（照審查改）: {e}"),
        }
    }
    findings.extend(reviewed);
    findings.extend(od::card_findings(&card, &odd, true));
    findings.extend(odd_failed);
    card.odd = odd;
    card.findings = findings;
    card.confirmed = false;
    card.running = false;
    card.failed.clear();
    card.built_from = built_from;
    card.engine = used.label;
    Ok(card)
}

/// One call over every distinct word of `texts` that `known` does not have: which would a
/// reader of the journal find odd. Only answers that name a word of the texts are kept.
pub(super) async fn odd_words(eng: &dyn engine::Engines, texts: &[&str], known: &std::collections::BTreeSet<String>, journal: Option<&str>) -> Result<Vec<rc::OddWord>, String> {
    let mut words = od::collect(texts);
    words.retain(|w| !known.contains(&w.word));
    // Include unhyphenated 3–4 word content-word stacks so `known_words(card)` never hides coined noun stacks from `pc-odd-words`.
    for stack in od::collect_stacks(texts) {
        if !known.contains(&stack.word) && !words.iter().any(|w| w.word == stack.word) {
            words.push(stack);
        }
    }
    if words.is_empty() {
        return Ok(vec![]);
    }
    let prompt = od::prompt(&words, journal.unwrap_or(""));
    let (found, _) = engine::structured(eng, od::TASK, &prompt, od::schema(), None, od::parse).await?;
    Ok(od::keep_present(found, texts))
}

/// The second model's findings; a review that fails is itself one.
async fn review(eng: &dyn engine::Engines, card: &RecordCard, r: &Record, records_text: &str) -> Vec<Finding> {
    match engine::record_card_review(eng, &cp::review_prompt(card, &r.tables, records_text)).await {
        Ok((found, _)) => found,
        Err(e) => vec![Finding { check: "review_failed".into(), card: String::new(), detail: format!("第二個模型沒有審完（{e}）。自己核對後可以確認，或再整理一次"), note: false }],
    }
}

/// Cells that cannot be printed.
fn broken(found: &[Finding]) -> usize {
    found.iter().filter(|f| f.check == "bad_ref" || f.check == "typed_number").count()
}

// ── edit and confirm ─────────────────────────────────────

#[derive(Deserialize)]
struct Edit {
    #[serde(default)]
    entries: Option<Vec<rc::Entry>>,
    #[serde(default)]
    cards: Option<Vec<rc::Card>>,
}

async fn edit(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, Json(b): Json<Edit>) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let Some(old) = sess.record_card.clone().filter(applies) else { return bad("還沒有公版紀錄，先整理一次") };
    if old.running {
        return bad("公版紀錄還在整理，完成後再改");
    }
    let mut card = old.clone();
    if let Some(x) = b.entries {
        card.entries = x;
    }
    if let Some(x) = b.cards {
        card.cards = x;
    }
    let mut findings = program_checks(&mut card, &read_record(&c, &sess.records));
    // the second model's remarks stay only on what was not edited
    findings.extend(
        old.findings
            .iter()
            .filter(|f| f.check.starts_with("review") && if f.card.is_empty() { card.entries == old.entries } else { card.card(&f.card).is_some_and(|x| old.card(&f.card) == Some(x)) })
            .cloned(),
    );
    findings.extend(od::card_findings(&card, &card.odd, true));
    card.findings = findings;
    card.confirmed = false;
    sess.record_card = Some(card);
    follow_plan(&mut sess);
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize, Default)]
struct ConfirmBody {
    #[serde(default)]
    force: bool,
}

/// Findings that block confirmation: `bad_ref`/`typed_number` always block; other `note == false`
/// findings (except `review_failed`, which invites manual confirmation) block unless `force` is set.
// Without blocking unresolved findings by default, hallucinated numbers and review errors leak into drafting.
fn confirm_blockers(findings: &[Finding], force: bool) -> Result<(), String> {
    let mut broken: Vec<&str> = findings
        .iter()
        .filter(|f| f.check == "bad_ref" || f.check == "typed_number")
        .map(|f| if f.card.is_empty() { "共用部分" } else { f.card.as_str() })
        .collect();
    broken.sort_unstable();
    broken.dedup();
    if !broken.is_empty() {
        return Err(format!("表格有讀不到的格子或手打的數字（{}），改好或重新整理後再確認", broken.join("、")));
    }
    if force {
        return Ok(());
    }
    let blocking: Vec<&Finding> = findings.iter().filter(|f| !f.note && f.check != "review_failed").collect();
    if !blocking.is_empty() {
        let mut where_at: Vec<&str> = blocking.iter().map(|f| if f.card.is_empty() { "共用部分" } else { f.card.as_str() }).collect();
        where_at.sort_unstable();
        where_at.dedup();
        return Err(format!("還有 {} 項未處理的檢查或審查問題（{}），請先修正、重新整理，或強制確認", blocking.len(), where_at.join("、")));
    }
    Ok(())
}

async fn confirm(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<ChapterQuery>, body: Option<Json<ConfirmBody>>) -> Resp {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let now = hashes(&c.draft_dir, &sess.records);
    let Some(card) = sess.record_card.as_mut().filter(|r| applies(r)) else { return bad("還沒有公版紀錄，先整理一次") };
    if card.running {
        return bad("公版紀錄還在整理，完成後再確認");
    }
    // the tables' numbers were copied from the files as they were
    if card.built_from != now {
        return bad("紀錄檔在整理之後有變動，請重新整理公版紀錄再確認");
    }
    if let Err(msg) = confirm_blockers(&card.findings, b.force) {
        return bad(&msg);
    }
    card.confirmed = true;
    autofloats::review_plots(&mut sess);
    tri!(save(&c.draft_dir, &sess));
    // Speed: the name sheet and the claim lines are made while the author reads on, not when writing is asked for.
    let (s2, c2) = (s.clone(), own(&c));
    let mut cancel = cancel_rx(&s, &c.draft_dir);
    tokio::spawn(async move {
        tokio::select! {
            _ = wait_cancel(&mut cancel) => {}
            _ = skeleton::prepare(&s2, &c2) => {}
        }
    });
    tri!(view(&c, &sess))
}

// ── 放進論文 後 ───────────────────────────────────────────

/// Numbers the record does not have and lab words in the written text, `(file, prose)` each.
/// Warnings only (`note`).
pub(super) fn recheck(draft_dir: &Path, ws: Option<&Path>, sess: &Session, written: &[(String, String)]) -> Vec<Finding> {
    let Some(card) = sess.record_card.as_ref().filter(|r| r.built()) else { return vec![] };
    let banned = ws.map(|w| lab_list(&checks_toml(w))).unwrap_or_default();
    // the grids' own values (a percent of a record number) are the record's numbers too
    let mut known = ds::records_text_in(draft_dir, &sess.records, usize::MAX);
    for row in card.grids.values().flatten() {
        known += &row.join(" | ");
        known.push('\n');
    }
    let mut out = vec![];
    for (file, prose) in written {
        let note = |check: &str, what: String| written_note(file, check, what);
        out.extend(rc::unknown_numbers(prose, &known).into_iter().map(|n| note("unknown_number", format!("紀錄裡沒有這個數字 {n}"))));
        out.extend(rc::lab_words(prose, card, &banned).into_iter().map(|w| note("lab_term", format!("還有實驗室用語「{w}」"))));
    }
    out
}

/// A warning about a written file; [`keep_recheck`] knows it by its beginning.
fn written_note(file: &str, check: &str, what: String) -> Finding {
    Finding { check: check.into(), card: String::new(), detail: format!("正文 {file}：{what}"), note: true }
}

/// A card table that 放進論文 could not print (a placeholder stands in its place).
pub(super) fn unprinted(file: &str, why: &str) -> Finding {
    written_note(file, "table_unprinted", format!("表沒有放進論文（{why}）"))
}

/// [`keep_recheck`] on the session as it is on disk. The caller holds [`LOCK`].
pub(super) fn save_recheck(draft_dir: &Path, files: &[String], found: &[Finding]) {
    if files.is_empty() {
        return;
    }
    let Ok(mut sess) = load(draft_dir) else { return };
    if sess.record_card.is_some() {
        keep_recheck(&mut sess, files, found);
        let _ = save(draft_dir, &sess);
    }
}

/// Keep a [`recheck`] with the card (the findings of the files checked again are replaced).
pub(super) fn keep_recheck(sess: &mut Session, files: &[String], found: &[Finding]) {
    let Some(card) = sess.record_card.as_mut() else { return };
    card.findings.retain(|f| !files.iter().any(|x| f.detail.starts_with(&format!("正文 {x}："))));
    card.findings.extend(found.iter().cloned());
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::draft::delta::{DeltaOp, RecordEntry, SkeletonDelta};

    fn paper(dir: &Path) -> Session {
        std::fs::create_dir_all(dir.join(ds::RECORDS_DIR)).unwrap();
        std::fs::write(dir.join(ds::RECORDS_DIR).join("old.md"), "AUROC 0.81").unwrap();
        let mut sess = Session { records: vec![ds::RecordFile { file: "old.md".into(), ..Default::default() }], ..Default::default() };
        let mut card = RecordCard { entries: vec![rc::Entry { kind: "finding".into(), text: "AUROC was 0.81.".into(), ..Default::default() }], confirmed: true, ..Default::default() };
        card.names_for = nm::made_from(&card);
        card.built_from = hashes(dir, &sess.records);
        sess.record_card = Some(card);
        sess
    }

    fn delta(decision: &str, entries: Vec<RecordEntry>) -> SkeletonDelta {
        SkeletonDelta { ops: vec![DeltaOp { id: "op_1".into(), para_id: "p4".into(), decision: decision.into(), ..Default::default() }], record_entries: entries, files_new: vec!["new.md".into()], ..Default::default() }
    }

    /// The file is saved, the ops applied: what the next load sees.
    fn after(name: &str, d: SkeletonDelta) -> RecordCard {
        let dir = std::env::temp_dir().join(format!("pc-take-in-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut sess = paper(&dir);
        assert!(current(&dir, &sess));
        std::fs::write(dir.join(ds::RECORDS_DIR).join("new.md"), "8 of 10").unwrap();
        sess.records.push(ds::RecordFile { file: "new.md".into(), ..Default::default() });
        take_in(&dir, &mut sess, &d);
        settle(&dir, &mut sess);
        std::fs::remove_dir_all(&dir).unwrap();
        sess.record_card.unwrap()
    }

    fn fact() -> Vec<RecordEntry> {
        vec![RecordEntry { kind: "finding".into(), text: "In a post hoc sample, 8 of 10 cases agreed.".into(), op_ids: vec!["op_1".into()] }]
    }

    #[test]
    fn a_summary_is_not_evidence_after_confirmation() {
        let rc = RecordCard { entries: vec![pc_core::draft::card::Entry { kind: "method".into(), text: "Reviewed by two readers.".into(), ..Default::default() }], confirmed: true, ..Default::default() };
        let sess = Session { record_card: Some(rc), record_summary: "Discarded summary.".into(), ..Default::default() };
        assert!(prompt_session(&sess).record_summary.is_empty());
        assert!(!sess.record_summary.is_empty());
    }

    #[test]
    fn an_accepted_fact_joins_the_confirmed_card() {
        let card = after("yes", delta("accepted", fact()));
        assert!(card.confirmed && card.entries.len() == 2 && card.entries[1].sources == ["new.md"] && card.entries[1].paras == ["p4"]);
        assert_eq!(card.names_for, nm::made_from(&card), "the paper's names are not made again");
    }

    #[test]
    fn a_rejected_fact_changes_nothing_and_an_unknown_one_asks_again() {
        let card = after("no", delta("rejected", fact()));
        assert!(card.confirmed && card.entries.len() == 1);
        let card = after("none", delta("accepted", vec![]));
        assert!(!card.confirmed && card.entries.len() == 1);
    }

    // cancel, then build again at once: the first build's task may end after the second began
    #[tokio::test]
    async fn cancelled_build_cannot_clear_next_build() {
        let dir = tempfile::tempdir().unwrap();
        let old = Live::new(dir.path());
        let next = Live::new(dir.path());
        let mut sess = paper(dir.path());
        sess.record_card.as_mut().unwrap().running = true;
        sess.save_in(dir.path()).unwrap();
        let made = |text: &str| RecordCard { entries: vec![rc::Entry { kind: "finding".into(), text: text.into(), ..Default::default() }], ..Default::default() };
        let kept = || load(dir.path()).unwrap().record_card.map(|c| (c.running, c.failed, c.entries.into_iter().map(|e| e.text).collect::<Vec<_>>())).unwrap();
        let untouched = kept();
        for late in [None, Some(Ok(made("Wug stale."))), Some(Err("Zorp".to_string()))] {
            land(dir.path(), &old, late).await;
            assert_eq!(kept(), untouched);
        }
        land(dir.path(), &next, Some(Ok(made("Wug fresh.")))).await;
        assert_eq!(kept(), (false, String::new(), vec!["Wug fresh.".to_string()]));
    }

    #[test]
    fn confirm_blocks_unresolved_errors_unless_forced() {
        let f = |check: &str, card: &str, note: bool| Finding { check: check.into(), card: card.into(), detail: "問題".into(), note };
        assert!(confirm_blockers(&[f("ci_crosses", "tab:a", true), f("review_failed", "", false)], false).is_ok());
        let err = confirm_blockers(&[f("unknown_number", "tab:a", false), f("review_overclaim", "tab:b", false)], false).unwrap_err();
        assert!(err.contains("2 項") && err.contains("tab:a") && err.contains("tab:b"), "{err}");
        assert!(confirm_blockers(&[f("unknown_number", "tab:a", false), f("review_overclaim", "tab:b", false)], true).is_ok());
        let hard = confirm_blockers(&[f("typed_number", "tab:a", false)], true).unwrap_err();
        assert!(hard.contains("手打的數字") && hard.contains("tab:a"), "{hard}");
    }
}
