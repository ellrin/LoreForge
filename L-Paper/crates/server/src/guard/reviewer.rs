//! Accept a reviewer's paragraph-specific observations in the existing audit
//! list. This does not change prose. A revision is a separate explicit action.
use pc_core::draft::session::{DraftSection, Finding};

pub(crate) fn append(
    audit: &mut Vec<Finding>,
    drafts: &[DraftSection],
    comments: Vec<Finding>,
) -> Result<(), String> {
    let mut extra = Vec::new();
    for mut note in comments {
        let Some(p) = drafts
            .iter()
            .flat_map(|s| &s.paras)
            .find(|p| p.para == note.para)
        else {
            return Err("找不到對應段落，請重新載入".into());
        };
        if note.para.trim().is_empty()
            || note.quote.trim().is_empty()
            || !p.text.contains(&note.quote)
        {
            return Err("引用文字與目前草稿不同，請重新確認".into());
        }
        if note.why.trim().is_empty()
            || !matches!(
                note.kind.as_str(),
                "contradiction"
                    | "overclaim"
                    | "generic"
                    | "missing-number"
                    | "repeat"
                    | "buried-origin"
                    | "missing-why"
                    | "citation"
                    | "other"
            )
        {
            return Err("審稿意見需要類別及具體理由".into());
        }
        if audit.iter().chain(&extra).any(|x| {
            x.para == note.para && x.kind == note.kind && x.quote == note.quote && x.why == note.why
        }) {
            continue;
        }
        let mut n = audit.len() + extra.len() + 1;
        while audit
            .iter()
            .chain(&extra)
            .any(|x| x.id == format!("review-{n}"))
        {
            n += 1;
        }
        note.id = format!("review-{n}");
        note.resolved = false;
        extra.push(note);
    }
    audit.extend(extra);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::draft::session::DraftPara;

    #[test]
    fn comments_are_anchored_atomic_and_idempotent() {
        let p = DraftPara {
            para: "p1".into(),
            text: "The second comparison.".into(),
            ..Default::default()
        };
        let drafts = [DraftSection {
            paras: vec![p],
            ..Default::default()
        }];
        let mut log = vec![];
        let a = Finding {
            id: "bad".into(),
            kind: "other".into(),
            para: "p1".into(),
            quote: "second".into(),
            why: "explain".into(),
            ask: String::new(),
            resolved: true,
        };
        let mut stale = a.clone();
        stale.quote = "first".into();
        assert!(append(&mut log, &drafts, vec![a.clone(), stale]).is_err());
        assert!(log.is_empty());
        append(&mut log, &drafts, vec![a.clone(), a.clone()]).unwrap();
        append(&mut log, &drafts, vec![a]).unwrap();
        assert_eq!(log.len(), 1);
        assert!(!log[0].resolved);
        assert_ne!(log[0].id, "bad");
    }
}
