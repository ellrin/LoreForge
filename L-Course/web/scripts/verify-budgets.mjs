// Run after vite build. Include lazy JS and CSS in the compressed total.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { gzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
const dist = fileURLToPath(new URL("../dist/", import.meta.url));
const all = readdirSync(dist, { recursive: true })
  .map((f) => join(dist, f))
  .filter((f) => statSync(f).isFile());
const code = all.filter((f) => /\.(js|css)$/.test(f));
const art = all.filter((f) => f.endsWith(".webp"));
assert(code.length > 0 && art.length >= 9, "Missing web bundle or artwork");
for (const f of all)
  assert(statSync(f).size < 5 * 1024 * 1024, "Oversized asset " + f);
for (const f of art)
  assert(statSync(f).size <= 80000, "Texture exceeded 80,000 bytes: " + f);
const gzip = code.reduce((n, f) => n + gzipSync(readFileSync(f)).length, 0);
console.log(
  "Built UI including lazy modules:",
  gzip,
  "bytes gzip;",
  art.length,
  "WebP textures, largest",
  Math.max(...art.map((f) => statSync(f).size)),
  "bytes",
);
assert(gzip <= 350000, "JS and CSS exceed 350 kB gzip");
