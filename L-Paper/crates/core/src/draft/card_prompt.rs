//! The two model calls of the 公版紀錄: build it from the record, then one review of it
//! (package B). Task ids are in `crates/server/tasks.toml`.

use super::card::{self, Card, Entry, Finding, RecordCard, SetAside, SourceTable, TableLimits, Term};
use super::figures::PlannedFloat;
use super::prompts::{json_in, TW};
use crate::compose::{json_array, json_object, json_string, Prompt};
use serde::Deserialize;
use serde_json::{json, Value};

pub const TASK_BUILD: &str = "pc-record-card";
pub const TASK_REVIEW: &str = "pc-record-card-review";

const ENTRY_KINDS: &[&str] = &["population", "method", "metric", "limit", "disclosure", "finding"];
/// The review's five questions; a finding's check is `review_` + one of these.
const QUESTIONS: &[&str] = &["overclaim", "exception", "equivalence", "meaning", "column"];

/// What the build call reads.
pub struct BuildInput<'a> {
    pub key_value: &'a str,
    /// The figure plan's floats (the planned ones; a card may split or replace them).
    pub planned: &'a [PlannedFloat],
    /// The record files' text, each under its file name.
    pub records_text: &'a str,
    pub tables: &'a [SourceTable],
    /// `file#heading` of the record: each is used by an entry or set aside.
    pub headings: &'a [String],
    pub limits: TableLimits,
    /// The journal's hard limit on tables, when it states one.
    pub table_limit: Option<usize>,
    /// The reply to be revised, with what is wrong in it.
    pub previous: Option<&'a RecordCard>,
    pub feedback: &'a [Finding],
}

fn one_of(values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values })
}

/// The reply: [`RecordCard`] restricted to `entries`, `terms`, `cards`, `set_aside`.
pub fn schema() -> Value {
    let strings = || json_array(json_string());
    let entry = json_object(&[("kind", one_of(ENTRY_KINDS)), ("text", json_string()), ("sources", strings())]);
    let term = json_object(&[("lab", json_string()), ("paper", json_string())]);
    let measure = json_object(&[
        ("name", json_string()),
        ("meaning", json_string()),
        ("better", json_string()),
        ("interval", json_string()),
        ("delta", json_string()),
    ]);
    let card = json_object(&[
        ("label", json_string()),
        ("kind", one_of(&["table", "figure"])),
        ("replaces", strings()),
        ("caption", json_string()),
        ("question", json_string()),
        ("measure", measure),
        ("claim", json_string()),
        ("exceptions", json_string()),
        ("reading", json_string()),
        ("grid", json_array(strings())),
        ("row_why", strings()),
        ("col_why", strings()),
        ("notes", strings()),
    ]);
    let set_aside = json_object(&[("source", json_string()), ("why", json_string())]);
    json_object(&[("entries", json_array(entry)), ("terms", json_array(term)), ("cards", json_array(card)), ("set_aside", json_array(set_aside))])
}

// No typed numbers: the program copies them, so a model cannot get one wrong.
// A column must carry the claim: without this, tables fill with columns nobody reads.
// Short names asked for at the build: a long one is otherwise cut or moved by the program at printing.
// No equivalence wording: an interval that includes zero does not show two things are the same.
const BUILD_SYSTEM: &str = r#"You rewrite a lab's raw experiment record into a standard paper record. The record is never used as paper wording: whatever the paper will say is first written here. Reply with `entries`, `terms`, `cards` and `set_aside`.

# Entries (`entries`)
- Rewrite every part of the record that the paper needs into entries of kind population, method, metric, limit, disclosure or finding.
- `text` is paper English in full narrative sentences. No bullet points, fragments, arrows, lab shorthand, file names or variable names.
- Keep every required disclosure (kind disclosure) and every pre-registered wording limit, that is what the study said in advance it would not claim or how it must be worded (kind limit). Never soften or drop one.
- `sources` lists the headings the entry comes from, each copied exactly as given under "Record headings".
- Every one of those headings is named in the `sources` of some entry, or in `set_aside` as `source` with the reason in `why`.
- Any author handwritten note (file name starting with `手寫紀錄`) states the author's own rules or priority between files: NEVER put it in `set_aside`; follow its rules when choosing numbers and record its rules in `entries`.

# Word list (`terms`)
- List each lab word, code name or slang of the record (`lab`) with what the paper says instead (`paper`).
- Use the paper's word everywhere in the rest of your reply, never the lab's.

# Cards (`cards`)
- One card for each table or figure. One claim per card. Each table must be worth printing: it answers a reader's question and strengthens a claim of the paper.
- `label` is the planned label (tab:... or fig:...). When a planned table argues more than one thing, split it into several cards with new labels and list the planned label in `replaces` of each. A planned item the record has no data for gets no card.
- When the journal states no limit on the number of tables, make more tables, not panels. When it states a limit, never exceed it. Only if splitting would exceed it, keep the parts in one card as panels, marked (a), (b) at the start of the row labels.
- `kind` is table or figure. `caption` describes what is shown and never states a result.
- `question`: the question this table or figure answers, and why the paper needs it.
- `measure`: `name` is the measure's name in the paper. `meaning` says in one sentence what it measures. `better` is higher, lower or empty. `interval` says how the interval was made. `delta` says what a difference column subtracts from what, empty when there is no difference column.
- `claim`: one sentence of paper English that names the measure and is no stronger than the data.
- `exceptions`: what in the data limits or contradicts the claim. When there is nothing, write 「無」.
- Where an interval of a difference includes zero, never use equivalence wording ("no difference", "comparable", "similar", "equivalent") anywhere. An interval that includes zero does not show that two things are the same. Do not infer a difference, or the lack of one, from whether two separate intervals overlap.
- `reading`: explain the table or figure by its axes, that is what the rows and columns or the x and y axes are, and which way to compare.

# The table (`grid`)
- `grid` is a list of rows. Row 0 holds the column headings and column 0 holds the row labels, both in plain paper wording.
- Every other cell is exactly one of these:
  - a reference to a source table: `S3.r2.c3` means table S3, data row 2, column 3, counted from 1 as listed under "Source tables".
  - `S3.r2.c3%1`: a value between 0 and 1 printed as a percent with 1 decimal.
  - an exact quotation from the record, copied character for character, with the double quotes as part of the cell's value: "exact record text".
  - `—` when there is nothing.
- NEVER type a number into a cell. The program copies every number from the reference.
- One table may draw from several source tables, and may swap, select or reorder their rows and columns.
- Obey the limits on data rows, columns (the row labels count as one) and English words in a cell.
- `row_why`: one entry for each row after the headings, in order: one sentence saying why a data row is there, an empty string for a group row.
- `col_why`: one entry for each column after the first, in order: which argument of the paper the column supports. For a common measure (sensitivity, specificity, PPV, NPV, AUROC, a count, p) it may be empty.
- A data row, or an uncommon column, you cannot give a reason for is left out of the grid.
- A data plot holds the plotted values in its grid. A flow chart or an image figure fills only `label`, `kind`, `caption`, `question`, `claim` and `reading`, with an empty `grid`, empty `row_why` and `col_why`, and empty strings elsewhere.
- For a flow chart, `caption`, `claim` and `reading` state what the study compares and what the compared paths share, not a list of stages. Only for a study of one method do they state its stages.

# Table style
1. The table stands upright within the text width. When it is too wide, shorten the headings, then move explanations to `notes`, then turn repeated words into group rows. Only then split it.
2. Rows are the things compared and columns are measures. A property shared by several rows is a group row: its label filled and every other cell an empty string. Row labels say only what differs.
3. A column supports the claim. When the claim is no weaker without it, leave it out. An experiment setting such as a threshold belongs in the methods, never in a column.
4. The same measures under two settings make one table, with one group row per setting, not two tables.
5. A heading is one line, a short name or abbreviation the field uses, never a coined word. A heading or a row label is at most 24 characters: shorten it and explain it in a note that a heading points to.
6. Units, percent, the interval method, definitions and abbreviations go in `notes`, one string per note, never in headings or cells. A heading points to the n-th note with `^n` (`PPV^1`). Every note is pointed to by some heading.
7. `caption` says only what is compared and on which data.
8. Aim short from the start, within the limits above: a heading of at most 18 characters and 3 words, a row label of at most 5 words, a group row of at most 48 characters and 8 words, a text cell of at most 30 characters. Where a longer name is the only clear one, print its usual short form and give the full name in a note.

# Language
- Never coin a compound, least of all one of three or more words joined by hyphens. Use the plain noun and explain once, in a sentence or a note, how it was established.
- `question`, `exceptions`, `reading`, `row_why`, `col_why`, `set_aside.why` and `measure.meaning` are for the author and are in Traditional Chinese (Taiwan).
- Everything that goes into the paper (`text`, `paper`, `caption`, `claim`, the headings, row labels and `notes`, `measure.name`, `measure.interval`, `measure.delta`) is in English. Its sentences use only periods and commas, with hyphens only inside established terms. Signs, percent signs and intervals are numbers, not punctuation: write `-0.100`, `5.5%` and `0.900 (95% CI 0.800 to 0.950)`, never "minus" or "percent". An established hyphenated compound keeps its hyphen."#;

/// Every source table with the address of each cell.
fn tables_block(tables: &[SourceTable]) -> String {
    if tables.is_empty() {
        return "(none: a cell can only be an exact quotation or —)\n".into();
    }
    let one_line = |s: &str| s.replace(['\n', '\r'], " ");
    let cells = |row: &[String]| row.iter().enumerate().map(|(i, v)| format!("c{}: {}", i + 1, one_line(v))).collect::<Vec<_>>().join(" | ");
    let mut out = String::new();
    for t in tables {
        out += &format!("\n### {} (file {}, heading: {})\ncolumns | {}\n", t.id, t.file, one_line(&t.heading), cells(&t.columns));
        for (i, row) in t.rows.iter().enumerate() {
            out += &format!("r{} | {}\n", i + 1, cells(row));
        }
    }
    out
}

fn planned_block(planned: &[PlannedFloat]) -> String {
    let mut out = String::new();
    for f in planned.iter().filter(|f| f.kept()) {
        out += &format!("- {} ({}, made with {}): {}", f.label, f.kind, f.tool, f.title);
        for (name, v) in [("caption", f.caption.as_str()), ("supports", &f.supports), ("question", &f.question), ("drawn as", f.rendering())] {
            if !v.trim().is_empty() {
                out += &format!("; {name}: {}", v.trim());
            }
        }
        out += "\n";
    }
    if out.is_empty() {
        out = "(none planned: propose the tables the claims need)\n".into();
    }
    out
}

pub fn prompt(input: &BuildInput) -> Prompt {
    let l = input.limits;
    let mut user = format!("Key value (the one thing the paper argues): {}\n", input.key_value.trim());
    user += "\n## Planned tables and figures\n";
    user += &planned_block(input.planned);
    user += "\n## Source tables (address: table id, then r = data row, c = column)\n";
    user += &tables_block(input.tables);
    user += "\n## Record headings\n";
    for h in input.headings {
        user += &format!("- {h}\n");
    }
    user += &format!(
        "\n## Limits\n- At most {} data rows, {} columns (row labels included), {} English words in a cell.\n",
        l.rows, l.cols, l.cell_words
    );
    user += &match input.table_limit {
        Some(n) => format!("- The journal allows at most {n} tables.\n"),
        None => "- The journal states no limit on the number of tables.\n".into(),
    };
    user += "\n## Experiment record\n";
    user += input.records_text;
    if !input.feedback.is_empty() {
        if let Some(p) = input.previous {
            let reply = serde_json::json!({ "entries": p.entries, "terms": p.terms, "cards": p.cards, "set_aside": p.set_aside });
            user += "\n\n## Your previous reply\n";
            user += &reply.to_string();
        }
        user += "\n\n## It failed these checks: return the whole record again with each one fixed and everything else unchanged. Entries are counted from 1.\n";
        for f in input.feedback {
            let card = if f.card.is_empty() { "shared part" } else { &f.card };
            user += &format!("- {} [{card}]: {}\n", f.check, f.detail);
        }
    }
    Prompt { system: format!("{BUILD_SYSTEM}\n{TW}\nReply with JSON only."), user }
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    entries: Vec<Entry>,
    #[serde(default)]
    terms: Vec<Term>,
    #[serde(default)]
    cards: Vec<Card>,
    #[serde(default)]
    set_aside: Vec<SetAside>,
}

fn trim(s: &mut String) {
    *s = s.trim().to_string();
}

fn trim_list(list: &mut Vec<String>) {
    list.iter_mut().for_each(trim);
    list.retain(|s| !s.is_empty());
}

/// The reply as a card record (not yet checked, not confirmed). Only the model's four lists are
/// read; what the program owns stays empty.
pub fn parse(reply: &str) -> Result<RecordCard, String> {
    let mut r: Reply = json_in(reply).map_err(|e| format!("公版紀錄：{e}"))?;
    for e in &mut r.entries {
        trim(&mut e.kind);
        trim(&mut e.text);
        trim_list(&mut e.sources);
    }
    r.entries.retain(|e| !e.text.is_empty());
    for t in &mut r.terms {
        trim(&mut t.lab);
        trim(&mut t.paper);
    }
    r.terms.retain(|t| !t.lab.is_empty());
    for c in &mut r.cards {
        let m = &mut c.measure;
        for s in [&mut c.label, &mut c.kind, &mut c.caption, &mut c.question, &mut c.claim, &mut c.exceptions, &mut c.reading] {
            trim(s);
        }
        // a heading's `^n` counts places: only the empty notes at the end go
        c.notes.iter_mut().for_each(trim);
        while c.notes.last().is_some_and(String::is_empty) {
            c.notes.pop();
        }
        for s in [&mut m.name, &mut m.meaning, &mut m.better, &mut m.interval, &mut m.delta] {
            trim(s);
        }
        trim_list(&mut c.replaces);
        // Reasons stand by position: an empty one stays, so the check can name its row or column.
        c.row_why.iter_mut().chain(c.col_why.iter_mut()).for_each(trim);
    }
    for s in &mut r.set_aside {
        trim(&mut s.source);
        trim(&mut s.why);
    }
    r.set_aside.retain(|s| !s.source.is_empty());
    if r.entries.is_empty() && r.cards.is_empty() {
        return Err("公版紀錄的回覆是空的：沒有任何條目，也沒有任何圖表".into());
    }
    Ok(RecordCard { entries: r.entries, terms: r.terms, cards: r.cards, set_aside: r.set_aside, ..Default::default() })
}

pub fn review_schema() -> Value {
    let finding = json_object(&[("card", json_string()), ("question", one_of(QUESTIONS)), ("detail", json_string())]);
    json_object(&[("findings", json_array(finding))])
}

const REVIEW_SYSTEM: &str = r#"You are the second reader of a paper's tables and figures before anything is written. Each card below has its table (numbers copied from the record by program), its claim and its exceptions, and the study's limits and disclosures are listed first. For each card answer only these five questions:
- overclaim: does the claim go beyond the data in the table, or break one of the study's limits?
- exception: is there something in the table that limits or contradicts the claim and is missing from the exceptions?
- equivalence: is equivalence implied (for example "no difference", "comparable", "similar") where the data do not show it, or is a difference, or the lack of one, inferred from whether separate intervals overlap?
- meaning: is the table meaningless (it answers no question or strengthens no claim), or does it argue more than one thing and should be split?
- column: for each uncommon column (not sensitivity, specificity, PPV, NPV, AUROC, a count or p), would the claim be weaker without it? A column reason that only repeats the column's name is a problem.
A flow chart or image figure has no table: judge only what its claim and question say.
Report a finding only when the answer is a real problem. Do not report matters of taste, style, wording preference or layout. When all is well, reply with an empty list.
`card` is the card's label exactly as given. `detail` says in one or two sentences what is wrong and where in the table."#;

pub fn review_prompt(rc: &RecordCard, tables: &[SourceTable], records_text: &str) -> Prompt {
    let mut user = String::from("## Limits and disclosures of the study\n");
    for e in rc.entries.iter().filter(|e| e.kind == "limit" || e.kind == "disclosure") {
        user += &format!("- [{}] {}\n", e.kind, e.text);
    }
    for c in &rc.cards {
        let m = &c.measure;
        user += &format!("\n## Card {} ({})\nCaption: {}\nQuestion: {}\n", c.label, c.kind, c.caption, c.question);
        if !m.name.is_empty() {
            user += &format!("Measure: {}; {}; better: {}; interval: {}; difference: {}\n", m.name, m.meaning, m.better, m.interval, m.delta);
        }
        user += &format!("Claim: {}\nExceptions: {}\nHow to read: {}\n", c.claim, c.exceptions, c.reading);
        match card::resolve(c, tables, records_text) {
            Ok(grid) if grid.is_empty() => user += "Table: none\n",
            Ok(grid) => {
                user += "Table:\n";
                user += &card::grid_text(c, &grid);
                for (heading, why) in grid[0].iter().skip(1).zip(&c.col_why).filter(|(_, why)| !why.is_empty()) {
                    user += &format!("Column reason for {}: {why}\n", card::heading_note(heading).0);
                }
            }
            Err(bad) => {
                let why = bad.iter().map(|f| f.detail.as_str()).collect::<Vec<_>>().join("；");
                user += &format!("Table: could not be read ({why})\n");
            }
        }
    }
    Prompt { system: format!("{REVIEW_SYSTEM}\n{TW}\nReply with JSON only."), user }
}

#[derive(Deserialize)]
struct Review {
    findings: Vec<Answer>,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    card: String,
    #[serde(default)]
    question: String,
    #[serde(default)]
    detail: String,
}

/// The second model's answers as findings (`review_*`). Anything outside the five questions, or
/// without a detail, is not a finding.
pub fn parse_review(reply: &str) -> Result<Vec<Finding>, String> {
    let r: Review = json_in(reply).map_err(|e| format!("公版紀錄審查：{e}"))?;
    Ok(r.findings
        .into_iter()
        .filter_map(|a| {
            let question = a.question.trim().to_ascii_lowercase();
            let detail = a.detail.trim();
            (QUESTIONS.contains(&question.as_str()) && !detail.is_empty()).then(|| Finding {
                check: format!("review_{question}"),
                card: a.card.trim().to_string(),
                detail: detail.to_string(),
                note: false,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::card::Measure;
    use super::super::figures::Status;
    use super::*;
    use std::collections::BTreeSet;

    const RECORD: &str = "# Results\n\n## Main\n\n| arm | AUROC |\n|---|---|\n| Method A | 0.812 |\n| Method B | 0.776 |\n\nThe run used 3 sites.\n";

    fn tables() -> Vec<SourceTable> {
        card::source_tables(&[("log.md".into(), RECORD.into())])
    }

    /// The keys of an object schema, which must be strict.
    fn strict_keys(s: &Value) -> BTreeSet<String> {
        let keys: BTreeSet<String> = s["properties"].as_object().unwrap().keys().cloned().collect();
        let required: BTreeSet<String> = s["required"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
        assert_eq!(keys, required, "every field is required");
        assert_eq!(s["additionalProperties"], json!(false));
        keys
    }

    fn serialised_keys<T: serde::Serialize>(v: T) -> BTreeSet<String> {
        serde_json::to_value(v).unwrap().as_object().unwrap().keys().cloned().collect()
    }

    #[test]
    fn schema_lists_every_card_field() {
        let s = schema();
        assert_eq!(strict_keys(&s), ["cards", "entries", "set_aside", "terms"].map(String::from).into());
        let item = |k: &str| s["properties"][k]["items"].clone();
        assert_eq!(strict_keys(&item("cards")), serialised_keys(Card::default()));
        assert_eq!(strict_keys(&item("cards")["properties"]["measure"]), serialised_keys(Measure::default()));
        assert_eq!(strict_keys(&item("entries")), serialised_keys(Entry::default()));
        assert_eq!(strict_keys(&item("terms")), serialised_keys(Term::default()));
        assert_eq!(strict_keys(&item("set_aside")), serialised_keys(SetAside::default()));
    }

    #[test]
    fn prompt_lists_table_addresses_and_feedback() {
        let float = |label: &str, status| PlannedFloat { kind: "table".into(), label: label.into(), title: "比較".into(), tool: "table".into(), status, ..Default::default() };
        let planned = [float("tab:main", Status::Proposed), float("tab:gone", Status::Removed)];
        let t = tables();
        let headings = ["log.md#Results".to_string(), "log.md#Main".to_string()];
        let feedback = [
            Finding { check: "typed_number".into(), card: "tab:main".into(), detail: "第 1 列打了數字".into(), note: false },
            Finding { check: "uncovered_heading".into(), card: String::new(), detail: "log.md#Main 沒用到".into(), note: false },
        ];
        let mut input = BuildInput {
            key_value: "Method A vs Method B",
            planned: &planned,
            records_text: RECORD,
            tables: &t,
            headings: &headings,
            limits: TableLimits::default(),
            table_limit: None,
            previous: None,
            feedback: &feedback,
        };
        let p = prompt(&input);
        for want in [
            "Method A vs Method B",
            "tab:main",
            "### S1 (file log.md, heading: Main)",
            "columns | c1: arm | c2: AUROC",
            "r2 | c1: Method B | c2: 0.776",
            "- log.md#Main\n",
            "At most 10 data rows, 7 columns (row labels included), 6 English words",
            "states no limit on the number of tables",
            "The run used 3 sites.",
            "- typed_number [tab:main]: 第 1 列打了數字",
            "- uncovered_heading [shared part]: log.md#Main 沒用到",
        ] {
            assert!(p.user.contains(want), "missing {want}\n{}", p.user);
        }
        assert!(!p.user.contains("tab:gone"), "a removed float is not planned");
        for want in ["are numbers, not punctuation", "keeps its hyphen", "# Table style", "group row", "`PPV^1`", "it may be empty", "threshold", "one table, with one group row per setting", "population, method, metric, limit, disclosure or finding", "pre-registered", "NEVER type a number", "S3.r2.c3%1", "「無」", "more tables, not panels", "`replaces`", "Traditional Chinese", "at most 24 characters", "what the compared paths share, not a list of stages"] {
            assert!(p.system.contains(want), "missing {want}");
        }
        let before = RecordCard { entries: vec![Entry { text: "An earlier sentence.".into(), ..Default::default() }], ..Default::default() };
        input.previous = Some(&before);
        let p = prompt(&input);
        assert!(p.user.contains("## Your previous reply") && p.user.contains("An earlier sentence."));
        input.previous = None;
        input.table_limit = Some(4);
        input.feedback = &[];
        let p = prompt(&input);
        assert!(p.user.contains("at most 4 tables") && !p.user.contains("failed these checks"));
    }

    fn reply() -> Value {
        json!({
            "entries": [{ "kind": "finding", "text": " Method A reached a higher AUROC than Method B. ", "sources": ["log.md#Main", " "] }],
            "terms": [{ "lab": "arm", "paper": "method" }],
            "cards": [{
                "label": " tab:main ", "kind": "table", "replaces": [], "caption": "AUROC of each method.",
                "question": "哪個方法比較好？",
                "measure": { "name": "AUROC", "meaning": "區分兩類的能力", "better": "higher", "interval": "", "delta": "" },
                "claim": "Method A had a higher AUROC than Method B.", "exceptions": "無", "reading": "列是方法，欄是 AUROC。",
                "grid": [["Method", "AUROC"], ["Method A", "S1.r1.c2"], ["Method B", " 0.776 "]],
                "row_why": [" 本研究的方法 ", ""], "col_why": ["主要指標"], "notes": [" ", " Area under the curve. ", ""]
            }],
            "set_aside": [{ "source": "log.md#Results", "why": "只是章節標題" }]
        })
    }

    #[test]
    fn parses_reply() {
        let rc = parse(&format!("```json\n{}\n```", reply())).unwrap();
        assert_eq!(rc.entries[0].text, "Method A reached a higher AUROC than Method B.");
        assert_eq!(rc.entries[0].sources, ["log.md#Main"]);
        let c = rc.card("tab:main").unwrap();
        assert_eq!((c.measure.name.as_str(), c.exceptions.as_str()), ("AUROC", "無"));
        assert_eq!(c.grid[2][1], " 0.776 ", "cell text is left for the program check");
        assert_eq!(c.row_why, ["本研究的方法", ""], "an empty reason keeps its place");
        assert_eq!(c.notes, ["", "Area under the curve."], "a note keeps its number");
        assert_eq!((rc.terms.len(), rc.set_aside.len()), (1, 1));
        assert!(parse(r#"{"entries":[],"terms":[],"cards":[],"set_aside":[]}"#).unwrap_err().contains("空的"));
        assert!(parse("sorry").is_err());
    }

    #[test]
    fn parse_resets_program_fields() {
        let mut v = reply();
        for (k, x) in [
            ("grids", json!({ "tab:main": [["x"]] })),
            ("findings", json!([{ "check": "x", "card": "", "detail": "x", "note": false }])),
            ("confirmed", json!(true)),
            ("built_from", json!(["abc"])),
            ("running", json!(true)),
            ("failed", json!("x")),
            ("engine", json!("x")),
        ] {
            v[k] = x;
        }
        let rc = parse(&v.to_string()).unwrap();
        assert!(rc.grids.is_empty() && rc.findings.is_empty() && rc.built_from.is_empty());
        assert!(!rc.confirmed && !rc.running && rc.failed.is_empty() && rc.engine.is_empty());
        assert!(rc.built());
    }

    #[test]
    fn review_findings() {
        let mut rc = parse(&reply().to_string()).unwrap();
        rc.entries.push(Entry { kind: "limit".into(), text: "Superiority was not to be claimed.".into(), sources: vec![], ..Default::default() });
        rc.cards[0].grid[2][1] = "S1.r2.c2".into();
        let p = review_prompt(&rc, &tables(), RECORD);
        for want in ["- [limit] Superiority was not to be claimed.", "## Card tab:main (table)", "Claim: Method A had a higher AUROC", "Exceptions: 無", "| Method B | 0.776 |"] {
            assert!(p.user.contains(want), "missing {want}\n{}", p.user);
        }
        assert!(!p.user.contains("本研究的方法") && !p.user.contains("The run used 3 sites") && !p.user.contains("reached a higher"));
        assert!(p.system.contains("Do not report matters of taste") && p.system.contains("- column:"));
        assert!(p.user.contains("Column reason for AUROC: 主要指標") && p.user.contains("Table note: Area under the curve."), "{}", p.user);
        assert_eq!(strict_keys(&review_schema()["properties"]["findings"]["items"]), ["card", "detail", "question"].map(String::from).into());

        let found = parse_review(
            r#"{"findings":[{"card":"tab:main","question":"overclaim","detail":" 主張比資料強。 "},{"card":"tab:main","question":"taste","detail":"欄名可以更短"},{"card":"tab:main","question":"Meaning","detail":"這張表在講兩件事。"}]}"#,
        )
        .unwrap();
        assert_eq!(found.iter().map(|f| f.check.as_str()).collect::<Vec<_>>(), ["review_overclaim", "review_meaning"]);
        assert_eq!((found[0].card.as_str(), found[0].detail.as_str(), found[0].note), ("tab:main", "主張比資料強。", false));
        assert!(parse_review(r#"{"findings":[]}"#).unwrap().is_empty());
        assert!(parse_review("{}").is_err(), "a reply without the list is not a pass");
    }

    #[test]
    fn preserves_retry_feedback() {
        let t = tables();
        let before = parse(&reply().to_string()).unwrap();
        let feedback = [Finding { check: "oversize".into(), card: "tab:main".into(), detail: "欄名太長".into(), note: false }];
        let mut input = BuildInput { key_value: "k", planned: &[], records_text: RECORD, tables: &t, headings: &[], limits: TableLimits::default(), table_limit: None, previous: Some(&before), feedback: &feedback };
        let p = prompt(&input).user;
        let (last, wrong) = p.split_once("## It failed these checks").expect("the findings");
        assert!(last.contains("## Your previous reply") && last.contains("S1.r1.c2") && !last.contains("\"confirmed\"") && !last.contains("\"grids\""), "{last}");
        assert!(wrong.contains("everything else unchanged") && wrong.contains("- oversize [tab:main]: 欄名太長"), "{wrong}");
        input.previous = None;
        let p = prompt(&input).user;
        assert!(!p.contains("## Your previous reply") && p.contains("- oversize [tab:main]: 欄名太長"));
        input.previous = Some(&before);
        input.feedback = &[];
        assert!(!prompt(&input).user.contains("## Your previous reply"), "nothing wrong, nothing sent back");
    }

    #[test]
    fn the_build_is_asked_for_short_names() {
        for want in ["a heading of at most 18 characters and 3 words", "a row label of at most 5 words", "a group row of at most 48 characters and 8 words", "a text cell of at most 30 characters", "give the full name in a note", "A heading or a row label is at most 24 characters"] {
            assert!(BUILD_SYSTEM.contains(want), "missing {want}");
        }
    }

    #[test]
    fn preserves_table_style_rules() {
        assert!(BUILD_SYSTEM.contains("NEVER put it in `set_aside`"), "author handwritten notes must not be set aside");
        for want in [
            "The table stands upright within the text width",
            "shorten the headings, then move explanations to `notes`, then turn repeated words into group rows. Only then split it.",
            "Rows are the things compared and columns are measures",
            "A column supports the claim",
            "An experiment setting such as a threshold belongs in the methods, never in a column",
            "A heading is one line, a short name or abbreviation the field uses, never a coined word",
            "A heading or a row label is at most 24 characters",
            "Units, percent, the interval method, definitions and abbreviations go in `notes`",
            "Every note is pointed to by some heading",
            "`caption` says only what is compared and on which data",
            "A data row, or an uncommon column, you cannot give a reason for is left out",
        ] {
            assert!(BUILD_SYSTEM.contains(want), "missing {want}");
        }
    }
}
