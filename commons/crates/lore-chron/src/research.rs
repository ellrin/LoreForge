//! One piece of research, shared by every Lore app: what it asks, its stages, what the author
//! knows and does not know, the literature, and which document of which app belongs to it.
//!
//! It is an ordinary L-Chron project (the frozen types stay as they are) plus one file,
//! `projects/<pid>/research.json`. The project's id is the one id every app uses. The stages are
//! milestones tagged `stage:<id>`, so L-Chron shows and reminds about them like any other.
//!
//! | who | what |
//! |---|---|
//! | L-Chron, L-Echo | [`Research::create`], [`Research::view`] (`next` = what to do now) |
//! | L-Brain | [`Research::put_topics`], [`Research::set_topic`] |
//! | L-Reader, L-Paper | [`Research::add_papers`], [`Research::set_paper`] |
//! | every app | [`Research::link`] its document, [`Research::renamed`], [`Research::report`] |
//!
//! Every app opens its part of a piece of research with one link, `lore-<app>://research/<pid>`
//! ([`url`]). No network and no model here. Writes take [`Store::lock`]; the caller must not hold it.

use std::path::{Path, PathBuf};

use chrono::{Duration, Local, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::store::Store;
use crate::types::*;
use crate::{Error, Result, ids};

/// The tag every research project has.
pub const TAG: &str = "kind:research";
const FILE: &str = "research.json";
const LOCK_MS: u64 = 3000;

// ── stages ─────────────────────────────────────────────────────────────────

/// The steps of a piece of research, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Plan,
    Know,
    Literature,
    Teach,
    Experiment,
    Paper,
    Deck,
}

impl Stage {
    pub const ALL: [Stage; 7] = [Stage::Plan, Stage::Know, Stage::Literature, Stage::Teach, Stage::Experiment, Stage::Paper, Stage::Deck];

    pub fn id(self) -> &'static str {
        match self {
            Stage::Plan => "plan",
            Stage::Know => "know",
            Stage::Literature => "literature",
            Stage::Teach => "teach",
            Stage::Experiment => "experiment",
            Stage::Paper => "paper",
            Stage::Deck => "deck",
        }
    }
    pub fn parse(s: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|x| x.id() == s)
    }
    /// As the milestone and every app call it.
    pub fn title(self) -> &'static str {
        match self {
            Stage::Plan => "時程",
            Stage::Know => "懂與不懂",
            Stage::Literature => "文獻",
            Stage::Teach => "教材",
            Stage::Experiment => "實驗",
            Stage::Paper => "論文",
            Stage::Deck => "簡報",
        }
    }
    /// The app the stage is done in (short name of `ports.json`).
    pub fn app(self) -> &'static str {
        match self {
            Stage::Plan => "ch",
            Stage::Know => "kb",
            Stage::Literature => "lr",
            Stage::Teach => "crs",
            Stage::Experiment => "lb",
            Stage::Paper => "pc",
            Stage::Deck => "sc",
        }
    }
    /// What happens there, after the app's name: 「要開 L-Reader 找文獻嗎？」.
    pub fn doing(self) -> &'static str {
        match self {
            Stage::Plan => "排時程",
            Stage::Know => "分出懂和不懂的",
            Stage::Literature => "找文獻",
            Stage::Teach => "開一門課",
            Stage::Experiment => "設計實驗",
            Stage::Paper => "寫論文",
            Stage::Deck => "做簡報",
        }
    }
    /// The same with the research's name: 「要開 L-Reader 找《街樹降溫》的文獻嗎？」.
    pub fn doing_for(self, name: &str) -> String {
        match self {
            Stage::Plan => format!("排《{name}》的時程"),
            Stage::Know => format!("分出《{name}》裡懂和不懂的"),
            Stage::Literature => format!("找《{name}》的文獻"),
            Stage::Teach => format!("替《{name}》開一門課"),
            Stage::Experiment => format!("設計《{name}》的實驗"),
            Stage::Paper => format!("寫《{name}》的論文"),
            Stage::Deck => format!("做《{name}》的簡報"),
        }
    }
    fn tag(self) -> String {
        format!("stage:{}", self.id())
    }
    /// The share of the time from the start until this stage should be done.
    fn share(self) -> f64 {
        match self {
            Stage::Plan => 0.03,
            Stage::Know => 0.08,
            Stage::Literature => 0.25,
            Stage::Teach => 0.35,
            Stage::Experiment => 0.70,
            Stage::Paper => 0.93,
            Stage::Deck => 1.0,
        }
    }
}

/// A stage's deadline is announced this many days before (the Reminders app, through L-Chron).
pub const REMIND_DAYS: i64 = 3;

/// The link that opens an app on its part of this research.
pub fn url(app: &str, pid: &str) -> String {
    format!("lore-{app}://research/{pid}")
}

// ── what the file holds ────────────────────────────────────────────────────

/// A document of some app that belongs to the research. `app` + `key` name it: the key is what
/// the app itself opens it by (L-Paper: the file's path, L-Slide: the deck's name, L-Reader: the
/// sha256, L-Course: the course id, L-Lab: the study id, L-Council: the meeting id).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub app: String,
    pub key: String,
    pub title: String,
    pub stage: Stage,
    /// The app's own link to it (`lore-pc://open?path=…`).
    pub url: String,
    pub added: NaiveDate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Known {
    Known,
    Learning,
    #[default]
    Unknown,
}

/// A concept the research needs, and whether the author knows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Topic {
    /// As the field writes it; two topics with the same term (any case) are one.
    pub term: String,
    /// Its Chinese name, or empty.
    pub zh: String,
    pub state: Known,
    /// The author said so himself: nothing overwrites the state but him.
    pub by_author: bool,
    /// The L-Brain card it matched.
    pub card: Option<String>,
    /// One short line: what the research needs it for.
    pub why: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// Found, the author has not decided.
    #[default]
    Found,
    Picked,
    Dropped,
}

/// A paper of the literature list. The fields a search returns have `lore_research::Record`'s names.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lit {
    /// `doi:…`, `arxiv:…` or `title:…` ([`lit_id`]).
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub venue: Option<String>,
    pub doi: Option<String>,
    pub arxiv: Option<String>,
    #[serde(rename = "abstract")]
    pub abstract_text: Option<String>,
    pub url: Option<String>,
    pub pdf_url: Option<String>,
    pub citations: Option<u64>,
    pub pick: Pick,
    /// L-Reader's sha256 once the PDF is there.
    pub reader: Option<String>,
    /// One short line: what it is good for here.
    pub why: String,
    /// The search words that found it.
    pub query: String,
}

/// The id of a paper: its DOI, else arXiv id, else its title without case, spaces and marks.
pub fn lit_id(p: &Lit) -> String {
    let word = |s: &Option<String>| s.as_deref().map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty());
    if let Some(d) = word(&p.doi) {
        return format!("doi:{}", d.trim_start_matches("https://doi.org/"));
    }
    if let Some(a) = word(&p.arxiv) {
        return format!("arxiv:{a}");
    }
    format!("title:{}", title_key(&p.title))
}

fn title_key(t: &str) -> String {
    t.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct File {
    version: u32,
    question: String,
    keywords: Vec<String>,
    links: Vec<Link>,
    topics: Vec<Topic>,
    papers: Vec<Lit>,
    /// Stages the author called finished himself: no report takes that back.
    closed: Vec<Stage>,
    /// The checklist each app reported for a stage: two apps may work on one (文獻: the papers in
    /// L-Reader, the chapters of the review in L-Paper), the milestone shows them after each other.
    parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Part {
    stage: Stage,
    app: String,
    items: Vec<CheckItem>,
}

// ── what apps see ──────────────────────────────────────────────────────────

/// What a new piece of research starts from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct New {
    pub name: String,
    /// What it asks, in the author's words.
    pub question: String,
    /// English search words.
    pub keywords: Vec<String>,
    /// When it should be finished; `None` = no deadlines.
    pub due: Option<NaiveDate>,
    /// Stage dates that differ from the even plan ([`plan_dates`]).
    pub dates: Vec<(Stage, NaiveDate)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StageView {
    pub stage: Stage,
    pub title: String,
    pub app: String,
    /// What happens there ([`Stage::doing`]), for the button that leads to it.
    pub doing: String,
    /// The milestone behind it; empty when the author deleted it in L-Chron.
    pub milestone: String,
    /// 0–100.
    pub pct: f64,
    pub due: Option<NaiveDate>,
    pub links: Vec<Link>,
}

/// Everything about one piece of research.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub id: Id,
    pub name: String,
    pub question: String,
    pub keywords: Vec<String>,
    pub due: Option<NaiveDate>,
    pub stages: Vec<StageView>,
    /// The first stage that is not finished; `None` = all are.
    pub next: Option<Stage>,
    pub topics: Vec<Topic>,
    pub papers: Vec<Lit>,
}

/// One line of the list of research.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: Id,
    pub name: String,
    pub question: String,
    pub next: Option<Stage>,
    pub due: Option<NaiveDate>,
    /// 0–100, the mean of the stages.
    pub pct: f64,
}

/// What an app tells the research about its stage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    /// The app that reports (`pc`).
    pub app: String,
    /// One line for the project's timeline; empty = no entry. The same line is written once a day.
    pub text: String,
    /// The app's own links the line is about.
    pub refs: Vec<String>,
    /// The stage's parts (chapters, experiments): the checklist of this app in the stage.
    pub items: Option<Vec<CheckItem>>,
    /// The stage's progress when it has no parts, 0–100. Ignored when `items` is given.
    pub pct: Option<f64>,
}

// ── the store ──────────────────────────────────────────────────────────────

/// The research projects of one L-Chron data folder.
pub struct Research {
    store: Store,
}

/// The dates the stages should be done by, from `today` to `due`; empty when `due` is not after `today`.
pub fn plan_dates(today: NaiveDate, due: NaiveDate) -> Vec<(Stage, NaiveDate)> {
    let days = (due - today).num_days();
    if days <= 0 {
        return vec![];
    }
    Stage::ALL.into_iter().map(|s| (s, today + Duration::days(((days as f64) * s.share()).ceil() as i64).min(due - today))).collect()
}

fn pct_of(p: &Progress) -> f64 {
    match p {
        Progress::Manual { pct } => pct.clamp(0.0, 100.0),
        Progress::Checklist { items } if !items.is_empty() => 100.0 * items.iter().filter(|i| i.done).count() as f64 / items.len() as f64,
        _ => 0.0,
    }
}

fn stage_of(m: &Milestone) -> Option<Stage> {
    m.tags.iter().find_map(|t| t.strip_prefix("stage:").and_then(Stage::parse))
}

fn fixed(d: &Option<Deadline>, anchors: &[Anchor]) -> Option<NaiveDate> {
    d.as_ref().and_then(|d| crate::progress::due_date(d, anchors))
}

/// Where L-Chron's data is: `LORECHRON_DATA`, else `private/LoreChron`, made from the example
/// the first time (research can start before L-Chron was ever opened).
pub fn data_dir(home: &lore_home::Home) -> Option<PathBuf> {
    std::env::var_os("LORECHRON_DATA").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| home.seed_app("LoreChron").ok().flatten())
}

impl Research {
    /// The author's L-Chron data ([`data_dir`]); `None` when there is none.
    pub fn open(home: &lore_home::Home) -> Option<Research> {
        Research::at(&data_dir(home)?).ok()
    }
    /// The data folder at `root` (tests: a temp folder).
    pub fn at(root: &Path) -> Result<Research> {
        Ok(Research { store: Store::open(root)? })
    }
    pub fn store(&self) -> &Store {
        &self.store
    }

    fn path(&self, pid: &str) -> Result<PathBuf> {
        if !ids::valid(pid) {
            return Err(Error::Invalid(format!("編號不對：{pid}")));
        }
        Ok(self.store.root().join("projects").join(pid).join(FILE))
    }
    fn read(&self, pid: &str) -> Result<File> {
        let path = self.path(pid)?;
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Error::NotFound(format!("研究 {pid}"))),
            Err(e) => return Err(e.into()),
        };
        serde_json::from_str(&text).map_err(|e| Error::Format { file: path.display().to_string(), message: e.to_string() })
    }
    fn write(&self, pid: &str, f: &File) -> Result<()> {
        let json = serde_json::to_vec_pretty(f).map_err(|e| Error::Invalid(e.to_string()))?;
        crate::store::write_atomic(&self.path(pid)?, &json)
    }
    /// Read, change and write the file under the lock.
    fn edit<T>(&self, pid: &str, f: impl FnOnce(&mut File) -> Result<T>) -> Result<T> {
        let _lock = self.store.lock(LOCK_MS)?;
        let mut file = self.read(pid)?;
        let before = file.clone();
        let out = f(&mut file)?;
        if file != before {
            self.write(pid, &file)?;
        }
        Ok(out)
    }

    /// A new research project: the seven stages as milestones, with dates when it has a deadline.
    /// He confirmed the dates to get here, so 時程 is done; without a deadline it is still to do.
    pub fn create(&self, new: &New, today: NaiveDate) -> Result<Project> {
        let name = new.name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("研究要有名稱".into()));
        }
        let _lock = self.store.lock(LOCK_MS)?;
        let order = self.store.projects()?.iter().map(|p| p.order).max().map_or(0, |o| o + 1);
        let project = Project {
            id: ids::new(ids::PROJECT),
            name: name.into(),
            description: new.question.trim().into(),
            tags: vec![TAG.into()],
            created: today,
            archived: false,
            order,
            anchors: vec![],
            layout: None,
            starter: None,
            intake: None,
        };
        let mut dates = new.due.map(|d| plan_dates(today, d)).unwrap_or_default();
        for (s, d) in &new.dates {
            dates.retain(|(x, _)| x != s);
            dates.push((*s, *d));
        }
        let milestones: Vec<Milestone> = Stage::ALL
            .into_iter()
            .enumerate()
            .map(|(i, s)| Milestone {
                id: ids::new(ids::MILESTONE),
                parent: None,
                title: s.title().into(),
                tags: vec![s.tag()],
                start: None,
                created: today,
                deadline: dates.iter().find(|(x, _)| *x == s).map(|(_, d)| Deadline::Date { date: *d }),
                weight: 1.0,
                order: i as i64,
                done_at: (s == Stage::Plan && !dates.is_empty()).then_some(today),
                progress: Progress::Manual { pct: if s == Stage::Plan && !dates.is_empty() { 100.0 } else { 0.0 } },
            })
            .collect();
        self.store.put_project(&project)?;
        self.store.put_milestones(&project.id, &milestones)?;
        let reminders: Vec<Reminder> = milestones.iter().filter(|m| m.deadline.is_some() && m.done_at.is_none()).map(|m| remind(name, m)).collect();
        if !reminders.is_empty() {
            self.store.put_reminders(&project.id, &reminders)?;
        }
        let keywords = tidy(&new.keywords);
        self.write(&project.id, &File { version: 1, question: new.question.trim().into(), keywords, ..Default::default() })?;
        Ok(project)
    }

    /// Make a project the author already has in L-Chron a piece of research; its own milestones stay.
    pub fn adopt(&self, pid: &str, question: &str, keywords: &[String], today: NaiveDate) -> Result<()> {
        let path = self.path(pid)?;
        let _lock = self.store.lock(LOCK_MS)?;
        let mut p = self.store.project(pid)?;
        if path.exists() {
            return Ok(());
        }
        if !p.tags.iter().any(|t| t == TAG) {
            p.tags.push(TAG.into());
            self.store.put_project(&p)?;
        }
        let mut ms = self.store.milestones(pid)?;
        let base = ms.iter().map(|m| m.order).max().map_or(0, |o| o + 1);
        for (i, s) in Stage::ALL.into_iter().enumerate() {
            if !ms.iter().any(|m| stage_of(m) == Some(s)) {
                ms.push(Milestone { id: ids::new(ids::MILESTONE), parent: None, title: s.title().into(), tags: vec![s.tag()], start: None, created: today, deadline: None, weight: 1.0, order: base + i as i64, done_at: None, progress: Progress::Manual { pct: 0.0 } });
            }
        }
        self.store.put_milestones(pid, &ms)?;
        let question = if question.trim().is_empty() { p.description.trim() } else { question.trim() };
        self.write(pid, &File { version: 1, question: question.into(), keywords: tidy(keywords), ..Default::default() })
    }

    pub fn is_research(&self, pid: &str) -> bool {
        self.path(pid).is_ok_and(|p| p.is_file())
    }

    /// The author's research, in L-Chron's order; archived projects are left out.
    pub fn list(&self) -> Result<Vec<Card>> {
        let mut out = vec![];
        for p in self.store.projects()? {
            if p.archived || !self.is_research(&p.id) {
                continue;
            }
            let v = self.view(&p.id)?;
            let pct = v.stages.iter().map(|s| s.pct).sum::<f64>() / v.stages.len().max(1) as f64;
            out.push(Card { id: v.id, name: v.name, question: v.question, next: v.next, due: v.due, pct });
        }
        Ok(out)
    }

    pub fn view(&self, pid: &str) -> Result<View> {
        let f = self.read(pid)?;
        let p = self.store.project(pid)?;
        let ms = self.store.milestones(pid)?;
        let stages: Vec<StageView> = Stage::ALL
            .into_iter()
            .map(|s| {
                let m = ms.iter().find(|m| stage_of(m) == Some(s));
                StageView {
                    stage: s,
                    title: m.map_or_else(|| s.title().to_string(), |m| m.title.clone()),
                    app: s.app().into(),
                    doing: s.doing().into(),
                    milestone: m.map(|m| m.id.clone()).unwrap_or_default(),
                    // finished in L-Chron itself counts too
                    pct: m.map_or(0.0, |m| if m.done_at.is_some() { 100.0 } else { pct_of(&m.progress) }),
                    due: m.and_then(|m| fixed(&m.deadline, &p.anchors)),
                    links: f.links.iter().filter(|l| l.stage == s).cloned().collect(),
                }
            })
            .collect();
        let next = stages.iter().find(|s| !s.milestone.is_empty() && s.pct < 100.0).map(|s| s.stage);
        let due = stages.iter().filter_map(|s| s.due).max();
        Ok(View { id: p.id, name: p.name, question: f.question, keywords: f.keywords, due, stages, next, topics: f.topics, papers: f.papers })
    }

    /// Change what it asks or its search words (`None` = as it is).
    pub fn describe(&self, pid: &str, question: Option<&str>, keywords: Option<&[String]>) -> Result<()> {
        self.edit(pid, |f| {
            if let Some(q) = question {
                f.question = q.trim().into();
            }
            if let Some(k) = keywords {
                f.keywords = tidy(k);
            }
            Ok(())
        })
    }

    // documents

    /// Add a document, or replace the one with the same app and key.
    pub fn link(&self, pid: &str, link: Link) -> Result<()> {
        if link.app.trim().is_empty() || link.key.trim().is_empty() {
            return Err(Error::Invalid("連結要有 App 和編號".into()));
        }
        self.edit(pid, |f| {
            match f.links.iter_mut().find(|l| l.app == link.app && l.key == link.key) {
                Some(l) => *l = Link { added: l.added, ..link },
                None => f.links.push(link),
            }
            Ok(())
        })
    }
    /// Take a document out of the research (the document itself is not touched).
    pub fn unlink(&self, pid: &str, app: &str, key: &str) -> Result<bool> {
        self.edit(pid, |f| {
            let n = f.links.len();
            f.links.retain(|l| !(l.app == app && l.key == key));
            Ok(f.links.len() != n)
        })
    }
    /// The research a document belongs to.
    pub fn of(&self, app: &str, key: &str) -> Result<Vec<Id>> {
        let mut out = vec![];
        for p in self.store.projects()? {
            if self.is_research(&p.id) && self.read(&p.id)?.links.iter().any(|l| l.app == app && l.key == key) {
                out.push(p.id);
            }
        }
        Ok(out)
    }
    /// An app renamed or moved a document: every research keeps it. Returns how many had it.
    pub fn renamed(&self, app: &str, old: &str, key: &str, title: &str, url: &str) -> Result<usize> {
        let all = self.of(app, old)?;
        for pid in &all {
            self.edit(pid, |f| {
                f.links.retain(|l| !(l.app == app && l.key == key && old != key));
                for l in f.links.iter_mut().filter(|l| l.app == app && l.key == old) {
                    (l.key, l.title, l.url) = (key.into(), title.into(), url.into());
                }
                Ok(())
            })?;
        }
        Ok(all.len())
    }

    // what he knows

    /// Merge concepts by term: a new one is added, a known one gets the new card, reason and state,
    /// except a state the author set himself.
    pub fn put_topics(&self, pid: &str, topics: &[Topic]) -> Result<()> {
        self.edit(pid, |f| {
            for t in topics.iter().filter(|t| !t.term.trim().is_empty()) {
                let term = t.term.trim();
                match f.topics.iter_mut().find(|x| x.term.eq_ignore_ascii_case(term)) {
                    Some(x) => {
                        if !x.by_author || t.by_author {
                            (x.state, x.by_author) = (t.state, t.by_author);
                        }
                        if t.card.is_some() {
                            x.card = t.card.clone();
                        }
                        for (to, from) in [(&mut x.zh, &t.zh), (&mut x.why, &t.why)] {
                            if !from.trim().is_empty() {
                                *to = from.trim().into();
                            }
                        }
                    }
                    None => f.topics.push(Topic { term: term.into(), ..t.clone() }),
                }
            }
            Ok(())
        })?;
        self.topics_progress(pid)
    }
    /// What the cards say now about concepts already in the list: `card` and `state` are taken as
    /// they are (no card any more = `None`), except where he set the state himself. Returns how many changed.
    pub fn match_topics(&self, pid: &str, topics: &[Topic]) -> Result<usize> {
        let changed = self.edit(pid, |f| {
            let mut n = 0;
            for t in topics {
                if let Some(x) = f.topics.iter_mut().find(|x| !x.by_author && x.term.eq_ignore_ascii_case(t.term.trim()))
                    && (x.state, &x.card) != (t.state, &t.card)
                {
                    (x.state, x.card) = (t.state, t.card.clone());
                    n += 1;
                }
            }
            Ok(n)
        })?;
        if changed > 0 {
            self.topics_progress(pid)?;
        }
        Ok(changed)
    }
    /// The author says whether he knows it.
    pub fn set_topic(&self, pid: &str, term: &str, state: Known) -> Result<()> {
        self.edit(pid, |f| {
            let t = f.topics.iter_mut().find(|t| t.term.eq_ignore_ascii_case(term.trim())).ok_or_else(|| Error::NotFound(format!("概念「{term}」")))?;
            (t.state, t.by_author) = (state, true);
            Ok(())
        })?;
        self.topics_progress(pid)
    }
    /// The author does not need it.
    pub fn drop_topic(&self, pid: &str, term: &str) -> Result<()> {
        self.edit(pid, |f| {
            f.topics.retain(|t| !t.term.eq_ignore_ascii_case(term.trim()));
            Ok(())
        })?;
        self.topics_progress(pid)
    }
    /// 懂與不懂 is done once the list is there and the author looked at it (confirmed one, or all
    /// come from cards); 教材 counts the concepts he now knows.
    fn topics_progress(&self, pid: &str) -> Result<()> {
        let topics = self.read(pid)?.topics;
        let sorted = !topics.is_empty() && topics.iter().any(|t| t.by_author || t.card.is_some());
        self.report(pid, Stage::Know, &Report { pct: Some(if topics.is_empty() { 0.0 } else if sorted { 100.0 } else { 50.0 }), ..Default::default() }, Local::now().date_naive())?;
        let items = (!topics.is_empty()).then(|| topics.iter().map(|t| CheckItem { text: t.term.clone(), done: t.state == Known::Known }).collect());
        if items.is_some() {
            self.report(pid, Stage::Teach, &Report { items, ..Default::default() }, Local::now().date_naive())?;
        }
        Ok(())
    }

    // literature

    /// Add papers a search found; one already there (same id, or the same title) keeps the
    /// author's choice and only gains what it lacked. Returns how many are new.
    pub fn add_papers(&self, pid: &str, papers: &[Lit]) -> Result<usize> {
        self.edit(pid, |f| {
            let mut new = 0;
            for p in papers.iter().filter(|p| !p.title.trim().is_empty()) {
                let id = lit_id(p);
                let key = title_key(&p.title);
                match f.papers.iter_mut().find(|x| x.id == id || title_key(&x.title) == key) {
                    Some(x) => {
                        fill(&mut x.doi, &p.doi);
                        fill(&mut x.arxiv, &p.arxiv);
                        fill(&mut x.abstract_text, &p.abstract_text);
                        fill(&mut x.url, &p.url);
                        fill(&mut x.pdf_url, &p.pdf_url);
                        fill(&mut x.reader, &p.reader);
                        fill(&mut x.venue, &p.venue);
                        fill(&mut x.year, &p.year);
                        fill(&mut x.citations, &p.citations);
                        if x.why.is_empty() {
                            x.why = p.why.clone();
                        }
                    }
                    None => {
                        f.papers.push(Lit { id, ..p.clone() });
                        new += 1;
                    }
                }
            }
            Ok(new)
        })
    }
    /// The author's choice, and L-Reader's copy once there is one.
    pub fn set_paper(&self, pid: &str, id: &str, pick: Option<Pick>, reader: Option<&str>) -> Result<()> {
        self.edit(pid, |f| {
            let p = f.papers.iter_mut().find(|p| p.id == id).ok_or_else(|| Error::NotFound(format!("文獻 {id}")))?;
            if let Some(k) = pick {
                p.pick = k;
            }
            if let Some(r) = reader {
                p.reader = Some(r.into());
            }
            Ok(())
        })
    }
    /// The papers the author picked.
    pub fn picked(&self, pid: &str) -> Result<Vec<Lit>> {
        Ok(self.read(pid)?.papers.into_iter().filter(|p| p.pick == Pick::Picked).collect())
    }

    // progress

    /// New dates for stages, each with its reminder when it had none; the others stay as they are.
    pub fn set_dates(&self, pid: &str, dates: &[(Stage, NaiveDate)]) -> Result<()> {
        self.path(pid)?;
        let _lock = self.store.lock(LOCK_MS)?;
        self.read(pid)?;
        let name = self.store.project(pid)?.name;
        let mut ms = self.store.milestones(pid)?;
        let mut reminders = self.store.reminders(pid)?;
        let had = reminders.len();
        for (stage, date) in dates {
            let Some(m) = ms.iter_mut().find(|m| stage_of(m) == Some(*stage)) else { continue };
            m.deadline = Some(Deadline::Date { date: *date });
            let reminded = reminders.iter().any(|r| matches!(&r.when, ReminderWhen::BeforeDeadline { milestone, .. } if *milestone == m.id));
            if m.done_at.is_none() && !reminded {
                reminders.push(remind(&name, m));
            }
        }
        self.store.put_milestones(pid, &ms)?;
        if reminders.len() > had {
            self.store.put_reminders(pid, &reminders)?;
        }
        Ok(())
    }

    /// The deadline moved to `due`: the unfinished stages keep their order and their share of the
    /// time as he has it now ([`plan_dates`] where dates are missing), the last one is on `due`.
    /// Finished stages keep their dates.
    pub fn replan(&self, pid: &str, due: NaiveDate, today: NaiveDate) -> Result<()> {
        if due <= today {
            return Err(Error::Invalid("期限要在今天之後".into()));
        }
        let left: Vec<StageView> = self.view(pid)?.stages.into_iter().filter(|s| !s.milestone.is_empty() && s.pct < 100.0).collect();
        // days from today to each stage as planned now; the even plan when one has no date to come
        let now: Vec<i64> = left.iter().map(|s| s.due.map_or(0, |d| (d - today).num_days())).collect();
        let even: Vec<i64> = {
            let plan = plan_dates(today, today + Duration::days(1000));
            left.iter().map(|s| plan.iter().find(|(x, _)| *x == s.stage).map_or(0, |(_, d)| (*d - today).num_days())).collect()
        };
        let at = if now.first().is_some_and(|d| *d > 0) && now.is_sorted() { now } else { even };
        let (Some(last), days) = (at.last().copied().filter(|d| *d > 0), (due - today).num_days()) else { return Ok(()) };
        let dates: Vec<(Stage, NaiveDate)> = left.iter().zip(&at).map(|(s, d)| (s.stage, today + Duration::days((days * d + last - 1) / last))).collect();
        self.set_dates(pid, &dates)
    }

    /// The author says a stage is finished, or that it is not after all (it starts again at 0 until
    /// its app reports). What he calls finished stays so whatever an app reports later.
    pub fn close(&self, pid: &str, stage: Stage, done: bool, today: NaiveDate) -> Result<()> {
        self.edit(pid, |f| {
            f.closed.retain(|s| *s != stage);
            if done {
                f.closed.push(stage);
            }
            Ok(())
        })?;
        let _lock = self.store.lock(LOCK_MS)?;
        let mut ms = self.store.milestones(pid)?;
        if let Some(m) = ms.iter_mut().find(|m| stage_of(m) == Some(stage)) {
            m.progress = Progress::Manual { pct: if done { 100.0 } else { 0.0 } };
            m.done_at = done.then(|| m.done_at.unwrap_or(today));
            self.store.put_milestones(pid, &ms)?;
        }
        Ok(())
    }

    /// An app says how far its stage is: the milestone's progress, `done_at` when it reaches 100,
    /// and one line in the timeline. Returns whether anything was written.
    pub fn report(&self, pid: &str, stage: Stage, r: &Report, today: NaiveDate) -> Result<bool> {
        self.path(pid)?;
        let _lock = self.store.lock(LOCK_MS)?;
        let mut file = self.read(pid)?;
        let closed = file.closed.contains(&stage);
        let mut wrote = false;
        if let Some(items) = &r.items {
            match file.parts.iter_mut().find(|p| p.stage == stage && p.app == r.app) {
                Some(p) if p.items == *items => {}
                Some(p) => (p.items, wrote) = (items.clone(), true),
                None => {
                    file.parts.push(Part { stage, app: r.app.clone(), items: items.clone() });
                    wrote = true;
                }
            }
            if wrote {
                self.write(pid, &file)?;
            }
        }
        let all: Vec<CheckItem> = file.parts.iter().filter(|p| p.stage == stage).flat_map(|p| p.items.clone()).collect();
        let mut moved = false;
        let mut ms = self.store.milestones(pid)?;
        let mut milestone = None;
        if let Some(m) = ms.iter_mut().find(|m| stage_of(m) == Some(stage)) {
            milestone = Some(m.id.clone());
            // he ticked it off in L-Chron before its parts were done: his word, like `close`
            let closed = closed || (m.done_at.is_some() && pct_of(&m.progress) < 100.0);
            let next = match (&r.items, r.pct) {
                (Some(_), _) => Some(Progress::Checklist { items: all }),
                (None, Some(p)) => Some(Progress::Manual { pct: p.clamp(0.0, 100.0) }),
                _ => None,
            };
            if let Some(p) = next.filter(|p| !closed && *p != m.progress) {
                m.done_at = if pct_of(&p) >= 100.0 { m.done_at.or(Some(today)) } else { None };
                m.progress = p;
                (moved, wrote) = (true, true);
            }
        }
        if moved {
            self.store.put_milestones(pid, &ms)?;
        }
        let text = r.text.trim();
        if !text.is_empty() && !self.store.entries(pid, today, today)?.iter().any(|e| e.text == text) {
            let tags = if r.app.is_empty() { vec![] } else { vec![r.app.clone()] };
            let e = Entry { id: ids::new(ids::ENTRY), date: today, time: Some(Local::now().time()), text: text.into(), tags, refs: r.refs.clone(), milestone, values: Default::default(), origin: Origin::App };
            self.store.put_entry(pid, &e)?;
            wrote = true;
        }
        Ok(wrote)
    }
}

/// The reminder every dated stage gets.
fn remind(name: &str, m: &Milestone) -> Reminder {
    Reminder { id: ids::new(ids::REMINDER), when: ReminderWhen::BeforeDeadline { milestone: m.id.clone(), days: REMIND_DAYS }, text: format!("{name}：{}", m.title) }
}

fn fill<T: Clone>(to: &mut Option<T>, from: &Option<T>) {
    if to.is_none() {
        *to = from.clone();
    }
}

fn tidy(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in list.iter().map(|w| w.trim()).filter(|w| !w.is_empty()) {
        if !out.iter().any(|x| x.eq_ignore_ascii_case(w)) {
            out.push(w.into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_deadline_keeps_his_own_spacing_and_every_dated_stage_reminds() {
        let (_d, r, id) = made(Some("2027-04-11"));
        let today = day("2027-01-01");
        r.close(&id, Stage::Plan, true, today).unwrap();
        // half of the time for the experiment, as he set it
        let his = [(Stage::Know, "2027-01-05"), (Stage::Literature, "2027-01-11"), (Stage::Teach, "2027-01-21"), (Stage::Experiment, "2027-03-12"), (Stage::Paper, "2027-04-01"), (Stage::Deck, "2027-04-11")];
        r.set_dates(&id, &his.map(|(s, d)| (s, day(d)))).unwrap();
        r.replan(&id, day("2027-07-20"), today).unwrap();
        let v = r.view(&id).unwrap();
        let days: Vec<i64> = v.stages[1..].iter().map(|s| (s.due.unwrap() - today).num_days()).collect();
        assert_eq!(days, [8, 20, 40, 140, 180, 200], "twice the time, the same shares");
        assert_eq!(r.store().reminders(&id).unwrap().len(), 6, "none twice");
        assert!(r.replan(&id, today, today).is_err());
        // three days for six stages: in order, none before tomorrow
        r.replan(&id, day("2027-01-04"), today).unwrap();
        let days: Vec<i64> = r.view(&id).unwrap().stages[1..].iter().map(|s| (s.due.unwrap() - today).num_days()).collect();
        assert!(days.is_sorted() && days[0] >= 1 && days[5] == 3, "{days:?}");
        // a research without dates gets them, and its reminders
        let (_d, r, id) = made(None);
        assert_eq!(r.store().reminders(&id).unwrap().len(), 0);
        r.replan(&id, day("2027-04-11"), today).unwrap();
        assert!(r.view(&id).unwrap().stages.iter().all(|s| s.due.is_some()));
        assert_eq!(r.store().reminders(&id).unwrap().len(), 7);
    }

    #[test]
    fn a_concept_whose_card_is_gone_loses_it_in_place() {
        let (_d, r, id) = made(None);
        let t = |term: &str, state: Known, card: Option<&str>| Topic { term: term.into(), state, card: card.map(String::from), ..Default::default() };
        r.put_topics(&id, &[t("Albedo", Known::Known, Some("a")), t("Shade", Known::Unknown, None)]).unwrap();
        assert_eq!(r.match_topics(&id, &[t("albedo", Known::Unknown, None), t("Shade", Known::Unknown, None), t("New", Known::Known, None)]).unwrap(), 1);
        let v = r.view(&id).unwrap().topics;
        assert_eq!(v, [t("Albedo", Known::Unknown, None), t("Shade", Known::Unknown, None)]);
        r.set_topic(&id, "Shade", Known::Known).unwrap();
        assert_eq!(r.match_topics(&id, &[t("Shade", Known::Unknown, None)]).unwrap(), 0, "his own word stays");
    }

    #[test]
    fn two_apps_work_on_one_stage_without_taking_each_others_parts() {
        let (_d, r, id) = made(None);
        let today = day("2026-12-01");
        let say = |app: &str, items: &[(&str, bool)]| {
            let items = items.iter().map(|(t, d)| CheckItem { text: (*t).into(), done: *d }).collect();
            r.report(&id, Stage::Literature, &Report { app: app.into(), items: Some(items), ..Default::default() }, today).unwrap()
        };
        assert!(say("lr", &[("Paper 1", true), ("Paper 2", true)]));
        assert_eq!(r.view(&id).unwrap().stages[2].pct, 100.0);
        assert!(say("pc", &[("Introduction", false), ("Methods", false)]));
        assert_eq!(r.view(&id).unwrap().stages[2].pct, 50.0);
        assert!(!say("lr", &[("Paper 1", true), ("Paper 2", true)]), "nothing new");
        assert!(say("pc", &[("Introduction", true), ("Methods", true)]));
        assert_eq!(r.view(&id).unwrap().stages[2].pct, 100.0);
    }

    #[test]
    fn a_stage_ticked_off_in_chron_is_finished_and_new_parts_open_one_again() {
        let (_d, r, id) = made(None);
        let today = day("2026-12-01");
        let mut ms = r.store().milestones(&id).unwrap();
        ms.iter_mut().find(|m| stage_of(m) == Some(Stage::Paper)).unwrap().done_at = Some(today);
        r.store().put_milestones(&id, &ms).unwrap();
        let parts = |done: &[bool]| Report { app: "pc".into(), items: Some(done.iter().enumerate().map(|(i, d)| CheckItem { text: format!("{i}"), done: *d }).collect()), ..Default::default() };
        r.report(&id, Stage::Paper, &parts(&[true, false]), today).unwrap();
        r.report(&id, Stage::Experiment, &parts(&[true]), today).unwrap();
        let pct = |s: Stage| r.view(&id).unwrap().stages[s as usize].pct;
        assert_eq!((pct(Stage::Paper), pct(Stage::Experiment)), (100.0, 100.0));
        r.report(&id, Stage::Experiment, &parts(&[true, false]), today).unwrap();
        assert_eq!((pct(Stage::Paper), pct(Stage::Experiment)), (100.0, 50.0));
    }

    #[test]
    fn a_stage_he_calls_finished_stays_finished() {
        let (_d, r, id) = made(Some("2099-01-01"));
        let at = |s: Stage| r.view(&id).unwrap().stages[s as usize].pct;
        let half = Report { pct: Some(50.0), ..Default::default() };
        r.report(&id, Stage::Deck, &half, day("2026-12-01")).unwrap();
        r.close(&id, Stage::Deck, true, day("2026-12-02")).unwrap();
        assert_eq!(at(Stage::Deck), 100.0);
        r.report(&id, Stage::Deck, &half, day("2026-12-03")).unwrap();
        assert_eq!(at(Stage::Deck), 100.0, "a report does not take it back");
        r.close(&id, Stage::Deck, false, day("2026-12-04")).unwrap();
        assert_eq!(at(Stage::Deck), 0.0);
        r.report(&id, Stage::Deck, &half, day("2026-12-05")).unwrap();
        assert_eq!(at(Stage::Deck), 50.0);
        let ms = r.store().milestones(&id).unwrap();
        assert!(ms.iter().find(|m| stage_of(m) == Some(Stage::Deck)).unwrap().done_at.is_none());
    }

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn made(due: Option<&str>) -> (tempfile::TempDir, Research, Id) {
        let d = tempfile::tempdir().unwrap();
        let r = Research::at(d.path()).unwrap();
        let new = New { name: "街樹降溫".into(), question: "街樹讓路面降溫多少？".into(), keywords: vec!["street tree".into(), " Street Tree ".into(), "surface temperature".into()], due: due.map(day), dates: vec![] };
        let id = r.create(&new, day("2026-12-01")).unwrap().id;
        (d, r, id)
    }
    fn paper(title: &str, doi: Option<&str>) -> Lit {
        Lit { title: title.into(), doi: doi.map(Into::into), ..Default::default() }
    }

    #[test]
    fn a_new_research_is_a_chron_project_with_seven_dated_stages() {
        let (_d, r, id) = made(Some("2027-03-01"));
        let v = r.view(&id).unwrap();
        assert_eq!(v.stages.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["時程", "懂與不懂", "文獻", "教材", "實驗", "論文", "簡報"]);
        assert_eq!(v.keywords, ["street tree", "surface temperature"]);
        assert_eq!((v.due, v.next), (Some(day("2027-03-01")), Some(Stage::Know)), "he confirmed the dates: the plan is done");
        let dues: Vec<_> = v.stages.iter().map(|s| s.due.unwrap()).collect();
        assert!(dues.windows(2).all(|w| w[0] <= w[1]) && dues[0] > day("2026-12-01"), "{dues:?}");
        let p = r.store().project(&id).unwrap();
        assert_eq!((p.tags, p.description.as_str()), (vec![TAG.to_string()], "街樹讓路面降溫多少？"));
        assert_eq!(r.list().unwrap().len(), 1);
        let rem = r.store().reminders(&id).unwrap();
        assert_eq!((rem.len(), rem[0].text.as_str()), (6, "街樹降溫：懂與不懂"), "every stage but the finished plan");
    }

    #[test]
    fn no_deadline_no_dates_and_his_own_dates_win() {
        let (_d, r, id) = made(None);
        assert!(r.view(&id).unwrap().stages.iter().all(|s| s.due.is_none()));
        assert_eq!(r.view(&id).unwrap().next, Some(Stage::Plan), "no dates yet");
        let new = New { name: "x".into(), due: Some(day("2027-03-01")), dates: vec![(Stage::Paper, day("2027-02-01"))], ..Default::default() };
        let id = r.create(&new, day("2026-12-01")).unwrap().id;
        assert_eq!(r.view(&id).unwrap().stages[5].due, Some(day("2027-02-01")));
        assert!(plan_dates(day("2026-12-01"), day("2026-12-01")).is_empty());
        assert!(r.create(&New::default(), day("2026-12-01")).is_err(), "a name is needed");
    }

    #[test]
    fn an_existing_project_is_adopted_with_its_own_milestones() {
        let d = tempfile::tempdir().unwrap();
        let r = Research::at(d.path()).unwrap();
        let p = Project { id: ids::new(ids::PROJECT), name: "舊專案".into(), description: "原本的說明".into(), tags: vec!["mine".into()], created: day("2026-11-01"), archived: false, order: 0, anchors: vec![], layout: None, starter: None, intake: None };
        r.store().put_project(&p).unwrap();
        let own = Milestone { id: ids::new(ids::MILESTONE), parent: None, title: "自己的".into(), tags: vec![], start: None, created: day("2026-11-01"), deadline: None, weight: 1.0, order: 4, done_at: None, progress: Progress::Manual { pct: 40.0 } };
        r.store().put_milestones(&p.id, std::slice::from_ref(&own)).unwrap();
        assert!(!r.is_research(&p.id) && r.view(&p.id).is_err());
        r.adopt(&p.id, "", &[], day("2026-12-01")).unwrap();
        r.adopt(&p.id, "不會蓋掉", &[], day("2026-12-02")).unwrap();
        let ms = r.store().milestones(&p.id).unwrap();
        assert_eq!((ms.len(), &ms[0]), (8, &own));
        assert_eq!(r.view(&p.id).unwrap().question, "原本的說明");
        assert_eq!(r.store().project(&p.id).unwrap().tags, ["mine", TAG]);
    }

    #[test]
    fn a_document_keeps_its_place_when_it_is_renamed() {
        let (_d, r, id) = made(None);
        let link = |key: &str| Link { app: "pc".into(), key: key.into(), title: "初稿".into(), stage: Stage::Paper, url: format!("lore-pc://open?path={key}"), added: day("2026-12-02") };
        r.link(&id, link("/a/main.tex")).unwrap();
        r.link(&id, link("/a/main.tex")).unwrap();
        assert_eq!(r.of("pc", "/a/main.tex").unwrap(), [id.clone()]);
        assert_eq!(r.renamed("pc", "/a/main.tex", "/b/main.tex", "二稿", "lore-pc://open?path=/b/main.tex").unwrap(), 1);
        let l = r.view(&id).unwrap().stages[5].links.clone();
        assert_eq!((l.len(), l[0].key.as_str(), l[0].title.as_str()), (1, "/b/main.tex", "二稿"));
        assert!(r.of("pc", "/a/main.tex").unwrap().is_empty());
        assert_eq!(r.renamed("pc", "/nowhere", "/x", "", "").unwrap(), 0);
        assert!(r.unlink(&id, "pc", "/b/main.tex").unwrap() && !r.unlink(&id, "pc", "/b/main.tex").unwrap());
    }

    #[test]
    fn what_he_says_he_knows_is_never_overwritten() {
        let (_d, r, id) = made(None);
        let t = |term: &str, state, card: Option<&str>| Topic { term: term.into(), state, card: card.map(Into::into), ..Default::default() };
        r.put_topics(&id, &[t("Albedo", Known::Unknown, None), t("Evapotranspiration", Known::Unknown, None)]).unwrap();
        assert_eq!(r.view(&id).unwrap().stages[1].pct, 50.0, "listed, not looked at");
        r.set_topic(&id, "albedo", Known::Known).unwrap();
        r.put_topics(&id, &[t("ALBEDO", Known::Unknown, Some("c1")), t("Evapotranspiration", Known::Learning, None)]).unwrap();
        let v = r.view(&id).unwrap();
        assert_eq!(v.topics.len(), 2);
        assert_eq!((v.topics[0].state, v.topics[0].card.as_deref()), (Known::Known, Some("c1")));
        assert_eq!(v.topics[1].state, Known::Learning);
        assert_eq!((v.stages[1].pct, v.stages[3].pct), (100.0, 50.0));
        assert!(r.set_topic(&id, "nothing", Known::Known).is_err());
        r.drop_topic(&id, "Evapotranspiration").unwrap();
        assert_eq!(r.view(&id).unwrap().stages[3].pct, 100.0);
    }

    #[test]
    fn the_same_paper_found_twice_is_one_and_his_choice_stays() {
        let (_d, r, id) = made(None);
        assert_eq!(r.add_papers(&id, &[paper("Street trees and heat", None), paper("Another", Some("10.1/B")), paper(" ", None)]).unwrap(), 2);
        let first = r.view(&id).unwrap().papers[0].id.clone();
        r.set_paper(&id, &first, Some(Pick::Picked), Some("abc")).unwrap();
        assert_eq!(r.add_papers(&id, &[paper("Street Trees and Heat.", Some("10.1/a")), paper("Another (preprint)", Some("https://doi.org/10.1/b"))]).unwrap(), 0);
        let p = r.picked(&id).unwrap();
        assert_eq!((p.len(), p[0].doi.as_deref(), p[0].reader.as_deref()), (1, Some("10.1/a"), Some("abc")));
        assert!(r.set_paper(&id, "doi:none", Some(Pick::Dropped), None).is_err());
    }

    #[test]
    fn a_report_moves_the_stage_and_says_it_once_a_day() {
        let (_d, r, id) = made(None);
        let today = day("2026-12-03");
        let item = |t: &str, done| CheckItem { text: t.into(), done };
        let rep = Report { app: "pc".into(), text: "寫完引言".into(), refs: vec!["lore-pc://open?path=/a".into()], items: Some(vec![item("Introduction", true), item("Methods", false)]), pct: Some(9.0) };
        assert!(r.report(&id, Stage::Paper, &rep, today).unwrap());
        assert!(!r.report(&id, Stage::Paper, &rep, today).unwrap(), "nothing new");
        assert_eq!(r.view(&id).unwrap().stages[5].pct, 50.0);
        let e = r.store().entries(&id, today, today).unwrap();
        assert_eq!((e.len(), e[0].origin, e[0].tags.as_slice()), (1, Origin::App, ["pc".to_string()].as_slice()));
        r.report(&id, Stage::Plan, &Report { pct: Some(140.0), ..Default::default() }, today).unwrap();
        let ms = r.store().milestones(&id).unwrap();
        assert_eq!((pct_of(&ms[0].progress), ms[0].done_at), (100.0, Some(today)));
        assert_eq!(r.view(&id).unwrap().next, Some(Stage::Know));
        assert!(r.report("p_nope", Stage::Plan, &rep, today).is_err() && r.report("../x", Stage::Plan, &rep, today).is_err());
    }

    #[test]
    fn a_stage_he_deleted_in_chron_is_not_asked_for() {
        let (_d, r, id) = made(None);
        let mut ms = r.store().milestones(&id).unwrap();
        ms.retain(|m| stage_of(m) != Some(Stage::Plan));
        r.store().put_milestones(&id, &ms).unwrap();
        assert_eq!(r.view(&id).unwrap().next, Some(Stage::Know));
        assert_eq!(url("lr", &id), format!("lore-lr://research/{id}"));
        assert!(Stage::ALL.into_iter().all(|s| Stage::parse(s.id()) == Some(s)));
    }
}
