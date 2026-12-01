// L-Reader multi-window helpers (zero DOM at import so Node unit tests can import directly).

export function paperHref(sha, page = 1) {
  if (!sha) return "/";
  const p = Math.max(1, Number(page) || 1);
  return `/?paper=${encodeURIComponent(sha)}&page=${p}`;
}

export function wantsNewWindow(ev) {
  return Boolean(ev && (ev.metaKey || ev.ctrlKey || ev.button === 1));
}

export function isNewWindowShortcut(ev, isMac = false) {
  if (!ev || ev.shiftKey || ev.altKey || ev.isComposing) return false;
  if (String(ev.key || "").toLowerCase() !== "n") return false;
  return isMac ? Boolean(ev.metaKey && !ev.ctrlKey) : Boolean(ev.ctrlKey && !ev.metaKey);
}

export async function requestNewWindow({ sha = null, page = null, nativeAvailable = null, post, openFallback } = {}) {
  const hasPage = page != null && Number(page) > 0;
  const p = hasPage ? Math.floor(Number(page)) : null;
  if (nativeAvailable === false) {
    openFallback(paperHref(sha, p ?? 1));
    return { mode: "browser", opened: true };
  }
  const payload = sha ? (p ? { sha, page: p } : { sha }) : {};
  let reply;
  try {
    reply = await post("/api/windows/open", payload);
  } catch (err) {
    if (err?.status === 400) throw err;
    openFallback(paperHref(sha, p ?? 1));
    return { mode: "fallback", opened: true };
  }
  if (reply?.native === true) {
    return { mode: "native", opened: true };
  }
  openFallback(paperHref(sha, p ?? 1));
  return { mode: "browser", opened: true };
}
