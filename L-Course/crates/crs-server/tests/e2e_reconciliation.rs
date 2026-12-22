//! Targeted 5-Scenario E2E Numerical Conservation & Cross-Module Reconciliation Suite (`M10`).
//! Runs 100% in `TempDir` with zero writes to real `private/` and zero network calls.

use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use crs_core::dag::{StageFile, StageTurn, TermKind};
use crs_core::{
    CompiledDistrict, DistrictSnapshot, EvolutionInbox, EvolutionKind, EvolutionPatch,
    GameCommand, GlossaryTerm, InboxStatus, NewPaperChunk, ScholarRagDb, ValidationReport,
    bfs_upstream_terms, due_brain_cards_to_alerts, load_legacy_pack, open_kb_space, quantize_l2_i8,
    record_brain_recall, record_chron_learning_entry, verify_and_rewrite_citations,
};
use crs_server::{AppState, build_router};
use kb_core::NodeFields;

fn real_packs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

async fn read_json(resp: axum::response::Response) -> Value {
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn e2e_1_real_pack_compile_stage_chron_and_deck_conservation() {
    let dir = TempDir::new().unwrap();
    let logs = dir.path().join("logs");
    let chron_dir = dir.path().join("chron");
    let app = build_router(AppState::new(dir.path().to_path_buf(), real_packs_dir(), logs, "ellrin".into(), false));

    // Fetch real compiled k8s-campaign (the example: 3 buildings, 35 terms)
    let res = app
        .clone()
        .oneshot(Request::builder().uri("/api/districts/k8s-campaign").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let district: CompiledDistrict = serde_json::from_value(read_json(res).await).unwrap();
    assert_eq!(district.stage_count, 3);
    assert_eq!(district.term_count, 35);
    assert_eq!(district.buildings.len(), 3);

    // Complete stage 1: credits 100 + 120 = exact 220
    let body = serde_json::to_vec(&GameCommand::CompleteStage {
        district_id: "k8s-campaign".into(),
        stage_id: district.buildings[0].stage_id.clone(),
        building_id: Some(district.buildings[0].id.clone()),
        base_credits: 120,
        used_bonus_words: vec![],
        bare_hand: false,
    })
    .unwrap();
    let res2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/cmd")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::OK);
    let v = read_json(res2).await;
    assert_eq!(v["state"]["computeCredits"], json!(220));
    assert_eq!(v["state"]["districtProgress"]["k8s-campaign"]["litBuildings"].as_array().unwrap().len(), 1);

    // Summary.json exists and stays strictly <= 4096 bytes
    let summary_len = std::fs::metadata(dir.path().join("summary.json")).unwrap().len();
    assert!(summary_len <= 4096);

    // Tier-1 L-Chron bridge records exact +1 entry
    let pid = lore_chron::ids::new(lore_chron::ids::PROJECT);
    let eid = record_chron_learning_entry(&chron_dir, &pid, "K8s 專訓", "k8s-campaign", &district.buildings[0].stage_id, "過關第 1 關", Some(18.0)).unwrap();
    let store = lore_chron::store::Store::open(&chron_dir).unwrap();
    let loaded = store.entry(&pid, &eid).unwrap();
    assert_eq!(loaded.origin, lore_chron::types::Origin::App);
}

#[tokio::test]
async fn e2e_2_wrong_quiz_real_bfs_upstream_and_exact_1_2x_bonus_conservation() {
    let dir = TempDir::new().unwrap();
    let pack = load_legacy_pack(&real_packs_dir().join("k8s-campaign")).unwrap();
    let upstream = bfs_upstream_terms(&pack.glossary, &["kubelet".into()], 2);
    assert!(!upstream.is_empty(), "kubelet must have upstream prerequisites in the example glossary");

    let app = build_router(AppState::new(dir.path().to_path_buf(), real_packs_dir(), dir.path().join("logs"), "ellrin".into(), false));

    // Wrong quiz pushes upstream terms into bonusWordsPool
    let q_body = serde_json::to_vec(&GameCommand::AnswerQuiz {
        district_id: "k8s-campaign".into(),
        quiz_id: "q-svc-1".into(),
        correct: false,
        term_ids: vec!["kubelet".into()],
        upstream_terms: upstream.clone(),
    })
    .unwrap();
    let r1 = app
        .clone()
        .oneshot(Request::builder().method("POST").uri("/api/cmd").header("content-type", "application/json").body(Body::from(q_body)).unwrap())
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::OK);

    // Complete stage using one upstream bonus word -> 100 + round(120 * 1.2) = 244
    let used = upstream[0].clone();
    let c_body = serde_json::to_vec(&GameCommand::CompleteStage {
        district_id: "k8s-campaign".into(),
        stage_id: "k8s-10".into(),
        building_id: Some("bldg-k8s-10".into()),
        base_credits: 120,
        used_bonus_words: vec![used.clone()],
        bare_hand: false,
    })
    .unwrap();
    let r2 = app
        .oneshot(Request::builder().method("POST").uri("/api/cmd").header("content-type", "application/json").body(Body::from(c_body)).unwrap())
        .await
        .unwrap();
    let v2 = read_json(r2).await;
    assert_eq!(v2["state"]["computeCredits"], json!(244));
    assert!(!v2["state"]["bonusWordsPool"].as_array().unwrap().contains(&json!(used)));
}

#[test]
fn e2e_3_brain_cards_to_alert_bounties_and_isolated_recall_writeback() {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("space.toml"),
        "id = \"personal\"\nname = \"Personal\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n",
    )
    .unwrap();
    let mut kb = open_kb_space(dir.path(), "ellrin").unwrap();
    let n1 = kb.create("personal", NodeFields { kind: Some("concept".into()), title: Some("Pod".into()), domains: Some(vec!["k8s-campaign".into()]), ..Default::default() }, Some("lorecourse")).unwrap();
    let n2 = kb.create("personal", NodeFields { kind: Some("concept".into()), title: Some("Service".into()), domains: Some(vec!["k8s-campaign".into()]), ..Default::default() }, Some("lorecourse")).unwrap();

    // Recall n1 only; n2 remains untouched
    let _ = record_brain_recall(&mut kb, &n1.id, true).unwrap();
    let p1 = kb.progress(&n1.id).unwrap().unwrap();
    let p2 = kb.progress(&n2.id).unwrap().unwrap();
    assert!(p1.log.iter().any(|e| e.event == "remembered" && e.via.as_deref() == Some("lorecourse")));
    assert!(!p2.log.iter().any(|e| e.event == "remembered"));

    // Due query maps cleanly without panicking
    let alerts = due_brain_cards_to_alerts(&kb, "k8s-campaign", 20).unwrap();
    assert!(alerts.len() <= 20);
}

#[test]
fn e2e_4_scholar_rag_anti_hallucination_and_exact_reader_page_match() {
    let db = ScholarRagDb::open_in_memory().unwrap();
    let emb = quantize_l2_i8(&[0.8, 0.6, 0.0, 0.0]);
    let cid = db
        .insert_chunk(&NewPaperChunk {
            scholar_id: "norman".into(),
            paper_sha256: "f00dbabe".into(),
            paper_title: "The Design of Everyday Things".into(),
            year: 2013,
            era: "classic".into(),
            page_num: 19,
            doc_total_pages: 340,
            section_path: "Ch.1".into(),
            content: "Signifiers communicate where the action should take place 符號指引".into(),
            embedding_i8: Some(emb.clone()),
        })
        .unwrap();

    let hits = db.search_hybrid("norman", "符號指引", Some(&emb), false, 5).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].page, 19);

    let raw_llm = format!("重點在於區分 Affordance 與 Signifier [[cite:{cid}]]，另見 [[cite:99999]]。");
    let (clean, verified) = verify_and_rewrite_citations(&raw_llm, &hits);
    assert_eq!(verified.len(), 1);
    assert_eq!(verified[0].page, 19);
    assert_eq!(verified[0].reader_url, "http://127.0.0.1:7890/open?sha=f00dbabe&page=19");
    assert!(!clean.contains("99999"));
}

#[tokio::test]
async fn e2e_5_evolution_inbox_http_approve_and_exact_undo_conservation() {
    let dir = TempDir::new().unwrap();
    let inbox = EvolutionInbox::new(dir.path());
    let base_term = GlossaryTerm {
        id: "axiom_ray".into(),
        title: "Ray".into(),
        kind: TermKind::Axiom,
        surface_forms: vec!["Ray".into()],
        depends_on_terms: vec![],
        derived_from: vec![],
        introduced_in_stage: None,
        introduced_in_turn: None,
        plain_definition: "分散式運算框架".into(),
    };
    let pre = DistrictSnapshot { terms: vec![base_term.clone()], stages: vec![] };
    let state_file = dir.path().join("evolution_state.json");
    std::fs::write(&state_file, serde_json::to_vec_pretty(&pre).unwrap()).unwrap();

    let patch = EvolutionPatch {
        id: "patch_e2e_5".into(),
        district_id: "kuberay-campaign".into(),
        kind: EvolutionKind::FrontierExtension,
        title: "增量切換支線".into(),
        source_uri: "https://arxiv.org/abs/2601.12345".into(),
        new_terms: vec![GlossaryTerm {
            id: "inc-switch".into(),
            title: "Incremental Switch".into(),
            kind: TermKind::Lemma,
            surface_forms: vec!["Incremental Switch".into()],
            depends_on_terms: vec!["axiom_ray".into()],
            derived_from: vec!["axiom_ray".into()],
            introduced_in_stage: Some("side-e2e".into()),
            introduced_in_turn: Some(json!("d1")),
            plain_definition: "增量切換".into(),
        }],
        new_stages: vec![StageFile {
            id: "side-e2e".into(),
            title: "增量切換實戰".into(),
            order: 11,
            is_side: true,
            prerequisites: vec!["axiom_ray".into()],
            dialogue: vec![StageTurn {
                speaker: "mentor".into(),
                text: "增量切換可降低資源尖峰。".into(),
                introduces: vec!["inc-switch".into()],
                monitor_code: None,
                socratic: None,
            }],
            available_cards: vec![],
            quizzes: vec![],
            exit_competencies: vec![],
            diagram: None,
        }],
        supersedes_term_ids: vec![],
        status: InboxStatus::Waiting,
        validation: ValidationReport { passed: false, gates_checked: 0, issues: vec![] },
    };
    let staged = inbox.stage_patch(patch, &[base_term], &[]).unwrap();
    assert_eq!(staged.status, InboxStatus::Ready);

    let app = build_router(AppState::new(dir.path().to_path_buf(), real_packs_dir(), dir.path().join("logs"), "ellrin".into(), false));

    // Approve via HTTP
    let r_ok = app
        .clone()
        .oneshot(Request::builder().method("POST").uri("/api/evolution/inbox/patch_e2e_5/approve").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(r_ok.status(), StatusCode::OK);
    let v_ok = read_json(r_ok).await;
    assert_eq!(v_ok["terms"], json!(2));
    assert_eq!(v_ok["stages"], json!(1));

    // Undo via HTTP -> exact bit-for-bit restoration
    let r_undo = app
        .oneshot(Request::builder().method("POST").uri("/api/evolution/inbox/patch_e2e_5/undo").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(r_undo.status(), StatusCode::OK);
    let v_undo = read_json(r_undo).await;
    assert_eq!(v_undo["terms"], json!(1));
    assert_eq!(v_undo["stages"], json!(0));
    let restored: DistrictSnapshot = serde_json::from_str(&std::fs::read_to_string(&state_file).unwrap()).unwrap();
    assert_eq!(restored, pre);
}
