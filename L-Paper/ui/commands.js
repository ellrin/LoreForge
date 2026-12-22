// Document actions shared by write.js's existing palette. Executed only on the
// active document, through the view's own save and export paths.
"use strict";
const PCPaperCommands = (() => {
  const modes = ["paper", "word", "text"];
  const actions = [
    ["find", "search", "尋找與取代", "find replace search 搜尋", modes, m => m === "word" ? PCDocxView.toggleFind(true) : m === "text" ? PCTxtView.openFind(true) : PCFind.open(true)],
    ["review", "pen", "檢視修訂", "review", ["word"], () => PCDocxView.setMode("review")],
    ["write", "pen", "回到寫作", "write", ["word"], () => PCDocxView.setMode("write")],
    ["evidence", "graph", "走讀實驗證據", "results record evidence", ["paper"], () => PCDraft.open({ step: "record" })],
    ["preflight", "check", "投稿前檢查", "preflight", ["paper"], () => PCPreflight.open("preflight")],
    ["wordcheck", "file", "檢查 Word 轉換", "docx word", ["paper"], () => PCPreflight.open("word")],
    ["pdf", "pdf", "匯出 PDF", "export pdf compile 編譯", ["paper","word"], m => m === "word" ? PCDocxView.exportPdf() : PCExport.run("pdf"), "⌘P"],
    ["save", "save", "儲存", "save sync git 同步", modes, () => PCFrame.save(), "⌘S"],
    ["folder", "folder", "在資料夾中顯示", "folder", modes, m => m === "word" ? PCDocxView.reveal() : m === "text" ? PCTxtView.reveal() : PCExport.reveal()],
  ];
  function items(mode) {
    return actions.filter(a => a[4].includes(mode)).map(([id,icon,label,kw,,execute,kbd]) => ({
      id, icon, label, kw, kbd, group: "文件", run: () => execute(mode),
    }));
  }
  function current() {
    if (window.PCDocxView?.isOpen()) return ["word", PCDocxView.current()?.id];
    if (window.PCTxtView?.isOpen()) return ["text", PCTxtView.current()?.id];
    if (window.state?.paper) return ["paper", state.paper.name];
    return ["", ""];
  }
  return { items, current };
})();
if (typeof module !== "undefined") module.exports = PCPaperCommands;
