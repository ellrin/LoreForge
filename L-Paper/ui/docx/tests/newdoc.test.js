// node L-Paper/ui/docx/tests/newdoc.test.js
"use strict";
const assert = require("node:assert/strict");
const { load, fakeFetch, fakeStorage } = require("./harness.js");

// objects come from a vm context: compare as plain JSON
const eq = (a, b) => assert.deepEqual(JSON.parse(JSON.stringify(a)), b);

(async () => {
  const mk = (routes, storage = fakeStorage()) => {
    const fetch = fakeFetch(routes);
    const ctx = load(["newdoc.js"], { fetch });
    return { fetch, storage, n: ctx.window.PCDocxNew.create({ fetch, storage }) };
  };

  // name_rules
  {
    const { n } = mk({ "GET /api/docs/templates": () => ({ json: [{ id: "blank", label: "空白" }] }) });
    eq(await n.templates(), [{ id: "blank", label: "空白" }]);
    assert.equal(n.validName(""), "請輸入名稱");
    assert.equal(n.validName("  "), "請輸入名稱");
    for (const bad of ["a/b", "a:b", "a\\b", ".hid"]) assert.equal(n.validName(bad), "名稱不能有 / : \\ 或以 . 開頭");
    assert.equal(n.validName("報告"), null);
    console.log("name_rules: ok");
  }

  // remembers_last_folder
  {
    const { n, storage } = mk({ "POST /api/docs/new": () => ({ json: { id: "d1", path: "/x/a.docx" } }) });
    assert.equal(n.defaultFolder(), null);
    await n.create({ dir: "/x", name: "a", template: "blank" });
    assert.equal(storage.getItem("pc.docx.lastFolder"), "/x");
    assert.equal(n.defaultFolder(), "/x");
    const bad = { getItem() { throw new Error("no"); }, setItem() { throw new Error("no"); } };
    const m = mk({ "POST /api/docs/new": () => ({ json: { id: "d", path: "p" } }) }, bad);
    assert.equal(m.n.defaultFolder(), null);
    eq(await m.n.create({ dir: "/y", name: "b", template: "blank" }), { id: "d", path: "p" });
    console.log("remembers_last_folder: ok");
  }

  // create_and_conflict
  {
    let mode = "ok";
    const { n, fetch } = mk({ "POST /api/docs/new": () => mode === "ok" ? { json: { id: "d1", path: "/x/a.docx" } } : mode === "409" ? { status: 409, json: { error: "exists" } } : { status: 400, json: { error: "資料夾不存在" } } });
    eq(await n.create({ dir: "/x", name: "a.docx", template: "blank", page: "A4" }), { id: "d1", path: "/x/a.docx" });
    eq(JSON.parse(fetch.calls[0].body), { dir: "/x", name: "a", template: "blank", page: "A4" });
    mode = "409";
    eq(await n.create({ dir: "/x", name: "a", template: "blank" }), { error: "已經有同名的檔案" });
    mode = "400";
    eq(await n.create({ dir: "/nope", name: "a", template: "blank" }), { error: "資料夾不存在" });
    console.log("create_and_conflict: ok");
  }

  // doc_flow_asks_then_converts
  {
    const { n, fetch } = mk({
      "POST /api/docs/open": (req) => JSON.parse(req.body).path.endsWith(".doc") ? { json: { kind: "doc", path: "/x/o.doc", dest: "/x/o.docx" } } : { json: { kind: "docx", id: "d9" } },
      "POST /api/docs/convert-doc": (req) => JSON.parse(req.body).path === "/x/o.doc" ? { json: { kind: "docx", id: "d10" } } : { status: 500, json: { error: "沒有 pandoc" } },
    });
    eq(await n.openPath("/x/a.docx"), { kind: "docx", id: "d9" });
    const ask = await n.openPath("/x/o.doc");
    eq(ask, { ask: "convert", path: "/x/o.doc", dest: "/x/o.docx", note: "舊的 .doc 會轉成一份新的 .docx 放在旁邊，原檔不動；標題樣式與圖片可能遺失。" });
    assert.equal(fetch.calls.filter((c) => c.url.includes("convert-doc")).length, 0);
    eq(await n.convert("/x/o.doc"), { kind: "docx", id: "d10" });
    eq(await n.convert("/x/z.doc"), { error: "沒有 pandoc" });
    console.log("doc_flow_asks_then_converts: ok");
  }
})().catch((e) => { console.error(e); process.exit(1); });
