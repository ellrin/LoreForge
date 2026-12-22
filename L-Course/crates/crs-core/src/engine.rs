//! Pure functional Command Bus & Reducer (`apply_command`).
//! All state mutations pass through here so gameplay logic is 100% deterministic,
//! replayable, and verifiable with numerical invariants without UI or disk I/O.

use serde_json::json;

use crate::schema::*;

pub const MAX_MENTAL_MODEL_SLOTS: usize = 4;

fn push_unique(vec: &mut Vec<String>, item: String) {
    if !item.trim().is_empty() && !vec.contains(&item) {
        vec.push(item);
    }
}

pub fn apply_command(current: &PlayerState, cmd: GameCommand) -> CommandResult {
    let mut next = current.clone();
    let mut events = Vec::new();

    let fail = |msg: &str| CommandResult { ok: false, error: Some(msg.into()), state: current.clone(), events: vec![] };
    let today = chrono::Local::now().date_naive();

    match cmd {
        GameCommand::CompleteLecture { district_id, lecture_id, title } => {
            if district_id.trim().is_empty() || lecture_id.trim().is_empty() {
                return fail("districtId 與 lectureId 不可為空");
            }
            let l = next.learning.entry(district_id.clone()).or_default();
            let first = !l.completed_lectures.contains(&lecture_id);
            push_unique(&mut l.completed_lectures, lecture_id.clone());
            if first {
                next.xp = next.xp.saturating_add(60);
            }
            events.push(DomainEvent { kind: "LECTURE_COMPLETED".into(), payload: json!({ "districtId": district_id, "lectureId": lecture_id, "title": title, "first": first }) });
        }
        GameCommand::ConfirmReport { district_id, npc_id } => {
            push_unique(&mut next.learning.entry(district_id.clone()).or_default().confirmed_reports, npc_id.clone());
            events.push(DomainEvent { kind: "REPORT_CONFIRMED".into(), payload: json!({ "districtId": district_id, "npcId": npc_id }) });
        }
        GameCommand::LearnConcepts { district_id, concepts } => {
            let l = next.learning.entry(district_id.clone()).or_default();
            let before = l.concepts.len();
            let terms: Vec<String> = concepts.iter().map(|c| c.term.clone()).collect();
            for c in concepts {
                l.learn(c, today);
            }
            events.push(DomainEvent { kind: "CONCEPTS_LEARNED".into(), payload: json!({ "districtId": district_id, "terms": terms, "new": l.concepts.len() - before }) });
        }
        GameCommand::TryLink { district_id, link_id, right } => {
            let l = next.learning.entry(district_id.clone()).or_default();
            l.link_tries.add(right);
            if right {
                push_unique(&mut l.links, link_id.clone());
            }
            events.push(DomainEvent { kind: "LINK_TRIED".into(), payload: json!({ "districtId": district_id, "linkId": link_id, "right": right }) });
        }
        GameCommand::RecordPrediction { district_id, prediction_id, closeness } => {
            let l = next.learning.entry(district_id.clone()).or_default();
            l.predictions.entry(prediction_id.clone()).or_insert(closeness.min(100));
            events.push(DomainEvent { kind: "PREDICTION_MADE".into(), payload: json!({ "districtId": district_id, "predictionId": prediction_id, "closeness": closeness.min(100) }) });
        }
        GameCommand::RecordTeachBack { district_id, topic_id, covered, total } => {
            if total == 0 || covered > total {
                return fail("teach-back 的重點數不合理");
            }
            let l = next.learning.entry(district_id.clone()).or_default();
            let now = crate::learning::Tally { right: covered, total };
            let best = l.teach_backs.entry(topic_id.clone()).or_insert_with(|| now.clone());
            if now.pct() > best.pct() {
                *best = now;
            }
            events.push(DomainEvent { kind: "TAUGHT_BACK".into(), payload: json!({ "districtId": district_id, "topicId": topic_id, "covered": covered, "total": total }) });
        }
        GameCommand::RecordDiagnosis { district_id, stage_id, right, total } => {
            if right > total {
                return fail("診斷的次數不合理");
            }
            let l = next.learning.entry(district_id.clone()).or_default();
            l.diagnosis.right = l.diagnosis.right.saturating_add(right);
            l.diagnosis.total = l.diagnosis.total.saturating_add(total);
            events.push(DomainEvent { kind: "DIAGNOSED".into(), payload: json!({ "districtId": district_id, "stageId": stage_id, "right": right, "total": total }) });
        }
        GameCommand::RecordReview { district_id, term, kind, remembered } => {
            let l = next.learning.entry(district_id.clone()).or_default();
            let Some(c) = l.concept_mut(&term) else { return fail("這門課沒有這個概念") };
            c.asked = c.asked.saturating_add(1);
            if c.card_id.is_none() {
                c.first_check_on = Some(today);
            }
            l.reviews.entry(kind.clone()).or_default().add(remembered);
            events.push(DomainEvent { kind: "REVIEWED".into(), payload: json!({ "districtId": district_id, "term": term, "questionKind": kind, "remembered": remembered }) });
        }
        GameCommand::SetNextStep { step } => {
            if next.next_step == step {
                return CommandResult { ok: true, error: None, state: next, events };
            }
            next.next_step = step;
        }
        GameCommand::SetFocusMode { mode } => {
            let (hi, lo) = mode.default_slots();
            next.focus_dice = FocusDiceState { mode, high_slots_left: hi, low_slots_left: lo };
            events.push(DomainEvent { kind: "FOCUS_MODE_SET".into(), payload: json!({ "mode": mode, "high": hi, "low": lo }) });
        }
        GameCommand::ToggleSafeHarbor { enabled } => {
            next.safe_harbor_mode = enabled;
            events.push(DomainEvent { kind: "SAFE_HARBOR_TOGGLED".into(), payload: json!({ "enabled": enabled }) });
        }
        GameCommand::AdvancePhase { phase } => {
            let target = phase.unwrap_or_else(|| next.clock.game_phase.next());
            next.clock.game_phase = target;
            next.clock.actions_in_phase = 0;
            events.push(DomainEvent { kind: "CLOCK_PHASE_CHANGED".into(), payload: json!({ "phase": target }) });
        }
        GameCommand::ToggleCyberware { cyberware_id, equip } => {
            if cyberware_id.trim().is_empty() {
                return CommandResult { ok: false, error: Some("cyberwareId 不可為空".into()), state: current.clone(), events: vec![] };
            }
            if equip {
                push_unique(&mut next.equipped.cyberware_ids, cyberware_id.clone());
            } else {
                next.equipped.cyberware_ids.retain(|id| id != &cyberware_id);
            }
            events.push(DomainEvent {
                kind: "CYBERWARE_UPDATED".into(),
                payload: json!({ "cyberwareId": cyberware_id, "equip": equip, "bareHandEligible": next.equipped.cyberware_ids.is_empty() }),
            });
        }
        GameCommand::EquipMentalModel { model_id, trials_required } => {
            if model_id.trim().is_empty() || trials_required == 0 {
                return CommandResult { ok: false, error: Some("modelId 不可為空且 trialsRequired 必須 >= 1".into()), state: current.clone(), events: vec![] };
            }
            if next.equipped.mental_model_slots.iter().any(|s| s.id == model_id) {
                return CommandResult { ok: false, error: Some("該思維框架已在思維閣中".into()), state: current.clone(), events: vec![] };
            }
            if next.equipped.mental_model_slots.len() >= MAX_MENTAL_MODEL_SLOTS {
                return CommandResult { ok: false, error: Some(format!("思維閣插槽已滿（上限 {MAX_MENTAL_MODEL_SLOTS}）")), state: current.clone(), events: vec![] };
            }
            next.equipped.mental_model_slots.push(MentalModelSlot {
                id: model_id.clone(),
                state: MentalModelState::Internalizing,
                trials_completed: 0,
                trials_required,
            });
            events.push(DomainEvent { kind: "MENTAL_MODEL_EQUIPPED".into(), payload: json!({ "modelId": model_id, "trialsRequired": trials_required }) });
        }
        GameCommand::RecordMentalTrial { model_id } => {
            let Some(slot) = next.equipped.mental_model_slots.iter_mut().find(|s| s.id == model_id) else {
                return CommandResult { ok: false, error: Some("找不到指定的思維閣插槽".into()), state: current.clone(), events: vec![] };
            };
            slot.trials_completed = (slot.trials_completed + 1).min(slot.trials_required);
            let became_internalized = slot.state == MentalModelState::Internalizing && slot.trials_completed >= slot.trials_required;
            if became_internalized {
                slot.state = MentalModelState::Internalized;
            }
            events.push(DomainEvent {
                kind: "MENTAL_TRIAL_RECORDED".into(),
                payload: json!({ "modelId": model_id, "completed": slot.trials_completed, "required": slot.trials_required, "internalized": became_internalized }),
            });
        }
        GameCommand::CompleteStage { district_id, stage_id, building_id, base_credits, used_bonus_words, bare_hand } => {
            if district_id.trim().is_empty() || stage_id.trim().is_empty() {
                return CommandResult { ok: false, error: Some("districtId 與 stageId 不可為空".into()), state: current.clone(), events: vec![] };
            }
            // Match active bonus words (case-insensitive) for 1.2x multiplier + clear from pool.
            let mut matched = Vec::new();
            for word in &used_bonus_words {
                let lw = word.trim().to_ascii_lowercase();
                if let Some(pos) = next.bonus_words_pool.iter().position(|p| p.trim().to_ascii_lowercase() == lw) {
                    matched.push(next.bonus_words_pool.remove(pos));
                }
            }
            let multiplier = if matched.is_empty() { 1.0 } else { 1.2 };
            let awarded_credits = ((base_credits as f64) * multiplier).round() as u64;
            let awarded_xp = awarded_credits.saturating_mul(2);

            // Bare-hand mastery badge is strictly forbidden while any Cyberware is equipped.
            let master_eligible = bare_hand && next.equipped.cyberware_ids.is_empty();

            let dp = next.district_progress.entry(district_id.clone()).or_default();
            push_unique(&mut dp.completed_stages, stage_id.clone());
            if let Some(bid) = &building_id {
                push_unique(&mut dp.lit_buildings, bid.clone());
            }

            next.compute_credits = next.compute_credits.saturating_add(awarded_credits);
            next.xp = next.xp.saturating_add(awarded_xp);

            // Advance independent game clock every 2 substantive actions.
            next.clock.actions_in_phase += 1;
            if next.clock.actions_in_phase >= 2 {
                next.clock.actions_in_phase = 0;
                next.clock.game_phase = next.clock.game_phase.next();
            }
            if next.focus_dice.high_slots_left > 0 {
                next.focus_dice.high_slots_left -= 1;
            } else if next.focus_dice.low_slots_left > 0 {
                next.focus_dice.low_slots_left -= 1;
            }

            events.push(DomainEvent {
                kind: "STAGE_COMPLETED".into(),
                payload: json!({
                    "districtId": district_id,
                    "stageId": stage_id,
                    "buildingId": building_id,
                    "awardedCredits": awarded_credits,
                    "awardedXp": awarded_xp,
                    "multiplier": multiplier,
                    "matchedBonusWords": matched,
                    "masterEligible": master_eligible
                }),
            });
        }
        GameCommand::AnswerQuiz { district_id, quiz_id, correct, term_ids, upstream_terms } => {
            let dp = next.district_progress.entry(district_id.clone()).or_default();
            if correct {
                push_unique(&mut dp.completed_quizzes, quiz_id.clone());
                dp.wrong_quizzes.retain(|q| q != &quiz_id);
                next.xp = next.xp.saturating_add(25);
            } else {
                push_unique(&mut dp.wrong_quizzes, quiz_id.clone());
                // Push upstream BFS prerequisite terms into bonusWordsPool for active-use 1.2x recovery.
                for t in upstream_terms.into_iter().chain(term_ids.into_iter()) {
                    push_unique(&mut next.bonus_words_pool, t);
                }
            }
            events.push(DomainEvent {
                kind: "QUIZ_ANSWERED".into(),
                payload: json!({ "districtId": district_id, "quizId": quiz_id, "correct": correct, "bonusPoolSize": next.bonus_words_pool.len() }),
            });
        }
        GameCommand::ResolveAlertBounty { district_id, term_id, kb_node_id, remembered } => {
            if remembered {
                next.compute_credits = next.compute_credits.saturating_add(30);
                next.xp = next.xp.saturating_add(40);
                next.bonus_words_pool.retain(|w| !w.eq_ignore_ascii_case(&term_id));
            } else {
                push_unique(&mut next.bonus_words_pool, term_id.clone());
            }
            if next.focus_dice.low_slots_left > 0 {
                next.focus_dice.low_slots_left -= 1;
            }
            events.push(DomainEvent {
                kind: "ALERT_BOUNTY_RESOLVED".into(),
                payload: json!({ "districtId": district_id, "termId": term_id, "kbNodeId": kb_node_id, "remembered": remembered }),
            });
        }
        GameCommand::SubmitTripleLock { pairs, expected } => {
            // Obra Dinn triple-lock rule: require >= 3 pairs and NEVER leak individual item correctness on failure.
            if pairs.len() < 3 || expected.len() < 3 {
                return CommandResult { ok: false, error: Some("三重鎖定至少需要同時提交 3 組因果關係".into()), state: current.clone(), events: vec![] };
            }
            let all_correct = pairs.len() == expected.len() && pairs.iter().all(|p| expected.contains(p));
            if all_correct {
                next.compute_credits = next.compute_credits.saturating_add(90);
                next.xp = next.xp.saturating_add(150);
            }
            events.push(DomainEvent {
                kind: "TRIPLE_LOCK_EVALUATED".into(),
                payload: json!({ "locked": all_correct, "submittedCount": pairs.len() }),
            });
        }
        GameCommand::UnlockManualPage { page_id } => {
            if page_id.trim().is_empty() {
                return CommandResult { ok: false, error: Some("pageId 不可為空".into()), state: current.clone(), events: vec![] };
            }
            push_unique(&mut next.unlocked_manual_pages, page_id.clone());
            events.push(DomainEvent { kind: "MANUAL_PAGE_UNLOCKED".into(), payload: json!({ "pageId": page_id }) });
        }
    }

    next.revision = current.revision.saturating_add(1);
    if let Err(err) = next.validate_invariants() {
        return CommandResult { ok: false, error: Some(err), state: current.clone(), events: vec![] };
    }

    CommandResult { ok: true, error: None, state: next, events }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_stage_applies_exact_1_2x_bonus_and_enforces_cyberware_rule() {
        let mut s = PlayerState::starter("ellrin");
        s.bonus_words_pool.push("Endpoints".into());
        // Starter has cyberware equipped -> masterEligible must be false even if bare_hand=true
        let r1 = apply_command(&s, GameCommand::CompleteStage {
            district_id: "k8s-campaign".into(),
            stage_id: "k8s-10".into(),
            building_id: Some("bldg-10".into()),
            base_credits: 120,
            used_bonus_words: vec!["endpoints".into()],
            bare_hand: true,
        });
        assert!(r1.ok);
        // 100 + round(120 * 1.2) = 100 + 144 = 244
        assert_eq!(r1.state.compute_credits, 244);
        assert!(r1.state.bonus_words_pool.is_empty());
        assert_eq!(r1.events[0].payload["masterEligible"], json!(false));

        // Unequip cyberware -> now masterEligible is true
        let r2 = apply_command(&r1.state, GameCommand::ToggleCyberware { cyberware_id: "cw-step-projector".into(), equip: false });
        let r3 = apply_command(&r2.state, GameCommand::CompleteStage {
            district_id: "k8s-campaign".into(),
            stage_id: "k8s-11".into(),
            building_id: Some("bldg-11".into()),
            base_credits: 100,
            used_bonus_words: vec![],
            bare_hand: true,
        });
        assert_eq!(r3.events[0].payload["masterEligible"], json!(true));
        assert_eq!(r3.state.compute_credits, 344);
    }

    #[test]
    fn triple_lock_never_leaks_partial_correctness() {
        let s = PlayerState::starter("ellrin");
        let p = |f: &str, r: &str, t: &str| TripleLockPair { from: f.into(), rel: r.into(), to: t.into() };
        let expected = vec![p("Pod", "selected_by", "Service"), p("Service", "updates", "Endpoints"), p("CoreDNS", "resolves", "Service")];
        let partial = vec![p("Pod", "selected_by", "Service"), p("Service", "updates", "Endpoints"), p("CoreDNS", "wrong", "Pod")];

        let fail = apply_command(&s, GameCommand::SubmitTripleLock { pairs: partial, expected: expected.clone() });
        assert!(fail.ok);
        assert_eq!(fail.events[0].payload["locked"], json!(false));
        assert!(fail.events[0].payload.get("correctCount").is_none());
        assert_eq!(fail.state.compute_credits, s.compute_credits);

        let pass = apply_command(&s, GameCommand::SubmitTripleLock { pairs: expected.clone(), expected });
        assert_eq!(pass.events[0].payload["locked"], json!(true));
        assert_eq!(pass.state.compute_credits, s.compute_credits + 90);
    }

    #[test]
    fn fuzz_1000_command_sequences_preserve_numerical_invariants() {
        let mut s = PlayerState::starter("ellrin");
        let modes = [FocusMode::Deep, FocusMode::Standard, FocusMode::Minimal];
        for i in 0u64..1000 {
            let cmd = match i % 6 {
                0 => GameCommand::SetFocusMode { mode: modes[(i as usize) % 3] },
                1 => GameCommand::CompleteStage {
                    district_id: "k8s-campaign".into(),
                    stage_id: format!("st-{}", i % 14),
                    building_id: Some(format!("bldg-{}", i % 14)),
                    base_credits: (i % 200) + 10,
                    used_bonus_words: vec!["pod".into()],
                    bare_hand: i % 2 == 0,
                },
                2 => GameCommand::AnswerQuiz {
                    district_id: "k8s-campaign".into(),
                    quiz_id: format!("q-{}", i % 20),
                    correct: i % 3 != 0,
                    term_ids: vec!["pod".into()],
                    upstream_terms: vec!["container".into()],
                },
                3 => GameCommand::ResolveAlertBounty {
                    district_id: "k8s-campaign".into(),
                    term_id: "container".into(),
                    kb_node_id: None,
                    remembered: i % 2 == 0,
                },
                4 => GameCommand::AdvancePhase { phase: None },
                _ => GameCommand::UnlockManualPage { page_id: format!("p-{}", i % 12) },
            };
            let res = apply_command(&s, cmd);
            assert!(res.ok);
            assert!(res.state.revision > s.revision);
            assert!(res.state.validate_invariants().is_ok());
            assert!(res.state.focus_dice.high_slots_left <= 2);
            assert!(res.state.focus_dice.low_slots_left <= 2);
            s = res.state;
        }
    }
}
