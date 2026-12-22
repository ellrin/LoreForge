// Preview of LaTeX: math through KaTeX, text commands as HTML, and the
// elements a paper inserts (figures, tables, lists, theorems, algorithms)
// as blocks. Numbers for labels and citations come from the last compile
// when there is one, so they match the PDF; otherwise they are counted here.
// This is a reading aid for the editor; the submitted PDF is always built by
// real LaTeX with the publisher's class.

const MATH_ENVS = ["equation", "align", "gather", "multline", "eqnarray", "displaymath", "math", "flalign", "alignat"];

window.PCTex = (() => {
  let macros = {};
  let labels = {};   // label -> printed number
  let kinds = {};    // label -> "fig" | "tab" | "eq" | "sec" | "thm" | "alg"
  let cites = {};    // key -> { n, author?, year? }
  let compiled = {}; // labels from the last compile
  let figureBase = "";

  // Font packages KaTeX does not know, mapped to what it does.
  const BUILTIN = {
    "\\mathbbmss": "\\mathbb", "\\mathbbm": "\\mathbb", "\\mathds": "\\mathbb", "\\bbm": "\\mathbb",
    "\\bm": "\\boldsymbol", "\\Checkmark": "\\checkmark", "\\XSolid": "\\times", "\\mathbold": "\\boldsymbol",
    "\\textsc": "\\text", "\\up": "\\text", "\\degree": "^\\circ", "\\ensuremath": "",
  };

  // KaTeX output by (display mode, source), valid for one macro table: a
  // paper repeats the same symbols hundreds of times, and re-rendering a
  // paragraph reuses what is already drawn. Cleared when the macros change.
  const kcache = new Map();  // key -> rendered template (insertion order = least recently used first)
  const ksize = new Map();   // key -> [width, height] in px as last drawn, to reserve space
  const KCACHE_MAX = 6000;
  let macroKey = "";
  let figSizes = {};         // \includegraphics path -> [w, h] (any unit; the ratio is used)

  function setMacros(m) {
    macros = { ...BUILTIN, ...m };
    const key = JSON.stringify(macros);
    if (key !== macroKey) { kcache.clear(); ksize.clear(); macroKey = key; }
  }

  /** Numbers from the server: { labels, cites, compiled }. */
  function setNumbers(n) {
    compiled = n?.labels ?? {};
    cites = n?.cites ?? {};
  }
  function setFigureBase(url) { figureBase = url; }
  function setFigureSizes(s) { figSizes = { ...figSizes, ...(s ?? {}) }; }

  // ── Numbering ───────────────────────────────────────
  const FLOAT_KIND = { figure: "fig", "figure*": "fig", wrapfigure: "fig", table: "tab", "table*": "tab", sidewaystable: "tab", algorithm: "alg", "algorithm*": "alg" };
  const THEOREMS = ["theorem", "lemma", "proposition", "corollary", "definition", "remark", "assumption", "example", "conjecture", "claim", "problem"];
  const THM_NAME = { theorem: "Theorem", lemma: "Lemma", proposition: "Proposition", corollary: "Corollary", definition: "Definition", remark: "Remark", assumption: "Assumption", example: "Example", conjecture: "Conjecture", claim: "Claim", problem: "Problem", proof: "Proof" };

  // What numbering looks at in a paragraph (headings, environments, labels,
  // row breaks, \nonumber), in order. Kept per paragraph text, so after an
  // edit only the changed paragraphs are scanned again.
  const NUMBER_RE = /\\(subsubsection|subsection)\*?\{|\\begin\{([a-zA-Z*]+)\}|\\label\{([^}]*)\}|\\\\|\\(nonumber|notag)\b|\\end\{([a-zA-Z*]+)\}/g;
  const tokenCache = new Map();
  function numberTokens(raw) {
    let t = tokenCache.get(raw);
    if (!t) {
      t = [...stripComments(raw).matchAll(NUMBER_RE)].map((m) => [...m]);
      if (tokenCache.size > 20000) tokenCache.clear();
      tokenCache.set(raw, t);
    }
    return t;
  }

  /** Count labels in reading order; a compile's numbers win where known.
   *  `sections` is [{ title, paragraphs }]. */
  function number(sections, front = "") {
    labels = {};
    kinds = {};
    const count = { eq: 0, fig: 0, tab: 0, alg: 0, thm: 0 };
    let sec = 0, sub = 0, subsub = 0;
    const put = (key, n, kind) => { kinds[key] = kind; labels[key] = compiled[key] ?? String(n); };
    // the title block comes first: a figure there is Fig. 1
    const all = front.trim() ? [{ front: true, paragraphs: [front] }, ...sections] : sections;
    all.forEach((s) => {
      if (!s.front) { sec++; sub = 0; subsub = 0; }
      (s.tail?.match(/\\label\{([^}]*)\}/g) ?? []).forEach((l) => put(l.slice(7, -1), sec, "sec"));
      s.paragraphs.forEach((raw) => {
        // walk environments and headings in order
        const stack = [];
        let pending = null;
        for (const m of numberTokens(raw)) {
          if (m[1] === "subsection") { sub++; subsub = 0; pending = { kind: "sec", n: `${sec}.${sub}` }; }
          else if (m[1] === "subsubsection") { subsub++; pending = { kind: "sec", n: `${sec}.${sub}.${subsub}` }; }
          else if (m[2]) {
            const env = m[2], base = env.replace("*", "");
            const frame = { env, n: null, kind: null, numbered: false };
            if (FLOAT_KIND[env]) { frame.kind = FLOAT_KIND[env]; frame.n = ++count[frame.kind]; }
            else if (MATH_ENVS.includes(base) && !env.endsWith("*") && base !== "math" && base !== "displaymath") {
              frame.kind = "eq"; frame.n = ++count.eq; frame.numbered = true; frame.multi = ["align", "gather", "eqnarray", "flalign", "alignat"].includes(base);
            } else if (THEOREMS.includes(base)) { frame.kind = "thm"; frame.n = ++count.thm; }
            stack.push(frame);
            pending = null;
          } else if (m[3]) {
            const top = [...stack].reverse().find((f) => f.kind);
            if (top) put(m[3], top.n, top.kind);
            else if (pending) put(m[3], pending.n, pending.kind);
          } else if (m[0] === "\\\\") {
            // next row of a multi-line equation gets its own number
            const top = stack[stack.length - 1];
            if (top?.multi && top.numbered) { top.n = ++count.eq; }
            else if (top?.multi) { top.numbered = true; top.n = ++count.eq; }
          } else if (m[4]) {
            const top = stack[stack.length - 1];
            if (top?.multi && top.numbered) { count.eq--; top.numbered = false; }
            else if (top?.kind === "eq" && top.numbered) { count.eq--; top.numbered = false; }
          } else if (m[5]) {
            stack.pop();
          }
        }
      });
    });
    return labels;
  }

  // Running counters while the page renders in reading order: a labelled
  // item takes its known number (and moves the counter there), others count on.
  const ctr = { eq: 0, fig: 0, tab: 0, alg: 0, thm: 0 };
  let romanKinds = new Set(); // kinds the class numbers in Roman (IEEE tables)
  function resetCounters() {
    Object.keys(ctr).forEach((k) => (ctr[k] = 0));
    romanKinds = new Set(Object.entries(compiled).filter(([k, v]) => kinds[k] && /^[IVXL]+$/.test(v)).map(([k]) => kinds[k]));
  }
  const ROMAN = [[1000, "M"], [900, "CM"], [500, "D"], [400, "CD"], [100, "C"], [90, "XC"], [50, "L"], [40, "XL"], [10, "X"], [9, "IX"], [5, "V"], [4, "IV"], [1, "I"]];
  const toRoman = (n) => ROMAN.reduce((s, [v, r]) => { while (n >= v) { s += r; n -= v; } return s; }, "");
  const fromRoman = (r) => { let n = 0, i = 0; for (const [v, sym] of ROMAN) while (r.startsWith(sym, i)) { n += v; i += sym.length; } return i === r.length ? n : NaN; };
  function next(kind, key) {
    const known = key ? compiled[key] ?? null : null;
    if (known) {
      const v = /^\d+$/.test(known) ? +known : fromRoman(known);
      if (!Number.isNaN(v)) ctr[kind] = v; else ctr[kind]++;
      return known;
    }
    ctr[kind]++;
    // the class numbers this kind in Roman (IEEE tables): follow it
    return romanKinds.has(kind) ? toRoman(ctr[kind]) : String(ctr[kind]);
  }

  // Numbers on the page sit in their own nodes (.pc-num: equation tags,
  // "Fig. 3", "Theorem 2"), so after an edit they are rewritten in reading
  // order without drawing any formula again. The same running counter as a
  // full render, so both give the same numbers.
  const numNode = (kind, key, n) => { const s = el("span", "pc-num", n); s.dataset.kind = kind; if (key) s.dataset.key = key; return s; };
  /** Renumber every .pc-num under root in document order, then the references. */
  function renumber(root) {
    resetCounters();
    for (const n of root.getElementsByClassName("pc-num")) {
      const v = next(n.dataset.kind, n.dataset.key || null);
      if (n.textContent !== v) n.textContent = v;
    }
    updateRefs(root);
  }
  /** Rewrite \ref texts (and table captions' numbers) under root from the labels. */
  function updateRefs(root) {
    for (const n of root.getElementsByClassName("ref")) {
      if (!n.dataset.cmd) continue;
      const [t, missing] = refText(n.dataset.cmd, n.title);
      if (n.textContent !== t) n.textContent = t;
      n.classList.toggle("missing", missing);
    }
    for (const n of root.getElementsByClassName("pc-lab")) {
      const v = labels[n.dataset.key] ?? compiled[n.dataset.key] ?? "";
      if (n.textContent !== v) n.textContent = v;
    }
  }

  // ── Source helpers ──────────────────────────────────
  // Code shown as typed: \verb|…| and verbatim-like environments. A % inside
  // is code, not a comment.
  const CODE_ENVS = "verbatim\\*?|Verbatim|BVerbatim|lstlisting|minted|alltt";
  const VERBATIM_RE = new RegExp(`\\\\begin\\{(${CODE_ENVS})\\}[\\s\\S]*?\\\\end\\{\\1\\}|\\\\verb\\*?([^a-zA-Z\\s*])[^\\n]*?\\2`, "g");
  /** Drop % comments (and the line break they swallow), keep \%. */
  function stripComments(t) {
    const strip = (s) => s.replace(/(?<!\\)%[^\n]*(\n[ \t]*)?/g, "");
    let out = "", last = 0;
    for (const m of t.matchAll(VERBATIM_RE)) {
      out += strip(t.slice(last, m.index)) + m[0];
      last = m.index + m[0].length;
    }
    return out + strip(t.slice(last));
  }
  /** \begin{lstlisting}…: a <pre> of the code as typed. */
  function codeNode(env, body) {
    let b = body;
    if (env !== "verbatim" && env !== "verbatim*" && env !== "alltt") { const o = optional(b, 0); if (o) b = b.slice(o[1]); }
    if (env === "minted") { const g = required(b, 0); if (g) b = b.slice(g[1]); }
    b = b.replace(/^[ \t]*\n/, "").replace(/\n[ \t]*$/, "");
    const pre = el("pre", "tex-code");
    const code = el("code");
    if (env === "lstlisting") {
      // escapeinside (*…*) holds LaTeX, usually comments
      b.split(/\(\*([\s\S]*?)\*\)/).forEach((part, x) => code.append(x % 2 ? render(part) : document.createTextNode(part)));
    } else code.textContent = b;
    pre.append(code);
    return pre;
  }

  // Read a balanced {group} starting at s[i] === "{". Returns [content, nextIndex].
  function group(s, i) {
    let depth = 0;
    for (let j = i; j < s.length; j++) {
      if (s[j] === "\\") { j++; continue; }
      if (s[j] === "{") depth++;
      else if (s[j] === "}" && --depth === 0) return [s.slice(i + 1, j), j + 1];
    }
    return [s.slice(i + 1), s.length];
  }
  // Optional [arg] at s[i] (spaces skipped). Returns [content, nextIndex] or null.
  function optional(s, i) {
    let j = i;
    while (s[j] === " ") j++;
    if (s[j] !== "[") return null;
    let depth = 0;
    for (let k = j; k < s.length; k++) {
      if (s[k] === "{") depth++;
      else if (s[k] === "}") depth--;
      else if (s[k] === "]" && depth === 0) return [s.slice(j + 1, k), k + 1];
    }
    return null;
  }
  // {arg} at s[i] after spaces and line breaks.
  function required(s, i) {
    let j = i;
    while (s[j] === " " || s[j] === "\n") j++;
    return s[j] === "{" ? group(s, j) : null;
  }
  /** Body of \begin{env}...\end{env} starting at i (just after \begin{env}); nested same-name envs balanced. */
  function envBody(s, i, env) {
    const open = `\\begin{${env}}`, close = `\\end{${env}}`;
    let depth = 1, j = i;
    while (depth > 0) {
      const a = s.indexOf(open, j), b = s.indexOf(close, j);
      if (b < 0) return [s.slice(i), s.length];
      if (a >= 0 && a < b) { depth++; j = a + open.length; }
      else { depth--; j = b + close.length; if (depth === 0) return [s.slice(i, b), j]; }
    }
    return [s.slice(i), s.length];
  }

  const el = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

  // ── Math ────────────────────────────────────────────
  // While `lazy` is on (the page and the navigator), a formula becomes a
  // placeholder of the size it will take; hydrate() draws it when it comes
  // near the view (lazy.js). Elsewhere formulas are drawn at once.
  let lazy = false;
  /** Run fn with formulas left as placeholders. */
  function lazily(fn) { const was = lazy; lazy = true; try { return fn(); } finally { lazy = was; } }

  /** `tags`: for a display equation, its numbered rows [{ key, n }] in order. */
  function katexNode(src, display, tags = []) {
    const span = document.createElement(display ? "div" : "span");
    span.className = display ? "math display" : "math";
    src = stripComments(src);
    if (!window.katex) { span.textContent = src; return span; }
    span._tex = { src, display, tags };
    if (lazy) placeholder(span); else fill(span);
    return span;
  }

  const cacheKey = (t) => `${t.display ? "D" : "I"}${t.src}`;

  // Visible width of inline math in em, roughly: commands that only style or
  // place count nothing, other commands one glyph, sub/superscripts less.
  const QUIET = /\\(left|right|big|Big|bigg|Bigg|mathrm|mathbf|mathit|mathsf|mathtt|mathcal|mathbb|mathfrak|boldsymbol|bm|tilde|widetilde|hat|widehat|bar|overline|vec|dot|ddot|text|textrm|operatorname|mathop|frac|dfrac|tfrac|sqrt|limits|displaystyle|,|;|!|:)(?![a-zA-Z])/g;
  function estimateEm(src) {
    const s = src.replace(QUIET, "").replace(/\\[a-zA-Z]+/g, "x").replace(/\\./g, "x");
    let w = 0, small = 0;
    for (const c of s) {
      if (c === "_" || c === "^") { small = 1; continue; }
      if (c === "{" ) { if (small) small = 2; continue; }
      if (c === "}") { small = 0; continue; }
      if (/\s/.test(c)) continue;
      w += small ? 0.4 : /[=+<>-]/.test(c) ? 0.9 : 0.55;
      if (small === 1) small = 0;
    }
    return Math.max(0.6, w);
  }
  function estimateDisplayEm(src) {
    const rows = (src.match(/\\\\/g)?.length ?? 0) + 1;
    const tall = /\\(frac|dfrac|sum|prod|int|oint|begin\{(cases|pmatrix|bmatrix|matrix|array))/.test(src) ? 1.2 : 0;
    return 2.2 + (rows - 1) * 1.7 + tall * (rows > 1 ? 0.5 : 1);
  }

  /** An empty box holding the formula's place (and its numbers, so renumbering sees them). */
  function placeholder(span) {
    const t = span._tex;
    span.classList.add("pending");
    const size = ksize.get(cacheKey(t));
    if (t.display) {
      span.style.height = size ? `${size[1]}px` : `${estimateDisplayEm(t.src)}em`;
      if (t.tags.length) {
        const tags = el("span", "pc-tags");
        t.tags.forEach((g) => { const r = el("span", "pc-tag"); r.append("(", numNode("eq", g.key, g.n), ")"); tags.append(r); });
        span.append(tags);
      }
    } else span.style.width = size ? `${size[0]}px` : `${estimateEm(t.src)}em`;
  }

  /** Draw a formula (from the cache when the same source was drawn before). */
  function fill(span) {
    const t = span._tex;
    if (!t) return;
    // current numbers: the placeholder's (renumbered since), else those given
    const nums = span.classList.contains("pending") ? [...span.getElementsByClassName("pc-num")].map((n) => n.textContent) : t.tags.map((g) => g.n);
    const key = cacheKey(t);
    let tpl = kcache.get(key);
    if (tpl) { kcache.delete(key); kcache.set(key, tpl); }
    else {
      tpl = document.createElement("span");
      try {
        // KaTeX writes \gdef into the macro table it is given: hand it a copy
        katex.render(t.src, tpl, { displayMode: t.display, throwOnError: false, macros: { ...macros }, strict: "ignore", trust: false });
      } catch { tpl.textContent = t.src; }
      kcache.set(key, tpl);
      if (kcache.size > KCACHE_MAX) kcache.delete(kcache.keys().next().value);
    }
    const parts = [];
    for (const c of tpl.childNodes) parts.push(c.cloneNode(true));
    span.replaceChildren(...parts);
    span.classList.remove("pending");
    span.style.height = span.style.width = "";
    delete span._tex;
    // KaTeX drew each number as \tag{0}: that 0 becomes the number's own node
    if (t.tags.length) {
      span.querySelectorAll(".tag .mord.text").forEach((mt, i) => {
        const g = t.tags[i];
        const zero = g && [...mt.querySelectorAll("span")].find((s) => !s.firstElementChild && s.textContent === "0");
        if (!zero) return;
        zero.classList.add("pc-num");
        zero.dataset.kind = "eq";
        if (g.key) zero.dataset.key = g.key;
        zero.textContent = nums[i] ?? g.n;
      });
    }
    return key;
  }

  /** Draw the formulas and images left as placeholders under root. */
  function hydrate(root) {
    const spans = [...root.querySelectorAll(".math.pending")];
    const drawn = spans.map((s) => [s, fill(s)]);
    // remember the drawn size, so the next placeholder for it is exact
    for (const [s, key] of drawn) {
      if (!key || !s.isConnected) continue;
      const w = s.offsetWidth, h = s.offsetHeight;
      if (w || h) ksize.set(key, [w, h]);
    }
    if (ksize.size > KCACHE_MAX * 2) ksize.clear();
    root.querySelectorAll("img.pending").forEach(loadImage);
  }
  const hasPending = (root) => !!root.querySelector?.(".math.pending, img.pending");

  function envNode(env, body) {
    const base = env.replace("*", "");
    const star = env.endsWith("*");
    const src = stripComments(body);
    const rows = src.split(/\\\\(?:\[[^\]]*\])?/);
    // Numbers are drawn as \tag{0} and filled in afterwards (fill), so the
    // cached drawing does not depend on them.
    const tags = [];
    if (["align", "eqnarray", "flalign", "alignat", "gather"].includes(base)) {
      // KaTeX tags rows of align/gather; every row gets its number or \notag
      // (an untagged row would be numbered by KaTeX's own counter).
      const out = base === "gather" ? "gather" : "align";
      const tagged = rows.filter((r, x) => r.trim() || x < rows.length - 1).map((r) => {
        const lab = r.match(/\\label\{([^}]*)\}/);
        let clean = r.replace(/\\label\{[^}]*\}/g, "").replace(/\\nonumber|\\notag/g, "");
        if (base === "eqnarray") clean = clean.replace(/&\s*([=<>]|\\[a-zA-Z]+)\s*&/, "&$1 ");
        if (base === "alignat") clean = clean.replace(/^\s*\{\d+\}/, "");
        const n = !star && !/\\nonumber|\\notag/.test(r) ? next("eq", lab?.[1]) : null;
        if (n) tags.push({ key: lab?.[1] ?? null, n });
        return `${clean}${n ? "\\tag{0}" : "\\notag"}`;
      });
      return katexNode(`\\begin{${out}}${tagged.join("\\\\\n")}\n\\end{${out}}`, true, tags);
    }
    const lab = src.match(/\\label\{([^}]*)\}/);
    let inner = src.replace(/\\label\{[^}]*\}/g, "");
    const n = !star && base !== "math" && base !== "displaymath" && !/\\nonumber|\\notag/.test(inner) ? next("eq", lab?.[1]) : null;
    if (base === "multline") inner = `\\begin{gathered}${inner}\n\\end{gathered}`;
    if (n) tags.push({ key: lab?.[1] ?? null, n });
    return katexNode(n ? `${inner}\n\\tag{0}` : inner, true, tags);
  }

  // ── Citations and references ────────────────────────
  function compress(nums) {
    const n = [...new Set(nums)].sort((a, b) => a - b);
    const out = [];
    for (let i = 0; i < n.length; i++) {
      let j = i;
      while (j + 1 < n.length && n[j + 1] === n[j] + 1) j++;
      out.push(j - i >= 2 ? `${n[i]}–${n[j]}` : n.slice(i, j + 1).join(", "));
      i = j;
    }
    return out.join(", ");
  }

  function citeNode(cmd, keys, note) {
    const n = el("span", "cite");
    n.dataset.citeCmd = cmd;
    n.dataset.citeKeys = keys.join(",");
    if (note) {
      note = note.replace(/~/g, "\u00a0"); // p.~4 → p. 4, as LaTeX prints it
      n.dataset.citeNote = note;
    }
    fillCiteNode(n, cmd, keys, note);
    return n;
  }

  function fillCiteNode(n, cmd, keys, note) {
    const found = keys.map((k) => cites[k]);
    n.title = keys.join(", ");
    n.classList.toggle("missing", found.some((c) => !c));
    const authorYear = found.length && found.every((c) => c?.author);
    if (authorYear) {
      const one = (c) => cmd === "citet" || cmd === "textcite" ? `${c.author} (${c.year})`
        : cmd === "citeauthor" ? c.author : cmd === "citeyear" ? c.year : `${c.author}, ${c.year}`;
      const body = found.map(one).join("; ");
      n.textContent = cmd === "citet" || cmd === "textcite" || cmd === "citeauthor" || cmd === "citeyear" || cmd === "citealp" ? body
        : `(${body}${note ? `, ${note}` : ""})`;
      return;
    }
    const nums = found.map((c, i) => c?.n ?? keys[i]);
    const ints = nums.every((x) => /^\d+$/.test(x));
    n.textContent = `[${ints ? compress(nums.map(Number)) : nums.join(", ")}${note ? `, ${note}` : ""}]`;
  }

  const CITE_SCAN_RE = /\\(?:cite|citep|citet|citealp|citealt|citeauthor|citeyear|autocite|parencite|textcite)\*?(?:\[[^\]]*\]){0,2}\{([^}]+)\}/g;

  /** Manually renumber numeric citations in current first-appearance order across sections
   *  (instant in-memory pass without re-running pdflatex/bibtex) and refresh all live badges. */
  function renumberCites(sections, front = "", root = document) {
    const order = [];
    const seen = new Set();
    const scan = (raw) => {
      const s = stripComments(String(raw ?? ""));
      CITE_SCAN_RE.lastIndex = 0;
      let m;
      while ((m = CITE_SCAN_RE.exec(s)) !== null) {
        for (const k of m[1].split(",").map((x) => x.trim()).filter(Boolean)) {
          if (!seen.has(k)) { seen.add(k); order.push(k); }
        }
      }
    };
    if (front) scan(front);
    for (const sec of (sections ?? [])) {
      for (const p of (sec.paragraphs ?? [])) scan(p);
    }
    const next = { ...cites };
    order.forEach((k, i) => {
      const prev = next[k];
      next[k] = prev ? { ...prev, n: String(i + 1) } : { n: String(i + 1) };
    });
    cites = next;
    root.querySelectorAll?.("span.cite[data-cite-keys]").forEach((el) => {
      const keys = el.dataset.citeKeys.split(",").filter(Boolean);
      fillCiteNode(el, el.dataset.citeCmd || "cite", keys, el.dataset.citeNote || "");
    });
    root.querySelectorAll?.(".tex-bib li").forEach((li) => {
      const key = li.title;
      const numEl = li.querySelector(".bib-n");
      if (key && numEl && cites[key] && !cites[key].author) {
        numEl.textContent = `[${cites[key].n}]`;
      }
    });
    return order.length;
  }

  // The journal's reference words (template.toml [ref_words], on
  // state.paper.ref_words): { fig, tab, eq, sec, sentence_start: { kind: word }, mode }.
  // Without them: what \cref prints here (REF_PREFIX) and what an inserted
  // reference starts with (INSERT_WORD), as always.
  const REF_PREFIX = { fig: "Fig.", tab: "Table", eq: "Eq.", sec: "Section", alg: "Algorithm", thm: "Theorem" };
  const INSERT_WORD = { fig: "Fig.", tab: "Table", eq: "", sec: "Section", alg: "Algorithm", thm: "Theorem" };
  const RULE_KINDS = ["fig", "tab", "eq", "sec"];
  const refRules = () => (typeof state !== "undefined" && state.paper?.ref_words) || {};
  const cleveref = () => /^\s*cleveref\s*$/i.test(refRules().mode ?? "");
  /** The word before a reference of `kind`: the journal's sentence-start word, its word, else `fallback`'s. */
  function refWord(kind, atSentenceStart, fallback = INSERT_WORD) {
    const r = refRules();
    const start = r.sentence_start?.[kind];
    if (atSentenceStart && typeof start === "string") return start.trim();
    if (RULE_KINDS.includes(kind) && typeof r[kind] === "string") return r[kind].trim();
    return fallback[kind] ?? "";
  }
  /** LaTeX for a reference to `key` as the journal writes it: `Fig.~\ref{fig:a}`,
   *  `\eqref{eq:a}`, or `\cref{…}` / `\Cref{…}` (sentence start) for cleveref. */
  function refSnippet(kind, key, atSentenceStart = false) {
    if (cleveref()) return `\\${atSentenceStart ? "Cref" : "cref"}{${key}}`;
    const cmd = kind === "eq" ? "eqref" : "ref";
    const w = refWord(kind, atSentenceStart);
    return w ? `${w}~\\${cmd}{${key}}` : `\\${cmd}{${key}}`;
  }
  /** What \cmd{key} prints: [text, missing]. */
  function refText(cmd, key) {
    const num = labels[key] ?? compiled[key];
    if (!num) return [`[${key}]`, true];
    const kind = kinds[key] ?? (key.match(/^(fig|tab|eq|sec|alg|thm)/)?.[1]);
    if (cmd === "eqref") return [`(${num})`, false];
    if (/^(autoref|cref|Cref)$/.test(cmd)) {
      const w = refWord(kind, cmd === "Cref", REF_PREFIX) || REF_PREFIX[kind] || "";
      return [`${w} ${kind === "eq" ? `(${num})` : num}`.trim(), false];
    }
    return [num, false];
  }
  function refNode(cmd, key) {
    const n = el("span", "ref");
    n.title = key;
    n.dataset.cmd = cmd; // updateRefs rewrites it when numbers move
    n.dataset.refKey = key;
    const [t, missing] = refText(cmd, key);
    n.textContent = t;
    if (missing) n.classList.add("missing");
    return n;
  }

  // ── Blocks ──────────────────────────────────────────
  /** The figure as the browser can show it; `w` asks the server for a copy that wide. */
  const figureUrl = (path, w) => `${figureBase}?path=${encodeURIComponent(path)}${w ? `&w=${w}` : ""}`;
  /** Load a figure at about twice its display width (sharp on Retina), in
   *  256-px steps; `blind` (not on the page yet): a width that suits most. */
  function loadImage(img, blind) {
    img.classList.remove("pending");
    if (!img._path) return;
    const shown = blind ? 0 : img.getBoundingClientRect().width;
    const want = shown ? Math.ceil((shown * Math.max(2, window.devicePixelRatio || 1)) / 256) * 256 : 1536;
    img.decoding = "async";
    img.src = figureUrl(img._path, Math.min(4096, want));
  }
  /** Printing: every figure from its original file. */
  function fullImages(root) {
    root.querySelectorAll("img").forEach((img) => { if (img._path) { img.classList.remove("pending"); img.src = figureUrl(img._path); } });
  }

  const BLIND_FLAGS = /^(blindmode|blind|anonymous|anonymize|doubleblind)$/i;

  /** Evaluate TeX conditionals (\ifdefined\blindmode ... \else ... \fi, \iftrue, \iffalse, etc.)
   *  in unblinded author view so blinded-review fallback text never leaks into preview. */
  function resolveConditionals(input) {
    if (!input || !input.includes("\\if")) return input;
    const resolvePlain = (s) => {
      if (!s.includes("\\if")) return s;
      let out = "", i = 0;
      while (i < s.length) {
        const nextIf = s.indexOf("\\if", i);
        if (nextIf < 0) { out += s.slice(i); break; }
        // Ignore escaped \\if
        let bs = 0;
        for (let b = nextIf - 1; b >= 0 && s[b] === "\\"; b--) bs++;
        if (bs % 2 === 1) { out += s.slice(i, nextIf + 3); i = nextIf + 3; continue; }
        const m = s.slice(nextIf).match(/^\\(ifdefined|iftrue|iffalse|ifblind|ifanonymous)(?![a-zA-Z@])/);
        if (!m) { out += s.slice(i, nextIf + 3); i = nextIf + 3; continue; }
        out += s.slice(i, nextIf);
        const kind = m[1];
        let bodyStart = nextIf + m[0].length;
        let cond = false;
        if (kind === "ifdefined") {
          while (s[bodyStart] === " " || s[bodyStart] === "\t") bodyStart++;
          const tm = s.slice(bodyStart).match(/^\\([a-zA-Z@]+)/);
          if (!tm) { out += m[0]; i = nextIf + m[0].length; continue; }
          const flag = tm[1];
          bodyStart += tm[0].length;
          cond = !BLIND_FLAGS.test(flag) && (`\\${flag}` in macros);
        } else if (kind === "iftrue") {
          cond = true;
        } else {
          // iffalse, ifblind, ifanonymous -> always false in author view
          cond = false;
        }
        // Scan forward for matching \else and \fi respecting nested \if...\fi
        let depth = 0, j = bodyStart, elseStart = -1, elseEnd = -1, fiStart = -1, fiEnd = -1;
        while (j < s.length) {
          if (s[j] === "\\") {
            const cm = s.slice(j).match(/^\\([a-zA-Z@]+)/);
            if (cm) {
              const w = cm[1];
              if (w === "fi") {
                if (depth === 0) { fiStart = j; fiEnd = j + cm[0].length; break; }
                depth--;
              } else if (w === "else" && depth === 0 && elseStart < 0) {
                elseStart = j;
                elseEnd = j + cm[0].length;
              } else if (/^if[a-zA-Z@]+$/.test(w) && w !== "iff") {
                depth++;
              }
              j += cm[0].length;
              continue;
            }
            j += 2;
            continue;
          }
          j++;
        }
        if (fiStart < 0) {
          // Unclosed conditional: keep remainder cleanly without infinite loop
          out += s.slice(bodyStart);
          i = s.length;
          break;
        }
        const trueBranch = (elseStart >= 0 ? s.slice(bodyStart, elseStart) : s.slice(bodyStart, fiStart)).replace(/^[ \t]+/, "");
        const falseBranch = (elseStart >= 0 ? s.slice(elseEnd, fiStart) : "").replace(/^[ \t]+/, "");
        out += resolvePlain(cond ? trueBranch : falseBranch);
        i = fiEnd;
      }
      return out;
    };
    let out = "", last = 0;
    for (const m of input.matchAll(VERBATIM_RE)) {
      out += resolvePlain(input.slice(last, m.index)) + m[0];
      last = m.index + m[0].length;
    }
    return out + resolvePlain(input.slice(last));
  }

  /** Plain text summary of a short LaTeX label (for panel labels & alt text). */
  function plainLabel(tex) {
    return resolveConditionals(stripComments(String(tex ?? "")))
      .replace(/\\(?:textbf|textit|emph|small|footnotesize|scriptsize|tiny|centering|bfseries|itshape|rmfamily|sffamily|noindent|quad|qquad|hfill)\b/g, " ")
      .replace(/\\(?:vspace|hspace|rotatebox|parbox|raisebox)\*?(?:\[[^\]]*\])?(?:\{[^}]*\})?/g, " ")
      .replace(/\\\\/g, " ")
      .replace(/[{}~]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
  }

  /** Build a single panel image slot with exact panelIdx, src, label, and dashed placeholder fallback. */
  function createPanelSlot({ path = "", panelIdx = 0, label = "", widthPct = null, subcaption = null, placeholderText = "" }) {
    const cleanPath = String(path || "").trim();
    const slotLabel = String(label || cleanPath || `Panel ${panelIdx + 1}`).trim();
    const slot = el("div", "img tex-panel-slot");
    slot.dataset.panelIdx = String(panelIdx);
    slot.dataset.src = cleanPath;
    slot.dataset.panelLabel = slotLabel;
    if (widthPct != null) slot.style.width = `${widthPct}%`;

    const appendSubcap = () => {
      if (!subcaption) return;
      const capEl = el("div", "tex-subcap");
      capEl.append(subcaption);
      slot.append(capEl);
    };

    const showPlaceholder = () => {
      slot.classList.add("missing", "is-placeholder");
      slot.replaceChildren();
      const card = el("div", "panel-ph-card");
      card.append(el("div", "panel-ph-label", placeholderText || slotLabel));
      if (cleanPath && slotLabel !== cleanPath) card.append(el("div", "panel-ph-src", cleanPath));
      card.append(el("div", "panel-ph-hint", "點此置換圖片"));
      slot.append(card);
      appendSubcap();
    };

    if (!cleanPath) {
      showPlaceholder();
      return slot;
    }

    const img = el("img");
    img.alt = slotLabel;
    img._path = cleanPath;
    const size = figSizes[cleanPath];
    if (size) { img.width = Math.max(1, Math.round(size[0])); img.height = Math.max(1, Math.round(size[1])); }
    else img.style.aspectRatio = "4 / 3";
    img.onload = () => { img.style.aspectRatio = ""; if (!figSizes[cleanPath]) figSizes[cleanPath] = [img.naturalWidth, img.naturalHeight]; };
    img.onerror = showPlaceholder;
    img.classList.add("pending");
    if (!lazy) queueMicrotask(() => loadImage(img, !img.isConnected));
    slot.append(img);
    appendSubcap();
    return slot;
  }

  /** Parse width fraction from e.g. `0.32\textwidth`, `width=0.48\linewidth`, etc. */
  function widthFractionOf(str) {
    const m = String(str || "").match(/([\d.]+)\s*\\(?:textwidth|linewidth|columnwidth|hsize)/);
    if (!m) return null;
    const f = parseFloat(m[1]);
    return Number.isFinite(f) && f > 0 && f <= 1.05 ? f : null;
  }

  /** Render a tabular containing \includegraphics as a crisp multi-panel comparison grid table. */
  function tabularFigureGrid(clean, counter) {
    const begin = clean.match(/\\begin\{(tabular\*?|tabularx|tabulary)\}/);
    if (!begin) return null;
    let j = clean.indexOf(begin[0]) + begin[0].length;
    if (begin[1] !== "tabular") { const w = required(clean, j); if (w) j = w[1]; }
    const pos = optional(clean, j); if (pos) j = pos[1];
    const spec = required(clean, j); if (spec) j = spec[1];
    const [tabBody] = envBody(clean, j, begin[1]);

    const splitTopRows = (s) => {
      const out = [];
      let cur = "", depth = 0, i = 0;
      while (i < s.length) {
        const ch = s[i];
        if (ch === "\\" && i + 1 < s.length) {
          if (depth === 0 && s[i + 1] === "\\") {
            let k = i + 2;
            if (s[k] === "[") { const cl = s.indexOf("]", k + 1); if (cl >= 0) k = cl + 1; }
            out.push(cur); cur = ""; i = k; continue;
          }
          if (depth === 0 && s.startsWith("\\tabularnewline", i) && !/[A-Za-z]/.test(s[i + 15] || "")) {
            out.push(cur); cur = ""; i += 15; continue;
          }
          cur += s.slice(i, i + 2); i += 2; continue;
        }
        if (ch === "{") depth++;
        else if (ch === "}" && depth > 0) depth--;
        cur += ch; i++;
      }
      if (cur.trim()) out.push(cur);
      return out;
    };
    const rawRows = splitTopRows(tabBody);
    const ruleRe = /^\s*(\\(hline|toprule|midrule|bottomrule|botrule|colrule|specialrule\s*\{[^}]*\}\s*\{[^}]*\}\s*\{[^}]*\}|cline\s*\{[^}]*\}|cmidrule\s*(\([^)]*\))?\s*\{[^}]*\}|hhline\s*\{[^}]*\}|addlinespace(?:\[[^\]]*\])?|rule\s*\{[^}]*\}\s*\{[^}]*\})\s*)+/;
    const parsedRows = [];
    for (const r of rawRows) {
      let text = r.replace(ruleRe, "").trim();
      if (!text) continue;
      const cells = splitCells(text).map((rawCell) => {
        let c = rawCell.trim(), span = 1, rowspan = 1;
        const mc = c.match(/^\\multicolumn\s*\{(\d+)\}\s*\{[^}]*\}\s*/);
        if (mc) { span = Math.max(1, +mc[1]); const g = required(c, mc[0].length); c = g ? g[0].trim() : ""; }
        const mr = c.match(/^\\multirow\s*(\[[^\]]*\])?\s*\{(\d+)\}\s*(\[[^\]]*\])?\s*\{[^}]*\}\s*(\[[^\]]*\])?\s*/);
        if (mr) { rowspan = Math.max(1, +mr[2]); const g = required(c, mr[0].length); c = g ? g[0].trim() : ""; }
        const inc = c.match(/\\includegraphics\*?\s*(\[[^\]]*\])?\s*\{([^}]*)\}/);
        const ph = !inc && /\\(?:fbox|framebox)\b/.test(c) ? extractPlaceholderBox(c) : null;
        return { raw: c, span, rowspan, inc, ph };
      });
      const hasVisual = cells.some((c) => c.inc || c.ph);
      parsedRows.push({ cells, hasVisual });
    }
    if (!parsedRows.some((r) => r.hasVisual)) return null;

    // Collect column header texts from any non-visual row for descriptive cell labels
    const colHeaders = [];
    for (const r of parsedRows) {
      if (r.hasVisual) continue;
      let col = 0;
      for (const c of r.cells) {
        const lbl = plainLabel(c.raw);
        if (lbl && !colHeaders[col]) colHeaders[col] = lbl;
        col += c.span;
      }
    }

    const wrap = el("div", "tex-figgrid-wrap");
    const table = el("table", "tex-figgrid-table");
    for (const r of parsedRows) {
      const tr = el("tr", r.hasVisual ? "fg-img-row" : "fg-head-row");
      // Row label (first text-only cell in a visual row)
      const rowLabel = r.hasVisual
        ? plainLabel(r.cells.find((c) => !c.inc && !c.ph && plainLabel(c.raw))?.raw ?? "")
        : "";
      let col = 0;
      for (const c of r.cells) {
        if (c.inc) {
          const td = el("td", "fg-img-cell");
          if (c.span > 1) td.colSpan = c.span;
          if (c.rowspan > 1) td.rowSpan = c.rowspan;
          const path = c.inc[2].trim();
          const colLbl = colHeaders[col] || "";
          const label = [rowLabel, colLbl].filter(Boolean).join(" · ") || path;
          // Any caption/text left in cell after stripping \includegraphics
          const rest = c.raw.replace(/\\includegraphics\*?\s*(?:\[[^\]]*\])?\s*\{[^}]*\}/, "").trim();
          const subFrag = rest && plainLabel(rest) ? render(rest) : null;
          td.append(createPanelSlot({ path, panelIdx: counter.idx++, label, subcaption: subFrag }));
          tr.append(td);
        } else if (c.ph) {
          const td = el("td", "fg-img-cell");
          if (c.span > 1) td.colSpan = c.span;
          if (c.rowspan > 1) td.rowSpan = c.rowspan;
          const colLbl = colHeaders[col] || "";
          const label = [rowLabel, colLbl].filter(Boolean).join(" · ") || plainLabel(c.ph) || "待補圖片";
          const slot = createPanelSlot({ path: "", panelIdx: -1, label, placeholderText: plainLabel(c.ph) || label });
          slot.dataset.placeholderCell = "1";
          td.append(slot);
          tr.append(td);
        } else if (!r.hasVisual) {
          const th = el("th", "fg-col-head");
          if (c.span > 1) th.colSpan = c.span;
          if (c.rowspan > 1) th.rowSpan = c.rowspan;
          if (c.raw) th.append(render(c.raw));
          tr.append(th);
        } else {
          const th = el("th", "fg-row-head");
          if (c.span > 1) th.colSpan = c.span;
          if (c.rowspan > 1) th.rowSpan = c.rowspan;
          if (c.raw) th.append(render(c.raw));
          tr.append(th);
        }
        col += c.span;
      }
      table.append(tr);
    }
    wrap.append(table);
    return wrap;
  }

  /** Render \begin{subfigure} / \subcaptionbox / \subfloat multi-panel grids respecting width fractions. */
  function subfigureGrid(clean, counter) {
    const panels = [];
    let i = 0;
    while (i < clean.length) {
      const rest = clean.slice(i);
      if (rest.startsWith("\\begin{subfigure}")) {
        let j = i + "\\begin{subfigure}".length;
        const pos = optional(clean, j); if (pos) j = pos[1];
        const wArg = required(clean, j);
        const frac = wArg ? widthFractionOf(wArg[0]) : null;
        if (wArg) j = wArg[1];
        const [subBody, end] = envBody(clean, j, "subfigure");
        const inc = subBody.match(/\\includegraphics\*?\s*(\[[^\]]*\])?\s*\{([^}]*)\}/);
        const subCap = captionOf(subBody, false);
        const ph = !inc && /\\(?:fbox|framebox)\b/.test(subBody) ? extractPlaceholderBox(subBody) : null;
        if (inc || ph) {
          panels.push({ path: inc ? inc[2].trim() : "", frac: frac ?? widthFractionOf(inc?.[1]), cap: subCap, ph });
        }
        i = end;
        continue;
      }
      const scb = rest.match(/^\\subcaptionbox\*?(?![a-zA-Z])/);
      if (scb) {
        let j = i + scb[0].length;
        const capArg = required(clean, j);
        if (capArg) {
          j = capArg[1];
          const wOpt = optional(clean, j);
          if (wOpt) j = wOpt[1];
          const pOpt = optional(clean, j);
          if (pOpt) j = pOpt[1];
          const bodyArg = required(clean, j);
          if (bodyArg) {
            const subBody = bodyArg[0];
            const inc = subBody.match(/\\includegraphics\*?\s*(\[[^\]]*\])?\s*\{([^}]*)\}/);
            const ph = !inc && /\\(?:fbox|framebox)\b/.test(subBody) ? extractPlaceholderBox(subBody) : null;
            const frac = widthFractionOf(wOpt?.[0]) ?? widthFractionOf(inc?.[1]);
            if (inc || ph) {
              panels.push({ path: inc ? inc[2].trim() : "", frac, cap: capArg[0], ph });
            }
            i = bodyArg[1];
            continue;
          }
        }
      }
      const sf = rest.match(/^\\subfloat(?![a-zA-Z])/);
      if (sf) {
        let j = i + sf[0].length;
        const capOpt = optional(clean, j);
        if (capOpt) j = capOpt[1];
        const bodyArg = required(clean, j);
        if (bodyArg) {
          const subBody = bodyArg[0];
          const inc = subBody.match(/\\includegraphics\*?\s*(\[[^\]]*\])?\s*\{([^}]*)\}/);
          const ph = !inc && /\\(?:fbox|framebox)\b/.test(subBody) ? extractPlaceholderBox(subBody) : null;
          if (inc || ph) {
            panels.push({ path: inc ? inc[2].trim() : "", frac: widthFractionOf(inc?.[1]), cap: capOpt?.[0] ?? null, ph });
          }
          i = bodyArg[1];
          continue;
        }
      }
      i++;
    }
    if (!panels.length) return null;

    // Determine columns from width fraction (0.48 -> 2, 0.32 -> 3, 0.24 -> 4)
    const fracs = panels.map((p) => p.frac).filter((f) => f != null);
    let cols = Math.min(panels.length, 2);
    if (fracs.length) {
      const avg = fracs.reduce((a, b) => a + b, 0) / fracs.length;
      cols = Math.max(1, Math.min(4, Math.floor(1.02 / avg)));
      cols = Math.min(cols, panels.length);
    }

    const grid = el("div", "imgs tex-figgrid");
    grid.style.setProperty("--fig-cols", String(cols));
    grid.dataset.cols = String(cols);

    panels.forEach((p, idx) => {
      const letter = `(${String.fromCharCode(97 + (idx % 26))})`;
      const capFrag = document.createDocumentFragment();
      const plainCap = plainLabel(p.cap ?? "");
      if (p.cap != null) {
        if (!/^\([a-z]\)/i.test(plainCap)) capFrag.append(el("b", "subcap-id", `${letter} `));
        capFrag.append(render(p.cap));
      } else {
        capFrag.append(el("b", "subcap-id", letter));
      }
      const label = plainCap ? (/^\([a-z]\)/i.test(plainCap) ? plainCap : `${letter} ${plainCap}`) : `${letter} ${p.path || "Panel"}`;
      const slot = createPanelSlot({
        path: p.path,
        panelIdx: p.path ? counter.idx++ : -1,
        label,
        subcaption: capFrag,
        placeholderText: p.ph ? plainLabel(p.ph) : label,
      });
      if (!p.path) slot.dataset.placeholderCell = "1";
      grid.append(slot);
    });
    return grid;
  }

  function figureNode(env, body) {
    const fig = el("figure", "tex-figure" + (env.endsWith("*") ? " wide" : ""));
    const clean = resolveConditionals(stripComments(body));
    const counter = { idx: 0 };

    // 1. Tabular comparison grid containing \includegraphics
    if (/\\begin\{(tabular\*?|tabularx|tabulary)\}/.test(clean) && /\\includegraphics/.test(clean)) {
      const tabGrid = tabularFigureGrid(clean, counter);
      if (tabGrid) {
        fig.classList.add("is-multipanel");
        fig.dataset.panelCount = String(counter.idx);
        fig.append(tabGrid);
        const cap = captionOf(clean);
        if (cap) fig.append(captionNode(env, cap, clean));
        return fig;
      }
    }

    // 2. Subfigure / \subcaptionbox / \subfloat multi-panel grid
    if (/\\begin\{subfigure\}|\\subcaptionbox\b|\\subfloat\b/.test(clean)) {
      const subGrid = subfigureGrid(clean, counter);
      if (subGrid) {
        if (counter.idx > 1 || subGrid.childElementCount > 1) fig.classList.add("is-multipanel");
        fig.dataset.panelCount = String(counter.idx);
        fig.append(subGrid);
        const cap = captionOf(clean);
        if (cap) fig.append(captionNode(env, cap, clean));
        return fig;
      }
    }

    // 3. Standard single or side-by-side \includegraphics
    const imgs = el("div", "imgs");
    const incMatches = [...clean.matchAll(/\\includegraphics\*?\s*(\[[^\]]*\])?\s*\{([^}]*)\}/g)];
    if (incMatches.length > 1) {
      const fracs = incMatches.map((m) => widthFractionOf(m[1])).filter((f) => f != null);
      if (fracs.length) {
        const avg = fracs.reduce((a, b) => a + b, 0) / fracs.length;
        const cols = Math.min(incMatches.length, Math.max(1, Math.min(4, Math.floor(1.02 / avg))));
        if (cols > 1) {
          imgs.classList.add("tex-figgrid");
          imgs.style.setProperty("--fig-cols", String(cols));
          imgs.dataset.cols = String(cols);
        }
      }
    }
    for (const m of incMatches) {
      const path = m[2].trim();
      const frac = widthFractionOf(m[1]);
      const widthPct = !imgs.classList.contains("tex-figgrid") && frac != null ? Math.min(100, Math.round(frac * 100)) : null;
      imgs.append(createPanelSlot({ path, panelIdx: counter.idx++, label: path, widthPct }));
    }
    if (counter.idx > 1) fig.classList.add("is-multipanel");
    fig.dataset.panelCount = String(counter.idx);

    if (/\\begin\{(tikzpicture|axis)\}/.test(clean)) imgs.append(el("div", "img missing tikz", "TikZ"));
    // Stand-in placeholder boxes (\fbox{\parbox...}) or rare tabulars inside a figure
    if (!imgs.childElementCount) {
      const tab = tabularNode(clean);
      if (tab) imgs.append(tab);
      else {
        const ph = extractPlaceholderBox(clean);
        if (ph) imgs.append(placeholderNode(ph));
      }
    }
    fig.append(imgs);
    const cap = captionOf(clean);
    if (cap) fig.append(captionNode(env, cap, clean));
    return fig;
  }

  /** Extract readable placeholder text from a stand-in `\fbox{\parbox{...}{...}}` or `\framebox`. */
  function extractPlaceholderBox(body) {
    const clean = (s) => s
      .replace(/\\(centering|raggedright|raggedleft|noindent)\b/g, "")
      .replace(/\\(vspace|hspace)\*?\s*\{[^}]*\}/g, "")
      .trim();
    const unwrapParbox = (s) => {
      const pi = s.indexOf("\\parbox");
      if (pi < 0) return s;
      let j = pi + "\\parbox".length;
      for (let k = 0; k < 3; k++) { const o = optional(s, j); if (o) j = o[1]; else break; }
      const w = required(s, j);
      if (!w) return s;
      const content = required(s, w[1]);
      return content ? content[0] : s;
    };
    const fi = body.search(/\\(fbox|framebox)\b/);
    if (fi >= 0) {
      let j = fi + (body.slice(fi).startsWith("\\framebox") ? 9 : 5);
      for (let k = 0; k < 2; k++) { const o = optional(body, j); if (o) j = o[1]; else break; }
      const g = required(body, j);
      if (g) {
        const inner = clean(unwrapParbox(g[0]));
        if (inner) return inner;
      }
    }
    if (body.includes("\\parbox")) {
      const inner = clean(unwrapParbox(body));
      if (inner) return inner;
    }
    return null;
  }

  function placeholderNode(text, extraClass = "") {
    const ph = el("div", `img missing fig-placeholder${extraClass ? ` ${extraClass}` : ""}`);
    ph.style.minHeight = "110px";
    ph.style.padding = "22px 18px";
    ph.style.fontFamily = "var(--serif, Georgia, serif)";
    ph.style.fontSize = "13px";
    ph.style.lineHeight = "1.45";
    ph.style.textAlign = "center";
    ph.append(render(text));
    return ph;
  }

  function captionOf(body, skipSubfigures = true) {
    // Strip subfigure environments when searching for the figure's own main \caption
    let src = body;
    if (skipSubfigures && src.includes("\\begin{subfigure}")) {
      let cleaned = "", idx = 0;
      while (idx < src.length) {
        const pos = src.indexOf("\\begin{subfigure}", idx);
        if (pos < 0) { cleaned += src.slice(idx); break; }
        cleaned += src.slice(idx, pos);
        const [, end] = envBody(src, pos + "\\begin{subfigure}".length, "subfigure");
        idx = end;
      }
      src = cleaned;
    }
    // the last \caption at this level
    let at = -1, i = 0;
    while ((i = src.indexOf("\\caption", i)) >= 0) {
      if (!/^\\caption(of|setup|width)/.test(src.slice(i))) at = i;
      i += 8;
    }
    if (at < 0) return null;
    let j = at + "\\caption".length;
    const opt = optional(src, j);
    if (opt) j = opt[1];
    const arg = required(src, j);
    return arg ? arg[0] : null;
  }

  function captionNode(env, cap, body) {
    const kind = FLOAT_KIND[env] ?? "fig";
    const lab = body.match(/\\label\{([^}]*)\}/g)?.pop()?.slice(7, -1);
    const k = kind === "fig" ? "fig" : kind;
    const c = el(kind === "tab" ? "div" : "figcaption", "caption");
    // the journal's word when set (the PDF's own label is still the class's)
    const b = el("b", "", `${refWord(kind === "tab" ? "tab" : kind === "alg" ? "alg" : "fig", false, REF_PREFIX)} `);
    b.append(numNode(k, lab, next(k, lab)));
    c.append(b, ". ");
    c.append(render(cap));
    return c;
  }

  /** A tabular as an HTML table: rows, cells, spans and rules. */
  function tabularNode(src) {
    const t = el("table", "tex-tabular");
    let s = stripComments(src);
    const begin = s.match(/\\begin\{(tabular\*?|tabularx|longtable|tabulary)\}/);
    if (!begin) return null;
    let j = s.indexOf(begin[0]) + begin[0].length;
    if (begin[1] === "tabular*" || begin[1] === "tabularx" || begin[1] === "tabulary") { const w = required(s, j); if (w) j = w[1]; }
    const pos = optional(s, j); if (pos) j = pos[1];
    const spec = required(s, j); if (spec) j = spec[1];
    const [body] = envBody(s, j, begin[1]);
    let ruleNext = false, row = null;
    const rows = body.split(/\\\\(?:\[[^\]]*\])?|\\tabularnewline/);
    rows.forEach((r) => {
      let text = r;
      // rules before the row
      const ruleRe = /^\s*(\\(hline|toprule|midrule|bottomrule|botrule|colrule|specialrule\s*\{[^}]*\}\s*\{[^}]*\}\s*\{[^}]*\}|cline\s*\{[^}]*\}|cmidrule\s*(\([^)]*\))?\s*\{[^}]*\}|hhline\s*\{[^}]*\}|rule\s*\{[^}]*\}\s*\{[^}]*\})\s*)+/;
      const m = text.match(ruleRe);
      if (m) { ruleNext = true; text = text.slice(m[0].length); if (row) row.classList.add("rule-below"); }
      if (!text.trim()) return;
      row = el("tr");
      if (ruleNext) row.classList.add("rule-above");
      ruleNext = false;
      splitCells(text).forEach((cell) => {
        let content = cell.trim(), span = 1, rowspan = 1;
        const mc = content.match(/^\\multicolumn\s*\{(\d+)\}\s*\{[^}]*\}\s*/);
        if (mc) { span = +mc[1]; const g = required(content, mc[0].length); content = g ? g[0] : ""; }
        const mr = content.match(/^\\multirow\s*(\[[^\]]*\])?\s*\{(\d+)\}\s*(\[[^\]]*\])?\s*\{[^}]*\}\s*(\[[^\]]*\])?\s*/);
        if (mr) { rowspan = Math.max(1, +mr[2]); const g = required(content, mr[0].length); content = g ? g[0] : ""; }
        const td = el("td");
        if (span > 1) td.colSpan = span;
        if (rowspan > 1) td.dataset.rowspan = rowspan;
        td.append(render(content));
        row.append(td);
      });
      t.append(row);
    });
    if (ruleNext && row) row.classList.add("rule-below");
    return t;
  }

  // Split a row on & outside braces and math.
  function splitCells(r) {
    const out = [];
    let depth = 0, math = false, cur = "";
    for (let i = 0; i < r.length; i++) {
      const c = r[i];
      if (c === "\\") { cur += c + (r[i + 1] ?? ""); i++; continue; }
      if (c === "{") depth++;
      else if (c === "}") depth--;
      else if (c === "$") math = !math;
      else if (c === "&" && depth === 0 && !math) { out.push(cur); cur = ""; continue; }
      cur += c;
    }
    out.push(cur);
    return out;
  }

  function tableNode(env, body) {
    const box = el("div", "tex-table" + (env.endsWith("*") ? " wide" : ""));
    const cap = captionOf(body);
    const tabIdx = body.search(/\\begin\{tabular/);
    const captionFirst = cap && (tabIdx < 0 || body.indexOf("\\caption") < tabIdx);
    if (cap && captionFirst) box.append(captionNode(env, cap, body));
    const tab = tabularNode(body);
    if (tab) box.append(tab);
    else {
      const ph = extractPlaceholderBox(body);
      if (ph) box.append(placeholderNode(ph, "tbl-placeholder"));
    }
    const notes = body.match(/\\begin\{tablenotes\}([\s\S]*?)\\end\{tablenotes\}/);
    if (notes) box.append(listNode("itemize", notes[1], "notes"));
    if (cap && !captionFirst) box.append(captionNode(env, cap, body));
    return box;
  }

  function listNode(env, body, cls = "") {
    const list = el(env === "enumerate" ? "ol" : "ul", cls);
    const items = stripComments(body).split(/\\item\b/).slice(1);
    items.forEach((it) => {
      const li = el("li");
      let text = it;
      const opt = optional(text, 0);
      if (opt) { li.classList.add("labelled"); li.append(el("b", "", opt[0].replace(/[{}]/g, "") + " ")); text = text.slice(opt[1]); }
      li.append(render(text.trim()));
      list.append(li);
    });
    return list;
  }

  function theoremNode(env, body, opt) {
    const base = env.replace("*", "");
    const box = el("div", `tex-thm ${base}`);
    const lab = body.match(/\\label\{([^}]*)\}/)?.[1];
    const head = el("b", "", THM_NAME[base] ?? base);
    if (base !== "proof") head.append(" ", numNode("thm", lab, next("thm", lab)));
    if (opt) { head.append(" ("); head.append(render(opt)); head.append(")"); }
    head.append(". ");
    if (base === "proof") head.className = "proof-head";
    const p = el("div");
    p.append(head, render(body.trim()));
    if (base === "proof") p.append(el("span", "qed", " ∎"));
    box.append(p);
    return box;
  }

  function algorithmNode(env, body) {
    const box = el("div", "tex-alg");
    const cap = captionOf(body);
    if (cap) box.append(captionNode(env, cap, body));
    const lines = el("ol", "alg-lines");
    const KEY = { STATE: "", Statex: "", State: "", REQUIRE: "Require:", Require: "Require:", ENSURE: "Ensure:", Ensure: "Ensure:", INPUT: "Input:", OUTPUT: "Output:", RETURN: "return", Return: "return",
      FOR: "for", For: "for", ENDFOR: "end for", EndFor: "end for", IF: "if", If: "if", ELSIF: "else if", ElsIf: "else if", ELSE: "else", Else: "else", ENDIF: "end if", EndIf: "end if",
      WHILE: "while", While: "while", ENDWHILE: "end while", EndWhile: "end while", FORALL: "for all", ForAll: "for all", REPEAT: "repeat", Repeat: "repeat", UNTIL: "until", Until: "until", COMMENT: "▷", Comment: "▷", Function: "function", EndFunction: "end function", Procedure: "procedure", EndProcedure: "end procedure" };
    const OPENS = /^(FOR|For|IF|If|WHILE|While|FORALL|ForAll|REPEAT|Repeat|Function|Procedure|ELSE|Else|ELSIF|ElsIf)$/;
    const CLOSES = /^(ENDFOR|EndFor|ENDIF|EndIf|ENDWHILE|EndWhile|UNTIL|Until|EndFunction|EndProcedure|ELSE|Else|ELSIF|ElsIf)$/;
    const inner = stripComments(body).replace(/\\caption\s*\{/, "\\PCcaption{").replace(/\\label\{[^}]*\}/g, "");
    const re = /\\([A-Z][A-Za-z]*)\b/g;
    const parts = [];
    let m, last = null;
    while ((m = re.exec(inner))) {
      if (!(m[1] in KEY)) continue;
      if (last) parts.push({ ...last, text: inner.slice(last.end, m.index) });
      last = { cmd: m[1], end: m.index + m[0].length };
    }
    if (last) parts.push({ ...last, text: inner.slice(last.end).replace(/\\end\{algorithmic\}[\s\S]*/, "") });
    let depth = 0;
    parts.forEach(({ cmd, text }) => {
      if (CLOSES.test(cmd)) depth = Math.max(0, depth - 1);
      const li = el("li");
      li.style.paddingLeft = `${depth * 1.2}em`;
      let t = text.trim();
      const cond = t.startsWith("{") ? group(t, 0) : null;
      if (KEY[cmd]) li.append(el("b", "", KEY[cmd] + " "));
      if (cond) { li.append(render(cond[0])); t = t.slice(cond[1]); if (/^(FOR|For|WHILE|While|FORALL|ForAll)$/.test(cmd)) li.append(el("b", "", " do")); if (/^(IF|If|ELSIF|ElsIf)$/.test(cmd)) li.append(el("b", "", " then")); }
      li.append(render(t.replace(/\\end\{algorithmic\}|\\begin\{algorithmic\}(\[[^\]]*\])?/g, "")));
      lines.append(li);
      if (OPENS.test(cmd)) depth++;
    });
    box.append(lines);
    return box;
  }

  // ── Text ────────────────────────────────────────────
  const SYMBOLS = {
    "\\%": "%", "\\&": "&", "\\_": "_", "\\#": "#", "\\$": "$", "\\{": "{", "\\}": "}", "\\ldots": "…", "\\dots": "…", "\\textellipsis": "…",
    "\\LaTeX": "LaTeX", "\\TeX": "TeX", "\\\\": "\n", "\\pm": "±", "\\times": "×", "\\Checkmark": "✓", "\\checkmark": "✓", "\\XSolid": "✗", "\\ding{51}": "✓", "\\ding{55}": "✗",
    "\\textdegree": "°", "\\degree": "°", "\\textbackslash": "\\", "\\S": "§", "\\dag": "†", "\\ddag": "‡", "\\copyright": "©", "\\textregistered": "®", "\\texttrademark": "™",
    "\\textendash": "–", "\\textemdash": "—", "\\textasciitilde": "~", "\\textbullet": "•", "\\ss": "ß", "\\o": "ø", "\\O": "Ø", "\\ae": "æ", "\\AE": "Æ", "\\aa": "å", "\\l": "ł", "\\L": "Ł", "\\i": "ı", "\\OE": "Œ", "\\oe": "œ",
    "\\,": " ", "\\;": " ", "\\:": " ", "\\ ": " ", "\\@": "", "\\/": "", "\\-": "", "\\textless": "<", "\\textgreater": ">", "\\textmu": "µ", "\\textperthousand": "‰",
  };
  const SYMBOL_KEYS = Object.keys(SYMBOLS).sort((a, b) => b.length - a.length);
  const ACCENTS = { "'": "́", "`": "̀", "^": "̂", '"': "̈", "~": "̃", "c": "̧", "v": "̌", "u": "̆", "=": "̄", ".": "̇", "H": "̋", "k": "̨" };

  // Commands dropped together with their arguments (layout only).
  const DROP = { vspace: 1, hspace: 1, "vspace*": 1, "hspace*": 1, label: 1, setlength: 2, addtolength: 2, captionsetup: 1, color: 1, rule: 2, phantom: 1, hphantom: 1, vphantom: 1,
    bibliographystyle: 1, nocite: 1, pagestyle: 1, thispagestyle: 1, enlargethispage: 1, renewcommand: 2, newcommand: 2, linespread: 1, fontsize: 2, arraystretch: 0, IEEEpeerreviewmaketitle: 0,
    bstctlcite: 1, marginpar: 1, todo: 1, index: 1, glsresetall: 0, specialrule: 3, addlinespace: 0, vskip: 0, hskip: 0, centering: 0, raggedright: 0, raggedleft: 0, noindent: 0, indent: 0,
    clearpage: 0, newpage: 0, pagebreak: 0, linebreak: 0, nolinebreak: 0, hfill: 0, vfill: 0, medskip: 0, bigskip: 0, smallskip: 0, par: 0, protect: 0, relax: 0, null: 0, leavevmode: 0,
    tiny: 0, scriptsize: 0, footnotesize: 0, small: 0, normalsize: 0, large: 0, Large: 0, LARGE: 0, huge: 0, Huge: 0, selectfont: 0, bfseries: 0, itshape: 0, rmfamily: 0, sffamily: 0, ttfamily: 0, normalfont: 0,
    markboth: 2, markright: 1, IEEEpubid: 1, IEEEoverridecommandlockouts: 0, IEEEpubidadjcol: 0, IEEEdisplaynontitleabstractindextext: 0, IEEEaftertitletext: 1,
    titlerunning: 1, authorrunning: 1, date: 1, newblock: 0, BibitemOpen: 0, BibitemShut: 1, urlstyle: 1, appendices: 0, backmatter: 0, bibliography: 1, printbibliography: 0,
    maketitle: 0, appendix: 0, frenchspacing: 0, sloppy: 0, balance: 0, IEEEPARstart: 0, hline: 0, toprule: 0, midrule: 0, bottomrule: 0,
    lstset: 1, lstdefinestyle: 2, lstloadlanguages: 1, definecolor: 3, hypersetup: 1, sisetup: 1, graphicspath: 1, usetikzlibrary: 1, theoremstyle: 1 };
  // Commands whose last argument is shown as text.
  const PASS = { textrm: 1, textsf: 1, textnormal: 1, textup: 1, textmd: 1, text: 1, mbox: 1, hbox: 1, fbox: 1, centerline: 1, makebox: 1, framebox: 1, parbox: 2, resizebox: 3, scalebox: 2, rotatebox: 2, raisebox: 2,
    adjustbox: 2, NoHyper: 1, fnm: 1, sur: 1, spfx: 1, orgdiv: 1, orgname: 1, orgaddress: 1, street: 1, city: 1, postcode: 1, state: 1, country: 1, bibinfo: 2, bibfield: 2, natexlab: 1, textsuperscript: 1, IEEEauthorrefmark: 1, acrshort: 1, acrlong: 1, acrfull: 1, gls: 1, ac: 1, acp: 1, acs: 1, acl: 1, acf: 1, sethlcolor: 1 };

  /** Render a LaTeX prose string into a DocumentFragment. */
  function render(input) {
    const text = resolveConditionals(stripComments(input));
    const frag = document.createDocumentFragment();
    let buf = "";
    const flush = () => {
      if (!buf) return;
      frag.append(buf.replace(/---/g, "—").replace(/--/g, "–").replace(/~/g, " ").replace(/``/g, "“").replace(/''/g, "”").replace(/`/g, "‘").replace(/[ \t]*\n[ \t]*/g, " "));
      buf = "";
    };
    const add = (node) => { flush(); frag.append(node); };
    let i = 0;
    while (i < text.length) {
      const c = text[i];
      const rest = text.slice(i, i + 40);
      if (rest.startsWith("$$")) {
        const end = text.indexOf("$$", i + 2);
        if (end > 0) { add(katexNode(text.slice(i + 2, end), true)); i = end + 2; continue; }
      }
      if (rest.startsWith("\\[")) {
        const end = text.indexOf("\\]", i + 2);
        if (end > 0) { add(katexNode(text.slice(i + 2, end), true)); i = end + 2; continue; }
      }
      if (rest.startsWith("\\begin{")) {
        const [env, after] = group(text, i + 6);
        const [body, next] = envBody(text, after, env);
        add(block(env, body));
        i = next;
        continue;
      }
      if (c === "$") {
        let end = i + 1;
        while ((end = text.indexOf("$", end)) > 0 && text[end - 1] === "\\") end++;
        if (end > 0) { add(katexNode(text.slice(i + 1, end), false)); i = end + 1; continue; }
      }
      if (rest.startsWith("\\(")) {
        const end = text.indexOf("\\)", i + 2);
        if (end > 0) { add(katexNode(text.slice(i + 2, end), false)); i = end + 2; continue; }
      }
      if (c === "{" || c === "}") { i++; continue; }
      if (c === "\\") {
        // inline code: \verb+…+, \lstinline[opt]{…} or \lstinline|…|
        const vm = text.slice(i, i + 12).match(/^\\(verb|lstinline)(?![a-zA-Z])\*?/);
        if (vm) {
          let k = i + vm[0].length, code = null;
          if (vm[1] === "lstinline") { const o = optional(text, k); if (o) k = o[1]; }
          if (vm[1] === "lstinline" && text[k] === "{") { const g = group(text, k); code = g[0]; k = g[1]; }
          else if (text[k] && !/[\sa-zA-Z]/.test(text[k])) {
            const end = text.indexOf(text[k], k + 1);
            if (end > 0) { code = text.slice(k + 1, end); k = end + 1; }
          }
          if (code != null) { add(el("code", "tex-verb", code)); i = k; continue; }
        }
        // accents: \'e \"{o} \c{c}
        const acc = text[i + 1];
        if (ACCENTS[acc] && (/[^a-zA-Z]/.test(acc) ? true : !/[a-zA-Z]/.test(text[i + 2] ?? "") || text[i + 2] === "{")) {
          let j = i + 2;
          while (text[j] === " ") j++;
          let base;
          if (text[j] === "{") { const g = group(text, j); base = g[0]; j = g[1]; } else { base = text[j] ?? ""; j++; }
          buf += (base.replace(/^\\i$/, "ı") + ACCENTS[acc]).normalize("NFC");
          i = j;
          continue;
        }
        // A symbol command; word commands such as \dots must not run into a letter.
        const sym = SYMBOL_KEYS.find((k) => text.startsWith(k, i) && (!/[a-zA-Z]$/.test(k) || !/[a-zA-Z]/.test(text[i + k.length] ?? "")));
        if (sym) { buf += SYMBOLS[sym]; i += sym.length; if (/[a-zA-Z]$/.test(sym) && text[i] === "{" && text[i + 1] === "}") i += 2; continue; }
        const name = text.slice(i).match(/^\\([a-zA-Z@]+)(\*?)/);
        if (name) {
          const cmd = name[1], star = name[2];
          let j = i + name[0].length;
          const node = command(cmd, star, text, j);
          if (node) { if (node.node) add(node.node); i = node.next; continue; }
          // user macros used in text: expand
          const def = macros[`\\${cmd}`];
          if (def != null && !(`\\${cmd}` in BUILTIN)) {
            const nargs = Math.max(0, ...[...def.matchAll(/#(\d)/g)].map((x) => +x[1]));
            let body = def, k = j;
            for (let a = 1; a <= nargs; a++) { const g = required(text, k); if (!g) break; body = body.split(`#${a}`).join(g[0]); k = g[1]; }
            body = resolveConditionals(body);
            // a macro of math only renders as math
            if (/^\s*\\(math|bold|operatorname|mathrm|mathcal|mathbb|boldsymbol|bm|hat|tilde|bar|vec|left|frac|sum|prod)/.test(body) || (!/[a-zA-Z]{2,}\s+[a-zA-Z]{2,}/.test(body) && /[_^]/.test(body))) add(katexNode(body, false));
            else add(render(body));
            i = k;
            if (text[i] === " " && nargs === 0 && /[a-zA-Z]/.test(text[i + 1] ?? "")) buf += " ";
            continue;
          }
          // unknown: drop the command, keep its argument
          i = j;
          const opt = optional(text, i); if (opt) i = opt[1];
          continue;
        }
      }
      buf += c;
      i++;
    }
    flush();
    return frag;
  }

  /** Known commands. Returns { node?, next } or null. */
  function command(cmd, star, text, j) {
    const wrapIn = (tag, cls, content) => { const n = el(tag, cls); n.append(render(content)); return n; };
    const arg = () => required(text, j);
    if (cmd in DROP) {
      let k = j;
      if (star === "" && text[k] === "*") k++;
      const o = optional(text, k); if (o) k = o[1];
      for (let a = 0; a < DROP[cmd]; a++) { const g = required(text, k); if (!g) break; k = g[1]; }
      if (cmd === "cmidrule") { const p = text.slice(k).match(/^\s*\([^)]*\)/); if (p) k += p[0].length; }
      return { next: k };
    }
    if (cmd in PASS) {
      let k = j;
      let content = "";
      const o = optional(text, k); if (o) k = o[1];
      for (let a = 0; a < PASS[cmd]; a++) { const g = required(text, k); if (!g) break; content = g[0]; k = g[1]; }
      if (cmd === "parbox" || cmd === "makebox" || cmd === "framebox") { const o2 = optional(text, k); if (o2) k = o2[1]; }
      return { node: wrapIn("span", "", content), next: k };
    }
    const simple = { emph: "em", textit: "em", textsl: "em", textbf: "strong", underline: "u", ul: "u", uline: "u", hl: "mark", textsubscript: "sub", textsuperscript: "sup", texttt: "code", textsc: "span" };
    if (cmd in simple) {
      const g = arg(); if (!g) return null;
      const n = wrapIn(simple[cmd], "", g[0]);
      if (cmd === "textsc") n.style.fontVariant = "small-caps";
      return { node: n, next: g[1] };
    }
    if (cmd === "textcolor" || cmd === "colorbox") {
      const c = arg(); if (!c) return null;
      const g = required(text, c[1]); if (!g) return null;
      const n = wrapIn("span", "", g[0]);
      if (/^[a-z]+$/i.test(c[0])) n.style[cmd === "colorbox" ? "background" : "color"] = c[0];
      return { node: n, next: g[1] };
    }
    // 待補 (lore-notation draft marks): a number, a table cell, a planned paragraph, a dependent sentence
    if (cmd === "pending" || cmd === "pendingcell" || cmd === "pendingpara") {
      const a = arg(); if (!a) return null;
      const b = required(text, a[1]);
      const id = a[0].trim();
      const n = el(cmd === "pendingpara" ? "div" : "span", `pending ${cmd}`);
      n.dataset.pending = id;
      n.append(el("b", "", cmd === "pendingpara" ? `待補 ${id} ` : id));
      if (b && cmd !== "pendingcell" && b[0].trim()) { const w = el("span", "pending-what"); w.append(render(b[0])); n.append(w); }
      if (cmd === "pendingcell" && b) n.title = b[0];
      return { node: n, next: b ? b[1] : a[1] };
    }
    if (cmd === "pendingdep") {
      const a = arg(); if (!a) return null;
      const n = el("sup", "pending-dep", a[0].trim());
      n.dataset.pending = a[0].trim();
      return { node: n, next: a[1] };
    }
    // \blinded{full}{blinded}: author view renders ONLY the full text (never leaks blinded text)
    if (cmd === "blinded" && !(`\\${cmd}` in macros)) {
      const full = arg(); if (!full) return null;
      const blinded = required(text, full[1]);
      return { node: wrapIn("span", "tex-blinded", full[0]), next: blinded ? blinded[1] : full[1] };
    }
    // etoolbox \ifdef{\cmd}{true}{false} and \ifundef{name}{true}{false}
    if (cmd === "ifdef" || cmd === "ifundef") {
      const sym = arg(); if (!sym) return null;
      const tBr = required(text, sym[1]); if (!tBr) return null;
      const fBr = required(text, tBr[1]); if (!fBr) return null;
      const flag = sym[0].trim().replace(/^\\/, "");
      const defined = !BLIND_FLAGS.test(flag) && (`\\${flag}` in macros);
      const chosen = cmd === "ifdef" ? (defined ? tBr[0] : fBr[0]) : (defined ? fBr[0] : tBr[0]);
      return { node: wrapIn("span", "", chosen), next: fBr[1] };
    }
    if (cmd === "bmhead") {
      let k = j; const o = optional(text, k); if (o) k = o[1];
      const g = required(text, k); if (!g) return null;
      const h = el("h4", "tex-bmhead");
      h.append(render(g[0]));
      return { node: h, next: g[1] };
    }
    if (cmd === "abstract" || cmd === "keywords") {
      const g = arg(); if (!g) return null;
      const d = el("div", cmd === "abstract" ? "tex-abstract" : "tex-keywords");
      d.append(el("b", "", cmd === "abstract" ? "Abstract. " : "Keywords: "), render(g[0]));
      return { node: d, next: g[1] };
    }
    if (cmd === "email") { const g = arg(); if (!g) return null; return { node: el("code", "email", g[0]), next: g[1] }; }
    if (cmd === "IEEEmembership") { const g = arg(); if (!g) return null; return { node: wrapIn("em", "membership", `, ${g[0]}`), next: g[1] }; }
    if (cmd === "and" || cmd === "AND") return { node: document.createTextNode(", "), next: j };
    if (cmd === "doi") { const g = arg(); if (!g) return null; return { node: el("code", "", `doi:${g[0]}`), next: g[1] }; }
    if (cmd === "urlprefix") return { node: document.createTextNode("URL "), next: j };
    if (cmd === "url" || cmd === "path") { const g = arg(); if (!g) return null; return { node: el("code", "", g[0]), next: g[1] }; }
    if (cmd === "href") { const u = arg(); if (!u) return null; const g = required(text, u[1]); if (!g) return null; const n = wrapIn("span", "link", g[0]); n.title = u[0]; return { node: n, next: g[1] }; }
    if (/^(cite|citep|citet|citealp|citealt|citeauthor|citeyear|parencite|textcite|autocite|footcite|supercite)$/.test(cmd)) {
      let k = j;
      const o1 = optional(text, k); if (o1) k = o1[1];
      const o2 = optional(text, k); if (o2) k = o2[1];
      const g = required(text, k); if (!g) return null;
      const keys = g[0].split(",").map((s) => s.trim()).filter(Boolean);
      return { node: citeNode(cmd, keys, (o2 ?? o1)?.[0]), next: g[1] };
    }
    if (/^(ref|eqref|autoref|cref|Cref|pageref|vref|subref)$/.test(cmd)) {
      const g = arg(); if (!g) return null;
      const keys = g[0].split(",").map((s) => s.trim());
      const span = el("span");
      keys.forEach((k, x) => { if (x) span.append(", "); span.append(refNode(cmd, k)); });
      return { node: keys.length === 1 ? span.firstChild : span, next: g[1] };
    }
    if (cmd === "footnote" || cmd === "footnotetext" || cmd === "thanks") {
      let k = j; const o = optional(text, k); if (o) k = o[1];
      const g = required(text, k); if (!g) return null;
      const n = el("sup", "fn", "*");
      n.title = g[0];
      return { node: n, next: g[1] };
    }
    if (cmd === "footnotemark") { let k = j; const o = optional(text, k); if (o) k = o[1]; return { node: el("sup", "fn", "*"), next: k }; }
    if (/^(section|subsection|subsubsection|paragraph|subparagraph)$/.test(cmd)) {
      let k = j; const o = optional(text, k); if (o) k = o[1];
      const g = required(text, k); if (!g) return null;
      const tag = cmd === "paragraph" || cmd === "subparagraph" ? "strong" : "span";
      const n = wrapIn(tag, `tex-head ${cmd}`, g[0]);
      if (tag === "strong") n.append(" ");
      return { node: n, next: g[1] };
    }
    if (cmd === "caption") { let k = j; const o = optional(text, k); if (o) k = o[1]; const g = required(text, k); if (!g) return null; return { node: wrapIn("span", "caption", g[0]), next: g[1] }; }
    if (cmd === "includegraphics") {
      let k = j; const o = optional(text, k); if (o) k = o[1];
      const g = required(text, k); if (!g) return null;
      return { node: figureNode("figure", text.slice(j - "\\includegraphics".length - star.length, g[1])), next: g[1] };
    }
    if (cmd === "item") { let k = j; const o = optional(text, k); if (o) k = o[1]; return { node: document.createTextNode(o ? `${o[0]} ` : "• "), next: k }; }
    return null;
  }

  function block(env, body) {
    const base = env.replace("*", "");
    if (MATH_ENVS.includes(base)) return envNode(env, body);
    if (new RegExp(`^(${CODE_ENVS})$`).test(env)) return codeNode(env, body);
    if (FLOAT_KIND[env] === "fig" || base === "subfigure") {
      // a figure holding only a table is a table
      if (/\\begin\{tabular/.test(body) && !/\\includegraphics/.test(body)) return tableNode(env, body);
      return figureNode(env, body);
    }
    if (FLOAT_KIND[env] === "tab") return tableNode(env, body);
    if (FLOAT_KIND[env] === "alg") return algorithmNode(env, body);
    if (/^(tabular\*?|tabularx|tabulary|longtable|threeparttable)$/.test(env)) { const t = tabularNode(`\\begin{${env}}${body}\\end{${env}}`) ?? tableNode(env, body); return t; }
    if (/^(itemize|enumerate|description|compactitem|compactenum|inparaenum|asparaenum)$/.test(base)) return listNode(base.includes("enum") ? "enumerate" : "itemize", body);
    if (base === "algorithmic") return algorithmNode("algorithm", body);
    if (THEOREMS.includes(base) || base === "proof") {
      const o = optional(body, 0);
      return theoremNode(env, o ? body.slice(o[1]) : body, o?.[0]);
    }
    if (/^(tikzpicture|axis|pgfpicture|groupplot)$/.test(base)) return el("div", "img missing tikz", "TikZ");
    if (base === "abstract") { const d = el("div", "tex-abstract"); d.append(el("b", "", "Abstract—"), render(body)); return d; }
    if (base === "thebibliography") return document.createTextNode("");
    if (base === "IEEEkeywords" || base === "keywords" || base === "keyword") { const d = el("div", "tex-keywords"); d.append(el("b", "", base === "IEEEkeywords" ? "Index Terms—" : "Keywords: "), render(body)); return d; }
    // center, minipage, quote, …: show what is inside
    const d = el("div", `tex-env ${base}`);
    let b = body;
    const o = optional(b, 0); if (o) b = b.slice(o[1]);
    if (base === "minipage") { const w = required(b, 0); if (w) b = b.slice(w[1]); }
    d.append(render(b));
    return d;
  }

  /** Every \\cmd*[opt]{arg} in t: [{opt, arg}], and t without them. */
  function extract(t, cmd) {
    const items = [];
    let out = "", i = 0;
    const re = new RegExp(`\\\\${cmd}(?![a-zA-Z])\\*?`, "g");
    let m;
    while ((m = re.exec(t))) {
      let k = m.index + m[0].length;
      const o = optional(t, k); if (o) k = o[1];
      const g = required(t, k);
      if (!g) continue;
      items.push({ opt: o?.[0], arg: g[0] });
      out += t.slice(i, m.index);
      i = g[1];
      re.lastIndex = g[1];
    }
    return { items, rest: out + t.slice(i) };
  }

  /** Split a LaTeX region (backmatter or leftover frontmatter) into top-level editable blocks
   *  with exact character offsets `[start, end]`, keeping environments and braces intact. */
  function splitTexBlocks(src) {
    const blocks = [];
    let braceDepth = 0, envDepth = 0;
    let start = 0, i = 0;
    const push = (a, b) => {
      const raw = src.slice(a, b);
      const lead = raw.length - raw.trimStart().length;
      const trail = raw.length - raw.trimEnd().length;
      const trimmed = raw.trim();
      if (trimmed) blocks.push({ raw: trimmed, start: a + lead, end: b - trail });
    };
    while (i < src.length) {
      const c = src[i];
      if (c === "%" && (i === 0 || src[i - 1] !== "\\")) {
        const nl = src.indexOf("\n", i);
        i = nl < 0 ? src.length : nl + 1;
        continue;
      }
      if (c === "\\") {
        if (braceDepth === 0 && envDepth === 0 && i > start) {
          const headM = src.slice(i).match(/^\\(bmhead|section\*?|subsection\*?)(?![a-zA-Z@])/);
          if (headM && src.slice(start, i).trim()) {
            push(start, i);
            start = i;
          }
        }
        if (src.startsWith("\\begin{", i)) { envDepth++; i += 7; continue; }
        if (src.startsWith("\\end{", i)) { envDepth = Math.max(0, envDepth - 1); i += 5; continue; }
        i += 2;
        continue;
      }
      if (c === "{") { braceDepth++; i++; continue; }
      if (c === "}") { braceDepth = Math.max(0, braceDepth - 1); i++; continue; }
      if (c === "\n" && braceDepth === 0 && envDepth === 0) {
        const blank = src.slice(i).match(/^\n(?:[ \t]*\n)+/);
        if (blank) {
          push(start, i);
          i += blank[0].length;
          start = i;
          continue;
        }
      }
      i++;
    }
    if (start < src.length) push(start, src.length);
    return blocks;
  }

  /** Render backmatter into `<div class="tex-back">` with each visible block wrapped in
   *  `.tex-back-block` so every block can be edited or deleted cleanly. */
  function backNode(src) {
    const box = el("div", "tex-back");
    const chunks = splitTexBlocks(String(src ?? ""));
    chunks.forEach((chunk, idx) => {
      const frag = render(chunk.raw);
      const wrap = el("div", "tex-back-block");
      wrap.append(frag);
      if (!wrap.textContent.trim() && !wrap.querySelector("img, table, pre, .math")) return;
      wrap.dataset.zone = "back";
      wrap.dataset.blockIdx = String(idx);
      wrap.dataset.raw = chunk.raw;
      wrap.dataset.start = String(chunk.start);
      wrap.dataset.end = String(chunk.end);
      box.append(wrap);
    });
    return box;
  }

  /** Title block and everything else before the first section. */
  // Mark an element as the editable field `field` number `index` of main.tex.
  const mark = (n, field, index) => { n.dataset.field = field; n.dataset.index = index; return n; };

  /** Title block and everything else before the first section. Elements
   *  holding a field of main.tex carry data-field/data-index for editing;
   *  any extra leftover un-fielded blocks carry .tex-back-block for edit/delete. */
  function frontNode(src) {
    let t = stripComments(src);
    const box = el("header", "tex-front");
    const title = extract(t, "title"); t = title.rest;
    title.items.forEach((x, i) => { const h = mark(el("h1", "title"), "title", i); h.append(render(x.arg)); box.append(h); });
    const authors = el("div", "authors");
    let ai = 0;
    for (const cmd of ["author", "IEEEauthorblockN"]) {
      const a = extract(t, cmd); t = a.rest;
      a.items.forEach((x) => {
        // one \author may hold several people: \and separates them, \\ breaks lines inside one
        const item = mark(el("span", "author-item"), "author", ai++);
        x.arg.split(/\\(?:and|AND|And)(?![a-zA-Z])/).forEach((who) => {
          const lines = who.split(/\\\\(?:\[[^\]]*\])?/).map((l) => l.trim()).filter((l) => l.replace(/[\s,]/g, ""));
          if (!lines.length) return;
          const block = el("div", "author");
          lines.forEach((l, i) => { const d = el("div", i ? "line" : "name"); d.append(render(l.replace(/^,\s*/, ""))); block.append(d); });
          if (x.opt && /^[\d,\s*]+$/.test(x.opt)) block.firstChild.append(el("sup", "", x.opt));
          item.append(block);
        });
        if (!item.children.length) item.append(el("div", "author empty", "雙擊輸入作者"));
        authors.append(item);
      });
    }
    if (authors.children.length) box.append(authors);
    let fi = 0;
    for (const cmd of ["affil", "address", "institute", "IEEEauthorblockA"]) {
      const a = extract(t, cmd); t = a.rest;
      a.items.forEach((x) => {
        const d = mark(el("div", "affil"), "affil", fi++);
        if (x.opt) d.append(el("sup", "", x.opt.replace(/\*/g, "")));
        d.append(render(x.arg.replace(/\\\\/g, ", ")));
        box.append(d);
      });
    }
    const emails = extract(t, "email"); t = emails.rest;
    if (emails.items.length) box.append(el("div", "affil", emails.items.map((x) => x.arg).join(", ")));

    // Render remaining frontmatter block-by-block so abstract/keywords stay field-editable
    // while any leftover un-fielded blocks become editable & deletable .tex-back-block items.
    const restChunks = splitTexBlocks(t);
    for (const chunk of restChunks) {
      const holder = el("div");
      holder.append(render(chunk.raw));
      if (!holder.textContent.trim() && !holder.querySelector("img, table, pre, .math")) continue;
      const hasFieldBlock = !!holder.querySelector(".tex-abstract, .tex-keywords");
      if (hasFieldBlock) {
        for (const child of [...holder.childNodes]) {
          const isField = child.nodeType === 1 && (child.classList.contains("tex-abstract") || child.classList.contains("tex-keywords"));
          if (isField) {
            box.append(child);
          } else if (child.textContent.trim() || (child.nodeType === 1 && child.querySelector("img, table, pre, .math"))) {
            const extra = el("div", "tex-back-block tex-front-extra");
            extra.dataset.zone = "front";
            extra.dataset.raw = chunk.raw;
            extra.append(child);
            box.append(extra);
          }
        }
      } else {
        const extra = el("div", "tex-back-block tex-front-extra");
        extra.dataset.zone = "front";
        extra.dataset.raw = chunk.raw;
        while (holder.firstChild) extra.append(holder.firstChild);
        box.append(extra);
      }
    }
    box.querySelectorAll(".tex-abstract").forEach((n, i) => mark(n, "abstract", i));
    box.querySelectorAll(".tex-keywords").forEach((n, i) => mark(n, "keywords", i));
    if (!box.querySelector(".tex-abstract")) box.append(mark(el("div", "tex-abstract empty", "雙擊新增摘要"), "abstract", 0));
    return box;
  }

  const BIB_ENTITIES = {
    amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " ",
    ndash: "–", mdash: "—", lsquo: "‘", rsquo: "’", ldquo: "“", rdquo: "”",
    times: "×", plusmn: "±", minus: "−", alpha: "α", beta: "β", gamma: "γ",
    delta: "δ", mu: "μ", sigma: "σ",
  };
  const SUP_MAP = { 0: "⁰", 1: "¹", 2: "²", 3: "³", 4: "⁴", 5: "⁵", 6: "⁶", 7: "⁷", 8: "⁸", 9: "⁹", "+": "⁺", "-": "⁻", "=": "⁼", "(": "⁽", ")": "⁾", n: "ⁿ", i: "ⁱ" };
  const SUB_MAP = { 0: "₀", 1: "₁", 2: "₂", 3: "₃", 4: "₄", 5: "₅", 6: "₆", 7: "₇", 8: "₈", 9: "₉", "+": "₊", "-": "₋", "=": "₌", "(": "₍", ")": "₎", a: "ₐ", e: "ₑ", h: "ₕ", i: "ᵢ", j: "ⱼ", k: "ₖ", l: "ₗ", m: "ₘ", n: "ₙ", o: "ₒ", p: "ₚ", r: "ᵣ", s: "ₛ", t: "ₜ", u: "ᵤ", v: "ᵥ", x: "ₓ" };
  function decodeBibEntities(s) {
    return String(s ?? "").replace(/&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);/g, (m, ent) => {
      if (ent in BIB_ENTITIES) return BIB_ENTITIES[ent];
      if (ent[0] === "#") {
        const cp = ent[1] === "x" || ent[1] === "X" ? parseInt(ent.slice(2), 16) : parseInt(ent.slice(1), 10);
        if (Number.isInteger(cp) && cp > 0 && cp <= 0x10ffff) return String.fromCodePoint(cp);
      }
      return m;
    });
  }
  const XML_TAG_SRC = "<\\/?([a-zA-Z][a-zA-Z0-9:_-]*)(?:\\s[^<>]*)?\\/?>";
  function matchCloseTag(s, from, tagName) {
    const re = new RegExp(XML_TAG_SRC, "g");
    re.lastIndex = from;
    let depth = 1;
    for (let m; (m = re.exec(s));) {
      const full = m[0], name = m[1];
      if (name.toLowerCase() !== tagName.toLowerCase() || full.endsWith("/>")) continue;
      if (full.startsWith("</")) {
        depth--;
        if (depth === 0) return [m.index, re.lastIndex];
      } else {
        depth++;
      }
    }
    return null;
  }
  function xmlChildren(body) {
    const out = [], re = new RegExp(XML_TAG_SRC, "g");
    let pos = 0;
    while (pos < body.length) {
      re.lastIndex = pos;
      const m = re.exec(body);
      if (!m) { const txt = body.slice(pos).trim(); if (txt) out.push(txt); break; }
      if (m.index > pos) { const txt = body.slice(pos, m.index).trim(); if (txt) out.push(txt); }
      const full = m[0], name = m[1], after = re.lastIndex;
      if (full.startsWith("</") || full.endsWith("/>")) { pos = after; continue; }
      const end = matchCloseTag(body, after, name);
      if (end) { out.push(body.slice(after, end[0])); pos = end[1]; }
      else pos = after;
    }
    return out;
  }
  function parseBibNodes(s) {
    const nodes = [], re = new RegExp(XML_TAG_SRC, "g");
    let pos = 0;
    while (pos < s.length) {
      re.lastIndex = pos;
      const m = re.exec(s);
      if (!m) { nodes.push(decodeBibEntities(s.slice(pos))); break; }
      if (m.index > pos) nodes.push(decodeBibEntities(s.slice(pos, m.index)));
      const full = m[0], name = m[1], local = name.split(":").pop().toLowerCase();
      const afterOpen = re.lastIndex;
      if (!full.startsWith("</") && !full.endsWith("/>") && (local === "msup" || local === "msub" || local === "sup" || local === "sub")) {
        const end = matchCloseTag(s, afterOpen, name);
        if (end) {
          const body = s.slice(afterOpen, end[0]);
          const tag = local === "msup" || local === "sup" ? "sup" : "sub";
          if (local.startsWith("m")) {
            const kids = xmlChildren(body);
            if (kids.length >= 2) {
              nodes.push(...parseBibNodes(kids[0]), { tag, kids: parseBibNodes(kids.slice(1).join("")) });
            } else {
              nodes.push(...parseBibNodes(body));
            }
          } else {
            nodes.push({ tag, kids: parseBibNodes(body) });
          }
          pos = end[1];
          continue;
        }
      }
      pos = afterOpen;
    }
    return nodes;
  }
  function bibNodesText(nodes) {
    let out = "";
    for (const n of nodes) {
      if (typeof n === "string") { out += n; continue; }
      const t = bibNodesText(n.kids).trim();
      if (!t) continue;
      const map = n.tag === "sup" ? SUP_MAP : SUB_MAP;
      const mapped = [...t].every((c) => c in map) ? [...t].map((c) => map[c]).join("") : null;
      out += mapped ?? (t.length === 1 ? `${n.tag === "sup" ? "^" : "_"}${t}` : `${n.tag === "sup" ? "^" : "_"}(${t})`);
    }
    return out;
  }
  function cleanBibMarkup(s) {
    return bibNodesText(parseBibNodes(String(s ?? ""))).replace(/\s+/g, " ").trim();
  }
  function appendBibNodes(parent, nodes) {
    for (const n of nodes) {
      if (typeof n === "string") { parent.append(document.createTextNode(n)); continue; }
      const subEl = document.createElement(n.tag);
      appendBibNodes(subEl, n.kids);
      if (subEl.textContent.trim()) parent.append(subEl);
    }
  }
  function bibFragment(s) {
    const frag = document.createDocumentFragment();
    appendBibNodes(frag, parseBibNodes(String(s ?? "").replace(/\s+/g, " ").trim()));
    return frag;
  }

  /** The reference list, numbered the way the paper cites. */
  function bibliographyNode(entries) {
    const box = el("section", "tex-bib");
    box.append(el("h2", "", "References"));
    const ol = el("ol");
    entries.forEach((e, x) => {
      const li = el("li");
      const c = cites[e.key];
      const authorYear = c?.author;
      li.append(el("span", "bib-n", authorYear ? "" : `[${c?.n ?? x + 1}]`));
      const body = el("span", "bib-text");
      const raw = e.text.replace(/\\newblock\s*/g, " ");
      const cleaned = /<\/?[a-zA-Z][a-zA-Z0-9:_-]*|&[a-zA-Z#0-9]+;/.test(raw) ? cleanBibMarkup(raw) : raw;
      body.append(render(cleaned));
      li.append(body);
      li.title = e.key;
      ol.append(li);
    });
    box.append(ol);
    return box;
  }

  /** True when a paragraph is a block (an environment, display math, a heading) rather than running prose. */
  function isDisplay(p) {
    const t = stripComments(p).trim();
    return /^\\begin\{/.test(t) || t.startsWith("\\[") || t.startsWith("$$");
  }
  /** `\subsection{Title}` on its own: [level, title] or null. */
  function heading(p) {
    const t = stripComments(p).trim();
    const m = t.match(/^\\(subsubsection|subsection|section)\*?\{/);
    if (!m) return null;
    const [title, next] = group(t, m[0].length - 1);
    return /^\s*(\\label\{[^}]*\}\s*)?$/.test(t.slice(next)) ? [m[1], title] : null;
  }
  /** True when prose needs rendering as a whole: comments, environments, or line-level commands inside. */
  function needsWhole(p) { return /(^|[^\\])%/.test(p) || /\\begin\{/.test(p) || /\\\\/.test(p); }

  /** Number of a subsection heading's label or position, for display. */
  function headingNumber(p) { const l = p.match(/\\label\{([^}]*)\}/); return l ? labels[l[1]] : null; }

  return {
    setMacros, setNumbers, setFigureBase, setFigureSizes, number, resetCounters, renumber, renumberCites, updateRefs, lazily, hydrate, hasPending, fullImages, frontNode, backNode, bibliographyNode, cleanBibMarkup, bibFragment, render, resolveConditionals, isDisplay, heading, headingNumber, needsWhole, stripComments, tabularNode,
    numberEquations: (paragraphs) => number([{ paragraphs }]),
    citeNumber: (key) => cites[key]?.n ?? null,
    refSnippet, refWord,
    get labels() { return labels; },
    get kinds() { return kinds; },
  };
})();
