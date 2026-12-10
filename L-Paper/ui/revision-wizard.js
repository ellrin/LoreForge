// Revision Wizard ("修稿精靈"):
// 3-step glassmorphic wizard to ingest a revision brief / Review Letter, normalize into
// structured tasks (edit/add paragraph, table, figure with 999 placeholders), preview diffs,
// and apply directly into `review.json` Track Changes + `todos.json`.
if (!window.PCRevisionWizard) window.PCRevisionWizard = (() => {
  const ACTION_LABEL = {
    edit_paragraph: "修改段落",
    edit_table: "修改表格",
    add_table: "新增表格",
    edit_figure: "修改圖表",
    add_figure: "新增圖表",
  };

  const getState = () => window.state || (typeof state !== "undefined" ? state : null);
  let curPaper = null;
  let step = 1; // 1 = input, 2 = plan review, 3 = proposals diff
  let rawText = "";
  let planItems = [];
  let selectedPlanIds = new Set();
  let proposals = [];
  let selectedPropIdx = new Set();
  let busy = false;
  let errMsg = "";
  let modalOpen = false;

  function ensureStyles() {
    if (document.getElementById("pc-revwiz-style")) return;
    const st = document.createElement("style");
    st.id = "pc-revwiz-style";
    st.textContent = `
      #pcRevWizFab {
        position: fixed; right: 158px; bottom: 44px; z-index: 900;
        display: inline-flex; align-items: center; gap: 7px;
        padding: 8px 14px; border-radius: 999px; cursor: pointer;
        font: 600 13px var(--sans, system-ui);
        color: var(--text, #e5e7eb);
        background: color-mix(in srgb, var(--panel, #161b26) 92%, transparent);
        backdrop-filter: blur(16px); -webkit-backdrop-filter: blur(16px);
        border: 1px solid var(--line-strong, rgba(255,255,255,0.16));
        border-top: 1px solid color-mix(in srgb, var(--accent, #3b82f6) 55%, rgba(255,255,255,0.22));
        box-shadow: 0 10px 28px rgba(0,0,0,0.28);
      }
      #pcRevWizFab:hover { border-color: var(--accent-text, #60a5fa); }
      #pcRevWizOverlay {
        position: fixed; inset: 0; z-index: 1250;
        background: rgba(8, 12, 20, 0.56);
        backdrop-filter: blur(6px); -webkit-backdrop-filter: blur(6px);
        display: flex; align-items: center; justify-content: center; padding: 24px;
      }
      #pcRevWizModal {
        width: min(860px, calc(100vw - 48px)); max-height: calc(100vh - 72px);
        display: flex; flex-direction: column;
        background: color-mix(in srgb, var(--panel, #161b26) 96%, transparent);
        backdrop-filter: blur(22px); -webkit-backdrop-filter: blur(22px);
        border: 1px solid var(--line-strong, rgba(255,255,255,0.16));
        border-top: 1px solid color-mix(in srgb, var(--accent, #3b82f6) 60%, rgba(255,255,255,0.26));
        border-radius: 16px; box-shadow: 0 28px 68px rgba(0,0,0,0.48);
        color: var(--text, #e5e7eb); font: 400 14px/1.55 var(--sans, system-ui);
        overflow: hidden;
      }
      .rw-head {
        display: flex; align-items: center; justify-content: space-between; gap: 12px;
        padding: 16px 20px; border-bottom: 1px solid var(--line, rgba(255,255,255,0.1));
      }
      .rw-head h2 { margin: 0; font-size: 16px; font-weight: 700; }
      .rw-steps { display: flex; gap: 8px; font-size: 12px; }
      .rw-step {
        padding: 3px 10px; border-radius: 999px;
        border: 1px solid var(--line, rgba(255,255,255,0.12));
        color: var(--muted, #94a3b8);
      }
      .rw-step.active {
        background: color-mix(in srgb, var(--accent, #3b82f6) 22%, transparent);
        border-color: var(--accent, #3b82f6);
        color: var(--accent-text, #60a5fa); font-weight: 600;
      }
      .rw-body { padding: 18px 20px; overflow-y: auto; flex: 1; display: flex; flex-direction: column; gap: 14px; }
      .rw-textarea {
        width: 100%; min-height: 240px; padding: 12px 14px; border-radius: 10px;
        background: color-mix(in srgb, var(--bg, #0f141e) 75%, transparent);
        border: 1px solid var(--line-strong, rgba(255,255,255,0.16));
        color: var(--text, #e5e7eb); font: 400 13.5px/1.6 var(--sans, system-ui);
        resize: vertical; box-sizing: border-box;
      }
      .rw-card {
        padding: 12px 14px; border-radius: 10px;
        border: 1px solid var(--line, rgba(255,255,255,0.12));
        border-left: 3px solid var(--accent, #3b82f6);
        background: color-mix(in srgb, var(--bg, #0f141e) 55%, transparent);
        display: flex; flex-direction: column; gap: 6px;
      }
      .rw-card-head { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
      .rw-badge {
        font-size: 11.5px; font-weight: 600; padding: 2px 8px; border-radius: 999px;
        background: color-mix(in srgb, var(--accent, #3b82f6) 20%, transparent);
        color: var(--accent-text, #60a5fa);
      }
      .rw-badge.warn { background: rgba(245, 158, 11, 0.18); color: #f59e0b; }
      .rw-meta { font-size: 12.5px; color: var(--muted, #94a3b8); }
      .rw-code {
        font: 400 12px/1.5 var(--mono, ui-monospace, monospace);
        padding: 10px 12px; border-radius: 8px; white-space: pre-wrap; word-break: break-word;
        background: color-mix(in srgb, var(--bg, #0f141e) 85%, transparent);
        border: 1px solid var(--line, rgba(255,255,255,0.1)); max-height: 220px; overflow-y: auto;
      }
      .rw-foot {
        display: flex; align-items: center; justify-content: space-between; gap: 10px;
        padding: 14px 20px; border-top: 1px solid var(--line, rgba(255,255,255,0.1));
      }
      .rw-btn {
        padding: 7px 14px; border-radius: 8px; cursor: pointer; font: 600 13px var(--sans, system-ui);
        border: 1px solid var(--line-strong, rgba(255,255,255,0.16));
        background: transparent; color: var(--text, #e5e7eb);
      }
      .rw-btn.primary {
        background: var(--accent, #3b82f6); border-color: var(--accent, #3b82f6); color: #fff;
      }
      .rw-btn:disabled { opacity: 0.5; cursor: not-allowed; }
      .rw-err {
        padding: 10px 12px; border-radius: 8px; font-size: 13px;
        background: rgba(239, 68, 68, 0.14); border: 1px solid rgba(239, 68, 68, 0.35); color: #f87171;
      }
    `;
    document.head.appendChild(st);
  }

  function esc(s) {
    return String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  }

  function ensureFab() {
    ensureStyles();
    let fab = document.getElementById("pcRevWizFab");
    if (!fab) {
      fab = document.createElement("button");
      fab.id = "pcRevWizFab";
      fab.type = "button";
      fab.title = "匯入修稿清單或 Review Letter，自動拆解並產生追蹤修訂建議";
      fab.innerHTML = `<span>✦ 修稿精靈</span>`;
      fab.addEventListener("click", openModal);
      document.body.appendChild(fab);
    }
    const st = getState();
    const paperName = st?.paper?.name || null;
    curPaper = paperName;
    fab.style.display = paperName ? "inline-flex" : "none";
  }

  function openModal() {
    const st = getState();
    curPaper = st?.paper?.name || curPaper;
    if (!curPaper) return;
    modalOpen = true;
    errMsg = "";
    renderModal();
  }

  function closeModal() {
    modalOpen = false;
    document.getElementById("pcRevWizOverlay")?.remove();
  }

  async function postJson(url, body) {
    const res = await fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    const js = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(js.error || `HTTP ${res.status}`);
    return js;
  }

  async function runPlan() {
    if (!rawText.trim()) {
      errMsg = "請先貼上修稿清單或匯入 .md / .txt 檔案。";
      renderModal();
      return;
    }
    busy = true; errMsg = ""; renderModal();
    try {
      const out = await postJson(`/api/papers/${encodeURIComponent(curPaper)}/revision/plan`, { text: rawText });
      planItems = out.items || [];
      selectedPlanIds = new Set(planItems.map((x) => x.id));
      step = 2;
    } catch (e) {
      errMsg = e.message;
    } finally {
      busy = false; renderModal();
    }
  }

  async function runPropose() {
    const chosen = planItems.filter((x) => selectedPlanIds.has(x.id));
    if (!chosen.length) {
      errMsg = "請至少勾選一項修稿任務。";
      renderModal();
      return;
    }
    busy = true; errMsg = ""; renderModal();
    try {
      const out = await postJson(`/api/papers/${encodeURIComponent(curPaper)}/revision/propose`, { items: chosen });
      proposals = out.proposals || [];
      selectedPropIdx = new Set(proposals.map((_, i) => i));
      step = 3;
    } catch (e) {
      errMsg = e.message;
    } finally {
      busy = false; renderModal();
    }
  }

  async function runApply() {
    const chosen = proposals.filter((_, i) => selectedPropIdx.has(i));
    if (!chosen.length) {
      errMsg = "請至少勾選一筆要套用的修正建議。";
      renderModal();
      return;
    }
    busy = true; errMsg = ""; renderModal();
    try {
      const out = await postJson(`/api/papers/${encodeURIComponent(curPaper)}/revision/apply`, { proposals: chosen });
      closeModal();
      if (window.LoreShell?.toast) {
        window.LoreShell.toast(`已套用 ${out.applied} 筆追蹤修訂（新增 ${out.new_todos} 筆 999 待辦）`, { ms: 5000 });
      }
      if (typeof window.openPaper === "function") await window.openPaper(curPaper);
      if (window.PCTodos?.refresh) window.PCTodos.refresh();
    } catch (e) {
      errMsg = e.message;
      busy = false; renderModal();
    }
  }

  function renderModal() {
    if (!modalOpen) return;
    let ov = document.getElementById("pcRevWizOverlay");
    if (!ov) {
      ov = document.createElement("div");
      ov.id = "pcRevWizOverlay";
      ov.addEventListener("click", (e) => { if (e.target === ov && !busy) closeModal(); });
      document.body.appendChild(ov);
    }

    let bodyHtml = "";
    if (errMsg) bodyHtml += `<div class="rw-err">${esc(errMsg)}</div>`;

    if (step === 1) {
      bodyHtml += `
        <div style="display:flex;align-items:center;justify-content:space-between;gap:10px;">
          <span class="rw-meta">貼上修稿指示、實驗討論清單或期刊 Review Letter（缺數據的部分將自動以 <code>999</code> 標記並加入待辦清單）。</span>
          <label class="rw-btn" style="white-space:nowrap;">匯入 .md / .txt<input id="rwFileIn" type="file" accept=".md,.txt,.markdown" hidden></label>
        </div>
        <textarea id="rwInput" class="rw-textarea" placeholder="貼上你的修稿清單或審稿意見…">${esc(rawText)}</textarea>
      `;
    } else if (step === 2) {
      bodyHtml += `<div class="rw-meta">已拆解成 ${planItems.length} 項結構化修稿任務，勾選要產生修正建議的項目：</div>`;
      for (const it of planItems) {
        const checked = selectedPlanIds.has(it.id) ? "checked" : "";
        bodyHtml += `
          <label class="rw-card" style="cursor:pointer;">
            <div class="rw-card-head">
              <input type="checkbox" class="rw-plan-chk" data-id="${esc(it.id)}" ${checked}>
              <span class="rw-badge">${esc(ACTION_LABEL[it.action] || it.action)}</span>
              ${it.needs_999 ? `<span class="rw-badge warn">含 999 待補</span>` : ""}
              <strong>${esc(it.title)}</strong>
              <span class="rw-meta">${esc(it.target_section)} ${it.target_label ? `· ${esc(it.target_label)}` : ""}</span>
            </div>
            <div class="rw-meta"><b>1. 關聯：</b>${esc(it.why_key_value)}</div>
            <div class="rw-meta"><b>2. 現況：</b>${esc(it.current_state)}</div>
            <div class="rw-meta"><b>3. 待補：</b>${esc(it.missing_999)}</div>
            <div class="rw-meta"><b>4. 規格：</b>${esc(it.spec)}</div>
          </label>
        `;
      }
    } else {
      bodyHtml += `<div class="rw-meta">已產生 ${proposals.length} 筆 LaTeX 修正建議（套用後會進入追蹤修訂，可隨時在內文逐條接受或還原）：</div>`;
      proposals.forEach((p, i) => {
        const checked = selectedPropIdx.has(i) ? "checked" : "";
        bodyHtml += `
          <label class="rw-card" style="cursor:pointer;">
            <div class="rw-card-head">
              <input type="checkbox" class="rw-prop-chk" data-idx="${i}" ${checked}>
              <span class="rw-badge">${p.op === "insert_after" ? "新增區塊" : "修改區塊"}</span>
              ${p.has_999 ? `<span class="rw-badge warn">含 999</span>` : ""}
              <strong>${esc(p.title)}</strong>
              <span class="rw-meta">${esc(p.section_title)} · 第 ${p.paragraph_index + 1} 段</span>
            </div>
            ${p.reason ? `<div class="rw-meta">${esc(p.reason)}</div>` : ""}
            <pre class="rw-code">${esc(p.after)}</pre>
          </label>
        `;
      });
    }

    const leftBtn = step === 1
      ? `<button class="rw-btn" id="rwCancel" ${busy ? "disabled" : ""}>關閉</button>`
      : `<button class="rw-btn" id="rwBack" ${busy ? "disabled" : ""}>上一步</button>`;
    const rightBtn = step === 1
      ? `<button class="rw-btn primary" id="rwNext" ${busy ? "disabled" : ""}>${busy ? "解析中…" : "拆解修稿任務 →"}</button>`
      : step === 2
        ? `<button class="rw-btn primary" id="rwNext" ${busy ? "disabled" : ""}>${busy ? "產生建議中…" : "產生 LaTeX 修正建議 →"}</button>`
        : `<button class="rw-btn primary" id="rwNext" ${busy ? "disabled" : ""}>${busy ? "套用中…" : `送入追蹤修訂（${selectedPropIdx.size} 筆）`}</button>`;

    ov.innerHTML = `
      <div id="pcRevWizModal" role="dialog" aria-modal="true" aria-label="修稿精靈">
        <div class="rw-head">
          <h2>✦ 修稿精靈</h2>
          <div class="rw-steps">
            <span class="rw-step ${step === 1 ? "active" : ""}">1. 匯入指示</span>
            <span class="rw-step ${step === 2 ? "active" : ""}">2. 確認分派</span>
            <span class="rw-step ${step === 3 ? "active" : ""}">3. 套用追蹤修訂</span>
          </div>
          <button class="rw-btn" id="rwCloseX" ${busy ? "disabled" : ""}>✕</button>
        </div>
        <div class="rw-body">${bodyHtml}</div>
        <div class="rw-foot">${leftBtn}${rightBtn}</div>
      </div>
    `;

    ov.querySelector("#rwCloseX")?.addEventListener("click", closeModal);
    ov.querySelector("#rwCancel")?.addEventListener("click", closeModal);
    ov.querySelector("#rwBack")?.addEventListener("click", () => { step = Math.max(1, step - 1); errMsg = ""; renderModal(); });
    ov.querySelector("#rwInput")?.addEventListener("input", (e) => { rawText = e.target.value; });
    ov.querySelector("#rwFileIn")?.addEventListener("change", async (e) => {
      const f = e.target.files?.[0];
      if (!f) return;
      rawText = await f.text();
      renderModal();
    });
    ov.querySelectorAll(".rw-plan-chk").forEach((el) => {
      el.addEventListener("change", () => {
        const id = el.dataset.id;
        if (el.checked) selectedPlanIds.add(id); else selectedPlanIds.delete(id);
      });
    });
    ov.querySelectorAll(".rw-prop-chk").forEach((el) => {
      el.addEventListener("change", () => {
        const idx = Number(el.dataset.idx);
        if (el.checked) selectedPropIdx.add(idx); else selectedPropIdx.delete(idx);
        renderModal();
      });
    });
    ov.querySelector("#rwNext")?.addEventListener("click", () => {
      if (step === 1) runPlan();
      else if (step === 2) runPropose();
      else runApply();
    });
  }

  // Keep FAB visibility synced with active paper.
  setInterval(ensureFab, 900);
  document.addEventListener("DOMContentLoaded", ensureFab);

  return { open: openModal, close: closeModal };
})();
