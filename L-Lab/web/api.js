// Minimal API client for L-Lab server (127.0.0.1:7920).
window.LabApi = (() => {
  async function req(method, path, body) {
    const opts = { method, headers: {} };
    if (body !== undefined) {
      opts.headers["content-type"] = "application/json";
      opts.body = JSON.stringify(body);
    }
    const r = await fetch(path, opts);
    const data = await r.json().catch(() => ({}));
    if (!r.ok) {
      throw new Error(data.error || `請求失敗 (${r.status})`);
    }
    return data;
  }

  return {
    overview: () => req("GET", "/api/overview"),
    // Hosts
    hosts: () => req("GET", "/api/hosts"),
    saveHost: (host) => req("POST", "/api/hosts", host),
    deleteHost: (id) => req("DELETE", `/api/hosts/${encodeURIComponent(id)}`),
    diagnoseHost: (id) => req("POST", `/api/hosts/${encodeURIComponent(id)}/diagnose`),
    // Wizards
    sshKeys: () => req("GET", "/api/wizards/ssh/keys"),
    sshKeygen: (name, comment) => req("POST", "/api/wizards/ssh/keygen", { name, comment }),
    sshConfigHosts: () => req("GET", "/api/wizards/ssh/config-hosts"),
    sshConfigSync: () => req("POST", "/api/wizards/ssh/config-sync"),
    githubStatus: () => req("GET", "/api/wizards/github/status"),
    githubAccounts: () => req("GET", "/api/wizards/github/accounts"),
    githubLogin: () => req("POST", "/api/wizards/github/login"),
    githubRepos: () => req("GET", "/api/wizards/github/repos"),
    githubClone: (host_id, ssh_url, dest_dir) =>
      req("POST", "/api/wizards/github/clone", { host_id, ssh_url, dest_dir }),
    agents: (hostId) => req("GET", `/api/wizards/agents?host_id=${encodeURIComponent(hostId || "")}`),
    agentLogin: (host_id, kind) => req("POST", "/api/wizards/agents/login", { host_id, kind }),
    // Datasets
    datasets: () => req("GET", "/api/datasets"),
    saveDataset: (ds) => req("POST", "/api/datasets", ds),
    addLocation: (dsId, loc) => req("POST", `/api/datasets/${encodeURIComponent(dsId)}/locations`, loc),
    verifyLocation: (locId) => req("POST", `/api/datasets/locations/${encodeURIComponent(locId)}/verify`),
    syncPreview: (dsId, body) => req("POST", `/api/datasets/${encodeURIComponent(dsId)}/sync-preview`, body),
    syncRun: (dsId, body) => req("POST", `/api/datasets/${encodeURIComponent(dsId)}/sync-run`, body),
    cleanupCheck: (locId) => req("GET", `/api/datasets/locations/${encodeURIComponent(locId)}/cleanup-check`),
    // Studies
    studies: () => req("GET", "/api/studies"),
    createStudy: (body) => req("POST", "/api/studies", body),
    createStudyFromFolder: (body) => req("POST", "/api/studies/from-folder", body),
    inspectStudyFile: (sid, body) => req("POST", `/api/studies/${encodeURIComponent(sid)}/inspect-file`, body),
    updateStudy: (sid, body) => req("PUT", `/api/studies/${encodeURIComponent(sid)}`, body),
    deleteStudy: (sid) => req("DELETE", `/api/studies/${encodeURIComponent(sid)}`),
    study: (sid) => req("GET", `/api/studies/${encodeURIComponent(sid)}`),
    savePlan: (sid, body) => req("POST", `/api/studies/${encodeURIComponent(sid)}/plans`, body),
    addExperiment: (sid, body) => req("POST", `/api/studies/${encodeURIComponent(sid)}/experiments`, body),
    // Runs: the server starts them in tmux on the host and reads them back
    startRun: (sid, eid, body) => req("POST", `/api/studies/${encodeURIComponent(sid)}/experiments/${encodeURIComponent(eid)}/start`, body),
    stopRun: (sid, rid) => req("POST", `/api/studies/${encodeURIComponent(sid)}/runs/${encodeURIComponent(rid)}/stop`),
    runLog: (sid, rid, lines = 400) => req("GET", `/api/studies/${encodeURIComponent(sid)}/runs/${encodeURIComponent(rid)}/log?lines=${lines}`),
    liveRuns: () => req("GET", "/api/runs/live"),
    researchStudy: (pid) => req("POST", `/api/research/${encodeURIComponent(pid)}/study`, {}),
    research: () => req("GET", "/api/research"),
    forkExperiment: (sid, eid, body) =>
      req("POST", `/api/studies/${encodeURIComponent(sid)}/experiments/${encodeURIComponent(eid)}/fork`, body),
    addThought: (sid, text, about) =>
      req("POST", `/api/studies/${encodeURIComponent(sid)}/thoughts`, { text, about }),
    exportLoreJson: (sid) => req("GET", `/api/studies/${encodeURIComponent(sid)}/export/lore-json`),
    syncChron: (sid, project_id, note) =>
      req("POST", `/api/studies/${encodeURIComponent(sid)}/sync-chron`, { project_id, note }),
    bindChron: (sid, body) =>
      req("POST", `/api/studies/${encodeURIComponent(sid)}/chron-bind`, body),
    createPrivateRepo: (sid, body) =>
      req("POST", `/api/studies/${encodeURIComponent(sid)}/repo/create-private`, body),
    // IDE
    ideTree: (hostId, path = "") =>
      req("GET", `/api/ide/tree?host_id=${encodeURIComponent(hostId)}&path=${encodeURIComponent(path)}`),
    ideBrowse: (hostId, path = "") =>
      req("GET", `/api/ide/browse?host_id=${encodeURIComponent(hostId)}&path=${encodeURIComponent(path)}`),
    ideMkdir: (host_id, path) => req("POST", "/api/ide/mkdir", { host_id, path }),
    ideRead: (hostId, path) =>
      req("GET", `/api/ide/file?host_id=${encodeURIComponent(hostId)}&path=${encodeURIComponent(path)}`),
    ideWrite: (host_id, path, content) => req("PUT", "/api/ide/file", { host_id, path, content }),
    ideGitStatus: (hostId, path = "") =>
      req("GET", `/api/ide/git/status?host_id=${encodeURIComponent(hostId)}&path=${encodeURIComponent(path)}`),
    ideGitDiff: (hostId, path = "") =>
      req("GET", `/api/ide/git/diff?host_id=${encodeURIComponent(hostId)}&path=${encodeURIComponent(path)}`),
    ideGitCommit: (host_id, path, message) => req("POST", "/api/ide/git/commit", { host_id, path, message }),
    ideGitPush: (host_id, path) => req("POST", "/api/ide/git/push", { host_id, path }),
    // Terminal & Agent
    terms: () => req("GET", "/api/terminal/sessions"),
    createTerm: (host_id, cwd) => req("POST", "/api/terminal/sessions", { host_id, cwd }),
    execTerm: (tid, command) => req("POST", `/api/terminal/sessions/${encodeURIComponent(tid)}/exec`, { command }),
    runAgent: (body) => req("POST", "/api/agent/run", body),
    // Multi-source Study Creation (L-Echo, L-Council, L-Chron)
    sourceCouncil: () => req("GET", "/api/sources/council"),
    sourceChron: () => req("GET", "/api/sources/chron"),
    sourceEchoDraft: () => req("GET", "/api/sources/echo-draft"),
    setEchoDraft: (body) => req("POST", "/api/sources/echo-draft", body),
    openSiblingApp: (app) => req("POST", "/api/sources/open-app", { app }),
    putBlocks: (sid, blocks) => req("PUT", `/api/studies/${encodeURIComponent(sid)}/blocks`, blocks),
    addStep: (sid, step) => req("POST", `/api/studies/${encodeURIComponent(sid)}/timeline`, step),
    stepWhy: (sid, step, why) => req("PUT", `/api/studies/${encodeURIComponent(sid)}/timeline/${step}`, { why }),
    fromCouncil: (meeting_id, name) => req("POST", "/api/studies/from-council", { meeting_id, name }),
    chat: (sid) => req("GET", `/api/studies/${encodeURIComponent(sid)}/chat`),
    chatSend: (sid, body) => req("POST", `/api/studies/${encodeURIComponent(sid)}/chat`, body),
    chatStop: (sid, tid, giveUp) => req("POST", `/api/studies/${encodeURIComponent(sid)}/chat/${encodeURIComponent(tid)}/stop${giveUp ? "?give_up=true" : ""}`),
    agentModels: (hid, kind) => req("GET", `/api/hosts/${encodeURIComponent(hid)}/agents/${kind}/models`),
    agentUsage: (hid, kind) => req("GET", `/api/hosts/${encodeURIComponent(hid)}/agents/${kind}/usage`),
    clis: (hid) => req("GET", `/api/hosts/${encodeURIComponent(hid)}/clis`),
    clisInstall: (hid, ids) => req("POST", `/api/hosts/${encodeURIComponent(hid)}/clis/install`, { ids }),
    clisInstalled: (hid, job) => req("GET", `/api/hosts/${encodeURIComponent(hid)}/clis/install/${encodeURIComponent(job)}`),
    terms2: () => req("GET", "/api/terms"),
    termOpen: (body) => req("POST", "/api/terms", body),
    termClose: (id) => req("DELETE", `/api/terms/${encodeURIComponent(id)}`),
    termSessions: (hid) => req("GET", `/api/terms/sessions?host_id=${encodeURIComponent(hid)}`),
    resultsSync: (sid) => req("POST", `/api/studies/${encodeURIComponent(sid)}/results/sync`),
    // Uploads
    uploadPreflight: (body) => req("POST", "/api/uploads/preflight", body),
    uploads: () => req("GET", "/api/uploads"),
    enqueueUpload: (body) => req("POST", "/api/uploads", body),
    cancelUpload: (id) => req("POST", `/api/uploads/${encodeURIComponent(id)}/cancel`),
    pauseUploads: (hostId) => req("POST", "/api/uploads/pause", hostId ? { host_id: hostId } : {}),
    resumeUploads: (hostId) => req("POST", "/api/uploads/resume", hostId ? { host_id: hostId } : {}),
    deleteUpload: (id) => req("DELETE", `/api/uploads/${encodeURIComponent(id)}`),
    pickLocalUpload: (kind) => req("POST", "/api/uploads/pick", { kind }),
    // Theme
    setTheme: (theme) => req("PUT", "/api/theme", { theme }),
  };
})();
