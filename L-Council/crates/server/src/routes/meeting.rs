//! Package B3: the routes of a meeting (docs/l-council.md §5.3). A handler checks its input and
//! calls [`lc_core::Room`] (`s.room`); the work itself happens behind that trait.
//!
//! Frozen: the handler names below (the route table in `lib.rs` names them) and the JSON of each
//! route as written in its comment.

use crate::Shared;
use crate::api::{ApiError, Body, Res};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use lc_core::{Cloud, Decision, MeetingLine, MeetingView, ParkedAction, text};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A meeting id must be a folder name before anything is done with it.
fn meeting_id(id: &str) -> Res<()> {
    if text::valid_id(id) { Ok(()) } else { Err(ApiError::bad("會議的編號不對")) }
}

fn seat_id(id: &str) -> Res<()> {
    if text::valid_id(id) { Ok(()) } else { Err(ApiError::bad("座位的編號不對")) }
}

/// What every action answers: accepted, the work goes on in the background.
type Accepted = Res<(StatusCode, Json<Value>)>;

fn accepted() -> Accepted {
    Ok((StatusCode::ACCEPTED, Json(json!({}))))
}

#[derive(Serialize)]
pub struct Meetings {
    meetings: Vec<MeetingLine>,
}

/// `GET /api/meetings` → `{"meetings": [MeetingLine]}`, newest first (from `s.cx.store`).
pub async fn list(State(s): State<Shared>) -> Res<Json<Meetings>> {
    let mut all = s.cx.store.meetings()?;
    // The store's order is its own business; "newest" is the time written in the meeting
    // (RFC 3339 in UTC sorts as text). The sort is stable: equal times keep the store's order.
    all.sort_by(|a, b| b.created.cmp(&a.created));
    let meetings = all.into_iter().map(|m| MeetingLine { seats: m.seats.len(), scene: m.scene_id().to_string(), contents: m.contents.len(), id: m.id, topic: m.topic, purpose: m.purpose, created: m.created }).collect();
    Ok(Json(Meetings { meetings }))
}

/// `GET /api/meetings/{id}` → `MeetingView`.
pub async fn view(State(s): State<Shared>, Path(id): Path<String>) -> Res<Json<MeetingView>> {
    meeting_id(&id)?;
    Ok(Json(s.room.view(&id).await?))
}

#[derive(Deserialize)]
pub struct Say {
    text: String,
    to: Option<String>,
}

/// `POST /api/meetings/{id}/say` `{"text": "…", "to": "expert-1"?}` → 202 `{}`. Empty text is 400.
pub async fn say(State(s): State<Shared>, Path(id): Path<String>, Body(b): Body<Say>) -> Accepted {
    meeting_id(&id)?;
    if let Some(to) = &b.to {
        seat_id(to)?;
    }
    let said = b.text.trim();
    if said.is_empty() {
        return Err(ApiError::bad("先寫一句話再送出"));
    }
    s.room.say(&id, said, b.to.as_deref()).await?;
    accepted()
}

/// `POST /api/meetings/{id}/hands/{seat}` → 202 `{}`: the author points at a seat.
pub async fn pick(State(s): State<Shared>, Path((id, seat)): Path<(String, String)>) -> Accepted {
    meeting_id(&id)?;
    seat_id(&seat)?;
    s.room.pick(&id, &seat).await?;
    accepted()
}

/// `POST /api/meetings/{id}/interrupt` → 202 `{}`: the author began to talk or type.
pub async fn interrupt(State(s): State<Shared>, Path(id): Path<String>) -> Accepted {
    meeting_id(&id)?;
    s.room.interrupt(&id).await?;
    accepted()
}

#[derive(Serialize)]
pub struct Outline {
    title: String,
    sections: Vec<OutlineSection>,
}

#[derive(Serialize)]
pub struct OutlineSection {
    file: String,
    title: String,
    /// The blocks of the section in the paper's order; the place in this list is the index a
    /// view counts in.
    blocks: Vec<OutlineBlock>,
}

#[derive(Serialize)]
pub struct OutlineBlock {
    /// The block as it is written.
    text: String,
    #[serde(flatten)]
    what: lc_core::Block,
    /// Where the page gets a figure's picture (`GET …/figure?file=…`); only on a figure with a file.
    #[serde(skip_serializing_if = "Option::is_none")]
    picture: Option<String>,
}

/// One URL query value: everything but letters, digits and `-_.~/` is `%XX`.
fn query_value(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// `GET /api/meetings/{id}/paper` → `{"title", "sections": [{"file", "title", "blocks": [{"text",
/// "kind": "text" | "figure" | "table" | "equation", "caption", "label", "image"?, "picture"?}]}]}`:
/// the meeting's paper as L-Paper has it now, whole. The projection shows it and the author
/// scrolls through it (`POST …/view`).
pub async fn paper(State(s): State<Shared>, Path(id): Path<String>) -> Res<Json<Outline>> {
    meeting_id(&id)?;
    let m = s.cx.store.meeting(&id)?;
    let doc = s.cx.paper.read(&m.topic.doc).await?;
    let block = |p: String| {
        let what = text::block(&p);
        let picture = what.image.as_ref().map(|f| format!("/api/meetings/{id}/figure?file={}", query_value(f)));
        OutlineBlock { text: p, what, picture }
    };
    let sections = doc.sections.into_iter().map(|x| OutlineSection { blocks: x.paragraphs.into_iter().map(block).collect(), file: x.file, title: x.title }).collect();
    Ok(Json(Outline { title: if doc.title.is_empty() { doc.name } else { doc.title }, sections }))
}

#[derive(Deserialize)]
pub struct FigureAt {
    #[serde(default)]
    file: String,
}

/// `GET /api/meetings/{id}/figure?file=figures/x.pdf` → the figure's picture (its own media type).
pub async fn figure(State(s): State<Shared>, Path(id): Path<String>, axum::extract::Query(q): axum::extract::Query<FigureAt>) -> Res<axum::response::Response> {
    meeting_id(&id)?;
    let file = q.file.trim();
    if file.is_empty() || file.starts_with('/') || file.split('/').any(|part| part.is_empty() || part.starts_with('.')) {
        return Err(ApiError::bad("圖的檔名不對"));
    }
    let m = s.cx.store.meeting(&id)?;
    let pic = s.cx.paper.figure(&m.topic.doc, file).await?;
    Ok(([(header::CONTENT_TYPE, pic.mime), (header::CACHE_CONTROL, "no-cache".to_string())], pic.bytes).into_response())
}

/// `POST /api/meetings/{id}/view` `{"file": "method.tex", "first": 2, "last": 4, "current": 3}` →
/// 202 `{}`: the author scrolled the projected paper to these blocks (0-based places in the
/// section, `first <= current <= last`). The page sends it when the scrolling has stopped.
pub async fn look(State(s): State<Shared>, Path(id): Path<String>, Body(v): Body<lc_core::View>) -> Accepted {
    meeting_id(&id)?;
    if v.file.trim().is_empty() || !v.valid() {
        return Err(ApiError::bad("看到的範圍不對"));
    }
    s.room.look(&id, v).await?;
    accepted()
}

#[derive(Deserialize)]
pub struct Ask {
    question: String,
}

/// `POST /api/meetings/{id}/search` `{"question": "…"}` → 202 `{}`.
pub async fn search(State(s): State<Shared>, Path(id): Path<String>, Body(b): Body<Ask>) -> Accepted {
    meeting_id(&id)?;
    let question = b.question.trim();
    if question.is_empty() {
        return Err(ApiError::bad("先寫下要問的問題"));
    }
    s.room.search(&id, question).await?;
    accepted()
}

#[derive(Deserialize)]
pub struct Decide {
    action: Decision,
}

/// `POST /api/meetings/{id}/proposals/{pid}` `{"action": "agree" | "reject" | "undo"}` → 202 `{}`.
pub async fn proposal(State(s): State<Shared>, Path((id, pid)): Path<(String, String)>, Body(b): Body<Decide>) -> Accepted {
    meeting_id(&id)?;
    s.room.proposal(&id, &pid, b.action).await?;
    accepted()
}

#[derive(Deserialize)]
pub struct Handle {
    action: ParkedAction,
}

/// `POST /api/meetings/{id}/parked/{term}` `{"action": "draft" | "save" | "drop"}` → 202 `{}`.
pub async fn parked(State(s): State<Shared>, Path((id, term)): Path<(String, String)>, Body(b): Body<Handle>) -> Accepted {
    meeting_id(&id)?;
    // `Path` has already taken the percent-encoding off.
    let term = term.trim();
    if term.is_empty() {
        return Err(ApiError::bad("要指出是哪個名詞"));
    }
    s.room.parked(&id, term, b.action).await?;
    accepted()
}

/// `GET /api/meetings/{id}/minutes.md` → `text/markdown; charset=utf-8`
/// ([`lc_core::export::markdown`] of the meeting's view), offered as a download.
pub async fn minutes_md(State(s): State<Shared>, Path(id): Path<String>) -> Res<impl IntoResponse> {
    meeting_id(&id)?;
    let view = s.room.view(&id).await?;
    let md = lc_core::export::markdown(&view);
    // `id` is a valid folder name: nothing in it needs quoting.
    Ok(([(header::CONTENT_TYPE, "text/markdown; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"minutes-{id}.md\""))], md))
}

/// `PUT /api/meetings/{id}/seats/{seat}/cloud` `{"model": "…", "effort": "…"}` → 200 `{}`:
/// switch a seat's cloud model mid-meeting.
pub async fn seat_cloud(State(s): State<Shared>, Path((id, seat)): Path<(String, String)>, Body(cloud): Body<Cloud>) -> Res<Json<Value>> {
    meeting_id(&id)?;
    seat_id(&seat)?;
    s.room.set_seat_cloud(&id, &seat, cloud).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct ShareIn {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub confirm: bool,
}

/// Local sensitive-content heuristics run before any user-selected file or note is sent to cloud
/// seats. Never blocks permanently: returns warnings for the author's explicit confirmation dialog.
fn security_warnings(kind: &str, filename: Option<&str>, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(name) = filename
        && lore_catalog::category::secret_name(kind, name)
    {
        out.push(format!("檔名「{name}」符合敏感檔案規則（可能是證件、金鑰或機密文件）。"));
    }
    let has_tw_id = text.as_bytes().windows(10).any(|w| {
        w[0].is_ascii_uppercase()
            && matches!(w[1], b'1' | b'2' | b'8' | b'9')
            && w[2..].iter().all(|b| b.is_ascii_digit())
    });
    if has_tw_id {
        out.push("內容偵測到疑似身分證字號或居留證號格式。".into());
    }
    if text.contains("-----BEGIN ") || text.contains("sk-ant-") || text.contains("AIza") {
        out.push("內容偵測到疑似私鑰或 API 金鑰片段。".into());
    }
    out
}

/// `POST /api/meetings/{id}/share` `{"path"?: "…", "title"?: "…", "text"?: "…", "confirm"?: bool}`
/// → when `confirm: false` (for files, or text with security warnings), returns a local preview
/// and warnings without touching the meeting or cloud seats:
///   `{"needs_confirm": true, "title", "preview", "chars", "pages", "warnings", "content"?}`
/// → when `confirm: true`, shares the material into `meeting.contents` (if a file) and every
///   ghost seat's RAG buffer, triggering an immediate brief refresh:
///   `{"ok": true, "content"?}`
pub async fn share(State(s): State<Shared>, Path(id): Path<String>, Body(b): Body<ShareIn>) -> Res<Json<Value>> {
    meeting_id(&id)?;
    if let Some(path_str) = b.path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        let path_owned = path_str.to_string();
        let cache = s.cache.clone();
        let (content, full_text) = tokio::task::spawn_blocking(move || {
            let p = std::path::Path::new(&path_owned);
            let c = crate::contents::add(&cache, p);
            let t = crate::contents::text(&cache, &c);
            (c, t)
        })
        .await
        .map_err(|e| ApiError::internal(format!("讀檔出了問題：{e}")))?;
        let full_text = full_text.map_err(ApiError::bad)?;
        let fname = std::path::Path::new(path_str).file_name().and_then(|n| n.to_str());
        let warnings = security_warnings(&content.kind, fname, &full_text);
        if !b.confirm {
            let preview: String = full_text.trim().chars().take(280).collect();
            return Ok(Json(json!({
                "needs_confirm": true,
                "title": content.title,
                "preview": preview,
                "chars": content.chars,
                "pages": content.pages,
                "warnings": warnings,
                "content": content,
            })));
        }
        s.room.share(&id, &content.title, &full_text, Some(content.clone())).await?;
        return Ok(Json(json!({ "ok": true, "content": content })));
    }
    let text = b.text.trim();
    if text.is_empty() {
        return Err(ApiError::bad("沒有可以分享的內容。"));
    }
    let title = if b.title.trim().is_empty() { "Echo 分享".to_string() } else { b.title.trim().to_string() };
    let warnings = security_warnings("", None, text);
    if !b.confirm && !warnings.is_empty() {
        let preview: String = text.chars().take(280).collect();
        return Ok(Json(json!({
            "needs_confirm": true,
            "title": title,
            "preview": preview,
            "chars": text.chars().count(),
            "pages": 0,
            "warnings": warnings,
        })));
    }
    s.room.share(&id, &title, text, None).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Serialize)]
pub struct RefItem {
    pub key: String,
    pub title: String,
    pub url: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doi: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pmid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arxiv: Option<String>,
    pub asked_by: String,
    pub question: String,
    pub summary: String,
}

fn ref_host(url: &str) -> String {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    rest.split('/').next().unwrap_or("").to_string()
}

fn extract_pmid(url: &str) -> Option<String> {
    let low = url.to_ascii_lowercase();
    let i = low.find("pubmed.ncbi.nlm.nih.gov/")?;
    let rest = &url[i + "pubmed.ncbi.nlm.nih.gov/".len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!digits.is_empty()).then_some(digits)
}

fn extract_doi(url: &str) -> Option<String> {
    let low = url.to_ascii_lowercase();
    let i = low.find("doi.org/")?;
    let rest = url[i + "doi.org/".len()..].trim_matches('/');
    (!rest.is_empty()).then(|| rest.to_string())
}

fn extract_arxiv(url: &str) -> Option<String> {
    let low = url.to_ascii_lowercase();
    let i = low.find("arxiv.org/")?;
    let rest = &url[i + "arxiv.org/".len()..];
    let id = rest.strip_prefix("abs/").or_else(|| rest.strip_prefix("pdf/"))?.trim_end_matches(".pdf").trim_matches('/');
    (!id.is_empty()).then(|| id.to_string())
}

fn collect_references(s: &Shared, id: &str) -> Res<Vec<RefItem>> {
    let meeting = s.cx.store.meeting(id)?;
    let queries = s.cx.store.queries(id)?;
    let mut out: Vec<RefItem> = Vec::new();
    for q in queries {
        let asked_by = if q.seat == lc_core::AUTHOR { "作者".to_string() } else { meeting.name_of(&q.seat) };
        let summary: String = q.answer.trim().chars().take(160).collect();
        for src in q.sources {
            let url = src.url.trim().to_string();
            if url.is_empty() || out.iter().any(|x| x.url == url) {
                continue;
            }
            let raw_title = src.title.trim();
            let (source, title) = if let Some(rest) = raw_title.strip_prefix('[')
                && let Some((tag, t)) = rest.split_once(']')
            {
                (tag.trim().to_string(), t.trim().to_string())
            } else {
                let host = ref_host(&url);
                let tag = if host.contains("pubmed") {
                    "PubMed".into()
                } else if host.contains("arxiv") {
                    "arXiv".into()
                } else if host.contains("doi.org") {
                    "DOI".into()
                } else {
                    host
                };
                (tag, if raw_title.is_empty() { url.clone() } else { raw_title.to_string() })
            };
            let key = format!("ref{}", out.len() + 1);
            out.push(RefItem {
                key,
                title,
                doi: extract_doi(&url),
                pmid: extract_pmid(&url),
                arxiv: extract_arxiv(&url),
                url,
                source,
                asked_by: asked_by.clone(),
                question: q.question.clone(),
                summary: summary.clone(),
            });
        }
    }
    Ok(out)
}

fn bib_escape(s: &str) -> String {
    s.replace('{', "\\{").replace('}', "\\}").replace('\n', " ")
}

fn to_bibtex(items: &[RefItem]) -> String {
    let mut out = String::new();
    for it in items {
        let kind = if it.doi.is_some() || it.pmid.is_some() { "article" } else { "misc" };
        let key = it
            .pmid
            .as_ref()
            .map(|p| format!("pmid{p}"))
            .or_else(|| it.arxiv.as_ref().map(|a| format!("arxiv{}", a.replace(['.', '/'], "_"))))
            .unwrap_or_else(|| it.key.clone());
        out.push_str(&format!("@{kind}{{{key},\n"));
        out.push_str(&format!("  title = {{{}}},\n", bib_escape(&it.title)));
        out.push_str(&format!("  url = {{{}}},\n", it.url));
        if let Some(d) = &it.doi {
            out.push_str(&format!("  doi = {{{d}}},\n"));
        }
        if let Some(p) = &it.pmid {
            out.push_str(&format!("  pmid = {{{p}}},\n"));
        }
        if let Some(a) = &it.arxiv {
            out.push_str(&format!("  eprint = {{{a}}},\n  archivePrefix = {{arXiv}},\n"));
        }
        if !it.summary.is_empty() {
            out.push_str(&format!("  note = {{{}}},\n", bib_escape(&it.summary)));
        }
        out.push_str("}\n\n");
    }
    out
}

/// `GET /api/meetings/{id}/references` → `{"references": [RefItem], "bibtex": "…"}`:
/// deduplicated papers/sources gathered during this meeting, ready for Zotero import.
pub async fn references(State(s): State<Shared>, Path(id): Path<String>) -> Res<Json<Value>> {
    meeting_id(&id)?;
    let refs = collect_references(&s, &id)?;
    let bibtex = to_bibtex(&refs);
    Ok(Json(json!({ "references": refs, "bibtex": bibtex })))
}

/// `GET /api/meetings/{id}/references.bib` → Zotero-ready BibTeX download.
pub async fn references_bib(State(s): State<Shared>, Path(id): Path<String>) -> Res<impl IntoResponse> {
    meeting_id(&id)?;
    let refs = collect_references(&s, &id)?;
    let bib = to_bibtex(&refs);
    Ok(([(header::CONTENT_TYPE, "application/x-bibtex; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"references-{id}.bib\""))], bib))
}

/// `DELETE /api/meetings/{id}` → 200 `{"ok": true}`: permanently deletes a meeting.
pub async fn remove(State(s): State<Shared>, Path(id): Path<String>) -> Res<Json<Value>> {
    meeting_id(&id)?;
    s.room.delete(&id).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SeatPictureIn {
    data_url: String,
}

fn decode_base64(input: &str) -> Result<Vec<u8>, ApiError> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(ApiError::bad("圖片資料格式不正確。")),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn seat_avatar_dir(s: &Shared, id: &str, seat: &str) -> std::path::PathBuf {
    s.data.join("meetings").join(id).join("seats").join(seat)
}

fn find_seat_avatar(s: &Shared, id: &str, seat: &str) -> Option<(std::path::PathBuf, &'static str)> {
    let dir = seat_avatar_dir(s, id, seat);
    for (ext, mime) in [("png", "image/png"), ("webp", "image/webp"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg")] {
        let p = dir.join(format!("avatar.{ext}"));
        if p.is_file() {
            return Some((p, mime));
        }
    }
    None
}

/// `GET /api/meetings/{id}/seats/{seat}/picture` → custom per-seat avatar image, falling back to
/// the role's default picture (or L-Echo's avatar for `echo`).
pub async fn seat_picture_get(State(s): State<Shared>, Path((id, seat)): Path<(String, String)>) -> Res<axum::response::Response> {
    meeting_id(&id)?;
    seat_id(&seat)?;
    if let Some((path, mime)) = find_seat_avatar(&s, &id, &seat) {
        let bytes = tokio::fs::read(&path).await.map_err(|e| ApiError::internal(format!("讀不到頭像：{e}")))?;
        return Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache")], bytes).into_response());
    }
    let role_id = s
        .cx
        .store
        .meeting(&id)
        .ok()
        .and_then(|m| m.seat(&seat).map(|x| x.role.id.clone()))
        .unwrap_or_else(|| seat.clone());
    crate::routes::setup::picture(State(s), Path(role_id)).await
}

/// `POST /api/meetings/{id}/seats/{seat}/picture` `{"data_url": "data:image/png;base64,…"}` → 200 `{"ok": true}`:
/// saves a custom avatar image for one seat (max 5 MB, PNG / JPEG / WebP).
pub async fn seat_picture_put(State(s): State<Shared>, Path((id, seat)): Path<(String, String)>, Body(b): Body<SeatPictureIn>) -> Res<Json<Value>> {
    meeting_id(&id)?;
    seat_id(&seat)?;
    let _ = s.cx.store.meeting(&id)?;
    let Some((meta, payload)) = b.data_url.trim().split_once(',') else {
        return Err(ApiError::bad("請上傳 PNG、JPG 或 WebP 圖片。"));
    };
    let ext = if meta.starts_with("data:image/png") {
        "png"
    } else if meta.starts_with("data:image/jpeg") || meta.starts_with("data:image/jpg") {
        "jpg"
    } else if meta.starts_with("data:image/webp") {
        "webp"
    } else {
        return Err(ApiError::bad("目前僅支援 PNG、JPG 或 WebP 圖片。"));
    };
    let bytes = decode_base64(payload)?;
    if bytes.is_empty() || bytes.len() > 5 * 1024 * 1024 {
        return Err(ApiError::bad("圖片大小需小於 5 MB。"));
    }
    let dir = seat_avatar_dir(&s, &id, &seat);
    std::fs::create_dir_all(&dir).map_err(|e| ApiError::internal(format!("建立頭像資料夾失敗：{e}")))?;
    for old in ["png", "jpg", "jpeg", "webp"] {
        let p = dir.join(format!("avatar.{old}"));
        if p.exists() {
            let _ = std::fs::remove_file(p);
        }
    }
    lore_jobs::write_atomic(&dir.join(format!("avatar.{ext}")), &bytes).map_err(|e| ApiError::internal(format!("寫入頭像失敗：{e}")))?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{Kit, call};
    use axum::body::Body as HttpBody;
    use axum::http::Request;
    use lc_core::{Meeting, Store, sample};
    use tower::ServiceExt;

    const M: &str = "m0sample";

    fn calls(kit: &Kit) -> Vec<String> {
        kit.fakes.room.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn meeting(id: &str, created: &str) -> Meeting {
        Meeting { id: id.into(), created: created.into(), ..sample::meeting() }
    }

    #[tokio::test]
    async fn the_list_is_newest_first() {
        let kit = Kit::new();
        // stored in an order that is neither oldest nor newest first
        kit.fakes.store.create(&meeting("mnewest", "2026-12-06T08:00:00Z")).expect("create");
        kit.fakes.store.create(&meeting("moldest", "2026-12-04T08:00:00Z")).expect("create");
        let (status, body) = call(&kit.app(), "GET", "/api/meetings", None).await;
        assert_eq!(status, StatusCode::OK);
        let lines = body["meetings"].as_array().expect("meetings");
        let order: Vec<&str> = lines.iter().map(|l| l["id"].as_str().unwrap_or("")).collect();
        assert_eq!(order, ["mnewest", "m0sample", "moldest"]);
        let want = sample::meeting();
        let first: MeetingLine = serde_json::from_value(lines[1].clone()).expect("a MeetingLine");
        assert_eq!((first.id.as_str(), &first.topic, first.purpose.as_str(), first.created.as_str(), first.seats), (M, &want.topic, want.purpose.as_str(), want.created.as_str(), want.seats.len()));
        // nothing but the line's own fields
        assert_eq!(lines[1].as_object().map(|o| o.len()), Some(7));
        // a meeting made before there were situations is one that revises a paper, with no files
        assert_eq!((first.scene.as_str(), first.contents), ("revise", 0));
        // no meeting at all is an empty list, not an error
        let (status, body) = call(&Kit::with(lc_core::fake::Fakes::new(), crate::llm::Models::scripted(&[])).app(), "GET", "/api/meetings", None).await;
        assert_eq!((status, body), (StatusCode::OK, json!({ "meetings": [] })));
    }

    #[tokio::test]
    async fn the_view_is_the_room_s_view() {
        let kit = Kit::new();
        let (status, body) = call(&kit.app(), "GET", "/api/meetings/m0sample", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, serde_json::to_value(sample::view()).expect("json"));
        assert_eq!(calls(&kit), ["view m0sample"]);
    }

    #[tokio::test]
    async fn the_paper_comes_whole_with_what_each_block_is() {
        let kit = Kit::new();
        let (status, body) = call(&kit.app(), "GET", "/api/meetings/m0sample/paper", None).await;
        assert_eq!(status, StatusCode::OK);
        let want = sample::paper();
        assert_eq!(body["title"].as_str(), Some(want.title.as_str()));
        let sections = body["sections"].as_array().expect("sections");
        assert_eq!(sections.len(), want.sections.len());
        for (got, sec) in sections.iter().zip(&want.sections) {
            assert_eq!((got["file"].as_str(), got["title"].as_str()), (Some(sec.file.as_str()), Some(sec.title.as_str())));
            let blocks = got["blocks"].as_array().expect("blocks");
            // one per block, in order and whole: the place in the list is the index a view counts in
            assert_eq!(blocks.iter().map(|b| b["text"].as_str().unwrap_or("")).collect::<Vec<_>>(), sec.paragraphs.iter().map(String::as_str).collect::<Vec<_>>());
        }
        let results = sections.iter().find(|x| x["file"] == "results.tex").expect("results")["blocks"].as_array().expect("blocks");
        assert_eq!((results[0]["kind"].as_str(), results[0].get("picture")), (Some("text"), None));
        let fig = &results[2];
        assert_eq!((fig["kind"].as_str(), fig["label"].as_str(), fig["image"].as_str()), (Some("figure"), Some("fig:canopy"), Some("figures/canopy-temperature.pdf")));
        assert_eq!(fig["picture"].as_str(), Some("/api/meetings/m0sample/figure?file=figures/canopy-temperature.pdf"));
        assert!(fig["caption"].as_str().is_some_and(|c| c.starts_with("樹冠覆蓋率")));
        assert_eq!((results[4]["kind"].as_str(), results[4]["label"].as_str(), results[4].get("picture")), (Some("table"), Some("tab:streets"), None));
        // the picture of a figure, as the paper gives it
        let res = kit.app().oneshot(Request::get(fig["picture"].as_str().expect("url")).body(HttpBody::empty()).expect("request")).await.expect("response");
        assert_eq!((res.status(), res.headers()["content-type"].to_str().ok()), (StatusCode::OK, Some("image/png")));
        for bad in ["", "/etc/passwd", "figures/../x.png", "figures/.hidden"] {
            assert_eq!(call(&kit.app(), "GET", &format!("/api/meetings/m0sample/figure?file={bad}"), None).await.0, StatusCode::BAD_REQUEST, "{bad}");
        }
        assert_eq!(query_value("figures/a b&c.png"), "figures/a%20b%26c.png");
        // no such meeting; an id that is no folder name
        assert_eq!(call(&kit.app(), "GET", "/api/meetings/nope/paper", None).await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&kit.app(), "GET", "/api/meetings/a%20b/paper", None).await.0, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn where_the_author_looks_goes_to_the_room() {
        let kit = Kit::new();
        let (status, _) = call(&kit.app(), "POST", "/api/meetings/m0sample/view", Some(json!({"file": "method.tex", "first": 2, "last": 4, "current": 3}))).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(calls(&kit), ["look m0sample method.tex 2 4 3"]);
        for bad in [json!({"file": "", "first": 0, "last": 0, "current": 0}), json!({"file": "a.tex", "first": 3, "last": 2, "current": 3}), json!({"file": "a.tex", "first": 1, "last": 4, "current": 0})] {
            assert_eq!(call(&kit.app(), "POST", "/api/meetings/m0sample/view", Some(bad)).await.0, StatusCode::BAD_REQUEST);
        }
        assert_eq!(calls(&kit).len(), 1);
    }

    #[tokio::test]
    async fn the_minutes_are_markdown_to_download() {
        let kit = Kit::new();
        let res = kit.app().oneshot(Request::get("/api/meetings/m0sample/minutes.md").body(HttpBody::empty()).expect("request")).await.expect("response");
        assert_eq!(res.status(), StatusCode::OK);
        let h = res.headers().clone();
        assert_eq!(h["content-type"], "text/markdown; charset=utf-8");
        assert_eq!(h["content-disposition"], "attachment; filename=\"minutes-m0sample.md\"");
        let body = axum::body::to_bytes(res.into_body(), 1 << 20).await.expect("body");
        // exactly what the exporter makes of the room's view
        assert_eq!(String::from_utf8_lossy(&body), lc_core::export::markdown(&sample::view()));
        assert_eq!(calls(&kit), ["view m0sample"]);
        // an unknown meeting is no download
        let (status, body) = call(&kit.app(), "GET", "/api/meetings/m9nothing/minutes.md", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body["error"].is_string(), "{body}");
    }

    #[tokio::test]
    async fn say_needs_text_and_reaches_the_room() {
        let kit = Kit::new();
        let app = kit.app();
        let (status, body) = call(&app, "POST", "/api/meetings/m0sample/say", Some(json!({ "text": "  這一段的論點夠不夠？ " }))).await;
        assert_eq!((status, body), (StatusCode::ACCEPTED, json!({})));
        let (status, _) = call(&app, "POST", "/api/meetings/m0sample/say", Some(json!({ "text": "請你回答", "to": "expert-2" }))).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(calls(&kit), ["say m0sample 這一段的論點夠不夠？ -", "say m0sample 請你回答 expert-2"]);
        // empty or blank text, no text, a body that is not JSON, a bad seat: 400 and the room is not asked
        for (b, why) in [
            (Some(json!({ "text": "" })), "empty"),
            (Some(json!({ "text": " \n\t " })), "blank"),
            (Some(json!({ "to": "expert-1" })), "no text"),
            (Some(json!({ "text": 3 })), "not a string"),
            (Some(json!({ "text": "hi", "to": "Expert 1" })), "bad seat"),
            (Some(json!({ "text": "hi", "to": "" })), "empty seat"),
            (None, "no body"),
        ] {
            let (status, body) = call(&app, "POST", "/api/meetings/m0sample/say", b).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{why}");
            assert!(body["error"].as_str().is_some_and(|e| !e.is_empty()), "{why}: {body}");
        }
        assert_eq!(calls(&kit).len(), 2);
    }

    #[tokio::test]
    async fn every_action_reaches_the_room_and_answers_202() {
        let kit = Kit::new();
        let app = kit.app();
        let term = "%E8%91%89%E9%9D%A2%E7%A9%8D%E6%8C%87%E6%95%B8"; // 葉面積指數
        let asks: Vec<(&str, String, Option<Value>)> = vec![
            ("POST", "/api/meetings/m0sample/hands/expert-2".into(), None),
            ("POST", "/api/meetings/m0sample/interrupt".into(), None),
            ("POST", "/api/meetings/m0sample/search".into(), Some(json!({ "question": " 樹冠覆蓋率怎麼量？ " }))),
            ("POST", "/api/meetings/m0sample/proposals/p0sample".into(), Some(json!({ "action": "agree" }))),
            ("POST", "/api/meetings/m0sample/proposals/p0sample".into(), Some(json!({ "action": "reject" }))),
            ("POST", "/api/meetings/m0sample/proposals/p0sample".into(), Some(json!({ "action": "undo" }))),
            ("POST", format!("/api/meetings/m0sample/parked/{term}"), Some(json!({ "action": "draft" }))),
            ("POST", format!("/api/meetings/m0sample/parked/{term}"), Some(json!({ "action": "save" }))),
            ("POST", format!("/api/meetings/m0sample/parked/{term}"), Some(json!({ "action": "drop" }))),
        ];
        for (method, uri, body) in asks {
            let (status, answer) = call(&app, method, &uri, body).await;
            assert_eq!((status, answer), (StatusCode::ACCEPTED, json!({})), "{uri}");
        }
        assert_eq!(
            calls(&kit),
            [
                "pick m0sample expert-2",
                "interrupt m0sample",
                "search m0sample 樹冠覆蓋率怎麼量？",
                "proposal m0sample p0sample Agree",
                "proposal m0sample p0sample Reject",
                "proposal m0sample p0sample Undo",
                "parked m0sample 葉面積指數 Draft",
                "parked m0sample 葉面積指數 Save",
                "parked m0sample 葉面積指數 Drop",
            ]
        );
    }

    #[tokio::test]
    async fn bad_ids_bad_actions_and_unknown_meetings_are_refused() {
        let kit = Kit::new();
        let app = kit.app();
        let say = Some(json!({ "text": "hi" }));
        let search = Some(json!({ "question": "why?" }));
        let agree = Some(json!({ "action": "agree" }));
        let draft = Some(json!({ "action": "draft" }));
        // (method, path under a meeting, body)
        let routes: Vec<(&str, &str, Option<Value>)> = vec![
            ("GET", "", None),
            ("GET", "/minutes.md", None),
            ("POST", "/say", say.clone()),
            ("POST", "/hands/expert-1", None),
            ("POST", "/interrupt", None),
            ("POST", "/search", search.clone()),
            ("POST", "/proposals/p0sample", agree.clone()),
            ("POST", "/parked/term", draft.clone()),
        ];
        for (method, path, body) in &routes {
            // a meeting id that cannot be a folder name
            for id in ["M0Sample", "-x", "a%2Fb", "m0sample.", &"m".repeat(41)] {
                let (status, answer) = call(&app, method, &format!("/api/meetings/{id}{path}"), body.clone()).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{method} {id}{path}");
                assert!(answer["error"].as_str().is_some_and(|e| !e.is_empty()), "{answer}");
            }
            // one that is fine but unknown: the room's NotFound
            let (status, answer) = call(&app, method, &format!("/api/meetings/m9nothing{path}"), body.clone()).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} m9nothing{path}");
            assert!(answer["error"].as_str().is_some_and(|e| !e.is_empty()), "{answer}");
        }
        // a bad seat id
        for uri in ["/api/meetings/m0sample/hands/Expert", "/api/meetings/m0sample/hands/-x", "/api/meetings/m0sample/hands/a%2Fb"] {
            assert_eq!(call(&app, "POST", uri, None).await.0, StatusCode::BAD_REQUEST, "{uri}");
        }
        // an action that does not exist, none at all, the wrong kind for the route
        for (uri, b) in [
            ("/api/meetings/m0sample/proposals/p0sample", json!({ "action": "maybe" })),
            ("/api/meetings/m0sample/proposals/p0sample", json!({ "action": "draft" })),
            ("/api/meetings/m0sample/proposals/p0sample", json!({})),
            ("/api/meetings/m0sample/parked/term", json!({ "action": "agree" })),
            ("/api/meetings/m0sample/parked/term", json!({ "action": "" })),
            // empty or missing input
            ("/api/meetings/m0sample/search", json!({ "question": "  " })),
            ("/api/meetings/m0sample/search", json!({})),
            // a term that is only a space
            ("/api/meetings/m0sample/parked/%20", json!({ "action": "drop" })),
        ] {
            let (status, answer) = call(&app, "POST", uri, Some(b.clone())).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} {b}");
            assert!(answer["error"].as_str().is_some_and(|e| !e.is_empty()), "{uri}: {answer}");
        }
        // nothing of that reached the room
        assert!(calls(&kit).is_empty(), "{:?}", calls(&kit));
    }

    /// A room that always says no, with an error of its own.
    struct Refusing(fn() -> lc_core::Error);

    #[async_trait::async_trait]
    impl lc_core::Room for Refusing {
        async fn look(&self, _: &str, _: lc_core::View) -> lc_core::Result<()> {
            Err((self.0)())
        }
        async fn view(&self, _: &str) -> lc_core::Result<MeetingView> {
            Err((self.0)())
        }
        async fn say(&self, _: &str, _: &str, _: Option<&str>) -> lc_core::Result<()> {
            Err((self.0)())
        }
        async fn pick(&self, _: &str, _: &str) -> lc_core::Result<()> {
            Err((self.0)())
        }
        async fn interrupt(&self, _: &str) -> lc_core::Result<()> {
            Err((self.0)())
        }
        async fn search(&self, _: &str, _: &str) -> lc_core::Result<()> {
            Err((self.0)())
        }
        async fn proposal(&self, _: &str, _: &str, _: Decision) -> lc_core::Result<()> {
            Err((self.0)())
        }
        async fn parked(&self, _: &str, _: &str, _: ParkedAction) -> lc_core::Result<()> {
            Err((self.0)())
        }
    }

    #[tokio::test]
    async fn an_error_of_the_room_keeps_its_status_and_its_words() {
        use lc_core::Error;
        let cases: [(fn() -> Error, StatusCode, &str); 4] = [
            (|| Error::Conflict("這一段在別處改過了，請重新讀取".into()), StatusCode::CONFLICT, "這一段在別處改過了，請重新讀取"),
            (|| Error::Unavailable("模型現在不能用".into()), StatusCode::SERVICE_UNAVAILABLE, "模型現在不能用"),
            (|| Error::Refused("L-Paper 沒有接受".into()), StatusCode::BAD_GATEWAY, "L-Paper 沒有接受"),
            (|| Error::Invalid("這一席不在會議裡".into()), StatusCode::BAD_REQUEST, "這一席不在會議裡"),
        ];
        for (make, status, words) in cases {
            let kit = Kit::build(lc_core::fake::Fakes::sample(40, 2_000), crate::llm::Models::scripted(&[]), |mut d| {
                d.room = std::sync::Arc::new(Refusing(make));
                d
            });
            let app = kit.app();
            for (method, uri, body) in [
                ("GET", "/api/meetings/m0sample", None),
                ("GET", "/api/meetings/m0sample/minutes.md", None),
                ("POST", "/api/meetings/m0sample/say", Some(json!({ "text": "hi" }))),
                ("POST", "/api/meetings/m0sample/hands/expert-1", None),
                ("POST", "/api/meetings/m0sample/interrupt", None),
                ("POST", "/api/meetings/m0sample/search", Some(json!({ "question": "why?" }))),
                ("POST", "/api/meetings/m0sample/proposals/p0sample", Some(json!({ "action": "agree" }))),
                ("POST", "/api/meetings/m0sample/parked/term", Some(json!({ "action": "save" }))),
            ] {
                let (got, answer) = call(&app, method, uri, body).await;
                assert_eq!(got, status, "{uri}");
                assert_eq!(answer["error"].as_str(), Some(words), "{uri}");
            }
        }
    }
}
