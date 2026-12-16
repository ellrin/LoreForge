//! Optional compact model output for fresh drafts. The renderer owns IDs and
//! coordinates. Only the source model specifies nodes and directed edges.
use crate::llm::{FlowPrompt, Llm, Shown, TextProposal};
use crate::spec::{Edge, EdgeKind, Graph, Node, Panel};
use lore_llm::{LlmRequest, Message};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct Settings {
    pub indexed: bool,
    pub review: Option<crate::review::Review>,
    pub instruction: String,
}

impl Settings {
    pub fn read(dir: Option<&Path>) -> Result<Self, String> {
        let Some(dir) = dir else {
            return Ok(Self::default());
        };
        match std::fs::read_to_string(dir.join("draft.toml")) {
            Ok(s) => toml::from_str(&s).map_err(|_| "流程圖 draft.toml 設定格式有誤".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err("無法讀取流程圖 draft.toml".into()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    panel: String,
    label: String,
    module: String,
    inputs: Vec<usize>,
}

fn schema(kinds: &[String]) -> Value {
    json!({
        "type":"object","additionalProperties":false,"required":["nodes"],
        "properties":{"nodes":{"type":"array","items":{
            "type":"object","additionalProperties":false,
            "required":["panel","label","module","inputs"],
            "properties":{
                "panel":{"type":"string"},
                "label":{"type":"string"},
                "module":{"type":"string","enum":kinds},
                "inputs":{"type":"array","items":{"type":"integer"}}
            }
        }}}
    })
}

fn compile(reply: Value, kinds: &[String]) -> Result<Graph, String> {
    let rows: Vec<Row> =
        serde_json::from_value(reply["nodes"].clone()).map_err(|_| "Expected a list of nodes")?;
    if !(2..=80).contains(&rows.len()) {
        return Err("Expected 2 to 80 nodes".into());
    }
    let mut g = Graph {
        fig: "pipeline".into(),
        ..Default::default()
    };
    let mut used = BTreeSet::new();
    for (i, row) in rows.into_iter().enumerate() {
        let id = format!("n{}", i + 1);
        let title = row.panel.trim();
        let label = row.label.trim();
        if label.is_empty()
            || [title, label]
                .iter()
                .any(|s| s.chars().any(char::is_control) || s.ends_with('\\'))
            || !kinds.contains(&row.module)
        {
            return Err(format!("Invalid label, panel or module on row {}", i + 1));
        }
        let panel = if title.is_empty() {
            String::new()
        } else if let Some(p) = g.panels.iter().find(|p| p.title == title) {
            p.id.clone()
        } else {
            let id = format!("p{}", g.panels.len() + 1);
            g.panels.push(Panel {
                id: id.clone(),
                title: title.into(),
                ..Default::default()
            });
            id
        };
        let mut parents = BTreeSet::new();
        for from in row.inputs {
            if from == 0 || from > i || !parents.insert(from) {
                return Err(format!(
                    "Row {} must refer only to distinct earlier rows (1-based)",
                    i + 1
                ));
            }
            used.insert(from);
            used.insert(i + 1);
            g.edges.push(Edge {
                from: format!("n{from}"),
                to: id.clone(),
                kind: EdgeKind::Data,
                ..Default::default()
            });
        }
        g.nodes.push(Node {
            id,
            module: row.module,
            label: label.into(),
            panel,
            ..Default::default()
        });
    }
    if used.len() != g.nodes.len() {
        return Err("A step is disconnected. Supply its real input or output.".into());
    }
    g.validate(kinds).map_err(|e| e.to_string())?;
    Ok(g)
}

pub(crate) async fn propose(
    llm: &dyn Llm,
    p: &FlowPrompt<'_>,
    extra: &str,
) -> Result<(TextProposal, Shown), String> {
    let mut kinds: Vec<String> = ["box", "image", "frame-stack", "loss", "op"]
        .into_iter()
        .filter(|k| crate::spec::MODULES.iter().any(|(m, _)| m == k))
        .map(String::from)
        .collect();
    kinds.extend(p.library.select_relevant(p.description, 10).kinds());
    kinds.sort();
    kinds.dedup();
    let system = format!(
        "Convert the source into an ordered list of figure nodes. Each node has panel, label, module and inputs. Inputs are one-based positions of earlier rows only, [] for sources. Use each step in a connection. Preserve facts. Allowed modules: {}.\n{}",
        kinds.join(", "),
        extra
    );
    let mut req = LlmRequest::chat(system, vec![Message::user(p.description)])
        .json(schema(&kinds))
        .max_tokens(2400);
    for attempt in 0..2 {
        let (raw, engine) = llm.complete_json(crate::llm::TASK, req.clone()).await?;
        let graph = match compile(raw.clone(), &kinds) {
            Ok(g) => g,
            Err(msg) if attempt == 0 => {
                req.messages.push(Message::assistant(raw.to_string()));
                req.messages.push(Message::user(format!(
                    "Correct this issue and return the complete JSON. {msg}"
                )));
                continue;
            }
            Err(e) => return Err(e),
        };
        let dsl = crate::dsl::to_dsl(&graph);
        let output = crate::llm::checked_indexed(&dsl, p, engine, attempt != 0)?;
        if graph.nodes.iter().any(|n| {
            !output.graph.nodes.iter().any(|o| {
                o.id == n.id && o.module == n.module && o.label == n.label && o.panel == n.panel
            })
        }) || graph.edges.len() != output.graph.edges.len()
            || graph.edges.iter().any(|e| !output.graph.edges.contains(e))
        {
            return Err("圖稿轉換時節點或連結變動，已停止".into());
        }
        return Ok((output, Shown::default()));
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(panel: &str, label: &str, inputs: &[usize]) -> Value {
        json!({"panel":panel,"module":"box","label":label,"inputs":inputs})
    }
    #[test]
    fn identifiers_do_not_depend_on_titles_or_repeated_names() {
        let a = row("A", "train", &[]);
        let g = compile(
            json!({"nodes":[a,a,row("B","test",&[1,2])]}),
            &["box".into()],
        )
        .unwrap();
        assert_eq!(g.nodes[1].id, "n2");
        assert_eq!(g.panels.len(), 2);
        assert_eq!(g.edges[1].from, "n2");
        let s = crate::dsl::to_dsl(&g);
        assert_eq!(crate::dsl::parse(&s).unwrap().edges, g.edges);
    }
    #[test]
    fn bad_links_are_never_guessed() {
        for ids in [vec![0], vec![1, 1], vec![], vec![2], vec![3]] {
            let v = json!({"nodes":[row("","a",&[]),row("","b",&ids)]});
            assert!(compile(v, &["box".into()]).is_err());
        }
        let v = json!({"nodes":[row("","a",&[]),row("","b\nend",&[1])]});
        assert!(compile(v, &["box".into()]).is_err());
    }
    #[test]
    fn explicit_enablement_only() {
        let d = tempfile::tempdir().unwrap();
        assert!(!Settings::read(Some(d.path())).unwrap().indexed);
        std::fs::write(d.path().join("draft.toml"), "indexed = true").unwrap();
        assert!(Settings::read(Some(d.path())).unwrap().indexed);
        std::fs::write(d.path().join("draft.toml"), "indexed = 3").unwrap();
        assert!(Settings::read(Some(d.path())).is_err());
    }
}
