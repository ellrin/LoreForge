//! Package N1: the files the author adds to a meeting (「加入檔案」, docs/l-council.md §11).
//!
//! A file stays where the author keeps it: a [`Content`] is its place, what it is and how much
//! text was read of it. The text itself is kept in the cache (`<cache>/contents/<id>.txt`), which
//! may be wiped: it is then read again from the file. Nothing here calls a model or the network.
//!
//! Frozen (W0): [`EXTENSIONS`], [`add`], [`text`]. Both block (a large PDF takes seconds): call
//! them off the async threads.

use lc_core::Content;
use lore_catalog::fulltext;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The file extensions a meeting can read (lower case, without the dot): what
/// `lore_catalog::fulltext` reads as `pdf`, `text`, `document` and `slides`.
pub const EXTENSIONS: [&str; 10] = ["pdf", "txt", "md", "markdown", "tex", "docx", "docm", "pptx", "pptm", "bib"];

/// The folder of the cached texts inside the server's cache folder.
pub const DIR: &str = "contents";

/// The note of a file that is not where it was.
const MISSING: &str = "檔案不在這個位置了";

/// lore-catalog's kind of a file by its extension (lower case); `None` = a meeting cannot read it.
fn kind_of(ext: &str) -> Option<&'static str> {
    match ext {
        "pdf" => Some("pdf"),
        "txt" | "md" | "markdown" | "tex" | "bib" | "rst" | "adoc" | "org" | "toml" | "yaml" | "yml" | "json" => Some("text"),
        "docx" | "docm" => Some("document"),
        "pptx" | "pptm" => Some("slides"),
        _ => None,
    }
}

/// `c` and the first ten hex digits of a SHA-256.
fn id_of(bytes: &[u8]) -> String {
    format!("c{}", &hex::encode(Sha256::digest(bytes))[..10])
}

/// The id of a file that was not read: made from its path, so the same path is the same id.
fn id_of_path(path: &Path) -> String {
    id_of(path.to_string_lossy().as_bytes())
}

/// Where the text of a content id is cached; `None` for an id this module did not make (an id is
/// part of a file name).
fn cache_file(cache: &Path, id: &str) -> Option<PathBuf> {
    let digits = id.strip_prefix('c')?;
    (digits.len() == 10 && digits.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then(|| cache.join(DIR).join(format!("{id}.txt")))
}

/// Writes through a temporary file and a rename, so nobody reads half a text. A failure is not an
/// error: the text is read again from the file when it is asked for.
fn keep(cache: &Path, id: &str, text: &str) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let Some(file) = cache_file(cache, id) else { return };
    let Some(dir) = file.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = dir.join(format!(".{id}.tmp-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    if std::fs::write(&tmp, text).is_err() || std::fs::rename(&tmp, &file).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The note of a file that could not be opened.
fn why_not_opened(e: &std::io::Error) -> &'static str {
    match e.kind() {
        std::io::ErrorKind::NotFound => MISSING,
        _ => "讀不了這個檔案",
    }
}

/// [`add`], and the text it read (`None` when there is none).
fn read(cache: &Path, path: &Path) -> (Content, Option<String>) {
    let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let kind = kind_of(&ext);
    let without_text = |id: String, kind: &str, note: &str| {
        (Content { id, path: path.to_string_lossy().into_owned(), title: title.clone(), kind: kind.into(), pages: 0, chars: 0, note: note.into() }, None)
    };
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return without_text(id_of_path(path), kind.unwrap_or(""), why_not_opened(&e)),
    };
    // a kind that cannot be read, or a folder: listed, and not opened
    let Some(kind) = kind.filter(|_| meta.is_file()) else { return without_text(id_of_path(path), "", "這種檔案讀不了") };
    // a name that says it holds a password or a key is never read (the shared rule of lore-catalog)
    if lore_catalog::category::secret_name(kind, &title) {
        return without_text(id_of_path(path), kind, "檔名像是密碼或金鑰，不讀");
    }
    if meta.len() > fulltext::MAX_BYTES {
        return without_text(id_of_path(path), kind, "檔案太大");
    }
    let full = fulltext::read(path, kind, meta.len());
    let note = match full.note.as_deref() {
        None => None,
        Some("too large") => Some("檔案太大"),
        Some("no text") => Some("沒有文字（可能是掃描檔）"),
        Some(_) => Some("讀不懂這個檔案"),
    };
    if let Some(note) = note {
        return without_text(id_of_path(path), kind, note);
    }
    // only a file with text gets an id from its bytes
    let id = match lore_catalog::hash::sha256_file(path) {
        Ok((sha, _)) => format!("c{}", &sha[..10]),
        Err(e) => return without_text(id_of_path(path), kind, why_not_opened(&e)),
    };
    let text = full.parts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n\n");
    keep(cache, &id, &text);
    let pages = if matches!(kind, "pdf" | "slides") { full.parts.len() } else { 0 };
    let chars = text.chars().count();
    (Content { id, path: path.to_string_lossy().into_owned(), title, kind: kind.into(), pages, chars, note: String::new() }, Some(text))
}

/// Reads a file the author picked: its id (from its bytes), name, kind, pages and how much text
/// it has, and keeps the text in the cache. Never fails: a file that is missing, of another kind,
/// too large or without text comes back with `chars` 0 and a `note` that says why in one short
/// line (Traditional Chinese); its id is then made from the path.
///
/// So an id made from the bytes means the text was read. A kind that cannot be read, a folder, a
/// file named like a password and a file too large are not opened at all. `pages` counts the
/// pages of a PDF and the slides of a deck; a text file or a Word document has none (0).
pub fn add(cache: &Path, path: &Path) -> Content {
    read(cache, path).0
}

/// The whole text of a content: from the cache, else read again from the file (and cached).
/// `Err` = why there is none, one line for the author (「檔案不在原來的位置了：…」).
///
/// The file is read where it is now: one the author edited since he added it gives its new text
/// (cached under its new id), while a text still in the cache is the one that was added.
pub fn text(cache: &Path, c: &Content) -> Result<String, String> {
    if let Some(t) = cache_file(cache, &c.id).and_then(|f| std::fs::read_to_string(f).ok()) {
        return Ok(t);
    }
    match read(cache, Path::new(&c.path)) {
        (_, Some(text)) => Ok(text),
        (again, None) if again.note == MISSING => Err(format!("〈{}〉不在原來的位置了，請重新加入這個檔案。", c.title)),
        (again, None) => Err(format!("〈{}〉：{}，請換一個檔案。", c.title, again.note)),
    }
}

/// The result of scanning a project folder for readable documents.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ScanResult {
    pub root: String,
    pub name: String,
    pub contents: Vec<Content>,
    /// Total readable document files found in the folder before the `max` cap.
    pub total: usize,
    /// True when the folder had more than `max` readable files.
    pub truncated: bool,
}

const SKIP_DIRS: [&str; 13] = [
    "node_modules", "target", "dist", "build", "out", "__pycache__",
    "venv", "vendor", "Pods", "DerivedData", "coverage", "third_party", "tmp",
];

const SKIP_FILES: [&str; 9] = [
    "package-lock.json", "cargo.lock", "yarn.lock", "pnpm-lock.yaml",
    "uv.lock", "poetry.lock", "composer.lock", "gemfile.lock", "flake.lock",
];

const DOC_DIRS: [&str; 6] = ["docs", "doc", "rfcs", "adr", "spec", "wiki"];

const ROOT_PRIORITY: [&str; 12] = [
    "readme", "claude", "architecture", "design", "spec", "overview",
    "contributing", "changelog", "cargo.toml", "package.json", "pyproject.toml", "go.mod",
];

fn file_priority(rel: &str, ext: &str, depth: usize) -> u8 {
    let low = rel.to_ascii_lowercase();
    let name = low.rsplit('/').next().unwrap_or(&low);
    if depth == 0 && ROOT_PRIORITY.iter().any(|p| name == *p || name.starts_with(&format!("{p}."))) {
        return 0;
    }
    if let Some(first) = low.split('/').next()
        && depth >= 1
        && DOC_DIRS.contains(&first)
    {
        return 1;
    }
    if matches!(ext, "md" | "markdown" | "pdf" | "docx" | "docm" | "pptx" | "pptm" | "txt" | "tex" | "rst" | "adoc" | "org") {
        return 2;
    }
    3
}

fn walk_project(root: &Path, dir: &Path, depth: usize, out: &mut Vec<(u8, usize, String, PathBuf)>) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if ft.is_dir() {
            if name.starts_with('.') || SKIP_DIRS.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
                continue;
            }
            walk_project(root, &path, depth + 1, out);
            continue;
        }
        if !ft.is_file() || name.starts_with('.') {
            continue;
        }
        let low_name = name.to_ascii_lowercase();
        if SKIP_FILES.contains(&low_name.as_str()) || low_name.contains(".min.") {
            continue;
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let Some(kind) = kind_of(&ext) else { continue };
        if lore_catalog::category::secret_name(kind, &name) {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        let prio = file_priority(&rel, &ext, depth);
        out.push((prio, depth, rel, path));
    }
}

/// Scans a project folder (e.g. a cloned git repo) for readable documents, prioritizes README /
/// docs / manifests, reads up to `max` files into the cache, and keeps each file's relative path
/// as its `title`. Blocks: call off the async threads.
pub fn scan_folder(cache: &Path, root: &Path, max: usize) -> Result<ScanResult, String> {
    let meta = std::fs::metadata(root).map_err(|_| "找不到這個資料夾，請重新選擇。".to_string())?;
    if !meta.is_dir() {
        return Err("請選擇一個資料夾，不是單一檔案。".into());
    }
    let canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let name = canon.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "專案".into());
    let mut found: Vec<(u8, usize, String, PathBuf)> = Vec::new();
    walk_project(&canon, &canon, 0, &mut found);
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let total = found.len();
    let truncated = total > max;
    let mut contents: Vec<Content> = Vec::with_capacity(total.min(max));
    for (_, _, rel, path) in found.into_iter().take(max) {
        let mut c = add(cache, &path);
        c.title = rel;
        if !contents.iter().any(|x| x.id == c.id) {
            contents.push(c);
        }
    }
    Ok(ScanResult { root: canon.to_string_lossy().into_owned(), name, contents, total, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with these bytes in `dir`.
    fn put(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }

    const TREES: &str = "行道樹的樹冠在夏天遮住一半的路面。\n\n樹下的地表溫度比空地低幾度。\n";

    fn cached(cache: &Path, c: &Content) -> Option<String> {
        std::fs::read_to_string(cache.join(DIR).join(format!("{}.txt", c.id))).ok()
    }

    /// A one-font PDF with a page for each text, offsets and all.
    fn pdf(pages: &[&str]) -> Vec<u8> {
        let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
        let mut objs = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        for (i, text) in pages.iter().enumerate() {
            let stream = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
            objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", 5 + 2 * i));
            objs.push(format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()));
        }
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut at = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            at.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
        for a in at {
            out.extend(format!("{a:010} 00000 n \n").bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
        out
    }

    #[test]
    fn a_text_file_is_read_and_its_text_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (files, cache) = (dir.path().join("files"), dir.path().join("cache"));
        let path = put(&files, "trees.md", TREES.as_bytes());
        let c = add(&cache, &path);
        assert_eq!((c.title.as_str(), c.kind.as_str(), c.pages, c.note.as_str()), ("trees.md", "text", 0, ""));
        assert_eq!(c.path, path.to_string_lossy());
        assert!(c.id.starts_with('c') && c.id.len() == 11 && c.id[1..].bytes().all(|b| b.is_ascii_hexdigit()), "{}", c.id);
        let text = cached(&cache, &c).expect("the text is kept");
        assert_eq!(c.chars, text.chars().count());
        assert!(text.contains("行道樹的樹冠") && text.contains("樹下的地表溫度"), "{text}");
        // written through a temporary file: none is left behind
        let names: Vec<String> = std::fs::read_dir(cache.join(DIR)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, [format!("{}.txt", c.id)]);
        assert_eq!(text_of(&cache, &c), text);
    }

    fn text_of(cache: &Path, c: &Content) -> String {
        text(cache, c).unwrap()
    }

    #[test]
    fn the_same_bytes_are_the_same_content_wherever_the_file_is() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let a = add(&cache, &put(dir.path(), "one/trees.txt", TREES.as_bytes()));
        let b = add(&cache, &put(dir.path(), "two/copy of trees.txt", TREES.as_bytes()));
        let other = add(&cache, &put(dir.path(), "two/shade.txt", "樹蔭讓人行道涼快。".as_bytes()));
        assert_eq!(a.id, b.id);
        assert_ne!(a.path, b.path);
        assert_eq!((a.title.as_str(), b.title.as_str()), ("trees.txt", "copy of trees.txt"));
        assert_ne!(a.id, other.id);
        // the same file added again is the same entry
        assert_eq!(add(&cache, Path::new(&a.path)), a);
    }

    #[test]
    fn a_missing_file_is_listed_with_why() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let gone = dir.path().join("gone/report.pdf");
        let c = add(&cache, &gone);
        assert_eq!((c.title.as_str(), c.kind.as_str(), c.pages, c.chars, c.note.as_str()), ("report.pdf", "pdf", 0, 0, "檔案不在這個位置了"));
        assert!(c.id.starts_with('c') && c.id.len() == 11);
        // its id is its path's: stable, and not another missing file's
        assert_eq!(add(&cache, &gone).id, c.id);
        assert_ne!(add(&cache, &dir.path().join("gone/other.pdf")).id, c.id);
        assert!(!cache.exists(), "nothing was kept");
    }

    #[test]
    fn a_kind_that_cannot_be_read_is_listed_and_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let photo = put(dir.path(), "street.png", b"\x89PNG not really");
        let c = add(&cache, &photo);
        assert_eq!((c.title.as_str(), c.kind.as_str(), c.pages, c.chars, c.note.as_str()), ("street.png", "", 0, 0, "這種檔案讀不了"));
        assert_eq!(c.id, id_of_path(&photo), "it was not opened, so its id is its path's");
        // a folder with a name that looks like a file
        let folder = dir.path().join("trees.pdf");
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(add(&cache, &folder).note, "這種檔案讀不了");
        // a name that says password or key: never read, whatever it holds
        let secret = put(dir.path(), "passwords.txt", TREES.as_bytes());
        let s = add(&cache, &secret);
        assert_eq!((s.kind.as_str(), s.chars, s.note.as_str()), ("text", 0, "檔名像是密碼或金鑰，不讀"));
        assert!(!cache.exists(), "nothing was kept");
    }

    #[test]
    fn a_file_without_text_or_not_understood_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        // empty: no text, and its id is its path's like every file that was not read
        let at = put(dir.path(), "empty.txt", b"  \n\n");
        let empty = add(&cache, &at);
        assert_eq!((empty.chars, empty.note.as_str()), (0, "沒有文字（可能是掃描檔）"));
        assert_eq!(empty.id, id_of_path(&at));
        assert!(!cache.exists(), "nothing was kept");
        // a Word file that is not a zip, a PDF that is not a PDF
        let word = add(&cache, &put(dir.path(), "notes.docx", b"plain text, not a zip"));
        assert_eq!((word.kind.as_str(), word.chars, word.note.as_str()), ("document", 0, "讀不懂這個檔案"));
        let broken = add(&cache, &put(dir.path(), "broken.pdf", b"not a pdf at all"));
        assert_eq!((broken.chars, broken.note.as_str()), (0, "讀不懂這個檔案"));
    }

    #[test]
    fn a_pdf_counts_its_pages() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let path = put(dir.path(), "survey.pdf", &pdf(&["Street trees cool the road in summer", "Shade lowers the surface temperature"]));
        let c = add(&cache, &path);
        assert_eq!((c.kind.as_str(), c.pages, c.note.as_str()), ("pdf", 2, ""), "{c:?}");
        assert!(c.chars > 40, "{c:?}");
        let text = cached(&cache, &c).expect("the text is kept");
        assert!(text.contains("Street trees") && text.contains("Shade lowers"), "{text}");
        assert_eq!(c.chars, text.chars().count());
    }

    #[test]
    fn the_text_comes_back_from_the_file_when_the_cache_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let c = add(&cache, &put(dir.path(), "trees.txt", TREES.as_bytes()));
        let kept = cached(&cache, &c).unwrap();
        assert_eq!(text(&cache, &c).unwrap(), kept);
        // wiped: read again, and kept again
        std::fs::remove_dir_all(&cache).unwrap();
        assert_eq!(text(&cache, &c).unwrap(), kept);
        assert_eq!(cached(&cache, &c).as_deref(), Some(kept.as_str()));
        // the cache is what is read while it is there
        std::fs::write(cache.join(DIR).join(format!("{}.txt", c.id)), "from the cache").unwrap();
        assert_eq!(text(&cache, &c).unwrap(), "from the cache");
        // an id that is not one of ours is never a file name
        let odd = Content { id: "../../x".into(), ..c.clone() };
        assert_eq!(text(&cache, &odd).unwrap(), kept);
    }

    #[test]
    fn a_file_that_moved_away_says_what_to_do() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let path = put(dir.path(), "trees.txt", TREES.as_bytes());
        let c = add(&cache, &path);
        std::fs::remove_dir_all(&cache).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(text(&cache, &c), Err("〈trees.txt〉不在原來的位置了，請重新加入這個檔案。".to_string()));
        // a file with no text says so, and what to do
        let empty = put(dir.path(), "empty.txt", b"\n");
        let e = add(&cache, &empty);
        let why = text(&cache, &e).unwrap_err();
        assert!(why.contains("empty.txt") && why.contains("沒有文字") && why.contains("請換一個檔案"), "{why}");
        // a content that has no path at all
        let nowhere = Content { path: String::new(), title: "x.txt".into(), ..c };
        assert!(text(&cache, &nowhere).unwrap_err().contains("重新加入"));
    }

    #[test]
    fn scan_folder_reads_project_docs_and_skips_noise_and_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let proj = dir.path().join("demo-repo");
        let cache = dir.path().join("cache");
        put(&proj, "README.md", b"# Demo Repo\nA street-tree sensor mesh.");
        put(&proj, "docs/arch.md", b"Architecture overview for the sensor mesh.");
        put(&proj, "Cargo.toml", b"[package]\nname = \"demo-repo\"\n");
        put(&proj, "src/notes.txt", b"Field notes on deployment.");
        // noise & secrets that must be skipped
        put(&proj, ".git/config", b"[core]\nrepositoryformatversion = 0\n");
        put(&proj, "node_modules/pkg/README.md", b"dependency readme");
        put(&proj, "target/debug/out.txt", b"build output");
        put(&proj, "package-lock.json", b"{}");
        put(&proj, "passwords.txt", b"super secret");

        let res = scan_folder(&cache, &proj, 40).unwrap();
        assert_eq!(res.name, "demo-repo");
        assert_eq!(res.total, 4);
        assert!(!res.truncated);
        let titles: Vec<&str> = res.contents.iter().map(|c| c.title.as_str()).collect();
        // Root README & Cargo.toml first, then docs/, then src/
        assert!(titles[0] == "Cargo.toml" || titles[0] == "README.md", "{titles:?}");
        assert!(titles.contains(&"README.md") && titles.contains(&"docs/arch.md") && titles.contains(&"src/notes.txt"), "{titles:?}");
        assert!(!titles.iter().any(|t| t.contains(".git") || t.contains("node_modules") || t.contains("target") || t.contains("package-lock") || t.contains("passwords")), "{titles:?}");
        // non-directory is rejected
        assert!(scan_folder(&cache, &proj.join("README.md"), 40).is_err());
    }
}
