//! One author-approved edit to the current scope. Never starts a model job.
use super::*;
use pc_core::draft::notes::{self, NoteUpdate};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Note,
    Measure,
}

#[derive(Deserialize)]
pub(super) struct Decision {
    action: Action,
    evidence: ds::Experiment,
    text: String,
}

pub(super) async fn decide(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    AxQuery(q): AxQuery<ChapterQuery>,
    Json(b): Json<Decision>,
) -> Resp {
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let text = b.text.trim();
    if text.is_empty() || text.chars().count() > 800 {
        return bad("請填寫 1 至 800 字的決定");
    }
    let guard = crate::workspace_guard(&s).await.active();
    let _g = LOCK.lock().await;
    let mut sess = tri!(load(&c.draft_dir));
    let e = b.evidence;
    if sess.experiments.iter().find(|x| x.id == e.id) != Some(&e) {
        return bad("實驗已更動，請重新載入後核對");
    }
    match b.action {
        Action::Note => {
            let n = NoteUpdate {
                text: format!("{}（{}） {}", e.id, e.title, text),
                scope: "paper".into(),
                ..Default::default()
            };
            notes::add(&mut sess, "", vec![n], guard);
        }
        Action::Measure => {
            // A follow-up is a new measurement. Attaching the existing experiment ID
            // would auto-fill the follow-up with its old value on the next import.
            let source = format!("{}（{}）", e.id, e.title);
            if !sess.pending.iter().any(|p| {
                p.waits_for == source && p.status == PendingStatus::Waiting && p.what.trim() == text
            }) {
                sess.pending.push(pd::PendingItem {
                    id: pd::next_id(&sess.pending),
                    what: text.into(),
                    waits_for: source,
                    ..Default::default()
                });
                pd::sync_group(&mut sess);
            }
        }
    }
    tri!(save(&c.draft_dir, &sess));
    tri!(view(&c, &sess))
}

#[derive(Deserialize)]
pub(super) struct Preview {
    experiments: Vec<ds::Experiment>,
}

/// Preview stays out of the document, revision history and learned style until
/// the author acts. No external model, reference search, tools or fallback.
pub(super) async fn preview(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    AxQuery(q): AxQuery<ChapterQuery>,
    Json(b): Json<Preview>,
) -> Resp {
    use pc_core::draft::fallback::measurement_tokens;
    let c = tri!(ctx_scoped(&s, &name, q.chapter.as_deref()).await);
    let sess = tri!(load(&c.draft_dir));
    let exps = &b.experiments;
    if !(1..=2).contains(&exps.len())
        || (exps.len() == 2 && exps[0].id == exps[1].id)
        || exps
            .iter()
            .any(|e| sess.experiments.iter().find(|x| x.id == e.id) != Some(e))
    {
        return bad("請重新選擇一或兩組實驗");
    }
    if !sess.conflicts.is_empty() {
        return bad("請先核對實驗記錄的衝突");
    }
    if exps.iter().any(|e| matches!(e.result.trim(), "" | "—")) {
        return bad("尚未量測的組合不能當作待補，請只選已量測或正在等待結果的實驗");
    }
    let unknown = |e: &ds::Experiment| matches!(e.result.trim(), "?" | "？" | "待補" | "TBD");
    if exps.iter().all(unknown) {
        return bad("至少需要一組已完成的量測");
    }
    let mut expected: Vec<String> = exps
        .iter()
        .flat_map(|e| measurement_tokens(&e.result))
        .collect();
    if expected.is_empty() {
        return bad("請先填寫量測值");
    }
    let points = exps
        .iter()
        .map(|e| {
            format!(
                "- {} ({}), {}: {}",
                e.title,
                e.change,
                e.metrics,
                if unknown(e) { "pending" } else { &e.result }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let req: ComposeRequest = tri!(
        serde_json::from_value(serde_json::json!({
            "section":"Results","points":points,"min_words":8,"max_words":70,
            "key_value":c.key_value
        }))
        .map_err(|_| bad("無法建立段落"))
    );
    let pts = compose::parse_points(&req.points);
    let (refs, mut prompt, guard) = {
        let loaded = s.loaded.read().await;
        let Some(profile) = loaded.profile.as_ref() else {
            return bad("請先載入寫作資料");
        };
        let refs = compose::reference_phrases(profile, &req, &pts);
        let guide = pc_core::patterns::block_for(&c.ws, &req.situation());
        let prompt = compose::with_patterns(
            compose::build_prompt(profile, &req, &pts, &refs, &style_text(&c.ws)),
            &guide,
        );
        let guard = crate::guard::load(&c.ws, Some(&c.dir), &profile.rules);
        (refs, prompt, guard)
    };
    prompt.system += &guard.rule.prompt_line();
    prompt.system += &topaper::venue_of(&c).section("Results");
    prompt.system += "\nReport the supplied measurements exactly once each, preserving signs, trailing zeros and units. Do not extrapolate, calculate differences, invent citations or infer significance. If a measurement is pending, state that explicitly and do not compare.";
    for n in sess.writing_notes.iter().filter(|n| n.scope == "paper") {
        prompt.user += &format!("\nWriting preference (not evidence): {}", n.text);
    }
    let mut raw = tri!(
        s.llm
            .complete_on(
                "pc-compose-paragraph",
                "local:managed",
                &prompt,
                None,
                Some(compose::reply_schema())
            )
            .await
            .map_err(|e| bad(&e))
    );
    let words = crate::guard::coined(&c.ws, &c.dir, &raw);
    if !words.is_empty() {
        let note = pc_core::draft::oddwords::coined_note(&words);
        if let Ok(again) = s.llm.complete_on("pc-compose-paragraph", "local:managed", &prompt, Some(&note), Some(compose::reply_schema())).await {
            raw = again;
        }
    }
    let current = tri!(load(&c.draft_dir));
    if current.experiments != sess.experiments
        || current.writing_notes != sess.writing_notes
        || current.conflicts != sess.conflicts
    {
        return bad("記錄或寫法已變更，請重新預覽");
    }
    let mut draft = tri!(compose::parse_draft(&raw).map_err(|_| bad("本機模型沒有回傳完整段落")));
    for sentence in &mut draft.sentences {
        sentence.text = lore_notation::unicode::prose_to_latex(&sentence.text);
    }
    let mut warnings = crate::guard::flags(&crate::guard_draft(&guard, &mut draft, true));
    {
        let loaded = s.loaded.read().await;
        let Some(profile) = loaded.profile.as_ref() else {
            return bad("請先載入寫作資料");
        };
        warnings.extend(compose::check_draft(profile, &req, &pts, &refs, &mut draft).problems);
    }
    let text = draft
        .sentences
        .iter()
        .map(|x| x.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let mut actual = measurement_tokens(&text.replace("\\%", "%"));
    actual.sort();
    expected.sort();
    if actual != expected || text.contains("\\cite") || text.contains("\\ref{") {
        return bad("模型增減了數值或引用，請核對材料後再試");
    }
    if exps.iter().any(unknown)
        && !text
            .to_lowercase()
            .split(|c: char| !c.is_alphabetic())
            .any(|s| s == "pending")
    {
        return bad("段落未保留待補狀態，請核對後再試");
    }
    let nc = crate::notation::check(
        &c.dir,
        &crate::notation::load(&c.ws, &c.dir),
        &crate::notation::options(&c.ws, &c.dir),
        &[],
        &text,
    );
    if !nc.blocking.is_empty() {
        return bad("段落包含無法核對的參照");
    }
    warnings.extend(nc.shown);
    Json(serde_json::json!({"text":text,"warnings":warnings})).into_response()
}
