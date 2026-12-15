//! The `sc-flow-graph` task with canned replies (no engine is ever called).

use lore_flow::llm::{self, FlowPrompt};
use lore_flow::notation::VarStatus;
use lore_flow::*;
use lore_llm::{Image, MockProvider, Needs};
use serde_json::json;

fn registry() -> lore_notation::Notation {
    lore_notation::Notation::from_json(r#"{ "version": 1, "entries": [ { "id": "img", "kind": "symbol", "latex": "\\boldsymbol{x}", "meaning": "input image" } ] }"#).unwrap()
}

fn good() -> serde_json::Value {
    json!({
        "fig": "seg",
        "panels": [ { "id": "a", "title": "a. Training" } ],
        "nodes": [
            { "id": "x", "module": "image", "role": "input", "label": "", "var": "img", "panel": "a" },
            { "id": "net", "module": "unet", "role": "model", "label": "@theta", "panel": "a", "params": { "depth": 3 } },
            { "id": "pred", "module": "image", "role": "output", "label": "", "var": "yhat", "panel": "a", "params": { "look": "mask" } },
            { "id": "loss", "module": "loss", "label": "$\\mathcal L_{seg}$", "panel": "a" },
            { "id": "y", "module": "image", "role": "gt", "label": "$y$", "panel": "a" }
        ],
        "edges": [
            { "from": "x", "to": "net", "kind": "data" },
            { "from": "net", "to": "pred", "kind": "data" },
            { "from": "pred", "to": "loss", "kind": "data" },
            { "from": "y", "to": "loss", "kind": "supervision" },
            { "from": "loss", "to": "net", "kind": "feedback", "label": "update" }
        ],
        "vars_new": [
            { "id": "theta", "latex": "\\theta_{seg}", "meaning": "segmentation model" },
            { "id": "yhat", "latex": "\\hat y", "meaning": "predicted mask" },
            { "id": "x", "latex": "\\boldsymbol{x}", "meaning": "input image" }
        ]
    })
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().build().unwrap()
}

#[test]
fn the_task_is_defined_for_the_router() {
    let t = llm::task_table();
    t.check().unwrap();
    // a description alone runs on engines that cannot see pictures
    assert_eq!(t.task[llm::TASK].needs, Needs { json: true, context: Some(32_000), ..Default::default() });
    assert_eq!(t.task[llm::TASK_VISION].needs, Needs { json: true, vision: true, context: Some(32_000), ..Default::default() });
    assert_eq!((llm::task_for(false), llm::task_for(true)), (llm::TASK, llm::TASK_VISION));
    // merges into the shared table without touching it
    let all = lore_llm::TaskTable::bundled().merge(t);
    assert!(all.task.contains_key(llm::TASK) && all.task.contains_key("sc-slide-content"));
}

#[test]
fn the_request_offers_closed_lists_and_the_notation_table() {
    let reg = registry();
    let mut lib = Library::default();
    lib.add_json(r#"{ "kind": "gadget", "description": "a block that narrows", "w": 60, "h": 40, "objects": [] }"#).unwrap();
    let example = (String::from("An image goes through a model."), dsl::parse("fig e\nx: image \"$x$\"\nf: box \"Model\"\nx -> f\n").unwrap());
    let img = Image::from_bytes("image/png", &[1, 2, 3]);
    let p = FlowPrompt { description: "x goes into a U-Net.", image: Some(img), notation: Some(&reg), library: &lib, examples: std::slice::from_ref(&example), page: None };
    let req = llm::request(&p);
    assert!(req.has_images());
    // a registry symbol is the bare symbol: a model registered `y \in \{0,1\}^{14}` as the symbol y
    assert!(req.system.contains("no definition such as"), "{}", req.system);
    let schema = req.json_schema.clone().unwrap();
    let modules = schema["properties"]["nodes"]["items"]["properties"]["module"]["enum"].as_array().unwrap();
    assert_eq!(modules.len(), lore_flow::spec::MODULES.len() + 1);
    assert!(modules.contains(&json!("gadget")) && modules.contains(&json!("unet")));
    let kinds = schema["properties"]["edges"]["items"]["properties"]["kind"]["enum"].as_array().unwrap();
    assert_eq!(kinds.len(), EdgeKind::ALL.len());
    // nothing about positions or colours can come back
    let node_props = schema["properties"]["nodes"]["items"]["properties"].as_object().unwrap();
    assert!(!node_props.keys().any(|k| ["x", "y", "color", "fill", "frame"].contains(&k.as_str())));
    assert_eq!(schema["properties"]["nodes"]["items"]["additionalProperties"], json!(false));
    assert!(req.system.contains("img — $\\boldsymbol{x}$ — input image"));
    assert!(req.system.contains("gadget: a block that narrows"));
    assert!(req.system.contains("Example 1") && req.system.contains("An image goes through a model."));
    // the canned good reply satisfies the schema we send
    lore_llm::json::validate(&good(), &schema).unwrap();
}

#[test]
fn a_reply_becomes_a_checked_graph() {
    let reg = registry();
    let lib = Library::default();
    let mock = MockProvider::new(vec![format!("```json\n{}\n```", good())]);
    let p = FlowPrompt { description: "…", image: None, notation: Some(&reg), library: &lib, examples: &[], page: None };
    let prop = rt().block_on(llm::propose(&mock, &p)).unwrap();
    assert_eq!(prop.provider, "mock");
    assert!(prop.retried.is_none());
    assert_eq!(mock.seen.lock().unwrap().len(), 1);
    // the variable the registry already has is not new: its references moved to the registry's id
    assert_eq!(prop.graph.vars_new.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["theta", "yhat"]);
    assert_eq!(prop.notation.vars[2].status, VarStatus::Existing { id: "img".into(), same_meaning: true });
    assert_eq!(prop.graph.node("x").unwrap().var, "img");
    let findings = &prop.notation.findings;
    assert_eq!(findings.len(), 2, "{findings:?}");
    for node in ["loss", "y"] {
        assert!(findings.iter().any(|f| f.node.as_deref() == Some(node) && f.code == "unregistered_symbol" && f.severity.as_deref() == Some("info")), "{findings:?}");
    }
    // the author sees the text form, and it draws
    assert_eq!(dsl::parse(&prop.dsl).unwrap(), prop.graph);
    let f = draw(&prop.graph, &Drawing { notation: Some(&reg), ..Default::default() }).unwrap();
    assert!(f.routes.iter().all(|r| !r.forced));
    assert!(f.objects().iter().any(|o| o.name == "flow:seg/net"));
}

#[test]
fn a_graph_that_does_not_hold_together_is_sent_back_once() {
    let lib = Library::default();
    let mut bad = good();
    bad["edges"].as_array_mut().unwrap().push(json!({ "from": "pred", "to": "metric", "kind": "data" }));
    let mock = MockProvider::new(vec![bad.to_string(), good().to_string()]);
    let p = FlowPrompt { description: "…", image: None, notation: None, library: &lib, examples: &[], page: None };
    let prop = rt().block_on(llm::propose(&mock, &p)).unwrap();
    assert!(prop.retried.as_deref().unwrap().contains("metric"));
    let seen = mock.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].messages.last().unwrap().text().contains("metric"));
    drop(seen);
    // twice wrong is an error, not a drawing
    let mock = MockProvider::new(vec![bad.to_string()]);
    let err = rt().block_on(llm::propose(&mock, &p)).unwrap_err();
    assert!(err.to_string().contains("metric"), "{err}");
}

#[test]
fn a_module_outside_the_list_is_rejected_by_the_schema() {
    let lib = Library::default();
    let mut odd = good();
    odd["nodes"][1]["module"] = json!("transformer-3000");
    let mock = MockProvider::new(vec![odd.to_string()]);
    let p = FlowPrompt { description: "…", image: None, notation: None, library: &lib, examples: &[], page: None };
    assert!(rt().block_on(llm::propose(&mock, &p)).is_err());
    // (complete_json asked twice)
    assert_eq!(mock.seen.lock().unwrap().len(), 2);
}

#[test]
fn model_ids_are_tidied() {
    let lib = Library::default();
    let mut v = good();
    v["nodes"][3]["id"] = json!("L seg");
    v["edges"][2]["to"] = json!("L seg");
    v["edges"][3]["to"] = json!("L seg");
    v["edges"][4]["from"] = json!("L seg");
    v["arrange"] = json!([["a", "ghost"]]);
    v["nodes"][0]["var"] = json!("@x");
    v["fig"] = json!("f02 模糊權重分割");
    v["vars_new"][0]["latex"] = json!("\\\\theta_{seg}");
    let mock = MockProvider::new(vec![v.to_string()]);
    let p = FlowPrompt { description: "…", image: None, notation: None, library: &lib, examples: &[], page: None };
    let prop = rt().block_on(llm::propose(&mock, &p)).unwrap();
    assert!(prop.graph.node("L_seg").is_some());
    assert!(prop.graph.arrange.is_empty());
    assert_eq!(prop.graph.node("x").unwrap().var, "x");
    assert_eq!(prop.graph.fig, "f02");
    assert_eq!(prop.graph.vars_new[0].latex, "\\theta_{seg}");
    // a variable wrapped in maths delimiters: the bare LaTeX (else the figure shows the TeX source)
    let mut v = good();
    v["vars_new"][0]["latex"] = json!("$\\theta_{seg}$");
    let mock = MockProvider::new(vec![v.to_string()]);
    let prop = rt().block_on(llm::propose(&mock, &p)).unwrap();
    assert_eq!(prop.graph.vars_new[0].latex, "\\theta_{seg}");
}

#[test]
fn large_library_is_top_k_filtered_in_text_and_json_requests() {
    use lore_flow::knowledge::{Example, Knowledge, ModuleNote, Var};

    let mut lib = Library::default();
    for i in 0..100 {
        lib.add_json(&format!(
            r#"{{ "kind": "noise-{i:03}", "description": "unrelated synthetic widget {i}", "tags": ["misc{i}"], "w": 40, "h": 30, "objects": [] }}"#
        ))
        .unwrap();
    }
    lib.add_json(
        r#"{ "kind": "fuzzy-attn", "description": "multi-scale attention gate", "tags": ["attention", "注意力"], "names": ["Attention Gate"], "w": 50, "h": 40, "objects": [] }"#,
    )
    .unwrap();
    lib.add_json(
        r#"{ "kind": "seg-ladder", "description": "3D medical segmentation backbone", "tags": ["segmentation", "分割"], "w": 60, "h": 40, "objects": [] }"#,
    )
    .unwrap();
    lib.add_json(
        r#"{ "kind": "ex-only-block", "description": "custom block used only in a worked example", "w": 40, "h": 30, "objects": [] }"#,
    )
    .unwrap();

    let k = Knowledge {
        modules: vec![ModuleNote {
            kind: "fuzzy-attn".into(),
            title: "Attention gate module".into(),
            prompt: String::new(), // empty prompt must still be picked!
            tags: vec!["attention".into(), "注意力".into()],
            ..Default::default()
        }],
        examples: vec![Example {
            id: "ex1".into(),
            title: "Seg Example".into(),
            description: "CT volume segmentation with attention".into(),
            dsl: "fig e\na: ex-only-block \"E\"\n".into(),
            inputs: vec![Var { id: "x".into(), kind: "volume".into(), meaning: String::new() }],
            outputs: vec![Var { id: "y".into(), kind: "mask".into(), meaning: String::new() }],
            tags: vec!["segmentation".into()],
        }],
    };

    let desc = "A CT volume passes through a segmentation network with attention to produce a mask";
    let p = FlowPrompt { description: desc, image: None, notation: None, library: &lib, examples: &[], page: None };

    // Text request: Top-K filtered, bounded prompt length, relevant & example kinds kept, unrelated noise excluded
    let (treq, tshown) = llm::text_request_with(&p, &k);
    assert_eq!(tshown.modules.len(), 1);
    assert_eq!(tshown.modules[0].item.kind, "fuzzy-attn");
    assert!(treq.system.contains("fuzzy-attn"), "tagged module must be included");
    assert!(treq.system.contains("seg-ladder"), "relevant module must be included");
    assert!(treq.system.contains("ex-only-block"), "kind used in selected example must be preserved");
    assert!(!treq.system.contains("noise-050"), "unrelated custom kinds must be excluded");
    assert!(!treq.system.contains("noise-099"), "unrelated custom kinds must be excluded");

    // JSON request & schema: Top-K filtered too
    let (jreq, _) = llm::request_with(&p, &k);
    assert!(jreq.system.contains("fuzzy-attn"));
    assert!(jreq.system.contains("seg-ladder"));
    assert!(jreq.system.contains("ex-only-block"));
    assert!(!jreq.system.contains("noise-050"));
    let schema = jreq.json_schema.as_ref().unwrap();
    let mods = schema["properties"]["nodes"]["items"]["properties"]["module"]["enum"].as_array().unwrap();
    assert!(mods.contains(&json!("fuzzy-attn")));
    assert!(mods.contains(&json!("seg-ladder")));
    assert!(mods.contains(&json!("ex-only-block")));
    assert!(!mods.contains(&json!("noise-050")));
    assert!(mods.len() <= lore_flow::spec::MODULES.len() + llm::DEFAULT_MAX_CUSTOM_KINDS);

    // Chinese query matches Chinese tags in large library
    let p_zh = FlowPrompt {
        description: "輸入醫學影像經過注意力模組完成分割任務",
        image: None,
        notation: None,
        library: &lib,
        examples: &[],
        page: None,
    };
    let (zreq, zshown) = llm::text_request_with(&p_zh, &k);
    assert_eq!(zshown.modules.len(), 1);
    assert_eq!(zshown.modules[0].item.kind, "fuzzy-attn");
    assert!(zreq.system.contains("fuzzy-attn"));
    assert!(zreq.system.contains("seg-ladder"));
    assert!(!zreq.system.contains("noise-050"));
}
