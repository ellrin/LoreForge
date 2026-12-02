//! Create a project from a starter (docs/l-chron.md §6.2). A starter is a folder:
//! `starter.toml {id, title, blurb, tags, [[anchor]] {name, required}}`, `milestones.json`,
//! `series.toml`, `sources.toml`, `reminders.toml`, `layouts/<lid>/{meta.json, spec.json,
//! anchors.json, hero.svg|hero.png}`. Everything is copied with fresh ids and every reference
//! is rewritten through one exact old → new map. A starter never holds synthetic data.

use crate::layout::{BLOCKS, Param, RefKind};
use crate::store::Store;
use crate::types::*;
use crate::{Error, Result, ids};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// What the creation form gives.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct FromStarter {
    pub name: String,
    pub summary: String,
    pub description: String,
    /// Dates for the starter's anchors (by name).
    pub anchors: Vec<Anchor>,
}

#[derive(Debug, Serialize)]
pub struct Created {
    pub project: Project,
    /// old id → new id (milestones, series, sources, reminders, layouts).
    pub ids: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct StarterToml {
    id: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    anchor: Vec<AnchorDecl>,
}
#[derive(Deserialize)]
struct AnchorDecl {
    name: String,
    #[serde(default)]
    required: bool,
}
#[derive(Deserialize, Default)]
struct SeriesFile {
    #[serde(default)]
    series: Vec<SeriesDef>,
}
#[derive(Deserialize, Default)]
struct SourcesFile {
    #[serde(default)]
    source: Vec<SourceDef>,
}
#[derive(Deserialize, Default)]
struct RemindersFile {
    #[serde(default)]
    reminder: Vec<Reminder>,
}

fn head(dir: &Path) -> Result<StarterToml> {
    crate::store::read_toml(&dir.join("starter.toml"))?.ok_or_else(|| Error::NotFound(format!("範例 {}", dir.display())))
}

/// Anchor names of a starter and whether each is required (for the creation form).
pub fn anchors_of(starter_dir: &Path) -> Result<Vec<(String, bool)>> {
    Ok(head(starter_dir)?.anchor.into_iter().map(|a| (a.name, a.required)).collect())
}

/// The new id of an old one; an id the starter does not hold is a broken starter.
fn map<'a>(ids: &'a BTreeMap<String, String>, old: &str, what: &str) -> Result<&'a String> {
    ids.get(old).ok_or_else(|| Error::Invalid(format!("範例的{what}引用了不存在的編號：{old}")))
}

/// Rewrite the id-holding parameters of a block (as the block table says), nested ones too.
fn remap_params(p: &mut serde_json::Map<String, serde_json::Value>, defs: &[Param], ids: &BTreeMap<String, String>) -> Result<()> {
    for d in defs {
        match *d {
            Param::Ref(name, RefKind::Milestone | RefKind::Series, _) => {
                if let Some(v) = p.get_mut(name)
                    && let Some(old) = v.as_str()
                {
                    *v = serde_json::Value::String(map(ids, old, "版面")?.clone());
                }
            }
            Param::Object(name, inner) => {
                if let Some(serde_json::Value::Object(o)) = p.get_mut(name) {
                    remap_params(o, inner, ids)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Create a project from the starter in `starter_dir`: fresh ids for everything, `created` =
/// `today`, anchors with the dates of `form` (a `required` anchor without one is
/// `Error::Invalid` naming it; an optional one without a date is left out), `project.layout`
/// = the first copied layout. Nothing is written before everything checked. Caller holds
/// [`Store::lock`].
pub fn create_from(store: &Store, starter_dir: &Path, form: &FromStarter, today: NaiveDate) -> Result<Created> {
    use crate::store::{read_json, read_toml};
    let st = head(starter_dir)?;

    // Anchors: the starter's own first (in its order), then any other the form gives.
    let mut anchors: Vec<Anchor> = vec![];
    for decl in &st.anchor {
        match form.anchors.iter().find(|a| a.name == decl.name) {
            Some(a) => anchors.push(a.clone()),
            None if decl.required => return Err(Error::Invalid(format!("缺少必填的日期：{}", decl.name))),
            None => {}
        }
    }
    for a in &form.anchors {
        if !anchors.iter().any(|x| x.name == a.name) {
            anchors.push(a.clone());
        }
    }

    let mut milestones: Vec<Milestone> = read_json(&starter_dir.join("milestones.json"))?.unwrap_or_default();
    let mut series = read_toml::<SeriesFile>(&starter_dir.join("series.toml"))?.unwrap_or_default().series;
    let mut sources = read_toml::<SourcesFile>(&starter_dir.join("sources.toml"))?.unwrap_or_default().source;
    let mut reminders = read_toml::<RemindersFile>(&starter_dir.join("reminders.toml"))?.unwrap_or_default().reminder;

    // The one old → new map.
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    let mut fresh = |old: &str, prefix: &str| -> Result<()> {
        if ids.insert(old.to_string(), ids::new(prefix)).is_some() {
            return Err(Error::Invalid(format!("範例的編號重複：{old}")));
        }
        Ok(())
    };
    for m in &milestones {
        fresh(&m.id, ids::MILESTONE)?;
    }
    for s in &series {
        fresh(&s.id, ids::SERIES)?;
    }
    for s in &sources {
        fresh(&s.id, ids::SOURCE)?;
    }
    for r in &reminders {
        fresh(&r.id, ids::REMINDER)?;
    }
    let mut layout_dirs: Vec<std::path::PathBuf> = std::fs::read_dir(starter_dir.join("layouts"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("meta.json").is_file())
        .collect();
    layout_dirs.sort();
    let mut layouts = vec![];
    for dir in &layout_dirs {
        let meta: LayoutMeta = read_json(&dir.join("meta.json"))?.ok_or_else(|| Error::NotFound("版面".into()))?;
        fresh(&meta.id, ids::LAYOUT)?;
        layouts.push((dir.clone(), meta));
    }

    // Rewrite every reference.
    for m in &mut milestones {
        m.id = map(&ids, &m.id, "里程碑")?.clone();
        if let Some(p) = &m.parent {
            m.parent = Some(map(&ids, p, "里程碑")?.clone());
        }
        match &mut m.progress {
            Progress::Counter { series, .. } | Progress::SeriesGoal { series, .. } => *series = map(&ids, series, "里程碑進度")?.clone(),
            _ => {}
        }
        m.created = today;
        m.done_at = None;
    }
    for s in &mut series {
        s.id = map(&ids, &s.id, "數值")?.clone();
    }
    for s in &mut sources {
        s.id = map(&ids, &s.id, "來源")?.clone();
        if let Some(sid) = &s.outputs.series {
            s.outputs.series = Some(map(&ids, sid, "來源輸出")?.clone());
        }
    }
    for r in &mut reminders {
        r.id = map(&ids, &r.id, "提醒")?.clone();
        if let ReminderWhen::BeforeDeadline { milestone, .. } = &mut r.when {
            *milestone = map(&ids, milestone, "提醒")?.clone();
        }
    }
    struct Copied {
        meta: LayoutMeta,
        spec: Spec,
        anchors: Vec<HeroAnchor>,
        hero: Option<(&'static str, Vec<u8>)>,
    }
    let mut copied: Vec<Copied> = vec![];
    for (dir, mut meta) in layouts {
        let mut spec: Spec = read_json(&dir.join("spec.json"))?.ok_or_else(|| Error::NotFound(format!("版面 {}", meta.id)))?;
        for b in &mut spec.blocks {
            if let Some(def) = BLOCKS.iter().find(|d| d.kind == b.kind) {
                remap_params(&mut b.params, def.params, &ids)?;
            }
        }
        let mut hero_anchors: Vec<HeroAnchor> = read_json(&dir.join("anchors.json"))?.unwrap_or_default();
        for a in &mut hero_anchors {
            if let Some(m) = &a.milestone {
                a.milestone = Some(map(&ids, m, "主視覺錨點")?.clone());
            }
        }
        let hero = [("png", "hero.png"), ("svg", "hero.svg")].into_iter().find_map(|(ext, f)| std::fs::read(dir.join(f)).ok().map(|b| (ext, b)));
        meta.id = map(&ids, &meta.id, "版面")?.clone();
        meta.kept.clear();
        meta.rejected.clear();
        meta.error = None;
        meta.created = today.to_string();
        copied.push(Copied { meta, spec, anchors: hero_anchors, hero });
    }

    let order = store.projects()?.iter().map(|p| p.order).max().map_or(0, |o| o + 1);
    let description = if form.description.trim().is_empty() { form.summary.trim() } else { form.description.trim() };
    let project = Project {
        id: ids::new(ids::PROJECT),
        name: form.name.trim().to_string(),
        description: description.to_string(),
        tags: st.tags,
        created: today,
        archived: false,
        order,
        anchors,
        layout: copied.first().map(|c| c.meta.id.clone()),
        starter: Some(st.id),
        intake: None,
    };
    if project.name.is_empty() {
        return Err(Error::Invalid("專案要有名稱".into()));
    }

    // Everything checked: write. Milestones first, so a bad tree stops before any file exists.
    store.put_milestones(&project.id, &milestones)?;
    store.put_project(&project)?;
    store.put_series_defs(&project.id, &series)?;
    store.put_sources(&project.id, &sources)?;
    store.put_reminders(&project.id, &reminders)?;
    for c in &copied {
        store.put_layout(&project.id, &c.meta, &c.spec, &c.anchors, c.hero.as_ref().map(|(e, b)| (*e, b.as_slice())))?;
    }
    
    Ok(Created { project, ids })
}

#[cfg(test)]
mod tests;
