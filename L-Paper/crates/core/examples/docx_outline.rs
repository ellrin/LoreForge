//! Print a Word file's title, headings and counts as JSON (pc_core::docx::text), to compare with
//! what the editor shows: `cargo run -p pc-core --example docx_outline -- <file.docx>`.

fn main() {
    let p = std::env::args().nth(1).expect("usage: docx_outline <file.docx>");
    let bytes = std::fs::read(&p).expect("read");
    let paras = pc_core::docx::text::paragraphs(&bytes).expect("paragraphs");
    let outline = pc_core::docx::text::outline(&paras);
    let marks = pc_core::docx::text::marks(&bytes).unwrap_or_default();
    let out = serde_json::json!({
        "title": pc_core::docx::text::title(&paras),
        "paragraphs": paras.len(),
        "words": pc_core::docx::text::word_count(&paras),
        "revisions": marks.revisions,
        "comments": marks.comments,
        "headings": outline.iter().map(|h| serde_json::json!({ "level": h.level, "text": h.text })).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string(&out).unwrap());
}
