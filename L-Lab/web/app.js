// L-Lab: LoreForge-native spatial experiment workbench & compute telemetry.
// Uses shared LoreShell (/shell.js), /base.css, /theme.css, /icons.js.
"use strict";

(() => {
  const api = window.LabApi;
  const $ = (s, r = document) => r.querySelector(s);

  const state = {
    view: "overview", // lobby | overview | workbench | experiments | datasets
    railCollapsed: false,
    userRailOverride: null,
    overview: null,
    activeStudyId: null,
    activeHostId: "gpu-01",
    activeExpId: "E3",
    studyDetail: null,
    datasetsData: null,
    editingNotes: false,
    // Workbench
    leftTab: "files", // files | git | data
    files: [],
    openFilePath: null,
    openFileContent: "",
    fileDirty: false,
    gitStatus: null,
    terminals: [],
    activeTermId: null,
    showTerminal: true,
    showAi: false, // collapsed by default for spacious code canvas; toggle via [✦ AI]
    aiKind: "claude",
    aiMode: "review", // readonly | review | auto_edit
    aiCtxPlan: true,
    aiCtxData: true,
    aiCtxDelta: true,
    aiHistory: [],
    aiBusy: false,
    aiSampleDismissed: false,
    // Experiments
    planOpen: true,
    recordTab: "timeline", // timeline | notes
    inspectExpId: null,
    // Gear 連線 tab sub-step (hosts | github | agents)
    connStep: "hosts",
    sshKeys: [],
    sshConfigHosts: [],
    githubStatus: null,
    githubRepos: [],
    agentsHostId: "gpu-01",
    agents: [],
    diagnostics: {},
    expandedDiagHost: null,
    // L-Echo live focus modal state
    focusNewStudy: false,
    onEchoTurnHook: null,
  };

  let shell = null;

  // ── Utilities & Purpose-Built Non-Colliding Icons ───────────────────────
  const esc = (s) =>
    String(s ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");

  const CUSTOM_SVG = {
    laptop: `<svg class="i" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M2 20h20"/></svg>`,
    shield: `<svg class="i" viewBox="0 0 24 24"><path d="M12 3l7 3v5c0 4.5-3 8.2-7 10-4-1.8-7-5.5-7-10V6l7-3z"/><path d="M9.5 12l1.8 1.8 3.4-3.6"/></svg>`,
    branch: `<svg class="i" viewBox="0 0 24 24"><circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="8" r="2.5"/><circle cx="6" cy="18" r="2.5"/><path d="M6 8.5v7M18 10.5c0 3-2 4.5-6 4.5H6"/></svg>`,
    syncArrows: `<svg class="i" viewBox="0 0 24 24"><path d="M4 9h14l-3.5-3.5M20 15H6l3.5 3.5"/></svg>`,
    term: `<svg class="i" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 9l3 3-3 3M13 15h4"/></svg>`,
    arrowLeft: `<svg class="i" viewBox="0 0 24 24"><path d="M19 12H5M11 6l-6 6 6 6"/></svg>`,
    arrowRight: `<svg class="i" viewBox="0 0 24 24"><path d="M5 12h14M13 6l6 6-6 6"/></svg>`,
    flask: `<svg class="i" viewBox="0 0 24 24"><path d="M9 3h6M10 3v5.5L5.8 17a2 2 0 0 0 1.8 3h8.8a2 2 0 0 0 1.8-3L14 8.5V3"/><path d="M8.5 14h7"/></svg>`,
    more: `<svg class="i" viewBox="0 0 24 24"><circle cx="5" cy="12" r="1.6" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.6" fill="currentColor" stroke="none"/><circle cx="19" cy="12" r="1.6" fill="currentColor" stroke="none"/></svg>`,
    home: `<svg class="i" viewBox="0 0 24 24"><path d="M3 10.5L12 3l9 7.5"/><path d="M5 9.5V20h5v-6h4v6h5V9.5"/></svg>`,
    users: `<svg class="i" viewBox="0 0 24 24"><circle cx="9" cy="8.5" r="3"/><path d="M3.5 19c.6-3 2.7-4.5 5.5-4.5s4.9 1.5 5.5 4.5"/><circle cx="16.5" cy="9.5" r="2.3"/><path d="M16.5 14.5c2 0 3.5 1.1 4 3.5"/></svg>`,
    external: `<svg class="i" viewBox="0 0 24 24"><path d="M14 5h5v5M19 5l-9 9M18 13v5a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/></svg>`,
    chevronRight: `<svg class="i" viewBox="0 0 24 24"><path d="M9 6l6 6-6 6"/></svg>`,
    close: `<svg class="i" viewBox="0 0 24 24"><path d="M6 6l12 12M18 6l-12 12"/></svg>`,
  };

  function ic(name) {
    if (CUSTOM_SVG[name]) return CUSTOM_SVG[name];
    if (typeof icon === "function") {
      try {
        return icon(name).outerHTML;
      } catch {}
    }
    return "";
  }

  function hostIcon(kind) {
    if (kind === "local_mac") return ic("laptop");
    if (kind === "nas") return ic("database");
    return ic("layers");
  }

  function fmtBytes(b) {
    if (b == null) return "—";
    if (b >= 1e12) return `${(b / 1e12).toFixed(1)} TB`;
    if (b >= 1e9) return `${(b / 1e9).toFixed(1)} GB`;
    if (b >= 1e6) return `${(b / 1e6).toFixed(0)} MB`;
    return `${(b / 1e3).toFixed(0)} KB`;
  }

  function fmtDiskFree(m, compact = false) {
    if (!m || m.disk_total_gb == null || m.disk_used_gb == null) return "";
    const free = Math.max(0, m.disk_total_gb - m.disk_used_gb);
    if (free >= 1000) return `${(free / 1000).toFixed(1)}${compact ? "T" : " TB"}`;
    return `${free.toFixed(0)}${compact ? "G" : " GB"}`;
  }

  function fmtDiskPair(m) {
    if (!m || m.disk_total_gb == null || m.disk_used_gb == null) return "—";
    if (m.disk_total_gb >= 1000) {
      return `${(m.disk_used_gb / 1000).toFixed(1)} / ${(m.disk_total_gb / 1000).toFixed(0)} TB`;
    }
    return `${m.disk_used_gb.toFixed(0)} / ${m.disk_total_gb.toFixed(0)} GB`;
  }

  function toast(msg, err = false) {
    if (window.LoreShell?.toast) LoreShell.toast(msg, { err });
  }

  // ── Ambient Optical Telemetry Backdrop (L-Chron / L-Shelf DNA) ──────────
  function parseCol(str) {
    const cv = document.createElement("canvas");
    cv.width = cv.height = 1;
    const x = cv.getContext("2d");
    x.fillStyle = str || "#888";
    x.fillRect(0, 0, 1, 1);
    return x.getImageData(0, 0, 1, 1).data;
  }
  const rgba = (d, a) => `rgba(${d[0]},${d[1]},${d[2]},${a})`;

  function paintAmb() {
    const cv = $("#amb");
    if (!cv) return;
    const W = innerWidth, H = innerHeight;
    const scale = Math.min(2, devicePixelRatio || 1) * 0.5;
    cv.width = Math.max(1, Math.round(W * scale));
    cv.height = Math.max(1, Math.round(H * scale));
    const c = cv.getContext("2d");
    c.setTransform(scale, 0, 0, scale, 0, 0);
    c.clearRect(0, 0, W, H);
    const st = getComputedStyle(document.documentElement);
    const light = document.documentElement.dataset.mode === "light";
    const a1 = parseCol(st.getPropertyValue("--accent").trim());
    const a2 = parseCol(st.getPropertyValue("--accent-2").trim());
    const wire = parseCol(st.getPropertyValue("--line-strong").trim());
    const surf = parseCol(st.getPropertyValue("--surface").trim());
    const cx = W * 0.56, cy = H * 0.34, R = Math.min(W, H) * 0.34;
    const k = light ? 0.55 : 1;

    let g = c.createRadialGradient(cx, cy, 0, cx, cy, Math.max(W, H) * 0.68);
    g.addColorStop(0, rgba(surf, 0.32 * k));
    g.addColorStop(1, rgba(surf, 0));
    c.fillStyle = g;
    c.fillRect(0, 0, W, H);

    g = c.createRadialGradient(cx, cy, R * 0.55, cx, cy, R * 1.45);
    g.addColorStop(0, rgba(a2, 0));
    g.addColorStop(0.42, rgba(a2, 0.08 * k));
    g.addColorStop(1, rgba(a2, 0));
    c.fillStyle = g;
    c.fillRect(0, 0, W, H);

    g = c.createRadialGradient(W * 0.88, H * 0.84, 0, W * 0.88, H * 0.84, Math.min(W, H) * 0.44);
    g.addColorStop(0, rgba(a1, 0.055 * k));
    g.addColorStop(1, rgba(a1, 0));
    c.fillStyle = g;
    c.fillRect(0, 0, W, H);

    c.lineWidth = 1;
    for (let i = 0; i < 32; i++) {
      const ang = (i / 32) * Math.PI * 2 + 0.09;
      const r0 = R * (1.25 + (0.28 * ((i * 7) % 5)) / 4), r1 = Math.max(W, H);
      const ray = c.createLinearGradient(
        cx + Math.cos(ang) * r0, cy + Math.sin(ang) * r0,
        cx + Math.cos(ang) * r1, cy + Math.sin(ang) * r1,
      );
      ray.addColorStop(0, rgba(wire, 0));
      ray.addColorStop(0.28, rgba(wire, (light ? 0.2 : 0.14) * (i % 3 ? 0.55 : 1)));
      ray.addColorStop(1, rgba(wire, 0));
      c.strokeStyle = ray;
      c.beginPath();
      c.moveTo(cx + Math.cos(ang) * r0, cy + Math.sin(ang) * r0);
      c.lineTo(cx + Math.cos(ang) * r1, cy + Math.sin(ang) * r1);
      c.stroke();
    }

    c.strokeStyle = rgba(a2, light ? 0.14 : 0.12);
    c.setLineDash([4, 8]);
    c.beginPath();
    c.arc(cx, cy, R * 1.12, 0, Math.PI * 2);
    c.stroke();
    c.setLineDash([]);
  }

  // ── Shared LoreShell Mounting (48px, L/LAB, SINGLE 連線 tab in Gear!) ──
  function mountShell() {
    shell = LoreShell.mount({
      app: "lb",
      brand: "L/LAB",
      host: "#top",
      home: () => {
        state.view = "lobby";
        state.editingNotes = false;
        renderAll();
      },
      drawers: { left: "#rail", leftLabel: "研究", leftIcon: "panelLeft" },
      save: () => { if (state.view === "workbench" && state.fileDirty) saveCurrentFile(); },
      settingsTabs: [{ id: "connect", label: "連線", build: buildConnectTab }],
      keys: [
        { label: "切換總覽", keys: "1" },
        { label: "切換工作台", keys: "2" },
        { label: "切換實驗", keys: "3" },
        { label: "切換資料", keys: "4" },
      ],
    });
    window.LoreShell?.focus?.({
      doc: () => {
        if (state.focusNewStudy) {
          return { doc: "new-study", title: "建立新研究", state: { mode: "new_study" } };
        }
        const st = state.studyDetail?.bundle?.study;
        if (!st) return { doc: "new-study", title: "研究室", state: { view: state.view } };
        return { doc: st.id, title: st.name, state: { view: state.view, host: state.activeHostId } };
      },
      onTurn: async () => {
        if (typeof state.onEchoTurnHook === "function") {
          await state.onEchoTurnHook();
        } else if (state.activeStudyId) {
          await loadAll();
        }
      },
      area: () => ({ clear: $("#main"), room: null }),
    });
  }

  function openConnectStep(step = "hosts") {
    state.connStep = step;
    LoreShell.settings("connect");
  }

  function renderTopSlots() {
    if (!shell || !state.overview) return;
    const ov = state.overview;
    // Match L-Chron / L-Council minimalism: keep top bar strictly clean (no global host dropdown)
    shell.slots.lead.innerHTML = "";
    if (ov.mock_mode) {
      const demo = document.createElement("button");
      demo.type = "button";
      demo.className = "demo-chip";
      demo.id = "demoChipBtn";
      demo.title = "目前為離線範例，點此查看如何切回實機";
      demo.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/></svg><span>範例模式</span>`;
      demo.onclick = showDemoDialog;
      shell.slots.lead.append(demo);
    }
  }

  function showDemoDialog() {
    LoreShell.form({
      title: "範例模式",
      build(body) {
        body.innerHTML = `
          <div class="f-row">
            <label>如何離開範例並連上真實主機</label>
            <div class="diff-box">cd L-Lab &amp;&amp; cargo run -p lb-server -- --port 7920</div>
          </div>
          <div class="f-row">
            <label>桌面 App 模式</label>
            <div class="diff-box">./scripts/install-apps.sh L-Lab</div>
          </div>`;
      },
      actions: [
        { label: "預覽連線設定", run: () => openConnectStep("hosts") },
        { label: "繼續逛範例", primary: true },
      ],
    });
  }

  // ── Data Loading ────────────────────────────────────────────────────────
  async function loadAll() {
    try {
      const ov = await api.overview();
      state.overview = ov;
      if (!ov.studies.length) {
        state.activeStudyId = null;
        state.studyDetail = null;
        state.activeExpId = "";
        if (state.view === "overview" || state.view === "experiments") state.view = "lobby";
      } else if (!state.activeStudyId || !ov.studies.some((s) => s.study.id === state.activeStudyId)) {
        state.activeStudyId = ov.studies[0].study.id;
      }
      const activeStudyMeta = ov.studies.find((s) => s.study.id === state.activeStudyId)?.study;
      if (
        activeStudyMeta?.default_host_id &&
        ov.hosts.some((h) => h.id === activeStudyMeta.default_host_id && h.kind !== "nas")
      ) {
        state.activeHostId = activeStudyMeta.default_host_id;
      } else if (!ov.hosts.some((h) => h.id === state.activeHostId && h.kind !== "nas")) {
        const pref = ov.hosts.find((h) => h.kind === "gpu_server") || ov.hosts[0];
        if (pref) state.activeHostId = pref.id;
      }
      state.agentsHostId = state.activeHostId;

      if (state.activeStudyId) {
        state.studyDetail = await api.study(state.activeStudyId);
        const exps = state.studyDetail?.bundle?.experiments || [];
        if (!exps.some((e) => e.id === state.activeExpId)) {
          const planned = exps.find((e) => e.status === "planned");
          state.activeExpId = planned ? planned.id : exps[exps.length - 1]?.id || "";
        }
      }
      state.datasetsData = await api.datasets();
      if (!ov.mock_mode) {
        const rawCfg = await api.sshConfigHosts().catch(() => []);
        state.sshConfigHosts = Array.isArray(rawCfg) ? rawCfg : [];
      }
      renderAll();
    } catch (e) {
      toast(e.message || "載入失敗", true);
    }
  }

  function activeWorkDir() {
    const studyDir = state.studyDetail?.bundle?.study?.work_dir;
    if (studyDir && studyDir.trim()) return studyDir.trim();
    const host = state.overview?.hosts?.find((h) => h.id === state.activeHostId);
    return host?.work_root || "~";
  }

  async function loadWorkbenchData() {
    const study = state.studyDetail?.bundle?.study;
    if (study && !(study.default_host_id && study.work_dir && study.work_dir.trim())) {
      state.files = [];
      state.gitStatus = null;
      state.openFilePath = null;
      state.openFileContent = "";
      return;
    }
    const h = state.activeHostId;
    if (!h) return;
    const host = state.overview?.hosts?.find((x) => x.id === h);
    const studyDir = (study?.work_dir || "").trim();
    const relPath = studyDir && studyDir !== (host?.work_root || "").trim() ? studyDir : "";
    const [files, git, terms] = await Promise.all([
      api.ideTree(h, relPath).catch(() => []),
      api.ideGitStatus(h, relPath).catch(() => null),
      api.terms().catch(() => []),
    ]);
    state.files = Array.isArray(files) ? files : [];
    state.gitStatus = git;
    state.terminals = Array.isArray(terms) ? terms : [];
    if (!state.activeTermId && terms.length) state.activeTermId = terms[0].id;
    if (!state.openFilePath && files.length) {
      // Match open file to active experiment (E3 -> e3_ext_val.yaml)
      const expKey = (state.activeExpId || "").toLowerCase();
      const matched =
        (expKey && files.find((f) => !f.is_dir && f.path.toLowerCase().includes(expKey))) ||
        files.find((f) => !f.is_dir && f.path.endsWith(".yaml")) ||
        files.find((f) => !f.is_dir);
      if (matched) await openFile(matched.path);
    }
  }

  async function openFile(path) {
    try {
      const f = await api.ideRead(state.activeHostId, path);
      state.openFilePath = f.path;
      state.openFileContent = f.content;
      state.fileDirty = false;
      renderMain();
    } catch (e) {
      toast(e.message, true);
    }
  }

  async function saveCurrentFile() {
    if (!state.openFilePath) return;
    try {
      await api.ideWrite(state.activeHostId, state.openFilePath, state.openFileContent);
      state.fileDirty = false;
      toast("已存至遠端");
      renderMain();
    } catch (e) {
      toast(e.message, true);
    }
  }

  async function switchView(view) {
    state.view = view;
    state.inspectExpId = null;
    if (state.userRailOverride === null) {
      state.railCollapsed = view === "workbench";
    }
    if (view === "workbench") await loadWorkbenchData();
    if (view === "datasets") state.datasetsData = await api.datasets();
    if (view === "experiments" && state.activeStudyId) {
      state.studyDetail = await api.study(state.activeStudyId);
    }
    renderAll();
  }

  function renderAll() {
    renderTopSlots();
    renderRail();
    renderMain();
    syncStrip();
    window.LoreResearch?.redraw?.();
  }

  // ── Left Floating Frosted Rail (Synced stats + icon badges when collapsed)
  function renderRail() {
    const el = $("#rail");
    if (!el || !state.overview) return;
    const ov = state.overview;
    el.classList.toggle("collapsed", state.railCollapsed);

    const C = 2 * Math.PI * 12;
    const studyRows = ov.studies
      .map((s) => {
        const pct = s.exp_total ? Math.round((s.exp_done / s.exp_total) * 100) : 0;
        const best = [...(s.stats?.experiments || [])].reverse().find((e) => e.vs_baseline);
        const metricName = best?.vs_baseline?.metric || "";
        const sub = best
          ? `${metricName ? `${metricName} ` : ""}${best.vs_baseline.formatted_delta}`
          : s.exp_total > 0
            ? `${s.exp_done}/${s.exp_total} 組實驗`
            : "尚未建立實驗";
        const orbTxt = s.exp_total > 0 ? `${pct}%` : "—";
        const on = state.view !== "lobby" && s.study.id === state.activeStudyId;
        return `
          <div class="study-wrap">
            <button type="button" class="study-row${on ? " on" : ""}" data-sid="${esc(s.study.id)}" title="${esc(s.study.name)}">
              <span class="porb">
                <svg viewBox="0 0 34 34">
                  <circle class="p-outer" cx="17" cy="17" r="15.5" fill="none" stroke-width="0.9"/>
                  <circle class="p-track" cx="17" cy="17" r="12" fill="none" stroke-width="2.4"/>
                  <circle class="p-val" cx="17" cy="17" r="12" fill="none" stroke-width="2.4"
                    stroke-dasharray="${C.toFixed(1)}" stroke-dashoffset="${(C * (1 - pct / 100)).toFixed(1)}"
                    transform="rotate(-90 17 17)"/>
                </svg>
                <span class="p-pct">${orbTxt}</span>
              </span>
              <span class="pinfo">
                <span class="pname">${esc(s.study.name)}</span>
                <span class="psub${best?.vs_baseline?.significant_005 ? " ok" : ""}">${esc(sub)}</span>
              </span>
            </button>
            <button type="button" class="study-del" data-del-study="${esc(s.study.id)}" data-del-name="${esc(s.study.name)}" aria-label="刪除研究" title="刪除此研究專案">${ic("trash")}</button>
          </div>`;
      })
      .join("");

    // Single clean footer entry for hosts (eliminates 3x host list duplication)
    const onlineCount = ov.metrics.filter((m) => m.online).length;
    const isLobby = state.view === "lobby" || !state.activeStudyId;

    el.innerHTML = `
      <div class="rail-top">
        <button type="button" class="rail-add" id="railAddStudy" title="建立新研究專案">＋<span class="lbl">新研究</span></button>
        <button type="button" class="rail-toggle" id="railToggle" aria-label="切換側欄" title="${state.railCollapsed ? "展開側欄" : "收合側欄"}">${ic("panelLeft")}</button>
      </div>
      <button type="button" class="rail-nav${isLobby ? " on" : ""}" id="railLobby" title="研究室大廳（所有研究與主機連線）">
        ${ic("home")}<span class="lbl">研究室</span>
      </button>
      ${studyRows || `<div class="faint lbl" style="font-size:12px;padding:10px 10px;">尚無研究</div>`}
      <div class="rail-foot">
        <button type="button" class="rail-host" id="railManageHosts" title="管理 SSH 與遠端主機（${onlineCount}/${ov.hosts.length} 在線）">
          <i class="hdot${onlineCount > 0 ? "" : " off"}"></i>
          <span class="rh-ico">${ic("layers")}</span>
          <span class="rh-name">主機連線</span>
          <span class="rh-stat">${onlineCount}/${ov.hosts.length}</span>
        </button>
      </div>`;

    $("#railToggle", el).onclick = () => {
      state.railCollapsed = !state.railCollapsed;
      state.userRailOverride = state.railCollapsed;
      renderRail();
    };
    $("#railAddStudy", el).onclick = showNewStudyDialog;
    $("#railLobby", el).onclick = () => {
      state.view = "lobby";
      state.editingNotes = false;
      renderAll();
    };
    $("#railManageHosts", el).onclick = () => openConnectStep("hosts");
    el.querySelectorAll("[data-sid]").forEach((b) => {
      b.onclick = async () => {
        state.activeStudyId = b.dataset.sid;
        state.editingNotes = false;
        state.studyDetail = await api.study(state.activeStudyId);
        const defH = state.studyDetail?.bundle?.study?.default_host_id;
        if (defH && ov.hosts.some((h) => h.id === defH && h.kind !== "nas")) {
          state.activeHostId = defH;
        }
        if (state.view === "lobby") state.view = "overview";
        if (state.view === "workbench") await loadWorkbenchData();
        renderAll();
      };
    });
    el.querySelectorAll("[data-del-study]").forEach((b) => {
      b.onclick = async (e) => {
        e.stopPropagation();
        const sid = b.dataset.delStudy;
        const name = b.dataset.delName;
        const ok = await LoreShell.ask(b, [`刪除「${name}」？`, "只會刪除 L-Lab 內的研究紀錄，不動遠端程式碼與資料集。"], [
          { label: "取消", value: false },
          { label: "刪除", value: true, primary: true },
        ]);
        if (!ok) return;
        try {
          await api.deleteStudy(sid);
          if (state.activeStudyId === sid) {
            state.activeStudyId = null;
            state.studyDetail = null;
          }
          toast(`已刪除 ${name}`);
          await loadAll();
        } catch (err) {
          toast(err.message, true);
        }
      };
    });
    el.querySelectorAll("[data-rhost]").forEach((b) => {
      b.onclick = async () => {
        if (b.dataset.rkind === "nas") {
          await switchView("datasets");
          return;
        }
        state.activeHostId = b.dataset.rhost;
        state.openFilePath = null;
        renderTopSlots();
        renderRail();
        if (state.view === "workbench") await loadWorkbenchData();
        renderMain();
      };
    });
  }

  // ── Stable View Header (.vtabs ALWAYS anchored right, never shifts!) ────
  function renderViewHeader() {
    const study = state.studyDetail?.bundle?.study;
    const studyName = study?.name || "L-Lab";
    const tabs = [
      { id: "overview", icon: "layout", label: "總覽" },
      { id: "workbench", icon: "code", label: "工作台" },
      { id: "experiments", icon: "chart", label: "實驗" },
      { id: "datasets", icon: "database", label: "資料" },
    ];
    return `
      <div class="vhead">
        <div class="vhead-readout">
          <h1 class="vhead-title">${esc(studyName)}</h1>
          ${study ? `<button type="button" class="ico tiny vhead-rename" id="vhRenameStudy" aria-label="重新命名研究" title="重新命名研究">${ic("pen")}</button>` : ""}
        </div>
        <nav class="vtabs" aria-label="檢視切換">
          ${tabs
            .map(
              (t) => `
            <button type="button" class="${state.view === t.id ? "on" : ""}" data-tab="${t.id}">
              ${ic(t.icon)}<span>${t.label}</span>
            </button>`,
            )
            .join("")}
        </nav>
      </div>`;
  }

  function showRenameStudyDialog(study) {
    LoreShell.form({
      title: "重新命名研究",
      build(body) {
        body.innerHTML = `<div class="f-row" style="margin-bottom:0;"><label>研究名稱</label><input class="f-in" id="rnStudyIn" value="${esc(study.name)}"></div>`;
      },
      actions: [
        { label: "取消" },
        {
          label: "儲存",
          primary: true,
          run: async (_dlg, body) => {
            const name = $("#rnStudyIn", body).value.trim();
            if (!name) { toast("請輸入研究名稱", true); return false; }
            await api.updateStudy(study.id, { name });
            await loadAll();
            toast("已更新名稱");
          },
        },
      ],
    });
  }

  function wireViewHeader(main) {
    main.querySelectorAll(".vtabs [data-tab]").forEach((b) => {
      b.onclick = () => switchView(b.dataset.tab);
    });
    const rn = $("#vhRenameStudy", main);
    if (rn) {
      rn.onclick = () => {
        const st = state.studyDetail?.bundle?.study;
        if (st) showRenameStudyDialog(st);
      };
    }
  }

  function renderMain() {
    const main = $("#main");
    if (!main) return;
    main.className = `main${state.view === "workbench" ? " wb-mode" : ""}`;
    if (!state.overview) {
      main.innerHTML = `<div class="muted" style="padding:32px;">載入中…</div>`;
      return;
    }
    if (state.view === "lobby" || (state.view === "overview" && !state.activeStudyId)) {
      renderLobby(main);
    } else if (state.view === "overview") renderOverview(main);
    else if (state.view === "workbench") renderWorkbench(main);
    else if (state.view === "experiments") renderExperiments(main);
    else if (state.view === "datasets") renderDatasets(main);
  }

  function renderSimpleMarkdown(md, stripTitle = "") {
    const lines = String(md || "").split("\n");
    const normStrip = stripTitle.trim();
    let html = "";
    let inList = false;
    let skippedTitle = false;
    const inline = (t) =>
      esc(t)
        .replace(/`([^`]+)`/g, "<code>$1</code>")
        .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
    for (const raw of lines) {
      const l = raw.trim();
      if (!l) {
        if (inList) { html += "</ul>"; inList = false; }
        continue;
      }
      if (!skippedTitle && normStrip && /^#\s+/.test(l) && l.replace(/^#\s+/, "").trim() === normStrip) {
        skippedTitle = true;
        continue;
      }
      if (/^###\s+/.test(l)) {
        if (inList) { html += "</ul>"; inList = false; }
        html += `<h3>${inline(l.replace(/^###\s+/, ""))}</h3>`;
      } else if (/^##\s+/.test(l)) {
        if (inList) { html += "</ul>"; inList = false; }
        html += `<h2>${inline(l.replace(/^##\s+/, ""))}</h2>`;
      } else if (/^#\s+/.test(l)) {
        if (inList) { html += "</ul>"; inList = false; }
        html += `<h1>${inline(l.replace(/^#\s+/, ""))}</h1>`;
      } else if (/^[-*]\s+/.test(l)) {
        if (!inList) { html += "<ul>"; inList = true; }
        html += `<li>${inline(l.replace(/^[-*]\s+/, ""))}</li>`;
      } else {
        if (inList) { html += "</ul>"; inList = false; }
        html += `<p>${inline(l)}</p>`;
      }
    }
    if (inList) html += "</ul>";
    return html;
  }

  // ── Level 1: Study Lobby (Research-First Home, Quiet Host Strip Below) ──
  function renderLobby(main) {
    const ov = state.overview;
    const cfgHosts = Array.isArray(state.sshConfigHosts) ? state.sshConfigHosts : [];
    const existingAddrs = new Set(
      ov.hosts.flatMap((h) => [h.id, h.name, h.address].filter(Boolean).map((s) => s.toLowerCase())),
    );
    const importableCount = cfgHosts.filter(
      (c) => !existingAddrs.has(c.alias.toLowerCase()) && !existingAddrs.has((c.host_name || "").toLowerCase()),
    ).length;
    const hostNameById = (id) => ov.hosts.find((h) => h.id === id)?.name || "";
    const C = 2 * Math.PI * 12;

    const studyCardsHtml = ov.studies
      .map((s) => {
        const pct = s.exp_total ? Math.round((s.exp_done / s.exp_total) * 100) : 0;
        const best = [...(s.stats?.experiments || [])].reverse().find((e) => e.vs_baseline);
        const hName = hostNameById(s.study.default_host_id) || "本機筆記";
        const bindCount = Object.keys(s.study.dataset_bindings || {}).length;
        const metricName = best?.vs_baseline?.metric || "";
        return `
          <button type="button" class="reticle-tile study-card" data-open-study="${esc(s.study.id)}">
            <div class="study-card-top">
              <div style="display:flex;align-items:center;gap:10px;min-width:0;">
                <span class="porb">
                  <svg viewBox="0 0 34 34">
                    <circle class="p-outer" cx="17" cy="17" r="15.5" fill="none" stroke-width="0.9"/>
                    <circle class="p-track" cx="17" cy="17" r="12" fill="none" stroke-width="2.4"/>
                    <circle class="p-val" cx="17" cy="17" r="12" fill="none" stroke-width="2.4"
                      stroke-dasharray="${C.toFixed(1)}" stroke-dashoffset="${(C * (1 - pct / 100)).toFixed(1)}"
                      transform="rotate(-90 17 17)"/>
                  </svg>
                  <span class="p-pct">${s.exp_total > 0 ? `${pct}%` : "—"}</span>
                </span>
                <span class="study-card-title">${esc(s.study.name)}</span>
              </div>
              ${best ? `<span class="pill ok">${metricName ? `${metricName} ` : ""}${esc(best.vs_baseline.formatted_delta)}</span>` : ""}
            </div>
            <div class="study-card-sum">${esc(s.study.summary || "點擊進入編輯筆記與實驗")}</div>
            <div class="study-card-foot">
              <span style="display:inline-flex;align-items:center;gap:8px;">
                <span>${s.exp_total > 0 ? `${s.exp_done}/${s.exp_total} 組實驗` : "尚未建立實驗"}</span>
                <span>· ${esc(hName)}</span>
                ${bindCount ? `<span>· ${bindCount} 份資料集</span>` : ""}
              </span>
              <span style="color:var(--accent-text);font-weight:600;">進入研究 ›</span>
            </div>
          </button>`;
      })
      .join("");

    const hostChipsHtml = ov.hosts
      .map((h) => {
        const m = ov.metrics.find((x) => x.host_id === h.id);
        let meta = m?.online ? "在線" : "未連線";
        if (h.kind === "nas") meta = "唯讀";
        else if (m?.gpus?.length && h.kind !== "local_mac") {
          meta = m.gpus.map((g, i) => `GPU${i} ${Math.round(g.util_pct || 0)}%`).join(" · ");
        } else if (m?.ram_total_gb) {
          const mp = Math.round(((m.ram_used_gb || 0) / m.ram_total_gb) * 100);
          meta = `RAM ${mp}%`;
        }
        return `
          <button type="button" class="host-chip-card" data-lobby-host="${esc(h.id)}" data-lobby-kind="${esc(h.kind)}" data-lobby-online="${m?.online ? "1" : "0"}">
            <i class="hdot${m?.online ? "" : " off"}"></i>
            ${hostIcon(h.kind)}
            <strong>${esc(h.name)}</strong>
            <span class="host-chip-meta">${esc(meta)}</span>
          </button>`;
      })
      .join("");

    main.innerHTML = `
      <div class="vhead">
        <div class="vhead-readout">
          <h1 class="vhead-title">研究室</h1>
        </div>
      </div>

      <section class="blk accent-top">
        <div class="blk-head">
          <span class="blk-label"><span class="n">01</span><span>我的研究</span></span>
          ${ov.studies.length ? `<span class="faint mono" style="font-size:12px;">${ov.studies.length} 項研究 · 本機 Git 備份</span>` : ""}
        </div>
        ${
          ov.studies.length
            ? `<div class="study-grid">${studyCardsHtml}</div>`
            : `<div class="lobby-empty">
                <div class="lobby-empty-title">建立你的第一個研究</div>
                <div class="lobby-empty-sub">集中管理研究筆記、實驗對照、跨主機資料與遠端工作台</div>
                <div class="lobby-empty-acts">
                  <button type="button" class="btn primary" id="lbNewStudyEmpty">${ic("plus")}<span>建立研究</span></button>
                </div>
              </div>`
        }
      </section>

      <section class="blk">
        <div class="blk-head">
          <span class="blk-label"><span class="n">02</span><span>主機連線</span></span>
          <div class="blk-acts">
            ${importableCount > 0 ? `<button type="button" class="btn small" id="lbImportSsh" title="從本機 ~/.ssh/config 匯入尚未登錄的主機">${ic("download")}<span>匯入未登錄 SSH (${importableCount})</span></button>` : ""}
            <button type="button" class="btn small" id="lbAddHost">${ic("plus")}<span>新增主機</span></button>
            <button type="button" class="ico small" id="lbRefresh" aria-label="更新狀態" title="更新狀態">${ic("refresh")}</button>
          </div>
        </div>
        <div class="host-strip">${hostChipsHtml}</div>
      </section>`;

    const newEmpty = $("#lbNewStudyEmpty", main);
    if (newEmpty) newEmpty.onclick = showNewStudyDialog;
    const impBar = $("#lbImportSsh", main);
    if (impBar) impBar.onclick = () => showImportSshConfigDialog(cfgHosts, existingAddrs, () => renderAll());
    $("#lbAddHost", main).onclick = () => openConnectStep("hosts");
    $("#lbRefresh", main).onclick = loadAll;

    main.querySelectorAll("[data-open-study]").forEach((b) => {
      b.onclick = async () => {
        state.activeStudyId = b.dataset.openStudy;
        state.editingNotes = false;
        state.studyDetail = await api.study(state.activeStudyId);
        const defH = state.studyDetail?.bundle?.study?.default_host_id;
        if (defH && ov.hosts.some((h) => h.id === defH && h.kind !== "nas")) {
          state.activeHostId = defH;
        }
        state.view = "overview";
        renderAll();
      };
    });
    main.querySelectorAll("[data-lobby-host]").forEach((b) => {
      b.onclick = async () => {
        const hid = b.dataset.lobbyHost;
        if (b.dataset.lobbyKind === "nas") {
          await switchView("datasets");
          return;
        }
        if (b.dataset.lobbyOnline === "0") {
          const h = ov.hosts.find((x) => x.id === hid);
          if (h) showHostDialog(h, () => loadAll());
          return;
        }
        state.activeHostId = hid;
        state.openFilePath = null;
        await switchView("workbench");
      };
    });
  }

  function renderArcGauge(pct, hot = false) {
    const p = Math.max(0, Math.min(100, Math.round(pct || 0)));
    const r = 19, C = 2 * Math.PI * r;
    const span = C * 0.78;
    const fill = span * (p / 100);
    return `
      <svg class="arc-svg" viewBox="0 0 48 48">
        <circle class="arc-track" cx="24" cy="24" r="${r}" stroke-dasharray="${span.toFixed(1)} ${C.toFixed(1)}" transform="rotate(130 24 24)"/>
        <circle class="arc-fill${hot ? " hot" : ""}" cx="24" cy="24" r="${r}" stroke-dasharray="${fill.toFixed(1)} ${C.toFixed(1)}" transform="rotate(130 24 24)"/>
        <text class="arc-pct" x="24" y="25">${p}%</text>
      </svg>`;
  }

  // ── Level 2: Study Home (100% Study-First: Progress + Living Notes + Cross-Server Data) ─
  function renderOverview(main) {
    const ov = state.overview;
    const detail = state.studyDetail;
    const bundle = detail?.bundle;
    const study = bundle?.study;
    if (!study) {
      renderLobby(main);
      return;
    }

    const hasWorkspace = Boolean(study.default_host_id && study.work_dir && study.work_dir.trim());
    const boundHostId = hasWorkspace ? study.default_host_id : null;
    const boundHost = boundHostId ? ov.hosts.find((h) => h.id === boundHostId) : null;
    const boundMetric = boundHost && ov.metrics.find((m) => m.host_id === boundHost.id);
    const workDir = hasWorkspace ? study.work_dir.trim() : "";
    const isRemoteHost = Boolean(boundHost && boundHost.kind !== "local_mac" && boundHost.kind !== "nas");

    const dsData = state.datasetsData || { datasets: [], locations: [], hosts: ov.hosts };
    const hostNameById = (id) => (dsData.hosts || ov.hosts).find((h) => h.id === id)?.name || id;
    const boundDsIds = new Set(Object.values(study.dataset_bindings || {}));
    const studyDatasets = boundDsIds.size
      ? dsData.datasets.filter((d) => boundDsIds.has(d.id))
      : dsData.datasets;
    const missingOnBound = (detail.resolved_paths || []).filter((p) => !p.location);

    const totalFiles = studyDatasets.reduce((sum, ds) => {
      const locs = dsData.locations.filter((l) => l.dataset_id === ds.id);
      const maxFiles = locs.reduce((m, l) => Math.max(m, l.file_count || 0), 0);
      return sum + maxFiles;
    }, 0);

    const stats = detail.stats;
    const exps = stats?.experiments || [];
    const latestPlan = bundle.plans?.[bundle.plans.length - 1] || null;
    const syncedNames = (latestPlan?.synced_hosts || []).map(hostNameById);

    const hasMissingCache = isRemoteHost && missingOnBound.length > 0;

    main.innerHTML = `
      ${renderViewHeader()}

      <!-- Compact 1-Line Study Context Strip (Clear action affordance when workspace unset; omit passive 0-dataset counter) -->
      <div class="study-meta-bar">
        <div class="study-meta-pills">
          <button type="button" class="meta-btn${hasWorkspace ? "" : " action"}" id="stEditBind" title="${hasWorkspace ? "切換運算主機與工作資料夾" : "連上主機並選擇工作資料夾"}">
            ${
              hasWorkspace
                ? `<i class="hdot${boundMetric?.online ? "" : " off"}"></i>
                   <span>${esc(boundHost?.name || "主機")}</span>
                   <span class="mono faint">${esc(workDir)}</span>
                   ${ic("pen")}`
                : `${ic("folder")}<span>設定工作區</span>`
            }
          </button>
          ${
            studyDatasets.length
              ? `<button type="button" class="meta-btn" id="stGoData" title="檢視與管理本研究跨主機資料來源">
                   ${ic("database")}
                   <span>${studyDatasets.length} 份資料集${totalFiles ? ` · ${totalFiles.toLocaleString()} 檔` : ""}</span>
                 </button>`
              : ""
          }
        </div>
      </div>

      <!-- 01 Experiment Progress (Study Hero!) -->
      <section class="blk accent-top">
        <div class="blk-head">
          <span class="blk-label"><span class="n">01</span><span>實驗進度</span></span>
          ${
            exps.length
              ? `<div class="blk-acts">
                  <button type="button" class="ghost" id="ovGoExp">完整對照 ›</button>
                  <button type="button" class="btn small${hasMissingCache || state.editingNotes ? "" : " primary"}" id="ovNewExp">${ic("plus")}<span>新實驗</span></button>
                </div>`
              : ""
          }
        </div>
        ${
          exps.length
            ? `<div class="lineage-strip">
          ${exps
            .map((e, idx) => {
              const expObj = bundle.experiments.find((x) => x.id === e.exp_id);
              const pMetric = (expObj?.primary_metric || "").trim() || Object.keys(e.metrics || {})[0] || "";
              const secEntry = Object.entries(e.metrics || {}).find(([k]) => k !== pMetric);
              const isPending = e.done_run_count === 0;
              const isBase = e.exp_id === stats?.baseline_exp_id;
              const isBest = !isPending && e.vs_baseline?.significant_005;
              const dotCol = isPending ? "plan" : isBase ? "" : "done";
              return `
                ${
                  idx > 0
                    ? `<div class="lin-conn" aria-hidden="true">
                        <svg viewBox="0 0 36 20">
                          <line x1="2" y1="10" x2="28" y2="10" stroke="currentColor" stroke-width="1.8" ${isPending ? 'stroke-dasharray="4 3"' : ""}/>
                          <polyline points="22,5 29,10 22,15" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>
                        </svg>
                      </div>`
                    : ""
                }
                <button type="button" class="reticle-tile lin-step${isBest ? " best" : ""}" data-lin-exp="${esc(e.exp_id)}" data-lin-pending="${isPending ? "1" : ""}">
                  <div class="lin-top">
                    <span class="lin-id"><i class="lin-dot ${dotCol}"></i>${esc(e.exp_id)}</span>
                    ${
                      e.vs_baseline
                        ? `<span class="pill ok">${esc(e.vs_baseline.formatted_delta)}</span>`
                        : isBase
                          ? `<span class="pill plain">基準</span>`
                          : expObj?.runs.some((r) => r.status === "running")
                            ? `<span class="pill ok">執行中</span>`
                            : `<span class="pill warn">${expObj?.runs.at(-1)?.status === "failed" ? "失敗" : missingOnBound.length > 0 ? "待同步" : "待執行"}</span>`
                    }
                  </div>
                  <div class="lin-title">${esc(e.title)}</div>
                  <div class="lin-metrics">
                    ${
                      isPending
                        ? `<span style="font-size:13px;color:var(--accent-text);font-family:var(--sans);font-weight:600;display:inline-flex;align-items:center;gap:5px;">${ic("code")}<span>開啟 ${esc(e.exp_id)} 設定檔 ›</span></span>`
                        : `${pMetric ? `<span class="lin-sub">${esc(pMetric)}</span>` : ""}<span class="lin-val">${esc(e.primary_display.split("±")[0].trim())}</span>
                           ${secEntry ? `<span class="lin-sub">${esc(secEntry[0])} ${esc(formatMetricValue(secEntry[1].mean, secEntry[0], pMetric, expObj?.primary_unit || ""))}</span>` : ""}`
                    }
                  </div>
                </button>`;
            })
            .join("")}
        </div>`
            : `<div class="blk-empty">
                <div class="blk-empty-sub">尚未建立實驗組，從第一組基準實驗開始記錄</div>
                <button type="button" class="btn primary" id="ovStartFirst">${ic(hasWorkspace ? "play" : "plus")}<span>${hasWorkspace ? "建立 E1 並進工作台" : "建立首組實驗 (E1)"}</span></button>
              </div>`
        }
      </section>

      <!-- 02 Single-Source Living Study Notes (Local Offline + Optional Remote L-LAB-NOTES.md Sync!) -->
      <section class="blk">
        <div class="blk-head">
          <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
            <span class="blk-label"><span class="n">02</span><span>研究筆記</span></span>
            ${latestPlan ? `<span class="pill plain mono">v${latestPlan.version}</span>` : ""}
            ${syncedNames.length ? `<span class="pill ok" title="遠端同步檔：${esc(workDir)}/L-LAB-NOTES.md">已同步至 ${esc(syncedNames.join("、"))}</span>` : `<span class="pill plain">本機 Git 備份</span>`}
          </div>
          ${
            !state.editingNotes
              ? `<button type="button" class="btn small" id="stEditNotes">${ic("pen")}<span>${latestPlan ? "編輯筆記" : "開始記筆記"}</span></button>`
              : ""
          }
        </div>
        ${
          state.editingNotes
            ? `<div class="notes-editor-wrap">
                <textarea class="notes-area" id="noteMdIn" placeholder="# 研究方向與筆記&#10;&#10;## 研究假說與模型&#10;- &#10;&#10;## 資料與觀察&#10;- ">${esc(
                  latestPlan?.markdown ||
                    `# ${study.name}\n\n## 研究假說與模型\n${study.summary || "- "}\n\n## 資料與觀察\n- \n`,
                )}</textarea>
                <div class="notes-foot">
                  <span class="faint" style="font-size:12px;">本機離線可編輯（支援 Git 備份）；同步後寫入遠端 <span class="mono">L-LAB-NOTES.md</span></span>
                  <div style="display:flex;gap:8px;">
                    <button type="button" class="btn small" id="noteCancel">取消</button>
                    <button type="button" class="btn small${isRemoteHost ? "" : " primary"}" id="noteSaveLocal">${ic("save")}<span>存至本機</span></button>
                    ${
                      isRemoteHost
                        ? `<button type="button" class="btn small primary" id="noteSaveSync">${ic("syncArrows")}<span>存並同步至 ${esc(boundHost.name)}</span></button>`
                        : ""
                    }
                  </div>
                </div>
              </div>`
            : latestPlan?.markdown
              ? `<div class="notes-md">${renderSimpleMarkdown(latestPlan.markdown, study.name)}</div>`
              : study.summary
                ? `<div class="notes-hyp" style="margin-bottom:0;">${esc(study.summary)}</div>`
                : `<button type="button" class="notes-empty-btn" id="stEmptyNotes">${ic("pen")}<span>記錄研究方向、模型設定、資料筆數與實驗觀察（本機離線可改）</span></button>`
        }
      </section>

      <!-- 03 Cross-Server Study Dataset Inventory -->
      <section class="blk">
        <div class="blk-head">
          <span class="blk-label"><span class="n">03</span><span>資料集</span></span>
          ${
            studyDatasets.length
              ? `<div class="blk-acts">
                   <button type="button" class="ghost" id="stManageDs">管理與同步 ›</button>
                   <button type="button" class="btn small" id="stAddDs">${ic("plus")}<span>新增資料集</span></button>
                 </div>`
              : ""
          }
        </div>
        ${
          studyDatasets.length
            ? `<table class="lab-table">
                <thead>
                  <tr>
                    <th>資料集</th>
                    <th>變數</th>
                    <th>規模</th>
                    <th>存放主機</th>
                    <th>${esc(boundHost?.name || "主機")}狀態</th>
                  </tr>
                </thead>
                <tbody>
                  ${studyDatasets
                    .map((ds) => {
                      const locs = dsData.locations.filter((l) => l.dataset_id === ds.id);
                      const rep = locs.find((l) => l.file_count) || locs[0];
                      const onBound = locs.some((l) => l.host_id === boundHost?.id);
                      const hostTags = locs
                        .map((l) => {
                          const roleTag = l.role === "archive" ? " · 唯讀" : l.role === "hot_cache" ? " · 快取" : l.role === "dev_subset" ? " · 小樣本" : "";
                          return `<span class="host-loc-chip" title="${esc(l.path)}">${esc(hostNameById(l.host_id))}${roleTag}</span>`;
                        })
                        .join("");
                      return `
                        <tr>
                          <td><strong>${esc(ds.name)}</strong> <span class="faint mono" style="font-size:11.5px;">${esc(ds.version || "")}</span></td>
                          <td><button type="button" class="pill plain mono" data-copy-env="${esc(ds.default_env_var)}" title="點擊複製環境變數">$${esc(ds.default_env_var)}</button></td>
                          <td class="mono" style="white-space:nowrap;">${rep?.file_count ? `${rep.file_count.toLocaleString()} 檔 · ` : ""}${rep ? fmtBytes(rep.bytes) : "—"}</td>
                          <td><div class="host-pills">${hostTags || `<span class="faint">尚未登記路徑</span>`}</div></td>
                          <td style="text-align:right;white-space:nowrap;">
                            ${
                              !isRemoteHost || onBound
                                ? `<span class="pill ok">✓ 就緒</span>`
                                : `<button type="button" class="btn small${state.editingNotes ? "" : " primary"}" data-go-ds-sync="1" title="前往資料分頁將此資料集同步至 ${esc(boundHost.name)}">${ic("syncArrows")}<span>同步資料</span></button>`
                            }
                          </td>
                        </tr>`;
                    })
                    .join("")}
                </tbody>
              </table>`
            : `<div class="blk-empty">
                <div class="blk-empty-sub">尚未登記資料集，支援跨伺服器、NAS 與本機路徑</div>
                <button type="button" class="btn" id="stEmptyDs">${ic("plus")}<span>新增資料集</span></button>
              </div>`
        }
      </section>`;

    wireViewHeader(main);
    $("#stEditBind", main).onclick = () => showEditStudyBindingDialog(study);
    const stGoData = $("#stGoData", main);
    if (stGoData) stGoData.onclick = () => switchView("datasets");
    const stManageDs = $("#stManageDs", main);
    if (stManageDs) stManageDs.onclick = () => switchView("datasets");
    const stAddDs = $("#stAddDs", main);
    if (stAddDs) stAddDs.onclick = showRegisterDatasetDialog;
    const emptyDs = $("#stEmptyDs", main);
    if (emptyDs) emptyDs.onclick = showRegisterDatasetDialog;

    const editNotesBtn = $("#stEditNotes", main);
    if (editNotesBtn) editNotesBtn.onclick = () => { state.editingNotes = true; renderMain(); };
    const emptyNotesBtn = $("#stEmptyNotes", main);
    if (emptyNotesBtn) emptyNotesBtn.onclick = () => { state.editingNotes = true; renderMain(); };

    const noteCancel = $("#noteCancel", main);
    if (noteCancel) noteCancel.onclick = () => { state.editingNotes = false; renderMain(); };
    const saveNotes = async (syncHostId) => {
      const md = $("#noteMdIn", main).value;
      const firstLine = md
        .split("\n")
        .map((l) => l.trim())
        .find((l) => l && !l.startsWith("#") && !l.startsWith("-")) || study.summary || "";
      try {
        const res = await api.savePlan(study.id, {
          title: `${study.name} 筆記`,
          hypothesis: firstLine.slice(0, 120),
          variables: latestPlan?.variables || [],
          metrics_plan: latestPlan?.metrics_plan || [],
          markdown: md,
          sync_host_id: syncHostId || null,
        });
        state.editingNotes = false;
        await loadAll();
        toast(res.message || "筆記已儲存");
      } catch (e) {
        toast(e.message, true);
      }
    };
    const btnLocal = $("#noteSaveLocal", main);
    if (btnLocal) btnLocal.onclick = () => saveNotes(null);
    const btnSync = $("#noteSaveSync", main);
    if (btnSync) btnSync.onclick = () => saveNotes(boundHost?.id);

    const ovNewExp = $("#ovNewExp", main);
    if (ovNewExp) ovNewExp.onclick = showNewExperimentDialog;
    const ovStartFirst = $("#ovStartFirst", main);
    if (ovStartFirst) ovStartFirst.onclick = showNewExperimentDialog;
    const goExp = $("#ovGoExp", main);
    if (goExp) goExp.onclick = () => switchView("experiments");

    main.querySelectorAll("[data-copy-env]").forEach((b) => {
      b.onclick = () => {
        navigator.clipboard?.writeText(b.dataset.copyEnv).catch(() => {});
        toast(`已複製 $${b.dataset.copyEnv}`);
      };
    });
    main.querySelectorAll("[data-go-ds-sync]").forEach((b) => {
      b.onclick = () => switchView("datasets");
    });
    main.querySelectorAll("[data-lin-exp]").forEach((btn) => {
      btn.onclick = async () => {
        const eid = btn.dataset.linExp;
        if (btn.dataset.linPending === "1") {
          state.activeExpId = eid;
          state.openFilePath = null;
          await switchView("workbench");
        } else {
          state.inspectExpId = eid;
          state.view = "experiments";
          renderAll();
        }
      };
    });
  }

  // Reusable Point-and-Click Remote/Local Folder Browser (ZERO manual path typing!)
  function createFolderPickerController(hosts, initHostId, initPath, onChange) {
    const metrics = state.overview?.metrics || [];
    const pick = {
      hostId: initHostId || hosts[0]?.id || "",
      path: initPath || "~",
      parent: null,
      entries: [],
      loading: false,
      connected: false,
      error: null,
      creatingDir: false,
      newDirName: "",
    };

    const loadDir = async (targetPath) => {
      if (!pick.hostId) return;
      pick.loading = true;
      pick.error = null;
      pick.creatingDir = false;
      onChange();
      try {
        const res = await api.ideBrowse(pick.hostId, targetPath ?? "");
        if (res.connected === false || res.error) {
          pick.connected = false;
          pick.entries = [];
          pick.parent = null;
          pick.path = res.path || targetPath || "~";
          pick.error = res.error || "無法連線至主機";
        } else {
          pick.path = res.path || targetPath || "~";
          pick.parent = res.parent || null;
          pick.entries = Array.isArray(res.entries) ? res.entries : [];
          pick.connected = true;
          pick.error = null;
        }
      } catch (e) {
        pick.connected = false;
        pick.entries = [];
        pick.parent = null;
        pick.error = e.message || "無法連線至主機";
      } finally {
        pick.loading = false;
        onChange();
      }
    };

    const buildCrumbs = (p) => {
      const s = String(p || "~").trim();
      if (s === "~" || s === "~/") return [{ label: "~", path: "~" }];
      if (s.startsWith("~/")) {
        const parts = s.slice(2).split("/").filter(Boolean);
        const out = [{ label: "~", path: "~" }];
        let acc = "~";
        for (const seg of parts) {
          acc += "/" + seg;
          out.push({ label: seg, path: acc });
        }
        return out;
      }
      if (s === "/") return [{ label: "/", path: "/" }];
      const parts = s.split("/").filter(Boolean);
      const out = [{ label: "/", path: "/" }];
      let acc = "";
      for (const seg of parts) {
        acc += "/" + seg;
        out.push({ label: seg, path: acc });
      }
      return out;
    };

    const renderHtml = () => {
      const curHost = hosts.find((h) => h.id === pick.hostId);
      const crumbs = buildCrumbs(pick.path);
      return `
        <div class="ws-sec">
          <span class="ws-sec-label">主機</span>
          <div class="fb-hosts">
            ${hosts
              .map((h) => {
                const m = metrics.find((x) => x.host_id === h.id);
                return `
                  <button type="button" class="fb-host${h.id === pick.hostId ? " on" : ""}" data-fb-host="${esc(h.id)}">
                    <i class="hdot${m?.online ? "" : " off"}"></i>
                    ${hostIcon(h.kind)}
                    <span>${esc(h.name)}</span>
                  </button>`;
              })
              .join("")}
            <button type="button" class="fb-host-add" id="fbAddHost">${ic("plus")}<span>新增主機</span></button>
          </div>
        </div>

        <div class="ws-sec">
          <span class="ws-sec-label">工作資料夾</span>
          <div class="fb-box">
            ${
              !pick.error
                ? `<div class="fb-bar">
                     <div style="display:flex;align-items:center;gap:6px;min-width:0;">
                       <button type="button" class="btn small" id="fbUp"${!pick.parent || pick.loading ? " disabled" : ""} title="回到上一層">←</button>
                       <div class="fb-crumbs">
                         ${crumbs
                           .map((c, i) =>
                             i === crumbs.length - 1
                               ? `<span class="fb-crumb cur">${esc(c.label)}</span>`
                               : `<button type="button" class="fb-crumb" data-fb-crumb="${esc(c.path)}">${esc(c.label)}</button><span class="fb-crumb-sep">/</span>`,
                           )
                           .join("")}
                       </div>
                     </div>
                     <div style="display:flex;align-items:center;gap:6px;flex:none;">
                       ${pick.connected && !pick.creatingDir ? `<button type="button" class="btn small" id="fbToggleMkdir">${ic("plus")}<span>新資料夾</span></button>` : ""}
                       <button type="button" class="ico small" id="fbRefresh" aria-label="重新讀取" title="重新讀取資料夾">${ic("refresh")}</button>
                     </div>
                   </div>`
                : ""
            }
            ${
              pick.creatingDir && !pick.error
                ? `<div class="fb-mkdir-row">
                     <input class="f-in mono" id="fbMkdirIn" value="${esc(pick.newDirName)}" placeholder="新資料夾名稱">
                     <button type="button" class="btn primary fb-mkdir-ok" id="fbMkdirOk"${pick.newDirName.trim() ? "" : " disabled"}>建立</button>
                     <button type="button" class="ico fb-mkdir-close" id="fbMkdirCancel" aria-label="取消新增資料夾" title="取消">${ic("close")}</button>
                   </div>`
                : ""
            }
            <div class="fb-list">
              ${
                pick.loading
                  ? `<div class="fb-state">正在連線至 ${esc(curHost?.name || "主機")}…</div>`
                  : pick.error
                    ? `<div class="fb-state">
                         <div>無法連上 ${esc(curHost?.name || "主機")}</div>
                         <div class="faint mono" style="font-size:12px;max-width:460px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">${esc(pick.error)}</div>
                         <div style="display:flex;gap:8px;">
                           <button type="button" class="btn small accent-outline" id="fbRetry">${ic("refresh")}<span>重試</span></button>
                           <button type="button" class="btn small" id="fbEditHost">SSH 設定</button>
                         </div>
                       </div>`
                    : pick.entries.length
                      ? pick.entries
                          .map(
                            (e) => `
                          <button type="button" class="fb-row" data-fb-dir="${esc(e.path)}">
                            <span class="fb-row-l">${ic("folder")}<span>${esc(e.name)}</span></span>
                            <span class="fb-row-r">${ic("chevronRight")}</span>
                          </button>`,
                          )
                          .join("")
                      : `<div class="fb-state">此目錄下無子資料夾</div>`
              }
            </div>
            ${
              pick.connected
                ? `<div class="fb-selected">
                     <span class="muted">目前選擇</span>
                     <span class="fb-sel-val">
                       <span class="fb-sel-host">${esc(curHost?.name || "")}</span>
                       <span class="fb-sel-sep">·</span>
                       <span class="mono fb-sel-path">${esc(pick.path)}</span>
                     </span>
                   </div>`
                : ""
            }
          </div>
        </div>`;
    };

    const wire = (root, onHostAdded) => {
      root.querySelectorAll("[data-fb-host]").forEach((b) => {
        b.onclick = () => {
          pick.hostId = b.dataset.fbHost;
          pick.path = "~";
          loadDir("");
        };
      });
      const addH = $("#fbAddHost", root);
      if (addH) {
        addH.onclick = () => showHostDialog(null, () => { onHostAdded?.(); });
      }
      const up = $("#fbUp", root);
      if (up) up.onclick = () => { if (pick.parent) loadDir(pick.parent); };
      const ref = $("#fbRefresh", root);
      if (ref) ref.onclick = () => loadDir(pick.connected ? pick.path : "");
      const retry = $("#fbRetry", root);
      if (retry) retry.onclick = () => loadDir("");
      const editH = $("#fbEditHost", root);
      if (editH) {
        editH.onclick = () => {
          const h = hosts.find((x) => x.id === pick.hostId);
          if (h) showHostDialog(h, () => loadDir(""));
        };
      }
      root.querySelectorAll("[data-fb-crumb]").forEach((b) => {
        b.onclick = () => loadDir(b.dataset.fbCrumb);
      });
      root.querySelectorAll("[data-fb-dir]").forEach((b) => {
        b.onclick = () => loadDir(b.dataset.fbDir);
      });
      const togMk = $("#fbToggleMkdir", root);
      if (togMk) {
        togMk.onclick = () => {
          pick.creatingDir = !pick.creatingDir;
          pick.newDirName = "";
          onChange();
          const inp = $("#fbMkdirIn", root);
          if (inp) inp.focus();
        };
      }
      const mkIn = $("#fbMkdirIn", root);
      const mkOk = $("#fbMkdirOk", root);
      if (mkIn) {
        mkIn.oninput = () => {
          pick.newDirName = mkIn.value;
          if (mkOk) mkOk.disabled = !mkIn.value.trim();
        };
        mkIn.onkeydown = (ev) => {
          if (ev.key === "Enter" && mkIn.value.trim()) { ev.preventDefault(); mkOk?.click(); }
          if (ev.key === "Escape") { ev.preventDefault(); ev.stopPropagation(); pick.creatingDir = false; onChange(); }
        };
      }
      const mkCancel = $("#fbMkdirCancel", root);
      if (mkCancel) mkCancel.onclick = () => { pick.creatingDir = false; onChange(); };
      if (mkOk) {
        mkOk.onclick = async () => {
          const folder = pick.newDirName.trim().replace(/^\/+|\/+$/g, "");
          if (!folder) { toast("請輸入資料夾名稱", true); return; }
          const nextPath = pick.path === "/" ? `/${folder}` : `${pick.path.replace(/\/+$/, "")}/${folder}`;
          try {
            await api.ideMkdir(pick.hostId, nextPath);
            pick.creatingDir = false;
            pick.newDirName = "";
            toast(`已建立資料夾 ${folder}`);
            await loadDir(nextPath);
          } catch (e) { toast(e.message, true); }
        };
      }
    };

    return { pick, loadDir, renderHtml, wire };
  }

  function showEditStudyBindingDialog(study) {
    const hosts = (state.overview?.hosts || []).filter((h) => h.kind !== "nas");
    const hasExisting = Boolean(study.default_host_id && study.work_dir && study.work_dir.trim());
    LoreShell.form({
      title: "工作區設定",
      build(body, dlg) {
        dlg.classList.remove("small");
        dlg.classList.add("ws-dlg");
        const onlineHost = hosts.find(
          (h) => state.overview?.metrics?.find((m) => m.host_id === h.id)?.online && h.kind === "gpu_server",
        );
        const initHost = study.default_host_id || onlineHost?.id || hosts[0]?.id || "";
        const fb = createFolderPickerController(hosts, initHost, study.work_dir || "~", () => render());
        const render = () => {
          body.innerHTML = fb.renderHtml();
          fb.wire(body, () => { dlg.close(); loadAll().then(() => showEditStudyBindingDialog(study)); });
          syncFoot();
        };
        const syncFoot = () => {
          const foot = dlg.querySelector(".dlg-foot");
          if (!foot) return;
          const ok = Boolean(fb.pick.connected && !fb.pick.creatingDir);
          foot.innerHTML = `${hasExisting ? `<button type="button" class="btn" id="wsClear">解除工作區</button>` : ""}<span class="grow"></span>
            <button type="button" class="btn" id="wsCancel">取消</button>
            <button type="button" class="btn primary" id="wsSave"${ok ? "" : " disabled"}>套用工作區</button>`;
          $("#wsCancel", foot).onclick = () => dlg.close();
          const clr = $("#wsClear", foot);
          if (clr) {
            clr.onclick = async () => {
              await api.updateStudy(study.id, { default_host_id: "", work_dir: "" });
              await loadAll();
              toast("已解除工作區綁定");
              dlg.close();
            };
          }
          $("#wsSave", foot).onclick = async () => {
            if (!fb.pick.connected) return;
            await api.updateStudy(study.id, {
              default_host_id: fb.pick.hostId,
              work_dir: fb.pick.path,
            });
            state.activeHostId = fb.pick.hostId;
            state.openFilePath = null;
            await loadAll();
            if (state.view === "workbench") {
              await loadWorkbenchData();
              renderMain();
            }
            toast(`已設定工作區：${fb.pick.path}`);
            dlg.close();
          };
        };
        render();
        fb.loadDir(study.work_dir || "");
      },
      actions: [{ label: "取消" }],
    });
  }

  // ── Single-Pass Safe Syntax Highlighter ─────────────────────────────────
  function highlightCode(text, filePath) {
    const ext = (filePath || "").split(".").pop()?.toLowerCase() || "";
    const lines = String(text || "").split("\n");
    const hlVal = (v) =>
      esc(v).replace(/("[^"]*"|'[^']*'|\b\d+(?:\.\d+)?(?:e-?\d+)?\b|\b(?:true|false)\b)/g, (m) => {
        if (m.startsWith('"') || m.startsWith("'")) return `<span class="tok-str">${m}</span>`;
        return `<span class="tok-num">${m}</span>`;
      });

    return lines
      .map((raw) => {
        if (ext === "yaml" || ext === "yml") {
          if (/^\s*#/.test(raw)) return `<span class="tok-com">${esc(raw)}</span>`;
          const m = /^(\s*[a-zA-Z0-9_.-]+)(:)(.*)$/.exec(raw);
          if (m) return `<span class="tok-key">${esc(m[1])}</span>:${hlVal(m[3])}`;
          return hlVal(raw);
        }
        if (ext === "py") {
          if (/^\s*#/.test(raw)) return `<span class="tok-com">${esc(raw)}</span>`;
          return esc(raw).replace(
            /("[^"]*"|'[^']*'|\b(?:def|class|import|from|return|for|in|if|else|elif|with|as|None|True|False)\b|\b\d+(?:\.\d+)?(?:e-?\d+)?\b)/g,
            (m) => {
              if (m.startsWith('"') || m.startsWith("'")) return `<span class="tok-str">${m}</span>`;
              if (/^\d/.test(m)) return `<span class="tok-num">${m}</span>`;
              return `<span class="tok-kw">${m}</span>`;
            },
          );
        }
        return esc(raw);
      })
      .join("\n");
  }

  // ── View 2: Workbench (Spacious IDE + Workspace Guard + Explicit 終端/AI) ──────
  function renderWorkbench(main) {
    const ov = state.overview;
    const study = state.studyDetail?.bundle?.study;
    const hasWorkspace = !study || Boolean(study.default_host_id && study.work_dir && study.work_dir.trim());

    if (study && !hasWorkspace) {
      main.innerHTML = `
        ${renderViewHeader()}
        <div class="wb-gate">
          <div class="wb-gate-ico">${ic("folder")}</div>
          <div class="wb-gate-title">尚未設定工作區</div>
          <div class="wb-gate-sub">選擇主機與工作資料夾後，即可在該主機瀏覽、編輯與新增檔案</div>
          <button type="button" class="btn primary" id="wbSetWsBtn">${ic("folder")}<span>選擇主機與資料夾</span></button>
        </div>`;
      wireViewHeader(main);
      $("#wbSetWsBtn", main).onclick = () => showEditStudyBindingDialog(study);
      return;
    }

    const host = ov.hosts.find((h) => h.id === state.activeHostId);
    const metric = ov.metrics.find((m) => m.host_id === state.activeHostId);
    const exps = state.studyDetail?.bundle?.experiments || [];
    const curExp = exps.find((e) => e.id === state.activeExpId) || exps[exps.length - 1];
    const activeTerm = state.terminals.find((t) => t.id === state.activeTermId) || state.terminals[0];
    const resolvedPaths = state.studyDetail?.resolved_paths || [];

    const lineCount = Math.max(1, (state.openFileContent || "").split("\n").length);
    const gutterNums = Array.from({ length: lineCount }, (_, i) => i + 1).join("\n");
    const hlHtml = highlightCode(state.openFileContent, state.openFilePath);
    const missingPaths = resolvedPaths.filter((p) => !p.location);

    const gpuMiniHtml = (metric?.gpus || [])
      .map((g, i) => {
        const u = Math.round(g.util_pct || 0);
        return `
          <span class="gpu-mini-item" title="${esc(g.name)} · ${g.vram_used_gb.toFixed(1)}/${g.vram_total_gb.toFixed(0)} GB${g.temp_c ? ` · ${g.temp_c}°C` : ""}">
            <span>GPU${i}</span>
            <span class="gpu-mini-bar${u >= 70 ? " hot" : ""}"><i style="width:${u}%"></i></span>
            <span>${u}%</span>
          </span>`;
      })
      .join("");

    const aiSendLabel = "送出";

    const expShort = curExp ? curExp.id : "新實驗";
    const launchText = curExp
      ? curExp.status === "done"
        ? `啟動 E${exps.length + 1}`
        : `啟動 ${curExp.id}`
      : "啟動";

    const showSampleAi = Boolean(state.overview?.mock_mode && !state.aiHistory.length && !state.aiSampleDismissed);
    const sampleAiBlock = showSampleAi
      ? `<div class="ai-msg">
            <div style="font-weight:600;font-size:12.5px;margin-bottom:2px;">補上外部評測輸出</div>
            <div class="faint mono" style="font-size:11.5px;margin-bottom:6px;">${esc(state.openFilePath || "configs/e3_ext_val.yaml")}</div>
            <div class="diff-box">${formatDiffHtml("checkpoint: runs/E2/best.pt\ndataset_env: DATA_EXT_VAL\n+save_json: runs/E3/metrics.json")}</div>
            <div style="margin-top:8px;display:flex;justify-content:flex-end;gap:6px;">
              <button type="button" class="btn small" id="aiSampleDismiss">放棄</button>
              <button type="button" class="btn small accent2" id="aiSampleApply">${ic("check")}<span>套用</span></button>
            </div>
          </div>`
      : "";

    main.innerHTML = `
      ${renderViewHeader()}

      <div class="wb-bar">
        <div class="wb-meta">
          <button type="button" class="meta-btn" id="wbHostPicker" title="切換工作台連線主機" style="height:28px;">
            <i class="hdot${metric?.online ? "" : " off"}"></i>
            <span>${esc(host?.name || "這台 Mac")}</span>
            ${ic("chevron")}
          </button>
          <button type="button" class="wb-path" id="wbChangeDir" title="點擊切換工作資料夾" style="background:none;border:0;cursor:pointer;">${ic("folder")}<span>${esc(activeWorkDir())}</span></button>
          ${
            state.gitStatus?.is_repo
              ? `<span class="pill plain mono">${ic("branch")}${esc(state.gitStatus.branch)}</span>`
              : ""
          }
          <button type="button" class="exp-bind-btn" id="wbExpPicker" title="切換目前修改與啟動對應的實驗組">
            ${ic("flask")}<span>${esc(expShort)}</span>${ic("chevron")}
          </button>
          ${
            missingPaths.length
              ? `<button type="button" class="preflight-warn" id="wbMissingCache" title="此主機尚未同步資料集，點擊前往同步">⚠ 缺 $${esc(missingPaths[0].dataset.default_env_var)}</button>`
              : ""
          }
        </div>

        <div class="wb-acts">
          <button type="button" class="btn small${state.showTerminal ? " toggle-on" : ""}" id="wbToggleTerm" aria-pressed="${state.showTerminal}">${ic("term")}<span>終端</span></button>
          <button type="button" class="btn small${state.showAi ? " toggle-on" : ""}" id="wbToggleAi" aria-pressed="${state.showAi}">${ic("spark")}<span>AI</span></button>
          <span class="vsep"></span>
          ${
            missingPaths.length
              ? `<button type="button" class="btn primary" id="wbCacheFirstBtn" title="先同步資料至目前主機">${ic("syncArrows")}<span>同步資料</span></button>
                 <button type="button" class="btn small" id="wbLaunchBtn" title="開啟啟動前確認（選擇 GPU 與獨立輸出目錄）">${ic("play")}<span>${esc(launchText)}</span></button>`
              : `<button type="button" class="btn primary" id="wbLaunchBtn" title="開啟啟動前確認（選擇 GPU 與獨立輸出目錄）">${ic("play")}<span>${esc(launchText)}</span></button>`
          }
        </div>
      </div>

      <div class="wb-grid${state.showAi ? (window.innerWidth <= 1180 ? " force-ai" : "") : " no-ai"}">
        <!-- Left Explorer -->
        <aside class="wb-pane">
          <div class="pane-tabs">
            <button type="button" class="pane-tab${state.leftTab === "files" ? " on" : ""}" data-ltab="files">${ic("file")}<span>檔案</span></button>
            <button type="button" class="pane-tab${state.leftTab === "git" ? " on" : ""}" data-ltab="git">${ic("branch")}<span>版本</span></button>
            <button type="button" class="pane-tab${state.leftTab === "data" ? " on" : ""}" data-ltab="data">${ic("database")}<span>變數</span></button>
          </div>
          <div class="pane-scroll">
            ${
              state.leftTab === "files"
                ? `<button type="button" class="file-row" id="wbNewFileBtn" style="color:var(--accent-2-text);font-weight:600;margin-bottom:4px;">${ic("plus")}<span>新增檔案</span></button>` +
                  (state.files
                    .map(
                      (f) => `
                  <button type="button" class="file-row${f.path === state.openFilePath ? " on" : ""}" data-file="${esc(f.path)}" title="${esc(f.path)}">
                    ${ic(f.is_dir ? "folder" : "file")}<span>${esc(f.name)}</span>
                  </button>`,
                    )
                    .join("") || `<div class="muted" style="padding:8px 10px;font-size:12.5px;">空目錄</div>`)
                : state.leftTab === "git"
                  ? renderGitTab()
                  : renderDataTab(resolvedPaths)
            }
          </div>
        </aside>

        <!-- Center Editor + Terminal -->
        <section class="wb-center">
          <div class="editor-card">
            <div class="bar-hd">
              <span class="bar-title mono">${ic("file")}<span>${esc(state.openFilePath || "選擇檔案")}</span></span>
              <span style="display:inline-flex;align-items:center;gap:10px;">
                ${
                  state.fileDirty
                    ? `<button type="button" class="btn small" id="wbSaveBtn">${ic("save")}<span>存至遠端</span></button>`
                    : `<span class="sync-pill">已存至遠端</span>`
                }
                <span class="faint mono" style="font-size:11.5px;">${lineCount} 行</span>
              </span>
            </div>
            <div class="editor-body">
              <pre class="line-gutter" id="lineGutter" aria-hidden="true">${gutterNums}</pre>
              <div class="code-stage">
                <pre class="code-hl" id="codeHl" aria-hidden="true">${hlHtml}\n</pre>
                <textarea class="code-area" id="codeEditor" spellcheck="false">${esc(state.openFileContent)}</textarea>
              </div>
            </div>
          </div>

          ${
            state.showTerminal
              ? `
          <div class="term-card">
            <div class="bar-hd">
              <span class="bar-title">
                <span class="mono" style="color:var(--accent-2-text);font-weight:700;">&gt;_</span>
                <span>終端</span>
                ${
                  activeTerm?.tmux_session
                    ? `<span class="pill ok" title="tmux: ${esc(activeTerm.tmux_session)} · 斷網或關閉視窗不中斷">${ic("shield")}tmux 常駐</span>`
                    : ""
                }
              </span>
              <div class="gpu-mini-strip">
                ${gpuMiniHtml}
                <button type="button" class="btn small" id="termTmuxBtn" title="切換背景 tmux 終端（共 ${metric?.active_tmux?.length || 0} 個）">${ic("term")}<span>${esc(activeTerm?.tmux_session || "終端")}</span>${ic("chevron")}</button>
              </div>
            </div>
            <div class="term-output" id="termOutput">${esc((activeTerm?.lines || []).join("\n"))}</div>
            <form class="term-input-row" id="termForm">
              <span class="mono faint">$</span>
              <input class="term-input" id="termInput" placeholder="輸入指令...">
              <button type="submit" class="btn small">執行</button>
            </form>
          </div>`
              : ""
          }
        </section>

        <!-- Right AI Drawer (ONLY opened when toggled via [✦ AI], cyan secondary CTA!) -->
        ${
          state.showAi
            ? `
        <aside class="wb-pane">
          <div class="bar-hd">
            <span class="bar-title">${ic("spark")}<span>AI</span></span>
            <button type="button" class="ghost" id="aiModelPick" style="height:24px;padding:0 6px;font-size:12px;">
              <span>${state.aiKind === "claude" ? "Claude Code" : state.aiKind === "codex" ? "Codex" : "Antigravity"}</span>
              ${ic("chevron")}
            </button>
          </div>
          <div class="ai-bar">
            <div class="seg" style="width:100%;" id="aiModeSeg">
              <button type="button" data-mode="readonly" aria-pressed="${state.aiMode === "readonly"}" style="flex:1;" title="只分析不改檔">唯讀</button>
              <button type="button" data-mode="review" aria-pressed="${state.aiMode === "review"}" style="flex:1;" title="修改前先預覽差異再確認">先預覽</button>
              <button type="button" data-mode="auto_edit" aria-pressed="${state.aiMode === "auto_edit"}" style="flex:1;" title="直接修改檔案，不啟動訓練">直接改</button>
            </div>
          </div>
          <div class="ai-ctx-row">
            <span class="faint" style="font-size:11.5px;margin-right:2px;">參考</span>
            <button type="button" class="ctx-chip${state.aiCtxPlan ? " on" : ""}" data-ctx="plan">${state.aiCtxPlan ? "✓ " : ""}筆記</button>
            <button type="button" class="ctx-chip${state.aiCtxData ? " on" : ""}" data-ctx="data">${state.aiCtxData ? "✓ " : ""}資料</button>
            <button type="button" class="ctx-chip${state.aiCtxDelta ? " on" : ""}" data-ctx="delta">${state.aiCtxDelta ? "✓ " : ""}實驗</button>
          </div>
          <div class="ai-feed" id="aiFeed">
            ${
              state.aiHistory.length
                ? state.aiHistory
                    .map(
                      (item, idx) => `
                  <div class="ai-msg">
                    <div style="font-weight:600;margin-bottom:4px;">${esc(item.prompt)}</div>
                    <div class="muted" style="font-size:12.5px;margin-bottom:6px;">${esc(item.res.summary)}</div>
                    ${
                      item.res.diff_preview
                        ? `<div class="diff-box">${formatDiffHtml(item.res.diff_preview)}</div>
                           <div style="margin-top:8px;display:flex;justify-content:flex-end;gap:6px;">
                             <button type="button" class="btn small" data-dismiss-ai="${idx}">放棄</button>
                             <button type="button" class="btn small accent2" data-commit-ai="1">${ic("check")}<span>套用快照</span></button>
                           </div>`
                        : ""
                    }
                  </div>`,
                    )
                    .join("")
                : `${sampleAiBlock}
                  <div class="ai-prompts">
                    <button type="button" class="ai-suggest" data-q="檢查目前遠端資料夾的檔案結構與資料筆數，整理成摘要讓我記進研究筆記">統計遠端資料筆數與結構</button>
                    ${showSampleAi ? "" : `<button type="button" class="ai-suggest" data-q="補上外部資料集 DATA_EXT_VAL 的推論輸出 JSON">補上外部評測輸出</button>`}
                    ${
                      (state.openFilePath || "").includes("e3")
                        ? `<button type="button" class="ai-suggest" data-q="確認僅唯讀載入 E2 權重並獨立輸出至 runs/E3">確認不覆蓋 E2 權重</button>`
                        : `<button type="button" class="ai-suggest" data-q="檢查這份設定檔的資料路徑與隨機種子">檢查路徑與種子</button>`
                    }
                  </div>`
            }
          </div>
          <form class="ai-compose" id="aiForm">
            <textarea id="aiInput" placeholder="輸入提問或修改需求..."></textarea>
            <div class="ai-compose-foot">
              <span class="faint mono" style="font-size:11px;display:inline-flex;align-items:center;gap:4px;">${ic("file")}${esc(state.openFilePath || "")}</span>
              <button type="submit" class="btn small accent2" ${state.aiBusy ? "disabled" : ""}>${ic("send")}<span>${state.aiBusy ? "執行中" : aiSendLabel}</span></button>
            </div>
          </form>
        </aside>`
            : ""
        }
      </div>`;

    wireViewHeader(main);

    const wbDirBtn = $("#wbChangeDir", main);
    if (wbDirBtn && study) wbDirBtn.onclick = () => showEditStudyBindingDialog(study);

    const newFileBtn = $("#wbNewFileBtn", main);
    if (newFileBtn) {
      newFileBtn.onclick = () => {
        LoreShell.form({
          title: "新增檔案",
          build(body) {
            body.innerHTML = `<div class="f-row" style="margin-bottom:0;"><label>檔案名稱（將建立於 ${esc(activeWorkDir())}）</label><input class="f-in mono" id="nfPath" placeholder="例如：train_e1.py 或 configs/e1.yaml"></div>`;
          },
          actions: [
            { label: "取消" },
            {
              label: "建立",
              primary: true,
              run: async (_dlg, body) => {
                const rel = $("#nfPath", body).value.trim().replace(/^\/+/, "");
                if (!rel) { toast("請輸入檔案名稱", true); return false; }
                const base = activeWorkDir().replace(/\/+$/, "");
                const full = base ? `${base}/${rel}` : rel;
                await api.ideWrite(state.activeHostId, full, "");
                await loadWorkbenchData();
                await openFile(full);
                toast(`已建立 ${rel}`);
              },
            },
          ],
        });
      };
    }

    const wbHostBtn = $("#wbHostPicker", main);
    if (wbHostBtn) {
      wbHostBtn.onclick = (ev) => {
        const items = ov.hosts
          .filter((h) => h.kind !== "nas")
          .map((h) => {
            const m = ov.metrics.find((x) => x.host_id === h.id);
            return {
              icon: h.kind === "local_mac" ? "code" : "layers",
              label: `${h.name}${m?.gpus?.length ? ` · ${m.gpus.length} GPU` : ""}`,
              current: h.id === state.activeHostId,
              run: async () => {
                state.activeHostId = h.id;
                state.openFilePath = null;
                await loadWorkbenchData();
                renderAll();
              },
            };
          });
        items.push("-", { icon: "plus", label: "管理主機", run: () => openConnectStep("hosts") });
        LoreShell.menu(ev.currentTarget, items);
      };
    }

    $("#wbExpPicker", main).onclick = (ev) => {
      const items = exps.map((e) => ({
        icon: e.status === "done" ? "check" : "target",
        label: `${e.id} · ${e.title}${e.status === "done" ? " · 已完成" : ""}`,
        current: e.id === state.activeExpId,
        run: async () => {
          state.activeExpId = e.id;
          state.openFilePath = null;
          if (e.status === "done") toast(`${e.id} 已完成，啟動時將延伸新組 E${exps.length + 1}`);
          await loadWorkbenchData();
          renderMain();
        },
      }));
      items.push("-", { icon: "plus", label: "新實驗", run: showNewExperimentDialog });
      LoreShell.menu(ev.currentTarget, items);
    };

    const missBtn = $("#wbMissingCache", main);
    if (missBtn) missBtn.onclick = () => switchView("datasets");
    const cacheFirstBtn = $("#wbCacheFirstBtn", main);
    if (cacheFirstBtn) cacheFirstBtn.onclick = () => switchView("datasets");

    const saveBtn = $("#wbSaveBtn", main);
    if (saveBtn) saveBtn.onclick = saveCurrentFile;
    $("#wbToggleTerm", main).onclick = () => { state.showTerminal = !state.showTerminal; renderMain(); };
    $("#wbToggleAi", main).onclick = () => { state.showAi = !state.showAi; renderMain(); };
    $("#wbLaunchBtn", main).onclick = () => showLaunchDialog();

    main.querySelectorAll("[data-ltab]").forEach((b) => {
      b.onclick = () => { state.leftTab = b.dataset.ltab; renderMain(); };
    });
    main.querySelectorAll("[data-file]").forEach((b) => {
      b.onclick = () => openFile(b.dataset.file);
    });

    const ed = $("#codeEditor", main);
    const hl = $("#codeHl", main);
    const gut = $("#lineGutter", main);
    if (ed) {
      ed.oninput = () => {
        state.openFileContent = ed.value;
        const wasDirty = state.fileDirty;
        state.fileDirty = true;
        hl.innerHTML = highlightCode(ed.value, state.openFilePath) + "\n";
        const lc = Math.max(1, ed.value.split("\n").length);
        gut.textContent = Array.from({ length: lc }, (_, i) => i + 1).join("\n");
        if (!wasDirty) renderMain();
      };
      ed.onscroll = () => {
        hl.scrollTop = ed.scrollTop;
        hl.scrollLeft = ed.scrollLeft;
        gut.scrollTop = ed.scrollTop;
      };
    }

    const tf = $("#termForm", main);
    if (tf) {
      const execCmd = async (cmd) => {
        if (!cmd.trim()) return;
        try {
          let tid = state.activeTermId;
          if (!tid) {
            const c = await api.createTerm(state.activeHostId, host?.work_root || "");
            state.terminals.push(c);
            tid = c.id;
            state.activeTermId = tid;
          }
          const up = await api.execTerm(tid, cmd);
          state.terminals = state.terminals.map((t) => (t.id === up.id ? up : t));
          renderMain();
          const out = $("#termOutput");
          if (out) out.scrollTop = out.scrollHeight;
        } catch (e) {
          toast(e.message, true);
        }
      };
      tf.onsubmit = (e) => {
        e.preventDefault();
        const inp = $("#termInput", main);
        const cmd = inp.value;
        inp.value = "";
        execCmd(cmd);
      };
      $("#termTmuxBtn", main).onclick = (ev) => {
        const list = metric?.active_tmux || [];
        const items = list.map((s) => ({
          icon: "code",
          label: `接回 ${s}`,
          run: () => execCmd(`tmux attach -t ${s}`),
        }));
        items.push("-", { icon: "refresh", label: "列出全部 (tmux ls)", run: () => execCmd("tmux ls") });
        LoreShell.menu(ev.currentTarget, items);
      };
    }

    const gCommit = $("#gitCommitBtn", main);
    if (gCommit) {
      gCommit.onclick = async () => {
        const msg = $("#gitMsgIn", main).value.trim();
        if (!msg) return toast("請輸入快照說明", true);
        try {
          const r = await api.ideGitCommit(state.activeHostId, "", msg);
          toast(r.message);
          state.gitStatus = await api.ideGitStatus(state.activeHostId);
          renderMain();
        } catch (e) {
          toast(e.message, true);
        }
      };
    }
    const gPush = $("#gitPushBtn", main);
    if (gPush) {
      gPush.onclick = async () => {
        try {
          const r = await api.ideGitPush(state.activeHostId, "");
          toast(r.message);
        } catch (e) {
          toast(e.message, true);
        }
      };
    }

    if (state.showAi) {
      $("#aiModelPick", main).onclick = (ev) => {
        LoreShell.menu(ev.currentTarget, [
          { label: "Claude Code", current: state.aiKind === "claude", run: () => { state.aiKind = "claude"; renderMain(); } },
          { label: "Codex", current: state.aiKind === "codex", run: () => { state.aiKind = "codex"; renderMain(); } },
          { label: "Antigravity", current: state.aiKind === "agy", run: () => { state.aiKind = "agy"; renderMain(); } },
        ]);
      };
      main.querySelectorAll("#aiModeSeg button").forEach((b) => {
        b.onclick = () => { state.aiMode = b.dataset.mode; renderMain(); };
      });
      main.querySelectorAll("[data-ctx]").forEach((b) => {
        b.onclick = () => {
          if (b.dataset.ctx === "plan") state.aiCtxPlan = !state.aiCtxPlan;
          if (b.dataset.ctx === "data") state.aiCtxData = !state.aiCtxData;
          if (b.dataset.ctx === "delta") state.aiCtxDelta = !state.aiCtxDelta;
          renderMain();
        };
      });
      main.querySelectorAll("[data-q]").forEach((b) => {
        b.onclick = () => {
          const inp = $("#aiInput", main);
          if (inp) { inp.value = b.dataset.q; inp.focus(); }
        };
      });
      $("#aiForm", main).onsubmit = async (e) => {
        e.preventDefault();
        const prompt = $("#aiInput", main).value.trim();
        if (!prompt) return;
        state.aiBusy = true;
        renderMain();
        try {
          const res = await api.runAgent({
            kind: state.aiKind,
            host_id: state.activeHostId,
            study_id: state.activeStudyId,
            work_dir: activeWorkDir(),
            prompt,
            safety_mode: state.aiMode === "readonly" ? "plan_read_only" : "workspace_edit",
            include_plan: state.aiCtxPlan,
            include_data_paths: state.aiCtxData,
            include_prev_delta: state.aiCtxDelta,
          });
          state.aiHistory.push({ prompt, res });
          toast("已完成分析");
        } catch (err) {
          toast(err.message, true);
        } finally {
          state.aiBusy = false;
          renderMain();
        }
      };
      const sampleApply = $("#aiSampleApply", main);
      if (sampleApply) {
        sampleApply.onclick = () => {
          if (!state.openFileContent.includes("save_json:")) {
            state.openFileContent = state.openFileContent.replace(/\s*$/, "") + "\nsave_json: runs/E3/metrics.json\n";
            state.fileDirty = true;
          }
          state.aiSampleDismissed = true;
          toast("已套用至編輯器，按「存至遠端」即可寫入");
          renderMain();
        };
      }
      const sampleDismiss = $("#aiSampleDismiss", main);
      if (sampleDismiss) {
        sampleDismiss.onclick = () => {
          state.aiSampleDismissed = true;
          renderMain();
        };
      }
      main.querySelectorAll("[data-dismiss-ai]").forEach((b) => {
        b.onclick = () => {
          const i = Number(b.dataset.dismissAi);
          if (!Number.isNaN(i)) state.aiHistory.splice(i, 1);
          renderMain();
        };
      });
      main.querySelectorAll("[data-commit-ai]").forEach((b) => {
        b.onclick = async () => {
          try {
            const r = await api.ideGitCommit(state.activeHostId, "", `exp: ${state.activeExpId || "next"} AI 修改`);
            toast(r.message);
          } catch (e) {
            toast(e.message, true);
          }
        };
      });
    }
  }

  function renderGitTab() {
    const g = state.gitStatus;
    if (!g || !g.is_repo) return `<div class="muted" style="padding:8px;">尚未綁定版本庫</div>`;
    return `
      <div style="display:flex;flex-direction:column;gap:10px;padding:4px;">
        <div class="mono" style="font-size:12.5px;"><strong>${esc(g.branch)}</strong></div>
        <div style="display:flex;flex-direction:column;gap:4px;">
          ${g.files.map((f) => `<div class="mono" style="font-size:12px;"><strong>${esc(f.code)}</strong> ${esc(f.path)}</div>`).join("") || `<div class="faint">無異動</div>`}
        </div>
        <input class="f-in" id="gitMsgIn" placeholder="快照說明">
        <div style="display:flex;gap:6px;">
          <button type="button" class="btn small" id="gitCommitBtn" style="flex:1;justify-content:center;">存快照</button>
          <button type="button" class="btn small" id="gitPushBtn" style="flex:1;justify-content:center;">推 GitHub</button>
        </div>
      </div>`;
  }

  function renderDataTab(paths) {
    if (!paths.length) return `<div class="muted" style="padding:8px;">無綁定資料集</div>`;
    return paths
      .map(
        (p) => `
      <div style="padding:8px;border:1px solid var(--line);border-radius:8px;margin-bottom:8px;background:var(--surface);">
        <div style="font-weight:600;font-size:13px;">${esc(p.dataset.name)}</div>
        <div class="mono faint" style="font-size:11.5px;margin:3px 0;">$${esc(p.dataset.default_env_var)}</div>
        ${
          p.location
            ? `<div class="mono" style="font-size:11.5px;word-break:break-all;">${esc(p.location.path)}</div>`
            : `<span class="pill warn">未快取</span>`
        }
      </div>`,
      )
      .join("");
  }

  function formatDiffHtml(text) {
    return esc(text)
      .split("\n")
      .filter((l) => !l.startsWith("--- ") && !l.startsWith("+++ ") && !l.startsWith("@@ "))
      .map((l) => {
        if (l.startsWith("+")) return `<span class="diff-add">${l}</span>`;
        if (l.startsWith("-")) return `<span class="diff-del">${l}</span>`;
        return l;
      })
      .join("\n");
  }

  /** The command of the newest run of this experiment, else of the study: he changes it, he does not retype it. */
  function lastRun(expId) {
    const exps = state.studyDetail?.bundle?.experiments || [];
    const own = exps.find((e) => e.id === expId)?.runs || [];
    const all = exps.flatMap((e) => e.runs).sort((a, b) => (a.started_at < b.started_at ? 1 : -1));
    return own[own.length - 1] || all.find((r) => r.status === "done") || all[0] || null;
  }

  function showLaunchDialog(expId) {
    const ov = state.overview;
    const study = state.studyDetail?.bundle?.study;
    const exps = state.studyDetail?.bundle?.experiments || [];
    if (!exps.length) { showNewExperimentDialog(); return; }
    const hosts = ov.hosts.filter((h) => h.kind !== "nas");
    const missing = (state.studyDetail?.resolved_paths || []).filter((p) => !p.location);
    let cur = exps.find((e) => e.id === (typeof expId === "string" ? expId : state.activeExpId)) || exps.find((e) => !e.runs.length) || exps[exps.length - 1];
    let command = lastRun(cur.id)?.command || "";
    const gpus = (hostId) => (hosts.find((h) => h.id === hostId)?.kind === "local_mac" ? [] : ov.metrics.find((m) => m.host_id === hostId)?.gpus || []); // a Mac has one, always used

    LoreShell.form({
      title: "跑實驗",
      build(body) {
        const hostId = hosts.some((h) => h.id === state.activeHostId) ? state.activeHostId : hosts[0]?.id;
        body.innerHTML = `
          ${missing.length ? `<div class="pill warn" style="margin-bottom:10px;">這台主機還沒有 ${esc(missing.map((p) => p.dataset.name).join("、"))}</div>` : ""}
          <div class="f-grid2">
            <div class="f-row"><label for="lnExp">實驗</label><select class="f-in" id="lnExp">${exps.map((e) => `<option value="${esc(e.id)}"${e.id === cur.id ? " selected" : ""}>${esc(e.id)} ${esc(e.title)}</option>`).join("")}</select></div>
            <div class="f-row"><label for="lnHost">主機</label><select class="f-in" id="lnHost">${hosts.map((h) => `<option value="${esc(h.id)}"${h.id === hostId ? " selected" : ""}>${esc(h.name)}</option>`).join("")}</select></div>
            <div class="f-row"><label for="lnGpu">GPU</label><select class="f-in" id="lnGpu"></select></div>
            <div class="f-row"><label for="lnSeed">種子</label><input class="f-in mono" id="lnSeed" type="number" min="0" step="1"></div>
          </div>
          <div class="f-row"><label for="lnCwd">資料夾</label><input class="f-in mono" id="lnCwd" value="${esc(lastRun(cur.id)?.cwd || study?.work_dir || "")}" placeholder="~"></div>
          <div class="f-row"><label for="lnCmd">指令</label><textarea class="f-in mono" id="lnCmd" rows="3" placeholder="python train.py" style="line-height:1.5;font-size:13px;">${esc(command)}</textarea>
            <div class="muted" style="font-size:12.5px;margin-top:5px;">數字寫進 $LORELAB_OUT/metrics.json，跑完會自己收回來</div></div>`;
        const seed = () => { const e = exps.find((x) => x.id === $("#lnExp", body).value); $("#lnSeed", body).value = e.runs.length ? Math.max(...e.runs.map((r) => r.seed)) + 1 : 42; };
        const gpu = () => {
          const list = gpus($("#lnHost", body).value), idle = list.findIndex((g) => (g.util_pct || 0) < 30);
          $("#lnGpu", body).innerHTML = `<option value="">不指定</option>` + list.map((g, i) => `<option value="${i}"${i === idle ? " selected" : ""}>GPU ${i} · 負載 ${Math.round(g.util_pct || 0)}%</option>`).join("");
        };
        $("#lnExp", body).onchange = () => { const box = $("#lnCmd", body), next = lastRun($("#lnExp", body).value)?.command || ""; if (box.value === command) box.value = command = next; seed(); };
        $("#lnHost", body).onchange = gpu;
        seed(); gpu();
      },
      actions: [
        { label: "取消" },
        {
          label: "開始跑", icon: "play", primary: true,
          run: async (_dlg, body) => {
            const cmd = $("#lnCmd", body).value.trim(), g = $("#lnGpu", body).value, eid = $("#lnExp", body).value;
            if (!cmd) { toast("請輸入指令", true); return false; }
            try {
              await api.startRun(state.activeStudyId, eid, { host_id: $("#lnHost", body).value, command: g === "" ? cmd : `CUDA_VISIBLE_DEVICES=${g} ${cmd.replace(/^CUDA_VISIBLE_DEVICES=\S*\s+/, "")}`, cwd: $("#lnCwd", body).value.trim(), seed: Number($("#lnSeed", body).value) || 0 });
            } catch (e) { toast(e.message, true); return false; }
            state.activeExpId = eid;
            toast(`${eid} 開始跑了，關掉 L-Lab 也會繼續`);
            state.view = "experiments";
            await loadAll();
            watchRuns();
          },
        },
      ],
    });
  }

  // ── Runs that are going on: asked every few seconds while one is, and written back by the server ──
  let watching = 0;
  const liveOf = (bundle) => (bundle?.experiments || []).flatMap((e) => e.runs.filter((r) => r.status === "running").map((r) => ({ exp: e, run: r })));
  function watchRuns() {
    clearTimeout(watching);
    watching = setTimeout(async () => {
      if (document.hidden) return watchRuns();
      const before = liveOf(state.studyDetail?.bundle);
      if (!before.length) return;
      let ended = [];
      try {
        const live = new Map((await api.liveRuns()).runs.map((x) => [x.run.id, x.run]));
        for (const { exp, run } of before) {
          const now = live.get(run.id);
          if (now) Object.assign(run, now);
          if (!now || now.status !== "running") ended.push(exp.id);
        }
      } catch (e) { before.forEach(({ run }) => (run.anomaly = `還不知道跑得如何：${e.message}`)); }
      if (ended.length) {
        await loadAll();
        for (const id of new Set(ended)) {
          const r = state.studyDetail?.bundle?.experiments.find((e) => e.id === id)?.runs.at(-1);
          toast(r?.status === "done" ? `${id} 跑完了` : `${id} ${r?.anomaly || "停了"}`, r?.status !== "done" && r?.status !== "stopped");
        }
        window.LoreResearch?.reload?.();
      } else {
        const box = $("#liveRuns");
        if (box) paintLive(box);
      }
      watchRuns();
    }, 4000);
  }
  function since(t) {
    const m = Math.max(0, Math.round((Date.now() - new Date(t)) / 60000));
    return m < 60 ? `${m} 分鐘` : `${Math.floor(m / 60)} 小時 ${m % 60} 分`;
  }
  function paintLive(box) {
    const live = liveOf(state.studyDetail?.bundle);
    box.hidden = !live.length;
    box.innerHTML = live.map(({ exp, run }) => `
      <article class="run-live">
        <div class="run-live-hd">
          <i class="run-pulse" aria-hidden="true"></i>
          <strong class="mono">${esc(exp.id)}</strong><span class="run-live-t">${esc(exp.title)}</span>
          <span class="muted">${esc(state.overview.hosts.find((h) => h.id === run.host_id)?.name || run.host_id)} · 種子 ${run.seed} · 已跑 ${since(run.started_at)}</span>
          <button type="button" class="btn small" data-stop-run="${esc(run.id)}" data-exp="${esc(exp.id)}">停止</button>
        </div>
        ${run.anomaly ? `<div class="run-note">${esc(run.anomaly)}</div>` : ""}
        <button type="button" class="run-log" data-run-log="${esc(run.id)}" title="看完整紀錄">${esc((run.log_excerpt || "").split("\n").slice(-4).join("\n") || "還沒有輸出")}</button>
      </article>`).join("");
    box.querySelectorAll("[data-stop-run]").forEach((b) => (b.onclick = async () => {
      const ok = await LoreShell.ask(b, [`停止 ${b.dataset.exp}？`, "已經寫出的檔案會留著。"], [{ label: "取消", value: false }, { label: "停止", value: true, primary: true }]);
      if (!ok) return;
      b.disabled = true;
      try { await api.stopRun(state.activeStudyId, b.dataset.stopRun); toast(`${b.dataset.exp} 停了`); await loadAll(); } catch (e) { b.disabled = false; toast(e.message, true); }
    }));
    wireLogs(box);
  }
  function wireLogs(el) {
    el.querySelectorAll("[data-run-log]").forEach((b) => (b.onclick = async (e) => {
      e.stopPropagation();
      try {
        const l = await api.runLog(state.activeStudyId, b.dataset.runLog);
        LoreShell.form({ title: "執行紀錄", build(body) { body.innerHTML = `${l.error ? `<div class="pill warn" style="margin-bottom:8px;">${esc(l.error)}</div>` : ""}<pre class="run-log full">${esc(l.text || "沒有輸出")}</pre>`; const p = $("pre", body); requestAnimationFrame(() => (p.scrollTop = p.scrollHeight)); }, actions: [{ label: "關閉", primary: true }] });
      } catch (x) { toast(x.message, true); }
    }));
  }

  // ── The research this study belongs to: its seven stages above the page (/research.js) ──
  let researchIds = null;
  function syncStrip() {
    if (!window.LoreResearch || !researchIds) return;
    const pid = state.view !== "lobby" && state.studyDetail?.bundle?.study?.chron_project_id;
    const open = LoreResearch.asked();
    if (pid && researchIds.has(pid)) { if (open !== pid) LoreResearch.show(pid); }
    else if (open && researchIds.has(open)) LoreResearch.hide();
  }
  async function openStudy(sid, exp) {
    state.activeStudyId = sid;
    state.view = "experiments";
    state.inspectExpId = exp || null;
    await loadAll();
  }
  async function boot() {
    const q = new URLSearchParams(location.search), pid = q.get("research");
    researchIds = new Set((await api.research().catch(() => ({ research: [] }))).research.map((r) => r.id));
    try {
      if (pid && researchIds.has(pid)) await openStudy((await api.researchStudy(pid)).study.id);
      else if (q.get("study")) await openStudy(q.get("study"), q.get("exp"));
      else await loadAll();
    } catch (e) { toast(e.message, true); await loadAll(); }
    window.LoreResearch?.page({
      stage: "experiment", strip: true,
      draw(v, ui) {
        const exps = state.studyDetail?.bundle?.experiments || [], live = liveOf(state.studyDetail?.bundle), todo = exps.find((e) => !e.runs.some((r) => r.status === "done"));
        const st = v.stages.find((x) => x.stage === "experiment");
        const primary = !exps.length ? { label: "加第一個實驗", plain: true, run: showNewExperimentDialog } : live.length || st.pct >= 100 || !todo ? undefined : { label: `跑 ${todo.id}`, plain: true, run: () => showLaunchDialog(todo.id) };
        return { primary };
      },
    });
    watchRuns();
  }

  // ── View 3: Experiments (Unified 01-04 Numbering + Unified Colors + SVG Export)
  function renderExperiments(main) {
    const detail = state.studyDetail;
    if (!detail) {
      main.innerHTML = `${renderViewHeader()}<div class="muted" style="padding:24px;">尚無研究資料</div>`;
      wireViewHeader(main);
      return;
    }
    const { bundle, stats } = detail;
    const latestPlan = bundle.plans[bundle.plans.length - 1];
    const meta = resolveStudyMetrics(bundle, stats);
    const { primaryMetric, primaryUnit, secondaryMetrics, maxRuns, hasCurveData } = meta;
    const baseExpStat = stats.experiments.find((x) => x.exp_id === stats.baseline_exp_id);
    const baseMean = primaryMetric ? (baseExpStat?.metrics?.[primaryMetric]?.mean ?? null) : null;
    const missingOnActive = (detail.resolved_paths || []).filter((p) => !p.location);

    // Compute dynamic 95% CI sparkline scale across all completed experiments
    const ciValues = [];
    if (baseMean != null) ciValues.push(baseMean);
    for (const es of stats.experiments) {
      const pm = primaryMetric ? es.metrics?.[primaryMetric] : null;
      if (pm && pm.ci95_half != null) {
        ciValues.push(pm.mean - pm.ci95_half, pm.mean + pm.ci95_half);
      } else if (pm) {
        ciValues.push(pm.mean);
      }
    }
    const ciRawMin = ciValues.length ? Math.min(...ciValues) : 0;
    const ciRawMax = ciValues.length ? Math.max(...ciValues) : 1;
    const ciPad = Math.max(0.5, (ciRawMax - ciRawMin) * 0.15);
    const ciMinV = ciRawMin - ciPad;
    const ciMaxV = ciRawMax + ciPad;

    const planMetrics = (latestPlan?.metrics_plan || []).filter((m) => String(m || "").trim());
    const planVars = (latestPlan?.variables || []).filter((v) => String(v || "").trim());
    const hasPlan = planMetrics.length > 0 || planVars.length > 0;
    // only the parts that have something in them, numbered as shown
    let part = 0;
    const no = () => `<span class="n">${String(++part).padStart(2, "0")}</span>`;
    const recordTab = bundle.timeline.length ? state.recordTab : "notes";

    main.innerHTML = `
      ${renderViewHeader()}
      <div id="liveRuns" hidden></div>

      ${hasCurveData || hasPlan ? `<div class="exp-top-grid"${hasCurveData && hasPlan ? "" : ' style="grid-template-columns:minmax(0,1fr);"'}>
        ${hasCurveData ? `<section class="blk">
          <div class="blk-head">
            <span class="blk-label">${no()}<span>${primaryMetric ? `訓練曲線 · ${esc(primaryMetric)}${primaryUnit ? ` ${esc(primaryUnit)}` : ""}` : "訓練曲線"}</span></span>
            ${
              hasCurveData
                ? `<div class="blk-acts">
                    ${maxRuns > 1 ? `<span class="faint mono" style="font-size:12px;">${maxRuns} 次重複 ± SD</span>` : ""}
                    <button type="button" class="btn small" id="expExportSvg" title="匯出訓練曲線圖 SVG">${ic("download")}<span>SVG</span></button>
                  </div>`
                : ""
            }
          </div>
          ${renderConfidenceSvgChart(bundle.experiments, primaryMetric, primaryUnit)}
        </section>` : ""}

        ${hasPlan ? `<section class="blk">
          <div class="blk-head">
            <span class="blk-label">${no()}<span>評測準則</span></span>
            <button type="button" class="ghost" id="expGoNotes" style="font-size:12px;">研究筆記 ›</button>
          </div>
          <div class="plan-body" style="margin-top:0;">
            ${
              planMetrics.length
                ? `<div class="plan-chips">${planMetrics.map((m) => `<span class="pill ok">${esc(m)}</span>`).join("")}</div>`
                : ""
            }
            ${planVars.length ? `<ul>${planVars.map((v) => `<li>${esc(v)}</li>`).join("")}</ul>` : ""}
          </div>
        </section>` : ""}
      </div>` : ""}

      <section class="blk accent-top">
        <div class="blk-head">
          <div style="display:flex;align-items:center;gap:10px;">
            <span class="blk-label">${no()}<span>實驗對照</span></span>
            ${stats.baseline_exp_id ? `<span class="faint mono" style="font-size:12px;">基準 ${esc(stats.baseline_exp_id)}</span>` : ""}
          </div>
          <div class="blk-acts">
            ${
              stats.experiments.length
                ? `<button type="button" class="btn small" id="expChronBtn" title="同步里程碑與分數至 L-Chron">${ic("syncArrows")}<span>同步 L-Chron</span></button>
                   <button type="button" class="btn small" id="expExportBtn">${ic("download")}<span>匯出論文</span>${ic("chevron")}</button>`
                : ""
            }
            <button type="button" class="btn small primary" id="expNewBtn">${ic("plus")}<span>新實驗</span></button>
          </div>
        </div>
        ${
          stats.experiments.length
            ? `<div class="table-scroll"><table class="lab-table exp-table">
          <thead>
            <tr>
              <th>#</th>
              <th>實驗</th>
              <th>次數</th>
              <th>${esc(primaryMetric || "主指標")}</th>
              <th>95% CI</th>
              ${secondaryMetrics.map((m) => `<th>${esc(m)}</th>`).join("")}
              <th>Δ 基準</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            ${stats.experiments
              .map((es, idx) => {
                const exp = bundle.experiments.find((x) => x.id === es.exp_id);
                const pm = primaryMetric ? es.metrics?.[primaryMetric] : null;
                const isBase = es.exp_id === stats.baseline_exp_id;
                const isPending = es.done_run_count === 0;
                const isLive = exp?.runs.some((r) => r.status === "running");
                const last = exp?.runs.at(-1);
                const failed = !isLive && ["failed", "interrupted"].includes(last?.status) ? last : null;
                const selected = state.inspectExpId === es.exp_id;

                return `
                  <tr class="clickable${selected ? " selected" : ""}" data-inspect="${esc(es.exp_id)}">
                    <td>
                      <div class="dag-cell">
                        ${renderLineageSvgCell(idx, stats.experiments.length, isBase, isPending)}
                        <strong class="mono">${esc(es.exp_id)}</strong>
                      </div>
                    </td>
                    <td style="min-width:200px;">
                      <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;font-weight:600;">
                        <span>${esc(es.title)}</span>
                        ${isLive ? `<span class="pill ok">執行中</span>` : failed ? `<button type="button" class="pill warn" data-run-log="${esc(failed.id)}" title="${esc(failed.anomaly || "")}">${failed.status === "failed" ? "失敗" : "中斷"}，看紀錄</button>` : isPending ? `<span class="pill warn">${missingOnActive.length ? "待同步" : "待執行"}</span>` : ""}
                      </div>
                      <div class="muted" style="font-size:12px;">${esc(exp?.change || "")}</div>
                    </td>
                    <td class="mono">${es.done_run_count}</td>
                    <td class="mono" style="white-space:nowrap;">
                      ${isPending || es.primary_display === "?" ? `<span class="faint">—</span>` : `<strong>${esc(es.primary_display)}</strong>`}
                    </td>
                    <td>
                      ${
                        !isPending && pm?.ci95_half != null && baseMean != null
                          ? renderCiSpark(pm.mean - pm.ci95_half, pm.mean, pm.mean + pm.ci95_half, baseMean, pm.formatted_ci95, ciMinV, ciMaxV, exp?.higher_is_better !== false)
                          : `<span class="faint">—</span>`
                      }
                    </td>
                    ${secondaryMetrics
                      .map((mk) => {
                        const sm = es.metrics?.[mk];
                        const baseSm = baseExpStat?.metrics?.[mk];
                        if (!sm) return `<td class="mono" style="white-space:nowrap;"><span class="faint">—</span></td>`;
                        const lowerBetter = isLowerBetterMetric(mk);
                        const improved = !isBase && baseSm && (lowerBetter ? sm.mean < baseSm.mean : sm.mean > baseSm.mean);
                        const delta = !isBase && baseSm ? sm.mean - baseSm.mean : null;
                        const formatted = formatMetricValue(sm.mean, mk, primaryMetric, primaryUnit);
                        const unit = metricUnitFor(mk, primaryMetric, primaryUnit);
                        const deltaStr = delta != null && mk.toLowerCase().includes("latency")
                          ? ` <span class="faint" style="margin-left:4px;">${delta >= 0 ? "+" : ""}${delta.toFixed(1)}${unit ? ` ${unit}` : ""}</span>`
                          : "";
                        return `<td class="mono" style="white-space:nowrap;"><span style="${improved ? "color:var(--ok);font-weight:600;" : ""}">${esc(formatted)}</span>${deltaStr}</td>`;
                      })
                      .join("")}
                    <td class="mono" style="white-space:nowrap;">
                      ${
                        isBase
                          ? `<span class="faint">基準</span>`
                          : isPending
                            ? `<span class="faint">—</span>`
                            : es.vs_baseline
                              ? `<span style="display:inline-flex;align-items:center;gap:6px;">
                                  <strong>${esc(es.vs_baseline.formatted_delta)}</strong>
                                  ${es.vs_baseline.p_value_t != null ? `<span class="pill ${es.vs_baseline.significant_005 ? "ok" : ""}">p ${es.vs_baseline.p_value_t < 0.0001 ? "&lt; 0.0001" : `= ${es.vs_baseline.p_value_t.toFixed(4)}`}</span>` : ""}
                                </span>`
                              : `<span class="faint">—</span>`
                      }
                    </td>
                    <td style="white-space:nowrap;text-align:right;">
                      ${
                        isLive ? "" : isPending
                          ? missingOnActive.length
                            ? `<button type="button" class="btn small accent-outline" data-go-ds="1">${ic("syncArrows")}<span>同步資料</span></button>`
                            : `<button type="button" class="btn small accent-outline" data-run-exp="${esc(es.exp_id)}">${ic("play")}<span>啟動</span></button>`
                          : `<button type="button" class="btn small" data-run-exp="${esc(es.exp_id)}" aria-label="再跑" title="再跑（換一個種子）">${ic("refresh")}</button>
                             <button type="button" class="btn small" data-fork-exp="${esc(es.exp_id)}" aria-label="延伸新組" title="延伸新組">${ic("branch")}</button>`
                      }
                      <span class="row-chev" aria-hidden="true">›</span>
                    </td>
                  </tr>`;
              })
              .join("")}
          </tbody>
        </table></div>`
            : `<div class="muted" style="padding:12px 0 4px;">尚未建立實驗組，建立並設定指標後將自動呈現對照表</div>`
        }
      </section>

      <section class="blk">
        <div class="blk-head">
          <div style="display:flex;align-items:center;gap:12px;">
            <span class="blk-label">${no()}<span>${bundle.timeline.length ? "紀錄" : "反思"}</span></span>
            ${bundle.timeline.length ? `<div class="seg" id="recSeg">
              <button type="button" data-rtab="timeline" aria-pressed="${recordTab === "timeline"}">時間線</button>
              <button type="button" data-rtab="notes" aria-pressed="${recordTab === "notes"}">反思</button>
            </div>` : ""}
          </div>
          ${recordTab === "notes" ? `<button type="button" class="btn small" id="addNoteBtn">${ic("plus")}<span>記一筆</span></button>` : ""}
        </div>
        ${
          recordTab === "timeline"
            ? bundle.timeline
                .map(
                  (t) => `
              <div style="display:grid;grid-template-columns:56px 1fr;gap:10px;padding:8px 0;border-bottom:1px solid var(--line);">
                <span class="mono faint">#${t.step}</span>
                <div>
                  <strong>${esc(t.what)}</strong>
                  <div class="muted" style="font-size:13px;">${esc(t.observed)} → ${esc(t.changed)}</div>
                </div>
              </div>`,
                )
                .join("")
            : bundle.thoughts
                .map(
                  (th) => `
              <div style="padding:8px 0;border-bottom:1px solid var(--line);display:flex;justify-content:space-between;gap:12px;">
                <span>${esc(th.text)}</span>
                <span style="display:flex;gap:4px;">${th.about.map((a) => `<span class="pill plain mono">${esc(a)}</span>`).join("")}</span>
              </div>`,
                )
                .join("")
        }
      </section>

      ${state.inspectExpId ? renderExperimentDrawer(bundle, stats, state.inspectExpId) : ""}`;

    wireViewHeader(main);
    const goNotes = $("#expGoNotes", main);
    if (goNotes) goNotes.onclick = () => switchView("overview");
    $("#expNewBtn", main).onclick = showNewExperimentDialog;
    paintLive($("#liveRuns", main));
    wireLogs(main);
    const exportCurveSvg = () => {
      const svg = main.querySelector(".chart-svg");
      if (!svg) return;
      const blob = new Blob([svg.outerHTML], { type: "image/svg+xml" });
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = `${bundle.study.id}_curve.svg`;
      a.click();
      toast("已匯出訓練曲線 SVG");
    };
    const exportSvgBtn = $("#expExportSvg", main);
    if (exportSvgBtn) exportSvgBtn.onclick = exportCurveSvg;
    const chronBtn = $("#expChronBtn", main);
    if (chronBtn) {
      chronBtn.onclick = async () => {
        try {
          const r = await api.syncChron(bundle.study.id, bundle.study.chron_project_id, null);
          toast(r.report?.message || r.message || "已同步至 L-Chron");
        } catch (e) {
          toast(e.message, true);
        }
      };
    }
    const expExportBtn = $("#expExportBtn", main);
    if (expExportBtn) {
      expExportBtn.onclick = (ev) => {
        LoreShell.menu(ev.currentTarget, [
          { icon: "code", label: "複製 LaTeX 表格", run: () => copyLatexTable(bundle, stats) },
          { icon: "download", label: "下載 L-Paper (.lore.json)", run: () => exportLoreJsonDialog(bundle.study.id) },
          { icon: "download", label: "下載訓練曲線圖 (SVG)", run: exportCurveSvg },
          { icon: "copy", label: "複製 Markdown 表格", run: () => copyMarkdownTable(bundle, stats) },
        ]);
      };
    }

    main.querySelectorAll("#recSeg button").forEach((b) => {
      b.onclick = () => { state.recordTab = b.dataset.rtab; renderMain(); };
    });
    const noteBtn = $("#addNoteBtn", main);
    if (noteBtn) noteBtn.onclick = showAddNoteDialog;

    main.querySelectorAll("tr[data-inspect]").forEach((tr) => {
      tr.onclick = (e) => {
        if (e.target.closest("button")) return;
        state.inspectExpId = tr.dataset.inspect;
        renderMain();
      };
    });
    main.querySelectorAll("[data-go-ds]").forEach((b) => {
      b.onclick = () => switchView("datasets");
    });
    main.querySelectorAll("[data-run-exp]").forEach((b) => {
      b.onclick = () => showLaunchDialog(b.dataset.runExp);
    });
    main.querySelectorAll("[data-fork-exp]").forEach((b) => {
      b.onclick = () => showForkDialog(bundle.study.id, b.dataset.forkExp);
    });

    const closeDrw = $("#closeExpDrawer", main);
    if (closeDrw) closeDrw.onclick = () => { state.inspectExpId = null; renderMain(); };
    const backdrop = $("#expDrawerBackdrop", main);
    if (backdrop) {
      backdrop.onclick = (e) => {
        if (e.target === backdrop) { state.inspectExpId = null; renderMain(); }
      };
    }
    const drwLaunch = $("#drwLaunch", main);
    if (drwLaunch) drwLaunch.onclick = () => { const id = state.inspectExpId; state.inspectExpId = null; renderMain(); showLaunchDialog(id); };
    const drwRun = $("#drwGoWb", main);
    if (drwRun) {
      drwRun.onclick = async () => {
        state.activeExpId = state.inspectExpId;
        state.inspectExpId = null;
        state.openFilePath = null;
        await switchView("workbench");
      };
    }
    const drwFork = $("#drwFork", main);
    if (drwFork) {
      drwFork.onclick = () => {
        const id = state.inspectExpId;
        state.inspectExpId = null;
        showForkDialog(bundle.study.id, id);
      };
    }
  }

  // Connected lineage stem: E1 = cyan (--accent-2-text), E2 = emerald (--ok), E3 = amber hollow (--warn)
  function renderLineageSvgCell(idx, total, isBase, isPending) {
    const topLine = idx > 0 ? `<line x1="11" y1="0" x2="11" y2="21" stroke="var(--line-strong)" stroke-width="1.8" ${isPending ? 'stroke-dasharray="3 2"' : ""}/>` : "";
    const botLine = idx < total - 1 ? `<line x1="11" y1="31" x2="11" y2="52" stroke="var(--line-strong)" stroke-width="1.8" ${idx === total - 2 ? 'stroke-dasharray="3 2"' : ""}/>` : "";
    const node = isPending
      ? `<circle cx="11" cy="26" r="5" fill="var(--panel)" stroke="var(--warn)" stroke-width="2.2"/>`
      : `<circle cx="11" cy="26" r="5" fill="${isBase ? "var(--series-base)" : "var(--ok)"}"/>`;
    return `<svg class="dag-svg" viewBox="0 0 22 52">${topLine}${botLine}${node}</svg>`;
  }

  function isLowerBetterMetric(key) {
    const k = String(key || "").toLowerCase();
    return /(hd95|loss|err|error|mae|mse|rmse|latency|time|wer|cer|perplexity|ppl|fid|延遲)/.test(k);
  }

  function metricUnitFor(key, primaryMetric, primaryUnit) {
    if (key && primaryMetric && key === primaryMetric) return primaryUnit || "";
    const k = String(key || "").toLowerCase();
    if (k === "hd95") return "mm";
    if (k === "latency" || k === "延遲") return "ms";
    return "";
  }

  function formatMetricValue(val, key, primaryMetric, primaryUnit, decimals) {
    if (typeof val !== "number" || !Number.isFinite(val)) return "—";
    const unit = metricUnitFor(key, primaryMetric, primaryUnit);
    const dec = decimals ?? (unit === "ms" ? 1 : 2);
    if (!unit) return val.toFixed(dec);
    if (unit === "%") return `${val.toFixed(dec)}%`;
    return `${val.toFixed(dec)} ${unit}`;
  }

  function resolveStudyMetrics(bundle, stats) {
    const exps = bundle.experiments || [];
    const baseExp = exps.find((e) => e.id === stats.baseline_exp_id) || exps[0];
    let primaryMetric = (baseExp?.primary_metric || "").trim();
    let primaryUnit = (baseExp?.primary_unit || "").trim();

    const seenKeys = [];
    for (const es of stats.experiments || []) {
      for (const k of Object.keys(es.metrics || {})) {
        if (!seenKeys.includes(k)) seenKeys.push(k);
      }
    }
    if (!primaryMetric && seenKeys.length) {
      primaryMetric = seenKeys[0];
    }
    const secondaryMetrics = seenKeys.filter((k) => k !== primaryMetric);

    let maxRuns = 0;
    let hasCurveData = false;
    for (const e of exps) {
      const doneCount = (e.runs || []).length;
      if (doneCount > maxRuns) maxRuns = doneCount;
      for (const r of e.runs || []) {
        for (const pt of r.metrics_history || []) {
          const vals = pt.values || {};
          const v = primaryMetric ? vals[primaryMetric] : Object.values(vals).find((n) => typeof n === "number");
          if (typeof v === "number") { hasCurveData = true; break; }
        }
        if (hasCurveData) break;
      }
    }

    return { primaryMetric, primaryUnit, secondaryMetrics, maxRuns, hasCurveData };
  }

  // Enlarged 122px 95% CI horizontal forest sparkline (dynamic domain!)
  function renderCiSpark(lo, mean, hi, baseMean, label, minV, maxV, higherIsBetter = true) {
    const span = Math.max(1e-6, maxV - minV);
    const x = (v) => Math.max(4, Math.min(118, ((v - minV) / span) * 114 + 4));
    const bx = x(baseMean), lx = x(lo), mx = x(mean), hx = x(hi);
    const better = higherIsBetter ? mean > baseMean : mean < baseMean;
    const col = better ? "var(--ok)" : "var(--series-base)";
    return `
      <div class="ci-cell" title="95% CI ${esc(label)}">
        <svg class="ci-svg" viewBox="0 0 122 16">
          <line x1="4" y1="8" x2="118" y2="8" stroke="var(--line)" stroke-width="1"/>
          <line x1="${bx.toFixed(1)}" y1="1" x2="${bx.toFixed(1)}" y2="15" stroke="var(--faint)" stroke-dasharray="2 2" stroke-width="1.2"/>
          <line x1="${lx.toFixed(1)}" y1="8" x2="${hx.toFixed(1)}" y2="8" stroke="${col}" stroke-width="2.6"/>
          <line x1="${lx.toFixed(1)}" y1="4" x2="${lx.toFixed(1)}" y2="12" stroke="${col}" stroke-width="1.8"/>
          <line x1="${hx.toFixed(1)}" y1="4" x2="${hx.toFixed(1)}" y2="12" stroke="${col}" stroke-width="1.8"/>
          <circle cx="${mx.toFixed(1)}" cy="8" r="3.4" fill="${col}"/>
        </svg>
        <span class="mono faint" style="font-size:11px;white-space:nowrap;">${esc(label)}</span>
      </div>`;
  }

  // Unified Color Chart (E1 = --series-base dashed, E2+ = --ok solid) with dynamic Y-axis and metric key
  function renderConfidenceSvgChart(experiments, primaryMetric = "", primaryUnit = "") {
    let metricKey = primaryMetric;
    if (!metricKey) {
      outer: for (const e of experiments || []) {
        for (const r of e.runs || []) {
          for (const pt of r.metrics_history || []) {
            const found = Object.entries(pt.values || {}).find(([, v]) => typeof v === "number");
            if (found) { metricKey = found[0]; break outer; }
          }
        }
      }
    }
    const series = (experiments || [])
      .map((e, idx) => {
        const byStep = new Map();
        for (const r of e.runs || []) {
          for (const pt of r.metrics_history || []) {
            const v = metricKey ? pt.values?.[metricKey] : undefined;
            if (typeof v !== "number") continue;
            if (!byStep.has(pt.step)) byStep.set(pt.step, []);
            byStep.get(pt.step).push(v);
          }
        }
        const pts = [...byStep.entries()]
          .sort((a, b) => a[0] - b[0])
          .map(([step, arr]) => {
            const mean = arr.reduce((a, b) => a + b, 0) / arr.length;
            const sd = arr.length > 1
              ? Math.sqrt(arr.reduce((a, b) => a + (b - mean) ** 2, 0) / (arr.length - 1))
              : 0;
            return { step, mean, sd };
          });
        return { id: e.id, title: e.title, idx, pts };
      })
      .filter((s) => s.pts.length > 0);

    if (!series.length) return `<div class="muted">完成訓練後繪製曲線</div>`;

    const W = 640, H = 246, padL = 52, padR = 58, padT = 16, padB = 38;
    const plotW = W - padL - padR, plotH = H - padT - padB;
    const allSteps = series.flatMap((s) => s.pts.map((p) => p.step));
    const minX = Math.min(...allSteps), maxX = Math.max(...allSteps, minX + 1);
    const allY = series.flatMap((s) => s.pts.flatMap((p) => [p.mean - p.sd, p.mean + p.sd]));
    const rawMinY = Math.min(...allY), rawMaxY = Math.max(...allY);
    const spanY = Math.max(1e-3, rawMaxY - rawMinY);
    const stepTick = Math.pow(10, Math.floor(Math.log10(spanY / 4))) || 1;
    const niceStep = spanY / stepTick > 8 ? stepTick * 2 : spanY / stepTick > 4 ? stepTick : stepTick / 2;
    const minY = Math.floor((rawMinY - spanY * 0.08) / niceStep) * niceStep;
    const maxY = Math.ceil((rawMaxY + spanY * 0.08) / niceStep) * niceStep;
    const xOf = (step) => padL + ((step - minX) / Math.max(1, maxX - minX)) * plotW;
    const yOf = (v) => padT + plotH - ((v - minY) / Math.max(1e-6, maxY - minY)) * plotH;
    const unitSuffix = primaryUnit === "%" ? "%" : "";

    const yTicks = [];
    for (let i = 0; i <= 4; i++) {
      yTicks.push(minY + ((maxY - minY) * i) / 4);
    }
    const yDec = Math.abs(maxY - minY) < 2 ? 2 : Math.abs(maxY - minY) < 10 ? 1 : 0;

    const grid = yTicks
      .map((v, idx) => {
        const y = yOf(v);
        return `<line x1="${padL}" y1="${y.toFixed(1)}" x2="${W - padR}" y2="${y.toFixed(1)}" stroke="var(--line)" stroke-dasharray="${idx === 0 ? "" : "3 4"}"/>
                <text x="${padL - 8}" y="${(y + 4).toFixed(1)}" text-anchor="end" fill="var(--faint)" font-size="11.5" font-family="var(--mono)">${v.toFixed(yDec)}${unitSuffix}</text>`;
      })
      .join("");

    const xTicks = [...new Set(allSteps)]
      .sort((a, b) => a - b)
      .map((s) => `<text x="${xOf(s).toFixed(1)}" y="${H - 16}" text-anchor="middle" fill="var(--faint)" font-size="11.5" font-family="var(--mono)">${s}</text>`)
      .join("");

    const layers = series
      .map((s) => {
        const col = s.idx === 0 ? "var(--series-base)" : "var(--ok)";
        const dash = s.idx === 0 ? 'stroke-dasharray="6 4"' : "";
        const upper = s.pts.map((p) => `${xOf(p.step).toFixed(1)},${yOf(p.mean + p.sd).toFixed(1)}`);
        const lower = [...s.pts].reverse().map((p) => `${xOf(p.step).toFixed(1)},${yOf(p.mean - p.sd).toFixed(1)}`);
        const ribbon = `<polygon points="${[...upper, ...lower].join(" ")}" fill="${col}" fill-opacity="0.22"/>`;
        const line = `<polyline points="${s.pts.map((p) => `${xOf(p.step).toFixed(1)},${yOf(p.mean).toFixed(1)}`).join(" ")}" fill="none" stroke="${col}" stroke-width="2.6" ${dash} stroke-linecap="round" stroke-linejoin="round"/>`;
        const dots = s.pts.map((p) => `<circle cx="${xOf(p.step).toFixed(1)}" cy="${yOf(p.mean).toFixed(1)}" r="3.4" fill="${col}"/>`).join("");
        const last = s.pts[s.pts.length - 1];
        const endLbl = `<text x="${(xOf(last.step) + 7).toFixed(1)}" y="${(yOf(last.mean) + 4).toFixed(1)}" fill="${col}" font-size="12" font-weight="700" font-family="var(--mono)">${last.mean.toFixed(1)}${unitSuffix}</text>`;
        return ribbon + line + dots + endLbl;
      })
      .join("");

    return `
      <svg class="chart-svg" viewBox="0 0 ${W} ${H}">
        ${grid}
        ${xTicks}
        <text x="${padL + plotW / 2}" y="${H - 2}" text-anchor="middle" fill="var(--faint)" font-size="11.5">Epoch</text>
        ${layers}
      </svg>
      <div class="chart-legend">
        ${series.map((s) => `<span class="leg-item"><i class="leg-sw ${s.idx === 0 ? "dash" : "solid"}"></i><strong>${esc(s.id)}</strong> ${esc(s.title)}</span>`).join("")}
      </div>`;
  }

  function renderExperimentDrawer(bundle, stats, expId) {
    const exp = bundle.experiments.find((e) => e.id === expId);
    const es = stats.experiments.find((e) => e.exp_id === expId);
    if (!exp || !es) return "";
    const base = stats.experiments.find((e) => e.exp_id === stats.baseline_exp_id);
    const primaryMetric = (exp.primary_metric || "").trim() || Object.keys(es.metrics || {})[0] || "";
    const primaryUnit = (exp.primary_unit || "").trim();
    const metricKeys = [];
    if (primaryMetric) metricKeys.push(primaryMetric);
    for (const k of Object.keys(es.metrics || {})) {
      if (!metricKeys.includes(k)) metricKeys.push(k);
    }
    for (const r of exp.runs || []) {
      for (const k of Object.keys(r.final_metrics || {})) {
        if (!metricKeys.includes(k)) metricKeys.push(k);
      }
    }
    const secondaryKeys = metricKeys.filter((k) => k !== primaryMetric);
    const baseExp = bundle.experiments.find((e) => e.id === stats.baseline_exp_id);
    const baseCfg = baseExp?.runs?.[0]?.config || {};
    const sha = exp.runs[0]?.git_sha || "—";
    const cfgEntries = Object.entries(exp.runs[0]?.config || {});
    const isDone = exp.runs.length > 0;

    return `
      <div class="exp-drawer-backdrop" id="expDrawerBackdrop">
        <aside class="exp-drawer" role="dialog" aria-label="${esc(exp.id)} 明細">
          <div class="exp-drawer-hd">
            <div>
              <div style="display:flex;align-items:center;gap:8px;">
                <strong class="mono" style="font-size:16px;">${esc(exp.id)}</strong>
                <span class="pill plain mono">${ic("branch")}${esc(sha)}</span>
              </div>
              <div style="font-weight:700;margin-top:2px;">${esc(exp.title)}</div>
            </div>
            <button type="button" class="ico small" id="closeExpDrawer" aria-label="關閉">${ic("x")}</button>
          </div>
          <div class="exp-drawer-body">
            <div>
              <div class="faint" style="font-size:12px;margin-bottom:4px;">改動</div>
              <div>${esc(exp.change || "—")}</div>
            </div>

            ${
              isDone
                ? `
            <div class="plan-chips">
              ${
                es.vs_baseline
                  ? `<span class="pill ok">${primaryMetric ? `${esc(primaryMetric)} ` : ""}${esc(es.vs_baseline.formatted_delta)}</span>`
                  : es.primary_display && es.primary_display !== "?"
                    ? `<span class="pill">${primaryMetric ? `${esc(primaryMetric)} ` : ""}${esc(es.primary_display)}</span>`
                    : ""
              }
              ${secondaryKeys
                .map((mk) => {
                  const sm = es.metrics?.[mk];
                  const bsm = base?.metrics?.[mk];
                  if (!sm || !bsm || exp.id === stats.baseline_exp_id) return "";
                  const d = sm.mean - bsm.mean;
                  const lowerBetter = isLowerBetterMetric(mk);
                  const good = lowerBetter ? d < 0 : d > 0;
                  const unit = metricUnitFor(mk, primaryMetric, primaryUnit);
                  const dec = unit === "ms" ? 1 : 2;
                  return `<span class="pill ${good ? "ok" : ""}">${esc(mk)} ${d >= 0 ? "+" : ""}${d.toFixed(dec)}${unit ? ` ${esc(unit)}` : ""}</span>`;
                })
                .join("")}
            </div>
            ${
              metricKeys.length
                ? `<div>
              <div class="faint" style="font-size:12px;margin-bottom:6px;">種子</div>
              <table class="lab-table">
                <thead><tr><th>種子</th>${metricKeys.map((k) => `<th>${esc(k)}</th>`).join("")}</tr></thead>
                <tbody>
                  ${exp.runs
                    .map(
                      (r) => `
                    <tr>
                      <td class="mono">${r.seed}${r.tmux_session?.startsWith("lab_") ? ` <button type="button" class="ghost" data-run-log="${esc(r.id)}" style="height:22px;">${{ done: "紀錄", running: "執行中", failed: "失敗", interrupted: "中斷", stopped: "停掉的" }[r.status] || "紀錄"}</button>` : ""}</td>
                      ${metricKeys
                        .map((k, ki) => {
                          const txt = formatMetricValue(r.final_metrics?.[k], k, primaryMetric, primaryUnit);
                          return `<td class="mono">${ki === 0 ? `<strong>${esc(txt)}</strong>` : esc(txt)}</td>`;
                        })
                        .join("")}
                    </tr>`,
                    )
                    .join("")}
                </tbody>
              </table>
            </div>`
                : ""
            }
            <div>
              <div class="faint" style="font-size:12px;margin-bottom:6px;">超參數</div>
              <div class="kv-grid">
                ${cfgEntries
                  .map(([k, v]) => {
                    const isDiff = exp.id !== stats.baseline_exp_id && String(baseCfg[k]) !== String(v);
                    const hasBase = baseCfg[k] !== undefined;
                    const diffText = hasBase ? `${baseCfg[k]} → ${v}` : `新增 ${v}`;
                    const isWide = isDiff && diffText.length > 14;
                    return `<div class="kv-box${isDiff ? " changed" : ""}${isWide ? " wide" : ""}">
                      <span>${esc(k)}</span>
                      ${
                        isDiff
                          ? `<span class="kv-diff"><span class="faint">${hasBase ? `${esc(String(baseCfg[k]))} →` : "新增"}</span><strong>${esc(String(v))}</strong></span>`
                          : `<strong>${esc(String(v))}</strong>`
                      }
                    </div>`;
                  })
                  .join("")}
              </div>
            </div>`
                : `<div class="pill warn">待執行</div>`
            }

            <div style="margin-top:auto;display:flex;gap:8px;">
              ${
                isDone
                  ? `<button type="button" class="btn" id="drwGoWb" style="flex:1;justify-content:center;">${ic("code")}<span>工作台</span></button>
                     <button type="button" class="btn primary" id="drwFork" style="flex:1;justify-content:center;">${ic("branch")}<span>延伸新組</span></button>`
                  : `<button type="button" class="btn primary" id="drwLaunch" style="flex:1;justify-content:center;">${ic("play")}<span>跑實驗</span></button>`
              }
            </div>
          </div>
        </aside>
      </div>`;
  }

  function copyLatexTable(bundle, stats) {
    const { primaryMetric, primaryUnit, secondaryMetrics } = resolveStudyMetrics(bundle, stats);
    const cols = [...(primaryMetric ? [primaryMetric] : []), ...secondaryMetrics];
    const colAlign = "ll" + "c".repeat(Math.max(1, cols.length));
    const headerCells = (cols.length ? cols : ["Metric"]).map((k) => {
      const unit = metricUnitFor(k, primaryMetric, primaryUnit);
      const texUnit = unit === "%" ? "\\%" : unit;
      return texUnit ? `${k} (${texUnit})` : k;
    });
    const rows = stats.experiments.map((es) => {
      const pend = es.done_run_count === 0;
      const cells = (cols.length ? cols : [primaryMetric]).map((k, idx) => {
        if (pend) return "?";
        if (idx === 0) return es.primary_display.replace("±", "$\\pm$").replace("%", "");
        const sm = es.metrics?.[k];
        if (!sm) return "?";
        const unit = metricUnitFor(k, primaryMetric, primaryUnit);
        return sm.mean.toFixed(unit === "ms" ? 1 : 2);
      });
      return `${es.exp_id} & ${es.title} & ${cells.join(" & ")} \\\\`;
    });
    const tex = [
      "\\begin{table}[t]",
      "\\centering",
      `\\caption{${bundle.study.name}}`,
      `\\begin{tabular}{${colAlign}}`,
      "\\toprule",
      `ID & Method & ${headerCells.join(" & ")} \\\\`,
      "\\midrule",
      ...rows,
      "\\bottomrule",
      "\\end{tabular}",
      "\\end{table}",
    ].join("\n");
    navigator.clipboard?.writeText(tex).catch(() => {});
    LoreShell.form({
      title: "LaTeX 表格 · booktabs",
      build(body) {
        body.innerHTML = `<div class="diff-box" style="max-height:320px;">${esc(tex)}</div>`;
      },
      actions: [
        { label: "複製", icon: "copy", primary: true, run: () => { navigator.clipboard?.writeText(tex).catch(() => {}); toast("已複製 LaTeX"); } },
        { label: "關閉" },
      ],
    });
  }

  function copyMarkdownTable(bundle, stats) {
    const { primaryMetric, primaryUnit, secondaryMetrics } = resolveStudyMetrics(bundle, stats);
    const cols = [...(primaryMetric ? [primaryMetric] : []), ...secondaryMetrics];
    const headerCols = (cols.length ? cols : ["主指標"]).map((k) => {
      const unit = metricUnitFor(k, primaryMetric, primaryUnit);
      return unit ? `${k} (${unit})` : k;
    });
    const lines = [
      `| # | 實驗 | ${headerCols.join(" | ")} |`,
      `|---|---|${headerCols.map(() => "---").join("|")}|`,
      ...stats.experiments.map((es) => {
        const p = es.done_run_count === 0;
        const cells = (cols.length ? cols : [primaryMetric]).map((k, idx) => {
          if (p) return "?";
          if (idx === 0) return es.primary_display;
          const sm = es.metrics?.[k];
          if (!sm) return "?";
          const unit = metricUnitFor(k, primaryMetric, primaryUnit);
          return sm.mean.toFixed(unit === "ms" ? 1 : 2);
        });
        return `| ${es.exp_id} | ${es.title} | ${cells.join(" | ")} |`;
      }),
    ].join("\n");
    navigator.clipboard?.writeText(lines).catch(() => {});
    toast("已複製 Markdown 表格");
  }

  async function exportLoreJsonDialog(studyId) {
    try {
      const exported = await api.exportLoreJson(studyId);
      const pretty = JSON.stringify(exported.record, null, 2);
      LoreShell.form({
        title: `L-Paper · ${exported.filename}`,
        build(body) {
          body.innerHTML = `
            <div class="plan-chips" style="margin-bottom:8px;">
              <span class="pill ok">✓ 格式通過</span>
              <span class="pill">${exported.record.experiments.length} 組實驗</span>
              ${exported.check.filled.length ? `<span class="pill warn">${exported.check.filled.length} 處補 999</span>` : ""}
            </div>
            ${[...exported.check.filled.map((x) => `${x} → 999`), ...exported.check.notes].map((x) => `<div class="muted" style="font-size:13.5px;line-height:1.7;">${esc(x)}</div>`).join("")}
            <div class="diff-box" style="max-height:300px;">${esc(pretty)}</div>`;
        },
        actions: [
          {
            label: "下載",
            icon: "download",
            primary: true,
            run: () => {
              const blob = new Blob([pretty], { type: "application/json" });
              const a = document.createElement("a");
              a.href = URL.createObjectURL(blob);
              a.download = exported.filename;
              a.click();
              toast(`已下載 ${exported.filename}`);
            },
          },
          { label: "關閉" },
        ],
      });
    } catch (e) {
      toast(e.message, true);
    }
  }

  // ── View 4: Datasets (SAME Mac — GPU — NAS order as Overview! Zero reticle overlap!)
  function renderDatasets(main) {
    const data = state.datasetsData;
    if (!data) {
      main.innerHTML = `${renderViewHeader()}<div class="muted">載入中…</div>`;
      wireViewHeader(main);
      return;
    }
    const { datasets, locations, hosts } = data;
    const ovMetrics = state.overview?.metrics || [];
    const nasHost = hosts.find((h) => h.kind === "nas");
    const gpuHosts = hosts.filter((h) => h.kind === "gpu_server");
    const mainGpu = gpuHosts[0];
    const macHost = hosts.find((h) => h.kind === "local_mac");
    const hostName = (id) => hosts.find((h) => h.id === id)?.name || id;
    const gpuMetric = mainGpu && ovMetrics.find((m) => m.host_id === mainGpu.id);
    const gpuFree = fmtDiskFree(gpuMetric);

    const hasPendingSync = datasets.some((ds) => {
      const dsLocs = locations.filter((l) => l.dataset_id === ds.id);
      return dsLocs.some((l) => l.role === "archive") && !dsLocs.some((l) => l.host_id === mainGpu?.id || l.role === "hot_cache");
    });

    const totalDsFiles = datasets.reduce((sum, ds) => {
      const dsLocs = locations.filter((l) => l.dataset_id === ds.id);
      return sum + dsLocs.reduce((m, l) => Math.max(m, l.file_count || 0), 0);
    }, 0);

    main.innerHTML = `
      ${renderViewHeader()}

      <div class="study-meta-bar">
        <div class="study-meta-pills">
          <span class="meta-btn" style="cursor:default;">
            ${ic("database")}
            <span>${datasets.length} 份資料集${totalDsFiles ? ` · ${totalDsFiles.toLocaleString()} 檔` : ""} · 跨 ${hosts.length} 台主機</span>
          </span>
        </div>
        <button type="button" class="btn small${hasPendingSync ? "" : " primary"}" id="dsAddBtn">${ic("plus")}<span>新增資料集</span></button>
      </div>

      ${datasets.length ? datasets
        .map((ds, dIdx) => {
          const dsLocs = locations.filter((l) => l.dataset_id === ds.id);
          const nasLoc = dsLocs.find((l) => l.role === "archive");
          const gpuLoc = dsLocs.find((l) => l.host_id === mainGpu?.id || l.role === "hot_cache");
          const macLoc = dsLocs.find((l) => l.host_id === macHost?.id || l.role === "dev_subset");

          return `
            <section class="blk${nasLoc && !gpuLoc ? " accent-top" : ""}">
              <div class="blk-head">
                <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
                  <span class="blk-label"><span class="n">0${dIdx + 1}</span><span>${esc(ds.name)}</span></span>
                  <span class="pill plain mono">${esc(ds.version || "v1.0")}</span>
                  <button type="button" class="pill" data-copy-env="${esc(ds.default_env_var)}" title="環境變數：程式內用 os.environ['${esc(ds.default_env_var)}'] 讀取路徑">
                    ${ic("copy")}<span class="mono">$${esc(ds.default_env_var)}</span>
                  </button>
                </div>
                <button type="button" class="btn small" data-add-loc="${esc(ds.id)}">${ic("plus")}<span>新增路徑</span></button>
              </div>

              <!-- 3-Node Left-to-Right Spatial Flow (NAS → GPU Server → Mac, matching table below!) -->
              <div class="ds-flow">
                <!-- Left: NAS (Archive Source) -->
                <div class="reticle-tile ds-node${nasLoc ? "" : " missing"}">
                  <div class="ds-node-top">
                    <span class="name">${ic("database")}${esc(nasHost?.name || "NAS")}</span>
                    <span class="pill plain">${ic("lock")}唯讀</span>
                  </div>
                  <div class="ds-node-stat">
                    <span>${nasLoc ? `${fmtBytes(nasLoc.bytes)}${nasLoc.status === "verified" ? " ✓" : ""}` : "—"}</span>
                  </div>
                </div>

                <!-- NAS → GPU Link -->
                <div class="ds-link">
                  ${
                    nasLoc && !gpuLoc && gpuHosts.length
                      ? `<div class="ds-arrow-r dashed"></div>
                         <button type="button" class="btn small primary" data-sync-pick="${esc(ds.id)}" data-src="${esc(nasLoc.id)}" title="先預覽容量再從 NAS 同步快取至 ${esc(mainGpu?.name || "訓練主機")}">
                           <span>同步資料${gpuHosts.length > 1 ? " ▾" : ""}</span>${ic("arrowRight")}
                         </button>`
                      : `<div class="ds-arrow-r"></div>
                         <span class="faint mono" style="font-size:11px;">已同步</span>`
                  }
                </div>

                <!-- Center: GPU Server (Hot Cache) -->
                <div class="reticle-tile ds-node${gpuLoc ? "" : " missing"}">
                  <div class="ds-node-top">
                    <span class="name">${ic("layers")}${esc(mainGpu?.name || "訓練主機")}</span>
                    ${gpuLoc ? `<span class="pill accent">⚡ 快取</span>` : `<span class="faint" style="font-size:11.5px;">未快取</span>`}
                  </div>
                  <div class="ds-node-stat">
                    <span>${gpuLoc ? `${fmtBytes(gpuLoc.bytes)} ✓` : "—"}</span>
                    <span style="color:var(--accent-2-text);">${gpuFree ? `餘 ${gpuFree}` : ""}</span>
                  </div>
                </div>

                <!-- GPU → Mac Link -->
                <div class="ds-link">
                  ${
                    macLoc
                      ? `<div class="ds-arrow-r subtle"></div>`
                      : `<div style="width:100%;border-top:1px dashed var(--line-strong);opacity:0.45;"></div>`
                  }
                </div>

                <!-- Right: Mac (Local Dev Subset) -->
                <div class="reticle-tile ds-node${macLoc ? "" : " missing"}">
                  <div class="ds-node-top">
                    <span class="name">${ic("laptop")}${esc(macHost?.name || "這台 Mac")}</span>
                    ${macLoc ? `<span class="faint" style="font-size:11.5px;">小樣本</span>` : ""}
                  </div>
                  <div class="ds-node-stat">
                    <span>${macLoc ? `${fmtBytes(macLoc.bytes)}${macLoc.status === "verified" ? " ✓" : ""}` : "—"}</span>
                  </div>
                </div>
              </div>

              <!-- Fixed-Column Aligned Path Details -->
              <table class="lab-table ds-table-fixed">
                <colgroup>
                  <col style="width:15%">
                  <col style="width:10%">
                  <col style="width:31%">
                  <col style="width:15%">
                  <col style="width:9%">
                  <col style="width:20%">
                </colgroup>
                <thead>
                  <tr>
                    <th>主機</th>
                    <th>角色</th>
                    <th>路徑</th>
                    <th>規模</th>
                    <th>狀態</th>
                    <th></th>
                  </tr>
                </thead>
                <tbody>
                  ${dsLocs
                    .map(
                      (loc) => `
                    <tr>
                      <td style="white-space:nowrap;"><strong>${esc(hostName(loc.host_id))}</strong></td>
                      <td style="white-space:nowrap;">
                        ${
                          loc.role === "archive"
                            ? `<span class="pill plain">${ic("lock")}唯讀</span>`
                            : loc.role === "hot_cache"
                              ? `<span class="pill accent">⚡ 快取</span>`
                              : `<span class="pill plain">小樣本</span>`
                        }
                      </td>
                      <td class="path-cell">${esc(loc.path)}</td>
                      <td class="mono" style="white-space:nowrap;">${loc.file_count ? `${loc.file_count.toLocaleString()} 檔 · ` : ""}${fmtBytes(loc.bytes)}</td>
                      <td style="white-space:nowrap;">
                        <span class="pill ${loc.status === "verified" ? "ok" : "warn"}">${loc.status === "verified" ? "✓ 已驗證" : "未驗證"}</span>
                      </td>
                      <td class="ds-act-cell">
                        <span class="ds-act-group">
                          <button type="button" class="btn small" data-verify-loc="${esc(loc.id)}" title="唯讀校驗檔案完整度">${ic("shield")}<span>驗證</span></button>
                          ${
                            loc.role === "hot_cache" && !loc.protected
                              ? `<span class="vsep" style="height:14px;"></span>
                                 <button type="button" class="btn small clean-ghost" data-clean-loc="${esc(loc.id)}" title="僅清理訓練機快取（先檢查 NAS 備份），不影響 NAS 主檔">${ic("trash")}<span>清快取</span></button>`
                              : ""
                          }
                        </span>
                      </td>
                    </tr>`,
                    )
                    .join("")}
                </tbody>
              </table>
            </section>`;
        })
        .join("") : `<section class="blk"><div class="muted" style="padding:18px 4px;">尚無資料集，按右上角「+ 新增資料集」登記 NAS、訓練機或本機既有路徑。</div></section>`}`;

    wireViewHeader(main);
    $("#dsAddBtn", main).onclick = showRegisterDatasetDialog;

    main.querySelectorAll("[data-copy-env]").forEach((b) => {
      b.onclick = () => {
        navigator.clipboard?.writeText(b.dataset.copyEnv).catch(() => {});
        toast(`已複製 $${b.dataset.copyEnv}`);
      };
    });
    main.querySelectorAll("[data-verify-loc]").forEach((b) => {
      b.onclick = async () => {
        try {
          await api.verifyLocation(b.dataset.verifyLoc);
          state.datasetsData = await api.datasets();
          toast("驗證通過");
          renderMain();
        } catch (e) {
          toast(e.message, true);
        }
      };
    });
    main.querySelectorAll("[data-clean-loc]").forEach((b) => {
      b.onclick = async () => {
        try {
          const chk = await api.cleanupCheck(b.dataset.cleanLoc);
          LoreShell.form({
            title: "清理伺服器快取",
            build(body) {
              body.innerHTML = `<div class="pill ${chk.can_cleanup ? "ok" : "warn"}" style="margin-bottom:8px;">${chk.can_cleanup ? "✓ NAS 已有完整主檔" : "禁止刪除：無 NAS 主檔"}</div>
                <div>${esc(chk.reason)}</div>`;
            },
            actions: [{ label: "了解", primary: true }],
          });
        } catch (e) {
          toast(e.message, true);
        }
      };
    });
    main.querySelectorAll("[data-sync-pick]").forEach((b) => {
      b.onclick = async () => {
        const dsId = b.dataset.syncPick;
        const srcId = b.dataset.src;
        if (gpuHosts.length > 1) {
          LoreShell.menu(
            b,
            gpuHosts.map((g) => ({
              icon: "layers",
              label: g.name,
              run: () => openSyncPreviewDialog(dsId, srcId, g.id),
            })),
          );
        } else if (mainGpu) {
          await openSyncPreviewDialog(dsId, srcId, mainGpu.id);
        }
      };
    });
    main.querySelectorAll("[data-add-loc]").forEach((b) => {
      b.onclick = () => showAddLocationDialog(b.dataset.addLoc, hosts);
    });
  }

  function openSyncPreviewDialog(dsId, srcLocId, dstHostId) {
    const host = state.overview.hosts.find((h) => h.id === dstHostId);
    const locs = (state.datasetsData?.locations || state.datasetsData?.items?.flatMap((d) => d.locations || []) || []);
    const there = locs.find((l) => l.dataset_id === dsId && l.host_id === dstHostId);
    const root = (host?.work_root || "~").replace(/\/+$/, "");
    LoreShell.form({
      title: `複製到 ${host?.name || dstHostId}`,
      build(body) { body.innerHTML = `<div class="f-row" style="margin-bottom:0;"><label for="syTo">放在哪個資料夾</label><input class="f-in mono" id="syTo" value="${esc(there?.path || `${root}/datasets/${dsId}`)}"></div>`; },
      actions: [
        { label: "取消" },
        {
          label: "看會傳什麼", primary: true,
          run: async (_dlg, body) => {
            const to_path = $("#syTo", body).value.trim();
            if (!to_path) { toast("請填資料夾", true); return false; }
            const req = { from_location_id: srcLocId, to_host_id: dstHostId, to_path };
            let prev;
            try { prev = await api.syncPreview(dsId, req); } catch (e) { toast(e.message, true); return false; }
            confirmSync(dsId, req, prev);
          },
        },
      ],
    });
  }
  function confirmSync(dsId, req, prev) {
    LoreShell.form({
      title: "確認複製",
      build(body) {
        body.innerHTML = `
          <div class="f-grid2">
            <div class="f-row"><label>要複製</label><strong class="mono">${fmtBytes(prev.bytes_to_copy)} · ${prev.files_to_copy.toLocaleString()} 檔</strong></div>
            <div class="f-row"><label>目標剩餘空間</label><strong class="mono">${prev.dest_free_bytes == null ? "不知道" : fmtBytes(prev.dest_free_bytes)}</strong></div>
          </div>
          ${(prev.warnings || []).map((w) => `<div class="pill warn" style="margin-bottom:8px;">${esc(w)}</div>`).join("")}
          <div class="f-row"><label>放在</label><div class="diff-box">${esc(prev.to_path)}</div></div>
          <div class="f-row"><label>指令</label><div class="diff-box">${esc(prev.command_preview)}</div></div>`;
      },
      actions: [
        { label: "取消" },
        {
          label: "開始複製", primary: true,
          run: async () => {
            try { await api.syncRun(dsId, req); toast("複製好了，兩邊一樣"); } catch (e) { toast(e.message, true); }
            state.datasetsData = await api.datasets();
            renderMain();
          },
        },
      ],
    });
  }

  // ── Unified Gear `連線` Tab (Single Connected 3-Step Axis, NO double nav!)
  async function buildConnectTab(el) {
    const s = state.overview?.setup || {};
    const step1 = !!(s.ssh_ready && s.remote_host_ready);
    const step2 = !!s.github_ready;
    const step3 = !!s.agent_ready;

    el.innerHTML = `
      <div class="step-axis">
        <button type="button" class="axis-node${state.connStep === "hosts" ? " on" : ""}${step1 ? " ok" : ""}" data-cstep="hosts">
          <span class="ax-mark">${step1 ? "✓" : "1"}</span><span>主機</span>
        </button>
        <div class="axis-line${step1 ? " ok" : ""}"></div>
        <button type="button" class="axis-node${state.connStep === "github" ? " on" : ""}${step2 ? " ok" : ""}" data-cstep="github">
          <span class="ax-mark">${step2 ? "✓" : "2"}</span><span>GitHub</span>
        </button>
        <div class="axis-line${step2 ? " ok" : ""}"></div>
        <button type="button" class="axis-node${state.connStep === "agents" ? " on" : ""}${step3 ? " ok" : ""}" data-cstep="agents">
          <span class="ax-mark">${step3 ? "✓" : "3"}</span><span>AI 工具</span>
        </button>
      </div>
      <div id="connStepBody"></div>`;

    el.querySelectorAll("[data-cstep]").forEach((b) => {
      b.onclick = () => {
        state.connStep = b.dataset.cstep;
        buildConnectTab(el);
      };
    });

    const body = $("#connStepBody", el);
    if (state.connStep === "hosts") await renderHostsStep(body, () => buildConnectTab(el));
    else if (state.connStep === "github") await renderGithubStep(body);
    else await renderAgentsStep(body, () => buildConnectTab(el));
  }

  async function renderHostsStep(el, rerender) {
    el.innerHTML = `<div class="muted">載入中…</div>`;
    const [keys, ov, rawCfgHosts] = await Promise.all([
      api.sshKeys().catch(() => []),
      api.overview(),
      api.sshConfigHosts().catch(() => []),
    ]);
    const cfgHosts = Array.isArray(rawCfgHosts) ? rawCfgHosts : [];
    state.sshKeys = keys;
    state.overview = ov;
    const key = keys[0];
    const existingAddrs = new Set(
      ov.hosts.flatMap((h) => [h.id, h.name, h.address].filter(Boolean).map((s) => s.toLowerCase())),
    );
    const importable = cfgHosts.filter(
      (c) => !existingAddrs.has(c.alias.toLowerCase()) && !existingAddrs.has((c.host_name || "").toLowerCase()),
    );

    for (const h of ov.hosts) {
      if (!state.diagnostics[h.id]) {
        state.diagnostics[h.id] = await api.diagnoseHost(h.id).catch(() => null);
      }
    }

    el.innerHTML = `
      <div class="ssh-diagram" style="margin-bottom:12px;">
        <div class="ssh-flow">
          <span class="ssh-box">${ic("lock")}<span>${esc(key?.name || "id_ed25519")}</span></span>
          <span class="faint">── 貼至 ~/.ssh/authorized_keys ──▶</span>
          <span class="ssh-box">${ic("layers")}<span>遠端主機</span></span>
        </div>
        <div style="display:flex;align-items:center;gap:6px;">
          ${key ? `<button type="button" class="btn small" id="setCopyKey">${ic("copy")}<span>複製公鑰</span></button>` : `<button type="button" class="btn small primary" id="setGenKey">建立金鑰</button>`}
          ${key ? `<button type="button" class="ico small" id="setKeyMore" aria-label="金鑰管理" title="金鑰管理（重建金鑰）">${ic("more")}</button>` : ""}
        </div>
      </div>

      <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;margin-bottom:8px;">
        <span class="faint" style="font-size:12.5px;font-weight:600;">主機清單 · ${ov.hosts.length}</span>
        <div style="display:flex;align-items:center;gap:6px;">
          ${
            cfgHosts.length
              ? `<button type="button" class="btn small" id="setImportSsh">${ic("download")}<span>從 ~/.ssh/config 匯入${importable.length ? ` (${importable.length})` : ""}</span></button>`
              : ""
          }
          <button type="button" class="btn small primary" id="setAddHost">${ic("plus")}<span>新增主機</span></button>
        </div>
      </div>

      <div style="display:flex;flex-direction:column;gap:8px;">
        ${ov.hosts
          .map((h) => {
            const d = state.diagnostics[h.id];
            const steps = d?.steps || [];
            const okN = steps.filter((s) => s.ok).length;
            const expanded = state.expandedDiagHost === h.id;
            return `
              <div class="host-set-row">
                <div class="host-set-main">
                  <div style="display:flex;align-items:center;gap:8px;min-width:0;">
                    ${hostIcon(h.kind)}
                    <strong>${esc(h.name)}</strong>
                    <span class="mono faint" style="font-size:12px;">${esc(h.address || "localhost")}${h.address && h.port && h.port !== 22 ? `:${h.port}` : ""}</span>
                  </div>
                  <div style="display:flex;align-items:center;gap:6px;">
                    ${
                      steps.length
                        ? `<button type="button" class="health-dots" data-toggle-diag="${esc(h.id)}" title="展開 5 項檢查明細">
                            <span class="hdots">${steps.map((s) => `<i class="${s.ok ? "" : "fail"}"></i>`).join("")}</span>
                            <span>${okN}/${steps.length}</span>
                            <span>${expanded ? "▴" : "▾"}</span>
                          </button>`
                        : ""
                    }
                    <button type="button" class="btn small" data-check-host="${esc(h.id)}">${ic("refresh")}<span>檢查</span></button>
                    ${
                      h.kind !== "local_mac"
                        ? `<button type="button" class="ico small" data-edit-host="${esc(h.id)}" aria-label="編輯" title="編輯">${ic("pen")}</button>
                           <button type="button" class="ico small" data-del-host="${esc(h.id)}" aria-label="移除" title="移除">${ic("trash")}</button>`
                        : ""
                    }
                  </div>
                </div>
                ${
                  expanded && steps.length
                    ? `<div class="diag-detail-grid">
                        ${steps
                          .map(
                            (st) => `
                          <div class="diag-item">
                            <span style="color:${st.ok ? "var(--ok)" : "var(--err)"};font-weight:700;">${st.ok ? "✓" : "✕"}</span>
                            <div style="min-width:0;"><strong>${esc(st.label)}</strong><div class="faint mono" style="font-size:11.5px;overflow-wrap:anywhere;">${esc(st.detail)}</div></div>
                          </div>`,
                          )
                          .join("")}
                      </div>`
                    : ""
                }
              </div>`;
          })
          .join("")}
      </div>

      <div class="ssh-util-foot">
        <span class="faint" style="font-size:12px;">選用 · 供本機終端或 VS Code 共用連線</span>
        <button type="button" class="btn small" id="setExportSsh">${ic("download")}<span>匯出 ~/.ssh/config</span></button>
      </div>`;

    const copyBtn = $("#setCopyKey", el);
    if (copyBtn && key) {
      copyBtn.onclick = () => {
        navigator.clipboard?.writeText(key.public_key_line).catch(() => {});
        toast("已複製公鑰");
      };
    }
    const doRegenKey = async (anchor) => {
      if (key) {
        const ok = await LoreShell.ask(anchor, ["重新建立 SSH 金鑰？", "舊金鑰將失效，需將新公鑰重新貼至各遠端主機。"], [
          { label: "取消", value: false },
          { label: "確認重建", value: true, primary: true },
        ]);
        if (!ok) return;
      }
      await api.sshKeygen("id_ed25519_lorelab", "lorelab");
      toast("已建立金鑰");
      rerender();
    };
    const genBtn = $("#setGenKey", el);
    if (genBtn) genBtn.onclick = (ev) => doRegenKey(ev.currentTarget);
    const keyMore = $("#setKeyMore", el);
    if (keyMore) {
      keyMore.onclick = (ev) => {
        const anchor = ev.currentTarget;
        LoreShell.menu(anchor, [
          { label: "⚠ 重建金鑰（舊金鑰將失效）", run: () => doRegenKey(anchor) },
        ]);
      };
    }
    $("#setExportSsh", el).onclick = () => {
      const cfg = ov.hosts
        .filter((h) => h.kind !== "local_mac")
        .map((h) => `Host ${h.id}\n  HostName ${h.address}\n  User ${h.user}\n  Port ${h.port || 22}\n  IdentityFile ${h.ssh_key_path || "~/.ssh/id_ed25519_lorelab"}`)
        .join("\n\n");
      LoreShell.form({
        title: "預覽 ~/.ssh/config.d/lorelab.conf",
        build(body) { body.innerHTML = `<div class="diff-box">${esc(cfg || "# 尚無遠端主機")}</div>`; },
        actions: [
          { label: "取消" },
          { label: "寫入設定檔", primary: true, run: async () => { const r = await api.sshConfigSync(); toast(r.message || "已寫入"); } },
        ],
      });
    };
    $("#setAddHost", el).onclick = () => showHostDialog(null, rerender);
    const impBtn = $("#setImportSsh", el);
    if (impBtn) impBtn.onclick = () => showImportSshConfigDialog(cfgHosts, existingAddrs, rerender);

    el.querySelectorAll("[data-toggle-diag]").forEach((b) => {
      b.onclick = () => {
        state.expandedDiagHost = state.expandedDiagHost === b.dataset.toggleDiag ? null : b.dataset.toggleDiag;
        rerender();
      };
    });
    el.querySelectorAll("[data-check-host]").forEach((b) => {
      b.onclick = async () => {
        const id = b.dataset.checkHost;
        state.diagnostics[id] = await api.diagnoseHost(id);
        state.expandedDiagHost = id;
        toast("檢查完成");
        rerender();
      };
    });
    el.querySelectorAll("[data-edit-host]").forEach((b) => {
      b.onclick = () => {
        const host = ov.hosts.find((x) => x.id === b.dataset.editHost);
        if (host) showHostDialog(host, rerender);
      };
    });
    el.querySelectorAll("[data-del-host]").forEach((b) => {
      b.onclick = async () => {
        const ok = await LoreShell.ask(b, ["移除這台主機紀錄？", "不會更動遠端檔案。"], [
          { label: "取消", value: false },
          { label: "移除", value: true, primary: true },
        ]);
        if (!ok) return;
        await api.deleteHost(b.dataset.delHost);
        await loadAll();
        rerender();
      };
    });
  }

  async function renderGithubStep(el) {
    el.innerHTML = `<div class="muted">載入中…</div>`;
    const [gh, repos] = await Promise.all([api.githubStatus().catch(() => null), api.githubRepos().catch(() => [])]);
    state.githubStatus = gh;
    state.githubRepos = repos;

    el.innerHTML = `
      <div class="ssh-diagram" style="margin-bottom:10px;">
        <div style="display:flex;align-items:center;gap:8px;">
          ${ic("branch")}
          <strong>${esc(gh?.username || "尚未登入")}</strong>
          <span class="pill ${gh?.authenticated ? "ok" : "warn"}">${gh?.authenticated ? "✓ 已綁定" : "未登入"}</span>
        </div>
        <button type="button" class="btn small" id="ghLoginBtn">${ic("refresh")}<span>${gh?.authenticated ? "重驗" : "登入"}</span></button>
      </div>
      <div style="display:flex;flex-direction:column;gap:6px;">
        ${repos
          .map(
            (r) => `
          <div class="host-set-row">
            <div class="host-set-main">
              <div><strong>${esc(r.full_name)}</strong> <span class="faint mono" style="font-size:12px;">${esc(r.default_branch)}</span></div>
              <button type="button" class="btn small" data-clone-repo="${esc(r.ssh_url)}">${ic("download")}<span>下載</span></button>
            </div>
          </div>`,
          )
          .join("") || `<div class="faint">無專案列表</div>`}
      </div>`;

    $("#ghLoginBtn", el).onclick = async () => {
      const r = await api.githubLogin();
      toast(r.message || "已啟動授權");
    };
    el.querySelectorAll("[data-clone-repo]").forEach((b) => {
      b.onclick = async () => {
        try {
          const r = await api.githubClone(state.activeHostId, b.dataset.cloneRepo, "");
          toast(r.message || "已下載");
        } catch (e) {
          toast(e.message, true);
        }
      };
    });
  }

  function aiBrandSvg(kind) {
    if (kind === "agy") {
      return `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M12 3l3.2 6.8L22 12l-6.8 2.2L12 21l-3.2-6.8L2 12l6.8-2.2z"/></svg>`;
    }
    if (kind === "codex") {
      return `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="M8 10l3 2-3 2M13 14h4"/></svg>`;
    }
    return `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><circle cx="12" cy="12" r="8"/><path d="M12 4v16M4 12h16M6.3 6.3l11.4 11.4M17.7 6.3L6.3 17.7"/></svg>`;
  }

  async function renderAgentsStep(el, rerender) {
    el.innerHTML = `<div class="muted">載入中…</div>`;
    const hosts = (state.overview?.hosts || []).filter((h) => h.kind !== "nas");
    if (!hosts.some((h) => h.id === state.agentsHostId)) state.agentsHostId = hosts[0]?.id || "mac-local";
    const curHost = hosts.find((h) => h.id === state.agentsHostId);
    const list = await api.agents(state.agentsHostId).catch(() => []);
    state.agents = list;

    el.innerHTML = `
      <div style="display:flex;align-items:center;justify-content:space-between;margin-bottom:10px;">
        <div style="display:flex;align-items:center;gap:6px;">
          <strong style="font-size:13.5px;">AI 工具</strong>
          <span class="pill plain">選用</span>
        </div>
        <button type="button" class="btn small" id="agHostPick">
          ${hostIcon(curHost?.kind)}<span>${esc(curHost?.name || "")}</span>${ic("chevron")}
        </button>
      </div>

      <div class="ai-tiles">
        ${list
          .map((a) => {
            const isDef = a.kind === state.aiKind;
            return `
          <div class="reticle-tile ai-tile${isDef ? " is-default" : ""}">
            <div class="ai-emblem">${aiBrandSvg(a.kind)}</div>
            <div class="ai-tile-name">${esc(a.name)}</div>
            <div class="ai-tile-tag">${esc(a.detail)}</div>
            <div class="ai-tile-cli">&gt;_ ${esc(a.kind)} · ${esc(a.version || "—")}</div>
            <span class="pill ${a.logged_in ? "ok" : "warn"}">${a.logged_in ? "✓ 可用" : "未登入"}</span>
            <div style="display:flex;gap:6px;width:100%;">
              <button type="button" class="btn small${isDef ? " accent2" : ""}" data-ag-default="${esc(a.kind)}" data-ag-name="${esc(a.name)}" style="flex:1;justify-content:center;">
                ${isDef ? `${ic("check")}<span>預設</span>` : `<span>設預設</span>`}
              </button>
              <button type="button" class="btn small" data-ag-login="${esc(a.kind)}" style="flex:1;justify-content:center;">
                ${ic("refresh")}<span>${a.logged_in ? "重驗" : "登入"}</span>
              </button>
            </div>
          </div>`;
          })
          .join("")}
      </div>`;

    $("#agHostPick", el).onclick = (ev) => {
      LoreShell.menu(
        ev.currentTarget,
        hosts.map((h) => ({
          icon: h.kind === "local_mac" ? "code" : "layers",
          label: `${h.name} · ${h.kind === "local_mac" ? "本機" : "遠端"}`,
          current: h.id === state.agentsHostId,
          run: () => {
            state.agentsHostId = h.id;
            rerender();
          },
        })),
      );
    };
    el.querySelectorAll("[data-ag-default]").forEach((b) => {
      b.onclick = () => {
        state.aiKind = b.dataset.agDefault;
        toast(`已設 ${b.dataset.agName} 為預設 AI 工具`);
        rerender();
        renderMain();
      };
    });
    el.querySelectorAll("[data-ag-login]").forEach((b) => {
      b.onclick = async () => {
        const g = await api.agentLogin(state.agentsHostId, b.dataset.agLogin);
        toast(g.message || "已啟動驗證");
      };
    });
  }

  // ── Creation & Edit Dialogs ─────────────────────────────────────────────
  async function showHostDialog(existing, onDone) {
    const h = existing || {
      id: "",
      name: "",
      kind: "gpu_server",
      address: "",
      port: 22,
      user: "",
      ssh_key_path: "",
      jump_host: "",
      work_root: "~",
    };
    const rawCfg = existing ? [] : await api.sshConfigHosts().catch(() => []);
    const cfgHosts = Array.isArray(rawCfg) ? rawCfg : [];
    const keyOpts = (state.sshKeys || [])
      .map((k) => `<option value="${esc(k.private_path)}">`)
      .join("");

    LoreShell.form({
      title: existing ? `編輯 ${existing.name}` : "新增主機",
      build(body, dlg) {
        body.innerHTML = `
          ${state.overview?.mock_mode && !existing ? `<div class="pill warn" style="margin-bottom:10px;">範例模式僅做試用；連真機請移除 --mock</div>` : ""}
          ${
            cfgHosts.length
              ? `<div class="f-row">
                  <label>從 ~/.ssh/config 快速帶入</label>
                  <select class="f-in mono" id="ahImport">
                    <option value="">— 選擇現有 SSH 主機（自動填入位址、Port、使用者與金鑰）—</option>
                    ${cfgHosts
                      .map(
                        (c, i) =>
                          `<option value="${i}">${esc(c.alias)} · ${esc(c.host_name || c.alias)}${c.port && c.port !== 22 ? `:${c.port}` : ""}${c.user ? ` (${esc(c.user)})` : ""}</option>`,
                      )
                      .join("")}
                  </select>
                </div>`
              : ""
          }
          <div class="f-grid2">
            <div class="f-row"><label>名稱</label><input class="f-in" id="ahName" value="${esc(h.name)}" placeholder="GPU 訓練機"></div>
            <div class="f-row"><label>類型</label><select class="f-in" id="ahKind"><option value="gpu_server"${h.kind === "gpu_server" ? " selected" : ""}>遠端主機 / GPU 伺服器</option><option value="nas"${h.kind === "nas" ? " selected" : ""}>NAS</option></select></div>
          </div>
          <div class="f-grid2" style="grid-template-columns:2fr 1fr;">
            <div class="f-row"><label>主機位址 / SSH 別名</label><input class="f-in mono" id="ahAddr" value="${esc(h.address)}" placeholder="192.168.1.50 或 config 別名"></div>
            <div class="f-row"><label>Port</label><input class="f-in mono" id="ahPort" type="number" min="1" max="65535" value="${esc(String(h.port || 22))}" placeholder="22"></div>
          </div>
          <div class="f-grid2">
            <div class="f-row"><label>使用者（選填）</label><input class="f-in mono" id="ahUser" value="${esc(h.user)}" placeholder="留空沿用 ~/.ssh/config"></div>
            <div class="f-row"><label>遠端預設目錄</label><input class="f-in mono" id="ahRoot" value="${esc(h.work_root)}" placeholder="~ 或 ~/projects"></div>
          </div>
          <div class="f-grid2">
            <div class="f-row">
              <label>SSH 私鑰路徑（選填）</label>
              <input class="f-in mono" id="ahKey" list="ahKeyList" value="${esc(h.ssh_key_path || "")}" placeholder="留空沿用 ~/.ssh/config">
              <datalist id="ahKeyList">${keyOpts}</datalist>
            </div>
            <div class="f-row"><label>跳板機 ProxyJump（選填）</label><input class="f-in mono" id="ahJump" value="${esc(h.jump_host || "")}" placeholder="user@bastion:22"></div>
          </div>`;

        const syncHostFoot = () => {
          const ok = Boolean($("#ahName", body).value.trim() && $("#ahAddr", body).value.trim());
          const saveBtn = dlg.querySelectorAll(".dlg-foot .btn")[1];
          if (saveBtn) {
            saveBtn.disabled = !ok;
            saveBtn.style.opacity = ok ? "" : "0.42";
          }
        };
        $("#ahName", body).oninput = syncHostFoot;
        $("#ahAddr", body).oninput = syncHostFoot;

        const imp = $("#ahImport", body);
        if (imp) {
          imp.onchange = () => {
            const c = cfgHosts[Number(imp.value)];
            if (!c) return;
            if (!$("#ahName", body).value.trim()) $("#ahName", body).value = c.alias;
            $("#ahAddr", body).value = c.host_name || c.alias;
            $("#ahPort", body).value = String(c.port || 22);
            $("#ahUser", body).value = c.user || "";
            $("#ahKey", body).value = c.identity_file || "";
            $("#ahJump", body).value = c.proxy_jump || "";
            syncHostFoot();
          };
        }
        syncHostFoot();
      },
      actions: [
        { label: "取消" },
        {
          label: "儲存並檢查",
          primary: true,
          run: async (_dlg, body) => {
            const name = $("#ahName", body).value.trim();
            if (!name) { toast("請輸入名稱", true); return false; }
            const rawPort = parseInt($("#ahPort", body).value, 10);
            const port = Number.isFinite(rawPort) && rawPort >= 1 && rawPort <= 65535 ? rawPort : 22;
            const saved = await api.saveHost({
              id: h.id || "",
              name,
              kind: $("#ahKind", body).value,
              address: $("#ahAddr", body).value.trim(),
              port,
              user: $("#ahUser", body).value.trim(),
              ssh_key_path: $("#ahKey", body).value.trim(),
              jump_host: $("#ahJump", body).value.trim(),
              work_root: $("#ahRoot", body).value.trim() || "~",
              note: h.note || "",
            });
            await loadAll();
            if (saved?.id) {
              state.diagnostics[saved.id] = await api.diagnoseHost(saved.id).catch(() => null);
              state.expandedDiagHost = saved.id;
            }
            toast(`已儲存 ${name}`);
            onDone?.();
          },
        },
      ],
    });
  }

  function showImportSshConfigDialog(cfgHosts, existingAddrs, onDone) {
    LoreShell.form({
      title: `從 ~/.ssh/config 匯入主機（共 ${cfgHosts.length} 台）`,
      build(body) {
        body.innerHTML = `
          <div style="display:flex;flex-direction:column;gap:6px;max-height:360px;overflow-y:auto;">
            ${cfgHosts
              .map((c, i) => {
                const already =
                  existingAddrs.has(c.alias.toLowerCase()) ||
                  (c.host_name && existingAddrs.has(c.host_name.toLowerCase()));
                const isNasGuess = /nas|synology|storage|vault/i.test(c.alias);
                return `
                  <label class="host-set-row" style="cursor:pointer;flex-direction:row;align-items:center;justify-content:space-between;gap:10px;">
                    <span style="display:flex;align-items:center;gap:8px;min-width:0;">
                      <input type="checkbox" data-imp-idx="${i}" ${already ? "" : "checked"}>
                      <span style="min-width:0;">
                        <strong>${esc(c.alias)}</strong>
                        ${already ? `<span class="pill plain" style="margin-left:4px;">已匯入</span>` : ""}
                        <div class="mono faint" style="font-size:11.5px;">${esc(c.user ? `${c.user}@` : "")}${esc(c.host_name || c.alias)}${c.port && c.port !== 22 ? `:${c.port}` : ""}${c.proxy_jump ? ` · via ${esc(c.proxy_jump)}` : ""}</div>
                      </span>
                    </span>
                    <select class="f-in" data-imp-kind="${i}" style="width:auto;padding:4px 8px;font-size:12px;">
                      <option value="gpu_server"${!isNasGuess ? " selected" : ""}>遠端主機 / GPU</option>
                      <option value="nas"${isNasGuess ? " selected" : ""}>NAS</option>
                    </select>
                  </label>`;
              })
              .join("")}
          </div>`;
      },
      actions: [
        { label: "取消" },
        {
          label: "匯入勾選主機",
          primary: true,
          run: async (_dlg, body) => {
            const checks = [...body.querySelectorAll("input[data-imp-idx]:checked")];
            if (!checks.length) { toast("請至少勾選一台主機", true); return false; }
            for (const ch of checks) {
              const idx = Number(ch.dataset.impIdx);
              const c = cfgHosts[idx];
              const kind = body.querySelector(`select[data-imp-kind="${idx}"]`)?.value || "gpu_server";
              await api.saveHost({
                id: "",
                name: c.alias,
                kind,
                address: c.host_name || c.alias,
                port: c.port || 22,
                user: c.user || "",
                ssh_key_path: c.identity_file || "",
                jump_host: c.proxy_jump || "",
                work_root: "~",
                note: "",
              });
            }
            await loadAll();
            toast(`已匯入 ${checks.length} 台主機`);
            onDone?.();
          },
        },
      ],
    });
  }

  function htmlToSimpleMarkdown(raw) {
    const t = String(raw || "").trim();
    if (!/<(html|body|h1|h2|h3|p|li|div|article)\b/i.test(t)) return t;
    const doc = new DOMParser().parseFromString(t, "text/html");
    doc.querySelectorAll("script, style, noscript").forEach((n) => n.remove());
    const lines = [];
    const title = doc.querySelector("title")?.textContent?.trim();
    const hasH1 = Boolean(doc.querySelector("h1"));
    if (title && !hasH1) lines.push(`# ${title}`, "");
    const walk = (node) => {
      for (const el of node.children) {
        const tag = el.tagName.toLowerCase();
        const txt = el.textContent.replace(/\s+/g, " ").trim();
        if (!txt) continue;
        if (tag === "h1") lines.push(`# ${txt}`, "");
        else if (tag === "h2") lines.push(`## ${txt}`, "");
        else if (tag === "h3" || tag === "h4") lines.push(`### ${txt}`, "");
        else if (tag === "li") lines.push(`- ${txt}`);
        else if (tag === "ul" || tag === "ol") { walk(el); lines.push(""); }
        else if (tag === "p" || tag === "blockquote") lines.push(txt, "");
        else if (el.children.length) walk(el);
        else lines.push(txt, "");
      }
    };
    walk(doc.body);
    return lines.join("\n").replace(/\n{3,}/g, "\n\n").trim();
  }

  function extractDraftMeta(rawText, fallbackName = "") {
    const md = htmlToSimpleMarkdown(rawText);
    const lines = md.split("\n").map((l) => l.trim());
    const h1 = lines.find((l) => /^#\s+/.test(l))?.replace(/^#\s+/, "").trim() || "";
    const title = h1 || fallbackName.replace(/\.(md|markdown|html|htm|txt)$/i, "").trim();
    const summaryLine = lines.find((l) => l && !/^#{1,6}\s+/.test(l) && !/^[-*]\s+/.test(l)) || "";
    const exps = [];
    for (const l of lines) {
      const m = l.match(/^[-*]\s+(?:\*\*)?E\d+(?:\*\*)?\s*[:：\-—]\s*(.+)$/i);
      if (m && m[1].trim()) exps.push(m[1].trim().slice(0, 60));
    }
    return { title, summary: summaryLine.slice(0, 140), markdown: md, experiments: exps.slice(0, 5) };
  }

  function showNewStudyDialog(initialMode) {
    let mode =
      typeof initialMode === "string" && ["manual", "echo", "council", "import"].includes(initialMode)
        ? initialMode
        : "manual";
    let importSub = "doc"; // doc | chron
    let councilList = [];
    let councilLoaded = false;
    let selectedCouncilId = null;
    let chronList = [];
    let chronLoaded = false;
    let selectedChronId = null;
    let echoData = { echo_running: false, topic: "", turns: [], draft_markdown: null };

    // Clean, isolated per-mode state (NO host/folder fields here — set workspace after connecting!)
    const form = {
      manual: { name: "" },
      echo: { name: "", summary: "", markdown: "", experiments: [] },
      council: { name: "", summary: "", markdown: "", experiments: [] },
      doc: { name: "", summary: "", markdown: "", experiments: [] },
      chron: { name: "", summary: "" },
    };

    const resolveStudyPayload = () => {
      let name = "";
      let summary = "";
      let notesMd = "";
      let exps = [];
      let chronId = null;

      if (mode === "manual") {
        name = form.manual.name.trim();
      } else if (mode === "echo") {
        name = (form.echo.name || "").trim();
        summary = form.echo.summary.trim();
        notesMd = form.echo.markdown.trim();
        exps = [...form.echo.experiments];
        if (!notesMd && echoData.turns?.length && name) {
          const transcript = echoData.turns
            .map((t) => `**${t.role === "user" ? "我" : "L-Echo"}**：${t.text}`)
            .join("\n\n");
          notesMd = `# ${name}\n\n${transcript}`;
        }
      } else if (mode === "council") {
        const m = councilList.find((x) => x.id === selectedCouncilId);
        name = (form.council.name || m?.title || "").trim();
        summary = (form.council.summary || m?.purpose || m?.closing_items?.[0] || "").trim();
        notesMd = (form.council.markdown || m?.markdown || "").trim();
        exps = [...form.council.experiments];
      } else if (mode === "import" && importSub === "chron") {
        const p = chronList.find((x) => x.id === selectedChronId);
        name = (form.chron.name || p?.name || "").trim();
        summary = (form.chron.summary || p?.description || "").trim();
        chronId = p?.id || null;
      } else if (mode === "import" && importSub === "doc") {
        const raw = form.doc.markdown.trim();
        const parsed = raw ? extractDraftMeta(raw) : { title: "", summary: "", markdown: "", experiments: [] };
        name = (form.doc.name || parsed.title || "").trim();
        summary = (form.doc.summary || parsed.summary || "").trim();
        notesMd = parsed.markdown;
        exps = form.doc.experiments.length ? [...form.doc.experiments] : parsed.experiments;
      }
      return { name, summary, notesMd, exps, chronId };
    };

    state.focusNewStudy = true;
    window.LoreShell?.focus?.now?.();

    LoreShell.form({
      title: "建立新研究",
      build(body, dlg) {
        dlg.classList.remove("small");
        dlg.classList.add("ns-dlg");
        dlg.addEventListener("close", () => {
          state.focusNewStudy = false;
          state.onEchoTurnHook = null;
          window.LoreShell?.focus?.now?.();
        });

        const loadEcho = async () => {
          try {
            echoData = await api.sourceEchoDraft();
            if (echoData.draft_markdown) {
              const parsed = extractDraftMeta(echoData.draft_markdown, echoData.topic);
              form.echo.markdown = parsed.markdown;
              if (!form.echo.name && parsed.title) form.echo.name = parsed.title;
              if (!form.echo.summary && parsed.summary) form.echo.summary = parsed.summary;
              form.echo.experiments = parsed.experiments;
            }
          } catch {}
        };
        const pickCouncil = (m) => {
          selectedCouncilId = m.id;
          const parsed = extractDraftMeta(m.markdown, m.title);
          form.council.name = m.title;
          form.council.summary = m.purpose || m.closing_items?.[0] || parsed.summary;
          form.council.markdown = m.markdown;
          form.council.experiments = parsed.experiments;
        };
        const pickChron = (p) => {
          selectedChronId = p.id;
          form.chron.name = p.name;
          form.chron.summary = p.description || "";
        };
        const loadCouncil = async () => {
          try {
            const list = await api.sourceCouncil();
            councilList = Array.isArray(list) ? list : [];
            councilLoaded = true;
            if (!selectedCouncilId && councilList.length) pickCouncil(councilList[0]);
          } catch {
            councilLoaded = true;
          }
        };
        const loadChron = async () => {
          try {
            const list = await api.sourceChron();
            chronList = Array.isArray(list) ? list : [];
            chronLoaded = true;
            if (!selectedChronId && chronList.length) pickChron(chronList[0]);
          } catch {
            chronLoaded = true;
          }
        };

        state.onEchoTurnHook = async () => {
          await loadEcho();
          if (mode === "echo") renderDialogBody();
        };

        const doCreate = async () => {
          const { name, summary, notesMd, exps, chronId } = resolveStudyPayload();
          const go = dlg.querySelector("#nsCreate");
          if (!name || go?.disabled) return false;
          if (go) go.disabled = true;            // a second click made a second study
          const created = await api.createStudy({
            name,
            summary,
            default_host_id: null,
            work_dir: null,
            chron_project_id: chronId,
            notes_markdown: notesMd || null,
            initial_experiments: exps.length ? exps : null,
            primary_metric: "Score",
            primary_unit: "%",
          }).catch((e) => { if (go) go.disabled = false; toast(e.message, true); return null; });
          if (!created) return false;
          state.activeStudyId = created.study.id;
          state.activeExpId = created.experiments?.[0]?.id || "";
          state.view = "overview";
          state.editingNotes = !notesMd;
          await loadAll();
          toast(`已建立「${name}」`);
          dlg.close();
        };

        const syncFooter = () => {
          const foot = dlg.querySelector(".dlg-foot");
          if (!foot) return;
          const ready = Boolean(resolveStudyPayload().name);
          foot.innerHTML = `<span class="grow"></span>
            <button type="button" class="btn" id="nsCancel">取消</button>
            <button type="button" class="btn primary" id="nsCreate"${ready ? "" : " disabled"}>建立研究</button>`;
          $("#nsCancel", foot).onclick = () => dlg.close();
          $("#nsCreate", foot).onclick = doCreate;
        };

        const renderDialogBody = () => {
          const modes = [
            { id: "manual", icon: "pen", title: "直接建立" },
            { id: "echo", icon: "spark", title: "L-Echo" },
            { id: "council", icon: "users", title: "L-Council" },
            { id: "import", icon: "file", title: "檔案 / L-Chron" },
          ];

          let panelHtml = "";
          if (mode === "echo") {
            const hasDraft = Boolean(echoData.draft_markdown || form.echo.markdown);
            const hasTurns = Boolean(echoData.turns?.length);
            panelHtml = `
              <div class="ns-panel">
                <div class="ns-bar">
                  <span class="pill${echoData.echo_running ? " ok" : ""}" style="${echoData.echo_running ? "" : "color:var(--muted);"}">${echoData.echo_running ? "● L-Echo 已連線" : "○ L-Echo 未開啟"}</span>
                  <div style="display:flex;gap:6px;">
                    ${
                      hasDraft
                        ? `<button type="button" class="btn small" id="nsResetEcho">清除</button>
                           <button type="button" class="btn small accent2" id="nsOpenEcho">${ic("external")}<span>繼續討論</span></button>`
                        : hasTurns
                          ? `<button type="button" class="btn small accent2" id="nsOpenEcho">${ic("external")}<span>繼續討論</span></button>`
                          : ""
                    }
                    <button type="button" class="ico small" id="nsRefreshEcho" aria-label="重新整理" title="重新讀取 L-Echo">${ic("refresh")}</button>
                  </div>
                </div>
                ${
                  hasDraft
                    ? `<div class="f-row" style="margin-bottom:0;">
                         <label>研究名稱</label>
                         <input class="f-in" id="nsDraftName" value="${esc(form.echo.name)}" placeholder="輸入研究名稱">
                       </div>
                       <div class="f-row" style="margin-bottom:0;">
                         <label>研究筆記</label>
                         <textarea class="f-in mono" id="nsDraftMd" rows="5" style="line-height:1.55;">${esc(form.echo.markdown)}</textarea>
                       </div>`
                    : hasTurns
                      ? `<div class="ns-echo-turns">
                           ${echoData.turns.slice(-6).map((t) => `<div><span class="ns-turn-role${t.role === "user" ? " me" : ""}">${t.role === "user" ? "我：" : "L-Echo："}</span><span>${esc(t.text)}</span></div>`).join("")}
                         </div>
                         <div class="f-row" style="margin-bottom:0;">
                           <label>研究名稱</label>
                           <input class="f-in" id="nsDraftName" value="${esc(form.echo.name)}" placeholder="輸入研究名稱，或待草案確認後自動帶入">
                         </div>`
                      : `<div class="f-row" style="margin-bottom:0;">
                           <label>討論方向（選填）</label>
                           <div class="ns-inline-row">
                             <input class="f-in" id="nsEchoTopic" value="${esc(echoData.topic || "")}" placeholder="想研究的主題或問題…">
                             <button type="button" class="btn accent-outline ns-inline-btn" id="nsSendEcho">${ic("external")}<span>${echoData.echo_running ? "交給 L-Echo" : "開啟 L-Echo"}</span></button>
                           </div>
                         </div>`
                }
              </div>`;
          } else if (mode === "council") {
            panelHtml = `
              <div class="ns-panel">
                <div class="ns-bar">
                  <span class="ws-sec-label">圓桌會議</span>
                  <div style="display:flex;gap:6px;">
                    <button type="button" class="btn small" id="nsOpenCouncil">${ic("external")}<span>開新會議</span></button>
                    <button type="button" class="ico small" id="nsRefreshCouncil" aria-label="重新整理" title="重新讀取會議">${ic("refresh")}</button>
                  </div>
                </div>
                ${
                  !councilLoaded
                    ? `<div class="ns-empty">載入中…</div>`
                    : councilList.length
                      ? `<div class="ns-list">
                           ${councilList
                             .map(
                               (m) => `
                             <button type="button" class="ns-pick${m.id === selectedCouncilId ? " on" : ""}" data-council-id="${esc(m.id)}">
                               <div class="ns-pick-top">
                                 <span class="ns-pick-title">${esc(m.title)}</span>
                                 <span style="display:inline-flex;align-items:center;gap:6px;flex:none;">
                                   <span class="pill plain">${esc(m.scene_name)}</span>
                                   <span class="faint mono" style="font-size:11.5px;">${esc((m.created || "").slice(0, 10))}</span>
                                 </span>
                               </div>
                               <div class="ns-pick-sub">${esc(m.closing_items?.[0] || m.purpose || `共 ${m.item_count} 則紀錄`)}</div>
                             </button>`,
                             )
                             .join("")}
                         </div>
                         <div class="f-row" style="margin-bottom:0;">
                           <label>研究名稱</label>
                           <input class="f-in" id="nsDraftName" value="${esc(form.council.name)}" placeholder="輸入研究名稱">
                         </div>`
                      : `<div class="ns-empty">
                           <div>尚無圓桌會議紀錄</div>
                           <button type="button" class="btn small accent2" id="nsOpenCouncilEmpty">${ic("external")}<span>前往 L-Council 開會</span></button>
                         </div>`
                }
              </div>`;
          } else if (mode === "import") {
            panelHtml = `
              <div class="ns-panel">
                <div class="ns-bar">
                  <div class="seg" id="nsImpSeg">
                    <button type="button" data-isub="doc" aria-pressed="${importSub === "doc"}">Markdown / HTML</button>
                    <button type="button" data-isub="chron" aria-pressed="${importSub === "chron"}">L-Chron</button>
                  </div>
                  ${
                    importSub === "doc"
                      ? `<label class="btn small" style="cursor:pointer;">${ic("file")}<span>選擇檔案</span><input type="file" id="nsFilePick" accept=".md,.markdown,.txt,.html,.htm" hidden></label>`
                      : `<div style="display:flex;gap:6px;">
                           <button type="button" class="btn small" id="nsOpenChron">${ic("external")}<span>開啟 L-Chron</span></button>
                           <button type="button" class="ico small" id="nsRefreshChron" aria-label="重新整理" title="重新讀取專案">${ic("refresh")}</button>
                         </div>`
                  }
                </div>
                ${
                  importSub === "doc"
                    ? `<div class="f-row" style="margin-bottom:0;">
                         <label>研究名稱</label>
                         <input class="f-in" id="nsDraftName" value="${esc(form.doc.name)}" placeholder="留空將從首行標題自動擷取">
                       </div>
                       <div class="f-row" style="margin-bottom:0;">
                         <label>筆記內容</label>
                         <textarea class="f-in mono" id="nsDraftMd" rows="6" style="line-height:1.55;" placeholder="貼上 Markdown 或 HTML…">${esc(form.doc.markdown)}</textarea>
                       </div>`
                    : !chronLoaded
                      ? `<div class="ns-empty">載入中…</div>`
                      : chronList.length
                        ? `<div class="ns-list">
                             ${chronList
                               .map(
                                 (p) => `
                               <button type="button" class="ns-pick${p.id === selectedChronId ? " on" : ""}" data-chron-id="${esc(p.id)}">
                                 <div class="ns-pick-top">
                                   <span class="ns-pick-title">${esc(p.name)}</span>
                                   <span class="faint mono" style="font-size:11.5px;">${esc(p.created)}</span>
                                 </div>
                                 ${p.description ? `<div class="ns-pick-sub">${esc(p.description)}</div>` : ""}
                               </button>`,
                               )
                               .join("")}
                           </div>
                           <div class="f-row" style="margin-bottom:0;">
                             <label>研究名稱</label>
                             <input class="f-in" id="nsDraftName" value="${esc(form.chron.name)}" placeholder="輸入研究名稱">
                           </div>`
                        : `<div class="ns-empty">尚無 L-Chron 專案</div>`
                }
              </div>`;
          } else {
            panelHtml = `
              <div class="ns-panel">
                <div class="f-row" style="margin-bottom:0;">
                  <label>研究名稱</label>
                  <input class="f-in" id="nsDraftName" value="${esc(form.manual.name)}" placeholder="輸入研究名稱">
                </div>
              </div>`;
          }

          body.innerHTML = `
            <div class="ns-modes">
              ${modes
                .map(
                  (m) => `
                <button type="button" class="ns-mode${mode === m.id ? " on" : ""}" data-ns-mode="${m.id}">
                  ${ic(m.icon)}<span>${m.title}</span>
                </button>`,
                )
                .join("")}
            </div>
            ${panelHtml}`;

          body.querySelectorAll("[data-ns-mode]").forEach((b) => {
            b.onclick = async () => {
              mode = b.dataset.nsMode;
              if (mode === "echo") await loadEcho();
              if (mode === "council" && !councilLoaded) await loadCouncil();
              if (mode === "import" && importSub === "chron" && !chronLoaded) await loadChron();
              renderDialogBody();
            };
          });

          const nameIn = $("#nsDraftName", body);
          if (nameIn) {
            nameIn.oninput = () => {
              if (mode === "manual") form.manual.name = nameIn.value;
              else if (mode === "echo") form.echo.name = nameIn.value;
              else if (mode === "council") form.council.name = nameIn.value;
              else if (mode === "import" && importSub === "doc") form.doc.name = nameIn.value;
              else if (mode === "import" && importSub === "chron") form.chron.name = nameIn.value;
              syncFooter();
            };
            nameIn.onkeydown = (ev) => {
              if (ev.key === "Enter" && resolveStudyPayload().name) {
                ev.preventDefault();
                doCreate();
              }
            };
          }
          const mdIn = $("#nsDraftMd", body);
          if (mdIn) {
            mdIn.oninput = () => {
              if (mode === "echo") {
                form.echo.markdown = mdIn.value;
              } else {
                form.doc.markdown = mdIn.value;
                if (!form.doc.name.trim()) {
                  const parsed = extractDraftMeta(form.doc.markdown);
                  if (parsed.title && nameIn) {
                    form.doc.name = parsed.title;
                    nameIn.value = parsed.title;
                  }
                }
              }
              syncFooter();
            };
          }

          // Echo handlers (strictly ONE Echo action button!)
          const openEcho = async () => {
            try {
              const r = await api.openSiblingApp("le");
              toast(r.message || "已開啟 L-Echo");
              window.LoreShell?.focus?.now?.();
              setTimeout(async () => { await loadEcho(); if (mode === "echo") renderDialogBody(); }, 900);
            } catch (e) { toast(e.message, true); }
          };
          const openEchoBtn = $("#nsOpenEcho", body);
          if (openEchoBtn) openEchoBtn.onclick = openEcho;
          const resetEchoBtn = $("#nsResetEcho", body);
          if (resetEchoBtn) {
            resetEchoBtn.onclick = async () => {
              echoData = await api.setEchoDraft({ topic: "", reset: true }).catch(() => ({ echo_running: echoData.echo_running, topic: "", turns: [], draft_markdown: null }));
              form.echo = { name: "", summary: "", markdown: "", experiments: [] };
              renderDialogBody();
            };
          }
          const refEchoBtn = $("#nsRefreshEcho", body);
          if (refEchoBtn) refEchoBtn.onclick = async () => { await loadEcho(); renderDialogBody(); };
          const sendEchoBtn = $("#nsSendEcho", body);
          if (sendEchoBtn) {
            sendEchoBtn.onclick = async () => {
              const topic = $("#nsEchoTopic", body)?.value.trim() || "";
              try {
                echoData = await api.setEchoDraft({ topic, reset: false });
                await api.openSiblingApp("le").catch(() => {});
                window.LoreShell?.focus?.now?.();
                toast("已交給 L-Echo");
                setTimeout(async () => { await loadEcho(); if (mode === "echo") renderDialogBody(); }, 900);
              } catch (e) { toast(e.message, true); }
            };
          }
          const echoTopicIn = $("#nsEchoTopic", body);
          if (echoTopicIn && sendEchoBtn) {
            echoTopicIn.onkeydown = (ev) => {
              if (ev.key === "Enter") { ev.preventDefault(); sendEchoBtn.click(); }
            };
          }

          // Council handlers
          const openCouncil = async () => {
            try { const r = await api.openSiblingApp("lc"); toast(r.message || "已開啟 L-Council"); }
            catch (e) { toast(e.message, true); }
          };
          const openC = $("#nsOpenCouncil", body);
          if (openC) openC.onclick = openCouncil;
          const openCE = $("#nsOpenCouncilEmpty", body);
          if (openCE) openCE.onclick = openCouncil;
          const refC = $("#nsRefreshCouncil", body);
          if (refC) refC.onclick = async () => { await loadCouncil(); renderDialogBody(); };
          body.querySelectorAll("[data-council-id]").forEach((b) => {
            b.onclick = () => {
              const m = councilList.find((x) => x.id === b.dataset.councilId);
              if (m) { pickCouncil(m); renderDialogBody(); }
            };
          });

          // Import / Chron handlers
          body.querySelectorAll("#nsImpSeg [data-isub]").forEach((b) => {
            b.onclick = async () => {
              importSub = b.dataset.isub;
              if (importSub === "chron" && !chronLoaded) await loadChron();
              renderDialogBody();
            };
          });
          const filePick = $("#nsFilePick", body);
          if (filePick) {
            filePick.onchange = async (ev) => {
              const f = ev.target.files?.[0];
              if (!f) return;
              const raw = await f.text();
              const parsed = extractDraftMeta(raw, f.name);
              form.doc.name = parsed.title;
              form.doc.summary = parsed.summary;
              form.doc.markdown = parsed.markdown;
              form.doc.experiments = parsed.experiments;
              toast(`已讀取 ${f.name}`);
              renderDialogBody();
            };
          }
          const openCh = $("#nsOpenChron", body);
          if (openCh) {
            openCh.onclick = async () => {
              try { const r = await api.openSiblingApp("ch"); toast(r.message || "已開啟 L-Chron"); }
              catch (e) { toast(e.message, true); }
            };
          }
          const refCh = $("#nsRefreshChron", body);
          if (refCh) refCh.onclick = async () => { await loadChron(); renderDialogBody(); };
          body.querySelectorAll("[data-chron-id]").forEach((b) => {
            b.onclick = () => {
              const p = chronList.find((x) => x.id === b.dataset.chronId);
              if (p) { pickChron(p); renderDialogBody(); }
            };
          });
          syncFooter();
        };

        renderDialogBody();
        if (mode === "echo") loadEcho().then(renderDialogBody);
        if (mode === "council") loadCouncil().then(renderDialogBody);
      },
      actions: [{ label: "取消" }],
    });
  }

  function showNewExperimentDialog() {
    if (!state.activeStudyId) { showNewStudyDialog(); return; }
    const study = state.studyDetail?.bundle?.study;
    const existingExps = state.studyDetail?.bundle?.experiments || [];
    const inheritedExp = existingExps.find((e) => (e.primary_metric || "").trim());
    const defaultMetric = inheritedExp?.primary_metric || "";
    const defaultUnit = inheritedExp?.primary_unit || "";
    const hasWorkspace = Boolean(study?.default_host_id && study?.work_dir && study.work_dir.trim());
    const buildPayload = (body) => ({
      title: $("#neTitle", body).value.trim(),
      change: $("#neChange", body).value.trim(),
      purpose: "",
      primary_metric: $("#neMetric", body).value.trim(),
      primary_unit: $("#neUnit", body).value.trim(),
    });
    const actions = [{ label: "取消" }];
    if (hasWorkspace) {
      actions.push(
        {
          label: "僅新增紀錄",
          run: async (_dlg, body) => {
            const payload = buildPayload(body);
            if (!payload.title) { toast("請輸入實驗名稱", true); return false; }
            const exp = await api.addExperiment(state.activeStudyId, payload);
            state.activeExpId = exp?.id || state.activeExpId;
            await loadAll();
            toast(`已新增 ${exp?.id || "新實驗"}`);
          },
        },
        {
          label: "建立並進工作台",
          icon: "play",
          primary: true,
          run: async (_dlg, body) => {
            const payload = buildPayload(body);
            if (!payload.title) { toast("請輸入實驗名稱", true); return false; }
            const exp = await api.addExperiment(state.activeStudyId, payload);
            state.activeExpId = exp?.id || state.activeExpId;
            state.openFilePath = null;
            await loadAll();
            toast(`已新增 ${exp?.id || "新實驗"}`);
            await switchView("workbench");
          },
        },
      );
    } else {
      actions.push({
        label: "建立實驗",
        primary: true,
        run: async (_dlg, body) => {
          const payload = buildPayload(body);
          if (!payload.title) { toast("請輸入實驗名稱", true); return false; }
          const exp = await api.addExperiment(state.activeStudyId, payload);
          state.activeExpId = exp?.id || state.activeExpId;
          await loadAll();
          toast(`已新增 ${exp?.id || "新實驗"}`);
        },
      });
    }
    LoreShell.form({
      title: "開始新實驗",
      build(body) {
        body.innerHTML = `
          <div class="f-row"><label>實驗名稱</label><input class="f-in" id="neTitle" placeholder="例如：Baseline 基準實驗"></div>
          <div class="f-row"><label>這次改動什麼</label><input class="f-in" id="neChange" placeholder="例如：CosineAnnealingLR，其餘不變"></div>
          <div class="f-grid2">
            <div class="f-row"><label>主指標（選填）</label><input class="f-in" id="neMetric" value="${esc(defaultMetric)}" placeholder="例如：mAP、Accuracy、Loss"></div>
            <div class="f-row"><label>單位（選填）</label><input class="f-in" id="neUnit" value="${esc(defaultUnit)}" placeholder="例如：% 或留空"></div>
          </div>`;
      },
      actions,
    });
  }

  function showForkDialog(studyId, parentId) {
    LoreShell.form({
      title: `從 ${parentId} 延伸新組`,
      build(body) {
        body.innerHTML = `
          <div class="f-row"><label>新實驗名稱</label><input class="f-in" id="fkTitle" placeholder="調整權重為 0.4"></div>
          <div class="f-row"><label>相對 ${esc(parentId)} 改動</label><input class="f-in" id="fkChange" placeholder="boundary_weight 0.3 → 0.4"></div>`;
      },
      actions: [
        { label: "取消" },
        {
          label: "建立新組",
          primary: true,
          run: async (_dlg, body) => {
            await api.forkExperiment(studyId, parentId, {
              title: $("#fkTitle", body).value.trim(),
              change: $("#fkChange", body).value.trim(),
              purpose: "",
            });
            await loadAll();
            toast("已延伸新實驗組");
          },
        },
      ],
    });
  }

  function showAddNoteDialog() {
    LoreShell.form({
      title: "新增筆記",
      build(body) {
        body.innerHTML = `<div class="f-row"><label>觀察</label><textarea class="f-in" id="ntText" rows="3" placeholder="記錄有效原因或下一步方向..."></textarea></div>`;
      },
      actions: [
        { label: "取消" },
        {
          label: "儲存",
          primary: true,
          run: async (_dlg, body) => {
            const text = $("#ntText", body).value.trim();
            if (!text) return false;
            await api.addThought(state.activeStudyId, text, [state.activeExpId || "E1"]);
            state.studyDetail = await api.study(state.activeStudyId);
            toast("已記錄");
            renderMain();
          },
        },
      ],
    });
  }

  function showRegisterDatasetDialog() {
    LoreShell.form({
      title: "新增資料集",
      build(body) {
        body.innerHTML = `
          <div class="f-row"><label>名稱</label><input class="f-in" id="dsName" placeholder="影像分割基準集"></div>
          <div class="f-row"><label>環境變數</label><input class="f-in mono" id="dsEnv" placeholder="DATA_SEG_BENCH"></div>`;
      },
      actions: [
        { label: "取消" },
        {
          label: "建立",
          primary: true,
          run: async (_dlg, body) => {
            await api.saveDataset({
              id: "",
              name: $("#dsName", body).value.trim(),
              summary: "",
              domain: "研究",
              version: "v1.0",
              default_env_var: $("#dsEnv", body).value.trim() || "DATA_ROOT",
              tags: [],
            });
            state.datasetsData = await api.datasets();
            toast("已新增資料集");
            renderMain();
          },
        },
      ],
    });
  }

  function showAddLocationDialog(dsId, hosts) {
    LoreShell.form({
      title: "新增路徑",
      build(body) {
        body.innerHTML = `
          <div class="f-grid2">
            <div class="f-row"><label>主機</label><select class="f-in" id="alHost">${hosts.map((h) => `<option value="${esc(h.id)}">${esc(h.name)}</option>`).join("")}</select></div>
            <div class="f-row"><label>角色</label><select class="f-in" id="alRole"><option value="archive">唯讀主檔</option><option value="hot_cache">高速快取</option><option value="dev_subset">小樣本</option></select></div>
          </div>
          <div class="f-row"><label>路徑</label><input class="f-in mono" id="alPath" placeholder="/fastdata/cache/dataset"></div>`;
      },
      actions: [
        { label: "取消" },
        {
          label: "新增",
          primary: true,
          run: async (_dlg, body) => {
            await api.addLocation(dsId, {
              host_id: $("#alHost", body).value,
              path: $("#alPath", body).value.trim(),
              role: $("#alRole", body).value,
              protected: $("#alRole", body).value === "archive",
            });
            state.datasetsData = await api.datasets();
            toast("已新增路徑");
            renderMain();
          },
        },
      ],
    });
  }

  // ── Keyboard Shortcuts (1-4 quick views) ────────────────────────────────
  document.addEventListener("keydown", (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (/INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName || "")) return;
    if (document.querySelector("dialog[open]")) return;
    if (e.key === "1") switchView("overview");
    else if (e.key === "2") switchView("workbench");
    else if (e.key === "3") switchView("experiments");
    else if (e.key === "4") switchView("datasets");
  });

  // ── Boot ────────────────────────────────────────────────────────────────
  mountShell();
  renderMain();
  paintAmb();
  window.addEventListener("resize", paintAmb);
  new MutationObserver(paintAmb).observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "data-mode"],
  });
  boot();
})();
