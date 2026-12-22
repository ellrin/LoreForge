// L-Paper UX Enhancement #7:
// Pre-submission Preflight Checklist (投稿前體檢) inside 02 檢查.

const PCPreflight = (() => {
  const HARDCODED_REF_RE = /\b(?:Tables?|Figures?|Fig\.|Sections?|Sec\.|Equations?|Eq\.|Algorithms?|Alg\.)\s*(?:\(\s*\d+(?:\.\d+)?\s*\)|\d+(?:\.\d+)?)\b/g;
  const REF_CMD_RE = /\\(?:eq|auto|c|page)?ref\s*\{([^}]+)\}/g;
  const LABEL_CMD_RE = /\\label\s*\{([^}]+)\}/g;
  const TODO_RE = /(?:\b(?:TODO|TBD|FIXME|XXX)\b|待補)/g;
  const FLOAT_LABEL_RE = /^(?:fig|tab|tbl)[:_-]/i;
  const FLOAT_ENV_RE = /\\begin\{(?:figure\*?|wrapfigure|table\*?|sidewaystable\*?)\}/;

  function stripComments(src) {
    return String(src ?? "").replace(/(^|[^\\])%.*$/gm, "$1");
  }

  function snippetAround(text, index, len) {
    const start = Math.max(0, index - 24);
    const end = Math.min(text.length, index + len + 28);
    const s = text.slice(start, end).replace(/\s+/g, " ").trim();
    return (start > 0 ? "…" : "") + s + (end < text.length ? "…" : "");
  }

  function checkUnbalancedSyntax(clean) {
    const issues = [];

    // 1. Check $$ and single $ balance (ignoring escaped \$)
    const noEsc = clean.replace(/\\\$/g, "  ");
    const ddCount = (noEsc.match(/\$\$/g) ?? []).length;
    if (ddCount % 2 !== 0) {
      issues.push("未成對的 $$ 顯示數學分隔符");
    }
    const withoutDD = noEsc.replace(/\$\$/g, "");
    const singleDollarCount = (withoutDD.match(/\$/g) ?? []).length;
    if (singleDollarCount % 2 !== 0) {
      issues.push("未成對的行內數學 $ 分隔符");
    }

    // 2. Check \begin{env} ... \end{env} balance
    const stack = [];
    const envRe = /\\(begin|end)\s*\{([^}]+)\}/g;
    let m;
    while ((m = envRe.exec(clean))) {
      const kind = m[1];
      const name = m[2].trim();
      if (kind === "begin") {
        stack.push(name);
      } else {
        if (!stack.length) {
          issues.push(`多餘的 \\end{${name}}（缺少對應 \\begin）`);
        } else if (stack[stack.length - 1] !== name) {
          const top = stack.pop();
          issues.push(`環境不匹配：\\begin{${top}} 與 \\end{${name}}`);
        } else {
          stack.pop();
        }
      }
    }
    if (stack.length) {
      issues.push(`未閉合環境：${stack.map((n) => `\\begin{${n}}`).join("、")}`);
    }

    return issues;
  }

  /**
   * Pure preflight scanner over `sectionsList` (`[{ title, file, tail?, paragraphs: string[] }]`).
   * Returns `{ total, groups: [{ id, title, severity, items }] }`.
   */
  function runPreflight(sectionsList) {
    const secs = Array.isArray(sectionsList) ? sectionsList : [];

    const hardcoded = [];
    const undefinedRefs = [];
    const orphanFloats = [];
    const todos = [];
    const emptySections = [];
    const unbalanced = [];

    // Pass 1: collect all defined labels and all referenced keys
    const definedLabels = new Set();
    const floatLabels = []; // { key, si, pi, section }
    const referencedKeys = new Set();

    secs.forEach((sec, si) => {
      const secName = sec?.title || sec?.file || `第 ${si + 1} 節`;
      if (sec?.tail) {
        const tailClean = stripComments(sec.tail);
        for (const m of tailClean.matchAll(LABEL_CMD_RE)) {
          const k = m[1].trim();
          if (k) definedLabels.add(k);
        }
      }
      const paras = sec?.paragraphs ?? [];
      paras.forEach((raw, pi) => {
        const clean = stripComments(raw);
        const isFloatPara = FLOAT_ENV_RE.test(clean);
        for (const m of clean.matchAll(LABEL_CMD_RE)) {
          const k = m[1].trim();
          if (!k) continue;
          definedLabels.add(k);
          if (FLOAT_LABEL_RE.test(k) || isFloatPara) {
            floatLabels.push({ key: k, si, pi, section: secName });
          }
        }
        for (const m of clean.matchAll(REF_CMD_RE)) {
          m[1].split(",").map((x) => x.trim()).filter(Boolean).forEach((k) => referencedKeys.add(k));
        }
      });
    });

    // Pass 2: scan each section & paragraph for all checks
    secs.forEach((sec, si) => {
      const secName = sec?.title || sec?.file || `第 ${si + 1} 節`;
      const paras = sec?.paragraphs ?? [];
      const nonEmptyParas = paras.filter((p) => stripComments(p).trim().length > 0);
      if (nonEmptyParas.length === 0) {
        emptySections.push({
          si,
          pi: -1,
          section: secName,
          message: `「${secName}」目前沒有任何正文段落`,
          snippet: "",
        });
      }

      paras.forEach((raw, pi) => {
        const clean = stripComments(raw);
        if (!clean.trim()) return;

        // 1. Hardcoded numbered references
        for (const m of clean.matchAll(HARDCODED_REF_RE)) {
          hardcoded.push({
            si,
            pi,
            section: secName,
            message: `硬編碼編號「${m[0]}」（請改用 \\ref / \\eqref）`,
            snippet: snippetAround(clean, m.index, m[0].length),
          });
        }

        // 2. Undefined \ref / \eqref
        for (const m of clean.matchAll(REF_CMD_RE)) {
          const keys = m[1].split(",").map((x) => x.trim()).filter(Boolean);
          for (const k of keys) {
            if (!definedLabels.has(k)) {
              undefinedRefs.push({
                si,
                pi,
                section: secName,
                message: `找不到標籤 \\label{${k}}`,
                snippet: snippetAround(clean, m.index, m[0].length),
              });
            }
          }
        }

        // 4. TODO / TBD / FIXME / 待補 / XXX
        for (const m of clean.matchAll(TODO_RE)) {
          todos.push({
            si,
            pi,
            section: secName,
            message: `殘留待補標記「${m[0]}」`,
            snippet: snippetAround(clean, m.index, m[0].length),
          });
        }

        // 999 also occurs as a real count. Review standalone values without
        // treating decimal or thousands groups as placeholders.
        for (const m of clean.matchAll(/\b999\b/g)) {
          const i = m.index;
          if (/(?:\d,|\.)$/.test(clean.slice(0, i)) || /^[.,]\d/.test(clean.slice(i + 3))) continue;
          todos.push({ si, pi, section: secName, message: "請確認 999 是實際數值或待補標記",
            snippet: snippetAround(clean, i, 3) });
        }

        // 6. Unbalanced $ or \begin / \end
        const synIssues = checkUnbalancedSyntax(clean);
        for (const msg of synIssues) {
          unbalanced.push({
            si,
            pi,
            section: secName,
            message: msg,
            snippet: clean.replace(/\s+/g, " ").trim().slice(0, 72),
          });
        }
      });
    });

    // 3. Orphan figure/table labels
    for (const fl of floatLabels) {
      if (!referencedKeys.has(fl.key)) {
        orphanFloats.push({
          si: fl.si,
          pi: fl.pi,
          section: fl.section,
          message: `圖表標籤 ${fl.key} 未在正文中被 \\ref 引用`,
          snippet: `\\label{${fl.key}}`,
        });
      }
    }

    const groups = [
      { id: "hardcoded_ref", title: "硬編碼編號引用", severity: "err", items: hardcoded },
      { id: "undefined_ref", title: "未定義的 \\ref / \\eqref", severity: "err", items: undefinedRefs },
      { id: "unbalanced_syntax", title: "未成對的 $ 或環境標籤", severity: "err", items: unbalanced },
      { id: "orphan_float", title: "未被正引用的孤兒圖表", severity: "warn", items: orphanFloats },
      { id: "todo_marker", title: "待確認標記（TODO / 待補 / 999）", severity: "warn", items: todos },
      { id: "empty_section", title: "空白章節", severity: "warn", items: emptySections },
    ];

    const total = groups.reduce((acc, g) => acc + g.items.length, 0);
    return { total, groups };
  }

  // ── Browser UI Integration ──

  let panel = null;
  let injectingBtn = false;
  let activeTab = "preflight"; // "preflight" | "word"

  const mk = (tag, cls, text) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  };

  function jumpToFinding(item) {
    if (item.pi >= 0) {
      if (typeof select === "function") select(item.si, item.pi);
      const p = typeof paraEl === "function"
        ? paraEl(item.si, item.pi)
        : document.querySelector(`#paper > .para[data-s="${item.si}"][data-p="${item.pi}"]`);
      if (p) {
        if (window.PCLazy?.jump) PCLazy.jump(p, { block: "center", behavior: "smooth" });
        else p.scrollIntoView({ block: "center", behavior: "smooth" });
        p.classList.remove("pf-flash");
        void p.offsetWidth;
        p.classList.add("pf-flash");
        setTimeout(() => p.classList.remove("pf-flash"), 1500);
      }
    } else {
      const h = document.getElementById(`sec-${item.si}`);
      h?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  }

  function ensurePanel() {
    if (panel && panel.isConnected) return panel;
    const chkHead = document.querySelector("#chkHead");
    const host = chkHead?.parentElement;
    if (!host) return null;
    panel = mk("div", "pf-panel");
    panel.id = "pcPreflightPanel";
    panel.hidden = true;
    chkHead.after(panel);
    return panel;
  }

  function renderWordTabBody(body, secs) {
    const analyzer = window.PCAssetSync?.analyzeWordSyncReadiness;
    if (typeof analyzer !== "function") {
      body.append(mk("div", "pf-empty", "Word／OMML 檢查模組尚未載入"));
      return { total: 0, label: "就緒" };
    }
    const macros = window.state?.paper?.macros ?? {};
    const report = analyzer(secs, macros);

    const stats = mk("div", "pf-omml-stats");
    stats.append(
      mk("span", "pf-omml-stat", `顯示公式 ${report.stats.displayMath}`),
      mk("span", "pf-omml-stat", `行內公式 ${report.stats.inlineMath}`),
      mk("span", "pf-omml-stat", `交叉引用 ${report.stats.refs}`),
      mk("span", "pf-omml-stat", `文獻 ${report.stats.cites}`),
    );
    body.append(stats);

    if (!report.findings.length) {
      body.append(mk("div", "pf-empty", "OMML 公式巨集與交叉引用皆已對齊，可安全匯出 Word (.docx)"));
      return { total: 0, label: "全部相容" };
    }

    const catTitles = {
      omml_macro: "未登錄 OMML 數學巨集",
      word_ref: "未定義交叉引用（\\ref / \\eqref）",
      word_hardcoded: "硬編碼編號（雙向對齊風險）",
      word_cite: "文獻引用異常（\\cite）",
    };
    const grouped = new Map();
    report.findings.forEach((f) => {
      const list = grouped.get(f.category) || [];
      list.push(f);
      grouped.set(f.category, list);
    });

    for (const [cat, items] of grouped.entries()) {
      const grp = mk("div", "pf-group");
      grp.dataset.open = "true";
      const hasErr = items.some((x) => x.severity === "err");
      const gh = mk("button", "pf-group-head");
      gh.type = "button";
      gh.append(
        mk("span", "", catTitles[cat] || cat),
        mk("span", `pf-count${hasErr ? " err" : ""}`, String(items.length)),
      );
      gh.onclick = () => {
        grp.dataset.open = grp.dataset.open === "true" ? "false" : "true";
      };
      const ul = mk("ul", "pf-list");
      items.forEach((it) => {
        const li = mk("li");
        const btn = mk("button", "pf-item");
        btn.type = "button";
        const loc = it.pi >= 0 ? `${it.section} · 第 ${it.pi + 1} 段` : it.section;
        btn.append(
          mk("span", "pf-item-loc", loc),
          mk("span", "pf-item-msg", it.message),
        );
        if (it.snippet) btn.title = it.snippet;
        btn.onclick = () => jumpToFinding(it);
        li.append(btn);
        ul.append(li);
      });
      grp.append(gh, ul);
      body.append(grp);
    }

    return { total: report.findings.length, label: `發現 ${report.findings.length} 項` };
  }

  function renderPreflightPanel(tab) {
    if (tab === "preflight" || tab === "word") activeTab = tab;
    const box = ensurePanel();
    if (!box) return;
    const secs = typeof sections === "function" ? sections() : (window.state?.paper?.sections ?? []);
    if (!window.state?.paper) {
      window.LoreShell?.toast?.("先開啟一篇論文");
      return;
    }
    box.hidden = false;
    box.replaceChildren();

    const body = mk("div", "pf-body");
    let badgeText = "全部通過";
    let badgeOk = true;

    if (activeTab === "word") {
      const res = renderWordTabBody(body, secs);
      badgeText = res.label;
      badgeOk = res.total === 0;
    } else {
      const result = runPreflight(secs);
      badgeText = result.total === 0 ? "全部通過" : `發現 ${result.total} 項`;
      badgeOk = result.total === 0;
      if (result.total === 0) {
        body.append(mk("div", "pf-empty", "6 項投稿前檢查皆無異常"));
      } else {
        result.groups.filter((g) => g.items.length > 0).forEach((g) => {
          const grp = mk("div", "pf-group");
          grp.dataset.open = "true";
          const gh = mk("button", "pf-group-head");
          gh.type = "button";
          gh.append(
            mk("span", "", g.title),
            mk("span", `pf-count${g.severity === "err" ? " err" : ""}`, String(g.items.length)),
          );
          gh.onclick = () => {
            grp.dataset.open = grp.dataset.open === "true" ? "false" : "true";
          };
          const ul = mk("ul", "pf-list");
          g.items.forEach((it) => {
            const li = mk("li");
            const btn = mk("button", "pf-item");
            btn.type = "button";
            const loc = it.pi >= 0 ? `${it.section} · 第 ${it.pi + 1} 段` : it.section;
            btn.append(
              mk("span", "pf-item-loc", loc),
              mk("span", "pf-item-msg", it.message),
            );
            if (it.snippet) btn.title = it.snippet;
            btn.onclick = () => jumpToFinding(it);
            li.append(btn);
            ul.append(li);
          });
          grp.append(gh, ul);
          body.append(grp);
        });
      }
    }

    const head = mk("div", "pf-head");
    head.append(
      mk("span", "", activeTab === "word" ? "Word／OMML 檢查" : "投稿前體檢"),
      mk("span", `pf-summary ${badgeOk ? "ok" : "warn"}`, badgeText),
    );
    const closeBtn = mk("button", "pf-close", "✕");
    closeBtn.type = "button";
    closeBtn.setAttribute("aria-label", "關閉體檢清單");
    closeBtn.onclick = () => { box.hidden = true; };
    head.append(closeBtn);

    const tabs = mk("div", "pf-tabs");
    tabs.setAttribute("role", "tablist");
    const tPre = mk("button", `pf-tab${activeTab === "preflight" ? " on" : ""}`, "投稿前體檢");
    tPre.type = "button";
    tPre.setAttribute("role", "tab");
    tPre.setAttribute("aria-selected", String(activeTab === "preflight"));
    tPre.onclick = () => renderPreflightPanel("preflight");

    const tWord = mk("button", `pf-tab${activeTab === "word" ? " on" : ""}`, "Word／OMML 相容檢查");
    tWord.type = "button";
    tWord.setAttribute("role", "tab");
    tWord.setAttribute("aria-selected", String(activeTab === "word"));
    tWord.onclick = () => renderPreflightPanel("word");

    tabs.append(tPre, tWord);
    box.append(head, tabs, body);
  }

  function ensureButton() {
    const chkHead = document.querySelector("#chkHead");
    if (!chkHead || chkHead.querySelector("#pcPreflightBtn")) return;
    injectingBtn = true;
    try {
      const btn = mk("button", "pf-btn", "投稿前體檢");
      btn.id = "pcPreflightBtn";
      btn.type = "button";
      btn.onclick = () => renderPreflightPanel();
      chkHead.append(btn);
    } finally {
      injectingBtn = false;
    }
  }

  function init() {
    if (typeof document === "undefined") return;
    const attach = () => {
      ensureButton();
      const chkHead = document.querySelector("#chkHead");
      if (chkHead) {
        new MutationObserver(() => {
          if (!injectingBtn) ensureButton();
        }).observe(chkHead, { childList: true });
      }
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", attach);
    else attach();
  }

  init();

  return {
    runPreflight,
    open: renderPreflightPanel,
  };
})();

if (typeof window !== "undefined") window.PCPreflight = PCPreflight;
if (typeof module !== "undefined" && module.exports) module.exports = PCPreflight;
