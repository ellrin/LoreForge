// The fixed API (docs/l-chron-api.md). Falls back to demo data when the server is not there,
// so the screens work before the server does. Blocks read data only through ChronApi.
window.ChronApi = (function () {
  let demo = null;

  async function live(path, opts) {
    const r = await fetch(path, opts);
    if (!r.ok) {
      let msg = r.statusText;
      try { msg = (await r.json()).error || msg; } catch { /* not JSON */ }
      throw new Error(msg);
    }
    return r.status === 204 ? null : r.json();
  }

  async function probe() {
    if (demo !== null) return demo;
    try {
      const r = await fetch("/api/projects", { cache: "no-store" });
      demo = !r.ok;
    } catch { demo = true; }
    return demo;
  }

  const post = (path, body) => live(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  const D = () => window.CHRON_DEMO;
  const iso = (dt) => new Date(dt - dt.getTimezoneOffset() * 6e4).toISOString().slice(0, 10);
  const back = (days) => { const t = new Date(); t.setDate(t.getDate() - days); return iso(t); };
  const spanOf = { "7d": 7, "30d": 30, "90d": 90, "1y": 365 };
  const fake = {
    projects: () => D().projects.map((p) => ({ project: p, top: D().progress[p.id].slice(0, 3), today: { entries: 1, due: 0, behind: 1 } })),
    project: (pid) => ({ project: D().projects.find((p) => p.id === pid), series: D().series[pid], milestones: [], sources: [], reminders: [] }),
    progress: (pid) => D().progress[pid] || [],
    layout: (pid, lid) => ({ meta: { id: lid, round: 0 }, spec: D().specs[lid], anchors: D().anchors[lid] || [], hero_svg: D().hero[lid] || null }),
    buckets: (pid, sid) => D().buckets[sid] || [],
    feed: (pid, folder) => D().feed[folder] || [],
    digest: (pid) => [{ text: D().digestWeek[pid] || "" }],
    timeline: (pid) => D().timeline(pid),
    starters: () => D().starters,
    quick: (text, pid) => ({ id: "q_demo", text, project: pid, confidence: 0.86, alternatives: [],
      action: { do: "entry", entry: { date: D().today, text, values: {} } } }),
  };

  return {
    isDemo: () => demo === true,
    async projects() { return (await probe()) ? fake.projects() : live("/api/projects"); },
    async project(pid) { return (await probe()) ? fake.project(pid) : live(`/api/projects/${pid}`); },
    async progress(pid) { return (await probe()) ? fake.progress(pid) : live(`/api/projects/${pid}/progress`); },
    async layout(pid, lid) { return (await probe()) ? fake.layout(pid, lid) : live(`/api/projects/${pid}/layouts/${lid}`); },
    async currentLayout(pid, lid) { return (await probe()) ? fake.layout(pid, lid) : live(`/api/projects/${pid}/layouts/current`); },
    async feedFolders(pid) { return (await probe()) ? Object.keys(window.CHRON_DEMO.feed).map((folder) => ({ folder, months: [] })) : live(`/api/projects/${pid}/feed/folders`); },
    async questions(form) { return (await probe()) ? null : post("/api/intake/questions", form); },
    async draft(intake) { return (await probe()) ? null : post("/api/intake/draft", intake); },
    async layouts(pid) { return (await probe()) ? [] : live(`/api/projects/${pid}/layouts`); },
    async round(pid, keep, prompt) { return (await probe()) ? null : post(`/api/projects/${pid}/layouts/round`, { keep, prompt }); },
    async job(id, after) { return live(`/api/jobs/${id}?wait=25${after != null ? "&after=" + after : ""}`); },
    async useLayout(pid, lid) { return live(`/api/projects/${pid}/layouts/current`, { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ lid }) }); },
    async sources(pid) { return live(`/api/projects/${pid}/sources`); },
    async heroSvg(url) { const r = await fetch(url); return r.ok ? r.text() : null; },
    async putMilestones(pid, ms) { return live(`/api/projects/${pid}/milestones`, { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify(ms) }); },
    async create(project, draft) { return (await probe()) ? null : post("/api/projects", { project, draft }); },
    async buckets(pid, sid, period) { return (await probe()) ? fake.buckets(pid, sid) : live(`/api/projects/${pid}/series/${sid}/buckets?period=${period}&from=${back(period === "month" ? 365 : period === "day" ? 30 : 84)}&to=${back(0)}`); },
    async feed(pid, folder) { return (await probe()) ? fake.feed(pid, folder) : live(`/api/projects/${pid}/feed?folder=${encodeURIComponent(folder)}&month=${new Date().toISOString().slice(0, 7)}`); },
    async digests(pid, period) { return (await probe()) ? fake.digest(pid) : live(`/api/projects/${pid}/digests?period=${period}`); },
    async timeline(pid, q) {
      if (await probe()) return fake.timeline(pid);
      const { range, ...rest } = q || {};
      const p = new URLSearchParams({ from: back(spanOf[range] || 30), to: back(0), zoom: "day", ...rest });
      return (await live(`/api/projects/${pid}/timeline?${p}`)).reverse();
    },
    async starters() { return (await probe()) ? fake.starters() : live("/api/starters"); },
    async quick(text, project) { return (await probe()) ? fake.quick(text, project) : live("/api/quick", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ text, project }) }); },
    async commit(preview) { return (await probe()) ? {} : live("/api/quick/commit", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ preview }) }); },
  };
})();
