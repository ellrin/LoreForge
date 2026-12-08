//! Package N3: the files a meeting reads (「加入檔案」) and the native dialog that picks them.
//!
//! Frozen (W0), the page is written against these:
//!
//! | | | |
//! |---|---|---|
//! | POST | `/api/shell/dialog` | `{"kind": "files"}` → `{"paths": ["/…/a.pdf", …]}` (empty = cancelled); 501 `{"error"}` without the desktop shell |
//! | POST | `/api/contents` | `{"paths": ["/…/a.pdf", …]}` → `{"contents": [Content]}`, one for each path in the same order, read with [`crate::contents::add`] (the same file twice = one entry). A file that could not be read is still listed, with `chars` 0 and its `note`. At most [`MAX`] paths, else 400 |
//! | GET | `/api/meetings/{id}/contents/{cid}` | → `{"content": Content, "text": "…"}`; 404 when the meeting has no such content, 409 `{"error"}` with [`crate::contents::text`]'s reason when the text cannot be read |

use crate::api::{ApiError, Body, Res};
use crate::{DialogReq, Shared, contents};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use lc_core::{Content, text};
use serde::Deserialize;
use serde_json::{Value, json};

/// The most files one meeting takes.
pub const MAX: usize = 40;

/// The line a meeting with more files than [`MAX`] is refused with.
pub const TOO_MANY: &str = "一場會議最多 40 份檔案。";

#[derive(Deserialize)]
pub struct DialogIn {
    #[serde(default)]
    pub kind: String,
}

#[derive(Deserialize)]
pub struct AddIn {
    #[serde(default)]
    pub paths: Vec<String>,
}

#[derive(Deserialize)]
pub struct FolderIn {
    #[serde(default)]
    pub path: String,
}

/// Reads each file ([`contents::add`]) and lists it once: of two paths with the same bytes (the
/// same id), the first stays. At most [`MAX`] paths, else the 400 to answer with. Blocks: call it
/// off the async threads.
pub fn read_paths(cache: &std::path::Path, paths: &[String]) -> Result<Vec<Content>, ApiError> {
    if paths.len() > MAX {
        return Err(ApiError::bad(TOO_MANY));
    }
    let mut out: Vec<Content> = Vec::with_capacity(paths.len());
    for path in paths {
        let c = contents::add(cache, std::path::Path::new(path));
        if !out.iter().any(|x| x.id == c.id) {
            out.push(c);
        }
    }
    Ok(out)
}

/// `POST /api/shell/dialog` `{"kind": "files" | "folder"}` → `{"paths": […]}`. The dialog is the
/// desktop shell's ([`crate::AppState::dialog`]) and blocks until the author chose.
pub async fn dialog(State(s): State<Shared>, Body(b): Body<DialogIn>) -> Res<Json<Value>> {
    let Some(ask) = s.dialog.get().cloned() else {
        return Err(ApiError { status: StatusCode::NOT_IMPLEMENTED, body: json!({ "error": "這個視窗不能選檔案。" }) });
    };
    let kind = if b.kind.trim().is_empty() { "files" } else { b.kind.trim() };
    if !matches!(kind, "files" | "folder") {
        return Err(ApiError::bad("沒有這種選取視窗。"));
    }
    let kind_owned = kind.to_string();
    let chosen = tokio::task::spawn_blocking(move || ask(DialogReq { kind: kind_owned })).await.map_err(|e| ApiError::internal(format!("選檔視窗出了問題：{e}")))?;
    let paths: Vec<String> = chosen.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    Ok(Json(json!({ "paths": paths })))
}

/// `POST /api/folder` `{"path": "/path/to/project"}` → `{"root", "name", "contents", "total", "truncated"}`.
pub async fn scan_folder(State(s): State<Shared>, Body(b): Body<FolderIn>) -> Res<Json<Value>> {
    let path = b.path.trim().to_string();
    if path.is_empty() {
        return Err(ApiError::bad("請先選擇專案資料夾。"));
    }
    let cache = s.cache.clone();
    let scan = tokio::task::spawn_blocking(move || contents::scan_folder(&cache, std::path::Path::new(&path), MAX))
        .await
        .map_err(|e| ApiError::internal(format!("掃描資料夾出了問題：{e}")))?
        .map_err(ApiError::bad)?;
    Ok(Json(serde_json::to_value(scan).unwrap_or(Value::Null)))
}

/// `POST /api/contents` `{"paths": […]}` → `{"contents": [Content]}`.
pub async fn add(State(s): State<Shared>, Body(b): Body<AddIn>) -> Res<Json<Value>> {
    let cache = s.cache.clone();
    let listed = tokio::task::spawn_blocking(move || read_paths(&cache, &b.paths)).await.map_err(|e| ApiError::internal(format!("讀檔出了問題：{e}")))??;
    Ok(Json(json!({ "contents": listed })))
}

/// `GET /api/meetings/{id}/contents/{cid}` → `{"content": Content, "text": "…"}`.
pub async fn text(State(s): State<Shared>, Path((id, cid)): Path<(String, String)>) -> Res<Json<Value>> {
    if !text::valid_id(&id) {
        return Err(ApiError::bad("會議的編號不對"));
    }
    let meeting = s.cx.store.meeting(&id)?;
    let Some(content) = meeting.contents.into_iter().find(|c| c.id == cid) else {
        return Err(ApiError::not_found("這場會議沒有這個檔案。"));
    };
    let (cache, c) = (s.cache.clone(), content.clone());
    let read = tokio::task::spawn_blocking(move || contents::text(&cache, &c)).await.map_err(|e| ApiError::internal(format!("讀檔出了問題：{e}")))?;
    match read {
        Ok(text) => Ok(Json(json!({ "content": content, "text": text }))),
        Err(why) => Err(ApiError::conflict(why)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::Models;
    use crate::testkit::{Kit, call};
    use lc_core::Store;
    use lc_core::fake::Fakes;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    fn kit() -> Kit {
        Kit::with(Fakes::new(), Models::scripted(&[]))
    }

    /// A file with this text in the kit's temp folder.
    fn put(kit: &Kit, name: &str, text: &str) -> PathBuf {
        let p = kit.dir.path().join("files").join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }

    fn strings(paths: &[&PathBuf]) -> Vec<String> {
        paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()
    }

    #[tokio::test]
    async fn the_dialog_gives_the_paths_the_author_chose() {
        let kit = kit();
        let (a, b) = (put(&kit, "one.pdf", "x"), put(&kit, "two.md", "y"));
        let asked: Arc<Mutex<Vec<DialogReq>>> = Arc::default();
        let (chosen, log) = (vec![a.clone(), b.clone()], asked.clone());
        assert!(kit.shared.dialog.set(Arc::new(move |req| {
            log.lock().unwrap().push(req);
            chosen.clone()
        })).is_ok());
        let (status, body) = call(&kit.app(), "POST", "/api/shell/dialog", Some(json!({"kind": "files"}))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["paths"], json!(strings(&[&a, &b])));
        assert_eq!(*asked.lock().unwrap(), [DialogReq { kind: "files".into() }]);

        // no kind is files; folder is accepted; another kind is not asked for
        assert_eq!(call(&kit.app(), "POST", "/api/shell/dialog", Some(json!({}))).await.0, StatusCode::OK);
        assert_eq!(call(&kit.app(), "POST", "/api/shell/dialog", Some(json!({"kind": "folder"}))).await.0, StatusCode::OK);
        let (status, body) = call(&kit.app(), "POST", "/api/shell/dialog", Some(json!({"kind": "other"}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(asked.lock().unwrap().len(), 3, "the dialog was not opened for a kind it does not know");

        // cancelled: no paths
        let none = Kit::with(Fakes::new(), Models::scripted(&[]));
        assert!(none.shared.dialog.set(Arc::new(|_| Vec::new())).is_ok());
        let (status, body) = call(&none.app(), "POST", "/api/shell/dialog", Some(json!({"kind": "files"}))).await;
        assert_eq!((status, &body["paths"]), (StatusCode::OK, &json!([])));
    }

    #[tokio::test]
    async fn without_a_desktop_the_dialog_says_so() {
        let kit = kit();
        let (status, body) = call(&kit.app(), "POST", "/api/shell/dialog", Some(json!({"kind": "files"}))).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
        assert_eq!(body["error"], "這個視窗不能選檔案。");
    }

    #[tokio::test]
    async fn files_come_back_one_for_each_path_and_the_same_file_once() {
        let kit = kit();
        let a = put(&kit, "shade.txt", "樹蔭讓人行道涼快。");
        let copy = put(&kit, "again/shade copy.txt", "樹蔭讓人行道涼快。");
        let b = put(&kit, "roots.md", "根部的土壤空間決定樹冠長多大。");
        let gone = kit.dir.path().join("files/gone.pdf");
        let paths = strings(&[&b, &a, &gone, &copy, &a]);
        let (status, body) = call(&kit.app(), "POST", "/api/contents", Some(json!({"paths": paths}))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let listed = body["contents"].as_array().unwrap();
        let titles: Vec<&str> = listed.iter().map(|c| c["title"].as_str().unwrap()).collect();
        assert_eq!(titles, ["roots.md", "shade.txt", "gone.pdf"], "the order of the paths, the first of the same file");
        assert_eq!(listed[1]["path"], json!(a.to_string_lossy()), "the first path of the same bytes is kept");
        assert_eq!((listed[0]["kind"].as_str(), listed[0]["chars"].as_u64().unwrap() > 0), (Some("text"), true));
        // a file that is not there is still listed, with why
        assert_eq!((listed[2]["chars"].as_u64(), listed[2]["note"].as_str()), (Some(0), Some("檔案不在這個位置了")));
        // the text was kept in the cache
        let id = listed[0]["id"].as_str().unwrap();
        assert_eq!(std::fs::read_to_string(kit.shared.cache.join("contents").join(format!("{id}.txt"))).unwrap().trim(), "根部的土壤空間決定樹冠長多大。");

        // no paths: nothing
        let (status, body) = call(&kit.app(), "POST", "/api/contents", Some(json!({"paths": []}))).await;
        assert_eq!((status, &body["contents"]), (StatusCode::OK, &json!([])));
    }

    #[tokio::test]
    async fn too_many_files_are_refused() {
        let kit = kit();
        let a = put(&kit, "shade.txt", "樹蔭讓人行道涼快。");
        // exactly MAX are fine (the same file forty times is one entry)
        let many = vec![a.to_string_lossy().into_owned(); MAX];
        let (status, body) = call(&kit.app(), "POST", "/api/contents", Some(json!({"paths": many}))).await;
        assert_eq!((status, body["contents"].as_array().unwrap().len()), (StatusCode::OK, 1), "{body}");
        // one more is refused before any file is read
        let fresh = Kit::with(Fakes::new(), Models::scripted(&[]));
        let b = put(&fresh, "shade.txt", "樹蔭讓人行道涼快。");
        let too_many = vec![b.to_string_lossy().into_owned(); MAX + 1];
        let (status, body) = call(&fresh.app(), "POST", "/api/contents", Some(json!({"paths": too_many}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["error"], "一場會議最多 40 份檔案。");
        assert!(!fresh.shared.cache.join("contents").exists(), "nothing was read");
    }

    #[tokio::test]
    async fn the_text_of_a_meeting_s_file_is_served_and_a_stranger_s_is_not() {
        let kit = kit();
        let path = put(&kit, "shade.txt", "樹蔭讓人行道涼快。");
        let (_, body) = call(&kit.app(), "POST", "/api/contents", Some(json!({"paths": [path.to_string_lossy()]}))).await;
        let content: Content = serde_json::from_value(body["contents"][0].clone()).unwrap();
        let mut m = lc_core::sample::talk();
        m.contents = vec![content.clone()];
        kit.fakes.store.create(&m).unwrap();
        let uri = |cid: &str| format!("/api/meetings/{}/contents/{cid}", m.id);

        let (status, body) = call(&kit.app(), "GET", &uri(&content.id), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["content"], serde_json::to_value(&content).unwrap());
        assert_eq!(body["text"].as_str().unwrap().trim(), "樹蔭讓人行道涼快。");

        // a file the meeting does not have, even one that was read: 404
        let other = put(&kit, "roots.md", "根部的土壤空間決定樹冠長多大。");
        let (_, body) = call(&kit.app(), "POST", "/api/contents", Some(json!({"paths": [other.to_string_lossy()]}))).await;
        let stranger = body["contents"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(call(&kit.app(), "GET", &uri(&stranger), None).await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&kit.app(), "GET", &uri("../../etc"), None).await.0, StatusCode::NOT_FOUND);
        // a meeting that is not there, an id that is not one
        assert_eq!(call(&kit.app(), "GET", &format!("/api/meetings/nope/contents/{}", content.id), None).await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&kit.app(), "GET", &format!("/api/meetings/NOPE/contents/{}", content.id), None).await.0, StatusCode::BAD_REQUEST);

        // the cache is gone and the file moved away: 409 with what to do
        std::fs::remove_dir_all(kit.shared.cache.join("contents")).unwrap();
        std::fs::remove_file(&path).unwrap();
        let (status, body) = call(&kit.app(), "GET", &uri(&content.id), None).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "〈shade.txt〉不在原來的位置了，請重新加入這個檔案。");
    }

    #[tokio::test]
    async fn scan_folder_route_returns_project_contents() {
        let kit = kit();
        let proj = kit.dir.path().join("my-project");
        std::fs::create_dir_all(proj.join("docs")).unwrap();
        std::fs::write(proj.join("README.md"), "# My Project\nDistributed tree canopy logger.").unwrap();
        std::fs::write(proj.join("docs/design.md"), "Sensor protocol and sync design.").unwrap();

        let (status, body) = call(&kit.app(), "POST", "/api/folder", Some(json!({"path": proj.to_string_lossy()}))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["name"], "my-project");
        assert_eq!(body["total"], 2);
        let titles: Vec<&str> = body["contents"].as_array().unwrap().iter().map(|c| c["title"].as_str().unwrap()).collect();
        assert_eq!(titles, ["README.md", "docs/design.md"]);

        let (status, _) = call(&kit.app(), "POST", "/api/folder", Some(json!({"path": ""}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
