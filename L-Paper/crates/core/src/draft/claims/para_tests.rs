//! One paragraph a call: coverage, the narrowed rules, and the guarded repair.

use super::*;
use crate::draft::review::{Coverage, SourceLine, Verdict, Witness};

fn req(id: &str, text: &str, keys: &[&str]) -> Requirement {
    Requirement { id: id.into(), point_id: id.split('.').next().unwrap_or_default().into(), text: text.into(), citation_keys: keys.iter().map(|k| k.to_string()).collect() }
}

fn line(id: &str, origin: &str, text: &str) -> SourceLine {
    SourceLine { id: id.into(), origin: origin.into(), text: text.into() }
}

fn unit(text: &str, requirements: Vec<Requirement>, sources: Vec<SourceLine>) -> ReviewUnit {
    ReviewUnit { para_id: "p1".into(), text: text.into(), requirements, sources, limits: vec![], descriptive_context: vec![], author_typed: false, input_hash: "h".into() }
}

fn cov(id: &str, quote: &str) -> Coverage {
    Coverage { requirement_id: id.into(), quote: quote.into(), witnesses: vec![] }
}

fn missing(u: &ReviewUnit, coverage: Vec<Coverage>) -> Vec<String> {
    verify_coverage(u, &ReviewReply { coverage, repairs: vec![] })
}

fn open(u: &ReviewUnit, coverage: Vec<Coverage>) -> Vec<String> {
    let reply = ReviewReply { coverage, repairs: vec![] };
    let open: Vec<String> = unresolved_coverage(u, &reply).into_iter().map(|x| x.0).collect();
    assert!(open.iter().all(|id| !verify_coverage(u, &reply).contains(id)), "the two sets overlap: {open:?}");
    open
}

fn repair(sentence: &str, fix: &str) -> Repair {
    Repair { sentence: sentence.into(), fix: fix.into(), why: "說過頭".into(), witnesses: vec![] }
}

fn replaced(u: &ReviewUnit, sentence: &str, fix: &str) -> bool {
    matches!(apply_repair(&u.text, u, &repair(sentence, fix), &[], str::to_string), Fixed::Replaced(..))
}

#[test]
fn missing_second_point_and_detail() {
    let reqs = vec![req("pt1.1", "Zorp 在外部資料的 AUROC 為 0.731", &[]), req("pt2.1", "Wug 的敏感度較低（在特異度 0.90 下為 0.412）", &["zed2001"])];
    let brief = coverage_brief(&reqs);
    for has in ["1. Zorp", "2. Wug", "0.412", "0.90", "\\cite{zed2001}", "do not copy"] {
        assert!(brief.contains(has), "{has}: {brief}");
    }
    assert!(coverage_brief(&[]).is_empty());
    let first = "Zorp reached an AUROC of 0.731 on the external data.";
    let short = "Wug was less sensitive than Zorp.";
    let full = "At a specificity of 0.90, the sensitivity of Wug was only 0.412 \\cite{zed2001}.";
    let u = unit(&format!("{first} {short}"), reqs.clone(), vec![]);
    assert_eq!(missing(&u, vec![cov("pt1.1", first)]), ["pt2.1"], "the second point is nowhere");
    assert_eq!(missing(&u, vec![cov("pt1.1", first), cov("pt2.1", short)]), ["pt2.1"], "its detail is missing");
    let u = unit(&format!("{first}\n{full}"), reqs, vec![]);
    assert!(missing(&u, vec![cov("pt1.1", first), cov("pt2.1", full)]).is_empty());
}

#[test]
fn topic_mention_is_not_coverage() {
    let topic = "We also studied Zorp on the external data.";
    let ask = |text: &str, keys: &[&str], paragraph: &str, quote: &str| {
        let u = unit(paragraph, vec![req("pt1.1", text, keys)], vec![line("t#r1", "card t", "t | - | Zorp | AUROC=0.731")]);
        match (missing(&u, vec![cov("pt1.1", quote)]).len(), open(&u, vec![cov("pt1.1", quote)]).len()) {
            (1, 0) => "missing",
            (0, 1) => "unresolved",
            (0, 0) => "covered",
            _ => "both",
        }
    };
    assert_eq!(ask("Zorp 在外部資料的 AUROC 為 0.731", &[], topic, topic), "missing", "no number");
    assert_eq!(ask("Zorp 先前已被研究", &["zed2001"], topic, topic), "missing", "no citation");
    assert_eq!(ask("Zorp 的外部表現", &[], topic, "Zorp"), "missing", "a name alone is no sentence");
    assert_eq!(ask("Zorp 的外部表現", &[], topic, "Zorp did well on the external data."), "missing", "not in the paragraph");
    assert_eq!(ask("以 DeLong 檢定比較 Zorp", &[], topic, topic), "unresolved", "no operation");
    assert_eq!(ask("Zorp 的特異度", &[], topic, topic), "unresolved", "no measure");
    assert_eq!(ask("Zorp 在開發資料上的表現", &[], topic, topic), "unresolved", "another data set");
    assert_eq!(ask("Blick 在外部資料上的表現", &[], topic, topic), "unresolved", "another name");
    assert_eq!(ask("Zorp 的外部表現", &[], topic, topic), "covered");
    let good = "Zorp had an AUROC of 0.731 on the external data.";
    assert_eq!(ask("Zorp 在外部資料的 AUROC 為 0.731", &[], good, good), "covered");
    let u = unit(good, vec![req("pt1.1", "Zorp 在外部資料的 AUROC 為 0.731", &[])], vec![line("t#r1", "card t", "t | - | Zorp | AUROC=0.731")]);
    let with = |source_id: &str, quote: &str| Coverage { witnesses: vec![Witness { source_id: source_id.into(), quote: quote.into(), supports: "AUROC".into() }], ..cov("pt1.1", good) };
    assert!(missing(&u, vec![with("t#r1", "AUROC=0.731")]).is_empty() && open(&u, vec![with("t#r1", "AUROC=0.731")]).is_empty());
    assert_eq!(open(&u, vec![with("t#r1", "AUROC=0.799")]), ["pt1.1"], "a witness that is not in its line");
    assert_eq!(open(&u, vec![with("t#r9", "AUROC=0.731")]), ["pt1.1"], "a line that does not exist");
    assert!(open(&u, vec![]).is_empty(), "no entry is missing, not unresolved");
}

#[test]
fn unknown_event_cannot_be_invented() {
    let was = "A reader saw 30 of 412 scans \\cite{a}.";
    let invented = "A reader missed a Blick in 30 of 412 scans \\cite{a}.";
    let silent = unit(was, vec![], vec![line("a", "cite a", "\\cite{a}: A review of how a reader saw 412 scans")]);
    assert!(!replaced(&silent, was, invented), "no source tells the event");
    assert!(!replaced(&silent, was, "A reader missed every Blick \\cite{a}."), "also not while the count goes");
    assert!(replaced(&silent, was, "A reader saw scans \\cite{a}."), "the empty count may go");
    let told = unit(was, vec![], vec![line("a", "cite a", "\\cite{a}: A reader missed a Blick in 30 of 412 scans")]);
    assert!(replaced(&told, was, invented));
    let p = review_prompt(&silent, &[]);
    assert!(p.system.contains("Never add an event"), "{}", p.system);
}

#[test]
fn nested_counts_cannot_merge() {
    let was = "A Blick was seen in 30 of 412 patients \\cite{a}.";
    let merged = "A Blick was seen in 30 of 80 patients \\cite{a}.";
    let u = unit(was, vec![], vec![line("a", "cite a", "\\cite{a}: 5 of 80 patients had a Wug, a Blick was seen in 30 of 412 patients")]);
    assert!(!replaced(&u, was, merged), "one line holds both numbers, never as one count");
    let wrong = "A Wug was seen in 5 of 412 patients \\cite{a}.";
    let u = unit(wrong, vec![], u.sources.clone());
    assert!(replaced(&u, wrong, "A Wug was seen in 5 of 80 patients \\cite{a}."), "the count as the source has it");
    assert!(review_prompt(&u, &[]).system.contains("different denominators"));
}

#[test]
fn related_metric_is_not_direct_support() {
    let was = "A high Zorp score predicts a Wug \\cite{a}.";
    let note = "\\cite{a}: the author's note: about the Blick score, a related measure, and the Wug";
    let u = unit(was, vec![req("pt1.1", "Zorp 分數與 Wug", &["a"])], vec![line("a", "cite a", note)]);
    let p = review_prompt(&u, &[]);
    assert!(p.system.contains("related measure is no support") && p.system.contains("a fitting citation is needed") && p.user.contains(note), "{}", p.system);
    // the program never takes a citation out by itself: the author gets the sentence and the fix
    assert!(!replaced(&u, was, "A high Zorp score may predict a Wug."));
    assert_eq!(missing(&u, vec![cov("pt1.1", "A high Zorp score may predict a Wug.")]), ["pt1.1"]);
}

/// Every rule and exception of the section check, by the words that carry it.
const LEGACY: &[(&str, &str)] = &[
    ("1 lines and limits", "More than the result's lines allow, or past a limit"),
    ("2a low power", "Low power or a wide interval rules nothing out"),
    ("2b null interval", "An interval that includes the null shows no direction"),
    ("2b no agreement", "do not agree in direction, support an effect, or show equality, little effect or being consistent with no true difference"),
    ("2c excluded value", "excludes a value is not compatible or closely aligned with that value"),
    ("2d non-significant", "does not show that something helps little or offers limited benefit"),
    ("3 conjecture", "A conjecture written as fact: a cause, mechanism or transfer nobody measured"),
    ("3 modal", "no may, might or could"),
    ("4a cited mouth", "A finding put into a cited work's mouth"),
    ("4b other measure", "a comparison with a cited work that measured something else"),
    ("4c other group", "a count given to another group than the author's note gives it to"),
    ("4d empty count", "sample size or count given without what was found in it (`fix` may then drop that count)"),
    ("5a practical claim", "A practical claim (can replace, ready for use, safe) the study did not test"),
    ("5b order", "a recommendation worded as an order (should, must, need to) where the author's own is a suggestion: `fix` changes the order to may consider"),
    ("6a not done", "Something done, found or counted that the evidence does not hold"),
    ("6b own sum", "a sum of counts it gives apart"),
    ("6c wrong owner", "a number given to another model, group, threshold or data set"),
    ("6d order of steps", "a step put before or after another when it was the other way round"),
    ("6e every number", "compare model, group, threshold, data set and analysis; two numbers of different analyses never explain each other"),
    ("6f one condition", "A fall or rise is of one model, before and after, under one condition"),
    ("6f two conditions", "a value the evidence gives at two conditions is compared at the same one"),
    ("6g limit", "An effect of a limit goes the way the limit says"),
    ("7 wrong word", "A person, group or method called by another word than the evidence uses for it (`fix` puts the evidence's word)"),
    ("8a instruction", "An instruction to the writer copied into the text"),
    ("8a keep fact", "`fix` keeps the fact and drops the instruction"),
    ("8b verdict", "a program's verdict told as a result (passed verification, zero flags): `fix` says what was found instead"),
    ("9 lab words", "A word listed under Laboratory words, wherever it stands and however careful the sentence"),
    ("own statements", "The author's own statements (listed with their basis)"),
    ("own hedged", "worded as a conjecture (may, might, could) or a suggestion (worth considering, can be considered first, promising), or when its basis is data: never name it"),
    ("own as fact", "the only correction is the modal word, keeping the author's meaning"),
    ("descriptive", "A descriptive comparison whose interval lies wholly on one side may be called higher or better (outperformed)"),
    ("descriptive said once", "paragraph or section says it is descriptive"),
    ("descriptive no repeat", "do not ask each sentence to say there was no formal test"),
    ("careful", "A sentence that is already careful (says may or might, says the direction is undetermined, or states a number as the evidence has it) is not named"),
    ("careful in part", "a may on one part of a sentence does not excuse another part"),
    ("style", "A matter of style, order or completeness is not named"),
    ("doubt", "When in doubt, leave it"),
    ("sentence", "the whole sentence copied exactly"),
    ("why", "one short clause in Traditional Chinese"),
    ("fix", "the smallest change of that one sentence that the evidence allows"),
    ("fix names", "adding no statement and no name or abbreviation the sentence lacks (a name of the evidence only where the sentence names the wrong thing)"),
    ("fix punctuation", "no new punctuation beyond periods and commas"),
];

#[test]
fn legacy_claim_rules_preserved() {
    let u = unit("One sentence of this paragraph.", vec![], vec![]);
    let new = review_prompt(&u, &[]).system;
    let old = check_prompt(&RecordCard::default(), &Lines::default(), &[], &[], &[]).system;
    for (rule, words) in LEGACY {
        assert!(old.contains(words), "the list is wrong about the old rule {rule}");
        assert!(new.contains(words), "the new prompt lost rule {rule}: {words}");
    }
}

/// `(sentence, fix)`: the fix drops the interval of a value taken at the wrong condition.
fn wrong_condition() -> (ReviewUnit, &'static str, &'static str) {
    let was = "At the low setting Zorp reached 0.731 (95\\% CI 0.702 to 0.760).";
    let fix = "At the low setting Zorp reached 0.645.";
    let rows = vec![line("t#r1", "card t", "t | - | Zorp | high=0.731 (0.702 to 0.760)"), line("t#r2", "card t", "t | - | Zorp | low=0.645")];
    (unit(was, vec![], rows), was, fix)
}

fn proven(u: &ReviewUnit, was: &str, fix: &str, verdict: Verdict) -> bool {
    matches!(para::apply_repair_by(&u.text, u, &repair(was, fix), &[], str::to_string, |_, _| verdict.clone()), Fixed::Replaced(..))
}

#[test]
fn a_changed_number_goes_in_only_when_proven() {
    let (u, was, fix) = wrong_condition();
    assert!(proven(&u, was, fix, Verdict::Verified), "fewer numbers, and the interval's name goes with them");
    assert!(!proven(&u, was, fix, Verdict::Unresolved(String::new())));
    assert!(!proven(&u, was, fix, Verdict::Conflict("another group".into())));
    assert!(!proven(&u, was, "At the low setting Wug reached 0.645.", Verdict::Verified), "a name the sentence had is lost");
    assert!(!proven(&u, was, "At the BlickSet setting Zorp reached 0.645.", Verdict::Verified), "a name no source has");
}

#[test]
fn proof_never_touches_typed_text_or_a_citation() {
    let (mut u, was, fix) = wrong_condition();
    u.author_typed = true;
    assert!(!proven(&u, was, fix, Verdict::Verified), "typed text is only marked");
    let was = "Zorp reached 0.731 \\cite{a}.";
    let u = unit(was, vec![], vec![]);
    assert!(!proven(&u, was, "Zorp reached 0.645.", Verdict::Verified));
    assert!(!proven(&u, was, "Zorp reached 0.645 \\cite{b}.", Verdict::Verified));
    assert!(matches!(apply_repair("Another text.", &u, &repair(was, "x"), &[], str::to_string), Fixed::Missing));
}

/// A table of eight rows, three limits and two statements of the author.
fn normal_unit() -> (ReviewUnit, Vec<Said>) {
    let rows = (1..=8).map(|k| line(&format!("tab:zorp#r{k}"), "card tab:zorp", &format!("tab:zorp | - | Group {k} | AUROC=0.{k:03} (0.100 to 0.900); Sensitivity=0.{k:03}; Specificity=0.900; Cases={k}0 of 90"))).collect();
    let mut u = unit(&"Zorp reached an AUROC of 0.731 on the external data. ".repeat(12), (1..=4).map(|k| req(&format!("pt{k}.1"), &"Zorp 在外部資料上的表現".repeat(3), &[])).collect(), rows);
    u.limits = (1..=3).map(|k| format!("Limit {k}: one site only, so nothing is said about other sites or other scanners.")).collect();
    u.limits.push(format!("{LAB_WORDS}blick, wug arm"));
    u.descriptive_context = vec!["All subgroup comparisons of Zorp were descriptive.".into()];
    let said = vec![Said { about: "the take-home message".into(), basis: "suggestion".into(), text: "可優先考慮 Zorp".into(), en: "Zorp is worth considering first.".into() }; 2];
    (u, said)
}

#[test]
fn a_normal_unit_fits_and_a_long_one_is_told_never_cut() {
    let (mut u, said) = normal_unit();
    let p = review_prompt(&u, &said);
    assert_eq!(too_long(&p), None, "{} + {}", p.system.chars().count(), p.user.chars().count());
    for has in ["pt4.1", "[tab:zorp#r8] tab:zorp |", "Limit 3:", "## Laboratory words\nblick, wug arm", "## Said to be descriptive", "[suggestion]", "## The paragraph (p1)"] {
        assert!(p.user.contains(has), "{has}");
    }
    assert!(!p.user.contains(LAB_WORDS));
    u.sources.push(line("x", "entry 1", &"long ".repeat(4000)));
    let long = review_prompt(&u, &said);
    assert_eq!(too_long(&long), Some(long.system.chars().count() + long.user.chars().count()));
    assert!(long.user.contains(&"long ".repeat(4000)) && long.user.contains("Limit 3:") && long.user.contains("(entry 1) long"));
}

#[test]
fn the_reply_is_read_by_its_schema() {
    let schema = review_schema();
    for path in ["/properties/coverage/items/required", "/properties/repairs/items/required", "/properties/repairs/items/properties/witnesses/items/required"] {
        assert!(schema.pointer(path).is_some(), "{path}: {schema}");
    }
    let got = parse_review(r#"```json
{"coverage":[{"requirement_id":"pt1.1","quote":"q","witnesses":[]}],"repairs":[{"sentence":"s","fix":"f","why":"w","witnesses":[{"source_id":"a","quote":"q","supports":"x"}]}]}
```"#)
    .unwrap();
    assert_eq!((got.coverage[0].requirement_id.as_str(), got.repairs[0].witnesses[0].source_id.as_str()), ("pt1.1", "a"));
    assert!(parse_review(r#"{"flags":[]}"#).is_err(), "another reply is no empty review");
}

#[test]
fn a_laboratory_word_is_not_asked_of_the_text() {
    let good = "The adapted model was tested on the external data.";
    let mut u = unit(good, vec![req("pt1.1", "以 WugArm 在外部資料測試", &[])], vec![]);
    assert_eq!(open(&u, vec![cov("pt1.1", good)]), ["pt1.1"]);
    u.limits = vec![format!("{LAB_WORDS}WugArm")];
    assert!(missing(&u, vec![cov("pt1.1", good)]).is_empty() && open(&u, vec![cov("pt1.1", good)]).is_empty());
}

#[test]
fn english_terms_inside_chinese_are_read() {
    let good = "Zorp was tested on the external data.";
    for point in ["比較Zorp的AUROC值", "比較Zorp的PPV值"] {
        let u = unit(good, vec![req("pt1.1", point, &[])], vec![]);
        assert_eq!(open(&u, vec![cov("pt1.1", good)]), ["pt1.1"], "{point}");
    }
}

#[test]
fn a_year_in_a_citation_key_is_no_count() {
    let was = "A Blick was seen by eye \\cite{zed2001}.";
    let u = unit(was, vec![], vec![]);
    assert!(replaced(&u, was, "A Blick was visible by eye \\cite{zed2001}."));
}

#[test]
fn spelled_out_number_is_not_missing() {
    let ask = |point: &str, text: &str| {
        let u = unit(text, vec![req("pt1.1", point, &[])], vec![]);
        (missing(&u, vec![cov("pt1.1", text)]), open(&u, vec![cov("pt1.1", text)]))
    };
    let none = (vec![], vec![]);
    let text = "Zorp saw a Blick in five percent of forty-two scans.";
    assert_eq!(ask("Zorp 在 42 次掃描的 5% 看到 Blick", text), none);
    assert_eq!(ask("Zorp 看了 112 次", "Zorp read one hundred and twelve scans."), none);
    assert_eq!(ask("Zorp 看了 2400 次", "Zorp read two thousand four hundred scans."), none);
    assert_eq!(ask("Zorp 分成 10 與 12 次", "Zorp read ten and twelve scans."), none, "two numbers, not their sum");
    assert_eq!(ask("Zorp 在 43 次掃描看到 Blick", text).0, ["pt1.1"], "another number is missing");
}

#[test]
fn synonym_is_unresolved_not_missing() {
    let text = "Zorp had a true positive rate of 0.412.";
    let u = unit(text, vec![req("pt1.1", "Zorp 的敏感度為 0.412", &[])], vec![]);
    let reply = ReviewReply { coverage: vec![cov("pt1.1", text)], repairs: vec![] };
    assert!(verify_coverage(&u, &reply).is_empty());
    let why = unresolved_coverage(&u, &reply);
    assert!(why.len() == 1 && why[0].0 == "pt1.1" && why[0].1.contains("「敏感度」"), "{why:?}");
    // a number that is gone as well: certainly missing, and only that
    let u = unit(text, vec![req("pt1.1", "Zorp 的敏感度為 0.731", &[])], vec![]);
    assert_eq!(missing(&u, vec![cov("pt1.1", text)]), ["pt1.1"]);
    assert!(open(&u, vec![cov("pt1.1", text)]).is_empty());
}

#[test]
fn exact_duplicates_are_sent_once() {
    let mut u = unit("One sentence of this paragraph.", vec![], vec![line("a", "entry 1", "Zorp line."), line("b", "entry 1", "Zorp line."), line("c", "cite z", "Zorp line.")]);
    u.limits = vec!["One site only.".into(), "One site only.".into(), format!("{LAB_WORDS}blick"), format!("{LAB_WORDS}blick")];
    let p = review_prompt(&u, &[]);
    assert_eq!(p.user.matches("One site only.").count(), 1);
    assert_eq!(p.user.matches("blick").count(), 1);
    assert_eq!(p.user.matches("Zorp line.").count(), 2, "the same words of another work stay");
    assert!(p.user.contains("[a] (entry 1)") && p.user.contains("[c] (cite z)"));
}
