// Small shared helpers of the e2e driver: time, counting, argument parsing, JSON out of free text.
// No dependencies; Node 18 or newer.

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Characters as a person counts them (a surrogate pair is one). */
export const countChars = (s) => Array.from(String(s ?? "")).length;

/** Sentences of a speech: split on 。！？!? and newlines; empty pieces do not count. */
export const countSentences = (s) => String(s ?? "").split(/[。！？!?\n]+/).map((x) => x.trim()).filter(Boolean).length;

export function median(xs) {
  const v = xs.filter((x) => Number.isFinite(x)).sort((a, b) => a - b);
  if (!v.length) return null;
  const m = v.length >> 1;
  return v.length % 2 ? v[m] : (v[m - 1] + v[m]) / 2;
}

export const worst = (xs) => {
  const v = xs.filter((x) => Number.isFinite(x));
  return v.length ? Math.max(...v) : null;
};

export const round = (x, digits = 0) => (Number.isFinite(x) ? Math.round(x * 10 ** digits) / 10 ** digits : null);

/** Seconds with one decimal for a table cell; a dash when there is no value. */
export const sec = (ms, digits = 2) => (Number.isFinite(ms) ? (ms / 1000).toFixed(digits) : "—");

/** `+mm:ss` of an offset in ms (hours fold into minutes). */
export function offset(ms) {
  const s = Math.max(0, Math.floor((ms || 0) / 1000));
  return `+${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/**
 * `--key value`, `--key=value` and `--flag` into an object (keys in camelCase); `flags` lists
 * the options that take no value. Anything else is collected in `_`.
 */
export function parseArgs(argv, flags = []) {
  const out = { _: [] };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (!a.startsWith("--")) { out._.push(a); continue; }
    const eq = a.indexOf("=");
    const raw = eq < 0 ? a.slice(2) : a.slice(2, eq);
    const key = raw.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
    if (eq >= 0) out[key] = a.slice(eq + 1);
    else if (flags.includes(key)) out[key] = true;
    else if (i + 1 < argv.length) out[key] = argv[++i];
    else out[key] = true;
  }
  return out;
}

/**
 * The first `{…}` in `text` that parses as a JSON object (a model may wrap its answer in other
 * words or a code fence). Strings are honoured, so a brace inside one does not end an object.
 * `null` when there is none.
 */
export function firstJson(text) {
  const s = String(text ?? "");
  for (let from = s.indexOf("{"); from >= 0; from = s.indexOf("{", from + 1)) {
    let depth = 0, inStr = false, esc = false;
    for (let i = from; i < s.length; i++) {
      const c = s[i];
      if (inStr) {
        if (esc) esc = false;
        else if (c === "\\") esc = true;
        else if (c === '"') inStr = false;
        continue;
      }
      if (c === '"') inStr = true;
      else if (c === "{") depth++;
      else if (c === "}" && --depth === 0) {
        try {
          const v = JSON.parse(s.slice(from, i + 1));
          if (v && typeof v === "object" && !Array.isArray(v)) return v;
        } catch { /* not this one; try the next brace */ }
        break;
      }
    }
  }
  return null;
}

/** A failure the driver reports in one clear line and exits on (`code` is the exit code). */
export class Stop extends Error {
  constructor(message, code = 2) { super(message); this.code = code; }
}
