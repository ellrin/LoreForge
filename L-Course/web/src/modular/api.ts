export class ApiError extends Error {
  /** 0 = 連不上 L-Course 的伺服器。 */
  constructor(readonly status: number, message: string) { super(message); }
}

/** One JSON call to this app's own server. The error text is the server's: it says what to do next. */
export async function api<T>(path: string, method = "GET", body?: unknown): Promise<T> {
  let res: Response;
  try {
    res = await fetch(path, {
      method,
      headers: body instanceof Blob ? { "Content-Type": "application/pdf" } : body === undefined ? undefined : { "Content-Type": "application/json" },
      body: body === undefined ? undefined : body instanceof Blob ? body : JSON.stringify(body),
    });
  } catch {
    throw new ApiError(0, "連不上 L-Course。重新開啟 App 再試一次");
  }
  const text = await res.text();
  let data: unknown = null;
  try { data = JSON.parse(text); } catch { /* an HTML page is not our server */ }
  if (!res.ok || data === null) {
    const said = (data as { error?: string } | null)?.error;
    throw new ApiError(data === null ? 0 : res.status, said || "連不上 L-Course。重新開啟 App 再試一次");
  }
  return data as T;
}

export const messageOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Open a link of another Lore app (or a paper's page). */
export async function openLink(link: string): Promise<void> {
  if (/^https?:/.test(link)) { window.open(link, "_blank", "noopener"); return; }
  await api("/api/lore/open", "POST", { link });
}

/** Explicitly invoke L-Echo via the shared LoreShell.focus.invoke / LoreFocus.invoke contract. */
export async function invokeEcho(opts: { function?: string; prompt?: string; launch?: boolean } = {}): Promise<boolean> {
  const w = window as unknown as {
    LoreShell?: { focus?: { invoke?: (o?: object) => Promise<{ ok?: boolean }> } };
    LoreFocus?: { invoke?: (o?: object) => Promise<{ ok?: boolean }> };
  };
  const fn = w.LoreShell?.focus?.invoke ?? w.LoreFocus?.invoke;
  if (!fn) return false;
  const res = await fn({ launch: true, ...opts });
  return Boolean(res?.ok);
}
