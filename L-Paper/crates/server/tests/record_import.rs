//! Real HTTP, only the explicit Results preview has a model script. The record step must succeed without a provider.
use serde_json::{Value, json};

#[tokio::test]
async fn local_import_persists_without_automatic_figures() {
    let root = tempfile::tempdir().unwrap();
    let ws = root.path().join("PaperComposer");
    let dir = ws.join("papers/demo");
    std::fs::create_dir_all(dir.join("sections")).unwrap();
    std::fs::create_dir_all(ws.join("profile")).unwrap();
    std::fs::create_dir_all(root.path().join("home")).unwrap();
    let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../private-example/PaperComposer/profile");
    for file in std::fs::read_dir(demo).unwrap().flatten() {
        if file.path().is_file() {
            std::fs::copy(file.path(), ws.join("profile").join(file.file_name())).unwrap();
        }
    }
    std::fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\end{document}\n",
    )
    .unwrap();
    let answer = |text: &str| json!({"sentences":[{"text":text,"phrase_id":null}]});
    std::fs::write(
        root.path().join("mock.json"),
        json!({"pc-compose-paragraph":[
            answer("Latency was 14.20 ms without caching. The other measurement is pending."),
            answer("Latency was 14.20 ms without caching and 8.95 ms with caching."),
            answer("Latency was 14.20 ms without caching.")
        ]})
        .to_string(),
    )
    .unwrap();
    // SAFETY: one test in this process, before the server starts.
    unsafe {
        std::env::set_var("PAPERCOMPOSER_WORKSPACE", &ws);
        std::env::set_var("PAPERCOMPOSER_OPENED", root.path().join("home/opened.toml"));
        std::env::set_var("LOREFORGE_PRIVATE", root.path());
        std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
        std::env::set_var("HOME", root.path().join("home"));
        std::env::set_var("PAPERCOMPOSER_LLM_MOCK", root.path().join("mock.json"));
    }
    let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0)
        .await
        .unwrap();
    tokio::spawn(serve);
    let client = reqwest::Client::new();
    let draft = format!("http://{addr}/api/papers/demo/draft");
    let schema: Value = client
        .get(format!("http://{addr}/api/draft/record-schema"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(schema, pc_core::draft::prompts::record_schema());
    let sample = include_str!("../../../docs/record-example.json");
    client
        .post(format!("{draft}/records?file=demo.lore.json"))
        .body(sample)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    client
        .post(format!("{draft}/record"))
        .json(&json!({"model":"opus"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let view: Value = client
        .get(&draft)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let s = &view["session"];
    assert_eq!(s["engines"]["record"]["label"], "本機匯入");
    assert_eq!(s["experiments"][0]["result"], "14.20");
    assert_eq!(s["pending"].as_array().unwrap().len(), 1);
    assert_eq!(s["defer_record_jobs"], true);
    assert!(s["figures"].is_null());
    let preview = || {
        client
            .post(format!("{draft}/local-preview"))
            .json(&json!({"experiments":s["experiments"]}))
    };
    let v: Value = preview()
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(v["text"].as_str().unwrap().contains("pending"));
    for _ in 0..2 {
        assert_eq!(preview().send().await.unwrap().status(), 400);
    }
    let decision = |action: &str, evidence: &Value| {
        client
            .post(format!("{draft}/decision"))
            .json(&json!({"action":action,"evidence":evidence,"text":"Compare a second trace"}))
    };
    for action in ["note", "note", "measure", "measure"] {
        let v: Value = decision(action, &s["experiments"][0])
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(v["session"]["writing_notes"].as_array().unwrap().len(), 1);
        if action == "measure" {
            let pending = &v["session"]["pending"];
            assert_eq!(pending.as_array().unwrap().len(), 2);
            assert!(pending[1]["experiment"].is_null());
            assert!(pending[1]["waits_for"].as_str().unwrap().contains("E1"));
        }
    }
    let mut stale = s["experiments"][0].clone();
    stale["result"] = "100".into();
    assert_eq!(decision("note", &stale).send().await.unwrap().status(), 400);
    let chapter: Value = client
        .put(format!("{draft}/notes?chapter=c1"))
        .json(&json!({"notes":[{"text":"Chapter only", "scope":"paper"}]}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(chapter["chapter"], "c1");
    let parent: Value = client
        .get(&draft)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        parent["session"]["writing_notes"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Compare")
    );
    assert_eq!(parent["session"]["pending"].as_array().unwrap().len(), 2);
    client
        .post(format!("{draft}/records?file=other.txt"))
        .body("extra")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let res = client
        .post(format!("{draft}/record"))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 400);
    assert!(res.text().await.unwrap().contains("單獨匯入"));
}
