//! Optional compact model output for fresh drafts. The renderer owns IDs and
//! coordinates. Only the source model specifies nodes and directed edges.
mod bindings;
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
    /// Use separate source, operation and result row schemas. Enabled by
    /// local settings for providers supporting constrained alternatives.
    pub typed_rows: bool,
    #[serde(default)]
    artwork: bindings::Artwork,
    pub prefer_dsl: Vec<String>,
    pub narrative: bool,
    pub group_results: bool,
    pub lead_input: bool,
    pub direction_min_pt: Option<f64>,
    /// Optional limit on estimated line width / node width in a proposed orientation.
    pub direction_label_ratio: Option<f64>,
    pub joint_panels: bool,
    pub ordered: bool,
    pub entry_checks: Vec<EntryCheck>,
    pub rules: Vec<crate::motif::Rule>,
    pub require_terms: std::collections::BTreeMap<String, Vec<String>>,
    pub review: Option<crate::review::Review>,
    pub instruction: String,
}

/// Optional, local vocabulary for workflows with an explicit opening phrase.
/// No domain words or author examples enter the retry message.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EntryCheck {
    prefix: String,
    aliases: Vec<String>,
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

impl Settings {
    fn check_entry(&self, workflow: &str, graph: Graph) -> Result<Graph, String> {
        if self.entry_checks.is_empty() {
            return Ok(graph);
        }
        let Some(first) = graph.nodes.first().filter(|n| n.role == "input") else {
            return Ok(graph);
        };
        let source = words(workflow.lines().next().unwrap_or(""));
        let label = words(&first.label);
        let matched = self.entry_checks.iter().filter_map(|rule| {
            let phrase = words(&rule.prefix);
            (!phrase.is_empty() && source.starts_with(&phrase) &&
                rule.aliases.iter().any(|s| !words(s).is_empty()))
                .then_some((phrase.len(), rule))
        }).collect::<Vec<_>>();
        let Some(longest) = matched.iter().map(|(n, _)| *n).max() else {
            return Ok(graph);
        };
        if matched.iter().any(|(len, rule)| *len == longest && rule.aliases.iter().any(|name| {
            let alias = words(name);
            !alias.is_empty() && label.windows(alias.len()).any(|w| w == alias)
        })) {
            return Ok(graph);
        }
        Err("The first label does not identify the declared source. Use the author's opening input as row 1 and check all downstream references.".into())
    }

    /// The compact format can only reference earlier rows. Local authors can
    /// reserve features that need the full DSL, such as explicit feedback arcs.
    pub fn accepts(&self, workflow: &str) -> bool {
        if !self.indexed {
            return false;
        }
        let source = workflow.to_lowercase();
        !self.prefer_dsl.iter().any(|phrase| {
            let phrase = phrase.trim().to_lowercase();
            !phrase.is_empty() && source.contains(&phrase)
        })
    }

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
    compile_rows(reply, kinds, false)
}

// For new, forward-only figures, have the author distinguish the subject of
// the study from secondary sources. A comparison is not a data dependency.
fn story_schema(kinds: &[String]) -> Value {
    let mut s = schema(kinds);
    let item = &mut s["properties"]["nodes"]["items"];
    item["required"] = json!(["role", "panel", "label", "module", "inputs", "compare"]);
    item["properties"]["role"] =
        json!({"type":"string","enum":["input","data","model","op","gt","merge","output","loss"]});
    item["properties"]["compare"] = json!({"type":"array","items":{"type":"integer"}});
    s
}

// Compact row format for providers supporting anyOf. The model cannot
// choose a processing role and submit an empty list of data dependencies,
// even when it supplies comparisons. Intermediate data may have parents.
fn typed_schema(kinds: &[String]) -> Value {
    let mut value = story_schema(kinds);
    let shape = &mut value["properties"]["nodes"]["items"];
    let mut source = shape.clone();
    let mut data = shape.clone();
    let mut operation = shape.clone();
    source["properties"]["role"]["enum"] = json!(["input","gt"]);
    source["properties"]["inputs"]["maxItems"] = json!(0);
    data["properties"]["role"]["enum"] = json!(["data"]);
    operation["properties"]["role"]["enum"] = json!(["model","op","merge","loss","output"]);
    operation["properties"]["inputs"]["minItems"] = json!(1);
    *shape = json!({"anyOf":[source,data,operation]});
    value
}

fn compile_rows(mut reply: Value, kinds: &[String], story: bool) -> Result<Graph, String> {
    let mut roles = Vec::new();
    let mut comparisons = BTreeSet::new();
    let mut derived = BTreeSet::new();
    if story {
        let list = reply["nodes"].as_array_mut().ok_or("Expected nodes")?;
        if !(2..=80).contains(&list.len()) {
            return Err("Expected 2 to 80 nodes".into());
        }
        for (i, value) in list.iter_mut().enumerate() {
            let row = value.as_object_mut().ok_or("Expected a node")?;
            let role = row
                .remove("role")
                .and_then(|r| r.as_str().map(String::from))
                .filter(|r| r != "note" && crate::spec::ROLES.contains(&r.as_str()))
                .ok_or_else(|| format!("Missing or invalid role on row {}", i + 1))?;
            let other: Vec<usize> =
                serde_json::from_value(row.remove("compare").unwrap_or(json!([])))
                    .map_err(|_| format!("Expected comparison rows on row {}", i + 1))?;
            let parents = row
                .get_mut("inputs")
                .and_then(Value::as_array_mut)
                .ok_or("Expected inputs")?;
            if i == 0 && role != "input" {
                return Err("Begin with the primary input of this study.".into());
            }
            // A cohort or feature table may itself be produced by another stage.
            // Its edges must survive, but a declared source cannot have parents.
            if role == "data" && !parents.is_empty() {
                derived.insert(i + 1);
            }
            if matches!(role.as_str(), "input" | "gt") && !parents.is_empty() {
                return Err(format!(
                    "Source row {} has incoming data. Use data for derived material, input only for an original source.",
                    i + 1
                ));
            }
            if matches!(role.as_str(), "output" | "op" | "merge" | "loss") && parents.is_empty() {
                return Err(format!("Row {} requires a real prerequisite.", i + 1));
            }
            for from in other {
                comparisons.insert((from, i + 1));
                parents.push(json!(from));
            }
            roles.push(role);
        }
    }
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
    let mut reachable = BTreeSet::new();
    let mut consumed = BTreeSet::new();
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
        let role = roles.get(i).cloned().unwrap_or_default();
        if role == "input" {
            reachable.insert(i + 1);
        }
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
            let kind = if comparisons.contains(&(from, row)) {
                EdgeKind::Compare
            } else {
                if story {
                    consumed.insert(from);
                    if reachable.contains(&from) {
                        reachable.insert(row);
                    }
                }
                match roles.get(from - 1).map(String::as_str) {
                    // An annotation used in evaluation does not train the model.
                    Some("gt") if role == "loss" => EdgeKind::Supervision,
                    Some("gt") => EdgeKind::Side,
                    Some("data") if !derived.contains(&from) => EdgeKind::Side,
                    _ => EdgeKind::Data,
                }
            };
            g.edges.push(Edge {
                from: format!("n{from}"),
                to: id.clone(),
                kind,
                ..Default::default()
            });
        }
        g.nodes.push(Node {
            id,
            role,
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
    if story {
        // An output from one phase may be an input to a later phase.
        // Rows are topologically ordered. Follow real dependencies backwards,
        // seeding only results that have no downstream data consumers.
        let mut finishes: BTreeSet<&str> = g
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| n.role == "output" && !consumed.contains(&(i + 1)))
            .map(|(_, n)| n.id.as_str())
            .collect();
        if finishes.is_empty() {
            return Err("Identify the final output of the study.".into());
        }
        for edge in g.edges.iter().rev() {
            if edge.kind != EdgeKind::Compare && finishes.contains(edge.to.as_str()) {
                finishes.insert(&edge.from);
            }
        }
        for (i, r) in roles.iter().enumerate() {
            let row = i + 1;
            if r == "output" && !reachable.contains(&row) {
                return Err(format!(
                    "Result row {row} has no data path from a primary input. Check sources and dependencies."
                ));
            }
            if r == "input" && !finishes.contains(g.nodes[i].id.as_str()) {
                return Err(format!(
                    "Primary input {row} needs a data path, not just a comparison."
                ));
            }
        }
        // A separate path is acceptable in its own panel (e.g. a second workflow).
        if let Some(f) = crate::story::inspect(&g)
            .findings
            .iter()
            .find(|f| f.code == "separate")
        {
            return Err(format!(
                "{} begins a disconnected path. Verify the links or use a separate panel for an independent study.",
                f.node
            ));
        }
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

fn mark_sequence(g: &mut Graph) {
    if g.nodes.len() >= 2 {
        if let Some(n) = g.nodes.first_mut().filter(|n| n.role.is_empty()) {
            n.role = "input".into();
        }
        if let Some(n) = g.nodes.last_mut().filter(|n| n.role.is_empty()) {
            n.role = "output".into();
        }
    }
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
    constraints: &str,
    validate: impl Fn(&Graph) -> Result<(),String>,
) -> Result<(TextProposal, Shown), String> {
    let extra = &settings.instruction;
    let mut kinds: Vec<String> = ["box", "image", "frame-stack", "loss", "op"]
        .into_iter()
        .filter(|k| crate::spec::MODULES.iter().any(|(m, _)| m == k))
        .map(String::from)
        .collect();
    if settings.narrative {
        // A generic stack is available even if no personal gallery is installed.
        kinds.push("image-stack".into());
    }
    kinds.extend(p.library.select_relevant(p.description, 10).kinds());
    kinds.sort();
    kinds.dedup();
    let constraint_block = if constraints.trim().is_empty() {
        String::new()
    } else {
        format!("\nLayout and contract rules you MUST follow:\n{}", constraints.trim())
    };
    let system = format!(
        "Convert the source into an ordered list of figure nodes. Each node has panel, label, module and inputs. Inputs are one-based positions of earlier rows only, [] for sources. Use each step in a connection. Preserve facts. Allowed modules: {}.\n{}{}",
        kinds.join(", "),
        extra,
        constraint_block
    );
    let (system, shape) = if settings.narrative {
        (
            format!(
                "{system}\nStart with the primary input. Assign each node a role. Use data for secondary sources or intermediate data, output for final results. Put comparison-only earlier row numbers in compare, not inputs. Use [] when absent."
            ),
            if settings.typed_rows { typed_schema(&kinds) } else { story_schema(&kinds) },
        )
    } else {
        (system, schema(&kinds))
    };
    let mut req = LlmRequest::chat(system, vec![Message::user(p.description)])
        .json(shape)
        .max_tokens(2400);
    if let Some(steps) = steps {
        kinds.retain(|k| !matches!(k.as_str(), "bar" | "pie" | "line" | "chart" | "histogram"));
        req = sequence_request(steps, &kinds, extra);
    }
    for attempt in 0..2 {
        let (raw, engine) = llm.complete_json(crate::llm::TASK, req.clone()).await?;
        let parsed = match steps {
            Some(steps) => sequence_graph(&raw, steps, &kinds),
            None if settings.narrative => compile_rows(raw.clone(), &kinds, true)
                .and_then(|g| settings.check_entry(p.description, g)),
            None => compile(raw.clone(), &kinds),
        };
        // Type errors belong to the same bounded retry as a bad row
        // reference. Do not invent a parent for a disconnected model.
        let parsed = parsed.and_then(|mut graph| {
            if settings.narrative && steps.is_some() {
                mark_sequence(&mut graph);
            }
            constrain_modules(&mut graph, settings);
            if settings.typed_rows && settings.narrative && steps.is_none() {
                settings.artwork.apply(&mut graph,p.library)?;
            }
            validate(&graph)?;
            Ok(graph)
        });
        let graph = match parsed {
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
                o.id == n.id
                    && o.module == n.module
                    && o.label == n.label
                    && o.panel == n.panel
                    && o.role == n.role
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

/// Serialize a graph back to the 1-based row JSON used by `indexed::propose` so the model
/// can revise its own draft when post-layout contract checks (e.g. min text size or panel
/// boundaries) fail.
fn graph_to_rows_json(g: &Graph, narrative: bool) -> Value {
    let panel_titles: std::collections::BTreeMap<&str, &str> = g
        .panels
        .iter()
        .map(|p| (p.id.as_str(), p.title.as_str()))
        .collect();
    let idx: std::collections::BTreeMap<&str, usize> = g
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i + 1))
        .collect();
    let mut rows = Vec::with_capacity(g.nodes.len());
    for (i, n) in g.nodes.iter().enumerate() {
        let pos = i + 1;
        let mut inputs = Vec::new();
        let mut compare = Vec::new();
        for e in &g.edges {
            if e.to == n.id
                && let Some(&from_pos) = idx.get(e.from.as_str())
                && from_pos < pos
            {
                if e.kind == EdgeKind::Compare {
                    if !compare.contains(&from_pos) {
                        compare.push(from_pos);
                    }
                } else if !inputs.contains(&from_pos) {
                    inputs.push(from_pos);
                }
            }
        }
        let panel = panel_titles
            .get(n.panel.as_str())
            .copied()
            .filter(|t| !t.is_empty())
            .unwrap_or(n.panel.as_str());
        let mut obj = json!({
            "panel": panel,
            "label": n.label,
            "module": n.module,
            "inputs": inputs,
        });
        if narrative {
            obj["role"] = json!(if n.role.is_empty() { "op" } else { n.role.as_str() });
            obj["compare"] = json!(compare);
        }
        rows.push(obj);
    }
    json!({ "nodes": rows })
}

/// Revise a previously drafted indexed graph so that every post-layout contract issue is
/// resolved (e.g. shortening labels / merging parallel arms to raise printed font size,
/// or adjusting panel grouping / roles to satisfy module boundary rules).
pub(crate) async fn revise(
    llm: &dyn Llm,
    p: &FlowPrompt<'_>,
    settings: &Settings,
    current: &Graph,
    issues: &[String],
    constraints: &str,
    validate: impl Fn(&Graph) -> Result<(), String>,
) -> Result<TextProposal, String> {
    let extra = &settings.instruction;
    let mut kinds: Vec<String> = ["box", "image", "frame-stack", "loss", "op"]
        .into_iter()
        .filter(|k| crate::spec::MODULES.iter().any(|(m, _)| m == k))
        .map(String::from)
        .collect();
    if settings.narrative {
        kinds.push("image-stack".into());
    }
    kinds.extend(p.library.select_relevant(p.description, 10).kinds());
    kinds.sort();
    kinds.dedup();
    let constraint_block = if constraints.trim().is_empty() {
        String::new()
    } else {
        format!("\nLayout and contract rules you MUST follow:\n{}", constraints.trim())
    };
    let system = format!(
        "You revise an ordered list of figure nodes so it satisfies all print and layout contracts while preserving the study's true facts and pipeline. Each node has panel, label, module and inputs (1-based earlier row indices only, [] for sources). Allowed modules: {}.\n{}{}",
        kinds.join(", "),
        extra,
        constraint_block
    );
    let (system, shape) = if settings.narrative {
        (
            format!(
                "{system}\nAssign each node a role. Use data for secondary sources or intermediate data, output for final results. Put comparison-only earlier row numbers in compare, not inputs."
            ),
            if settings.typed_rows { typed_schema(&kinds) } else { story_schema(&kinds) },
        )
    } else {
        (system, schema(&kinds))
    };
    let cur_json = serde_json::to_string_pretty(&graph_to_rows_json(current, settings.narrative))
        .unwrap_or_default();
    let user = format!(
        "Source brief:\n{}\n\nCurrent draft nodes:\n```json\n{}\n```\n\nPost-layout contract checks failed with these issues:\n- {}\n\nFix ALL listed issues by:\n1. If minimum printed text size is too small: shorten labels to 2–4 concise words (remove parenthetical numbers/details), group parallel arms into fewer nodes (aim for 6–9 nodes total), and keep at most 2–3 panels.\n2. If a model node lacks a same-panel left input or right output: either place its input/output in the same panel, or use role=\"op\" with module=\"box\" for high-level pipeline stages.\n\nReturn the complete corrected JSON object.",
        p.description,
        cur_json,
        issues.join("\n- ")
    );
    let req = LlmRequest::chat(system, vec![Message::user(user)])
        .json(shape)
        .max_tokens(2400);
    let (raw, engine) = llm.complete_json(crate::llm::TASK, req).await?;
    let mut graph = if settings.narrative {
        compile_rows(raw, &kinds, true).and_then(|g| settings.check_entry(p.description, g))?
    } else {
        compile(raw, &kinds)?
    };
    constrain_modules(&mut graph, settings);
    if settings.typed_rows && settings.narrative {
        settings.artwork.apply(&mut graph, p.library)?;
    }
    validate(&graph)?;
    let dsl = crate::dsl::to_dsl(&graph);
    crate::llm::checked_indexed(&dsl, p, engine, true)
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

#[cfg(test)]
mod narrative_tests {
    use super::*;

    #[test]
    fn constrained_operations_require_real_parent_rows() {
        let kinds = ["box".to_owned(),"image".to_owned()];
        let s=typed_schema(&kinds);
        let items=s["properties"]["nodes"]["items"]["anyOf"].as_array().unwrap();
        assert_eq!(items.len(),3);
        let mut roles=BTreeSet::new();
        for item in items {
            let fields=&item["properties"];
            for v in fields["role"]["enum"].as_array().unwrap() {
                let role=v.as_str().unwrap();
                assert!(roles.insert(role));
                match role {
                    "input"|"gt" => assert_eq!(fields["inputs"]["maxItems"],0),
                    "data" => assert!(fields["inputs"]["minItems"].is_null()),
                    _ => assert_eq!(fields["inputs"]["minItems"],1)
                }
            }
        }
        assert_eq!(roles.len(),8);
        assert!(!Settings::default().typed_rows);
    }

    #[test]
    fn opt_out_of_forward_rows_for_author_defined_features() {
        let cfg: Settings = toml::from_str(
            r#"indexed = true
prefer_dsl = ["feedback loop", " 回饋箭頭 ", " "]
"#,
        )
        .unwrap();
        assert!(cfg.accepts("sensor -> controller -> actuator"));
        assert!(!cfg.accepts("Draw a Feedback Loop"));
        assert!(!cfg.accepts("加上回饋箭頭"));
        assert!(!Settings::default().accepts("sensor -> controller"));
    }
    fn parse(rows: &[(&str, &[usize], &[usize])]) -> Result<Graph, String> {
        let rows: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, (role, inputs, compare))| {
                json!({
                    "role":role,"module":"box","label":format!("item {}",i+1),"panel":"Stage",
                    "inputs":inputs,"compare":compare
                })
            })
            .collect();
        compile_rows(json!({"nodes":rows}), &["box".into()], true)
    }
    #[test]
    fn entry_checks_are_local_and_use_the_most_specific_declared_source() {
        let mut graph = parse(&[("input", &[], &[]), ("output", &[1], &[])]).unwrap();
        graph.nodes[0].label = "Reference model".into();
        let source = "Signal samples -> filter\nMore detail";
        let config: Settings = toml::from_str(r#"
            [[entry_checks]]
            prefix = "signal"
            aliases = ["model"]
            [[entry_checks]]
            prefix = "Signal samples"
            aliases = ["raw samples", "waveform"]
        "#).unwrap();
        assert!(Settings::default().check_entry(source, graph.clone()).is_ok());
        assert!(config.check_entry("Other signal samples", graph.clone()).is_ok());
        assert!(config.check_entry("Signal sampleset", graph.clone()).is_ok());
        let message = config.check_entry(source, graph.clone()).unwrap_err();
        assert!(!message.contains("waveform") && !message.contains("Signal samples"));
        graph.nodes[0].label = "WaveformNet".into();
        assert!(config.check_entry(source, graph.clone()).is_err());
        graph.nodes[0].label = "RAW\\samples (A)".into();
        assert_eq!(config.check_entry(source, graph.clone()).unwrap(), graph);
    }

    #[test]
    fn an_unrelated_pair_of_comparators_does_not_explain_a_model() {
        let result = parse(&[
            ("input", &[], &[]),
            ("model", &[], &[]),
            ("model", &[], &[2]),
            ("output", &[1], &[]),
        ]);
        assert!(result.unwrap_err().contains("disconnected"));
        let linked = parse(&[
            ("input", &[], &[]),
            ("model", &[1], &[]),
            ("model", &[], &[2]),
            ("model", &[], &[3]),
            ("output", &[2], &[]),
        ]).unwrap();
        assert_eq!(crate::story::inspect(&linked).starts, ["n1"]);
    }

    #[test]
    fn separate_control_from_data_and_preserve_author_roles() {
        let g = parse(&[
            ("input", &[], &[]),
            ("model", &[1], &[]),
            ("model", &[], &[2]),
            ("gt", &[], &[]),
            ("data", &[], &[]),
            ("output", &[2, 4, 5], &[]),
        ])
        .unwrap();
        assert_eq!(
            g.edges.iter().map(|e| e.kind).collect::<Vec<_>>(),
            [
                EdgeKind::Data,
                EdgeKind::Compare,
                EdgeKind::Data,
                EdgeKind::Side,
                EdgeKind::Side
            ]
        );
        let back = crate::dsl::parse(&crate::dsl::to_dsl(&g)).unwrap();
        assert_eq!(back.nodes, g.nodes);
        assert_eq!(back.edges, g.edges);
    }
    #[test]
    fn explicit_chain_keeps_modules_and_step_order() {
        let mut graph = sequence_graph(
            &json!({"s1":"box","s2":"box","s3":"box"}),
            &["Model", "Prune", "Compact model"],
            &["box".into()],
        )
        .unwrap();
        let original = graph.clone();
        mark_sequence(&mut graph);
        assert_eq!(graph.nodes[0].role, "input");
        assert_eq!(graph.nodes[2].role, "output");
        assert_eq!(graph.nodes[1], original.nodes[1]);
        assert_eq!(graph.edges, original.edges);
        graph.nodes[0].role = "model".into();
        mark_sequence(&mut graph);
        assert_eq!(graph.nodes[0].role, "model");
    }

    #[test]
    fn derived_data_continues_the_primary_path_without_becoming_a_second_source() {
        let g = parse(&[
            ("input", &[], &[]),
            ("op", &[1], &[]),
            ("data", &[2], &[]),
            ("data", &[], &[]),
            ("model", &[3, 4], &[]),
            ("output", &[5], &[]),
        ])
        .unwrap();
        assert_eq!(g.edges[2].kind, EdgeKind::Data);
        assert_eq!(g.edges[3].kind, EdgeKind::Side);
        assert_eq!(crate::story::inspect(&g).ends, ["n6"]);
        for role in ["input", "gt"] {
            assert!(
                parse(&[
                    ("input", &[], &[]),
                    (role, &[1], &[]),
                    ("output", &[2], &[])
                ])
                .is_err()
            );
        }
    }

    #[test]
    fn supervision_only_applies_to_an_explicit_loss() {
        let g = parse(&[
            ("input", &[], &[]),
            ("gt", &[], &[]),
            ("loss", &[1, 2], &[]),
            ("op", &[1, 2], &[]),
            ("output", &[4], &[]),
        ])
        .unwrap();
        assert_eq!(g.edges[1].kind, EdgeKind::Supervision);
        assert_eq!(g.edges[3].kind, EdgeKind::Side);
    }

    #[test]
    fn output_can_be_consumed_by_later_phases() {
        let g = parse(&[
            ("input", &[], &[]),
            ("output", &[1], &[]),
            ("model", &[2], &[]),
            ("output", &[3], &[]),
        ])
        .unwrap();
        assert_eq!(crate::story::inspect(&g).ends, ["n4"]);
        assert_eq!(g.nodes[1].role, "output");
        assert!(
            parse(&[
                ("input", &[], &[]),
                ("output", &[1], &[]),
                ("model", &[2], &[]),
                ("input", &[], &[]),
                ("output", &[4], &[3])
            ])
            .is_err()
        );
    }
    #[test]
    fn reject_misleading_entry_or_terminal_or_crossed_control() {
        assert!(parse(&[("model", &[], &[]), ("output", &[1], &[])]).is_err());
        assert!(
            parse(&[
                ("input", &[], &[]),
                ("model", &[], &[1]),
                ("output", &[2], &[])
            ])
            .is_err()
        );
        assert!(
            parse(&[
                ("input", &[], &[]),
                ("output", &[1], &[]),
                ("op", &[2], &[])
            ])
            .is_err()
        );
        assert!(parse(&[("input", &[], &[]), ("output", &[1], &[1])]).is_err());
        assert!(
            parse(&[
                ("input", &[], &[]),
                ("model", &[1], &[]),
                ("input", &[], &[]),
                ("output", &[3], &[2])
            ])
            .is_err()
        );
        assert!(
            parse(&[
                ("input", &[], &[]),
                ("model", &[1], &[]),
                ("input", &[], &[]),
                ("model", &[3], &[]),
                ("output", &[2, 4], &[])
            ])
            .is_ok()
        );
    }
}
