// Word 模式: the frozen contract between L-Paper's page and the Word editor (docs/word-mode.md §6).
// Nothing runs here; it names the shapes every ui/docx/*.js module codes against.
//
// The editor lives in a same-origin iframe (ui/docx/editor.html, strict CSP: nothing leaves
// 127.0.0.1). The frame's window has `PCDocxEngine.create()` → an engine; the page holds the engine
// and calls it directly. ui/docx/engine.js is the only file that knows which editor is inside
// (SuperDoc 1.47.2); tests use ui/docx/fake-engine.js instead.
//
// @typedef {Object} Caps            what this editor can do; a false one is not offered
// @property {boolean} review        tracked changes and comments
// @property {boolean} find          find and replace
// @property {boolean} pages         real pages (page breaks, headers, footers on screen)
//
// @typedef {Object} Selection
// @property {string} text           the selected words
// @property {string} before         up to 400 characters before it in its paragraph… then earlier paragraphs
// @property {string} after          the same after it
// @property {string} paragraph      the whole paragraph it is in
// @property {string[]} headings     the headings above it, outermost first
//
// @typedef {Object} Heading  {id: string, level: number (1 = top), text: string}
// @typedef {Object} Hit      {id: string, text: string, context: string}
// @typedef {Object} Change   {id: string, kind: "insert"|"delete"|"format", author: string, date: string, text: string}
// @typedef {Object} Comment  {id: string, author: string, date: string, text: string, quote: string}
// @typedef {Object} State    {bold, italic, underline: boolean, style: string, font: string, size: number, align: "left"|"center"|"right"|"justify", list: ""|"bullet"|"number"}
//
// engine.caps                              Caps
// engine.load(bytes: Uint8Array, {readOnly?: boolean, user?: {name}, print?: boolean}) → Promise<void>
//                                               (print: every page drawn, for print.html)
// engine.exportDocx() → Promise<Uint8Array>     the editor's whole package (never written to disk as is:
//                                               the server carries the edits into the original, docx::patch)
// engine.dirty() → boolean;  engine.markSaved()
// engine.on("change" | "selection" | "ready" | "error", fn) → off()
// engine.undo(); engine.redo(); engine.canUndo() → boolean; engine.canRedo() → boolean
// engine.selection() → Selection | null
// engine.replaceSelection(text) → boolean        one undo step
// engine.outline() → Heading[];  engine.scrollTo(id);  engine.currentHeading() → id | null
// engine.text() → string                         the whole document as plain text, paragraphs by "\n"
// engine.format(cmd, value?) → boolean           cmd: bold italic underline style list align font size table image margins
//                                                (style: a style name such as "Heading 1"; list: "bullet"|"number"|"";
//                                                 align: as State; size: points; table: {rows, cols}; image: {bytes, type};
//                                                 margins: {top, right, bottom, left} in cm)
// engine.margins() → {top, right, bottom, left}  current page margins in cm
// engine.state() → State                         at the selection, for the toolbar
// engine.find(q, {matchCase?}) → Hit[]; engine.gotoHit(id); engine.replaceHit(id, text) → boolean;
// engine.replaceAll(q, text) → number            (one undo step)                       [caps.find]
// engine.tracking() → boolean; engine.setTracking(on); engine.changes() → Change[]; engine.comments() → Comment[];
// engine.accept(id) → boolean; engine.reject(id) → boolean; engine.addComment(text) → boolean      [caps.review]
// engine.zoom(factor);  engine.lock(on) — no editing while on (the baseline export);  engine.destroy()
// A method behind a false cap throws Error("不支援").
"use strict";
