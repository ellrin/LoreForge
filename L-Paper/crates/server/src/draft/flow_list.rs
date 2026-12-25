//! The list a paper's workflow figure is drawn from: the nouns (data, models, predictions, metrics)
//! and the verbs between them. The model fills it with words, the author confirms it, and
//! [`dsl`] turns it into the figure text by rule. Nothing else is drawn.
//!
//! The shape carries the rules: a `training` entry goes from images into models only, a `test`
//! goes through models to their predictions only, a `metric` takes the predictions on a test only.
//! A model feeding a model, or a verb as a block, cannot be written.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use pc_core::compose::{json_array, json_object, json_string, Prompt};
use pc_core::draft::skeleton as sk;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) const TASK: &str = "pc-draft-flow-list";
/// The anchor of the question that confirms a list: it hangs on no paragraph.
const ANCHOR: &str = "flow:";
/// The one option of the question; typed words redraft the list instead.
pub(crate) const DRAW: &str = "照這樣畫";

// A label of more words wraps and shrinks the whole figure below readable size.
const MAX_WORDS: usize = 3;
// More blocks than this cannot keep 7 pt text in a single flat 16:9 grid; multi-module 2:1 layouts
// allow up to MAX_MULTI_MODULE_BLOCKS so two-level evaluation (internal + external) fits cleanly.
const MAX_BLOCKS: usize = 10;
const MAX_MULTI_MODULE_BLOCKS: usize = 14;
// An action written as a model's name reads as one more model the images pass through.
const ACTIONS: [&str; 10] = ["pretrain", "pre-train", "finetun", "fine-tun", "train", "compar", "evaluat", "infer", "predict", "validat"];
// Every line is a verb and says which: a bare line leaves the reader to guess what happens.
const INFER: &str = "inference";
const PREDICT: &str = "predicting";
const COMPARE: &str = "comparing";
// A model block names what the model is (its architecture), taken from the material: these are
// the words a project calls its files by, and they say nothing to a reader.
const NOT_ARCHITECTURE: [&str; 4] = ["checkpoint", "weights", "model", "arm"];
// A dashed line is training and a solid one is images or predictions travelling: drawn alike,
// training data reads as the input of inference.
const TRAIN_DASH: &str = "dash";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct FlowModule {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct FlowList {
    /// Why this study cannot be written as a list without forcing a thing into the wrong kind;
    /// empty when it can.
    #[serde(default)]
    pub cannot: String,
    /// Core scientific focus of the figure (1 concise sentence in Traditional Chinese).
    #[serde(default)]
    pub focus: String,
    /// Aspect ratio (Step 1), e.g. "2:1" (default landscape) or "16:9".
    #[serde(default)]
    pub ratio: String,
    /// Panel arrangement (Step 3): "left-to-right", "top-to-bottom", "one-over-two", "two-over-one".
    #[serde(default)]
    pub arrangement: String,
    /// 2–3 semantic modules/panels (Steps 2 & 4).
    #[serde(default)]
    pub modules: Vec<FlowModule>,
    pub models: Vec<Model>,
    pub training: Vec<Training>,
    pub tests: Vec<Test>,
    pub metrics: Vec<Metric>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Model {
    pub id: String,
    pub name: String,
    pub prediction: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Training {
    pub images: String,
    pub count: String,
    pub into: Vec<Step>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Step {
    pub model: String,
    pub action: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Test {
    pub id: String,
    pub images: String,
    pub count: String,
    pub models: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Metric {
    pub name: String,
    pub reference: String,
    pub on: Vec<String>,
}

pub(crate) fn schema() -> Value {
    let s = json_string;
    let ids = || json_array(json_string());
    let module = json_object(&[("id", s()), ("title", s()), ("role", s())]);
    let model = json_object(&[("id", s()), ("name", s()), ("prediction", s())]);
    let step = json_object(&[("model", s()), ("action", s())]);
    let training = json_object(&[("images", s()), ("count", s()), ("into", json_array(step))]);
    let test = json_object(&[("id", s()), ("images", s()), ("count", s()), ("models", ids())]);
    let metric = json_object(&[("name", s()), ("reference", s()), ("on", ids())]);
    json_object(&[
        ("cannot", s()),
        ("focus", s()),
        ("ratio", s()),
        ("arrangement", s()),
        ("modules", json_array(module)),
        ("models", json_array(model)),
        ("training", json_array(training)),
        ("tests", json_array(test)),
        ("metrics", json_array(metric)),
    ])
}

/// `material` = what is known about the study; `habits` = the author's figure preferences and
/// worked examples; `again` = the question they did not accept and what they typed.
pub(crate) fn prompt(material: &str, habits: &str, again: &str) -> Prompt {
    let system = format!(
        "Fill the list that a workflow figure of this study is drawn from. A program draws it: you pick words, never blocks, line styles or places. \
Everything you list is drawn and nothing else is. Every block is a noun (data, model, prediction, metric) and every line is a verb.\n\
First plan the author's five-step layout structure around the paper's true scientific thesis (its core key value):\n\
- `focus`: one concise sentence in Traditional Chinese (Taiwan) stating the scientific core this figure highlights (anchored in the paper's key value, e.g., cross-domain adaptation and evaluation, not merely an implementation detail).\n\
- `ratio`: aspect ratio, default \"2:1\" (wide landscape) unless the author asks otherwise.\n\
- `arrangement`: how the modules are placed — \"left-to-right\" (左右並排, default for 2:1), \"top-to-bottom\" (上下疊排), \"one-over-two\", or \"two-over-one\".\n\
- `modules`: 2 (at most 3) semantic modules (`id`: \"a\", \"b\"[, \"c\"]; `title`: short English module heading such as \"a. Non-Trauma to Trauma Adaptation\"; `role`: one concise Traditional Chinese sentence explaining what this module covers and its visual weight). Keep auxiliary setup compact and give the core scientific argument the primary space.\n\
Then list the verified content items:\n\
- `models`: each model, once. `name`: only a model noun, the architecture or the published model name, exactly as the material writes it; never an action, a nickname, the data it learnt from, \"checkpoint\" or \"model\". Models that share one architecture get the same `name`: their training data tells them apart. When the material does not say the architecture, `name` is empty; never guess it. `prediction`: what is predicted, a noun (\"Fracture scores\"), never the model's name or nickname; models that predict the same thing get the same words.\n\
- `training`: each set of images a model learns from, once, with every model it goes into and the `action` on that line, a verb ending in -ing (pretraining, fine-tuning). When the paper says what a model's starting weights were pretrained on, that set is listed too, so no model looks as if it started from nothing while another did not. Training images are not the input of inference. Weights go into a model, never into data.\n\
- `tests`: each held-out set of images the models read where the primary comparison's results or cross-domain validation of the core key value are reported, always at least one, with the ids of the models that read it. Include a held-out external validation set when the study's core thesis evaluates it alongside the main test set. A set used to develop, calibrate or choose thresholds is not a test set.\n\
- `metrics`: `name`: the measure and what it measures, never a bare \"Comparison\" and never an outcome or a finding. `on`: the ids of the test sets it is measured on; every test set is named by a metric. `reference`: the reference standard the predictions are compared with, saying which kind (\"radiologist reading\"), never only \"reference standard\".\n\
The paper's core key value says what is compared. Follow the primary comparison only: baselines used for evaluation do not make a paper a comparison study, and secondary factors are left out. \
A study of one method has one model. Steps outside the main argument (often calibration or thresholds) are not listed.\n\
Some studies cannot be written this way: no model at all, a model whose output another model reads, or models that read something other than images. Then never force a thing into another kind: leave every list empty and say why in `cannot`, one sentence in Traditional Chinese (Taiwan). Else `cannot` is empty.\n\
English paper wording for models/training/tests/metrics/module titles, one or two words per name where possible, at most {MAX_WORDS} (module titles may be up to 6 words). `count`: as the record gives it (\"n = 40\"), else empty; never invent a number. At most {MAX_MULTI_MODULE_BLOCKS} blocks across 2–3 modules (data sets + models + their predictions + metrics).\n{habits}"
    );
    Prompt { system, user: format!("{material}{again}") }
}

/// The names of one metric block, a line each; a last word they all share is written once.
/// Side by side they widen the figure until its text is under 7 pt.
fn stacked(names: &[&str]) -> String {
    let shared = names.first().and_then(|n| n.rsplit_once(' ')).map(|x| x.1).filter(|w| names.len() > 1 && names.iter().all(|n| n.rsplit_once(' ').is_some_and(|x| x.1 == *w)));
    match shared {
        Some(w) => names.iter().filter_map(|n| n.rsplit_once(' ')).map(|x| x.0).chain([w]).collect::<Vec<_>>().join("\\\\"),
        None => names.join("\\\\"),
    }
}

fn words_of(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// Words a figure may not use. A list of whole lab phrases let their words back in one at a time:
/// so each word of a term's lab side, and of an odd phrase, is barred alone and in any new
/// phrase, unless the paper wording of a term that has it uses it too.
pub(crate) fn barred(card: &pc_core::draft::card::RecordCard) -> BTreeSet<String> {
    const SMALL: [&str; 8] = ["the", "and", "for", "with", "non", "not", "per", "set"];
    // a name-sheet entry is a long paper name: its single words are ordinary ones
    let pairs = card.terms.iter().filter(|t| !t.plain).map(|t| (t.lab.as_str(), t.paper.as_str())).chain(card.odd.iter().map(|o| (o.word.as_str(), o.instead.as_str())));
    let (mut out, mut kept) = (BTreeSet::new(), BTreeSet::new());
    for (lab, plain) in pairs {
        let plain: BTreeSet<String> = words_of(plain).into_iter().collect();
        for w in words_of(lab).into_iter().filter(|w| w.chars().count() > 2 && w.chars().any(char::is_alphabetic) && !SMALL.contains(&w.as_str())) {
            if plain.contains(&w) {
                kept.insert(w);
            } else {
                out.insert(w);
            }
        }
    }
    out.retain(|w| !kept.contains(w));
    out
}

fn words(s: &str) -> usize {
    s.split_whitespace().count()
}

/// Trim, and drop what would break the figure text: quotes, backslashes and math marks.
fn clean(s: &mut String) {
    *s = s.replace(['"', '\\', '$', '@'], "").split_whitespace().collect::<Vec<_>>().join(" ");
}

impl FlowList {
    /// Parsed aspect ratio for Step 1 (`2:1` landscape by default).
    pub(crate) fn ratio_pair(&self) -> [u32; 2] {
        if let Some((a, b)) = self.ratio.trim().split_once(':')
            && let (Ok(w), Ok(h)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>())
            && w > 0
            && h > 0
        {
            return [w, h];
        }
        [2, 1]
    }

    /// Human-readable label for Step 3 arrangement.
    pub(crate) fn arrangement_zh(&self) -> &'static str {
        match self.arrangement.trim().to_lowercase().as_str() {
            "top-to-bottom" | "vertical" | "stack" | "上下" => "上下疊排",
            "one-over-two" | "上一下二" => "上一下二",
            "two-over-one" | "上二下一" => "上二下一",
            _ => "左右並排",
        }
    }

    /// Suggested lore-flow `arrange` directive for Step 3, grounded in `modules` and `arrangement`.
    pub(crate) fn arrange_directive(&self) -> String {
        let ids: Vec<&str> = if !self.modules.is_empty() {
            self.modules.iter().enumerate().map(|(i, m)| {
                if m.id.trim().is_empty() {
                    match i { 0 => "a", 1 => "b", _ => "c" }
                } else {
                    m.id.trim()
                }
            }).collect()
        } else {
            vec!["a", "b"]
        };
        match (ids.len(), self.arrangement.trim().to_lowercase().as_str()) {
            (2, "top-to-bottom" | "vertical" | "stack" | "上下") => format!("arrange {} / {}", ids[0], ids[1]),
            (3, "top-to-bottom" | "vertical" | "stack" | "上下") => format!("arrange {} / {} / {}", ids[0], ids[1], ids[2]),
            (3, "one-over-two" | "上一下二") => format!("arrange {} / {} {}", ids[0], ids[1], ids[2]),
            (3, "two-over-one" | "上二下一") => format!("arrange {} {} / {}", ids[0], ids[1], ids[2]),
            _ => format!("arrange {}", ids.join(" ")),
        }
    }

    /// The barred words this list uses, plurals too.
    pub(crate) fn uses(&self, barred: &BTreeSet<String>) -> Vec<String> {
        let mut found: Vec<String> = words_of(&self.text()).into_iter().filter(|w| barred.contains(w) || w.strip_suffix('s').is_some_and(|x| barred.contains(x))).collect();
        found.sort();
        found.dedup();
        found
    }

    /// An architecture the material does not write is not one the paper named: left empty, and
    /// the author is asked for it.
    pub(crate) fn only_named_in(&mut self, material: &str) {
        let flat = |s: &str| words_of(s).concat();
        let material = flat(material);
        for m in &mut self.models {
            if !material.contains(&flat(&m.name)) {
                m.name.clear();
            }
        }
    }

    /// Some model's architecture is not in the material.
    pub(crate) fn unnamed(&self) -> bool {
        self.models.iter().any(|m| m.name.is_empty())
    }

    /// Every word written in the figure, one per line.
    pub(crate) fn text(&self) -> String {
        let mut v: Vec<&str> = self.models.iter().flat_map(|m| [m.name.as_str(), &m.prediction]).collect();
        v.extend(self.training.iter().flat_map(|t| std::iter::once(t.images.as_str()).chain(t.into.iter().map(|s| s.action.as_str()))));
        v.extend(self.tests.iter().map(|t| t.images.as_str()));
        v.extend(self.metrics.iter().flat_map(|m| [m.name.as_str(), &m.reference]));
        v.join("\n")
    }

    fn blocks(&self) -> usize {
        self.training.len() + self.tests.len() + 2 * self.models.len() + self.metrics.len()
    }

    /// Clean the words and refuse what the rules do not allow; the reason goes back to the model.
    pub(crate) fn checked(mut self) -> Result<Self, String> {
        // A study forced into the wrong kinds is a figure of something that was not done.
        if !self.cannot.trim().is_empty() {
            return Ok(FlowList { cannot: self.cannot.trim().to_string(), ..Default::default() });
        }
        clean(&mut self.focus);
        clean(&mut self.ratio);
        clean(&mut self.arrangement);
        if self.modules.len() > 3 {
            return Err(format!("at most 3 modules (got {}): keep 2–3 semantic panels", self.modules.len()));
        }
        for (idx, m) in self.modules.iter_mut().enumerate() {
            clean(&mut m.id);
            if m.id.is_empty() {
                m.id = match idx { 0 => "a", 1 => "b", _ => "c" }.into();
            }
            clean(&mut m.title);
            clean(&mut m.role);
        }
        for m in &mut self.models {
            clean(&mut m.name);
            clean(&mut m.prediction);
        }
        for t in &mut self.training {
            clean(&mut t.images);
            clean(&mut t.count);
            t.into.iter_mut().for_each(|s| clean(&mut s.action));
        }
        for t in &mut self.tests {
            clean(&mut t.images);
            clean(&mut t.count);
        }
        for m in &mut self.metrics {
            clean(&mut m.name);
            clean(&mut m.reference);
        }
        // Without test data and a metric on it, a result says nothing about which data it is from.
        if self.models.is_empty() || self.tests.is_empty() || self.metrics.is_empty() {
            return Err("models, tests and metrics each need at least one entry".into());
        }
        let names = self.models.iter().flat_map(|m| (!m.name.is_empty()).then_some(&m.name).into_iter().chain([&m.prediction]))
            .chain(self.training.iter().map(|t| &t.images))
            .chain(self.tests.iter().map(|t| &t.images))
            .chain(self.metrics.iter().map(|m| &m.name));
        for n in names {
            if n.is_empty() || words(n) > MAX_WORDS {
                return Err(format!("every name is 1 to {MAX_WORDS} words: \"{n}\""));
            }
        }
        for (i, m) in self.models.iter().enumerate() {
            let name = words_of(&m.name);
            if name.iter().any(|w| ACTIONS.iter().any(|a| w.starts_with(a))) || m.name.to_lowercase().contains("pre-train") || m.name.to_lowercase().contains("fine-tun") {
                return Err(format!("a model's name is a noun, not an action: \"{}\"", m.name));
            }
            // the data a model learnt from is on its dashed line; in its name it is a nickname
            let learnt: BTreeSet<String> = self.training.iter().filter(|t| t.into.iter().any(|s| s.model == m.id)).flat_map(|t| words_of(&t.images)).collect();
            if name.iter().any(|w| NOT_ARCHITECTURE.contains(&w.as_str()) || learnt.contains(w)) {
                return Err(format!("a model block holds only its architecture noun, or nothing: \"{}\"", m.name));
            }
            // a prediction is named by what is predicted
            let said = m.prediction.to_lowercase();
            if self.models.iter().any(|o| !o.name.is_empty() && said.contains(&o.name.to_lowercase())) {
                return Err(format!("name what is predicted, not the model: \"{}\"", m.prediction));
            }
            // one model's own starting data as an adjective is its nickname too
            let own: BTreeSet<String> = self.training.iter().filter(|t| t.into.len() == 1 && t.into[0].model == m.id && self.models.len() > 1).flat_map(|t| words_of(&t.images)).collect();
            let common: BTreeSet<String> = self.metrics.iter().flat_map(|x| words_of(&x.name)).chain(self.tests.iter().flat_map(|x| words_of(&x.images))).chain(self.training.iter().enumerate().filter(|(_, t)| t.into.len() > 1 || self.models.iter().position(|o| o.id == t.into[0].model) != Some(i)).flat_map(|(_, t)| words_of(&t.images))).collect();
            if words_of(&m.prediction).iter().any(|w| own.contains(w) && !common.contains(w)) {
                return Err(format!("name what is predicted, not what the model learnt from: \"{}\"", m.prediction));
            }
        }
        for m in &self.metrics {
            // A bare "Comparison" does not say what is compared.
            if m.name.to_lowercase().starts_with("comparison") {
                return Err("name the measure, not \"Comparison\"".into());
            }
            if m.reference.is_empty() || words(&m.reference) > MAX_WORDS + 1 {
                return Err("each metric names its reference standard in a few words".into());
            }
        }
        let ids: BTreeSet<&str> = self.models.iter().map(|m| m.id.as_str()).collect();
        if ids.len() != self.models.len() {
            return Err("model ids must differ".into());
        }
        let known = |id: &str| ids.contains(id);
        for t in &self.training {
            if t.into.is_empty() || t.into.iter().any(|s| !known(&s.model)) {
                return Err(format!("training \"{}\" goes into listed models", t.images));
            }
            if t.into.iter().any(|s| words(&s.action) == 0 || words(&s.action) > 2 || !s.action.ends_with("ing")) {
                return Err(format!("the action on the line from \"{}\" is a verb ending in -ing", t.images));
            }
        }
        for t in &self.tests {
            if t.models.is_empty() || t.models.iter().any(|m| !known(m)) {
                return Err(format!("test \"{}\" is read by listed models", t.images));
            }
            if self.training.iter().any(|x| x.images.eq_ignore_ascii_case(&t.images)) {
                return Err(format!("training images are not the input of inference: \"{}\" is in both", t.images));
            }
        }
        // One model is drawn once: the same name learning from the same images is the same model.
        let mut drawn = BTreeSet::new();
        for m in &self.models {
            if !self.tests.iter().any(|t| t.models.contains(&m.id)) {
                return Err(format!("model \"{}\" reads no test set", m.name));
            }
            let learns: Vec<(usize, &str)> = self.training.iter().enumerate().flat_map(|(i, t)| t.into.iter().filter(|s| s.model == m.id).map(move |s| (i, s.action.as_str()))).collect();
            if !drawn.insert((m.name.to_lowercase(), learns)) {
                return Err(format!("model \"{}\" is listed twice", m.name));
            }
        }
        // A data set is drawn once, whatever shares it.
        let mut data = BTreeSet::new();
        for d in self.training.iter().map(|t| &t.images).chain(self.tests.iter().map(|t| &t.images)) {
            if !data.insert(d.to_lowercase()) {
                return Err(format!("data \"{d}\" is listed twice"));
            }
        }
        let tests: BTreeSet<&str> = self.tests.iter().map(|t| t.id.as_str()).collect();
        if tests.len() != self.tests.len() || self.metrics.iter().any(|m| m.on.is_empty() || m.on.iter().any(|t| !tests.contains(t.as_str()))) {
            return Err("each metric is measured on listed test sets".into());
        }
        if self.tests.iter().any(|t| !self.metrics.iter().any(|m| m.on.contains(&t.id))) {
            return Err("every test set is named by a metric".into());
        }
        let max_blocks = if self.modules.is_empty() { MAX_BLOCKS } else { MAX_MULTI_MODULE_BLOCKS };
        if self.blocks() > max_blocks {
            return Err(format!("{} blocks, at most {max_blocks}: keep only the primary comparison", self.blocks()));
        }
        Ok(self)
    }

    /// The metric blocks. Measures on the same test sets against the same reference share one:
    /// a block each draws every comparing line again, and the lines and their verbs pile up.
    fn results(&self) -> Vec<(Vec<&str>, &[String], &str)> {
        let mut out: Vec<(Vec<&str>, &[String], &str)> = Vec::new();
        for m in &self.metrics {
            let same = |on: &[String]| on.len() == m.on.len() && on.iter().all(|t| m.on.contains(t));
            match out.iter_mut().find(|r| same(r.1) && r.2.eq_ignore_ascii_case(&m.reference)) {
                Some(r) => r.0.push(&m.name),
                None => out.push((vec![&m.name], &m.on, &m.reference)),
            }
        }
        out
    }

    /// The figure text. Left to right is inference, up and down is training: test data alone in
    /// the first column, models with their training data above and below them in the second,
    /// predictions, then results. `paths` = a fill and line colour for each compared model (none:
    /// no colour); what the models share stays neutral.
    pub(crate) fn dsl(&self, paths: &[(String, String)]) -> String {
        let n = self.models.len();
        let at = |id: &str| self.models.iter().position(|m| m.id == id).unwrap_or(0);
        let mine = |t: &Training| t.into.iter().map(|s| at(&s.model)).collect::<BTreeSet<_>>();
        let own = |m: usize| (0..self.training.len()).filter(|&i| mine(&self.training[i]) == BTreeSet::from([m])).collect::<Vec<_>>();
        let shared: Vec<usize> = (0..self.training.len()).filter(|&i| mine(&self.training[i]).len() != 1).collect();
        // rows of the second column, top to bottom: a row of training sets, or a model
        let (mut row, mut train_row, mut model_row) = (0, vec![0; self.training.len()], vec![0; n]);
        let mut sets = |ids: &[usize], row: &mut usize| {
            if !ids.is_empty() {
                ids.iter().for_each(|&i| train_row[i] = *row);
                *row += 1;
            }
        };
        for m in 0..n {
            let mine = own(m);
            // one model: half of its sets above it, the rest below; the last of several: below
            let (above, below) = match m {
                _ if n == 1 => mine.split_at(mine.len().div_ceil(2)),
                _ if m + 1 == n => mine.split_at(0),
                _ => mine.split_at(mine.len()),
            };
            sets(above, &mut row);
            model_row[m] = row;
            row += 1;
            sets(below, &mut row);
            // what several models learn from stands between the first two
            if m == 0 {
                sets(&shared, &mut row);
            }
        }
        let middle = (model_row[0] + model_row[n - 1]) / 2;

        let mut out = String::from("fig workflow\n");
        let caption = |c: &str| if c.is_empty() { String::new() } else { format!(" caption=\"{c}\"") };
        let paint = |m: usize| if n > 1 { paths.get(m % paths.len().max(1)).map_or(String::new(), |(f, l)| format!(" fill={f} line={l}")) } else { String::new() };
        let ink = |m: usize| if n > 1 { paths.get(m % paths.len().max(1)).map_or(String::new(), |(_, l)| format!(" color={l}")) } else { String::new() };
        for (k, t) in self.tests.iter().enumerate() {
            out += &format!("e{k}: image \"{}\"{} look=photo col=0 lane={}\n", t.images, caption(&t.count), middle + k);
        }
        for (i, t) in self.training.iter().enumerate() {
            out += &format!("t{i}: image \"{}\"{} look=photo col=1 lane={}\n", t.images, caption(&t.count), train_row[i]);
        }
        // one model is one block; words in a model shape are its noun only
        for (m, model) in self.models.iter().enumerate() {
            out += &format!("m{m}: encoder \"{}\" col=1 lane={}{}\n", model.name, model_row[m], paint(m));
            out += &format!("p{m}: box \"{}\" col=2 lane={}{}\n", model.prediction.replace(' ', "\\\\"), model_row[m], paint(m));
        }
        // each result says which data it is measured on, and what it is compared with
        // (no block holds a finding or a conclusion: in the figure it reads as settled before the Results are read)
        let results = self.results();
        for (k, (names, on, reference)) in results.iter().enumerate() {
            let on: Vec<String> = self.tests.iter().filter(|t| on.contains(&t.id)).map(|t| format!("on {}", t.images)).collect();
            out += &format!("r{k}: box \"{}\" caption=\"{}\\\\vs {}\" col=3 lane={}\n", stacked(names), on.join("\\\\"), reference, middle + k);
        }
        for (i, t) in self.training.iter().enumerate() {
            for s in &t.into {
                let m = at(&s.model);
                let colour = if mine(t).len() == 1 { ink(m) } else { String::new() };
                out += &format!("t{i} -> m{m} : data \"{}\" dash={TRAIN_DASH}{colour}\n", s.action);
            }
        }
        for (k, t) in self.tests.iter().enumerate() {
            for m in &t.models {
                out += &format!("e{k} -> m{} : data \"{INFER}\"\n", at(m));
            }
        }
        for m in 0..n {
            out += &format!("m{m} -> p{m} : data \"{PREDICT}\"{}\n", ink(m));
        }
        for (k, (_, on, _)) in results.iter().enumerate() {
            for (m, model) in self.models.iter().enumerate() {
                if self.tests.iter().any(|t| on.contains(&t.id) && t.models.contains(&model.id)) {
                    out += &format!("p{m} -> r{k} : data \"{COMPARE}\"\n");
                }
            }
        }
        out
    }

    /// The list as the author reads it before the figure is drawn.
    pub(crate) fn question(&self) -> String {
        // two models of one architecture are told apart by what only one of them learns from
        let name = |id: &str| {
            let Some(m) = self.models.iter().find(|m| m.id == id) else { return String::new() };
            let base = if m.name.is_empty() { "（架構不明）" } else { m.name.as_str() };
            if self.models.iter().filter(|o| o.name == m.name).count() < 2 {
                return base.to_string();
            }
            let own = self.training.iter().find(|t| t.into.len() == 1 && t.into[0].model == id);
            format!("{base}〔{}〕", own.map_or(id, |t| t.images.as_str()))
        };
        let n = |c: &str| if c.is_empty() { String::new() } else { format!("（{c}）") };
        let mut q = String::from("流程圖還沒畫，要等你確認這份設計與清單。");
        if !self.focus.is_empty() || !self.modules.is_empty() || !self.ratio.is_empty() {
            let [rw, rh] = self.ratio_pair();
            q += &format!("\n版面設計（五步驟）\n・比例：{rw}:{rh}｜排列：{}", self.arrangement_zh());
            if !self.focus.is_empty() {
                q += &format!("\n・圖面重心：{}", self.focus);
            }
            for (i, m) in self.modules.iter().enumerate() {
                let heading = if m.title.is_empty() { format!("Module {}", i + 1) } else { m.title.clone() };
                if m.role.is_empty() {
                    q += &format!("\n・模組 {}：{heading}", i + 1);
                } else {
                    q += &format!("\n・模組 {}：{heading} — {}", i + 1, m.role);
                }
            }
        }
        q += "\n訓練（虛線）";
        for t in &self.training {
            let into: Vec<String> = t.into.iter().map(|s| format!("{}：{}", name(&s.model), s.action)).collect();
            q += &format!("\n・{}{} → {}", t.images, n(&t.count), into.join("；"));
        }
        if self.training.is_empty() {
            q += "\n・沒有";
        }
        q += "\n判讀（實線）";
        for t in &self.tests {
            for id in &t.models {
                let p = self.models.iter().find(|m| &m.id == id).map_or("", |m| m.prediction.as_str());
                q += &format!("\n・{}{} → {} → {p}", t.images, n(&t.count), name(id));
            }
        }
        q += "\n比較";
        for m in &self.metrics {
            let on: Vec<&str> = self.tests.iter().filter(|t| m.on.contains(&t.id)).map(|t| t.images.as_str()).collect();
            q += &format!("\n・{}：在 {} 上，和 {} 比", m.name, on.join("、"), m.reference);
        }
        if self.unnamed() {
            q += "\n資料裡找不到模型的架構。打字告訴我，我再列一次。";
        } else {
            q += "\n（若要改圖面重心、比例、模組拆分或排法，直接打字告訴我即可。）";
        }
        q
    }
}

// ── the question ─────────────────────────────────────────

/// The float label a flow question is about.
pub(crate) fn label_of(anchor: &str) -> Option<&str> {
    anchor.strip_prefix(ANCHOR)
}

/// Put the question on the skeleton, in place of any earlier one for this figure.
pub(crate) fn ask(k: &mut sk::Skeleton, label: &str, stored: &Stored) {
    let anchor = format!("{ANCHOR}{label}");
    let mut text = stored.list.question();
    if !stored.note.is_empty() {
        text += &format!("\n{}", stored.note);
    }
    // nothing to accept while an architecture is missing: the answer is typed
    let options = sk::options(if stored.list.unnamed() { vec![] } else { vec![DRAW.to_string()] });
    if let Some(t) = k.threads.iter_mut().find(|t| t.anchor == anchor) {
        t.options = options.clone();
        t.status = "open".into();
        t.conclusion.clear();
        t.question = text.clone();
        t.messages.push(sk::Msg { who: "ai".into(), text });
        return;
    }
    k.add_thread(sk::Thread { anchor, kind: "choice".into(), status: "open".into(), question: text.clone(), options, messages: vec![sk::Msg { who: "ai".into(), text }], ..Default::default() });
}

/// The question is waiting to be answered (or its answer to be read).
pub(crate) fn asking(k: &sk::Skeleton, label: &str) -> bool {
    k.threads.iter().any(|t| label_of(&t.anchor) == Some(label) && matches!(t.status.as_str(), "open" | "answered"))
}

// ── storage ──────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Stored {
    pub list: FlowList,
    #[serde(default)]
    pub confirmed: bool,
    /// What the author should know before confirming (text too small as listed).
    #[serde(default)]
    pub note: String,
    /// [`made_from`] of what the list was drafted from: changed, it is asked again.
    #[serde(default)]
    pub from: String,
    /// The figure on disk was drawn from this list.
    #[serde(default)]
    pub drawn: bool,
}

/// What a list is made from: the card, the methods and the take-home message. Floats are left
/// out of the methods, or placing the figure there would ask about its own list again.
pub(crate) fn made_from(card: &str, methods: &str, takeaway: &str) -> String {
    let mut rest = methods;
    let mut text = String::new();
    while let Some(at) = ["\\begin{figure", "\\begin{table"].iter().filter_map(|x| rest.find(x)).min() {
        text += &rest[..at];
        let close = if rest[at..].starts_with("\\begin{figure") { "\\end{figure" } else { "\\end{table" };
        rest = rest[at..].find(close).map_or("", |end| &rest[at + end + close.len()..]);
        rest = rest.trim_start_matches(['*', '}']);
    }
    text += rest;
    let methods = text.split_whitespace().collect::<Vec<_>>().join(" ");
    pc_core::draft::session::content_hash(format!("{card}\u{0}{methods}\u{0}{}", takeaway.trim()).as_bytes())
}

const FILE: &str = "flow-lists.json";

pub(crate) fn stored(draft_dir: &Path, label: &str) -> Option<Stored> {
    all(draft_dir).remove(label)
}

pub(super) fn all(draft_dir: &Path) -> BTreeMap<String, Stored> {
    std::fs::read_to_string(draft_dir.join(FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub(crate) fn store(draft_dir: &Path, label: &str, value: Stored) -> Result<(), String> {
    let mut v = all(draft_dir);
    v.insert(label.into(), value);
    let json = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    pc_core::paper::write_atomic(&draft_dir.join(FILE), &json).map_err(|e| format!("流程圖清單存不進去：{e}"))
}

pub(crate) fn mark_drawn(draft_dir: &Path, label: &str) -> Result<(), String> {
    let Some(mut x) = stored(draft_dir, label) else { return Ok(()) };
    x.drawn = true;
    store(draft_dir, label, x)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use lore_flow::spec::{EdgeKind, Graph};

    pub(crate) fn two_starts() -> FlowList {
        let model = |id: &str, name: &str| Model { id: id.into(), name: name.into(), prediction: "Fracture scores".into() };
        let step = |model: &str, action: &str| Step { model: model.into(), action: action.into() };
        FlowList {
            cannot: String::new(),
            models: vec![model("a", "Zorp"), model("b", "Wug")],
            training: vec![
                Training { images: "Web photos".into(), count: "n = 90".into(), into: vec![step("a", "pretraining")] },
                Training { images: "Clinic films".into(), count: String::new(), into: vec![step("a", "fine-tuning"), step("b", "fine-tuning")] },
            ],
            tests: vec![Test { id: "t".into(), images: "Later films".into(), count: "n = 40".into(), models: vec!["a".into(), "b".into()] }],
            metrics: vec![Metric { name: "AUROC".into(), reference: "expert reading".into(), on: vec!["t".into()] }],
            ..Default::default()
        }
    }

    fn graph(list: &FlowList) -> Graph {
        lore_flow::dsl::parse_with(&list.dsl(&[]), &[]).unwrap()
    }

    #[test]
    fn blocks_are_nouns_lines_are_named_verbs_and_models_never_feed_models() {
        let g = graph(&two_starts().checked().unwrap());
        let module = |id: &str| g.nodes.iter().find(|n| n.id == id).unwrap().module.clone();
        assert_eq!(g.nodes.len(), two_starts().blocks(), "everything on the list, nothing else");
        // test data, training data, models, predictions, metrics: there is no conclusion block
        assert!(g.nodes.iter().all(|n| n.id.starts_with(['e', 't', 'm', 'p', 'r'])));
        assert!(g.edges.iter().all(|e| !e.label.is_empty()), "every line names its action");
        for e in &g.edges {
            let (from, to) = (module(&e.from), module(&e.to));
            assert!(!(from == "encoder" && to == "encoder"), "a model never feeds a model");
            if to == "encoder" {
                assert_eq!(from, "image", "a model reads or learns from images; weights enter a model only");
            }
            if from == "encoder" {
                assert!(e.to.starts_with('p') && e.kind == EdgeKind::Data, "out of a model comes its prediction");
            }
            // dashed is training, into a model; solid is images or predictions travelling
            assert_eq!(e.from.starts_with('t'), e.dash.is_some(), "{e:?}");
            assert_eq!(e.kind, EdgeKind::Data, "{e:?}");
            assert!(!e.from.starts_with('t') || to == "encoder");
            // the metric follows the predictions
            assert_eq!(e.to.starts_with('r'), e.from.starts_with('p'), "{e:?}");
        }
        assert_eq!(g.nodes.iter().filter(|n| n.module == "encoder").count(), 2, "one model is drawn once");
        assert_eq!(g.nodes.iter().filter(|n| n.label == "Clinic films").count(), 1, "a shared step is drawn once");
        let col = |id: &str| g.nodes.iter().find(|n| n.id == id).unwrap().num("col").unwrap();
        assert!(col("e0") < col("m0") && col("m0") < col("p0") && col("p0") < col("r0"), "left in, right out");
        assert!(g.nodes.iter().all(|n| n.id.starts_with('e') == (col(&n.id) == 0.0)), "nothing shares the test column");
        assert!(col("t0") == col("m0") && col("t1") == col("m0"), "training data stands above or below its model");
        let lane = |id: &str| g.nodes.iter().find(|n| n.id == id).unwrap().num("lane").unwrap();
        assert!(lane("t0") < lane("m0"), "a model's own training set stands above it");
        assert!(lane("m0") < lane("t1") && lane("t1") < lane("m1"), "what the paths share sits between them");
        assert!(lane("m0") == lane("p0") && lane("m1") == lane("p1"));
        let r = g.nodes.iter().find(|n| n.id == "r0").unwrap();
        assert!(r.caption.contains("on Later films") && r.caption.contains("vs expert reading"), "which data, against what");
        // two measures on the same data against the same reference: one block, not two sets of lines
        let mut two = two_starts();
        two.metrics.push(Metric { name: "Recall".into(), ..two.metrics[0].clone() });
        let g2 = graph(&two);
        assert_eq!((g2.nodes.len(), g2.edges.len()), (g.nodes.len(), g.edges.len()));
        assert!(g2.nodes.iter().any(|n| n.label.contains("AUROC") && n.label.contains("Recall")));
        assert_eq!(stacked(&["Left AUROC", "Right AUROC"]), r"Left\\Right\\AUROC");
        assert_eq!(stacked(&["AUROC", "Recall"]), r"AUROC\\Recall");
        let q = two_starts().question();
        assert!(q.contains("Web photos（n = 90） → Zorp：pretraining") && q.contains("還沒畫") && q.contains("AUROC"), "{q}");
    }

    fn model(id: &str, name: &str) -> Model {
        Model { id: id.into(), name: name.into(), prediction: "Fracture scores".into() }
    }

    fn learns(images: &str, action: &str, into: &[&str]) -> Training {
        Training { images: images.into(), count: String::new(), into: into.iter().map(|m| Step { model: (*m).into(), action: action.into() }).collect() }
    }

    /// One proposed method trained in stages.
    pub(crate) fn one_method() -> FlowList {
        FlowList {
            cannot: String::new(),
            models: vec![model("a", "Blorp")],
            training: vec![learns("Source pictures", "pretraining", &["a"]), learns("Target pictures", "fine-tuning", &["a"]), learns("Hard pictures", "retraining", &["a"])],
            tests: vec![Test { id: "t".into(), images: "New pictures".into(), count: "n = 7".into(), models: vec!["a".into()] }],
            metrics: vec![Metric { name: "Dice".into(), reference: "manual masks".into(), on: vec!["t".into()] }],
            ..Default::default()
        }
    }

    /// Three methods compared on two test sets.
    pub(crate) fn three_methods() -> FlowList {
        let test = |id: &str, images: &str| Test { id: id.into(), images: images.into(), count: String::new(), models: vec!["a".into(), "b".into(), "c".into()] };
        FlowList {
            cannot: String::new(),
            models: vec![model("a", "Zorp"), model("b", "Wug"), model("c", "Fep")],
            training: vec![learns("Shared scans", "training", &["a", "b", "c"])],
            tests: vec![test("t", "Inside scans"), test("u", "Outside scans")],
            metrics: vec![Metric { name: "Accuracy".into(), reference: "expert reading".into(), on: vec!["t".into(), "u".into()] }],
            ..Default::default()
        }
    }

    #[test]
    fn each_compared_path_has_its_colour_and_shared_data_none() {
        let paths = [("AAAAAA".to_string(), "111111".to_string()), ("BBBBBB".to_string(), "222222".to_string())];
        let g = lore_flow::dsl::parse_with(&two_starts().dsl(&paths), &[]).unwrap();
        let fill = |id: &str| g.nodes.iter().find(|n| n.id == id).unwrap().str("fill").map(str::to_string);
        assert_eq!((fill("m0"), fill("p0")), (Some("AAAAAA".into()), Some("AAAAAA".into())));
        assert_eq!((fill("m1"), fill("t1"), fill("e0")), (Some("BBBBBB".into()), None, None));
        let colour = |from: &str, to: &str| g.edges.iter().find(|e| e.from == from && e.to == to).unwrap().color.clone();
        assert_eq!((colour("t0", "m0"), colour("m1", "p1")), ("111111".into(), "222222".into()));
        assert!(colour("t1", "m0").is_empty() && colour("e0", "m1").is_empty(), "shared data is neutral");
        assert!(!one_method().dsl(&paths).contains("fill="), "one path needs no colour");
    }

    #[test]
    fn a_model_block_is_its_architecture_from_the_material_or_is_asked_for() {
        let mut l = two_starts();
        l.models[1].name = "Zorp".into();
        let mut l = l.checked().expect("two models may share one architecture");
        let q = l.question();
        assert!(q.contains("Zorp〔Web photos〕"), "their data tells them apart: {q}");
        l.only_named_in("The backbone was a zorp.");
        assert!(!l.unnamed());
        l.only_named_in("No architecture is written here.");
        assert!(l.unnamed() && l.models.iter().all(|m| m.name.is_empty()), "never made up");
        assert!(l.question().contains("打字告訴我"));
        let mut k = sk::Skeleton::default();
        ask(&mut k, "fig:flow", &Stored { list: l.clone(), ..Default::default() });
        assert!(k.threads[0].options.is_empty(), "nothing to accept until it is typed");
        ask(&mut k, "fig:flow", &Stored { list: two_starts(), ..Default::default() });
        assert_eq!(k.threads[0].options.len(), 1);
        l.clone().checked().expect("an unnamed model is listed, and asked about");
    }

    #[test]
    fn a_lab_word_does_not_come_back_alone_or_in_a_new_phrase() {
        use pc_core::draft::card::{OddWord, RecordCard, Term};
        let term = |lab: &str, paper: &str| Term { lab: lab.into(), paper: paper.into(), ..Default::default() };
        let card = RecordCard {
            terms: vec![term("Q1-ZIBBLE", "this study"), term("arm (i)", "zibble pretrained model"), term("locked test", "held-out test set")],
            odd: vec![OddWord { word: "glorp head".into(), instead: "classifier head".into(), why: String::new() }],
            ..Default::default()
        };
        let barred = barred(&card);
        for w in ["zibble", "arm", "glorp", "locked"] {
            assert!(barred.contains(w), "{w}: {barred:?}");
        }
        assert!(!barred.contains("test") && !barred.contains("head"), "the paper wording of that term uses them: {barred:?}");
        let mut l = two_starts();
        l.models[0].prediction = "Zibble outputs".into();
        l.tests[0].images = "Glorps".into();
        assert_eq!(l.uses(&barred), ["glorps", "zibble"]);
    }

    #[test]
    fn a_list_is_asked_again_when_what_it_was_made_from_changes() {
        let methods = "We used Zorp.\n\\begin{figure*}[t]\n\\caption{x}\n\\end{figure*}\nThen Wug.";
        let now = made_from("card", methods, "take");
        assert_eq!(now, made_from("card", "We used Zorp. Then Wug.", " take "), "the placed figure is no change");
        assert!(now != made_from("card 2", methods, "take") && now != made_from("card", "We used Wug.", "take") && now != made_from("card", methods, "other"));
    }

    #[test]
    fn studies_of_other_shapes_are_listed_and_drawn_by_the_same_rules() {
        for list in [two_starts(), one_method(), three_methods()] {
            let list = list.checked().unwrap();
            let g = graph(&list);
            assert_eq!(g.nodes.len(), list.blocks());
            let cell = |n: &lore_flow::spec::Node| (n.num("col").unwrap() as i64, n.num("lane").unwrap() as i64);
            let alone: Vec<_> = g.nodes.iter().filter(|n| !n.id.starts_with('t')).collect();
            assert_eq!(alone.iter().map(|n| cell(n)).collect::<BTreeSet<_>>().len(), alone.len(), "one block to a cell, but sets side by side: {}", list.dsl(&[]));
            for e in &g.edges {
                assert!(!(e.from.starts_with('m') && e.to.starts_with('m')), "a model never feeds a model");
                assert_eq!(e.from.starts_with('t'), e.dash.is_some());
                assert!(!e.label.is_empty());
            }
        }
    }

    #[test]
    fn a_study_the_kinds_cannot_carry_is_said_not_forced() {
        let l = FlowList { cannot: " 沒有模型。 ".into(), ..Default::default() }.checked().unwrap();
        assert_eq!(l.cannot, "沒有模型。");
        assert!(l.models.is_empty());
    }

    #[test]
    fn what_the_rules_forbid_is_refused() {
        let bad = |f: fn(&mut FlowList)| {
            let mut l = two_starts();
            f(&mut l);
            l.checked().unwrap_err()
        };
        assert!(bad(|l| l.tests.clear()).contains("at least one"), "test data is always drawn");
        assert!(bad(|l| l.models[0].name = "Fine-Tuning".into()).contains("not an action"));
        assert!(bad(|l| l.models[0].name = "Pretrained Zorp".into()).contains("not an action"));
        assert!(bad(|l| l.training[0].into[0].action = "weights".into()).contains("verb"));
        assert!(bad(|l| l.training[0].into[0].model = "Clinic films".into()).contains("listed models"), "weights never enter data");
        assert!(bad(|l| l.tests[0].images = "Clinic films".into()).contains("not the input of inference"));
        assert!(bad(|l| l.models[0].name = "Web checkpoint".into()).contains("architecture noun"), "no nickname");
        assert!(bad(|l| l.models[0].name = "Clinic Zorp".into()).contains("architecture noun"), "the data is on the dashed line");
        assert!(bad(|l| l.models[0].prediction = "Zorp scores".into()).contains("not the model"));
        assert!(bad(|l| l.models[0].prediction = "Web scores".into()).contains("learnt from"));
        assert!(bad(|l| l.metrics[0].on.clear()).contains("listed test sets"));
        assert!(bad(|l| l.metrics[0].name = "Comparison".into()).contains("measure"), "no bare comparison");
        assert!(bad(|l| l.metrics[0].reference.clear()).contains("reference standard"));
        assert!(bad(|l| l.training[0].images = "one two three four".into()).contains("words"));
        assert!(bad(|l| {
            l.models[1].name = "Zorp".into();
            l.training[0].into.push(Step { model: "b".into(), action: "pretraining".into() });
        })
        .contains("listed twice"));
        assert!(bad(|l| l.training.extend((0..4).map(|i| Training { images: format!("Set {i}"), count: String::new(), into: vec![Step { model: "a".into(), action: "training".into() }] }))).contains("at most 10"));
    }

    #[test]
    fn the_prompt_leaves_shapes_to_the_program() {
        let p = prompt("MATERIAL", "HABITS", "AGAIN");
        assert!(p.system.contains("never blocks, line styles or places") && p.system.ends_with("HABITS"));
        for rule in ["primary comparison only", "baselines used for evaluation", "calibration", "held-out", "leave every list empty", "outcome or a finding", "reference standard", "never invent a number", "not the input of inference", "starting weights were pretrained on"] {
            assert!(p.system.contains(rule), "{rule}");
        }
        assert!(!p.system.contains("this section alone decides"));
        assert_eq!(p.user, "MATERIALAGAIN");
    }

    #[test]
    fn one_question_per_figure_and_a_stored_list_round_trips() {
        let mut k = sk::Skeleton::default();
        ask(&mut k, "fig:flow", &Stored { list: two_starts(), ..Default::default() });
        ask(&mut k, "fig:flow", &Stored { list: two_starts(), ..Default::default() });
        assert!(k.threads.len() == 1 && asking(&k, "fig:flow") && k.threads[0].options[0].text == DRAW);
        assert_eq!(label_of(&k.threads[0].anchor), Some("fig:flow"));
        let d = tempfile::tempdir().unwrap();
        assert!(stored(d.path(), "fig:flow").is_none());
        store(d.path(), "fig:flow", Stored { list: two_starts(), ..Default::default() }).unwrap();
        let s = stored(d.path(), "fig:flow").unwrap();
        assert!(!s.confirmed && s.list == two_starts());
    }
}
