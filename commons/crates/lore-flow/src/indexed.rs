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
    pub ordered: bool,
    pub rules: Vec<crate::motif::Rule>,
    pub require_terms: std::collections::BTreeMap<String, Vec<String>>,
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
            let row = i + 1;
            if i == 0 {
                return Err("Row 1 must have inputs: []. It has no preceding row.".into());
            }
            if from == 0 || from > i {
                return Err(format!(
                    "Row {row} cannot use input {from}. Use only 1..={i}, or [] for a source. Put prerequisites first and renumber links if reordered."
                ));
            }
            if !parents.insert(from) {
                return Err(format!(
                    "Input {from} repeats on row {row}. List each real prerequisite only once."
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
        let missing: Vec<_> = (1..=g.nodes.len()).filter(|n| !used.contains(n)).collect();
        return Err(format!(
            "Disconnected rows: {missing:?}. Supply their real inputs or reference them from later rows."
        ));
    }
    g.validate(kinds).map_err(|e| e.to_string())?;
    Ok(g)
}

/// Only an explicit, single chain. Prose with embedded arrows, loops,
/// alternatives and several chains still need a graph proposal.
pub(crate) fn sequence(source: &str) -> Option<Vec<&str>> {
    let line = source.trim().trim_end_matches('.');
    if line.contains([
        '\n', '\r', ';', ':', '|', '+', '→', '{', '}', '[', ']', '\\', '@', '$', '。', '；', '，',
        '：',
    ]) || line.contains(". ")
        || line.contains("<-")
        || line.contains("=>")
        || line
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| {
                matches!(
                    w,
                    "or" | "branches"
                        | "branch"
                        | "parallel"
                        | "loop"
                        | "feedback"
                        | "split"
                        | "merge"
                        | "optional"
                        | "respectively"
                )
            })
        || ["分支", "回饋", "並行", "平行", "分岔", "合併"]
            .iter()
            .any(|w| line.contains(w))
    {
        return None;
    }
    let steps: Vec<_> = line.split(" -> ").map(str::trim).collect();
    if !(2..=24).contains(&steps.len())
        || steps
            .iter()
            .any(|x| x.is_empty() || x.contains("->") || x.len() > 240)
        || steps
            .iter()
            .map(|s| s.to_lowercase())
            .collect::<BTreeSet<_>>()
            .len()
            != steps.len()
    {
        return None;
    }
    Some(steps)
}

fn short_label(step: &str) -> Option<&str> {
    let (_, tail) = step.split_once('(')?;
    let (id, _) = tail.split_once(')')?;
    ((2..=12).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && id.bytes().any(|b| b.is_ascii_uppercase()))
    .then_some(id)
}

fn sequence_request(steps: &[&str], kinds: &[String], extra: &str) -> LlmRequest {
    let mut properties = json!({});
    let mut required = vec![];
    let mut source = String::new();
    for (i, step) in steps.iter().enumerate() {
        let id = format!("s{}", i + 1);
        properties[&id] = json!({"type":"string","enum":kinds});
        source.push_str(&format!("{id}: {step}\n"));
        required.push(id);
    }
    let schema = json!({"type":"object","additionalProperties":false,"properties":properties,"required":required});
    let task = format!(
        "Select a module for each supplied step. Keep the step IDs. Use box when unsure. Available: {}. {extra}",
        kinds.join(", ")
    );
    LlmRequest::chat(task, vec![Message::user(source)])
        .json(schema)
        .max_tokens(1000)
}

fn sequence_graph(reply: &Value, steps: &[&str], kinds: &[String]) -> Result<Graph, String> {
    let mut rows = vec![];
    let mut aliases = BTreeSet::new();
    for (i, step) in steps.iter().enumerate() {
        let id = format!("s{}", i + 1);
        let label = short_label(step)
            .filter(|a| !steps.contains(a) && aliases.insert(*a))
            .unwrap_or(step);
        let inputs = if i == 0 { vec![] } else { vec![i] };
        rows.push(json!({"module":reply[&id],"panel":"","label":label,"inputs":inputs}));
    }
    compile(json!({"nodes":rows}), kinds)
}

// Some glyphs depict an operation even with no explicit params. A
// classifier or a gate can claim more than the label says. Apply these
// local vocabulary checks only to the new proposal, before layout.
fn constrain_modules(g: &mut Graph, settings: &Settings) {
    for n in &mut g.nodes {
        let Some(required) = settings.require_terms.get(&n.module) else {
            continue;
        };
        if required.is_empty() || !n.params.is_empty() || !n.var.is_empty() {
            continue;
        }
        let words = n.label.to_lowercase();
        let supports = required.iter().any(|t| {
            let t = t.trim().to_lowercase();
            if t.is_empty() {
                return false;
            }
            if !t.is_ascii() {
                return words.contains(&t);
            }
            words.split(|c: char| !c.is_alphanumeric()).any(|w| w == t)
        });
        if !supports {
            n.module = "box".into();
        }
    }
}

pub(crate) async fn propose(
    llm: &dyn Llm,
    p: &FlowPrompt<'_>,
    settings: &Settings,
    steps: Option<&[&str]>,
) -> Result<(TextProposal, Shown), String> {
    let extra = &settings.instruction;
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
    if let Some(steps) = steps {
        kinds.retain(|k| !matches!(k.as_str(), "bar" | "pie" | "line" | "chart" | "histogram"));
        req = sequence_request(steps, &kinds, extra);
    }
    for attempt in 0..2 {
        let (raw, engine) = llm.complete_json(crate::llm::TASK, req.clone()).await?;
        let parsed = match steps {
            Some(steps) => sequence_graph(&raw, steps, &kinds),
            None => compile(raw.clone(), &kinds),
        };
        let mut graph = match parsed {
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
        constrain_modules(&mut graph, settings);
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
    #[test]
    fn author_order_is_not_model_output() {
        let stages = sequence("Input -> Convolution (CNN) -> Result.").unwrap();
        let kinds = vec!["box".to_owned()];
        let answer = json!({"s3":"box","s1":"box","s2":"box"});
        let g = sequence_graph(&answer, &stages, &kinds).unwrap();
        assert_eq!(g.nodes[1].label, "CNN");
        assert_eq!(
            g.edges
                .iter()
                .map(|e| (e.from.as_str(), e.to.as_str()))
                .collect::<Vec<_>>(),
            [("n1", "n2"), ("n2", "n3")]
        );
        assert!(sequence_graph(&json!({"s1":"box"}), &stages, &kinds).is_err());
        for graph in [
            "A -> B -> A",
            "A -> B or C",
            "A -> B. Then C",
            "A -> B\nC -> D",
            "X -> Y + Z",
            "A -> parallel arms",
            "拆成分支 -> 合併",
        ] {
            assert!(sequence(graph).is_none());
        }
    }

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
    fn correction_points_at_the_fault_without_suggesting_a_link() {
        let fault = |ids: &[usize]| {
            let v = json!({"nodes":[row("","a",&[]),row("","b",ids)]});
            compile(v, &["box".into()]).err().unwrap()
        };
        assert!(fault(&[2]).contains("Row 2 cannot use input 2"));
        assert!(fault(&[1, 1]).contains("Input 1 repeats on row 2"));
        assert!(fault(&[]).contains("[1, 2]"));
    }
    #[test]
    fn glyph_requires_local_evidence_without_touching_links_or_text() {
        let rows = json!({"nodes":[
            row("", "First", &[]), row("", "Translate", &[1]), row("", "Gate (open)", &[1])
        ]});
        let mut g = compile(rows, &["box".into()]).unwrap();
        for n in &mut g.nodes {
            n.module = "gate".into();
        }
        let original = g.clone();
        constrain_modules(&mut g, &Settings::default());
        assert_eq!(g, original);
        let settings: Settings = toml::from_str(
            r#"[require_terms]
gate=["gate","lat"]"#,
        )
        .unwrap();
        constrain_modules(&mut g, &settings);
        assert_eq!(g.nodes[0].module, "box");
        assert_eq!(g.nodes[1].module, "box");
        assert_eq!(g.nodes[2].module, "gate");
        assert_eq!(g.edges, original.edges);
        assert!(
            g.nodes
                .iter()
                .zip(original.nodes)
                .all(|(a, b)| a.id == b.id && a.label == b.label)
        );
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
