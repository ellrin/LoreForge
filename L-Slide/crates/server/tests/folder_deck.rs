//! End-to-end tests for layout-driven media-folder deck generation:
//! - Arrangement catalog fallback (`01-title-only` .. `09-three-cards`)
//! - Media folder scanning (`source::from_folder`) preserving animated GIFs verbatim
//! - Layout-driven planner prompt & anti-wall-of-text checks (`plan::folder_prompt`, `check_folder_plan`)
//! - Layout-driven builder (`build::build`) with optional takeaway space reclamation,
//!   aspect-ratio-preserving GIF placement, and PPTX `image/gif` export
//! - Echo→Slide folder dispatch (`POST /api/decks/from-folder`) in both `review` and `direct` modes.

#[path = "../../../../commons/crates/lore-ooxml/tests/common/mod.rs"]
mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use lore_llm::MockProvider;
use lore_llm::router::MockFactory;
use serde_json::{Value, json};
use tower::ServiceExt;

const STYLE: &str = r#"
[pack]
id = "test"
name = "Test"
slide_cx = 9144000
slide_cy = 5143500
[tags.title]
font = "Calibri"
size = 24.0
bold = true
[tags.body]
font = "Calibri"
size = 14.0
[palette.colors]
black = "000000"
white = "FFFFFF"
accent = "2F6DB0"
[emphasis.key]
color = "2F6DB0"
bold = true
[ghost]
picture_alpha = 0.2
line_alpha = 0.2
text_color = "A6A6A6"
"#;

/// Synthetic valid multi-frame GIF89a with arbitrary logical dimensions `(w, h)`.
fn sample_gif(w: u16, h: u16) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"GIF89a");
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    // Global color table flag (2 colors), background 0, aspect 0
    b.extend_from_slice(&[0x80, 0x00, 0x00]);
    // 2 RGB palette entries: dark slate & bright cyan
    b.extend_from_slice(&[0x10, 0x18, 0x24, 0x38, 0xBD, 0xF8]);
    // NETSCAPE2.0 looping application extension (marks animated GIF)
    b.extend_from_slice(&[0x21, 0xFF, 0x0B]);
    b.extend_from_slice(b"NETSCAPE2.0");
    b.extend_from_slice(&[0x03, 0x01, 0x00, 0x00, 0x00]);
    // Graphic control extension + 1x1 image descriptor frame 1
    b.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 0x0A, 0x00, 0x00, 0x00]);
    b.extend_from_slice(&[0x2C, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
    b.extend_from_slice(&[0x02, 0x02, 0x4C, 0x01, 0x00]);
    // Frame 2
    b.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 0x0A, 0x00, 0x00, 0x00]);
    b.extend_from_slice(&[0x2C, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
    b.extend_from_slice(&[0x02, 0x02, 0x44, 0x01, 0x00]);
    // Trailer
    b.push(0x3B);
    b
}

/// Minimal valid PNG header + IHDR + IEND for dimension parsing.
fn sample_png(w: u32, h: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend_from_slice(&13u32.to_be_bytes());
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 2, 0, 0, 0]);
    b.extend_from_slice(&[0, 0, 0, 0]); // CRC placeholder (png_size reads IHDR bytes 16..24)
    b.extend_from_slice(&0u32.to_be_bytes());
    b.extend_from_slice(b"IEND");
    b.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);
    b
}

fn setup(llm_replies: Vec<String>) -> (tempfile::TempDir, sc_server::Shared, axum::Router) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("styles/test")).unwrap();
    std::fs::write(dir.path().join("styles/test/style.toml"), STYLE).unwrap();
    std::fs::write(dir.path().join("styles/test/template.pptx"), common::synthetic_deck()).unwrap();
    let ws = sc_core::Workspace::new(dir.path(), None);
    let web = sc_server::repo_dir().join("web");
    let state = sc_server::state(ws, web);
    if !llm_replies.is_empty() {
        let mock: Arc<dyn lore_llm::LlmProvider> = Arc::new(MockProvider::new(llm_replies).named("mock:claude"));
        let factory = MockFactory::default()
            .with("claude:opus", mock.clone())
            .with("claude:sonnet", mock.clone())
            .with("claude:selected", mock);
        let _ = state.llm.set(sc_server::llm::Llm::with_factory(state.home.clone(), factory));
    } else {
        let _ = state.llm.set(sc_server::llm::Llm::none(state.home.clone()));
    }
    let app = sc_server::router_isolated(state.clone());
    (dir, state, app)
}

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = if let Some(b) = body {
        req = req.header("content-type", "application/json");
        Body::from(serde_json::to_vec(&b).unwrap())
    } else {
        Body::empty()
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let st = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (st, v)
}

async fn wait_state(app: &axum::Router, jid: &str, want: &[&str]) -> Value {
    for _ in 0..120 {
        let (st, v) = call(app, "GET", &format!("/api/todeck/jobs/{jid}"), None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let state = v["state"].as_str().unwrap_or("");
        if want.contains(&state) {
            return v;
        }
        if state == "failed" {
            panic!("job failed unexpectedly: {v}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for job {jid} to reach {want:?}");
}

#[test]
fn arrangement_catalog_loads_all_nine_with_builtin_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = sc_core::Workspace::new(tmp.path(), None);
    let all = sc_server::todeck::all_arrangements(&ws);
    let ids: Vec<&str> = all.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "01-title-only",
            "02-title-text",
            "03-image-text",
            "04-hero-media",
            "05-wide-media-text",
            "06-text-wide-media",
            "07-three-tier",
            "08-section-divider",
            "09-three-cards",
        ]
    );
    let by_id = |id: &str| all.iter().find(|a| a.id == id).unwrap();
    assert_eq!(by_id("04-hero-media").name, "置中主圖");
    assert_eq!(by_id("05-wide-media-text").name, "左大圖右解說");
    assert_eq!(by_id("06-text-wide-media").name, "左解說右大圖");
    assert_eq!(by_id("07-three-tier").name, "上中下三階段");
    assert_eq!(by_id("08-section-divider").name, "章節分隔");
    assert_eq!(by_id("09-three-cards").name, "三重點卡片");

    // Workspace override takes precedence over built-in template of the same ID.
    ws.save_arrangement(&json!({
        "id": "04-hero-media",
        "name": "自訂置中主圖",
        "class": "presentation",
        "blocks": [{ "role": "title", "rect": [0.04, 0.08, 0.92, 0.08] }, { "role": "image", "rect": [0.08, 0.2, 0.84, 0.72] }]
    }))
    .unwrap();
    let overridden = sc_server::todeck::all_arrangements(&ws);
    assert_eq!(overridden.iter().find(|a| a.id == "04-hero-media").unwrap().name, "自訂置中主圖");
}

#[test]
fn folder_source_preserves_gif_bytes_dimensions_and_context_files() {
    let dir = tempfile::tempdir().unwrap();
    let gif_bytes = sample_gif(1280, 720);
    let png_bytes = sample_png(800, 450);
    std::fs::write(dir.path().join("01-l-shelf-hero.gif"), &gif_bytes).unwrap();
    std::fs::write(dir.path().join("02-architecture.png"), &png_bytes).unwrap();
    std::fs::write(dir.path().join(".hidden.gif"), &gif_bytes).unwrap();
    std::fs::write(dir.path().join("brief.md"), "# LoreForge 生態系\n\n本地優先的個人研究與創作工作台。").unwrap();
    std::fs::write(dir.path().join("outline-draft.json"), r#"{"notes": "重點展示動態 GIF"}"#).unwrap();

    assert!(sc_server::todeck::is_media_folder(dir.path()));
    let m = sc_server::todeck::from_folder(dir.path(), Some("強調 16:9 乾淨留白與動態展示")).unwrap();
    assert!(m.folder);
    assert_eq!(m.title, "LoreForge 生態系");
    assert!(m.abstract_text.contains("乾淨留白"));
    assert_eq!(m.sections.len(), 2, "brief.md and outline-draft.json read: {:?}", m.sections);
    assert_eq!(m.figures.len(), 2, "hidden .gif must be skipped");
    assert_eq!(m.figures[0].id, "01-l-shelf-hero");
    let g = m.figures[0].image.as_ref().unwrap();
    assert_eq!(g.ext, "gif", "animated GIF MUST keep .gif extension");
    assert_eq!((g.w, g.h), (1280, 720));
    assert_eq!(g.bytes, gif_bytes, "GIF bytes must never be transcoded");

    assert_eq!(m.figures[1].id, "02-architecture");
    let p = m.figures[1].image.as_ref().unwrap();
    assert_eq!(p.ext, "png");
    assert_eq!((p.w, p.h), (800, 450));
}

#[test]
fn folder_prompt_and_anti_wall_of_text_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = sc_core::Workspace::new(tmp.path(), None);
    let arrs = sc_server::todeck::all_arrangements(&ws);
    let ids: Vec<String> = arrs.iter().map(|a| a.id.clone()).collect();
    let m = sc_server::todeck::Material {
        title: "LoreForge".into(),
        folder: true,
        figures: vec![sc_server::todeck::Fig {
            id: "01-hero".into(),
            caption: "01-hero.gif — hero (GIF, 1280×720)".into(),
            image: Some(sc_server::todeck::Img { bytes: sample_gif(1280, 720), file: String::new(), ext: "gif".into(), w: 1280, h: 720 }),
            ..Default::default()
        }],
        ..Default::default()
    };
    let (sys, user) = sc_server::todeck::folder_prompt(&m, &arrs, "standard", Some(12), "zh", &["重點介紹本地優先架構".into()]);
    assert!(sys.contains("04-hero-media") && sys.contains("置中主圖"));
    assert!(sys.contains("05-wide-media-text") && sys.contains("09-three-cards"));
    assert!(sys.contains("ONE VISUAL FOCAL POINT") && sys.contains("NEVER pack 150–300 words"));
    assert!(user.contains("01-hero") && user.contains("重點介紹本地優先架構") && user.contains("12 slides"));

    // Plan with violations: bad layout, missing focal, 4 bullets, 3 consecutive identical layouts.
    let bad_plan = sc_server::todeck::Plan {
        slides: vec![
            sc_server::todeck::PlanSlide { role: "cover".into(), title: "LoreForge".into(), ..Default::default() },
            sc_server::todeck::PlanSlide {
                role: "hero".into(),
                title: "第一頁".into(),
                layout: "99-invented".into(),
                focal: "".into(),
                bullets: vec!["一".into(), "二".into(), "三".into(), "四".into()],
                ..Default::default()
            },
            sc_server::todeck::PlanSlide { role: "showcase".into(), title: "第二頁".into(), layout: "04-hero-media".into(), focal: "圖".into(), ..Default::default() },
            sc_server::todeck::PlanSlide { role: "showcase".into(), title: "第三頁".into(), layout: "04-hero-media".into(), focal: "圖".into(), ..Default::default() },
            sc_server::todeck::PlanSlide { role: "showcase".into(), title: "第四頁".into(), layout: "04-hero-media".into(), focal: "圖".into(), ..Default::default() },
            sc_server::todeck::PlanSlide { role: "thanks".into(), title: "Thanks".into(), ..Default::default() },
        ],
        ..Default::default()
    };
    let errs = sc_server::todeck::check_folder_plan(&bad_plan, &ids, (5, 7));
    assert!(errs.iter().any(|e| e.contains("unknown layout")), "{errs:?}");
    assert!(errs.iter().any(|e| e.contains("missing `focal`")), "{errs:?}");
    assert!(errs.iter().any(|e| e.contains("4 bullets")), "{errs:?}");
    assert!(errs.iter().any(|e| e.contains("3 times in a row")), "{errs:?}");
}

#[test]
fn layout_driven_build_reclaims_empty_takeaway_and_preserves_gif_in_pptx() {
    let (tmp, state, _app) = setup(vec![]);
    let gif_bytes = sample_gif(1280, 720);
    let m = sc_server::todeck::Material {
        title: "LoreForge 發表".into(),
        slug: "loreforge-demo".into(),
        folder: true,
        figures: vec![sc_server::todeck::Fig {
            id: "hero_gif".into(),
            caption: "hero.gif (GIF, 1280×720)".into(),
            image: Some(sc_server::todeck::Img { bytes: gif_bytes.clone(), file: String::new(), ext: "gif".into(), w: 1280, h: 720 }),
            ..Default::default()
        }],
        ..Default::default()
    };
    let plan = sc_server::todeck::Plan {
        keywords: vec!["LoreForge".into()],
        slides: vec![
            sc_server::todeck::PlanSlide { role: "cover".into(), title: "LoreForge".into(), caption: "本地優先個人工作台".into(), ..Default::default() },
            sc_server::todeck::PlanSlide { role: "divider".into(), title: "第一章：核心體驗".into(), layout: "08-section-divider".into(), focal: "章節轉換".into(), caption: "從視覺出發的簡報引擎".into(), ..Default::default() },
            sc_server::todeck::PlanSlide { role: "hero".into(), title: "有結論的置中主圖".into(), layout: "04-hero-media".into(), focal: "動態 GIF 展示".into(), figure: "hero_gif".into(), takeaway: "一行結論帶出核心價值".into(), ..Default::default() },
            sc_server::todeck::PlanSlide { role: "hero".into(), title: "無結論的置中主圖".into(), layout: "04-hero-media".into(), focal: "全幅動態展示".into(), figure: "hero_gif".into(), takeaway: "".into(), ..Default::default() },
            sc_server::todeck::PlanSlide { role: "showcase".into(), title: "左大圖右解說".into(), layout: "05-wide-media-text".into(), focal: "左側動畫".into(), figure: "hero_gif".into(), bullets: vec!["保留完整 GIF 動態".into(), "零裁切等比縮放".into()], takeaway: "".into(), ..Default::default() },
            sc_server::todeck::PlanSlide { role: "showcase".into(), title: "左解說右大圖".into(), layout: "06-text-wide-media".into(), focal: "右側動畫".into(), figure: "hero_gif".into(), bullets: vec!["鏡像節奏切換".into(), "視覺不單調".into()], takeaway: "左右交替提升專注度".into(), ..Default::default() },
            sc_server::todeck::PlanSlide { role: "showcase".into(), title: "上中下三階段".into(), layout: "07-three-tier".into(), focal: "三段式結構".into(), figure: "hero_gif".into(), bullets: vec!["上方呈現主圖".into(), "中段精簡三重點".into()], takeaway: "".into(), ..Default::default() },
            sc_server::todeck::PlanSlide {
                role: "cards".into(),
                title: "三大設計原則".into(),
                layout: "09-three-cards".into(),
                focal: "三張卡片".into(),
                cards: vec![
                    vec!["零文字牆".into(), "每頁最多三條精簡重點".into()],
                    vec!["原生動畫".into(), "直接內嵌原始 GIF 檔".into()],
                    vec!["可選結論".into(), "留空即自動收回空間".into()],
                ],
                takeaway: "".into(),
                ..Default::default()
            },
            sc_server::todeck::PlanSlide { role: "thanks".into(), title: "Thanks".into(), ..Default::default() },
        ],
        ..Default::default()
    };

    let name = state.ws.new_deck("loreforge-demo", "test").unwrap();
    let mut sess = state.ws.open(&name).unwrap();
    let st = state.ws.style("test").unwrap();
    let mut deck = sess.editor.deck.clone();
    let deck_dir = sess.dir.clone();
    let built = {
        let mut uid = || deck.new_uid();
        let mut prog = |_, _| {};
        sc_server::todeck::build(
            &plan,
            &m,
            sc_server::todeck::BuildInput {
                ws: &state.ws,
                st: &st,
                source: &sess.source,
                deck_dir: &deck_dir,
                pandoc: &state.pandoc,
                macros: Default::default(),
                lang: "zh",
                parts: None,
                presenter: None,
                supervisor: None,
                next_uid: &mut uid,
                progress: &mut prog,
            },
        )
        .unwrap()
    };
    assert_eq!(built.slides.len(), 9);

    // Slide 3 (idx 2): 04-hero-media WITH takeaway
    let s_with_tk = &built.slides[2];
    assert_eq!(s_with_tk.arrangement.as_deref(), Some("04-hero-media"));
    assert!(s_with_tk.objects.iter().any(|o| o.slot.as_deref() == Some("takeaway-1")));
    let pic_with_tk = s_with_tk.objects.iter().find(|o| matches!(o.kind, lore_canvas::Kind::Picture(_))).unwrap();

    // Slide 4 (idx 3): 04-hero-media WITHOUT takeaway -> NO takeaway object AND larger image frame!
    let s_no_tk = &built.slides[3];
    assert_eq!(s_no_tk.arrangement.as_deref(), Some("04-hero-media"));
    assert!(!s_no_tk.objects.iter().any(|o| o.slot.as_deref() == Some("takeaway-1")), "empty takeaway must NOT draw a bar");
    let pic_no_tk = s_no_tk.objects.iter().find(|o| matches!(o.kind, lore_canvas::Kind::Picture(_))).unwrap();
    assert!(pic_no_tk.frame.h > pic_with_tk.frame.h, "omitting takeaway must reclaim vertical space for hero media: {} vs {}", pic_no_tk.frame.h, pic_with_tk.frame.h);

    // Aspect ratio preserved (1280:720 = 16:9) with zero crop, and raw GIF asset stored as `.gif`!
    let ratio = pic_no_tk.frame.w as f64 / pic_no_tk.frame.h as f64;
    assert!((ratio - 16.0 / 9.0).abs() < 0.02, "expected 16:9 ratio, got {ratio}");
    if let lore_canvas::Kind::Picture(p) = &pic_no_tk.kind {
        assert!(p.asset.ends_with(".gif"), "expected .gif asset, got {}", p.asset);
        assert_eq!((p.crop.l, p.crop.t, p.crop.r, p.crop.b), (0.0, 0.0, 0.0, 0.0));
        let rel = p.asset.strip_prefix("file:").unwrap();
        assert_eq!(std::fs::read(deck_dir.join(rel)).unwrap(), gif_bytes);
    } else {
        panic!("expected picture object");
    }

    // Slide 5 & 6: mirrored left/right image positions!
    let p5 = built.slides[4].objects.iter().find(|o| matches!(o.kind, lore_canvas::Kind::Picture(_))).unwrap();
    let p6 = built.slides[5].objects.iter().find(|o| matches!(o.kind, lore_canvas::Kind::Picture(_))).unwrap();
    assert!(p5.frame.x < p6.frame.x, "05-wide-media-text image must be left of 06-text-wide-media image");

    // Slide 8 (idx 7): 09-three-cards has 3 card backgrounds + 3 accent bars + 3 text boxes = 9 card objects
    let card_bgs = built.slides[7].objects.iter().filter(|o| o.name.starts_with("card-bg-")).count();
    assert_eq!(card_bgs, 3);

    // Export to PPTX and verify `image/gif` + raw GIF bytes inside the zip!
    let mut ops: Vec<lore_canvas::Op> = sess.editor.deck.slides.iter().map(|s| lore_canvas::Op::DeleteSlide { slide: s.uid.clone() }).collect();
    for (i, sl) in built.slides.into_iter().enumerate() {
        ops.push(lore_canvas::Op::InsertSlide { index: i, slide: sl });
    }
    sess.editor.apply(ops, "test").unwrap();
    sess.save().unwrap();
    let pptx = sess.export_pptx().unwrap();
    let pptx_bytes = std::fs::read(&pptx).unwrap();
    let pkg = lore_ooxml::package::Package::from_bytes(&pptx_bytes).unwrap();
    let ct = std::str::from_utf8(pkg.get("[Content_Types].xml").unwrap()).unwrap();
    assert!(ct.contains("image/gif"), "PPTX must register image/gif content type");
    let has_gif = pkg.names().into_iter().any(|n| n.starts_with("ppt/media/") && n.ends_with(".gif") && pkg.get(&n) == Some(gif_bytes.as_slice()));
    assert!(has_gif, "PPTX must contain original animated GIF bytes under ppt/media/*.gif");
    drop(tmp);
}

#[tokio::test]
async fn echofocus_media_folder_review_and_direct_modes() {
    let shelf = tempfile::tempdir().unwrap();
    let media_dir = shelf.path().join("LoreForge-Presentation");
    std::fs::create_dir_all(&media_dir).unwrap();
    let gif_bytes = sample_gif(1280, 720);
    std::fs::write(media_dir.join("01-demo.gif"), &gif_bytes).unwrap();
    std::fs::write(media_dir.join("brief.md"), "# LoreForge 介紹\n本地優先工作台。").unwrap();

    // 1. Interactive `review` mode via mock LLM: check `arrangements`, `layout`, `takeaway`, GIF thumbnail, and edited layout submission.
    let mock_plan = json!({
        "keywords": ["LoreForge", "Local-First"],
        "slides": [
            { "role": "cover", "title": "LoreForge 生態系", "focal": "產品定位", "layout": "", "caption": "本地優先個人研究工作台", "bullets": [], "notes": "開場介紹。" },
            { "role": "hero", "title": "動態展示", "focal": "GIF 主視覺", "layout": "04-hero-media", "figure": "01-demo", "bullets": ["原生保留動畫", "高留白設計"], "takeaway": "原本的底部結論", "notes": "展示動態 GIF 效果。" },
            { "role": "cards", "title": "三大亮點", "focal": "三張重點卡", "layout": "09-three-cards", "bullets": [], "cards": [["本地優先", "資料完全掌控"], ["視覺驅動", "九種 16:9 版型"], ["人機協作", "微調或全自動"]], "takeaway": "", "notes": "總結三個亮點。" },
            { "role": "thanks", "title": "Thanks", "focal": "結尾", "layout": "", "bullets": [], "notes": "謝謝聆聽。" }
        ]
    })
    .to_string();
    let (_dir, _state, app) = setup(vec![mock_plan]);

    let (st, created) = call(
        &app,
        "POST",
        "/api/decks/from-folder",
        Some(json!({
            "folder_path": media_dir,
            "brief": "做一份簡短精美的 LoreForge 介紹",
            "slide_count": 4,
            "todeck_mode": "review",
            "style": "test"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    assert_eq!(created["action"], "todeck_job");
    let jid = created["job"].as_str().unwrap().to_string();
    assert_eq!(created["url"], format!("lore-sc://job/{jid}"));

    let review_snap = wait_state(&app, &jid, &["review"]).await;
    let arrs = review_snap["review"]["arrangements"].as_array().unwrap();
    assert!(arrs.len() >= 9, "expected all 9 arrangements in review view: {arrs:?}");
    assert!(arrs.iter().any(|a| a["id"] == "04-hero-media" && a["name"] == "置中主圖"));

    let outline = review_snap["review"]["outline"].as_array().unwrap();
    assert_eq!(outline.len(), 4);
    assert_eq!(outline[1]["layout"], "04-hero-media");
    assert_eq!(outline[1]["takeaway"], "原本的底部結論");
    assert_eq!(outline[1]["focal"], "GIF 主視覺");

    // Verify GIF thumbnail endpoint serves image/gif with exact raw bytes.
    let thumb_url = review_snap["review"]["figures"][0]["thumb"].as_str().unwrap();
    assert!(thumb_url.ends_with(".gif"), "{thumb_url}");
    let res = app.clone().oneshot(Request::builder().uri(thumb_url).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers().get("content-type").unwrap(), "image/gif");
    let body_bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body_bytes.as_ref(), gif_bytes.as_slice());

    // Submit review changing slide 2's layout to `06-text-wide-media` and clearing `takeaway` to `""`.
    let mut edited_outline = outline.clone();
    edited_outline[1]["layout"] = json!("06-text-wide-media");
    edited_outline[1]["takeaway"] = json!("");
    let (st, _) = call(
        &app,
        "POST",
        &format!("/api/todeck/jobs/{jid}/review"),
        Some(json!({ "outline": edited_outline })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let done_snap = wait_state(&app, &jid, &["done"]).await;
    let deck_name = done_snap["deck"].as_str().unwrap();
    let (st, deck_json) = call(&app, "GET", &format!("/api/decks/{deck_name}"), None).await;
    assert_eq!(st, StatusCode::OK);
    let slide2 = &deck_json["deck"]["slides"][1];
    assert_eq!(slide2["arrangement"], "06-text-wide-media");
    let objs2 = slide2["objects"].as_array().unwrap();
    assert!(!objs2.iter().any(|o| o["slot"] == "takeaway-1"), "cleared takeaway must not render");
    assert!(objs2.iter().any(|o| o["type"] == "picture" && o["asset"].as_str().is_some_and(|a| a.ends_with(".gif"))), "GIF asset must be preserved: {objs2:?}");

    // 2. Full-auto `direct` mode with deterministic `plan` override (0 LLM calls!).
    let (_dir2, _state2, app2) = setup(vec![]); // Llm::none — proves 0 LLM calls!
    let direct_plan = json!({
        "keywords": ["Direct"],
        "slides": [
            { "role": "cover", "title": "Direct Deck", "caption": "零模型呼叫直接組裝", "bullets": [] },
            { "role": "hero", "title": "全幅動畫", "focal": "GIF", "layout": "04-hero-media", "figure": "01-demo", "bullets": [], "takeaway": "" },
            { "role": "thanks", "title": "Thanks", "bullets": [] }
        ]
    });
    let (st, direct_job) = call(
        &app2,
        "POST",
        "/api/decks/from-folder",
        Some(json!({
            "folder_path": media_dir,
            "name": "Direct-Deck",
            "todeck_mode": "direct",
            "plan": direct_plan,
            "style": "test"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{direct_job}");
    let jid2 = direct_job["job"].as_str().unwrap().to_string();
    let done2 = wait_state(&app2, &jid2, &["done"]).await;
    assert_eq!(done2["deck"], "Direct-Deck");
    let (st, deck2) = call(&app2, "GET", "/api/decks/Direct-Deck", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(deck2["deck"]["slides"].as_array().unwrap().len(), 3);
    assert_eq!(deck2["deck"]["slides"][1]["arrangement"], "04-hero-media");

    // 3. Mixed folder (contains BOTH `.pptx` AND `.gif` media):
    //    - With `todeck_mode: "direct"` (and no `mode`) -> dispatches `todeck_job` instead of `opened_pptx`!
    //    - Without `todeck_mode` (auto) -> opens existing `.pptx`.
    let mixed_dir = shelf.path().join("Mixed-Folder");
    std::fs::create_dir_all(&mixed_dir).unwrap();
    std::fs::write(mixed_dir.join("existing.pptx"), common::synthetic_deck()).unwrap();
    std::fs::write(mixed_dir.join("01-demo.gif"), &gif_bytes).unwrap();

    let (st, auto_open) = call(&app2, "POST", "/api/decks/from-folder", Some(json!({ "folder_path": mixed_dir }))).await;
    assert_eq!(st, StatusCode::OK, "{auto_open}");
    assert_eq!(auto_open["action"], "opened_pptx");

    let (st, forced_job) = call(
        &app2,
        "POST",
        "/api/decks/from-folder",
        Some(json!({ "folder_path": mixed_dir, "todeck_mode": "review", "model": "claude-sonnet-4-6", "style": "test" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{forced_job}");
    assert_eq!(forced_job["action"], "todeck_job");
    let jid3 = forced_job["job"].as_str().unwrap();
    let _ = call(&app2, "POST", &format!("/api/todeck/jobs/{jid3}/stop"), Some(json!({}))).await;
}
