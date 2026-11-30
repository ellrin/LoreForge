// Word mode: logic of "new Word document" and of opening a file (the form is drawn elsewhere).
(function () {
  "use strict";
  const KEY = "pc.docx.lastFolder";
  const DOC_NOTE = "舊的 .doc 會轉成一份新的 .docx 放在旁邊，原檔不動；標題樣式與圖片可能遺失。";

  function create({ fetch = window.fetch, storage = window.localStorage } = {}) {
    const post = (url, body) => fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
    async function errorOf(r) {
      let j = {};
      try { j = await r.json(); } catch (_) { /* no body */ }
      return { error: (j && j.error) || "失敗（" + r.status + "）" };
    }
    const failed = (e) => ({ error: String((e && e.message) || e) });

    async function templates() {
      const r = await fetch("/api/docs/templates");
      if (!r.ok) return [];
      return await r.json();
    }

    function validName(name) {
      const n = String(name == null ? "" : name).trim();
      if (!n) return "請輸入名稱";
      if (/[\/:\\]/.test(n) || n.startsWith(".")) return "名稱不能有 / : \\ 或以 . 開頭";
      return null;
    }

    function defaultFolder() {
      try { return storage.getItem(KEY) || null; } catch (_) { return null; }
    }
    function remember(dir) { try { storage.setItem(KEY, dir); } catch (_) { /* ignore */ } }

    async function createDoc({ dir, name, template, page }) {
      const clean = String(name == null ? "" : name).trim().replace(/\.docx$/i, "");
      const body = { dir, name: clean, template };
      if (page !== undefined) body.page = page;
      let r;
      try { r = await post("/api/docs/new", body); } catch (e) { return failed(e); }
      if (r.status === 409) return { error: "已經有同名的檔案" };
      if (!r.ok) return await errorOf(r);
      const j = await r.json();
      remember(dir);
      return { id: j.id, path: j.path };
    }

    async function openPath(path) {
      let r;
      try { r = await post("/api/docs/open", { path }); } catch (e) { return failed(e); }
      if (!r.ok) return await errorOf(r);
      const j = await r.json();
      if (j.kind === "doc") return { ask: "convert", path: j.path, dest: j.dest, note: DOC_NOTE };
      return j;
    }

    async function convert(path) {
      let r;
      try { r = await post("/api/docs/convert-doc", { path }); } catch (e) { return failed(e); }
      if (!r.ok) return await errorOf(r);
      const j = await r.json();
      return { kind: "docx", id: j.id };
    }

    return { templates, validName, defaultFolder, create: createDoc, openPath, convert };
  }

  window.PCDocxNew = { create };
})();
