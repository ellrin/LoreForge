// Pure selectors over the draft and book schemas. No storage, network or model calls.
const PCAuthorReview = (() => {
  const key = s => String(s ?? "").normalize("NFC").trim().toLowerCase().replace(/\s+/g, " ");
  const terms = row => [...(row.terms ?? []), ...(row.found ?? []).filter(t => t.on)]
    .map(t => t.term).filter(Boolean);
  function continuity(rows, pairs) {
    const first = new Map(), all = new Set(), warnings = new Map();
    for (const row of rows) {
      for (const term of terms(row)) {
        const k = key(term);
        all.add(k);
        if (row.include && !first.has(k)) first.set(k, row);
      }
    }
    const active = rows.filter(row => row.include);
    for (const [topic, needs] of pairs ?? []) {
      const row = first.get(key(topic)), prior = first.get(key(needs));
      if (!row || !all.has(key(needs)) || (prior && active.indexOf(prior) <= active.indexOf(row))) continue;
      const issue = prior ? `「${topic}」要用到第 ${active.indexOf(prior) + 1} 章的「${needs}」`
                          : `「${topic}」的先備概念「${needs}」所在章節已取消`;
      if (!warnings.has(row.id)) warnings.set(row.id, new Set());
      warnings.get(row.id).add(issue);
    }
    return warnings;
  }

  function evidence(s, e) {
    const tables = s.tables.filter(t => t.from.includes(e.id));
    const sources = new Set([e.id, ...tables.map(t => t.id)]);
    const figures = (s.figures?.items ?? []).filter(f => f.status !== "removed" && f.evidence.some(id => sources.has(id)));
    const label = `${e.id}（${e.title}）`;
    const pending = (s.pending ?? []).filter(p => p.status === "waiting" && (p.experiment === e.id || p.waits_for === label));
    const notes = (s.writing_notes ?? []).filter(n => n.text.startsWith(label + " "));
    const unknown = ["", "?", "？", "待補", "tbd", "—"].includes(key(e.result));
    return { tables, figures, pending, notes, unknown };
  }

  function decision(action, evidence, text) {
    if (!["note", "measure"].includes(action) || !text.trim() || [...text.trim()].length > 800) return null;
    return { action, evidence, text: text.trim() };
  }
  // Never treat record text as drawing commands, TeX or a reference to an
  // unregistered variable. The only @id comes from the document's picker.
  function graph(e, variable, unknown) {
    if (variable && !/^[a-zA-Z][a-zA-Z0-9_]*$/.test(variable)) throw Error("請重新選擇變數");
    const label = s => String(s ?? "").replace(/[\u0000-\u001f\u007f]/g, " ").replace(/["\\@$#]/g, c =>
      ({ '"': "″", "\\": "＼", "@": "＠", "$": "＄", "#": "＃" })[c]).trim();
    const stem = /^E\d+$/.test(e.id) ? e.id.toLowerCase() : "record";
    const nodes = [["setup", label(e.title)], ["change", label(e.change)], ["metric", variable ? "@" + variable : label(e.metrics)],
      ["result", unknown ? "" : label(e.result)]].filter(([, title], i, list) => title && title !== list[i - 1]?.[1]);
    if (nodes.length < 2) throw Error("請先補上變因或量測名稱");
    return [`fig experiment-${stem}`, ...nodes.map(([id, title]) => `${id}: box "${title}" role=${({setup:"input",change:"op",metric:"data",result:"output"})[id]}`),
      nodes.map(([id]) => id).join(" -> "), ""].join("\n");
  }
  // Copy drawing choices only. Labels, variable definitions, AI discussion and
  // legend meanings belong to the source figure.
  function appearance(spec) {
    if (!spec?.dsl || spec.timeline) throw Error("請選擇一張可編輯的流程圖");
    const look = {};
    if (spec.theme) look.theme = spec.theme;
    const line = spec.lines?.data;
    if (line) {
      const { color, dash, width } = line;
      look.lines = { data: { color, dash, width } };
    }
    if (!look.theme && !line) throw Error("這張圖使用預設主題與線條，請選擇預設外觀");
    return look;
  }
  return { appearance, graph, terms, continuity, evidence, decision };
})();
if (typeof module !== "undefined") module.exports = PCAuthorReview;
