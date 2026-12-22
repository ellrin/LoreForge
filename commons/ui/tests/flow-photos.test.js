"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const source = require("node:fs").readFileSync(require("node:path").join(__dirname,"../flow/editor.js"), "utf8");
const {photoColumns, paperParts, photoSource} = require("node:vm").runInNewContext(
  source.slice(source.indexOf("function photoSource("), source.indexOf("async function privatePhoto(")) +
  "\n({ photoColumns, paperParts, photoSource })"
);

test("paired output keeps the same row and column in the replacement sheet", () => {
  const items = Array.from({length:12}, (_,i)=>({box:[i%6 * 34, Math.floor(i/6) * 42,30,30]}));
  assert.equal(photoColumns(items),6);
  assert.equal(photoColumns(items.slice(0,2)),2);
  assert.equal(photoColumns(items.slice(0,1)),1);
  assert.equal(photoColumns(Array.from({length:8}, (_,i)=>({box:[i,i,80,80]}))),6);
});

test("only the local paper layer retains image content", () => {
  const pic = "data:image/png;base64,iVBORw0KGgoAAAAA";
  const spec = Object.freeze({dsl:"fig example",paper_photos_v1:{a:pic,b:"file:///local.png"}});
  const {drawing,photos} = paperParts(spec);
  assert.equal(photos.a,pic);
  assert.equal(photos.b,undefined);
  assert.equal(JSON.stringify(drawing), '{"dsl":"fig example"}');
  assert.equal(spec.paper_photos_v1.a,pic);
  for (const bad of [null,{},"data:image/svg+xml;base64,AAA","https://example.com/p.jpg",pic + '"',pic+"?"])
    assert.equal(photoSource(bad),false);
});
