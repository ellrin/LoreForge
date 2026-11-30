//! Package S1 (docs/word-mode.md §7): the file, its stamp, saving through docx::patch, new documents, templates.
//! Frozen stub: the routes answer 501 until the package is built.

use super::*;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/docs", get(super::not_built))
        .route("/api/docs/templates", get(super::not_built))
        .route("/api/docs/new", post(super::not_built))
        .route("/api/docs/{id}", get(super::not_built))
        .route("/api/docs/{id}/file", get(super::not_built).put(super::not_built))
        .route("/api/docs/{id}/baseline", post(super::not_built))
        .route("/api/docs/{id}/forget", post(super::not_built))
}
