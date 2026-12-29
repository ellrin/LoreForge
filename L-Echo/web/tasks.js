// Multi-step task planner preview cards (server: planner.rs & tasks.rs).
// Renders compact confirmation / resume cards directly in #hist using theme.css tokens.
"use strict";

window.LoreEchoTasks = (() => {
  const APP_NAME = {
    ls: "L-Shelf",
    lb: "L-Lab",
    ch: "L-Chron",
    pc: "L-Paper",
    sc: "L-Slide",
    crs: "L-Course",
    lr: "L-Reader",
    kb: "L-Brain",
    lc: "L-Council",
    ct: "L-Control",
  };
  const TASK_STATUS = {
    awaiting_confirm: "待確認",
    running: "執行中",
    done: "已完成",
    failed: "部分失敗",
    cancelled: "已取消",
  };
  const STEP_STATUS = {
    pending: "待執行",
    awaiting_confirm: "待確認",
    done: "完成",
    failed: "失敗",
  };
  const cards = new Map();
  let awaitingFollowUp = false;

  function looksLikeTask(text) {
    if (!text) return false;
    if (awaitingFollowUp) return true;
    const lower = text.toLowerCase();
    const hasPath = /(?:^|[\s"'`（(])(?:\/|~\/)[^\s"'`），。]+/.test(text);
    const shelfCue = /(shuff|l-shelf|shelf|書架|歸檔|整理資料夾|搬資料夾|搬移|downloads|下載資料夾)/.test(lower);
    const labCue = /(l-lab|實驗室|建立研究|開研究|開實驗|實驗設計|設計實驗|inspect-file|from-folder)/.test(lower);
    const paperCue = /(l-paper|papercomposer|寫論文|寫一篇論文|改論文|開論文|做成論文|建論文|latex)/.test(lower);
    const slideCue = /(l-slide|slidecomposer|投影片|簡報|做成簡報|做投影片|做成投影片|pptx|todeck)/.test(lower);
    const courseCue = /(l-course|lorecourse|製作成課程|做成課程|建立課程|建課程|開課程|做成教材|轉成課程)/.test(lower);
    const readerCue = /(l-reader|lorereader|閱讀器|閱讀庫|匯入閱讀|讀論文)/.test(lower);
    const brainCue = /(待審卡|待審區|建知識卡|做成知識卡|存到 l-brain|送到 l-brain|打開 l-brain|開 l-brain|lore-kb:\/\/)/.test(lower);
    const councilCue = /(開會議|開專家會議|召開會議|專家討論|開討論會|打開 l-council|開 l-council|lore-lc:\/\/)/.test(lower);
    const controlCue = /(l-control|控制中心|設定中心|備份設定|模型設定|外觀設定|lore-ct:\/\/)/.test(lower) && /(打開|開|看|檢查|查看|前往|open|lore-ct:\/\/)/.test(lower);
    const chronCue = /(l-chron|chron|建立專案|建專案|排里程碑|時程|里程碑)/.test(lower);
    const chromeSched = /\bchrome\b/.test(lower) && /(時程|進度|專案|里程碑|排程|整理|實驗)/.test(lower);
    return (
      (hasPath && /(搬|整理|歸檔|移|分類|研究|實驗|專案|標籤|論文|投影片|簡報|課程|閱讀)/.test(lower))
      || shelfCue
      || labCue
      || paperCue
      || slideCue
      || courseCue
      || readerCue
      || brainCue
      || councilCue
      || controlCue
      || chromeSched
      || (chronCue && hasPath)
    );
  }

  function renderCard(task) {
    let li = cards.get(task.id);
    if (!li || !li.isConnected) {
      clearEmptyState();
      li = h("li", { class: "msg assistant task-msg", "data-task-id": task.id });
      $("hist").append(li);
      cards.set(task.id, li);
    }

    const head = h(
      "div",
      { class: "task-head" },
      h("span", { class: "task-goal" }, task.goal),
      h("span", { class: `task-badge st-${task.status}` }, TASK_STATUS[task.status] || task.status),
    );

    const list = h(
      "ol",
      { class: "task-steps" },
      (task.steps || []).map((st) =>
        h(
          "li",
          { class: `task-step st-${st.status}` },
          h(
            "div",
            { class: "task-step-row" },
            h("span", { class: "task-step-app" }, APP_NAME[st.app] || st.app),
            h("span", { class: "task-step-label" }, st.label),
            h("span", { class: `task-step-st st-${st.status}` }, STEP_STATUS[st.status] || st.status),
          ),
          st.error ? h("div", { class: "task-step-err" }, st.error) : null,
        ),
      ),
    );

    const acts = h("div", { class: "task-acts" });
    const runAction = async (endpoint, btn) => {
      for (const b of acts.querySelectorAll("button")) b.disabled = true;
      if (btn) btn.textContent = "執行中…";
      try {
        const res = await api("POST", `/api/tasks/${encodeURIComponent(task.id)}/${endpoint}`);
        if (res?.task) renderCard(res.task);
        if (res?.task?.status === "done") LoreShell.toast("任務已完成");
        else if (res?.task?.status === "failed") LoreShell.toast("有步驟失敗，可繼續未完成步驟", { err: true });
      } catch (e) {
        LoreShell.toast(e.message, { err: true });
        renderCard(task);
      }
    };

    if (task.status === "awaiting_confirm") {
      const cancel = h("button", { type: "button", class: "btn small", onclick: () => runAction("cancel", cancel) }, "取消");
      const ok = h("button", { type: "button", class: "btn small primary", onclick: () => runAction("confirm", ok) }, "確認執行");
      acts.append(cancel, ok);
    } else if (task.status === "failed") {
      const cancel = h("button", { type: "button", class: "btn small", onclick: () => runAction("cancel", cancel) }, "取消");
      const resume = h("button", { type: "button", class: "btn small primary", onclick: () => runAction("resume", resume) }, "繼續未完成步驟");
      acts.append(cancel, resume);
    } else if (task.status === "done" && task.outputs?.url) {
      const openBtn = h(
        "button",
        {
          type: "button",
          class: "btn small",
          onclick: () => api("POST", "/api/links/open", { url: task.outputs.url }).catch((e) => LoreShell.toast(e.message, { err: true })),
        },
        "打開結果",
      );
      acts.append(openBtn);
    }

    const card = h("div", { class: "task-card" }, head, list, acts.children.length ? acts : null);
    li.replaceChildren(card);
    scrollDown();
    return li;
  }

  async function tryPlan(text) {
    if (!looksLikeTask(text)) return false;
    const focusCur = window.LoreEchoFocus?.current?.() ?? null;
    const turnMeta = focusCur
      ? { app: focusCur.app, app_name: focusCur.name, doc_title: focusCur.title || "" }
      : { app: "", app_name: "自由對話", doc_title: "" };
    const nextMsgs = [...S.msgs, { role: "user", text, ...turnMeta }];
    let res;
    try {
      res = await api("POST", "/api/plan", { messages: nextMsgs, engine: S.models.chat || undefined });
    } catch {
      return false;
    }
    if (!res || res.kind === "chat") {
      awaitingFollowUp = false;
      return false;
    }
    $("text").value = "";
    grow();
    S.msgs.push({ role: "user", text, ...turnMeta });
    addHist("user", text);

    if (res.kind === "ask") {
      awaitingFollowUp = true;
      const msg = res.ask || res.say || "請補充專案與整理方式。";
      S.msgs.push({ role: "assistant", text: msg, ...turnMeta });
      addHist("assistant", msg);
      return true;
    }

    awaitingFollowUp = false;
    if (res.say) {
      S.msgs.push({ role: "assistant", text: res.say, ...turnMeta });
      addHist("assistant", res.say);
    }
    if (res.task) renderCard(res.task);
    return true;
  }

  function start() {
    api("GET", "/api/tasks")
      .then((r) => {
        const active = (r?.tasks || []).filter((t) => t.status === "awaiting_confirm" || t.status === "failed").slice(0, 3);
        for (const t of active.reverse()) renderCard(t);
      })
      .catch(() => {});
  }

  function reset() {
    awaitingFollowUp = false;
    cards.clear();
  }

  return { start, tryPlan, renderCard, reset, looksLikeTask };
})();
