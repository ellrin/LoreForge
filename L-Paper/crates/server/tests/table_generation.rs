//! Card tables through the real entries: 放進論文 → what is saved → the export report. Real HTTP server and
//! real TeX; the models are a script (`PAPERCOMPOSER_LLM_MOCK`, never the network or a local model).
//! Synthetic data. One server for the whole binary (its environment is per process), one paper per test.

use pc_core::draft::card::{Card, Measure, RecordCard};
use pc_core::draft::figures::{FigurePlan, PlannedFloat, Status};
use pc_core::draft::skeleton::{Block, Para, Section, Skeleton, State};
use reqwest::Method as M;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Each paper's caption names it, so the script can answer by what the prompt holds.
const ESCALATE: &str = "escalating";
const NOTHING: &str = "oversized";
/// What the table of one paper says in its note, and its Methods are to say instead.
const STATED: &str = "95 percent percentile bootstrap with 1000 patient resamples.";
/// The same sentence as a written paragraph holds it: the paper writes its numbers with signs.
/// The Methods of a paper whose writer never gets the fact in: the paragraph stays as it was.
const CLEAN: &str = "The gizmo plan behind Table~\\ref{tab:kept} was fixed.";
const WRITTEN: &str = "95\\% percentile bootstrap with 1000 patient resamples.";

/// The Methods of a paper whose writer introduces its short names only when asked again.
const DESCRIPTIONS: &str = "We compared a model pretrained on public wug scans and a model initialized on GizmoSet. The comparison was intended to isolate the effect of initialisation.";

struct Server {
    base: String,
    ws: PathBuf,
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

/// The fast model is down for one paper and the strong one answers with short names; for another
/// neither has a layout.
fn script() -> Value {
    let short = |i: usize, name: &str| json!({"index": i, "short": name, "definition": ""});
    let proposal = json!({"headings": [], "rows": [short(1, "Zorp"), short(2, "Wug"), short(3, "Blicket")], "groups": [], "move_columns": [], "blocks": []});
    let written = |text: &str| json!({"sentences": [{"text": text, "phrase_id": null}]});
    // The mock abstract must not cite another test paper's table.
    let abstract_text = (1..=12).map(|i| format!("The evaluation of group {i} included a comparison of the methods in the test sample.")).collect::<Vec<_>>().join(" ");
    json!({"_when": {
        "pc-compose-paragraph": [
            {"has": "This is the ABSTRACT", "reply": written(&abstract_text)},
            {"has": format!("{CLEAN}\n>>>"), "reply": written("The gizmo plan behind Table~\\ref{tab:kept} was fixed and reviewed.")},
            {"has": "stand under a table now", "reply": written(STATED)},
            {"has": "introduces these short names", "reply": written(DESCRIPTIONS)},
            {"has": "Gizmo statistics", "reply": written(CLEAN)},
            {"has": "", "reply": written("Table~\\ref{tab:notes} shows the measures.")},
        ],
        "pc-draft-turn": [
            {"has": "平地訓練", "reply": {"translations": [{"src": "實驗", "en": "Run"}, {"src": "平地訓練", "en": "Flat training"}]}},
            {"has": "斜坡訓練", "fail": "model down"},
        ],
        "pc-table-variants": [
            {"has": ESCALATE, "fail": "model down"},
            {"has": NOTHING, "reply": {"proposals": []}},
        ],
        "pc-table-judge": [
            {"has": ESCALATE, "reply": {"candidate": null, "proposal": proposal}},
            {"has": NOTHING, "reply": {"candidate": null, "proposal": null}},
        ],
    }})
}

/// Started once, on a runtime of its own so it outlives the test that started it.
fn server() -> &'static Server {
    static SERVER: OnceLock<Server> = OnceLock::new();
    SERVER.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pc-table-generation-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["ws", "home", "private/shared"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let ws = root.join("ws");
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        copy_dir(&here.join("../../../private-example/PaperComposer/profile"), &ws.join("profile"));
        std::fs::write(root.join("mock.json"), script().to_string()).unwrap();
        // SAFETY: set once, before the server starts; every test waits here first.
        unsafe {
            std::env::set_var("PAPERCOMPOSER_WORKSPACE", &ws);
            std::env::set_var("PAPERCOMPOSER_OPENED", root.join("home/opened.toml"));
            std::env::set_var("LOREFORGE_PRIVATE", root.join("private"));
            std::env::set_var("LOREFORGE_NO_KEYCHAIN", "1");
            std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
            std::env::set_var("HOME", root.join("home"));
            std::env::set_var("PAPERCOMPOSER_LLM_MOCK", root.join("mock.json"));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tokio::runtime::Runtime::new().unwrap().block_on(async move {
                let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0).await.unwrap();
                tx.send(format!("http://{addr}")).unwrap();
                serve.await.unwrap();
            })
        });
        Server { base: rx.recv().unwrap(), ws }
    })
}

async fn call(method: M, path: &str, body: Value) -> (u16, Value) {
    let mut r = reqwest::Client::new().request(method, format!("{}{path}", server().base));
    if !body.is_null() {
        r = r.json(&body);
    }
    let r = r.send().await.unwrap();
    let code = r.status().as_u16();
    let text = r.text().await.unwrap();
    (code, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

/// The table tasks asked about the paper whose caption holds `word`, in order.
async fn asked(word: &str) -> Vec<String> {
    let (_, log) = call(M::GET, "/api/draft/mock-asked", Value::Null).await;
    let log: Vec<(String, String)> = serde_json::from_value(log).unwrap();
    log.into_iter().filter(|(task, prompt)| task.starts_with("pc-table-") && prompt.contains(word)).map(|(task, _)| task).collect()
}

struct Paper {
    name: &'static str,
    dir: PathBuf,
}

impl Paper {
    /// A confirmed card with one table of two measures and three rows, and a skeleton whose Results
    /// paragraph cites it.
    fn new(name: &'static str, word: &str, rows: [&str; 3]) -> Paper {
        let dir = server().ws.join("papers").join(name);
        std::fs::create_dir_all(dir.join("sections")).unwrap();
        std::fs::write(dir.join("main.tex"), "\\documentclass{article}\n\\usepackage{booktabs}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        std::fs::write(dir.join("sections/results.tex"), "\\section{Results}\n").unwrap();
        let label = format!("tab:{name}");
        let text = format!("Table~\\ref{{{label}}} shows the measures.");
        let mut grid = vec![["Method", "Sensitivity", "Specificity"].map(str::to_string).to_vec()];
        for (i, row) in rows.iter().enumerate() {
            let cell = |base: usize| format!("{}.0% [{}.0, {}.0]", base + i, base + i - 5, base + i + 5);
            grid.push(vec![row.to_string(), cell(61), cell(72)]);
        }
        let card = Card { label: label.clone(), kind: "table".into(), caption: format!("Measures of the {word} methods"), grid: grid.clone(), measure: Measure { interval: "95% CI".into(), ..Default::default() }, ..Default::default() };
        let mut record = RecordCard { confirmed: true, cards: vec![card], ..Default::default() };
        record.grids.insert(label.clone(), grid);
        let item = PlannedFloat { id: "T1".into(), kind: "table".into(), label, tool: "table".into(), status: Status::Kept, ..Default::default() };
        let para = Para { id: "p1".into(), say: "Show the measures".into(), text, state: State::Text, ..Default::default() };
        let section = Section { id: "s1".into(), title: "Results".into(), role: "results".into(), blocks: vec![Block { id: "b1".into(), title: "Measures".into(), paras: vec![para], ..Default::default() }] };
        let session = pc_core::draft::session::Session {
            record_card: Some(record),
            figures: Some(FigurePlan { items: vec![item], ..Default::default() }),
            skeleton: Some(Skeleton { sections: vec![section], ..Default::default() }),
            ..Default::default()
        };
        session.save_in(&pc_core::draft::session::DraftScope::Paper.dir(&dir)).unwrap();
        Paper { name, dir }
    }

    async fn place(&self) -> Value {
        let (code, v) = call(M::POST, &format!("/api/papers/{}/draft/skeleton/place", self.name), json!({ "materialize_floats": true })).await;
        assert_eq!(code, 200, "{v}");
        v
    }

    fn results(&self) -> String {
        std::fs::read_to_string(self.dir.join("sections/results.tex")).unwrap()
    }

    /// What was decided for the table, as kept with the paper.
    fn saved(&self) -> Value {
        let file = pc_core::paper::app_dir(&self.dir).join("table-decisions.json");
        let store: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        store["tables"][format!("tab:{}", self.name)].clone()
    }

    async fn export(&self) -> Value {
        let (code, v) = call(M::POST, &format!("/api/papers/{}/export", self.name), json!({ "kind": "pdf" })).await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["errors"], json!([]), "{v}");
        assert!(v["pages"].as_u64().unwrap_or(0) > 0 && self.dir.join(v["file"].as_str().unwrap()).is_file(), "{v}");
        assert_eq!(v["undefined_cites"], json!([]), "{v}");
        assert_eq!(v["undefined_refs"], json!([]), "{v}");
        if self.name == "notes" {
            // Short scripted prose must fail the length gate even when the PDF exists.
            assert_eq!(v["ok"], false, "{v}");
            assert!(v["warnings"].to_string().contains("length"), "{v}");
        } else {
            assert_eq!(v["ok"], true, "{v}");
        }
        v
    }
}

/// The export report's lines about this paper's table.
fn said(report: &Value, name: &str) -> Vec<String> {
    let label = format!("tab:{name}");
    report["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|w| w.contains(&label)).map(str::to_string).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_table_that_fits_needs_no_model() {
    let p = Paper::new("fits", "plain", ["Zorp", "Wug", "Blicket"]);
    p.place().await;
    assert!(p.results().contains("\\label{tab:fits}") && p.results().contains("61.0") && !p.results().contains("Table placeholder"), "{}", p.results());
    let kept = p.saved();
    assert_eq!((kept["placed"].as_bool(), kept["decision"]["status"].as_str()), (Some(true), Some("passed")), "{kept}");
    let report = p.export().await;
    assert_eq!(said(&report, "fits"), Vec::<String>::new(), "{report}");
    assert!(asked("plain").await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_fast_model_asks_the_strong_one() {
    let rows = [
        "Zorp pipeline tuned by gentle annealing across every folded portion of cases",
        "Wug ensemble averaging seven patient snapshots taken during later training",
        "Blicket transformer pretrained on unlabelled volumes before careful probing",
    ];
    let p = Paper::new("escalate", ESCALATE, rows);
    p.place().await;
    // the fast task's own re-ask and fallback aside: fast first, then the strong one, once
    let mut tasks = asked(ESCALATE).await;
    assert_eq!(tasks.iter().filter(|t| *t == "pc-table-judge").count(), 1, "{tasks:?}");
    tasks.dedup();
    assert_eq!(tasks, ["pc-table-variants", "pc-table-judge"]);
    let tex = p.results();
    assert!(tex.contains("\\begin{table}") && !tex.contains("sidewaystable") && tex.contains("Zorp"), "{tex}");
    assert!(tex.contains("annealing"), "the full name is kept in a note: {tex}");
    let kept = p.saved();
    assert_eq!((kept["placed"].as_bool(), kept["decision"]["status"].as_str()), (Some(true), Some("passed")), "{kept}");
    let report = p.export().await;
    assert!(!said(&report, "escalate").iter().any(|w| w.contains("Unverified") || w.contains("成品檢查")), "{report}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_table_nothing_fits_stays_out_and_is_said_everywhere() {
    let long = |who: &str| format!("{who} {}", "pipeline with gentle annealing and careful probing of every folded portion ".repeat(4).trim_end());
    let rows = [long("Zorp"), long("Wug"), long("Blicket")];
    let p = Paper::new("nothing", NOTHING, [&rows[0], &rows[1], &rows[2]]);
    let shown = p.place().await;
    assert!(shown["warnings"].to_string().contains("tab:nothing"), "{shown}");
    assert!(p.results().contains("Table placeholder") && !p.results().contains("61.0"), "{}", p.results());
    let kept = p.saved();
    assert_eq!(kept["placed"].as_bool(), Some(false), "{kept}");
    let report = p.export().await;
    let lines = said(&report, "nothing");
    assert!(lines.iter().any(|w| w.contains("Unverified：上次沒有放進論文")), "{report}");
}

/// A paper whose table says how the intervals were made and whose text is then written, the Methods
/// paragraph from `say`.
async fn noted(name: &'static str, stem: &str, say: &str) -> Paper {
    let p = Paper::new(name, stem, ["Zorp", "Wug", "Blicket"]);
    // its table says how the intervals were made; its Methods are still to be written
    let scope = pc_core::draft::session::DraftScope::Paper.dir(&p.dir);
    let mut session = pc_core::draft::session::Session::load_in(&scope).unwrap();
    session.record_card.as_mut().unwrap().cards[0].measure.interval = STATED.trim_end_matches('.').into();
    let skeleton = session.skeleton.as_mut().unwrap();
    let para = |id: &str, say: &str, floats: &[&str]| Para { id: id.into(), say: say.into(), floats: floats.iter().map(|x| x.to_string()).collect(), ..Default::default() };
    skeleton.sections = vec![
        Section { id: "s0".into(), title: "Methods".into(), role: "methods".into(), blocks: vec![Block { id: "b0".into(), title: "統計分析".into(), paras: vec![para("m1", say, &[])], ..Default::default() }] },
        Section { id: "s1".into(), title: "Results".into(), role: "results".into(), blocks: vec![Block { id: "b1".into(), title: "Measures".into(), paras: vec![para("p1", "Show the measures", &["tab:notes"])], ..Default::default() }] },
    ];
    session.save_in(&scope).unwrap();
    std::fs::write(p.dir.join("main.tex"), "\\documentclass{article}\n\\usepackage{booktabs}\n\\begin{document}\n\\input{sections/methods}\n\\input{sections/results}\n\\end{document}\n").unwrap();
    std::fs::write(p.dir.join("sections/methods.tex"), "\\section{Methods}\n").unwrap();

    write_all(name).await;
    p
}

/// Write every paragraph without text and wait for the job.
async fn write_all(name: &str) {
    let (code, v) = call(M::POST, &format!("/api/papers/{name}/draft/skeleton/write"), json!({ "id": "all" })).await;
    assert_eq!(code, 200, "{v}");
    for _ in 0..600 {
        let (_, view) = call(M::GET, &format!("/api/papers/{name}/draft/skeleton"), Value::Null).await;
        if view["job"].is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// The short names the Results use go into the first brief of the models paragraph, which is checked as
/// as soon as it is written; then the table need not spell them out.
#[tokio::test(flavor = "multi_thread")]
async fn shared_names_enter_initial_models_brief() {
    let p = Paper::new("brief", "briefed", ["Dax net", "Toma net", "Blicket"]);
    let scope = pc_core::draft::session::DraftScope::Paper.dir(&p.dir);
    let mut session = pc_core::draft::session::Session::load_in(&scope).unwrap();
    session.record_card.as_mut().unwrap().cards[0].notes = vec!["Dax net, model pretrained on public wug scans.".into(), "Toma net, model initialized on GizmoSet.".into()];
    let skeleton = session.skeleton.as_mut().unwrap();
    let para = Para { id: "m1".into(), say: "模型架構 Gizmo".into(), ..Default::default() };
    skeleton.sections[0].blocks[0].paras[0].say = "Compare Dax net with Toma net".into();
    skeleton.sections.insert(0, Section { id: "s0".into(), title: "Methods".into(), role: "methods".into(), blocks: vec![Block { id: "b0".into(), title: "模型".into(), paras: vec![para], ..Default::default() }] });
    session.save_in(&scope).unwrap();
    std::fs::write(p.dir.join("main.tex"), "\\documentclass{article}\n\\usepackage{booktabs}\n\\begin{document}\n\\input{sections/methods}\n\\input{sections/results}\n\\end{document}\n").unwrap();
    std::fs::write(p.dir.join("sections/methods.tex"), "\\section{Methods}\n").unwrap();
    write_all("brief").await;

    let (_, log) = call(M::GET, "/api/draft/mock-asked", Value::Null).await;
    let log: Vec<(String, String)> = serde_json::from_value(log).unwrap();
    let briefs: Vec<&String> = log.iter().filter(|(task, prompt)| task == "pc-compose-paragraph" && prompt.contains("introduces these short names")).map(|(_, prompt)| prompt).collect();
    assert_eq!(briefs.len(), 1, "adding names must not regenerate the paragraph: {briefs:?}");
    assert!(briefs[0].contains("name = Dax net; what it is = model pretrained on public wug scans") && briefs[0].contains("name = Toma net") && !briefs[0].contains("was not introduced"), "{}", briefs[0]);
    assert!(!briefs.iter().any(|b| b.contains("stand under a table now")), "no hand-over for a shared name");
    p.place().await;
    let methods = std::fs::read_to_string(p.dir.join("sections/methods.tex")).unwrap();
    assert!(methods.contains("(Dax net)") && methods.contains("(Toma net)") && methods.contains("was intended to isolate"), "{methods}");
    let results = p.results();
    assert!(results.contains("\\label{tab:brief}") && results.contains("Toma net") && !results.contains("wug scans"), "{results}");
}

/// write → 放進論文 → the note leaves the table → the Methods sentence is edited → 匯出 brings it back.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_goes_to_the_text_and_comes_back_when_the_text_drops_it() {
    let p = noted("notes", "noted", "統計分析").await;
    let (_, log) = call(M::GET, "/api/draft/mock-asked", Value::Null).await;
    let log: Vec<(String, String)> = serde_json::from_value(log).unwrap();
    assert!(log.iter().any(|(task, prompt)| task == "pc-compose-paragraph" && prompt.contains("stand under a table now") && prompt.contains("interval method") && !prompt.contains("word for word")), "the writer of the Methods is given the fact as data");

    p.place().await;
    let methods = std::fs::read_to_string(p.dir.join("sections/methods.tex")).unwrap();
    assert!(methods.contains(WRITTEN), "{methods}");
    let short = p.results();
    assert!(short.contains("\\label{tab:notes}") && short.contains("61.0") && !short.contains("percentile bootstrap"), "{short}");

    std::fs::write(p.dir.join("sections/methods.tex"), methods.replace(WRITTEN, "The intervals are described elsewhere.")).unwrap();
    let report = p.export().await;
    assert!(p.results().contains("percentile bootstrap"), "{}", p.results());
    let lines = said(&report, "notes");
    assert!(lines.iter().any(|w| w.contains("放回")), "{report}");
    assert!(!lines.iter().any(|w| w.contains("Unverified")), "{report}");
}

/// The writer does not get the fact in: the Methods stay as they were and the table keeps its note.
#[tokio::test(flavor = "multi_thread")]
async fn failed_handover_restores_clean_paragraph_and_note() {
    let p = noted("kept", "keeper", "Gizmo statistics analysis").await;
    let (_, log) = call(M::GET, "/api/draft/mock-asked", Value::Null).await;
    let log: Vec<(String, String)> = serde_json::from_value(log).unwrap();
    let again: Vec<bool> = log.iter().filter(|(task, prompt)| task == "pc-compose-paragraph" && prompt.contains(&format!("{CLEAN}\n>>>"))).map(|(_, prompt)| prompt.contains("The last attempt left a fact out")).collect();
    // amend11: one local rewrite a paragraph; the writer's own checks may ask that one twice
    assert!(!again.is_empty() && again.len() <= 2 && !again.contains(&true), "written again once: {again:?}");
    p.place().await;
    let methods = std::fs::read_to_string(p.dir.join("sections/methods.tex")).unwrap();
    // the table stands where it is first named, here under the Methods paragraph
    let (prose, table) = methods.split_once("\\begin{table}").unwrap_or((&methods, ""));
    assert!(prose.contains(CLEAN) && !prose.contains("reviewed") && !prose.contains("bootstrap"), "{methods}");
    assert!(table.contains("percentile bootstrap"), "the note stays at its table: {methods}");
    let record = std::fs::read_to_string(pc_core::draft::session::DraftScope::Paper.dir(&p.dir).join("table-facts.json")).unwrap();
    assert!(record.contains("restored"), "{record}");
}

/// A paper whose record table has Chinese names and no confirmed card; its table is all there is to print.
fn chinese(name: &'static str, row: &str) -> Paper {
    let p = Paper::new(name, "plain", ["Zorp", "Wug", "Blicket"]);
    let at = pc_core::draft::session::DraftScope::Paper.dir(&p.dir);
    let mut sess = pc_core::draft::session::Session::load_in(&at).unwrap();
    sess.record_card = None;
    sess.figures.as_mut().unwrap().items[0].evidence = vec!["R1".into()];
    let cells = |a: &str, b: &str| vec![a.to_string(), b.to_string()];
    sess.tables = vec![pc_core::draft::session::ResultTable {
        id: "R1".into(),
        caption: "Measures of the runs".into(),
        columns: cells("實驗", "Success (%)"),
        rows: vec![cells(row, "61.2"), cells("Wug", "83.5")],
        ..Default::default()
    }];
    sess.save_in(&at).unwrap();
    p
}

async fn place_as_the_page_does(name: &str) -> Value {
    let (code, v) = call(M::POST, &format!("/api/papers/{name}/draft/skeleton/place"), json!({ "auto_floats": true })).await;
    assert_eq!(code, 200, "{v}");
    v
}

/// Only a paper with a figure left to draw got its Chinese names in English; every other one printed `---`.
#[tokio::test]
async fn chinese_names_are_translated_when_the_table_is_all_there_is() {
    let p = chinese("cjknames", "平地訓練");
    let v = place_as_the_page_does(p.name).await;
    let tex = p.results();
    assert!(tex.contains("Flat training") && tex.contains("Run") && !tex.contains("---"), "{tex}");
    assert!(!v.to_string().contains("沒翻成英文"), "{v}");
}

#[tokio::test]
async fn a_failed_translation_is_said() {
    let p = chinese("cjkfailed", "斜坡訓練");
    let v = place_as_the_page_does(p.name).await;
    assert!(v.to_string().contains("沒翻成英文"), "{v}\n{}", p.results());
}
