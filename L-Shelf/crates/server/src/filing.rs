//! 歸位 (filing), phase A: where each file or folder of the source folders should go in the
//! author's new tree — a plan only. Nothing here moves, creates or renames anything; a move
//! happens later only in a batch the author confirms (phase B).
//!
//! The tree (every segment in English):
//! `Research/<Topic>/{Papers, Datasets, Code, Slides}`, `Courses/<Term>/<Course>`,
//! `Personal/{IDs, Secrets, Finance, Medical, Contracts}`, `Media/{Photos, Videos, Music}`,
//! `Software/{Installers, <Tool>}`, `Archive/<Year>`.
//!
//! Rows: a folder is one row when everything in it goes to the same place (a course folder, a
//! paper's data, a tool's files); otherwise it is opened and its parts become rows. Projects,
//! datasets and app packages are always one row. A loose file is a row of its own. Rules only:
//! what they cannot place is reported as such (never sent to `Archive` by default), a research
//! row's topic is left open (`?`), and a name that is not plain ASCII is flagged for an English name.
//!
//! Settings (`<catalog>/filing.json`, local only): `root`, `sources`, `keep` (folders apps use,
//! never moved).

use crate::index::Entry;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const SETTINGS: &str = "filing.json";
pub const PLAN: &str = "filing-plan.json";
pub const LAST_AUTO: &str = "last-auto.txt";
/// The open topic segment of a research row.
pub const OPEN: &str = "?";

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub root: PathBuf,
    pub sources: Vec<PathBuf>,
    /// Never moved (folders apps keep their data in).
    #[serde(default)]
    pub keep: Vec<PathBuf>,
    /// Atomic folders: never split internally; only moved or renamed as one folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bundle: Vec<PathBuf>,
    /// Personal-data folders: files underneath inherit the `personal` (個人資料) tag and never go to cloud.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub personal: Vec<PathBuf>,
    /// Sync curated labels & `個人資料` tag to macOS Finder xattr (never inside `keep`, git repos, or `secret`).
    #[serde(default = "default_true")]
    pub sync_finder_tags: bool,
    /// Automatically move high-confidence safe rows during off-hours `loreshelf-cli auto`.
    /// Uncertain / new-topic / duplicate / bundle / personal / sensitive rows always wait for confirmation.
    #[serde(default)]
    pub auto_move: bool,
    /// The author's topic merges: a model's topic → the folder it goes to (`Orthopedic Imaging` →
    /// `HipFracture`), matched ignoring case and spaces.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub topics: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            root: PathBuf::new(),
            sources: Vec::new(),
            keep: Vec::new(),
            bundle: Vec::new(),
            personal: Vec::new(),
            sync_finder_tags: true,
            auto_move: false,
            topics: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn load(catalog_dir: &Path) -> Option<Settings> {
        std::fs::read(catalog_dir.join(SETTINGS)).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    pub fn save(&self, catalog_dir: &Path) -> Result<(), String> {
        let b = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        lore_catalog::store::write_atomic(&catalog_dir.join(SETTINGS), &b).map_err(|e| e.to_string())
    }

    pub fn is_kept(&self, p: &Path) -> bool {
        self.keep.iter().any(|k| p.starts_with(k))
    }

    pub fn is_bundle(&self, p: &Path) -> bool {
        self.bundle.iter().any(|b| p.starts_with(b))
    }

    pub fn is_personal(&self, p: &Path) -> bool {
        self.personal.iter().any(|d| p.starts_with(d)) || p.starts_with(self.root.join("Personal"))
    }

    /// First run: root `~/Documents/Shelf`, sources Downloads / Desktop / Documents, and the
    /// first-level folders of those that apps use (a LoreForge app's name, an Obsidian vault,
    /// a folder holding an `.app`, Windows leftovers) kept where they are.
    pub fn default_for(home: &Path) -> Settings {
        let root = home.join("Documents").join("Shelf");
        let sources: Vec<PathBuf> = ["Downloads", "Desktop", "Documents"].iter().map(|d| home.join(d)).collect();
        let mut keep = Vec::new();
        for s in &sources {
            let Ok(rd) = std::fs::read_dir(s) else { continue };
            for d in rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
                if app_folder(&d) {
                    keep.push(d);
                }
            }
        }
        keep.sort();
        Settings { root, sources, keep, bundle: Vec::new(), personal: Vec::new(), sync_finder_tags: true, auto_move: false, topics: BTreeMap::new() }
    }
}

const LOREFORGE_APPS: [&str; 9] = ["LoreForge", "LoreReader", "LoreShelf", "LoreEcho", "KnowledgeBase", "PaperComposer", "SlideComposer", "JELearner", "NeonDeck"];

fn app_folder(d: &Path) -> bool {
    let name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if LOREFORGE_APPS.contains(&name.as_str()) || name.starts_with('$') || name.starts_with('.') {
        return true;
    }
    let apps_inside = LOREFORGE_APPS.iter().filter(|a| d.join(a).is_dir()).count();
    if apps_inside >= 2 || d.join(".obsidian").is_dir() || d.join(".git").is_dir() && d.join("private").is_dir() {
        return true;
    }
    std::fs::read_dir(d).map(|rd| rd.flatten().any(|e| e.path().extension().is_some_and(|x| x == "app"))).unwrap_or(false)
}

/// Where one thing goes, by itself: (branch, leaf) like ("Research", "Papers"), and how sure
/// the rule is (a strong rule decides a folder; weak ones only when nothing strong is there).
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub branch: &'static str,
    pub leaf: String,
    pub strong: bool,
    pub why: &'static str,
    /// Placed by a word in the file's own name (`BY_NAME`): decides that file only, never the
    /// folder it is in (a few forms in a research folder do not make it a school folder).
    pub by_name: bool,
}

/// Personal papers by their name (Chinese and English words people name them with): (leaf, why).
const PERSONAL: [(&str, &str, &[&str]); 4] = [
    ("IDs", "證件", &["身分證", "身份證", "id正面", "id背面", "idcard", "id_card", "戶口", "戶籍", "護照", "passport", "學生證", "studentid", "student_id", "在學證明", "畢業證書", "駕照", "健保卡", "居留證", "大頭照", "結訓證明", "結訓令", "退伍令"]),
    ("Finance", "財務", &["存簿", "存摺", "郵局", "銀行", "帳戶", "請款", "收據", "發票", "薪資", "扣繳", "報稅", "bank", "invoice", "receipt", "payslip"]),
    ("Medical", "醫療", &["疫苗", "體檢", "健檢", "病歷", "診斷", "處方", "vaccine"]),
    ("Contracts", "合約", &["合約", "契約", "投保", "投退保", "保險", "租約"]),
];

/// The author's other papers by name (2026-11-13 categories): (branch, leaf, why, words). ASCII
/// words match whole words (`cv` is not `cvpr`); Chinese ones anywhere in the name.
const BY_NAME: [(&str, &str, &str, &[&str]); 11] = [
    ("School", "IRB", "IRB", &["irb", "倫理審查", "人體研究", "受試者"]),
    ("School", "Funding", "經費補助", &["補助", "核定通知", "預算", "經費", "獎助", "貨款", "轉帳申請", "budget", "grant"]),
    ("School", "Travel", "出國出差", &["出國報告", "出差", "旅費", "差旅", "日支數額", "派赴國外", "國外進修", "travel"]),
    ("Career", "", "申請與履歷", &["cv", "vita", "resume", "履歷", "推薦函", "自傳", "獎學金", "傑出表現", "求職", "應徵", "applicant", "recommendation"]),
    ("School", "Forms", "學校表單", &["確認表", "申請表", "申請書", "報到", "表單", "調查表", "作答調查", "公告", "辦法"]),
    ("Library", "Templates", "範本", &["template", "範本", "模板", "samplepaper"]),
    ("Software", "Manuals", "說明書", &["使用說明書", "說明書", "manual", "手冊", "userguide"]),
    ("Library", "Languages", "語言學習", &["japanese", "日文", "日語", "韓文", "verb", "vocabulary", "單字"]),
    ("Research", "Manuscripts", "自己的稿件", &["manuscript", "highlights", "graphicalabstract", "responsetoreviewers", "rebuttal", "coverletter", "replyto", "投稿"]),
    ("Library", "Books", "書", &["ebook", "textbook", "教科書"]),
    ("Courses", "", "課程資料", &["syllabus", "lecturenotes", "coursework", "講義", "課程大綱", "期中考", "期末考", "考題"]),
];

fn by_name(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let n = [name.to_string()];
    BY_NAME.iter().find(|(_, _, _, words)| lore_catalog::category::name_has(&n, words)).map(|(b, l, why, _)| (*b, *l, *why))
}

fn personal(name: &str) -> Option<(&'static str, &'static str)> {
    let n = name.to_lowercase();
    PERSONAL.iter().find(|(_, _, words)| words.iter().any(|w| n.contains(w))).map(|(leaf, why, _)| (*leaf, *why))
}

fn place(kind: &str, name: &str, categories: &[String], sensitive: bool, text: Option<&str>) -> Option<Place> {
    let has = |c: &str| categories.iter().any(|x| x == c);
    let p = |branch, leaf: &str, strong, why| Some(Place { branch, leaf: leaf.into(), strong, why, by_name: false });
    if has("secret") || lore_catalog::category::secret_name(kind, name) {
        return p("Personal", "Secrets", true, "機密（密碼、金鑰、token）");
    }
    if has("id-doc") || (sensitive && !has("personal")) {
        return p("Personal", "IDs", true, "證件");
    }
    // Grant proposals (especially NSTC / 國科會計畫) are NOT papers and route to Grants/*.
    if !matches!(kind, "project" | "dataset" | "package" | "code" | "image" | "video" | "audio") {
        let names = [name.to_string()];
        if lore_catalog::category::is_nstc_grant(&names, text) {
            return p("Grants", "NSTC", true, "國科會計畫");
        }
        if has("grant") {
            return p("Grants", "Proposals", true, "研究計畫");
        }
    }
    // a paper about medicine is a paper; personal words count only for the rest
    if !has("paper") && !matches!(kind, "project" | "dataset" | "package" | "code" | "latex" | "slides") {
        if let Some((leaf, why)) = personal(name) {
            return p("Personal", leaf, true, why);
        }
    }
    if !matches!(kind, "project" | "dataset" | "package" | "code" | "latex") {
        if let Some((branch, leaf, why)) = by_name(name) {
            // a paper's own name only says it is a manuscript; the other words are not about papers
            if !has("paper") || leaf == "Manuscripts" {
                return Some(Place { branch, leaf: leaf.into(), strong: true, why, by_name: true });
            }
        }
    }
    if kind == "ebook" {
        return p("Library", "Books", true, "電子書");
    }
    if has("ticket") {
        return p("Personal", "Finance", true, "票券收據");
    }
    if !has("paper") && !matches!(kind, "project" | "dataset" | "package" | "code" | "latex") && has("homework") {
        return p("Courses", "", true, "作業");
    }
    match kind {
        "installer" | "package" => p("Software", "Installers", true, "安裝檔"),
        "font" => p("Software", "Fonts", false, "字型"),
        "dataset" => p("Research", "Datasets", true, "資料集"),
        "project" => p("Projects", "", true, "程式專案"),
        "latex" => p("Research", "Papers", true, "LaTeX"),
        "code" => p("Research", "Code", false, "程式"),
        "data" => p("Research", "Datasets", false, "資料"),
        "slides" => p("Research", "Slides", false, "簡報"),
        "pdf" | "document" if has("paper") => p("Research", "Papers", true, "論文"),
        "video" => p("Media", "Videos", false, "影片"),
        "audio" => p("Media", "Music", false, "音樂"),
        "image" => p("Media", "Photos", false, "圖片"),
        _ => None,
    }
}

/// A course path: the segments after a `courses` folder → (term, course).
/// `courses/<school>/<term>/<course>/…` or `courses/<term>/<course>/…`.
fn course_of(rel: &[String]) -> Option<(String, Option<String>, usize)> {
    let i = rel.iter().position(|s| matches!(s.to_lowercase().as_str(), "courses" | "course" | "課程"))?;
    // the folders below it (the last segment is the file itself)
    let rest = &rel[i + 1..rel.len() - 1];
    // a school level: its child is the term (`<school>/<term>/…`)
    let k = usize::from(rest.len() >= 2 && !looks_like_term(&rest[0]) && looks_like_term(&rest[1]));
    let term = rest.get(k)?;
    // `at` = the length of the course folder's path (or the term folder's, for loose files)
    Some((term.clone(), rest.get(k + 1).cloned(), i + 2 + k + usize::from(rest.len() > k + 1)))
}

/// Replace whitespace in a folder name segment with `_` so generated folder paths never contain spaces.
pub fn sanitize_folder_segment(seg: &str) -> String {
    let joined = seg.split_whitespace().collect::<Vec<_>>().join("_");
    let mut out = String::with_capacity(joined.len());
    let mut prev_us = false;
    for c in joined.chars() {
        if c == '_' {
            if !prev_us && !out.is_empty() {
                out.push('_');
            }
            prev_us = true;
        } else {
            out.push(c);
            prev_us = false;
        }
    }
    out.trim_end_matches('_').to_string()
}

fn course_target(term: &str, course: Option<&str>) -> String {
    let term = sanitize_folder_segment(term);
    match course {
        Some(c) => format!("Courses/{term}/{}", sanitize_folder_segment(c)),
        None => format!("Courses/{term}"),
    }
}

fn looks_like_term(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_digit())
}

/// A folder name usable as is: plain ASCII letters, digits and `-_.()` (no whitespace).
pub fn plain(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.()".contains(c))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// What moves: a file path or a folder path.
    pub from: String,
    /// `file`, `folder`, `bundle`, `project`, `dataset`, `package`.
    pub kind: String,
    /// Catalogued files inside (1 for a file).
    pub files: usize,
    /// Content id for a file or unit; empty for a folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Relative to the root, `?` for an open topic; `None` = cannot place.
    pub target: Option<String>,
    /// Optional new outer folder / file name when moved (used for bundle / folder renames).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rename: Option<String>,
    pub reason: String,
    /// `need-topic`, `need-name`, `sensitive`, `duplicate`, `by-model`, `new-topic`, `bundle`, `personal`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Plan {
    pub made: String,
    pub root: PathBuf,
    pub rows: Vec<Row>,
}

/// One thing under a source: its path below the source and where it goes by itself.
struct Thing<'a> {
    rel: Vec<String>,
    entry: &'a Entry,
    path: String,
    place: Option<Place>,
}

/// The plan for these entries (paths of every catalogued file and unit).
pub fn plan(entries: &[Entry], s: &Settings, made: &str) -> Plan {
    let is_unit_kind = |k: &str| matches!(k, "project" | "dataset" | "package");
    let unit_roots: Vec<PathBuf> = entries
        .iter()
        .filter(|e| is_unit_kind(&e.item.kind))
        .flat_map(|e| e.paths.iter().map(PathBuf::from))
        .collect();
    let mut by_source: BTreeMap<PathBuf, Vec<Thing>> = BTreeMap::new();
    let mut bundles: BTreeMap<PathBuf, usize> = BTreeMap::new();
    // the content ids seen more than once among the things to move
    let mut copies: BTreeMap<&str, usize> = BTreeMap::new();
    for e in entries {
        let entry_is_unit = is_unit_kind(&e.item.kind);
        for p in &e.paths {
            let pb = Path::new(p);
            if pb.starts_with(&s.root) || s.keep.iter().any(|k| pb.starts_with(k)) {
                continue;
            }
            if !entry_is_unit && unit_roots.iter().any(|u| pb != u.as_path() && pb.starts_with(u)) {
                continue;
            }
            let Some(src) = s.sources.iter().filter(|r| pb.starts_with(r)).max_by_key(|r| r.components().count()) else { continue };
            let rel: Vec<String> = pb.strip_prefix(src).unwrap().components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
            // hidden files and folders (browser temp files, `.localized`, checkpoints) are not the author's to file
            if rel.is_empty() || rel.iter().any(|x| x.starts_with('.')) || rel.last().is_some_and(|x| x == "desktop.ini" || x.starts_with("~$")) {
                continue;
            }
            if let Some(b) = s
                .bundle
                .iter()
                .filter(|b| {
                    (pb == b.as_path() || pb.starts_with(b))
                        && !b.starts_with(&s.root)
                        && !s.keep.iter().any(|k| b.starts_with(k))
                        && s.sources.iter().any(|r| b.starts_with(r))
                })
                .min_by_key(|b| b.components().count())
            {
                *bundles.entry(b.clone()).or_default() += 1;
                continue;
            }
            *copies.entry(e.item.id.as_str()).or_default() += 1;
            let text = (!e.text.is_empty()).then_some(e.text.as_str());
            by_source.entry(src.clone()).or_default().push(Thing { rel, entry: e, path: p.clone(), place: place(&e.item.kind, &e.item.name, &e.item.categories, e.item.sensitive, text) });
        }
    }
    let mut rows = Vec::new();
    for (src, things) in &by_source {
        let refs: Vec<&Thing> = things.iter().collect();
        split(src, &[], &refs, s, &mut rows);
    }
    for (b, count) in bundles {
        let name = b.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let is_pers = s.is_personal(&b);
        let target = if is_pers { Some("Personal".into()) } else { None };
        let reason = if is_pers {
            "個人資料整包（不拆內部，可改資料夾名）".into()
        } else {
            "整包資料夾（不拆內部）".into()
        };
        let mut flags = vec!["bundle".to_string()];
        if is_pers {
            flags.push("personal".into());
            flags.push("sensitive".into());
        }
        if !plain(&name) {
            flags.push("need-name".into());
        }
        rows.push(Row {
            from: b.display().to_string(),
            kind: "bundle".into(),
            files: count,
            id: String::new(),
            target,
            rename: None,
            reason,
            flags,
        });
    }
    for r in &mut rows {
        if !r.id.is_empty() && copies.get(r.id.as_str()).is_some_and(|&n| n > 1) {
            r.flags.push("duplicate".into());
        }
    }
    rows.sort_by(|a, b| a.from.cmp(&b.from));
    Plan { made: made.into(), root: s.root.clone(), rows }
}

/// Rows for the things under `src/prefix`: one row for the folder when they agree, else per
/// child folder and loose file.
fn split(src: &Path, prefix: &[String], things: &[&Thing], s: &Settings, rows: &mut Vec<Row>) {
    let depth = prefix.len();
    let mut children: BTreeMap<&str, Vec<&Thing>> = BTreeMap::new();
    for t in things {
        if t.rel.len() == depth + 1 {
            rows.push(file_row(t));
        } else {
            children.entry(t.rel[depth].as_str()).or_default().push(t);
        }
    }
    // pictures next to personal papers (a head shot beside the ID scans) go with them
    let personal_here = things.iter().filter(|t| t.rel.len() == depth + 1).filter(|t| t.place.as_ref().is_some_and(|p| p.branch == "Personal")).count();
    if personal_here * 3 >= things.iter().filter(|t| t.rel.len() == depth + 1).count().max(1) && personal_here > 0 {
        for r in rows.iter_mut().filter(|r| r.kind == "file" && Path::new(&r.from).parent() == Some(&src.join(prefix.join("/"))) && r.target.as_deref().is_none_or(|t| t == "Media/Photos")) {
            r.target = Some("Personal/IDs".into());
            r.reason = "和證件放在一起".into();
            if !r.flags.iter().any(|f| f == "sensitive") {
                r.flags.push("sensitive".into());
            }
        }
    }
    for (name, inner) in children {
        let mut p = prefix.to_vec();
        p.push(name.to_string());
        let dir_path = src.join(p.join("/"));
        // Never collapse a container that holds a protected keep / bundle / root directory inside it.
        let holds_protected = (!s.root.as_os_str().is_empty() && s.root.starts_with(&dir_path))
            || s.keep.iter().any(|k| !k.as_os_str().is_empty() && k.starts_with(&dir_path))
            || s.bundle.iter().any(|b| !b.as_os_str().is_empty() && b.starts_with(&dir_path));
        if holds_protected {
            split(src, &p, &inner, s, rows);
            continue;
        }
        match folder_target(&p, &inner) {
            Some(row) => rows.push(Row { from: dir_path.display().to_string(), files: inner.len(), ..row }),
            None => split(src, &p, &inner, s, rows),
        }
    }
}

fn file_row(t: &Thing) -> Row {
    let it = &t.entry.item;
    let kind = if matches!(it.kind.as_str(), "project" | "dataset" | "package") { it.kind.clone() } else { "file".into() };
    let mut flags = Vec::new();
    if it.sensitive {
        flags.push("sensitive".into());
    }
    if it.categories.iter().any(|c| c == "personal") {
        flags.push("personal".into());
    }
    let folders = &t.rel[..t.rel.len() - 1];
    let target = if let Some((term, course, _)) = course_of(&t.rel) {
        Some(course_target(&term, course.as_deref()))
    } else if t.place.as_ref().is_some_and(|p| p.branch == "Research") && folders.len() >= 2 {
        // a research file in an opened folder stays with its folder's other research
        if folders[1..].iter().any(|f| !plain(f)) {
            flags.push("need-name".into());
        }
        Some(research_path(folders))
    } else {
        t.place.as_ref().map(|p| leaf_path(p, None, &mut flags))
    };
    let reason = t.place.as_ref().map(|p| p.why.to_string()).unwrap_or_else(|| "規則判斷不了".into());
    Row { from: t.path.clone(), kind, files: 1, id: it.id.clone(), target, rename: None, reason, flags }
}

/// `Research/?/Papers` (+ the folder's own name when it moves as a folder).
fn leaf_path(p: &Place, folder: Option<&str>, flags: &mut Vec<String>) -> String {
    let base = match p.branch {
        "Research" => {
            flags.push("need-topic".into());
            format!("Research/{OPEN}/{}", p.leaf)
        }
        b if p.leaf.is_empty() => b.to_string(),
        b => format!("{b}/{}", p.leaf),
    };
    match folder {
        Some(f) => {
            if !plain(f) {
                flags.push("need-name".into());
            }
            format!("{base}/{}", sanitize_folder_segment(f))
        }
        None => base,
    }
}

/// A research folder's place: its path below the source, without the first folder when that was
/// opened as a container (`lab/rib/code` → `Research/rib/code`, `rib_data` → `Research/rib_data`).
fn research_path(path: &[String]) -> String {
    let below = if path.len() >= 2 { &path[1..] } else { path };
    let clean: Vec<String> = below.iter().map(|s| sanitize_folder_segment(s)).collect();
    format!("Research/{}", clean.join("/"))
}

/// The whole folder's row when everything in it goes to one place; `None` = open it.
/// What a thing counts for when its folder is judged (a by-name place does not count).
fn seen<'a>(t: &'a Thing) -> Option<&'a Place> {
    t.place.as_ref().filter(|p| !p.by_name)
}

fn folder_target(path: &[String], inner: &[&Thing]) -> Option<Row> {
    let name = path.last().unwrap().as_str();
    // a course folder: everything under courses/<term>/<course> (or a term folder of loose files)
    if let Some((term, course, at)) = inner.first().and_then(|t| course_of(&t.rel)) {
        if path.len() == at && inner.iter().all(|t| course_of(&t.rel).is_some_and(|(a, b, _)| a == term && b == course)) {
            let mut flags = Vec::new();
            if !plain(&term) || course.as_deref().is_some_and(|c| !plain(c)) {
                flags.push("need-name".into());
            }
            return Some(Row { kind: "folder".into(), target: Some(course_target(&term, course.as_deref())), reason: "課程資料夾".into(), flags, ..Row::default() });
        }
        if path.len() < at || inner.iter().any(|t| course_of(&t.rel).is_none_or(|(a, b, _)| a != term || b != course)) {
            return None; // above a course folder: open it
        }
    }
    let personal_n = inner.iter().filter(|t| seen(t).is_some_and(|p| p.branch == "Personal")).count();
    if personal_n > 0 {
        return None; // personal papers never travel inside another folder's move: each to its own place
    }
    if inner.iter().all(|t| seen(t).is_none()) {
        // nothing in it is known: the folder stays one row the rules cannot place
        return Some(Row { kind: "folder".into(), target: None, reason: "規則判斷不了".into(), ..Row::default() });
    }
    let fonts = inner.iter().filter(|t| t.entry.item.kind == "font").count();
    if fonts * 2 >= inner.len() {
        let flags = if plain(name) { vec![] } else { vec!["need-name".into()] };
        return Some(Row { kind: "folder".into(), target: Some(format!("Software/{}", sanitize_folder_segment(name))), reason: "資料夾裡大多是字型".into(), flags, ..Row::default() });
    }
    let strong: Vec<&Place> = inner.iter().filter_map(|t| seen(t)).filter(|p| p.strong).collect();
    let branches = |ps: &[&Place]| {
        let mut b: Vec<&str> = ps.iter().map(|p| p.branch).collect();
        b.sort_unstable();
        b.dedup();
        b
    };
    let mut decided: Vec<&Place> = if strong.is_empty() { inner.iter().filter_map(|t| seen(t)).collect() } else { strong };
    // pictures next to research files are its data, not photos
    if decided.iter().any(|p| p.branch == "Research") {
        decided.retain(|p| !(p.branch == "Media" && p.leaf == "Photos"));
    }
    if decided.is_empty() || branches(&decided).len() > 1 {
        // a mixed folder: open it, unless it is a single loose level (then it cannot be placed whole)
        return None;
    }
    // the leaf most of it is (a research folder of images and labels is a dataset)
    let mut leaves: BTreeMap<&str, usize> = BTreeMap::new();
    for p in inner.iter().filter_map(|t| seen(t)) {
        let leaf = if decided[0].branch == "Research" && p.branch == "Media" && p.leaf == "Photos" { "Datasets" } else { p.leaf.as_str() };
        if p.branch == decided[0].branch || decided[0].branch == "Research" {
            *leaves.entry(leaf).or_default() += 1;
        }
    }
    let leaf = leaves.into_iter().max_by_key(|(_, n)| *n).map(|(l, _)| l.to_string()).unwrap_or_else(|| decided[0].leaf.clone());
    let p = Place { leaf: leaf.clone(), ..decided[0].clone() };
    let mut flags = Vec::new();
    // a tool's folder (fonts, TeX files) is the tool itself under Software
    // a research folder is a topic of its own: it moves whole, its inside as it is
    let target = if p.branch == "Research" {
        if !plain(name) {
            flags.push("need-name".into());
        }
        research_path(path)
    } else if p.branch == "Software" && p.leaf != "Installers" {
        format!("Software/{}", sanitize_folder_segment(name))
    } else {
        leaf_path(&p, Some(name), &mut flags)
    };
    if p.branch == "Software" && !plain(name) {
        flags.push("need-name".into());
    }
    Some(Row { kind: "folder".into(), target: Some(target), reason: format!("資料夾裡大多是{}", p.why), flags, ..Row::default() })
}

/// Counts for the summary: per source, rows, files, cannot place, need topic, need name.
pub fn summary(plan: &Plan, sources: &[PathBuf]) -> Vec<(String, [usize; 6])> {
    let mut out = Vec::new();
    for s in sources {
        let rows: Vec<&Row> = plan.rows.iter().filter(|r| Path::new(&r.from).starts_with(s)).collect();
        let f = |flag: &str| rows.iter().filter(|r| r.flags.iter().any(|x| x == flag)).count();
        out.push((
            s.display().to_string(),
            [rows.len(), rows.iter().map(|r| r.files).sum(), rows.iter().filter(|r| r.target.is_none()).count(), f("need-topic"), f("need-name"), rows.iter().filter(|r| r.target.as_deref().is_some_and(|t| t.starts_with("Archive"))).count()],
        ));
    }
    out
}

// ---- phase B: moving a confirmed batch, and undoing it ----

/// The batch waiting for the author's confirmation (`<catalog>/filing-batch.json`).
pub const BATCH: &str = "filing-batch.json";
/// Every move done, one batch per line (`<catalog>/filing-journal.jsonl`), for undo.
pub const JOURNAL: &str = "filing-journal.jsonl";

pub fn load_plan(catalog_dir: &Path) -> Option<Plan> {
    std::fs::read(catalog_dir.join(PLAN)).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

pub fn save_plan(catalog_dir: &Path, plan: &Plan) -> Result<(), String> {
    let b = serde_json::to_vec_pretty(plan).map_err(|e| e.to_string())?;
    lore_catalog::store::write_atomic(&catalog_dir.join(PLAN), &b).map_err(|e| e.to_string())
}

pub fn has_undo(catalog_dir: &Path) -> bool {
    std::fs::read_to_string(catalog_dir.join(JOURNAL)).map(|t| t.lines().any(|l| !l.trim().is_empty())).unwrap_or(false)
}

pub fn last_auto_run(catalog_dir: &Path) -> Option<String> {
    std::fs::read_to_string(catalog_dir.join(LAST_AUTO)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn write_last_auto(catalog_dir: &Path, at: &str) -> Result<(), String> {
    lore_catalog::store::write_atomic(&catalog_dir.join(LAST_AUTO), format!("{at}\n").as_bytes()).map_err(|e| e.to_string())
}

/// A row the rules are sure of: a place, no open topic, no name to choose, and not a bundle,
/// research topic or a folder of pictures (those wait for the author or model).
pub fn certain(r: &Row) -> bool {
    if r.kind == "bundle" || r.flags.iter().any(|f| f == "bundle") {
        return false;
    }
    let Some(t) = r.target.as_deref() else { return false };
    !t.contains(OPEN)
        && !r.flags.iter().any(|f| f == "need-name" || f == "need-topic" || f == "by-model")
        && !t.starts_with("Research/")
        && !(r.kind == "folder" && t.starts_with("Media/"))
}

/// Whether a row is safe to move automatically during off-hours `loreshelf-cli auto` when
/// `settings.auto_move` is enabled: high-confidence rule rows (`certain`) or model-placed rows
/// targeting an existing topic, strictly excluding bundles, personal/sensitive files, duplicates,
/// new topics, and open or invalid target paths.
pub fn auto_movable(r: &Row) -> bool {
    if r.kind == "bundle"
        || r.flags
            .iter()
            .any(|f| matches!(f.as_str(), "bundle" | "personal" | "sensitive" | "duplicate" | "new-topic" | "need-name" | "need-topic"))
    {
        return false;
    }
    let Some(t) = r.target.as_deref() else { return false };
    if t.is_empty()
        || t.contains(OPEN)
        || t.starts_with('/')
        || t == "Personal"
        || t.starts_with("Personal/")
        || t == "Courses"
        || t == "Archive"
        || t.contains("..")
        || t.contains('\\')
        || t.chars().any(char::is_whitespace)
    {
        return false;
    }
    certain(r) || r.flags.iter().any(|f| f == "by-model")
}

/// Where a row lands: a `folder` row's target is its own full path (with optional `rename`
/// replacing the last segment when the target has 2+ segments, else appending it); a `file`,
/// `project`, `dataset`, `package`, or `bundle` row's target is the destination parent folder,
/// into which the item lands under `rename` (if provided) or its original name.
pub fn dest(r: &Row, root: &Path) -> Option<PathBuf> {
    let raw_target = r.target.as_deref()?;
    let t = root.join(raw_target);
    let rn = r.rename.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if r.kind == "folder" {
        match rn {
            Some(rn) if Path::new(raw_target).components().count() >= 2 => Some(t.with_file_name(rn)),
            Some(rn) => Some(t.join(rn)),
            None => Some(t),
        }
    } else {
        let fname = rn.map(std::ffi::OsStr::new).or_else(|| Path::new(&r.from).file_name())?;
        Some(t.join(fname))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Batch {
    pub at: String,
    pub moves: Vec<Moved>,
}

/// A free name next to `p` when `p` is taken (`a.pdf` → `a 2.pdf`; folders use `_2` with no space).
fn free(p: PathBuf, is_dir: bool) -> PathBuf {
    if !p.exists() {
        return p;
    }
    if is_dir {
        let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        return (2..).map(|n| p.with_file_name(format!("{name}_{n}"))).find(|q| !q.exists()).unwrap();
    }
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| p.with_file_name(format!("{stem} {n}{ext}"))).find(|q| !q.exists()).unwrap()
}

/// Moves the rows (a rename on the same volume — nothing is copied or deleted) and appends the
/// batch to the journal after each move, so a crash never loses where a file went. A row whose
/// source is gone, or that would cross volumes, is skipped and reported.
pub fn apply(rows: &[Row], root: &Path, journal: &Path, at: &str) -> (Batch, Vec<String>) {
    let mut batch = Batch { at: at.into(), moves: Vec::new() };
    let mut skipped = Vec::new();
    for r in rows {
        let from = Path::new(&r.from);
        let Some(to) = dest(r, root) else {
            skipped.push(format!("{}：沒有去處", r.from));
            continue;
        };
        if !from.exists() {
            skipped.push(format!("{}：已經不在原處", r.from));
            continue;
        }
        let to = free(to, from.is_dir());
        if let Some(parent) = to.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                skipped.push(format!("{}：{e}", r.from));
                continue;
            }
        }
        match std::fs::rename(from, &to) {
            Ok(()) => {
                batch.moves.push(Moved { from: r.from.clone(), to: to.display().to_string() });
                write_journal(journal, &batch);
            }
            // EXDEV and anything else: leave it where it is
            Err(e) => skipped.push(format!("{}：{e}", r.from)),
        }
    }
    (batch, skipped)
}

/// Moves the rows into `trash_dir` (e.g. `~/.Trash`) by same-volume rename and records them in
/// `journal` so [`undo`] can restore an accidental delete cleanly.
pub fn trash(rows: &[Row], trash_dir: &Path, journal: &Path, at: &str) -> (Batch, Vec<String>) {
    let mut batch = Batch { at: at.into(), moves: Vec::new() };
    let mut skipped = Vec::new();
    if let Err(e) = std::fs::create_dir_all(trash_dir) {
        for r in rows {
            skipped.push(format!("{}：無法開啟垃圾桶（{e}）", r.from));
        }
        return (batch, skipped);
    }
    for r in rows {
        let from = Path::new(&r.from);
        if !from.exists() {
            skipped.push(format!("{}：已經不在原處", r.from));
            continue;
        }
        let Some(fname) = from.file_name() else {
            skipped.push(format!("{}：無效路徑", r.from));
            continue;
        };
        let to = free(trash_dir.join(fname), from.is_dir());
        match std::fs::rename(from, &to) {
            Ok(()) => {
                batch.moves.push(Moved { from: r.from.clone(), to: to.display().to_string() });
                write_journal(journal, &batch);
            }
            Err(e) => skipped.push(format!("{}：{e}", r.from)),
        }
    }
    (batch, skipped)
}

/// Rewrites the journal's last line for this batch (or appends it).
fn write_journal(journal: &Path, batch: &Batch) {
    let mut lines: Vec<String> = std::fs::read_to_string(journal).unwrap_or_default().lines().map(String::from).collect();
    let line = serde_json::to_string(batch).unwrap_or_default();
    match lines.last().and_then(|l| serde_json::from_str::<Batch>(l).ok()) {
        Some(last) if last.at == batch.at => *lines.last_mut().unwrap() = line,
        _ => lines.push(line),
    }
    let _ = std::fs::write(journal, lines.join("\n") + "\n");
}

/// Undoes the journal's last batch (moves back what is still where it went, never over an
/// existing file) and drops it from the journal. Returns `(restored_moves, left_as_is)` where
/// each restored [`Moved`] points from the moved location back to the original location so
/// callers can sync catalog records via [`record_moves_in_catalog`].
pub fn undo_batch(journal: &Path) -> Result<(Vec<Moved>, Vec<String>), String> {
    let text = std::fs::read_to_string(journal).map_err(|_| "沒有可以復原的批次".to_string())?;
    let mut lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let last = lines.pop().ok_or("沒有可以復原的批次")?;
    let batch: Batch = serde_json::from_str(last).map_err(|e| e.to_string())?;
    let (mut restored, mut left) = (Vec::new(), Vec::new());
    for m in batch.moves.iter().rev() {
        let (to, from) = (Path::new(&m.to), Path::new(&m.from));
        if !to.exists() || from.exists() {
            left.push(m.to.clone());
            continue;
        }
        if let Some(p) = from.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        match std::fs::rename(to, from) {
            Ok(()) => restored.push(Moved { from: m.to.clone(), to: m.from.clone() }),
            Err(_) => left.push(m.to.clone()),
        }
    }
    let rest = if lines.is_empty() { String::new() } else { lines.join("\n") + "\n" };
    std::fs::write(journal, rest).map_err(|e| e.to_string())?;
    Ok((restored, left))
}

/// Undoes the journal's last batch (moves back what is still where it went, never over an
/// existing file) and drops it from the journal. Returns (moved back, left as is).
pub fn undo(journal: &Path) -> Result<(usize, Vec<String>), String> {
    let (restored, left) = undo_batch(journal)?;
    Ok((restored.len(), left))
}

fn rewrite_moved_path(path: &str, pairs: &[(PathBuf, PathBuf)]) -> Option<(String, bool)> {
    let p = Path::new(path);
    for (from, to) in pairs {
        if let Ok(rel) = p.strip_prefix(from) {
            let exact = rel.as_os_str().is_empty();
            let next = if exact { to.clone() } else { to.join(rel) };
            return Some((next.display().to_string(), exact));
        }
    }
    None
}

fn dedup_seen_at(seen: &mut Vec<lore_catalog::record::SeenAt>) {
    let mut out: Vec<lore_catalog::record::SeenAt> = Vec::with_capacity(seen.len());
    for s in seen.drain(..) {
        if let Some(existing) = out.iter_mut().find(|o| o.path == s.path) {
            if s.first_seen < existing.first_seen {
                existing.first_seen = s.first_seen;
            }
            if s.last_seen > existing.last_seen {
                existing.last_seen = s.last_seen;
            }
        } else {
            out.push(s);
        }
    }
    *seen = out;
}

/// Immediately updates `seen_at` paths (and names when renamed) in `<catalog>/files/*.json` and
/// `<catalog>/{projects,packages,datasets}/*.json` after a filing move or undo, so opening or
/// revealing moved files in L-Shelf works without waiting for the next full scan.
/// Returns the number of catalog records updated.
pub fn record_moves_in_catalog(catalog_dir: &Path, moves: &[Moved], at: &str) -> usize {
    if moves.is_empty() {
        return 0;
    }
    fn clean(s: &str) -> &str {
        let t = s.trim_end_matches('/');
        if t.is_empty() { s } else { t }
    }
    let pairs: Vec<(PathBuf, PathBuf)> = moves.iter().map(|m| (PathBuf::from(clean(&m.from)), PathBuf::from(clean(&m.to)))).collect();
    let needles: Vec<String> = moves
        .iter()
        .filter_map(|m| serde_json::to_string(clean(&m.from)).ok())
        .filter(|s| s.len() >= 2)
        .map(|s| s[1..s.len() - 1].to_string())
        .collect();
    let mut updated = 0usize;

    let files_dir = catalog_dir.join("files");
    if let Ok(rd) = std::fs::read_dir(&files_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&p) else { continue };
            if !needles.iter().any(|n| raw.contains(n.as_str())) {
                continue;
            }
            let Ok(mut rec) = serde_json::from_str::<lore_catalog::record::FileRecord>(&raw) else { continue };
            let mut changed = false;
            for sa in &mut rec.seen_at {
                let old_name = Path::new(&sa.path).file_name().map(|n| n.to_string_lossy().to_string());
                if let Some((next, _)) = rewrite_moved_path(&sa.path, &pairs) {
                    if next != sa.path {
                        let new_name = Path::new(&next).file_name().map(|n| n.to_string_lossy().to_string());
                        if let Some(fname) = new_name.filter(|f| !f.is_empty()) {
                            if old_name.as_deref() != Some(fname.as_str()) {
                                rec.names.retain(|n| n != &fname);
                                rec.names.insert(0, fname);
                            } else if !rec.names.contains(&fname) {
                                rec.names.push(fname);
                            }
                        }
                        sa.path = next;
                        if !at.is_empty() {
                            sa.last_seen = at.to_string();
                        }
                        changed = true;
                    }
                }
            }
            if changed {
                dedup_seen_at(&mut rec.seen_at);
                if rec.save(&files_dir).is_ok() {
                    updated += 1;
                }
            }
        }
    }

    for sub in ["projects", "packages", "datasets"] {
        let dir = catalog_dir.join(sub);
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&p) else { continue };
            if !needles.iter().any(|n| raw.contains(n.as_str())) {
                continue;
            }
            let Ok(mut unit) = serde_json::from_str::<lore_catalog::project::UnitRecord>(&raw) else { continue };
            let mut changed = false;
            for sa in &mut unit.seen_at {
                if let Some((next, exact)) = rewrite_moved_path(&sa.path, &pairs) {
                    if next != sa.path {
                        if exact {
                            if let Some(fname) = Path::new(&next).file_name().map(|n| n.to_string_lossy().to_string()).filter(|f| !f.is_empty()) {
                                unit.name = fname;
                            }
                        }
                        sa.path = next;
                        if !at.is_empty() {
                            sa.last_seen = at.to_string();
                        }
                        changed = true;
                    }
                }
            }
            if changed {
                dedup_seen_at(&mut unit.seen_at);
                if unit.save(&dir).is_ok() {
                    updated += 1;
                }
            }
        }
    }

    updated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_moves_by_rename_never_over_a_file_and_undoes() {
        let d = tempfile::tempdir().unwrap();
        let (src, root, j) = (d.path().join("Downloads"), d.path().join("Shelf"), d.path().join("j.jsonl"));
        std::fs::create_dir_all(src.join("pics")).unwrap();
        std::fs::write(src.join("receipt.pdf"), "a").unwrap();
        std::fs::write(src.join("pics/1.jpg"), "b").unwrap();
        std::fs::create_dir_all(root.join("Personal/Finance")).unwrap();
        std::fs::write(root.join("Personal/Finance/receipt.pdf"), "old").unwrap();
        let row = |from: &Path, kind: &str, t: &str| Row { from: from.display().to_string(), kind: kind.into(), files: 1, target: Some(t.into()), ..Row::default() };
        let rows = vec![
            row(&src.join("receipt.pdf"), "file", "Personal/Finance"),
            row(&src.join("pics"), "folder", "Media/Photos/pics"),
            row(&src.join("gone.pdf"), "file", "Personal/Finance"),
        ];
        let (b, skipped) = apply(&rows, &root, &j, "1");
        assert_eq!(b.moves.len(), 2);
        assert_eq!(skipped.len(), 1);
        assert_eq!(std::fs::read_to_string(root.join("Personal/Finance/receipt.pdf")).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(root.join("Personal/Finance/receipt 2.pdf")).unwrap(), "a");
        assert!(root.join("Media/Photos/pics/1.jpg").exists() && !src.join("pics").exists());
        let (back, left) = undo(&j).unwrap();
        assert_eq!((back, left.len()), (2, 0));
        assert_eq!(std::fs::read_to_string(src.join("receipt.pdf")).unwrap(), "a");
        assert!(src.join("pics/1.jpg").exists());
        assert!(undo(&j).is_err());
    }

    #[test]
    fn only_rows_the_rules_are_sure_of_are_certain() {
        let r = |kind: &str, t: Option<&str>, flags: &[&str]| Row { kind: kind.into(), target: t.map(String::from), flags: flags.iter().map(|f| f.to_string()).collect(), ..Row::default() };
        assert!(certain(&r("file", Some("Personal/Finance"), &["sensitive"])));
        assert!(certain(&r("file", Some("Media/Photos"), &[])));
        assert_eq!(place("text", "github_token.txt", &[], false, None).unwrap().leaf, "Secrets");
        let at = |kind: &str, name: &str, cats: &[&str]| {
            let c: Vec<String> = cats.iter().map(|c| c.to_string()).collect();
            place(kind, name, &c, false, None).map(|p| leaf_path(&p, None, &mut Vec::new()))
        };
        assert_eq!(at("pdf", "114年國科會計畫書_CM03.pdf", &["paper"]).as_deref(), Some("Grants/NSTC"));
        assert_eq!(at("document", "NSTC_grant_draft.docx", &[]).as_deref(), Some("Grants/NSTC"));
        assert_eq!(at("pdf", "research_proposal.pdf", &["grant"]).as_deref(), Some("Grants/Proposals"));
        assert_eq!(at("document", "國外出差旅費報告表.xlsx", &[]).as_deref(), Some("School/Travel"));
        assert_eq!(at("pdf", "IRB-送件證明.pdf", &[]).as_deref(), Some("School/IRB"));
        assert_eq!(at("pdf", "ellrin_cv_2024.pdf", &[]).as_deref(), Some("Career"));
        assert_eq!(at("document", "JBHI_word_template.docx", &[]).as_deref(), Some("Library/Templates"));
        assert_eq!(at("pdf", "日文單字筆記.pdf", &[]).as_deref(), Some("Library/Languages"));
        assert_eq!(at("pdf", "revised manuscript X.pdf", &["paper"]).as_deref(), Some("Research/?/Manuscripts"));
        assert_eq!(at("document", "Reply to JRNL-D-24-00123.doc", &[]).as_deref(), Some("Research/?/Manuscripts"));
        assert_eq!(at("pdf", "411112001_hw_1.pdf", &["homework"]).as_deref(), Some("Courses"));
        assert_eq!(at("pdf", "生物力學期中考筆記.pdf", &[]).as_deref(), Some("Courses"));
        // whole words only, and a paper's title words are not school words
        assert_eq!(at("pdf", "cvpr2024.pdf", &["paper"]).as_deref(), Some("Research/?/Papers"));
        assert_eq!(at("pdf", "travel time estimation.pdf", &["paper"]).as_deref(), Some("Research/?/Papers"));
        assert!(certain(&r("project", Some("Projects"), &[])));
        assert!(!certain(&r("bundle", Some("Personal/MyDocs"), &["bundle", "personal", "sensitive"])));
        assert!(!certain(&r("folder", Some("Personal/MyDocs"), &["bundle"])));
        assert!(!certain(&r("folder", Some("Media/Photos/fig"), &[])));
        assert!(!certain(&r("folder", Some("Research/x"), &[])));
        assert!(!certain(&r("file", Some("Research/?/Papers"), &["need-topic"])));
        assert!(!certain(&r("file", None, &[])));
        assert!(!certain(&r("folder", Some("Courses/t/c"), &["need-name"])));
    }

    fn e(id: &str, kind: &str, cats: &[&str], path: &str) -> Entry {
        let mut x = Entry::synthetic(id, None, None, "2026-01-01T00:00:00Z");
        x.item.kind = kind.into();
        x.item.categories = cats.iter().map(|c| c.to_string()).collect();
        x.item.sensitive = cats.contains(&"id-doc");
        x.item.name = path.rsplit('/').next().unwrap().into();
        x.paths = vec![path.into()];
        x
    }

    fn settings() -> Settings {
        Settings { root: "/h/Documents/Shelf".into(), sources: vec!["/h/Downloads".into(), "/h/Documents".into()], keep: vec!["/h/Documents/LoreReader".into()], ..Settings::default() }
    }

    fn find<'a>(p: &'a Plan, from: &str) -> &'a Row {
        p.rows.iter().find(|r| r.from == from).unwrap_or_else(|| panic!("no row {from}: {:#?}", p.rows))
    }

    #[test]
    fn folders_move_whole_when_they_agree_and_open_when_mixed() {
        let es = vec![
            // a paper's data: images and labels → one dataset folder
            e("a", "image", &["image"], "/h/Downloads/rib_data/img/1.png"),
            e("b", "data", &[], "/h/Downloads/rib_data/img/1.json"),
            e("c", "code", &[], "/h/Downloads/rib_data/train.py"),
            // a mixed folder: a passport scan and a paper → opened
            e("d", "pdf", &["id-doc"], "/h/Downloads/misc/passport.pdf"),
            e("f", "pdf", &["paper"], "/h/Downloads/misc/ellrin2026.pdf"),
            // loose files
            e("g", "installer", &[], "/h/Downloads/tool.dmg"),
            e("h", "other", &[], "/h/Downloads/notes.xyz"),
            // a course
            e("i", "slides", &[], "/h/Documents/school/courses/uni/term_1/seminar/week1.pptx"),
            e("j", "pdf", &["paper"], "/h/Documents/school/courses/uni/term_1/seminar/paper.pdf"),
            // kept and already in place
            e("k", "pdf", &["paper"], "/h/Documents/LoreReader/x.pdf"),
            e("l", "pdf", &["paper"], "/h/Documents/Shelf/Research/A/Papers/y.pdf"),
            // a Chinese-named fonts folder
            e("m", "font", &[], "/h/Downloads/字型/a.ttf"),
            e("n", "other", &[], "/h/Downloads/.com.google.Chrome.x"),
        ];
        let p = plan(&es, &settings(), "now");
        let r = find(&p, "/h/Downloads/rib_data");
        assert_eq!((r.kind.as_str(), r.files, r.target.as_deref()), ("folder", 3, Some("Research/rib_data")), "a research folder is a topic of its own");
        assert_eq!(find(&p, "/h/Downloads/misc/passport.pdf").target.as_deref(), Some("Personal/IDs"));
        assert_eq!(find(&p, "/h/Downloads/misc/ellrin2026.pdf").target.as_deref(), Some("Research/?/Papers"));
        assert_eq!(find(&p, "/h/Downloads/tool.dmg").target.as_deref(), Some("Software/Installers"));
        assert_eq!(find(&p, "/h/Downloads/notes.xyz").target, None, "cannot place, never Archive by default");
        let c = find(&p, "/h/Documents/school/courses/uni/term_1/seminar");
        assert_eq!((c.files, c.target.as_deref()), (2, Some("Courses/term_1/seminar")));
        assert!(!p.rows.iter().any(|r| r.from.contains("LoreReader") || r.from.contains("Shelf")), "kept folders and the new tree are left alone");
        let f = find(&p, "/h/Downloads/字型");
        assert_eq!(f.target.as_deref(), Some("Software/字型"));
        assert!(f.flags.contains(&"need-name".to_string()));
        assert_eq!(p.rows.len(), 7);
    }

    #[test]
    fn personal_papers_by_name_and_the_pictures_beside_them() {
        let es = vec![
            e("a", "image", &["image"], "/h/Documents/info/id正面.jpeg"),
            e("b", "image", &["image"], "/h/Documents/info/存簿.jpg"),
            e("c", "pdf", &[], "/h/Documents/info/ellrin_疫苗.pdf"),
            e("p", "pdf", &["paper"], "/h/Documents/lab/rib/A survey of medical image registration.pdf"),
            e("q", "code", &[], "/h/Documents/lab/rib/code/a.py"),
            e("r", "pdf", &["id-doc"], "/h/Documents/lab/rib/scan_id.pdf"),
            e("d", "image", &["image"], "/h/Documents/info/face.jpg"),
            e("f", "other", &[], "/h/Documents/docker/a/Dockerfile"),
            e("g", "other", &[], "/h/Documents/docker/b/Dockerfile2"),
            e("h", "docx", &[], "/h/Documents/courses/uni/term_2/ta_note.docx"),
        ];
        let p = plan(&es, &settings(), "now");
        assert_eq!(find(&p, "/h/Documents/info/id正面.jpeg").target.as_deref(), Some("Personal/IDs"));
        assert_eq!(find(&p, "/h/Documents/info/存簿.jpg").target.as_deref(), Some("Personal/Finance"));
        assert_eq!(find(&p, "/h/Documents/info/ellrin_疫苗.pdf").target.as_deref(), Some("Personal/Medical"));
        assert_eq!(find(&p, "/h/Documents/lab/rib/A survey of medical image registration.pdf").target.as_deref(), Some("Research/rib"), "a paper about medicine is no medical record");
        assert_eq!(find(&p, "/h/Documents/lab/rib/code").target.as_deref(), Some("Research/rib/code"), "the path below the opened container");
        assert_eq!(find(&p, "/h/Documents/info/face.jpg").target.as_deref(), Some("Personal/IDs"), "a photo beside ID scans");
        let d = find(&p, "/h/Documents/docker");
        assert_eq!((d.files, d.target.as_deref()), (2, None), "an unknown folder stays one row");
        assert_eq!(find(&p, "/h/Documents/courses/uni/term_2").target.as_deref(), Some("Courses/term_2"));
    }

    #[test]
    fn a_copy_in_two_places_is_flagged() {
        let mut x = e("a", "pdf", &["paper"], "/h/Downloads/p.pdf");
        x.paths.push("/h/Downloads/p (1).pdf".into());
        let p = plan(&[x], &settings(), "now");
        assert!(p.rows.iter().all(|r| r.flags.contains(&"duplicate".to_string())) && p.rows.len() == 2);
    }

    #[test]
    fn a_word_in_a_file_name_places_the_file_never_its_folder() {
        let p = plan(
            &[
                e("a", "spreadsheet", &[], "/h/Downloads/data/notes/budget 1.xlsx"),
                e("b", "spreadsheet", &[], "/h/Downloads/data/notes/budget 2.xlsx"),
                e("c", "code", &[], "/h/Downloads/data/notes/run.py"),
                e("d", "document", &[], "/h/Downloads/travel report.docx"),
            ],
            &settings(),
            "now",
        );
        assert_eq!(find(&p, "/h/Downloads/data").target.as_deref(), Some("Research/data"));
        assert_eq!(find(&p, "/h/Downloads/travel report.docx").target.as_deref(), Some("School/Travel"));
    }

    #[test]
    fn course_paths_with_and_without_a_school_level() {
        let v = |s: &str| s.split('/').map(String::from).collect::<Vec<_>>();
        assert_eq!(course_of(&v("courses/uni/term_1/seminar/a.pdf")).map(|x| (x.0, x.1)), Some(("term_1".into(), Some("seminar".into()))));
        assert_eq!(course_of(&v("courses/2025-Fall/ML/a.pdf")).map(|x| (x.0, x.1)), Some(("2025-Fall".into(), Some("ML".into()))));
        assert_eq!(course_of(&v("courses/online/web/3_html/a.html")).map(|x| (x.0, x.1)), Some(("online".into(), Some("web".into()))));
        assert_eq!(course_of(&v("courses/topic/a.pdf")).map(|x| (x.0, x.1)), Some(("topic".into(), None)));
        assert!(plain("term_1_1") && !plain("資料夾") && !plain("has space"));
        assert_eq!(sanitize_folder_segment("Medical  Imaging"), "Medical_Imaging");
        assert_eq!(course_target("2025 Fall", Some("Deep Learning")), "Courses/2025_Fall/Deep_Learning");
    }

    #[test]
    fn trash_moves_to_trash_dir_and_undoes() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("Downloads");
        let trash_dir = d.path().join("Trash");
        let journal = d.path().join("journal.jsonl");
        let f1 = src.join("old_installer.dmg");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(&f1, "dmg").unwrap();
        let rows = vec![Row { from: f1.display().to_string(), kind: "file".into(), files: 1, ..Row::default() }];
        let (batch, skipped) = trash(&rows, &trash_dir, &journal, "t1");
        assert_eq!((batch.moves.len(), skipped.len()), (1, 0));
        assert!(!f1.exists() && trash_dir.join("old_installer.dmg").exists());
        let (back, left) = undo(&journal).unwrap();
        assert_eq!((back, left.len()), (1, 0));
        assert!(f1.exists() && !trash_dir.join("old_installer.dmg").exists());
    }

    #[test]
    fn bundle_folder_moves_whole_with_optional_rename_and_never_splits_personal_files() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("Documents");
        let root = d.path().join("Shelf");
        let journal = d.path().join("journal.jsonl");
        let bundle_dir = src.join("個人資料箱");
        std::fs::create_dir_all(&bundle_dir).unwrap();
        let id_scan = bundle_dir.join("ellrin_護照.jpg");
        let tax_pdf = bundle_dir.join("2025_report.pdf");
        let photo = bundle_dir.join("portrait.jpg");
        std::fs::write(&id_scan, "id").unwrap();
        std::fs::write(&tax_pdf, "pdf").unwrap();
        std::fs::write(&photo, "jpg").unwrap();

        let s = Settings {
            root: root.clone(),
            sources: vec![src.clone()],
            bundle: vec![bundle_dir.clone()],
            personal: vec![bundle_dir.clone()],
            ..Settings::default()
        };
        let es = vec![
            e("id1", "image", &["image", "id-doc"], &id_scan.display().to_string()),
            e("pdf1", "pdf", &["paper"], &tax_pdf.display().to_string()),
            e("img1", "image", &["image"], &photo.display().to_string()),
        ];
        let p = plan(&es, &s, "now");
        assert_eq!(p.rows.len(), 1, "bundle folder must emit exactly 1 row: {:#?}", p.rows);
        let mut r = p.rows[0].clone();
        assert_eq!(r.from, bundle_dir.display().to_string());
        assert_eq!(r.kind, "bundle");
        assert_eq!(r.files, 3);
        assert!(r.id.is_empty());
        assert_eq!(r.target.as_deref(), Some("Personal"));
        assert!(r.flags.contains(&"bundle".to_string()));
        assert!(r.flags.contains(&"personal".to_string()));
        assert!(r.flags.contains(&"sensitive".to_string()));
        assert!(r.flags.contains(&"need-name".to_string()));
        assert!(!certain(&r));
        assert_eq!(dest(&r, &root).as_deref(), Some(root.join("Personal/個人資料箱").as_path()));

        // A parent folder containing a bundle alongside sibling files must open instead of collapsing
        let sibling_pdf = src.join("legacy/paper.pdf");
        let nested_bundle = src.join("legacy/info");
        let nested_file = nested_bundle.join("id.pdf");
        let s_nested = Settings {
            root: root.clone(),
            sources: vec![src.clone()],
            bundle: vec![nested_bundle.clone()],
            personal: vec![nested_bundle.clone()],
            ..Settings::default()
        };
        let p_nested = plan(
            &[
                e("sib", "pdf", &["paper"], &sibling_pdf.display().to_string()),
                e("nid", "pdf", &["id-doc"], &nested_file.display().to_string()),
            ],
            &s_nested,
            "now",
        );
        assert!(p_nested.rows.iter().all(|x| x.from != src.join("legacy").display().to_string()), "container holding bundle must not collapse");
        assert!(p_nested.rows.iter().any(|x| x.from == nested_bundle.display().to_string() && x.kind == "bundle"));
        assert!(p_nested.rows.iter().any(|x| x.from == sibling_pdf.display().to_string()));

        r.rename = Some("MyDocs".into());
        assert_eq!(dest(&r, &root), Some(root.join("Personal/MyDocs")));

        let (batch, skipped) = apply(&[r], &root, &journal, "1");
        assert_eq!((batch.moves.len(), skipped.len()), (1, 0), "{skipped:?}");
        assert!(!bundle_dir.exists());
        assert!(root.join("Personal/MyDocs/ellrin_護照.jpg").exists());
        assert!(root.join("Personal/MyDocs/2025_report.pdf").exists());
        assert!(root.join("Personal/MyDocs/portrait.jpg").exists());

        let (back, left) = undo(&journal).unwrap();
        assert_eq!((back, left.len()), (1, 0));
        assert!(id_scan.exists() && tax_pdf.exists() && photo.exists());
        assert!(!root.join("Personal/MyDocs").exists());
    }

    #[test]
    fn project_documents_are_not_split_out_of_their_project_unit() {
        let es = vec![
            e("proj1", "project", &[], "/h/Downloads/cool_app"),
            e("doc1", "pdf", &["paper"], "/h/Downloads/cool_app/docs/spec.pdf"),
            e("doc2", "image", &["image"], "/h/Downloads/cool_app/assets/logo.png"),
        ];
        let p = plan(&es, &settings(), "now");
        assert_eq!(p.rows.len(), 1, "inner files must not be split out: {:#?}", p.rows);
        let r = &p.rows[0];
        assert_eq!(r.from, "/h/Downloads/cool_app");
        assert_eq!(r.kind, "project");
        assert_eq!(r.target.as_deref(), Some("Projects"));
    }

    #[test]
    fn standalone_project_routes_to_projects_root() {
        let s = settings();
        let es = vec![e("proj1", "project", &[], "/h/Downloads/ellrin_tool")];
        let p = plan(&es, &s, "now");
        assert_eq!(p.rows.len(), 1);
        let r = &p.rows[0];
        assert_eq!(r.kind, "project");
        assert_eq!(r.target.as_deref(), Some("Projects"));
        assert!(certain(r));
        assert_eq!(dest(r, &s.root), Some(s.root.join("Projects/ellrin_tool")));
    }

    #[test]
    fn auto_movable_allows_only_high_confidence_non_personal_rows() {
        let row = |kind: &str, t: Option<&str>, flags: &[&str]| Row {
            kind: kind.into(),
            target: t.map(String::from),
            flags: flags.iter().map(|f| f.to_string()).collect(),
            ..Row::default()
        };
        assert!(auto_movable(&row("file", Some("Grants/NSTC"), &[])));
        assert!(auto_movable(&row("project", Some("Projects"), &[])));
        assert!(auto_movable(&row("file", Some("Research/Medical_Imaging/Papers"), &["by-model"])));
        assert!(!auto_movable(&row("file", Some("Research/New_Topic/Papers"), &["by-model", "new-topic"])));
        assert!(!auto_movable(&row("file", Some("Research/?/Papers"), &["need-topic"])));
        assert!(!auto_movable(&row("file", Some("Grants/NSTC"), &["duplicate"])));
        assert!(!auto_movable(&row("file", Some("Career"), &["personal"])));
        assert!(!auto_movable(&row("file", Some("Personal/Finance"), &[])));
        assert!(!auto_movable(&row("file", Some("Personal/IDs"), &["sensitive"])));
        assert!(!auto_movable(&row("bundle", Some("Personal"), &["bundle"])));
        assert!(!auto_movable(&row("folder", Some("Research/Has Space"), &["by-model"])));
        assert!(!auto_movable(&row("file", Some("Courses"), &[])));
        assert!(!auto_movable(&row("file", Some("Courses"), &["by-model"])));
        assert!(!auto_movable(&row("file", Some("Archive"), &["by-model"])));
        assert!(auto_movable(&row("folder", Some("Courses/2025_Fall/ML"), &[])));
        assert!(!auto_movable(&row("file", None, &[])));
    }

    #[test]
    fn record_moves_in_catalog_updates_files_and_folders_for_move_and_undo() {
        let d = tempfile::tempdir().unwrap();
        let cat = d.path().join("catalog");
        let files_dir = cat.join("files");
        let projs_dir = cat.join("projects");
        std::fs::create_dir_all(&files_dir).unwrap();
        std::fs::create_dir_all(&projs_dir).unwrap();

        let mut f1 = lore_catalog::record::FileRecord::new("aaa111", 10, "pdf");
        f1.names = vec!["ellrin_cv.pdf".into()];
        f1.seen_at = vec![lore_catalog::record::SeenAt {
            path: "/h/Downloads/ellrin_cv.pdf".into(),
            first_seen: "2026-01-01T00:00:00Z".into(),
            last_seen: "2026-01-01T00:00:00Z".into(),
        }];
        f1.save(&files_dir).unwrap();

        let mut f2 = lore_catalog::record::FileRecord::new("bbb222", 20, "pdf");
        f2.names = vec!["inside.pdf".into()];
        f2.seen_at = vec![lore_catalog::record::SeenAt {
            path: "/h/Downloads/box/sub/inside.pdf".into(),
            first_seen: "2026-01-01T00:00:00Z".into(),
            last_seen: "2026-01-01T00:00:00Z".into(),
        }];
        f2.save(&files_dir).unwrap();

        let mut f3 = lore_catalog::record::FileRecord::new("ccc333", 30, "pdf");
        f3.names = vec!["unrelated.pdf".into()];
        f3.seen_at = vec![lore_catalog::record::SeenAt {
            path: "/h/Downloads/box2/unrelated.pdf".into(),
            first_seen: "2026-01-01T00:00:00Z".into(),
            last_seen: "2026-01-01T00:00:00Z".into(),
        }];
        f3.save(&files_dir).unwrap();

        let u = lore_catalog::project::UnitRecord {
            id: "proj-1".into(),
            kind: "project".into(),
            name: "old_proj".into(),
            markers: vec!["git".into()],
            remotes: vec![],
            root_commit: None,
            fingerprint: None,
            files: None,
            bytes: None,
            main_ext: None,
            seen_at: vec![lore_catalog::record::SeenAt {
                path: "/h/Downloads/old_proj".into(),
                first_seen: "2026-01-01T00:00:00Z".into(),
                last_seen: "2026-01-01T00:00:00Z".into(),
            }],
            times: vec![],
            extra: serde_json::Map::new(),
        };
        u.save(&projs_dir).unwrap();

        let moves = vec![
            Moved { from: "/h/Downloads/ellrin_cv.pdf".into(), to: "/h/Shelf/Career/ellrin_cv_2026.pdf".into() },
            Moved { from: "/h/Downloads/box".into(), to: "/h/Shelf/Personal/MyBox".into() },
            Moved { from: "/h/Downloads/old_proj".into(), to: "/h/Shelf/Projects/new_proj".into() },
        ];
        let n = record_moves_in_catalog(&cat, &moves, "2026-02-01T00:00:00Z");
        assert_eq!(n, 3, "should update f1, f2, and proj-1 without touching box2");

        let r1 = lore_catalog::record::FileRecord::load(&files_dir, "aaa111").unwrap();
        assert_eq!(r1.seen_at[0].path, "/h/Shelf/Career/ellrin_cv_2026.pdf");
        assert_eq!(r1.names[0], "ellrin_cv_2026.pdf");
        assert!(r1.names.contains(&"ellrin_cv.pdf".to_string()));

        let r2 = lore_catalog::record::FileRecord::load(&files_dir, "bbb222").unwrap();
        assert_eq!(r2.seen_at[0].path, "/h/Shelf/Personal/MyBox/sub/inside.pdf");

        let r3 = lore_catalog::record::FileRecord::load(&files_dir, "ccc333").unwrap();
        assert_eq!(r3.seen_at[0].path, "/h/Downloads/box2/unrelated.pdf", "prefix match must respect path boundaries");

        let ru = lore_catalog::project::UnitRecord::load(&projs_dir, "proj-1").unwrap();
        assert_eq!(ru.seen_at[0].path, "/h/Shelf/Projects/new_proj");
        assert_eq!(ru.name, "new_proj");

        // Reversed moves (undo) restore original paths and names.
        let rev: Vec<Moved> = moves.iter().map(|m| Moved { from: m.to.clone(), to: m.from.clone() }).collect();
        let n_rev = record_moves_in_catalog(&cat, &rev, "2026-02-02T00:00:00Z");
        assert_eq!(n_rev, 3);
        let r1_back = lore_catalog::record::FileRecord::load(&files_dir, "aaa111").unwrap();
        assert_eq!(r1_back.seen_at[0].path, "/h/Downloads/ellrin_cv.pdf");
        assert_eq!(r1_back.names[0], "ellrin_cv.pdf");
        let r2_back = lore_catalog::record::FileRecord::load(&files_dir, "bbb222").unwrap();
        assert_eq!(r2_back.seen_at[0].path, "/h/Downloads/box/sub/inside.pdf");
        let ru_back = lore_catalog::project::UnitRecord::load(&projs_dir, "proj-1").unwrap();
        assert_eq!(ru_back.seen_at[0].path, "/h/Downloads/old_proj");
        assert_eq!(ru_back.name, "old_proj");
    }
}
