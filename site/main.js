const { THREE, OrbitControls, Line2, LineGeometry, LineMaterial } = T3;
const $ = (s) => document.querySelector(s), V = (x, y, z) => new THREE.Vector3(x, y, z);
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
const REPO = "https://github.com/ellrin/LoreForge";
const ids = Object.keys(APPS), narrow = () => innerWidth <= 820 || innerHeight <= 460, mid = () => !narrow() && innerWidth <= 1240, wide = () => innerWidth > innerHeight; // the same limits as in style.css
const icon = (k) => `icons/${k}.svg`; // copied from each app by build.sh
const esc = (s) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" }[c]));
let zh = false; try { zh = localStorage.lang === "zh"; } catch {}
const t = (s) => (zh && ZH[s]) || s;
// drawn three times (cyan, pink, white) instead of a blur filter, on whole pixels, so the letters stay sharp
function word(t, h) { let x = 0, p = ""; for (const c of t.toUpperCase()) { const [d, w] = GLYPH[c]; p += `<path transform="translate(${x} 0)" d="${d}"/>`; x += Math.round(w * 2) / 2; }
  const u = h / 6, w = (x - 1.5) * u, k = 1 / u; return `<svg width="${w + 4}" height="${h + 4}" viewBox="${-2 * k} ${-2 * k} ${x - 1.5 + 4 * k} ${6 + 4 * k}" fill="none" stroke-width="1" stroke-linecap="square" stroke-miterlimit="2" aria-label="${t}"><g stroke="#22E6FF" transform="translate(${-k} 0)">${p}</g><g stroke="#FF2E97" transform="translate(${k} 0)">${p}</g><g stroke="#fff">${p}</g></svg>`; }

// ---- where the apps stand: a constellation around L-Brain, a taller one on a phone
const WIDE = { echo:[-5.4,3.5,.8], chron:[-1.3,4.1,-1], brain:[0,.3,0], shelf:[-4.9,.5,-1.2], reader:[-5.3,-2.4,.8], course:[-2,-3.9,-.6], council:[1.7,-3.7,1], lab:[4.6,-1.9,-.6], deck:[6.3,-4.3,.8], paper:[6.2,.9,.4], slide:[4.4,3.9,-.4], control:[1.7,4.5,-.4] };
const TALL = { echo:[-2.8,5.6,.4], chron:[.5,5.2,-.6], brain:[0,1.5,0], shelf:[-3,2.4,-.6], reader:[-2.9,-.9,.4], course:[-2.7,-4.2,0], council:[.2,-4.9,.4], lab:[2.9,-3.8,-.4], deck:[.2,-1.9,.4], paper:[3,-.3,.2], slide:[2.9,3.4,-.2], control:[2.9,5.7,-.2] };
const FRONT = V(.1, .12, 1).normalize(), ROW = V(0, .04, 1).normalize();
let flow = null, step = 0, sel = null, hov = null; const off = new Set();
const spot = (k) => (narrow() && !wide() ? TALL : WIDE)[k];

// ---- scene
const cv = $("#gl"); let R;
try { R = new THREE.WebGLRenderer({ canvas: cv, antialias: true, alpha: true }); } catch (e) { document.body.classList.add("flat"); throw e; } // no 3D here: the picture of the map is shown
R.setPixelRatio(Math.min(devicePixelRatio, 2));
const scene = new THREE.Scene(), cam = new THREE.PerspectiveCamera(38, 1, .1, 200), ctl = new OrbitControls(cam, cv);
ctl.enableDamping = true; ctl.enablePan = false; ctl.minDistance = 5; ctl.maxDistance = 95;
const glowTex = (() => { const c = document.createElement("canvas"); c.width = c.height = 128; const g = c.getContext("2d"), r = g.createRadialGradient(64,64,0,64,64,64); r.addColorStop(0,"#fff"); r.addColorStop(.35,"#ffffff66"); r.addColorStop(1,"#fff0"); g.fillStyle = r; g.fillRect(0,0,128,128); return new THREE.CanvasTexture(c); })();
const glowMat = (c, o) => new THREE.SpriteMaterial({ map: glowTex, color: c, opacity: o, transparent: true, blending: THREE.AdditiveBlending, depthWrite: false });
const N = {}, load = new THREE.PlaneGeometry(1, 1);
for (const k of ids) {
  const tex = new THREE.Texture(); tex.colorSpace = THREE.SRGBColorSpace; tex.anisotropy = 8; const im = new Image();
  im.onload = () => { const c = document.createElement("canvas"); c.width = c.height = 512; c.getContext("2d").drawImage(im, 0, 0, 512, 512); tex.image = c; tex.generateMipmaps = true; tex.needsUpdate = true; }; im.src = icon(k);
  const size = k === "brain" ? 2.3 : 1.55, tile = new THREE.Mesh(load, new THREE.MeshBasicMaterial({ map: tex, transparent: true, alphaTest: .04 })); tile.scale.setScalar(size); tile.renderOrder = 5;
  const halo = new THREE.Sprite(glowMat(APPS[k].c, .5)); halo.scale.setScalar(size * 2.1); halo.renderOrder = 1; scene.add(halo, tile);
  const lb = document.createElement("button"); lb.className = "lb"; lb.setAttribute("aria-label", APPS[k].name); lb.onclick = () => go({ sel: { t: "node", id: k } }, true); lb.innerHTML = `<b hidden></b>${word(APPS[k].name, k === "brain" ? 18 : 12)}`; $("#labels").append(lb);
  N[k] = { p: V(...spot(k)), to: V(0,0,0), tile, halo, lb, size, a: 1, s: { x: 0, y: 0, r: 0, z: 0 } };
}
const hueOf = (kind) => KINDS[kind]?.color ?? "#8A93B5";
const SEG = 28, seen = {};
// a step that follows the one before without a link of its own: a grey line that only shows the order
const NEXT = {}; for (const f of FLOWS) f.steps.forEach((s, i) => { if (i && !s[2]) NEXT[f.steps[i - 1][0] + ">" + s[0]] = [f.steps[i - 1][0], s[0], "next", ""]; });
const E = LINKS.concat(Object.values(NEXT)).map(([a, b, kind, text], i) => {
  const key = (kind === "next" ? "next:" : "") + [a, b].sort().join(); seen[key] ??= []; const e = { i, a, b, kind, text, key, n: seen[key].push(i) - 1, o: .5, pts: Array.from({ length: SEG + 1 }, () => V(0,0,0)), scr: [] };
  e.geo = new LineGeometry(); e.geo.setPositions(new Array((SEG + 1) * 3).fill(0)); e.mat = new LineMaterial({ color: hueOf(kind), linewidth: 2, transparent: true, depthWrite: false }); e.line = new Line2(e.geo, e.mat); e.line.frustumCulled = false; e.line.renderOrder = 2; scene.add(e.line);
  e.dots = [0, .5].map((t) => { const s = new THREE.Sprite(glowMat(hueOf(kind), 1)); s.t = t; s.renderOrder = 3; scene.add(s); return s; }); return e; });
const walker = new THREE.Sprite(glowMat("#FFF6A0", 1)); walker.scale.setScalar(.9); walker.renderOrder = 4; scene.add(walker); let trip = 0;
const lead = $("#lead");
const find = (v) => E.find((e) => e.a === v[0] && e.b === v[1] && e.kind === v[2]);

// ---- what is lit
const F = () => FLOWS.find((f) => f.id === flow);
// L-Echo helps in nearly every app, so in a function it stands beside all the steps; at the end of the row it looked like one step among many
const flowNodes = () => [...new Set([...F().steps.map((s) => s[0]), "echo"])];
const helps = (k) => { const o = E.filter((e) => e.key === ["echo", k].sort().join()); return o.find((e) => e.kind === "help") ?? o.find((e) => e.b === "echo") ?? o[0]; };
const helpAt = (i) => { const k = F().steps[i][0], e = k === "echo" ? null : helps(k); return e && !flowEdges().some((o) => o.key === e.key) ? e : null; }; // not said twice when the step itself is with L-Echo
const stepEdge = (i, f = F()) => { const s = f.steps; return i ? find(s[i][2] ?? [s[i - 1][0], s[i][0], "next"]) : null; };
const flowEdges = () => F().steps.map((s, i) => stepEdge(i)).filter(Boolean);
const route = FLOWS[0].steps.map((s, i) => stepEdge(i, FLOWS[0])).filter(Boolean); // the journey, in order
const calm = () => (!flow || flow === FLOWS[0].id) && !sel && !hov; // nothing asked for: only the journey speaks
const YEL = new THREE.Color("#FCEE0A");
function litEdge(e) { if (off.has(e.kind) && !(calm() && route.includes(e))) return 0;
  if (flow) return flowEdges().includes(e) ? (stepEdge(step) === e ? 1 : .6) : helpAt(step) === e ? .7 : F().steps.length <= 5 && F().steps.some((s, i) => helpAt(i) === e) ? .28 : 0; if (calm()) return route.includes(e) ? .9 : .1; if (e.kind === "next") return 0;
  const f = sel ?? hov; if (f?.t === "node") return e.a === f.id || e.b === f.id ? .95 : .05; if (f?.t === "edge") return f.id === e.i ? 1 : e.key === E[f.id].key ? .5 : .06; return .4; }
function litNode(k) { if (flow) return flowNodes().includes(k) ? 1 : .1;
  const f = hov?.t === "edge" ? hov : sel ?? hov; if (f?.t === "node") return k === f.id || APPS[f.id].sets?.includes(k) || E.some((e) => e.kind !== "next" && !off.has(e.kind) && ((e.a === f.id && e.b === k) || (e.b === f.id && e.a === k))) ? 1 : .2; if (f?.t === "edge") return [E[f.id].a, E[f.id].b].includes(k) ? 1 : .2; return 1; }
const row = () => !!flow; // a chosen function stands in a row, in order; the rest step back
function targets() {
  const on = flow ? flowNodes() : [], gap = narrow() && !wide() ? 2.2 : 3.7, up = narrow() && !wide() ? 1.5 : .55;
  for (const k of ids) { const i = on.indexOf(k), [x, y, z] = spot(k); if (!flow) N[k].to.set(x, y, z); else if (i < 0) N[k].to.set(x * 1.5, y * 1.5, -9); else if (on.length <= 5) { const o = on.filter((x) => x !== "echo"), m = (o.length - 1) / 2, j = o.indexOf(k) - m; k === "echo" ? N[k].to.set(0, 2.6, 3) : N[k].to.set(j * gap * (o.length < 3 ? (narrow() ? 2.4 : 1.6) : 1), -up * (1 - Math.abs(j) / (m || 1)) - .6, 3); } // L-Echo above, the steps in an arc under it: its lines cross nothing
    else { const per = 4, r = Math.floor(i / per), c = r % 2 ? per - 1 - i % per : i % per, rows = Math.ceil(on.length / per); N[k].to.set((c - (per - 1) / 2) * 3.4, ((rows - 1) / 2 - r) * 3.1, 3); } } } // a long one winds down like a river

// ---- camera: the nearest distance at which every wanted node is inside the free part of the window
let move = null; const probe = new THREE.PerspectiveCamera(38, 1, .1, 200);
function free() { if (innerWidth <= 820 && innerHeight > 460 && sel?.t === "node") return { l: 34, r: innerWidth - 34, t: 124, b: innerHeight - 120 }; if (narrow() && wide()) return { l: 24, r: innerWidth - ($("#panel").hidden ? 24 : 324), t: 64, b: innerHeight - 76 }; if (narrow()) return { l: 34, r: innerWidth - 34, t: 124, b: $("#panel").hidden ? innerHeight - 120 : $("#panel").offsetTop - 12 };
  const open = !$("#panel").hidden, y = innerHeight < 720 ? 72 : 88; if (mid()) return { l: open ? 408 : 328, r: innerWidth - 48, t: y, b: innerHeight - y }; // the panel takes the place of the menu
  return { l: 344, r: innerWidth - (open ? 408 : 56), t: y, b: innerHeight - y }; }
function frame(keepDir) {
  const f = free(), W = innerWidth, H = innerHeight, want = flow ? flowNodes() : sel?.t === "node" ? ids.filter((k) => litNode(k) === 1) : sel?.t === "edge" ? [E[sel.id].a, E[sel.id].b] : ids;
  const c = want.reduce((s, k) => s.add(N[k].to), V(0,0,0)).multiplyScalar(1 / want.length), dir = keepDir ? cam.position.clone().sub(ctl.target).normalize() : (flow ? ROW : FRONT).clone();
  probe.aspect = W / H; probe.fov = cam.fov; let d = sel?.t === "edge" ? 15 : 7;
  for (; d < 95; d += .4) { probe.position.copy(c).addScaledVector(dir, d); probe.lookAt(c); probe.updateMatrixWorld(); probe.updateProjectionMatrix(); const u = H / 2 / Math.tan(probe.fov * Math.PI / 360);
    let x0 = 1e9, x1 = -1e9, y0 = 1e9, y1 = -1e9; for (const k of want) { const q = N[k].to.clone().applyMatrix4(probe.matrixWorldInverse), r = N[k].size * .6 * u / -q.z, x = q.x * u / -q.z, y = -q.y * u / -q.z; x0 = Math.min(x0, x - r - 14); x1 = Math.max(x1, x + r + 14); y0 = Math.min(y0, y - r); y1 = Math.max(y1, y + r + 28); }
    if (x1 - x0 <= f.r - f.l && y1 - y0 <= f.b - f.t) { move = { p: probe.position.clone(), c, ox: W / 2 - ((f.l + f.r) / 2 - (x0 + x1) / 2), oy: H / 2 - ((f.t + f.b) / 2 - (y0 + y1) / 2) }; break; } }
  if (!move) move = { p: c.clone().addScaledVector(dir, 95), c, ox: W / 2 - (f.l + f.r) / 2, oy: 0 };
  probe.position.copy(move.p); probe.lookAt(c); probe.updateMatrixWorld(); const u = H / 2 / Math.tan(probe.fov * Math.PI / 360), at = want.map((k) => { const q = N[k].to.clone().applyMatrix4(probe.matrixWorldInverse), z = u / -q.z; return { x: q.x * z, y: -q.y * z + N[k].size * .5 * z, w: N[k].w }; });
  ls = 1; for (const a of at) for (const b of at) if (a !== b && Math.abs(a.y - b.y) < 30) ls = Math.min(ls, (Math.abs(a.x - b.x) - 6) / ((a.w + b.w) / 2)); ls = Math.max(.6, ls); }
const view = { x: 0, y: 0 };
let ls = 1; // names shrink a little when the icons stand closer than the names are wide
function size() { R.setSize(innerWidth, innerHeight, false); cam.aspect = innerWidth / innerHeight; cam.updateProjectionMatrix(); for (const e of E) e.mat.resolution.set(innerWidth, innerHeight); targets(); frame(!flow); }

// ---- panel
const P = $("#panel"); const chip = (k) => `<img src="${icon(k)}" alt="${APPS[k].name}">`;
const shotOf = (k, i) => `shots/${k}-${i + 1}.jpg`;
// an app: its picture, the other pictures small, and two drop-downs of which one is open at a time, so the panel stays short
function about(k) { const a = APPS[k], L = E.filter((e) => e.a === k || e.b === k), drop = (name, n, body, open) => `<details name="about"${open ? " open" : ""}><summary>${t(name)}${n ? `<i>${n}</i>` : ""}</summary>${body}</details>`;
  return `<div class="hd"><img src="${icon(k)}" alt=""><h1>${a.name}</h1></div><p>${esc(t(a.line))}</p><button class="big" data-app="${k}" data-n="0" aria-label="${t("Enlarge")}"><img src="${shotOf(k, 0)}" alt="${esc(t(a.shots[0]))}"></button>`
    + `<div class="ths">${a.shots.map((x, i) => `<button data-shot="${i}"${i ? "" : ` class="on"`} aria-label="${esc(t(x))}"><img src="${shotOf(k, i)}" alt=""></button>`).join("")}</div>`
    + drop("What it does", 0, `<ul>${a.does.map((x) => `<li>${esc(t(x))}</li>`).join("")}</ul>`, innerHeight >= 780 && innerWidth > 820)
    + (L.length ? drop("With the other apps", L.length, L.map((e) => `<button class="wk" data-edge="${e.i}">${chip(e.a === k ? e.b : e.a)}<span>${esc(t(e.text))}</span></button>`).join("")) : "")
    + `<a class="go" href="${REPO}/tree/main/${a.name}#readme" target="_blank" rel="noopener">${t("Full guide")}</a>`; }
function showShot(i) { const b = P.querySelector(".big"), k = b.dataset.app, x = t(APPS[k].shots[i]); b.dataset.n = i; b.firstElementChild.src = shotOf(k, i); b.firstElementChild.alt = x; P.querySelectorAll(".ths button").forEach((e, j) => e.classList.toggle("on", j === i)); }
// the picture over the whole window; the arrow keys go on to the next one
const Z = $("#zoom");
function zoom(d = 0) { const b = P.querySelector(".big"), k = b.dataset.app, n = APPS[k].shots.length, i = (+b.dataset.n + d + n) % n; if (d) showShot(i); Z.innerHTML = `<button class="x" aria-label="${t("Close")}">×</button><button class="pv" aria-label="${t("Previous")}"></button><img src="${shotOf(k, i)}" alt=""><button class="nv" aria-label="${t("Next")}"></button><p>${esc(t(APPS[k].shots[i]))}</p>`; if (!Z.open) Z.showModal(); }
Z.onclick = (e) => { const c = e.target.className; if (c === "pv") zoom(-1); else if (c === "nv") zoom(1); else Z.close(); };
// first in line and alone: Esc closes the picture only, not the panel behind it
addEventListener("keydown", (e) => { if (!Z.open) return; e.stopImmediatePropagation(); if (e.key === "ArrowRight") zoom(1); if (e.key === "ArrowLeft") zoom(-1); }, true);
const pair = (e) => `${APPS[e.a].name} ${zh ? "到" : "to"} ${APPS[e.b].name}`;
function render() {
  for (const b of $("#flows").querySelectorAll("button")) b.classList.toggle("on", b.dataset.id === flow);
  let h = "", c = "#FCEE0A";
  if (flow) { const f = F(); h = `<h1>${t(f.name)}</h1><p>${esc(t(f.line))}</p><div class="${f.steps.length > 6 ? "long" : ""}">` + f.steps.map((s, i) => `<button class="st${i === step ? " on" : ""}" data-step="${i}">${chip(s[0])}<span><b>${i + 1}. ${APPS[s[0]].name}</b><small>${esc(t(s[1]))}</small>${i === step && helpAt(i) ? `<small class="he">${chip("echo")}${esc(t(helpAt(i).text))}</small>` : ""}</span></button>`).join("") + "</div>" + (step < f.steps.length - 1 ? `<button class="nx" data-step="${step + 1}">${t("Next step")}</button>` : ""); }
  else if (sel?.t === "node") { const a = APPS[sel.id]; c = a.c; h = about(sel.id); }
  else if (sel?.t === "edge") { const e = E[sel.id]; c = KINDS[e.kind].color; h = `<div class="pair">${chip(e.a)}<span class="ar"></span>${chip(e.b)}</div><h1>${pair(e)}</h1><p>${esc(t(e.text))}</p>` + E.filter((o) => o.key === e.key && o !== e).map((o) => `<button class="ot" data-edge="${o.i}" style="--c:${KINDS[o.kind].color}">${pair(o)}<small>${t(KINDS[o.kind].name)}</small></button>`).join(""); }
  P.hidden = !h; document.body.classList.toggle("open", !!h); document.body.classList.toggle("many", !!flow && F().steps.length > 6); P.style.setProperty("--c", c); P.innerHTML = h && `<button class="x" aria-label="${t("Close")}">×</button>` + h; const on = flow ? F().steps.map((s) => s[0]) : [];
  P.querySelector(".st.on")?.scrollIntoView({ block: "nearest" });
  for (const k of ids) { const b = N[k].lb.firstElementChild, i = on.indexOf(k); b.hidden = i < 0; b.textContent = i + 1; N[k].w = N[k].lb.offsetWidth; }
}
function go(o, keep) { flow = o.flow ?? null; step = o.step ?? 0; sel = o.sel ?? null; hov = null; render(); targets(); frame(keep); }
$("#flows").insertAdjacentHTML("beforeend", FLOWS.map((f, i) => (i === 1 ? "<h2 data-en>Day to day</h2>" : "") + `<button data-en data-id="${f.id}"${i ? "" : ` class="main"`}>${i ? f.name : "See the journey"}</button>`).join(""));
const go1 = $("#flows .main");
$("#flows").onclick = (e) => { const id = e.target.dataset.id; if (id) go({ flow: id === flow ? null : id }); };
$("#kinds").innerHTML = Object.entries(KINDS).map(([k, v]) => `<button data-k="${k}" aria-pressed="true" style="--c:${v.color}"><i></i><span data-en>${v.name}</span></button>`).join("");
$("#kinds").onclick = (e) => { const b = e.target.closest("button"); if (!b) return; const k = b.dataset.k; off.has(k) ? off.delete(k) : off.add(k); b.setAttribute("aria-pressed", !off.has(k)); };
P.onclick = (e) => { if (e.target.closest(".x")) return go({}); const th = e.target.closest("[data-shot]"); if (th) return showShot(+th.dataset.shot); if (e.target.closest(".big")) return zoom(); const sm = e.target.closest("summary"); if (sm) setTimeout(() => { if (sm.parentNode.open) P.scrollTop += sm.getBoundingClientRect().top - P.getBoundingClientRect().top - 12; }); const o = e.target.closest("[data-edge]"); if (o) return go({ sel: { t: "edge", id: +o.dataset.edge } }, true); const s = e.target.closest("[data-step]"); if (s) { step = +s.dataset.step; render(); } };
addEventListener("keydown", (e) => { if (e.key === "Escape") go({}); if (flow && e.key === "ArrowRight" && step < F().steps.length - 1) { step++; render(); } if (flow && e.key === "ArrowLeft" && step) { step--; render(); } });
for (const e of document.querySelectorAll("[data-en]")) e.dataset.en = e.textContent;
function words() { document.documentElement.lang = zh ? "zh-Hant" : "en"; for (const e of document.querySelectorAll("[data-en]")) e.textContent = t(e.dataset.en); for (const s of $("#lang").children) s.classList.toggle("on", (s.lang !== "en") === zh); }
$("#lang").onclick = () => { zh = !zh; try { localStorage.lang = zh ? "zh" : "en"; } catch {} words(); render(); };
words();
$(".word").innerHTML = word("LOREFORGE", 20);

// ---- pointing: nearest icon, else nearest line within reach, measured on the screen
function pick(x, y, reach) { let best = null, z = 1e9; for (const k of ids) { const s = N[k].s; if (litNode(k) < .15) continue; if (Math.abs(x - s.x) < s.r && Math.abs(y - s.y) < s.r + 0 || (Math.abs(x - s.x) < 50 && y > s.y && y < s.y + s.r + 26)) if (s.z < z) { z = s.z; best = { t: "node", id: k }; } } if (best) return best;
  let d = reach; for (const e of E) { if (e.kind === "next") continue; if (litEdge(e) < .1 && !(sel && !flow && !off.has(e.kind))) continue; for (let i = 2; i < SEG - 2; i++) { const p = e.scr[i], q = e.scr[i + 1]; if (!p || !q) continue; const vx = q.x - p.x, vy = q.y - p.y, t = Math.max(0, Math.min(1, ((x - p.x) * vx + (y - p.y) * vy) / (vx * vx + vy * vy || 1))), r = Math.hypot(x - p.x - vx * t, y - p.y - vy * t); if (r < d) { d = r; best = { t: "edge", id: e.i }; } } } return best; }
let down = null, touched = false;
cv.addEventListener("pointerdown", (e) => { down = [e.clientX, e.clientY]; touched = true; });
cv.addEventListener("pointermove", (e) => { if (down && Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 5) { move = null; return; } if (e.pointerType === "mouse" && !down) { hov = pick(e.clientX, e.clientY, 9); cv.classList.toggle("hit", !!hov); } });
cv.addEventListener("pointerup", (e) => { const d = down; down = null; if (!d || Math.hypot(e.clientX - d[0], e.clientY - d[1]) > 5) return; const h = pick(e.clientX, e.clientY, e.pointerType === "mouse" ? 9 : 18); if (!h && !sel && !flow) return; go(h ? { sel: h } : {}, true); });
cv.addEventListener("wheel", () => { move = null; touched = true; }, { passive: true });

// ---- each frame
const A = V(0,0,0), B = V(0,0,0), M = V(0,0,0), D = V(0,0,0), S = V(0,0,0), UP = V(0,1,0), BACK = V(0,0,1), q = V(0,0,0); let last = performance.now();
function tick(now) {
  const dt = Math.max(0, Math.min(.05, (now - last) / 1000)); last = now; const ez = still || SNAP ? 1 : 1 - Math.exp(-dt * 5);
  if (move) { cam.position.lerp(move.p, ez); ctl.target.lerp(move.c, ez); view.x += (move.ox - view.x) * ez; view.y += (move.oy - view.y) * ez; if (cam.position.distanceTo(move.p) < .01 && Math.abs(view.x - move.ox) < .3 && Math.abs(view.y - move.oy) < .3) move = null; }
  else if (!touched && !sel && !flow && !still) { const t = now / 1000, turn = Math.cos(t * .35) * .05 * dt; cam.position.sub(ctl.target).applyAxisAngle(UP, turn).add(ctl.target); } // sways, so the names stay readable
  cam.setViewOffset(innerWidth, innerHeight, view.x, view.y, innerWidth, innerHeight); ctl.update(); cam.updateMatrixWorld();
  const u = innerHeight / 2 / Math.tan(cam.fov * Math.PI / 360);
  for (const k of ids) { const n = N[k]; n.p.lerp(n.to, ez); n.a += (litNode(k) - n.a) * (SNAP ? 1 : ez * 1.6 > 1 ? 1 : ez * 1.6);
    n.tile.position.copy(n.p); n.tile.quaternion.copy(cam.quaternion); n.tile.material.opacity = n.a; n.halo.position.copy(n.p); n.halo.material.opacity = n.a * (sel?.id === k || hov?.id === k ? .85 : .42);
    q.copy(n.p).applyMatrix4(cam.matrixWorldInverse); const r = n.size * .5 * u / -q.z, px = devicePixelRatio; q.copy(n.p).project(cam); n.s = { x: (q.x + 1) / 2 * innerWidth, y: (1 - q.y) / 2 * innerHeight, r, z: q.z };
    n.lb.style.opacity = n.a < .15 ? 0 : n.a; n.lb.style.zIndex = Math.round((1 - q.z) * 1e5); n.lb.style.transform = `translate(${Math.round((n.s.x - n.w * ls / 2) * px) / px}px,${Math.round((n.s.y + r + 3) * px) / px}px) scale(${ls})`; }
  for (const e of E) { A.copy(N[e.a].p); B.copy(N[e.b].p); D.subVectors(B, A); const L = D.length(); M.addVectors(A, B).multiplyScalar(.5); const cnt = seen[e.key].length, k = (e.n - (cnt - 1) / 2);
    S.crossVectors(e.a < e.b ? D : D.clone().negate(), BACK).normalize();
    if (!row() && e.a !== "brain" && e.b !== "brain") M.multiplyScalar(narrow() ? 1.12 : 1.35);
    M.addScaledVector(S, k * 1.5);
    e.o += (litEdge(e) - e.o) * ez; const vis = e.o > .015; e.line.visible = vis; const arr = [];
    for (let i = 0; i <= SEG; i++) { const t = i / SEG, w = 1 - t, p = e.pts[i]; p.set(0,0,0).addScaledVector(A, w * w).addScaledVector(M, 2 * w * t).addScaledVector(B, t * t); arr.push(p.x, p.y, p.z); q.copy(p).project(cam); e.scr[i] = { x: (q.x + 1) / 2 * innerWidth, y: (1 - q.y) / 2 * innerHeight }; }
    if (vis) e.geo.setPositions(arr); const yel = calm() && route.includes(e); e.mat.color.set(yel ? YEL : hueOf(e.kind)); const hot = hov?.t === "edge" && hov.id === e.i; e.mat.opacity = Math.min(1, e.o + (hot ? .2 : 0)); e.mat.linewidth = hot || e.o > .97 ? 4.5 : e.o > .55 ? 3 : 1.8;
    for (const s of e.dots) { s.visible = e.o > .3 && !yel; if (!still) s.t = (s.t + dt * (e.o > .55 ? .32 : .14)) % 1; const x = s.t * SEG, i = Math.floor(x); s.position.lerpVectors(e.pts[i], e.pts[Math.min(SEG, i + 1)], x - i); s.scale.setScalar(e.o > .55 ? .42 : .24); s.material.opacity = Math.sin(s.t * Math.PI) * Math.min(1, e.o * 1.4); } }
  // one light walks the journey; a drawn line leads from the button to where it starts
  walker.visible = calm() && !still; if (walker.visible) { trip = (trip + dt * .55) % route.length; const e = route[Math.floor(trip)], t = trip % 1, x = t * SEG, i = Math.floor(x); walker.position.lerpVectors(e.pts[i], e.pts[Math.min(SEG, i + 1)], x - i); walker.material.opacity = Math.sin(t * Math.PI) ** .5; }
  const show = !narrow() && !flow && !sel; lead.style.opacity = show ? 1 : 0;
  if (show) { const b = go1.getBoundingClientRect(), e = N.echo.s, y = b.top + b.height / 2, x1 = e.x - e.r - 8, dy = e.y - y, x0 = b.right + 12, k = Math.max(x0 + 8, x1 - 24 - Math.abs(dy)); lead.firstElementChild.setAttribute("d", `M${x0} ${y}H${k}L${Math.min(x1 - 12, k + Math.abs(dy))} ${e.y}H${x1}`); }
  R.render(scene, cam); if (SNAP > 0) SNAP--; requestAnimationFrame(tick); }
let SNAP = 3; // the first frames jump to their place instead of flying in
targets(); for (const k of ids) N[k].p.copy(N[k].to); render(); size(); frame(); addEventListener("resize", size); requestAnimationFrame(tick);
window.__t = { N, E, get s() { return { flow, step, sel, hov }; }, go, snap() { SNAP = 6; } }; // for site/check.mjs
