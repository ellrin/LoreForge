// L-Paper Wave 3 (#9):
// LaTeX Version Snapshots & Visual Diff (版本快照與視覺化差異比對).

const PCDiffView = (() => {
  // ── Pure Diff Engine ──

  /** Tokenize into CJK chars, LaTeX commands, Latin words, whitespace, or punctuation. */
  function tokenize(str) {
    const s = String(str ?? "");
    if (!s) return [];
    const tokens = [];
    const re = /\\[a-zA-Z@]+|\s+|[\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff]|[A-Za-z0-9_]+|./g;
    let m;
    while ((m = re.exec(s))) tokens.push(m[0]);
    return tokens;
  }

  function mergeChunks(chunks) {
    const out = [];
    for (const c of chunks) {
      if (!c.text) continue;
      const last = out[out.length - 1];
      if (last && last.kind === c.kind) last.text += c.text;
      else out.push({ kind: c.kind, text: c.text });
    }
    return out;
  }

  function lcsDiffTokens(a, b) {
    const n = a.length;
    const m = b.length;
    // Trim common prefix & suffix to keep DP matrix small
    let pre = 0;
    while (pre < n && pre < m && a[pre] === b[pre]) pre++;
    let suf = 0;
    while (suf < n - pre && suf < m - pre && a[n - 1 - suf] === b[m - 1 - suf]) suf++;

    const midA = a.slice(pre, n - suf);
    const midB = b.slice(pre, m - suf);
    const na = midA.length;
    const nb = midB.length;

    const chunks = [];
    if (pre > 0) chunks.push({ kind: "same", text: a.slice(0, pre).join("") });

    if (na === 0 && nb === 0) {
      // identical
    } else if (na === 0) {
      chunks.push({ kind: "add", text: midB.join("") });
    } else if (nb === 0) {
      chunks.push({ kind: "del", text: midA.join("") });
    } else if (na * nb > 1_200_000) {
      // Guardrail for huge blocks: clean del/add fallback
      chunks.push({ kind: "del", text: midA.join("") });
      chunks.push({ kind: "add", text: midB.join("") });
    } else {
      const cols = nb + 1;
      const dp = new Uint32Array((na + 1) * cols);
      for (let i = na - 1; i >= 0; i--) {
        const row = i * cols;
        const nextRow = (i + 1) * cols;
        for (let j = nb - 1; j >= 0; j--) {
          if (midA[i] === midB[j]) {
            dp[row + j] = dp[nextRow + j + 1] + 1;
          } else {
            const down = dp[nextRow + j];
            const right = dp[row + j + 1];
            dp[row + j] = down >= right ? down : right;
          }
        }
      }
      let i = 0;
      let j = 0;
      while (i < na && j < nb) {
        if (midA[i] === midB[j]) {
          chunks.push({ kind: "same", text: midA[i] });
          i++;
          j++;
        } else if (dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)]) {
          chunks.push({ kind: "del", text: midA[i] });
          i++;
        } else {
          chunks.push({ kind: "add", text: midB[j] });
          j++;
        }
      }
      while (i < na) chunks.push({ kind: "del", text: midA[i++] });
      while (j < nb) chunks.push({ kind: "add", text: midB[j++] });
    }

    if (suf > 0) chunks.push({ kind: "same", text: a.slice(n - suf).join("") });
    return mergeChunks(chunks);
  }

  /**
   * Pure word/line diff engine.
   * Returns `[{ kind: "same" | "del" | "add", text }]`.
   */
  function diffText(oldStr, newStr) {
    const a = String(oldStr ?? "");
    const b = String(newStr ?? "");
    if (a === b) return a ? [{ kind: "same", text: a }] : [];
    if (!a) return [{ kind: "add", text: b }];
    if (!b) return [{ kind: "del", text: a }];
    const tokA = tokenize(a);
    const tokB = tokenize(b);
    if (tokA.length * tokB.length > 1_200_000) {
      // Line-level fallback for very large paragraphs
      const linesA = a.split(/(?<=\n)/);
      const linesB = b.split(/(?<=\n)/);
      return lcsDiffTokens(linesA, linesB);
    }
    return lcsDiffTokens(tokA, tokB);
  }

  /**
   * Align snapshot sections with current sections and compute per-paragraph diffs.
   */
  function computeSectionDiffs(oldSections, newSections) {
    const oldList = Array.isArray(oldSections) ? oldSections : [];
    const curList = Array.isArray(newSections) ? newSections : [];
    const oldByFile = new Map();
    oldList.forEach((s) => {
      if (s?.file) oldByFile.set(s.file, s);
    });

    let totalChanged = 0;
    const sectionsOut = curList.map((curSec, si) => {
      const oldSec = (curSec?.file && oldByFile.get(curSec.file)) || oldList[si] || { paragraphs: [] };
      const curParas = curSec?.paragraphs ?? [];
      const oldParas = oldSec?.paragraphs ?? [];
      const count = Math.max(curParas.length, oldParas.length);
      const paragraphs = [];
      let changedCount = 0;

      for (let pi = 0; pi < count; pi++) {
        const oldText = pi < oldParas.length ? String(oldParas[pi] ?? "") : null;
        const newText = pi < curParas.length ? String(curParas[pi] ?? "") : null;
        const changed = (oldText ?? "") !== (newText ?? "");
        if (changed) {
          changedCount++;
          totalChanged++;
        }
        paragraphs.push({
          pi,
          changed,
          oldText,
          newText,
          chunks: diffText(oldText ?? "", newText ?? ""),
        });
      }

      return {
        si,
        file: curSec?.file || "",
        title: curSec?.title || curSec?.file || `第 ${si + 1} 節`,
        changedCount,
        paragraphs,
      };
    });

    return { sections: sectionsOut, totalChanged };
  }

  // ── Browser UI Integration ──

  let dialog = null;
  let snapshotsList = [];
  let selectedId = "";
  let activeSnapshot = null;
  let onlyChanged = true;

  const mk = (tag, cls, text) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  };

  function getSections() {
    return typeof sections === "function" ? sections() : (window.state?.paper?.sections ?? []);
  }

  function paperBase() {
    const name = window.state?.paper?.name;
    return name ? `/api/papers/${encodeURIComponent(name)}` : null;
  }

  function formatTime(iso) {
    if (!iso) return "";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return iso;
    const pad = (n) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }

  async function fetchSnapshots() {
    const base = paperBase();
    if (!base) return [];
    const r = await fetch(`${base}/snapshots`);
    if (!r.ok) throw new Error((await r.text()) || `HTTP ${r.status}`);
    return r.json();
  }

  async function fetchSnapshotData(id) {
    const base = paperBase();
    if (!base || !id) return null;
    const r = await fetch(`${base}/snapshots/${encodeURIComponent(id)}`);
    if (!r.ok) throw new Error((await r.text()) || `HTTP ${r.status}`);
    return r.json();
  }

  async function createSnapshot(label) {
    const base = paperBase();
    if (!base) throw new Error("尚未開啟論文");
    const r = await fetch(`${base}/snapshots`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ label: String(label ?? "").trim() }),
    });
    if (!r.ok) throw new Error((await r.text()) || `HTTP ${r.status}`);
    return r.json();
  }

  async function restoreParagraph(si, pi, oldText) {
    const secs = getSections();
    const sec = secs[si];
    if (!sec) return;
    if (oldText === null) {
      // Paragraph did not exist in snapshot -> remove it
      if (pi < sec.paragraphs.length) sec.paragraphs.splice(pi, 1);
    } else if (pi < sec.paragraphs.length) {
      sec.paragraphs[pi] = oldText;
    } else {
      sec.paragraphs.push(oldText);
    }
    try {
      if (typeof saveSection === "function") await saveSection(si);
      if (typeof refreshSection === "function") refreshSection(si);
      if (typeof refreshGit === "function") refreshGit();
      window.PCInspector?.refreshBudgetHud?.();
      window.LoreShell?.toast?.("已還原該段落至快照版本");
    } catch (e) {
      window.LoreShell?.toast?.(`還原儲存失敗：${e.message}`, { err: true });
    }
    renderDiffBody();
  }

  function renderDiffBody() {
    if (!dialog) return;
    const body = dialog.querySelector("#pcDiffBody");
    const summaryEl = dialog.querySelector("#pcDiffSummary");
    if (!body) return;
    body.replaceChildren();

    if (!snapshotsList.length) {
      if (summaryEl) summaryEl.textContent = "尚無快照";
      body.append(mk("div", "diff-empty", "這篇論文還沒有版本快照。點上方「建立快照」儲存目前狀態，即可隨時比對與還原。"));
      return;
    }

    if (!activeSnapshot) {
      if (summaryEl) summaryEl.textContent = "載入中…";
      body.append(mk("div", "diff-empty", "正在讀取快照內容…"));
      return;
    }

    const diff = computeSectionDiffs(activeSnapshot.sections, getSections());
    if (summaryEl) {
      summaryEl.textContent = diff.totalChanged === 0
        ? "與目前版本完全一致"
        : `共 ${diff.totalChanged} 段有變動`;
      summaryEl.className = `diff-summary ${diff.totalChanged === 0 ? "ok" : "warn"}`;
    }

    if (onlyChanged && diff.totalChanged === 0) {
      body.append(mk("div", "diff-empty ok", "與所選快照相比，所有章節段落皆無差異。"));
      return;
    }

    diff.sections.forEach((sec) => {
      const visibleParas = onlyChanged ? sec.paragraphs.filter((p) => p.changed) : sec.paragraphs;
      if (!visibleParas.length) return;

      const secBox = mk("section", "diff-sec");
      const sh = mk("div", "diff-sec-head");
      sh.append(
        mk("span", "diff-sec-title", sec.title),
        mk("span", `diff-sec-badge${sec.changedCount ? " warn" : ""}`, sec.changedCount ? `${sec.changedCount} 段變動` : "無變動"),
      );
      secBox.append(sh);

      visibleParas.forEach((p) => {
        const card = mk("div", `diff-para${p.changed ? " changed" : ""}`);
        const ph = mk("div", "diff-para-head");
        ph.append(mk("span", "diff-para-loc", `第 ${p.pi + 1} 段`));

        if (p.changed) {
          const restoreBtn = mk("button", "ghost small diff-restore-btn", p.oldText === null ? "移除新增段落" : "還原此段");
          restoreBtn.type = "button";
          restoreBtn.onclick = () => restoreParagraph(sec.si, p.pi, p.oldText);
          ph.append(restoreBtn);
        }

        const content = mk("div", "diff-para-body");
        if (!p.changed) {
          content.textContent = p.newText ?? "";
        } else {
          p.chunks.forEach((c) => {
            if (c.kind === "same") {
              content.append(document.createTextNode(c.text));
            } else {
              const span = mk("span", c.kind === "add" ? "diff-add" : "diff-del", c.text);
              content.append(span);
            }
          });
        }
        card.append(ph, content);
        secBox.append(card);
      });

      body.append(secBox);
    });
  }

  async function selectSnapshot(id) {
    selectedId = id;
    activeSnapshot = null;
    renderDiffBody();
    if (!id) return;
    try {
      activeSnapshot = await fetchSnapshotData(id);
    } catch (e) {
      const body = dialog?.querySelector("#pcDiffBody");
      if (body) {
        body.replaceChildren(mk("div", "diff-empty err", `讀取快照失敗：${e.message}`));
      }
      return;
    }
    renderDiffBody();
  }

  function populateSelect() {
    const sel = dialog?.querySelector("#pcDiffSelect");
    if (!sel) return;
    sel.replaceChildren();
    if (!snapshotsList.length) {
      const opt = mk("option", "", "（尚未建立快照）");
      opt.value = "";
      sel.append(opt);
      sel.disabled = true;
      return;
    }
    sel.disabled = false;
    snapshotsList.forEach((s) => {
      const time = formatTime(s.created_at);
      const label = time ? `${s.label} — ${time}（${s.sections_count} 節）` : `${s.label}（${s.sections_count} 節）`;
      const opt = mk("option", "", label);
      opt.value = s.id;
      if (s.id === selectedId) opt.selected = true;
      sel.append(opt);
    });
  }

  async function openDialog() {
    if (!window.state?.paper) {
      window.LoreShell?.toast?.("先開啟一篇論文");
      return;
    }
    if (!dialog) {
      dialog = mk("dialog", "pc-wave3-dlg");
      dialog.id = "pcDiffDialog";
      dialog.setAttribute("aria-label", "版本快照與差異比對");
      document.body.append(dialog);
      dialog.addEventListener("click", (e) => {
        if (e.target === dialog) dialog.close();
      });
    }
    dialog.replaceChildren();

    const wrap = mk("div", "diff-dlg");
    const head = mk("div", "diff-head");
    head.append(
      mk("h2", "", "版本快照與差異比對"),
      mk("span", "diff-summary", ""),
    );
    head.lastChild.id = "pcDiffSummary";
    const closeBtn = mk("button", "pf-close", "✕");
    closeBtn.type = "button";
    closeBtn.setAttribute("aria-label", "關閉");
    closeBtn.onclick = () => dialog.close();
    head.append(closeBtn);

    const toolbar = mk("div", "diff-toolbar");
    const labelIn = mk("input", "diff-label-in");
    labelIn.type = "text";
    labelIn.placeholder = "快照備註（選填，例如：投稿前初稿）";

    const snapBtn = mk("button", "primary small", "建立快照");
    snapBtn.type = "button";
    snapBtn.onclick = async () => {
      snapBtn.disabled = true;
      try {
        const created = await createSnapshot(labelIn.value);
        labelIn.value = "";
        snapshotsList = await fetchSnapshots();
        selectedId = created.id;
        populateSelect();
        await selectSnapshot(created.id);
        window.LoreShell?.toast?.(`已建立快照「${created.label}」`);
      } catch (e) {
        window.LoreShell?.toast?.(`建立快照失敗：${e.message}`, { err: true });
      } finally {
        snapBtn.disabled = false;
      }
    };

    const sel = mk("select", "diff-select");
    sel.id = "pcDiffSelect";
    sel.setAttribute("aria-label", "選擇比較快照");
    sel.onchange = () => selectSnapshot(sel.value);

    const chkWrap = mk("label", "diff-toggle");
    const chk = mk("input");
    chk.type = "checkbox";
    chk.checked = onlyChanged;
    chk.onchange = () => {
      onlyChanged = chk.checked;
      renderDiffBody();
    };
    chkWrap.append(chk, mk("span", "", "只看有變動的段落"));

    toolbar.append(labelIn, snapBtn, sel, chkWrap);

    const body = mk("div", "diff-body");
    body.id = "pcDiffBody";

    wrap.append(head, toolbar, body);
    dialog.append(wrap);
    dialog.showModal();

    try {
      snapshotsList = await fetchSnapshots();
      if (!selectedId || !snapshotsList.some((s) => s.id === selectedId)) {
        selectedId = snapshotsList[0]?.id ?? "";
      }
      populateSelect();
      if (selectedId) await selectSnapshot(selectedId);
      else renderDiffBody();
    } catch (e) {
      body.replaceChildren(mk("div", "diff-empty err", `無法取得快照列表：${e.message}`));
    }
  }

  function mountWritebarButton() {
    const bar = document.querySelector("#writebar");
    if (!bar || bar.querySelector("#wbDiffView")) return;
    const grp = mk("div", "grp");
    const btn = mk("button", "wb-csv-btn wb-wave3-btn", "版本比對");
    btn.id = "wbDiffView";
    btn.type = "button";
    btn.title = "建立版本快照並以視覺化差異比對與還原段落";
    btn.onmousedown = (e) => e.preventDefault();
    btn.onclick = () => openDialog();
    grp.append(btn);
    const vaultSlot = bar.querySelector("#paperVaultChip");
    if (vaultSlot) vaultSlot.before(grp);
    else bar.append(grp);
  }

  function init() {
    if (typeof document === "undefined") return;
    const start = () => {
      mountWritebarButton();
      const wb = document.querySelector("#writebar");
      if (wb) {
        new MutationObserver(() => mountWritebarButton()).observe(wb, { childList: true });
      }
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
    else start();
  }

  init();

  return {
    diffText,
    computeSectionDiffs,
    open: openDialog,
  };
})();

if (typeof window !== "undefined") window.PCDiffView = PCDiffView;
if (typeof module !== "undefined" && module.exports) module.exports = PCDiffView;
