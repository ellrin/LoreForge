//! What lies in the middle of the table (owned by the main line). A meeting that edits a paper
//! reads it from L-Paper; a meeting without a document (討論, 研究發想) has its 議題 there. Both come
//! through the one seam [`Paper`], so the room, the desk and 會前閱讀 work the same on either: the
//! 議題 is a paper of one section ([`Topic::TALK_FILE`]) whose paragraphs are the author's own
//! lines, the seats' 文案 for it is written like a section's, and nothing in it can be rewritten.

use crate::types::*;
use crate::{Error, Paper, Result, Rewrite, Store};
use async_trait::async_trait;
use std::sync::Arc;

/// What echo and the user expert are told in a meeting without a document.
pub const NO_DOCUMENT: &str = "這場會議沒有要編輯的文件。";

/// The 議題 of a meeting without a document, as the paper the room reads: one section, a
/// paragraph for each line the author wrote. The stamp changes only when the 議題 does.
pub fn talk_doc(m: &Meeting) -> PaperDoc {
    let paragraphs: Vec<String> = m.purpose.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
    let section = PaperSection { file: Topic::TALK_FILE.into(), title: "議題".into(), paragraphs };
    let stamp = crate::text::part_stamp(&section);
    PaperDoc { name: m.id.clone(), title: m.topic.title.clone(), sections: vec![section], stamp }
}

/// [`Paper`] for every meeting: L-Paper (`inner`) for a document, the meeting's own 議題 otherwise.
pub struct Table {
    inner: Arc<dyn Paper>,
    store: Arc<dyn Store>,
}

impl Table {
    pub fn new(inner: Arc<dyn Paper>, store: Arc<dyn Store>) -> Table {
        Table { inner, store }
    }
    /// The meeting `doc` names, when it is one without a document.
    fn talk(&self, doc: &str) -> Option<Meeting> {
        if !crate::text::valid_id(doc) {
            return None;
        }
        self.store.meeting(doc).ok().filter(|m| !m.has_document() && m.topic.doc == doc)
    }
}

/// `cx` with its paper read through a [`Table`]: what a server (and a test of a meeting without
/// a document) builds its room, desk and 會前閱讀 on.
pub fn seated(mut cx: crate::Ctx) -> crate::Ctx {
    cx.paper = Arc::new(Table::new(cx.paper.clone(), cx.store.clone()));
    cx
}

#[async_trait]
impl Paper for Table {
    async fn list(&self) -> Result<Vec<Topic>> {
        self.inner.list().await
    }
    async fn read(&self, doc: &str) -> Result<PaperDoc> {
        match self.talk(doc) {
            Some(m) => Ok(talk_doc(&m)),
            None => self.inner.read(doc).await,
        }
    }
    async fn propose(&self, r: &Rewrite) -> Result<Proposal> {
        match self.talk(&r.doc) {
            Some(_) => Err(Error::Refused(NO_DOCUMENT.into())),
            None => self.inner.propose(r).await,
        }
    }
    async fn apply(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
        match self.talk(doc) {
            Some(_) => Err(Error::Refused(NO_DOCUMENT.into())),
            None => self.inner.apply(doc, p).await,
        }
    }
    async fn undo(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
        match self.talk(doc) {
            Some(_) => Err(Error::Refused(NO_DOCUMENT.into())),
            None => self.inner.undo(doc, p).await,
        }
    }
    async fn figure(&self, doc: &str, file: &str) -> Result<Picture> {
        match self.talk(doc) {
            Some(_) => Err(Error::NotFound(format!("議題裡沒有圖 {file}"))),
            None => self.inner.figure(doc, file).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fakes;
    use crate::sample;

    fn table() -> (Fakes, Table) {
        let f = Fakes::new();
        let cx = f.ctx();
        let t = Table::new(cx.paper.clone(), cx.store.clone());
        (f, t)
    }

    #[tokio::test]
    async fn a_meeting_without_a_document_reads_its_topic_as_one_section() {
        let (f, t) = table();
        let m = sample::talk();
        f.ctx().store.create(&m).unwrap();
        let doc = t.read(&m.topic.doc).await.unwrap();
        assert_eq!((doc.name.as_str(), doc.sections.len(), doc.sections[0].file.as_str(), doc.sections[0].title.as_str()), ("m0talk", 1, Topic::TALK_FILE, "議題"));
        assert_eq!(doc.sections[0].paragraphs, vec![m.purpose.clone()]);
        assert_eq!(doc.title, m.topic.title);
        // the same 議題 has the same stamp (a 文案 written for it stays current); another has another
        assert_eq!(doc.stamp, talk_doc(&m).stamp);
        let other = Meeting { purpose: "別的議題".into(), ..m.clone() };
        assert_ne!(talk_doc(&other).stamp, doc.stamp);
        // several lines are several paragraphs; blank lines are not
        let lines = Meeting { purpose: "第一行\n\n  第二行  \n".into(), ..m };
        assert_eq!(talk_doc(&lines).sections[0].paragraphs, vec!["第一行".to_string(), "第二行".to_string()]);
    }

    #[tokio::test]
    async fn nothing_is_rewritten_in_a_meeting_without_a_document() {
        let (f, t) = table();
        let m = sample::talk();
        f.ctx().store.create(&m).unwrap();
        let doc = t.read(&m.id).await.unwrap();
        let r = Rewrite { doc: m.id.clone(), anchor: doc.anchor(Topic::TALK_FILE, 0).unwrap(), instruction: "改短".into(), preset: Preset::Plain, seat: "user".into() };
        assert!(matches!(t.propose(&r).await, Err(Error::Refused(why)) if why == NO_DOCUMENT));
        assert!(matches!(t.figure(&m.id, "a.png").await, Err(Error::NotFound(_))));
        assert_eq!(*f.paper.writes.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn a_paper_still_comes_from_l_paper() {
        let (f, t) = table();
        // a meeting about a paper, and a name that is no meeting at all
        f.ctx().store.create(&sample::meeting()).unwrap();
        assert_eq!(t.read("street-trees").await.unwrap(), sample::paper());
        assert_eq!(t.list().await.unwrap(), f.ctx().paper.list().await.unwrap());
    }

    #[test]
    fn the_title_of_a_meeting_without_a_document_is_the_first_line_of_its_topic() {
        assert_eq!(Topic::talk("m1", "\n 颱風後倒樹的統計 \n第二行").title, "颱風後倒樹的統計");
        let long = "字".repeat(50);
        let t = Topic::talk("m1", &long);
        assert_eq!((t.title.chars().count(), t.title.ends_with('…'), t.app.as_str(), t.doc.as_str()), (41, true, "lc", "m1"));
        assert!(!t.is_document() && Topic { app: "pc".into(), doc: "x".into(), title: String::new() }.is_document());
    }

    #[test]
    fn the_scene_of_an_old_meeting_is_revise_and_a_meeting_file_without_the_new_fields_still_reads() {
        let old = "id = \"m1\"\npurpose = \"p\"\ncreated = \"2026-12-05T09:00:00Z\"\nseats = []\n[topic]\napp = \"pc\"\ndoc = \"street-trees\"\n";
        let m: Meeting = toml::from_str(old).unwrap();
        assert_eq!((m.scene_id(), m.scene_name(), m.contents.len(), m.has_document()), ("revise", "改論文", 0, true));
        let t = sample::talk();
        assert_eq!((t.scene_id(), t.scene_name(), t.contents.len(), t.has_document()), ("idea", "研究發想", 10, false));
        assert!(!t.seats.iter().any(|s| s.role.kind == RoleKind::Echo));
        // an unknown scene falls back by whether there is a document
        assert_eq!(Meeting { scene: "x".into(), ..t.clone() }.scene_id(), "talk");
        // and the new fields survive a round trip through the file's format
        let back: Meeting = toml::from_str(&toml::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
    }
}
