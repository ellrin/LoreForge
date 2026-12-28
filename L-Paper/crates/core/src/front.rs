//! The title block in main.tex: title, authors, affiliations, abstract and
//! keywords, found the way each class writes them, and edited in place.
//! Only the content of a field is replaced; the rest of main.tex is kept
//! byte for byte.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Field {
    /// "title" | "author" | "affil" | "abstract" | "keywords"
    pub field: String,
    /// Which one, for fields that repeat (Springer has one \author per person).
    pub index: usize,
    pub value: String,
}

/// main.tex with comments blanked out (same byte offsets), so searches skip them.
pub fn masked(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.split_inclusive('\n') {
        let b = line.as_bytes();
        let cut = (0..b.len()).find(|&i| b[i] == b'%' && (i == 0 || b[i - 1] != b'\\'));
        match cut {
            Some(i) => {
                out.push_str(&line[..i]);
                let rest = &line[i..];
                out.extend(rest.bytes().map(|c| if c == b'\n' { '\n' } else { ' ' }));
            }
            None => out.push_str(line),
        }
    }
    out
}

/// End (exclusive) of the `{...}` group opening at `open`.
pub(crate) fn group_end(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Remove identity fields without discarding an abstract sharing the same TeX paragraph.
pub fn wording(main: &str) -> String {
    let mut out = masked(main);
    let mut cuts: Vec<_> = IDENTIFYING.iter().flat_map(|cmd| whole_commands(&out, cmd, out.len())).collect();
    // A nested email is already inside its author field.
    cuts.sort_by_key(|r| r.start);
    let mut end = 0;
    cuts.retain(|r| {
        if r.start < end { return false; }
        end = r.end;
        true
    });
    for r in cuts.into_iter().rev() { out.replace_range(r, " "); }
    out
}

/// The part of the main file that holds the title block: up to the first
/// section (an `\input{sections/…}`, an `\include`, or a `\section` typed in
/// a paper opened as it is).
fn front_limit(m: &str) -> usize {
    let body = m.find("\\begin{document}").unwrap_or(0);
    // only at the top level: `\abstract{\input{sections/01-abstract}}` is still the title block
    let top = |at: usize| depth_at(m, at) == 0;
    ["\\input{sections/", "\\include{", "\\section"]
        .iter()
        .filter_map(|k| m[body..].match_indices(k).map(|(i, _)| body + i).find(|&i| top(i)))
        .min()
        .unwrap_or(m.len())
}

/// Brace depth of `m` at byte `at` (escaped braces skipped; comments are masked already).
pub(crate) fn depth_at(m: &str, at: usize) -> i32 {
    let b = m.as_bytes();
    // from the document's start when `at` is in it: a stray brace in the preamble never hides the body
    let from = m.find("\\begin{document}").filter(|&d| d <= at).unwrap_or(0);
    let (mut depth, mut i) = (0i32, from);
    while i < at.min(b.len()) {
        match b[i] {
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    depth.max(0)
}

/// End (exclusive) of the `[...]` bracket group opening at `open`,
/// respecting escaped characters and nested `{...}` groups.
fn bracket_end(s: &str, open: usize, limit: usize) -> Option<usize> {
    let b = s.as_bytes();
    let end = limit.min(b.len());
    let mut depth = 0i32;
    let mut i = open + 1;
    while i < end {
        match b[i] {
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => depth = (depth - 1).max(0),
            b']' if depth == 0 => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Optional `[...]` inner range and mandatory `{...}` inner range of `\cmd*[opt]{content}`.
fn command_parts(m: &str, cmd: &str, limit: usize) -> Vec<(Option<Range<usize>>, Range<usize>)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < limit
        && let Some(i) = m[at..limit].find(cmd)
    {
        let start = at + i;
        let mut j = start + cmd.len();
        at = j;
        if m[j..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let b = m.as_bytes();
        while j < limit && (b[j] == b'*' || b[j] == b' ') {
            j += 1;
        }
        let mut opt = None;
        if j < limit && b[j] == b'[' {
            match bracket_end(m, j, limit) {
                Some(e) => {
                    opt = Some(j + 1..e - 1);
                    j = e;
                }
                None => continue,
            }
        }
        while j < limit && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < limit && b[j] == b'{' {
            if let Some(end) = group_end(m, j) {
                out.push((opt, j + 1..end - 1));
                at = end;
            }
        }
    }
    out
}

/// Content ranges of `\cmd*[opt]{content}`.
fn command_ranges(m: &str, cmd: &str, limit: usize) -> Vec<Range<usize>> {
    command_parts(m, cmd, limit).into_iter().map(|(_, r)| r).collect()
}

/// Content ranges of `\begin{env}content\end{env}`.
fn env_ranges(m: &str, env: &str, limit: usize) -> Vec<Range<usize>> {
    let (open, close) = (format!("\\begin{{{env}}}"), format!("\\end{{{env}}}"));
    let mut out = Vec::new();
    let mut at = 0;
    while at < limit
        && let Some(i) = m[at..limit].find(&open)
    {
        let start = at + i + open.len();
        match m[start..].find(&close) {
            Some(e) => {
                out.push(start..start + e);
                at = start + e + close.len();
            }
            None => break,
        }
    }
    out
}

fn ranges(m: &str, field: &str) -> Vec<Range<usize>> {
    let limit = front_limit(m);
    let mut v = match field {
        "title" => command_ranges(m, "\\title", limit),
        "author" => [command_ranges(m, "\\author", limit), command_ranges(m, "\\IEEEauthorblockN", limit)].concat(),
        "affil" => ["\\affil", "\\address", "\\institute", "\\IEEEauthorblockA"].iter().flat_map(|c| command_ranges(m, c, limit)).collect(),
        "abstract" => [env_ranges(m, "abstract", limit), command_ranges(m, "\\abstract", limit)].concat(),
        "keywords" => [env_ranges(m, "IEEEkeywords", limit), env_ranges(m, "keywords", limit), command_ranges(m, "\\keywords", limit)].concat(),
        _ => vec![],
    };
    v.sort_by_key(|r| r.start);
    v
}

pub const FIELDS: &[&str] = &["title", "author", "affil", "abstract", "keywords"];

/// Every title-block field in main.tex, in order of appearance per kind.
pub fn fields(main: &str) -> Vec<Field> {
    let m = masked(main);
    FIELDS
        .iter()
        .flat_map(|f| {
            ranges(&m, f).into_iter().enumerate().map(|(index, r)| Field { field: f.to_string(), index, value: main[r].trim().to_string() })
        })
        .collect()
}

fn balanced(s: &str) -> bool {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    depth == 0
}

/// Sanitize a running short title so it fits cleanly inside `\title[...]{...}`.
fn sanitize_short_title(s: &str) -> String {
    s.replace('[', "(")
        .replace(']', ")")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Derive a clean running-header short title of at most `max_chars` characters from `full_title`.
pub fn derive_short_title(full_title: &str, max_chars: usize) -> String {
    let plain = sanitize_short_title(&crate::text::strip_latex(full_title));
    if plain.chars().count() <= max_chars {
        return plain;
    }
    // Prefer the main clause before a colon when it is informative and fits.
    if let Some((head, _)) = plain.split_once(':') {
        let head = head.trim();
        let n = head.chars().count();
        if n >= 15 && n <= max_chars {
            return head.to_string();
        }
    }
    let mut words: Vec<&str> = Vec::new();
    let mut len = 0usize;
    for w in plain.split_whitespace() {
        let wlen = w.chars().count();
        let next = if words.is_empty() { wlen } else { len + 1 + wlen };
        if next > max_chars {
            break;
        }
        words.push(w);
        len = next;
    }
    if words.is_empty() {
        return plain.chars().take(max_chars).collect();
    }
    const DANGLING: &[&str] = &[
        "of", "for", "in", "on", "to", "by", "at", "with", "from", "and", "or", "the", "a", "an",
        "via", "using", "based", "as",
    ];
    while words.len() > 2 {
        let last = words.last().unwrap().trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        if DANGLING.contains(&last.as_str()) {
            words.pop();
        } else {
            break;
        }
    }
    words
        .join(" ")
        .trim_end_matches(|c: char| matches!(c, ',' | ':' | ';' | '-' | '—' | '–'))
        .trim()
        .to_string()
}

/// Replace the paper's `\title[short]{full}`: updates `{...}` with `full_title` and, when an
/// optional `[...]` running-header argument exists, updates `[...]` with `short_title` (or a clean
/// ≤ 55-char truncation of `full_title` when `short_title` is `None` and the existing `[...]` is
/// empty or sample text like `Article Title`).
pub fn set_title(main: &str, full_title: &str, short_title: Option<&str>) -> Result<String, String> {
    let full = full_title.trim();
    if !balanced(full) {
        return Err("大括號 { } 沒有成對".into());
    }
    if full.contains("\\end{") && !full.contains("\\begin{") {
        return Err("內容不能有多出來的 \\end{…}".into());
    }
    let explicit_short = short_title.map(str::trim).filter(|s| !s.is_empty());
    if let Some(st) = explicit_short {
        if !balanced(st) {
            return Err("大括號 { } 沒有成對".into());
        }
        if st.contains("\\end{") && !st.contains("\\begin{") {
            return Err("內容不能有多出來的 \\end{…}".into());
        }
    }
    let m = masked(main);
    let limit = front_limit(&m);
    let parts = command_parts(&m, "\\title", limit);
    let (opt_r, body_r) = parts.first().cloned().ok_or("main.tex 裡找不到這個欄位")?;
    let mut out = main.to_string();
    let inner = if main[body_r.clone()].contains('\n') {
        format!("\n{full}\n")
    } else {
        full.to_string()
    };
    out.replace_range(body_r, &inner);
    if let Some(opt_r) = opt_r {
        let existing = main[opt_r.clone()].trim();
        let new_short = if let Some(st) = explicit_short {
            Some(sanitize_short_title(st))
        } else if existing.is_empty() || is_sample_text(existing) {
            Some(derive_short_title(full, 55))
        } else {
            None
        };
        if let Some(st) = new_short {
            out.replace_range(opt_r, &st);
        }
    }
    Ok(out)
}

/// Set the paper's keywords field (joined by `", "`).
pub fn set_keywords(main: &str, keywords: &[String]) -> Result<String, String> {
    let joined = keywords
        .iter()
        .map(|k| k.trim())
        .filter(|k| !k.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    set_field(main, "keywords", 0, &joined)
}

/// main.tex with one field's content replaced. A missing abstract is added
/// after \maketitle (or at the start of the document).
pub fn set_field(main: &str, field: &str, index: usize, value: &str) -> Result<String, String> {
    if !FIELDS.contains(&field) {
        return Err("unknown field".into());
    }
    let value = value.trim();
    if !balanced(value) {
        return Err("大括號 { } 沒有成對".into());
    }
    if value.contains("\\end{") && !value.contains("\\begin{") {
        return Err("內容不能有多出來的 \\end{…}".into());
    }
    let m = masked(main);
    if field == "title" {
        let limit = front_limit(&m);
        let parts = command_parts(&m, "\\title", limit);
        if let Some((opt_r, body_r)) = parts.get(index).cloned() {
            let mut out = main.to_string();
            let inner = if main[body_r.clone()].contains('\n') {
                format!("\n{value}\n")
            } else {
                value.to_string()
            };
            out.replace_range(body_r, &inner);
            if let Some(opt_r) = opt_r {
                let existing = main[opt_r.clone()].trim();
                if existing.is_empty() || is_sample_text(existing) {
                    out.replace_range(opt_r, &derive_short_title(value, 55));
                }
            }
            return Ok(out);
        }
        return Err("main.tex 裡找不到這個欄位".into());
    }
    let found = ranges(&m, field);
    if let Some(r) = found.get(index) {
        // multi-line blocks keep their own lines; one-liners stay on one line
        let inner = if main[r.clone()].contains('\n') { format!("\n{value}\n") } else { value.to_string() };
        return Ok(format!("{}{}{}", &main[..r.start], inner, &main[r.end..]));
    }
    if field == "abstract" && found.is_empty() {
        let at = m.find("\\maketitle").map(|i| i + "\\maketitle".len())
            .or_else(|| m.find("\\begin{document}").map(|i| i + "\\begin{document}".len()))
            .ok_or("main.tex 沒有 \\begin{document}")?;
        return Ok(format!("{}\n\n\\begin{{abstract}}\n{value}\n\\end{{abstract}}{}", &main[..at], &main[at..]));
    }
    Err("main.tex 裡找不到這個欄位".into())
}

/// Text a class's sample puts in a field (never the author's): Springer's showcase abstract,
/// `keyword1, Keyword2, …`, `Article Title`, `Short Title`, Elsevier's "Lorem ipsum".
pub fn is_sample_text(v: &str) -> bool {
    let t = v.to_lowercase();
    [
        "the abstract serves both as a general introduction",
        "keyword1",
        "lorem ipsum",
        "this is the abstract",
        "abstract text goes here",
        "article title",
        "short title",
    ]
    .iter()
    .any(|k| t.contains(k))
}

/// The file a field reads, when its whole content is `\input{sections/01-abstract}` (safe paths only).
pub fn input_file(value: &str) -> Option<String> {
    let f = value.trim().strip_prefix("\\input{")?.strip_suffix('}')?.trim();
    let rel = if f.ends_with(".tex") { f.to_string() } else { format!("{f}.tex") };
    (!rel.is_empty() && !rel.contains("..") && !rel.starts_with('/') && !rel.contains('\\')).then_some(rel)
}

/// [`fields`], with a field that only `\input`s a file shown as that file's text.
pub fn fields_in(dir: &std::path::Path, main: &str) -> Vec<Field> {
    fields(main)
        .into_iter()
        .map(|mut f| {
            if let Some(rel) = input_file(&f.value) {
                f.value = std::fs::read_to_string(dir.join(rel)).map(|t| t.trim().to_string()).unwrap_or_default();
            }
            f
        })
        .collect()
}

/// [`set_field`] for a paper folder: a field that `\input`s a file gets the file written instead
/// (main.tex unchanged, the author's layout kept). Returns the new main.tex.
pub fn set_field_in(dir: &std::path::Path, main: &str, field: &str, index: usize, value: &str) -> Result<String, String> {
    let current = fields(main).into_iter().filter(|f| f.field == field).nth(index);
    if let Some(rel) = current.and_then(|f| input_file(&f.value)) {
        if !balanced(value.trim()) {
            return Err("大括號 { } 沒有成對".into());
        }
        std::fs::write(dir.join(rel), format!("{}\n", value.trim())).map_err(|e| e.to_string())?;
        return Ok(main.to_string());
    }
    set_field(main, field, index, value)
}

// ── 雙盲：盲審版 ──────────────────────────────────────────

/// The convention of a hand-set double-blind main.tex: `\blinded{full}{blinded}` picks one text,
/// `\blindmode` (defined before the class) picks the blinded build.
pub const BLINDED_MACRO: &str = "\\providecommand{\\blinded}[2]{\\ifdefined\\blindmode #2\\else #1\\fi}";

/// Is the author block already switched by `\blindmode` (`\ifdefined\blindmode\else … \fi`)?
pub fn has_blind_switch(main: &str) -> bool {
    // in the document, not the `\blinded` macro's definition in the preamble
    let m = masked(main);
    let body = m.find("\\begin{document}").unwrap_or(0);
    m[body..].contains("\\ifdefined\\blindmode")
}

/// The commands of the title block that name people (cut whole in the blinded build).
const IDENTIFYING: &[&str] = &["\\author", "\\affil", "\\address", "\\institute", "\\email", "\\equalcont", "\\IEEEauthorblockN", "\\IEEEauthorblockA", "\\orcid", "\\corref", "\\ead", "\\fntext", "\\cortext", "\\thanks"];

/// Ranges of whole commands `\cmd*[opt]{…}` (with any further `{…}` groups) in the title block.
fn whole_commands(m: &str, cmd: &str, limit: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let b = m.as_bytes();
    let mut at = 0;
    while at < limit
        && let Some(i) = m[at..limit].find(cmd)
    {
        let start = at + i;
        let mut j = start + cmd.len();
        at = j;
        if m[j..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        while j < limit && (b[j] == b'*' || b[j] == b' ') {
            j += 1;
        }
        while j < limit && b[j] == b'[' {
            match m[j..limit].find(']') {
                Some(e) => j += e + 1,
                None => break,
            }
        }
        let mut end = None;
        while j < limit && b[j] == b'{' {
            match group_end(m, j) {
                Some(e) => {
                    end = Some(e);
                    j = e;
                }
                None => break,
            }
        }
        if let Some(e) = end {
            out.push(start..e);
            at = e;
        }
    }
    out
}

/// main.tex for the blinded build: `\blindmode` on, the `\blinded` macro available, and, unless the
/// author block is already switched by `\blindmode`, every author / affiliation / e-mail command of the
/// title block cut out. The rest of the file is kept byte for byte.
pub fn blind_main(main: &str) -> String {
    let mut out = main.to_string();
    if !has_blind_switch(main) {
        let m = masked(main);
        let limit = front_limit(&m);
        let mut cuts: Vec<Range<usize>> = IDENTIFYING.iter().flat_map(|c| whole_commands(&m, c, limit)).collect();
        // the title block only: from \begin{document} or the first \title (classes that take authors in the preamble)
        cuts.sort_by_key(|r| r.start);
        let mut merged: Vec<Range<usize>> = Vec::new();
        for r in cuts {
            match merged.last_mut() {
                Some(l) if r.start < l.end => l.end = l.end.max(r.end),
                _ => merged.push(r),
            }
        }
        for r in merged.into_iter().rev() {
            out.replace_range(r, "");
        }
    }
    let defs = if masked(&out).contains("\\blinded") && !masked(&out).contains("\\newcommand{\\blinded}") { format!("\\def\\blindmode{{}}\n{BLINDED_MACRO}\n") } else { "\\def\\blindmode{}\n".to_string() };
    defs + &out
}

/// Strings of `people` (names, e-mails, organisations) that a blinded PDF's text still has.
pub fn identity_leaks(pdf_text: &str, strings: &[String]) -> Vec<String> {
    let flat: String = pdf_text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let mut out: Vec<String> = strings
        .iter()
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| s.chars().filter(|c| c.is_alphanumeric()).count() >= 4 && flat.contains(&s.to_lowercase()))
        .collect();
    out.sort();
    out.dedup();
    out
}

// ── Springer Nature backmatter / Declarations & Bib cleanup ──

/// Springer Nature / JIIM backmatter declarations & acknowledgements.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Declarations {
    #[serde(default)]
    pub acknowledgements: String,
    #[serde(default)]
    pub funding: String,
    #[serde(default)]
    pub competing_interests: String,
    #[serde(default)]
    pub ethics_approval: String,
    #[serde(default)]
    pub consent_to_participate: String,
    #[serde(default)]
    pub consent_to_publish: String,
    #[serde(default)]
    pub data_availability: String,
    #[serde(default)]
    pub code_availability: String,
    #[serde(default)]
    pub author_contributions: String,
}

/// If `s` (trimmed) is a single `\blinded{full}{blinded}` call, returns `Some(full)`.
fn unwrap_blinded(s: &str) -> Option<&str> {
    let rest = s.strip_prefix("\\blinded")?;
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    if b.get(i) != Some(&b'{') {
        return None;
    }
    let end1 = group_end(rest, i)?;
    let first = &rest[i + 1..end1 - 1];
    let mut j = end1;
    while j < b.len() && b[j].is_ascii_whitespace() {
        j += 1;
    }
    if b.get(j) != Some(&b'{') {
        return None;
    }
    let end2 = group_end(rest, j)?;
    if !rest[end2..].trim().is_empty() {
        return None;
    }
    Some(first)
}

/// True when a declaration body is empty, a bracketed template placeholder (`[Funding.]`,
/// `\blinded{[Ethics Approval.]}{Removed for blind review.}`), or Springer sample boilerplate.
pub fn is_placeholder_declaration(s: &str) -> bool {
    let live = masked(s);
    let t = live.trim();
    if t.is_empty() {
        return true;
    }
    if let Some(inner) = unwrap_blinded(t) {
        return is_placeholder_declaration(inner);
    }
    if t.starts_with('[') && t.ends_with(']') && !t[1..t.len() - 1].contains('[') {
        return true;
    }
    let low = t.to_lowercase();
    [
        "acknowledgements are not compulsory",
        "some journals require declarations to be submitted",
        "if your article has accompanying supplementary file",
        "to be completed",
        "not yet filled",
        "insert your",
        "placeholder",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn decl_field_for_heading<'a>(heading: &str, decl: &'a Declarations) -> Option<(&'static str, &'a str, bool)> {
    let h = crate::text::strip_latex(heading).trim().to_lowercase();
    if h.contains("acknowledg") {
        Some(("acknowledgements", &decl.acknowledgements, true))
    } else if h.contains("funding") {
        Some(("funding", &decl.funding, true))
    } else if h.contains("competing interest") || h.contains("conflict of interest") || h.contains("conflicts of interest") || h.contains("financial interest") {
        Some(("competing_interests", &decl.competing_interests, false))
    } else if h.contains("ethic") || h.contains("institutional review") {
        Some(("ethics_approval", &decl.ethics_approval, true))
    } else if h.contains("consent to participate") || h.contains("informed consent") {
        Some(("consent_to_participate", &decl.consent_to_participate, false))
    } else if h.contains("consent to publish") || h.contains("consent for publication") {
        Some(("consent_to_publish", &decl.consent_to_publish, false))
    } else if h.contains("data availability") || h.contains("availability of data") {
        Some(("data_availability", &decl.data_availability, false))
    } else if h.contains("code availability") {
        Some(("code_availability", &decl.code_availability, false))
    } else if h.contains("author contribution") {
        Some(("author_contributions", &decl.author_contributions, true))
    } else {
        None
    }
}

fn format_decl_body(key: &str, text: &str, identifying: bool, anonymous: bool) -> String {
    let t = text.trim();
    if !anonymous || t.contains("\\blinded{") {
        return t.to_string();
    }
    // A public keyword list cannot reliably recognise the author’s institution,
    // dataset name or repository URL. Blind this statement in the anonymous copy.
    let should_blind = identifying || key == "data_availability";
    if should_blind {
        format!("\\blinded{{{t}}}{{Removed for blind review.}}")
    } else {
        t.to_string()
    }
}

/// Find every `\bmhead{Heading}` from `from` onwards: returns `(cmd_start, cmd_end, heading)`.
fn bmheads(m: &str, from: usize) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let b = m.as_bytes();
    let mut at = from;
    while at < m.len()
        && let Some(i) = m[at..].find("\\bmhead")
    {
        let start = at + i;
        let mut j = start + "\\bmhead".len();
        at = j;
        if b.get(j).is_some_and(u8::is_ascii_alphabetic) {
            continue;
        }
        while j < m.len() && (b[j] == b'*' || b[j].is_ascii_whitespace()) {
            j += 1;
        }
        if b.get(j) == Some(&b'{') {
            if let Some(end) = group_end(m, j) {
                out.push((start, end, m[j + 1..end - 1].trim().to_string()));
                at = end;
            }
        }
    }
    out
}

/// Find the earliest command boundary at or after `from` in masked TeX `m`.
fn next_backmatter_boundary(m: &str, from: usize) -> usize {
    const BOUNDARIES: &[&str] = &[
        "\\bmhead",
        "\\section",
        "\\bibliography",
        "\\bibliographystyle",
        "\\printbibliography",
        "\\begin{thebibliography}",
        "\\begin{appendices}",
        "\\appendix",
        "\\end{document}",
    ];
    let b = m.as_bytes();
    let mut best = m.len();
    for pat in BOUNDARIES {
        let mut at = from;
        while at < best
            && let Some(i) = m[at..best].find(pat)
        {
            let pos = at + i;
            let after = pos + pat.len();
            let boundary_ok = pat.ends_with('}') || !b.get(after).is_some_and(u8::is_ascii_alphabetic);
            if boundary_ok {
                best = pos;
                break;
            }
            at = after;
        }
    }
    best
}

/// Walk backwards from `delim_start` across trailing blank lines and `%` comment-only lines so
/// comments immediately preceding `\bibliography` or `\end{document}` are preserved verbatim.
fn trim_trailing_comments(src: &str, start: usize, delim_start: usize) -> usize {
    let mut cut = delim_start;
    while cut > start {
        let line_start = src[start..cut].rfind('\n').map(|i| start + i + 1).unwrap_or(start);
        let line = &src[line_start..cut];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('%') {
            cut = if line_start > start { line_start - 1 } else { start };
        } else {
            break;
        }
    }
    // Keep the newline right after the last non-blank line if present, or stay at `cut`.
    if cut < delim_start && src.as_bytes()[cut] == b'\n' {
        cut
    } else {
        cut
    }
}

/// Apply Springer Nature backmatter declarations & acknowledgements to `main.tex`.
/// - Updates each existing `\bmhead{Heading}` block when its body is empty/placeholder (or when
///   `overwrite_non_placeholder` is `true`).
/// - Inserts missing `\bmhead{Data Availability}` and/or `\bmhead{Code Availability}` right before
///   `\bmhead{Author Contributions}` (or before `\bibliography` / `\end{document}`) when the file
///   uses Springer `\bmhead` / `\section*{Declarations}` blocks.
/// - When `anonymous` is `true`, wraps identifying statements (`Acknowledgements`, `Funding`,
///   `Ethics Approval`, `Author Contributions`, and `Data Availability` if it names an institution)
///   in `\blinded{<text>}{Removed for blind review.}` and ensures [`BLINDED_MACRO`] is defined.
pub fn apply_declarations(main: &str, decl: &Declarations, anonymous: bool, overwrite_non_placeholder: bool) -> String {
    let m = masked(main);
    let scan_from = m.find("\\backmatter").or_else(|| m.find("\\begin{document}")).unwrap_or(0);
    let heads = bmheads(&m, scan_from);

    let mut seen: HashSet<&'static str> = HashSet::new();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (_cmd_start, cmd_end, heading) in &heads {
        let Some((key, val, identifying)) = decl_field_for_heading(heading, decl) else {
            continue;
        };
        seen.insert(key);
        if val.trim().is_empty() {
            continue;
        }
        let delim = next_backmatter_boundary(&m, *cmd_end);
        let body_end = trim_trailing_comments(main, *cmd_end, delim);
        let existing = &main[*cmd_end..body_end];
        if !overwrite_non_placeholder && !is_placeholder_declaration(existing) {
            continue;
        }
        let formatted = format_decl_body(key, val, identifying, anonymous);
        let sep_after = if body_end < main.len() && main[body_end..].starts_with('\n') { "" } else { "\n" };
        edits.push((*cmd_end..body_end, format!("\n{formatted}\n{sep_after}")));
    }

    let mut out = main.to_string();
    for (range, rep) in edits.into_iter().rev() {
        out.replace_range(range, &rep);
    }

    // Insert missing Data Availability / Code Availability under Springer Declarations.
    let m2 = masked(&out);
    let has_springer_decl = m2.contains("\\section*{Declarations}") || !heads.is_empty();
    if has_springer_decl {
        let mut insert_block = String::new();
        if !seen.contains("data_availability") && !decl.data_availability.trim().is_empty() {
            let body = format_decl_body("data_availability", &decl.data_availability, false, anonymous);
            insert_block += &format!("\\bmhead{{Data Availability}}\n{body}\n\n");
        }
        if !seen.contains("code_availability") && !decl.code_availability.trim().is_empty() {
            let body = format_decl_body("code_availability", &decl.code_availability, false, anonymous);
            insert_block += &format!("\\bmhead{{Code Availability}}\n{body}\n\n");
        }
        if !insert_block.is_empty() {
            let scan2 = m2.find("\\backmatter").or_else(|| m2.find("\\begin{document}")).unwrap_or(0);
            let heads2 = bmheads(&m2, scan2);
            let at = heads2
                .iter()
                .find(|(_, _, h)| crate::text::strip_latex(h).to_lowercase().contains("author contribution"))
                .map(|(s, _, _)| *s)
                .unwrap_or_else(|| {
                    let tail_from = m2
                        .find("\\section*{Declarations}")
                        .map(|i| i + "\\section*{Declarations}".len())
                        .unwrap_or(scan2);
                    let raw_end = ["\\bibliography", "\\bibliographystyle", "\\printbibliography", "\\begin{thebibliography}", "\\end{document}"]
                        .iter()
                        .filter_map(|k| m2[tail_from..].find(k).map(|i| tail_from + i))
                        .min()
                        .unwrap_or(out.len());
                    // Walk back over comment-only lines right before \bibliography so they stay above it.
                    let mut pos = raw_end;
                    while pos > tail_from {
                        let ls = out[tail_from..pos].rfind('\n').map(|i| tail_from + i + 1).unwrap_or(tail_from);
                        let line = out[ls..pos].trim();
                        if line.is_empty() || line.starts_with('%') {
                            pos = if ls > tail_from { ls - 1 } else { tail_from };
                        } else {
                            break;
                        }
                    }
                    if pos < out.len() && out.as_bytes()[pos] == b'\n' {
                        pos + 1
                    } else {
                        pos
                    }
                });
            let prefix = if at > 0 && !out[..at].ends_with("\n\n") {
                if out[..at].ends_with('\n') { "\n" } else { "\n\n" }
            } else {
                ""
            };
            out.insert_str(at, &format!("{prefix}{insert_block}"));
        }
    }

    // Ensure \blinded macro is defined when we emit \blinded{...} calls.
    if anonymous && out.contains("\\blinded{") && !masked(&out).contains("{\\blinded}") {
        if let Some(dc) = masked(&out).find("\\documentclass") {
            let eol = out[dc..].find('\n').map(|i| dc + i + 1).unwrap_or(out.len());
            out.insert_str(eol, &format!("{BLINDED_MACRO}% \\blinded{{full}}{{blinded}}: the blinded build defines \\blindmode\n"));
        }
    }

    out
}

/// If `\bibliography{sn-bibliography,pc-refs}` lists `sn-bibliography` alongside another `.bib`
/// stem, drops `sn-bibliography` whenever `dir/sn-bibliography.bib` does not exist OR is only the
/// unmodified Springer sample (`bib1`..`bib13`) with none of its keys cited in the paper.
pub fn clean_unused_bib(dir: &Path, main: &str) -> String {
    let sn_bib = dir.join("sn-bibliography.bib");
    if sn_bib.exists() {
        let content = std::fs::read_to_string(&sn_bib).unwrap_or_default();
        let is_springer_sample = content.contains("bib1,") && (content.contains("Campbell") || content.contains("Hamburger") || content.contains("Slifka"));
        if !is_springer_sample {
            return main.to_string();
        }
        let all_tex: String = crate::open::source_files(dir)
            .into_iter()
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .collect::<Vec<_>>()
            .join("\n");
        let cites_sample = (1..=13).any(|n| all_tex.contains(&format!("bib{n}}}") ) || all_tex.contains(&format!("bib{n},")));
        if cites_sample {
            return main.to_string();
        }
    }
    let m = masked(main);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut at = 0;
    while at < m.len()
        && let Some(i) = m[at..].find("\\bibliography")
    {
        let start = at + i;
        let mut j = start + "\\bibliography".len();
        at = j;
        if m.as_bytes().get(j).is_some_and(u8::is_ascii_alphabetic) {
            continue;
        }
        while j < m.len() && m.as_bytes()[j].is_ascii_whitespace() {
            j += 1;
        }
        if m.as_bytes().get(j) == Some(&b'{') {
            if let Some(end) = group_end(&m, j) {
                let inner = &main[j + 1..end - 1];
                let stems: Vec<&str> = inner.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
                let has_sn = stems.iter().any(|s| *s == "sn-bibliography");
                let kept: Vec<&str> = stems.into_iter().filter(|s| *s != "sn-bibliography").collect();
                if has_sn && !kept.is_empty() {
                    edits.push((j + 1..end - 1, kept.join(",")));
                }
                at = end;
            }
        }
    }
    let mut out = main.to_string();
    for (r, rep) in edits.into_iter().rev() {
        out.replace_range(r, &rep);
    }
    out
}

// ── Backmatter & front-extra editing / normalization ────────────────────────

fn line_start_at(s: &str, at: usize) -> usize {
    s[..at.min(s.len())].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end_at(s: &str, at: usize) -> usize {
    let at = at.min(s.len());
    s[at..].find('\n').map_or(s.len(), |i| at + i + 1)
}

/// Top-level section `\input{sections/...}` / `\include{...}` spans in the document body
/// (excluding `\abstract{\input{...}}` which is inside braces, i.e., `depth_at > 0`).
fn body_section_inputs(m: &str) -> Vec<Range<usize>> {
    let Some(doc_idx) = m.find("\\begin{document}") else {
        return vec![];
    };
    let body = doc_idx + "\\begin{document}".len();
    let end = m.rfind("\\end{document}").unwrap_or(m.len());
    let mut out = Vec::new();
    for cmd in ["\\input{sections/", "\\include{"] {
        let mut at = body;
        while at < end
            && let Some(rel) = m[at..end].find(cmd)
        {
            let start = at + rel;
            let brace = start + if cmd.starts_with("\\input") { "\\input".len() } else { "\\include".len() };
            if depth_at(m, start) == 0 {
                if let Some(ge) = group_end(m, brace) {
                    out.push(start..ge);
                    at = ge;
                    continue;
                }
            }
            at = start + cmd.len();
        }
    }
    out.sort_by_key(|r| r.start);
    out
}

/// Earliest bibliography / end-of-document marker at or after `from` in masked TeX `m`.
/// When `include_bib` is `true`, stops at `\bibliography`, `\bibliographystyle`,
/// `\printbibliography`, `\begin{thebibliography}`, or `\end{document}`.
/// When `include_bib` is `false`, stops only at `\end{document}`.
fn back_region_end(main: &str, m: &str, from: usize, stop_at_bib: bool) -> usize {
    let markers: &[&str] = if stop_at_bib {
        &[
            "\\bibliographystyle",
            "\\bibliography",
            "\\printbibliography",
            "\\begin{thebibliography}",
            "\\end{document}",
        ]
    } else {
        &["\\end{document}"]
    };
    let b = m.as_bytes();
    let mut best = m.len();
    for pat in markers {
        let mut at = from;
        while at < best
            && let Some(i) = m[at..best].find(pat)
        {
            let pos = at + i;
            let after = pos + pat.len();
            let boundary_ok = pat.ends_with('}') || !b.get(after).is_some_and(u8::is_ascii_alphabetic);
            if boundary_ok {
                best = pos;
                break;
            }
            at = after;
        }
    }
    // Preserve leading comment lines immediately before `\bibliography` / `\end{document}`.
    let mut pos = line_start_at(main, best);
    while pos > from {
        let prev_end = pos - 1; // points to `\n`
        let prev_start = line_start_at(main, prev_end);
        let prev_line = main[prev_start..prev_end].trim();
        if prev_line.starts_with('%') {
            pos = prev_start;
        } else {
            break;
        }
    }
    pos
}

/// End byte of the title-block fields/commands (including `\maketitle`, `\abstract`, `\keywords`,
/// `\begin{abstract}...\end{abstract}`, `\begin{IEEEkeywords}...\end{IEEEkeywords}`, etc.)
/// inside the document body up to `limit`.
fn front_fields_end(main: &str, m: &str, body: usize, limit: usize) -> usize {
    let mut max_end = line_end_at(main, body);
    const FRONT_CMDS: &[&str] = &[
        "\\title",
        "\\author",
        "\\affil",
        "\\address",
        "\\institute",
        "\\email",
        "\\equalcont",
        "\\IEEEauthorblockN",
        "\\IEEEauthorblockA",
        "\\orcid",
        "\\corref",
        "\\ead",
        "\\fntext",
        "\\cortext",
        "\\thanks",
        "\\abstract",
        "\\keywords",
        "\\date",
        "\\pacs",
    ];
    for cmd in FRONT_CMDS {
        for r in whole_commands(m, cmd, limit) {
            if r.start >= body {
                max_end = max_end.max(line_end_at(main, r.end));
            }
        }
    }
    for env in ["abstract", "keywords", "IEEEkeywords", "frontmatter"] {
        let close = format!("\\end{{{env}}}");
        for r in env_ranges(m, env, limit) {
            if r.start >= body {
                let end = (r.end + close.len()).min(limit);
                max_end = max_end.max(line_end_at(main, end));
            }
        }
    }
    for bare in ["\\maketitle", "\\IEEEdisplaynontitleabstractindextext", "\\IEEEpeerreviewmaketitle"] {
        let mut at = body;
        while at < limit
            && let Some(i) = m[at..limit].find(bare)
        {
            let pos = at + i;
            let end = pos + bare.len();
            if !m.as_bytes().get(end).is_some_and(u8::is_ascii_alphabetic) {
                max_end = max_end.max(line_end_at(main, end));
            }
            at = end;
        }
    }
    // If a `\fi` immediately closes a `\ifdefined\blindmode` author block, keep it with front fields.
    while max_end < limit {
        let nl = line_end_at(main, max_end);
        let t = m[max_end..nl].trim();
        if t.is_empty() || t == "\\fi" {
            if t == "\\fi" {
                max_end = nl;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    max_end.min(limit)
}

/// Span of a misplaced `\backmatter` / `\bmhead` / `\section*{Declarations}` block that sits in
/// the document body BEFORE the first `\input{sections/...}` (legacy bug when `insert_block`
/// appended sections after `\backmatter`).
fn misplaced_backmatter_span(main: &str, m: &str) -> Option<Range<usize>> {
    let inputs = body_section_inputs(m);
    let first_sec = inputs.first()?;
    let body = m.find("\\begin{document}").map(|i| i + "\\begin{document}".len())?;
    let limit = line_start_at(main, first_sec.start);
    if limit <= body {
        return None;
    }
    const BACK_START: &[&str] = &["\\backmatter", "\\bmhead", "\\section*{Declarations}"];
    let b = m.as_bytes();
    let mut earliest: Option<usize> = None;
    for pat in BACK_START {
        let mut at = body;
        while at < limit
            && let Some(i) = m[at..limit].find(pat)
        {
            let pos = at + i;
            let after = pos + pat.len();
            let ok = pat.ends_with('}') || !b.get(after).is_some_and(u8::is_ascii_alphabetic);
            if ok && depth_at(m, pos) == 0 {
                earliest = Some(earliest.map_or(pos, |e| e.min(pos)));
                break;
            }
            at = after;
        }
    }
    let start = line_start_at(main, earliest?);
    Some(start..limit)
}

/// Raw editable backmatter TeX in `main.tex`: everything between the last `\input{sections/...}`
/// (or the title block if no sections exist) and `\bibliography` / `\printbibliography` /
/// `\end{document}`. Does not include `\bibliography{...}` or `\end{document}`.
pub fn back_tex(main: &str) -> String {
    let m = masked(main);
    let Some(doc) = m.find("\\begin{document}") else {
        return String::new();
    };
    let body = doc + "\\begin{document}".len();
    let inputs = body_section_inputs(&m);
    let start = if let Some(last) = inputs.last() {
        line_end_at(main, last.end)
    } else {
        let doc_end = m.rfind("\\end{document}").unwrap_or(m.len());
        front_fields_end(main, &m, body, doc_end)
    };
    let end = back_region_end(main, &m, start, true);
    if end <= start {
        return String::new();
    }
    main[start..end].trim().to_string()
}

/// Any extra non-field TeX in the document body after the title block (`\title`, `\author`,
/// `\abstract`, `\keywords`, `\maketitle`, etc.) and before the first section input.
pub fn front_extra(main: &str) -> String {
    let m = masked(main);
    let Some(doc) = m.find("\\begin{document}") else {
        return String::new();
    };
    let body = doc + "\\begin{document}".len();
    let inputs = body_section_inputs(&m);
    let Some(first) = inputs.first() else {
        return String::new();
    };
    let limit = line_start_at(main, first.start);
    if limit <= body {
        return String::new();
    }
    let start = front_fields_end(main, &m, body, limit);
    if limit <= start {
        return String::new();
    }
    let slice = &main[start..limit];
    // Ignore pure comment / blank lines so clean templates report empty front_extra.
    let has_code = m[start..limit].lines().any(|l| !l.trim().is_empty());
    if !has_code {
        return String::new();
    }
    slice.trim().to_string()
}

/// If a legacy `main.tex` has `\backmatter` / `\bmhead` / `\section*{Declarations}` BEFORE the
/// first `\input{sections/...}`, move that block cleanly to AFTER the last `\input{sections/...}`
/// (before `\bibliography` / `\printbibliography` / `\end{document}`).
pub fn normalize_backmatter_order_str(main: &str) -> String {
    let m = masked(main);
    let Some(misplaced) = misplaced_backmatter_span(main, &m) else {
        return main.to_string();
    };
    let chunk = main[misplaced.clone()].trim().to_string();
    if chunk.is_empty() {
        return main.to_string();
    }
    // Remove misplaced block from before the first section.
    let mut out = main.to_string();
    out.replace_range(misplaced, "");
    // Re-locate insertion point after the last section input (and before bibliography).
    let m2 = masked(&out);
    let inputs = body_section_inputs(&m2);
    let Some(last) = inputs.last() else {
        return main.to_string();
    };
    let after_secs = line_end_at(&out, last.end);
    let region_end = back_region_end(&out, &m2, after_secs, true);
    let existing = out[after_secs..region_end].trim();
    let combined = if existing.is_empty() {
        chunk
    } else if existing.contains("\\backmatter") && chunk.starts_with("\\backmatter") {
        let rest = chunk.trim_start_matches("\\backmatter").trim();
        if rest.is_empty() { existing.to_string() } else { format!("{existing}\n\n{rest}") }
    } else {
        format!("{chunk}\n\n{existing}")
    };
    let rep = format!("\n{combined}\n\n");
    out.replace_range(after_secs..region_end, &rep);
    out
}

/// Replace the backmatter region in `main.tex` (everything between the last section `\input` and
/// `\bibliography` / `\printbibliography` / `\end{document}`).
/// - Empty `new_back` cleanly deletes the backmatter/declarations block (and any misplaced
///   `\backmatter` before the sections) while preserving `\bibliography{...}` and `\end{document}`.
/// - Non-empty `new_back` updates the backmatter region (and removes any misplaced `\backmatter`
///   before the sections).
pub fn update_back_str(main: &str, new_back: &str) -> Result<String, String> {
    let trimmed = new_back.trim();
    if !trimmed.is_empty() {
        if !balanced(trimmed) {
            return Err("大括號 { } 沒有成對".into());
        }
        if trimmed.contains("\\end{") && !trimmed.contains("\\begin{") {
            return Err("內容不能有多出來的 \\end{…}".into());
        }
    }
    // First remove any misplaced \backmatter / Declarations block sitting before the first section.
    let mut out = main.to_string();
    let m0 = masked(&out);
    if let Some(misplaced) = misplaced_backmatter_span(&out, &m0) {
        out.replace_range(misplaced, "");
    }

    let m = masked(&out);
    let doc = m.find("\\begin{document}").ok_or("main.tex 沒有 \\begin{document}")?;
    let body = doc + "\\begin{document}".len();
    let inputs = body_section_inputs(&m);
    let start = if let Some(last) = inputs.last() {
        line_end_at(&out, last.end)
    } else {
        let doc_end = m.rfind("\\end{document}").unwrap_or(m.len());
        front_fields_end(&out, &m, body, doc_end)
    };
    let new_m = masked(trimmed);
    let includes_bib = new_m.contains("\\bibliography")
        || new_m.contains("\\printbibliography")
        || new_m.contains("\\begin{thebibliography}");
    let end = back_region_end(&out, &m, start, !includes_bib);
    if end < start {
        return Err("無法定位 main.tex 的結尾區塊".into());
    }
    let replacement = if trimmed.is_empty() {
        String::new()
    } else {
        let lead = if start > 0 && out[..start].ends_with("\n\n") { "" } else { "\n" };
        format!("{lead}{trimmed}\n\n")
    };
    out.replace_range(start..end, &replacement);
    Ok(out)
}

/// Find `needle` inside `haystack` (exact match first, then trimmed-line tolerant match),
/// returning the byte range in `haystack`.
fn find_snippet_range(haystack: &str, needle: &str) -> Option<Range<usize>> {
    let n = needle.trim();
    if n.is_empty() {
        return None;
    }
    if let Some(pos) = haystack.find(needle) {
        return Some(pos..pos + needle.len());
    }
    if let Some(pos) = haystack.find(n) {
        return Some(pos..pos + n.len());
    }
    // Line-by-line trimmed match (tolerates CRLF / trailing spaces).
    let n_lines: Vec<&str> = n.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if n_lines.is_empty() {
        return None;
    }
    let mut h_lines: Vec<(usize, usize, &str)> = Vec::new();
    let mut off = 0;
    for raw_line in haystack.split_inclusive('\n') {
        let end = off + raw_line.len();
        let t = raw_line.trim();
        if !t.is_empty() {
            h_lines.push((off, end, t));
        }
        off = end;
    }
    if h_lines.len() < n_lines.len() {
        return None;
    }
    for w in h_lines.windows(n_lines.len()) {
        if w.iter().zip(&n_lines).all(|((_, _, hl), nl)| hl == nl) {
            return Some(w[0].0..w[w.len() - 1].1);
        }
    }
    None
}

/// Edit or delete a specific TeX snippet inside the editable `front_extra` or `back` regions of
/// `main.tex`. Never modifies preamble, `\begin{document}`, `\end{document}`, section `\input`
/// lines, or `\bibliography` commands.
pub fn edit_main_snippet(main: &str, remove: &str, replace: Option<&str>) -> Result<String, String> {
    let rem = remove.trim();
    if rem.is_empty() {
        return Err("要刪除或取代的內容不能空白".into());
    }
    let rep = replace.map(str::trim).unwrap_or("");
    if !rep.is_empty() {
        if !balanced(rep) {
            return Err("大括號 { } 沒有成對".into());
        }
        if rep.contains("\\end{") && !rep.contains("\\begin{") {
            return Err("內容不能有多出來的 \\end{…}".into());
        }
    }
    // Never allow deleting structural document/section/bibliography commands via snippet edit.
    let rem_m = masked(rem);
    for forbidden in ["\\begin{document}", "\\end{document}", "\\input{sections/", "\\bibliography{", "\\printbibliography"] {
        if rem_m.contains(forbidden) {
            return Err(format!("無法透過片段編輯移除 {forbidden}"));
        }
    }

    let m = masked(main);
    let doc = m.find("\\begin{document}").ok_or("main.tex 沒有 \\begin{document}")?;
    let body = doc + "\\begin{document}".len();
    let inputs = body_section_inputs(&m);

    // Build candidate editable regions: backmatter region first, then front-extra region.
    let mut regions: Vec<Range<usize>> = Vec::new();
    let back_start = if let Some(last) = inputs.last() {
        line_end_at(main, last.end)
    } else {
        let doc_end = m.rfind("\\end{document}").unwrap_or(m.len());
        front_fields_end(main, &m, body, doc_end)
    };
    let back_end = back_region_end(main, &m, back_start, true);
    if back_end > back_start {
        regions.push(back_start..back_end);
    }
    if let Some(first) = inputs.first() {
        let limit = line_start_at(main, first.start);
        let fe_start = front_fields_end(main, &m, body, limit);
        if limit > fe_start {
            regions.push(fe_start..limit);
        }
    }

    for reg in regions {
        let slice = &main[reg.clone()];
        if let Some(rel) = find_snippet_range(slice, remove) {
            let abs_start = reg.start + rel.start;
            let abs_end = reg.start + rel.end;
            let mut out = main.to_string();
            if rep.is_empty() {
                // Expand to full lines if nothing else sits on the start/end lines.
                let ls = line_start_at(&out, abs_start);
                let le = line_end_at(&out, abs_end);
                let cut = if out[ls..abs_start].trim().is_empty() && out[abs_end..le].trim().is_empty() {
                    // Also collapse a single extra blank line right after the deleted block.
                    let mut end = le;
                    if end < out.len() && out[end..].starts_with('\n') {
                        end += 1;
                    }
                    ls..end
                } else {
                    abs_start..abs_end
                };
                out.replace_range(cut, "");
            } else {
                out.replace_range(abs_start..abs_end, rep);
            }
            return Ok(out);
        }
    }
    Err("main.tex 的前後附錄區找不到指定內容".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const IEEE: &str = "\\documentclass[journal]{IEEEtran}\n\\begin{document}\n\\title{Old {\\LaTeX} Title}\n%\\title{commented}\n\\author{A.~One, \\IEEEmembership{Member, IEEE}\\thanks{T.}}\n\\maketitle\n\\begin{abstract}\nFirst.\nSecond.\n\\end{abstract}\n\\begin{IEEEkeywords}\nx, y\n\\end{IEEEkeywords}\n\\input{sections/01-intro}\n\\begin{abstract}not front\\end{abstract}\n\\end{document}\n";

    #[test]
    fn finds_ieee_fields_skipping_comments_and_body() {
        let f = fields(IEEE);
        let get = |k: &str| f.iter().filter(|x| x.field == k).map(|x| x.value.as_str()).collect::<Vec<_>>();
        assert_eq!(get("title"), ["Old {\\LaTeX} Title"]);
        assert_eq!(get("author"), ["A.~One, \\IEEEmembership{Member, IEEE}\\thanks{T.}"]);
        assert_eq!(get("abstract"), ["First.\nSecond."]);
        assert_eq!(get("keywords"), ["x, y"]);
    }

    #[test]
    fn edits_one_field_and_nothing_else() {
        let out = set_field(IEEE, "title", 0, "New Title").unwrap();
        assert_eq!(out, IEEE.replace("Old {\\LaTeX} Title", "New Title"));
        let out = set_field(IEEE, "abstract", 0, "Only one.").unwrap();
        assert!(out.contains("\\begin{abstract}\nOnly one.\n\\end{abstract}"));
        assert!(out.contains("not front"), "the body is untouched");
        assert!(set_field(IEEE, "title", 0, "Bad {").is_err());
    }

    #[test]
    fn springer_commands_and_repeated_authors() {
        let sn = "\\documentclass{sn-jnl}\n\\begin{document}\n\\title[Short]{Long Title}\n\\author*[1]{\\fnm{A} \\sur{One}}\\email{a@x}\n\\author[2]{\\fnm{B} \\sur{Two}}\n\\affil*[1]{\\orgname{U1}}\n\\abstract{Abs {text}.}\n\\keywords{k1, k2}\n\\maketitle\n\\input{sections/01-a}\n\\end{document}\n";
        let f = fields(sn);
        assert_eq!(f.iter().filter(|x| x.field == "author").count(), 2);
        assert_eq!(f.iter().find(|x| x.field == "title").unwrap().value, "Long Title");
        assert_eq!(f.iter().find(|x| x.field == "abstract").unwrap().value, "Abs {text}.");
        let out = set_field(sn, "author", 1, "\\fnm{C} \\sur{Three}").unwrap();
        assert!(out.contains("\\author[2]{\\fnm{C} \\sur{Three}}") && out.contains("\\author*[1]{\\fnm{A} \\sur{One}}"));
    }

    #[test]
    fn an_abstract_that_inputs_a_section_file_is_front_matter() {
        // a hand-set Springer main.tex: this used to panic (byte range past the front limit)
        let sn = "\\documentclass{sn-jnl}\n\\begin{document}\n\\title{T}\n\\abstract{\\input{sections/01-abstract}}\n\\keywords{k1, k2}\n\\maketitle\n\\input{sections/02-introduction}\n\\end{document}\n";
        let f = fields(sn);
        assert_eq!(f.iter().find(|x| x.field == "abstract").unwrap().value, "\\input{sections/01-abstract}");
        assert_eq!(f.iter().find(|x| x.field == "keywords").unwrap().value, "k1, k2");
        assert!(set_field(sn, "keywords", 0, "a, b").unwrap().contains("\\keywords{a, b}"));
    }

    #[test]
    fn adds_a_missing_abstract_after_maketitle() {
        let blank = "\\documentclass{article}\n\\title{T}\n\\author{}\n\\begin{document}\n\\maketitle\n\n\\input{sections/introduction}\n\\end{document}\n";
        let out = set_field(blank, "abstract", 0, "We show.").unwrap();
        assert!(out.contains("\\maketitle\n\n\\begin{abstract}\nWe show.\n\\end{abstract}\n\n\\input"), "{out}");
        // title in the preamble is found too
        assert_eq!(fields(blank).iter().find(|x| x.field == "title").unwrap().value, "T");
        assert_eq!(set_field(blank, "author", 0, "Me").unwrap(), blank.replace("\\author{}", "\\author{Me}"));
    }

    #[test]
    fn the_blinded_build_drops_people_and_keeps_the_rest() {
        let sn = "\\documentclass{sn-jnl}\n\\begin{document}\n\\title[Short]{Long Title}\n\\author*[1]{\\fnm{A} \\sur{One}}\\email{a@x.org}\n\\author[2]{\\fnm{B} \\sur{Two}}\n\\equalcont{Equal.}\n\\affil*[1]{\\orgdiv{D}, \\orgname{U1}}\n\\abstract{Abs.}\n\\keywords{k1}\n\\maketitle\n\\input{sections/01-a}\n\\bmhead{Acknowledgements}\n\\blinded{Thanks B.}{Removed.}\n\\end{document}\n";
        let b = blind_main(sn);
        assert!(b.starts_with("\\def\\blindmode{}\n\\providecommand{\\blinded}"), "{b}");
        for gone in ["\\author", "\\affil", "\\email", "\\equalcont", "One", "U1"] {
            assert!(!b.contains(gone), "{gone} in {b}");
        }
        for kept in ["\\title[Short]{Long Title}", "\\abstract{Abs.}", "\\keywords{k1}", "\\input{sections/01-a}", "\\blinded{Thanks B.}{Removed.}"] {
            assert!(b.contains(kept), "{kept} missing in {b}");
        }
        // the author's own convention: the author block is switched already, nothing is cut
        let own = "\\documentclass{sn-jnl}\n\\newcommand{\\blinded}[2]{\\ifdefined\\blindmode #2\\else #1\\fi}\n\\begin{document}\n\\ifdefined\\blindmode\\else\n\\author[1]{\\fnm{A} \\sur{One}}\n\\fi\n\\maketitle\n\\end{document}\n";
        assert_eq!(blind_main(own), format!("\\def\\blindmode{{}}\n{own}"));
        // the \blinded macro in the preamble is not a switched author block
        let made = format!("\\documentclass{{sn-jnl}}\n{BLINDED_MACRO}\n\\begin{{document}}\n\\author{{\\fnm{{A}} \\sur{{One}}}}\n\\maketitle\n\\end{{document}}\n");
        assert!(!has_blind_switch(&made) && !blind_main(&made).contains("One"));
        // IEEE: the block with its \thanks
        let ieee = blind_main(IEEE);
        assert!(!ieee.contains("A.~One") && ieee.contains("\\begin{abstract}"), "{ieee}");
        assert_eq!(identity_leaks("by A. One\nExample U  City", &["A. One".into(), "Nowhere U".into(), "B".into()]), ["A. One"]);
    }

    #[test]
    fn title_and_short_title_update_together() {
        assert!(is_sample_text("Article Title"));
        assert!(is_sample_text("Short Title"));
        let sn = "\\documentclass{sn-jnl}\n\\begin{document}\n\\title[Article Title]{Article Title}\n\\keywords{keyword1, Keyword2}\n\\maketitle\n\\end{document}\n";
        // Explicit short title updates both [Short] and {Full}
        let out = set_title(sn, "Uncertainty-Weighted Hip Fracture Detection on Pelvic Radiographs", Some("Uncertainty-Weighted Fracture Detection")).unwrap();
        assert!(out.contains("\\title[Uncertainty-Weighted Fracture Detection]{Uncertainty-Weighted Hip Fracture Detection on Pelvic Radiographs}"), "{out}");
        // None short_title replaces sample [Article Title] with <= 55 char derived short title
        let out2 = set_title(sn, "Deep Learning for Pelvic Radiograph Fracture Detection: A Multi-Center Retrospective Evaluation", None).unwrap();
        assert!(out2.contains("\\title[Deep Learning for Pelvic Radiograph Fracture Detection]{Deep Learning for Pelvic Radiograph Fracture Detection: A Multi-Center Retrospective Evaluation}"), "{out2}");
        // set_field("title") also replaces sample [Article Title] automatically
        let out3 = set_field(sn, "title", 0, "Calibrated Uncertainty Weighting for Multi-Label Chest Radiograph Classification in Clinical Practice").unwrap();
        assert!(!out3.contains("[Article Title]"), "{out3}");
        let opt_start = out3.find("\\title[").unwrap() + "\\title[".len();
        let opt_end = opt_start + out3[opt_start..].find(']').unwrap();
        let derived = &out3[opt_start..opt_end];
        assert!(derived.chars().count() <= 55 && !derived.is_empty(), "derived={derived:?}");
        // Existing custom [Short] is kept when set_title passes None
        let custom = sn.replace("[Article Title]", "[Custom Head]");
        let out4 = set_title(&custom, "Brand New Full Title", None).unwrap();
        assert!(out4.contains("\\title[Custom Head]{Brand New Full Title}"), "{out4}");
        // set_keywords joins cleanly
        let out5 = set_keywords(sn, &["Pelvic radiography".into(), "Hip fracture".into(), "Deep learning".into(), " ".into(), "Uncertainty estimation".into()]).unwrap();
        assert!(out5.contains("\\keywords{Pelvic radiography, Hip fracture, Deep learning, Uncertainty estimation}"), "{out5}");
    }

    #[test]
    fn declarations_replace_placeholders_insert_missing_and_blind_identifying() {
        assert!(is_placeholder_declaration(""));
        assert!(is_placeholder_declaration("  [Funding.]  "));
        assert!(is_placeholder_declaration("\\blinded{[Ethics Approval.]}{Removed for blind review.}"));
        assert!(is_placeholder_declaration("Acknowledgements are not compulsory."));
        assert!(!is_placeholder_declaration("The authors declare no competing interests."));
        assert!(!is_placeholder_declaration("\\blinded{Supported by Grant 999.}{Removed for blind review.}"));

        let sn = "\\documentclass[sn-vancouver-num]{sn-jnl}\n\\begin{document}\n\\title[T]{T}\n\\maketitle\n\\input{sections/01-intro}\n\\backmatter\n\n\\bmhead{Acknowledgements}\n\\blinded{[Acknowledgements.]}{Removed for blind review.}\n\n\\section*{Declarations}\n\n\\bmhead{Funding}\n\\blinded{[Funding.]}{Removed for blind review.}\n\n\\bmhead{Competing Interests}\nThe authors already wrote a real conflict statement.\n\n\\bmhead{Ethics Approval}\n\\blinded{[Ethics Approval.]}{Removed for blind review.}\n\n\\bmhead{Consent to Participate}\n[Consent to Participate.]\n\n\\bmhead{Consent to Publish}\n[Consent to Publish.]\n\n\\bmhead{Author Contributions}\n\\blinded{[Author Contributions.]}{Removed for blind review.}\n\n%% Keep this comment before bib\n\\bibliography{sn-bibliography,pc-refs}\n\\end{document}\n";

        let decl = Declarations {
            acknowledgements: "We thank the radiology department staff.".into(),
            funding: "This study was supported by Grant No. 999.".into(),
            competing_interests: "The authors declare no competing interests.".into(),
            ethics_approval: "Approved by the Institutional Review Board (IRB No. 999).".into(),
            consent_to_participate: "Informed consent was waived due to the retrospective design.".into(),
            consent_to_publish: "Not applicable.".into(),
            data_availability: "The dataset from Example City Hospital is available upon reasonable request.".into(),
            code_availability: "Source code will be made available upon publication.".into(),
            author_contributions: "E.-A.E. designed the methodology; M.L. performed clinical validation.".into(),
        };

        let out = apply_declarations(sn, &decl, true, false);
        assert!(out.contains(BLINDED_MACRO), "ensures \\blinded macro in preamble: {out}");
        assert!(out.contains("\\bmhead{Acknowledgements}\n\\blinded{We thank the radiology department staff.}{Removed for blind review.}"), "{out}");
        assert!(out.contains("\\bmhead{Funding}\n\\blinded{This study was supported by Grant No. 999.}{Removed for blind review.}"), "{out}");
        // Non-placeholder Competing Interests preserved when overwrite_non_placeholder == false
        assert!(out.contains("The authors already wrote a real conflict statement."), "{out}");
        assert!(out.contains("\\bmhead{Consent to Participate}\nInformed consent was waived due to the retrospective design."), "{out}");
        assert!(!out.contains("\\blinded{Informed consent"), "non-identifying stays readable");
        // Missing Data Availability and Code Availability inserted before Author Contributions
        let da_pos = out.find("\\bmhead{Data Availability}").unwrap();
        let ca_pos = out.find("\\bmhead{Code Availability}").unwrap();
        let ac_pos = out.find("\\bmhead{Author Contributions}").unwrap();
        assert!(da_pos < ca_pos && ca_pos < ac_pos, "{out}");
        assert!(out.contains("\\bmhead{Data Availability}\n\\blinded{The dataset from Example City Hospital"), "institution-mentioning Data Availability blinded: {out}");
        assert!(out.contains("\\bmhead{Code Availability}\nSource code will be made available upon publication."), "{out}");
        assert!(out.contains("%% Keep this comment before bib\n\\bibliography{sn-bibliography,pc-refs}"), "{out}");

        // With overwrite_non_placeholder == true, Competing Interests is updated too
        let out_force = apply_declarations(sn, &decl, false, true);
        assert!(out_force.contains("\\bmhead{Competing Interests}\nThe authors declare no competing interests."), "{out_force}");
        assert!(!out_force.contains("\\blinded{This study was supported"), "anonymous=false writes unblinded: {out_force}");
    }

    #[test]
    fn cleans_missing_sn_bibliography_when_other_bib_exists() {
        let dir = std::env::temp_dir().join(format!("pc-front-bib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tex = "\\bibliography{sn-bibliography,pc-refs}\n";
        assert_eq!(clean_unused_bib(&dir, tex), "\\bibliography{pc-refs}\n");
        let only_sn = "\\bibliography{sn-bibliography}\n";
        assert_eq!(clean_unused_bib(&dir, only_sn), only_sn, "keep when it is the only stem");
        std::fs::write(dir.join("sn-bibliography.bib"), "").unwrap();
        assert_eq!(clean_unused_bib(&dir, tex), tex, "keep when file exists");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn back_tex_front_extra_update_and_normalize_handle_misplaced_backmatter() {
        let legacy = "\\documentclass{sn-jnl}\n\\begin{document}\n\\title{T}\n\\abstract{Abs.}\n\\keywords{k1, k2}\n\\maketitle\n\n\\backmatter\n\n\\bmhead{Acknowledgements}\n[Acknowledgements.]\n\n\\section*{Declarations}\n\n\\bmhead{Funding}\n[Funding.]\n\n\\input{sections/01-intro}\n\\input{sections/02-methods}\n%% bib comment\n\\bibliography{refs}\n\\end{document}\n";

        // Legacy paper exposes misplaced backmatter in front_extra
        let fe = front_extra(legacy);
        assert!(fe.contains("\\backmatter") && fe.contains("\\bmhead{Funding}"), "{fe}");

        // Normalizing moves misplaced \backmatter cleanly after the last \input{sections/...} and before \bibliography
        let norm = normalize_backmatter_order_str(legacy);
        assert!(front_extra(&norm).is_empty(), "front_extra cleared after normalize: {}", front_extra(&norm));
        let last_sec = norm.rfind("\\input{sections/02-methods}").unwrap();
        let bm = norm.find("\\backmatter").unwrap();
        let bib = norm.find("\\bibliography{refs}").unwrap();
        assert!(last_sec < bm && bm < bib, "backmatter must sit between last section and bibliography:\n{norm}");
        assert!(norm.contains("%% bib comment\n\\bibliography{refs}"), "comment before bib kept:\n{norm}");
        assert!(back_tex(&norm).contains("\\bmhead{Funding}") && !back_tex(&norm).contains("\\bibliography"));

        // update_back_str with empty string deletes both misplaced and trailing backmatter while preserving sections & bib
        let deleted = update_back_str(legacy, "").unwrap();
        assert!(!deleted.contains("\\backmatter") && !deleted.contains("\\bmhead{Funding}"), "{deleted}");
        assert!(deleted.contains("\\input{sections/01-intro}") && deleted.contains("\\bibliography{refs}"), "{deleted}");

        // update_back_str with new content replaces cleanly after sections
        let replaced = update_back_str(legacy, "\\backmatter\n\n\\bmhead{Funding}\nGrant 42.").unwrap();
        assert!(replaced.rfind("\\input{sections/02-methods}").unwrap() < replaced.find("\\backmatter").unwrap());
        assert!(replaced.find("Grant 42.").unwrap() < replaced.find("\\bibliography{refs}").unwrap());
        assert!(!replaced.contains("[Funding.]"), "{replaced}");

        // edit_main_snippet can delete or edit a single paragraph in either front_extra or backmatter
        let snipped = edit_main_snippet(&norm, "\\bmhead{Funding}\n[Funding.]", None).unwrap();
        assert!(!snipped.contains("\\bmhead{Funding}") && snipped.contains("\\bmhead{Acknowledgements}"), "{snipped}");
        let edited = edit_main_snippet(legacy, "\\bmhead{Funding}\n[Funding.]", Some("\\bmhead{Funding}\nNo funding.")).unwrap();
        assert!(edited.contains("\\bmhead{Funding}\nNo funding.") && !edited.contains("[Funding.]"), "{edited}");
        // Refuses deleting structural commands
        assert!(edit_main_snippet(&norm, "\\bibliography{refs}", None).is_err());
    }
}

