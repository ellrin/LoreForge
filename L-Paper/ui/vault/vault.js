// Shared Lore Vault & Auto-Filing UI controller (window.PCVault).
// Talks to /api/vault/* (status, tree, entry, organize, move, undo, tags)
// and provides path formatting, post-save auto-filing, undo toast,
// interactive status chip + popover, sidebar metadata panel, and home badges.
(() => {
  "use strict";

  const MIN_AUTO_CHARS = 20;
  const TOAST_UNDO_MS = 10000;
  const DRAFT_LABEL = "草稿 · 存檔時自動歸類";
  const EXTERNAL_LABEL = "外部檔案 · 點此收進 Lore 庫";
  const SEP = " › ";

  let uidSeq = 0;
  let activePop = null;

  // Fallback inline SVG paths when commons/ui/icons.js is not loaded (e.g. unit tests).
  const FALLBACK_ICONS = {
    folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>',
    lock: '<rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/>',
    spark: '<path d="M12 3v4M12 17v4M3 12h4M17 12h4M6 6l2.5 2.5M15.5 15.5 18 18M18 6l-2.5 2.5M8.5 15.5 6 18"/>',
    chevron: '<path d="m6 9 6 6 6-6"/>',
    tag: '<path d="M3 12V4a1 1 0 0 1 1-1h8l9 9-9 9Z"/><circle cx="8" cy="8" r="1.4"/>',
    refresh: '<path d="M21 12a9 9 0 1 1-3-6.7L21 8"/><path d="M21 3v5h-5"/>',
  };

  function makeEl(tag, cls, text) {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  }

  function makeIcon(name) {
    if (typeof window !== "undefined" && typeof window.icon === "function") {
      try {
        return window.icon(name);
      } catch {}
    }
    if (typeof document === "undefined" || !document.createElementNS) {
      return makeEl("span", "vault-ico");
    }
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("class", "i");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    svg.innerHTML = FALLBACK_ICONS[name] || "";
    return svg;
  }

  function notify(msg, opt) {
    if (typeof window !== "undefined" && window.LoreShell && typeof window.LoreShell.toast === "function") {
      return window.LoreShell.toast(msg, opt);
    }
    return null;
  }

  async function request(url, { method = "GET", body } = {}) {
    const opts = { method };
    if (body !== undefined) {
      opts.headers = { "Content-Type": "application/json" };
      opts.body = JSON.stringify(body);
    }
    const res = await fetch(url, opts);
    const text = typeof res.text === "function" ? await res.text() : "";
    let data = null;
    if (text) {
      try {
        data = JSON.parse(text);
      } catch {
        data = null;
      }
    } else if (typeof res.json === "function" && res.ok) {
      try {
        data = await res.json();
      } catch {
        data = null;
      }
    }
    if (!res.ok) {
      const msg = (data && typeof data.error === "string" && data.error)
        || (data && typeof data.message === "string" && data.message)
        || text
        || `HTTP ${res.status}`;
      const err = new Error(msg);
      err.status = res.status;
      throw err;
    }
    return data;
  }

  // ── Pure helpers ──────────────────────────────────────────────

  /** Inspect either a flat VaultEntry or an /api/vault/entry wrapper object. */
  function inspectVault(vault) {
    if (!vault || typeof vault !== "object") {
      return { inVault: false, inDrafts: true, isExternal: false, entry: null, parts: [], tags: [], pinned: false };
    }
    const entry = vault.entry !== undefined
      ? vault.entry
      : (vault.l1 || vault.l2 || vault.l3 || Array.isArray(vault.tags) || typeof vault.pinned === "boolean" ? vault : null);
    const inDrafts = Boolean(vault.in_drafts ?? vault.inDrafts);
    const parts = [entry?.l1, entry?.l2, entry?.l3]
      .map((s) => String(s ?? "").trim())
      .filter(Boolean);
    const explicitInVault = vault.in_vault ?? vault.inVault;
    const explicitExternal = Boolean(vault.external) || (explicitInVault === false && !inDrafts);
    const inVault = !inDrafts && !explicitExternal && (explicitInVault === true || parts.length > 0);
    const isExternal = !inDrafts && !inVault && explicitExternal;
    const tags = normalizeTags(entry?.tags);
    const pinned = Boolean(entry?.pinned);
    return { inVault, inDrafts, isExternal, entry, parts, tags, pinned };
  }

  /** Format a vault entry/status into a readable 3-layer breadcrumb or status label. */
  function formatPath(vault) {
    const info = inspectVault(vault);
    if (info.inDrafts) return DRAFT_LABEL;
    if (info.parts.length > 0) return info.parts.join(SEP);
    if (info.isExternal) return EXTERNAL_LABEL;
    return DRAFT_LABEL;
  }

  /** Clean, trim, strip leading '#', and deduplicate a tag list. */
  function normalizeTags(tags) {
    if (!Array.isArray(tags)) return [];
    const seen = new Set();
    const out = [];
    for (const raw of tags) {
      const clean = String(raw ?? "").trim().replace(/^#+/, "").trim();
      if (!clean) continue;
      const key = clean.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      out.push(clean);
    }
    return out;
  }

  /** Add one (or comma/Chinese-comma separated) tag(s) to an existing tag list with deduplication. */
  function addTag(existing, rawInput) {
    const base = normalizeTags(existing);
    const incoming = String(rawInput ?? "")
      .split(/[,，]+/)
      .map((s) => s.trim().replace(/^#+/, "").trim())
      .filter(Boolean);
    if (!incoming.length) return base;
    return normalizeTags([...base, ...incoming]);
  }

  /** Remove a tag (case-insensitive match) from an existing tag list. */
  function removeTag(existing, target) {
    const key = String(target ?? "").trim().replace(/^#+/, "").trim().toLowerCase();
    if (!key) return normalizeTags(existing);
    return normalizeTags(existing).filter((t) => t.toLowerCase() !== key);
  }

  /** Build a validated payload for POST /api/vault/move. */
  function buildMovePayload({ format, id, path, l1, l2, l3, filename, tags, pinned } = {}) {
    const cleanL1 = String(l1 ?? "").trim();
    const cleanL2 = String(l2 ?? "").trim();
    const cleanL3 = String(l3 ?? "").trim();
    const cleanFile = String(filename ?? "").trim();
    const payload = {
      format,
      id,
      l1: cleanL1,
      l2: cleanL2,
      l3: cleanL3,
    };
    if (path != null && String(path).trim() !== "") payload.path = String(path);
    if (cleanFile) payload.filename = cleanFile;
    if (Array.isArray(tags)) payload.tags = normalizeTags(tags);
    if (typeof pinned === "boolean") payload.pinned = pinned;
    return payload;
  }

  function formatMoveToast(res, prefix = "已自動歸檔至") {
    const target = res?.entry || res?.plan;
    const parts = [target?.l1, target?.l2, target?.l3]
      .map((s) => String(s ?? "").trim())
      .filter(Boolean);
    let msg = parts.length ? `${prefix} ${parts.join(SEP)}` : `${prefix} Lore 庫`;
    if (Array.isArray(res?.created_dirs) && res.created_dirs.length > 0) {
      msg += " (新建資料夾)";
    }
    if (res?.plan?.used_fallback) {
      msg += " (離線規則)";
    }
    return msg;
  }

  function extractL2Options(tree, l1) {
    const seen = new Set();
    const out = [];
    const push = (v) => {
      const s = String(v ?? "").trim();
      if (!s || seen.has(s)) return;
      seen.add(s);
      out.push(s);
    };
    if (tree?.l2_by_l1 && Array.isArray(tree.l2_by_l1[l1])) {
      tree.l2_by_l1[l1].forEach(push);
    }
    if (Array.isArray(tree?.folders)) {
      for (const f of tree.folders) {
        if (!l1 || f.l1 === l1) push(f.l2);
      }
    }
    return out;
  }

  function extractL3Options(tree, l1, l2) {
    const seen = new Set();
    const out = [];
    const push = (v) => {
      const s = String(v ?? "").trim();
      if (!s || seen.has(s)) return;
      seen.add(s);
      out.push(s);
    };
    const map = tree?.l3_by_l1_l2;
    if (map && typeof map === "object") {
      const direct = map[`${l1}/${l2}`] ?? map[`${l1}::${l2}`] ?? (map[l1] && typeof map[l1] === "object" ? map[l1][l2] : null);
      if (Array.isArray(direct)) direct.forEach(push);
    }
    if (Array.isArray(tree?.folders)) {
      for (const f of tree.folders) {
        if ((!l1 || f.l1 === l1) && (!l2 || f.l2 === l2)) push(f.l3);
      }
    }
    return out;
  }

  // ── Backend API calls ─────────────────────────────────────────

  function getStatus() {
    return request("/api/vault/status");
  }

  function getTree() {
    return request("/api/vault/tree");
  }

  function getEntry(absPath) {
    return request(`/api/vault/entry?path=${encodeURIComponent(String(absPath ?? ""))}`);
  }

  function updateTags({ format, id, path, tags, pinned }) {
    const body = { format, id };
    if (path != null && String(path) !== "") body.path = path;
    if (Array.isArray(tags)) body.tags = normalizeTags(tags);
    if (typeof pinned === "boolean") body.pinned = pinned;
    return request("/api/vault/tags", { method: "PUT", body });
  }

  async function undo(moveId, onRelocated) {
    if (!moveId) return null;
    try {
      const res = await request("/api/vault/undo", { method: "POST", body: { move_id: moveId } });
      await onRelocated?.(res);
      notify("已復原原本位置");
      return res;
    } catch (err) {
      notify(err?.message || "復原位置失敗", { err: true });
      return null;
    }
  }

  async function organizeNow({ format, id, path, forceMove = true, hint, onRelocated } = {}) {
    const body = { format, id, force_move: Boolean(forceMove) };
    if (path != null && String(path) !== "") body.path = path;
    if (hint != null && String(hint).trim() !== "") body.hint = String(hint).trim();
    try {
      const res = await request("/api/vault/organize", { method: "POST", body });
      await onRelocated?.(res);
      if (res?.moved) {
        const msg = formatMoveToast(res, "已自動歸檔至");
        const opt = { ms: TOAST_UNDO_MS };
        if (res.move_id) {
          opt.action = { label: "復原", run: () => undo(res.move_id, onRelocated) };
        }
        notify(msg, opt);
      } else if (res?.entry?.pinned) {
        notify("位置已鎖定，僅更新標籤");
      } else {
        notify("已在最適分類，已更新標籤");
      }
      return res;
    } catch (err) {
      notify(err?.message || "自動歸檔失敗", { err: true });
      return null;
    }
  }

  async function move({ format, id, path, l1, l2, l3, filename, tags, pinned, onRelocated } = {}) {
    const body = buildMovePayload({ format, id, path, l1, l2, l3, filename, tags, pinned });
    if (!body.l1) {
      notify("請選擇第一層分類", { err: true });
      return null;
    }
    try {
      const res = await request("/api/vault/move", { method: "POST", body });
      await onRelocated?.(res);
      if (res?.moved) {
        const msg = formatMoveToast(res, "已移動至");
        const opt = { ms: TOAST_UNDO_MS };
        if (res.move_id) {
          opt.action = { label: "復原", run: () => undo(res.move_id, onRelocated) };
        }
        notify(msg, opt);
      } else {
        notify("已更新位置資訊");
      }
      return res;
    } catch (err) {
      notify(err?.message || "移動檔案失敗", { err: true });
      return null;
    }
  }

  async function onAfterSave({ format, id, path, inDrafts, inVault, contentChars, onRelocated, onUpdated, minChars = MIN_AUTO_CHARS } = {}) {
    const notifyRelocated = onRelocated || onUpdated;
    if (inDrafts) {
      if (typeof contentChars === "number" && contentChars < minChars) {
        return null;
      }
      const body = { format, id, force_move: true };
      if (path != null && String(path) !== "") body.path = path;
      try {
        const res = await request("/api/vault/organize", { method: "POST", body });
        if (res?.moved) {
          await notifyRelocated?.(res);
          const msg = formatMoveToast(res, "已自動歸檔至");
          const opt = { ms: TOAST_UNDO_MS };
          if (res.move_id) {
            opt.action = { label: "復原", run: () => undo(res.move_id, notifyRelocated) };
          }
          notify(msg, opt);
        } else if (res?.entry) {
          await notifyRelocated?.(res);
        }
        return res;
      } catch (err) {
        notify(err?.message || "自動歸檔失敗", { err: true });
        return null;
      }
    }

    // Do NOT send external / non-vault files to the organizer or LLM on save.
    if (inVault === false) {
      return null;
    }

    // Already filed in vault: silently refresh tags without moving the file.
    const body = { format, id, force_move: false };
    if (path != null && String(path) !== "") body.path = path;
    try {
      const res = await request("/api/vault/organize", { method: "POST", body });
      if (res?.entry) {
        await notifyRelocated?.(res);
      }
      return res;
    } catch {
      return null;
    }
  }

  // ── UI context state helper ───────────────────────────────────

  function createSession(ctx = {}) {
    const ctxInDrafts = ctx.inDrafts ?? ctx.in_drafts;
    const ctxInVault = ctx.inVault ?? ctx.in_vault;
    let rawVault;
    if (ctx.vault && typeof ctx.vault === "object") {
      // Merge explicit ctx.inDrafts / ctx.inVault if caller passed a flat VaultEntry alongside flags
      if (ctx.vault.entry === undefined && (ctxInDrafts !== undefined || ctxInVault !== undefined)) {
        rawVault = {
          in_vault: ctxInVault !== undefined ? Boolean(ctxInVault) : Boolean(ctx.vault.l1 || ctx.vault.l2 || ctx.vault.l3),
          in_drafts: Boolean(ctxInDrafts),
          external: ctx.external,
          entry: ctx.vault,
        };
      } else {
        rawVault = ctx.vault;
      }
    } else if (ctxInDrafts !== undefined || ctxInVault !== undefined || ctx.external !== undefined || ctx.entry !== undefined) {
      rawVault = {
        in_vault: ctxInVault !== undefined ? Boolean(ctxInVault) : Boolean(ctxInDrafts),
        in_drafts: Boolean(ctxInDrafts),
        external: ctx.external !== undefined ? Boolean(ctx.external) : (!ctxInDrafts && !ctxInVault),
        entry: ctx.entry ?? null,
      };
    } else {
      rawVault = ctx.vault;
    }
    const info = inspectVault(rawVault);
    const cb = ctx.onRelocated || ctx.onUpdated;
    return {
      format: ctx.format || info.entry?.format || "txt",
      id: ctx.id ?? info.entry?.id ?? "",
      path: ctx.path ?? "",
      vault: {
        in_vault: info.inVault,
        in_drafts: info.inDrafts,
        external: info.isExternal,
        entry: info.entry ? { ...info.entry, tags: [...info.tags] } : null,
      },
      onRelocated: cb,
      onTagsChanged: ctx.onTagsChanged || ctx.onUpdated,
      onChange: ctx.onChange,
    };
  }

  function applyRelocation(session, res) {
    if (!res) return;
    if (res.id != null) session.id = res.id;
    if (res.path != null) session.path = res.path;
    if (res.entry) {
      const entry = { ...res.entry, tags: normalizeTags(res.entry.tags) };
      const hasLayers = Boolean(entry.l1 || entry.l2 || entry.l3);
      session.vault = {
        in_vault: hasLayers,
        in_drafts: !hasLayers,
        external: false,
        entry,
      };
    } else if (res.ok) {
      // Undo back to drafts or external path
      const inDrafts = typeof res.path === "string" && /[/\\]_drafts[/\\]/i.test(res.path);
      session.vault = {
        in_vault: false,
        in_drafts: inDrafts,
        external: !inDrafts,
        entry: null,
      };
    }
  }

  // ── Popover management ────────────────────────────────────────

  function closePopover() {
    if (!activePop) return;
    const { el, anchor, onAway, onKey } = activePop;
    if (anchor && typeof anchor.setAttribute === "function") {
      anchor.setAttribute("aria-expanded", "false");
    }
    el.remove();
    document.removeEventListener("pointerdown", onAway, true);
    document.removeEventListener("keydown", onKey, true);
    activePop = null;
  }

  function placePopover(pop, anchor) {
    if (typeof window !== "undefined" && window.LoreShell && typeof window.LoreShell.place === "function") {
      window.LoreShell.place(pop, anchor, 6);
      return;
    }
    if (!anchor || typeof anchor.getBoundingClientRect !== "function") return;
    const r = anchor.getBoundingClientRect();
    const w = pop.offsetWidth || 320;
    const h = pop.offsetHeight || 240;
    const vw = typeof innerWidth === "number" ? innerWidth : 1024;
    const vh = typeof innerHeight === "number" ? innerHeight : 768;
    const below = r.bottom + 6 + h < vh - 8 || r.top - 6 - h < 8;
    pop.style.top = `${Math.max(8, below ? r.bottom + 6 : r.top - 6 - h)}px`;
    pop.style.left = `${Math.max(8, Math.min(r.left, vw - w - 8))}px`;
  }

  function openPopover(anchor, ctx = {}) {
    if (activePop && activePop.anchor === anchor) {
      closePopover();
      return null;
    }
    closePopover();

    const pop = makeEl("div", "vault-pop");
    pop.setAttribute("role", "dialog");
    pop.setAttribute("aria-label", "Lore 庫歸檔資訊");

    const host = anchor?.closest?.("dialog[open]") || document.body;
    host.append(pop);

    renderPanel(pop, ctx);
    placePopover(pop, anchor);

    if (anchor && typeof anchor.setAttribute === "function") {
      anchor.setAttribute("aria-expanded", "true");
    }

    const onAway = (e) => {
      if (!pop.contains(e.target) && !(anchor && anchor.contains && anchor.contains(e.target))) {
        closePopover();
      }
    };
    const onKey = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        closePopover();
        anchor?.focus?.();
      }
    };
    setTimeout(() => document.addEventListener("pointerdown", onAway, true), 0);
    document.addEventListener("keydown", onKey, true);

    activePop = { el: pop, anchor, onAway, onKey };
    return { el: pop, close: closePopover };
  }

  // ── Chip component ────────────────────────────────────────────

  function renderChip(container, ctx = {}) {
    if (!container) return null;
    const session = createSession(ctx);

    let currentBtn = null;

    const drawChip = () => {
      const info = inspectVault(session.vault);
      const label = formatPath(session.vault);
      const cls = [
        "vault-chip",
        info.inDrafts ? "is-draft" : info.isExternal ? "is-external" : "is-filed",
        info.pinned ? "is-pinned" : "",
      ].filter(Boolean).join(" ");

      const wasAnchor = Boolean(activePop && currentBtn && activePop.anchor === currentBtn);
      const btn = makeEl("button", cls);
      btn.type = "button";
      btn.title = info.entry?.rel_path || session.path || label;
      btn.setAttribute("aria-haspopup", "dialog");
      btn.setAttribute("aria-expanded", String(wasAnchor));

      btn.append(makeIcon("folder"), makeEl("span", "vault-chip-text", label));
      if (info.pinned) {
        const lockWrap = makeEl("span", "vault-chip-lock");
        lockWrap.title = "已鎖定位置";
        lockWrap.append(makeIcon("lock"));
        btn.append(lockWrap);
      }
      const chev = makeEl("span", "vault-chip-chev");
      chev.append(makeIcon("chevron"));
      btn.append(chev);

      btn.onclick = () => {
        openPopover(btn, {
          ...ctx,
          format: session.format,
          id: session.id,
          path: session.path,
          vault: session.vault,
          onRelocated: async (res) => {
            applyRelocation(session, res);
            drawChip();
            await (ctx.onRelocated || ctx.onUpdated)?.(res);
          },
          onTagsChanged: (entry) => {
            if (entry && session.vault.entry) {
              session.vault.entry = { ...session.vault.entry, ...entry, tags: normalizeTags(entry.tags) };
            }
            drawChip();
            if (ctx.onTagsChanged) ctx.onTagsChanged(entry);
            else if (ctx.onUpdated) ctx.onUpdated({ entry });
          },
          onChange: (v) => {
            session.vault = v;
            drawChip();
            ctx.onChange?.(v);
          },
        });
      };

      container.replaceChildren(btn);
      currentBtn = btn;
      if (wasAnchor && activePop) activePop.anchor = btn;
      return btn;
    };

    return drawChip();
  }

  // ── Panel component (sidebar & popover) ───────────────────────

  function renderPanel(container, ctx = {}) {
    if (!container) return null;
    const session = createSession(ctx);
    let moveOpen = false;
    let cachedTree = null;
    let fetchedEntry = false;
    let busy = false;

    const uid = ++uidSeq;
    const l2ListId = `vault-l2-${uid}`;
    const l3ListId = `vault-l3-${uid}`;
    const tagListId = `vault-tags-${uid}`;

    async function ensureTree() {
      if (cachedTree) return cachedTree;
      try {
        cachedTree = await getTree();
      } catch {
        cachedTree = { categories: [], folders: [], l2_by_l1: {}, l3_by_l1_l2: {}, known_tags: [] };
      }
      return cachedTree;
    }

    function fillDatalist(dl, items) {
      dl.replaceChildren();
      for (const item of items) {
        const opt = makeEl("option");
        opt.value = item;
        dl.append(opt);
      }
    }

    async function persistTags(nextTags, nextPinned) {
      try {
        const payload = { format: session.format, id: session.id, path: session.path };
        if (Array.isArray(nextTags)) payload.tags = nextTags;
        if (typeof nextPinned === "boolean") payload.pinned = nextPinned;
        const res = await updateTags(payload);
        if (res?.entry) {
          session.vault.entry = { ...res.entry, tags: normalizeTags(res.entry.tags) };
          ctx.onTagsChanged?.(session.vault.entry);
          ctx.onChange?.(session.vault);
        }
        return res;
      } catch (err) {
        notify(err?.message || "更新標籤失敗", { err: true });
        return null;
      }
    }

    function draw() {
      const info = inspectVault(session.vault);
      const panel = makeEl("div", "vault-panel");

      // 1. Path header + Pin toggle
      const head = makeEl("div", "vault-head");
      const crumbs = makeEl("div", "vault-crumbs");
      crumbs.append(makeIcon("folder"));
      if (info.inVault && info.parts.length) {
        info.parts.forEach((seg, idx) => {
          if (idx > 0) crumbs.append(makeEl("span", "vault-sep", "›"));
          crumbs.append(makeEl("span", "vault-crumb", seg));
        });
      } else if (info.inDrafts) {
        crumbs.append(makeEl("span", "vault-crumb is-muted", DRAFT_LABEL));
      } else {
        crumbs.append(makeEl("span", "vault-crumb is-muted", "外部檔案 · 尚未收進 Lore 庫"));
      }
      head.append(crumbs);

      if (info.inVault) {
        const metaRow = makeEl("div", "vault-meta-row");
        if (info.entry?.rel_path) {
          const rel = makeEl("span", "vault-relpath", info.entry.rel_path);
          rel.title = info.entry.rel_path;
          metaRow.append(rel);
        }
        const pinLabel = makeEl("label", "vault-pin");
        const pinCb = makeEl("input");
        pinCb.type = "checkbox";
        pinCb.checked = info.pinned;
        pinCb.onchange = async () => {
          const want = pinCb.checked;
          pinCb.disabled = true;
          const res = await persistTags(undefined, want);
          pinCb.disabled = false;
          if (res?.entry) {
            notify(want ? "已鎖定位置，自動整理不會移動此檔" : "已解除位置鎖定");
            draw();
          } else {
            pinCb.checked = !want;
          }
        };
        pinLabel.append(pinCb, makeEl("span", "", "鎖定位置"));
        metaRow.append(pinLabel);
        head.append(metaRow);
      }
      panel.append(head);

      // 2. Editable tags
      const tagSec = makeEl("div", "vault-tags-sec");
      tagSec.append(makeEl("div", "vault-sec-lbl", "標籤"));
      const tagBox = makeEl("div", "vault-tags");

      for (const tag of info.tags) {
        const pill = makeEl("span", "vault-tag");
        pill.append(makeEl("span", "vault-tag-lbl", tag));
        const rm = makeEl("button", "vault-tag-x", "×");
        rm.type = "button";
        rm.setAttribute("aria-label", `移除標籤 ${tag}`);
        rm.onclick = async () => {
          const next = removeTag(info.tags, tag);
          const res = await persistTags(next);
          if (res?.entry) draw();
        };
        pill.append(rm);
        tagBox.append(pill);
      }

      const tagInput = makeEl("input", "vault-tag-in");
      tagInput.type = "text";
      tagInput.setAttribute("list", tagListId);
      tagInput.setAttribute("aria-label", "新增標籤");
      const canEditTags = info.inVault || info.inDrafts;
      tagInput.disabled = !canEditTags;
      tagInput.placeholder = canEditTags ? "新增標籤，按 Enter…" : "收進 Lore 庫後可編輯標籤";

      const tagDatalist = makeEl("datalist");
      tagDatalist.id = tagListId;
      if (cachedTree?.known_tags) fillDatalist(tagDatalist, cachedTree.known_tags);
      tagInput.onfocus = async () => {
        if (!cachedTree) {
          const t = await ensureTree();
          fillDatalist(tagDatalist, t.known_tags || []);
        }
      };
      tagInput.onkeydown = async (e) => {
        if (e.key !== "Enter" || e.isComposing) return;
        e.preventDefault();
        const raw = tagInput.value.trim();
        if (!raw) return;
        const next = addTag(info.tags, raw);
        tagInput.value = "";
        if (next.length === info.tags.length) return;
        tagInput.disabled = true;
        const res = await persistTags(next);
        tagInput.disabled = false;
        if (res?.entry) {
          draw();
          panel.querySelector?.(".vault-tag-in")?.focus?.();
        }
      };

      tagBox.append(tagInput, tagDatalist);
      tagSec.append(tagBox);
      panel.append(tagSec);

      // 3. Action buttons
      const actions = makeEl("div", "vault-actions");
      const handleRelocated = async (res) => {
        applyRelocation(session, res);
        cachedTree = null;
        await ctx.onRelocated?.(res);
        ctx.onChange?.(session.vault);
        draw();
      };

      if (!info.inVault) {
        const autoBtn = makeEl("button", "vault-btn is-primary");
        autoBtn.type = "button";
        autoBtn.disabled = busy;
        autoBtn.append(makeIcon("spark"), makeEl("span", "", busy ? "歸檔中…" : "自動歸檔至 Lore 庫"));
        autoBtn.onclick = async () => {
          if (busy) return;
          busy = true;
          draw();
          await organizeNow({
            format: session.format,
            id: session.id,
            path: session.path,
            forceMove: true,
            onRelocated: handleRelocated,
          });
          busy = false;
          draw();
        };
        actions.append(autoBtn);
      } else {
        const reorgBtn = makeEl("button", "vault-btn");
        reorgBtn.type = "button";
        reorgBtn.disabled = busy;
        reorgBtn.append(makeIcon("spark"), makeEl("span", "", busy ? "歸類中…" : "重新自動歸類"));
        reorgBtn.onclick = async () => {
          if (busy) return;
          busy = true;
          draw();
          await organizeNow({
            format: session.format,
            id: session.id,
            path: session.path,
            forceMove: true,
            onRelocated: handleRelocated,
          });
          busy = false;
          draw();
        };

        const moveBtn = makeEl("button", "vault-btn");
        moveBtn.type = "button";
        moveBtn.textContent = "手動調整位置…";
        moveBtn.setAttribute("aria-expanded", String(moveOpen));
        moveBtn.onclick = async () => {
          moveOpen = !moveOpen;
          if (moveOpen) await ensureTree();
          draw();
        };

        actions.append(reorgBtn, moveBtn);
      }
      panel.append(actions);

      // 4. Expandable inline manual move form
      if (info.inVault && moveOpen) {
        const form = makeEl("form", "vault-move-form");

        const tree = cachedTree || { categories: [], folders: [], l2_by_l1: {}, l3_by_l1_l2: {} };
        const curL1 = info.entry?.l1 || "";
        const curL2 = info.entry?.l2 || "";
        const curL3 = info.entry?.l3 || "";

        // L1 select
        const f1 = makeEl("label", "vault-field");
        f1.append(makeEl("span", "", "第一層分類 (L1)"));
        const sel1 = makeEl("select");
        sel1.name = "l1";
        const cats = [...new Set([...(tree.categories || []), ...(tree.folders || []).map((f) => f.l1), curL1].filter(Boolean))];
        if (!cats.length) {
          const opt = makeEl("option", "", "（尚未載入分類）");
          opt.value = "";
          sel1.append(opt);
        }
        for (const c of cats) {
          const opt = makeEl("option", "", c);
          opt.value = c;
          if (c === curL1) opt.selected = true;
          sel1.append(opt);
        }
        f1.append(sel1);

        // L2 input + datalist
        const f2 = makeEl("label", "vault-field");
        f2.append(makeEl("span", "", "第二層主題 (L2)"));
        const in2 = makeEl("input");
        in2.type = "text";
        in2.name = "l2";
        in2.value = curL2;
        in2.placeholder = "例如：醫學影像";
        in2.setAttribute("list", l2ListId);
        const dl2 = makeEl("datalist");
        dl2.id = l2ListId;
        f2.append(in2, dl2);

        // L3 input + datalist
        const f3 = makeEl("label", "vault-field");
        f3.append(makeEl("span", "", "第三層專案 (L3)"));
        const in3 = makeEl("input");
        in3.type = "text";
        in3.name = "l3";
        in3.value = curL3;
        in3.placeholder = "例如：視網膜分割";
        in3.setAttribute("list", l3ListId);
        const dl3 = makeEl("datalist");
        dl3.id = l3ListId;
        f3.append(in3, dl3);

        const refreshSuggestions = () => {
          fillDatalist(dl2, extractL2Options(tree, sel1.value));
          fillDatalist(dl3, extractL3Options(tree, sel1.value, in2.value.trim()));
        };
        sel1.onchange = refreshSuggestions;
        in2.oninput = refreshSuggestions;
        refreshSuggestions();

        // Optional filename
        const fFile = makeEl("label", "vault-field");
        fFile.append(makeEl("span", "", "檔名（選填）"));
        const inFile = makeEl("input");
        inFile.type = "text";
        inFile.placeholder = "留空保留原檔名";
        fFile.append(inFile);

        const foot = makeEl("div", "vault-move-foot");
        const cancelBtn = makeEl("button", "vault-btn", "取消");
        cancelBtn.type = "button";
        cancelBtn.onclick = () => {
          moveOpen = false;
          draw();
        };

        const applyBtn = makeEl("button", "vault-btn is-primary", "套用");
        applyBtn.type = "submit";
        foot.append(cancelBtn, applyBtn);

        form.onsubmit = async (e) => {
          e.preventDefault();
          applyBtn.disabled = true;
          const res = await move({
            format: session.format,
            id: session.id,
            path: session.path,
            l1: sel1.value,
            l2: in2.value,
            l3: in3.value,
            filename: inFile.value,
            tags: info.tags,
            pinned: info.pinned,
            onRelocated: handleRelocated,
          });
          applyBtn.disabled = false;
          if (res) {
            moveOpen = false;
            draw();
          }
        };

        form.append(f1, f2, f3, fFile, foot);
        panel.append(form);
      }

      container.replaceChildren(panel);
      if (activePop && activePop.el === container) {
        placePopover(activePop.el, activePop.anchor);
      }
      return panel;
    }

    const rendered = draw();

    // If caller supplied a path without vault metadata, lazily resolve /api/vault/entry once.
    if (!fetchedEntry && session.path && ctx.vault === undefined && ctx.entry === undefined && ctx.inVault === undefined && ctx.inDrafts === undefined) {
      fetchedEntry = true;
      getEntry(session.path).then((data) => {
        if (!data) return;
        session.vault = {
          in_vault: Boolean(data.in_vault),
          in_drafts: Boolean(data.in_drafts),
          external: !data.in_vault && !data.in_drafts,
          entry: data.entry ? { ...data.entry, tags: normalizeTags(data.entry.tags) } : null,
        };
        if (data.entry?.id && !session.id) session.id = data.entry.id;
        if (data.entry?.format && !ctx.format) session.format = data.entry.format;
        draw();
      }).catch(() => {});
    }

    return rendered;
  }

  // ── Home card & recent list badges ────────────────────────────

  function renderBadges(vault, maxTags = 3) {
    if (!vault || typeof vault !== "object") {
      return document.createDocumentFragment();
    }
    const info = inspectVault(vault);
    const hasPath = info.inVault && info.parts.length > 0;
    const hasTags = maxTags > 0 && info.tags.length > 0;
    if (!hasPath && !info.inDrafts && !hasTags) {
      return document.createDocumentFragment();
    }

    const wrap = makeEl("div", "vault-home-meta");

    if (hasPath) {
      const p = makeEl("span", "vault-home-path", info.parts.join(SEP));
      p.title = info.parts.join(SEP);
      wrap.append(p);
    } else if (info.inDrafts) {
      const p = makeEl("span", "vault-home-path is-draft", "草稿");
      p.title = DRAFT_LABEL;
      wrap.append(p);
    }

    if (hasTags) {
      const tagsRow = makeEl("div", "vault-home-tags");
      const shown = info.tags.slice(0, maxTags);
      for (const t of shown) {
        const pill = makeEl("span", "vault-tag is-compact");
        pill.append(makeEl("span", "vault-tag-lbl", t));
        tagsRow.append(pill);
      }
      if (info.tags.length > maxTags) {
        tagsRow.append(makeEl("span", "vault-tag is-compact is-more", `+${info.tags.length - maxTags}`));
      }
      wrap.append(tagsRow);
    }

    return wrap;
  }

  window.PCVault = {
    MIN_AUTO_CHARS,
    formatPath,
    onAfterSave,
    organizeNow,
    move,
    undo,
    updateTags,
    getStatus,
    getTree,
    getEntry,
    renderChip,
    openPopover,
    closePopover,
    renderPanel,
    renderBadges,
    // Pure helpers exported for reuse and unit testing
    normalizeTags,
    addTag,
    removeTag,
    buildMovePayload,
    formatMoveToast,
    extractL2Options,
    extractL3Options,
  };
})();
