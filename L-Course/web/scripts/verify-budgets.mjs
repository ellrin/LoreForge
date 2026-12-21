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
const nonVendorCode = code.filter((f) => !f.includes("vendor-"));
const coreGzip = nonVendorCode.reduce((n, f) => n + gzipSync(readFileSync(f)).length, 0);
const totalGzip = code.reduce((n, f) => n + gzipSync(readFileSync(f)).length, 0);
console.log(
  "Built UI — app core:",
  coreGzip,
  "bytes gzip; total (incl. Three.js + offline KaTeX):",
  totalGzip,
  "bytes gzip;",
  art.length,
  "WebP textures, largest",
  Math.max(...art.map((f) => statSync(f).size)),
  "bytes",
);
assert(coreGzip <= 260000, "Core app JS and CSS exceed 260 kB gzip");
assert(totalGzip <= 560000, "Total JS and CSS (incl. Three.js + KaTeX + 3D Lecture Hall) exceed 560 kB gzip");
