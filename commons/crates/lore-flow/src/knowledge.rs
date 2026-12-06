//! The author's know-how about figures, as a model is shown it (`docs/flow-figures.md` §8).
//!
//! The flow tool draws; what to draw comes from knowledge the author keeps in L-Brain: every
//! component, module and whole figure there says what it is and when to use it (its prompt),
//! which variables it takes and gives, and how its parts connect. An app reads that from the
//! hub and hands it in as a [`Knowledge`] (this crate does not know the hub). Drafting a new
//! figure then picks from it by the variables and words of the description ([`pick_modules`],
//! [`pick_examples`]) and every pick says why it was picked, so the author can see and correct
//! what the model was told.
//!
//! The types are FROZEN (the seam between this crate, lore-know's figure format and the apps).

use serde::{Deserialize, Serialize};

/// The words a variable's kind may be. A variable of an unknown kind is `other`.
pub const VAR_KINDS: [&str; 12] = ["image", "volume", "video", "signal", "mask", "label", "vector", "feature", "scalar", "text", "loss", "other"];

/// One variable a piece takes or gives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Var {
    /// A notation id (`x`, `y_hat`) or a plain name when it has none.
    pub id: String,
    /// One of [`VAR_KINDS`].
    pub kind: String,
    /// What it is, in a few words.
    pub meaning: String,
}

/// A component or module the model may put in a figure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ModuleNote {
    /// The module kind of the DSL (`encoder`, `unet`, a saved drawing's kind).
    pub kind: String,
    /// The art style; empty = the kind as a whole.
    pub style: String,
    pub title: String,
    /// The author's words: what it is and when to use it. Empty = he has not said.
    pub prompt: String,
    pub inputs: Vec<Var>,
    pub outputs: Vec<Var>,
    /// Domain and kind tags (`segmentation`, `attention` …).
    pub tags: Vec<String>,
}

/// A whole figure the author made: a worked example for the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Example {
    /// The hub item's id (shown to the author, never to the model).
    pub id: String,
    pub title: String,
    /// What the figure shows (the description it was made from, or the author's prompt).
    pub description: String,
    /// The figure's L1 text.
    pub dsl: String,
    pub inputs: Vec<Var>,
    pub outputs: Vec<Var>,
    pub tags: Vec<String>,
}

/// Everything an app hands in for one draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Knowledge {
    pub modules: Vec<ModuleNote>,
    pub examples: Vec<Example>,
}

/// Something picked, with the reason in one short line the author can read
/// (`takes an image and gives a mask, like the description`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Picked<T> {
    pub item: T,
    pub score: f32,
    pub why: String,
}

/// Word lists per variable kind: English (whole words, case-insensitive; a plural `s` is
/// accepted) and Traditional Chinese (anywhere in the text).
const KIND_WORDS: [(&str, &[&str]); 11] = [
    ("image", &["image", "photo", "x-ray", "radiograph", "影像", "圖片"]),
    ("volume", &["volume", "ct", "mri", "3d", "體積"]),
    ("video", &["video", "frame", "影片"]),
    ("signal", &["signal", "ecg", "eeg", "audio", "訊號"]),
    ("mask", &["mask", "segmentation", "分割", "遮罩"]),
    ("label", &["label", "class", "classification", "diagnosis", "標籤", "分類"]),
    ("vector", &["vector", "embedding", "向量"]),
    ("feature", &["feature", "feature map", "特徵"]),
    ("scalar", &["score", "probability", "分數", "機率"]),
    ("text", &["text", "report", "caption", "文字", "報告"]),
    ("loss", &["loss", "損失"]),
];

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The byte position of the first whole-word occurrence of `term` in `text` (both lower case).
/// A term with a non-ASCII letter matches anywhere; an ASCII one may carry a plural `s`.
pub(crate) fn find_word(text: &str, term: &str) -> Option<usize> {
    if term.is_empty() {
        return None;
    }
    if !term.is_ascii() {
        return text.find(term);
    }
    let mut from = 0;
    while let Some(i) = text[from..].find(term) {
        let start = from + i;
        let end = start + term.len();
        let before_ok = text[..start].chars().next_back().is_none_or(|c| !is_word_char(c));
        let rest = &text[end..];
        let after_ok = match rest.chars().next() {
            None => true,
            Some('s') => rest[1..].chars().next().is_none_or(|c| !is_word_char(c)),
            Some(c) => !is_word_char(c),
        };
        if before_ok && after_ok {
            return Some(start);
        }
        from = start + text[start..].chars().next().map_or(1, |c| c.len_utf8());
    }
    None
}

/// Whether `c` is a CJK Unified Ideograph.
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{4E00}'..='\u{9FFF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2A6DF}'
    )
}

const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "has", "have", "in", "into",
    "is", "it", "its", "of", "on", "or", "that", "the", "this", "to", "use", "used", "using",
    "was", "were", "with",
];

fn stem_ascii(w: &str) -> Option<String> {
    let stem = if w.ends_with("ies") && w.len() >= 5 {
        format!("{}y", &w[..w.len() - 3])
    } else if (w.ends_with("xes") || w.ends_with("ses") || w.ends_with("ches") || w.ends_with("shes")) && w.len() >= 5 {
        w[..w.len() - 2].to_string()
    } else if w.ends_with('s') && w.len() >= 4 && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") {
        w[..w.len() - 1].to_string()
    } else if w.ends_with("ation") && w.len() >= 8 {
        w[..w.len() - 5].to_string()
    } else if w.ends_with("ing") && w.len() >= 6 {
        w[..w.len() - 3].to_string()
    } else if w.ends_with("ed") && w.len() >= 5 {
        w[..w.len() - 2].to_string()
    } else if w.ends_with("er") && w.len() >= 6 {
        w[..w.len() - 2].to_string()
    } else {
        return None;
    };
    if stem.len() >= 3 && !STOPWORDS.contains(&stem.as_str()) { Some(stem) } else { None }
}

/// Bilingual tokenizer: emits lowercased English/alphanumeric tokens (`>= 2` chars, with simple
/// stemming and hyphenated compound normalization like `U-Net` -> `unet`) AND CJK character bigrams
/// so Chinese queries match Chinese tags and descriptions.
pub fn tokenize(text: &str) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    let lower = text.to_lowercase();
    let chars: Vec<char> = lower.chars().collect();
    let mut i = 0;
    let push_ascii = |w: &str, out: &mut std::collections::BTreeSet<String>| {
        if w.len() >= 2 && !STOPWORDS.contains(&w) {
            out.insert(w.to_string());
            if let Some(st) = stem_ascii(w) {
                out.insert(st);
            }
        }
    };
    while i < chars.len() {
        if is_cjk(chars[i]) {
            let start = i;
            while i < chars.len() && is_cjk(chars[i]) {
                i += 1;
            }
            for w in chars[start..i].windows(2) {
                let mut bg = String::with_capacity(w[0].len_utf8() + w[1].len_utf8());
                bg.push(w[0]);
                bg.push(w[1]);
                out.insert(bg);
            }
        } else if chars[i].is_ascii_alphanumeric() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || ((chars[i] == '-' || chars[i] == '_') && i + 1 < chars.len() && chars[i + 1].is_ascii_alphanumeric())) {
                i += 1;
            }
            let raw: String = chars[start..i].iter().collect();
            if raw.contains('-') || raw.contains('_') {
                let joined: String = raw.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                push_ascii(&joined, &mut out);
                for part in raw.split(|c| c == '-' || c == '_') {
                    push_ascii(part, &mut out);
                }
            } else {
                push_ascii(&raw, &mut out);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// What the description is about, as far as code can tell: the variable kinds it names.
/// Pure and cheap (word lists, no model): `CT volume` → `volume`, `segmentation mask` → `mask`.
/// Order of first appearance, no duplicates.
pub fn kinds_in(description: &str) -> Vec<String> {
    let text = description.to_lowercase();
    let mut found: Vec<(usize, usize, &str)> = Vec::new();
    for (order, (kind, words)) in KIND_WORDS.iter().enumerate() {
        if let Some(pos) = words.iter().filter_map(|w| find_word(&text, w)).min() {
            found.push((pos, order, kind));
        }
    }
    found.sort();
    found.into_iter().map(|(_, _, k)| k.to_string()).collect()
}

/// Score and reason of one candidate against the description.
/// Tags carry the highest single-feature weight (`4.0` exact, `1.5` token overlap), followed by
/// shared variable kinds (`3.0`), kind match (`2.5`), and bilingual text/title/prompt overlap (`0.5`).
fn score(description: &str, wanted: &[String], kind: &str, inputs: &[Var], outputs: &[Var], tags: &[String], text: &str) -> Option<(f32, String)> {
    let kinds_of = |vars: &[Var]| -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for x in vars {
            if wanted.contains(&x.kind) && !v.contains(&x.kind) {
                v.push(x.kind.clone());
            }
        }
        v
    };
    let (takes, gives) = (kinds_of(inputs), kinds_of(outputs));
    let mut shared: Vec<&String> = takes.iter().collect();
    for g in &gives {
        if !shared.contains(&g) {
            shared.push(g);
        }
    }
    let lower = description.to_lowercase();
    let mine = tokenize(description);
    let mut tags_hit: Vec<String> = Vec::new();
    let mut tag_score = 0.0f32;
    for t in tags {
        let trimmed = t.trim();
        if trimmed.is_empty() {
            continue;
        }
        let tl = trimmed.to_lowercase();
        if find_word(&lower, &tl).is_some() {
            tags_hit.push(trimmed.to_string());
            tag_score += 4.0;
        } else {
            let ttoks = tokenize(trimmed);
            if !ttoks.is_empty() && ttoks.iter().any(|tok| mine.contains(tok)) {
                tags_hit.push(trimmed.to_string());
                tag_score += 1.5;
            }
        }
    }
    let kind_trimmed = kind.trim();
    let kind_score = if !kind_trimmed.is_empty() {
        let kl = kind_trimmed.to_lowercase();
        if find_word(&lower, &kl).is_some() {
            2.5
        } else {
            let ktoks = tokenize(kind_trimmed);
            if !ktoks.is_empty() && ktoks.iter().any(|tok| mine.contains(tok)) { 1.5 } else { 0.0 }
        }
    } else {
        0.0
    };
    let words: Vec<String> = tokenize(text).into_iter().filter(|w| mine.contains(w)).take(6).collect();
    let total = tag_score + 3.0 * shared.len() as f32 + kind_score + 0.5 * words.len() as f32;
    if total <= 0.0 {
        return None;
    }
    // the reason names at most three things
    let mut left = 3usize;
    let mut take_some = |label: &str, items: Vec<String>| -> Option<String> {
        let items: Vec<String> = items.into_iter().take(left).collect();
        left -= items.len();
        if items.is_empty() { None } else { Some(format!("{label}{}", items.join(", "))) }
    };
    let flow: Vec<String> = [take_some("takes ", takes), take_some("gives ", gives)].into_iter().flatten().collect();
    let more: Vec<String> = [take_some("tags: ", tags_hit), take_some("words: ", words)].into_iter().flatten().collect();
    let mut why = flow.join(", ");
    for m in more {
        if !why.is_empty() {
            why.push_str("; ");
        }
        why.push_str(&m);
    }
    if why.is_empty() && kind_score > 0.0 {
        why = format!("kind: {kind_trimmed}");
    }
    Some((total, why))
}

fn rank<T>(mut v: Vec<(Picked<&T>, String)>, limit: usize) -> Vec<Picked<&T>> {
    v.sort_by(|a, b| b.0.score.total_cmp(&a.0.score).then_with(|| a.1.cmp(&b.1)));
    v.into_iter().take(limit).map(|x| x.0).collect()
}

/// Estimate how much a figure stresses application/study `process` (`1.0`) vs `algorithm`
/// structure (`0.0`). Returns `None` when neither signal appears.
pub fn infer_process_ratio(text: &str, dsl: &str) -> Option<f32> {
    const PROCESS_WORDS: &[&str] = &[
        "workflow", "pipeline", "cohort", "patient", "clinical", "screening", "triage",
        "pretraining", "pre-training", "fine-tuning", "finetuning", "calibration",
        "validation", "external", "temporal", "stratum", "evaluation", "deployment",
        "radiograph", "radiographs", "study", "retrospective", "prospective", "arm",
        "benchmark", "baseline", "stage a", "stage b", "stage c",
        "流程", "臨床", "研究", "驗證", "外部驗證", "篩檢", "微調", "校準", "預訓練", "評估", "收案", "應用",
    ];
    const ALGO_WORDS: &[&str] = &[
        "architecture", "encoder", "decoder", "autoencoder", "unet", "u-net", "transformer",
        "attention", "conv", "convolution", "resnet", "backbone", "bottleneck", "tensor",
        "feature map", "embedding", "latent", "skip connection", "concat", "mlp", "layer",
        "loss", "gradient", "backprop", "head", "module",
        "架構", "演算法", "編碼器", "解碼器", "注意力", "捲積", "卷積", "特徵圖", "損失函數", "神經網路", "網路結構",
    ];
    const ALGO_KINDS: &[&str] = &["unet", "encoder", "decoder", "autoencoder", "nn", "feature-stack", "cuboid-seq", "layer-bars", "vector-bar", "matrix", "op", "loss"];

    let lower = text.to_lowercase();
    let mut proc_s = 0usize;
    let mut algo_s = 0usize;
    for w in PROCESS_WORDS {
        if lower.contains(w) {
            proc_s += 1;
        }
    }
    for w in ALGO_WORDS {
        if lower.contains(w) {
            algo_s += 1;
        }
    }
    if !dsl.is_empty() {
        for line in dsl.lines() {
            let t = line.trim();
            if let Some((_, rest)) = t.split_once(':') {
                let kind = rest.split_whitespace().next().unwrap_or("");
                if ALGO_KINDS.contains(&kind) {
                    algo_s += 2;
                }
            }
        }
    }
    let sum = proc_s + algo_s;
    if sum == 0 { None } else { Some(proc_s as f32 / sum as f32) }
}

/// Infer dominant emphasis (`"process"`, `"both"`, `"algorithm"`, or `""`).
pub fn infer_emphasis(text: &str, dsl: &str) -> &'static str {
    match infer_process_ratio(text, dsl) {
        None => "",
        Some(r) if r >= 0.65 => "process",
        Some(r) if r <= 0.35 => "algorithm",
        Some(_) => "both",
    }
}

fn ratio_of_emphasis(emphasis: &str) -> Option<f32> {
    match emphasis.trim().to_lowercase().as_str() {
        "process" => Some(1.0),
        "both" | "mixed" => Some(0.5),
        "algorithm" => Some(0.0),
        s => s.parse::<f32>().ok().map(|v| v.clamp(0.0, 1.0)),
    }
}

/// The made figures closest to the description, best first, at most `limit`: ranked by shared
/// tags, variable kinds (inputs and outputs), and bilingual words. A figure that shares nothing
/// is not picked. Deterministic.
pub fn pick_examples<'a>(description: &str, k: &'a Knowledge, limit: usize) -> Vec<Picked<&'a Example>> {
    let wanted = kinds_in(description);
    let v = k
        .examples
        .iter()
        .filter_map(|e| {
            if e.tags.iter().any(|t| t.eq_ignore_ascii_case("timeline")) {
                return None;
            }
            let text = format!("{} {}", e.title, e.description);
            let (score, why) = score(description, &wanted, "", &e.inputs, &e.outputs, &e.tags, &text)?;
            Some((Picked { item: e, score, why }, e.id.clone()))
        })
        .collect();
    rank(v, limit)
}

/// Pick the author's figures by continuous process↔algorithm spectrum (`1.0` = pure process,
/// `0.5` = mixed/both, `0.0` = pure algorithm), supporting examples tagged with one or both tags.
pub fn pick_examples_for<'a>(description: &str, k: &'a Knowledge, limit: usize, emphasis: &str) -> Vec<Picked<&'a Example>> {
    let wanted_ratio = ratio_of_emphasis(emphasis).or_else(|| infer_process_ratio(description, ""));
    let wanted = kinds_in(description);
    let v = k
        .examples
        .iter()
        .filter_map(|e| {
            if e.tags.iter().any(|t| t.eq_ignore_ascii_case("timeline")) {
                return None;
            }
            let text = format!("{} {}", e.title, e.description);
            let has_proc = e.tags.iter().any(|t| t.eq_ignore_ascii_case("process"));
            let has_algo = e.tags.iter().any(|t| t.eq_ignore_ascii_case("algorithm"));
            let ex_ratio = match (has_proc, has_algo) {
                (true, true) => Some(infer_process_ratio(&text, &e.dsl).map(|r| 0.3 + 0.4 * r).unwrap_or(0.5)),
                (true, false) => Some(1.0),
                (false, true) => Some(0.0),
                (false, false) => infer_process_ratio(&text, &e.dsl),
            };
            let lex = score(description, &wanted, "", &e.inputs, &e.outputs, &e.tags, &text);
            let mut total = lex.as_ref().map(|x| x.0).unwrap_or(0.0);
            let mut why = lex.map(|x| x.1).unwrap_or_default();
            if let (Some(wr), Some(er)) = (wanted_ratio, ex_ratio) {
                let sim = 1.0 - (wr - er).abs();
                if sim >= 0.25 {
                    total += 6.0 * sim;
                    let label = if er >= 0.7 {
                        "應用流程"
                    } else if er <= 0.3 {
                        "演算法結構"
                    } else {
                        "流程＋結構混合"
                    };
                    let pct = (sim * 100.0).round() as u32;
                    let tag = format!("{label}（相近 {pct}%）");
                    why = if why.is_empty() { tag } else { format!("{tag}; {why}") };
                }
            }
            if total <= 0.0 {
                return None;
            }
            Some((Picked { item: e, score: total, why }, e.id.clone()))
        })
        .collect();
    let mut picked = rank(v, limit);
    // Ensure the model always sees at least one rich, non-plain-box DSL example (using
    // image-stack, encoder-decoder-cuboids, frozen-model, layer-bars, etc.) when available,
    // so process-heavy prompts do not starve the model of concrete visual block vocabulary.
    let is_rich_dsl = |e: &Example| -> bool {
        let d = e.dsl.trim();
        !d.is_empty()
            && ["image-stack", "encoder-decoder-cuboids", "frozen-model", "layer-bars", "feature-stack", "point-map", "chart", "icon "]
                .iter()
                .any(|kw| d.contains(kw))
    };
    if limit >= 2 && !picked.iter().any(|p| is_rich_dsl(p.item)) {
        if let Some(best_rich) = k
            .examples
            .iter()
            .filter(|e| !e.tags.iter().any(|t| t.eq_ignore_ascii_case("timeline")) && is_rich_dsl(e))
            .max_by(|a, b| {
                let sa = score(description, &wanted, "", &a.inputs, &a.outputs, &a.tags, &format!("{} {}", a.title, a.description))
                    .map(|x| x.0)
                    .unwrap_or(0.0);
                let sb = score(description, &wanted, "", &b.inputs, &b.outputs, &b.tags, &format!("{} {}", b.title, b.description))
                    .map(|x| x.0)
                    .unwrap_or(0.0);
                sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal).then_with(|| b.id.cmp(&a.id))
            })
        {
            if picked.len() >= limit {
                picked.pop();
            }
            picked.push(Picked {
                item: best_rich,
                score: 1.0,
                why: "視覺積木範例（示範非純 box 畫法）".into(),
            });
        }
    }
    picked
}

/// The modules worth a line of their own in the prompt, best first, at most `limit`: modules with
/// tags, a title/description, or a prompt (even when `prompt` is empty!) whose tags, variables,
/// kind, or bilingual words meet the description.
pub fn pick_modules<'a>(description: &str, k: &'a Knowledge, limit: usize) -> Vec<Picked<&'a ModuleNote>> {
    let wanted = kinds_in(description);
    let v = k
        .modules
        .iter()
        .filter(|m| !m.prompt.trim().is_empty() || !m.title.trim().is_empty() || !m.tags.is_empty())
        .filter_map(|m| {
            let text = format!("{} {}", m.title, m.prompt);
            let (score, why) = score(description, &wanted, &m.kind, &m.inputs, &m.outputs, &m.tags, &text)?;
            Some((Picked { item: m, score, why }, format!("{}\u{0}{}", m.kind, m.style)))
        })
        .collect();
    rank(v, limit)
}

/// `id | kind | meaning`, one variable per line: the text form the hub stores. Lines that are
/// empty or start with `#` are skipped; a missing kind is `other`.
pub fn vars_from_text(text: &str) -> Vec<Var> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut it = l.splitn(3, '|').map(str::trim);
            let id = it.next().unwrap_or("");
            if id.is_empty() {
                return None;
            }
            let kind = it.next().unwrap_or("").to_lowercase();
            let kind = if VAR_KINDS.contains(&kind.as_str()) { kind } else { "other".to_string() };
            Some(Var { id: id.to_string(), kind, meaning: it.next().unwrap_or("").to_string() })
        })
        .collect()
}

/// The inverse of [`vars_from_text`].
pub fn vars_to_text(vars: &[Var]) -> String {
    vars.iter()
        .map(|v| if v.meaning.is_empty() { format!("{} | {}", v.id, v.kind) } else { format!("{} | {} | {}", v.id, v.kind, v.meaning) })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(id: &str, kind: &str) -> Var {
        Var { id: id.into(), kind: kind.into(), meaning: String::new() }
    }
    fn fig(id: &str, title: &str, ins: &[(&str, &str)], outs: &[(&str, &str)], tags: &[&str]) -> Example {
        Example {
            id: id.into(),
            title: title.into(),
            description: String::new(),
            dsl: "fig f\n".into(),
            inputs: ins.iter().map(|(a, b)| var(a, b)).collect(),
            outputs: outs.iter().map(|(a, b)| var(a, b)).collect(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    #[test]
    fn variables_round_trip_through_their_text_form() {
        let vars = vec![Var { id: "x".into(), kind: "volume".into(), meaning: "a CT scan".into() }, var("y_hat", "mask")];
        let text = vars_to_text(&vars);
        assert_eq!(text, "x | volume | a CT scan\ny_hat | mask");
        assert_eq!(vars_from_text(&text), vars);
        let loose = vars_from_text("# inputs\n\n  x |image|  a photo \n");
        assert_eq!(loose, vec![Var { id: "x".into(), kind: "image".into(), meaning: "a photo".into() }]);
    }

    #[test]
    fn an_unknown_kind_is_other() {
        let v = vars_from_text("a | banana | odd\nb\nc |  | none");
        assert_eq!(v.iter().map(|x| x.kind.as_str()).collect::<Vec<_>>(), ["other", "other", "other"]);
        assert_eq!(v[1].id, "b");
        assert_eq!(v[0].meaning, "odd");
    }

    #[test]
    fn a_description_names_its_variable_kinds() {
        assert_eq!(kinds_in("A CT volume goes through an encoder and gives a segmentation mask"), ["volume", "mask"]);
        // whole words only: "classic" is not "class", "act" is not "ct"
        assert!(kinds_in("a classic act").is_empty());
        assert_eq!(kinds_in("Frames of a video, then a loss"), ["video", "loss"]);
    }

    #[test]
    fn chinese_words_count_too() {
        assert_eq!(kinds_in("輸入影像，輸出分類標籤與損失"), ["image", "label", "loss"]);
    }

    #[test]
    fn a_figure_that_shares_the_variables_is_picked_first_and_says_why() {
        let k = Knowledge {
            modules: vec![],
            examples: vec![
                fig("b", "Other", &[("x", "signal")], &[("y", "label")], &["segmentation"]),
                fig("a", "Seg", &[("x", "volume")], &[("y", "mask")], &["segmentation"]),
            ],
        };
        let d = "A CT volume goes into a network that gives a segmentation mask";
        let p = pick_examples(d, &k, 5);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].item.id, "a");
        assert_eq!(p[0].why, "takes volume, gives mask; tags: segmentation");
        assert!(p[0].score > p[1].score);
        assert_eq!(pick_examples(d, &k, 1).len(), 1);
    }

    #[test]
    fn a_figure_that_shares_nothing_is_not_picked() {
        let k = Knowledge { modules: vec![], examples: vec![fig("a", "Zzz", &[("x", "signal")], &[], &["audio"])] };
        assert!(pick_examples("A photo goes in", &k, 5).is_empty());
    }

    #[test]
    fn only_modules_the_author_wrote_about_are_picked() {
        let m = |kind: &str, prompt: &str| ModuleNote { kind: kind.into(), prompt: prompt.into(), inputs: vec![var("x", "volume")], ..Default::default() };
        let k = Knowledge { modules: vec![m("unet", "Use for 3D segmentation"), m("encoder", "")], examples: vec![] };
        let p = pick_modules("a CT volume is encoded", &k, 5);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].item.kind, "unet");
        assert_eq!(p[0].why, "takes volume");
    }

    #[test]
    fn picking_is_the_same_every_time() {
        let k = Knowledge { modules: vec![], examples: vec![fig("b", "", &[("x", "image")], &[], &[]), fig("a", "", &[("x", "image")], &[], &[])] };
        let ids = |k: &Knowledge| pick_examples("an image", k, 5).iter().map(|p| p.item.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&k), ["a", "b"]);
        assert_eq!(ids(&k), ids(&k));
    }

    #[test]
    fn empty_prompt_modules_with_tags_or_description_are_picked_bilingually() {
        let k = Knowledge {
            modules: vec![
                ModuleNote {
                    kind: "cross-attn".into(),
                    title: "Multi-scale cross attention block".into(),
                    prompt: String::new(),
                    tags: vec!["attention".into(), "transformer".into()],
                    ..Default::default()
                },
                ModuleNote {
                    kind: "zh-seg-head".into(),
                    title: "多尺度醫學影像分割解碼器".into(),
                    prompt: String::new(),
                    tags: vec!["分割".into(), "注意力".into()],
                    ..Default::default()
                },
                ModuleNote {
                    kind: "unrelated-audio".into(),
                    title: "Mel spectrogram encoder".into(),
                    prompt: String::new(),
                    tags: vec!["audio".into(), "語音".into()],
                    ..Default::default()
                },
            ],
            examples: vec![],
        };
        // English query matches empty-prompt module by tag + title
        let en = pick_modules("A transformer with cross attention fuses features", &k, 5);
        assert_eq!(en.len(), 1);
        assert_eq!(en[0].item.kind, "cross-attn");
        assert!(en[0].why.contains("tags:"));

        // Chinese query matches empty-prompt module via CJK tags and CJK bigrams
        let zh = pick_modules("輸入醫學影像經過多尺度注意力模組產生分割結果", &k, 5);
        assert_eq!(zh.len(), 1);
        assert_eq!(zh[0].item.kind, "zh-seg-head");
        assert!(zh[0].why.contains("tags: 分割, 注意力"), "{}", zh[0].why);

        // CJK bigram matching works even when tags are empty (title-only, empty prompt)
        let k_title_only = Knowledge {
            modules: vec![ModuleNote {
                kind: "zh-decoder".into(),
                title: "多尺度特徵融合解碼器".into(),
                prompt: String::new(),
                tags: vec![],
                ..Default::default()
            }],
            examples: vec![],
        };
        let zh2 = pick_modules("使用特徵融合來重建輸出", &k_title_only, 5);
        assert_eq!(zh2.len(), 1);
        assert_eq!(zh2[0].item.kind, "zh-decoder");
    }

    #[test]
    fn bilingual_tokenize_emits_short_ascii_and_cjk_bigrams() {
        let toks = tokenize("3D U-Net 醫學影像分割");
        assert!(toks.contains("3d"));
        assert!(toks.contains("unet"));
        assert!(toks.contains("醫學"));
        assert!(toks.contains("影像"));
        assert!(toks.contains("分割"));
    }
}
