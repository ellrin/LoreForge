// 公版紀錄：一張表／圖一行（編號＋論述），點開才看八欄；一個主要按鈕「確認」。
// PCRecordCard.node(session.record_card, { accept(), again(), save({cards}) }) → 一個元素。
window.PCRecordCard = (() => {
  "use strict";
  const el = (tag, cls = "", text = "") => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== "" && text != null) n.textContent = text;
    return n;
  };
  const button = (label, cls, onclick) => {
    const b = el("button", cls, label);
    b.type = "button";
    b.onclick = onclick;
    return b;
  };
  const KINDS = { population: "母體", method: "方法", metric: "指標", limit: "措辭限制", disclosure: "必須揭露", finding: "發現" };
  // 這兩種問題讓表印不出來，改好才能確認（和伺服器一致）
  const BLOCKS = ["bad_ref", "typed_number"];

  // `PPV^1` 印成 PPVᵃ：和論文裡的註腳字母一致
  const letter = (n) => String.fromCharCode(96 + Number(n));
  const plain = (cell) => String(cell ?? "").replace(/\^\d+/g, "");

  function heading(cell) {
    const th = el("th", "", plain(cell));
    for (const [, n] of String(cell ?? "").matchAll(/\^(\d+)/g)) th.append(el("sup", "", letter(n)));
    return th;
  }

  function table(grid) {
    const wrap = el("div", "rc-scroll"), t = el("table", "rc-table");
    grid.forEach((row, r) => {
      const tr = el("tr");
      for (const cell of row) tr.append(r ? el("td", "", cell) : heading(cell));
      t.append(tr);
    });
    wrap.append(t);
    return wrap;
  }

  function reasons(names, whys) {
    const ul = el("ul", "rc-why");
    whys.forEach((why, i) => {
      if (!why) return;
      const li = el("li");
      li.append(el("b", "", names[i] ?? ""), el("span", "", why));
      ul.append(li);
    });
    return ul;
  }

  function fields(rc, c, act) {
    const dl = el("dl", "rc-fields");
    const add = (name, value) => {
      if (value == null || value === "") return;
      const dd = el("dd");
      dd.append(typeof value === "string" ? document.createTextNode(value) : value);
      dl.append(el("dt", "", name), dd);
    };
    // 論述與例外可直接改：最常需要作者動手的兩欄
    const editable = (key, rows) => {
      const t = el("textarea", "rc-edit");
      t.value = c[key] ?? "";
      // the whole sentence shows without scrolling; a CJK character takes two places
      t.rows = Math.max(rows, Math.ceil((t.value.length + (t.value.match(/[^\x00-\u024F]/g) || []).length) / 110));
      t.onchange = () => { c[key] = t.value.trim(); act.save?.({ cards: rc.cards }); };
      return t;
    };
    const m = c.measure ?? {};
    add("問題", c.question);
    if (m.name) {
      const box = el("div");
      box.append(el("b", "", m.name));
      for (const line of [m.meaning, m.better === "higher" ? "越大越好" : m.better === "lower" ? "越小越好" : "", m.interval, m.delta && `Δ = ${m.delta}`])
        if (line) box.append(el("div", "rc-sub", line));
      add("測度", box);
    }
    add("論述", editable("claim", 2));
    add("例外", editable("exceptions", 1));
    add("讀法", c.reading);
    const grid = rc.grids?.[c.label];
    if (grid?.length) {
      add("表", table(grid));
      if (c.notes?.length) add("註腳", c.notes.map((n, i) => `${letter(i + 1)} ${n}`).join("　"));
      add("列", reasons(grid.slice(1).map((r) => r[0]), c.row_why ?? []));
      add("欄", reasons((grid[0] ?? []).slice(1).map(plain), c.col_why ?? []));
    }
    return dl;
  }

  function card(rc, c, name, act, open) {
    const d = el("details", "rc-card");
    d.dataset.label = c.label;
    d.open = open.has(c.label);
    d.ontoggle = () => { d.open ? open.add(c.label) : open.delete(c.label); };
    const s = el("summary");
    s.append(el("span", "rc-name", name), el("span", "rc-claim", c.claim));
    const mine = (rc.findings ?? []).filter((f) => f.card === c.label);
    const warns = mine.filter((f) => !f.note).length;
    if (warns) s.append(el("span", "rc-warns", String(warns)));
    d.append(s);
    for (const f of mine.filter((x) => !x.note)) d.append(el("p", "df-note warn", f.detail));
    // 只是提醒的（區間跨過 0 之類）收成一行，不洗版
    const soft = mine.filter((x) => x.note);
    if (soft.length) {
      const more = el("details", "rc-soft");
      more.append(el("summary", "df-note", `${soft.length} 個區間跨過 0 或 0.5`), ...soft.map((f) => el("p", "df-note", f.detail)));
      d.append(more);
    }
    d.append(fields(rc, c, act));
    const foot = el("div", "df-row");
    foot.append(el("span", "df-grow"), button("拿掉這張", "ghost small", () => act.save?.({ cards: rc.cards.filter((x) => x !== c) })));
    d.append(foot);
    return d;
  }

  function fold(title, count, warns, body) {
    const d = el("details", "df-fold rc-fold");
    const s = el("summary", "", `${title}　${count}`);
    if (warns) s.append(el("span", "rc-warns", String(warns)));
    d.append(s, ...body);
    return d;
  }

  const open = new Set();

  function node(rc, act = {}) {
    const root = el("section", "rc");
    const head = el("div", "df-row rc-head");
    head.append(el("h3", "df-h", "公版紀錄"));
    root.append(head);
    if (rc.running) {
      root.append(el("p", "df-note", "整理中…"));
      return root;
    }
    if (rc.failed) root.append(el("p", "df-note bad", rc.failed));
    const cards = rc.cards ?? [], entries = rc.entries ?? [];
    if (!cards.length && !entries.length) {
      head.append(el("span", "df-grow"), button("整理公版紀錄", "primary small", () => act.again?.()));
      return root;
    }
    const all = (rc.findings ?? []).filter((f) => !f.note);
    if (all.length) head.append(el("span", "df-note warn", `${all.length} 處要看`));
    head.append(el("span", "df-grow"), button("重做公版", "ghost small", () => act.again?.()));
    if (rc.confirmed) head.append(el("span", "df-note ok", "已確認"));
    else {
      const hardBlocked = all.some((f) => BLOCKS.includes(f.check));
      const softBlockers = all.filter((f) => !BLOCKS.includes(f.check) && f.check !== "review_failed");
      const label = !hardBlocked && softBlockers.length ? "強制確認" : "確認";
      const ok = button(label, "primary small", async () => {
        if (softBlockers.length) {
          if (!(await LoreShell.ask(ok, `還有 ${softBlockers.length} 處提醒沒處理，仍要確認？`, [{ label: "取消", value: null }, { label: "強制確認", value: true, danger: true, primary: true }]))) return;
          act.accept?.({ force: true });
        } else {
          act.accept?.();
        }
      });
      ok.disabled = hardBlocked;
      if (hardBlocked) ok.title = "表格有讀不到的格子或手打的數字，請修正或重做公版後再確認";
      else if (softBlockers.length) ok.title = `還有 ${softBlockers.length} 處提醒；確認看過沒問題後可強制確認`;
      head.append(ok);
    }
    const n = { table: 0, figure: 0 };
    for (const c of cards) {
      const kind = c.kind === "figure" ? "figure" : "table";
      root.append(card(rc, c, `${kind === "figure" ? "圖" : "表"} ${++n[kind]}`, act, open));
    }
    // 放進論文後的檢查（伺服器以「正文 」開頭）另外一疊，看得到、不佔主畫面
    const written = (rc.findings ?? []).filter((f) => !f.card && f.detail.startsWith("正文 "));
    const shared = (rc.findings ?? []).filter((f) => !f.card && !written.includes(f));
    const notes = shared.map((f) => el("p", `df-note ${f.note ? "" : "warn"}`, f.detail));
    const list = el("dl", "rc-fields");
    for (const [kind, label] of Object.entries(KINDS)) {
      const mine = entries.filter((e) => e.kind === kind);
      if (!mine.length) continue;
      const dd = el("dd");
      for (const e of mine) dd.append(el("p", "rc-entry", e.text));
      list.append(el("dt", "", label), dd);
    }
    if (entries.length || shared.length) root.append(fold("全篇共用", entries.length, shared.filter((f) => !f.note).length, [...notes, list]));
    if (rc.terms?.length) root.append(fold("用語轉換", rc.terms.length, 0, [table([["實驗用詞", "論文用詞"], ...rc.terms.map((t) => [t.lab, t.paper])])]));
    if (rc.set_aside?.length) root.append(fold("不寫進論文", rc.set_aside.length, 0, [reasons(rc.set_aside.map((x) => x.source), rc.set_aside.map((x) => x.why))]));
    if (written.length) root.append(fold("成稿檢查", written.length, 0, written.map((f) => el("p", "df-note warn", f.detail.slice(3)))));
    return root;
  }

  return { node };
})();
