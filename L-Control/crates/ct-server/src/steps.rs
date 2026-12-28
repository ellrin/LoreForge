//! Every app's model steps, read from the apps' own `tasks.toml` at build time, so L-Control shows them
//! without the apps running. It keeps no list of its own: a step added to an app is here after the next build.

use lore_llm::TaskTable;
use serde_json::{Value, json};

pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    toml: &'static [&'static str],
}

/// The tools several apps carry are no app: each of their steps is shown once, in the app where the user meets it.
struct Tool {
    app: &'static str,
    group: &'static str,
    /// Only the steps whose id starts with this.
    prefix: &'static str,
    toml: &'static str,
}

macro_rules! tasks {
    ($($p:literal),+) => { &[$(include_str!(concat!("../../../../", $p, "/tasks.toml"))),+] };
}

/// In the order of the website.
pub const APPS: &[App] = &[
    App { id: "pc", name: "L-Paper", toml: tasks!("L-Paper/crates/server") },
    App { id: "sc", name: "L-Slide", toml: tasks!("L-Slide/crates/server") },
    App { id: "kb", name: "L-Brain", toml: tasks!("L-Brain/crates/server") },
    App { id: "lr", name: "L-Reader", toml: tasks!("L-Reader/crates/server") },
    App { id: "le", name: "L-Echo", toml: tasks!("L-Echo/crates/server") },
    App { id: "ls", name: "L-Shelf", toml: tasks!("L-Shelf/crates/server") },
    App { id: "ch", name: "L-Chron", toml: tasks!("L-Chron/crates/server") },
    App { id: "lc", name: "L-Council", toml: tasks!("L-Council/crates/server") },
    App { id: "crs", name: "L-Course", toml: tasks!("L-Course/crates/crs-server/src") },
    App { id: "lb", name: "L-Lab", toml: tasks!("L-Lab/crates/lb-server") },
];

const FLOW: &str = include_str!("../../../../commons/crates/lore-flow/tasks.toml");
const TOOLS: &[Tool] = &[
    Tool { app: "sc", group: "流程圖", prefix: "sc-", toml: FLOW },
    Tool { app: "pc", group: "流程圖", prefix: "flow-", toml: FLOW },
    Tool { app: "pc", group: "繪圖", prefix: "", toml: include_str!("../../../../commons/crates/lore-plot/tasks.toml") },
    Tool { app: "pc", group: "修稿", prefix: "", toml: include_str!("../../../../commons/crates/lore-polish/tasks.toml") },
    Tool { app: "kb", group: "", prefix: "", toml: include_str!("../../../../commons/crates/lore-cards/tasks.toml") },
];

/// Steps whose model is kept in the app itself and wins over the shared file: a menu here would change nothing.
const OWN: &[&str] = &["le-chat", "lc-ghost", "lc-search", "lc-scribe"];

/// All steps in one table. An app's own definition wins over a shared one of the same id.
pub fn table() -> TaskTable {
    TOOLS.iter().map(|t| t.toml).chain(APPS.iter().rev().flat_map(|a| a.toml.iter().copied())).fold(TaskTable::default(), |t, s| t.merge(TaskTable::parse(s).expect("the app's tasks.toml parses")))
}

/// `[{ id, name, steps: [{ id, group, order, own, image }] }]`. `group` and `order` (the flow a step belongs to and
/// its place in it) are extra keys of `tasks.toml` that only L-Control reads.
pub fn list() -> Value {
    let apps = APPS.iter().map(|a| {
        let mut steps: Vec<(i64, Value)> = Vec::new();
        let own = a.toml.iter().map(|t| (*t, "", ""));
        for (text, group, prefix) in own.chain(TOOLS.iter().filter(|t| t.app == a.id).map(|t| (t.toml, t.group, t.prefix))) {
            let t: toml::Table = text.parse().expect("the app's tasks.toml parses");
            for (id, s) in t.get("task").and_then(toml::Value::as_table).into_iter().flatten().filter(|(id, _)| id.starts_with(prefix)) {
                let order = s.get("order").and_then(toml::Value::as_integer);
                steps.push((order.unwrap_or(i64::MAX), json!({
                    "id": id,
                    "group": s.get("group").and_then(toml::Value::as_str).or((!group.is_empty()).then_some(group)),
                    "order": order,
                    "own": OWN.contains(&id.as_str()),
                    "image": s.get("image").and_then(toml::Value::as_bool).unwrap_or(false),
                })));
            }
        }
        steps.sort_by_key(|(o, _)| *o);
        json!({ "id": a.id, "name": a.name, "steps": steps.into_iter().map(|(_, s)| s).collect::<Vec<_>>() })
    });
    Value::Array(apps.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_is_listed_once_and_known_to_the_engines() {
        let t = table();
        let mut seen = std::collections::BTreeSet::new();
        for a in list().as_array().unwrap() {
            assert!(!a["steps"].as_array().unwrap().is_empty(), "{}", a["name"]);
            for s in a["steps"].as_array().unwrap() {
                let id = s["id"].as_str().unwrap();
                assert!(t.task.contains_key(id) && t.task[id].label.is_some(), "{id}");
                assert!(seen.insert(id.to_string()), "{id} is in two apps");
            }
        }
        assert_eq!(seen.len(), t.task.len(), "a step is in no app: {:?}", t.task.keys().filter(|k| !seen.contains(*k)).collect::<Vec<_>>());
        assert!(OWN.iter().all(|o| seen.contains(*o)), "a step was renamed");
    }

    #[test]
    fn an_apps_own_definition_wins() {
        let kb = TaskTable::parse(APPS.iter().find(|a| a.id == "kb").unwrap().toml[0]).unwrap();
        assert_eq!(table().task["kb-summarize-card"].default, kb.task["kb-summarize-card"].default);
    }

    #[test]
    fn a_flow_has_an_order_without_gaps() {
        for a in list().as_array().unwrap() {
            let flow: Vec<i64> = a["steps"].as_array().unwrap().iter().filter_map(|s| s["order"].as_i64()).collect();
            assert_eq!(flow, (1..=flow.len() as i64).collect::<Vec<_>>(), "{}", a["name"]);
        }
    }
}
