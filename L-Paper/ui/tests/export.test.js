"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const {previewable} = require("../export.js");

test("a failed content check offers only the new draft PDF for review", () => {
  const draft = {ok:false, file:"export/ellrin.pdf", pages:3, errors:[], warnings:["unanswered"]};
  assert.equal(previewable("pdf", draft, false), true);
  assert.equal(previewable("pdf", draft, true), false);
  for (const kind of ["latex","docx"]) assert.equal(previewable(kind, draft, false), false);
  for (const change of [{file:null},{pages:0},{ok:true},{errors:[{message:"failed"}]}]) {
    assert.equal(previewable("pdf", {...draft,...change}, false), false);
  }
});
