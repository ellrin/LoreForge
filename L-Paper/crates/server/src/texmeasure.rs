//! Measure tables with the paper's own LaTeX class, in a temporary folder; the
//! paper folder is only searched for its class and style files. The editor asks
//! for a tabular's width at each size (pdflatex, draft). Generated tables are set
//! whole with the engine the export uses, and their sizes read back from the PDF.

use pc_core::table_compliance::{ClassTableSizes, MeasuredLayout, RenderCandidate, TypeRange};
use pc_core::table_layout;
use pc_core::textable::{self, Measured, TexTable};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub fn pdflatex() -> Option<PathBuf> {
    tool("pdflatex")
}

/// Cached TeX/Pandoc binary lookups so repeated calls do not rescan PATH and TeX Live trees.
static TOOL_CACHE: OnceLock<Mutex<HashMap<String, Option<PathBuf>>>> = OnceLock::new();

/// Unique per-call temporary directory counter (eliminates concurrent PID-dir races).
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempWorkDir(PathBuf);

impl TempWorkDir {
    fn create(prefix: &str) -> Result<Self, String> {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("papercomposer-{prefix}-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A TeX (or Pandoc) program: on PATH, or where distributions install it
/// (GUI apps on macOS do not get the shell's PATH). Cached in a `OnceLock` map.
pub fn tool(name: &str) -> Option<PathBuf> {
    let cache = TOOL_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(found) = guard.get(name) {
            return found.clone();
        }
    }
    let found = find_tool(name);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(name.to_string(), found.clone());
    }
    found
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    dirs.extend(["/Library/TeX/texbin", "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    for root in ["/usr/local/texlive"] {
        if let Ok(years) = std::fs::read_dir(root) {
            for y in years.flatten() {
                if let Ok(archs) = std::fs::read_dir(y.path().join("bin")) {
                    dirs.extend(archs.flatten().map(|a| a.path()));
                }
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Programs/MiKTeX/miktex/bin/x64"));
    }
    dirs.push(PathBuf::from("C:/Program Files/MiKTeX/miktex/bin/x64"));
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Pandoc"));
    }
    dirs.push(PathBuf::from("C:/Program Files/Pandoc"));
    dirs.into_iter().map(|d| d.join(&exe)).find(|p| p.is_file())
}

/// Everything before \begin{document}.
pub fn preamble(main_tex: &str) -> Option<&str> {
    main_tex.find("\\begin{document}").map(|i| &main_tex[..i])
}

/// The sizes a table is measured at, as (name in the log, size command without the backslash): the named
/// ones, and for a table in an explicit size its own and each half point down to the floor.
fn probe_sizes(t: &TexTable) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = textable::FONT_STEPS.iter().map(|f| (f.to_string(), f.to_string())).collect();
    if let Some(now) = t.font.as_deref().and_then(textable::explicit_pt) {
        let floor = pc_core::table_compliance::BODY_FLOOR_PT.min(now);
        let range = TypeRange { min_pt: floor, preferred_pt: now, max_pt: now };
        out.extend(table_layout::size_ladder(range).into_iter().map(|pt| (format!("pt{pt}"), textable::size_command(pt))));
    }
    out
}

/// The probe document: one box per font size, widths written to the log.
pub fn probe(preamble: &str, t: &TexTable) -> String {
    let colsep = t.colsep.as_ref().map(|c| format!("\\setlength{{\\tabcolsep}}{{{c}}}")).unwrap_or_default();
    let mut body = String::from("\\newsavebox\\pcbox\n");
    for (name, size) in probe_sizes(t) {
        // Measure the plain tabular (no float, natural width).
        let mut bare = t.clone();
        bare.env = String::new();
        bare.width = None;
        bare.fill = false;
        bare.font = None;
        // a size a column sets for itself would give the same width at every step
        bare.cols.iter_mut().for_each(|c| *c = textable::with_size(c, &size));
        for align in bare.rows.iter_mut().flatten().filter_map(|c| c.align.as_mut()) {
            *align = textable::with_size(align, &size);
        }
        let tabular = textable::render(&bare);
        body += &format!("\\sbox\\pcbox{{\\{size}{colsep}{tabular}}}\\typeout{{PCW {name} \\the\\wd\\pcbox}}\n");
    }
    body += "\\typeout{PCW columnwidth \\the\\columnwidth}\\typeout{PCW textwidth \\the\\textwidth}\\typeout{PCW textheight \\the\\textheight}\n";
    // Load what the table's markup needs; loading a package twice is harmless.
    let pkgs: String = textable::needed_packages(t).iter().map(|p| format!("\\usepackage{{{p}}}\n")).collect();
    format!("{preamble}\n{pkgs}\\begin{{document}}\n{body}\\end{{document}}\n")
}

pub fn parse_log(log: &str) -> Option<Measured> {
    let mut m = Measured::default();
    for line in log.lines() {
        let Some(rest) = line.strip_prefix("PCW ") else { continue };
        let (name, val) = rest.split_once(' ')?;
        let pt: f64 = val.trim().trim_end_matches("pt").parse().ok()?;
        match name {
            "columnwidth" => m.columnwidth = pt,
            "textwidth" => m.textwidth = pt,
            "textheight" => m.textheight = pt,
            size => {
                let explicit = size.strip_prefix("pt").and_then(|x| x.parse().ok()).map(textable::size_command);
                m.widths.insert(explicit.unwrap_or_else(|| size.to_string()), pt);
            }
        }
    }
    (m.columnwidth > 0.0 && textable::FONT_STEPS.iter().all(|f| m.widths.contains_key(*f))).then_some(m)
}

pub async fn measure(paper: &Path, t: &TexTable) -> Result<Measured, String> {
    let tex = pdflatex().ok_or("找不到 pdflatex：請先安裝 TeX")?;
    let main = std::fs::read_to_string(pc_core::open::main_file(paper)).map_err(|_| "論文沒有主檔".to_string())?;
    let pre = preamble(&main).ok_or("主檔沒有 \\begin{document}")?;
    let work = TempWorkDir::create("measure")?;
    let dir = work.path();
    std::fs::write(dir.join("probe.tex"), probe(pre, t)).map_err(|e| e.to_string())?;
    let sep = if cfg!(windows) { ";" } else { ":" };
    let out = tokio::time::timeout(
        Duration::from_secs(40),
        crate::proc::cmd(&tex)
            .current_dir(&dir)
            // the paper folder first, then the usual search path (trailing separator)
            .env("TEXINPUTS", format!("{}{sep}", paper.display()))
            .args(["-interaction=batchmode", "-draftmode", "-no-shell-escape", "-halt-on-error", "probe.tex"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "量測逾時".to_string())?
    .map_err(|e| e.to_string())?;
    let log = std::fs::read_to_string(dir.join("probe.log")).unwrap_or_default();
    parse_log(&log).ok_or_else(|| {
        let err = log.lines().find(|l| l.starts_with('!')).unwrap_or("").to_string();
        if err.is_empty() { format!("量測失敗（pdflatex 結束碼 {:?}）", out.status.code()) } else { format!("量測失敗：{err}") }
    })
}

/// A paper as the export would compile it: its engine, and the fonts standing in for those it names.
struct Setup {
    engine: &'static str,
    tex: PathBuf,
    preamble: String,
    inputs: Vec<PathBuf>,
    font_dir: Option<PathBuf>,
}

async fn setup(paper: &Path, work: &Path) -> Result<Setup, String> {
    let main = std::fs::read_to_string(pc_core::open::main_file(paper)).map_err(|_| "論文沒有主檔".to_string())?;
    let engine = crate::export::engine_for(&main);
    let tex = tool(engine).ok_or_else(|| format!("找不到 {engine}：請先安裝 TeX"))?;
    let (mut inputs, mut font_dir, mut compiled) = (vec![], None, main);
    if engine != "pdflatex" {
        let fonts = crate::export::check_fonts(paper, work).await?;
        if let Some((file, line, why)) = fonts.prep.missing.first() {
            return Err(format!("字型無法確認（{file} 第 {line} 行）：{why}"));
        }
        if let Some(rewritten) = &fonts.prep.main {
            compiled = std::fs::read_to_string(rewritten).map_err(|e| e.to_string())?;
        }
        inputs.extend(fonts.prep.copies.clone());
        font_dir = fonts.private_dir;
    }
    inputs.push(paper.to_path_buf());
    let preamble = preamble(&compiled).ok_or("主檔沒有 \\begin{document}")?.to_string();
    Ok(Setup { engine, tex, preamble, inputs, font_dir })
}

/// One real run over `probe.tex`; any LaTeX error or missing character is an error, never a measurement.
async fn compile(setup: &Setup, work: &Path, document: &str) -> Result<String, String> {
    std::fs::write(work.join("probe.tex"), document).map_err(|e| e.to_string())?;
    let sep = if cfg!(windows) { ";" } else { ":" };
    let inputs: Vec<String> = setup.inputs.iter().map(|p| p.display().to_string()).collect();
    let mut cmd = crate::proc::cmd(&setup.tex);
    cmd.current_dir(work)
        .env("TEXINPUTS", format!("{}{sep}", inputs.join(sep)))
        .env("max_print_line", "100000")
        .args(["-interaction=batchmode", "-no-shell-escape", "-halt-on-error", "probe.tex"])
        .kill_on_drop(true);
    if let Some(dir) = &setup.font_dir {
        cmd.env("OSFONTDIR", format!("{}{sep}", dir.display()));
    }
    let out = tokio::time::timeout(Duration::from_secs(120), cmd.output()).await.map_err(|_| "量測逾時".to_string())?.map_err(|e| e.to_string())?;
    let log = String::from_utf8_lossy(&std::fs::read(work.join("probe.log")).unwrap_or_default()).into_owned();
    if let Some(error) = log.lines().find(|l| l.starts_with('!')) {
        return Err(format!("量測失敗：{error}"));
    }
    if !out.status.success() {
        return Err(format!("量測失敗（{} 結束碼 {:?}）", setup.engine, out.status.code()));
    }
    if let Some(lost) = log.lines().find(|l| l.starts_with("Missing character:")) {
        return Err(format!("量測失敗，字型缺字：{lost}"));
    }
    Ok(log)
}

/// `PCM <index> <key> <value>` lines of a probe log.
fn marks(log: &str) -> HashMap<(&str, &str), f64> {
    log.lines()
        .filter_map(|l| {
            let mut x = l.strip_prefix("PCM ")?.split_whitespace();
            Some(((x.next()?, x.next()?), x.next()?.trim_end_matches("pt").parse().ok()?))
        })
        .collect()
}

/// Class sizes already measured, by engine, preamble and the paper's own class and style files.
static CLASS_SIZES: Mutex<Vec<((&'static str, String, u64), ClassTableSizes)>> = Mutex::new(Vec::new());

/// The paper's own class and style files: an edited template sets other sizes under the same preamble.
fn local_styles(paper: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut files: Vec<PathBuf> = std::fs::read_dir(paper).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    files.retain(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| matches!(x, "cls" | "sty" | "clo" | "def" | "fd")));
    files.sort();
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for file in files {
        (file.file_name(), std::fs::read(&file).unwrap_or_default()).hash(&mut hash);
    }
    hash.finish()
}

/// What the paper's own class sets a table body and a table note in.
pub async fn measure_class_sizes(paper: &Path) -> Result<ClassTableSizes, String> {
    let work = TempWorkDir::create("sizes")?;
    let setup = setup(paper, work.path()).await?;
    let key = (setup.engine, setup.preamble.clone(), local_styles(paper));
    if let Some(found) = CLASS_SIZES.lock().ok().and_then(|v| v.iter().find(|(k, _)| *k == key).map(|(_, s)| *s)) {
        return Ok(found);
    }
    // sn-jnl wraps every table in threeparttable itself
    let (open, close) = if setup.preamble.contains("{sn-jnl}") { ("", "") } else { ("\\begin{threeparttable}", "\\end{threeparttable}") };
    let document = format!(
        "{}\n\\usepackage{{threeparttable}}\n\\begin{{document}}\n\\makeatletter\n\\begin{{table}}{open}\\begin{{tabular}}{{l}}\\typeout{{PCM c body \\f@size}}x\\end{{tabular}}\n\\begin{{tablenotes}}\n\\item x\\typeout{{PCM c note \\f@size}}\n\\end{{tablenotes}}{close}\\end{{table}}\n\\end{{document}}\n",
        setup.preamble
    );
    let log = compile(&setup, work.path(), &document).await?;
    let found = marks(&log);
    let sizes = ClassTableSizes { body_pt: found.get(&("c", "body")).copied(), note_pt: found.get(&("c", "note")).copied() };
    if sizes.body_pt.is_none() {
        return Err("量不到期刊類別的表格字級".into());
    }
    if let Ok(mut v) = CLASS_SIZES.lock() {
        v.push((key, sizes));
    }
    Ok(sizes)
}

/// The `tablenotes` block among a table's closing lines.
fn notes_block(t: &TexTable) -> Option<String> {
    let from = t.after.iter().position(|l| l.contains("\\begin{tablenotes}"))?;
    let to = t.after.iter().position(|l| l.contains("\\end{tablenotes}"))?;
    Some(t.after.get(from..=to)?.join("\n"))
}

fn sideways(t: &TexTable) -> bool {
    t.env.starts_with("sideways")
}

/// A rendered float as the probe takes it apart: up to its tabular, the tabular, and the rest.
fn parts(t: &TexTable) -> (String, String, String) {
    let float = textable::render(&TexTable { label: None, ..t.clone() });
    let (head, rest) = float.split_once("\\begin{tabular}").unwrap_or((&float, ""));
    let (inner, tail) = rest.split_once("\\end{tabular}").unwrap_or((rest, ""));
    let end = format!("\\end{{{}}}", t.env);
    let tail = tail.trim_end().strip_suffix(&end).unwrap_or(tail);
    (head.to_string(), format!("\\begin{{tabular}}{inner}\\end{{tabular}}"), tail.to_string())
}

/// For each candidate, which candidate's page shows its tabular and which its notes. A table differing
/// only in what does not change its print is shipped and read once: reading a page is the slow part.
fn shipped(candidates: &[RenderCandidate]) -> Vec<(usize, Option<usize>)> {
    let (mut bodies, mut notes) = (HashMap::new(), HashMap::new());
    candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let body = *bodies.entry((c.table.env.clone(), c.table.colsep.clone(), parts(&c.table).1)).or_insert(i);
            // notes are as wide as their table: the same words under another one break elsewhere
            (body, notes_block(&c.table).map(|n| *notes.entry((body, n)).or_insert(i)))
        })
        .collect()
}

/// Every candidate as the float it will be; its tabular and its notes each alone on a page too, to read
/// their sizes back from the PDF.
fn batch_document(preamble: &str, candidates: &[RenderCandidate]) -> String {
    let mut packages: Vec<&str> = candidates.iter().flat_map(|c| c.packages.iter().map(String::as_str)).collect();
    packages.sort_unstable();
    packages.dedup();
    let packages: String = packages.iter().map(|p| format!("\\usepackage{{{p}}}\n")).collect();
    // LaTeX hands every finished float to its size check: the one place the whole height is known.
    // A turned table is measured before it is turned into a page-high box.
    let mut body = String::from(
        "\\makeatletter\n\\tracinglostchars=2\n\\newbox\\pcm@box\\newbox\\pcm@note\n\\def\\pcm@idx{x}\n\\let\\pcm@large\\@largefloatcheck\n\\def\\@largefloatcheck{\\typeout{PCM \\pcm@idx\\space h \\the\\dimexpr\\ht\\@currbox+\\dp\\@currbox\\relax}\\pcm@large}\n\\typeout{PCM g textwidth \\the\\textwidth}\\typeout{PCM g textheight \\the\\textheight}\n",
    );
    // every way of ending a turned float calls this by name, with the content box still its own size
    // (the end macros themselves are copied, by the package and again by some classes)
    if candidates.iter().any(|c| sideways(&c.table)) {
        body += "\\let\\pcm@rotlabel\\rot@label\n\\def\\rot@label{\\typeout{PCM \\pcm@idx\\space r \\the\\dimexpr\\ht\\rot@float@box+\\dp\\rot@float@box\\relax}\\pcm@rotlabel}\n";
    }
    let shipped = shipped(candidates);
    for (i, candidate) in candidates.iter().enumerate() {
        let t = &candidate.table;
        let colsep = t.colsep.as_deref().map(|c| format!("\\setlength{{\\tabcolsep}}{{{c}}}")).unwrap_or_default();
        let (head, tabular, tail) = parts(t);
        let end = format!("\\end{{{}}}", t.env);
        let (body_page, note_page) = shipped[i];
        let notes = notes_block(t).filter(|_| note_page == Some(i));
        body += &format!("\\def\\pcm@idx{{{i}}}\\setcounter{{table}}{{0}}\\setcounter{{footnote}}{{0}}\n");
        body += &format!("{head}\\typeout{{PCM {i} a \\the\\linewidth}}\n{tabular}");
        // a second copy, after the real one so that threeparttable takes its width from the real one
        body += &format!("\\global\\setbox\\pcm@box\\hbox{{{colsep}{tabular}}}\\typeout{{PCM {i} w \\the\\wd\\pcm@box}}{tail}");
        if let Some(notes) = &notes {
            body += &format!("\\global\\setbox\\pcm@note\\vbox{{\\let\\TPToverlap\\relax\\hsize\\linewidth\n{notes}\n}}\n");
        }
        body += &format!("{end}\n");
        if body_page == i {
            body += &format!("\\RawShipout\\vbox{{\\copy\\pcm@box}}\\typeout{{PCM {i} p \\the\\ReadonlyShipoutCounter}}\n");
        }
        if notes.is_some() {
            body += &format!("\\RawShipout\\vbox{{\\copy\\pcm@note}}\\typeout{{PCM {i} q \\the\\ReadonlyShipoutCounter}}\n");
        }
        body += "\\clearpage\n";
    }
    format!("{preamble}\n{packages}\\begin{{document}}\n{body}\\end{{document}}\n")
}

/// One printed character: origin and advance in PDF points, size in TeX points.
#[derive(Debug, Clone, Copy)]
struct Glyph {
    x: f64,
    y: f64,
    advance: f64,
    pt: f64,
    turned: bool,
}

const PT_PER_BP: f64 = 72.27 / 72.0;

#[derive(Default)]
struct Glyphs {
    page: u32,
    pages: HashMap<u32, Vec<Glyph>>,
}

impl pdf_extract::OutputDev for Glyphs {
    fn begin_page(&mut self, page: u32, _: &pdf_extract::MediaBox, _: Option<(f64, f64, f64, f64)>) -> Result<(), pdf_extract::OutputError> {
        self.page = page;
        self.pages.insert(page, vec![]);
        Ok(())
    }
    fn end_page(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }
    fn output_character(&mut self, trm: &pdf_extract::Transform, width: f64, _: f64, font_size: f64, c: &str) -> Result<(), pdf_extract::OutputError> {
        if !c.trim().is_empty() {
            let scale = (trm.m11 * trm.m22 - trm.m12 * trm.m21).abs().sqrt();
            let glyph = Glyph { x: trm.m31, y: trm.m32, advance: width * font_size * trm.m11, pt: font_size * scale * PT_PER_BP, turned: trm.m12.abs() > 0.01 || trm.m11 < 0.0 };
            self.pages.entry(self.page).or_default().push(glyph);
        }
        Ok(())
    }
    fn begin_word(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }
    fn end_word(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }
}

/// The characters of the pages asked for. The reader can panic on a font it does not know: that is
/// "cannot verify".
async fn read_pdf(path: PathBuf, wanted: std::collections::BTreeSet<u32>) -> Result<HashMap<u32, Vec<Glyph>>, String> {
    tokio::task::spawn_blocking(move || {
        let doc = pdf_extract::Document::load(&path).map_err(|e| format!("量測的 PDF 讀不出：{e}"))?;
        let mut glyphs = Glyphs::default();
        for page in wanted {
            pdf_extract::output_doc_page(&doc, &mut glyphs, page).map_err(|e| format!("量測的 PDF 讀不出：{e}"))?;
        }
        Ok(glyphs.pages)
    })
    .await
    .map_err(|_| "量測的 PDF 讀不出，字型無法確認".to_string())?
}

/// The size a page is really set in, against the size asked for: the smallest if anything fell below it,
/// else the largest. A raised or lowered mark beside bigger text does not count.
fn printed_pt(glyphs: &[Glyph], asked: f64) -> Option<f64> {
    // Held against the page's lines, not every character against every other: that took longer than TeX
    // did on a full table. A line is a baseline and a size; only something under the largest can be a mark.
    let hundredths = |v: f64| (v * 100.0).round() as i64;
    let lines: std::collections::HashSet<(i64, i64)> = glyphs.iter().map(|g| (hundredths(g.y), hundredths(g.pt))).collect();
    let largest = glyphs.iter().map(|g| g.pt).fold(0.0, f64::max);
    let script = |g: &Glyph| {
        g.pt < 0.9 * largest
            && lines.iter().any(|&(y, pt)| {
                let (y, pt) = (y as f64 / 100.0, pt as f64 / 100.0);
                let off = (g.y - y).abs() * PT_PER_BP;
                g.pt < 0.9 * pt && off > 0.08 * pt && off < 0.8 * pt
            })
    };
    let main: Vec<f64> = glyphs.iter().filter(|g| !script(g)).map(|g| g.pt).collect();
    let low = main.iter().copied().reduce(f64::min)?;
    if low < asked - table_layout::SIZE_TOLERANCE_PT {
        return Some(low);
    }
    main.iter().copied().reduce(f64::max)
}

/// No wrapping column and no break inside a cell: a row is one line.
fn one_line(t: &TexTable) -> bool {
    // the column types of a spec: what stands outside every brace and is not part of a command
    let wraps = |spec: &str| {
        let (mut depth, mut command) = (0, false);
        spec.chars().any(|c| {
            command = c == '\\' || (command && c.is_ascii_alphabetic());
            depth += i32::from(c == '{') - i32::from(c == '}');
            !command && depth == 0 && matches!(c, 'p' | 'm' | 'b' | 'X')
        })
    };
    !t.cols.iter().any(|c| wraps(c))
        && t.rows.iter().flatten().all(|c| {
            !c.align.as_deref().is_some_and(wraps) && !["\\\\", "\\newline", "\\par ", "\\parbox", "\\makecell", "\\shortstack", "minipage", "tabular"].iter().any(|x| c.text.contains(x))
        })
}

/// How many lines each candidate's caption takes at the width its table is set in.
// A unit moved into a caption may cost one printed line: only the page tells how the class breaks it.
pub async fn caption_lines(paper: &Path, candidates: &[RenderCandidate]) -> Result<Vec<usize>, String> {
    if candidates.is_empty() {
        return Ok(vec![]);
    }
    let work = TempWorkDir::create("captions")?;
    let setup = setup(paper, work.path()).await?;
    let log = compile(&setup, work.path(), &caption_document(&setup.preamble, candidates)).await?;
    let found = marks(&log);
    let wanted = found.iter().filter(|((_, key), _)| *key == "c").map(|(_, page)| *page as u32).collect();
    let pages = read_pdf(work.path().join("probe.pdf"), wanted).await?;
    candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if c.table.caption.is_none() {
                return Ok(0);
            }
            let page = found.get(&(i.to_string().as_str(), "c")).and_then(|p| pages.get(&(*p as u32)));
            let glyphs = page.ok_or_else(|| format!("量不到表題：{}", c.id))?;
            // every baseline: a line all in small capitals is a line too
            let largest = glyphs.iter().map(|g| g.pt).fold(0.0, f64::max);
            let mut baselines: Vec<f64> = glyphs.iter().map(|g| g.y).collect();
            baselines.sort_by(f64::total_cmp);
            baselines.dedup_by(|next, last| (*next - *last).abs() < 0.6 * largest);
            Ok(baselines.len())
        })
        .collect()
}

/// Every candidate's float, with what its class makes of the caption shipped on a page of its own.
fn caption_document(preamble: &str, candidates: &[RenderCandidate]) -> String {
    let mut packages: Vec<&str> = candidates.iter().flat_map(|c| c.packages.iter().map(String::as_str)).collect();
    packages.sort_unstable();
    packages.dedup();
    let packages: String = packages.iter().map(|p| format!("\\usepackage{{{p}}}\n")).collect();
    let mut body = String::from("\\makeatletter\n\\newbox\\pcm@cap\n\\let\\pcm@mc\\@makecaption\n\\long\\def\\@makecaption#1#2{\\global\\setbox\\pcm@cap\\vbox{\\pcm@mc{#1}{#2}}}\n");
    for (i, c) in candidates.iter().enumerate() {
        let float = textable::render(&c.table);
        body += &format!("\\setcounter{{table}}{{0}}\\global\\setbox\\pcm@cap\\box\\voidb@x\n{float}\n\\clearpage\n");
        body += &format!("\\ifvoid\\pcm@cap\\else\\RawShipout\\vbox{{\\copy\\pcm@cap}}\\typeout{{PCM {i} c \\the\\ReadonlyShipoutCounter}}\\fi\n");
    }
    format!("{preamble}\n{packages}\\begin{{document}}\n{body}\\end{{document}}\n")
}

/// Set every candidate with the paper's own class and engine and report what LaTeX did with each, in the
/// order given. Anything that cannot be measured or verified is an error, never a pass.
pub async fn measure_batch(paper: &Path, candidates: &[RenderCandidate]) -> Result<Vec<MeasuredLayout>, String> {
    if candidates.is_empty() {
        return Ok(vec![]);
    }
    let mut ids = std::collections::HashSet::new();
    if let Some(twice) = candidates.iter().find(|c| !ids.insert(c.id.as_str())) {
        return Err(format!("候選編號重複：{}", twice.id));
    }
    // two candidates may come to the very same table: it is set and read once
    let (unique, which) = distinct(candidates);
    let work = TempWorkDir::create("batch")?;
    let setup = setup(paper, work.path()).await?;
    let log = compile(&setup, work.path(), &batch_document(&setup.preamble, &unique)).await?;
    let found = marks(&log);
    let wanted = found.iter().filter(|((_, key), _)| matches!(*key, "p" | "q")).map(|(_, page)| *page as u32).collect();
    let pages = read_pdf(work.path().join("probe.pdf"), wanted).await?;
    let measured = read_batch(&log, &pages, &unique)?;
    Ok(candidates.iter().zip(which).map(|(c, i)| MeasuredLayout { id: c.id.clone(), ..measured[i].clone() }).collect())
}

/// The candidates that print differently, and for each candidate which of those it is.
fn distinct(candidates: &[RenderCandidate]) -> (Vec<RenderCandidate>, Vec<usize>) {
    let mut unique: Vec<RenderCandidate> = vec![];
    let mut seen = HashMap::new();
    let which = candidates
        .iter()
        .map(|c| {
            let printed = TexTable { label: None, ..c.table.clone() };
            *seen.entry((textable::render(&printed), c.packages.clone())).or_insert_with(|| {
                unique.push(c.clone());
                unique.len() - 1
            })
        })
        .collect();
    (unique, which)
}

/// How many lines a page's text takes: its baselines, raised letters and figures apart.
fn printed_lines(glyphs: &[Glyph]) -> usize {
    let largest = glyphs.iter().map(|g| g.pt).fold(0.0, f64::max);
    let mut baselines: Vec<f64> = glyphs.iter().filter(|g| g.pt >= 0.9 * largest).map(|g| g.y).collect();
    baselines.sort_by(f64::total_cmp);
    baselines.dedup_by(|next, last| (*next - *last).abs() < 0.5 * largest);
    baselines.len()
}

fn read_batch(log: &str, pages: &HashMap<u32, Vec<Glyph>>, candidates: &[RenderCandidate]) -> Result<Vec<MeasuredLayout>, String> {
    let found = marks(log);
    let shipped = shipped(candidates);
    candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let (body_page, note_page) = shipped[i];
            let i = i.to_string();
            let missing = || format!("量不到候選版面：{}", c.id);
            let get = |index: &str, key: &str| found.get(&(index, key)).copied().filter(|v| v.is_finite() && *v > 0.0).ok_or_else(missing);
            let turned = sideways(&c.table);
            let page = |index: usize, key: &str| pages.get(&(get(&index.to_string(), key)? as u32)).ok_or_else(missing);
            let body = page(body_page, "p")?;
            let body_pt = printed_pt(body, c.font_pt).ok_or_else(missing)?;
            let mut warnings = vec![];
            let mut said = |part: &str, asked: f64, got: f64| {
                if (got - asked).abs() > table_layout::SIZE_TOLERANCE_PT {
                    warnings.push(format!("{part}要求 {asked} pt，實際印出 {got:.2} pt（字型沒有這個大小）"));
                }
            };
            said("表身", c.font_pt, body_pt);
            let (note_pt, note_lines) = match notes_block(&c.table) {
                Some(_) => {
                    let asked = table_layout::note_pt(c).ok_or_else(missing)?;
                    let glyphs = page(note_page.ok_or_else(missing)?, "q")?;
                    let got = printed_pt(glyphs, asked).ok_or_else(missing)?;
                    said("表註", asked, got);
                    (Some(got), Some(printed_lines(glyphs)))
                }
                None => (None, None),
            };
            let mut width_pt = get(&i, "w")?;
            // the characters themselves may not reach further than the box TeX reported
            let left = body.iter().map(|g| g.x).fold(f64::INFINITY, f64::min);
            let right = body.iter().map(|g| g.x + g.advance).fold(f64::NEG_INFINITY, f64::max);
            let printed = (right - left) * PT_PER_BP;
            if printed > width_pt + 1.0 {
                width_pt = printed;
            }
            Ok(MeasuredLayout {
                id: c.id.clone(),
                width_pt,
                available_pt: get(&i, "a")?,
                height_pt: get(&i, if turned { "r" } else { "h" })?,
                available_height_pt: get("g", if turned { "textwidth" } else { "textheight" })?,
                body_pt,
                note_pt,
                note_lines,
                one_line: one_line(&c.table),
                upright: !turned && !body.iter().any(|g| g.turned),
                warnings,
            })
        })
        .collect()
}

/// The page as the paper's class sets it, in millimetres (1 TeX pt = 25.4 / 72.27 mm).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Page {
    /// `\linewidth` inside a one-column `figure`: what `\includegraphics[width=\linewidth]` fills.
    pub column_mm: f64,
    pub text_mm: f64,
    pub height_mm: f64,
}

pub const PT_MM: f64 = 25.4 / 72.27;

/// A document that only reports the page's widths.
pub fn page_probe(preamble: &str) -> String {
    format!("{preamble}\n\\begin{{document}}\n\\typeout{{PCW columnwidth \\the\\columnwidth}}\\typeout{{PCW textwidth \\the\\textwidth}}\\typeout{{PCW textheight \\the\\textheight}}\n\\end{{document}}\n")
}

pub fn parse_page(log: &str) -> Option<Page> {
    let get = |name: &str| log.lines().find_map(|l| l.strip_prefix("PCW ")?.strip_prefix(name)?.trim().strip_suffix("pt")?.parse::<f64>().ok());
    let (c, t, h) = (get("columnwidth ")?, get("textwidth ")?, get("textheight ")?);
    let mm = |x: f64| (x * PT_MM * 10.0).round() / 10.0;
    (c > 0.0 && t > 0.0).then(|| Page { column_mm: mm(c), text_mm: mm(t), height_mm: mm(h) })
}

/// Pages measured, by preamble (a pdflatex run takes a second or two; the preamble rarely changes).
static PAGES: std::sync::Mutex<Vec<(String, Page)>> = std::sync::Mutex::new(Vec::new());

/// The paper's page widths, measured with its own class (cached per preamble).
pub async fn page(paper: &Path) -> Result<Page, String> {
    let main = std::fs::read_to_string(pc_core::open::main_file(paper)).map_err(|_| "論文沒有主檔".to_string())?;
    let pre = preamble(&main).ok_or("主檔沒有 \\begin{document}")?.to_string();
    if let Some(p) = PAGES.lock().ok().and_then(|v| v.iter().find(|(k, _)| *k == pre).map(|(_, p)| *p)) {
        return Ok(p);
    }
    let tex = pdflatex().ok_or("找不到 pdflatex：請先安裝 TeX")?;
    let work = TempWorkDir::create("page")?;
    let dir = work.path();
    std::fs::write(dir.join("page.tex"), page_probe(&pre)).map_err(|e| e.to_string())?;
    let sep = if cfg!(windows) { ";" } else { ":" };
    let _ = tokio::time::timeout(
        Duration::from_secs(40),
        crate::proc::cmd(&tex)
            .current_dir(&dir)
            .env("TEXINPUTS", format!("{}{sep}", paper.display()))
            .args(["-interaction=batchmode", "-draftmode", "-no-shell-escape", "-halt-on-error", "page.tex"])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "量測逾時".to_string())?;
    let log = std::fs::read_to_string(dir.join("page.log")).unwrap_or_default();
    let p = parse_page(&log).ok_or_else(|| log.lines().find(|l| l.starts_with('!')).map(|e| format!("量測失敗：{e}")).unwrap_or_else(|| "量測失敗".into()))?;
    if let Ok(mut v) = PAGES.lock() {
        v.push((pre, p));
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_width_is_read_in_millimetres() {
        // sn-jnl: \textwidth 372pt → 130.7 mm; a two-column class gives a narrower column
        let p = parse_page("PCW columnwidth 372.0pt\nPCW textwidth 372.0pt\nPCW textheight 609.0pt\n").unwrap();
        assert_eq!((p.column_mm, p.text_mm), (130.7, 130.7));
        let two = parse_page("PCW columnwidth 252.0pt\nPCW textwidth 516.0pt\nPCW textheight 682.0pt\n").unwrap();
        assert_eq!((two.column_mm, two.text_mm), (88.6, 181.4));
        assert!(parse_page("PCW columnwidth 1pt").is_none());
        assert!(page_probe("\\documentclass{article}").contains("\\typeout{PCW textwidth \\the\\textwidth}"));
    }

    #[test]
    fn reads_widths_from_the_log() {
        let log = "x\nPCW normalsize 210.5pt\nPCW small 190.0pt\nPCW footnotesize 170.25pt\nPCW scriptsize 150.0pt\nPCW columnwidth 252.0pt\nPCW textwidth 516.0pt\nPCW textheight 682.0pt\n";
        let m = parse_log(log).unwrap();
        assert_eq!(m.widths["footnotesize"], 170.25);
        assert_eq!((m.columnwidth, m.textwidth, m.textheight), (252.0, 516.0, 682.0));
        assert!(parse_log("PCW columnwidth 1pt").is_none(), "incomplete logs are rejected");
    }

    /// A throwaway paper folder; TeX tests compile for real and fail, never pass, without an engine.
    fn paper(name: &str, preamble: &str) -> TempWorkDir {
        assert!(pdflatex().is_some(), "NOT RUN: no pdflatex on this machine");
        let dir = TempWorkDir::create(&format!("test-{name}")).unwrap();
        std::fs::write(dir.path().join("main.tex"), format!("{preamble}\n\\begin{{document}}\nx\n\\end{{document}}\n")).unwrap();
        dir
    }

    fn parsed(tabular: &str) -> TexTable {
        textable::parse(&format!("\\begin{{table}}\n\\begin{{tabular}}{tabular}\n\\end{{tabular}}\n\\end{{table}}")).unwrap()
    }

    #[tokio::test]
    async fn preserves_measured_widths_of_a_plain_table() {
        let dir = paper("plain", "\\documentclass{article}");
        let m = measure(dir.path(), &parsed("{ll}\nAlpha measure & 0.91 \\\\")).await.unwrap();
        let w: Vec<f64> = textable::FONT_STEPS.iter().map(|f| m.widths[*f]).collect();
        assert_eq!(w.len(), 4);
        assert!(w.windows(2).all(|x| x[0] > x[1]), "{w:?}");
        assert_eq!((m.columnwidth, m.textwidth), (345.0, 345.0));
        // fixed wrapping columns keep their width at every size
        let p = measure(dir.path(), &parsed("{>{\\footnotesize\\raggedright\\arraybackslash}p{80pt}l}\nAlpha & 1 \\\\")).await.unwrap();
        assert!(p.widths["scriptsize"] > 80.0);
    }

    use pc_core::table_compliance::{Candidate, TableNote, TableTypePolicy, Variant};
    use pc_core::table_layout::{fits, render_candidates, DocGeometry};

    /// Named sizes reversed, and `tabular` setting its own: only explicit sizes can be trusted here.
    const REVERSED: &str = "\\NeedsTeXFormat{LaTeX2e}\n\\ProvidesClass{synth}\n\\LoadClass{article}\n\\RequirePackage[T1]{fontenc}\n\\RequirePackage{lmodern}\n\\RequirePackage{etoolbox}\n\\renewcommand\\footnotesize{\\fontsize{7}{8}\\selectfont}\n\\renewcommand\\scriptsize{\\fontsize{12}{14}\\selectfont}\n\\let\\tableorg\\table\n\\let\\endtableorg\\endtable\n\\renewenvironment{table}[1][t]{\\tableorg[#1]\\fontsize{8bp}{9.5bp}\\selectfont}{\\endtableorg}\n\\AtBeginEnvironment{tabular}{\\fontsize{11}{13}\\selectfont}\n";
    const LM: &str = "\\documentclass{article}\n\\usepackage[T1]{fontenc}\n\\usepackage{lmodern}";

    fn with_class(name: &str, class: &str) -> TempWorkDir {
        let dir = paper(name, "\\documentclass{synth}");
        std::fs::write(dir.path().join("synth.cls"), class).unwrap();
        dir
    }

    fn policy() -> TableTypePolicy {
        let range = |min, preferred, max| TypeRange { min_pt: min, preferred_pt: preferred, max_pt: max };
        TableTypePolicy { body: range(8.0, 8.5, 9.0), note: range(7.0, 8.0, 8.0), allow_rotation: true, note_preferred_explicit: false }
    }

    fn grid(rows: &[Vec<&str>]) -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect()
    }

    fn cand(id: &str, blocks: Vec<Vec<Vec<String>>>, notes: Vec<TableNote>) -> Candidate {
        Candidate { id: id.into(), variant: Variant::Original, blocks, notes, placements: vec![], caption: None }
    }

    fn small() -> Candidate {
        cand("small", vec![grid(&[vec!["Measure", "n", "Estimate"], vec!["Set one", "", ""], vec!["Alpha", "12", "0.91 (0.88--0.93)"], vec!["Beta $p < 0.001$", "7", "-0.20 ± 0.03"]])], vec![])
    }

    fn noted() -> Candidate {
        let note = |id, text: &str, anchors| TableNote { id, text: text.into(), anchors, entries: vec![] };
        Candidate { id: "noted".into(), notes: vec![note(1, "Synthetic explanation of the measure, long enough to take more than one line under a narrow table.", vec![(0, 0, 2)]), note(2, "General remark.", vec![])], ..small() }
    }

    fn renders_for(c: &Candidate, class: &str, policy: &TableTypePolicy) -> Vec<RenderCandidate> {
        let base = TexTable { env: "table".into(), caption: Some("Synthetic caption".into()), label: Some("tab:s".into()), centering: true, ..Default::default() };
        render_candidates(c, &base, &DocGeometry::for_class(class), policy).unwrap()
    }

    fn renders(c: &Candidate) -> Vec<RenderCandidate> {
        renders_for(c, "article", &policy())
    }

    /// The preferred render of each environment.
    fn first_of_each(c: &Candidate, class: &str) -> Vec<RenderCandidate> {
        let mut seen = std::collections::HashSet::new();
        renders_for(c, class, &policy()).into_iter().filter(|r| seen.insert(r.table.env.clone())).collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= table_layout::SIZE_TOLERANCE_PT
    }

    fn asked_note(r: &RenderCandidate) -> Option<f64> {
        r.table.after.iter().find_map(|l| textable::explicit_pt(l.trim_start_matches('\\')))
    }

    #[tokio::test]
    async fn batch_returns_measurements_for_every_candidate() {
        let dir = paper("batch", LM);
        let mut all = renders(&small());
        all.extend(renders(&noted()));
        let measured = measure_batch(dir.path(), &all).await.unwrap();
        assert_eq!(measured.iter().map(|m| &m.id).collect::<Vec<_>>(), all.iter().map(|r| &r.id).collect::<Vec<_>>());
        for (r, m) in all.iter().zip(&measured) {
            assert!(close(m.body_pt, r.font_pt), "{m:?}");
            assert_eq!(m.note_pt.is_some(), r.candidate_id == "noted", "{m:?}");
            assert!(m.note_pt.zip(asked_note(r)).is_none_or(|(got, asked)| close(got, asked)), "{m:?}");
            assert!(m.one_line && m.warnings.is_empty(), "{m:?}");
            assert_eq!(m.upright, !r.table.env.starts_with("sideways"));
            assert!(m.width_pt > 50.0 && m.height_pt > 20.0, "{m:?}");
            assert_eq!(fits(m, &policy()), m.upright, "{m:?}");
        }
        assert!(measure_batch(dir.path(), &[all[0].clone(), all[0].clone()]).await.is_err(), "one id twice");
    }

    // a unit moved into a caption may cost one line of it, no more
    #[tokio::test]
    async fn caption_lines_are_counted_on_the_page() {
        if pdflatex().is_none() {
            return;
        }
        let dir = paper("caption-lines", "\\documentclass{article}\n\\usepackage{booktabs}\n");
        let short = renders(&small())[0].clone();
        let mut long = RenderCandidate { id: "long".into(), ..short.clone() };
        long.table.caption = Some(format!("{}end.", "wugs counted by hand, ".repeat(12)));
        let mut bare = RenderCandidate { id: "bare".into(), ..short.clone() };
        bare.table.caption = None;
        let lines = caption_lines(dir.path(), &[short, long, bare]).await.unwrap();
        assert!(lines[0] == 1 && lines[1] >= 3 && lines[2] == 0, "{lines:?}");
    }

    #[tokio::test]
    async fn batch_is_independent_of_candidate_order() {
        let dir = paper("order", LM);
        let mut all = first_of_each(&noted(), "article");
        all.extend(first_of_each(&small(), "article"));
        let forward = measure_batch(dir.path(), &all).await.unwrap();
        all.reverse();
        let mut backward = measure_batch(dir.path(), &all).await.unwrap();
        backward.reverse();
        assert_eq!(forward, backward);
    }

    #[tokio::test]
    async fn measured_layout_survives_reversed_class_sizes() {
        let dir = with_class("reversed", REVERSED);
        let all = renders(&noted());
        for (r, m) in all.iter().zip(measure_batch(dir.path(), &all).await.unwrap()) {
            assert!(close(m.body_pt, r.font_pt), "{m:?}");
            assert!(close(m.note_pt.unwrap(), asked_note(r).unwrap()), "{m:?}");
            assert_eq!(fits(&m, &policy()), m.upright, "{m:?}");
        }
    }

    #[tokio::test]
    async fn measured_class_body_and_notes_are_independent() {
        let dir = with_class("classsizes", "\\ProvidesClass{synth}\n\\LoadClass{article}\n\\RequirePackage{etoolbox}\n\\let\\tableorg\\table\n\\let\\endtableorg\\endtable\n\\renewenvironment{table}[1][t]{\\tableorg[#1]\\fontsize{8bp}{9.5bp}\\selectfont}{\\endtableorg}\n\\AtBeginEnvironment{tablenotes}{\\fontsize{7.5}{9}\\selectfont}\n");
        assert_eq!(measure_class_sizes(dir.path()).await.unwrap(), ClassTableSizes { body_pt: Some(8.03), note_pt: Some(7.5) });
        let plain = paper("classplain", "\\documentclass{article}");
        assert_eq!(measure_class_sizes(plain.path()).await.unwrap(), ClassTableSizes { body_pt: Some(10.0), note_pt: Some(10.0) });
        // a `tabular` that sets its own size is what the body is printed in
        let reset = with_class("classreset", REVERSED);
        assert_eq!(measure_class_sizes(reset.path()).await.unwrap().body_pt, Some(11.0));
    }

    #[tokio::test]
    async fn group_header_can_overflow_an_otherwise_narrow_table() {
        let dir = paper("group", LM);
        let mut long = small();
        long.blocks[0][1][0] = "A synthetic group heading so long that it alone is wider than the whole text block of the page, again and again and again".into();
        let pair = [renders(&small())[0].clone(), RenderCandidate { id: "long".into(), ..renders(&long)[0].clone() }];
        let m = measure_batch(dir.path(), &pair).await.unwrap();
        assert!(fits(&m[0], &policy()), "{:?}", m[0]);
        assert!(m[1].width_pt > m[1].available_pt && !fits(&m[1], &policy()), "{:?}", m[1]);
    }

    #[tokio::test]
    async fn notes_and_caption_contribute_to_height() {
        let dir = paper("height", LM);
        let bare = renders(&small())[0].clone();
        let mut uncaptioned = RenderCandidate { id: "uncaptioned".into(), ..bare.clone() };
        uncaptioned.table.caption = None;
        let m = measure_batch(dir.path(), &[uncaptioned, bare, renders(&noted())[0].clone()]).await.unwrap();
        assert!(m[1].height_pt > m[0].height_pt + 8.0, "caption: {m:?}");
        assert!(m[2].height_pt > m[1].height_pt + 16.0, "notes: {m:?}");
    }

    fn tall(rows: usize) -> Candidate {
        let block = |head: &str| {
            let mut b = grid(&[vec!["Measure", head]]);
            b.extend((0..rows).map(|i| vec![format!("Row {i}"), i.to_string()]));
            b
        };
        cand(&format!("tall{rows}"), vec![block("First"), block("Second")], vec![])
    }

    #[tokio::test]
    async fn overheight_stacked_table_is_rejected() {
        let dir = paper("tall", LM);
        let m = measure_batch(dir.path(), &[renders(&tall(3))[0].clone(), renders(&tall(45))[0].clone()]).await.unwrap();
        assert!(fits(&m[0], &policy()));
        assert!(m[1].height_pt > m[1].available_height_pt && !fits(&m[1], &policy()), "{:?}", m[1]);
    }

    #[tokio::test]
    async fn wide_intervals_stack_instead_of_shrinking_below_eight() {
        let dir = paper("stack", LM);
        let heads = ["First measure", "Second measure", "Third measure", "Fourth measure", "Fifth measure", "Sixth measure"];
        let value = "0.912 (0.884--0.936)";
        let part = |cols: &[&str]| grid(&[std::iter::once("Model").chain(cols.iter().copied()).collect(), std::iter::once("Alpha").chain(cols.iter().map(|_| value)).collect()]);
        let flat = cand("flat", vec![part(&heads)], vec![]);
        let stacked = cand("stacked", vec![part(&heads[..3]), part(&heads[3..])], vec![]);
        let mut all = renders(&flat);
        all.extend(renders(&stacked));
        assert!(all.iter().all(|r| r.font_pt >= 8.0));
        let m = measure_batch(dir.path(), &all).await.unwrap();
        let passes = |id: &str| all.iter().zip(&m).any(|(r, m)| r.candidate_id == id && fits(m, &policy()));
        assert!(!passes("flat") && passes("stacked"), "{:?}", m.iter().map(|m| (&m.id, m.width_pt, m.available_pt)).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn wide_environment_uses_the_actual_text_width() {
        let dir = paper("wide", "\\documentclass[twocolumn]{article}\n\\usepackage[T1]{fontenc}\n\\usepackage{lmodern}");
        let two = first_of_each(&noted(), "IEEEtran");
        assert_eq!(two.iter().map(|r| r.table.env.as_str()).collect::<Vec<_>>(), ["table", "table*", "sidewaystable*"]);
        let m = measure_batch(dir.path(), &two).await.unwrap();
        let page = page(dir.path()).await.unwrap();
        assert!(close(m[0].available_pt * PT_MM, page.column_mm) || (m[0].available_pt * PT_MM - page.column_mm).abs() < 0.1, "{m:?}");
        assert!((m[1].available_pt * PT_MM - page.text_mm).abs() < 0.1, "{m:?}");
        assert!(m[1].available_pt > m[0].available_pt + 20.0);
        assert!((m[2].available_pt * PT_MM - page.height_mm).abs() < 0.1 && (m[2].available_height_pt * PT_MM - page.text_mm).abs() < 0.1, "{m:?}");
        assert!(!m[2].upright && m[2].height_pt < m[2].available_height_pt, "{m:?}");
    }

    #[tokio::test]
    async fn identical_renders_are_measured_once() {
        let dir = paper("twice", LM);
        let first = renders(&small())[0].clone();
        let twin = RenderCandidate { id: "twin".into(), candidate_id: "other".into(), ..first.clone() };
        let all = [first.clone(), renders(&noted())[0].clone(), twin];
        assert_eq!(distinct(&all).0.len(), 2);
        let m = measure_batch(dir.path(), &all).await.unwrap();
        assert_eq!(m.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), [first.id.as_str(), all[1].id.as_str(), "twin"]);
        assert_eq!(MeasuredLayout { id: first.id.clone(), ..m[2].clone() }, m[0]);
    }

    #[tokio::test]
    async fn missing_measurement_is_not_a_pass() {
        let one = [renders(&small())[0].clone()];
        assert!(read_batch("", &HashMap::new(), &one).is_err());
        let partial = "PCM 0 a 345.0pt\nPCM 0 w 100.0pt\nPCM 0 p 2\nPCM g textheight 550.0pt\n";
        let glyph = Glyph { x: 0.0, y: 0.0, advance: 4.0, pt: 8.5, turned: false };
        let pages = HashMap::from([(2, vec![glyph])]);
        assert!(read_batch(partial, &pages, &one).is_err(), "no height");
        assert!(read_batch(&format!("{partial}PCM 0 h 90.0pt\n"), &pages, &one).is_ok());
        assert!(read_batch(&format!("{partial}PCM 0 h 90.0pt\n"), &HashMap::from([(2, vec![])]), &one).is_err(), "nothing printed");
        // LaTeX cannot set it: an error, not a measurement
        let dir = paper("broken", LM);
        let mut bad = one[0].clone();
        bad.table.rows[2][0].text = "\\undefinedcommand".into();
        assert!(measure_batch(dir.path(), &[bad]).await.is_err());
        let lost = paper("lost", "\\documentclass{article}\n\\usepackage{newunicodechar}");
        let mut c = small();
        c.blocks[0][2][0] = "中".into();
        assert!(measure_batch(lost.path(), &[renders(&c)[0].clone()]).await.is_err(), "a character the font lacks");
    }

    fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).map(|p| (p.clone(), std::fs::read(&p).unwrap_or_default())).collect();
        out.sort();
        out
    }

    #[tokio::test]
    async fn probe_leaves_the_original_paper_untouched() {
        let dir = with_class("untouched", REVERSED);
        let before = files(dir.path());
        measure_batch(dir.path(), &first_of_each(&noted(), "article")).await.unwrap();
        measure_class_sizes(dir.path()).await.unwrap();
        measure(dir.path(), &parsed("{ll}\na & b \\\\")).await.unwrap();
        assert_eq!(files(dir.path()), before);
    }

    #[tokio::test]
    async fn probe_uses_the_export_engine() {
        assert!(tool("xelatex").is_some(), "NOT RUN: no xelatex on this machine");
        // fontspec only compiles under XeTeX or LuaTeX
        let dir = paper("xetex", "\\documentclass{article}\n\\usepackage{fontspec}");
        let work = TempWorkDir::create("test-setup").unwrap();
        assert_eq!(setup(dir.path(), work.path()).await.unwrap().engine, "xelatex");
        let all = first_of_each(&noted(), "article");
        // at 8.5 pt the math here comes from fonts with no such size, and the smaller print is what is reported
        for (r, m) in all.iter().zip(measure_batch(dir.path(), &all).await.unwrap()) {
            assert!(close(m.body_pt, 8.0) && close(r.font_pt, 8.5) && m.warnings.iter().any(|w| w.contains("表身")), "{m:?}");
            assert!(close(m.note_pt.unwrap(), asked_note(r).unwrap()), "{m:?}");
            // the body came out at the notes' own size, and notes must stay under the body as printed
            assert!(!fits(&m, &policy()), "{m:?}");
        }
        assert_eq!(measure_class_sizes(dir.path()).await.unwrap().body_pt, Some(10.0));
    }

    /// A class whose text font prints a tenth smaller than the size it is asked for.
    const SHRUNK: &str = "\\ProvidesClass{synth}\n\\LoadClass{article}\n\\RequirePackage[T1]{fontenc}\n\\DeclareFontFamily{T1}{shrunk}{}\n\\DeclareFontShape{T1}{shrunk}{m}{n}{<-> s * [0.9] ec-lmr10}{}\n\\DeclareFontShape{T1}{shrunk}{m}{it}{<-> s * [0.9] ec-lmri10}{}\n\\renewcommand\\rmdefault{shrunk}\n";

    #[tokio::test]
    async fn font_substitution_is_detected() {
        let dir = with_class("shrunk", SHRUNK);
        let all = [renders(&noted())[0].clone()];
        let m = measure_batch(dir.path(), &all).await.unwrap().remove(0);
        assert!(close(m.body_pt, all[0].font_pt * 0.9), "{m:?}");
        assert!(close(m.note_pt.unwrap(), asked_note(&all[0]).unwrap() * 0.9), "{m:?}");
        assert_eq!(m.warnings.len(), 2, "{m:?}");
    }

    #[tokio::test]
    async fn measured_font_substitution_cannot_fake_compliance() {
        let dir = with_class("fake", SHRUNK);
        let all: Vec<_> = renders(&small()).into_iter().filter(|r| r.font_pt == 8.0).collect();
        let m = measure_batch(dir.path(), &all).await.unwrap();
        assert!(m.iter().all(|m| close(m.body_pt, 7.2) && m.width_pt < m.available_pt - 1.0 && !fits(m, &policy())), "{m:?}");
    }

    #[tokio::test]
    async fn decorated_probe_really_changes_size() {
        let dir = with_class("decorated", REVERSED);
        let t = renders(&small())[0].table.clone();
        let mut t = TexTable { env: "table".into(), caption: None, label: None, ..t };
        t.font = Some(textable::size_command(9.0));
        let m = measure(dir.path(), &t).await.unwrap();
        let at = |pt| m.widths[&textable::size_command(pt)];
        assert!(at(9.0) > at(8.5) && at(8.5) > at(8.0), "{:?}", m.widths);
        assert!(m.widths["normalsize"] > m.widths["footnotesize"], "the columns' own size is replaced: {:?}", m.widths);
    }

    #[test]
    fn preserves_printed_size_judgement() {
        let at = |x: f64, y: f64, pt: f64| Glyph { x, y, advance: 4.0, pt, turned: false };
        // a line of 8 pt: a raised mark and a lowered index beside it do not count
        let line = [at(0.0, 100.0, 8.0), at(4.0, 100.0, 8.0), at(8.0, 103.0, 5.6), at(12.0, 98.8, 5.6)];
        assert_eq!(printed_pt(&line, 8.0), Some(8.0));
        // small text on the baseline, or on a line of its own, does
        assert_eq!(printed_pt(&[at(0.0, 100.0, 8.0), at(4.0, 100.0, 7.0)], 8.0), Some(7.0));
        assert_eq!(printed_pt(&[at(0.0, 100.0, 8.0), at(0.0, 90.0, 6.0)], 8.0), Some(6.0));
        // nothing under what was asked: the largest
        assert_eq!(printed_pt(&[at(0.0, 100.0, 8.0), at(4.0, 100.0, 10.0)], 8.0), Some(10.0));
        assert_eq!(printed_pt(&[], 8.0), None);
        // a mark far along the same line is still a mark
        assert_eq!(printed_pt(&[at(0.0, 100.0, 8.0), at(300.0, 103.0, 5.6)], 8.0), Some(8.0));
    }

    #[tokio::test]
    async fn row_name_marks_do_not_count_as_print_size() {
        let dir = paper("rowmarks", LM);
        let note = |id, text: &str, anchors| TableNote { id, text: text.into(), anchors, entries: vec![] };
        let c = Candidate { id: "rows".into(), notes: vec![note(1, "Set one, the first set.", vec![(0, 1, 0)]), note(2, "Alpha, the alpha definition.", vec![(0, 2, 0)])], ..small() };
        let r = [renders(&c)[0].clone()];
        let m = measure_batch(dir.path(), &r).await.unwrap().remove(0);
        assert!(close(m.body_pt, r[0].font_pt) && m.one_line && m.warnings.is_empty() && fits(&m, &policy()), "{m:?}");
    }

    #[tokio::test]
    async fn note_lines_are_counted_on_the_page() {
        let dir = paper("notelines", "\\documentclass{article}\n\\usepackage{lmodern}");
        let noted = measure_batch(dir.path(), &renders(&noted())[..1]).await.unwrap();
        // a general remark, and one long note that runs over
        assert!(noted[0].note_lines.is_some_and(|n| n >= 3), "{:?}", noted[0]);
        assert_eq!(measure_batch(dir.path(), &renders(&small())[..1]).await.unwrap()[0].note_lines, None);
    }

    #[tokio::test]
    async fn printed_notes_are_flush_hanging_and_lettered_as_the_body() {
        let dir = paper("notehang", "\\documentclass{article}\n\\usepackage{lmodern}");
        let first = renders(&noted());
        let work = TempWorkDir::create("test-notehang-run").unwrap();
        let setup = setup(dir.path(), work.path()).await.unwrap();
        let log = compile(&setup, work.path(), &batch_document(&setup.preamble, &first[..1])).await.unwrap();
        let number = |key| marks(&log)[&("0", key)] as u32;
        let pages = read_pdf(work.path().join("probe.pdf"), [number("p"), number("q")].into_iter().collect()).await.unwrap();
        // one raising gives a letter about 0.7 of its text; raised twice it comes to 0.63
        let ratio = |g: &[Glyph]| {
            let largest = g.iter().map(|g| g.pt).fold(0.0, f64::max);
            g.iter().map(|g| g.pt).fold(f64::INFINITY, f64::min) / largest
        };
        let (body, notes) = (&pages[&number("p")], &pages[&number("q")]);
        assert!(ratio(body) > 0.68 && ratio(notes) > 0.68, "{} {}", ratio(body), ratio(notes));
        let mut lines: Vec<(i64, f64)> = vec![];
        let mut sorted: Vec<&Glyph> = notes.iter().collect();
        sorted.sort_by(|a, b| b.y.total_cmp(&a.y));
        let largest = notes.iter().map(|g| g.pt).fold(0.0, f64::max);
        for g in sorted.iter().filter(|g| g.pt >= 0.9 * largest) {
            match lines.last_mut().filter(|(y, _)| (*y - g.y.round() as i64).abs() <= 1) {
                Some((_, x)) => *x = x.min(g.x),
                None => lines.push((g.y.round() as i64, g.x)),
            }
        }
        let left = notes.iter().map(|g| g.x).fold(f64::INFINITY, f64::min);
        let letter = notes.iter().filter(|g| g.pt < 0.9 * largest).map(|g| g.x).fold(f64::INFINITY, f64::min);
        assert!(lines.len() >= 3, "{lines:?}");
        assert!(lines[0].1 - left < 1.0, "the general note is indented: {lines:?} {left}");
        assert!(letter - left < 1.0, "the letter is indented: {letter} {left}");
        assert!(lines[1].1 - left > 2.0 && lines[2..].iter().all(|(_, x)| (x - lines[1].1).abs() < 1.0), "no hanging indent: {lines:?}");
    }

    // A note is as wide as its table: measured across the page it looks shorter than it prints.
    #[tokio::test]
    async fn note_lines_follow_the_tables_width() {
        let dir = paper("notewidth", "\\documentclass{article}\n\\usepackage{lmodern}");
        let note = TableNote { id: 1, text: "A synthetic remark that runs on and on, ".repeat(5), anchors: vec![(0, 0, 1)], entries: vec![] };
        let narrow = Candidate { id: "narrow".into(), notes: vec![note.clone()], ..small() };
        let wider = vec![vec!["Measure of the synthetic model on the test data".to_string(), "Value of the first synthetic run".into(), "Value of the second run".into()], vec!["Alpha".into(), "1".into(), "2".into()]];
        let wide = Candidate { id: "wide".into(), blocks: vec![wider], notes: vec![note], ..small() };
        // the same note under two widths, in one batch
        let all = [renders(&narrow).remove(0), renders(&wide).remove(0)];
        let m = measure_batch(dir.path(), &all).await.unwrap();
        let (narrow, wide) = (m[0].note_lines.unwrap(), m[1].note_lines.unwrap());
        assert!(m[0].width_pt < 0.6 * m[1].width_pt && narrow > wide, "{m:?}");
        // as many as the page itself shows
        assert!(narrow as f64 >= 0.7 * wide as f64 * m[1].width_pt / m[0].width_pt, "{m:?}");
    }
}
