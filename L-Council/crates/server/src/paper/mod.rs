//! Package J1: L-Paper through its routes (docs/l-council.md §3): the list of papers, reading
//! one, a rewrite by its 潤飾 (`POST /api/polish`), writing a paragraph (`PUT
//! /api/papers/{name}/sections/{file}` with `base` and `source`), and 退回 through its review
//! record. A refusal of L-Paper is shown; nothing is ever saved somewhere else instead. Package J3
//! adds a figure's picture (`GET /api/papers/{name}/figure?path=&w=`, [`LPaper::figure`]).
//!
//! Frozen: the name [`LPaper`], [`LPaper::new`], and `impl lc_core::Paper for LPaper`.

mod wire;
#[cfg(test)]
mod tests;

use async_trait::async_trait;
use lc_core::text::norm;
use lc_core::{Anchor, Error, PaperDoc, PaperSection, Preset, Proposal, ProposalState, Result, Rewrite, Topic};
use serde_json::{Value, json};
use std::sync::Arc;
use wire::{MAX_PICTURE, Wire, enc, picture_of, refused, unreadable};

/// L-Paper's address while it runs (`http://127.0.0.1:<port>`), or `None`.
pub type Base = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Starts L-Paper in the background when it is not running and gives its address once it is
/// there, or why it did not come up. Blocking (it waits for the app); the real one is
/// `lore_home::ports::ensure`.
pub type Opener = Arc<dyn Fn() -> std::result::Result<String, String> + Send + Sync>;

/// The `source` a save carries, so L-Paper's review record shows the meeting made the change.
const SOURCE: &str = "lc";
/// L-Paper's preset ids (`L-Paper/crates/server/src/polish.rs` `DICTION`, `VOICE`).
const PRESET_WORDS: &str = "diction";
const PRESET_MY_STYLE: &str = "voice";
/// Paragraphs of context on each side of the one to rewrite, and how much of each is sent
/// (L-Paper's 潤飾 reads at most 1500 characters of context).
const CONTEXT_PARAGRAPHS: usize = 2;
const CONTEXT_CHARS: usize = 350;
/// How wide a figure is asked for, in pixels. L-Paper's figure route (`GET
/// /api/papers/{name}/figure?path=&w=`) rounds a width up to a multiple of 128 and makes a PDF
/// page or a wide picture no wider than that, so 1536 stays within the 1600 a cloud model reads.
const PICTURE_WIDTH: u32 = 1536;

pub struct LPaper {
    wire: Wire,
}

impl LPaper {
    /// Tests give `lore_research::MockHttp` and a fixed address.
    pub fn new(http: Arc<dyn lore_research::Http>, base: Base) -> LPaper {
        LPaper { wire: Wire::new(http, base) }
    }

    /// The author asking for his paper never stops at 「請先打開 L-Paper」: when it is not running,
    /// `open` starts it. Not given in tests and trial servers, which start no app.
    pub fn opening(mut self, open: Opener) -> LPaper {
        self.wire.open = Some(open);
        self
    }

    /// The paper as it reads now, from `GET /api/papers/{name}`.
    async fn fetch(&self, doc: &str) -> Result<PaperDoc> {
        let v = self.wire.get(&format!("/api/papers/{}", enc(doc)), Some(doc)).await?;
        paper_of(doc, &v)
    }

    /// Write `text` as paragraph `index` of `sec` (the section as just read: it is the `base` of the
    /// save). 409 is a conflict; any other no is shown as it is.
    async fn write(&self, doc: &str, sec: &PaperSection, index: usize, text: &str) -> Result<()> {
        let mut paragraphs = sec.paragraphs.clone();
        let Some(slot) = paragraphs.get_mut(index) else { return Err(changed()) };
        *slot = text.to_string();
        let body = json!({
            "title": sec.title,
            "paragraphs": paragraphs,
            "base": { "title": sec.title, "paragraphs": sec.paragraphs },
            "source": SOURCE,
        });
        let res = self.wire.save(&format!("/api/papers/{}/sections/{}", enc(doc), enc(&sec.file)), &body).await?;
        match res.status {
            200..=299 => Ok(()),
            409 => Err(Error::Conflict("這一節在 L-Paper 裡剛被改過，什麼都沒寫入；要改寫請再問一次。".into())),
            // any other no, 404 and 5xx too, is L-Paper refusing the save: shown in its words
            _ => Err(refused(&res)),
        }
    }

    /// The review change the save of `p` made: this file and place, `before` and `after` as the
    /// proposal says. `None` when the author's tracked changes are off, when it cannot be told
    /// (L-Paper did not answer), or when the save was merged into an older change of the author
    /// (rejecting that one would undo more than this rewrite).
    async fn change_of(&self, doc: &str, p: &Proposal) -> Option<String> {
        let v = match self.wire.get(&format!("/api/papers/{}/review", enc(doc)), Some(doc)).await {
            Ok(v) => v,
            Err(e) => {
                eprintln!("L-Council: L-Paper 的審閱記錄讀不到，這項改寫沒有記下修改編號：{e}");
                return None;
            }
        };
        let same = |v: &Value, key: &str, want: &str| v.get(key).and_then(Value::as_str).is_some_and(|t| norm(t) == norm(want));
        let mut hits = v.get("changes")?.as_array()?.iter().filter(|c| {
            c.get("file").and_then(Value::as_str) == Some(p.anchor.file.as_str()) && c.get("index").and_then(Value::as_u64) == Some(p.anchor.index as u64) && same(c, "before", &p.before) && same(c, "after", &p.after)
        });
        let last = hits.next_back()?;
        last.get("id").and_then(Value::as_str).map(str::to_string)
    }
}

#[async_trait]
impl lc_core::Paper for LPaper {
    async fn figure(&self, doc: &str, file: &str) -> Result<lc_core::Picture> {
        let file = file.trim();
        if !inside_paper(file) {
            return Err(Error::Invalid(format!("圖的路徑不對：{file}")));
        }
        let path = format!("/api/papers/{}/figure?path={}&w={PICTURE_WIDTH}", enc(doc), enc(file));
        let res = self.wire.get_file(&path, MAX_PICTURE).await?;
        picture_of(res, file)
    }
    async fn list(&self) -> Result<Vec<Topic>> {
        let v = self.wire.get("/api/home/papers", None).await?;
        let cards = v.as_array().ok_or_else(unreadable)?;
        // Papers only: a Word or text document has no sections to read through these routes, and
        // a book (寫書) is not what v1 revises.
        Ok(cards
            .iter()
            .filter(|c| c.get("kind").is_none_or(Value::is_null))
            .filter_map(|c| {
                let name = c.get("name")?.as_str()?;
                let title = c.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).unwrap_or(name);
                Some(Topic { app: "pc".into(), doc: name.to_string(), title: title.to_string() })
            })
            .collect())
    }

    async fn read(&self, doc: &str) -> Result<PaperDoc> {
        self.fetch(doc).await
    }

    async fn propose(&self, r: &Rewrite) -> Result<Proposal> {
        let preset = match r.preset {
            Preset::Plain => None,
            Preset::Words => Some(PRESET_WORDS),
            Preset::MyStyle => Some(PRESET_MY_STYLE),
        };
        if preset.is_none() && r.instruction.trim().is_empty() {
            return Err(Error::Invalid("請說明要怎麼改這一段。".into()));
        }
        let paper = self.fetch(&r.doc).await?;
        let (Some(before), Some(sec)) = (paper.paragraph(&r.anchor), paper.section(&r.anchor.file)) else { return Err(changed()) };
        let body = json!({
            "doc": r.doc,
            "text": before,
            "prefix": "",
            "suffix": "",
            "context": context(sec, r.anchor.index),
            "instruction": r.instruction,
            "preset": preset,
            "scope": sec.title,
        });
        let v = self.wire.post("/api/polish", &body, Some(&r.doc)).await?;
        let (Some(id), Some(after), Some(ok)) = (v.get("id").and_then(Value::as_str).filter(|i| !i.is_empty()), v.get("after").and_then(Value::as_str), v.get("ok").and_then(Value::as_bool)) else {
            return Err(unreadable());
        };
        let problems = v.get("problems").and_then(Value::as_array).map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect()).unwrap_or_default();
        Ok(Proposal {
            id: id.to_string(),
            seat: r.seat.clone(),
            anchor: r.anchor.clone(),
            before: before.to_string(),
            after: after.to_string(),
            ok,
            problems,
            state: ProposalState::Open,
            change: None,
        })
    }

    async fn apply(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
        if p.state != ProposalState::Open {
            return Err(Error::Invalid("這項改寫已經處理過了。".into()));
        }
        if !p.ok {
            return Err(Error::Invalid("這項改寫沒過 L-Paper 的檢查，不能套用。".into()));
        }
        one_paragraph(&p.after)?;
        // the paragraph as it reads now: the proposal is written only over what it was made from
        let paper = self.fetch(doc).await?;
        let sec = section_with(&paper, &p.anchor, &p.before)?;
        self.write(doc, sec, p.anchor.index, &p.after).await?;
        // The paper is changed from here on: nothing below may turn this into an error.
        if let Err(e) = self.wire.post("/api/polish/applied", &json!({ "doc": doc, "id": p.id }), Some(doc)).await {
            eprintln!("L-Council: L-Paper 的潤飾沒有記下「已套用」：{e}");
        }
        let change = self.change_of(doc, p).await;
        Ok(Proposal { state: ProposalState::Applied, change, ..p.clone() })
    }

    async fn undo(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
        if p.state != ProposalState::Applied {
            return Err(Error::Invalid("這項改寫還沒套用，不能退回。".into()));
        }
        match &p.change {
            Some(id) => {
                let path = format!("/api/papers/{}/review/changes/{}", enc(doc), enc(id));
                self.wire.post(&path, &json!({ "action": "reject" }), Some(doc)).await?;
            }
            None => {
                let paper = self.fetch(doc).await?;
                let sec = section_with(&paper, &p.anchor, &p.after)?;
                self.write(doc, sec, p.anchor.index, &p.before).await?;
            }
        }
        Ok(Proposal { state: ProposalState::Undone, ..p.clone() })
    }
}

/// A figure's name as `\includegraphics` writes it, relative to the paper folder: not empty, no
/// absolute path, no `..`, no part that is empty or starts with `.` (so no hidden folder either).
/// What is not is never sent.
fn inside_paper(file: &str) -> bool {
    !file.is_empty() && !file.starts_with('/') && !file.contains('\\') && file.split('/').all(|part| !part.is_empty() && !part.starts_with('.'))
}

/// L-Paper writes a section paragraph by paragraph: an empty text drops the paragraph and a blank
/// line splits it in two (except inside an environment), so the places after it would move and
/// the rewrite could no longer be found or taken back. Such a rewrite is never written.
fn one_paragraph(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return Err(Error::Invalid("改寫是空的，不能套用；請再改寫一次。".into()));
    }
    if !text.contains("\\begin{") && text.trim().lines().any(|l| l.trim().is_empty()) {
        return Err(Error::Invalid("改寫分成了好幾段，不能套用；請再改寫一次。".into()));
    }
    Ok(())
}

/// The paragraph moved or was edited since the proposal was made.
fn changed() -> Error {
    Error::Conflict("這一段在 L-Paper 裡改過了，這處改寫沒有寫入；要改寫請再問一次。".into())
}

/// The section of `a` when its paragraph at `a.index` still reads `text` (white space aside);
/// otherwise it changed, and nothing may be written over it.
fn section_with<'a>(paper: &'a PaperDoc, a: &Anchor, text: &str) -> Result<&'a PaperSection> {
    let sec = paper.section(&a.file).ok_or_else(changed)?;
    match sec.paragraphs.get(a.index) {
        Some(now) if norm(now) == norm(text) => Ok(sec),
        _ => Err(changed()),
    }
}

/// The paragraphs next to `index`, nearest first kept, for L-Paper's 潤飾 to read as context.
fn context(sec: &PaperSection, index: usize) -> String {
    let near = |text: &str, from_end: bool| -> String {
        let chars: Vec<char> = text.trim().chars().collect();
        let part = if chars.len() <= CONTEXT_CHARS {
            &chars[..]
        } else if from_end {
            &chars[chars.len() - CONTEXT_CHARS..]
        } else {
            &chars[..CONTEXT_CHARS]
        };
        part.iter().collect()
    };
    let before = &sec.paragraphs[index.saturating_sub(CONTEXT_PARAGRAPHS)..index.min(sec.paragraphs.len())];
    let after = sec.paragraphs.get(index + 1..).unwrap_or_default();
    let before = before.iter().map(|t| near(t, true));
    let after = after.iter().take(CONTEXT_PARAGRAPHS).map(|t| near(t, false));
    before.chain(after).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// `GET /api/papers/{name}` reduced to what a meeting uses: the sections (`file`, `title`,
/// `paragraphs`), the `stamp`, and the title from `fields`.
fn paper_of(doc: &str, v: &Value) -> Result<PaperDoc> {
    let sections = v.get("sections").and_then(Value::as_array).ok_or_else(unreadable)?;
    let sections = sections
        .iter()
        .map(|s| {
            let file = s.get("file").and_then(Value::as_str).ok_or_else(unreadable)?;
            let paragraphs = s.get("paragraphs").and_then(Value::as_array).ok_or_else(unreadable)?;
            Ok(PaperSection {
                file: file.to_string(),
                title: s.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),
                paragraphs: paragraphs.iter().map(|p| p.as_str().map(str::to_string).ok_or_else(unreadable)).collect::<Result<_>>()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let title = v
        .get("fields")
        .and_then(Value::as_array)
        .and_then(|f| f.iter().find(|f| f.get("field").and_then(Value::as_str) == Some("title")))
        .and_then(|f| f.get("value").and_then(Value::as_str))
        .map(|t| t.trim().to_string())
        .unwrap_or_default();
    Ok(PaperDoc { name: doc.to_string(), title, sections, stamp: v.get("stamp").and_then(Value::as_str).unwrap_or_default().to_string() })
}
