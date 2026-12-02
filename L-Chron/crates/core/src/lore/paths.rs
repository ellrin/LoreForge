//! Where the other apps keep their data, resolved once (lore-home). A missing app is `None`
//! and that capability answers `None`.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// lore-know's hub: its folder and the app folders its categories read.
#[derive(Clone, Debug)]
pub struct HubSpec {
    pub dir: PathBuf,
    pub app_dirs: BTreeMap<String, PathBuf>,
    pub flow_dirs: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct LorePaths {
    /// kb-core's sqlite index file (opened read-only; may not exist).
    pub brain_index: Option<PathBuf>,
    /// Whose learning state counts.
    pub member: String,
    /// Every L-Brain space's `tags.json` (synonym labels).
    pub brain_tags: Vec<PathBuf>,
    pub reader: Option<lore_learn::reader::Reader>,
    /// lore-catalog folder (has `files/`).
    pub catalog: Option<PathBuf>,
    pub hub: Option<HubSpec>,
}

/// Private folder names whose data the hub's categories read (as L-Brain mounts them).
const APP_FOLDERS: [&str; 4] = ["PaperComposer", "SlideComposer", "LoreReader", "KnowledgeBase"];

impl LorePaths {
    /// Nothing found anywhere.
    pub fn none() -> LorePaths {
        LorePaths { member: "me".into(), ..Default::default() }
    }

    /// `catalog` is the catalog folder the caller wants (normally
    /// `lore_catalog::store::default_catalog_dir()`); it counts only when it has `files/`.
    pub fn resolve(home: Option<&lore_home::Home>, catalog: Option<PathBuf>) -> LorePaths {
        let mut p = LorePaths::none();
        p.catalog = catalog.filter(|d| d.join("files").is_dir());
        let Some(home) = home else { return p };
        p.member = lore_learn::terms::member(home);
        p.brain_index = std::env::var_os("KB_INDEX").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| home.app_dir("KnowledgeBase").map(|d| d.join("index.sqlite")));
        p.brain_tags = lore_learn::terms::space_dirs(home).into_iter().map(|d| d.join("tags.json")).collect();
        p.reader = lore_learn::reader::Reader::discover(home).filter(|r| r.papers.is_dir());
        let personal = home.app_dir("KnowledgeBase").is_some_and(|d| d.is_dir());
        if let Some(dir) = lore_know::reader::hub_dir(home).filter(|d| personal && d.is_dir()) {
            let mut app_dirs = BTreeMap::new();
            for n in APP_FOLDERS {
                if let Some(d) = home.app_dir(n).filter(|d| d.is_dir()) {
                    app_dirs.insert(n.to_string(), d);
                }
            }
            if let Some(d) = home.shared_dir().filter(|d| d.is_dir()) {
                app_dirs.insert("shared".to_string(), d);
            }
            let flow_dirs = [home.shared_dir(), home.app_dir("SlideComposer")].into_iter().flatten().map(|d| d.join("flow")).filter(|d| d.is_dir()).collect();
            p.hub = Some(HubSpec { dir, app_dirs, flow_dirs });
        }
        p
    }
}
