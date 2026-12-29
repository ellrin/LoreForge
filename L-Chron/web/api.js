// The fixed API (docs/l-chron-api.md). Blocks read data only through ChronApi.
// Demo data (synthetic, demo-data.js) is used only when the URL has `?demo`; otherwise every
// call goes to the server and a failure is shown as an error, never replaced by fake data.
window.ChronApi = (function () {
  const demo = new URLSearchParams(location.search).has("demo");
  let demoLoaded = null;
  const loadDemo = () => (demoLoaded ||= new Promise((res) => {
    const s = document.createElement("script");
    s.src = "demo-data.js";
    s.onload = res;
    document.head.append(s);
  }));

  async function live(path, opts) {
    const r = await fetch(path, opts);
    if (!r.ok) {
      let msg = r.statusText;
      try { msg = (await r.json()).error || msg; } catch { /* not JSON */ }
      throw new Error(msg);
    }
    return r.status === 204 ? null : r.json();
  }
  const send = (method, path, body) => live(path, { method, headers: { "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
  const post = (path, body) => send("POST", path, body);
  const put = (path, body) => send("PUT", path, body);
  const del = (path) => send("DELETE", path);
  // Writes in demo mode do nothing.
  const w = (fn) => (demo ? Promise.resolve(null) : fn());

  const D = () => window.CHRON_DEMO;
  const iso = (dt) => new Date(dt - dt.getTimezoneOffset() * 6e4).toISOString().slice(0, 10);
  const back = (days) => { const t = new Date(); t.setDate(t.getDate() - days); return iso(t); };
  const spanOf = { "7d": 7, "30d": 30, "90d": 90, "1y": 365 };
  const zoomSpan = { day: 30, week: 84, month: 365 };
  function demoOverview(id) {
    const rows = D().progress[id] || [];
    const roots = rows.filter(r => !r.parent && r.value.known);
    const due = rows.filter(r => r.value.due && r.value.pct < 100 && r.value.state !== "done")
      .map(r => r.value.due).sort()[0] || null;
    const activity = {};
    for (const c of D().timeline(id).slice(0,84)) activity[c.start] = c.entries.length;
    const pct = roots.length ? roots.reduce((sum,r) => sum+r.value.pct, 0)/roots.length : null;
    return { pct, incomplete: false, due, through: D().today, activity };
  }
  const fake = {
    projects: () => D().projects.map((p) => ({ project: p, overview: demoOverview(p.id), top: D().progress[p.id].slice(0, 3), today: { entries: 1, due: 0, behind: 1 } })),
    project: (pid) => ({ project: D().projects.find((p) => p.id === pid), series: D().series[pid] || [], milestones: (D().milestones && D().milestones[pid]) || [], sources: [], reminders: [] }),
    layout: (pid, lid) => ({ meta: { id: lid, round: 0 }, spec: D().specs[lid], anchors: D().anchors[lid] || [], hero_svg: D().hero[lid] || null }),
  };
  const dem = (f) => async (...a) => { await loadDemo(); return f(...a); };

  return {
    isDemo: () => demo,
    async init() { if (demo) await loadDemo(); },
    today: () => (demo ? D().today : iso(new Date())),

    projects: () => (demo ? dem(fake.projects)() : live("/api/projects?overview=true")),
    project: (pid) => (demo ? dem(fake.project)(pid) : live(`/api/projects/${pid}`)),
    /** The ids of the projects that are a piece of research. */
    research: () => (demo ? Promise.resolve(new Set()) : live("/api/research").then((r) => new Set(r.research.map((x) => x.id)))),
    progress: (pid) => (demo ? dem(() => D().progress[pid] || [])() : live(`/api/projects/${pid}/progress`)),
    layout: (pid, lid) => (demo ? dem(fake.layout)(pid, lid) : live(`/api/projects/${pid}/layouts/${lid}`)),
    currentLayout: (pid, lid) => (demo ? dem(fake.layout)(pid, lid) : live(`/api/projects/${pid}/layouts/current`)),
    layouts: (pid) => (demo ? Promise.resolve([]) : live(`/api/projects/${pid}/layouts`)),
    round: (pid, keep, prompt) => w(() => post(`/api/projects/${pid}/layouts/round`, { keep, prompt })),
    useLayout: (pid, lid) => put(`/api/projects/${pid}/layouts/current`, { lid }),
    job: (id, after) => live(`/api/jobs/${id}?wait=25${after != null ? "&after=" + after : ""}`),
    heroSvg: async (url) => { const r = await fetch(url); return r.ok ? r.text() : null; },

    // creation
    starters: () => (demo ? dem(() => D().starters)() : live("/api/starters")),
    questions: (form) => w(() => post("/api/intake/questions", form)),
    draft: (intake) => w(() => post("/api/intake/draft", intake)),
    create: (project, draft) => w(() => post("/api/projects", draft ? { project, draft } : { project })),
    createFromStarter: (starter, form, folders) => w(() => post("/api/projects", { starter, form, folders: folders || [] })),
    pick: (kind) => (demo ? Promise.resolve({ items: [] }) : post("/api/pick", { kind })),
    putProject: (p) => w(() => put(`/api/projects/${p.id}`, p)),

    // entries, quick, suggestions
    quick: (text, project) => (demo ? dem(() => ({ id: "q_demo", text, project, confidence: 0.86, alternatives: [], action: { do: "entry", entry: { date: D().today, text, values: {}, refs: [] } } }))() : post("/api/quick", { text, project })),
    commit: (preview) => w(() => post("/api/quick/commit", { preview })),
    suggest: (text, tags) => (demo ? Promise.resolve([]) : post("/api/suggest", { text, tags: tags || [], k: 3 })),
    suggestUsed: (urls) => w(() => post("/api/suggest/used", { urls })),
    addEntry: (pid, e) => w(() => post(`/api/projects/${pid}/entries`, e)),
    putEntry: (pid, e) => put(`/api/projects/${pid}/entries/${e.id}`, e),
    deleteEntry: (pid, eid) => del(`/api/projects/${pid}/entries/${eid}`),

    // series, milestones, anchors
    buckets: (pid, sid, period) => (demo ? dem(() => D().buckets[sid] || [])() : live(`/api/projects/${pid}/series/${sid}/buckets?period=${period}&from=${back(period === "month" ? 365 : period === "day" ? 30 : 84)}&to=${back(0)}`)),
    putSeries: (pid, defs) => put(`/api/projects/${pid}/series`, defs),
    postPoint: (pid, sid, point) => post(`/api/projects/${pid}/series/${sid}/points`, point),
    putMilestones: (pid, ms) => put(`/api/projects/${pid}/milestones`, ms),
    putAnchors: (pid, anchor, date, dryRun) => put(`/api/projects/${pid}/anchors`, { anchor, date, dry_run: !!dryRun }),

    // timeline, digests, feed
    async timeline(pid, q) {
      if (demo) {
        await loadDemo();
        return D().timeline(pid).filter(c => (!q?.from || c.start >= q.from) && (!q?.to || c.start <= q.to));
      }
      const { range, zoom = "day", ...rest } = q || {};
      const p = new URLSearchParams({ from: back(spanOf[range] || zoomSpan[zoom] || 30), to: back(0), zoom, ...rest });
      return (await live(`/api/projects/${pid}/timeline?${p}`)).reverse();
    },
    digests: (pid, period) => (demo ? dem(() => [{ text: D().digestWeek[pid] || "" }])() : live(`/api/projects/${pid}/digests?period=${period}`)),
    rebuildDigest: (pid, period) => post(`/api/projects/${pid}/digests/rebuild`, { period }),
    feed: (pid, folder) => (demo ? dem(() => D().feed[folder] || [])() : live(`/api/projects/${pid}/feed?folder=${encodeURIComponent(folder)}&month=${iso(new Date()).slice(0, 7)}`)),
    feedFolders: (pid) => (demo ? dem(() => Object.keys(D().feed).map((folder) => ({ folder, months: [] })))() : live(`/api/projects/${pid}/feed/folders`)),

    // sources
    sources: (pid) => (demo ? Promise.resolve([]) : live(`/api/projects/${pid}/sources`)),
    putSources: (pid, defs) => put(`/api/projects/${pid}/sources`, defs),
    extract: (url, want) => post("/api/sources/extract", { url, want }),
    runSource: (pid, sid) => post(`/api/projects/${pid}/sources/${sid}/run`),

    settings: () => (demo ? Promise.resolve({ schedule: "installed" }) : live("/api/settings")),
    putSettings: (body) => w(() => put("/api/settings", body)),
    installSchedule: () => w(() => post("/api/settings/schedule/install")),
    uninstallSchedule: () => w(() => post("/api/settings/schedule/uninstall")),

    // multi-repo & cross-app bindings + automatic Git rollup
    bindings: (pid) => (demo ? Promise.resolve({ project_id: pid, repos: [], apps: [] }) : live(`/api/projects/${pid}/bindings`)),
    putBindings: (pid, body) => w(() => put(`/api/projects/${pid}/bindings`, body)),
    createPrivateRepo: (pid, body) => w(() => post(`/api/projects/${pid}/bindings/create-private-repo`, body)),
    ghAccounts: () => (demo ? Promise.resolve({ accounts: [] }) : live("/api/bindings/accounts")),
    inspectRepo: (path) => (demo ? Promise.resolve(null) : post("/api/bindings/inspect", { path })),
    syncGit: (opts) => (demo ? Promise.resolve({ created: 0, projects_updated: 0, repos_scanned: 0, results: [] }) : post("/api/sync/git", opts || { force: false })),
    syncProjectGit: (pid, opts) => (demo ? Promise.resolve({ created: 0, projects_updated: 0, repos_scanned: 0, results: [] }) : post(`/api/projects/${pid}/sync/git`, opts || { force: true })),
  };
})();
