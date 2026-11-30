//! Package S5 (docs/word-mode.md §7): opening a .docx (Word mode) or a .doc (converted beside it).
//!
//! `describe` is the one answer for a path; `/api/open/inspect` (opened.rs) and
//! `/api/docs/open` both use it, so they cannot disagree.

use super::*;
use pc_core::docx::doc::{self, Runner, Textutil};

type Failure = (StatusCode, String);

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/docs/open", post(open)).route("/api/docs/convert-doc", post(convert_doc))
}

#[derive(Deserialize)]
struct PathBody {
    path: PathBuf,
}

fn ext_is(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// What opening `path` means: a .docx is registered and opens as Word mode;
/// a .doc waits for the author's go-ahead (`dest` is where its .docx would go).
/// Other kinds are not this package's: `None`.
pub(crate) fn describe(path: &Path) -> Option<Result<serde_json::Value, Failure>> {
    if ext_is(path, "docx") {
        Some(register(path).map(|id| serde_json::json!({ "kind": "docx", "id": id })).map_err(|e| (StatusCode::BAD_REQUEST, e)))
    } else if ext_is(path, "doc") {
        // converted before (and that file still there): open it, never convert again
        if let Some(e) = docs().docs.iter().find(|e| e.origin.as_deref().is_some_and(|o| pc_core::docx::registry::same(o, path)) && e.path.is_file()) {
            return Some(Ok(serde_json::json!({ "kind": "docx", "id": e.id })));
        }
        Some(Ok(serde_json::json!({ "kind": "doc", "path": path, "dest": doc::dest_for(path) })))
    } else {
        None
    }
}

/// Convert a .doc beside itself, then hand the new .docx to `reg(docx, origin)`
/// (which registers it). Conversion failure → 422 with its message.
fn convert_with(path: &Path, runner: &dyn Runner, reg: impl FnOnce(&Path, &Path) -> Result<String, String>) -> Result<serde_json::Value, Failure> {
    if !path.is_file() {
        return Err((StatusCode::NOT_FOUND, format!("找不到 {}", path.display())));
    }
    let docx = doc::convert(path, runner).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
    let id = reg(&docx, path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(serde_json::json!({ "kind": "docx", "id": id }))
}

/// The real registration: documents.toml, with `origin` = the .doc.
fn register_converted(docx: &Path, origin: &Path) -> Result<String, String> {
    let id = register(docx)?;
    update_docs(|d| {
        if let Some(e) = d.get_mut(&id) {
            e.origin = Some(origin.to_path_buf());
        }
    })?;
    Ok(id)
}

/// The route's logic, with the converter passed in so a test can use a fake.
pub(crate) fn convert_route(path: &Path, runner: &dyn Runner) -> Result<serde_json::Value, Failure> {
    convert_with(path, runner, register_converted)
}

fn reply(r: Result<serde_json::Value, Failure>) -> axum::response::Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err((code, msg)) => fail(code, msg),
    }
}

async fn open(Json(b): Json<PathBody>) -> axum::response::Response {
    if !b.path.exists() {
        return fail(StatusCode::NOT_FOUND, format!("找不到 {}", b.path.display()));
    }
    match describe(&b.path) {
        Some(r) => reply(r),
        None => fail(StatusCode::BAD_REQUEST, "請選 .docx 或 .doc"),
    }
}

async fn convert_doc(Json(b): Json<PathBody>) -> axum::response::Response {
    match tokio::task::spawn_blocking(move || convert_route(&b.path, &Textutil)).await {
        Ok(r) => reply(r),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::docx::compare::fixtures;

    struct Fake(Option<Vec<u8>>);
    impl Runner for Fake {
        fn textutil(&self, _from: &Path, to: &Path) -> Result<(), String> {
            if let Some(b) = &self.0 {
                std::fs::write(to, b).map_err(|e| e.to_string())?;
            }
            Ok(())
        }
    }

    #[test]
    fn doc_converts_beside() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("ellrin.doc");
        std::fs::write(&src, b"old binary").unwrap();
        let mut seen = None;
        let v = convert_with(&src, &Fake(Some(fixtures::all()[0].1.clone())), |docx, origin| {
            seen = Some((docx.to_path_buf(), origin.to_path_buf()));
            Ok("ellrin".into())
        })
        .unwrap();
        assert_eq!(v, serde_json::json!({ "kind": "docx", "id": "ellrin" }));
        assert_eq!(seen, Some((d.path().join("ellrin.docx"), src.clone())));
        assert_eq!(std::fs::read(&src).unwrap(), b"old binary");
        // a failed conversion is a 422 with its message, nothing registered
        let bad = d.path().join("daidai.doc");
        std::fs::write(&bad, b"old").unwrap();
        let (code, msg) = convert_with(&bad, &Fake(Some(b"not a zip".to_vec())), |_, _| panic!("not registered")).unwrap_err();
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(!msg.is_empty());
        assert!(!d.path().join("daidai.docx").exists());
    }

    #[test]
    fn describe_doc_gives_dest() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.DOC");
        std::fs::write(&src, b"x").unwrap();
        let v = describe(&src).unwrap().unwrap();
        assert_eq!((v["kind"].as_str(), v["path"].as_str().map(PathBuf::from), v["dest"].as_str().map(PathBuf::from)), (Some("doc"), Some(src.clone()), Some(d.path().join("a.docx"))));
        assert!(describe(&d.path().join("a.txt")).is_none());
    }
}
