//! Acceptance: a review paper that starts from the papers he picked, and how far a document of a piece
//! of research is (`src/research.rs` holds the contract). Its own process with one test: the environment
//! is set before the server starts. Written before the code; do not change.

use std::sync::Arc;

use lore_chron::research::{Link, Lit, New, Pick, Research, Stage};
use serde_json::{Value, json};

const DOC: &str = r"\documentclass{article}
\title{Street trees}
\begin{document}
\begin{abstract}
Street trees cool the road below them, and two rows cool it more than one.
\end{abstract}
\section{Introduction}
Roads store heat during the day. Trees shade them, and the shade moves with the sun.

\section{Methods}
\subsection{Site}
We measured one street every hour from nine to five, on both sides and in the middle.
\subsection{Camera}
TODO: which camera
\section{Results \& findings}
% TODO in a comment is no placeholder
The shaded side stayed cooler for the whole afternoon, and the difference was largest at two.
\section{Discussion}
\section*{Acknowledgements}
We thank daidai.
\appendix
\section{More tables}
Nothing yet.
\end{document}
";

#[tokio::test]
async fn a_review_from_his_picks_and_the_progress_of_a_document() {
    let root = std::env::temp_dir().join(format!("pc-research-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["ws/profile", "home", "private", "cache", "doc"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    // SAFETY: set before the server starts, in a test binary with this one test.
    unsafe {
        std::env::set_var("PAPERCOMPOSER_WORKSPACE", root.join("ws"));
        std::env::set_var("PAPERCOMPOSER_OPENED", root.join("home/opened.toml"));
        std::env::set_var("PAPERCOMPOSER_BOOKS", root.join("home/books.toml"));
        std::env::set_var("LOREFORGE_PRIVATE", root.join("private"));
        std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
        std::env::set_var("HOME", root.join("home"));
        std::env::set_var("PAPERCOMPOSER_NO_ECHO", "1");
    }
    let deps = pc_server::book::Deps {
        cache: root.join("cache"),
        workspace: Some(root.join("ws")),
        global_file: None,
        reader: None,
        reader_url: "http://127.0.0.1:9".into(),
        kb_spaces: vec![],
        member: "ellrin".into(),
        filters: Default::default(),
        model: Arc::new(pc_server::book::model::MockModel::default()),
        http: Arc::new(lore_research::http::MockHttp::new()),
        research: lore_research::Config::default(),
        web: false,
        extract: Arc::new(pc_server::book::source::DocsrcExtract),
        tools: Arc::new(pc_server::book::tools::MockTools { compile: false, made: Default::default() }),
        plot_styles: json!([]),
        books_file: root.join("home/books.toml"),
        apps: Some(Default::default()),
    };
    pc_server::book::use_deps(Arc::new(deps));
    let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0).await.unwrap();
    tokio::spawn(serve);
    let http = reqwest::Client::new();
    let url = |p: &str| format!("http://{addr}{p}");
    let post = async |p: &str, b: Value| -> (u16, Value) {
        let r = http.post(url(p)).json(&b).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    };

    // what L-Reader left: twelve papers, eight picked, seven of them with a copy
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let r = Research::at(&root.join("private/LoreChron")).unwrap();
    let pid = r.create(&New { name: "街樹降溫".into(), question: "降溫多少？".into(), keywords: vec!["street tree".into(), "shade".into()], ..Default::default() }, day).unwrap().id;
    let papers: Vec<Lit> = (1..=12u64).map(|n| Lit { title: format!("Paper {n}"), doi: Some(format!("10.1000/w{n}")), citations: Some(n * 10), ..Default::default() }).collect();
    r.add_papers(&pid, &papers).unwrap();
    assert_eq!(post(&format!("/api/research/{pid}/review"), json!({})).await.0, 400, "nothing picked yet");
    let sha = |n: u64| format!("{n:064x}");
    for n in 1..=8 {
        r.set_paper(&pid, &format!("doi:10.1000/w{n}"), Some(Pick::Picked), (n != 8).then(|| sha(n)).as_deref()).unwrap();
    }
    let (st, v) = post(&format!("/api/research/{pid}/review"), json!({})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["missing"], json!([{ "id": "doi:10.1000/w8", "title": "Paper 8" }]), "one without a copy is said, not dropped");
    let setup = v["setup"].as_str().unwrap();
    assert_eq!(v["url"].as_str(), Some(format!("lore-pc://booksetup/{setup}").as_str()));
    let s: Value = http.get(url(&format!("/api/book/setup/{setup}"))).send().await.unwrap().json().await.unwrap();
    assert_eq!((&s["format"], &s["keywords"], &s["research"]), (&json!("review1"), &json!(["street tree", "shade"]), &json!(pid)));
    let shas = |v: &Value| v.as_array().unwrap().iter().map(|x| x["sha"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(shas(&s["sources"]), [7, 6, 5, 4, 3].map(sha), "the five most cited are read in full");
    assert_eq!(shas(&s["library"]), [2, 1].map(sha), "the others may be cited");
    assert!(s["sources"].as_array().unwrap().iter().all(|x| x["kind"] == "lr" && x["title"].as_str().is_some_and(|t| t.starts_with("Paper "))));
    // the panel saves what he changed: the research stays with it, and goes into the job
    let mut mine = s.clone();
    mine["title"] = json!("街樹綜述");
    let saved: Value = http.put(url(&format!("/api/book/setup/{setup}"))).json(&mine).send().await.unwrap().json().await.unwrap();
    assert_eq!((&saved["research"], saved["library"].as_array().map(Vec::len)), (&json!(pid), Some(2)), "{saved}");
    mine["folder"] = json!(root.join("Books"));
    let (st, job) = post("/api/book", mine).await;
    assert_eq!((st, &job["options"]["research"]), (200, &json!(pid)), "{job}");
    let _ = post(&format!("/api/book/jobs/{}/stop", job["job"].as_str().unwrap()), json!({})).await;
    assert_eq!(post("/api/research/p_nowhere1/review", json!({})).await.0, 404);
    // L-Reader's page asks from its own port; without this its button could never work
    let r1 = http.request(reqwest::Method::OPTIONS, url(&format!("/api/research/{pid}/review"))).header("origin", "http://127.0.0.1:7890").header("access-control-request-method", "POST").header("access-control-request-headers", "content-type").send().await.unwrap();
    assert_eq!((r1.status().as_u16(), r1.headers().get("access-control-allow-origin").map(|v| v.to_str().unwrap())), (200, Some("http://127.0.0.1:7890")));

    // a document of the research: its sections are the stage's checklist
    let doc = root.join("doc/main.tex");
    std::fs::write(&doc, DOC).unwrap();
    let key = doc.to_string_lossy().to_string();
    let (st, v) = post("/api/research/progress", json!({ "key": key })).await;
    assert_eq!((st, &v["research"]), (200, &json!([])), "it belongs to none");
    r.link(&pid, Link { app: "pc".into(), key: key.clone(), title: "初稿".into(), stage: Stage::Paper, url: "lore-pc://open?path=x".into(), added: day }).unwrap();
    let (st, v) = post("/api/research/progress", json!({ "key": key })).await;
    assert_eq!((st, &v["research"]), (200, &json!([pid])), "{v}");
    let items: Vec<(&str, bool)> = v["items"].as_array().unwrap().iter().map(|i| (i["text"].as_str().unwrap(), i["done"].as_bool().unwrap())).collect();
    assert_eq!(items, [("Abstract", true), ("Introduction", true), ("Methods", false), ("Results & findings", true), ("Discussion", false)]);
    assert_eq!(r.view(&pid).unwrap().stages[5].pct, 60.0);
    std::fs::write(&doc, DOC.replace("TODO: which camera", "An infrared camera on a pole took every picture, always from the same height.")).unwrap();
    post("/api/research/progress", json!({ "key": key })).await;
    assert_eq!(r.view(&pid).unwrap().stages[5].pct, 80.0);
    assert_eq!(post("/api/research/progress", json!({ "key": root.join("doc/none.tex") })).await.0, 404);
    let _ = std::fs::remove_dir_all(&root);
}
