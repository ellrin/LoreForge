// node L-Paper/ui/vault/tests/vault.test.js
"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const VAULT_JS = path.join(__dirname, "..", "vault.js");

const eq = (a, b) => assert.deepEqual(JSON.parse(JSON.stringify(a)), b);

function fakeFetch(routes = {}) {
  const calls = [];
  const fn = async (url, opts = {}) => {
    const method = (opts.method || "GET").toUpperCase();
    const body = opts.body;
    calls.push({ method, url, body });
    const key = Object.keys(routes).find((k) => {
      const [m, p] = k.split(" ");
      return m === method && (url === p || url.startsWith(p + "?"));
    });
    if (!key) {
      return {
        ok: false,
        status: 404,
        text: async () => JSON.stringify({ error: `no route ${method} ${url}` }),
        json: async () => ({ error: `no route ${method} ${url}` }),
      };
    }
    const result = await routes[key]({ method, url, body: body ? JSON.parse(body) : undefined, rawBody: body });
    if (result instanceof Error) throw result;
    const status = result?.status ?? 200;
    const textBody = result?.text !== undefined
      ? result.text
      : JSON.stringify(result?.json ?? {});
    return {
      ok: status >= 200 && status < 300,
      status,
      text: async () => textBody,
      json: async () => (result?.json !== undefined ? result.json : JSON.parse(textBody || "null")),
    };
  };
  fn.calls = calls;
  return fn;
}

// Minimal DOM stub for testing renderBadges / renderChip / renderPanel in vm.
function createFakeDocument() {
  class FakeNode {
    constructor(tag) {
      this.tagName = tag.toUpperCase();
      this.children = [];
      this.attributes = {};
      this.style = {};
      this.className = "";
      this.textContent = "";
      this.value = "";
      this.checked = false;
      this.disabled = false;
      this.selected = false;
      this.parentNode = null;
    }
    append(...nodes) {
      for (const n of nodes) {
        if (!n) continue;
        if (n.tagName === "#FRAGMENT") {
          this.append(...n.children);
        } else {
          n.parentNode = this;
          this.children.push(n);
        }
      }
    }
    replaceChildren(...nodes) {
      this.children = [];
      this.append(...nodes);
    }
    remove() {
      if (!this.parentNode) return;
      this.parentNode.children = this.parentNode.children.filter((c) => c !== this);
      this.parentNode = null;
    }
    setAttribute(k, v) {
      this.attributes[k] = String(v);
    }
    getAttribute(k) {
      return this.attributes[k] ?? null;
    }
    contains(target) {
      if (target === this) return true;
      return this.children.some((c) => c.contains?.(target));
    }
    closest() {
      return null;
    }
    getBoundingClientRect() {
      return { left: 20, right: 180, top: 20, bottom: 46, width: 160, height: 26 };
    }
    findAll(pred, out = []) {
      if (pred(this)) out.push(this);
      for (const c of this.children) c.findAll?.(pred, out);
      return out;
    }
    querySelector(sel) {
      if (sel.startsWith(".")) {
        const cls = sel.slice(1);
        return this.findAll((n) => n.className.split(/\s+/).includes(cls))[0] || null;
      }
      return this.findAll((n) => n.tagName.toLowerCase() === sel.toLowerCase())[0] || null;
    }
  }

  const listeners = new Map();
  const body = new FakeNode("body");
  return {
    body,
    createElement: (tag) => new FakeNode(tag),
    createElementNS: (_ns, tag) => new FakeNode(tag),
    createDocumentFragment: () => new FakeNode("#fragment"),
    addEventListener: (ev, fn) => {
      if (!listeners.has(ev)) listeners.set(ev, []);
      listeners.get(ev).push(fn);
    },
    removeEventListener: (ev, fn) => {
      if (!listeners.has(ev)) return;
      listeners.set(ev, listeners.get(ev).filter((f) => f !== fn));
    },
  };
}

function loadVault({ routes = {} } = {}) {
  const fetch = fakeFetch(routes);
  const toasts = [];
  const LoreShell = {
    toast(msg, opt = {}) {
      toasts.push({ msg, opt });
      return { msg, opt };
    },
    place(el) {
      el.style.top = "52px";
      el.style.left = "20px";
    },
  };
  const document = createFakeDocument();
  const window = {
    LoreShell,
    addEventListener: () => {},
    removeEventListener: () => {},
  };
  const ctx = vm.createContext({
    window,
    document,
    fetch,
    console,
    setTimeout,
    clearTimeout,
    Promise,
    Set,
    Map,
    Error,
    JSON,
    Math,
    encodeURIComponent,
    innerWidth: 1280,
    innerHeight: 800,
  });
  ctx.globalThis = ctx;
  vm.runInContext(fs.readFileSync(VAULT_JS, "utf8"), ctx, { filename: "vault.js" });
  return { PCVault: ctx.window.PCVault, fetch, toasts, document, window };
}

(async () => {
  // 1. formatPath: filed entry vs draft vs external
  {
    const { PCVault } = loadVault();
    assert.equal(
      PCVault.formatPath({ l1: "論文", l2: "醫學影像", l3: "視網膜分割" }),
      "論文 › 醫學影像 › 視網膜分割"
    );
    assert.equal(
      PCVault.formatPath({
        in_vault: true,
        in_drafts: false,
        entry: { l1: "筆記", l2: "深度學習", l3: "" },
      }),
      "筆記 › 深度學習"
    );
    assert.equal(
      PCVault.formatPath({ in_drafts: true, in_vault: false, entry: null }),
      "草稿 · 存檔時自動歸類"
    );
    assert.equal(
      PCVault.formatPath(null),
      "草稿 · 存檔時自動歸類"
    );
    assert.equal(
      PCVault.formatPath({ in_vault: false, in_drafts: false, entry: null }),
      "外部檔案 · 點此收進 Lore 庫"
    );
    assert.equal(
      PCVault.formatPath({ external: true }),
      "外部檔案 · 點此收進 Lore 庫"
    );
    console.log("formatPath: ok");
  }

  // 2. onAfterSave skips organizing when draft has < 20 chars
  {
    const { PCVault, fetch, toasts } = loadVault();
    let relocated = false;
    const res = await PCVault.onAfterSave({
      format: "txt",
      id: "draft-1",
      path: "/vault/_drafts/draft-1.txt",
      inDrafts: true,
      contentChars: 19,
      onRelocated: () => { relocated = true; },
    });
    assert.equal(res, null);
    assert.equal(fetch.calls.length, 0);
    assert.equal(relocated, false);
    assert.equal(toasts.length, 0);
    console.log("onAfterSave_skip_short_draft: ok");
  }

  // 3. onAfterSave organizes draft with >= 20 chars, invokes onRelocated, shows Undo toast, and clicking Undo calls /api/vault/undo
  {
    const organizedRes = {
      moved: true,
      path: "/vault/論文/醫學影像/視網膜分割/2026-12-01_retina.txt",
      name: "2026-12-01_retina.txt",
      id: "retina-id",
      entry: {
        id: "retina-id",
        rel_path: "論文/醫學影像/視網膜分割/2026-12-01_retina.txt",
        format: "txt",
        title: "視網膜分割研究",
        l1: "論文",
        l2: "醫學影像",
        l3: "視網膜分割",
        tags: ["retinal", "segmentation"],
        pinned: false,
      },
      plan: {
        l1: "論文",
        l2: "醫學影像",
        l3: "視網膜分割",
        filename: "2026-12-01_retina.txt",
        tags: ["retinal", "segmentation"],
        confidence: 0.91,
        reason: "medical imaging paper",
        used_fallback: true,
      },
      created_dirs: ["論文/醫學影像/視網膜分割"],
      move_id: "mv-42",
    };
    const undoRes = {
      ok: true,
      format: "txt",
      id: "draft-1",
      path: "/vault/_drafts/draft-1.txt",
      name: "draft-1.txt",
      entry: null,
    };

    const { PCVault, fetch, toasts } = loadVault({
      routes: {
        "POST /api/vault/organize": () => ({ json: organizedRes }),
        "POST /api/vault/undo": () => ({ json: undoRes }),
      },
    });

    const relocatedEvents = [];
    const res = await PCVault.onAfterSave({
      format: "txt",
      id: "draft-1",
      path: "/vault/_drafts/draft-1.txt",
      inDrafts: true,
      contentChars: 20,
      onRelocated: (r) => relocatedEvents.push(r),
    });

    assert.equal(fetch.calls.length, 1);
    assert.equal(fetch.calls[0].method, "POST");
    assert.equal(fetch.calls[0].url, "/api/vault/organize");
    eq(JSON.parse(fetch.calls[0].body), {
      format: "txt",
      id: "draft-1",
      path: "/vault/_drafts/draft-1.txt",
      force_move: true,
    });

    assert.equal(res.id, "retina-id");
    assert.equal(relocatedEvents.length, 1);
    assert.equal(relocatedEvents[0].path, organizedRes.path);

    // Toast check: rich message + 10s duration + 復原 action
    assert.equal(toasts.length, 1);
    assert.equal(toasts[0].opt.ms, 10000);
    assert.ok(toasts[0].msg.includes("已自動歸檔至 論文 › 醫學影像 › 視網膜分割"));
    assert.ok(toasts[0].msg.includes("(新建資料夾)"));
    assert.ok(toasts[0].msg.includes("(離線規則)"));
    assert.equal(toasts[0].opt.action.label, "復原");

    // Click Undo action
    await toasts[0].opt.action.run();
    assert.equal(fetch.calls.length, 2);
    assert.equal(fetch.calls[1].method, "POST");
    assert.equal(fetch.calls[1].url, "/api/vault/undo");
    eq(JSON.parse(fetch.calls[1].body), { move_id: "mv-42" });
    assert.equal(relocatedEvents.length, 2);
    assert.equal(relocatedEvents[1].path, "/vault/_drafts/draft-1.txt");
    assert.equal(toasts.length, 2);
    assert.equal(toasts[1].msg, "已復原原本位置");
    console.log("onAfterSave_draft_organize_and_undo: ok");
  }

  // 4. onAfterSave on already-filed doc passes force_move: false (silent tag refresh, no toast)
  {
    const tagRefreshRes = {
      moved: false,
      path: "/vault/論文/醫學影像/視網膜分割/main.tex",
      name: "main.tex",
      id: "paper-7",
      entry: {
        id: "paper-7",
        rel_path: "論文/醫學影像/視網膜分割/main.tex",
        format: "latex",
        title: "Retina",
        l1: "論文",
        l2: "醫學影像",
        l3: "視網膜分割",
        tags: ["unet", "oct"],
        pinned: false,
      },
      plan: { l1: "論文", l2: "醫學影像", l3: "視網膜分割", filename: "main.tex", tags: ["unet", "oct"], confidence: 0.9, reason: "", used_fallback: false },
      created_dirs: [],
      move_id: null,
    };

    const { PCVault, fetch, toasts } = loadVault({
      routes: {
        "POST /api/vault/organize": () => ({ json: tagRefreshRes }),
      },
    });

    const relocated = [];
    const res = await PCVault.onAfterSave({
      format: "latex",
      id: "paper-7",
      path: "/vault/論文/醫學影像/視網膜分割/main.tex",
      inDrafts: false,
      contentChars: 5, // should still refresh tags for already-filed docs
      onRelocated: (r) => relocated.push(r),
    });

    assert.equal(fetch.calls.length, 1);
    eq(JSON.parse(fetch.calls[0].body), {
      format: "latex",
      id: "paper-7",
      path: "/vault/論文/醫學影像/視網膜分割/main.tex",
      force_move: false,
    });
    assert.equal(res.moved, false);
    assert.equal(relocated.length, 1);
    eq(relocated[0].entry.tags, ["unet", "oct"]);
    assert.equal(toasts.length, 0);
    console.log("onAfterSave_filed_doc_silent_tags: ok");
  }

  // 5. organizeNow handles errors gracefully via LoreShell.toast(..., { err: true })
  {
    const { PCVault, toasts } = loadVault({
      routes: {
        "POST /api/vault/organize": () => ({ status: 500, json: { error: "分類服務暫時無法使用" } }),
      },
    });

    const res = await PCVault.organizeNow({
      format: "word",
      id: "doc-9",
      path: "/tmp/a.docx",
      forceMove: true,
    });
    assert.equal(res, null);
    assert.equal(toasts.length, 1);
    assert.equal(toasts[0].msg, "分類服務暫時無法使用");
    assert.equal(toasts[0].opt.err, true);
    console.log("organizeNow_error_handling: ok");
  }

  // 6. Tag addition, normalization, deduplication, removal helpers
  {
    const { PCVault } = loadVault();
    eq(
      PCVault.normalizeTags([" #AI ", "ai", "醫學影像", "", "  ", "#醫學影像", "U-Net"]),
      ["AI", "醫學影像", "U-Net"]
    );
    eq(
      PCVault.addTag(["AI", "論文"], "  #ai, 視網膜分割，深度學習  "),
      ["AI", "論文", "視網膜分割", "深度學習"]
    );
    eq(
      PCVault.removeTag(["AI", "論文", "視網膜分割"], "#ai"),
      ["論文", "視網膜分割"]
    );
    console.log("tag_helpers: ok");
  }

  // 7. Manual move submission payload & POST /api/vault/move
  {
    const moveRes = {
      moved: true,
      path: "/vault/工作/簡報/Q4檢討/review.docx",
      name: "review.docx",
      id: "doc-12",
      entry: {
        id: "doc-12",
        rel_path: "工作/簡報/Q4檢討/review.docx",
        format: "word",
        title: "Q4",
        l1: "工作",
        l2: "簡報",
        l3: "Q4檢討",
        tags: ["Q4", "報告"],
        pinned: true,
      },
      created_dirs: ["工作/簡報/Q4檢討"],
      move_id: "mv-99",
    };

    const { PCVault, fetch, toasts } = loadVault({
      routes: {
        "POST /api/vault/move": () => ({ json: moveRes }),
      },
    });

    eq(
      PCVault.buildMovePayload({
        format: "word",
        id: "doc-12",
        path: "/vault/草稿/a.docx",
        l1: " 工作 ",
        l2: " 簡報 ",
        l3: " Q4檢討 ",
        filename: "   ",
        tags: ["#Q4", "報告", "q4"],
        pinned: true,
      }),
      {
        format: "word",
        id: "doc-12",
        path: "/vault/草稿/a.docx",
        l1: "工作",
        l2: "簡報",
        l3: "Q4檢討",
        tags: ["Q4", "報告"],
        pinned: true,
      }
    );

    const relocated = [];
    const res = await PCVault.move({
      format: "word",
      id: "doc-12",
      path: "/vault/草稿/a.docx",
      l1: "工作",
      l2: "簡報",
      l3: "Q4檢討",
      filename: "review.docx",
      tags: ["Q4", "報告"],
      pinned: true,
      onRelocated: (r) => relocated.push(r),
    });

    assert.equal(fetch.calls.length, 1);
    assert.equal(fetch.calls[0].method, "POST");
    assert.equal(fetch.calls[0].url, "/api/vault/move");
    eq(JSON.parse(fetch.calls[0].body), {
      format: "word",
      id: "doc-12",
      path: "/vault/草稿/a.docx",
      l1: "工作",
      l2: "簡報",
      l3: "Q4檢討",
      filename: "review.docx",
      tags: ["Q4", "報告"],
      pinned: true,
    });
    assert.equal(res.move_id, "mv-99");
    assert.equal(relocated.length, 1);
    assert.equal(toasts.length, 1);
    assert.ok(toasts[0].msg.includes("已移動至 工作 › 簡報 › Q4檢討"));
    assert.equal(toasts[0].opt.action.label, "復原");

    // Missing L1 triggers error toast without calling fetch
    const bad = await PCVault.move({ format: "word", id: "doc-12", l1: "  ", l2: "a", l3: "b" });
    assert.equal(bad, null);
    assert.equal(fetch.calls.length, 1);
    assert.equal(toasts[1].opt.err, true);
    console.log("manual_move_payload_and_submit: ok");
  }

  // 8. Tree L2/L3 option extraction + renderBadges + renderPanel tag persistence
  {
    const { PCVault, fetch, document } = loadVault({
      routes: {
        "PUT /api/vault/tags": ({ body }) => ({
          json: {
            entry: {
              id: body.id,
              rel_path: "論文/醫學影像/視網膜分割/a.txt",
              format: body.format,
              title: "A",
              l1: "論文",
              l2: "醫學影像",
              l3: "視網膜分割",
              tags: body.tags ?? [],
              pinned: body.pinned ?? false,
            },
          },
        }),
      },
    });

    const tree = {
      categories: ["論文", "筆記"],
      folders: [
        { l1: "論文", l2: "醫學影像", l3: "視網膜分割", count: 3, top_tags: ["oct"] },
        { l1: "論文", l2: "醫學影像", l3: "腫瘤偵測", count: 1, top_tags: [] },
      ],
      l2_by_l1: { "論文": ["醫學影像", "自然語言"] },
      l3_by_l1_l2: { "論文/醫學影像": ["視網膜分割"] },
      known_tags: ["oct", "unet"],
    };
    eq(PCVault.extractL2Options(tree, "論文"), ["醫學影像", "自然語言"]);
    eq(PCVault.extractL3Options(tree, "論文", "醫學影像"), ["視網膜分割", "腫瘤偵測"]);

    // renderBadges caps tags at maxTags and adds +N overflow pill
    const badgeEl = PCVault.renderBadges({
      l1: "論文",
      l2: "醫學影像",
      l3: "視網膜分割",
      tags: ["t1", "t2", "t3", "t4", "t5"],
    }, 3);
    assert.equal(badgeEl.className, "vault-home-meta");
    assert.equal(badgeEl.querySelector(".vault-home-path").textContent, "論文 › 醫學影像 › 視網膜分割");
    const pills = badgeEl.querySelector(".vault-home-tags").children;
    assert.equal(pills.length, 4);
    assert.equal(pills[3].textContent, "+2");

    // renderPanel inline Enter adds tag via PUT /api/vault/tags
    const host = document.createElement("div");
    let changedEntry = null;
    PCVault.renderPanel(host, {
      format: "txt",
      id: "doc-1",
      path: "/vault/論文/醫學影像/視網膜分割/a.txt",
      vault: {
        in_vault: true,
        in_drafts: false,
        entry: {
          id: "doc-1",
          rel_path: "論文/醫學影像/視網膜分割/a.txt",
          format: "txt",
          title: "A",
          l1: "論文",
          l2: "醫學影像",
          l3: "視網膜分割",
          tags: ["oct"],
          pinned: false,
        },
      },
      onTagsChanged: (e) => { changedEntry = e; },
    });
    const tagInput = host.querySelector(".vault-tag-in");
    tagInput.value = "#UNet";
    await tagInput.onkeydown({ key: "Enter", isComposing: false, preventDefault() {} });
    assert.equal(fetch.calls.length, 1);
    assert.equal(fetch.calls[0].method, "PUT");
    assert.equal(fetch.calls[0].url, "/api/vault/tags");
    eq(JSON.parse(fetch.calls[0].body).tags, ["oct", "UNet"]);
    eq(changedEntry.tags, ["oct", "UNet"]);
    console.log("tree_badges_and_panel_tags: ok");
  }

  console.log("ALL VAULT TESTS PASSED");
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
