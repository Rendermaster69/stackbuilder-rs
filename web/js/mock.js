// In-browser mock of the StackBuilder RS engine.
//
// Used when the Rust server is unreachable (or with ?mock=1). It is a small but *real* solver so the
// UI stays live: it designs the packaging chain, finds block / two-block / mixed-layer pallet
// patterns, fills a container floor and searches "small change, big win" suggestions.
// Its output follows crates/sb-core/src/model.rs exactly (camelCase, mm, kg, Option -> null).

import { dims, vol, placed, orientMask, AXES, layerRects } from './layout.js';

export const ENGINE = 'stackbuilder-rs mock (browser)';

export const DEFAULT_MARGINS = {
  productInBlister: 2, inInner: 2, inOuter: 3, innerWall: 1.5, outerWall: 4, heightWallLayers: 4,
  caseBulge: 0, containerDoorGap: 0, containerSideGap: 0, containerTopGap: 30, palletGap: 0,
};

export const PRESETS = {
  pallets: [
    { id: 'EUR', name: 'EUR 1200×800', length: 1200, width: 800, height: 144, weight: 25, maxLoad: 1500 },
    { id: 'EUR2', name: 'Blok 1200×1000', length: 1200, width: 1000, height: 144, weight: 33, maxLoad: 1500 },
    { id: 'EUR6', name: 'Halve 800×600', length: 800, width: 600, height: 144, weight: 9.5, maxLoad: 500 },
    { id: 'QUARTER', name: 'Kwart 600×400', length: 600, width: 400, height: 144, weight: 5, maxLoad: 250 },
    { id: 'US', name: 'US 48×40"', length: 1219, width: 1016, height: 150, weight: 22, maxLoad: 1360 },
  ],
  containers: [
    { id: '20GP', name: "20' standaard", length: 5898, width: 2352, height: 2393, doorWidth: 2340, doorHeight: 2280, maxPayload: 28200, tare: 2230 },
    { id: '40GP', name: "40' standaard", length: 12032, width: 2352, height: 2393, doorWidth: 2340, doorHeight: 2280, maxPayload: 26700, tare: 3750 },
    { id: '40HC', name: "40' high cube", length: 12032, width: 2352, height: 2698, doorWidth: 2340, doorHeight: 2585, maxPayload: 26500, tare: 3900 },
    { id: '45HC', name: "45' high cube", length: 13556, width: 2352, height: 2698, doorWidth: 2340, doorHeight: 2585, maxPayload: 27700, tare: 4800 },
    { id: 'MEGA', name: 'Mega trailer', length: 13600, width: 2480, height: 3000, doorWidth: 2480, doorHeight: 3000, maxPayload: 24000, tare: null },
  ],
  flutes: [
    { flute: 'f', name: 'F-golf', thickness: 0.8, ect: 3.0, grammage: 0.38 },
    { flute: 'e', name: 'E-golf', thickness: 1.5, ect: 4.2, grammage: 0.42 },
    { flute: 'b', name: 'B-golf', thickness: 3.0, ect: 5.2, grammage: 0.5 },
    { flute: 'c', name: 'C-golf', thickness: 4.0, ect: 6.0, grammage: 0.55 },
    { flute: 'a', name: 'A-golf', thickness: 5.0, ect: 6.5, grammage: 0.6 },
    { flute: 'eb', name: 'EB dubbelgolf', thickness: 4.5, ect: 8.5, grammage: 0.8 },
    { flute: 'bc', name: 'BC dubbelgolf', thickness: 7.0, ect: 11.0, grammage: 0.95 },
    { flute: 'carton', name: 'Vouwkarton', thickness: 0.6, ect: 2.2, grammage: 0.35 },
  ],
};

// Same as the built-in book of sb-core (profiles.rs). We never invent retailer requirements:
// "Action" stays empty with a TODO until the real requirements are known.
export const PROFILES = {
  uitleg: 'Vaste eisen per klant. Een waarde null betekent: nog niet ingevuld, dan geldt de standaard (EUR-pallet, max 1800 mm, max belasting pallet, geen overstek).',
  klanten: {
    Standaard: { pallet: 'EUR', maxHeight: 1800, maxWeight: null, overhang: [0, 0], uprightOnly: null, maxLayers: null, container: null, margins: null, notes: [] },
    Action: { pallet: null, maxHeight: null, maxWeight: null, overhang: null, uprightOnly: null, maxLayers: null, container: null, margins: null,
      notes: ['TODO: eisen van Action nog invullen (palletsoort, max hoogte incl. pallet, max gewicht, overstek, deze kant boven).'] },
  },
};

export const DEFAULT_SETTINGS = { margins: { ...DEFAULT_MARGINS }, units: 'mm', language: 'nl', theme: 'dark' };

const AUTO_OUTER = [2, 3, 4, 6, 8, 10, 12, 16, 18, 20, 24, 30, 32, 36, 40, 48, 60, 72, 96];
const AUTO_INNER = [2, 3, 4, 6, 8, 12];
const LEVEL_NL = { product: 'het product', blister: 'de blister', inner: 'de inner', outer: 'de omdoos' };
const DIM_NL = { length: 'lengte', width: 'breedte', height: 'hoogte' };
const DIM_EN = { length: 'length', width: 'width', height: 'height' };

const r1 = (x) => Math.round(x * 10) / 10;
const r2 = (x) => Math.round(x * 100) / 100;
const r3 = (x) => Math.round(x * 1000) / 1000;
const fl = (x) => Math.floor(x + 1e-9);

const isNum = (x) => typeof x === 'number' && Number.isFinite(x);
const num = (x, d = null) => (isNum(x) ? x : isNum(+x) && x !== '' && x !== null ? +x : d);

function readDims(o) {
  if (!o) return null;
  const l = num(o.length ?? o.l ?? o.L), w = num(o.width ?? o.w ?? o.W), h = num(o.height ?? o.h ?? o.H);
  return l > 0 && w > 0 && h > 0 ? dims(l, w, h) : null;
}

function resolvePallet(p) {
  if (p && typeof p === 'object') {
    return { id: p.id || 'custom', name: p.name || 'Eigen pallet', length: +p.length || +p.l, width: +p.width || +p.w, height: +p.height || +p.h || 144, weight: +p.weight || 25, maxLoad: p.maxLoad ?? null };
  }
  const key = String(p || 'EUR').toUpperCase();
  return { ...(PRESETS.pallets.find((x) => x.id.toUpperCase() === key) || PRESETS.pallets[0]) };
}

function resolveContainer(c) {
  if (!c) return null;
  if (typeof c === 'object') {
    return { id: c.id || 'custom', name: c.name || 'Eigen container', length: +c.length, width: +c.width, height: +c.height, doorWidth: c.doorWidth ?? null, doorHeight: c.doorHeight ?? null, maxPayload: c.maxPayload ?? c.maxLoad ?? null, tare: c.tare ?? null };
  }
  const key = String(c).toUpperCase().replace(/\s/g, '');
  if (!key || key === 'NONE' || key === 'GEEN') return null;
  const f = PRESETS.containers.find((x) => x.id.toUpperCase() === key);
  return f ? { ...f } : null;
}

function normPriority(p) {
  const norm = (k) => ({ lucht: 'air', air: 'air', minair: 'air', vulling: 'gaps', gaps: 'gaps', stabiliteit: 'stability', stability: 'stability', interlock: 'stability', eenvoudig: 'simple', simple: 'simple', laag: 'low', low: 'low', aantal: 'count', count: 'count', max: 'count', slim: 'smart', smart: 'smart', auto: 'smart', kosten: 'cost', cost: 'cost', karton: 'board', board: 'board' }[k.trim().toLowerCase()] || k.trim().toLowerCase());
  const m = {};
  if (typeof p === 'string') {
    const parts = p.split(',').filter((x) => x.trim());
    const n = Math.max(1, parts.length);
    parts.forEach((x, i) => { m[norm(x)] = (n - i) / n; });
  } else if (p && typeof p === 'object') {
    for (const [k, v] of Object.entries(p)) m[norm(k)] = +v;
  }
  return Object.keys(m).length ? m : { smart: 1 };
}

const flute = (f) => PRESETS.flutes.find((x) => x.flute === f) || PRESETS.flutes[3];

// ----------------------------------------------------------------------------------------------
// Case design
// ----------------------------------------------------------------------------------------------

function factorTriples(n) {
  const out = [];
  for (let nx = 1; nx <= n; nx++) {
    if (n % nx) continue;
    const m = n / nx;
    for (let ny = 1; ny <= m; ny++) {
      if (m % ny) continue;
      out.push([nx, ny, m / ny]);
    }
  }
  return out;
}

function childOrients(mask) {
  const out = [];
  for (const v of AXES) if (mask[AXES.indexOf(v)]) for (const s of [false, true]) out.push({ vertical: v, swapped: s });
  return out.length ? out : [{ vertical: 'height', swapped: false }];
}

/** RSC board area (m2) of a case with external dims d. */
const rscArea = (d) => ((2 * d.length + 2 * d.width + 35) * (d.height + d.width)) / 1e6;

/** All reasonable arrangements of n children in a designed case, best (least board) first. */
function arrangements(child, n, mask, clr, wall, hLayers, limit = 3) {
  const res = [];
  for (const o of childOrients(mask)) {
    const p = placed(child, o);
    for (const [nx, ny, nz] of factorTriples(n)) {
      let inner = dims(nx * p.length + clr, ny * p.width + clr, nz * p.height + clr);
      let grid = { nx, ny, nz, orient: { ...o }, childPlaced: { ...p } };
      if (inner.length < inner.width) {
        // keep the convention length >= width: turn the arrangement on the floor
        inner = dims(inner.width, inner.length, inner.height);
        grid = { nx: ny, ny: nx, nz, orient: { vertical: o.vertical, swapped: !o.swapped }, childPlaced: dims(p.width, p.length, p.height) };
      }
      const ext = dims(inner.length + 2 * wall, inner.width + 2 * wall, inner.height + hLayers * wall);
      if (ext.length > 800 || ext.height > 700) continue;
      const aspect = Math.max(ext.length / ext.width, ext.height / Math.min(ext.length, ext.width), ext.width / ext.height);
      const score = rscArea(ext) * (1 + Math.max(0, aspect - 2.5) * 0.25);
      res.push({ inner, ext, grid, score });
    }
  }
  res.sort((a, b) => a.score - b.score);
  const seen = new Set();
  return res.filter((r) => {
    const k = `${r.ext.length}|${r.ext.width}|${r.ext.height}`;
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  }).slice(0, limit);
}

/** Best grid of the child inside a fixed internal size (max count, or exactly `want`). */
function fitGrid(child, inner, mask, want) {
  let best = null;
  for (const o of childOrients(mask)) {
    const p = placed(child, o);
    const nx = fl(inner.length / p.length), ny = fl(inner.width / p.width), nz = fl(inner.height / p.height);
    let cnt = nx * ny * nz;
    if (cnt <= 0) continue;
    let g = { nx, ny, nz };
    if (want && cnt > want) {
      // shrink to exactly `want` if a sub-grid gives it
      let found = null;
      for (const [a, b, c] of factorTriples(want)) if (a <= nx && b <= ny && c <= nz) { found = { nx: a, ny: b, nz: c }; break; }
      if (!found) continue;
      g = found; cnt = want;
    }
    if (!best || cnt > best.count) best = { count: cnt, grid: { ...g, orient: { ...o }, childPlaced: { ...p } } };
  }
  return best;
}

function levelInfo(level, name, d, extra) {
  return {
    level, name, dims: { ...d }, innerDims: null, weight: 0, tare: 0, units: 1, child: null, childCount: 0, grid: null,
    fillPct: 100, emptySpacePct: 0, boardM2: null, flute: null, shape: 'box', designed: false, ...extra,
  };
}

/** Build one case level around `child`. Returns LevelInfo or null. */
function makeCase(kind, spec, child, count, arr, ctx) {
  const m = ctx.margins;
  const isOuter = kind === 'outer';
  const fl_ = spec.flute || (isOuter ? 'c' : 'carton');
  const wall = num(spec.wall) ?? (spec.flute ? flute(spec.flute).thickness : isOuter ? m.outerWall : m.innerWall);
  const fixed = readDims(spec.dims);
  let ext, inner, grid, n;
  if (fixed) {
    ext = fixed;
    inner = dims(ext.length - 2 * wall, ext.width - 2 * wall, ext.height - m.heightWallLayers * wall);
    const clr = isOuter ? m.inOuter : m.inInner;
    const usable = dims(inner.length - clr, inner.width - clr, inner.height - clr);
    const g = fitGrid(child.dims, usable, ctx.childMask(child), typeof count === 'number' ? count : null);
    if (!g) return null;
    grid = g.grid; n = g.count;
  } else {
    ext = arr.ext; inner = arr.inner; grid = arr.grid; n = count;
  }
  const board = rscArea(ext);
  const tare = num(spec.tare) ?? r2(board * flute(fl_).grammage);
  const units = n * child.units;
  const weight = n * child.weight + tare;
  const pv = vol(ctx.productDims) * units;
  return levelInfo(kind, spec.name || (isOuter ? 'Omdoos' : 'Inner'), ext, {
    innerDims: inner, weight: r2(weight), tare: r2(tare), units, child: child.level, childCount: n, grid,
    fillPct: r1((vol(child.dims) * n * 100) / vol(inner)), emptySpacePct: r1(100 - (pv * 100) / vol(ext)),
    boardM2: r2(board), flute: fl_, shape: 'box', designed: !fixed,
  });
}

// ----------------------------------------------------------------------------------------------
// Layer patterns
// ----------------------------------------------------------------------------------------------

function blockPlaces(a, b, L, W, rot, x0 = 0, y0 = 0) {
  const w = rot ? b : a, d = rot ? a : b;
  const nx = fl(L / w), ny = fl(W / d);
  const out = [];
  for (let i = 0; i < nx; i++) for (let j = 0; j < ny; j++) out.push({ x: x0 + i * w, y: y0 + j * d, rot });
  return out;
}

function spanOf(places, a, b) {
  let mx = 0, my = 0;
  for (const p of places) {
    mx = Math.max(mx, p.x + (p.rot ? b : a));
    my = Math.max(my, p.y + (p.rot ? a : b));
  }
  return [mx, my];
}

/** Candidate patterns for footprint a x b on an L x W area. Places relative to (0,0). */
function patternsFor(a, b, L, W, allowMixedOrientation) {
  const out = [];
  const add = (kind, places) => { if (places.length) out.push({ kind, places }); };
  add('block', blockPlaces(a, b, L, W, false));
  if (Math.abs(a - b) > 0.01) add('block', blockPlaces(a, b, L, W, true));
  if (allowMixedOrientation && Math.abs(a - b) > 0.01) {
    for (const first of [false, true]) {
      const w1 = first ? b : a;
      // split along x
      let best = null;
      for (let k = 1; k * w1 < L; k++) {
        const p1 = blockPlaces(a, b, k * w1, W, first);
        const p2 = blockPlaces(a, b, L - k * w1, W, !first, k * w1, 0);
        if (!p1.length || !p2.length) continue;
        const c = p1.length + p2.length;
        if (!best || c > best.c) best = { c, p1, p2 };
      }
      if (best) {
        // centre each block in y
        const [, s1] = spanOf(best.p1, a, b), [, s2] = spanOf(best.p2, a, b);
        const sy = Math.max(s1, s2);
        best.p1.forEach((p) => (p.y += (sy - s1) / 2));
        best.p2.forEach((p) => (p.y += (sy - s2) / 2));
        add('twoBlock', [...best.p1, ...best.p2]);
      }
      // split along y
      const d1 = first ? a : b;
      best = null;
      for (let k = 1; k * d1 < W; k++) {
        const p1 = blockPlaces(a, b, L, k * d1, first);
        const p2 = blockPlaces(a, b, L, W - k * d1, !first, 0, k * d1);
        if (!p1.length || !p2.length) continue;
        const c = p1.length + p2.length;
        if (!best || c > best.c) best = { c, p1, p2 };
      }
      if (best) {
        const [s1] = spanOf(best.p1, a, b), [s2] = spanOf(best.p2, a, b);
        const sx = Math.max(s1, s2);
        best.p1.forEach((p) => (p.x += (sx - s1) / 2));
        best.p2.forEach((p) => (p.x += (sx - s2) / 2));
        add('twoBlock', [...best.p1, ...best.p2]);
      }
    }
  }
  // dedupe by count + kind, keep the best few
  out.sort((x, y) => y.places.length - x.places.length);
  const seen = new Set();
  return out.filter((p) => {
    const k = p.kind + p.places.length;
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  }).slice(0, 3);
}

/** Turn raw places into a LayerPattern centred on the carrier. */
function toPattern(raw, orient, a, b, h, carrier) {
  const [sx, sy] = spanOf(raw.places, a, b);
  const ox = (carrier.length - sx) / 2, oy = (carrier.width - sy) / 2;
  const places = raw.places.map((p) => ({ x: r1(p.x + ox), y: r1(p.y + oy), rot: p.rot }));
  return {
    kind: raw.kind, orient: { ...orient }, a, b, height: h, places, count: places.length, span: [r1(sx), r1(sy)],
    areaPct: r1((places.length * a * b * 100) / (carrier.length * carrier.width)),
  };
}

function stabilityOf(patterns, stack) {
  if (stack.length < 2) return 100;
  let stable = 0, total = 0;
  let below = layerRects(patterns[stack[0].pattern], stack[0]);
  for (let k = 1; k < stack.length; k++) {
    const cur = layerRects(patterns[stack[k].pattern], stack[k]);
    for (const r of cur) {
      let n = 0;
      const area = r.w * r.d;
      for (const q of below) {
        const ox = Math.min(r.x + r.w, q.x + q.w) - Math.max(r.x, q.x);
        const oy = Math.min(r.y + r.d, q.y + q.d) - Math.max(r.y, q.y);
        if (ox > 0 && oy > 0 && ox * oy > 0.1 * area) n++;
      }
      if (n >= 2) stable++;
      total++;
    }
    below = cur;
  }
  return total ? r1((stable * 100) / total) : 100;
}

/**
 * Pallet options for a shipping unit. `unit` is the LevelInfo of the shipping level.
 * Returns PalletSolution[] (unranked).
 */
function palletOptions(unit, ctx, carrier, opts = {}) {
  const { maxHeight, maxWeight, maxLayers, maxCount, overhang, uprightOnly } = ctx;
  const c = ctx.constraints;
  const gap = num(c.caseGap, 0);
  const bulge = ctx.margins.caseBulge || 0;
  const ud = dims(unit.dims.length + bulge, unit.dims.width + bulge, unit.dims.height + bulge);
  const mask = uprightOnly ? [false, false, true] : ctx.unitMask;
  const L = carrier.length + 2 * (overhang[0] || 0), W = carrier.width + 2 * (overhang[1] || 0);
  const deck = carrier.height;
  const hAvail = maxHeight - deck;
  const wAvail = maxWeight ?? Infinity;
  const perOrient = [];
  for (const v of AXES) {
    if (!mask[AXES.indexOf(v)]) continue;
    const o = { vertical: v, swapped: false };
    const p = placed(ud, o);
    const a = p.length + gap, b = p.width + gap, h = p.height;
    if (h > hAvail) continue;
    for (const raw of patternsFor(a, b, L, W, c.allowMixedOrientation !== false)) {
      perOrient.push({ pat: toPattern(raw, o, a, b, h, carrier), h });
    }
  }
  const sols = [];
  const build = (layers) => {
    // layers: [{pi, n, flip}] groups bottom -> top
    const patterns = [];
    const pIndex = new Map();
    const stack = [];
    let z = 0, count = 0;
    for (const g of layers) {
      if (!pIndex.has(g.p)) { pIndex.set(g.p, patterns.length); patterns.push(g.p); }
      for (let i = 0; i < g.n; i++) {
        const interlock = g.p.kind === 'twoBlock' && i % 2 === 1;
        stack.push({ pattern: pIndex.get(g.p), z: r1(z), flipX: interlock, flipY: false });
        z += g.p.height;
        count += g.p.count;
      }
    }
    return { patterns, stack, z, count };
  };
  const limitFor = (p) => {
    let n = fl(hAvail / p.height), limit = 'height';
    const byW = fl(wAvail / (p.count * unit.weight));
    if (byW < n) { n = byW; limit = 'weight'; }
    if (maxLayers && maxLayers < n) { n = maxLayers; limit = 'maxLayers'; }
    if (maxCount) {
      const byC = fl(maxCount / p.count);
      if (byC < n) { n = byC; limit = 'maxCount'; }
    }
    return { n, limit };
  };
  for (const { pat } of perOrient) {
    const { n, limit } = limitFor(pat);
    if (n <= 0) continue;
    sols.push({ groups: [{ p: pat, n }], limit });
    if (opts.lite) continue;
    // mixed layers: top part in another orientation to use leftover height
    if (c.allowMixedLayers !== false) {
      for (const { pat: q } of perOrient) {
        if (q === pat || Math.abs(q.height - pat.height) < 0.5) continue;
        for (let n1 = n; n1 >= Math.max(1, n - 3); n1--) {
          const rest = hAvail - n1 * pat.height;
          let n2 = fl(rest / q.height);
          const wLeft = wAvail - n1 * pat.count * unit.weight;
          n2 = Math.min(n2, fl(wLeft / (q.count * unit.weight)));
          if (maxLayers) n2 = Math.min(n2, maxLayers - n1);
          if (n2 <= 0) continue;
          if (n1 * pat.count + n2 * q.count <= n * pat.count) continue;
          sols.push({ groups: [{ p: pat, n: n1 }, { p: q, n: n2 }], limit: 'height' });
        }
      }
    }
  }
  return sols.map((s) => {
    const { patterns, stack, z, count } = build(s.groups);
    let cnt = count;
    if (maxCount && cnt > maxCount) cnt = maxCount;
    const units = cnt * unit.units;
    const span = patterns.reduce((m, p) => [Math.max(m[0], p.span[0]), Math.max(m[1], p.span[1])], [0, 0]);
    const loadDims = dims(span[0], span[1], r1(z));
    const loadWeight = r1(cnt * unit.weight);
    const volEff = r1((units * vol(ctx.productDims) * 100) / (carrier.length * carrier.width * hAvail));
    const caseVol = cnt * vol(unit.dims);
    const types = new Set(stack.map((l) => `${l.pattern}|${l.flipX}|${l.flipY}`)).size;
    const mixedOrientation = patterns.some((p) => p.places.some((q) => q.rot) && p.places.some((q) => !q.rot));
    const stability = opts.lite ? 0 : stabilityOf(patterns, stack);
    const tiHi = s.groups.map((g) => `${g.p.count} x ${g.n}`).join(' + ');
    return {
      rank: 0, score: 0, count: cnt, units, tiHi, layers: stack.length, patterns, stack, pallet: { ...carrier },
      loadDims, totalHeight: r1(deck + z), loadWeight, totalWeight: r1(loadWeight + (carrier.weight || 0)),
      volumeEffPct: volEff, airPct: r1(100 - volEff), fillOfStackPct: r1((caseVol * 100) / Math.max(1, vol(loadDims))),
      areaEffPct: r1(Math.max(...patterns.map((p) => p.areaPct))), stabilityPct: stability, layerTypes: types,
      mixedOrientation, limit: s.limit, bct: null, tags: [],
    };
  });
}

function bctFor(sol, unit, ctx) {
  if (unit.level !== 'outer' && unit.level !== 'inner') return null;
  const f = flute(unit.flute || 'c');
  const p = placed(unit.dims, sol.patterns[0].orient);
  const Z = 2 * (p.length + p.width);
  const bctN = 5.87 * f.ect * Math.sqrt(f.thickness * Z);
  const bctKg = bctN / 9.81;
  const perLayer = sol.patterns[0].count;
  const load = ((sol.count - perLayer) / perLayer) * unit.weight;
  const sf = r1(3 * (sol.stabilityPct > 50 ? 1.15 : 1) * (unit.flute === 'carton' ? 1.3 : 1));
  return { bctKg: r1(bctKg), loadKg: r1(load), safetyFactor: sf, ok: bctKg / sf >= load };
}

function tagsFor(s, ctx) {
  const t = [];
  if (s.patterns.length === 1 && s.layerTypes === 1) t.push('Eén patroon');
  if (s.stabilityPct >= 50) t.push('In verband');
  else if (s.layers > 1) t.push('Kolommen');
  if (s.patterns.length > 1) t.push('Gemengde lagen');
  if (s.mixedOrientation) t.push('Gemengd gedraaid');
  if (s.patterns[0].orient.vertical !== 'height') t.push('Op zijkant');
  if (s.limit === 'weight') t.push('Gewichtslimiet');
  if (ctx.overhang[0] > 0 || ctx.overhang[1] > 0) t.push('Overhang');
  if (s.bct) t.push(s.bct.ok ? 'BCT ok' : 'BCT krap');
  return t;
}

function rankOptions(sols, priority) {
  if (!sols.length) return [];
  const maxC = Math.max(...sols.map((s) => s.count));
  const wsum = Object.values(priority).reduce((a, b) => a + b, 0) || 1;
  for (const s of sols) {
    const m = {
      count: s.count / maxC,
      smart: s.count / maxC - 0.012 * (s.layerTypes - 1) - (s.patterns[0].orient.vertical !== 'height' ? 0.004 : 0) - (s.mixedOrientation ? 0.006 : 0) + 0.004 * (s.stabilityPct / 100) - (s.patterns.length > 1 ? 0.01 : 0),
      air: 1 - s.airPct / 100,
      gaps: s.fillOfStackPct / 100,
      stability: s.stabilityPct / 100 + 0.1 * (s.count / maxC),
      simple: 1 / s.layerTypes + 0.1 * (s.count / maxC),
      low: 1 - s.totalHeight / 3000 + 0.2 * (s.count / maxC),
      cost: s.count / maxC,
      board: s.count / maxC,
    };
    let sc = 0;
    for (const [k, w] of Object.entries(priority)) sc += w * (m[k] ?? m.smart);
    s.score = Math.round((sc / wsum) * 10000) / 10000;
  }
  sols.sort((a, b) => b.score - a.score || b.count - a.count);
  const seen = new Set();
  const out = sols.filter((s) => {
    const k = `${s.count}|${s.tiHi}|${s.layerTypes}`;
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
  out.forEach((s, i) => (s.rank = i + 1));
  return out;
}

function containerLoad(best, unit, ctx, cont, lite) {
  const m = ctx.margins;
  const L = cont.length - m.containerDoorGap, W = cont.width - m.containerSideGap;
  const fa = Math.max(best.pallet.length, best.loadDims.length) + m.palletGap;
  const fb = Math.max(best.pallet.width, best.loadDims.width) + m.palletGap;
  const cands = patternsFor(fa, fb, L, W, true);
  if (!cands.length) return null;
  const raw = cands[0];
  const [sx, sy] = spanOf(raw.places, fa, fb);
  const oy = (cont.width - sy) / 2;
  const places = raw.places.map((p) => ({ x: r1(p.x + m.palletGap / 2), y: r1(p.y + oy), rot: p.rot }));
  const floor = {
    kind: raw.kind, orient: { vertical: 'height', swapped: false }, a: fa, b: fb, height: best.totalHeight, places,
    count: places.length, span: [r1(sx), r1(sy)], areaPct: r1((places.length * fa * fb * 100) / (cont.length * cont.width)),
  };
  let tiers = ctx.constraints.palletsStackable ? Math.max(1, fl((cont.height - m.containerTopGap) / best.totalHeight)) : 1;
  let count = places.length * tiers, limit = 'floor';
  if (cont.maxPayload && count * best.totalWeight > cont.maxPayload) {
    count = fl(cont.maxPayload / best.totalWeight);
    limit = 'weight';
  }
  const units = count * best.units;
  const viaPallets = {
    kind: 'pallets', count, units, floor, tiers, stack: null, weight: r1(count * best.totalWeight),
    volumeEffPct: r1((units * vol(ctx.productDims) * 100) / vol(cont)), limit,
  };
  let loose = null;
  if (!lite) {
    const floorCarrier = { id: 'floor', name: 'Containervloer', length: L, width: W, height: 0, weight: 0, maxLoad: cont.maxPayload };
    const lctx = { ...ctx, maxHeight: cont.height - m.containerTopGap, maxWeight: cont.maxPayload ?? null, maxLayers: null, maxCount: null, overhang: [0, 0], constraints: { ...ctx.constraints, allowMixedLayers: false } };
    const ls = rankOptions(palletOptions(unit, lctx, floorCarrier, { lite: true }), { count: 1 })[0];
    if (ls) {
      loose = {
        kind: 'cases', count: ls.count, units: ls.units, floor: ls.patterns[0], tiers: ls.layers, stack: ls,
        weight: ls.loadWeight, volumeEffPct: r1((ls.units * vol(ctx.productDims) * 100) / vol(cont)), limit: ls.limit,
      };
    }
  }
  return { container: { ...cont }, viaPallets, loose };
}

// ----------------------------------------------------------------------------------------------
// Chain design + evaluation
// ----------------------------------------------------------------------------------------------

function buildCtx(req, book) {
  const cust = req.customer && book?.klanten ? book.klanten[req.customer] || null : null;
  const c = { allowMixedLayers: true, allowMixedOrientation: true, palletsStackable: false, caseGap: 0, ...(req.constraints || {}) };
  const margins = { ...DEFAULT_MARGINS, ...(cust?.margins || {}), ...(req.margins || {}) };
  const pallet = resolvePallet(req.pallet ?? cust?.pallet ?? 'EUR');
  const container = resolveContainer(req.container !== undefined ? req.container : cust?.container);
  const ovIn = c.overhang ?? cust?.overhang ?? [0, 0];
  const overhang = Array.isArray(ovIn) ? [+ovIn[0] || 0, +ovIn[1] || 0] : [+ovIn || 0, +ovIn || 0];
  const uprightOnly = c.uprightOnly ?? cust?.uprightOnly ?? false;
  return {
    cust, customerName: cust ? req.customer : null, constraints: c, margins, pallet, container, overhang, uprightOnly: !!uprightOnly,
    maxHeight: num(c.maxHeight) ?? cust?.maxHeight ?? 1800,
    maxWeight: num(c.maxWeight) ?? cust?.maxWeight ?? pallet.maxLoad ?? null,
    maxLayers: num(c.maxLayers) ?? cust?.maxLayers ?? null,
    maxCount: num(c.maxCount) ?? null,
    priority: normPriority(req.priority),
    productMask: orientMask(req.product?.orientations),
    productDims: null,
    unitMask: [true, true, true],
    childMask: null,
  };
}

/** Design the chain. `fix` (optional) pins counts/arrangements: { blister, inner, outer } -> {n, arr}. */
function designChain(req, ctx, over = {}) {
  const P = req.product || {};
  const pd = over.product || readDims(P);
  ctx.productDims = pd;
  const msgs = [];
  let weight = num(P.weight);
  if (!(weight > 0)) {
    weight = r2((vol(pd) / 1e6) * 0.15);
    msgs.push({ level: 'warning', code: 'weightEstimated', text: `Gewicht geschat op ${weight} kg (0,15 kg/dm³). Vul het echte gewicht in voor juiste pallet- en BCT-berekening.` });
  }
  // the product lies in the blister with its own axes along the blister's, so (like sb-core) the
  // blister may be placed the ways the product may; cases stand upright
  ctx.childMask = (child) => (child.level === 'product' || child.level === 'blister' ? ctx.productMask : [false, false, true]);
  const chain = [levelInfo('product', P.name || 'Product', pd, { weight, shape: P.shape || 'box', fillPct: 100, emptySpacePct: 0 })];
  const m = ctx.margins;
  // blister: same convention as sb-core (chain.rs) — a flat card with the products side by side
  // along the width, the hang-tab header added to the length and the card thickness to the height.
  if (req.blister && req.blister.enabled !== false) {
    const B = req.blister;
    const units = Math.max(1, num(B.units, 1));
    const fixed = over.blister || readDims(B.dims);
    const card = num(B.cardThickness, 1);
    const header = B.hangTab ? num(B.headerHeight, 30) : 0;
    const clr = m.productInBlister;
    const d = fixed || dims(r1(pd.length + clr + header), r1(units * pd.width + clr), r1(pd.height + clr + card));
    const grid = fixed ? null : { nx: 1, ny: units, nz: 1, orient: { vertical: 'height', swapped: false }, childPlaced: { ...pd } };
    // card (~350 g/m2) + PET bubble, ~0.6 kg per m2 of card face
    const tare = num(B.tare) ?? r3((d.length * d.width) / 1e6 * 0.6);
    chain.push(levelInfo('blister', 'Blister', d, {
      weight: r3(units * weight + tare), tare, units, child: 'product', childCount: units, grid,
      fillPct: r1((vol(pd) * units * 100) / vol(d)), emptySpacePct: r1(100 - (vol(pd) * units * 100) / vol(d)),
      shape: B.shape || 'blisterCard', designed: !fixed,
    }));
  }
  const evalCase = (kind, spec, child, fix) => {
    const clr = kind === 'outer' ? m.inOuter : m.inInner;
    const wall = num(spec.wall) ?? (spec.flute ? flute(spec.flute).thickness : kind === 'outer' ? m.outerWall : m.innerWall);
    if (fix) {
      if (readDims(spec.dims) && !over[kind + 'Dims']) return makeCase(kind, spec, child, fix.n, null, ctx);
      const arr = recomputeArr(child, fix.arr.grid, clr, wall, m.heightWallLayers, over[kind + 'Dims']);
      return makeCase(kind, { ...spec, dims: null }, child, fix.n, arr, ctx);
    }
    return null;
  };
  // inner
  let innerChoice = null;
  if (req.inner && req.inner.enabled !== false) {
    const spec = req.inner;
    const child = chain[chain.length - 1];
    let lvl = evalCase('inner', spec, child, over.fix?.inner);
    if (!lvl) {
      const counts = countList(spec.count, AUTO_INNER);
      const clr = m.inInner;
      const wall = num(spec.wall) ?? (spec.flute ? flute(spec.flute).thickness : m.innerWall);
      if (readDims(spec.dims)) lvl = makeCase('inner', spec, child, typeof spec.count === 'number' ? spec.count : null, null, ctx);
      else {
        const isAuto = !Array.isArray(spec.count) && typeof spec.count !== 'number' && typeof spec.count !== 'object';
        let pick = null;
        for (const n of counts) {
          const arr = arrangements(child.dims, n, ctx.childMask(child), clr, wall, m.heightWallLayers, 1)[0];
          if (!arr) continue;
          const w = n * child.weight;
          if (isAuto && (vol(arr.ext) > 4.5e6 || w > 3.5) && pick) break;
          pick = { n, arr };
          if (!isAuto) break;
        }
        if (pick) { lvl = makeCase('inner', spec, child, pick.n, pick.arr, ctx); innerChoice = pick; }
      }
    }
    if (lvl) chain.push(lvl);
  }
  return { chain, msgs, innerChoice };
}

function recomputeArr(child, grid, clr, wall, hLayers, fixedExt) {
  const p = placed(child.dims, grid.orient);
  const inner = dims(grid.nx * p.length + clr, grid.ny * p.width + clr, grid.nz * p.height + clr);
  const ext = fixedExt || dims(inner.length + 2 * wall, inner.width + 2 * wall, inner.height + hLayers * wall);
  return { inner, ext, grid: { ...grid, childPlaced: p } };
}

function countList(spec, auto) {
  if (typeof spec === 'number') return [spec];
  if (Array.isArray(spec)) return spec.filter((x) => x > 0);
  if (spec && typeof spec === 'object' && spec.min) {
    const out = [];
    for (let n = spec.min; n <= Math.min(spec.max, spec.min + 200); n++) out.push(n);
    return out;
  }
  return auto;
}

/** Evaluate one complete chain: pallets + container + totals. */
function evaluate(chain, req, ctx, lite) {
  const unit = chain[chain.length - 1];
  ctx.unitMask = unit.level === 'product' ? ctx.productMask : unit.level === 'blister' ? (ctx.uprightOnly ? [false, false, true] : ctx.productMask) : (ctx.uprightOnly ? [false, false, true] : [true, true, true]);
  if (unit.level === 'outer' || unit.level === 'inner') ctx.unitMask = ctx.uprightOnly ? [false, false, true] : [true, true, true];
  let sols = rankOptions(palletOptions(unit, ctx, ctx.pallet, { lite }), ctx.priority);
  for (const s of sols) {
    s.bct = lite ? null : bctFor(s, unit, ctx);
    s.tags = lite ? [] : tagsFor(s, ctx);
  }
  const best = sols[0] || null;
  const cont = best && ctx.container ? containerLoad(best, unit, ctx, ctx.container, lite) : null;
  const pv = vol(ctx.productDims);
  const totals = {
    unitsPerCase: unit.units, casesPerPallet: best ? best.count : 0, unitsPerPallet: best ? best.units : 0,
    palletsPerContainer: cont ? cont.viaPallets.count : null,
    unitsPerContainerPallets: cont ? cont.viaPallets.units : null,
    unitsPerContainerLoose: cont && cont.loose ? cont.loose.units : null,
    palletsNeeded: null, containersNeeded: null, airShippedPct: 0,
    freightPerUnit: null, boardM2PerUnit: null, co2GPerUnit: null,
  };
  if (best) {
    totals.airShippedPct = cont ? r1(100 - (cont.viaPallets.units * pv * 100) / vol(ctx.container)) : best.airPct;
    const q = num(req.quantity);
    if (q > 0) {
      totals.palletsNeeded = Math.ceil(q / best.units);
      if (cont && cont.viaPallets.count) totals.containersNeeded = Math.ceil(totals.palletsNeeded / cont.viaPallets.count);
    }
    const board = chain.reduce((s, l) => s + (l.boardM2 ? l.boardM2 / l.units : 0), 0);
    totals.boardM2PerUnit = board ? Math.round(board * 10000) / 10000 : null;
    if (cont && cont.viaPallets.units) {
      const freight = num(req.costs?.containerFreight);
      if (freight) totals.freightPerUnit = Math.round((freight / cont.viaPallets.units) * 1000) / 1000;
      const co2 = num(req.costs?.co2PerContainer) ?? 2400;
      totals.co2GPerUnit = r1((co2 * 1000) / cont.viaPallets.units);
    }
  }
  return { sols, best, cont, totals };
}

function metricOf(ev) {
  return ev.cont ? ev.cont.viaPallets.units : ev.best ? ev.best.units : 0;
}

// ----------------------------------------------------------------------------------------------
// Public: solve
// ----------------------------------------------------------------------------------------------

export function solve(req, book = PROFILES) {
  const t0 = performance.now();
  const resp = (extra) => ({
    ok: true, engine: ENGINE, chain: [], pallets: [], container: null, totals: emptyTotals(), alternatives: [], suggestions: [],
    messages: [], resolved: null, elapsedMs: 0, extra: req?.extra || {}, ...extra,
  });
  const pd = readDims(req?.product);
  if (!pd) {
    return resp({ ok: false, messages: [{ level: 'error', code: 'productDims', text: 'Vul lengte, breedte en hoogte van het product in.' }], resolved: resolvedOf(buildCtx(req || {}, book)), elapsedMs: r2(performance.now() - t0) });
  }
  const ctx = buildCtx(req, book);
  const { chain: base, msgs } = designChain(req, ctx);
  const messages = [...msgs];
  if (ctx.cust?.notes?.length) messages.push({ level: 'info', code: 'customer', text: `${req.customer}: ${ctx.cust.notes.join(' · ')}` });

  // outer case: try counts, keep the best
  let chain = base, ev, outerSpec = null, outerFix = null;
  const alternatives = [];
  if (req.outer && req.outer.enabled !== false) {
    outerSpec = req.outer;
    const child = base[base.length - 1];
    const fixedDims = readDims(outerSpec.dims);
    const cands = [];
    if (fixedDims) {
      const lvl = makeCase('outer', outerSpec, child, typeof outerSpec.count === 'number' ? outerSpec.count : null, null, ctx);
      if (lvl) cands.push({ lvl, n: lvl.childCount, arr: null });
      else messages.push({ level: 'error', code: 'outerTooSmall', text: 'De vaste omdoosmaat is te klein voor de inhoud.' });
    } else {
      const counts = countList(outerSpec.count, AUTO_OUTER);
      const isAuto = counts === AUTO_OUTER;
      const wall = num(outerSpec.wall) ?? (outerSpec.flute ? flute(outerSpec.flute).thickness : ctx.margins.outerWall);
      for (const n of counts) {
        const w = n * child.weight;
        if (isAuto && (w > 16 || n * child.units > 600)) continue;
        for (const arr of arrangements(child.dims, n, ctx.childMask(child), ctx.margins.inOuter, wall, ctx.margins.heightWallLayers, isAuto ? 2 : 3)) {
          if (isAuto && Math.max(arr.ext.length, arr.ext.width, arr.ext.height) > 650) continue;
          const lvl = makeCase('outer', outerSpec, child, n, arr, ctx);
          if (lvl) cands.push({ lvl, n, arr });
        }
      }
    }
    let bestC = null;
    const scored = [];
    for (const c of cands) {
      const ch = [...base, c.lvl];
      const e = evaluate(ch, req, ctx, true);
      if (!e.best) continue;
      // smart: more units per pallet / container, small penalty for board use
      const s = metricOf(e) * (1 - 0.15 * ((c.lvl.boardM2 || 0) / c.lvl.units));
      scored.push({ c, ch, e, s });
      if (!bestC || s > bestC.s) bestC = { c, ch, e, s };
    }
    scored.sort((a, b) => b.s - a.s);
    if (bestC) {
      chain = bestC.ch;
      outerFix = { n: bestC.c.n, arr: bestC.c.arr };
      const seenN = new Set([bestC.c.n]);
      for (const s of scored) {
        if (seenN.has(s.c.n) || alternatives.length >= 4) continue;
        seenN.add(s.c.n);
        const l = s.c.lvl;
        alternatives.push({
          chain: s.ch, totals: s.e.totals, score: Math.round((s.s / bestC.s) * 1000) / 1000,
          summary: `${l.units}/omdoos · ${l.dims.length}×${l.dims.width}×${l.dims.height} mm · ${s.e.best.tiHi} · ${s.e.totals.unitsPerPallet}/pallet${s.e.totals.unitsPerContainerPallets ? ` · ${s.e.totals.unitsPerContainerPallets}/container` : ''}`,
        });
      }
    } else if (!fixedDims) {
      messages.push({ level: 'error', code: 'noOuter', text: 'Geen passende omdoos gevonden binnen 650 mm / 16 kg. Geef een vast aantal of vaste maat op.' });
    }
  }
  ev = evaluate(chain, req, ctx, false);
  const top = Math.max(1, Math.min(num(req.top, 5), 8));
  const pallets = ev.sols.slice(0, top);
  if (!pallets.length) messages.push({ level: 'error', code: 'noPallet', text: 'Past niet op de pallet binnen de maximale hoogte/gewicht.' });
  for (const s of pallets) if (s.bct && !s.bct.ok && s.rank === 1) messages.push({ level: 'warning', code: 'bctLow', text: `Stapeldruk: onderste doos krijgt ${s.bct.loadKg} kg, BCT ${s.bct.bctKg} kgf / veiligheid ${s.bct.safetyFactor}. Overweeg dubbelgolf of minder lagen.` });
  if (ev.cont?.viaPallets?.limit === 'weight') messages.push({ level: 'warning', code: 'containerWeight', text: 'Container zit op het maximale laadgewicht.' });
  if (ev.best && ev.best.limit === 'weight') messages.push({ level: 'info', code: 'palletWeight', text: 'Pallet wordt begrensd door het maximale gewicht.' });

  // suggestions
  let suggestions = [];
  const sug = { enabled: true, levels: [], tolerance: [10, 10, 10], step: 0, direction: 'both', maxSuggestions: 4, minVolumeRatio: null, ...(req.suggest || {}) };
  if (sug.enabled && ev.best) {
    suggestions = findSuggestions(req, ctx, chain, ev, outerFix, outerSpec, sug);
  }
  messages.push({ level: 'info', code: 'demo', text: 'Demo-rekenmodel in de browser: indicatieve resultaten. De Rust-engine geeft de definitieve berekening.' });
  return resp({
    ok: pallets.length > 0, chain, pallets, container: ev.cont, totals: ev.totals, alternatives, suggestions, messages,
    resolved: resolvedOf(ctx), elapsedMs: r2(performance.now() - t0),
  });
}

function emptyTotals() {
  return { unitsPerCase: 0, casesPerPallet: 0, unitsPerPallet: 0, palletsPerContainer: null, unitsPerContainerPallets: null, unitsPerContainerLoose: null, palletsNeeded: null, containersNeeded: null, airShippedPct: 0, freightPerUnit: null, boardM2PerUnit: null, co2GPerUnit: null };
}

function resolvedOf(ctx) {
  return {
    pallet: ctx.pallet, container: ctx.container, maxHeight: ctx.maxHeight, maxWeight: ctx.maxWeight ?? null,
    overhang: ctx.overhang, uprightOnly: ctx.uprightOnly, customer: ctx.customerName ?? null,
    margins: ctx.margins, priority: ctx.priority,
  };
}

function findSuggestions(req, ctx, chain, ev, outerFix, outerSpec, sug) {
  const levels = sug.levels?.length ? sug.levels : ['product', ...(chain.some((l) => l.level === 'blister') ? ['blister'] : [])];
  const before = metricOf(ev);
  const metric = ev.cont ? 'unitsPerContainer' : 'unitsPerPallet';
  const tol = sug.tolerance || [10, 10, 10];
  const found = [];
  const innerLvl = chain.find((l) => l.level === 'inner');
  const fix = {
    inner: innerLvl && innerLvl.designed ? { n: innerLvl.childCount, arr: { grid: innerLvl.grid } } : null,
    outer: outerFix && outerFix.arr ? outerFix : null,
  };
  for (const level of levels) {
    const cur = chain.find((l) => l.level === level);
    if (!cur) continue;
    for (let ax = 0; ax < 3; ax++) {
      const key = AXES[ax];
      const deltas = [];
      for (let d = 1; d <= tol[ax]; d++) {
        if (sug.direction !== 'grow') deltas.push(-d);
        if (sug.direction !== 'shrink') deltas.push(d);
      }
      let bestHere = null;
      for (const dlt of deltas) {
        const nd = { ...cur.dims, [key]: cur.dims[key] + dlt };
        if (nd[key] <= 5) continue;
        if (sug.minVolumeRatio && vol(nd) / vol(cur.dims) < sug.minVolumeRatio) continue;
        const sub = { ...req };
        const over = { fix };
        if (level === 'product') over.product = nd;
        if (level === 'blister') over.blister = nd;
        const d2 = designChain(sub, { ...ctx }, { ...over, fix: { inner: fix.inner } });
        let ch = d2.chain;
        if (level === 'blister') {
          // blister is the changed level: rebuild inner around the new blister
          const b = ch.findIndex((l) => l.level === 'blister');
          if (b >= 0) ch[b] = { ...ch[b], dims: nd };
        }
        if (outerSpec && outerSpec.enabled !== false) {
          const child = ch[ch.length - 1];
          let lvl = null;
          if (fix.outer) {
            const wall = num(outerSpec.wall) ?? (outerSpec.flute ? flute(outerSpec.flute).thickness : ctx.margins.outerWall);
            const arr = recomputeArr(child, fix.outer.arr.grid, ctx.margins.inOuter, wall, ctx.margins.heightWallLayers, null);
            lvl = makeCase('outer', { ...outerSpec, dims: null }, child, fix.outer.n, arr, ctx);
          } else lvl = makeCase('outer', outerSpec, child, typeof outerSpec.count === 'number' ? outerSpec.count : null, null, ctx);
          if (!lvl) continue;
          ch = [...ch, lvl];
        }
        const e = evaluate(ch, req, { ...ctx, productDims: level === 'product' ? nd : ctx.productDims }, true);
        const after = metricOf(e);
        if (after <= before) continue;
        const gain = ((after - before) * 100) / before;
        const cand = { dlt, nd, e, after, gain, ch };
        if (!bestHere || gain > bestHere.gain + 0.01 || (Math.abs(gain - bestHere.gain) < 0.01 && Math.abs(dlt) < Math.abs(bestHere.dlt))) bestHere = cand;
      }
      if (!bestHere) continue;
      const { dlt, nd, e, after, gain, ch } = bestHere;
      const shipping = ch[ch.length - 1];
      const smaller = dlt < 0;
      const lvlNl = LEVEL_NL[level];
      const per = ev.cont ? 'container' : 'pallet';
      const perNl = ev.cont ? 'container' : 'pallet';
      found.push({
        level, from: { ...cur.dims }, to: nd, changeMm: Math.abs(dlt), metric, before, after, gainPct: r1(gain),
        unitsPerPalletBefore: ev.best.units, unitsPerPalletAfter: e.best.units,
        airBeforePct: ev.totals.airShippedPct, airAfterPct: e.totals.airShippedPct,
        text: `Maak ${lvlNl} ${Math.abs(dlt)} mm ${smaller ? 'kleiner' : 'groter'} in de ${DIM_NL[key]} (${cur.dims[key]} → ${nd[key]} mm): ${before.toLocaleString('nl-NL')} → ${after.toLocaleString('nl-NL')} stuks per ${perNl} (+${r1(gain).toLocaleString('nl-NL')}%).`,
        textEn: `Make the ${level === 'outer' ? 'case' : level} ${Math.abs(dlt)} mm ${smaller ? 'smaller' : 'larger'} in ${DIM_EN[key]} (${cur.dims[key]} → ${nd[key]} mm): ${before.toLocaleString('en-GB')} → ${after.toLocaleString('en-GB')} units per ${per} (+${r1(gain)}%).`,
        detail: `${shipping.units}/${shipping.level === 'outer' ? 'omdoos' : shipping.level} · ${e.best.tiHi} per pallet${e.cont ? ` · ${e.cont.viaPallets.count} pallets/container` : ''}`,
      });
    }
  }
  found.sort((a, b) => b.gainPct / (1 + 0.15 * b.changeMm) - a.gainPct / (1 + 0.15 * a.changeMm));
  const seen = new Set();
  const uniq = found.filter((f) => {
    const ax = AXES.find((k) => f.from[k] !== f.to[k]);
    const k = `${ax}|${f.after}`;
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
  return uniq.slice(0, sug.maxSuggestions || 4);
}

// ----------------------------------------------------------------------------------------------
// Batch (CSV only in the browser mock)
// ----------------------------------------------------------------------------------------------

/**
 * Parse a simple CSV (comma or semicolon) into request objects, like the server import (sb-io):
 * every row is one product (the product is the shipping case; packaging columns are not read), and
 * rows without valid dimensions are skipped and reported in `errors` as { row (1-based), message }.
 */
export function csvToRequests(text, baseReq = {}, errors = []) {
  const lines = text.replace(/^\ufeff/, '').replace(/\r/g, '').split('\n')
    .map((l, i) => ({ l, row: i + 1 })).filter((x) => x.l.trim());
  if (!lines.length) return [];
  const first = lines[0].l;
  const sep = (first.match(/;/g) || []).length >= (first.match(/,/g) || []).length ? ';' : ',';
  const head = first.split(sep).map((h) => h.trim().toLowerCase());
  const col = (...names) => head.findIndex((h) => names.includes(h));
  const ci = {
    name: col('name', 'naam', 'artikel', 'omschrijving'), sku: col('sku', 'artikelnummer', 'code'),
    l: col('length', 'lengte', 'l'), w: col('width', 'breedte', 'b', 'w'), h: col('height', 'hoogte', 'h'),
    kg: col('weight', 'gewicht', 'kg'), qty: col('quantity', 'aantal', 'qty'),
  };
  const val = (cells, i) => (i >= 0 ? (cells[i] || '').trim() : '');
  const n = (s) => (s === '' ? null : +String(s).replace(',', '.'));
  const out = [];
  for (const { l: ln, row } of lines.slice(1)) {
    const cells = ln.split(sep);
    const dimsRow = [];
    let err = null;
    for (const [key, label] of [['l', 'lengte'], ['w', 'breedte'], ['h', 'hoogte']]) {
      const raw = val(cells, ci[key]);
      const v = n(raw);
      if (raw === '') err = `${label} ontbreekt`;
      else if (!Number.isFinite(v)) err = `${label} '${raw}' is geen getal`;
      else if (v <= 0) err = `${label} is ${raw} (moet groter dan 0 zijn)`;
      if (err) break;
      dimsRow.push(v);
    }
    if (err) { errors.push({ row, message: err }); continue; }
    const req = JSON.parse(JSON.stringify(baseReq));
    req.product = { ...(req.product || {}), name: val(cells, ci.name) || val(cells, ci.sku) || `Rij ${row}`, sku: val(cells, ci.sku) || null, length: dimsRow[0], width: dimsRow[1], height: dimsRow[2], weight: n(val(cells, ci.kg)) };
    if (ci.qty >= 0 && val(cells, ci.qty)) req.quantity = n(val(cells, ci.qty));
    out.push(req);
  }
  return out;
}

export function batch(reqs, book = PROFILES) {
  return reqs.map((r) => solve({ ...r, suggest: { enabled: false } }, book));
}
