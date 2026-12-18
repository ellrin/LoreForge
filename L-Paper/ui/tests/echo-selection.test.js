"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const code = require("node:fs").readFileSync(require("node:path").join(__dirname, "../write.js"), "utf8");

// Use the same gather callback as the editor without constructing its toolbar.
function setup() {
  const page = { contains: n => n?.inside, closest: () => null };
  const document = { getElementById: id => id === "paper" ? page : null, querySelector: () => null };
  const ctx = { document, state: { paper: {name: "test", title: "Paper"} }, getSelection: () => null };
  require("node:vm").runInNewContext(code.replace("return { build, wrap,", "return { selectionPayload, applyFromEcho, build, wrap,") + "\nthis.write = PCWrite", ctx);
  return ctx;
}

test("a title in edit mode quotes only the highlighted part, with no write-back", async () => {
  const {document, write} = setup();
  const ta = document.activeElement = {
    matches: s => s.includes("textarea"), closest: () => ({dataset:{field:"title"}}),
    value: "First 測試 title", selectionStart: 6, selectionEnd: 8, inside: true,
  };
  const q = write.selectionPayload();
  assert.equal(q.text, "測試");
  assert.equal(q.scope, "標題");
  assert.equal(q.readonly, true);
  assert.equal(q.context, undefined);
  assert.notEqual(await write.applyFromEcho("replacement"), true);
  ta.inside = false;
  assert.equal(write.selectionPayload(), null);
  ta.inside = true;
  ta.selectionEnd = ta.selectionStart;
  assert.equal(write.selectionPayload(), null);
});

test("only selections fully inside the manuscript can be quoted", () => {
  const ctx = setup();
  const node = { nodeType: 1, inside: true, closest: sel => sel === "[data-field]" ? {dataset:{field:"abstract"}} : null };
  const range = {startContainer: node, endContainer: node, commonAncestorContainer: node};
  ctx.getSelection = () => ({rangeCount:1, getRangeAt:()=>range, toString:()=>"short excerpt"});
  assert.equal(ctx.write.selectionPayload().scope, "摘要");
  range.endContainer = {inside:false};
  assert.equal(ctx.write.selectionPayload(), null);
  range.endContainer = node;
  range.startContainer = {inside:false, closest:()=>null};
  assert.equal(ctx.write.selectionPayload(), null);
});

test("cross-paragraph quotes retire the previous paragraph's editing anchor", async () => {
  const ctx = setup();
  const para = {dataset:{s:"0",p:"0"}};
  const input = {closest:()=>para, value:"Editable",selectionStart:0,selectionEnd:4};
  ctx.sections = () => [{title:"Section",paragraphs:["Editable","Second"]}];
  ctx.document.querySelector = () => input;
  assert.equal(ctx.write.selectionPayload().text, "Edit");
  ctx.document.querySelector = () => null;
  const range = {
    startContainer:{inside:true,closest:()=>para},endContainer:{inside:true,closest:()=>({})},
    commonAncestorContainer:{nodeType:1,closest:()=>null}
  };
  ctx.getSelection = () => ({rangeCount:1,getRangeAt:()=>range,toString:()=>"Editable\nSecond"});
  const quote = ctx.write.selectionPayload();
  assert.equal(quote.text, "Editable\nSecond");
  assert.equal(quote.readonly, true);
  assert.equal(await ctx.write.applyFromEcho("replacement"), "沒有選取的文字");
});
