"use strict";
const assert = require("node:assert/strict");
global.window = {};
require("../editor.js");
const { dslInsertFunction: insert } = window.LoreFlow._dsl;
const a = insert("", "encoder", "E");
assert.match(a.dsl, /box -> encoder : data\nencoder -> box2 : data/);
for (const opts of [{selected:a.id},{edge:"encoder>box2"},{selected:"box2"}]) {
  const b = insert(a.dsl,"decoder","D",opts);
  assert.match(b.dsl, /encoder -> decoder : data\ndecoder -> box2 : data/);
  assert.equal(b.dsl.match(/ -> /g).length,3);
  assert.equal(b.dsl.match(/role=output/g).length,1);
}
const c = insert('fig f\nx: image "Scan"\ny: box "Output"\nx -> y : data "feature"\n',"unet","U",{edge:"x>y"});
assert.equal(c.dsl.match(/"feature"/g).length,1);
assert.match(c.dsl,/x -> unet/);
assert.match(c.dsl,/unet -> y/);
assert.throws(()=>insert(a.dsl+"encoder -> box : side\n","unet","U",{selected:"encoder"}),/支線/);
assert.throws(()=>insert(a.dsl+"box -> box2 : compare\n","unet","U",{edge:"box>box2"}),/資料箭頭/);
const d = insert(a.dsl,"unet","U",{selected:"encoder",replace:true});
assert.match(d.dsl,/encoder: unet "E" object_type=function/);
assert.equal(d.dsl.match(/ -> /g).length,2);
