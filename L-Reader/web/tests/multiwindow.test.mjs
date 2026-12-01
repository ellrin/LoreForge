// node web/tests/multiwindow.test.mjs — unit tests for L-Reader multi-window helpers.
import assert from "node:assert/strict";
import {
  paperHref,
  wantsNewWindow,
  isNewWindowShortcut,
  requestNewWindow,
} from "../multiwindow.js";

// ── paperHref ──────────────────────────────────────────────────────────────
assert.equal(paperHref(null), "/");
assert.equal(paperHref(undefined), "/");
assert.equal(paperHref(""), "/");
assert.equal(paperHref("abc123"), "/?paper=abc123&page=1");
assert.equal(paperHref("abc123", 5), "/?paper=abc123&page=5");
assert.equal(paperHref("abc123", "7"), "/?paper=abc123&page=7");
assert.equal(paperHref("abc123", 0), "/?paper=abc123&page=1");
assert.equal(paperHref("abc123", -3), "/?paper=abc123&page=1");
assert.equal(paperHref("abc123", "nope"), "/?paper=abc123&page=1");
assert.equal(paperHref("a/b?c=1", 2), "/?paper=a%2Fb%3Fc%3D1&page=2");

// ── wantsNewWindow ─────────────────────────────────────────────────────────
assert.equal(wantsNewWindow(null), false);
assert.equal(wantsNewWindow(undefined), false);
assert.equal(wantsNewWindow({}), false);
assert.equal(wantsNewWindow({ button: 0 }), false);
assert.equal(wantsNewWindow({ button: 2 }), false);
assert.equal(wantsNewWindow({ metaKey: true, button: 0 }), true);
assert.equal(wantsNewWindow({ ctrlKey: true, button: 0 }), true);
assert.equal(wantsNewWindow({ button: 1 }), true);

// ── isNewWindowShortcut ────────────────────────────────────────────────────
assert.equal(isNewWindowShortcut(null, true), false);
assert.equal(isNewWindowShortcut(undefined, false), false);
assert.equal(isNewWindowShortcut({ key: "n" }, true), false);
assert.equal(isNewWindowShortcut({ metaKey: true, key: "n" }, true), true);
assert.equal(isNewWindowShortcut({ ctrlKey: true, key: "n" }, true), false); // macOS Ctrl+N stays Emacs next-line
assert.equal(isNewWindowShortcut({ ctrlKey: true, key: "n" }, false), true);
assert.equal(isNewWindowShortcut({ metaKey: true, key: "n" }, false), false);
assert.equal(isNewWindowShortcut({ metaKey: true, key: "N" }, true), true);
assert.equal(isNewWindowShortcut({ metaKey: true, shiftKey: true, key: "n" }, true), false);
assert.equal(isNewWindowShortcut({ metaKey: true, altKey: true, key: "n" }, true), false);
assert.equal(isNewWindowShortcut({ metaKey: true, isComposing: true, key: "n" }, true), false);
assert.equal(isNewWindowShortcut({ metaKey: true, key: "f" }, true), false);

// ── requestNewWindow: native desktop mode (with paper, no forced page) ─────
{
  const posts = [];
  const fallbacks = [];
  const res = await requestNewWindow({
    sha: "deadbeef",
    post: async (path, body) => {
      posts.push([path, body]);
      return { native: true, opened: true };
    },
    openFallback: (url) => fallbacks.push(url),
  });
  assert.deepEqual(res, { mode: "native", opened: true });
  assert.deepEqual(posts, [["/api/windows/open", { sha: "deadbeef" }]]);
  assert.deepEqual(fallbacks, []);
}

// ── requestNewWindow: native desktop mode (with explicit page) ─────────────
{
  const posts = [];
  const fallbacks = [];
  const res = await requestNewWindow({
    sha: "deadbeef",
    page: 4,
    post: async (path, body) => {
      posts.push([path, body]);
      return { native: true, opened: true };
    },
    openFallback: (url) => fallbacks.push(url),
  });
  assert.deepEqual(res, { mode: "native", opened: true });
  assert.deepEqual(posts, [["/api/windows/open", { sha: "deadbeef", page: 4 }]]);
  assert.deepEqual(fallbacks, []);
}

// ── requestNewWindow: native desktop mode (library home) ───────────────────
{
  const posts = [];
  const fallbacks = [];
  const res = await requestNewWindow({
    sha: null,
    post: async (path, body) => {
      posts.push([path, body]);
      return { native: true, opened: true };
    },
    openFallback: (url) => fallbacks.push(url),
  });
  assert.deepEqual(res, { mode: "native", opened: true });
  assert.deepEqual(posts, [["/api/windows/open", {}]]);
  assert.deepEqual(fallbacks, []);
}

// ── requestNewWindow: synchronous browser mode when nativeAvailable === false ─
{
  let posted = false;
  const fallbacks = [];
  const res = await requestNewWindow({
    sha: "sync99",
    nativeAvailable: false,
    post: async () => {
      posted = true;
      return { native: true, opened: true };
    },
    openFallback: (url) => fallbacks.push(url),
  });
  assert.deepEqual(res, { mode: "browser", opened: true });
  assert.equal(posted, false);
  assert.deepEqual(fallbacks, ["/?paper=sync99&page=1"]);
}

// ── requestNewWindow: browser mode fallback (paper + home) ─────────────────
{
  const fallbacks = [];
  const res = await requestNewWindow({
    sha: "cafe01",
    page: 0,
    post: async () => ({ native: false, opened: false }),
    openFallback: (url) => fallbacks.push(url),
  });
  assert.deepEqual(res, { mode: "browser", opened: true });
  assert.deepEqual(fallbacks, ["/?paper=cafe01&page=1"]);
}
{
  const fallbacks = [];
  const res = await requestNewWindow({
    post: async () => ({ native: false, opened: false }),
    openFallback: (url) => fallbacks.push(url),
  });
  assert.deepEqual(res, { mode: "browser", opened: true });
  assert.deepEqual(fallbacks, ["/"]);
}

// ── requestNewWindow: network / non-400 error fallback ─────────────────────
{
  const fallbacks = [];
  const res = await requestNewWindow({
    sha: "feed99",
    page: 3,
    post: async () => {
      throw new TypeError("Failed to fetch");
    },
    openFallback: (url) => fallbacks.push(url),
  });
  assert.deepEqual(res, { mode: "fallback", opened: true });
  assert.deepEqual(fallbacks, ["/?paper=feed99&page=3"]);
}
{
  const fallbacks = [];
  const res = await requestNewWindow({
    sha: "feed99",
    page: 2,
    post: async () => {
      const err = new Error("Internal Server Error");
      err.status = 500;
      throw err;
    },
    openFallback: (url) => fallbacks.push(url),
  });
  assert.deepEqual(res, { mode: "fallback", opened: true });
  assert.deepEqual(fallbacks, ["/?paper=feed99&page=2"]);
}

// ── requestNewWindow: 400 error propagation ────────────────────────────────
{
  const fallbacks = [];
  const badReq = new Error("invalid sha");
  badReq.status = 400;
  await assert.rejects(
    () =>
      requestNewWindow({
        sha: "../bad",
        page: 1,
        post: async () => {
          throw badReq;
        },
        openFallback: (url) => fallbacks.push(url),
      }),
    (err) => err === badReq
  );
  assert.deepEqual(fallbacks, []);
}

console.log("ok");
