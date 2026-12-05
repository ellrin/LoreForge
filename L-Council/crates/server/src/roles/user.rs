//! Package I: 使用者專家: another way to write a paragraph, from L-Paper's 我的風格 rewrite. Nothing is
//! stored anywhere before the author agrees.
//!
//! Frozen: the name [`UserExpert`], [`UserExpert::new`], and `impl lc_core::Stylist for UserExpert`.
//!
//! This seat does not read the author's style data. L-Paper's 潤飾 already knows the author's
//! wording; the seat asks it for a rewrite with the preset 我的風格 and hands back what it made.

use async_trait::async_trait;
use lc_core::text::norm;
use lc_core::{Anchor, Error, Paper, Preset, Proposal, Result, Rewrite, Stylist};
use std::sync::Arc;

pub struct UserExpert {
    paper: Arc<dyn Paper>,
}

impl UserExpert {
    pub fn new(paper: Arc<dyn Paper>) -> UserExpert {
        UserExpert { paper }
    }
}

#[async_trait]
impl Stylist for UserExpert {
    /// One 我的風格 rewrite of the paragraph, asked of L-Paper once. The proposal is only a
    /// proposal: this seat never writes into the paper (no `apply`, no `undo`), and whatever L-Paper
    /// says against it (`Conflict`, `Refused`, `Unavailable`) is passed on unchanged.
    async fn another(&self, doc: &str, anchor: &Anchor, seat: &str) -> Result<Proposal> {
        let ask = Rewrite { doc: doc.into(), anchor: anchor.clone(), instruction: String::new(), preset: Preset::MyStyle, seat: seat.into() };
        let proposal = self.paper.propose(&ask).await?;
        if norm(&proposal.after) == norm(&proposal.before) {
            return Err(Error::Invalid("這一段已經是你慣用的寫法，不需要另一種。".into()));
        }
        Ok(proposal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lc_core::fake::DeskPaper;
    use lc_core::{sample, PaperDoc, ProposalState, Topic};
    use std::sync::Mutex;

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What L-Paper does with the next `propose`.
    enum Mode {
        /// What the sample paper does.
        Desk,
        /// A rewrite that reads the same as the paragraph (only the white space at its ends differs).
        Same,
        Refuse(&'static str),
        Offline(&'static str),
    }

    /// The sample paper in memory, writing down every call that reaches it.
    struct Recorder {
        desk: DeskPaper,
        mode: Mode,
        asked: Mutex<Vec<Rewrite>>,
        applied: Mutex<usize>,
        undone: Mutex<usize>,
    }

    impl Recorder {
        fn new(mode: Mode) -> Arc<Recorder> {
            Arc::new(Recorder { desk: DeskPaper::default(), mode, asked: Mutex::new(Vec::new()), applied: Mutex::new(0), undone: Mutex::new(0) })
        }
    }

    #[async_trait]
    impl Paper for Recorder {
        async fn figure(&self, doc: &str, file: &str) -> Result<lc_core::Picture> {
            self.desk.figure(doc, file).await
        }
        async fn list(&self) -> Result<Vec<Topic>> {
            self.desk.list().await
        }
        async fn read(&self, doc: &str) -> Result<PaperDoc> {
            self.desk.read(doc).await
        }
        async fn propose(&self, r: &Rewrite) -> Result<Proposal> {
            lock(&self.asked).push(r.clone());
            match self.mode {
                Mode::Desk => self.desk.propose(r).await,
                Mode::Same => {
                    let p = self.desk.propose(r).await?;
                    Ok(Proposal { after: format!("  {}\n", p.before), ..p })
                }
                Mode::Refuse(why) => Err(Error::Refused(why.into())),
                Mode::Offline(why) => Err(Error::Unavailable(why.into())),
            }
        }
        async fn apply(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
            *lock(&self.applied) += 1;
            self.desk.apply(doc, p).await
        }
        async fn undo(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
            *lock(&self.undone) += 1;
            self.desk.undo(doc, p).await
        }
    }

    fn anchor(paper: &Recorder) -> Anchor {
        lock(&paper.desk.doc).anchor("method.tex", 2).expect("the sample paper has it")
    }

    fn paragraph(paper: &Recorder) -> String {
        lock(&paper.desk.doc).sections.iter().find(|s| s.file == "method.tex").expect("the sample section")
            .paragraphs[2].clone()
    }

    const DOC: &str = "street-trees";

    /// The seat builds no prompt: it asks L-Paper for a rewrite. A meeting without a document has no
    /// paragraph to rewrite, and the table (what a server reads every paper through) refuses before
    /// L-Paper is asked, so no sentence of this seat can reach such a meeting.
    #[tokio::test]
    async fn a_meeting_without_a_document_has_no_other_way_to_write() {
        let f = lc_core::fake::Fakes::new();
        let cx = f.ctx();
        let m = sample::talk();
        cx.store.create(&m).unwrap();
        let anchor = lc_core::table::talk_doc(&m).anchor(Topic::TALK_FILE, 0).expect("the 議題 has a line");
        let table: Arc<dyn Paper> = Arc::new(lc_core::table::Table::new(cx.paper.clone(), cx.store.clone()));
        let err = UserExpert::new(table).another(&m.id, &anchor, "user").await.unwrap_err();
        assert!(matches!(&err, Error::Refused(why) if why == lc_core::table::NO_DOCUMENT), "{err}");
        assert_eq!(*f.paper.writes.lock().unwrap(), 0);
    }

    // ── step 1 ──────────────────────────────────────────

    #[tokio::test]
    async fn the_other_way_to_write_comes_from_my_style() {
        let paper = Recorder::new(Mode::Desk);
        let a = anchor(&paper);
        let expert = UserExpert::new(paper.clone());
        let p = expert.another(DOC, &a, "user").await.unwrap();
        // L-Paper was asked once, for the preset 我的風格, with no instruction of its own.
        let asked = lock(&paper.asked).clone();
        assert_eq!(asked, vec![Rewrite { doc: DOC.into(), anchor: a.clone(), instruction: String::new(), preset: Preset::MyStyle, seat: "user".into() }]);
        // The text is what L-Paper made, not something this seat wrote.
        let before = paragraph(&paper);
        assert_eq!(p.before, before);
        assert_eq!(p.after, format!("{before}（改寫）"));
        assert_eq!(p.anchor, a);
    }

    #[tokio::test]
    async fn the_proposal_is_open_and_carries_the_seat() {
        let paper = Recorder::new(Mode::Desk);
        let a = anchor(&paper);
        let expert = UserExpert::new(paper.clone());
        let p = expert.another(DOC, &a, "user").await.unwrap();
        assert_eq!(p.state, ProposalState::Open);
        assert_eq!(p.seat, "user");
        assert!(p.ok && p.problems.is_empty() && p.change.is_none());
        // Another seat id is carried to L-Paper and back.
        let q = expert.another(DOC, &a, "user-2").await.unwrap();
        assert_eq!(q.seat, "user-2");
        assert_eq!(lock(&paper.asked)[1].seat, "user-2");
    }

    #[tokio::test]
    async fn nothing_is_written_before_the_author_agrees() {
        let paper = Recorder::new(Mode::Desk);
        let a = anchor(&paper);
        let before_doc = lock(&paper.desk.doc).clone();
        let expert = UserExpert::new(paper.clone());
        expert.another(DOC, &a, "user").await.unwrap();
        assert_eq!(*lock(&paper.desk.writes), 0);
        assert_eq!(*lock(&paper.applied), 0);
        assert_eq!(*lock(&paper.undone), 0);
        assert_eq!(*lock(&paper.desk.doc), before_doc);
        // The paper still has the paragraph under the same anchor: nothing moved.
        assert_eq!(sample::paper().paragraph(&a), lock(&paper.desk.doc).paragraph(&a));
    }

    // ── step 2 ──────────────────────────────────────────

    #[tokio::test]
    async fn a_rewrite_that_changes_nothing_says_so() {
        let paper = Recorder::new(Mode::Same);
        let a = anchor(&paper);
        let expert = UserExpert::new(paper.clone());
        let err = expert.another(DOC, &a, "user").await.unwrap_err();
        let Error::Invalid(msg) = err else { panic!("expected Invalid, got {err:?}") };
        assert!(msg.contains("已經是你"), "{msg}");
        assert!(!msg.contains('\n'), "one line: {msg}");
        // Nothing was written, and L-Paper was asked only once (no second try).
        assert_eq!(lock(&paper.asked).len(), 1);
        assert_eq!((*lock(&paper.applied), *lock(&paper.undone), *lock(&paper.desk.writes)), (0, 0, 0));
    }

    #[tokio::test]
    async fn a_changed_paragraph_is_a_conflict() {
        let paper = Recorder::new(Mode::Desk);
        let a = anchor(&paper);
        // Somebody edits the paragraph after the anchor was taken.
        paper.desk.edit_outside("method.tex", 2, "有人在別處改了這一段。");
        let expert = UserExpert::new(paper.clone());
        let err = expert.another(DOC, &a, "user").await.unwrap_err();
        // The very error of L-Paper, not another one made here.
        let Error::Conflict(msg) = err else { panic!("expected Conflict, got {err:?}") };
        assert_eq!(msg, "這一段在別處改過了，請重新讀取");
        assert_eq!(lock(&paper.asked).len(), 1);
        assert_eq!((*lock(&paper.applied), *lock(&paper.undone), *lock(&paper.desk.writes)), (0, 0, 0));
    }

    #[tokio::test]
    async fn a_refusal_is_passed_on_unchanged() {
        let paper = Recorder::new(Mode::Refuse("L-Paper 拒絕了這個改寫"));
        let a = anchor(&paper);
        let expert = UserExpert::new(paper.clone());
        let err = expert.another(DOC, &a, "user").await.unwrap_err();
        let Error::Refused(msg) = err else { panic!("expected Refused, got {err:?}") };
        assert_eq!(msg, "L-Paper 拒絕了這個改寫");
        // Nothing else was tried: one ask, no write anywhere.
        assert_eq!(lock(&paper.asked).len(), 1);
        assert_eq!((*lock(&paper.applied), *lock(&paper.undone), *lock(&paper.desk.writes)), (0, 0, 0));
    }

    #[tokio::test]
    async fn l_paper_not_running_is_passed_on_unchanged() {
        let paper = Recorder::new(Mode::Offline("L-Paper 沒有開，請先打開 L-Paper"));
        let a = anchor(&paper);
        let expert = UserExpert::new(paper.clone());
        let err = expert.another(DOC, &a, "user").await.unwrap_err();
        let Error::Unavailable(msg) = err else { panic!("expected Unavailable, got {err:?}") };
        assert_eq!(msg, "L-Paper 沒有開，請先打開 L-Paper");
        assert_eq!(lock(&paper.asked).len(), 1);
        assert_eq!((*lock(&paper.applied), *lock(&paper.undone), *lock(&paper.desk.writes)), (0, 0, 0));
    }
}
