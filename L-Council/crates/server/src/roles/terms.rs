//! Package G2: the search person's terms: which technical terms of a text the author does not know
//! yet (L-Brain's cards and the everyday-word filters, read through `lore-learn` / `lore-words`),
//! and a card draft for one term, always from a web search (知識建立一定要上網查).
//!
//! `spot` runs `lore_learn::find_terms` (the term finder L-Slide's 不熟 marks and L-Paper's 寫書 use)
//! over the text against L-Brain's card names, with the same word filters as `terms_for` (the built-in
//! lists and L-Reader's `ignore-words.txt`). It keeps the terms whose state is 不熟: no card yet, or
//! a card the author marked 不熟. A card he knows (熟) or is learning (學習中) never comes back.
//! Everyday words are left out only as far as `find_terms` leaves them out (function and general
//! words, the ignore list): a single non-acronym word, or a phrase said once, is not found at all;
//! a short all-caps everyday word (`BIG`, `OK`) is found like an acronym until it is on the
//! author's ignore list. `card` asks the shared `lore-card` task (Claude with web search, the task
//! of `lore_cards::search`) with lore-cards' own `CARD_SYSTEM`; an answer without a page read is
//! refused, never made up locally.
//!
//! Frozen: the name [`BrainTerms`], [`BrainTerms::new`], and `impl lc_core::Terms for BrainTerms`.

use crate::llm::{Ask, Models};
use async_trait::async_trait;
use lc_core::{CardDraft, Error, Result, Source, Terms};
use lore_learn::{Familiar, KbName, Matcher, Term};
use lore_words::{Filters, phrase_key};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;

/// The shared card task (`lore_cards::search::TASK`): Claude with web search, never the local model.
const CARD_TASK: &str = lore_cards::search::TASK;
/// A term longer than this is not a term (lore-cards' own limit for a card title).
const TERM_MAX: usize = 120;
/// The sentence a term came from is cut to this many characters before it is sent.
const CONTEXT_MAX: usize = 300;

/// What `spot` and `card` read from outside this file: L-Brain's cards, the word filters and the
/// author's field. The real one reads the files through `lore-learn` / `lore-words` / `lore-cards`;
/// tests put a fake in its place, so that none of them needs a real knowledge base.
trait Reading: Send + Sync {
    /// Every card name (title or alias) with the author's state. `None` = L-Brain's data was not
    /// found (no spaces): nothing can be compared.
    fn names(&self) -> Option<Vec<KbName>>;
    /// The everyday-word filters.
    fn filters(&self) -> Filters;
    /// The author's field (`private/shared/profile.toml`), empty when not set.
    fn field(&self) -> String;
}

/// The files of this machine, found through lore-home.
struct HomeReading(lore_home::Home);

impl Reading for HomeReading {
    fn names(&self) -> Option<Vec<KbName>> {
        let spaces = lore_learn::space_dirs(&self.0);
        if spaces.is_empty() {
            return None;
        }
        Some(lore_learn::load_names(&spaces, &lore_learn::member(&self.0)))
    }

    fn filters(&self) -> Filters {
        // the filter file `lore_learn::terms_for` reads: L-Reader's ignore list, read-only
        self.0.app_dir("LoreReader").map(|d| Filters::with_file(&d.join("ignore-words.txt"))).unwrap_or_default()
    }

    fn field(&self) -> String {
        lore_cards::search::field(&self.0)
    }
}

/// No home: nothing to read.
struct NoBrain;

impl Reading for NoBrain {
    fn names(&self) -> Option<Vec<KbName>> {
        None
    }
    fn filters(&self) -> Filters {
        Filters::default()
    }
    fn field(&self) -> String {
        String::new()
    }
}

pub struct BrainTerms {
    models: Arc<Models>,
    reading: Arc<dyn Reading>,
}

impl BrainTerms {
    /// `home` = where L-Brain's cards are found. `None` (or L-Brain's data not found): `spot` has
    /// nothing to compare with and returns an empty list, no error.
    pub fn new(models: Arc<Models>, home: Option<lore_home::Home>) -> BrainTerms {
        let reading: Arc<dyn Reading> = match home {
            Some(h) => Arc::new(HomeReading(h)),
            None => Arc::new(NoBrain),
        };
        BrainTerms { models, reading }
    }

    #[cfg(test)]
    fn with_reading(models: Arc<Models>, reading: Arc<dyn Reading>) -> BrainTerms {
        BrainTerms { models, reading }
    }
}

/// Is this one of the false terms of a paper's references ("Smith et", "et al")? (The same three
/// tests 寫書's `found_terms` makes.)
fn is_citation(t: &str) -> bool {
    let l = t.to_lowercase();
    l.ends_with(" et") || l.contains(" et al") || l.ends_with(" al")
}

/// Where the term first appears in `text` (bytes); a term that cannot be found again goes last.
fn first_at(t: &Term, text: &str) -> usize {
    Matcher::new(t.forms.iter().cloned().chain(t.short.clone())).find(text).first().map(|r| r.0).unwrap_or(usize::MAX)
}

/// Filter out non-term measurement/dimension/file-code tokens like `10MM8MM`, `15MM`, `2DX`, `CM03`.
fn is_noise_token(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return true;
    }
    if t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return true;
    }
    // Short uppercase prefix + digits (e.g. CM03, FIG2, V12)
    let bytes = t.as_bytes();
    if bytes.len() <= 6 && bytes.iter().any(|b| b.is_ascii_digit()) && bytes.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
        return true;
    }
    false
}

/// The terms of `text` the author does not know yet, each once, in order of appearance.
fn unknown_terms(text: &str, names: &[KbName], filters: &Filters) -> Vec<String> {
    let found = lore_learn::find_terms(&[(String::new(), text.to_string())], names, filters);
    let mut terms: Vec<(usize, &Term)> = found.terms.iter().filter(|t| t.state == Familiar::Unknown && !t.understood && !is_citation(&t.text) && !is_noise_token(&t.text)).map(|t| (first_at(t, text), t)).collect();
    terms.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.text.cmp(&b.1.text)));
    let mut seen = HashSet::new();
    terms.into_iter().filter(|(_, t)| seen.insert(phrase_key(&t.text))).map(|(_, t)| t.text.clone()).collect()
}

/// The reply of the card search: lore-cards' shape without the long explanation.
fn card_schema() -> Value {
    json!({
        "type": "object",
        "required": ["found"],
        "properties": {
            "found": { "type": "boolean" },
            "summary": { "type": "string" },
            "sources": { "type": "array", "items": { "type": "string" } }
        }
    })
}

/// A title as one line of Markdown link text.
fn link_text(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace('[', "(").replace(']', ")")
}

/// The summary, then the 來源 section with one line per page read.
fn card_body(summary: &str, sources: &[Source]) -> String {
    let lines: Vec<String> = sources
        .iter()
        .map(|s| match link_text(&s.title) {
            t if t.is_empty() => format!("- {}", s.url),
            t => format!("- [{t}]({})", s.url),
        })
        .collect();
    format!("{}\n\n## 來源\n\n{}", summary.trim(), lines.join("\n"))
}

#[async_trait]
impl Terms for BrainTerms {
    async fn spot(&self, text: &str) -> Result<Vec<String>> {
        if text.trim().is_empty() {
            return Ok(vec![]);
        }
        let (reading, text) = (self.reading.clone(), text.to_string());
        // the cards are read from files: off the async threads
        tokio::task::spawn_blocking(move || match reading.names() {
            Some(names) => unknown_terms(&text, &names, &reading.filters()),
            None => vec![],
        })
        .await
        .map_err(|_| Error::Unavailable("名詞比對中斷了，請再說一次".into()))
    }

    async fn card(&self, term: &str, context: &str) -> Result<CardDraft> {
        let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
        if term.is_empty() {
            return Err(Error::Invalid("沒有名詞，請先選一個名詞".into()));
        }
        if term.chars().count() > TERM_MAX {
            return Err(Error::Invalid("這不是一個名詞，請選短一點的詞".into()));
        }
        let reading = self.reading.clone();
        let field = tokio::task::spawn_blocking(move || reading.field()).await.unwrap_or_default();
        let mut user = format!("術語：{term}");
        if !field.is_empty() {
            user += &format!("\n作者的領域：{field}");
        }
        let context: String = context.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(CONTEXT_MAX).collect();
        if !context.is_empty() {
            user += &format!("\n這個詞出現的句子：{context}");
        }
        let ask = Ask::new(lore_cards::search::CARD_SYSTEM, user).json(card_schema());
        let (answer, read) = self.models.web_json(CARD_TASK, &ask).await.map_err(|e| Error::Unavailable(format!("沒有查到「{term}」：{e}。請確認網路和模型後再試")))?;
        // 知識建立一定要上網查: an answer from a call that read no page is no card
        if read.is_empty() {
            return Err(Error::Unavailable(format!("「{term}」沒有上網查到任何頁面，沒有建立卡片。請確認網路後再試")));
        }
        let summary = answer["summary"].as_str().map(str::trim).unwrap_or_default();
        if answer["found"] == false || summary.is_empty() {
            return Err(Error::Unavailable(format!("網路上查不到「{term}」可靠的說明，沒有建立卡片。請換個說法再試")));
        }
        let web: Vec<lore_llm::WebSource> = read.into_iter().map(|s| lore_llm::WebSource { url: s.url, title: s.title }).collect();
        let sources: Vec<Source> = lore_cards::search::card_sources(&answer, &web).into_iter().map(|w| Source { url: w.url, title: w.title }).collect();
        Ok(CardDraft { term, body: card_body(summary, &sources), sources })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::Models;
    use lore_llm::{LlmProvider, MockProvider};

    /// A knowledge base in memory.
    struct Fake {
        names: Option<Vec<KbName>>,
        field: String,
        /// The lines of the author's `ignore-words.txt`.
        ignore: Vec<String>,
    }

    impl Reading for Fake {
        fn names(&self) -> Option<Vec<KbName>> {
            self.names.clone()
        }
        fn filters(&self) -> Filters {
            Filters::new(&self.ignore)
        }
        fn field(&self) -> String {
            self.field.clone()
        }
    }

    fn name(n: &str, state: Familiar) -> KbName {
        KbName { name: n.into(), card: format!("card-{}", n.to_lowercase().replace(' ', "-")), title: n.into(), state }
    }

    fn terms_over(names: Option<Vec<KbName>>) -> BrainTerms {
        terms_ignoring(names, &[])
    }

    fn terms_ignoring(names: Option<Vec<KbName>>, ignore: &[&str]) -> BrainTerms {
        BrainTerms::with_reading(Arc::new(Models::scripted(&[])), Arc::new(Fake { names, field: String::new(), ignore: ignore.iter().map(|s| s.to_string()).collect() }))
    }

    /// A card search that read these pages and answered `reply`.
    fn searching(reply: &str, pages: &[&str]) -> Arc<Models> {
        let p: Arc<dyn LlmProvider> = Arc::new(MockProvider::new(vec![reply.to_string()]).with_sources(pages).named("mock-card"));
        Arc::new(Models::with_providers(vec![(CARD_TASK, p)]))
    }

    fn drafting(models: Arc<Models>, field: &str) -> BrainTerms {
        BrainTerms::with_reading(models, Arc::new(Fake { names: None, field: field.into(), ignore: vec![] }))
    }

    const TEXT: &str = "The street canopy index tells us little here. We trained a GNN on the tree rows. \
        Then the GNN was compared with attention rollout, because attention rollout changes only the scores. \
        The street canopy index stays as it was.";

    #[tokio::test]
    async fn a_term_the_author_knows_is_not_spotted() {
        // 熟 and 學習中 are cards he has; only 不熟 (a card he marked, or no card) is spotted
        let t = terms_over(Some(vec![name("GNN", Familiar::Known), name("Street Canopy Index", Familiar::Known), name("Attention Rollout", Familiar::Learning)]));
        assert_eq!(t.spot(TEXT).await.unwrap(), Vec::<String>::new());
        // a card he marked 不熟 is still one he does not know yet
        let t = terms_over(Some(vec![name("GNN", Familiar::Known), name("Street Canopy Index", Familiar::Unknown)]));
        let got = t.spot(TEXT).await.unwrap();
        assert!(got.iter().any(|g| g.eq_ignore_ascii_case("street canopy index")), "{got:?}");
        assert!(!got.iter().any(|g| g == "GNN"), "{got:?}");
    }

    #[tokio::test]
    async fn everyday_words_are_not_spotted() {
        let t = terms_over(Some(vec![name("Method", Familiar::Unknown), name("House", Familiar::Unknown)]));
        let text = "The results of the method were good, and the house near the road was fine. \
            The method is simple. The method works and the results show it. We think this is a good idea. \
            THE RESULTS ARE IN. IT IS ALL TRUE.";
        assert_eq!(t.spot(text).await.unwrap(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn english_terms_inside_chinese_text_are_spotted() {
        let t = terms_over(Some(vec![]));
        let got = t.spot("我們用 GNN 比較 attention rollout，結果 attention rollout 只改了分數。").await.unwrap();
        assert_eq!(got, vec!["GNN".to_string(), "attention rollout".to_string()]);
    }

    /// What the term finder of lore-learn cannot see (reported to the main line): a word or a
    /// phrase that is no acronym, no card name and is said only once. This test pins the limit so
    /// that a change of `find_terms` shows up here.
    #[tokio::test]
    async fn a_word_or_phrase_said_once_without_a_card_is_a_known_limit() {
        let t = terms_over(Some(vec![]));
        assert_eq!(t.spot("We used softmax and kernel density estimation here.").await.unwrap(), Vec::<String>::new());
        // the same phrase said twice is found
        assert_eq!(t.spot("We used kernel density estimation. Kernel density estimation is smooth.").await.unwrap(), vec!["kernel density estimation".to_string()]);
    }

    #[tokio::test]
    async fn the_authors_ignore_list_is_honoured() {
        // two capitals that are no term (`OK`) are found like an acronym; his ignore list drops them
        let text = "OK, so the GNN works. OK, we go on.";
        assert!(terms_over(Some(vec![])).spot(text).await.unwrap().contains(&"OK".to_string()));
        assert_eq!(terms_ignoring(Some(vec![]), &["ok"]).spot(text).await.unwrap(), vec!["GNN".to_string()]);
    }

    #[tokio::test]
    async fn a_term_he_does_not_know_yet_is_spotted_once() {
        let t = terms_over(Some(vec![name("Street Canopy Index", Familiar::Known)]));
        let got = t.spot(TEXT).await.unwrap();
        // GNN comes up twice and attention rollout twice: each is spotted once, the first to appear first
        assert_eq!(got.iter().filter(|g| g.as_str() == "GNN").count(), 1, "{got:?}");
        assert_eq!(got.iter().filter(|g| g.eq_ignore_ascii_case("attention rollout")).count(), 1, "{got:?}");
        let at = |s: &str| got.iter().position(|g| g.eq_ignore_ascii_case(s)).unwrap_or_else(|| panic!("{s} not in {got:?}"));
        assert!(at("GNN") < at("attention rollout"), "{got:?}");
        assert!(!got.iter().any(|g| g.to_lowercase().contains("canopy")), "a card he knows: {got:?}");
        // the same term in another spelling is still one term
        let again = t.spot("A GNN here. Another GNN there. The GNNs are the same.").await.unwrap();
        assert_eq!(again, vec!["GNN".to_string()]);
    }

    #[tokio::test]
    async fn without_l_brain_nothing_is_spotted_and_nothing_fails() {
        // no home at all
        let none = BrainTerms::new(Arc::new(Models::scripted(&[])), None);
        assert_eq!(none.spot(TEXT).await.unwrap(), Vec::<String>::new());
        // a home whose L-Brain data is not found
        let missing = terms_over(None);
        assert_eq!(missing.spot(TEXT).await.unwrap(), Vec::<String>::new());
        // a knowledge base with no card at all: everything technical is unknown
        let empty = terms_over(Some(vec![]));
        assert!(empty.spot(TEXT).await.unwrap().iter().any(|g| g == "GNN"));
        // nothing to look at
        assert_eq!(empty.spot("  \n ").await.unwrap(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_card_draft_ends_with_the_pages_read() {
        let models = searching(
            r#"{"found": true, "summary": "GNN 是在圖上傳遞訊息的神經網路。", "sources": ["https://example.org/gnn", "https://example.org/never-read"]}"#,
            &["https://example.org/gnn", "https://example.org/survey"],
        );
        let t = drafting(models.clone(), "都市氣候");
        let draft = t.card("  GNN ", "We trained a GNN on the tree rows.").await.unwrap();
        assert_eq!(draft.term, "GNN");
        // the page the model named and the search really read, not the one it made up
        assert_eq!(draft.sources, vec![Source { url: "https://example.org/gnn".into(), title: String::new() }]);
        assert!(draft.body.starts_with("GNN 是在圖上傳遞訊息的神經網路。"), "{}", draft.body);
        assert!(draft.body.ends_with("## 來源\n\n- https://example.org/gnn"), "{}", draft.body);
        // lore-cards' own prompt, the shared card task, the term, the field and the sentence
        let sent = models.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "lore-card");
        assert_eq!(sent[0].1.system, lore_cards::search::CARD_SYSTEM);
        for part in ["術語：GNN", "作者的領域：都市氣候", "We trained a GNN on the tree rows."] {
            assert!(sent[0].1.user.contains(part), "{part} in {}", sent[0].1.user);
        }
        // no field, no sentence: only the term
        let models = searching(r#"{"found": true, "summary": "說明。", "sources": []}"#, &["https://example.org/a", "https://example.org/b"]);
        let draft = drafting(models.clone(), "").card("GNN", "").await.unwrap();
        assert_eq!(models.sent()[0].1.user, "術語：GNN");
        // none named: the pages the search read (up to three), each as a line of the 來源 section
        assert_eq!(draft.sources.len(), 2);
        assert!(draft.body.ends_with("## 來源\n\n- https://example.org/a\n- https://example.org/b"), "{}", draft.body);
    }

    #[tokio::test]
    async fn a_card_without_a_page_read_is_refused() {
        // an answer, but the search read no page
        let t = drafting(searching(r#"{"found": true, "summary": "憑記憶寫的說明。", "sources": ["https://example.org/x"]}"#, &[]), "");
        assert!(matches!(t.card("GNN", "").await, Err(Error::Unavailable(_))));
        // a page was read, but nothing reliable was found
        let t = drafting(searching(r#"{"found": false}"#, &["https://example.org/a"]), "");
        assert!(matches!(t.card("GNN", "").await, Err(Error::Unavailable(_))));
        let t = drafting(searching(r#"{"found": true, "summary": "  "}"#, &["https://example.org/a"]), "");
        assert!(matches!(t.card("GNN", "").await, Err(Error::Unavailable(_))));
        // no model that can search at all: no local fallback, no draft
        let t = drafting(Arc::new(Models::scripted(&[])), "");
        let e = t.card("GNN", "").await.unwrap_err();
        assert!(matches!(e, Error::Unavailable(_)) && e.to_string().contains("請"), "{e}");
    }

    #[tokio::test]
    async fn an_empty_term_makes_no_call() {
        let models = searching(r#"{"found": true, "summary": "說明。"}"#, &["https://example.org/a"]);
        let t = drafting(models.clone(), "");
        assert!(matches!(t.card("", "a sentence").await, Err(Error::Invalid(_))));
        assert!(matches!(t.card(" \n\t ", "").await, Err(Error::Invalid(_))));
        assert!(matches!(t.card(&"x".repeat(200), "").await, Err(Error::Invalid(_))));
        assert!(models.sent().is_empty(), "no model was called");
    }
}
